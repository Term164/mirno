//! Turns server failures into sentences that are safe to show.
//!
//! The server's own message, detail, hint and context can quote values (`invalid input syntax for
//! type integer: "secret"`), so none of them is ever forwarded. The SQLSTATE code picks a fixed
//! sentence, and the position in the statement is added when the server gives one.
//!
//! What a checked statement can still reveal through its error, and nothing more:
//!
//! 1. An error raised or passed on by a function (a class `P0` code, or any error with a function
//!    context) gives one fixed sentence with no code and no position. It shows that some function
//!    in the statement failed. It does not show which function, why, or what it read.
//! 2. An error with no function context gives a sentence chosen by its SQLSTATE and, for the
//!    generic sentence, the code itself, plus the character position in the statement's own text.
//!    Whether such an error happens can depend on data, for example a division by zero or a value
//!    that does not convert. It shows one bit about the rows the statement read, and those tables
//!    have passed the scope check. The value is never shown.
//! 3. A cancel, a time limit or a lost connection is reported as such only when the driver itself
//!    stopped the work, or the deadline passed, or the connection ended. A function cannot raise
//!    one of those codes and be mistaken for them.
//! 4. A refusal by the scope check names the schema, table and column of the scope or of what the
//!    statement locked, cleaned and capped. It never carries a row value.
//! 5. A statement that is slow, or that runs out of rows or bytes, shows its timing and its size,
//!    as any statement does.

use super::limits;
use crate::{DriverError, FailureCategory};
use mirno_contracts::ErrorCode;
use std::error::Error as _;
use tokio_postgres::error::{DbError, ErrorPosition};

/// Why the driver itself stopped a statement, which the server reports as a plain cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    Cancel,
    ReceiverGone,
}

/// What the caller knows that the server's error does not say.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cause {
    pub stop: Option<Stop>,
    /// The statement's own deadline has passed.
    pub overdue: bool,
    /// The statement was checked against a scope, so its errors must not carry anything a
    /// function chose to say.
    pub checked: bool,
    /// The connection ended because the server sent more than a row or message may hold.
    pub oversize: bool,
}

impl Cause {
    pub(super) const NONE: Self = Self {
        stop: None,
        overdue: false,
        checked: false,
        oversize: false,
    };
}

pub(super) fn lost() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The connection to the server was lost.",
    )
    .session_lost()
}

pub(super) fn closed() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The database connection is closed.",
    )
    .session_lost()
}

/// A name or label from the database, made safe to put in a sentence.
pub(super) fn label(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limits::MAX_LABEL_CHARS)
        .collect()
}

pub(super) fn too_large(error: &tokio_postgres::Error) -> bool {
    let mut source = error.source();
    while let Some(inner) = source {
        if let Some(io) = inner.downcast_ref::<std::io::Error>()
            && io.kind() == std::io::ErrorKind::InvalidData
            && io.to_string().contains("more data than one row")
        {
            return true;
        }
        source = inner.source();
    }
    false
}

/// The reason a TLS handshake was refused, told by the shared transport module.
fn tls_failure(error: &tokio_postgres::Error) -> Option<DriverError> {
    let mut source = error.source();
    while let Some(inner) = source {
        if let Some(io) = inner.downcast_ref::<std::io::Error>()
            && let Some(told) = crate::net::tls_failure(io)
        {
            return Some(told);
        }
        source = inner.source();
    }
    None
}

pub(super) fn connect_error(error: &tokio_postgres::Error) -> DriverError {
    let failed = |message: &str| {
        DriverError::new(ErrorCode::ConnectionFailed, message)
            .in_category(FailureCategory::Transport)
    };
    if let Some(db) = error.as_db_error() {
        let code = db.code().code();
        let category = match code {
            c if c.starts_with("28") => FailureCategory::Login,
            "3D000" => FailureCategory::Database,
            _ => FailureCategory::Transport,
        };
        return failed(match code {
            c if c.starts_with("28") => "The server refused the login. Check the user name and password, and that the server accepts connections from here.",
            "3D000" => "The database was not found.",
            "53300" => "The server has no free connections.",
            "57P03" => "The server is starting up. Try again in a moment.",
            _ => "The server refused the connection.",
        })
        .in_category(category);
    }
    if let Some(told) = tls_failure(error) {
        return told;
    }
    if too_large(error) {
        return failed("The server sent more data than a login allows.");
    }
    failed("The server could not be reached, or it does not accept this kind of connection.")
}

fn position(db: &DbError) -> Option<u32> {
    match db.position()? {
        ErrorPosition::Original(at) => Some(*at),
        ErrorPosition::Internal { .. } => None,
    }
}

/// The sentence and code for a SQLSTATE, and whether the session survives it.
fn describe(code: &str) -> (ErrorCode, &'static str, bool) {
    use ErrorCode::{DatabaseError, Disconnected, PermissionDenied, SqlNotReadOnly};
    match code {
        "25006" => (
            SqlNotReadOnly,
            "Only reads are allowed on this connection.",
            false,
        ),
        "42501" => (
            PermissionDenied,
            "This account is not allowed to read that.",
            false,
        ),
        "42601" => (DatabaseError, "The statement has a syntax error.", false),
        "42P01" => (
            DatabaseError,
            "A table or view in the statement does not exist.",
            false,
        ),
        "42703" => (
            DatabaseError,
            "A column in the statement does not exist.",
            false,
        ),
        "42883" => (
            DatabaseError,
            "A function or operator does not exist for those argument types.",
            false,
        ),
        "42804" | "42846" => (
            DatabaseError,
            "A value has a type that does not fit where it is used.",
            false,
        ),
        "42P02" => (
            DatabaseError,
            "The statement uses a parameter that was not given.",
            false,
        ),
        "42P18" | "42P08" => (
            DatabaseError,
            "The type of a parameter could not be worked out. Add a cast.",
            false,
        ),
        "42702" | "42725" | "42P09" => (
            DatabaseError,
            "A name in the statement is ambiguous.",
            false,
        ),
        "42809" => (
            DatabaseError,
            "An object is not the kind of object the statement expects.",
            false,
        ),
        c if c.starts_with("42") => (DatabaseError, "The statement is not valid.", false),
        "22P02" => (
            DatabaseError,
            "A value has the wrong format for its type.",
            false,
        ),
        "22003" => (
            DatabaseError,
            "A number is out of range for its type.",
            false,
        ),
        "22012" => (DatabaseError, "Division by zero.", false),
        "22P01" => (DatabaseError, "A calculation overflowed.", false),
        "22007" | "22008" | "22009" => (DatabaseError, "A date or time value is not valid.", false),
        "22001" => (
            DatabaseError,
            "A text value is too long for its type.",
            false,
        ),
        "22021" | "22P05" => (
            DatabaseError,
            "A text value has bytes that are not valid text.",
            false,
        ),
        "22023" => (
            DatabaseError,
            "A function received a value it does not accept.",
            false,
        ),
        "2200F" | "22030" | "22032" | "22035" | "22036" | "22037" | "22038" | "22039" | "2203A"
        | "2203B" | "2203C" | "2203D" | "2203E" | "2203F" | "2203G" => (
            DatabaseError,
            "A JSON function received text that is not valid JSON or not a valid path.",
            false,
        ),
        c if c.starts_with("22") => (
            DatabaseError,
            "A value is not valid for the operation.",
            false,
        ),
        "40001" | "40P01" => (
            DatabaseError,
            "The server stopped the statement because of a conflict. Try again.",
            false,
        ),
        "53200" => (
            DatabaseError,
            "The server ran out of memory for that statement.",
            false,
        ),
        "53100" => (DatabaseError, "The server ran out of disk space.", false),
        "53300" => (DatabaseError, "The server has no free connections.", false),
        c if c.starts_with("53") => (
            DatabaseError,
            "The statement went over a limit set on the server.",
            false,
        ),
        c if c.starts_with("54") => (
            DatabaseError,
            "The statement is larger or more complex than the server allows.",
            false,
        ),
        "55P03" => (
            DatabaseError,
            "A table is locked by another session. Try again.",
            false,
        ),
        "P0001" => (
            DatabaseError,
            "A function stopped the statement with an error.",
            false,
        ),
        "0A000" => (DatabaseError, "The server does not support that.", false),
        "XX000" | "XX001" | "XX002" => (
            DatabaseError,
            "The server reported an internal error.",
            false,
        ),
        c if c.starts_with("08") => (Disconnected, "The connection to the server was lost.", true),
        "25P03" => (
            Disconnected,
            "The server closed the connection because it sat idle in a transaction.",
            true,
        ),
        "57P01" | "57P02" | "57P03" => (Disconnected, "The server stopped or restarted.", true),
        _ => (
            DatabaseError,
            "The server could not run that statement.",
            false,
        ),
    }
}

/// True for an error that code written in the database raised, or that happened inside such code:
/// the server gives it a context, or it is a `RAISE` of a procedural language.
fn raised_by_a_function(db: &DbError) -> bool {
    db.code().code().starts_with("P0")
        || db.where_().is_some()
        || db.routine() == Some("exec_stmt_raise")
}

/// Maps an error from a statement. `cause` says whether the driver itself cancelled or the
/// deadline passed, which the server reports as the same `57014`.
pub(super) fn query_error(error: &tokio_postgres::Error, cause: Cause) -> DriverError {
    let Some(db) = error.as_db_error() else {
        if too_large(error) || cause.oversize {
            return DriverError::new(
                ErrorCode::DatabaseError,
                "A row is larger than this connection reads. Select fewer or smaller columns.",
            )
            .session_lost();
        }
        return lost();
    };
    let code = db.code().code();
    let ours = cause.stop.is_some() && code == "57014"
        || cause.overdue && (code == "57014" || code == "55P03");
    if cause.checked && raised_by_a_function(db) && !ours {
        // The table locks the driver compares with the scope are gone once a statement fails, and
        // a function may have read other tables by then. What it raised is its own word, down to
        // the code it picked, so none of it is passed on. This comes before every code with a
        // meaning of its own, because a function can raise any of them. The exception is a stop
        // the driver recorded itself or a deadline it saw pass: those are not the function's.
        return DriverError::new(
            ErrorCode::DatabaseError,
            "A function stopped the statement with an error.",
        );
    }
    if code == "57014" {
        return match cause.stop {
            Some(Stop::Cancel) => {
                DriverError::new(ErrorCode::Cancelled, "The query was cancelled.")
            }
            Some(Stop::ReceiverGone) => {
                DriverError::new(ErrorCode::Cancelled, "The result is no longer wanted.")
            }
            None if cause.overdue => DriverError::new(
                ErrorCode::TimedOut,
                "The query took longer than the time allowed and was stopped.",
            ),
            None => DriverError::new(ErrorCode::Cancelled, "The query was interrupted."),
        };
    }
    if code == "55P03" && cause.overdue {
        return DriverError::new(
            ErrorCode::TimedOut,
            "The query took longer than the time allowed and was stopped.",
        );
    }
    let (kind, sentence, session_lost) = describe(code);
    let mut message = sentence.to_owned();
    if let Some(at) = position(db) {
        message.push_str(&format!(" It starts at character {at}."));
    }
    if kind == ErrorCode::DatabaseError && sentence.ends_with("statement.") {
        // The generic sentence is the only one that gives nothing away, so the code goes with it.
        message.push_str(&format!(" Code {code}."));
    }
    let error = DriverError::new(kind, message);
    if session_lost {
        error.session_lost()
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sentence_is_short_and_free_of_server_text() {
        for code in [
            "25006", "42501", "42601", "42P01", "42703", "42883", "42804", "42P02", "42P18",
            "42702", "42809", "42999", "22P02", "22003", "22012", "22P01", "22007", "22001",
            "22021", "22023", "22032", "22999", "40001", "53200", "53100", "53300", "53999",
            "54000", "55P03", "P0001", "0A000", "XX000", "08006", "25P03", "57P01", "99999",
        ] {
            let (_, text, _) = describe(code);
            assert!(text.ends_with('.'), "{code}");
            assert!(!text.contains('"') && !text.contains('\''), "{code}");
            assert!(text.len() < 90, "{code}: {text}");
        }
    }

    #[test]
    fn labels_are_cleaned_and_capped() {
        assert_eq!(label("a\nb\u{7}c"), "abc");
        assert_eq!(
            label(&"x".repeat(500)).chars().count(),
            limits::MAX_LABEL_CHARS
        );
    }
}

/// A failure inside an operation: either the server's, to be mapped once the caller knows why the
/// statement stopped, or one the driver already worded.
#[derive(Debug)]
pub(super) enum Failed {
    Db(tokio_postgres::Error),
    Driver(DriverError),
}

impl From<tokio_postgres::Error> for Failed {
    fn from(error: tokio_postgres::Error) -> Self {
        Self::Db(error)
    }
}

impl From<DriverError> for Failed {
    fn from(error: DriverError) -> Self {
        Self::Driver(error)
    }
}

impl Failed {
    pub(super) fn resolve(self, cause: Cause) -> DriverError {
        match self {
            Self::Db(error) => query_error(&error, cause),
            Self::Driver(error) => error,
        }
    }
}

/// The server sent a shape the driver does not understand.
pub(super) fn unexpected() -> DriverError {
    DriverError::new(
        ErrorCode::DatabaseError,
        "The server sent an answer Mirno does not understand.",
    )
}
