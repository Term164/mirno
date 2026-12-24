//! Cancel, time limits, dropped receivers, dropped futures and a lost backend. The server's own
//! activity view is the judge: work must stop on the server, not just in the client.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod pg_support;

use mirno_contracts::{Cell, ErrorCode};
use mirno_drivers::{DriverEvent, Session};
use pg_support::*;
use std::time::{Duration, Instant};
use tokio::{io::AsyncWriteExt, net::TcpListener, sync::mpsc, time::sleep};
use tokio_postgres::Client;

const SETUP: &str = "CREATE SCHEMA app; GRANT USAGE ON SCHEMA app TO {reader};";

/// Statements of this account that are running on the server right now.
async fn running(admin: &Client, user: &str, needle: &str) -> i64 {
    admin
        .query_one(
            "SELECT count(*) FROM pg_stat_activity WHERE usename = $1 AND state = 'active' \
             AND pid <> pg_backend_pid() AND query LIKE $2",
            &[&user, &format!("%{needle}%")],
        )
        .await
        .expect("activity")
        .get(0)
}

async fn wait_until_running(admin: &Client, user: &str, needle: &str) {
    for _ in 0..100 {
        if running(admin, user, needle).await > 0 {
            return;
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("the statement never started on the server");
}

async fn wait_until_stopped(admin: &Client, user: &str, needle: &str) {
    for _ in 0..100 {
        if running(admin, user, needle).await == 0 {
            return;
        }
        sleep(Duration::from_millis(50)).await;
    }
    panic!("the server is still running the statement");
}

async fn still_usable(session: &mut dyn Session) {
    assert_eq!(scalar(session, "SELECT 41 + 1").await, Cell::int(42));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_time_limit_is_enforced_by_the_server_and_the_session_survives() {
    let db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    let mut session = db.agent("app").await;
    let mut query = read_query("SELECT pg_sleep(30) -- timeout-case");
    query.timeout = Duration::from_millis(700);
    let started = Instant::now();
    let error = run_query(&mut *session, query)
        .await
        .expect_err("timed out");
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert!(
        !error.session_lost,
        "the server answered, so the session is fine"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(running(&admin, &db.reader.user, "timeout-case").await, 0);
    still_usable(&mut *session).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn cancel_stops_the_work_on_the_server() {
    let db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    let mut session = db.agent("app").await;
    let handle = session.cancel_handle();
    assert!(
        !handle.cancel().await,
        "nothing runs, so there is nothing to cancel"
    );
    let user = db.reader.user.clone();
    let canceller = async {
        wait_until_running(&admin, &user, "cancel-case").await;
        assert_eq!(running(&admin, &user, "cancel-case").await, 1);
        assert!(handle.cancel().await);
        wait_until_stopped(&admin, &user, "cancel-case").await;
    };
    let started = Instant::now();
    let (result, ()) = tokio::join!(
        run(&mut *session, "SELECT pg_sleep(30) -- cancel-case"),
        canceller
    );
    let error = result.expect_err("cancelled");
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert!(!error.session_lost);
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    still_usable(&mut *session).await;
    // A cancel that arrives after the work ended must not hit the next statement.
    assert!(!handle.cancel().await);
    still_usable(&mut *session).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_dropped_receiver_stops_the_server() {
    let db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    let mut session = db.agent("app").await;
    let (tx, mut rx) = mpsc::channel(1);
    let mut query =
        read_query("SELECT g, pg_sleep(0.01) FROM generate_series(1, 100000) g -- receiver-case");
    query.batch_rows = 5;
    query.max_rows = 100_000;
    query.max_bytes = usize::MAX;
    let reader = async move {
        let mut seen = 0;
        while let Some(event) = rx.recv().await {
            if let DriverEvent::Rows(batch) = event {
                seen += batch.rows.len();
                if seen >= 5 {
                    break;
                }
            }
        }
        // The receiver is dropped here.
    };
    let started = Instant::now();
    let (result, ()) = tokio::join!(session.query(query, tx), reader);
    let error = result.expect_err("nobody is listening");
    assert_eq!(error.code, ErrorCode::Cancelled);
    assert!(!error.session_lost);
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "{:?}",
        started.elapsed()
    );
    wait_until_stopped(&admin, &db.reader.user, "receiver-case").await;
    still_usable(&mut *session).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn dropping_the_future_stops_the_server_and_the_next_call_cleans_up() {
    let db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    let mut session = db.agent("app").await;
    let (tx, _rx) = mpsc::channel(8);
    let query = read_query("SELECT pg_sleep(30) -- drop-case");
    let outcome = tokio::time::timeout(Duration::from_millis(600), session.query(query, tx)).await;
    assert!(outcome.is_err(), "the caller gave up waiting");
    wait_until_stopped(&admin, &db.reader.user, "drop-case").await;
    still_usable(&mut *session).await;
    still_usable(&mut *session).await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_killed_backend_is_reported_as_a_lost_session() {
    let db = TestDb::new(SETUP).await;
    let admin = db.admin().await;
    let mut session = db.agent("app").await;
    still_usable(&mut *session).await;
    let kill = |needle: &'static str| {
        let admin = &admin;
        let user = db.reader.user.clone();
        async move {
            // The session's own backend, and the second connection if one is open.
            admin
                .execute(
                    "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
                     WHERE usename = $1 AND pid <> pg_backend_pid() AND query LIKE $2",
                    &[&user, &format!("%{needle}%")],
                )
                .await
                .expect("terminate");
        }
    };
    // While a statement runs.
    let (result, ()) = tokio::join!(
        run(&mut *session, "SELECT pg_sleep(30) -- kill-case"),
        async {
            wait_until_running(&admin, &db.reader.user, "kill-case").await;
            kill("kill-case").await;
        }
    );
    let error = result.expect_err("killed");
    assert!(error.session_lost, "{error:?}");
    let next = run(&mut *session, "SELECT 1")
        .await
        .expect_err("no connection");
    assert!(next.session_lost, "{next:?}");
    assert!(
        session
            .verify_identity()
            .await
            .expect_err("lost")
            .session_lost
    );

    // While nothing runs: the next call finds out.
    let mut other = db.agent("app").await;
    still_usable(&mut *other).await;
    admin
        .execute(
            "SELECT pg_terminate_backend(pid) FROM pg_stat_activity \
             WHERE usename = $1 AND pid <> pg_backend_pid()",
            &[&db.reader.user],
        )
        .await
        .expect("terminate all");
    sleep(Duration::from_millis(300)).await;
    let error = run(&mut *other, "SELECT 1").await.expect_err("lost");
    assert!(error.session_lost, "{error:?}");
}

/// Forwards bytes between a client and the real server until told to stop answering.
struct Proxy {
    port: u16,
    freeze: tokio::sync::watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Proxy {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let (freeze, frozen) = tokio::sync::watch::channel(false);
        let target = (server().host.clone(), server().port);
        let task = tokio::spawn(async move {
            let mut held = Vec::new();
            loop {
                let Ok((mut client, _)) = listener.accept().await else {
                    return;
                };
                let Ok(mut upstream) = tokio::net::TcpStream::connect(target.clone()).await else {
                    continue;
                };
                let mut frozen = frozen.clone();
                held.push(tokio::spawn(async move {
                    let copy = tokio::io::copy_bidirectional(&mut client, &mut upstream);
                    tokio::select! {
                        _ = copy => {}
                        () = async {
                            loop {
                                let silent = *frozen.borrow();
                                if silent || frozen.changed().await.is_err() {
                                    break;
                                }
                            }
                        } => {
                            // Neither side hears from the other again, and nothing is closed.
                            let _ = client.flush().await;
                            std::future::pending::<()>().await;
                        }
                    }
                }));
            }
        });
        Self { port, freeze, task }
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_server_that_stops_answering_ends_the_call_in_bounded_time() {
    let db = TestDb::new(SETUP).await;
    let proxy = Proxy::start().await;
    let mut endpoint = endpoint(&db.name, Some("app"), &db.reader);
    endpoint.port = proxy.port;
    let mut session = mirno_drivers::connect(
        &mirno_drivers::Endpoint::Postgres(endpoint),
        &credentials(&db.reader),
        mirno_drivers::SessionRole::AgentReader,
    )
    .await
    .expect("connect through the proxy");
    still_usable(&mut *session).await;
    proxy.freeze.send(true).expect("freeze");
    let mut query = read_query("SELECT 1");
    query.timeout = Duration::from_millis(800);
    let started = Instant::now();
    let error = run_query(&mut *session, query)
        .await
        .expect_err("silent server");
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert!(error.session_lost, "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(6),
        "{:?}",
        started.elapsed()
    );
    let next = run(&mut *session, "SELECT 1").await.expect_err("gone");
    assert!(next.session_lost);
}
