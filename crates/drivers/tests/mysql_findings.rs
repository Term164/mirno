//! Regressions for four review findings: errors that depend on data outside the scope, rights
//! that change in the middle of a session, escaped schema names in grants, and denied columns
//! that are given without a table or that the account cannot see.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::{read_query, run_query};
use mirno_contracts::{Cell, ErrorCode, TableRef};
use mirno_drivers::{DeniedColumn, DriverError, ReadScope, Session};
use my_support::Scratch;

fn table(scratch: &Scratch, name: &str) -> TableRef {
    TableRef {
        schema: scratch.database.clone(),
        name: name.to_owned(),
    }
}

async fn go(
    session: &mut dyn Session,
    sql: &str,
    scope: &ReadScope,
) -> Result<Vec<Vec<Cell>>, DriverError> {
    let mut query = read_query(sql);
    query.scope = scope.clone();
    run_query(session, query).await.map(|c| c.rows)
}

// ---- 1. Errors say nothing about data outside the scope --------------------------------------

const ERROR_SCHEMA: &str = "CREATE TABLE pub (id INT PRIMARY KEY, label VARCHAR(10));;\
    CREATE TABLE extra (id INT PRIMARY KEY, s INT);;\
    CREATE VIEW v_extra AS SELECT id, s FROM extra;;\
    INSERT INTO pub VALUES (1, 'one'), (2, 'two')";

/// Two databases that differ only in the value that makes `JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$')` fail.
async fn error_pair() -> (Scratch, Scratch) {
    let a = Scratch::bare().await;
    let b = Scratch::bare().await;
    for (scratch, value) in [(&a, 1), (&b, 2)] {
        scratch.admin_script(ERROR_SCHEMA).await;
        scratch
            .admin_script(&format!("INSERT INTO extra VALUES (1, {value})"))
            .await;
        for grant in [
            "GRANT SELECT ON `{db}`.pub TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.extra TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.v_extra TO '{user}'@'%'",
            "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
        ] {
            scratch.grant(grant).await;
        }
    }
    (a, b)
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_error_that_depends_on_a_value_outside_the_scope_looks_the_same_either_way() {
    let (a, b) = error_pair().await;
    let mut sa = a.agent().await;
    let mut sb = b.agent().await;
    let scope = |s: &Scratch| ReadScope {
        tables: Some(vec![table(s, "pub")]),
        denied_columns: Vec::new(),
    };
    for sql in [
        "SELECT JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$') FROM extra",
        "SELECT JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$') FROM v_extra",
        "SELECT id FROM pub WHERE id = (SELECT JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$') FROM extra WHERE id = 1)",
        "SELECT IF((SELECT s FROM extra WHERE id = 1) = 1, JSON_EXTRACT('bad', '$'), 1)",
        "SELECT CAST(CONCAT('x', s) AS SIGNED) FROM v_extra",
        "SELECT (SELECT SLEEP(s - 1) FROM extra) ",
        "WITH c AS (SELECT JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$') AS q FROM extra) SELECT * FROM c",
        "SELECT id FROM pub UNION ALL SELECT JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$') FROM extra",
    ] {
        let ra = go(sa.as_mut(), sql, &scope(&a)).await;
        let rb = go(sb.as_mut(), sql, &scope(&b)).await;
        let (Err(ea), Err(eb)) = (&ra, &rb) else {
            panic!("{sql}: {ra:?} vs {rb:?}");
        };
        assert_eq!(ea.code, ErrorCode::PermissionDenied, "{sql}: {ea:?}");
        assert_eq!(ea.code, eb.code, "{sql}");
        assert_eq!(
            ea.message.replace(&a.database, "DB"),
            eb.message.replace(&b.database, "DB"),
            "{sql}"
        );
    }
    drop((sa, sb));
    a.cleanup().await;
    b.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_error_inside_the_scope_is_still_reported_as_an_error() {
    let (a, b) = error_pair().await;
    let mut session = a.agent().await;
    let scope = ReadScope {
        tables: Some(vec![table(&a, "pub")]),
        denied_columns: Vec::new(),
    };
    let error = go(
        session.as_mut(),
        "SELECT JSON_EXTRACT(IF(id = 1, 'bad', '{}'), '$') FROM pub",
        &scope,
    )
    .await
    .expect_err("invalid JSON");
    assert_eq!(error.code, ErrorCode::DatabaseError, "{error:?}");
    assert!(
        error.message.to_lowercase().contains("json"),
        "{}",
        error.message
    );
    // And the session works afterwards.
    assert_eq!(
        go(session.as_mut(), "SELECT COUNT(*) FROM pub", &scope)
            .await
            .expect("count"),
        vec![vec![Cell::Int { v: "2".to_owned() }]]
    );
    drop(session);
    a.cleanup().await;
    b.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_timeout_on_a_table_outside_the_scope_is_a_refusal_not_a_timeout() {
    let (a, b) = error_pair().await;
    let mut session = a.agent().await;
    let scope = ReadScope {
        tables: Some(vec![table(&a, "pub")]),
        denied_columns: Vec::new(),
    };
    let mut query = read_query("SELECT SLEEP(5) FROM extra");
    query.scope = scope;
    query.timeout = std::time::Duration::from_millis(500);
    let started = std::time::Instant::now();
    let error = run_query(session.as_mut(), query)
        .await
        .expect_err("refused");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "refused before it ran"
    );
    drop(session);
    a.cleanup().await;
    b.cleanup().await;
}

// ---- 2. Rights are read again for every checked statement -------------------------------------

#[tokio::test]
#[ignore = "needs a server"]
async fn a_right_granted_in_the_middle_of_a_session_is_seen_by_the_next_statement() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE users (id INT PRIMARY KEY, name VARCHAR(10), ssn VARCHAR(20));;\
             INSERT INTO users VALUES (1, 'ann', 'S-1')",
        )
        .await;
    for grant in [
        "GRANT SELECT (id, name) ON `{db}`.users TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    let mut session = scratch.agent().await;
    let scope = ReadScope {
        tables: None,
        denied_columns: vec![DeniedColumn {
            table: Some(table(&scratch, "users")),
            column: "ssn".to_owned(),
        }],
    };
    let sql = "SELECT id, name FROM users";
    assert!(go(session.as_mut(), sql, &scope).await.is_ok());

    scratch
        .grant("GRANT SELECT (ssn) ON `{db}`.users TO '{user}'@'%'")
        .await;
    let error = go(session.as_mut(), sql, &scope)
        .await
        .expect_err("right was granted");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert!(error.message.contains("ssn"), "{}", error.message);
    scratch
        .grant("REVOKE SELECT (ssn) ON `{db}`.users FROM '{user}'@'%'")
        .await;
    assert!(go(session.as_mut(), sql, &scope).await.is_ok());

    // The table-wide right.
    scratch
        .grant("GRANT SELECT ON `{db}`.users TO '{user}'@'%'")
        .await;
    assert!(go(session.as_mut(), sql, &scope).await.is_err());
    scratch
        .grant("REVOKE SELECT ON `{db}`.users FROM '{user}'@'%'")
        .await;
    scratch
        .grant("GRANT SELECT (id, name) ON `{db}`.users TO '{user}'@'%'")
        .await;
    assert!(go(session.as_mut(), sql, &scope).await.is_ok());

    // A right that makes the account something other than a reader ends agent reads at once.
    scratch
        .grant("GRANT INSERT ON `{db}`.* TO '{user}'@'%'")
        .await;
    let error = go(session.as_mut(), sql, &scope)
        .await
        .expect_err("not a reader any more");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert!(error.message.contains("change data"), "{}", error.message);
    scratch
        .grant("REVOKE INSERT ON `{db}`.* FROM '{user}'@'%'")
        .await;
    assert!(go(session.as_mut(), sql, &scope).await.is_ok());
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_role_granted_in_the_middle_of_a_session_counts() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script("CREATE TABLE t (id INT PRIMARY KEY);;INSERT INTO t VALUES (1)")
        .await;
    for grant in [
        "GRANT SELECT ON `{db}`.t TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    let mut session = scratch.agent().await;
    let scope = ReadScope::default();
    assert!(
        go(session.as_mut(), "SELECT id FROM t", &scope)
            .await
            .is_ok()
    );
    for statement in [
        "CREATE ROLE '{user}_r'",
        "GRANT INSERT ON `{db}`.* TO '{user}_r'",
        "GRANT '{user}_r' TO '{user}'@'%'",
    ] {
        scratch.grant(statement).await;
    }
    // An open scope on an agent session is checked too, because it is an agent session.
    let error = go(session.as_mut(), "SELECT id FROM t", &scope)
        .await
        .expect_err("a role with insert");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    scratch.grant("DROP ROLE '{user}_r'").await;
    assert!(
        go(session.as_mut(), "SELECT id FROM t", &scope)
            .await
            .is_ok()
    );
    drop(session);
    scratch.cleanup().await;
}

// ---- 4. Denied columns without a table, and columns the account cannot see ---------------------

async fn hidden_column_fixture() -> Scratch {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE full_t (id INT PRIMARY KEY, name VARCHAR(10), ssn VARCHAR(20));;\
             CREATE TABLE list_t (id INT PRIMARY KEY, name VARCHAR(10), ssn VARCHAR(20));;\
             CREATE VIEW v_list AS SELECT id, ssn AS shown FROM list_t;;\
             INSERT INTO full_t VALUES (1, 'a', 'S-1');;\
             INSERT INTO list_t VALUES (1, 'b', 'S-2')",
        )
        .await;
    for grant in [
        "GRANT SELECT ON `{db}`.full_t TO '{user}'@'%'",
        "GRANT SELECT (id, name) ON `{db}`.list_t TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v_list TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    scratch
}

fn scope_of(denied: Vec<DeniedColumn>) -> ReadScope {
    ReadScope {
        tables: None,
        denied_columns: denied,
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_denied_column_without_a_table_applies_wherever_it_exists() {
    let scratch = hidden_column_fixture().await;
    let mut session = scratch.agent().await;
    let by_name = |column: &str| {
        scope_of(vec![DeniedColumn {
            table: None,
            column: column.to_owned(),
        }])
    };
    // A table the account reads in full, with the column: refused.
    let error = go(session.as_mut(), "SELECT id FROM full_t", &by_name("ssn"))
        .await
        .expect_err("full_t has ssn");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    // Not a table that has no such column, whatever else is denied.
    assert!(
        go(
            session.as_mut(),
            "SELECT id FROM full_t",
            &by_name("not_a_column")
        )
        .await
        .is_ok()
    );
    // The account cannot see ssn in list_t, so the table is read as if it had the column and no
    // view may be among the locks.
    assert!(
        go(
            session.as_mut(),
            "SELECT id, name FROM list_t",
            &by_name("ssn")
        )
        .await
        .is_ok()
    );
    assert!(
        go(
            session.as_mut(),
            "SELECT id, name FROM list_t",
            &by_name("anything")
        )
        .await
        .is_ok()
    );
    let error = go(
        session.as_mut(),
        "SELECT id FROM v_list",
        &by_name("anything"),
    )
    .await
    .expect_err("a view may show what the account cannot");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    let error = go(
        session.as_mut(),
        "SELECT shown FROM v_list",
        &by_name("ssn"),
    )
    .await
    .expect_err("the view shows ssn");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_named_denied_column_that_the_table_lacks_or_the_account_cannot_see() {
    let scratch = hidden_column_fixture().await;
    let mut session = scratch.agent().await;
    let named = |table_name: &str, column: &str| {
        scope_of(vec![DeniedColumn {
            table: Some(table(&scratch, table_name)),
            column: column.to_owned(),
        }])
    };
    // Full access and no such column: it does not exist, so there is nothing to refuse.
    assert!(
        go(
            session.as_mut(),
            "SELECT id FROM full_t",
            &named("full_t", "not_a_column")
        )
        .await
        .is_ok()
    );
    // Full access and the column exists: refused.
    assert!(
        go(
            session.as_mut(),
            "SELECT id FROM full_t",
            &named("full_t", "ssn")
        )
        .await
        .is_err()
    );
    // Only a column list, and the name is not on it: allowed alone, refused beside a view.
    assert!(
        go(
            session.as_mut(),
            "SELECT id FROM list_t",
            &named("list_t", "ssn")
        )
        .await
        .is_ok()
    );
    assert!(
        go(
            session.as_mut(),
            "SELECT id FROM list_t",
            &named("list_t", "invisible")
        )
        .await
        .is_ok()
    );
    let error = go(
        session.as_mut(),
        "SELECT id FROM v_list",
        &named("list_t", "invisible"),
    )
    .await
    .expect_err("the view may show it");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    drop(session);
    scratch.cleanup().await;
}

// ---- 5. Rights that only an inactive role gives do not prove a column is absent ----------------

/// The account has a column list on `t`. A role that is granted but not active gives it the
/// whole table, and a view shows the denied column under another name.
async fn inactive_role_fixture() -> Scratch {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE t (id INT PRIMARY KEY, name VARCHAR(10), ssn VARCHAR(20));;\
             CREATE VIEW v AS SELECT id, ssn AS shown FROM t;;\
             INSERT INTO t VALUES (1, 'a', 'S-1')",
        )
        .await;
    for grant in [
        "GRANT SELECT (id) ON `{db}`.t TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
        "CREATE ROLE '{user}_r'",
        "GRANT SELECT ON `{db}`.t TO '{user}_r'",
        "GRANT '{user}_r' TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    scratch
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_whole_table_that_only_an_inactive_role_gives_does_not_make_a_column_absent() {
    let scratch = inactive_role_fixture().await;
    let active = scratch
        .admin_text("SELECT @@global.activate_all_roles_on_login")
        .await;
    assert_eq!(
        active[0][0].as_deref(),
        Some("0"),
        "the fixture needs roles to stay inactive"
    );
    let mut session = scratch.agent().await;
    for table_name in [None, Some("t")] {
        let denied = |column: &str| {
            scope_of(vec![DeniedColumn {
                table: table_name.map(|name| table(&scratch, name)),
                column: column.to_owned(),
            }])
        };
        // The view shows ssn as `shown`. The account's own list for `t` has only `id`, which
        // looks as if ssn did not exist, but the inactive role gives the whole table.
        let error = go(session.as_mut(), "SELECT shown FROM v", &denied("ssn"))
            .await
            .expect_err("the view shows ssn");
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{table_name:?}: {error:?}"
        );
        let error = go(session.as_mut(), "SELECT id FROM t", &denied("ssn"))
            .await
            .expect_err("the table has ssn");
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{table_name:?}: {error:?}"
        );
        // A name that no list can show is no different: nothing proves it is absent.
        let error = go(
            session.as_mut(),
            "SELECT id FROM t",
            &denied("not_a_column"),
        )
        .await
        .expect_err("absence is not proven");
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{table_name:?}: {error:?}"
        );
    }
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_whole_table_from_an_active_role_still_proves_a_column_absent() {
    let scratch = inactive_role_fixture().await;
    scratch
        .grant("SET DEFAULT ROLE '{user}_r' TO '{user}'@'%'")
        .await;
    let mut session = scratch.agent().await;
    for table_name in [None, Some("t")] {
        let denied = |column: &str| {
            scope_of(vec![DeniedColumn {
                table: table_name.map(|name| table(&scratch, name)),
                column: column.to_owned(),
            }])
        };
        assert!(
            go(
                session.as_mut(),
                "SELECT id FROM t",
                &denied("not_a_column")
            )
            .await
            .is_ok(),
            "{table_name:?}"
        );
        let error = go(session.as_mut(), "SELECT id FROM t", &denied("ssn"))
            .await
            .expect_err("the table has ssn");
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{table_name:?}: {error:?}"
        );
    }
    drop(session);
    scratch.cleanup().await;
}

// ---- 6. A grant on a table whose name differs only in case proves nothing -----------------------

#[tokio::test]
#[ignore = "needs a server"]
async fn a_full_grant_on_a_table_named_in_another_case_does_not_make_a_column_absent() {
    let scratch = Scratch::bare().await;
    let rule = scratch.admin_text("SELECT @@lower_case_table_names").await;
    assert_eq!(
        rule[0][0].as_deref(),
        Some("0"),
        "the fixture server must compare table names as written"
    );
    scratch
        .admin_script(
            "CREATE TABLE `Accounts` (id INT PRIMARY KEY, name VARCHAR(10));;\
             CREATE TABLE accounts (id INT PRIMARY KEY, name VARCHAR(10), ssn VARCHAR(20));;\
             CREATE VIEW v AS SELECT id, ssn AS shown FROM accounts;;\
             INSERT INTO `Accounts` VALUES (1, 'a');;\
             INSERT INTO accounts VALUES (1, 'b', 'S-1')",
        )
        .await;
    for grant in [
        "GRANT SELECT ON `{db}`.`Accounts` TO '{user}'@'%'",
        "GRANT SELECT (id) ON `{db}`.accounts TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    let mut session = scratch.agent().await;
    for table_name in [None, Some("accounts")] {
        let denied = scope_of(vec![DeniedColumn {
            table: table_name.map(|name| table(&scratch, name)),
            column: "ssn".to_owned(),
        }]);
        let error = go(session.as_mut(), "SELECT shown FROM v", &denied)
            .await
            .expect_err("the view shows ssn");
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{table_name:?}: {error:?}"
        );
    }
    // The table that the account does read in full is still judged by what it lists.
    let denied = scope_of(vec![DeniedColumn {
        table: Some(table(&scratch, "Accounts")),
        column: "not_a_column".to_owned(),
    }]);
    assert!(
        go(session.as_mut(), "SELECT id FROM `Accounts`", &denied)
            .await
            .is_ok()
    );
    drop(session);
    scratch.cleanup().await;
}

// ---- 7. Proofs need rights that are certain: literal schema grants, active columns only --------

#[tokio::test]
#[ignore = "needs a server"]
async fn a_schema_grant_with_a_wildcard_does_not_prove_the_whole_table() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE t (id INT PRIMARY KEY, name VARCHAR(10));;\
             INSERT INTO t VALUES (1, 'a')",
        )
        .await;
    scratch
        .grant("GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'")
        .await;
    let denied = scope_of(vec![DeniedColumn {
        table: None,
        column: "not_a_column".to_owned(),
    }]);
    // The database name has underscores, which are wildcards in a grant unless escaped. The
    // escaped form names the schema, and the others only match it.
    let literal = scratch.database.replace('_', "\\_");
    let wildcard_tail = format!("{}%", &scratch.database[..scratch.database.len() - 4]);
    let wildcard_one = format!("{}_", &scratch.database[..scratch.database.len() - 1]);
    let plain = scratch.database.clone();
    for (pattern, proves) in [
        (literal, true),
        (plain, false),
        (wildcard_tail, false),
        (wildcard_one, false),
    ] {
        scratch
            .grant(&format!("GRANT SELECT ON `{pattern}`.* TO '{{user}}'@'%'"))
            .await;
        let mut session = scratch.agent().await;
        let result = go(session.as_mut(), "SELECT id FROM t", &denied).await;
        if proves {
            assert!(result.is_ok(), "{pattern}: {result:?}");
        } else {
            let error = result.expect_err(&pattern);
            assert_eq!(
                error.code,
                ErrorCode::PermissionDenied,
                "{pattern}: {error:?}"
            );
        }
        drop(session);
        scratch
            .grant(&format!(
                "REVOKE SELECT ON `{pattern}`.* FROM '{{user}}'@'%'"
            ))
            .await;
    }
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_hidden_column_that_only_an_inactive_role_grants_hides_what_a_generated_column_shows() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE t (id INT PRIMARY KEY, ssn VARCHAR(20), \
             shadow VARCHAR(20) AS (ssn) VIRTUAL, shown VARCHAR(20) AS (shadow) VIRTUAL);;\
             INSERT INTO t (id, ssn) VALUES (1, 'S-1')",
        )
        .await;
    for grant in [
        "GRANT SELECT (id, shown) ON `{db}`.t TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
        "CREATE ROLE '{user}_r'",
        "GRANT SELECT (shadow) ON `{db}`.t TO '{user}_r'",
        "GRANT '{user}_r' TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    let mut session = scratch.agent().await;
    for table_name in [None, Some("t")] {
        let denied = scope_of(vec![DeniedColumn {
            table: table_name.map(|name| table(&scratch, name)),
            column: "ssn".to_owned(),
        }]);
        let error = go(session.as_mut(), "SELECT shown FROM t", &denied)
            .await
            .expect_err("shown is computed from ssn through a column the account cannot see");
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{table_name:?}: {error:?}"
        );
    }
    drop(session);
    scratch.cleanup().await;
}

// ---- 8. A statement is judged before anything on an unjudged table is evaluated ----------------

const HIDDEN_SCHEMA: &str = "CREATE TABLE pub (id INT PRIMARY KEY);;\
    CREATE TABLE secret (id INT PRIMARY KEY, s INT);;\
    CREATE TABLE open_t (id INT PRIMARY KEY, s INT);;\
    CREATE VIEW v_secret AS SELECT id, s FROM secret;;\
    INSERT INTO pub VALUES (1), (2);;\
    INSERT INTO secret VALUES (1, 1), (2, 2), (3, 3);;\
    INSERT INTO open_t VALUES (1, 1), (2, 2), (3, 3)";

/// `secret` is not granted at all, `open_t` is readable but outside the scope, and `v_secret` is
/// a view over `secret` that the account may read.
async fn hidden_fixture(value: i32) -> Scratch {
    let scratch = Scratch::bare().await;
    scratch.admin_script(HIDDEN_SCHEMA).await;
    scratch
        .admin_script(&format!("UPDATE secret SET s = {value} WHERE id = 1"))
        .await;
    for grant in [
        "GRANT SELECT ON `{db}`.pub TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.open_t TO '{user}'@'%'",
        "GRANT SELECT ON `{db}`.v_secret TO '{user}'@'%'",
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    scratch
}

fn pub_only(scratch: &Scratch) -> ReadScope {
    ReadScope {
        tables: Some(vec![table(scratch, "pub")]),
        denied_columns: Vec::new(),
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn nothing_outside_the_scope_is_evaluated_before_the_refusal() {
    let scratch = hidden_fixture(1).await;
    let mut session = scratch.agent().await;
    let scope = pub_only(&scratch);
    // Each statement would take six seconds or more if the server evaluated the part that reads a
    // table outside the scope. The refusal comes after the fixed time of every refusal instead.
    for sql in [
        // A view over a table the account cannot read: the server cannot explain it.
        "SELECT id FROM v_secret WHERE SLEEP(2) = 0",
        "SELECT id FROM pub WHERE id = (SELECT MAX(id) FROM v_secret WHERE SLEEP(2) = 0)",
        // A constant subquery that the optimizer evaluates while it plans.
        "SELECT id FROM pub WHERE id = (SELECT MAX(id) FROM open_t WHERE SLEEP(2) = 0)",
        "SELECT id FROM pub WHERE id IN (SELECT s FROM open_t WHERE SLEEP(2) = 0)",
        "SELECT JSON_EXTRACT(IF(c.s = 1, 'bad', '{}'), '$') FROM open_t c WHERE c.id = 1",
    ] {
        let started = std::time::Instant::now();
        let error = go(session.as_mut(), sql, &scope)
            .await
            .expect_err("outside the scope");
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        assert!(
            started.elapsed() < std::time::Duration::from_millis(3_500),
            "{sql}: refused after {:?}",
            started.elapsed()
        );
    }
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn what_the_server_still_evaluates_while_it_plans_is_cut_short() {
    let scratch = hidden_fixture(1).await;
    let mut session = scratch.agent().await;
    let scope = pub_only(&scratch);
    // A derived table that aggregates is built while the statement is planned, and that reads
    // the table. The check has a time limit of its own, and the answer is still the refusal.
    for sql in [
        "SELECT * FROM (SELECT MAX(s) AS m FROM open_t WHERE SLEEP(5) = 0) d",
        "WITH c AS (SELECT MAX(s) AS m FROM v_secret WHERE SLEEP(5) = 0) SELECT * FROM c",
    ] {
        let started = std::time::Instant::now();
        let error = go(session.as_mut(), sql, &scope)
            .await
            .expect_err("outside the scope");
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        assert!(
            started.elapsed() < std::time::Duration::from_millis(4_500),
            "{sql}: refused after {:?}",
            started.elapsed()
        );
    }
    // The session is fine afterwards.
    assert!(
        go(session.as_mut(), "SELECT id FROM pub", &scope)
            .await
            .is_ok()
    );
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_value_dependent_error_while_planning_looks_the_same_either_way() {
    let a = hidden_fixture(1).await;
    let b = hidden_fixture(2).await;
    let mut sa = a.agent().await;
    let mut sb = b.agent().await;
    for sql in [
        "SELECT * FROM (SELECT MAX(JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$')) AS j FROM open_t WHERE id = 1) d",
        "SELECT * FROM (SELECT MAX(JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$')) AS j FROM v_secret WHERE id = 1) d",
        "WITH c AS (SELECT MAX(JSON_EXTRACT(IF(s = 1, 'bad', '{}'), '$')) AS j FROM v_secret WHERE id = 1) SELECT * FROM c",
    ] {
        let ra = go(sa.as_mut(), sql, &pub_only(&a)).await;
        let rb = go(sb.as_mut(), sql, &pub_only(&b)).await;
        let (Err(ea), Err(eb)) = (&ra, &rb) else {
            panic!("{sql}: {ra:?} vs {rb:?}");
        };
        assert_eq!(ea.code, ErrorCode::PermissionDenied, "{sql}: {ea:?}");
        assert_eq!(ea.code, eb.code, "{sql}");
        assert_eq!(
            ea.message.replace(&a.database, "DB"),
            eb.message.replace(&b.database, "DB"),
            "{sql}"
        );
    }
    drop((sa, sb));
    a.cleanup().await;
    b.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn every_refusal_after_the_server_worked_takes_the_same_time() {
    let scratch = hidden_fixture(1).await;
    let mut session = scratch.agent().await;
    let scope = pub_only(&scratch);
    let mut times = Vec::new();
    for sql in [
        // Nothing to evaluate.
        "SELECT id FROM open_t",
        "SELECT id FROM v_secret",
        // Built while planning, a little and a lot.
        "SELECT * FROM (SELECT MAX(s) AS m FROM open_t WHERE id = 1 AND SLEEP(0.3) = 0) d",
        "SELECT * FROM (SELECT MAX(s) AS m FROM open_t WHERE SLEEP(5) = 0) d",
        "WITH c AS (SELECT MAX(s) AS m FROM v_secret WHERE SLEEP(5) = 0) SELECT * FROM c",
    ] {
        let started = std::time::Instant::now();
        let error = go(session.as_mut(), sql, &scope)
            .await
            .expect_err("outside the scope");
        let took = started.elapsed();
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        times.push((took, sql));
    }
    let shortest = times.iter().map(|(t, _)| *t).min().expect("times");
    let longest = times.iter().map(|(t, _)| *t).max().expect("times");
    assert!(
        shortest >= std::time::Duration::from_millis(2_000),
        "a refusal came after {shortest:?}"
    );
    assert!(
        longest - shortest < std::time::Duration::from_millis(600),
        "refusals took between {shortest:?} and {longest:?}: {times:?}"
    );
    // Cancelling ends the wait at once.
    let handle = session.cancel_handle();
    let scope_for_task = scope.clone();
    let waiting = tokio::spawn(async move {
        let started = std::time::Instant::now();
        let result = go(session.as_mut(), "SELECT id FROM open_t", &scope_for_task).await;
        (session, result, started.elapsed())
    });
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let cancelled_at = std::time::Instant::now();
    handle.cancel().await;
    let (mut session, result, _) = waiting.await.expect("task");
    assert!(result.is_err());
    assert!(
        cancelled_at.elapsed() < std::time::Duration::from_millis(800),
        "the wait did not end at the cancel"
    );
    // A statement that is only refused for its shape does not wait at all.
    let started = std::time::Instant::now();
    assert!(
        go(session.as_mut(), "DELETE FROM pub", &scope)
            .await
            .is_err()
    );
    assert!(started.elapsed() < std::time::Duration::from_millis(500));
    drop(session);
    scratch.cleanup().await;
}

fn open_scope(scratch: &Scratch) -> ReadScope {
    ReadScope {
        tables: Some(vec![table(scratch, "pub"), table(scratch, "open_t")]),
        denied_columns: Vec::new(),
    }
}

const SLOW_PLAN: &str = "SELECT * FROM (SELECT MAX(s) AS m FROM open_t WHERE SLEEP(5) = 0) d";

#[tokio::test]
#[ignore = "needs a server"]
async fn a_check_that_reaches_its_limit_never_leads_to_the_statement() {
    let scratch = hidden_fixture(1).await;
    let mut session = scratch.agent().await;
    let scope = open_scope(&scratch);
    // In scope, so nothing refuses it, and the check is cut at its limit. The statement itself
    // would take fifteen seconds, and it is not run.
    let started = std::time::Instant::now();
    let error = go(session.as_mut(), SLOW_PLAN, &scope)
        .await
        .expect_err("cut short");
    let took = started.elapsed();
    assert_eq!(error.code, ErrorCode::DatabaseError, "{error:?}");
    assert_eq!(error.message, "The statement could not be completed.");
    assert!(!error.session_lost);
    assert!(
        took >= std::time::Duration::from_millis(2_000)
            && took < std::time::Duration::from_millis(3_300),
        "{took:?}"
    );
    // The same connection carries on, and cancel and timeout still work on a normal check.
    assert!(
        go(session.as_mut(), "SELECT id FROM pub", &scope)
            .await
            .is_ok()
    );
    let mut query = read_query("SELECT SLEEP(10) FROM pub");
    query.scope = scope.clone();
    query.timeout = std::time::Duration::from_millis(1_000);
    let started = std::time::Instant::now();
    let error = run_query(session.as_mut(), query)
        .await
        .expect_err("timeout");
    assert_eq!(error.code, ErrorCode::TimedOut, "{error:?}");
    assert!(started.elapsed() < std::time::Duration::from_millis(3_000));
    assert!(
        go(session.as_mut(), "SELECT id FROM pub", &scope)
            .await
            .is_ok()
    );
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_connection_lost_during_the_check_answers_at_the_same_time_and_is_replaced() {
    let scratch = hidden_fixture(1).await;
    let mut session = scratch.agent().await;
    let scope = open_scope(&scratch);
    let scope_for_task = scope.clone();
    let task = tokio::spawn(async move {
        let started = std::time::Instant::now();
        let result = go(session.as_mut(), SLOW_PLAN, &scope_for_task).await;
        (session, result, started.elapsed())
    });
    // Kill the session's connection from outside while the server plans.
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let rows = scratch
        .admin_text(
            "SELECT ID FROM information_schema.PROCESSLIST WHERE USER = '{user}' AND INFO LIKE '%SLEEP(5)%'",
        )
        .await;
    let id = rows[0][0].clone().expect("thread id");
    scratch.admin_script(&format!("KILL {id}")).await;
    let (mut session, result, took) = task.await.expect("task");
    let error = result.expect_err("connection lost");
    assert_eq!(error.code, ErrorCode::DatabaseError, "{error:?}");
    assert_eq!(error.message, "The statement could not be completed.");
    assert!(!error.session_lost);
    assert!(
        took >= std::time::Duration::from_millis(2_300)
            && took < std::time::Duration::from_millis(3_300),
        "{took:?}"
    );
    // The next statement gets a clean connection.
    assert!(
        go(session.as_mut(), "SELECT id FROM pub", &scope)
            .await
            .is_ok()
    );
    drop(session);
    scratch.cleanup().await;
}
