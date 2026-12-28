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

use super::transport;
use crate::stop::{self, Stop};
use crate::{DriverError, FailureCategory, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;
use std::error::Error as _;
use tokio_postgres::error::{DbError, ErrorPosition};

/// What the caller knows that the server's error does not say.
#[derive(Debug, Clone, Copy)]
pub(super) struct Cause {
    pub stop: Option<Stop>,
    /// The statement's own deadline has passed.
    pub overdue: bool,
    /// The statement was checked against a scope, so its errors must not carry anything a
    /// function chose to say.
    pub checked: bool,
    /// The statement is not the caller's text, so no position in it is given.
    pub own_text: bool,
    /// The connection ended because the server sent more than a row or message may hold.
    pub oversize: bool,
}

impl Cause {
    pub(super) const NONE: Self = Self {
        stop: None,
        overdue: false,
        checked: false,
        own_text: false,
        oversize: false,
    };
}

pub(super) use crate::messages::label;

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

/// Whether the error or one it came from reads `text`. For reasons that have no type of their own.
fn says(error: &tokio_postgres::Error, text: &str) -> bool {
    let mut source = error.source();
    while let Some(inner) = source {
        if inner.to_string() == text {
            return true;
        }
        source = inner.source();
    }
    false
}

pub(super) fn connect_error(error: &tokio_postgres::Error, server: &ServerEndpoint) -> DriverError {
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
            "28000" if !matches!(server.tls, TlsPolicy::Verify { .. }) => "The server refused the login. It may accept only encrypted connections, or none from here for this user and database.",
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
    if says(error, transport::NO_TLS) {
        return crate::net::tls_not_offered(server.ssh.is_some());
    }
    if says(error, transport::TLS_ERROR) {
        return failed("The server refused the connection.");
    }
    if says(error, transport::NOT_POSTGRES) {
        return failed("What answers there is not PostgreSQL. Check the host and the port.");
    }
    if says(error, transport::PLAIN_PASSWORD) {
        return failed(
            "The server asked for the password in plain text, which Mirno does not send without encryption.",
        )
        .in_category(FailureCategory::Login);
    }
    if too_large(error) {
        return failed("The server sent more data than a login allows.");
    }
    // The library names these kinds only in words.
    if says(error, "password missing") {
        return failed("The server wants a password. Enter one.")
            .in_category(FailureCategory::Login);
    }
    if error.to_string().starts_with("authentication error") {
        return failed(
            "Signing in did not work. The server uses a login method that Mirno does not support, or did not prove that it knows the password.",
        )
        .in_category(FailureCategory::Login);
    }
    if error.is_closed() || is_io(error) {
        return failed(
            "The server ended the connection before Mirno could sign in. Check that PostgreSQL answers on this port.",
        );
    }
    failed("Mirno did not understand the server. Check that PostgreSQL answers on this port.")
}

fn is_io(error: &tokio_postgres::Error) -> bool {
    error
        .source()
        .is_some_and(<dyn std::error::Error>::is::<std::io::Error>)
}

fn position(db: &DbError) -> Option<u32> {
    match db.position()? {
        ErrorPosition::Original(at) => Some(*at),
        ErrorPosition::Internal { .. } => None,
    }
}

/// What is told about a SQLSTATE.
struct Told {
    code: ErrorCode,
    sentence: &'static str,
    session_lost: bool,
    /// The sentence says nothing about the cause, so the SQLSTATE goes with it.
    names_sqlstate: bool,
}

impl Told {
    const fn new(code: ErrorCode, sentence: &'static str) -> Self {
        Self {
            code,
            sentence,
            session_lost: false,
            names_sqlstate: false,
        }
    }

    const fn database(sentence: &'static str) -> Self {
        Self::new(ErrorCode::DatabaseError, sentence)
    }

    const fn lost(sentence: &'static str) -> Self {
        Self {
            session_lost: true,
            ..Self::new(ErrorCode::Disconnected, sentence)
        }
    }

    const fn unknown() -> Self {
        Self {
            names_sqlstate: true,
            ..Self::database("The server could not run that statement.")
        }
    }
}

fn describe(sqlstate: &str) -> Told {
    match sqlstate {
        "25006" => Told::new(ErrorCode::SqlNotReadOnly, crate::messages::ONLY_READS),
        "42501" => Told::new(
            ErrorCode::PermissionDenied,
            "This account is not allowed to read that.",
        ),
        "42601" => Told::database("The statement has a syntax error."),
        "42P01" => Told::database("A table or view in the statement does not exist."),
        "42703" => Told::database("A column in the statement does not exist."),
        "42883" => {
            Told::database("A function or operator does not exist for those argument types.")
        }
        "42804" | "42846" => {
            Told::database("A value has a type that does not fit where it is used.")
        }
        "42P02" => Told::database("The statement uses a parameter that was not given."),
        "42P18" | "42P08" => {
            Told::database("The type of a parameter could not be worked out. Add a cast.")
        }
        "42702" | "42725" | "42P09" => Told::database("A name in the statement is ambiguous."),
        "42809" => Told::database("An object is not the kind of object the statement expects."),
        c if c.starts_with("42") => Told::database("The statement is not valid."),
        "22P02" => Told::database("A value has the wrong format for its type."),
        "22003" => Told::database("A number is out of range for its type."),
        "22012" => Told::database("Division by zero."),
        "22P01" => Told::database("A calculation overflowed."),
        "22007" | "22008" | "22009" => Told::database("A date or time value is not valid."),
        "22001" => Told::database("A text value is too long for its type."),
        "22021" | "22P05" => Told::database("A text value has bytes that are not valid text."),
        "22023" => Told::database("A function received a value it does not accept."),
        "2200F" | "22030" | "22032" | "22035" | "22036" | "22037" | "22038" | "22039" | "2203A"
        | "2203B" | "2203C" | "2203D" | "2203E" | "2203F" | "2203G" => Told::database(
            "A JSON function received text that is not valid JSON or not a valid path.",
        ),
        c if c.starts_with("22") => Told::database("A value is not valid for the operation."),
        "40001" | "40P01" => {
            Told::database("The server stopped the statement because of a conflict. Try again.")
        }
        "53200" => Told::database("The server ran out of memory for that statement."),
        "53100" => Told::database("The server ran out of disk space."),
        "53300" => Told::database("The server has no free connections."),
        c if c.starts_with("53") => {
            Told::database("The statement went over a limit set on the server.")
        }
        c if c.starts_with("54") => {
            Told::database("The statement is larger or more complex than the server allows.")
        }
        "55P03" => Told::database("A table is locked by another session. Try again."),
        "P0001" => Told::database("A function stopped the statement with an error."),
        "0A000" => Told::database("The server does not support that."),
        "XX000" | "XX001" | "XX002" => Told::database("The server reported an internal error."),
        c if c.starts_with("08") => Told::lost("The connection to the server was lost."),
        "25P03" => {
            Told::lost("The server closed the connection because it sat idle in a transaction.")
        }
        "57P01" | "57P02" | "57P03" => Told::lost("The server stopped or restarted."),
        _ => Told::unknown(),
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
        return stop::lost();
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
            Some(stop) => stop.error(),
            None if cause.overdue => stop::timed_out(),
            None => stop::interrupted(),
        };
    }
    if code == "55P03" && cause.overdue {
        return stop::timed_out();
    }
    let told = describe(code);
    // A function can pick the code, and what it says is its own word.
    if !raised_by_a_function(db) {
        tracing::info!(sqlstate = code, "the server refused a statement");
    }
    let mut message = told.sentence.to_owned();
    if let Some(at) = position(db).filter(|_| !cause.own_text) {
        message.push_str(&format!(" It starts at character {at}."));
    }
    if told.names_sqlstate {
        message.push_str(&format!(" Code {code}."));
    }
    let error = DriverError::new(told.code, message);
    if told.session_lost {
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
            let text = describe(code).sentence;
            assert!(text.ends_with('.'), "{code}");
            assert!(!text.contains('"') && !text.contains('\''), "{code}");
            assert!(text.len() < 90, "{code}: {text}");
        }
    }

    #[test]
    fn only_a_sentence_without_a_cause_names_the_code() {
        assert!(describe("99999").names_sqlstate);
        for code in ["53200", "42601", "22012", "08006"] {
            assert!(!describe(code).names_sqlstate, "{code}");
        }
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
