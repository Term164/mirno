//! Sentences more than one engine says, so one wording cannot drift from another.

use crate::{DriverError, limits};
use mirno_contracts::ErrorCode;

pub(crate) const ONLY_READS: &str = "Only reads are allowed on this connection.";
pub(crate) const ONLY_ROW_READS: &str =
    "Only statements that read and return rows are allowed on this connection.";
pub(crate) const SERVER_SILENT: &str = "The server did not answer in time.";
pub(crate) const STATEMENT_FAILED: &str = "The database could not run that statement.";

pub(crate) fn only_reads() -> DriverError {
    DriverError::new(ErrorCode::SqlNotReadOnly, ONLY_READS)
}

pub(crate) fn only_row_reads() -> DriverError {
    DriverError::new(ErrorCode::SqlNotReadOnly, ONLY_ROW_READS)
}

/// A name from the database, made safe to put in a sentence.
pub(crate) fn label(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limits::MAX_LABEL_CHARS)
        .collect()
}

/// The first line of an engine message that may be shown: printable characters only, capped, and
/// ended with a full stop. An empty message gives [`STATEMENT_FAILED`].
pub(crate) fn first_line(message: &str) -> String {
    let first = message.lines().next().unwrap_or_default();
    let clean: String = first
        .chars()
        .filter(|c| !c.is_control())
        .take(limits::MAX_ENGINE_MESSAGE_CHARS)
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        STATEMENT_FAILED.to_owned()
    } else if clean.ends_with('.') {
        clean.to_owned()
    } else {
        format!("{clean}.")
    }
}

/// What is said about a change to data.
pub(crate) mod change {
    pub(crate) const NOTHING_MATCHES: &str = "No row matches, so there is nothing to change.";
    pub(crate) const NOTHING_NEW: &str = "Every row that matches has these values already.";
    pub(crate) const NOT_AS_REVIEWED: &str =
        "The database did not store exactly what was reviewed, so the change was undone.";
    pub(crate) const TOOK_TOO_LONG: &str = "The change took too long.";
    pub(crate) const ENDED_EARLY: &str =
        "The writing connection ended before it was asked to commit.";
    pub(crate) const BREAKS_UNIQUE: &str = "A new value is already used by another row (UNIQUE).";
    pub(crate) const BREAKS_CHECK: &str = "A new value breaks a rule of the table (CHECK).";
    pub(crate) const BREAKS_NOT_NULL: &str =
        "A new value is missing where the table needs one (NOT NULL).";
    pub(crate) const BREAKS_FOREIGN_KEY: &str =
        "A new value refers to a row that does not exist (FOREIGN KEY).";

    pub(crate) fn too_long(bytes_max: usize) -> String {
        format!(
            "A value that would change is longer than {bytes_max} bytes, so it cannot be shown in full."
        )
    }

    pub(crate) fn hidden_from_reader(column: &str) -> String {
        format!(
            "The account that reads may not see {column}, so a change of it cannot be reviewed."
        )
    }

    pub(crate) fn not_shown_in_full(column: &str) -> String {
        format!("{column} has a type that Mirno cannot show in full, so it cannot be reviewed.")
    }

    pub(crate) fn too_many_rows(most: u32) -> String {
        format!("This would change more than {most} rows, which is the most one change may.")
    }

    pub(crate) fn no_key(table: &str) -> String {
        format!("{table} has no primary key, so its rows cannot be told apart.")
    }

    pub(crate) fn part_of_key(column: &str) -> String {
        format!("{column} is part of the primary key. A change of a key cannot be reviewed.")
    }

    pub(crate) fn referred_to(other: &str, column: &str) -> String {
        format!("{other} refers to {column}, so a change could reach its rows as well.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_are_cleaned_and_capped() {
        assert_eq!(label("a\nb\u{7}c"), "abc");
        assert_eq!(
            label(&"x".repeat(500)).chars().count(),
            limits::MAX_LABEL_CHARS
        );
    }

    #[test]
    fn a_message_is_cut_to_one_clean_sentence() {
        assert_eq!(first_line("near 'x'\nsecond line"), "near 'x'.");
        assert_eq!(first_line("ends here."), "ends here.");
        assert_eq!(first_line("tab\there\u{7}"), "tabhere.");
        assert_eq!(first_line("  \n"), STATEMENT_FAILED);
        let long = "a".repeat(limits::MAX_ENGINE_MESSAGE_CHARS + 50);
        assert_eq!(
            first_line(&long).len(),
            limits::MAX_ENGINE_MESSAGE_CHARS + 1
        );
    }
}
