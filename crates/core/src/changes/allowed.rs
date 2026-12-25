//! Which kinds of change a connection takes. Asked when a draft is written, when it is read again
//! before a review, and when a result says what can be edited.

use crate::{runtime::ConnRuntime, util::plain_name};
use mirno_contracts::ChangeAction;
use mirno_drivers::WriteRights;

/// Why this connection does not take this kind of change to a table, if so.
pub(super) fn refusal(rt: &ConnRuntime, action: ChangeAction, table: &str) -> Option<String> {
    match action {
        ChangeAction::Update => None,
        ChangeAction::Insert | ChangeAction::Delete => rows_stay(rt, table),
    }
}

/// Why no row of a table is added or deleted on this connection, if so.
pub(super) fn rows_stay(rt: &ConnRuntime, table: &str) -> Option<String> {
    if rt.write_rights() != WriteRights::EveryRow {
        return Some(
            "Mirno adds and deletes rows only on Local connections. Elsewhere it updates them. This change can be copied and run elsewhere."
                .to_owned(),
        );
    }
    // The way back would have to keep its value, and the review would have to show it.
    rt.restricted.has_table(table).then(|| {
        format!(
            "{} has a restricted column, so Mirno does not add or delete its rows.",
            plain_name(table)
        )
    })
}

/// Why a change does not touch these columns of a table, if so.
pub(super) fn columns_stay<'a>(
    rt: &ConnRuntime,
    table: &str,
    mut columns: impl Iterator<Item = &'a String>,
) -> Option<String> {
    columns
        .find(|column| rt.restricted.contains(table, column))
        .map(|column| {
            format!(
                "{} is a restricted column. Mirno does not change it.",
                plain_name(column)
            )
        })
}
