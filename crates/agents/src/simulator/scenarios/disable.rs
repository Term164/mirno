//! Finds the active test accounts and drafts a change that disables them. It runs nothing.

use super::super::data::{data, fill, join_names, plural};
use super::super::turn::{Halt, Turn};
use super::super::{read, sql};
use super::{accounts, partial, result_of, run_read, unreadable};
use mirno_contracts::ToolCall;

const QUERY: &str = "The test account query";

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.disable_test_accounts;
    turn.say(&text.lead).await?;
    let accounts = accounts(turn).await?;

    let statement = sql::active_test_accounts(accounts.shape, &accounts.name);
    let out = run_read(turn, statement, &text.query_title, &text.query_note).await?;
    let result = result_of(&out, QUERY)?;
    let mut ids: Vec<i64> = result
        .rows
        .iter()
        .map(|row| read::integer(result.cell(row, "id")?))
        .collect::<Option<_>>()
        .ok_or_else(|| unreadable(QUERY))?;
    if !result.complete() {
        return turn.say_all(&[partial(&text.partial, &result)]).await;
    }
    if ids.is_empty() {
        return turn.say_all(std::slice::from_ref(&text.none)).await;
    }
    ids.sort_unstable();
    ids.dedup();

    let count = ids.len() as i64;
    let noun = plural(count, "account", "accounts");
    let id_list = join_names(&ids.iter().map(i64::to_string).collect::<Vec<_>>());
    let vars = [
        ("count", count.to_string()),
        ("noun", noun.clone()),
        ("ids", id_list.clone()),
    ];
    let vars: Vec<(&str, &str)> = vars.iter().map(|(k, v)| (*k, v.as_str())).collect();

    let connection_id = turn.connection.id.clone();
    let action = &data().text.actions.propose_change;
    turn.call(
        action,
        ToolCall::ProposeChange {
            connection_id,
            title: fill(&text.proposal_title, &vars),
            intent: fill(&text.proposal_intent, &vars),
            sql: sql::disable_accounts(&accounts.name, &ids),
        },
    )
    .await?;

    let mut paragraphs = vec![fill(&text.found, &vars)];
    if ids.len() != data().test_accounts as usize {
        paragraphs.push(fill(&text.expected, &vars));
    }
    paragraphs.push(fill(&text.drafted, &vars));
    paragraphs.push(text.unchanged.clone());
    turn.say_all(&paragraphs).await
}
