//! The scripted flows. Each one calls tools through the host and reports what came back.

mod attached_chart;
mod dates;
mod disable;
mod fallback;
mod probes;
mod relationships;
mod signup_gain;
mod signup_series;

use super::data::{ScenarioKind, data, fill, grouped};
use super::read::{self, ResultData};
use super::sql::{self, AccountsShape, Statement};
use super::turn::{Halt, Turn};
use crate::Prompt;
use mirno_contracts::{
    CatalogTable, ChartSpec, Dialect, ResultColumn, ResultId, ToolCall, ToolOutput,
};

/// The scenario for a question. One that is written down goes before a chart of an attached tab.
pub fn select(prompt: &Prompt) -> Option<ScenarioKind> {
    data()
        .select(&prompt.text)
        .or_else(|| attached_chart::fits(prompt).then_some(ScenarioKind::AttachedChart))
}

pub async fn run(turn: &mut Turn<'_>, kind: Option<ScenarioKind>) -> Result<(), Halt> {
    match kind {
        Some(ScenarioKind::SignupGain) => signup_gain::run(turn).await,
        Some(ScenarioKind::SignupSeries) => signup_series::run(turn).await,
        Some(ScenarioKind::DisableTestAccounts) => disable::run(turn).await,
        Some(ScenarioKind::Relationships) => relationships::run(turn).await,
        Some(ScenarioKind::SlowCount) => probes::slow_count(turn).await,
        Some(ScenarioKind::FailingQuery) => probes::failing_query(turn).await,
        Some(ScenarioKind::AttachedChart) => attached_chart::run(turn).await,
        None => fallback::run(turn).await,
    }
}

struct Accounts {
    name: String,
    shape: AccountsShape,
}

fn dialect(turn: &Turn<'_>) -> Dialect {
    turn.connection.dialect
}

async fn describe(turn: &mut Turn<'_>, action: &str, table: &str) -> Result<CatalogTable, Halt> {
    let connection_id = turn.connection.id.clone();
    let out = turn
        .call(
            action,
            ToolCall::DescribeTable {
                connection_id,
                schema: None,
                table: table.to_owned(),
            },
        )
        .await?;
    read::tables(&out)
        .and_then(|tables| read::find_table(tables, table))
        .cloned()
        .ok_or_else(|| Halt::Unreadable {
            what: format!("The {table} table definition"),
        })
}

async fn accounts(turn: &mut Turn<'_>) -> Result<Accounts, Halt> {
    let action = &data().text.actions.describe_accounts;
    let table = describe(turn, action, "accounts").await?;
    if !read::has_columns(
        &table,
        &[
            "id",
            "country",
            "created_at",
            "deleted_at",
            "is_test",
            "status",
        ],
    ) {
        return Err(Halt::Unreadable {
            what: "The accounts table definition".to_owned(),
        });
    }
    let created = read::column_type(&table, "created_at").unwrap_or_default();
    let is_test = read::column_type(&table, "is_test").unwrap_or_default();
    Ok(Accounts {
        name: sql::qualified(dialect(turn), &table.schema, &table.name),
        shape: AccountsShape {
            created_at_zoned: created.contains("timestamptz") || created.contains("with time zone"),
            is_test_boolean: is_test.contains("bool"),
        },
    })
}

async fn run_read(
    turn: &mut Turn<'_>,
    statement: Statement,
    title: &str,
    note: &str,
) -> Result<ToolOutput, Halt> {
    let connection_id = turn.connection.id.clone();
    let action = &data().text.actions.run_query;
    turn.call(
        action,
        ToolCall::RunReadQuery {
            connection_id,
            sql: statement.sql,
            params: statement.params,
            title: title.to_owned(),
            note: Some(note.to_owned()),
        },
    )
    .await
}

async fn show(turn: &mut Turn<'_>, result_id: ResultId, chart: ChartSpec) -> Result<(), Halt> {
    let action = &data().text.actions.show_result;
    turn.call(
        action,
        ToolCall::ShowResult {
            result_id,
            chart: Some(chart),
        },
    )
    .await
    .map(|_| ())
}

fn unreadable(what: &str) -> Halt {
    Halt::Unreadable {
        what: what.to_owned(),
    }
}

fn result_of<'a>(output: &'a ToolOutput, what: &str) -> Result<ResultData<'a>, Halt> {
    read::result(output).ok_or_else(|| unreadable(what))
}

fn column<'a>(result: &ResultData<'a>, name: &str, what: &str) -> Result<&'a ResultColumn, Halt> {
    result
        .column(name)
        .map(|(_, column)| column)
        .ok_or_else(|| unreadable(what))
}

/// Says how much of a cut result was read.
fn partial(text: &str, result: &ResultData<'_>) -> String {
    fill(
        text,
        &[
            ("read", &grouped(result.rows.len() as i64)),
            ("total", &grouped(i64::from(result.summary.rows))),
        ],
    )
}
