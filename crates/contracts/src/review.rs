//! The trusted review surface: looking at one change and asking for its approval.
//!
//! Review is a separate contract, like setup. Only a window labelled `review` may send these
//! requests, through its own command. The ordinary window can only ask the host to open it
//! ([`crate::Request::OpenReview`]). The review window does not approve either:
//! [`ReviewRequest::AskApproval`] opens a native dialog, and only a person's press there does.

use crate::{
    Connection, ConnectionId, ErrorCode, PreviewId, Proposal, ProposalId, Receipt, ServiceError,
    contract,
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
    /// The rows a test changed next to the rows of the preview that is shown. Rows are matched by
    /// key. Only the old values are compared, because the new ones follow from them.
    #[derive(Eq, Copy)]
    pub struct RowsCompared {
        pub same: u32,
        pub other_values: u32,
        pub only_here: u32,
        pub only_in_test: u32,
    }
}

contract! {
    /// What came of trying a change on a production dump. Evidence for a person, nothing else.
    pub struct DumpTest {
        /// The test itself, a proposal for the dump.
        pub proposal: Proposal,
        pub receipt: Option<Receipt>,
        pub connection_name: String,
        /// While a preview is shown and the values of the test are kept.
        pub compared: Option<RowsCompared>,
    }
}

contract! {
    /// One proposal with everything a person needs to judge it.
    pub struct ReviewSubject {
        pub project_name: String,
        pub connection: Connection,
        pub proposal: Proposal,
        /// Of the change, once it was applied or may have been.
        pub receipt: Option<Receipt>,
        /// The production dumps this change can be tried on.
        pub dumps: Vec<Connection>,
        /// Newest first. On each dump they go back to the last test that was applied.
        pub tests: Vec<DumpTest>,
        /// When this is a test: the name of the connection the change is meant for.
        pub meant_for: Option<String>,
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
        /// Drafts the same change for a production dump, to be reviewed and approved there. The
        /// preview of this one ends, so it needs a fresh one afterwards.
        TestOnDump { proposal_id: ProposalId, connection_id: ConnectionId },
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
        /// The test, which has a review of its own.
        TestOnDump { proposal_id: ProposalId },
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
