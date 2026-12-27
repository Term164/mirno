//! A change of rows of an attached tab, said in one fixed form: set this to that where this is that.

use super::super::data::{data, fill, grouped, plural};
use super::super::read;
use super::super::sql;
use super::super::turn::{Halt, Turn};
use super::{result_of, run_read, unreadable};
use crate::{AttachedQuery, Prompt};
use mirno_contracts::{ColumnType, Dialect, ResultColumn, ToolCall};

const QUERY: &str = "The query for the rows";

/// What a person asked to change, in their words.
#[derive(Debug, PartialEq)]
struct Wish<'a> {
    column: &'a str,
    value: &'a str,
    by: &'a str,
    is: &'a str,
}

pub(in super::super) fn fits(prompt: &Prompt) -> bool {
    !prompt.attached.is_empty() && wish(&prompt.text).is_some()
}

/// Reads `Set status to inactive where id is 3`.
fn wish(text: &str) -> Option<Wish<'_>> {
    let text = text.lines().next()?.trim().trim_end_matches('.');
    let rest = text
        .get(..4)
        .filter(|start| start.eq_ignore_ascii_case("set "))
        .and_then(|_| text.get(4..))?;
    let (column, rest) = rest.split_once(" to ")?;
    let (value, rest) = rest.split_once(" where ")?;
    let (by, is) = rest.split_once(" is ")?;
    let wish = Wish {
        column: column.trim(),
        value: value.trim(),
        by: by.trim(),
        is: is.trim(),
    };
    [wish.column, wish.value, wish.by, wish.is]
        .iter()
        .all(|part| !part.is_empty())
        .then_some(wish)
}

fn column<'a>(query: &'a AttachedQuery, name: &str) -> Option<&'a ResultColumn> {
    query
        .columns
        .iter()
        .find(|c| c.name.eq_ignore_ascii_case(name))
}

/// A value as the column takes it: a number stands bare, and anything else is a text.
fn literal(dialect: Dialect, column: &ResultColumn, value: &str) -> String {
    let number = matches!(
        column.column_type,
        ColumnType::Int | ColumnType::Decimal | ColumnType::Float
    ) && value.parse::<f64>().is_ok();
    if number {
        value.to_owned()
    } else {
        sql::text_literal(dialect, value)
    }
}

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.attached_change;
    let query = turn.attached.iter().find_map(|tab| tab.query.as_ref());
    let Some((query, wish)) = query.zip(wish(turn.question)) else {
        return turn.say_all(std::slice::from_ref(&text.no_query)).await;
    };
    let (Some(target), Some(by), Some(table)) = (
        column(query, wish.column),
        column(query, wish.by),
        sql::only_table(&query.sql),
    ) else {
        return turn.say_all(std::slice::from_ref(&text.unknown)).await;
    };
    let dialect = turn.connection.dialect;
    let condition = format!(
        "{} = {}",
        sql::identifier(dialect, &by.name),
        literal(dialect, by, wish.is)
    );
    let out = run_read(
        turn,
        sql::matching_count(&table, &condition),
        &text.query_title,
        &text.query_note,
    )
    .await?;
    let result = result_of(&out, QUERY)?;
    let count = result
        .rows
        .first()
        .and_then(|row| read::integer(row.first()?))
        .ok_or_else(|| unreadable(QUERY))?;
    if count == 0 {
        return turn.say_all(std::slice::from_ref(&text.none)).await;
    }

    let vars = [
        ("column", target.name.as_str()),
        ("value", wish.value),
        ("count", &grouped(count)),
        ("noun", &plural(count, "row", "rows")),
    ];
    let connection_id = turn.connection.id.clone();
    turn.call(
        &data().text.actions.propose_change,
        ToolCall::ProposeChange {
            connection_id,
            title: fill(&text.title, &vars),
            intent: fill(&text.intent, &vars),
            sql: format!(
                "UPDATE {table} SET {} = {} WHERE {condition}",
                sql::identifier(dialect, &target.name),
                literal(dialect, target, wish.value)
            ),
        },
    )
    .await?;
    turn.say_all(&[fill(&text.drafted, &vars)]).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_names_what_to_set_and_where() {
        assert_eq!(
            wish("Set status to not active where id is 3."),
            Some(Wish {
                column: "status",
                value: "not active",
                by: "id",
                is: "3"
            })
        );
        for other in [
            "Settle the accounts",
            "Set status to inactive",
            "Set  to x where id is 3",
            "",
        ] {
            assert_eq!(wish(other), None, "{other}");
        }
    }
}
