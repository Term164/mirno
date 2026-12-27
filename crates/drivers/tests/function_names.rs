#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

//! The policy approves functions by name. Each name must be one the engine really has built in, or
//! a function written by someone else could be approved under it.

mod common;
mod my_support;
mod pg_support;

use mirno_contracts::Dialect;
use mirno_policy::{
    approved_functions, grammar_functions, row_inert_functions, row_reading_functions,
};
use mysql_async::prelude::Queryable;
use pg_support::admin;
use std::collections::BTreeSet;

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_names_are_functions_of_pg_catalog_or_grammar() {
    let client = admin("postgres").await;
    let known: BTreeSet<String> = client
        .query(
            "SELECT DISTINCT p.proname::text FROM pg_catalog.pg_proc p \
             WHERE p.pronamespace = 'pg_catalog'::regnamespace",
            &[],
        )
        .await
        .expect("catalog")
        .iter()
        .map(|row| row.get(0))
        .collect();
    let grammar = grammar_functions(Dialect::Postgres);
    let unknown: Vec<&str> = approved_functions(Dialect::Postgres)
        .into_iter()
        .filter(|name| !known.contains(*name) && !grammar.contains(name))
        .collect();
    assert!(unknown.is_empty(), "not in pg_catalog: {unknown:?}");
    // A name is grammar only when the catalog has no function of that name.
    let both: Vec<&&str> = grammar.iter().filter(|g| known.contains(**g)).collect();
    assert!(both.is_empty(), "grammar, but also in pg_catalog: {both:?}");
}

/// MySQL has no list of its functions. It names a function that is not there in an error of its
/// own, and any other answer means that it knows the name.
#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_names_are_functions_of_the_server() {
    const NO_SUCH_FUNCTION: [u16; 2] = [1305, 1630];
    let scratch = my_support::Scratch::bare().await;
    let mut admin = scratch.admin().await;
    let mut unknown = Vec::new();
    for name in approved_functions(Dialect::Mysql)
        .into_iter()
        .chain(["mirno_no_such_function"])
    {
        let asked = admin.query_drop(format!("DO {name}()")).await;
        if let Err(mysql_async::Error::Server(error)) = asked
            && NO_SUCH_FUNCTION.contains(&error.code)
        {
            unknown.push(name);
        }
    }
    assert_eq!(unknown, ["mirno_no_such_function"]);
    scratch.cleanup().await;
}

/// `x.name` is the call `name(x)`, and `x` can be a whole row. An approved function that accepts a
/// row can return all of it, so each such function is either refused after a dot or on the list of
/// those that return nothing of the row. A new approved name that takes a row fails here until it
/// is sorted into one of the two.
#[tokio::test]
#[ignore = "needs a server"]
async fn approved_functions_that_accept_a_row_are_all_sorted() {
    let client = admin("postgres").await;
    let takes_row: BTreeSet<String> = client
        .query(
            "SELECT DISTINCT p.proname::text FROM pg_catalog.pg_proc p \
             JOIN pg_catalog.pg_type t ON t.oid = p.proargtypes[0] \
             WHERE p.pronamespace = 'pg_catalog'::regnamespace AND p.pronargs >= 1 \
               AND p.pronargs - p.pronargdefaults - CASE WHEN p.provariadic <> 0 THEN 1 ELSE 0 END <= 1 \
               AND (t.typtype = 'c' OR t.typname IN ('any', 'anyelement', 'anynonarray', \
                                                   'anycompatible', 'anycompatiblenonarray', 'record'))",
            &[],
        )
        .await
        .expect("catalog")
        .iter()
        .map(|row| row.get(0))
        .collect();
    let sorted = |name: &str| {
        row_reading_functions().contains(&name) || row_inert_functions().contains(&name)
    };
    let unsorted: Vec<&str> = approved_functions(Dialect::Postgres)
        .into_iter()
        .filter(|name| takes_row.contains(*name) && !sorted(name))
        .collect();
    assert!(
        unsorted.is_empty(),
        "accept a row and are not sorted: {unsorted:?}"
    );
    for name in row_reading_functions().iter().chain(row_inert_functions()) {
        assert!(
            approved_functions(Dialect::Postgres).contains(name),
            "{name} is not approved"
        );
        assert!(takes_row.contains(*name), "{name} does not accept a row");
    }
}

#[test]
fn sqlite_names_are_functions_or_table_functions_of_the_engine() {
    let db = rusqlite::Connection::open_in_memory().expect("memory");
    let mut known = BTreeSet::new();
    let mut statement = db
        .prepare("SELECT DISTINCT name FROM pragma_function_list")
        .expect("list");
    let names = statement
        .query_map([], |row| row.get::<_, String>(0))
        .expect("rows");
    known.extend(names.map(|name| name.expect("name")));
    drop(statement);
    // Table-valued functions are not in that list. A name is one when `FROM name(...)` resolves.
    let is_table_function = |name: &str| {
        db.prepare(&format!("SELECT * FROM {name}('[]')"))
            .is_ok_and(|_| true)
    };
    let unknown: Vec<&str> = approved_functions(Dialect::Sqlite)
        .into_iter()
        .filter(|name| !known.contains(*name) && !is_table_function(name))
        .collect();
    assert!(unknown.is_empty(), "not in the engine: {unknown:?}");
}
