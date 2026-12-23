//! Memory for one query is bounded. This file holds a single test so that nothing else in the
//! process moves the resident size while it is measured. It reads the size with `ps`.

#![cfg(unix)]
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::ErrorCode;
use std::{
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

fn resident_kib() -> u64 {
    let out = Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

/// Builds `n` values of the largest size one value may have.
fn wide(n: usize) -> String {
    let columns: Vec<String> = (0..n)
        .map(|i| format!("printf('%.*c', 8000000, 'a') AS c{i}"))
        .collect();
    format!("SELECT {}", columns.join(", "))
}

#[tokio::test]
async fn one_query_cannot_hold_gigabytes() {
    let mut session = open(&production()).await;
    let baseline = resident_kib();
    let peak = Arc::new(AtomicU64::new(baseline));
    let stop = Arc::new(AtomicBool::new(false));
    let sampler = {
        let (peak, stop) = (Arc::clone(&peak), Arc::clone(&stop));
        std::thread::spawn(move || {
            while !stop.load(Ordering::Relaxed) {
                peak.fetch_max(resident_kib(), Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(5));
            }
        })
    };
    let mut outcomes = Vec::new();
    for (name, sql) in [
        ("four 250 MB values", "SELECT printf('%.*c', 250000000, 'a') a, printf('%.*c', 250000000, 'a') b, printf('%.*c', 250000000, 'a') c, printf('%.*c', 250000000, 'a') d".to_owned()),
        ("200 values of 8 MB", wide(200)),
        ("doubling concat", "WITH RECURSIVE r(s, n) AS (SELECT 'a', 0 UNION ALL SELECT s || s, n + 1 FROM r WHERE n < 40) SELECT length(s) FROM r".to_owned()),
    ] {
        let mut query = read_query(&sql);
        query.timeout = Duration::from_secs(20);
        let started = Instant::now();
        let result = run_query(session.as_mut(), query).await;
        outcomes.push((name, started.elapsed(), result.as_ref().map(|_| ()).map_err(|e| (e.code, e.message.clone()))));
    }
    stop.store(true, Ordering::Relaxed);
    sampler.join().expect("sampler");
    let grown_mib = (peak.load(Ordering::Relaxed).saturating_sub(baseline)) / 1024;
    eprintln!("peak resident growth: {grown_mib} MiB");
    for (name, took, outcome) in &outcomes {
        eprintln!("{name}: {took:?} {outcome:?}");
    }
    for (name, _, outcome) in &outcomes {
        let (code, message) = outcome.as_ref().expect_err(name);
        assert_eq!(*code, ErrorCode::DatabaseError, "{name}: {message}");
        assert!(
            message == "A value is larger than this connection reads or builds."
                || message == "The query needed more memory than one query may use.",
            "{name}: {message}"
        );
    }
    assert!(grown_mib < 700, "resident memory grew by {grown_mib} MiB");
    // The session is still usable afterwards.
    assert!(
        run(session.as_mut(), "SELECT count(*) FROM accounts")
            .await
            .is_ok()
    );
}
