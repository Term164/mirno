#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The policy reads two things from sqlparser that its types do not promise: the place in a parse
//! error, and the identity of a node in the tree. Each test here fails when an upgrade changes
//! one of them.

mod common;

use common::{read, refusal};
use mirno_contracts::Dialect::{Mysql, Postgres, Sqlite};

#[test]
fn a_parse_error_reports_its_line_and_column() {
    let error = refusal(Postgres, "SELECT 1\nFROM t WHERE a = = 1");
    assert_eq!(
        error.message,
        "The SQL could not be understood (Line: 2, Column: 18)."
    );
}

/// Keyed by the address of the query that a `WITH` name belongs to.
#[test]
fn a_with_name_hides_a_table_of_the_same_name_only_where_it_is_visible() {
    let found = read(Sqlite, "WITH t AS (SELECT 1) SELECT * FROM t");
    assert!(found.tables.is_empty());
    let found = read(Sqlite, "WITH t AS (SELECT 1 FROM u) SELECT * FROM t, t2");
    let names: Vec<&str> = found.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["u", "t2"]);
}

/// Keyed by the address of the relation name that is a table function.
#[test]
fn a_table_function_is_not_a_table_but_a_table_of_its_name_is() {
    let found = read(Sqlite, "SELECT * FROM json_each('[]')");
    assert!(found.tables.is_empty());
    let found = read(Sqlite, "SELECT * FROM json_each('[]'), main.json_each");
    let names: Vec<&str> = found.tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["json_each"]);
    let found = read(Mysql, "SELECT * FROM json_each");
    assert_eq!(found.tables.len(), 1);
}

/// Keyed by the address of an `ORDER BY` term that names an output of its own query.
#[test]
fn an_order_by_term_that_names_an_output_is_not_a_column() {
    let found = read(Sqlite, "SELECT a AS x FROM t ORDER BY x");
    assert_eq!(found.columns, ["a"]);
    let found = read(Sqlite, "SELECT a FROM t ORDER BY x");
    assert_eq!(found.columns, ["a", "x"]);
}
