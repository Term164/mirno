//! Two questions that exist to be stopped and to fail.

use super::super::data::{data, fill, grouped};
use super::super::turn::{Halt, Turn, classify};
use super::super::{read, sql};
use super::{dialect, result_of, run_read, unreadable};
use mirno_contracts::{ErrorCode, ToolCall};

pub(super) async fn slow_count(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.slow_count;
    turn.say(&text.lead).await?;

    let connection_id = turn.connection.id.clone();
    let action = &data().text.actions.describe_activity;
    let described = turn
        .try_call(ToolCall::DescribeTable {
            connection_id,
            schema: None,
            table: "activity_samples".to_owned(),
        })
        .await?;
    let table = match described {
        Ok(out) => read::tables(&out)
            .and_then(|tables| read::find_table(tables, "activity_samples"))
            .cloned()
            .ok_or_else(|| unreadable("The activity samples table definition"))?,
        Err(error) if error.code == ErrorCode::NotFound => {
            let target = turn.connection.name.clone();
            return turn
                .say_all(&[fill(&text.missing_table, &[("target", &target)])])
                .await;
        }
        Err(error) => return Err(classify(action, error)),
    };
    let key = table
        .columns
        .iter()
        .find(|c| c.primary_key_position == Some(1))
        .or_else(|| {
            table
                .columns
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case("id"))
        })
        .filter(|c| c.database_type.to_lowercase().contains("int"))
        .ok_or_else(|| unreadable("The activity samples key"))?;
    let name = sql::qualified(dialect(turn), &table.schema, &table.name);
    let statement = sql::slow_pair_count(&name, &sql::identifier(dialect(turn), &key.name));
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = result_of(&out, "The count")?;
    let count = result
        .rows
        .first()
        .and_then(|row| read::integer(result.cell(row, "matching_pairs")?))
        .ok_or_else(|| unreadable("The count"))?;
    turn.say_all(&[fill(&text.answer, &[("count", &grouped(count))])])
        .await
}

pub(super) async fn failing_query(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.failing_query;
    turn.say(&text.lead).await?;
    let statement = sql::missing_table_read(&text.table);
    run_read(turn, statement, &text.query_title, &text.query_note).await?;
    turn.say_all(std::slice::from_ref(&text.unexpected)).await
}
