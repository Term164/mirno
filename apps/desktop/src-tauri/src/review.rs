//! The review window: one change, shown before it is approved.
//!
//! The window is labelled `review` and has its own capability, so it can call `review_request`
//! and nothing else. It loads the same bundle with `?surface=review&proposalId=…`. It is created
//! here, never by the webview. It cannot approve: it asks for a native dialog, see `confirm`.

use mirno_contracts::{ProposalId, ServiceError};
use tauri::{AppHandle, Manager, Runtime};

use crate::REVIEW_WINDOW;
use crate::setup::disabled;
use crate::windows::{bring_forward, open_child, page_query};

pub(crate) const NOT_OPENED: &str = "The review window could not be opened.";

fn review_query(proposal: &ProposalId) -> String {
    page_query("review", &[("proposalId", proposal.as_str())])
}

/// Nothing is typed in the window, so one that is open is pointed at the proposal. Has to run on
/// the main thread.
pub(crate) fn open_or_point<R: Runtime>(
    app: &AppHandle<R>,
    proposal: &ProposalId,
) -> Result<(), ServiceError> {
    let failed = |error: tauri::Error| {
        tracing::error!(%error, "the review window could not be opened");
        disabled(NOT_OPENED)
    };
    let query = review_query(proposal);
    let Some(window) = app.get_webview_window(REVIEW_WINDOW) else {
        let size = mirno_contracts::defaults().changes.window;
        return open_child(app, REVIEW_WINDOW, "Review change", size, &query).map_err(failed);
    };
    let mut url = window.url().map_err(failed)?;
    if url.query() != Some(query.as_str()) {
        url.set_query(Some(&query));
        window.navigate(url).map_err(failed)?;
    }
    bring_forward(&window);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_names_one_proposal_and_cannot_be_extended_by_its_id() {
        assert_eq!(
            review_query(&ProposalId::from("pro_1&surface=main")),
            "surface=review&proposalId=pro_1%26surface%3Dmain"
        );
    }
}
