//! What every engine checks before it binds values, and the sentences it says when a check fails.
//! Each engine keeps only how it turns one cell into its own kind of value.

use crate::DriverError;
use mirno_contracts::{ErrorCode, QueryParam};

/// Every placeholder needs exactly one value.
pub(crate) fn check_arity(wanted: usize, given: &[QueryParam]) -> Result<(), DriverError> {
    if given.len() < wanted || given.iter().take(wanted).any(|p| p.value.is_none()) {
        return Err(DriverError::new(
            ErrorCode::MissingBinding,
            "Every placeholder needs a value before the query can run.",
        ));
    }
    if given.len() > wanted {
        return Err(DriverError::new(
            ErrorCode::InvalidRequest,
            "More values were given than the statement has placeholders.",
        ));
    }
    Ok(())
}

/// Binary and unsupported values carry no bytes in the contract.
pub(crate) fn unbindable() -> DriverError {
    DriverError::new(
        ErrorCode::InvalidRequest,
        "That kind of value cannot be bound to a placeholder.",
    )
}
