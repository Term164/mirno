//! What the review window may ask for.

use super::states;
use crate::{ReviewedIn, Service, util::not_found};
use mirno_contracts::{
    Proposal, ProposalId, ProposalState, Receipt, ReviewRequest, ReviewRequestEnvelope,
    ReviewResponse, ReviewResponseEnvelope, ReviewSubject, ServiceError,
};
use std::sync::Arc;

/// A review window's handle on the service.
#[derive(Clone)]
pub struct ReviewSession {
    service: Arc<Service>,
}

impl ReviewSession {
    pub async fn handle(&self, envelope: ReviewRequestEnvelope) -> ReviewResponseEnvelope {
        let request_id = envelope.request_id.clone();
        let result = match envelope.check_protocol() {
            Err(error) => Err(error),
            Ok(()) => {
                self.service
                    .dispatch_review(&request_id, envelope.request)
                    .await
            }
        };
        ReviewResponseEnvelope::from_result(request_id, result)
    }
}

impl Service {
    /// Opens the session a window labelled `review` uses.
    #[must_use]
    pub fn open_review_session(self: &Arc<Self>) -> ReviewSession {
        ReviewSession {
            service: Arc::clone(self),
        }
    }

    async fn dispatch_review(
        self: &Arc<Self>,
        request_id: &str,
        request: ReviewRequest,
    ) -> Result<ReviewResponse, ServiceError> {
        self.ensure_open()?;
        Ok(match request {
            ReviewRequest::LoadReview { proposal_id } => ReviewResponse::LoadReview {
                subject: self.review_subject(&proposal_id).await?,
            },
            ReviewRequest::Preview { proposal_id } => {
                self.preview_change(request_id, &proposal_id).await?;
                ReviewResponse::Preview {
                    subject: self.review_subject(&proposal_id).await?,
                }
            }
            ReviewRequest::AskApproval {
                proposal_id,
                preview_id,
            } => {
                let approved = self
                    .ask_approval(request_id, &proposal_id, &preview_id)
                    .await?;
                ReviewResponse::AskApproval {
                    subject: self.review_subject(&proposal_id).await?,
                    approved,
                }
            }
            ReviewRequest::TestOnDump {
                proposal_id,
                connection_id,
            } => ReviewResponse::TestOnDump {
                proposal_id: self.test_on_dump(&proposal_id, &connection_id).await?.id,
            },
        })
    }

    async fn review_subject(&self, id: &ProposalId) -> Result<ReviewSubject, ServiceError> {
        let proposal = self.proposal(id).await?;
        let project = self.project(&proposal.target.project_id).await?;
        let connection = self
            .runtime(&proposal.target.connection_id)
            .map_err(|_| not_found("connection"))?
            .view();
        Ok(ReviewSubject {
            project_name: project.name,
            connection,
            receipt: self.receipt_of(&proposal).await?,
            dumps: self.dumps_for(&proposal)?,
            tests: self.tests_of(&proposal).await?,
            meant_for: self.meant_for(&proposal).await?,
            proposal,
        })
    }

    /// The receipt of a change that was applied or may have been.
    pub(super) async fn receipt_of(
        &self,
        proposal: &Proposal,
    ) -> Result<Option<Receipt>, ServiceError> {
        match states::receipt_of(&proposal.state) {
            Some(id) => Ok(Some(self.receipt(id).await?)),
            None => Ok(None),
        }
    }

    /// Starts the review of a change, and says whether it is in a window of its own. Where the
    /// environment needs none and the dialog shows the change, the rows are read and the dialog asks
    /// at once. The caller names only the proposal, so it can neither choose the way nor what is
    /// approved.
    pub(crate) async fn open_review(
        self: &Arc<Self>,
        request_id: &str,
        id: &ProposalId,
    ) -> Result<bool, ServiceError> {
        let proposal = self.proposal(id).await?;
        // A connection that was removed has no rules to read. The window says what happened to it.
        let in_window = self
            .runtime(&proposal.target.connection_id)
            .map_or(true, |rt| rt.rules().reviews_in_window);
        if in_window || !self.confirmation.shows_changes() {
            let host = &self.setup.config.host;
            host.open_review_window(proposal.id).await?;
            return Ok(true);
        }
        // Taken first, so that a second request cannot end the preview an open dialog is about.
        let asking = self.changes.begin_asking()?;
        let proposal = self.preview_change(request_id, id).await?;
        if let ProposalState::Previewed { preview_id, .. } = &proposal.state {
            let from = ReviewedIn::MainWindow;
            self.ask_with(asking, from, request_id, id, preview_id)
                .await?;
        }
        Ok(false)
    }
}
