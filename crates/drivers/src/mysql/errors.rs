//! Turns server and driver errors into messages that are safe to show.
//!
//! MySQL messages quote values, user names and host names. Only errors raised while a statement is
//! being prepared may be forwarded, and only for codes that quote nothing but the SQL text and
//! schema names. Everything else becomes a fixed sentence chosen by the error code.

use crate::{
    DriverError, FailureCategory,
    change::common::{cannot_write, took_too_long},
    messages::{self, change as say},
    stop,
};
use mirno_contracts::ErrorCode;
use mysql_async::{DriverError as Driver, Error, IoError, TlsError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Connect,
    Prepare,
    /// Preparing a statement under a scope. Only what depends on the statement's text is shown.
    PrepareChecked,
    Run,
}

/// Server error numbers, grouped by what they tell a person. Each group is one sentence below.
mod codes {
    /// The server refused the login itself.
    pub const LOGIN_REFUSED: &[u16] = &[1045, 1698, 1251];
    /// The account may not use the database it asked for.
    pub const DATABASE_DENIED: &[u16] = &[1044, 1227];
    pub const DATABASE_MISSING: u16 = 1049;
    pub const HOST_NOT_ALLOWED: u16 = 1130;
    pub const HOST_BLOCKED: u16 = 1129;
    pub const TLS_REQUIRED: u16 = 3159;
    /// No free connection for the server or for the account.
    pub const NO_FREE_CONNECTION: &[u16] = &[1040, 1203, 1226];
    pub const PASSWORD_MUST_CHANGE: &[u16] = &[1862, 1820];
    /// The server would not create or change the account that a connection is made for.
    pub const ACCOUNT_REFUSED: u16 = 1396;
    /// The account may not read a table, a column or a routine.
    pub const ACCESS_DENIED: &[u16] = &[1142, 1143, 1044, 1227, 1370, 1410, 1141];
    /// The connection or the statement is read-only.
    pub const READ_ONLY: &[u16] = &[1792, 1290, 1795];
    pub const TIMED_OUT: &[u16] = &[3024, 1969];
    pub const INTERRUPTED: u16 = 1317;
    pub const LOCK_WAIT: &[u16] = &[1205, 3572];
    pub const DEADLOCK: u16 = 1213;
    pub const NOT_CONVERTIBLE: &[u16] = &[
        1292, 1366, 1367, 1411, 1525, 1264, 1265, 1406, 1441, 1451, 1452,
    ];
    pub const OUT_OF_RANGE: &[u16] = &[1690, 1291];
    pub const DIVIDED_BY_ZERO: u16 = 1365;
    /// The JSON functions' own errors, which fall in two runs of numbers.
    pub const JSON_FIRST: std::ops::RangeInclusive<u16> = 3140..=3158;
    pub const JSON_SECOND: std::ops::RangeInclusive<u16> = 3179..=3199;
    pub const OUT_OF_MEMORY: &[u16] = &[1038, 1041, 1114, 1021, 3169];
    pub const TOO_MANY_ROWS: &[u16] = &[1104, 3170];
    /// A view or routine runs as an account that is gone or may not be used.
    pub const DEFINER_UNAVAILABLE: &[u16] = &[1449, 1405, 1733];
    /// An unknown table, column or database.
    pub const MISSING_OBJECT: &[u16] = &[1146, 1054, 1049, 1051];
    pub const DUPLICATE: &[u16] = &[1062, 1586];
    pub const CHECK_FAILED: u16 = 3819;
    pub const VALUE_MISSING: &[u16] = &[1048, 1364];
    pub const NO_SUCH_PARENT: &[u16] = &[1216, 1452];
    pub const STILL_REFERRED_TO: &[u16] = &[1217, 1451];
    pub const DISK_FULL: &[u16] = &[1021, 1114];
    /// `SIGNAL` in a trigger.
    pub const RAISED: u16 = 1644;
    /// The server was made read-only while it was running.
    pub const READ_ONLY_MODE: u16 = 1836;
    /// A group of servers did not agree on the change and undid it.
    pub const GROUP_REFUSED: u16 = 3101;

    /// The server refuses the commit itself for these.
    pub fn is_refused_at_commit(code: u16) -> bool {
        matches!(code, DEADLOCK | GROUP_REFUSED | 1290 | READ_ONLY_MODE)
    }

    pub const NOT_PREPARABLE: &[u16] = &[1235, 1295];
    /// Server errors that come with the end of the connection that got them.
    pub const ENDS_CONNECTION: &[u16] = &[1053, 1077, 1152, 1927];

    /// Whether the server's answer to a connect was about the login or the account.
    pub fn is_login_problem(code: u16) -> bool {
        LOGIN_REFUSED.contains(&code)
            || DATABASE_DENIED.contains(&code)
            || PASSWORD_MUST_CHANGE.contains(&code)
            || code == ACCOUNT_REFUSED
    }
}

/// Codes whose text can only repeat what the caller wrote or the names in the schema.
const FORWARDED_AT_PREPARE: &[u16] = &[
    1046, 1049, 1051, 1052, 1054, 1055, 1060, 1064, 1066, 1109, 1111, 1140, 1146, 1222, 1241, 1247,
    1248, 1250, 1305, 1318, 1356, 1582, 1583, 1630, 3065,
];

/// What a statement under a scope may be told when it does not prepare: codes whose text depends
/// on the statement alone. A failed prepare holds no lock, so nothing has judged the tables, and a
/// text that depends on a table or a column would tell whether a name outside the scope exists.
/// Everything else gets the fixed answer.
const FORWARDED_WHEN_CHECKED: &[u16] =
    &[1064, 1066, 1111, 1241, 1247, 1248, 1250, 1582, 1583, 3065];

/// Server error numbers the worker acts on by name, as the server's manual calls them.
pub(crate) mod number {
    pub const ER_PARSE_ERROR: u16 = 1064;
    pub const ER_NOT_SUPPORTED_YET: u16 = 1235;
    pub const ER_UNSUPPORTED_PS: u16 = 1295;
    pub const ER_VIEW_NO_EXPLAIN: u16 = 1345;
}

/// The table or a column of it is not there any more.
pub(crate) fn is_missing_object(error: &Error) -> bool {
    matches!(error, Error::Server(failure) if codes::MISSING_OBJECT.contains(&failure.code))
}

/// The account has no right to what it asked for.
pub(crate) fn is_refused_right(error: &Error) -> bool {
    matches!(error, Error::Server(failure) if codes::ACCESS_DENIED.contains(&failure.code))
}

/// Whether an error that a `COMMIT` got says for certain that everything was undone or will be
/// with the end of the connection.
pub(crate) fn is_rolled_back(error: &Error) -> bool {
    matches!(error, Error::Server(failure) if codes::is_refused_at_commit(failure.code))
}

/// Why a change was not written. Never repeats the server's text, which can quote values.
pub(crate) fn write_error(error: &Error) -> DriverError {
    let Error::Server(failure) = error else {
        return cannot_write(
            "The connection to the server was lost before the change was finished. It was undone.",
        );
    };
    match failure.code {
        code if codes::TIMED_OUT.contains(&code) || code == codes::INTERRUPTED => took_too_long(),
        code if codes::ACCESS_DENIED.contains(&code) => DriverError::new(
            ErrorCode::PermissionDenied,
            "The account for changes is not allowed to read or change that.",
        ),
        code if codes::DUPLICATE.contains(&code) => cannot_write(say::BREAKS_UNIQUE),
        codes::CHECK_FAILED => cannot_write(say::BREAKS_CHECK),
        code if codes::VALUE_MISSING.contains(&code) => cannot_write(say::BREAKS_NOT_NULL),
        code if codes::NO_SUCH_PARENT.contains(&code) => cannot_write(say::BREAKS_FOREIGN_KEY),
        code if codes::STILL_REFERRED_TO.contains(&code) => {
            cannot_write("Another table still refers to an old value (FOREIGN KEY).")
        }
        code if codes::LOCK_WAIT.contains(&code) => {
            cannot_write("Another session is using these rows or this table. Try again.")
        }
        codes::DEADLOCK | codes::GROUP_REFUSED => {
            cannot_write("The server stopped the change because of a conflict. Try again.")
        }
        code if codes::READ_ONLY.contains(&code) || code == codes::READ_ONLY_MODE => {
            cannot_write("The server only allows reading right now.")
        }
        code if codes::DISK_FULL.contains(&code) => {
            cannot_write("The server ran out of disk space.")
        }
        codes::RAISED => cannot_write("A trigger of the table refused the change."),
        code if codes::NOT_CONVERTIBLE.contains(&code) || codes::OUT_OF_RANGE.contains(&code) => {
            cannot_write("A new value is not of the type the column takes.")
        }
        code => cannot_write(format!(
            "The database could not apply the change. Code {code}."
        )),
    }
}

/// The server will not explain a statement that is not a read: it does not parse, or it is of a
/// kind that cannot be prepared or explained.
pub(crate) fn is_not_explainable(code: u16) -> bool {
    matches!(
        code,
        number::ER_PARSE_ERROR | number::ER_NOT_SUPPORTED_YET | number::ER_UNSUPPORTED_PS
    )
}

/// Server errors that come with the end of the connection that got them. The connection is not
/// usable after one of these, whatever the statement was.
pub(crate) fn ends_connection(code: u16) -> bool {
    codes::ENDS_CONNECTION.contains(&code)
}

fn database(message: &str) -> DriverError {
    DriverError::new(ErrorCode::DatabaseError, message)
}

fn connect_refusal(code: u16) -> DriverError {
    let sentence = if codes::DATABASE_DENIED.contains(&code) {
        "This account may not use that database."
    } else if code == codes::DATABASE_MISSING {
        "That database does not exist."
    } else if code == codes::HOST_NOT_ALLOWED {
        "The server does not accept connections from this machine."
    } else if code == codes::HOST_BLOCKED {
        "The server blocked this machine after repeated errors."
    } else if code == codes::TLS_REQUIRED {
        "The server requires an encrypted connection."
    } else if codes::NO_FREE_CONNECTION.contains(&code) {
        "The server has no free connection for this account."
    } else if codes::PASSWORD_MUST_CHANGE.contains(&code) {
        "The password of this account must be changed first."
    } else {
        "The server refused the connection."
    };
    DriverError::new(ErrorCode::ConnectionFailed, sentence)
}

fn server(code: u16, message: &str, phase: Phase) -> DriverError {
    if codes::LOGIN_REFUSED.contains(&code) {
        return DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server refused the login. Check the user name and password.",
        );
    }
    if phase == Phase::Connect {
        return connect_refusal(code);
    }
    let json = codes::JSON_FIRST.contains(&code) || codes::JSON_SECOND.contains(&code);
    match code {
        _ if codes::ACCESS_DENIED.contains(&code) => DriverError::new(
            ErrorCode::PermissionDenied,
            "This account is not allowed to read that table or column.",
        ),
        _ if codes::READ_ONLY.contains(&code) => messages::only_reads(),
        _ if codes::TIMED_OUT.contains(&code) => stop::timed_out(),
        codes::INTERRUPTED => stop::interrupted(),
        _ if codes::LOCK_WAIT.contains(&code) => {
            database("Another session holds a lock on a table this needs. Try again.")
        }
        codes::DEADLOCK => {
            database("The server stopped the query to resolve a deadlock. Try again.")
        }
        code if ends_connection(code) => DriverError::new(
            ErrorCode::Disconnected,
            "The database connection was closed by the server.",
        )
        .session_lost(),
        _ if codes::NOT_CONVERTIBLE.contains(&code) => database("A value could not be converted."),
        _ if codes::OUT_OF_RANGE.contains(&code) => database("A number was out of range."),
        codes::DIVIDED_BY_ZERO => database("A calculation divided by zero."),
        _ if json => {
            database("A JSON function received text that is not valid JSON or not a valid path.")
        }
        _ if codes::OUT_OF_MEMORY.contains(&code) => {
            database("The query needed more memory or room than the server allows.")
        }
        _ if codes::TOO_MANY_ROWS.contains(&code) => {
            database("The query would look at too many rows.")
        }
        _ if codes::DEFINER_UNAVAILABLE.contains(&code) => {
            database("A view or routine uses an account that is not available.")
        }
        _ if codes::NOT_PREPARABLE.contains(&code) => {
            database("The server cannot prepare that kind of statement.")
        }
        _ if phase == Phase::Prepare && FORWARDED_AT_PREPARE.contains(&code) => {
            database(&messages::first_line(message))
        }
        _ if phase == Phase::PrepareChecked && FORWARDED_WHEN_CHECKED.contains(&code) => {
            database(&messages::first_line(message))
        }
        _ if phase == Phase::PrepareChecked && FORWARDED_AT_PREPARE.contains(&code) => {
            database("The statement could not be completed.")
        }
        _ => database(messages::STATEMENT_FAILED),
    }
}

/// Maps a failure. `phase` says whether the text may still quote the statement.
pub(crate) fn map(error: &Error, phase: Phase) -> DriverError {
    let connecting = phase == Phase::Connect;
    let mut mapped = match error {
        Error::Server(failure) => server(failure.code, &failure.message, phase),
        Error::Io(IoError::Tls(TlsError::Tls(tls))) => crate::net::tls_error(tls),
        Error::Io(IoError::Tls(_)) => tls_refused(),
        Error::Io(IoError::Io(io)) => {
            if let Some(told) = crate::net::tls_failure(io) {
                told
            } else if connecting {
                DriverError::new(
                    ErrorCode::ConnectionFailed,
                    "The server could not be reached.",
                )
            } else {
                lost()
            }
        }
        Error::Driver(driver) => driver_error(driver, connecting),
        Error::Url(_) | Error::Other(_) => {
            if connecting {
                DriverError::new(
                    ErrorCode::ConnectionFailed,
                    "The server could not be reached.",
                )
            } else {
                lost()
            }
        }
    };
    if connecting {
        let category = connect_category(error, &mapped);
        mapped = mapped.in_category(category);
    }
    if error.is_fatal() && !mapped.session_lost && !connecting {
        mapped.session_lost()
    } else {
        mapped
    }
}

/// The category of a failed connect. A certificate problem keeps the category the transport
/// module gave it; the server's own answers are told by their error number.
fn connect_category(error: &Error, mapped: &DriverError) -> FailureCategory {
    if mapped.category != FailureCategory::Other {
        return mapped.category;
    }
    match error {
        Error::Server(failure) if codes::is_login_problem(failure.code) => FailureCategory::Login,
        Error::Server(failure) if failure.code == codes::DATABASE_MISSING => {
            FailureCategory::Database
        }
        Error::Server(_) => FailureCategory::Transport,
        Error::Io(IoError::Tls(_)) => FailureCategory::Tls,
        _ => FailureCategory::Transport,
    }
}

fn tls_refused() -> DriverError {
    DriverError::new(
        ErrorCode::ConnectionFailed,
        "The server's certificate was not accepted. Check the certificate authority and the server name.",
    )
}

fn lost() -> DriverError {
    DriverError::new(ErrorCode::Disconnected, "The database connection was lost.").session_lost()
}

fn driver_error(error: &Driver, connecting: bool) -> DriverError {
    match error {
        Driver::NoClientSslFlagFromServer => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server does not offer an encrypted connection, so Mirno did not connect.",
        ),
        Driver::CleartextPluginDisabled => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server asked for the password in plain text, which Mirno never sends.",
        ),
        Driver::UnknownAuthPlugin { .. } | Driver::MysqlOldPasswordDisabled => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server uses a login method Mirno does not support.",
        ),
        Driver::PacketTooLarge => DriverError::new(
            ErrorCode::DatabaseError,
            "A row is larger than this connection reads.",
        )
        .session_lost(),
        Driver::LocalInfile(_) => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server asked for a local file, which Mirno never sends.",
        )
        .session_lost(),
        Driver::ConnectionClosed if !connecting => lost(),
        _ if connecting => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server answered in a way Mirno does not understand.",
        ),
        _ => DriverError::new(
            ErrorCode::DatabaseError,
            "The server answered in a way Mirno does not understand.",
        )
        .session_lost(),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use mysql_async::ServerError;

    fn failure(code: u16, message: &str) -> Error {
        Error::Server(ServerError {
            code,
            message: message.to_owned(),
            state: "HY000".to_owned(),
        })
    }

    #[test]
    fn privilege_errors_never_repeat_user_or_host_names() {
        for code in [1142, 1143, 1044, 1227] {
            let mapped = map(
                &failure(
                    code,
                    "SELECT command denied to user 'SENTINEL-USER'@'SENTINEL-HOST' for table 't'",
                ),
                Phase::Prepare,
            );
            assert_eq!(mapped.code, ErrorCode::PermissionDenied, "{code}");
            assert!(!mapped.message.contains("SENTINEL"), "{code}");
        }
        let login = map(
            &failure(
                1045,
                "Access denied for user 'SENTINEL-USER'@'SENTINEL-HOST'",
            ),
            Phase::Connect,
        );
        assert_eq!(login.code, ErrorCode::ConnectionFailed);
        assert!(!login.message.contains("SENTINEL"));
    }

    #[test]
    fn execution_errors_are_fixed_sentences_whatever_the_server_quoted() {
        for code in [1292, 1366, 1690, 1365, 3140, 1406, 1062, 1048, 1451, 9999] {
            let mapped = map(
                &failure(code, "Incorrect value: 'SENTINEL-ROWVALUE' for column 'x'"),
                Phase::Run,
            );
            assert!(!mapped.message.contains("SENTINEL"), "{code}");
            assert!(!mapped.message.contains("'"), "{code}");
        }
        assert_eq!(
            map(&failure(3024, "x"), Phase::Run).code,
            ErrorCode::TimedOut
        );
        assert_eq!(
            map(&failure(1317, "x"), Phase::Run).code,
            ErrorCode::Cancelled
        );
        assert_eq!(
            map(&failure(1792, "x"), Phase::Run).code,
            ErrorCode::SqlNotReadOnly
        );
    }

    #[test]
    fn prepare_errors_forward_a_cleaned_first_line_for_known_codes_only() {
        let long = format!("line one {}\nline two SENTINEL", "x".repeat(500));
        let mapped = map(&failure(1064, &long), Phase::Prepare);
        assert!(mapped.message.chars().count() <= crate::limits::MAX_ENGINE_MESSAGE_CHARS + 1);
        assert!(!mapped.message.contains("SENTINEL"));
        assert!(mapped.message.ends_with('.'));
        let other = map(
            &failure(1449, "The user ('u'@'h') does not exist"),
            Phase::Prepare,
        );
        assert!(!other.message.contains("'u'"));
        let unknown = map(&failure(4242, "values 'SENTINEL'"), Phase::Prepare);
        assert_eq!(
            unknown.message,
            "The database could not run that statement."
        );
    }

    #[test]
    fn a_missing_tls_offer_and_a_closed_connection_have_their_own_sentences() {
        let no_tls = map(
            &Error::Driver(Driver::NoClientSslFlagFromServer),
            Phase::Connect,
        );
        assert_eq!(no_tls.code, ErrorCode::ConnectionFailed);
        assert!(no_tls.message.contains("encrypted"));
        let closed = map(&Error::Driver(Driver::ConnectionClosed), Phase::Run);
        assert_eq!(closed.code, ErrorCode::Disconnected);
        assert!(closed.session_lost);
    }

    #[test]
    fn the_login_codes_are_told_apart_from_the_rest_when_connecting() {
        for code in [1045, 1698, 1251, 1044, 1227, 1862, 1820, 1396] {
            assert!(codes::is_login_problem(code), "{code}");
        }
        for code in [1049, 1130, 1129, 3159, 1040, 1203, 1226, 1064, 2002] {
            assert!(!codes::is_login_problem(code), "{code}");
        }
        assert_eq!(
            connect_refusal(1130).message,
            "The server does not accept connections from this machine."
        );
        assert_eq!(
            connect_refusal(1396).message,
            "The server refused the connection."
        );
        assert_eq!(
            server(1049, "", Phase::Connect).message,
            "That database does not exist."
        );
        // Outside a connect, the same number is a statement error.
        assert_eq!(
            server(1049, "Unknown database 'x'", Phase::Prepare).message,
            "Unknown database 'x'."
        );
    }
}
