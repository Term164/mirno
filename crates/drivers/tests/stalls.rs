//! A query can never hold its caller hostage: whatever a single engine call is doing, the caller
//! gets an answer shortly after the deadline.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_millis(300);
/// Debug builds of the engine are slow; this is generous but still far below the 28.9 s seen.
const BUDGET: Duration = Duration::from_millis(2_500);

fn big(n: usize) -> String {
    format!("printf('%.*c', {n}, 'a')")
}

fn shapes() -> Vec<(&'static str, String)> {
    let h = big(8_000_000);
    let n = big(200_000);
    vec![
        ("instr", format!("SELECT instr({h}, {n} || 'b')")),
        ("instr short needle", format!("SELECT instr({h}, {} || 'b')", big(5_000))),
        ("replace", format!("SELECT length(replace({h}, {n} || 'b', 'x'))")),
        ("replace dense", format!("SELECT length(replace({h}, 'a', 'bb'))")),
        ("like", format!("SELECT {h} LIKE '%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%a%b'")),
        ("like underscores", format!("SELECT {h} LIKE '%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%_%b'")),
        ("glob", format!("SELECT {h} GLOB '*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*a*b'")),
        ("glob classes", format!("SELECT {h} GLOB '*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*[ab]*c'")),
        ("trim", format!("SELECT length(trim({h}, {n} || 'b'))")),
        ("group_concat", format!("SELECT length(group_concat({h}, {h})) FROM (SELECT 1 UNION ALL SELECT 2 UNION ALL SELECT 3)")),
        ("doubling", "WITH RECURSIVE r(s, n) AS (SELECT 'a', 0 UNION ALL SELECT s || s, n + 1 FROM r WHERE n < 22) SELECT sum(length(s)) FROM r".to_owned()),
        ("doubling replace", "WITH RECURSIVE r(s, n) AS (SELECT 'ab', 0 UNION ALL SELECT replace(s, 'a', 'aa'), n + 1 FROM r WHERE n < 22) SELECT sum(length(s)) FROM r".to_owned()),
        ("many large concats", format!("WITH RECURSIVE r(n) AS (SELECT 0 UNION ALL SELECT n + 1 FROM r WHERE n < 3000) SELECT sum(length({big_h} || {big_h})) FROM r", big_h = big(4_000_000))),
        ("json", format!("SELECT json_valid(json_array({h}, {h}, {h}))")),
        ("unhex hex", format!("SELECT length(unhex(hex({h})))")),
        ("quote upper", format!("SELECT length(upper(quote({h})))")),
    ]
}

#[tokio::test]
async fn no_statement_holds_the_caller_past_its_deadline() {
    let mut worst = Duration::ZERO;
    for (name, sql) in shapes() {
        // A fresh session each time: a statement that is abandoned loses its session.
        let mut session = open(&production()).await;
        let mut query = read_query(&sql);
        query.timeout = TIMEOUT;
        let started = Instant::now();
        let result = run_query(session.as_mut(), query).await;
        let took = started.elapsed();
        worst = worst.max(took);
        eprintln!(
            "{name:>20}: {took:>10.1?} {}",
            if result.is_ok() {
                "ok"
            } else {
                "refused or stopped"
            }
        );
        assert!(took < BUDGET, "{name} held the caller for {took:?}");
    }
    eprintln!("worst: {worst:?}");
}
