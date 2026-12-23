//! Turns what the engine reports into the sentences a person reads.

use super::{guard::Denial, worker::Ctx};
use crate::DriverError;
use crate::stop;
use mirno_contracts::ErrorCode;

impl Ctx {
    /// Errors raised while stepping or reading values. The text is always one of a few fixed
    /// sentences: engine messages at this stage can quote stored values.
    pub(super) fn map_error(&self, error: &rusqlite::Error) -> DriverError {
        self.map(error, false)
    }

    /// Errors raised while preparing. The engine's message may be forwarded because it can only
    /// quote the SQL text and schema names, and it is cleaned and capped first.
    pub(super) fn map_prepare(&self, error: &rusqlite::Error) -> DriverError {
        self.map(error, true)
    }

    fn map(&self, error: &rusqlite::Error, forward: bool) -> DriverError {
        use rusqlite::ErrorCode as Sq;
        let (failure, message) = match error {
            rusqlite::Error::SqliteFailure(failure, message) => (Some(failure), message.as_deref()),
            rusqlite::Error::SqlInputError { error, msg, .. } => (Some(error), Some(msg.as_str())),
            _ => (None, None),
        };
        match (error, failure) {
            (rusqlite::Error::MultipleStatement, _) => DriverError::new(
                ErrorCode::SqlMultipleStatements,
                "Run one statement at a time.",
            ),
            (_, Some(failure)) => match failure.code {
                Sq::OperationInterrupted => match self.control.stopped() {
                    Some(stop) => stop.error(),
                    None => stop::interrupted(),
                },
                Sq::AuthorizationForStatementDenied => self.denied(),
                Sq::DatabaseBusy | Sq::DatabaseLocked => DriverError::new(
                    ErrorCode::DatabaseError,
                    "The database file is locked by another program. Try again.",
                ),
                Sq::NotADatabase
                | Sq::DatabaseCorrupt
                | Sq::SystemIoFailure
                | Sq::CannotOpen
                | Sq::DiskFull => DriverError::new(
                    ErrorCode::DatabaseError,
                    "The database file could not be read.",
                )
                .session_lost(),
                Sq::OutOfMemory => DriverError::new(
                    ErrorCode::DatabaseError,
                    "The query needed more memory than one query may use.",
                ),
                Sq::TooBig => DriverError::new(
                    ErrorCode::DatabaseError,
                    "A value is larger than this connection reads or builds.",
                ),
                _ if message.is_some_and(|m| m.starts_with("not authorized")) => self.denied(),
                _ if forward => DriverError::new(ErrorCode::DatabaseError, engine_message(message)),
                _ => DriverError::new(ErrorCode::DatabaseError, fixed_message(message)),
            },
            _ => DriverError::new(
                ErrorCode::DatabaseError,
                "The database could not run that statement.",
            ),
        }
    }

    fn denied(&self) -> DriverError {
        match self.guard.last_denial() {
            Some(Denial::Function) => DriverError::new(
                ErrorCode::SqlFunctionNotApproved,
                "That SQL function is not approved on this connection.",
            ),
            Some(Denial::Table(table)) => DriverError::new(
                ErrorCode::PermissionDenied,
                format!("Reading table {table} is not allowed here."),
            ),
            Some(Denial::Column(table, column)) => DriverError::new(
                ErrorCode::PermissionDenied,
                format!("Reading column {table}.{column} is not allowed here."),
            ),
            _ => DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only reads are allowed on this connection.",
            ),
        }
    }
}

/// A prepare-time engine message: first line only, printable characters, capped.
pub(super) fn engine_message(message: Option<&str>) -> String {
    let first = message
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default();
    let clean: String = first
        .chars()
        .filter(|c| !c.is_control())
        .take(crate::limits::MAX_ENGINE_MESSAGE_CHARS)
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "The database could not run that statement.".to_owned()
    } else if clean.ends_with('.') {
        clean.to_owned()
    } else {
        format!("{clean}.")
    }
}

/// Execution-time errors never repeat the engine's text. Recognised messages pick a sentence.
pub(super) fn fixed_message(message: Option<&str>) -> &'static str {
    let text = message.unwrap_or_default();
    if text.starts_with("integer overflow") {
        "An integer calculation overflowed."
    } else if text.starts_with("string or blob too big") {
        "A value is larger than this connection reads or builds."
    } else if text.contains("JSON") {
        "A JSON function received text that is not valid JSON or not a valid path."
    } else if text.starts_with("no such function") || text.contains("wrong number of arguments") {
        "A function was called with arguments it does not accept."
    } else {
        "The database could not finish that statement."
    }
}
