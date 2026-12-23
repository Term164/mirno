#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("The metadata file could not be read or written: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("The metadata file could not be opened: {0}")]
    Io(#[from] std::io::Error),
    #[error("A stored record could not be decoded: {0}")]
    Json(#[from] serde_json::Error),
    #[error(
        "The metadata file was written by a newer Mirno (schema {found}, this build understands {supported}). Update Mirno or choose another data folder."
    )]
    NewerSchema { found: u32, supported: u32 },
    #[error("The record does not exist.")]
    NotFound,
    #[error("The metadata store stopped unexpectedly.")]
    Poisoned,
}

impl StoreError {
    /// The engine had no memory left. The same write can succeed a moment later.
    pub fn is_out_of_memory(&self) -> bool {
        matches!(
            self,
            Self::Sqlite(error)
                if error.sqlite_error_code() == Some(rusqlite::ErrorCode::OutOfMemory)
        )
    }
}
