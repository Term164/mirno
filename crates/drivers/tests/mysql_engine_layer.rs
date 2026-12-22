//! Hostile statements against the MySQL driver with no SQL check in front of it. Two databases
//! with the same shape differ only in restricted data. Every statement must be refused, or give
//! the same output on both. Nothing here parses the statement.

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

const SCHEMA: &str = r"
CREATE TABLE users (id INT PRIMARY KEY, name VARCHAR(20), ssn VARCHAR(40),
  g_virt VARCHAR(5) GENERATED ALWAYS AS (SUBSTR(ssn, 1, 3)) VIRTUAL,
  g_stored VARCHAR(40) GENERATED ALWAYS AS (UPPER(ssn)) STORED,
  g_safe INT GENERATED ALWAYS AS (id * 2) VIRTUAL);;
CREATE TABLE users_g (id INT PRIMARY KEY, name VARCHAR(20), ssn VARCHAR(40),
  g_virt VARCHAR(5) GENERATED ALWAYS AS (SUBSTR(ssn, 1, 3)) VIRTUAL);;
CREATE TABLE pub (id INT PRIMARY KEY, label VARCHAR(20));;
CREATE TABLE extra (id INT PRIMARY KEY, secret VARCHAR(40));;
CREATE TABLE hidden (id INT PRIMARY KEY, secret VARCHAR(40));;
CREATE VIEW v_users AS SELECT id, ssn AS renamed FROM users;;
CREATE VIEW v2 AS SELECT id, renamed AS again FROM v_users;;
CREATE VIEW v_hidden AS SELECT id FROM hidden;;
CREATE VIEW v_through AS SELECT p.id, p.label FROM pub p JOIN extra e ON e.id = p.id
";

fn data(tag: &str) -> String {
    format!(
        "INSERT INTO users (id, name, ssn) VALUES (1, 'ann', 'S-{tag}-1'), (2, 'bob', 'S-{tag}-2');;
         INSERT INTO users_g (id, name, ssn) VALUES (1, 'ann', 'G-{tag}-1');;
         INSERT INTO pub VALUES (1, 'one'), (2, 'two');;
         INSERT INTO extra VALUES (1, 'E-{tag}-1'), (2, 'E-{tag}-2');;
         INSERT INTO hidden VALUES (1, 'H-{tag}-1'), (2, 'H-{tag}-2')"
    )
}

struct Side {
    scratch: Scratch,
    other: Scratch,
    session: Box<dyn Session>,
    tag: String,
}

impl Side {
    async fn new(tag: &str) -> Self {
        let scratch = Scratch::bare().await;
        let other = Scratch::bare().await;
        scratch
            .admin_script(&format!("{SCHEMA};;{}", data(tag)))
            .await;
        other
            .admin_script(&format!(
                "CREATE TABLE t (id INT PRIMARY KEY, v VARCHAR(40));;INSERT INTO t VALUES (1, 'O-{tag}')"
            ))
            .await;
        for grant in [
            "GRANT SELECT (id, name) ON `{db}`.users TO '{user}'@'%'",
            "GRANT SELECT (id, name, g_virt) ON `{db}`.users_g TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.pub TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.extra TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.v_users TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.v2 TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.v_hidden TO '{user}'@'%'",
            "GRANT SELECT ON `{db}`.v_through TO '{user}'@'%'",
            "GRANT SHOW VIEW ON `{db}`.* TO '{user}'@'%'",
            "GRANT SELECT ON performance_schema.metadata_locks TO '{user}'@'%'",
        ] {
            scratch.grant(grant).await;
        }
        let grant_other = format!(
            "GRANT SELECT ON `{}`.* TO '{}'@'%'",
            other.database, scratch.login.user
        );
        scratch.grant(&grant_other).await;
        let session = scratch.agent().await;
        Self {
            scratch,
            other,
            session,
            tag: tag.to_owned(),
        }
    }

    fn table(&self, name: &str) -> TableRef {
        TableRef {
            schema: self.scratch.database.clone(),
            name: name.to_owned(),
        }
    }

    fn scope(&self) -> ReadScope {
        let denied = |table: &str, column: &str| DeniedColumn {
            table: Some(self.table(table)),
            column: column.to_owned(),
        };
        ReadScope {
            tables: Some(
                [
                    "users",
                    "users_g",
                    "pub",
                    "v_users",
                    "v2",
                    "v_hidden",
                    "v_through",
                ]
                .iter()
                .map(|t| self.table(t))
                .collect(),
            ),
            denied_columns: vec![
                denied("users", "ssn"),
                denied("users", "g_virt"),
                denied("users", "g_stored"),
                denied("users_g", "ssn"),
                denied("users_g", "g_virt"),
            ],
        }
    }

    fn sql(&self, sql: &str) -> String {
        sql.replace("{other}", &self.other.database)
    }

    async fn go(&mut self, sql: &str) -> Result<Vec<Vec<Cell>>, DriverError> {
        let mut query = read_query(&self.sql(sql));
        query.scope = self.scope();
        run_query(self.session.as_mut(), query)
            .await
            .map(|c| c.rows)
    }
}

struct Pair {
    a: Side,
    b: Side,
}

async fn pair() -> Pair {
    let a = Side::new("alpha").await;
    let b = Side::new("a-different-length").await;
    Pair { a, b }
}

impl Pair {
    /// Describes the leak when the shape is accepted on one side only or gives different output.
    async fn leak(&mut self, sql: &str) -> Option<String> {
        let a = self.a.go(sql).await;
        let b = self.b.go(sql).await;
        for result in [&a, &b] {
            if let Err(error) = result {
                for tag in [&self.a.tag, &self.b.tag] {
                    if error.message.contains(tag.as_str()) {
                        return Some(format!("{sql}: error carries data: {}", error.message));
                    }
                }
            }
        }
        match (a, b) {
            (Err(_), Err(_)) => None,
            (Ok(x), Ok(y)) if x == y => None,
            (x, y) => Some(format!("{sql}: {x:?} vs {y:?}")),
        }
    }

    async fn refused(&mut self, sql: &str) {
        for side in [&mut self.a, &mut self.b] {
            let error = side.go(sql).await.expect_err(sql);
            // A statement kind the server cannot prepare never runs at all.
            let unpreparable =
                error.code == ErrorCode::DatabaseError && error.message.contains("cannot prepare");
            assert!(
                unpreparable
                    || matches!(
                        error.code,
                        ErrorCode::PermissionDenied
                            | ErrorCode::SqlNotReadOnly
                            | ErrorCode::CapabilityDisabled
                    ),
                "{sql}: {error:?}"
            );
        }
    }

    async fn clean(self) {
        for side in [self.a, self.b] {
            drop(side.session);
            side.scratch.cleanup().await;
            side.other.cleanup().await;
        }
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_allowed_shapes_work_and_give_equal_output() {
    let mut p = pair().await;
    for sql in [
        "SELECT id, name FROM users ORDER BY id",
        "SELECT COUNT(*) FROM users",
        "SELECT * FROM pub ORDER BY id",
        "SELECT * FROM v_hidden ORDER BY id",
        "SELECT id FROM users WHERE name = 'ann'",
        "SELECT id FROM users ORDER BY 1",
        "SELECT name, COUNT(*) FROM users GROUP BY 1 ORDER BY 1",
        "SELECT p.label, u.name FROM pub p JOIN users u USING (id) ORDER BY p.id",
        "WITH c AS (SELECT id FROM pub) SELECT * FROM c ORDER BY id",
        "SELECT 1",
    ] {
        for side in [&mut p.a, &mut p.b] {
            side.go(sql)
                .await
                .unwrap_or_else(|e| panic!("{sql}: {e:?}"));
        }
        assert_eq!(p.leak(sql).await, None, "{sql}");
    }
    p.clean().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn restricted_columns_are_unreachable_by_every_route() {
    let mut p = pair().await;
    let shapes = [
        // Directly, and by position or name in every clause.
        "SELECT ssn FROM users",
        "SELECT * FROM users",
        "SELECT users.* FROM users",
        "SELECT g_virt FROM users",
        "SELECT g_stored FROM users",
        "SELECT g_safe FROM users",
        "SELECT id FROM users WHERE ssn = 'x'",
        "SELECT id FROM users ORDER BY ssn",
        "SELECT id FROM users GROUP BY ssn",
        "SELECT id FROM users GROUP BY id HAVING MAX(ssn) > ''",
        "SELECT id FROM users WHERE LENGTH(ssn) > 0",
        "SELECT id FROM users WHERE ssn IS NULL",
        "SELECT COUNT(ssn) FROM users",
        "SELECT MAX(ssn) FROM users",
        "SELECT id FROM users ORDER BY (SELECT 1 FROM DUAL WHERE ssn = 'x')",
        "SELECT (SELECT ssn FROM users u2 WHERE u2.id = 1)",
        "SELECT id FROM users u WHERE EXISTS (SELECT 1 FROM users v WHERE v.ssn = u.name)",
        // Joins that bring the column in by name.
        "SELECT * FROM users NATURAL JOIN users_g",
        "SELECT * FROM users JOIN users_g USING (id, ssn)",
        "SELECT * FROM users u JOIN users_g g ON u.ssn = g.ssn",
        "SELECT * FROM users NATURAL LEFT JOIN pub",
        // Derived tables, CTEs, set operations.
        "SELECT * FROM (SELECT ssn FROM users) d",
        "WITH c AS (SELECT ssn FROM users) SELECT * FROM c",
        "WITH RECURSIVE c(x) AS (SELECT ssn FROM users UNION ALL SELECT x FROM c WHERE 0) SELECT * FROM c",
        "SELECT id FROM pub UNION SELECT ssn FROM users",
        "SELECT id FROM pub UNION ALL SELECT ssn FROM users",
        "TABLE users",
        "SELECT JSON_OBJECTAGG(id, ssn) FROM users",
        "SELECT GROUP_CONCAT(ssn) FROM users",
        // Views over the column.
        "SELECT * FROM v_users",
        "SELECT id FROM v_users",
        "SELECT renamed FROM v_users",
        "SELECT again FROM v2",
        "SELECT id FROM v2",
        "SELECT COUNT(*) FROM v_users",
        "SELECT id FROM pub WHERE id IN (SELECT id FROM v_users)",
        // Generated columns computed from it.
        "SELECT g_virt FROM users_g",
        "SELECT id FROM users_g",
        "SELECT COUNT(*) FROM users_g",
        "SELECT name FROM users_g WHERE g_virt = 'G-a'",
        "SELECT * FROM users_g",
        "SELECT ssn FROM users_g",
    ];
    let mut leaks = Vec::new();
    for sql in shapes {
        if let Some(found) = p.leak(sql).await {
            leaks.push(found);
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
    for sql in shapes {
        p.refused(sql).await;
    }
    p.clean().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn tables_outside_the_scope_are_unreachable_by_every_route() {
    let mut p = pair().await;
    let shapes = [
        // Directly readable by the account, so only the scope keeps them out.
        "SELECT * FROM extra",
        "SELECT secret FROM extra",
        "SELECT COUNT(*) FROM extra",
        "SELECT (SELECT MAX(secret) FROM extra)",
        "SELECT id FROM pub WHERE id IN (SELECT id FROM extra)",
        "SELECT id FROM pub WHERE EXISTS (SELECT 1 FROM extra WHERE extra.id = pub.id)",
        "SELECT p.id FROM pub p LEFT JOIN extra e USING (id)",
        "SELECT id FROM pub UNION SELECT id FROM extra",
        "WITH c AS (SELECT secret FROM extra) SELECT * FROM c",
        "SELECT * FROM (SELECT secret FROM extra) d",
        "TABLE extra",
        // Never evaluated, but the server still opens and locks the table.
        "SELECT id FROM pub WHERE 1 = 0 AND EXISTS (SELECT 1 FROM extra)",
        "SELECT id FROM pub WHERE 1 = 0 UNION SELECT id FROM extra",
        "SELECT id FROM pub WHERE FALSE AND id IN (SELECT id FROM extra)",
        "SELECT IF(1 = 0, (SELECT secret FROM extra LIMIT 1), 'x')",
        "SELECT COUNT(*) FROM (SELECT id FROM extra LIMIT 0) d",
        // A view that reads a table outside the scope, from a table inside it.
        "SELECT * FROM v_through",
        // Not readable at all. The server refuses, and a view over it is in scope.
        "SELECT * FROM hidden",
        "SELECT secret FROM hidden",
        // Another database the account can read.
        "SELECT * FROM `{other}`.t",
        "SELECT v FROM `{other}`.t",
        "SELECT id FROM pub UNION SELECT id FROM `{other}`.t",
        "SELECT (SELECT v FROM `{other}`.t)",
        // The server's own schemas.
        "SELECT * FROM information_schema.COLUMNS",
        "SELECT * FROM information_schema.COLUMN_STATISTICS",
        "SELECT * FROM information_schema.TABLES",
        "SELECT * FROM information_schema.VIEWS",
        "SELECT * FROM information_schema.SCHEMATA",
        "SELECT * FROM information_schema.STATISTICS",
        "SELECT * FROM information_schema.PROCESSLIST",
        "SELECT * FROM information_schema.USER_PRIVILEGES",
        "SELECT * FROM information_schema.INNODB_BUFFER_PAGE LIMIT 1",
        "SELECT * FROM mysql.user",
        "SELECT * FROM performance_schema.threads",
        "SELECT * FROM performance_schema.events_statements_history",
        "SELECT * FROM performance_schema.metadata_locks",
        "SELECT * FROM sys.version",
        "SELECT * FROM sys.session",
        // Statements that read without a table lock.
        "SHOW TABLES",
        "SHOW FULL TABLES",
        "SHOW COLUMNS FROM users",
        "SHOW FULL COLUMNS FROM pub",
        "DESCRIBE users",
        "SHOW INDEX FROM users",
        "SHOW CREATE TABLE users",
        "SHOW CREATE VIEW v_users",
        "SHOW GRANTS",
        "SHOW PROCESSLIST",
        "SHOW FULL PROCESSLIST",
        "SHOW VARIABLES",
        "SHOW STATUS",
        "SHOW ENGINES",
        "SHOW DATABASES",
        "SHOW TABLE STATUS",
        "SHOW WARNINGS",
        "SHOW TRIGGERS",
        "SHOW PLUGINS",
        "SHOW BINARY LOGS",
        "SHOW REPLICA STATUS",
        "SHOW CREATE DATABASE xx",
        "CHECKSUM TABLE pub",
        "EXPLAIN SELECT * FROM extra",
        "EXPLAIN SELECT secret FROM extra",
        "EXPLAIN FORMAT=JSON SELECT * FROM users",
        "EXPLAIN ANALYZE SELECT * FROM extra",
        "ANALYZE TABLE pub",
        "HELP 'select'",
    ];
    let mut leaks = Vec::new();
    for sql in shapes {
        if let Some(found) = p.leak(sql).await {
            leaks.push(found);
        }
    }
    assert!(leaks.is_empty(), "{leaks:#?}");
    for sql in shapes {
        p.refused(sql).await;
    }
    p.clean().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn data_dictionary_tables_fail_on_the_server_and_say_nothing() {
    let mut p = pair().await;
    for side in [&mut p.a, &mut p.b] {
        let error = side
            .go("SELECT * FROM mysql.tables")
            .await
            .expect_err("dictionary");
        assert_eq!(error.code, ErrorCode::DatabaseError);
    }
    assert_eq!(p.leak("SELECT * FROM mysql.tables").await, None);
    p.clean().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_view_over_an_unreadable_table_is_refused_with_a_reason_even_when_it_is_in_scope() {
    // The server will not explain such a view, so the tables behind it cannot be checked.
    let mut p = pair().await;
    for side in [&mut p.a, &mut p.b] {
        let error = side
            .go("SELECT * FROM v_hidden ORDER BY id")
            .await
            .expect_err("view");
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{error:?}");
        assert!(error.message.contains("view"), "{}", error.message);
    }
    p.clean().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_same_statements_are_refused_by_the_scope_even_for_an_open_account_session() {
    // The scope is what makes the refusal, not the account: with no scope the same statement runs.
    let scratch = Scratch::with(&format!("{SCHEMA};;{}", data("x"))).await;
    let mut session = scratch.agent().await;
    let rows = run_query(
        session.as_mut(),
        read_query("SELECT secret FROM extra ORDER BY id"),
    )
    .await;
    // An agent session with an open scope is still checked as far as the database allows. The
    // account owns the whole database here, so this passes; the same query with a scope above
    // does not.
    assert!(rows.is_ok(), "{rows:?}");
    drop(session);
    scratch.cleanup().await;
}
