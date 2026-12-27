//! How one table connects to the others, shown as a map.

use super::super::data::{data, fill};
use super::super::read;
use super::super::turn::{Halt, Turn};
use super::unreadable;
use mirno_contracts::{CatalogTable, TableRef, ToolCall};

pub(super) async fn run(turn: &mut Turn<'_>) -> Result<(), Halt> {
    let text = &data().text.relationships;
    let connection_id = turn.connection.id.clone();
    let asked = TableRef {
        // Without a schema, Mirno takes the default one.
        schema: turn.connection.schema.clone().unwrap_or_default(),
        name: text.table.clone(),
    };
    let out = turn
        .call(
            &data().text.actions.show_relationships,
            ToolCall::ShowRelationships {
                connection_id,
                tables: vec![asked],
            },
        )
        .await?;
    let tables = read::tables(&out).ok_or_else(|| unreadable("The definitions"))?;
    let points = |table: &&CatalogTable| {
        table
            .foreign_keys
            .iter()
            .any(|key| key.referenced_table.ends_with(text.table.as_str()))
    };
    let pointing: Vec<String> = tables
        .iter()
        .filter(points)
        .map(|table| table.name.clone())
        .collect();
    let verb = if pointing.len() == 1 {
        "points"
    } else {
        "point"
    };
    let template = if pointing.is_empty() {
        &text.none
    } else {
        &text.answer
    };
    let answer = fill(
        template,
        &[
            ("tables", &pointing.join(", ")),
            ("verb", verb),
            ("table", &text.table),
        ],
    );
    turn.say_all(&[answer]).await
}
