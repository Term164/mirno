#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

//! The policy approves functions by name. Each name must be one the engine really has built in, or
//! a function written by someone else could be approved under it.

mod pg_support;

use mirno_contracts::Dialect;
use mirno_policy::{approved_functions, grammar_functions};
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
