//! What a result looks like on the wire.
//!
//! The display envelope goes in `structuredContent`. Rows go in `_meta["mirno/rows"]`, which the
//! MCP Apps specification keeps out of model context. `content` never carries a cell value.

use mirno_contracts::{Cell, ChartSpec, ColumnType, Environment, Permission};
use serde::Serialize;
use serde_json::{Value, json};

/// Identifies the envelope so the view can refuse anything else.
pub const RESULT_SCHEMA: &str = "mirno.result/1";
/// `_meta` key that holds the rows.
pub const ROWS_META_KEY: &str = "mirno/rows";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewColumn {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub column_type: ColumnType,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewTarget {
    /// Connection name.
    pub name: String,
    pub project: Option<String>,
    pub environment: Environment,
    pub permission: Permission,
    /// Replaces the permission text, for example "18 Dec snapshot".
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewParam {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Preferred {
    Table,
    Chart,
}

#[derive(Debug, Clone)]
pub struct ResultView {
    pub sample: bool,
    pub title: String,
    pub target: ViewTarget,
    pub sql: String,
    pub params: Vec<ViewParam>,
    pub note: Option<String>,
    pub executed_at: String,
    pub columns: Vec<ViewColumn>,
    pub rows: Vec<Vec<Cell>>,
    pub truncated: bool,
    pub chart: Option<ChartSpec>,
    pub preferred: Preferred,
}

impl ResultView {
    /// The display envelope. Contains no row values.
    #[must_use]
    pub fn envelope(&self) -> Value {
        json!({
            "schema": RESULT_SCHEMA,
            "sample": self.sample,
            "title": self.title,
            "target": self.target,
            "sql": self.sql,
            "params": self.params,
            "note": self.note,
            "executedAt": self.executed_at,
            "columns": self.columns,
            "rowCount": self.rows.len(),
            "truncated": self.truncated,
            "chart": self.chart,
            "view": self.preferred,
        })
    }

    /// Rows for the view. These stay out of `content`.
    #[must_use]
    pub fn rows_json(&self) -> Value {
        serde_json::to_value(&self.rows).unwrap_or(Value::Array(Vec::new()))
    }

    /// Text safe for a model and for hosts that cannot show the view. Names the target, the
    /// size and the column names. Never a value.
    #[must_use]
    pub fn summary(&self, view_available: bool) -> String {
        let rows = self.rows.len();
        let columns: Vec<&str> = self.columns.iter().map(|c| c.name.as_str()).collect();
        let mut text = format!(
            "{} \u{b7} {}. {} {}, {} {}: {}.",
            self.target.label(),
            self.title,
            rows,
            if rows == 1 { "row" } else { "rows" },
            columns.len(),
            if columns.len() == 1 {
                "column"
            } else {
                "columns"
            },
            columns.join(", "),
        );
        if self.sample {
            text.push_str(" Sample data.");
        }
        if view_available {
            text.push_str(" The values are in the Mirno view. They are not shared with you.");
        } else {
            text.push_str(
                " This host cannot show the Mirno view, and the values are not sent as text. Open Mirno to see them.",
            );
        }
        text
    }
}

impl ViewTarget {
    /// "Production · Read only".
    #[must_use]
    pub fn label(&self) -> String {
        let environment = match self.environment {
            Environment::Local => "Local",
            Environment::Sandbox => "Sandbox",
            Environment::ProductionDump => "Production dump",
            Environment::Production => "Production",
            Environment::Unclassified => "Unknown",
        };
        let detail = self.detail.clone().unwrap_or_else(|| {
            match self.permission {
                Permission::ReadOnly => "Read only",
                Permission::ReviewChanges => "Review changes",
                Permission::Restricted => "Restricted",
            }
            .to_owned()
        });
        format!("{environment} \u{b7} {detail}")
    }
}
