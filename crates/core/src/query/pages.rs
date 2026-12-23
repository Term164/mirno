//! Reading stored rows, with the check that the reader still may.

use crate::{
    Service,
    results::{PageLookup, ResultMeta},
    util::invalid,
};
use mirno_contracts::{Actor, ErrorCode, NextAction, ResultId, ResultPage, ServiceError};
use std::sync::Arc;

/// The rows were dropped to make room for others, or belong to an earlier run of Mirno.
pub(crate) fn rows_gone() -> ServiceError {
    ServiceError::new(
        ErrorCode::ResultExpired,
        "Those rows are no longer kept in memory. Run the query again to see them.",
    )
    .with_action(NextAction::RunAgain)
}

impl Service {
    /// Fetches a stored page for `requester`, rechecking who owns it and whether its grant still holds.
    pub(crate) async fn fetch_page(
        self: &Arc<Self>,
        requester: &Actor,
        result_id: &ResultId,
        sequence: u32,
    ) -> Result<ResultPage, ServiceError> {
        let meta = self.authorize_result(requester, result_id).await?;
        match self.results.get_page(&meta.result_id, sequence) {
            PageLookup::Found(page) => Ok(page),
            PageLookup::Expired | PageLookup::Unknown => Err(rows_gone()),
            PageLookup::OutOfRange => Err(invalid("That page does not exist.")),
        }
    }

    /// Checks that `requester` may use the handle: it must own it, and an agent's grant must still hold.
    pub(crate) async fn authorize_result(
        self: &Arc<Self>,
        requester: &Actor,
        result_id: &ResultId,
    ) -> Result<ResultMeta, ServiceError> {
        let Some(meta) = self.results.meta(result_id) else {
            return Err(ServiceError::new(
                ErrorCode::ResultExpired,
                "That result is no longer kept in memory. Run the query again to see it.",
            )
            .with_action(NextAction::RunAgain));
        };
        if !matches!(requester, Actor::Person) && requester != &meta.owner {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "That result handle was not created by this caller.",
            ));
        }
        if matches!(meta.owner, Actor::Person) {
            return Ok(meta);
        }
        let rt = self.runtime(&meta.target.connection_id)?;
        if rt.revision() != meta.target.revision {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "The connection changed after this result was produced.",
            ));
        }
        self.grants_still_live(&meta.grant_ids, rt.revision())
            .await?;
        Ok(meta)
    }

    pub(crate) fn first_page(&self, result_id: &ResultId) -> Option<ResultPage> {
        match self.results.get_page(result_id, 0) {
            PageLookup::Found(page) => Some(page),
            _ => None,
        }
    }
}
