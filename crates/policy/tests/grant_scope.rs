//! Which names a grant covers.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use chrono::Duration;
use common::{actor, grant, now, read, target};
use mirno_contracts::{Dialect::Sqlite, ErrorCode, GrantAction, TableRef};
use mirno_policy::authorize;

fn allowed(schema: Option<&str>, granted: &[(&str, &str)], wanted: (&str, &str)) -> bool {
    let wanted = [TableRef {
        schema: wanted.0.into(),
        name: wanted.1.into(),
    }];
    authorize(
        &actor(),
        &target(schema),
        GrantAction::RunQuery,
        &wanted,
        &[],
        &[grant(granted)],
        now(),
    )
    .is_ok()
}

#[test]
fn unqualified_names_resolve_only_through_the_default_schema() {
    // Default schema known: the grant must cover that schema's table.
    assert!(allowed(
        Some("public"),
        &[("public", "users")],
        ("", "users")
    ));
    assert!(
        allowed(Some("public"), &[("", "users")], ("", "users")),
        "empty schema means the default"
    );
    assert!(
        !allowed(Some("public"), &[("audit", "users")], ("", "users")),
        "no single-match fallback"
    );
    assert!(!allowed(
        Some("public"),
        &[("audit", "users"), ("hr", "users")],
        ("", "users")
    ));
    assert!(!allowed(
        Some("public"),
        &[("public", "orders")],
        ("", "users")
    ));
    // No default schema: only grant entries without a schema match.
    assert!(allowed(None, &[("", "users")], ("", "users")));
    assert!(!allowed(None, &[("public", "users")], ("", "users")));
    assert!(!allowed(
        None,
        &[("public", "users"), ("", "orders")],
        ("", "users")
    ));
    // Qualified names stay exact.
    assert!(allowed(None, &[("public", "users")], ("public", "users")));
    assert!(!allowed(None, &[("", "users")], ("public", "users")));
    assert!(allowed(
        Some("public"),
        &[("", "users")],
        ("public", "users")
    ));
    assert!(!allowed(
        Some("public"),
        &[("", "users")],
        ("audit", "users")
    ));
}

#[test]
fn the_refusal_asks_for_a_qualified_name() {
    let wanted = [TableRef {
        schema: String::new(),
        name: "users".into(),
    }];
    let error = authorize(
        &actor(),
        &target(None),
        GrantAction::RunQuery,
        &wanted,
        &[],
        &[grant(&[("public", "users")])],
        now(),
    )
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("schema"), "{}", error.message);
}

#[test]
fn table_and_schema_comparison_is_exact() {
    assert!(allowed(None, &[("public", "Users")], ("public", "Users")));
    assert!(!allowed(None, &[("public", "Users")], ("public", "users")));
    assert!(!allowed(None, &[("public", "users")], ("PUBLIC", "users")));
    assert!(!allowed(
        Some("public"),
        &[("public", "users")],
        ("", "USERS")
    ));
}

#[test]
fn denied_columns_stay_case_insensitive() {
    let mut g = grant(&[]);
    g.denied_columns = vec!["SSN".into()];
    let columns = vec!["ssn".to_owned()];
    let result = authorize(
        &actor(),
        &target(None),
        GrantAction::RunQuery,
        &[],
        &columns,
        &[g],
        now(),
    );
    assert_eq!(result.unwrap_err().code, ErrorCode::PermissionDenied);
}

fn denies(entry: &str, column: &str) -> bool {
    let mut grant = grant(&[]);
    grant.denied_columns = vec![entry.into()];
    let columns = vec![column.to_owned()];
    authorize(
        &actor(),
        &target(None),
        GrantAction::RunQuery,
        &[],
        &columns,
        &[grant],
        now(),
    )
    .is_err()
}

#[test]
fn a_denied_entry_matches_the_name_or_any_dotted_suffix() {
    assert!(denies("ssn", "ssn"));
    assert!(denies("SSN", "ssn"));
    assert!(denies("users.ssn", "ssn"));
    assert!(denies("users.user.name", "user.name"));
    assert!(denies("users.user.name", "name"));
    assert!(denies("users.user.name", "users.user.name"));
    assert!(denies("s.users.user.name", "user.name"));
    assert!(!denies("users.user.name", "user"));
    assert!(!denies("users.user.name", "users"));
    assert!(!denies("users.ssn", "id"));
}

#[test]
fn grants_that_have_not_started_are_not_in_force() {
    let mut future = grant(&[]);
    future.created_at = (now() + Duration::minutes(1)).to_rfc3339();
    let mut unreadable = grant(&[]);
    unreadable.created_at = "yesterday".into();
    for grant in [future, unreadable] {
        let result = authorize(
            &actor(),
            &target(None),
            GrantAction::RunQuery,
            &[],
            &[],
            &[grant],
            now(),
        );
        assert_eq!(result.unwrap_err().code, ErrorCode::GrantRequired);
    }
    let mut starts_now = grant(&[]);
    starts_now.created_at = now().to_rfc3339();
    assert!(
        authorize(
            &actor(),
            &target(None),
            GrantAction::RunQuery,
            &[],
            &[],
            &[starts_now],
            now()
        )
        .is_ok()
    );
}

#[test]
fn a_grant_with_denied_columns_refuses_row_ids() {
    let mut grant = grant(&[]);
    grant.denied_columns = vec!["ssn".into()];
    let found = read(Sqlite, "SELECT rowid FROM people");
    let result = authorize(
        &actor(),
        &target(None),
        GrantAction::RunQuery,
        &found.tables,
        &found.columns,
        &[grant],
        now(),
    );
    assert_eq!(result.unwrap_err().code, ErrorCode::PermissionDenied);
}
