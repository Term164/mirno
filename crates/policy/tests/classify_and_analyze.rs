#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{ALL, name};
use mirno_contracts::Classification::{self, Read, Rejected, Write};
use mirno_contracts::Dialect::{self, Mysql, Postgres, Sqlite};
use mirno_contracts::{ErrorCode, StatementSpan};
use mirno_policy::{analyze, classify};

fn write(action: &str) -> Classification {
    Write {
        action: action.to_owned(),
    }
}

fn code(classification: &Classification) -> Option<ErrorCode> {
    match classification {
        Rejected { error } => Some(error.code),
        _ => None,
    }
}

#[test]
fn classify_table() {
    struct Case(&'static [Dialect], &'static str, Classification);
    let any = &[Sqlite, Postgres, Mysql][..];
    let cases = [
        Case(any, "SELECT 1", Read { parameters: 0 }),
        Case(
            &[Sqlite, Mysql],
            "  select * from t where a = ?  ;",
            Read { parameters: 1 },
        ),
        Case(&[Postgres], "SELECT $2, $1", Read { parameters: 2 }),
        Case(&[Sqlite], "SELECT ?3", Read { parameters: 3 }),
        Case(
            any,
            "WITH c AS (SELECT 1) SELECT * FROM c",
            Read { parameters: 0 },
        ),
        Case(any, "INSERT INTO t VALUES (1)", write("insert")),
        Case(any, "UPDATE t SET a = 1 WHERE b = 2", write("update")),
        Case(any, "DELETE FROM t", write("delete")),
        Case(any, "DROP TABLE t", write("drop table")),
        Case(any, "DROP INDEX i", write("drop index")),
        Case(any, "CREATE TABLE t (a int)", write("create table")),
        Case(any, "CREATE INDEX i ON t (a)", write("create index")),
        Case(any, "CREATE VIEW v AS SELECT 1", write("create view")),
        Case(any, "ALTER TABLE t ADD COLUMN b int", write("alter table")),
        Case(&[Postgres, Mysql], "TRUNCATE TABLE t", write("truncate")),
        Case(
            &[Sqlite, Mysql],
            "REPLACE INTO t VALUES (1)",
            write("replace"),
        ),
        Case(
            any,
            "WITH x AS (SELECT 1) INSERT INTO t SELECT * FROM x",
            write("insert"),
        ),
    ];
    for Case(dialects, sql, expected) in cases {
        for dialect in dialects {
            assert_eq!(
                classify(*dialect, sql),
                expected,
                "{} {sql}",
                name(*dialect)
            );
        }
    }
}

#[test]
fn classify_rejects_what_is_neither() {
    let cases: &[(&[Dialect], &str, ErrorCode)] = &[
        (
            &[Sqlite, Postgres, Mysql],
            "SELECT 1; SELECT 2",
            ErrorCode::SqlMultipleStatements,
        ),
        (
            &[Sqlite, Postgres, Mysql],
            "INSERT INTO t VALUES (1); DROP TABLE t",
            ErrorCode::SqlMultipleStatements,
        ),
        (&[Sqlite, Postgres, Mysql], "", ErrorCode::SqlNotUnderstood),
        (
            &[Sqlite, Postgres, Mysql],
            "garbage",
            ErrorCode::SqlNotUnderstood,
        ),
        (
            &[Sqlite, Postgres, Mysql],
            "EXPLAIN SELECT 1",
            ErrorCode::SqlNotReadOnly,
        ),
        (
            &[Sqlite, Postgres, Mysql],
            "BEGIN",
            ErrorCode::SqlNotReadOnly,
        ),
        (
            &[Sqlite, Postgres, Mysql],
            "SET x = 1",
            ErrorCode::SqlNotReadOnly,
        ),
        (&[Sqlite], "PRAGMA user_version", ErrorCode::SqlNotReadOnly),
        (
            &[Sqlite],
            "ATTACH DATABASE 'x' AS y",
            ErrorCode::SqlNotReadOnly,
        ),
        (&[Postgres], "COPY t TO '/tmp/x'", ErrorCode::SqlNotReadOnly),
        (
            &[Postgres],
            "SELECT pg_sleep(1)",
            ErrorCode::SqlFunctionNotApproved,
        ),
        (
            &[Postgres],
            "WITH x AS (DELETE FROM t RETURNING *) SELECT * FROM x",
            ErrorCode::SqlNotReadOnly,
        ),
        (
            &[Postgres],
            "SELECT * INTO t2 FROM t",
            ErrorCode::SqlNotReadOnly,
        ),
        (
            &[Postgres],
            "SELECT * FROM t FOR UPDATE",
            ErrorCode::SqlNotReadOnly,
        ),
        (
            &[Mysql],
            "SELECT 1 /*! DROP TABLE t */",
            ErrorCode::SqlNotUnderstood,
        ),
        (
            &[Mysql],
            "INSERT INTO t VALUES (1) /*! ; DROP TABLE t */",
            ErrorCode::SqlNotUnderstood,
        ),
        (&[Mysql], "SELECT @a := 1", ErrorCode::SqlNotReadOnly),
        (
            &[Mysql],
            "LOAD DATA INFILE '/x' INTO TABLE t",
            ErrorCode::SqlNotReadOnly,
        ),
        (
            &[Sqlite, Postgres, Mysql],
            "SELECT 1\0",
            ErrorCode::SqlNotUnderstood,
        ),
    ];
    for (dialects, sql, expected) in cases {
        for dialect in *dialects {
            let got = classify(*dialect, sql);
            assert_eq!(
                code(&got),
                Some(*expected),
                "{} {sql}: {got:?}",
                name(*dialect)
            );
        }
    }
}

fn slices<'a>(sql: &'a str, spans: &[StatementSpan]) -> Vec<&'a str> {
    spans
        .iter()
        .map(|s| &sql[s.start as usize..s.end as usize])
        .collect()
}

fn check_invariants(dialect: Dialect, sql: &str) -> Vec<StatementSpan> {
    let spans = analyze(dialect, sql);
    let mut previous_end = 0u32;
    for span in &spans {
        assert!(span.start < span.end, "{sql:?}: empty span {span:?}");
        assert!(span.start >= previous_end, "{sql:?}: spans overlap");
        assert!(
            (span.end as usize) <= sql.len(),
            "{sql:?}: span past the end"
        );
        assert!(
            sql.is_char_boundary(span.start as usize),
            "{sql:?}: start inside a character"
        );
        assert!(
            sql.is_char_boundary(span.end as usize),
            "{sql:?}: end inside a character"
        );
        let text = &sql[span.start as usize..span.end as usize];
        assert_eq!(
            text,
            text.trim_matches(|c: char| c.is_ascii_whitespace()),
            "{sql:?}: span is not trimmed"
        );
        previous_end = span.end;
    }
    spans
}

#[test]
fn splits_with_byte_offsets() {
    for dialect in ALL {
        let sql = "SELECT 1; SELECT 2";
        let spans = check_invariants(dialect, sql);
        assert_eq!(slices(sql, &spans), ["SELECT 1", "SELECT 2"]);
        assert_eq!(
            (spans[0].start, spans[0].end, spans[1].start, spans[1].end),
            (0, 8, 10, 18)
        );
        assert!(
            spans
                .iter()
                .all(|s| matches!(s.classification, Read { parameters: 0 }))
        );

        let sql = "  \n SELECT 1 ;;  ; /* c */ -- d\n UPDATE t SET a = 1 ;  ";
        let spans = check_invariants(dialect, sql);
        assert_eq!(
            slices(sql, &spans),
            ["SELECT 1", "UPDATE t SET a = 1"],
            "{dialect:?}"
        );
        assert_eq!(spans[1].classification, write("update"));
    }
}

#[test]
fn offsets_are_utf8_bytes() {
    for dialect in ALL {
        let sql = "SELECT 'h\u{e9}llo \u{1f600}'; SELECT \u{4e2d}\u{6587} FROM t; SELECT 3";
        let spans = check_invariants(dialect, sql);
        assert_eq!(spans.len(), 3);
        assert_eq!(slices(sql, &spans)[0], "SELECT 'h\u{e9}llo \u{1f600}'");
        assert_eq!(
            spans[1].start as usize,
            sql.find("SELECT \u{4e2d}").unwrap()
        );
        assert_eq!(spans[2].start as usize, sql.rfind("SELECT 3").unwrap());
    }
}

#[test]
fn semicolons_inside_text_do_not_split() {
    let cases: &[(Dialect, &str, usize)] = &[
        (Sqlite, "SELECT 'a;b'; SELECT 2", 2),
        (Sqlite, "SELECT 'it''s; here'; SELECT 2", 2),
        (Sqlite, "SELECT \"a;b\" FROM t; SELECT 2", 2),
        (Sqlite, "SELECT [a;b] FROM t; SELECT 2", 2),
        (Sqlite, "SELECT `a;b` FROM t; SELECT 2", 2),
        (Sqlite, "SELECT 1 -- ; not a split\n; SELECT 2", 2),
        (Sqlite, "SELECT 1 /* ; */ ; SELECT 2", 2),
        (Sqlite, "SELECT 'a\\'; SELECT 2", 2),
        (Postgres, "SELECT $$a;b$$; SELECT 2", 2),
        (Postgres, "SELECT $tag$a;$$;b$tag$; SELECT 2", 2),
        (Postgres, "SELECT E'a\\';b'; SELECT 2", 2),
        (Postgres, "SELECT 'a\\'; SELECT 2", 2),
        (Postgres, "SELECT 1 /* a /* ; */ ; */; SELECT 2", 2),
        (Postgres, "SELECT \"a;b\"; SELECT 2", 2),
        (Postgres, "SELECT $1; SELECT $2", 2),
        (Postgres, "SELECT a$b; SELECT 2", 2),
        (
            Postgres,
            "DO $body$ BEGIN PERFORM 1; PERFORM 2; END $body$; SELECT 2",
            2,
        ),
        (Mysql, "SELECT 'a\\';b'; SELECT 2", 2),
        (Mysql, "SELECT \"a\\\";b\"; SELECT 2", 2),
        (Mysql, "SELECT `a;b`; SELECT 2", 2),
        (Mysql, "SELECT 1 # ; \n; SELECT 2", 2),
        (Mysql, "SELECT 1 -- ; \n; SELECT 2", 2),
        (Mysql, "SELECT 5--1; SELECT 2", 2),
    ];
    for (dialect, sql, expected) in cases {
        let spans = check_invariants(*dialect, sql);
        assert_eq!(
            spans.len(),
            *expected,
            "{} {sql}: {spans:?}",
            name(*dialect)
        );
    }
}

#[test]
fn one_bad_statement_does_not_swallow_the_next() {
    for dialect in ALL {
        let sql = "SELEC 1; SELECT 2; INSERT INTO; SELECT 3 FROM t";
        let spans = check_invariants(dialect, sql);
        assert_eq!(
            slices(sql, &spans),
            ["SELEC 1", "SELECT 2", "INSERT INTO", "SELECT 3 FROM t"]
        );
        assert_eq!(
            code(&spans[0].classification),
            Some(ErrorCode::SqlNotUnderstood)
        );
        assert!(matches!(spans[1].classification, Read { .. }));
        assert!(code(&spans[2].classification).is_some());
        assert!(matches!(spans[3].classification, Read { .. }));
    }
}

#[test]
fn unfinished_text_runs_to_the_end_and_is_refused() {
    for dialect in ALL {
        for sql in [
            "SELECT 1; SELECT 'abc",
            "SELECT 1; SELECT \"abc",
            "SELECT 1; SELECT `abc",
        ] {
            let spans = check_invariants(dialect, sql);
            assert!(!spans.is_empty());
            assert!(
                matches!(spans[0].classification, Read { .. }),
                "{dialect:?} {sql}"
            );
            if dialect != Postgres || !sql.contains('`') {
                let last = spans.last().unwrap();
                assert_eq!(last.end as usize, sql.len(), "{dialect:?} {sql}");
            }
        }
    }
    let spans = check_invariants(Postgres, "SELECT 1; SELECT $$abc");
    assert_eq!(spans.len(), 2);
    assert!(code(&spans[1].classification).is_some());
    let spans = check_invariants(Postgres, "SELECT 1; SELECT 1 /* open");
    assert!(code(&spans[1].classification).is_some());
}

#[test]
fn comments_only_make_no_statement() {
    for dialect in ALL {
        assert!(analyze(dialect, "").is_empty());
        assert!(analyze(dialect, "  \n\t ").is_empty());
        assert!(analyze(dialect, ";;;").is_empty());
        assert!(analyze(dialect, "-- one\n/* two */\n").is_empty());
    }
    assert!(analyze(Mysql, "# note\n").is_empty());
}

#[test]
fn executable_comments_are_statements_and_are_refused() {
    let spans = check_invariants(Mysql, "/*! DROP TABLE t */; SELECT 1");
    assert_eq!(spans.len(), 2);
    assert!(code(&spans[0].classification).is_some());
    assert!(matches!(spans[1].classification, Read { .. }));
    let spans = check_invariants(Mysql, "SELECT 1 /*!50000 ; DROP TABLE t */");
    assert_eq!(spans.len(), 1);
    assert!(code(&spans[0].classification).is_some());
}

#[test]
fn spans_carry_their_own_classification() {
    let sql = "SELECT ?; DELETE FROM t; DROP TABLE t; SELECT sleep(1)";
    let spans = check_invariants(Mysql, sql);
    assert_eq!(spans[0].classification, Read { parameters: 1 });
    assert_eq!(spans[1].classification, write("delete"));
    assert_eq!(spans[2].classification, write("drop table"));
    assert_eq!(
        code(&spans[3].classification),
        Some(ErrorCode::SqlFunctionNotApproved)
    );
}

#[test]
fn hostile_scripts_keep_the_invariants() {
    let scripts = [
        "\u{feff}SELECT 1;\u{2028}SELECT 2",
        "SELECT 1;\u{0}SELECT 2",
        "';;'; ';",
        "\";\"; \";",
        "/*;*/;/*",
        "-- ;\n--;\n;",
        "$$;$$;$a$;$a$;$",
        "SELECT '\u{1f600}'; \u{1f600}",
        ";\u{e9};\u{e9}",
        "`;`;`",
        "[;];[",
        "\\;\\;",
        "SELECT '\\",
        "E'\\",
        "\u{e9}",
    ];
    for dialect in ALL {
        for sql in scripts {
            check_invariants(dialect, sql);
        }
    }
}

#[test]
fn many_statements_are_fast_enough() {
    let sql = "SELECT 1;\n".repeat(20_000);
    for dialect in ALL {
        let spans = analyze(dialect, &sql);
        assert_eq!(spans.len(), 20_000);
    }
}

#[test]
fn oversized_scripts_get_one_refusal() {
    let sql = format!("SELECT 1;{}", " ".repeat(33 << 20));
    let spans = analyze(Sqlite, &sql);
    assert_eq!(spans.len(), 1);
    assert!(code(&spans[0].classification).is_some());
}
