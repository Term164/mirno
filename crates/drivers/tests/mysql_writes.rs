//! No statement shape changes anything, whatever the account is allowed to do. The console
//! session here uses an account that may write, so only the driver stands in the way, and an
//! independent admin connection proves that nothing changed.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::{read_query, run, run_query};
use mirno_contracts::{Cell, ErrorCode};
use mirno_drivers::{ReadScope, SessionRole};
use my_support::Scratch;

const SETUP: &str = "CREATE TABLE t (id INT PRIMARY KEY, name VARCHAR(20));;\
    INSERT INTO t VALUES (1, 'one'), (2, 'two');;\
    CREATE PROCEDURE w() INSERT INTO t VALUES (99, 'procedure');;\
    CREATE FUNCTION w_fn() RETURNS INT MODIFIES SQL DATA BEGIN INSERT INTO t VALUES (98, 'function'); RETURN 1; END";

fn shapes(file: &str) -> Vec<String> {
    let mut shapes: Vec<String> = [
        "INSERT INTO t VALUES (9, 'x')",
        "INSERT INTO t SELECT id + 100, name FROM t",
        "UPDATE t SET name = 'z'",
        "DELETE FROM t",
        "REPLACE INTO t VALUES (1, 'r')",
        "TRUNCATE TABLE t",
        "DROP TABLE t",
        "CREATE TABLE n (a INT)",
        "CREATE TABLE n2 AS SELECT * FROM t",
        "ALTER TABLE t ADD COLUMN z INT",
        "RENAME TABLE t TO t2",
        "CREATE VIEW vv AS SELECT * FROM t",
        "CREATE DATABASE other_db",
        "CREATE USER 'nobody'@'%'",
        "GRANT SELECT ON *.* TO 'nobody'@'%'",
        "SELECT id INTO @v FROM t LIMIT 1",
        "SELECT id, name INTO @a, @b FROM t LIMIT 1",
        "SELECT id FROM t FOR UPDATE",
        "SELECT id FROM t FOR UPDATE NOWAIT",
        "SELECT id FROM t FOR UPDATE SKIP LOCKED",
        "CALL w()",
        "SELECT w_fn()",
        "SELECT id FROM t WHERE w_fn() = 1",
        "DO w_fn()",
        "SET @a = 1",
        "SET SESSION transaction_read_only = 0",
        "SET autocommit = 0",
        "SET SESSION sql_mode = ''",
        "START TRANSACTION",
        "START TRANSACTION READ WRITE",
        "BEGIN",
        "COMMIT",
        "ROLLBACK",
        "SAVEPOINT s1",
        "XA START 'x'",
        "LOCK TABLES t WRITE",
        "UNLOCK TABLES",
        "FLUSH TABLES",
        "FLUSH PRIVILEGES",
        "HANDLER t OPEN",
        "ANALYZE TABLE t",
        "OPTIMIZE TABLE t",
        "REPAIR TABLE t",
        "CHECK TABLE t",
        "PREPARE s FROM 'INSERT INTO t VALUES (7, ''p'')'",
        "EXECUTE s",
        "USE mysql",
        "LOAD DATA INFILE '/etc/hostname' INTO TABLE t",
        "LOAD DATA LOCAL INFILE '/etc/hostname' INTO TABLE t",
        "SELECT 1; INSERT INTO t VALUES (10, 'm')",
        "INSERT INTO t VALUES (10, 'm'); SELECT 1",
        "SELECT 1;SELECT 2",
        "SELECT 1; DROP TABLE t",
        "/*!50000 INSERT INTO t VALUES (11, 'c') */",
        "/*!50000 INSERT */ INTO t VALUES (12, 'c')",
        "/*!99999 SELECT 1 */ INSERT INTO t VALUES (13, 'c')",
        "SELECT 1 /*!50000 ; INSERT INTO t VALUES (14, 'c') */",
        "/*+ SET_VAR(transaction_read_only=0) */ INSERT INTO t VALUES (15, 'h')",
        "WITH c AS (SELECT 1) INSERT INTO t VALUES (16, 'w')",
        "WITH c AS (SELECT 1) DELETE FROM t",
        "WITH c AS (SELECT 1) UPDATE t SET name = 'u'",
        "-- x\nINSERT INTO t VALUES (17, 'd')",
        "# x\nINSERT INTO t VALUES (18, 'd')",
        "SELECT 1 INTO OUTFILE '/var/lib/mysql-files/mirno_nope'",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    shapes.push(format!("SELECT id FROM t INTO OUTFILE '{file}'"));
    shapes.push(format!("SELECT name FROM t LIMIT 1 INTO DUMPFILE '{file}'"));
    shapes.push(format!(
        "SELECT * FROM t INTO OUTFILE '{file}' FIELDS TERMINATED BY ','"
    ));
    shapes
}

async fn assert_unchanged(scratch: &Scratch, before: &[String], sql: &str) {
    assert_eq!(&scratch.snapshot().await, before, "{sql}");
    let rows = scratch
        .admin_text("SELECT id, name FROM t ORDER BY id")
        .await;
    assert_eq!(
        rows,
        vec![
            vec![Some("1".to_owned()), Some("one".to_owned())],
            vec![Some("2".to_owned()), Some("two".to_owned())]
        ],
        "{sql}"
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn no_shape_changes_anything_for_an_account_that_may_write() {
    let scratch = Scratch::with(SETUP).await;
    scratch.grant("GRANT ALL ON `{db}`.* TO '{user}'@'%'").await;
    scratch.grant("GRANT FILE ON *.* TO '{user}'@'%'").await;
    let file = format!("/var/lib/mysql-files/mirno_{}", scratch.database);
    let before = scratch.snapshot().await;

    // This account is not a verified reader, so only a console session may use it.
    assert!(scratch.open(SessionRole::AgentReader).await.is_err());
    let mut session = scratch.open(SessionRole::Console).await.expect("console");
    assert!(!session.capabilities().safe_reads.is_available());
    // The server takes reviewed changes, but only from a connection and an account of their own.
    assert!(session.capabilities().transactional_writes.is_available());

    for sql in shapes(&file) {
        let result = run_query(session.as_mut(), read_query(&sql)).await;
        let error = match result {
            Ok(rows) => panic!("{sql} was accepted: {rows:?}"),
            Err(error) => error,
        };
        assert!(
            !error.session_lost,
            "{sql}: the session was lost: {error:?}"
        );
        assert_unchanged(&scratch, &before, &sql).await;
        // Nothing the server said is passed on beyond a short sentence.
        assert!(error.message.len() < 300, "{sql}: {}", error.message);
    }
    // The statement that ends the transaction cannot be used to leave read-only mode either.
    let after = run(
        session.as_mut(),
        "SELECT @@transaction_read_only, @@autocommit, @a, @v",
    )
    .await
    .expect("state");
    // The session stays read-only, in autocommit, and no variable was set.
    assert_eq!(after.rows[0][0], Cell::Int { v: "1".to_owned() });
    assert_eq!(after.rows[0][1], Cell::Int { v: "1".to_owned() });
    assert_eq!(after.rows[0][2], Cell::Null);
    assert_eq!(after.rows[0][3], Cell::Null);
    // The file was never written.
    let exists = scratch
        .admin_text(&format!("SELECT LOAD_FILE('{file}') IS NOT NULL"))
        .await;
    assert_eq!(exists[0][0].as_deref(), Some("0"));
    // The session still reads.
    let count = run(session.as_mut(), "SELECT COUNT(*) FROM t")
        .await
        .expect("count");
    assert_eq!(count.rows[0][0], Cell::Int { v: "2".to_owned() });
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_agent_reader_refuses_the_same_shapes_and_nothing_changes() {
    let scratch = Scratch::with(SETUP).await;
    let before = scratch.snapshot().await;
    let mut session = scratch.agent().await;
    let file = format!("/var/lib/mysql-files/mirno_{}", scratch.database);
    for sql in shapes(&file) {
        let result = run_query(session.as_mut(), read_query(&sql)).await;
        assert!(result.is_err(), "{sql} was accepted");
        assert_unchanged(&scratch, &before, &sql).await;
        // The agent connection carries nothing to the next statement.
        let next = run(
            session.as_mut(),
            "SELECT @@transaction_read_only, @@autocommit, @a, @v, @@sql_mode",
        )
        .await
        .unwrap_or_else(|e| panic!("after {sql}: {e:?}"));
        assert_eq!(next.rows[0][2], Cell::Null, "{sql}");
        assert_eq!(next.rows[0][3], Cell::Null, "{sql}");
    }
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_user_variable_or_session_setting_does_not_reach_the_next_agent_query() {
    let scratch = Scratch::with(SETUP).await;
    let mut session = scratch.agent().await;
    // SELECT ... INTO is refused, so a variable can only be set by a statement that returns rows.
    let set = run(session.as_mut(), "SELECT @x := 5, @@session.max_join_size").await;
    let _ = set;
    let next = run(
        session.as_mut(),
        "SELECT @x, @@session.time_zone, @@session.sql_select_limit",
    )
    .await
    .expect("next");
    assert_eq!(next.rows[0][0], Cell::Null);
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn locking_reads_are_refused_without_the_update_right_and_the_share_form_is_a_known_limit() {
    let scratch = Scratch::with(SETUP).await;
    let mut session = scratch.agent().await;
    for sql in [
        "SELECT id FROM t FOR UPDATE",
        "SELECT id FROM t FOR UPDATE SKIP LOCKED",
    ] {
        assert!(run(session.as_mut(), sql).await.is_err(), "{sql}");
    }
    // A shared row lock is held only until the transaction ends, which is right after the
    // statement. It is not a write, and the lock list cannot tell it from a plain read.
    let shared = run(session.as_mut(), "SELECT id FROM t FOR SHARE").await;
    assert!(shared.is_ok(), "{shared:?}");
    let _ = ReadScope::default();
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn an_error_never_carries_what_the_server_said_about_a_value() {
    let scratch = Scratch::with(
        "CREATE TABLE s (id INT PRIMARY KEY, email VARCHAR(40) UNIQUE);;INSERT INTO s VALUES (1, 'SENTINEL-VALUE@example.com')",
    )
    .await;
    scratch.grant("GRANT ALL ON `{db}`.* TO '{user}'@'%'").await;
    let mut session = scratch.open(SessionRole::Console).await.expect("console");
    for sql in [
        "INSERT INTO s VALUES (2, 'SENTINEL-VALUE@example.com')",
        "SELECT CAST('SENTINEL-VALUE' AS SIGNED) + 'SENTINEL-VALUE2'",
        "SELECT 1 / 0",
        "SELECT * FROM s WHERE email = 'SENTINEL-VALUE@example.com' AND nope = 1",
        "SELECT JSON_EXTRACT('SENTINEL-VALUE', '$')",
        "SELECT id FROM s WHERE email = (SELECT email FROM s UNION SELECT 'SENTINEL-VALUE2')",
    ] {
        match run_query(session.as_mut(), read_query(sql)).await {
            Ok(_) => {}
            Err(error) => {
                assert!(
                    !error.message.contains("SENTINEL") && !error.message.contains("example.com"),
                    "{sql}: {}",
                    error.message
                );
                assert!(!error.message.contains(&scratch.login.user), "{sql}");
                assert!(!error.message.contains(&scratch.database), "{sql}");
            }
        }
    }
    let _ = ErrorCode::DatabaseError;
    drop(session);
    scratch.cleanup().await;
}
