use crate::contract;

contract! {
    #[derive(Eq, Hash, Copy)]
    #[serde(rename_all = "SCREAMING_SNAKE_CASE")]
    pub enum ErrorCode {
        UnsupportedProtocol,
        InvalidRequest,
        NotFound,
        AppNotRunning,
        NotPaired,
        PermissionDenied,
        GrantRequired,
        GrantExpired,
        /// The pinned revision no longer matches the configured connection.
        TargetChanged,
        /// The server or file behind the connection is not the one that was configured.
        IdentityMismatch,
        Disconnected,
        ConnectionFailed,
        SqlNotUnderstood,
        SqlNotReadOnly,
        SqlMultipleStatements,
        SqlFunctionNotApproved,
        MissingBinding,
        DatabaseError,
        TimedOut,
        Cancelled,
        ResultExpired,
        ConsumerStalled,
        Busy,
        CapabilityDisabled,
        PreviewExpired,
        Conflict,
        OutcomeUnknown,
        ProviderUnavailable,
        SecureStorageUnavailable,
        Internal,
    }
}

contract! {
    /// A safe follow-up the interface can offer beside an error.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum NextAction {
        Retry, Reconnect, RunAgain, EditSql, FillBindings, RequestAccess, CopyToCurrentRevision,
        OpenConnectionSettings, OpenProviderSetup, RefreshPreview, CompareChanges, CheckOutcome, ViewReason,
    }
}

contract! {
    /// An error that is safe to show. `message` never contains credentials, endpoints or row values.
    #[derive(Eq, thiserror::Error)]
    #[error("{code:?}: {message}")]
    pub struct ServiceError {
        pub code: ErrorCode,
        pub message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        pub next_action: Option<NextAction>,
    }
}

impl ServiceError {
    #[must_use]
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            next_action: None,
        }
    }
    #[must_use]
    pub fn with_action(mut self, action: NextAction) -> Self {
        self.next_action = Some(action);
        self
    }
}
