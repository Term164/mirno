//! Any other question. The simulator says what it is and what it can see.

use super::super::data::{data, fill, join_names, plural};
use super::super::read;
use super::super::turn::{Halt, Turn};
use mirno_contracts::ToolCall;

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text;
    let listed = turn
        .call(&text.actions.list_targets, ToolCall::ListTargets {})
        .await?;
    let target_names: Vec<String> = read::targets(&listed)
        .map(|t| t.iter().map(|t| t.name.clone()).collect())
        .unwrap_or_default();

    let connection_id = turn.connection.id.clone();
    let schema = turn
        .try_call(ToolCall::SearchSchema {
            connection_id,
            query: String::new(),
        })
        .await?;
    let table_names: Vec<String> = schema
        .ok()
        .and_then(|out| read::tables(&out).map(|t| t.iter().map(|t| t.name.clone()).collect()))
        .unwrap_or_default();

    let fb = &text.fallback;
    let mut paragraphs = vec![format!("{} {}", text.identity, fb.cannot)];
    if !target_names.is_empty() {
        let count = target_names.len() as i64;
        paragraphs.push(fill(
            &fb.targets,
            &[
                ("count", &count.to_string()),
                ("targetNoun", &plural(count, "target", "targets")),
                ("targets", &join_names(&target_names)),
            ],
        ));
    }
    let target = turn.connection.name.clone();
    if table_names.is_empty() {
        paragraphs.push(fill(&fb.no_tables, &[("target", &target)]));
    } else {
        let count = table_names.len() as i64;
        paragraphs.push(fill(
            &fb.tables,
            &[
                ("target", &target),
                ("count", &count.to_string()),
                ("tableNoun", &plural(count, "table", "tables")),
                ("tables", &join_names(&table_names)),
            ],
        ));
    }
    let examples: Vec<String> = data()
        .examples
        .iter()
        .map(|p| fill(&fb.example, &[("prompt", p)]))
        .collect();
    paragraphs.push(format!("{}\n{}", fb.suggest, examples.join("\n")));
    turn.say_all(&paragraphs).await
}
