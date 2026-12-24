#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What of a drafted change reaches a database: a SELECT, or nothing.

use mirno_contracts::{ChangeAction, Dialect, Dialect::Sqlite, ErrorCode, ServiceError};
use mirno_policy::{ChangeStatement, StatedChange, classify_read, read_change};

fn change(sql: &str) -> ChangeStatement {
    read_change(Sqlite, sql).unwrap_or_else(|error| panic!("{sql}: {error}"))
}

fn refused(sql: &str) -> ServiceError {
    match read_change(Sqlite, sql) {
        Err(error) => error,
        Ok(found) => panic!("{sql} was accepted: {found:?}"),
    }
}

#[test]
fn a_plain_update_becomes_a_select_of_its_new_values() {
    let found = change("UPDATE accounts SET status = 'inactive' WHERE id IN (104, 118, 203)");
    assert_eq!(found.table.name, "accounts");
    assert_eq!(found.table.schema, "");
    assert_eq!(found.columns(), ["status"]);
    assert_eq!(
        found.values_query(&["\"id\"".to_owned()]),
        "SELECT \"id\", ('inactive') FROM accounts \
         WHERE (id IN (104, 118, 203)) AND ((('inactive') IS NULL) IN (TRUE, FALSE))"
    );
}

#[test]
fn aliases_schemas_expressions_and_subqueries_are_kept() {
    let found = change(
        "UPDATE main.accounts AS a SET seats = a.seats + 1, plan = (SELECT max(plan) FROM accounts) \
         WHERE EXISTS (SELECT 1 FROM memberships m WHERE m.account_id = a.id)",
    );
    assert_eq!(
        (found.table.schema.as_str(), found.table.name.as_str()),
        ("main", "accounts")
    );
    let query = found.values_query(&[]);
    assert!(query.contains("FROM main.accounts AS a"), "{query}");
    assert!(
        query.contains("(a.seats + 1), ((SELECT max(plan) FROM accounts))"),
        "{query}"
    );
}

#[test]
fn without_a_condition_every_row_is_meant() {
    let found = change("UPDATE accounts SET status = NULL");
    assert!(found.is_for_every_row());
    assert_eq!(
        found.values_query(&[]),
        "SELECT (NULL) FROM accounts WHERE (((NULL) IS NULL) IN (TRUE, FALSE))"
    );
}

/// The condition stays one condition. Without the brackets an OR would reach further.
#[test]
fn what_is_read_is_itself_an_accepted_read() {
    for sql in [
        "UPDATE t SET a = 1 WHERE b = 2 OR c = 3",
        "UPDATE t SET a = 'x''y -- z' WHERE b = '/*'",
        "UPDATE \"odd \"\"name\" SET \"a b\" = 1 WHERE \"a b\" IS NOT NULL;",
        "UPDATE t SET a = CASE WHEN b > 1 THEN 'x' ELSE lower(c) END",
        "update t set a = 1 -- a comment\nwhere b = 2",
    ] {
        let query = change(sql).values_query(&["1".to_owned()]);
        classify_read(Sqlite, &query).unwrap_or_else(|error| panic!("{query}: {error}"));
    }
}

#[test]
fn a_delete_becomes_a_select_of_the_keys_of_its_rows() {
    let found = change("DELETE FROM accounts AS a WHERE a.id = 1 OR a.plan = 'free'");
    assert_eq!(found.action(), ChangeAction::Delete);
    assert_eq!(found.table.name, "accounts");
    assert_eq!(
        found.values_query(&["\"id\"".to_owned()]),
        "SELECT \"id\" FROM accounts AS a WHERE (a.id = 1 OR a.plan = 'free')"
    );
    let every = change("DELETE FROM accounts");
    assert!(every.is_for_every_row());
    assert_eq!(every.values_query(&[]), "SELECT 1 FROM accounts");
}

#[test]
fn an_insert_becomes_a_select_of_its_values_and_reads_no_table() {
    let found = change("INSERT INTO main.accounts (id, plan) VALUES (1, 'x'), (2, lower('Y'))");
    assert_eq!(found.action(), ChangeAction::Insert);
    assert_eq!(found.columns(), ["id", "plan"]);
    assert_eq!(found.source, "main.accounts");
    assert_eq!(
        found.values_query(&[]),
        "SELECT 0, (1), ('x') \
         WHERE (((1) IS NULL) IN (TRUE, FALSE)) AND ((('x') IS NULL) IN (TRUE, FALSE)) \
         UNION ALL SELECT 1, (2), (lower('Y')) \
         WHERE (((2) IS NULL) IN (TRUE, FALSE)) AND (((lower('Y')) IS NULL) IN (TRUE, FALSE))"
    );
    let StatedChange::Insert { rows, .. } = found.change else {
        panic!("an insert was expected");
    };
    assert_eq!(rows.len(), 2);
    for dialect in [Dialect::Postgres, Dialect::Mysql] {
        read_change(dialect, "INSERT INTO t (a, b) VALUES (NULL, 'x')").unwrap();
    }
}

#[test]
fn an_insert_or_a_delete_that_does_more_is_refused_with_a_reason() {
    for (sql, part) in [
        ("INSERT INTO a VALUES (1)", "no column list"),
        ("INSERT INTO a (x) SELECT 1", "rows from a query"),
        ("INSERT INTO a (x) VALUES (1) LIMIT 1", "rows from a query"),
        ("INSERT INTO a DEFAULT VALUES", ""),
        (
            "INSERT INTO a (x, y) VALUES (1)",
            "another number of values",
        ),
        ("INSERT INTO a (x, X) VALUES (1, 2)", "more than once"),
        ("INSERT INTO a (x) VALUES (DEFAULT)", "Leave the column out"),
        ("INSERT OR REPLACE INTO a (x) VALUES (1)", "conflict rule"),
        (
            "INSERT INTO a (x) VALUES (1) ON CONFLICT DO NOTHING",
            "conflict rule",
        ),
        ("INSERT INTO a (x) VALUES (1) RETURNING x", "RETURNING"),
        ("INSERT INTO a (x) VALUES (?)", "parameters"),
        ("REPLACE INTO a (x) VALUES (1)", "Only an UPDATE"),
        ("DELETE FROM a WHERE id = 1 RETURNING id", "RETURNING"),
        ("DELETE FROM a WHERE id > 1 LIMIT 5", "LIMIT"),
    ] {
        let error = refused(sql);
        assert!(error.message.contains(part), "{sql}: {}", error.message);
    }
    for (dialect, sql) in [
        (Dialect::Postgres, "DELETE FROM a USING b WHERE a.id = b.id"),
        (
            Dialect::Postgres,
            "INSERT INTO a (x) OVERRIDING SYSTEM VALUE VALUES (1)",
        ),
        (Dialect::Postgres, "INSERT INTO a AS n (x) VALUES (1)"),
        (Dialect::Mysql, "DELETE a FROM a JOIN b ON a.id = b.id"),
        (Dialect::Mysql, "INSERT INTO a SET x = 1"),
        (Dialect::Mysql, "INSERT IGNORE INTO a (x) VALUES (1)"),
        (
            Dialect::Mysql,
            "INSERT INTO a (x) VALUES (1) ON DUPLICATE KEY UPDATE x = 2",
        ),
    ] {
        read_change(dialect, sql).expect_err(sql);
    }
}

#[test]
fn anything_beyond_one_plain_update_is_refused_with_a_reason() {
    for (sql, part) in [
        ("DROP TABLE accounts", "Only an UPDATE"),
        ("SELECT 1", "Only an UPDATE"),
        (
            "WITH x AS (SELECT 1) UPDATE accounts SET a = 1",
            "Only an UPDATE",
        ),
        ("UPDATE a SET x = b.y FROM b WHERE a.id = b.id", "FROM"),
        ("UPDATE a SET x = 1 RETURNING id", "RETURNING"),
        ("UPDATE a SET x = 1 WHERE id > 1 LIMIT 5", "LIMIT"),
        ("UPDATE OR REPLACE a SET x = 1", "conflict"),
        ("UPDATE a SET x = ? WHERE id = 1", "parameters"),
        ("UPDATE a SET x = :v WHERE id = 1", "parameters"),
        ("UPDATE a SET (x, y) = (1, 2)", "plain name"),
        ("UPDATE a SET x = 1, X = 2", "more than once"),
    ] {
        let error = refused(sql);
        assert_eq!(error.code, ErrorCode::CapabilityDisabled, "{sql}");
        assert!(error.message.contains(part), "{sql}: {}", error.message);
    }
}

#[test]
fn on_mysql_a_value_cannot_use_a_column_that_was_set_before_it() {
    for sql in [
        "UPDATE t SET a = b, b = a",
        "UPDATE t SET a = 1, b = `A` + 1",
        "UPDATE t x SET a = 1, c = 2, b = CONCAT(x.a, 'z')",
        "UPDATE t SET a = 1, b = (SELECT MAX(id) FROM u WHERE u.id = t.a)",
    ] {
        let Err(error) = read_change(Dialect::Mysql, sql) else {
            panic!("{sql} was accepted");
        };
        assert_eq!(error.code, ErrorCode::CapabilityDisabled, "{sql}");
        assert!(error.message.contains("sets first"), "{}", error.message);
        // Every other database reads the old row for all of them.
        read_change(Dialect::Postgres, &sql.replace('`', "")).unwrap();
    }
    for sql in [
        "UPDATE t SET a = a + 1, b = 2",
        "UPDATE t SET b = a, a = 1",
        "UPDATE t SET a = 1, b = 'a' WHERE a = 2",
    ] {
        read_change(Dialect::Mysql, sql).unwrap();
    }
}

#[test]
fn a_second_statement_or_an_unapproved_function_is_refused() {
    assert_eq!(
        refused("UPDATE a SET x = 1; DROP TABLE a").code,
        ErrorCode::SqlMultipleStatements
    );
    for sql in [
        "UPDATE a SET x = load_extension('evil')",
        "UPDATE a SET x = 1 WHERE writefile('/tmp/x', 'y')",
        "UPDATE a SET x = (SELECT readfile('/etc/passwd'))",
        "INSERT INTO a (x) VALUES (load_extension('evil'))",
        "DELETE FROM a WHERE writefile('/tmp/x', 'y')",
    ] {
        assert_eq!(
            refused(sql).code,
            ErrorCode::SqlFunctionNotApproved,
            "{sql}"
        );
    }
}

#[test]
fn text_that_is_not_sql_is_not_understood() {
    for sql in ["", "UPDATE", "UPDATE a SET", "please disable the accounts"] {
        assert_eq!(refused(sql).code, ErrorCode::SqlNotUnderstood, "{sql}");
    }
}

/// The parts a driver puts together again never hold a way out of the SELECT.
#[test]
fn a_bracket_in_the_text_does_not_end_the_condition() {
    for sql in [
        "UPDATE a SET x = 1) FROM a; DROP TABLE a; --",
        "UPDATE a SET x = 1 WHERE 1 = 1) UNION SELECT (1",
        "DELETE FROM a WHERE 1 = 1) UNION SELECT (1",
        "INSERT INTO a (x) VALUES (1) FROM a; DROP TABLE a; --",
    ] {
        refused(sql);
    }
}

#[test]
fn postgres_names_are_folded_as_the_server_does() {
    let found = read_change(Dialect::Postgres, "UPDATE Core.Accounts SET Status = 'x'").unwrap();
    assert_eq!(
        (found.table.schema.as_str(), found.table.name.as_str()),
        ("core", "accounts")
    );
    assert_eq!(found.columns(), ["status"]);
}
