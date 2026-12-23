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

#[cfg(test)]
mod tests {
    use super::*;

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
