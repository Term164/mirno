//! Errors a person can read. They never carry credentials, endpoints or row values.

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolErrorCode {
    AppNotRunning,
    InvalidRequest,
    NotFound,
}

impl ToolErrorCode {
    /// Same spelling as `ErrorCode` in the contracts crate.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppNotRunning => "APP_NOT_RUNNING",
            Self::InvalidRequest => "INVALID_REQUEST",
            Self::NotFound => "NOT_FOUND",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ToolError {
    pub code: ToolErrorCode,
    pub message: String,
}

impl ToolError {
    #[must_use]
    pub fn new(code: ToolErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn app_not_running() -> Self {
        Self::new(
            ToolErrorCode::AppNotRunning,
            "Mirno is not running. Open Mirno, then try again.",
        )
    }

    #[must_use]
    pub fn structured(&self) -> Value {
        json!({ "error": { "code": self.code.as_str(), "message": self.message } })
    }
}
