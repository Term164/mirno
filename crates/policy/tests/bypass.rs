#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use chrono::{DateTime, Duration, Utc};
use common::{ALL, read, refusal};
use mirno_contracts::Dialect::{Mysql, Postgres, Sqlite};
use mirno_contracts::{
    Actor, ConnectionId, ErrorCode, Grant, GrantAction, GrantId, ProjectId, TableRef, Target,
    ThreadId,
};
use mirno_policy::authorize;

fn star(dialect: mirno_contracts::Dialect, sql: &str) -> bool {
    read(dialect, sql).columns.contains(&"*".to_owned())
}

#[test]
fn whole_row_references_expose_every_column_on_postgres() {
    for sql in [
        "SELECT u FROM t u",
        "SELECT t FROM t",
        "SELECT to_jsonb(u) FROM t u",
        "SELECT row_to_json(t) FROM t",
        "SELECT u::text FROM t u",
        "SELECT (u).secret FROM t u",
        "SELECT count(DISTINCT u) FROM t u",
        "SELECT 1 FROM t u ORDER BY u",
        "SELECT 1 FROM a WHERE EXISTS (SELECT to_jsonb(a))",
        "SELECT x.t FROM x, t",
        "SELECT row_to_json(t.*) FROM t",
        "SELECT count(t.*) FROM t",
        "SELECT to_jsonb(s) FROM (SELECT 1 AS a) s",
        "WITH c AS (SELECT 1 AS a) SELECT to_jsonb(c) FROM c",
        "SELECT to_jsonb(public.t) FROM public.t",
    ] {
        assert!(star(Postgres, sql), "{sql}");
    }
    for sql in [
        "SELECT u.a FROM t u",
        "SELECT a, b FROM t u WHERE u.c = 1",
        "SELECT count(*) FROM t",
        "SELECT to_jsonb(a) FROM t",
    ] {
        assert!(!star(Postgres, sql), "{sql}");
    }
}

#[test]
fn unnamed_column_sources_expose_every_column() {
    assert!(star(Postgres, "SELECT a FROM t AS u(a, b)"));
    assert!(star(Mysql, "SELECT a FROM t AS u(a, b)"));
    for dialect in ALL {
        assert!(
            star(dialect, "SELECT 1 FROM a NATURAL JOIN b"),
            "{dialect:?}"
        );
        assert!(
            star(dialect, "SELECT 1 FROM a NATURAL LEFT JOIN b"),
            "{dialect:?}"
        );
        assert!(
            !star(dialect, "SELECT 1 FROM a JOIN b ON a.id = b.id"),
            "{dialect:?}"
        );
    }
}

#[test]
fn system_relations_are_refused() {
    let cases: &[(mirno_contracts::Dialect, &str)] = &[
        (Sqlite, "SELECT * FROM sqlite_stat1"),
        (Sqlite, "SELECT * FROM sqlite_stat4"),
        (Sqlite, "SELECT * FROM sqlite_master"),
        (Sqlite, "SELECT * FROM main.sqlite_schema"),
        (Sqlite, "SELECT * FROM SQLITE_STAT1"),
        (Sqlite, "SELECT * FROM temp.sqlite_temp_master"),
        (Postgres, "SELECT * FROM pg_stats"),
        (Postgres, "SELECT * FROM pg_statistic"),
        (Postgres, "SELECT * FROM pg_stats_ext"),
        (Postgres, "SELECT * FROM pg_statistic_ext_data"),
        (Postgres, "SELECT * FROM pg_stat_activity"),
        (Postgres, "SELECT * FROM pg_stat_statements"),
        (Postgres, "SELECT * FROM pg_authid"),
        (Postgres, "SELECT * FROM pg_shadow"),
        (Postgres, "SELECT * FROM pg_user_mapping"),
        (Postgres, "SELECT * FROM pg_largeobject"),
        (Postgres, "SELECT * FROM pg_catalog.pg_class"),
        (Postgres, "SELECT * FROM PG_CATALOG.pg_class"),
        (Postgres, "SELECT * FROM \"pg_catalog\".\"pg_class\""),
        (Postgres, "SELECT * FROM information_schema.columns"),
        (Postgres, "SELECT * FROM pg_toast.pg_toast_1"),
        (Postgres, "SELECT * FROM PG_STATS"),
        (
            Postgres,
            "WITH a AS (SELECT * FROM pg_stats) SELECT * FROM a",
        ),
        (Postgres, "SELECT (SELECT 1 FROM pg_stats LIMIT 1)"),
        (Mysql, "SELECT * FROM information_schema.COLUMN_STATISTICS"),
        (Mysql, "SELECT * FROM INFORMATION_SCHEMA.columns"),
        (Mysql, "SELECT * FROM mysql.user"),
        (Mysql, "SELECT * FROM `mysql`.`innodb_table_stats`"),
        (
            Mysql,
            "SELECT * FROM performance_schema.events_statements_history",
        ),
        (Mysql, "SELECT * FROM sys.statement_analysis"),
    ];
    for (dialect, sql) in cases {
        let error = refusal(*dialect, sql);
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{sql}: {}",
            error.message
        );
    }
    // Ordinary names that merely look similar are fine.
    read(
        Postgres,
        "SELECT * FROM public.pgx_stats, mysql_users, sqlite",
    );
    read(Sqlite, "SELECT * FROM sqlite3, statistics");
    read(Mysql, "SELECT * FROM mysqlx.t, app.users");
}

#[test]
fn table_case_follows_each_dialect() {
    let names =
        |d, sql| -> Vec<String> { read(d, sql).tables.into_iter().map(|t| t.name).collect() };
    assert_eq!(
        names(Postgres, "SELECT 1 FROM Users, \"Orders\""),
        ["users", "Orders"]
    );
    assert_eq!(
        names(Sqlite, "SELECT 1 FROM Users, \"Orders\", [Items]"),
        ["Users", "Orders", "Items"]
    );
    assert_eq!(
        names(Mysql, "SELECT 1 FROM Users, `Orders`"),
        ["Users", "Orders"]
    );
    let found = read(Postgres, "SELECT 1 FROM Public.Users");
    assert_eq!(
        (
            found.tables[0].schema.as_str(),
            found.tables[0].name.as_str()
        ),
        ("public", "users")
    );
    let found = read(Mysql, "SELECT 1 FROM Shop.Users");
    assert_eq!(
        (
            found.tables[0].schema.as_str(),
            found.tables[0].name.as_str()
        ),
        ("Shop", "Users")
    );
}

// ---- authorize ----

fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn actor() -> Actor {
    Actor::Agent {
        provider_id: "p".into(),
        thread_id: ThreadId::from("thr_1"),
    }
}

fn target(schema: Option<&str>) -> Target {
    Target {
        project_id: ProjectId::from("prj_1"),
        connection_id: ConnectionId::from("con_1"),
        revision: 1,
        database: "app".into(),
        schema: schema.map(str::to_owned),
    }
}

fn grant(tables: &[(&str, &str)]) -> Grant {
    Grant {
        id: GrantId::from("grt_1"),
        actor: actor(),
        project_id: ProjectId::from("prj_1"),
        connection_id: ConnectionId::from("con_1"),
        revision: 1,
        actions: vec![GrantAction::RunQuery],
        tables: tables
            .iter()
            .map(|(s, n)| TableRef {
                schema: (*s).into(),
                name: (*n).into(),
            })
            .collect(),
        denied_columns: vec![],
        created_at: (now() - Duration::hours(1)).to_rfc3339(),
        expires_at: (now() + Duration::hours(1)).to_rfc3339(),
        revoked_at: None,
    }
}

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

#[test]
fn table_command_is_refused_everywhere() {
    for dialect in ALL {
        for sql in [
            "SELECT 1 UNION ALL TABLE t",
            "SELECT 1 INTERSECT TABLE t",
            "SELECT 1 EXCEPT TABLE t",
            "WITH c AS (TABLE t) SELECT * FROM c",
            "SELECT * FROM (TABLE t) s",
            "SELECT (TABLE t)",
            "(TABLE t) UNION SELECT 1",
            "TABLE t",
        ] {
            refusal(dialect, sql);
        }
    }
    let error = refusal(Postgres, "SELECT 1 UNION ALL TABLE t");
    assert!(error.message.contains("SELECT * FROM"), "{}", error.message);
}

#[test]
fn wildcards_in_function_arguments_read_every_column() {
    assert!(star(Postgres, "SELECT json_agg(t.*) FROM t"));
    assert!(star(Postgres, "SELECT count(t.*) FROM t"));
    assert!(star(Postgres, "SELECT count(DISTINCT t.*) FROM t"));
    assert!(!star(Postgres, "SELECT count(*) FROM t"));
    assert!(!star(Sqlite, "SELECT count(*) FROM t"));
    assert!(!star(Mysql, "SELECT COUNT(*) FROM t"));
    for dialect in ALL {
        for sql in [
            "SELECT sum(*) FROM t",
            "SELECT max(t.*) FROM t",
            "SELECT lower(*) FROM t",
        ] {
            if let Ok(found) = mirno_policy::classify_read(dialect, sql) {
                assert!(found.columns.contains(&"*".to_owned()), "{dialect:?} {sql}");
            }
        }
    }
}

#[test]
fn engine_only_lexing_is_refused() {
    for sql in [
        "SELECT U&\"d\\0061ta\" FROM t",
        "SELECT u&\"d\\0061ta\" FROM t",
        "SELECT U&'\\0041'",
        "SELECT U&'!0041' UESCAPE '!'",
        "SELECT * FROM U&\"t\\0061ble\"",
    ] {
        refusal(Postgres, sql);
    }
    // Outside strings only: the same text inside a string, comment or name is just text.
    read(Postgres, "SELECT 'U&\"x\"', \"U&\" FROM t -- U&'x'");
    read(Postgres, "SELECT 1 /* U&'x' */");
    read(Postgres, "SELECT a&'1' FROM t");
    for sql in [
        "SELECT \"secret\" FROM t",
        "SELECT \"a\" FROM \"t\"",
        "SELECT 'a\\'b'",
        "SELECT 'a\\\\b'",
        "SELECT * FROM t WHERE a LIKE 'x\\_%'",
    ] {
        refusal(Mysql, sql);
    }
    read(Mysql, "SELECT 'it''s', `a` FROM `t` WHERE b = 'x'");
    read(Mysql, "SELECT '\"' , '--' /* \" \\ */");
    // Double-quoted names are real names in SQLite and PostgreSQL, so the walk sees them.
    assert!(
        read(Sqlite, "SELECT \"Secret\" FROM t")
            .columns
            .contains(&"secret".to_owned())
    );
    assert!(
        read(Postgres, "SELECT \"Secret\" FROM t")
            .columns
            .contains(&"secret".to_owned())
    );
    // Adjacent strings: PostgreSQL joins them across a newline, which this parser does not.
    if let Ok(found) = mirno_policy::classify_read(Postgres, "SELECT 'a'\n'b'") {
        assert!(found.columns.is_empty());
    }
}

#[test]
fn cte_names_hide_a_table_only_on_an_exact_match() {
    let tables =
        |d, sql| -> Vec<String> { read(d, sql).tables.into_iter().map(|t| t.name).collect() };
    for dialect in [Sqlite, Mysql] {
        assert!(tables(dialect, "WITH Users AS (SELECT 1) SELECT * FROM Users").is_empty());
        let error = refusal(dialect, "WITH Users AS (SELECT 1) SELECT * FROM users");
        assert!(error.message.contains("letter case"), "{}", error.message);
        refusal(dialect, "WITH users AS (SELECT 1) SELECT * FROM USERS");
        // A name that differs by more than case is a real table.
        assert_eq!(
            tables(dialect, "WITH users AS (SELECT 1) SELECT * FROM users2"),
            ["users2"]
        );
    }
    assert!(tables(Postgres, "WITH Users AS (SELECT 1) SELECT * FROM users").is_empty());
    assert_eq!(
        tables(Postgres, "WITH \"Users\" AS (SELECT 1) SELECT * FROM users"),
        ["users"]
    );
    assert_eq!(
        tables(Postgres, "WITH users AS (SELECT 1) SELECT * FROM \"Users\""),
        ["Users"]
    );
}
