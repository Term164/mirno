//! The PostgreSQL driver against the fixture servers: connecting, identity, values and limits.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod pg_support;

use mirno_contracts::Cell;
use mirno_drivers::SessionRole;
use pg_support::*;

#[tokio::test]
#[ignore = "needs a server"]
async fn the_fixture_reader_connects_as_an_agent_and_counts_accounts() {
    let login = server().readers.get("lumen_local").expect("reader").clone();
    let mut session = open_as("lumen_local", Some("core"), &login, SessionRole::AgentReader)
        .await
        .expect("connect");
    println!("{:?}", session.identity());
    let n = scalar(&mut *session, "SELECT count(*) FROM accounts").await;
    println!("{n:?}");
    assert!(matches!(n, Cell::Int { .. }));
}
