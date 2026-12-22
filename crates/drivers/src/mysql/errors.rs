//! Turns server and driver errors into messages that are safe to show.
//!
//! MySQL messages quote values, user names and host names. Only errors raised while a statement is
//! being prepared may be forwarded, and only for codes that quote nothing but the SQL text and
//! schema names. Everything else becomes a fixed sentence chosen by the error code.

use crate::{DriverError, FailureCategory, limits, stop};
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
    matches!(code, 1053 | 1077 | 1152 | 1927)
}

fn first_line(message: &str) -> String {
    let first = message.lines().next().unwrap_or_default();
    let clean: String = first
        .chars()
        .filter(|c| !c.is_control())
        .take(limits::MAX_ENGINE_MESSAGE_CHARS)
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

fn database(message: &str) -> DriverError {
    DriverError::new(ErrorCode::DatabaseError, message)
}

fn server(code: u16, message: &str, phase: Phase) -> DriverError {
    let connecting = phase == Phase::Connect;
    match code {
        1045 | 1698 | 1251 => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server refused the login. Check the user name and password.",
        ),
        1044 | 1227 if connecting => DriverError::new(
            ErrorCode::ConnectionFailed,
            "This account may not use that database.",
        ),
        1049 if connecting => {
            DriverError::new(ErrorCode::ConnectionFailed, "That database does not exist.")
        }
        1130 | 1129 | 3159 | 1040 | 1203 | 1226 | 1862 | 1396 | 1820 if connecting => {
            DriverError::new(
                ErrorCode::ConnectionFailed,
                match code {
                    1130 => "The server does not accept connections from this machine.",
                    1129 => "The server blocked this machine after repeated errors.",
                    3159 => "The server requires an encrypted connection.",
                    1040 | 1203 | 1226 => "The server has no free connection for this account.",
                    1862 | 1820 => "The password of this account must be changed first.",
                    _ => "The server refused the connection.",
                },
            )
        }
        _ if connecting => DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server refused the connection.",
        ),
        1142 | 1143 | 1044 | 1227 | 1370 | 1410 | 1141 => DriverError::new(
            ErrorCode::PermissionDenied,
            "This account is not allowed to read that table or column.",
        ),
        1792 | 1290 | 1795 => DriverError::new(
            ErrorCode::SqlNotReadOnly,
            "Only reads are allowed on this connection.",
        ),
        3024 | 1969 => stop::timed_out(),
        1317 => stop::interrupted(),
        1205 | 3572 => database("Another session holds a lock on a table this needs. Try again."),
        1213 => database("The server stopped the query to resolve a deadlock. Try again."),
        code if ends_connection(code) => DriverError::new(
            ErrorCode::Disconnected,
            "The database connection was closed by the server.",
        )
        .session_lost(),
        1292 | 1366 | 1367 | 1411 | 1525 | 1264 | 1265 | 1406 | 1441 | 1451 | 1452 => {
            database("A value could not be converted.")
        }
        1690 | 1291 => database("A number was out of range."),
        1365 => database("A calculation divided by zero."),
        3140 | 3141 | 3142 | 3143 | 3144 | 3145 | 3146 | 3147 | 3148 | 3149 | 3150 | 3151
        | 3152 | 3153 | 3154 | 3155 | 3156 | 3157 | 3158 | 3179 | 3180 | 3181 | 3182 | 3183
        | 3184 | 3185 | 3186 | 3187 | 3188 | 3189 | 3190 | 3191 | 3192 | 3193 | 3194 | 3195
        | 3196 | 3197 | 3198 | 3199 => {
            database("A JSON function received text that is not valid JSON or not a valid path.")
        }
        1038 | 1041 | 1114 | 1021 | 3169 => {
            database("The query needed more memory or room than the server allows.")
        }
        1104 | 3170 => database("The query would look at too many rows."),
        1449 | 1405 | 1733 => database("A view or routine uses an account that is not available."),
        1235 | 1295 => database("The server cannot prepare that kind of statement."),
        _ if phase == Phase::Prepare && FORWARDED_AT_PREPARE.contains(&code) => {
            database(&first_line(message))
        }
        _ if phase == Phase::PrepareChecked && FORWARDED_WHEN_CHECKED.contains(&code) => {
            database(&first_line(message))
        }
        _ if phase == Phase::PrepareChecked && FORWARDED_AT_PREPARE.contains(&code) => {
            database("The statement could not be completed.")
        }
        _ => database("The database could not run that statement."),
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
        Error::Server(failure) => match failure.code {
            1045 | 1698 | 1251 | 1044 | 1227 | 1862 | 1820 | 1396 => FailureCategory::Login,
            1049 => FailureCategory::Database,
            _ => FailureCategory::Transport,
        },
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
        assert!(mapped.message.chars().count() <= limits::MAX_ENGINE_MESSAGE_CHARS + 1);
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
}
