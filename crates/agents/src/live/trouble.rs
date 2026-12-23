//! What can go wrong with an answer, in words for a person. A program's own text can hold account
//! details or an address, so it is never repeated.

use mirno_contracts::{ErrorCode, NextAction, ServiceError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Trouble {
    SignedOut,
    LimitReached,
    /// The service answered that it cannot answer.
    Overloaded,
    /// There was no answer from the service at all.
    Unreachable,
    TooLong,
    NoSuchModel,
    Declined,
    Unknown,
}

/// Something a person can simply try again.
pub(super) fn failed(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::ProviderUnavailable, message).with_action(NextAction::Retry)
}

impl Trouble {
    pub(super) fn explain(self, name: &str) -> ServiceError {
        let unavailable = |message| ServiceError::new(ErrorCode::ProviderUnavailable, message);
        match self {
            Self::SignedOut => unavailable(format!("{name} is not signed in, or its sign-in has ended. Sign in to it in its own app, then try again."))
                .with_action(NextAction::OpenProviderSetup),
            Self::LimitReached => unavailable(format!("Your {name} usage limit is reached. Try again later, or choose another model.")),
            Self::Overloaded => failed(format!("{name}'s service is not answering right now. Try again in a moment.")),
            Self::Unreachable => failed(format!("{name} could not reach its service. Check your network, then try again.")),
            Self::TooLong => unavailable("This conversation is too long for the model. Start a new one, or choose another model.".to_owned()),
            Self::NoSuchModel => unavailable(format!("{name} cannot use this model. Choose another one.")),
            Self::Declined => unavailable(format!("{name}'s service declined this question.")),
            Self::Unknown => failed(format!("{name} stopped with an error. Try again.")),
        }
    }

    /// From the status a service answered with.
    pub(super) fn from_status(status: u16) -> Self {
        match status {
            401 | 403 => Self::SignedOut,
            429 => Self::LimitReached,
            500.. => Self::Overloaded,
            _ => Self::Unknown,
        }
    }
}
