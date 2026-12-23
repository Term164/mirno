//! What a result looks like on the wire.
//!
//! The display envelope goes in `structuredContent`. Rows go in `_meta["mirno/rows"]`, which the
//! MCP Apps specification keeps out of model context. `content` never carries a cell value.

use mirno_contracts::{
    Cell, ChartSpec, Environment, Permission, ResultEnvelope, ResultSchema, ViewChoice, ViewColumn,
    ViewParam, ViewTarget,
};
use serde_json::Value;

/// `_meta` key that holds the rows.
pub const ROWS_META_KEY: &str = "mirno/rows";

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
    pub preferred: ViewChoice,
}

impl ResultView {
    /// The display envelope. Contains no row values.
    #[must_use]
    pub fn envelope(&self) -> ResultEnvelope {
        ResultEnvelope {
            schema: ResultSchema::V1,
            sample: self.sample,
            title: self.title.clone(),
            target: self.target.clone(),
            sql: self.sql.clone(),
            params: self.params.clone(),
            note: self.note.clone(),
            executed_at: self.executed_at.clone(),
            columns: self.columns.clone(),
            row_count: u32::try_from(self.rows.len()).unwrap_or(u32::MAX),
            truncated: self.truncated,
            chart: self.chart.clone(),
            view: self.preferred,
        }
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
            target_label(&self.target),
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

/// "Production · Read only".
#[must_use]
pub fn target_label(target: &ViewTarget) -> String {
    let environment = match target.environment {
        Environment::Local => "Local",
        Environment::Sandbox => "Sandbox",
        Environment::ProductionDump => "Production dump",
        Environment::Production => "Production",
        Environment::Unclassified => "Unknown",
    };
    let detail = target.detail.clone().unwrap_or_else(|| {
        match target.permission {
            Permission::ReadOnly => "Read only",
            Permission::ReviewChanges => "Review changes",
            Permission::Restricted => "Restricted",
        }
        .to_owned()
    });
    format!("{environment} \u{b7} {detail}")
}
