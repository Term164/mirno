//! What a model reads about a result it may not read.

use mirno_contracts::{Environment, Permission, ViewPage, ViewTarget};

/// Names the target, the size and the columns. Never a value.
#[must_use]
pub fn summary(page: &ViewPage) -> String {
    let result = &page.result;
    let columns: Vec<&str> = result.columns.iter().map(|c| c.name.as_str()).collect();
    format!(
        "{} \u{b7} {}. {} {}, {} {}: {}.{} The values are in the Mirno view, if this program shows views. They are not given to you.",
        target_label(&result.target),
        result.title,
        result.row_count,
        if result.row_count == 1 { "row" } else { "rows" },
        columns.len(),
        if columns.len() == 1 {
            "column"
        } else {
            "columns"
        },
        columns.join(", "),
        if result.sample { " Sample data." } else { "" },
    )
}

/// "Production · Read only", or "Production dump · Snapshot of 2026-12-18".
#[must_use]
pub fn target_label(target: &ViewTarget) -> String {
    let environment = match target.environment {
        Environment::Local => "Local",
        Environment::Sandbox => "Sandbox",
        Environment::ProductionDump => "Production dump",
        Environment::Production => "Production",
        Environment::Unclassified => "Unknown",
    };
    let taken = target.snapshot_at.as_ref().and_then(|at| at.get(..10));
    let detail = match (taken, target.permission) {
        (Some(day), _) => format!("Snapshot of {day}"),
        (None, Permission::ReadOnly) => "Read only".to_owned(),
        (None, Permission::ReviewChanges) => "Review changes".to_owned(),
        (None, Permission::Restricted) => "Restricted".to_owned(),
    };
    format!("{environment} \u{b7} {detail}")
}
