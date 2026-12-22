//! What Mirno says wherever a change to data would start. There is no writer yet, and every place
//! that has to say so asks here.

use mirno_contracts::{Capability, ErrorCode, ServiceError};

/// Shown to an agent after its draft was saved.
pub(crate) const DRAFT_ONLY: &str = "Nothing was changed, and this build cannot change data. A person can review the draft in Mirno.";

pub(crate) fn capability() -> Capability {
    Capability::disabled("This build cannot change data.")
}

pub(crate) fn review_refused() -> ServiceError {
    ServiceError::new(
        ErrorCode::CapabilityDisabled,
        "Reviewing and applying changes is not available in this version. Mirno cannot change data yet, so the draft stays as it is.",
    )
}
