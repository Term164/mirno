#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! What of a drafted UPDATE reaches a database: a SELECT, or nothing.

use mirno_contracts::{Dialect, Dialect::Sqlite, ErrorCode, ServiceError};
use mirno_policy::{ChangeStatement, classify_read, read_change};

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
    assert_eq!(
        found.assignments,
        [("status".to_owned(), "'inactive'".to_owned())]
    );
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
    assert_eq!(found.condition, None);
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
fn anything_beyond_one_plain_update_is_refused_with_a_reason() {
    for (sql, part) in [
        ("DELETE FROM accounts WHERE id = 1", "Only an UPDATE"),
        ("INSERT INTO accounts (id) VALUES (1)", "Only an UPDATE"),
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
    assert_eq!(found.assignments[0].0, "status");
}
