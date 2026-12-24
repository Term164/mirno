//! Reading stored rows, with the check that the reader still may.

use crate::{
    Service,
    results::{PageLookup, ResultMeta, ValueLookup},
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

    /// The whole text of a cell that is cut in its page. Only the window asks for it: agents and
    /// paired programs have no request that reaches it.
    pub(crate) async fn fetch_cell_value(
        self: &Arc<Self>,
        result_id: &ResultId,
        row: u32,
        column_id: &str,
    ) -> Result<String, ServiceError> {
        let meta = self.authorize_result(&Actor::Person, result_id).await?;
        let column = meta
            .columns
            .iter()
            .position(|column| column.id == column_id)
            .ok_or_else(|| invalid("That column does not exist."))?;
        match self.results.whole_value(&meta.result_id, row, column) {
            ValueLookup::Found(text) => Ok(text),
            ValueLookup::Expired => Err(rows_gone()),
            ValueLookup::NotCut => Err(invalid("That value is not cut off.")),
            ValueLookup::NotKept(bytes) => Err(self.value_not_kept(bytes)),
        }
    }

    fn value_not_kept(&self, bytes: u64) -> ServiceError {
        let most = self.limits.long_values.value_max_bytes;
        let fits = usize::try_from(bytes).is_ok_and(|bytes| bytes <= most);
        ServiceError::new(
            ErrorCode::ResultExpired,
            if fits {
                "This result has more long values than Mirno keeps. Run a query for this row alone to read the value in full."
            } else {
                "This value is too long to show in full. Select a part of it in the query."
            },
        )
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
