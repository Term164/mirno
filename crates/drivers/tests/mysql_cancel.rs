//! Stopping statements: cancel, timeout, a dropped receiver or future, a killed connection.
//! The server's own process list is the witness.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::{read_query, run, run_query};
use mirno_contracts::{Cell, ErrorCode};
use mirno_drivers::DriverEvent;
use my_support::Scratch;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

/// What each of the account's connections is doing, from the server's process list.
async fn processes(scratch: &Scratch) -> Vec<(u64, String, Option<String>)> {
    scratch
        .admin_text(
            "SELECT ID, COMMAND, INFO FROM information_schema.PROCESSLIST WHERE USER = '{user}' ORDER BY ID",
        )
        .await
        .into_iter()
        .map(|row| {
            (
                row[0].clone().unwrap().parse().unwrap(),
                row[1].clone().unwrap(),
                row[2].clone(),
            )
        })
        .collect()
}

async fn running(scratch: &Scratch, needle: &str) -> Vec<u64> {
    processes(scratch)
        .await
        .into_iter()
        .filter(|(_, command, info)| {
            command != "Sleep" && info.as_deref().is_some_and(|i| i.contains(needle))
        })
        .map(|(id, _, _)| id)
        .collect()
}

async fn wait_until_running(scratch: &Scratch, needle: &str) -> u64 {
    for _ in 0..100 {
        if let Some(id) = running(scratch, needle).await.first() {
            return *id;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{needle} never started");
}

/// Until `SLEEP` has begun. The driver explains a statement first, and a kill that hits that step
/// does not stop the one that follows.
async fn wait_until_asleep(scratch: &Scratch, needle: &str) -> u64 {
    let asleep = format!(
        "SELECT ID FROM information_schema.PROCESSLIST \
         WHERE STATE = 'User sleep' AND INFO LIKE '%{needle}%'"
    );
    for _ in 0..100 {
        let found = scratch.admin_text(&asleep).await;
        if let Some(id) = found.first().and_then(|row| row[0].clone()) {
            return id.parse().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{needle} never slept");
}

async fn wait_until_gone(scratch: &Scratch, needle: &str) {
    for _ in 0..100 {
        if running(scratch, needle).await.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{needle} is still running on the server");
}

async fn scratch() -> Scratch {
    Scratch::with("CREATE TABLE t (id INT PRIMARY KEY);;INSERT INTO t VALUES (1), (2), (3)").await
}

#[tokio::test]
#[ignore = "needs a server"]
async fn cancel_kills_the_running_statement_on_its_own_connection_only() {
    let scratch = scratch().await;
    let mut one = scratch.agent().await;
    let mut two = scratch.agent().await;
    let handle = one.cancel_handle();

    // Idle: nothing to cancel, and a later statement is not affected.
    assert!(!handle.cancel().await);
    assert_eq!(
        run(one.as_mut(), "SELECT 1")
            .await
            .expect("after an idle cancel")
            .rows[0][0],
        Cell::Int { v: "1".to_owned() }
    );

    let first = tokio::spawn(async move {
        let result = run(one.as_mut(), "SELECT SLEEP(30) /* mirno-one */").await;
        (one, result)
    });
    let second = tokio::spawn(async move {
        let result = run(two.as_mut(), "SELECT SLEEP(2) /* mirno-two */").await;
        (two, result)
    });
    let id_one = wait_until_running(&scratch, "mirno-one").await;
    let id_two = wait_until_running(&scratch, "mirno-two").await;
    assert_ne!(id_one, id_two);

    let started = Instant::now();
    assert!(handle.cancel().await);
    let (mut one, result) = first.await.unwrap();
    let error = result.expect_err("cancelled");
    assert_eq!(error.code, ErrorCode::Cancelled, "{error:?}");
    assert!(!error.session_lost);
    assert!(started.elapsed() < Duration::from_secs(5));
    wait_until_gone(&scratch, "mirno-one").await;

    // The other connection was not touched and finishes by itself.
    let (two, result) = second.await.unwrap();
    assert_eq!(
        result.expect("untouched").rows[0][0],
        Cell::Int { v: "0".to_owned() }
    );

    // The cancelled session is the same connection and still works.
    assert!(
        processes(&scratch)
            .await
            .iter()
            .any(|(id, _, _)| *id == id_one)
    );
    assert_eq!(
        run(one.as_mut(), "SELECT 2").await.expect("again").rows[0][0],
        Cell::Int { v: "2".to_owned() }
    );
    // A cancel that arrives after the statement has finished kills nothing.
    assert!(!handle.cancel().await);
    assert_eq!(
        run(one.as_mut(), "SELECT SLEEP(0.3)")
            .await
            .expect("late cancel")
            .rows[0][0],
        Cell::Int { v: "0".to_owned() }
    );
    drop((one, two));
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_timeout_stops_the_statement_and_never_looks_complete() {
    let scratch = scratch().await;
    let mut session = scratch.agent().await;
    let joins: Vec<String> = (0..22).map(|i| format!("t x{i}")).collect();
    let sum: Vec<String> = (0..22).map(|i| format!("x{i}.id")).collect();
    let heavy = format!(
        "SELECT COUNT(*) FROM {} WHERE {} > 1000 /* mirno-heavy */",
        joins.join(", "),
        sum.join(" + ")
    );
    for sql in [
        // The server returns normally from an interrupted SLEEP, so the driver has to know.
        "SELECT SLEEP(30) /* mirno-sleep */",
        "SELECT SLEEP(3) /* mirno-short */",
        // And a statement that does work, until the server stops it.
        heavy.as_str(),
    ] {
        let mut query = read_query(sql);
        query.timeout = Duration::from_millis(700);
        let started = Instant::now();
        let error = run_query(session.as_mut(), query).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::TimedOut, "{sql}: {error:?}");
        assert!(started.elapsed() < Duration::from_secs(4), "{sql}");
        assert!(!error.session_lost, "{sql}");
        wait_until_gone(&scratch, "mirno-").await;
    }
    assert_eq!(
        run(session.as_mut(), "SELECT 3").await.expect("after").rows[0][0],
        Cell::Int { v: "3".to_owned() }
    );
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_dropped_receiver_stops_the_statement_on_the_server() {
    let scratch = Scratch::with("CREATE TABLE big (id INT PRIMARY KEY, pad VARCHAR(100));;INSERT INTO big SELECT seq, REPEAT('x', 100) FROM (SELECT 1 AS seq) s").await;
    scratch
        .admin_script(
            "INSERT INTO big SELECT a.id * 1000 + b.id + 1, REPEAT('y', 100) FROM \
             (SELECT 1 AS id UNION SELECT 2 UNION SELECT 3 UNION SELECT 4 UNION SELECT 5 UNION SELECT 6 UNION SELECT 7 UNION SELECT 8 UNION SELECT 9 UNION SELECT 10) a, \
             (SELECT 0 AS id UNION SELECT 1 UNION SELECT 2 UNION SELECT 3 UNION SELECT 4 UNION SELECT 5 UNION SELECT 6 UNION SELECT 7 UNION SELECT 8 UNION SELECT 9) b",
        )
        .await;
    // An open scope on a non-agent connection streams, so a slow reader holds the statement.
    let mut session = scratch
        .open(mirno_drivers::SessionRole::Console)
        .await
        .expect("console");
    let (tx, mut rx) = mpsc::channel(1);
    let mut query =
        read_query("SELECT a.id, b.pad, SLEEP(0.01) FROM big a, big b /* mirno-stream */");
    query.batch_rows = 2;
    query.max_rows = 1_000_000;
    query.max_bytes = usize::MAX / 2;
    let task = tokio::spawn(async move {
        let result = session.query(query, tx).await;
        (session, result)
    });
    // Read the first events, then walk away.
    let first = rx.recv().await;
    assert!(matches!(first, Some(DriverEvent::Columns(_))));
    wait_until_running(&scratch, "mirno-stream").await;
    drop(rx);
    let (mut session, result) = task.await.unwrap();
    let error = result.expect_err("nobody is listening");
    assert_eq!(error.code, ErrorCode::Cancelled, "{error:?}");
    wait_until_gone(&scratch, "mirno-stream").await;
    assert_eq!(
        run(session.as_mut(), "SELECT 4").await.expect("after").rows[0][0],
        Cell::Int { v: "4".to_owned() }
    );
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_dropped_future_stops_the_statement_and_the_session_recovers() {
    let scratch = scratch().await;
    let mut session = scratch.agent().await;
    let (tx, _rx) = mpsc::channel(8);
    let future = session.query(read_query("SELECT SLEEP(30) /* mirno-dropped */"), tx);
    assert!(
        tokio::time::timeout(Duration::from_millis(500), future)
            .await
            .is_err()
    );
    wait_until_gone(&scratch, "mirno-dropped").await;
    // The next call waits for the abandoned one to wind up, then works.
    let started = Instant::now();
    assert_eq!(
        run(session.as_mut(), "SELECT 5")
            .await
            .expect("recovered")
            .rows[0][0],
        Cell::Int { v: "5".to_owned() }
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_killed_connection_is_reported_and_stays_closed() {
    let scratch = scratch().await;
    let mut session = scratch.agent().await;
    assert!(run(session.as_mut(), "SELECT 1").await.is_ok());
    let ids: Vec<u64> = processes(&scratch)
        .await
        .into_iter()
        .map(|(id, _, _)| id)
        .collect();
    assert_eq!(
        ids.len(),
        2,
        "a statement connection and a control connection"
    );
    // Kill them both, the way a restart or a network cut would.
    for id in &ids {
        let _ = scratch.admin_text(&format!("KILL {id}")).await;
    }
    let error = run(session.as_mut(), "SELECT 1")
        .await
        .expect_err("connection gone");
    assert!(error.session_lost, "{error:?}");
    let again = run(session.as_mut(), "SELECT 1")
        .await
        .expect_err("still gone");
    assert!(again.session_lost, "{again:?}");
    assert_eq!(again.code, ErrorCode::Disconnected);
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_statement_killed_from_outside_is_an_error_unless_it_is_only_a_sleep() {
    let scratch = scratch().await;
    let mut session = scratch.agent().await;
    // A statement that reads rows ends with an error when the server kills it.
    let task = tokio::spawn(async move {
        let result = run(
            session.as_mut(),
            "SELECT SLEEP(5), id FROM t /* mirno-ext */",
        )
        .await;
        (session, result)
    });
    let id = wait_until_asleep(&scratch, "mirno-ext").await;
    let _ = scratch.admin_text(&format!("KILL QUERY {id}")).await;
    let (mut session, result) = task.await.unwrap();
    assert!(
        result.is_err(),
        "a killed read must not look complete: {result:?}"
    );

    // A statement that is only a SLEEP returns normally from the server when it is killed.
    // Nothing in the protocol says otherwise, so this is a limit and not something to hide.
    let task = tokio::spawn(async move {
        let result = run(session.as_mut(), "SELECT SLEEP(5) /* mirno-bare */").await;
        (session, result)
    });
    let id = wait_until_asleep(&scratch, "mirno-bare").await;
    let _ = scratch.admin_text(&format!("KILL QUERY {id}")).await;
    let (session, result) = task.await.unwrap();
    assert_eq!(
        result.expect("the server reports success").rows[0][0],
        Cell::Int { v: "1".to_owned() }
    );
    drop(session);
    scratch.cleanup().await;
}

#[tokio::test]
#[ignore = "needs a server"]
async fn nothing_is_left_running_or_held_after_all_of_it() {
    let scratch = scratch().await;
    let mut session = scratch.agent().await;
    let _ = run(session.as_mut(), "SELECT 1").await;
    drop(session);
    for _ in 0..40 {
        if processes(&scratch).await.is_empty() {
            scratch.cleanup().await;
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("connections of a dropped session are still open on the server");
}
