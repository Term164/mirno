use mirno_contracts::{ErrorCode, NextAction, ServiceError};

/// Driver failures, already stripped of endpoints, credentials and row values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverError {
    pub code: ErrorCode,
    pub message: String,
    /// True when the session may hold unknown state and must be discarded.
    pub session_lost: bool,
}

impl DriverError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            session_lost: false,
        }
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
