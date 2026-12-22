#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{ALL, read, refusal};
use mirno_contracts::{Dialect, ErrorCode};
use mirno_policy::{analyze, classify, classify_read};

/// Runs on a deliberately small stack so an overflow in the caller's thread would show.
fn on_small_stack<T: Send>(work: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(256 * 1024)
            .spawn_scoped(scope, work)
            .expect("test thread starts")
            .join()
            .expect("the check must not panic or overflow")
    })
}

fn deep(dialect: Dialect, sql: String) -> ErrorCode {
    on_small_stack(|| match classify_read(dialect, &sql) {
        Ok(_) => panic!("{dialect:?}: expected a refusal for {} bytes", sql.len()),
        Err(error) => error.code,
    })
}

#[test]
fn deep_parentheses_are_refused_not_overflowed() {
    for dialect in ALL {
        let sql = format!("SELECT {}1{}", "(".repeat(10_000), ")".repeat(10_000));
        assert_eq!(deep(dialect, sql), ErrorCode::SqlNotUnderstood);
    }
}

#[test]
fn deep_subqueries_are_refused_not_overflowed() {
    for dialect in ALL {
        let sql = format!(
            "SELECT * FROM {}SELECT 1{} t",
            "(".repeat(2_000),
            ") t".repeat(2_000)
        );
        assert_eq!(deep(dialect, sql), ErrorCode::SqlNotUnderstood);
        let sql = format!(
            "{}SELECT 1{}",
            "SELECT * FROM (".repeat(500),
            ") t".repeat(500)
        );
        assert_eq!(deep(dialect, sql), ErrorCode::SqlNotUnderstood);
    }
}

#[test]
fn deep_prefix_operators_and_case_nesting_are_refused() {
    for dialect in ALL {
        assert_eq!(
            deep(dialect, format!("SELECT {}1", "NOT ".repeat(10_000))),
            ErrorCode::SqlNotUnderstood
        );
        assert_eq!(
            deep(dialect, format!("SELECT {}1", "- ".repeat(10_000))),
            ErrorCode::SqlNotUnderstood
        );
        let case = format!(
            "SELECT {}1{}",
            "CASE WHEN ".repeat(2_000),
            " THEN 1 END".repeat(2_000)
        );
        assert_eq!(deep(dialect, case), ErrorCode::SqlNotUnderstood);
        let funcs = format!("SELECT {}1{}", "abs(".repeat(5_000), ")".repeat(5_000));
        assert_eq!(deep(dialect, funcs), ErrorCode::SqlNotUnderstood);
    }
}

#[test]
fn long_left_leaning_chains_do_not_overflow() {
    for dialect in ALL {
        // Valid, so accepted: the tree is 20,000 levels deep and is checked on a large stack.
        let chain = format!("SELECT 1{}", " + 1".repeat(20_000));
        assert!(
            on_small_stack(|| classify_read(dialect, &chain)).is_ok(),
            "{dialect:?}"
        );
        let ands = format!("SELECT 1 WHERE a = 1{}", " AND a = 1".repeat(5_000));
        assert!(
            on_small_stack(|| classify_read(dialect, &ands)).is_ok(),
            "{dialect:?}"
        );
        // The longest chain the token limit lets through still fits the worker's stack.
        let longest = format!("SELECT 1{}", " + 1".repeat(29_900));
        assert!(
            on_small_stack(|| classify_read(dialect, &longest)).is_ok(),
            "{dialect:?}"
        );
        // Other postfix and infix chains grow the tree the same way.
        for chain in [
            format!("SELECT a{}", " IS NULL".repeat(19_000)),
            format!("SELECT a{}", "::int".repeat(14_000)),
            format!("SELECT a{}", " || a".repeat(29_000)),
            format!("SELECT a{}", " COLLATE x".repeat(19_000)),
            format!("SELECT a{}", "[1]".repeat(9_000)),
            format!("SELECT a{}", ".b".repeat(29_000)),
        ] {
            if let Err(error) = on_small_stack(|| classify_read(dialect, &chain)) {
                assert_eq!(error.code, ErrorCode::SqlNotUnderstood);
            }
        }
        // Beyond the token limit it is refused.
        let huge = format!("SELECT 1{}", " + 1".repeat(100_000));
        assert_eq!(deep(dialect, huge), ErrorCode::SqlNotUnderstood);
    }
}

#[test]
fn long_set_operation_chains_do_not_overflow() {
    for dialect in ALL {
        let sql = format!("SELECT 1{}", " UNION ALL SELECT 1".repeat(5_000));
        let outcome = on_small_stack(|| classify_read(dialect, &sql));
        if let Err(error) = outcome {
            assert_eq!(error.code, ErrorCode::SqlNotUnderstood);
        }
        let ctes: String = (0..500)
            .map(|i| format!("c{i} AS (SELECT {i}), "))
            .collect();
        let sql = format!("WITH {ctes}last AS (SELECT 1) SELECT * FROM c0, c499, last");
        assert!(
            on_small_stack(|| classify_read(dialect, &sql)).is_ok(),
            "{dialect:?}"
        );
    }
}

#[test]
fn huge_input_is_refused_quickly() {
    for dialect in ALL {
        let spaces = format!("SELECT 1{}", " ".repeat(3 << 20));
        assert_eq!(deep(dialect, spaces), ErrorCode::SqlNotUnderstood);
        let literal = format!("SELECT '{}'", "a".repeat(3 << 20));
        assert_eq!(deep(dialect, literal), ErrorCode::SqlNotUnderstood);
        let list = format!("SELECT 1 WHERE a IN (1{})", ", 1".repeat(40_000));
        assert_eq!(deep(dialect, list), ErrorCode::SqlNotUnderstood);
    }
}

#[test]
fn large_but_reasonable_input_is_accepted() {
    for dialect in ALL {
        let list = format!("SELECT 1 WHERE a IN (1{})", ", 1".repeat(10_000));
        read(dialect, &list);
        let literal = format!("SELECT '{}'", "a".repeat(512 * 1024));
        read(dialect, &literal);
        let columns: String = (0..2_000).map(|i| format!("c{i}, ")).collect();
        read(dialect, &format!("SELECT {columns}last FROM t"));
    }
}

#[test]
fn analyze_and_classify_survive_hostile_text_too() {
    for dialect in ALL {
        let sql = format!(
            "SELECT {}1{}; SELECT 2",
            "(".repeat(10_000),
            ")".repeat(10_000)
        );
        let spans = on_small_stack(|| analyze(dialect, &sql));
        assert_eq!(spans.len(), 2);
        assert!(matches!(
            spans[0].classification,
            mirno_contracts::Classification::Rejected { .. }
        ));
        assert!(matches!(
            spans[1].classification,
            mirno_contracts::Classification::Read { parameters: 0 }
        ));
        assert!(matches!(
            on_small_stack(|| classify(dialect, &sql)),
            mirno_contracts::Classification::Rejected { .. }
        ));
    }
}

#[test]
fn null_bytes_anywhere_are_refused() {
    for dialect in ALL {
        for sql in [
            "\0SELECT 1",
            "SELECT\u{0}1",
            "SELECT 1\0",
            "SELECT 'a\0b'",
            "SELECT 1 -- \0",
            "SELECT 1 /* \0 */",
        ] {
            assert_eq!(
                refusal(dialect, sql).code,
                ErrorCode::SqlNotUnderstood,
                "{sql:?}"
            );
        }
    }
}
