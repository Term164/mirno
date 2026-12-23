//! The trusted review surface: looking at one change and asking for its approval.
//!
//! Review is a separate contract, like setup. Only a window labelled `review` may send these
//! requests, through its own command. The ordinary window can only ask the host to open it
//! ([`crate::Request::OpenReview`]). The review window does not approve either:
//! [`ReviewRequest::AskApproval`] opens a native dialog, and only a person's press there does.

use crate::{
    Connection, ErrorCode, PreviewId, Proposal, ProposalId, Receipt, ServiceError, contract,
};

contract! {
    pub struct ReviewRequestEnvelope { pub protocol: u32, pub request_id: String, pub request: ReviewRequest }
}

contract! {
    pub struct ReviewResponseEnvelope { pub protocol: u32, pub request_id: String, pub outcome: ReviewOutcome }
}

contract! {
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum ReviewOutcome { Ok { response: Box<ReviewResponse> }, Error { error: ServiceError } }
}

contract! {
    /// One proposal with everything a person needs to judge it.
    pub struct ReviewSubject {
        pub project_name: String,
        pub connection: Connection,
        pub proposal: Proposal,
        /// Of the change, once it was applied or may have been.
        pub receipt: Option<Receipt>,
    }
}

contract! {
    /// Everything the review window may ask for.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ReviewRequest {
        LoadReview { proposal_id: ProposalId },
        /// Reads the rows the change would touch, on a read-only session. An earlier preview ends.
        Preview { proposal_id: ProposalId },
        /// Asks for a native confirmation of exactly this preview. A yes applies it once.
        AskApproval { proposal_id: ProposalId, preview_id: PreviewId },
    }
}

contract! {
    /// Each variant answers the request with the same `kind`.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ReviewResponse {
        LoadReview { subject: ReviewSubject },
        Preview { subject: ReviewSubject },
        /// `approved` is false when the person did not approve. Nothing was changed then.
        AskApproval { subject: ReviewSubject, approved: bool },
    }
}

impl ReviewRequestEnvelope {
    /// Rejects requests from an incompatible client before anything is interpreted.
    ///
    /// # Errors
    /// Returns `UnsupportedProtocol` when the version differs.
    pub fn check_protocol(&self) -> Result<(), ServiceError> {
        if self.protocol == crate::PROTOCOL_VERSION {
            Ok(())
        } else {
            Err(ServiceError::new(
                ErrorCode::UnsupportedProtocol,
                format!(
                    "Protocol {} is not supported. This build uses {}.",
                    self.protocol,
                    crate::PROTOCOL_VERSION
                ),
            ))
        }
    }
}

impl ReviewResponseEnvelope {
    #[must_use]
    pub fn from_result(request_id: String, result: Result<ReviewResponse, ServiceError>) -> Self {
        let outcome = match result {
            Ok(response) => ReviewOutcome::Ok {
                response: Box::new(response),
            },
            Err(error) => ReviewOutcome::Error { error },
        };
        Self {
            protocol: crate::PROTOCOL_VERSION,
            request_id,
            outcome,
        }
    }
}
