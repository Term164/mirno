//! The form in which changes, receipts and ways back are kept.
//!
//! They are JSON of the types the rest of the app uses, so an edit of such a type is an edit of
//! the file. `tests/format.rs` pins the form and fails then. A form that older files do not have
//! gets the next number here, and [`read`] learns to turn the one before it into the new one.

use super::unjson;
use crate::StoreError;
use rusqlite::Row;
use serde::de::DeserializeOwned;

/// The form this build writes.
pub const CHANGE_FORMAT: u32 = 1;

/// Reads the columns `format` and `json` of a row.
pub(super) fn read<T: DeserializeOwned>(row: &Row<'_>) -> Result<T, StoreError> {
    match row.get::<_, u32>("format")? {
        CHANGE_FORMAT => unjson(&row.get::<_, String>("json")?),
        _ => Err(StoreError::Unreadable),
    }
}

/// For a record that is only brought up to date along with another one. That it cannot be read
/// must not keep the other one from being written.
pub(super) fn if_readable<T>(
    found: Result<Option<T>, StoreError>,
) -> Result<Option<T>, StoreError> {
    match found {
        Err(StoreError::Unreadable) => Ok(None),
        found => found,
    }
}
