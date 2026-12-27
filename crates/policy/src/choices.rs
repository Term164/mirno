//! Reads which values a column can hold out of its CHECK conditions, so that a person can pick one.
//!
//! Only a condition that is nothing but a list of values counts, such as `status IN ('on', 'off')`.
//! What this finds is a help for the editor. Whether a value is taken is up to the database.

use mirno_contracts::Dialect;
use sqlparser::ast::{
    Array, BinaryOperator, ColumnOption, CreateTable, Expr, Ident, InTarget, Statement,
    TableConstraint, UnaryOperator, Value,
};
use sqlparser::parser::Parser;

use crate::dialect::DialectRules;
use crate::limits::MAX_NESTING;
use crate::names::ident_name;
use crate::prepare::{on_worker, parse_single, refuse_unreliable_text, tokenize};
use crate::{ColumnChoices, TableCheck};

/// Takes off what says nothing about the value: parentheses, casts and character sets.
fn bare(mut expr: &Expr) -> &Expr {
    while let Expr::Nested(inner)
    | Expr::Cast { expr: inner, .. }
    | Expr::Prefixed { value: inner, .. } = expr
    {
        expr = inner;
    }
    expr
}

fn literal(expr: &Expr) -> Option<String> {
    match bare(expr) {
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) => Some(text.clone()),
            Value::Number(digits, false) => Some(digits.clone()),
            _ => None,
        },
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => match bare(expr) {
            Expr::Value(value) => match &value.value {
                Value::Number(digits, false) => Some(format!("-{digits}")),
                _ => None,
            },
            _ => None,
        },
        _ => None,
    }
}

/// The column and the values of `column IN (…)`, or of `column = ANY (ARRAY[…])`, which is how
/// PostgreSQL writes the same down.
fn listed(condition: &Expr) -> Option<(&Ident, Vec<String>)> {
    let (column, list) = match bare(condition) {
        Expr::In {
            expr,
            target: InTarget::List(list),
            negated: false,
            global: false,
        } => (expr, list),
        Expr::AnyOp {
            left,
            compare_op: BinaryOperator::Eq,
            right,
            is_some: _,
        } => match bare(right) {
            Expr::Array(Array { elem, .. }) => (left, elem),
            _ => return None,
        },
        _ => return None,
    };
    let Expr::Identifier(column) = bare(column) else {
        return None;
    };
    let mut values: Vec<String> = Vec::with_capacity(list.len());
    for value in list {
        let value = literal(value)?;
        if !values.contains(&value) {
            values.push(value);
        }
    }
    (!values.is_empty()).then_some((column, values))
}

fn choices(dialect: Dialect, condition: &Expr) -> Option<ColumnChoices> {
    let (column, values) = listed(condition)?;
    Some(ColumnChoices {
        column: ident_name(dialect, column),
        values,
    })
}

fn is_reliable(dialect: Dialect, sql: &str) -> bool {
    refuse_unreliable_text(dialect, sql).is_ok() && tokenize(dialect, sql).is_ok()
}

/// See [`crate::choices_of_condition`].
pub(crate) fn of_condition(dialect: Dialect, condition: &str) -> Option<ColumnChoices> {
    on_worker(|| {
        if !is_reliable(dialect, condition) {
            return None;
        }
        let rules = DialectRules::of(dialect).parser();
        let mut parser = Parser::new(rules.as_ref())
            .with_recursion_limit(MAX_NESTING)
            .try_with_sql(condition)
            .ok()?;
        let expr = parser.parse_expr().ok()?;
        // Text after the condition would mean that it was not read as it was meant.
        if parser.peek_token().token != sqlparser::tokenizer::Token::EOF {
            return None;
        }
        choices(dialect, &expr)
    })
    .ok()
    .flatten()
}

/// The conditions that a CREATE TABLE puts on its rows and that the engine enforces.
fn conditions(create: &CreateTable) -> impl Iterator<Item = (Option<&Ident>, &Expr)> {
    let of_columns = create
        .columns
        .iter()
        .flat_map(|column| &column.options)
        .filter_map(|option| match &option.option {
            ColumnOption::Check(check) => {
                Some((check.name.as_ref().or(option.name.as_ref()), check))
            }
            _ => None,
        });
    let of_table = create.constraints.iter().filter_map(|constraint| {
        if let TableConstraint::Check(check) = constraint {
            Some((check.name.as_ref(), check))
        } else {
            None
        }
    });
    of_columns
        .chain(of_table)
        .filter(|(_, check)| check.enforced != Some(false))
        .map(|(name, check)| (name, check.expr.as_ref()))
}

/// See [`crate::checks_of_table`].
pub(crate) fn checks_of_table(dialect: Dialect, create: &str) -> Vec<TableCheck> {
    on_worker(|| {
        if !is_reliable(dialect, create) {
            return Vec::new();
        }
        let Ok(Statement::CreateTable(table)) = parse_single(dialect, create) else {
            return Vec::new();
        };
        conditions(&table)
            .map(|(name, condition)| TableCheck {
                name: name.map(|name| name.value.clone()),
                condition: condition.to_string(),
                choices: choices(dialect, condition),
            })
            .collect()
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::Dialect::{Mysql, Postgres, Sqlite};

    fn found(dialect: Dialect, condition: &str) -> Option<(String, Vec<String>)> {
        of_condition(dialect, condition).map(|found| (found.column, found.values))
    }

    fn some(column: &str, values: &[&str]) -> Option<(String, Vec<String>)> {
        let values = values.iter().map(|value| (*value).to_owned()).collect();
        Some((column.to_owned(), values))
    }

    #[test]
    fn a_list_is_read_as_each_database_writes_it_down() {
        for (dialect, condition) in [
            (Sqlite, "status IN ('on', 'it''s off')"),
            (Mysql, "(`status` in (_utf8mb4'on',_utf8mb4'it''s off'))"),
            (
                Postgres,
                "(status = ANY (ARRAY['on'::text, 'it''s off'::text]))",
            ),
            (
                Postgres,
                "((status)::text = ANY ((ARRAY['on'::character varying, 'it''s off'::character varying])::text[]))",
            ),
        ] {
            assert_eq!(
                found(dialect, condition),
                some("status", &["on", "it's off"]),
                "{condition}"
            );
        }
        assert_eq!(
            found(Postgres, "(\"Level\" = ANY (ARRAY[1, 2, '-1'::integer]))"),
            some("Level", &["1", "2", "-1"])
        );
        assert_eq!(
            found(Sqlite, "level IN (-1, 0, 1, 1)"),
            some("level", &["-1", "0", "1"])
        );
    }

    #[test]
    fn anything_more_than_a_list_of_values_is_no_choice() {
        for condition in [
            "status NOT IN ('on')",
            "status IN ('on', NULL)",
            "status IN ('on', other)",
            "status IN (\"on\")",
            "status IN (SELECT name FROM states)",
            "lower(status) IN ('on')",
            "status IN ('on') OR id > 5",
            "status IN ('on') AND id > 5",
            "status IN ('on') extra (",
            "status <> 'on'",
            "status IN ('on",
            "",
        ] {
            assert_eq!(found(Sqlite, condition), None, "{condition}");
        }
        assert_eq!(found(Postgres, "(level > ANY (ARRAY[1, 2]))"), None);
        assert_eq!(found(Postgres, "(level = ANY (levels))"), None);
    }

    #[test]
    fn a_table_says_it_beside_the_column_or_at_its_end() {
        let table = "CREATE TABLE t (\n  id INTEGER PRIMARY KEY, -- key\n  a TEXT NOT NULL CHECK (a IN ('x', 'y')),\n  \
             [b c] INT DEFAULT 1 CHECK (length(a) < 9),\n  CONSTRAINT known CHECK ([b c] IN (1, 2)))";
        let found: Vec<_> = checks_of_table(Sqlite, table)
            .into_iter()
            .map(|check| {
                let lists = check.choices.map(|found| (found.column, found.values));
                (check.name, check.condition, lists)
            })
            .collect();
        assert_eq!(
            found,
            [
                (None, "a IN ('x', 'y')".to_owned(), some("a", &["x", "y"])),
                (None, "length(a) < 9".to_owned(), None),
                (
                    Some("known".to_owned()),
                    "[b c] IN (1, 2)".to_owned(),
                    some("b c", &["1", "2"])
                ),
            ]
        );
        assert!(checks_of_table(Sqlite, "CREATE TABLE t AS SELECT 1").is_empty());
        assert!(checks_of_table(Sqlite, "not a table (").is_empty());
    }
}
