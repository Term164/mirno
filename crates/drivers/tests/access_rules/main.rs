//! One table of access rules, run against SQLite, PostgreSQL and MySQL. See `cases.rs`.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod cases;
#[path = "../common/mod.rs"]
mod common;
mod engines;
mod harness;
#[path = "../my_support/mod.rs"]
mod my_support;
#[path = "../pg_support/mod.rs"]
mod pg_support;

#[test]
fn the_table_has_a_reason_for_every_difference() {
    harness::check_table();
}

#[tokio::test]
async fn sqlite_answers_every_case() {
    let (mut env, _dir) = engines::sqlite().await;
    harness::run_all(&mut env).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_answers_every_case() {
    let (mut env, _fixture) = engines::postgres().await;
    harness::run_all(&mut env).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn mysql_answers_every_case() {
    let (mut env, _fixture) = engines::mysql().await;
    harness::run_all(&mut env).await;
}
