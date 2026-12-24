//! The one approval of a change. Only a press in the native dialog gives it.

use super::{
    Preview,
    states::{Step, after},
    words,
};
use crate::{
    ChangePrompt, ReviewedIn, Service,
    state::Serial,
    util::{broken_off, not_found},
};
use mirno_contracts::{
    ErrorCode, NextAction, PreviewId, Proposal, ProposalId, ProposalState, ServiceError,
};
use mirno_store::Moved;
use std::sync::Arc;

fn preview_over() -> ServiceError {
    ServiceError::new(
        ErrorCode::PreviewExpired,
        "This preview expired. Fetch current values before approving.",
    )
    .with_action(NextAction::RefreshPreview)
}

impl Service {
    /// The preview, if it can still be approved. One that cannot ends here.
    async fn approvable(
        &self,
        proposal: &ProposalId,
        preview: &PreviewId,
    ) -> Result<Arc<Preview>, ServiceError> {
        let Some(found) = self.changes.preview(proposal, preview) else {
            return Err(preview_over());
        };
        if self.clock.now() >= found.expires_at {
            self.expire(proposal).await?;
            return Err(preview_over());
        }
        if found.rt.is_retired() {
            self.expire(proposal).await?;
            return Err(found.rt.retired_error());
        }
        Ok(found)
    }

    /// Asks the person, and applies the change when they say yes. The answer says whether they
    /// did. The names of the proposal and the preview are all that comes from outside.
    pub(super) async fn ask_approval(
        self: &Arc<Self>,
        request_id: &str,
        id: &ProposalId,
        preview: &PreviewId,
    ) -> Result<bool, ServiceError> {
        let asking = self.changes.begin_asking()?;
        let from = ReviewedIn::ReviewWindow;
        self.ask_with(asking, from, request_id, id, preview).await
    }

    /// `asking` is held until the dialog has its answer.
    pub(super) async fn ask_with(
        self: &Arc<Self>,
        asking: Serial<'_>,
        reviewed_in: ReviewedIn,
        request_id: &str,
        id: &ProposalId,
        preview: &PreviewId,
    ) -> Result<bool, ServiceError> {
        let shown = self.approvable(id, preview).await?;
        let prompt = self.change_prompt(&shown, reviewed_in).await?;
        if !self.confirm(self.confirmation.confirm_change(prompt)).await {
            return Ok(false);
        }
        // Everything is looked at again, because the dialog may have been open for a while.
        self.approvable(id, preview).await?;
        let work = self.begin_work()?;
        let Some(approved) = self.changes.take_preview(id, preview) else {
            return Err(preview_over());
        };
        let proposal = self.begin_executing(id, preview).await?;
        drop(asking);
        // Runs to its end once it began, also when the window that asked is closed.
        let service = Arc::clone(self);
        let request_id = request_id.to_owned();
        let applied = tokio::spawn(async move {
            let _work = work;
            service
                .apply_change(&request_id, &proposal, &approved)
                .await
        });
        applied
            .await
            .map_err(|error| broken_off("change", &error))??;
        Ok(true)
    }

    /// The stored state has to agree that this preview is the current one.
    async fn begin_executing(
        &self,
        id: &ProposalId,
        preview: &PreviewId,
    ) -> Result<Proposal, ServiceError> {
        let (key, approved) = (id.clone(), preview.clone());
        let moved = self
            .db(move |db| {
                db.move_proposal(&key, |state| match state {
                    ProposalState::Previewed { preview_id, .. } if *preview_id != approved => None,
                    _ => after(state, Step::Execute, || ProposalState::Executing),
                })
            })
            .await?
            .ok_or_else(|| not_found("proposal"))?;
        match moved {
            Moved::Done(proposal) => {
                self.publish_proposal(&proposal).await;
                Ok(proposal)
            }
            Moved::Refused(_) => Err(preview_over()),
        }
    }

    async fn change_prompt(
        &self,
        preview: &Preview,
        reviewed_in: ReviewedIn,
    ) -> Result<ChangePrompt, ServiceError> {
        let rt = &preview.rt;
        let project = self.project(&rt.seed.project_id).await?;
        Ok(ChangePrompt {
            reviewed_in,
            project_name: project.name,
            connection_name: rt.name(),
            environment: rt.seed.environment,
            endpoint_label: rt.seed.endpoint_label.clone(),
            database: rt.seed.database.clone(),
            table: preview.set.table.clone(),
            action: preview.set.action,
            filled_in: preview.set.filled_in.clone(),
            rows: words::row_changes(&preview.set),
            retention_days: self.changes.limits.retention_days,
            warnings: preview.warnings.clone(),
            is_revert: preview.reverts.is_some(),
        })
    }
}
