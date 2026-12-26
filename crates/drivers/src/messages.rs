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

    pub(crate) const KEY_TAKEN: &str = "A row with this key exists already.";
    pub(crate) const STILL_REFERRED_TO: &str =
        "Another row refers to a row that would be deleted (FOREIGN KEY).";

    /// `other` is the table whose rows refer to one of the rows.
    pub(crate) fn rows_refer(other: &str) -> String {
        format!("Rows of {other} refer to a row that would be deleted. Delete those first.")
    }

    pub(crate) fn needs_value(column: &str) -> String {
        format!("{column} needs a value. The table has no default for it.")
    }

    pub(crate) fn not_put_back(bytes_max: usize) -> String {
        format!(
            "A row has a value that is binary or longer than {bytes_max} bytes. It could not be put back, so the row is not deleted here."
        )
    }

    /// The database filled in a value that no person can be shown.
    pub(crate) fn filled_in_unseen(column: &str) -> String {
        format!(
            "The database fills in {column} with a value that Mirno cannot show in full, so the row could not be reviewed. Nothing was added."
        )
    }

    pub(crate) const NOT_FOUND: &str = "The table was not found in this database.";
    pub(crate) const ALTERED_WHILE_READ: &str =
        "The table was altered while Mirno read it. Try again.";
    pub(crate) const NO_SUCH_COLUMN: &str =
        "The change sets a column that the table does not have.";
    /// Where the account that reads may not see every column.
    pub(crate) const NO_SUCH_VISIBLE_COLUMN: &str = "The change sets a column that the table does not have, or that the account that reads may not see.";
    pub(crate) const COLUMNS_NOT_TOLD_APART: &str =
        "The columns of this change could not be told apart.";
    pub(crate) const KEY_NOT_SHOWN: &str = "A row has a key that cannot be shown in full.";
    pub(crate) const KEY_NOT_ONE_ROW: &str =
        "A key does not name exactly one row, so the rows cannot be told apart.";
    pub(crate) const NOT_OF_TYPE: &str = "A new value is not of the type the column takes.";
    pub(crate) const CONNECTION_LOST: &str =
        "The connection to the server was lost before the change was finished. It was undone.";
    pub(crate) const ACCOUNT_REFUSED: &str =
        "The account for changes is not allowed to read or change that.";
    pub(crate) const ACCOUNT_ONLY_UPDATES: &str = "The account for changes is not allowed to add or delete these rows. Give it the rights that the script in the connection settings names.";
    pub(crate) const IN_USE: &str = "Another session is using these rows or this table. Try again.";
    pub(crate) const CONFLICT: &str =
        "The server stopped the change because of a conflict. Try again.";
    pub(crate) const READ_ONLY_NOW: &str = "The server only allows reading right now.";
    pub(crate) const SERVER_DISK_FULL: &str = "The server ran out of disk space.";
    pub(crate) const FILE_DISK_FULL: &str = "The disk is full.";
    pub(crate) const FILE_NOT_WRITABLE: &str = "The database file cannot be written.";
    pub(crate) const NOT_APPLIED: &str = "The database could not apply the change.";

    pub(crate) fn not_applied_with(code: impl std::fmt::Display) -> String {
        format!("The database could not apply the change. Code {code}.")
    }

    /// `owner` is what the tables belong to: the server, or SQLite.
    pub(crate) fn system_table(owner: &str) -> String {
        format!("Tables that belong to {owner} itself cannot be changed here.")
    }

    pub(crate) fn is_a_view(table: &str) -> String {
        format!("{table} is a view. Change the table behind it.")
    }

    pub(crate) fn has_generated_column(table: &str) -> String {
        format!("{table} has a generated column, which would change along with the others.")
    }

    pub(crate) fn has_trigger(table: &str) -> String {
        format!("{table} has a trigger. What it does to other data could not be undone.")
    }

    pub(crate) fn key_type_unfit(table: &str) -> String {
        format!("The primary key of {table} has a type that does not name a row for certain.")
    }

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

/// About an account that Mirno makes or takes away. The statement can hold its password, so nothing
/// the server said is repeated.
pub(crate) mod account {
    use crate::DriverError;
    use mirno_contracts::ErrorCode;

    pub(crate) fn wrong_database() -> DriverError {
        DriverError::new(
            ErrorCode::IdentityMismatch,
            "Another database answered this time, so Mirno did nothing on it.",
        )
    }

    pub(crate) fn not_allowed() -> DriverError {
        DriverError::new(
            ErrorCode::PermissionDenied,
            "This login may not create an account with the rights Mirno needs.",
        )
    }

    pub(crate) fn password_rules() -> DriverError {
        DriverError::new(
            ErrorCode::DatabaseError,
            "The server's rules for passwords do not accept the one Mirno made.",
        )
    }

    pub(crate) fn failed(code: &str) -> DriverError {
        DriverError::new(
            ErrorCode::DatabaseError,
            format!("The server did not accept a statement about the account. Code {code}."),
        )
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
