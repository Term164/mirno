//! Regressions for the second independent review of the MySQL driver: tables that take no lock,
//! errors that depend on names outside the scope, the roles a judgement relies on, generated
//! column expressions, and the way a zoned timestamp is bound.
//!
//! The rule behind them: what is missing from a list proves nothing unless the list is certain to
//! be complete.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::{read_query, run_query};
use mirno_contracts::{Cell, ColumnType, ErrorCode, QueryParam, TableRef};
use mirno_drivers::{DeniedColumn, DriverError, ReadScope, Session, SessionRole};
use my_support::Scratch;
use mysql_async::prelude::Queryable;

fn table(scratch: &Scratch, name: &str) -> TableRef {
    TableRef {
        schema: scratch.database.clone(),
        name: name.to_owned(),
    }
}

fn scope(scratch: &Scratch, tables: &[&str], denied: &[(&str, &str)]) -> ReadScope {
    ReadScope {
        tables: Some(tables.iter().map(|t| table(scratch, t)).collect()),
        denied_columns: denied
            .iter()
            .map(|(t, c)| DeniedColumn {
                table: Some(table(scratch, t)),
                column: (*c).to_owned(),
            })
            .collect(),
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

// ---- 2. Tables that take no lock -------------------------------------------------------------

/// The tables of the information schema that leave no metadata lock when a statement reads them,
/// found on the server itself. The list is not written down anywhere, so a server that has more
/// of them is tested too.
async fn lock_free_tables() -> Vec<String> {
    let mut admin = my_support::admin().await;
    let names: Vec<String> = admin
        .query(
            "SELECT TABLE_NAME FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = 'information_schema' ORDER BY TABLE_NAME",
        )
        .await
        .expect("table names");
    let mut free = Vec::new();
    for name in names {
        admin.query_drop("START TRANSACTION").await.expect("begin");
        let read = admin
            .query_drop(format!(
                "DO (SELECT COUNT(*) FROM information_schema.`{name}`)"
            ))
            .await;
        if read.is_ok() {
            let held: Vec<String> = admin
                .query(format!(
                    "SELECT OBJECT_NAME FROM performance_schema.metadata_locks \
                     WHERE OWNER_THREAD_ID = PS_THREAD_ID(CONNECTION_ID()) \
                     AND OBJECT_TYPE = 'TABLE' AND OBJECT_SCHEMA = 'information_schema' \
                     AND OBJECT_NAME = '{name}'"
                ))
                .await
                .expect("locks");
            if held.is_empty() {
                free.push(name);
            }
        }
        admin.query_drop("ROLLBACK").await.expect("rollback");
    }
    admin.disconnect().await.expect("disconnect");
    free
}

const SCHEMA: &str = "CREATE TABLE pub (id INT PRIMARY KEY, label VARCHAR(10), n INT);;\
    CREATE TABLE extra (id INT PRIMARY KEY, secret VARCHAR(10));;\
    CREATE VIEW v_pub AS SELECT id, label FROM pub;;\
    CREATE VIEW v_process AS SELECT ID, INFO FROM information_schema.PROCESSLIST;;\
    INSERT INTO pub VALUES (1, 'one', 10), (2, 'two', 20);;\
    INSERT INTO extra VALUES (1, 'S-1')";

async fn with_schema() -> Scratch {
    Scratch::with(SCHEMA).await
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_table_without_a_lock_is_refused_in_every_place_an_expression_can_hold_one() {
    let free = lock_free_tables().await;
    assert!(
        free.len() >= 30,
        "the server should have many such tables: {free:?}"
    );
    for known in [
        "PROCESSLIST",
        "PLUGINS",
        "USER_PRIVILEGES",
        "OPTIMIZER_TRACE",
    ] {
        assert!(free.iter().any(|t| t == known), "{known} in {free:?}");
    }
    let scratch = with_schema().await;
    let mut session = scratch.agent().await;
    let open = ReadScope::default();
    let listed = scope(&scratch, &["pub", "v_pub"], &[]);
    // The aliases are names of tables that are in scope: the plan shows the alias, never the
    // table behind it.
    let shapes = [
        "SELECT (SELECT COUNT(*) FROM information_schema.{X}) AS c",
        "SELECT (SELECT COUNT(*) FROM information_schema.{X} AS pub) AS c",
        "SELECT * FROM (SELECT COUNT(*) AS c FROM information_schema.{X} AS q) AS d",
        "SELECT id FROM pub WHERE EXISTS (SELECT 1 FROM information_schema.{X} AS pub)",
        "SELECT 1 WHERE EXISTS (SELECT 1 FROM information_schema.{X} AS v_pub)",
        "SELECT 1 FROM pub WHERE id IN (SELECT 1 FROM information_schema.{X})",
        "WITH c AS (SELECT COUNT(*) AS n FROM information_schema.{X}) SELECT * FROM c",
        "SELECT id FROM pub UNION ALL SELECT COUNT(*) FROM information_schema.{X}",
        "SELECT IF(1 = 0, (SELECT COUNT(*) FROM information_schema.{X}), 2)",
        "SELECT COUNT(*) FROM information_schema.{X}",
    ];
    let mut let_through = Vec::new();
    for name in &free {
        for shape in shapes {
            let sql = shape.replace("{X}", name);
            for scope in [&open, &listed] {
                if let Ok(rows) = go(session.as_mut(), &sql, scope).await {
                    let_through.push(format!("{sql}: {} row(s)", rows.len()));
                }
            }
        }
    }
    assert!(
        let_through.is_empty(),
        "{} statement(s) read a table that takes no lock: {:#?}",
        let_through.len(),
        &let_through[..let_through.len().min(12)]
    );
    // The repro of the review, and a view that hides the table in its definition.
    for sql in [
        "SELECT (SELECT GROUP_CONCAT(INFO) FROM information_schema.PROCESSLIST)",
        "SELECT * FROM (SELECT GROUP_CONCAT(INFO) AS g FROM information_schema.PROCESSLIST AS p) AS d",
        "SELECT COUNT(*) FROM v_process",
    ] {
        let error = go(session.as_mut(), sql, &open).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
        assert!(
            error.message.contains("could not check the plan"),
            "{sql}: {}",
            error.message
        );
    }
    drop(session);
    scratch.cleanup().await;
}

/// The server evaluates constant subqueries while it plans. A statement that makes planning fail
/// for one content of a table without a lock, and not for another, must get one answer for both.
#[tokio::test]
#[ignore = "needs a server"]
async fn a_plan_that_fails_and_a_plan_that_is_refused_get_the_same_answer() {
    let scratch = with_schema().await;
    let mut session = scratch.agent().await;
    let listed = scope(&scratch, &["pub"], &[]);
    let mut answers = Vec::new();
    for fails_when in ["> 0", "< 0"] {
        let sql = format!(
            "SELECT id FROM pub WHERE id = (SELECT EXP(IF(COUNT(*) {fails_when}, 9999, 0)) \
             FROM information_schema.PLUGINS)"
        );
        let error = go(session.as_mut(), &sql, &listed).await.expect_err(&sql);
        answers.push((error.code, error.message, error.session_lost));
    }
    assert_eq!(answers[0], answers[1]);
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn ordinary_statements_are_not_refused_by_the_check_for_tables_without_a_lock() {
    let scratch = with_schema().await;
    let mut session = scratch.agent().await;
    let scope = scope(&scratch, &["pub", "v_pub"], &[]);
    for sql in [
        "SELECT * FROM pub",
        "SELECT * FROM pub WHERE id = 1",
        "SELECT p.id FROM pub p JOIN pub q ON q.id = p.id",
        "SELECT id FROM pub WHERE id IN (SELECT id FROM pub)",
        "SELECT id FROM pub WHERE id NOT IN (SELECT id FROM pub WHERE n > 15)",
        "SELECT id FROM pub WHERE EXISTS (SELECT 1 FROM pub x WHERE x.id = pub.id)",
        "SELECT label FROM pub UNION SELECT label FROM pub",
        "SELECT label FROM pub UNION ALL SELECT label FROM pub",
        "SELECT * FROM (SELECT id FROM pub) d",
        "SELECT * FROM (SELECT COUNT(*) AS c FROM pub) d",
        "WITH c AS (SELECT id FROM pub) SELECT * FROM c JOIN c c2 ON c.id = c2.id",
        "WITH RECURSIVE c(n) AS (SELECT 1 UNION ALL SELECT n + 1 FROM c WHERE n < 3) SELECT * FROM c",
        "SELECT * FROM v_pub",
        "SELECT 1",
        "SELECT 1 FROM DUAL WHERE 1 = 0",
        "SELECT MAX(id) FROM pub",
        "SELECT COUNT(*) FROM pub",
        "SELECT (SELECT MAX(id) FROM pub) + 1",
        "SELECT * FROM pub WHERE id = (SELECT MAX(id) FROM pub)",
        "SELECT * FROM pub WHERE n > ALL (SELECT n FROM pub WHERE id = 1)",
        "SELECT * FROM pub LEFT JOIN pub p2 ON p2.id = pub.id + 1 WHERE p2.id IS NULL",
        "SELECT * FROM pub WHERE id IN (SELECT MAX(id) FROM pub GROUP BY n)",
        "SELECT * FROM (SELECT id FROM pub WHERE id = 99) d",
        "SELECT b, COUNT(*) FROM (SELECT n > 10 AS b FROM pub) d GROUP BY b WITH ROLLUP",
        "SELECT id, SUM(n) OVER (PARTITION BY label) FROM pub",
        "SELECT * FROM JSON_TABLE('[1,2]', '$[*]' COLUMNS (x INT PATH '$')) j",
        "SELECT * FROM pub JOIN LATERAL (SELECT n FROM pub q WHERE q.id = pub.id) l ON TRUE",
        "SELECT * FROM pub ORDER BY RAND() LIMIT 1",
        "VALUES ROW(1, 2), ROW(3, 4)",
        "TABLE pub",
    ] {
        let result = go(session.as_mut(), sql, &scope).await;
        assert!(result.is_ok(), "{sql}: {result:?}");
    }
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn explain_names_aliases_and_only_engine_tables_carry_statistics() {
    // What the check relies on, read from the server: the plan names the alias and not the table,
    // a merged view shows the table behind it, and the tables that take no lock are the ones whose
    // plan node has no storage statistics.
    let scratch = with_schema().await;
    let explain = |sql: String| {
        let scratch = &scratch;
        async move {
            let text = scratch
                .admin_text(&format!("EXPLAIN FORMAT=JSON {sql}"))
                .await[0][0]
                .clone()
                .expect("plan");
            serde_json::from_str::<serde_json::Value>(&text).expect("json")
        }
    };
    fn nodes(value: &serde_json::Value, found: &mut Vec<serde_json::Value>) {
        match value {
            serde_json::Value::Object(map) => {
                if let Some(table) = map.get("table") {
                    found.push(table.clone());
                }
                map.values().for_each(|v| nodes(v, found));
            }
            serde_json::Value::Array(items) => items.iter().for_each(|v| nodes(v, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    nodes(
        &explain("SELECT x.id FROM pub AS x".to_owned()).await,
        &mut found,
    );
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["table_name"], "x");
    found.clear();
    nodes(&explain("SELECT * FROM v_pub".to_owned()).await, &mut found);
    assert_eq!(found[0]["table_name"], "pub");
    found.clear();
    nodes(
        &explain(
            "SELECT * FROM (SELECT COUNT(*) AS c FROM information_schema.PLUGINS AS pub) d"
                .to_owned(),
        )
        .await,
        &mut found,
    );
    let plugins = found
        .iter()
        .find(|n| n["table_name"] == "pub")
        .expect("alias of the system table");
    assert!(plugins.get("rows_examined_per_scan").is_none(), "{plugins}");
    assert!(plugins.get("cost_info").is_none(), "{plugins}");
    found.clear();
    nodes(&explain("SELECT * FROM pub".to_owned()).await, &mut found);
    assert!(found[0].get("rows_examined_per_scan").is_some());
    assert!(found[0].get("cost_info").is_some());
    scratch.cleanup().await;
}

// ---- 4. Errors of a statement that is not yet judged ------------------------------------------

#[tokio::test]
#[ignore = "needs a server"]
async fn guessing_a_column_of_a_table_outside_the_scope_gets_one_answer() {
    let scratch = with_schema().await;
    let mut session = scratch.agent().await;
    let listed = scope(&scratch, &["pub"], &[]);
    // Preparing a statement that fails holds no lock, so nothing has judged its tables yet. Every
    // guess gets the same fixed answer: a column of a table outside the scope, a column of a table
    // inside it, and a table that is not there at all.
    let fixed = "The statement could not be completed.";
    for guess in [
        "SELECT nope FROM extra",
        "SELECT extra.nope FROM extra",
        "SELECT id FROM extra WHERE nope = 1",
        "SELECT id FROM extra ORDER BY nope",
        "SELECT id FROM pub JOIN extra ON extra.nope = pub.id",
        "SELECT pub.id, extra.id FROM pub JOIN extra USING (nope)",
        "SELECT nope FROM pub",
        "SELECT id FROM nosuchtable",
    ] {
        let error = go(session.as_mut(), guess, &listed).await.expect_err(guess);
        assert_eq!(error.code, ErrorCode::DatabaseError, "{guess}: {error:?}");
        assert_eq!(error.message, fixed, "{guess}");
    }
    // A statement that does prepare is judged, and a table outside the scope is refused.
    let refused = go(session.as_mut(), "SELECT secret FROM extra", &listed)
        .await
        .expect_err("outside the scope");
    assert_eq!(refused.code, ErrorCode::PermissionDenied, "{refused:?}");
    let syntax = go(session.as_mut(), "SELEC 1", &listed)
        .await
        .expect_err("syntax");
    assert!(syntax.message.contains("syntax"), "{}", syntax.message);
    drop(session);
    // The person's own console keeps the real message.
    let mut console = scratch.open(SessionRole::Console).await.expect("console");
    let error = go(
        console.as_mut(),
        "SELECT id FROM nosuchtable",
        &ReadScope::default(),
    )
    .await
    .expect_err("missing");
    assert!(error.message.contains("nosuchtable"), "{}", error.message);
    drop(console);
    scratch.cleanup().await;
}

// ---- 5. Roles of the statement's own connection -----------------------------------------------

#[tokio::test]
#[ignore = "needs a server"]
async fn the_roles_that_count_are_those_of_the_connection_that_ran_the_statement() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE t (id INT PRIMARY KEY, ssn VARCHAR(20), \
             g VARCHAR(20) AS (ssn) VIRTUAL);;\
             INSERT INTO t (id, ssn) VALUES (1, 'S-1')",
        )
        .await;
    for grant in [
        "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
        "GRANT SELECT (id) ON `{db}`.t TO '{user}'@'%'",
        "CREATE ROLE '{user}_r'",
        "GRANT SELECT (id, g) ON `{db}`.t TO '{user}_r'",
        "GRANT '{user}_r' TO '{user}'@'%'",
        "SET DEFAULT ROLE '{user}_r' TO '{user}'@'%'",
    ] {
        scratch.grant(grant).await;
    }
    let mut session = scratch.agent().await;
    // The default role is taken away after the session opened. A connection opened now has no
    // active role, and a judgement made with its roles would not see what the statement saw.
    scratch.grant("SET DEFAULT ROLE NONE TO '{user}'@'%'").await;
    let ids = scratch
        .admin_text(
            "SELECT ID FROM information_schema.PROCESSLIST WHERE USER = '{user}' ORDER BY ID",
        )
        .await;
    assert_eq!(ids.len(), 2, "{ids:?}");
    let control = ids[1][0].clone().expect("id");
    scratch.grant(&format!("KILL CONNECTION {control}")).await;
    let denied = scope(&scratch, &["t"], &[("t", "ssn")]);
    let error = go(session.as_mut(), "SELECT g FROM t", &denied)
        .await
        .expect_err("g is computed from ssn");
    assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
    assert!(
        error.message.contains("generated column"),
        "the judgement should know the active role: {}",
        error.message
    );
    drop(session);
    scratch.cleanup().await;
}

// ---- 7. What the information schema prints for generated columns ------------------------------

#[tokio::test]
#[ignore = "needs a server"]
async fn generated_expressions_are_printed_escaped_and_their_mentions_are_still_found() {
    let scratch = Scratch::bare().await;
    scratch
        .admin_script(
            "CREATE TABLE t (id INT PRIMARY KEY, a VARCHAR(10), `we``ird` INT, ssn VARCHAR(20), \
             q1 VARCHAR(40) AS (CONCAT(a, 'it''s', ssn)) VIRTUAL, \
             q2 VARCHAR(40) AS (CONCAT(a, 'x\\\\', ssn)) VIRTUAL, \
             q3 VARCHAR(40) AS (CONCAT(a, '`', ssn)) VIRTUAL, \
             q4 VARCHAR(40) AS (CONCAT(a, _utf8mb4'y', ssn)) VIRTUAL, \
             q5 VARCHAR(40) AS (CONCAT(a, \"z\", ssn)) VIRTUAL, \
             q6 VARCHAR(40) AS (CONCAT(a, '--', `we``ird`, ssn)) VIRTUAL);;\
             INSERT INTO t (id, a, ssn) VALUES (1, 'a', 'S-1')",
        )
        .await;
    scratch
        .grant("GRANT SELECT (id, a, q1, q2, q3, q4, q5, q6) ON `{db}`.t TO '{user}'@'%'")
        .await;
    scratch
        .grant("GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'")
        .await;
    // The delimiters of a literal come out as backslash and quote, because the whole expression
    // is printed as an escaped string.
    let printed = scratch
        .admin_text(
            "SELECT GENERATION_EXPRESSION FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = '{db}' AND COLUMN_NAME = 'q1'",
        )
        .await;
    let expression = printed[0][0].clone().expect("expression");
    assert!(expression.contains("\\'it\\\\\\'s\\'"), "{expression}");
    let mut session = scratch.agent().await;
    let denied = scope(&scratch, &["t"], &[("t", "ssn")]);
    for column in ["q1", "q2", "q3", "q4", "q5", "q6"] {
        let error = go(
            session.as_mut(),
            &format!("SELECT {column} FROM t"),
            &denied,
        )
        .await
        .expect_err(column);
        assert_eq!(
            error.code,
            ErrorCode::PermissionDenied,
            "{column}: {error:?}"
        );
    }
    drop(session);
    scratch.cleanup().await;
}

// ---- 8. Binding a zoned timestamp -------------------------------------------------------------

fn param(cell: Cell) -> QueryParam {
    QueryParam {
        label: "p".to_owned(),
        param_type: ColumnType::Unknown,
        value: Some(cell),
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_zoned_timestamp_is_bound_as_the_same_instant_in_utc() {
    let scratch = Scratch::with(
        "CREATE TABLE ev (id INT PRIMARY KEY, at TIMESTAMP(3) NULL, plain DATETIME(3));;\
         INSERT INTO ev VALUES (1, '2026-12-22 09:00:00.250', '2026-12-22 09:00:00.250'), \
         (2, '2026-12-22 11:00:00', '2026-12-22 11:00:00')",
    )
    .await;
    let mut session = scratch.agent().await;
    for (text, expected) in [
        ("2026-12-22T11:00:00.250+02:00", "1"),
        ("2026-12-22T09:00:00.25Z", "1"),
        ("2026-12-22T06:00:00-05:00", "2"),
    ] {
        for column in ["at", "plain"] {
            let mut query = read_query(&format!("SELECT id FROM ev WHERE {column} = ?"));
            query.params = vec![param(Cell::Timestamp {
                v: text.to_owned(),
                zoned: true,
            })];
            let rows = run_query(session.as_mut(), query).await.expect(text).rows;
            assert_eq!(
                rows,
                vec![vec![Cell::Int {
                    v: expected.to_owned()
                }]],
                "{text} {column}"
            );
        }
    }
    let mut query = read_query("SELECT id FROM ev WHERE at = ?");
    query.params = vec![param(Cell::Timestamp {
        v: "not a time".to_owned(),
        zoned: true,
    })];
    let error = run_query(session.as_mut(), query)
        .await
        .expect_err("not a time");
    assert_eq!(error.code, ErrorCode::InvalidRequest, "{error:?}");
    drop(session);
    scratch.cleanup().await;
}
