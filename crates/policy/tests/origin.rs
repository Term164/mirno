#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Which rows and columns of a table a result shows, and how names and texts are written for a
//! change of them.

use mirno_contracts::{Dialect, Dialect::Mysql, Dialect::Postgres, Dialect::Sqlite};
use mirno_policy::{ShownColumn, quoted_name, read_change, row_origin, text_literal};
use sqlparser::ast::{Expr, Statement, Value};

const ALL: [Dialect; 3] = [Sqlite, Postgres, Mysql];

fn named(name: &str) -> ShownColumn {
    ShownColumn::Named(name.to_owned())
}

#[test]
fn plain_columns_of_one_table_are_traced() {
    for dialect in ALL {
        let found = row_origin(
            dialect,
            "SELECT id, a.plan AS p, upper(plan), a.*, * FROM core.accounts AS a \
             WHERE id IN (SELECT account_id FROM events) ORDER BY p LIMIT 10",
        )
        .unwrap();
        assert_eq!(
            (found.table.schema.as_str(), found.table.name.as_str()),
            ("core", "accounts")
        );
        assert_eq!(
            found.columns,
            [
                named("id"),
                named("plan"),
                ShownColumn::Computed,
                ShownColumn::Every,
                ShownColumn::Every
            ]
        );
    }
}

/// An alias is what the result calls a column. It says nothing about where the value is from.
#[test]
fn a_swapped_alias_does_not_change_where_a_value_is_from() {
    let found = row_origin(Sqlite, "SELECT name AS id, id AS name FROM accounts").unwrap();
    assert_eq!(found.columns, [named("name"), named("id")]);
}

#[test]
fn a_table_is_named_as_the_engine_reads_it() {
    let columns = |dialect, sql| row_origin(dialect, sql).unwrap().columns;
    assert_eq!(
        columns(Postgres, "SELECT Accounts.ID FROM accounts"),
        [named("id")]
    );
    assert_eq!(
        columns(Mysql, "SELECT Accounts.ID FROM accounts"),
        [named("ID")]
    );
    assert_eq!(
        columns(Postgres, "SELECT core.accounts.id FROM core.accounts"),
        [named("id")]
    );
    // A field of a value, or another table. Neither is a column of this one.
    assert_eq!(
        columns(
            Postgres,
            "SELECT \"Accounts\".id, address.city FROM accounts"
        ),
        [ShownColumn::Computed, ShownColumn::Computed]
    );
    // An alias hides the name of the table.
    assert_eq!(
        columns(Postgres, "SELECT accounts.id FROM accounts AS a"),
        [ShownColumn::Computed]
    );
}

#[test]
fn rows_that_are_not_rows_of_one_table_are_refused_with_a_reason() {
    for (sql, part) in [
        (
            "SELECT a.id FROM a JOIN b ON a.id = b.id",
            "more than one table",
        ),
        ("SELECT a.id FROM a, b", "more than one table"),
        ("SELECT id FROM a UNION ALL SELECT id FROM b", "combines"),
        ("SELECT DISTINCT id FROM a", "combines"),
        ("SELECT id FROM a GROUP BY id", "combines"),
        ("SELECT max(id) FROM a HAVING max(id) > 1", "combines"),
        ("WITH a AS (SELECT 1 AS id) SELECT id FROM a", "cannot tell"),
        ("SELECT id FROM (SELECT id FROM a) AS a", "cannot tell"),
        ("SELECT 1", "do not come from a table"),
        ("UPDATE a SET id = 1", "cannot tell"),
        ("SELECT id FROM a; SELECT id FROM b", "cannot tell"),
    ] {
        for dialect in ALL {
            let reason = row_origin(dialect, sql).unwrap_err();
            assert!(reason.contains(part), "{sql}: {reason}");
        }
    }
    let reason = row_origin(
        Postgres,
        "SELECT x.id FROM jsonb_to_recordset('[]') AS x(id int)",
    );
    assert!(reason.is_err());
}

const TEXTS: [&str; 16] = [
    "",
    "plain",
    "it's",
    "''",
    "'''",
    "a''b",
    "a\\'b",
    "\\",
    "\\'",
    "c:\\new\\table",
    "'; DROP TABLE accounts; --",
    "/*! 1 */ -- # ?",
    "line\r\nline\n\ttab",
    "$1 $tag$ :name @x",
    "🌅 č ß \u{202e}",
    "ends with '",
];

/// What a literal of [`text_literal`] stands for, read by the same parser as the check.
fn value_of(dialect: Dialect, literal: &str) -> String {
    let parser: Box<dyn sqlparser::dialect::Dialect> = match dialect {
        Sqlite => Box::new(sqlparser::dialect::SQLiteDialect {}),
        Postgres => Box::new(sqlparser::dialect::PostgreSqlDialect {}),
        Mysql => Box::new(sqlparser::dialect::MySqlDialect {}),
    };
    let sql = format!("UPDATE t SET a = {literal}");
    let Statement::Update(update) = sqlparser::parser::Parser::parse_sql(parser.as_ref(), &sql)
        .unwrap()
        .remove(0)
    else {
        panic!("{sql}");
    };
    fn text(expr: &Expr) -> String {
        match expr {
            Expr::Nested(inner) => text(inner),
            Expr::BinaryOp { left, right, .. } => text(left) + &text(right),
            Expr::Convert { expr, .. } => text(expr),
            Expr::Value(value) => match &value.value {
                Value::SingleQuotedString(text) | Value::EscapedStringLiteral(text) => text.clone(),
                Value::HexStringLiteral(hex) => {
                    let bytes = (0..hex.len())
                        .step_by(2)
                        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                        .collect();
                    String::from_utf8(bytes).unwrap()
                }
                other => panic!("{other:?}"),
            },
            other => panic!("{other:?}"),
        }
    }
    text(&update.assignments[0].value)
}

#[test]
fn any_text_is_written_so_that_the_check_reads_it_back() {
    for dialect in ALL {
        for text in TEXTS {
            let literal = text_literal(dialect, text).unwrap();
            assert_eq!(value_of(dialect, &literal), text, "{dialect:?} {literal}");
            let sql = format!(
                "UPDATE {} SET a = CASE WHEN b = {literal} THEN {literal} ELSE a END",
                quoted_name(dialect, "odd `\" name")
            );
            let found = read_change(dialect, &sql)
                .unwrap_or_else(|error| panic!("{dialect:?} {sql}: {error}"));
            assert_eq!(found.table.name, "odd `\" name");
            // What is run is written out of the parsed statement, so it has to hold the same.
            assert!(
                found.assignments[0].1.contains(&literal),
                "{:?}",
                found.assignments
            );
        }
        assert_eq!(text_literal(dialect, "a\0b"), None);
    }
}
