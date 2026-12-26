//! Questions about the one thing a person has in front of them: a statement, a table, a
//! change or the areas of a map.

use super::super::data::{data, fill, join_names, plural};
use super::super::read;
use super::super::sql::{self, Statement};
use super::super::turn::{Halt, Turn, sentence};
use super::{describe, run_read, unreadable};
use crate::Topic;
use mirno_contracts::{AreaName, CatalogTable, ExplainNode, TableRef, ToolCall};

pub(super) async fn run(turn: &mut Turn<'_>, topic: &Topic) -> Result<(), Halt> {
    match topic {
        Topic::Statement {
            sql,
            params,
            problem: Some(_),
        } => {
            let broken = Statement {
                sql: sql.clone(),
                params: params.clone(),
            };
            repair(turn, broken).await
        }
        Topic::Statement { sql, params, .. } => {
            let statement = Statement {
                sql: sql.clone(),
                params: params.clone(),
            };
            plan(turn, statement).await
        }
        Topic::Table(table) => describe_one(turn, table).await,
        Topic::Change { sql, rows } => change(turn, sql, *rows).await,
        Topic::Areas(areas) => name_areas(turn, areas).await,
    }
}

/// Every table the agent may know about.
async fn definitions(turn: &mut Turn<'_>) -> Result<Vec<CatalogTable>, Halt> {
    let connection_id = turn.connection.id.clone();
    let out = turn
        .call(
            &data().text.actions.search_schema,
            ToolCall::SearchSchema {
                connection_id,
                query: String::new(),
            },
        )
        .await?;
    read::tables(&out)
        .map(<[CatalogTable]>::to_vec)
        .ok_or_else(|| unreadable("The definitions"))
}

/// Finds misspelled names and words, and runs the statement with them put right.
async fn repair(turn: &mut Turn<'_>, broken: Statement) -> Result<(), Halt> {
    let text = &data().text.about_statement;
    turn.say(&text.lead).await?;
    let tables = definitions(turn).await?;
    let names: Vec<&str> = tables
        .iter()
        .flat_map(|t| {
            std::iter::once(t.name.as_str()).chain(t.columns.iter().map(|c| c.name.as_str()))
        })
        .collect();
    let (sql, changes) = sql::respelled(&broken.sql, &names);
    if changes.is_empty() {
        return turn.say_all(std::slice::from_ref(&text.not_found)).await;
    }
    let what = join_names(
        &changes
            .iter()
            .map(|(from, to)| fill(&text.change, &[("from", from), ("to", to)]))
            .collect::<Vec<_>>(),
    );
    let note = fill(&text.note, &[("changes", &what)]);
    let fixed = Statement {
        sql,
        params: broken.params,
    };
    run_read(turn, fixed, &text.title, &note).await?;
    turn.say_all(&[note, text.runs.clone()]).await
}

/// Reads the plan and says whether a table is read from start to end.
async fn plan(turn: &mut Turn<'_>, statement: Statement) -> Result<(), Halt> {
    let text = &data().text.about_plan;
    let connection_id = turn.connection.id.clone();
    let out = turn
        .call(
            &data().text.actions.explain_query,
            ToolCall::ExplainQuery {
                connection_id,
                sql: statement.sql,
                params: statement.params,
            },
        )
        .await?;
    let plan = read::plan(&out).ok_or_else(|| unreadable("The plan"))?;
    let mut steps = Vec::new();
    walk(&plan.nodes, &mut steps);
    let whole: Vec<String> = steps
        .iter()
        .filter(|node| reads_everything(node))
        .map(|node| match &node.detail {
            Some(detail) => format!("`{} {detail}`", node.label),
            None => format!("`{}`", node.label),
        })
        .collect();
    let count = steps.len() as i64;
    let first = fill(
        &text.steps,
        &[
            ("count", &count.to_string()),
            ("noun", &plural(count, "step", "steps")),
        ],
    );
    let rest = if whole.is_empty() {
        text.narrow.clone()
    } else {
        fill(&text.whole, &[("steps", &join_names(&whole))])
    };
    turn.say_all(&[first, rest, text.estimate.clone()]).await
}

fn walk<'a>(nodes: &'a [ExplainNode], into: &mut Vec<&'a ExplainNode>) {
    for node in nodes {
        into.push(node);
        walk(&node.children, into);
    }
}

/// A step that goes through all of a table: `SCAN` in SQLite, `Seq Scan` in PostgreSQL and
/// `Table scan` in MySQL. A scan of an index is not one.
fn reads_everything(node: &ExplainNode) -> bool {
    let words = format!("{} {}", node.label, node.detail.as_deref().unwrap_or("")).to_lowercase();
    (words.starts_with("scan ") || words.contains("seq scan") || words.contains("table scan"))
        && !words.contains("index")
}

async fn describe_one(turn: &mut Turn<'_>, asked: &TableRef) -> Result<(), Halt> {
    let text = &data().text.about_table;
    let table = describe(turn, &data().text.actions.describe_table, asked).await?;
    let keys: Vec<String> = table
        .columns
        .iter()
        .filter(|c| c.primary_key_position.is_some())
        .map(|c| format!("`{}`", c.name))
        .collect();
    let count = table.columns.len() as i64;
    let mut said = vec![fill(
        &text.columns,
        &[
            ("table", &table.name),
            ("count", &count.to_string()),
            ("noun", &plural(count, "column", "columns")),
        ],
    )];
    if !keys.is_empty() {
        said.push(fill(&text.key, &[("key", &join_names(&keys))]));
    }
    let mut paragraphs = vec![said.join(" ")];
    let points: Vec<String> = table
        .foreign_keys
        .iter()
        .map(|key| {
            fill(
                &text.points,
                &[
                    ("columns", &key.columns.join(", ")),
                    ("other", &key.referenced_table),
                ],
            )
        })
        .collect();
    paragraphs.push(if points.is_empty() {
        text.alone.clone()
    } else {
        points.join(" ")
    });
    turn.say_all(&paragraphs).await
}

/// Makes a name of the table each area is known by: `order_items` becomes "Order items".
async fn name_areas(turn: &mut Turn<'_>, areas: &[Vec<TableRef>]) -> Result<(), Halt> {
    let names: Vec<AreaName> = areas
        .iter()
        .filter_map(|tables| tables.first())
        .map(|table| AreaName {
            table: table.clone(),
            name: in_words(&table.name),
        })
        .collect();
    let count = names.len() as i64;
    let connection_id = turn.connection.id.clone();
    let call = ToolCall::SuggestAreaNames {
        connection_id,
        names,
    };
    turn.call(&data().text.actions.suggest_area_names, call)
        .await?;
    let said = fill(
        &data().text.about_areas.answer,
        &[
            ("count", &count.to_string()),
            ("noun", &plural(count, "area", "areas")),
        ],
    );
    turn.say_all(&[said]).await
}

fn in_words(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut letters = words.trim().chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// Goes by the words of the statement alone, and names what a person has to look at.
async fn change(turn: &mut Turn<'_>, statement: &str, rows: Option<usize>) -> Result<(), Halt> {
    let text = &data().text.about_change;
    let words: Vec<String> = sql::words(statement)
        .into_iter()
        .map(|(_, word)| word.to_lowercase())
        .collect();
    let narrowed = words.iter().any(|w| w == "where");
    let first = match words.first().map(String::as_str) {
        Some("delete") => &text.deletes,
        Some("insert") => &text.inserts,
        _ => &text.updates,
    };
    let mut paragraphs = vec![first.clone()];
    if !narrowed && words.first().is_some_and(|w| w != "insert") {
        paragraphs.push(text.every_row.clone());
    }
    paragraphs.push(match rows {
        Some(rows) => fill(
            &text.rows,
            &[
                ("count", &rows.to_string()),
                ("noun", &plural(rows as i64, "row", "rows")),
            ],
        ),
        None => text.no_preview.clone(),
    });
    paragraphs.push(sentence(&text.decide));
    turn.say_all(&paragraphs).await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(label: &str, detail: Option<&str>) -> ExplainNode {
        ExplainNode {
            label: label.to_owned(),
            detail: detail.map(str::to_owned),
            estimated_cost: None,
            estimated_rows: None,
            children: Vec::new(),
        }
    }

    #[test]
    fn a_step_that_reads_a_whole_table_is_told_from_one_that_uses_an_index() {
        for whole in ["SCAN events", "Seq Scan", "Table scan on events"] {
            assert!(reads_everything(&node(whole, None)), "{whole}");
        }
        assert!(reads_everything(&node("SCAN", Some("events"))));
        for narrow in [
            "SEARCH events USING INDEX by_day (day=?)",
            "SCAN events USING COVERING INDEX by_day",
            "Index Scan",
            "Sort",
        ] {
            assert!(!reads_everything(&node(narrow, None)), "{narrow}");
        }
    }
}
