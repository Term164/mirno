use mirno_contracts::{ErrorCode, NextAction, ServiceError};

/// What kind of thing failed when a connection could not be made. Set where the error is made,
/// so no caller has to read message text to tell them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FailureCategory {
    /// Not told apart, or not about making a connection.
    #[default]
    Other,
    /// The network or the server's port: name, route, refusal, timeout.
    Transport,
    /// The SSH host: its key, its login, the route through it.
    Ssh,
    /// The certificate, the certificate authority file or the secure handshake.
    Tls,
    /// The database server refused the account or its password.
    Login,
    /// The server answered but the database or schema asked for is not available to the account.
    Database,
}

/// Driver failures, already stripped of endpoints, credentials and row values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError {
    pub code: ErrorCode,
    pub message: String,
    /// True when the session may hold unknown state and must be discarded.
    pub session_lost: bool,
    pub category: FailureCategory,
}

impl DriverError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            session_lost: false,
            category: FailureCategory::Other,
        }
    }

    #[must_use]
    pub fn in_category(mut self, category: FailureCategory) -> Self {
        self.category = category;
        self
    }

    #[must_use]
    pub fn session_lost(mut self) -> Self {
        self.session_lost = true;
        self
    }
}

impl std::fmt::Display for DriverError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for DriverError {}

impl From<DriverError> for ServiceError {
    fn from(error: DriverError) -> Self {
        let action = match error.code {
            ErrorCode::Disconnected | ErrorCode::ConnectionFailed => Some(NextAction::Reconnect),
            ErrorCode::IdentityMismatch => Some(NextAction::OpenConnectionSettings),
            ErrorCode::DatabaseError => Some(NextAction::EditSql),
            ErrorCode::TimedOut => Some(NextAction::Retry),
            _ => None,
        };
        let service = Self::new(error.code, error.message);
        match action {
            Some(action) => service.with_action(action),
            None => service,
        }
    }
}
