//! Which file are we actually talking to?
//!
//! Identity is the canonical path, the file's device and inode (Windows: volume serial number and
//! file index, from the `file-id` crate), the file's birth time where the platform reports one, and
//! the SQLite `application_id` from the header. A file that is moved, deleted or replaced under an
//! open handle changes at least one of these. Copying a file over the old one in place keeps the
//! inode; that case is covered by the header check only and is documented as a limit.

use crate::DriverError;
use file_id::{FileId, get_file_id};
use mirno_contracts::ErrorCode;
use std::{
    fs,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const MAGIC: &[u8; 16] = b"SQLite format 3\0";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    pub canonical: PathBuf,
    file_id: FileId,
    application_id: u32,
    birth_nanos: Option<u128>,
}

impl Fingerprint {
    /// Stable text form. It names the file, so it is kept out of messages shown to people.
    pub fn render(&self) -> String {
        let id = match self.file_id {
            FileId::Inode {
                device_id,
                inode_number,
            } => format!("inode:{device_id:x}:{inode_number:x}"),
            FileId::LowRes {
                volume_serial_number,
                file_index,
            } => format!("index:{volume_serial_number:x}:{file_index:x}"),
            FileId::HighRes {
                volume_serial_number,
                file_id,
            } => format!("fileid:{volume_serial_number:x}:{file_id:x}"),
        };
        let birth = self
            .birth_nanos
            .map_or_else(|| "none".to_owned(), |nanos| format!("{nanos:x}"));
        format!(
            "sqlite:{}:{id}:birth={birth}:app={:x}",
            self.canonical.display(),
            self.application_id
        )
    }

    /// The file name without its extension.
    pub fn database_name(&self) -> String {
        self.canonical
            .file_stem()
            .map_or_else(|| "main".to_owned(), |s| s.to_string_lossy().into_owned())
    }
}

fn failed(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

/// Inspects the file at `path` and returns what identifies it.
///
/// Fails when the file is missing, is not a regular file, or does not start with the SQLite header.
/// The message never contains the path.
pub(crate) fn probe(path: &Path) -> Result<Fingerprint, DriverError> {
    let canonical = fs::canonicalize(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => failed("The database file was not found."),
        ErrorKind::PermissionDenied => {
            failed("The database file cannot be read with the current permissions.")
        }
        _ => failed("The database file could not be opened."),
    })?;
    let before =
        get_file_id(&canonical).map_err(|_| failed("The database file could not be inspected."))?;
    let mut file = fs::File::open(&canonical).map_err(|error| match error.kind() {
        ErrorKind::PermissionDenied => {
            failed("The database file cannot be read with the current permissions.")
        }
        _ => failed("The database file could not be opened."),
    })?;
    let metadata = file
        .metadata()
        .map_err(|_| failed("The database file could not be inspected."))?;
    if !metadata.is_file() {
        return Err(failed("The path is not a database file."));
    }
    let mut header = [0_u8; 100];
    if file.read_exact(&mut header).is_err() || &header[..16] != MAGIC {
        return Err(failed("The file is not a SQLite database."));
    }
    let after =
        get_file_id(&canonical).map_err(|_| failed("The database file could not be inspected."))?;
    if before != after {
        return Err(failed(
            "The database file changed while it was being opened.",
        ));
    }
    let birth_nanos = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos());
    Ok(Fingerprint {
        canonical,
        file_id: after,
        application_id: u32::from_be_bytes([header[68], header[69], header[70], header[71]]),
        birth_nanos,
    })
}

/// Compares the file now at `configured` with what was recorded at connect time.
pub(crate) fn verify(configured: &Path, recorded: &Fingerprint) -> Result<(), DriverError> {
    let mismatch =
        |message: &str| DriverError::new(ErrorCode::IdentityMismatch, message).session_lost();
    match probe(configured) {
        Ok(current) if &current == recorded => Ok(()),
        Ok(_) => Err(mismatch(
            "The database file was replaced since this connection was opened.",
        )),
        Err(_) => Err(mismatch(
            "The database file was moved, deleted or is no longer a database.",
        )),
    }
}
