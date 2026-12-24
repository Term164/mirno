//! The PostgreSQL driver against the fixture servers: connecting, identity, known totals,
//! parameters, limits and errors.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod pg_support;

use common::param;
use mirno_contracts::{Cell, ColumnType, ErrorCode, QueryParam, TableRef, TruncationReason};
use mirno_drivers::{DeniedColumn, ReadScope, Session, SessionRole, TlsPolicy};
use mirno_fixtures::{Login, PRODUCTION_WEEKLY_SIGNUPS};
use pg_support::*;

const TABLES: [&str; 8] = [
    "accounts",
    "activity_samples",
    "audited_settings",
    "events",
    "import_log",
    "ledger_entries",
    "memberships",
    "settings_audit",
];

fn reader(database: &str) -> Login {
    server().readers.get(database).expect("reader").clone()
}

async fn fixture(database: &str) -> Box<dyn Session> {
    open_as(
        database,
        Some("core"),
        &reader(database),
        SessionRole::AgentReader,
    )
    .await
    .expect("connect")
}

fn fixture_scope() -> ReadScope {
    let table = |name: &str| TableRef {
        schema: "core".to_owned(),
        name: name.to_owned(),
    };
    ReadScope {
        tables: Some(TABLES.iter().map(|t| table(t)).collect()),
        denied_columns: vec![DeniedColumn {
            table: Some(table("accounts")),
            column: "recovery_code".to_owned(),
        }],
    }
}

fn scoped(sql: &str) -> mirno_drivers::ReadQuery {
    let mut query = read_query(sql);
    query.scope = fixture_scope();
    query
}

#[tokio::test]
#[ignore = "needs a server"]
async fn known_totals_and_weekly_signups_match_the_published_numbers() {
    let mut session = fixture("lumen_production").await;
    let total = run_query(&mut *session, scoped("SELECT count(*) FROM accounts"))
        .await
        .expect("count");
    assert_eq!(total.rows, [[Cell::int(1041)]]);
    assert_eq!(total.columns[0].column_type, ColumnType::Int);
    for row in PRODUCTION_WEEKLY_SIGNUPS {
        let mut query = scoped(
            "SELECT count(*) FROM accounts WHERE country = $1 AND deleted_at IS NULL AND NOT is_test \
             AND created_at >= $2 AND created_at < $2 + interval '7 days'",
        );
        query.params = vec![
            param("country", ColumnType::Text, Cell::text(row.country)),
            param(
                "start",
                ColumnType::Timestamp,
                Cell::Timestamp {
                    v: format!("{}T00:00:00Z", row.week_start),
                    zoned: true,
                },
            ),
        ];
        let result = run_query(&mut *session, query).await.expect("weekly");
        assert_eq!(
            result.rows[0][0],
            Cell::int(i64::from(row.count)),
            "{} {}",
            row.week_start,
            row.country
        );
    }
    let big = run_query(
        &mut *session,
        scoped("SELECT count(*) FROM activity_samples"),
    )
    .await
    .expect("samples");
    assert_eq!(big.rows[0][0], Cell::int(1_000_000));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn restricted_columns_are_refused_for_the_fixture_reader() {
    let mut session = fixture("lumen_local").await;
    for sql in [
        "SELECT recovery_code FROM accounts",
        "SELECT * FROM accounts",
        "SELECT a FROM accounts a",
        "SELECT count(recovery_code) FROM accounts",
    ] {
        let error = run_query(&mut *session, scoped(sql)).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        assert!(!error.session_lost);
    }
    let ok = run_query(
        &mut *session,
        scoped("SELECT id, email FROM accounts ORDER BY id LIMIT 3"),
    )
    .await
    .expect("allowed columns");
    assert_eq!(ok.rows.len(), 3);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn identity_is_stable_per_database_and_checked() {
    let mut a = fixture("lumen_local").await;
    let mut b = fixture("lumen_local").await;
    let mut other = fixture("lumen_sandbox").await;
    let identity = a.identity().clone();
    assert!(
        identity.fingerprint.starts_with("postgres:"),
        "{identity:?}"
    );
    assert!(identity.fingerprint.ends_with(":primary"));
    assert_eq!(identity.database, "lumen_local");
    assert!(identity.server_version.starts_with("PostgreSQL 1"));
    assert_eq!(b.identity().fingerprint, identity.fingerprint);
    assert_ne!(other.identity().fingerprint, identity.fingerprint);
    for s in [&mut a, &mut b, &mut other] {
        s.verify_identity().await.expect("same server");
    }
    let caps = a.capabilities();
    assert_eq!(caps.safe_reads, mirno_contracts::Capability::Available);
    assert_eq!(caps.introspection, mirno_contracts::Capability::Available);
    assert_eq!(caps.cancellation, mirno_contracts::Capability::Available);
    assert_eq!(caps.explain, mirno_contracts::Capability::Available);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn connection_choices_that_cannot_be_enforced_are_refused_with_a_reason() {
    let login = reader("lumen_local");
    let open = |database: &'static str, schema: Option<&'static str>| {
        let login = login.clone();
        async move { open_as(database, schema, &login, SessionRole::Console).await }
    };
    for schema in [
        "pg_catalog",
        "information_schema",
        "pg_toast",
        "PG_CATALOG",
        "pg_temp_1",
        "pg_toast_temp_3",
    ] {
        let error = open("lumen_local", Some(schema)).await.err().expect(schema);
        assert_eq!(error.code, ErrorCode::ConnectionFailed, "{schema}");
        assert!(
            error.message.contains("system schema"),
            "{schema}: {error:?}"
        );
    }
    for database in ["template0", "template1"] {
        let error = open(database, None).await.err().expect(database);
        assert!(error.message.contains("template"), "{error:?}");
    }
    let error = open("lumen_local", Some("nope"))
        .await
        .err()
        .expect("missing schema");
    assert!(error.message.contains("schema was not found"), "{error:?}");
    let session = open("lumen_local", None)
        .await
        .expect("public is the default");
    assert_eq!(session.identity().database, "lumen_local");
    let mut wrong = login.clone();
    wrong.user = "someone_else".to_owned();
    let error = open_as("lumen_local", None, &wrong, SessionRole::Console)
        .await
        .err()
        .expect("unknown user");
    assert!(!error.message.contains("someone_else"));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn tls_always_verifies() {
    let login = reader("lumen_local");
    let try_endpoint = |mutate: Box<dyn Fn(&mut mirno_drivers::ServerEndpoint)>| {
        let login = login.clone();
        async move {
            let mut endpoint = endpoint("lumen_local", Some("core"), &login);
            mutate(&mut endpoint);
            mirno_drivers::connect(
                &mirno_drivers::Endpoint::Postgres(endpoint),
                &credentials(&login),
                SessionRole::Console,
            )
            .await
        }
    };
    let good = try_endpoint(Box::new(|_| {})).await;
    assert!(good.is_ok(), "{:?}", good.err());
    let other_ca = servers().other_ca_file.clone();
    let error = try_endpoint(Box::new(move |e| {
        e.tls = TlsPolicy::Verify {
            ca_file: Some(other_ca.clone()),
        };
    }))
    .await
    .err()
    .expect("a certificate from another authority is refused");
    assert!(error.message.contains("not trusted"), "{error:?}");
    let error = try_endpoint(Box::new(|e| e.host = "127.0.0.1".to_owned()))
        .await
        .err()
        .expect("the certificate names localhost only");
    assert!(error.message.contains("another name"), "{error:?}");
    let error = try_endpoint(Box::new(|e| e.tls = TlsPolicy::Verify { ca_file: None }))
        .await
        .err()
        .expect("unknown authority");
    assert!(error.message.contains("not trusted"), "{error:?}");
}

#[tokio::test]
#[ignore = "needs a server"]
async fn limits_truncation_and_batches_behave_like_the_other_engines() {
    let mut session = fixture("lumen_local").await;
    let mut query = read_query("SELECT g FROM generate_series(1, 5000) g");
    query.max_rows = 1000;
    query.batch_rows = 256;
    let result = run_query(&mut *session, query).await.expect("rows");
    assert_eq!(result.rows.len(), 1000);
    assert_eq!(result.stats.rows, 1000);
    assert_eq!(result.stats.truncated, Some(TruncationReason::RowLimit));
    assert_eq!(
        result.batches.iter().map(Vec::len).collect::<Vec<_>>(),
        [256, 256, 256, 232]
    );
    let mut query = read_query("SELECT g FROM generate_series(1, 1000) g");
    query.max_rows = 1000;
    let result = run_query(&mut *session, query).await.expect("rows");
    assert_eq!(result.rows.len(), 1000);
    assert_eq!(result.stats.truncated, None);
    let mut query = read_query("SELECT repeat('x', 1000) FROM generate_series(1, 100)");
    query.max_bytes = 10 * (1000 + 16 + 16);
    query.batch_bytes = usize::MAX;
    let result = run_query(&mut *session, query).await.expect("rows");
    assert_eq!(result.stats.truncated, Some(TruncationReason::ByteLimit));
    assert!(
        (9..=10).contains(&result.rows.len()),
        "{}",
        result.rows.len()
    );
    let mut query = read_query("SELECT repeat('x', 1000) FROM generate_series(1, 20)");
    query.batch_rows = 256;
    query.batch_bytes = 3 * 1100;
    let result = run_query(&mut *session, query).await.expect("rows");
    assert_eq!(result.rows.len(), 20);
    assert!(result.batches.len() >= 6);
    let mut query = read_query("SELECT repeat('é', 10000)");
    query.cell_preview_bytes = 1001;
    let result = run_query(&mut *session, query).await.expect("rows");
    match &result.rows[0][0] {
        Cell::Text {
            v,
            truncated,
            bytes,
        } => {
            assert!(*truncated);
            assert_eq!(*bytes, 20_000);
            assert!(v.len() <= 1001 && v.chars().all(|c| c == 'é'));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(result.long, [(0, 0, "é".repeat(10_000))]);
    // A container is written anew for its whole text, and JSON keeps its own.
    let mut query = read_query(
        "SELECT array_fill('ab'::text, ARRAY[2000]), \
         jsonb_build_object('a', repeat('x', 5000)), 1",
    );
    query.cell_preview_bytes = 100;
    let result = run_query(&mut *session, query).await.expect("rows");
    let list = format!("{{{}}}", vec!["ab"; 2000].join(","));
    let json = format!("{{\"a\": \"{}\"}}", "x".repeat(5000));
    assert_eq!(result.long, [(0, 0, list), (0, 1, json)]);
    let result = run(&mut *session, "SELECT 1 AS one WHERE false")
        .await
        .expect("rows");
    assert!(result.rows.is_empty());
    assert_eq!(result.columns[0].name, "one");
    assert_eq!(result.columns[0].database_type, "integer");
    let result = run(&mut *session, "SELECT repeat('x', 8000000)")
        .await
        .expect("big cell");
    match &result.rows[0][0] {
        Cell::Text {
            truncated, bytes, ..
        } => assert!(*truncated && *bytes == 8_000_000),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_row_beyond_the_driver_bound_ends_the_session_and_says_so() {
    let mut session = fixture("lumen_local").await;
    let error = run(&mut *session, "SELECT repeat('x', 100000000)")
        .await
        .expect_err("too large");
    assert!(error.message.contains("larger than"), "{error:?}");
    assert!(error.session_lost);
    let next = run(&mut *session, "SELECT 1").await.expect_err("closed");
    assert!(next.session_lost);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn parameters_are_bound_as_the_statement_expects() {
    let mut session = fixture("lumen_local").await;
    let ask = |sql: &str, params: Vec<QueryParam>| {
        let mut query = read_query(sql);
        query.params = params;
        query
    };
    let result = run_query(
        &mut *session,
        ask(
            "SELECT $1::numeric + 1, $2::date + 1, $3::text || 'x', $4::boolean, $5::int8",
            vec![
                param(
                    "a",
                    ColumnType::Decimal,
                    Cell::Decimal {
                        v: "12345678901234567890.123456789".to_owned(),
                    },
                ),
                param(
                    "b",
                    ColumnType::Date,
                    Cell::Date {
                        v: "2025-12-31".to_owned(),
                    },
                ),
                param("c", ColumnType::Text, Cell::text("it's")),
                param("d", ColumnType::Bool, Cell::Bool { v: true }),
                param(
                    "e",
                    ColumnType::Int,
                    Cell::Int {
                        v: "9223372036854775807".to_owned(),
                    },
                ),
            ],
        ),
    )
    .await
    .expect("bound");
    assert_eq!(
        result.rows[0],
        [
            Cell::Decimal {
                v: "12345678901234567891.123456789".to_owned()
            },
            Cell::Date {
                v: "2026-01-01".to_owned()
            },
            Cell::text("it'sx"),
            Cell::Bool { v: true },
            Cell::Int {
                v: "9223372036854775807".to_owned()
            },
        ]
    );
    let result = run_query(
        &mut *session,
        ask(
            "SELECT $1::int IS NULL",
            vec![param("n", ColumnType::Int, Cell::Null)],
        ),
    )
    .await
    .expect("null");
    assert_eq!(result.rows[0][0], Cell::Bool { v: true });
    let error = run_query(
        &mut *session,
        ask(
            "SELECT $1::int",
            vec![param(
                "n",
                ColumnType::Text,
                Cell::text("SENTINEL-NOT-A-NUMBER"),
            )],
        ),
    )
    .await
    .expect_err("not a number");
    assert!(!format!("{error:?}").contains("SENTINEL"), "{error:?}");
    let error = run_query(
        &mut *session,
        ask(
            "SELECT $1::int",
            vec![QueryParam {
                label: "n".to_owned(),
                param_type: ColumnType::Int,
                value: None,
            }],
        ),
    )
    .await
    .expect_err("unfilled");
    assert_eq!(error.code, ErrorCode::MissingBinding);
    let error = run_query(
        &mut *session,
        ask("SELECT 1", vec![param("n", ColumnType::Int, Cell::int(1))]),
    )
    .await
    .expect_err("surplus");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    let error = run_query(
        &mut *session,
        ask(
            "SELECT $1::int, $2::int",
            vec![param("n", ColumnType::Int, Cell::int(1))],
        ),
    )
    .await
    .expect_err("missing");
    assert_eq!(error.code, ErrorCode::MissingBinding);
    let error = run_query(
        &mut *session,
        ask(
            "SELECT $1::bytea",
            vec![param("b", ColumnType::Bytes, Cell::Bytes { size: 3 })],
        ),
    )
    .await
    .expect_err("bytes have no value");
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn statements_that_return_nothing_and_errors_that_echo_nothing() {
    let mut session = fixture("lumen_local").await;
    for sql in [
        "SELECT",
        "DO $$ BEGIN END $$",
        "SET work_mem = '1MB'",
        "CREATE TABLE core.x (a int)",
    ] {
        let error = run(&mut *session, sql).await.expect_err(sql);
        assert!(
            matches!(
                error.code,
                ErrorCode::SqlNotReadOnly | ErrorCode::DatabaseError | ErrorCode::PermissionDenied
            ),
            "{sql}: {error:?}"
        );
        assert!(!error.session_lost, "{sql}");
    }
    let user = reader("lumen_local").user;
    for sql in [
        "SELEC 1",
        "SELECT 'SENTINEL-VALUE'::int",
        "SELECT 1/0",
        "SELECT * FROM core.no_such_table_sentinel",
        "SELECT no_such_column_sentinel FROM core.accounts",
        "SELECT 1; SELECT 2",
    ] {
        let error = run(&mut *session, sql).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::DatabaseError, "{sql}: {error:?}");
        let shown = format!("{error:?} {error}");
        for secret in [
            "SENTINEL",
            "sentinel",
            user.as_str(),
            "localhost",
            "lumen_local",
        ] {
            assert!(!shown.contains(secret), "{sql}: {shown}");
        }
        assert!(
            !error.message.is_empty() && error.message.ends_with('.'),
            "{sql}: {error:?}"
        );
        assert!(!error.session_lost);
    }
    let error = run(&mut *session, "SELEC 1").await.expect_err("syntax");
    assert!(error.message.contains("character 1"), "{error:?}");
    assert_eq!(scalar(&mut *session, "SELECT 2").await, Cell::int(2));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn no_secret_shows_in_any_error_or_debug_output() {
    let login = reader("lumen_local");
    let mut wrong = login.clone();
    wrong.password = "SENTINEL-PASSWORD-VALUE".to_owned();
    let mut shown = Vec::new();
    for (database, who) in [("lumen_local", &wrong), ("no_such_database", &login)] {
        let error = open_as(database, Some("core"), who, SessionRole::AgentReader)
            .await
            .err()
            .expect("refused");
        shown.push(format!("{error:?} {error}"));
    }
    let session = fixture("lumen_local").await;
    shown.push(format!(
        "{:?} {:?}",
        session.identity(),
        session.capabilities()
    ));
    shown.push(format!("{:?}", credentials(&wrong)));
    shown.push(format!("{:?}", endpoint("lumen_local", None, &wrong)));
    for text in shown {
        assert!(!text.contains("SENTINEL"), "{text}");
        assert!(!text.contains(&login.password), "{text}");
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn numbers_that_are_short_on_the_wire_and_long_as_text_stay_within_the_limits() {
    let mut session = fixture("lumen_local").await;
    let mut query = read_query("SELECT '1e131071'::numeric FROM generate_series(1, 5000)");
    query.max_rows = 5000;
    query.cell_preview_bytes = 4096;
    query.max_bytes = 20 * (4096 + 64);
    let result = run_query(&mut *session, query).await.expect("rows");
    assert_eq!(result.stats.truncated, Some(TruncationReason::ByteLimit));
    assert!(
        (20..=21).contains(&result.rows.len()),
        "{}",
        result.rows.len()
    );
    let Cell::Text {
        v,
        truncated,
        bytes,
    } = &result.rows[0][0]
    else {
        panic!("{:?}", result.rows[0][0]);
    };
    assert_eq!((v.len(), *truncated, *bytes), (4096, true, 131_072));
}
