//! What a person reads about the rows of a change. These texts can hold values of rows, so they
//! go only into a proposal, which is sealed, and never into an error or a log.

use crate::util::shorten;
use mirno_contracts::{Cell, ChangeAction, ChangePlan, NamedCell, RowChange};
use mirno_drivers::{ChangeSet, ChangedRow, RowNow, RowState, StoredValue};

/// A key longer than this is cut in a sentence. The rows below it show it in full.
const KEY_MAX_CHARS: usize = 60;

/// Leaves out what only the database will fill in.
fn named(
    set: &ChangeSet,
    columns: &[String],
    values: impl Iterator<Item = Cell>,
) -> Vec<NamedCell> {
    columns
        .iter()
        .cloned()
        .zip(values)
        .filter(|(column, _)| !set.filled_in.contains(column))
        .map(|(column, value)| NamedCell {
            value: set.typed(&column, value),
            column,
        })
        .collect()
}

fn cells(values: &[StoredValue]) -> impl Iterator<Item = Cell> {
    values.iter().map(StoredValue::cell)
}

pub(super) fn row_changes(set: &ChangeSet) -> Vec<RowChange> {
    set.rows
        .iter()
        .map(|row| RowChange {
            key: named(set, &set.key_columns, cells(&row.key)),
            before: named(set, &set.changed_columns, cells(&row.before)),
            after: named(set, &set.changed_columns, cells(&row.after)),
            also_changed: Vec::new(),
        })
        .collect()
}

pub(super) fn plan(set: &ChangeSet, warnings: Vec<String>) -> ChangePlan {
    ChangePlan {
        action: set.action,
        table: set.table.clone(),
        key_columns: set.key_columns.clone(),
        changed_columns: set.changed_columns.clone(),
        filled_in: set.filled_in.clone(),
        rows: row_changes(set),
        sql: set.sql.clone(),
        warnings,
    }
}

/// "1 row" and "3 rows".
pub(super) fn count_rows(count: usize) -> String {
    match count {
        1 => "1 row".to_owned(),
        many => format!("{many} rows"),
    }
}

pub(super) fn nothing_done(action: ChangeAction) -> &'static str {
    match action {
        ChangeAction::Update => "No rows were updated.",
        ChangeAction::Insert => "No rows were added.",
        ChangeAction::Delete => "No rows were deleted.",
    }
}

fn key_text(row: &ChangedRow) -> String {
    let parts: Vec<String> = row
        .key
        .iter()
        .map(|value| match value.cell() {
            Cell::Int { v } | Cell::Float { v } | Cell::Text { v, .. } => v,
            _ => "NULL".to_owned(),
        })
        .collect();
    let mut text = parts.join(", ");
    shorten(&mut text, KEY_MAX_CHARS);
    text
}

/// What stands in the way of a change.
pub(super) struct Differences {
    pub summary: String,
    /// The rows that differ: what was expected, and what is there now. A row that is gone has no
    /// values now.
    pub rows: Vec<RowChange>,
}

/// `None` when every row still is as the set expects it.
pub(super) fn differences(
    set: &ChangeSet,
    now: Vec<RowNow>,
    is_revert: bool,
) -> Option<Differences> {
    let differing: Vec<(&ChangedRow, RowNow)> = set
        .rows
        .iter()
        .zip(now)
        .filter(|(_, now)| now.state != RowState::Before)
        .collect();
    let (first, first_now) = differing.first()?;
    let table = &set.table.name;
    let since = match (is_revert, set.action) {
        (false, _) => "since the review",
        (true, ChangeAction::Delete) => "after this change added it",
        (true, _) => "after this update",
    };
    let what = if set.action == ChangeAction::Insert {
        match differing.len() {
            1 => format!("Row {} of {table} exists already.", key_text(first)),
            many => format!("{} of {table} exist already.", count_rows(many)),
        }
    } else if differing.len() == 1 {
        let key = key_text(first);
        if first_now.values.is_none() {
            format!("Row {key} of {table} was deleted {since}.")
        } else {
            format!("Row {key} of {table} changed {since}.")
        }
    } else {
        format!(
            "{} of {table} changed {}.",
            count_rows(differing.len()),
            since.replace(" it", " them")
        )
    };
    let result = nothing_done(set.action);
    let result = if is_revert {
        format!("The revert is paused. {result}")
    } else {
        result.to_owned()
    };
    let rows = differing
        .into_iter()
        .map(|(row, now)| RowChange {
            key: named(set, &set.key_columns, cells(&row.key)),
            before: named(set, &set.changed_columns, cells(&row.before)),
            after: named(
                set,
                &set.changed_columns,
                now.values.unwrap_or_default().into_iter(),
            ),
            also_changed: now
                .changed
                .into_iter()
                .filter(|name| !set.changed_columns.contains(name))
                .collect(),
        })
        .collect();
    Some(Differences {
        summary: format!("{what} {result}"),
        rows,
    })
}
