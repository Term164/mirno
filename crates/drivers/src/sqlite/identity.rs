//! Which file are we actually talking to?
//!
//! Identity is the canonical path, the file's device and inode (Windows: volume serial number and
//! file index, from the `file-id` crate), the file's birth time where the platform reports one, and
//! the SQLite `application_id`. A file that is moved, deleted or replaced under an open handle
//! changes at least one of these. Copying a file over the old one in place keeps the inode; that
//! case is covered by the `application_id` only and is documented as a limit.
//!
//! The number of the device holds only until the computer restarts: macOS and Linux hand it out
//! anew. So it is compared while a connection is open, and what is kept leaves it out.
//!
//! Nothing here opens the file. On Unix, closing any handle to a file drops every lock the process
//! holds on it, those of SQLite in the middle of a write included. So the file is only looked at
//! from outside, and what is inside it is read through SQLite's own connection.

use crate::DriverError;
use file_id::{FileId, get_file_id};
use mirno_contracts::ErrorCode;
use rusqlite::Connection;
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// A SQLite database starts with a header of this size. Anything shorter is not one, and SQLite
/// would take an empty file for an empty database.
const HEADER_BYTES: u64 = 100;

/// Stands for the number of the device where that number is left out.
const ANY_DEVICE: u64 = 0;

/// Where the file is and which one it is, seen from outside.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Place {
    pub canonical: PathBuf,
    file_id: FileId,
    birth_nanos: Option<u128>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Fingerprint {
    pub place: Place,
    application_id: u32,
}

impl Place {
    /// Only a hint: the folder has to be writable too, which the writer finds out.
    pub fn writable(&self) -> bool {
        fs::metadata(&self.canonical).is_ok_and(|found| !found.permissions().readonly())
    }
}

impl Fingerprint {
    /// Text form that is kept, so it has to be the same after a restart. It names the file, so it is kept out of messages shown to people.
    pub fn render(&self) -> String {
        let id = match self.place.file_id {
            FileId::Inode {
                device_id,
                inode_number,
            } => {
                // The time a file was made tells it from a later one with the same number. Without
                // that only the device is left, and asking again after a restart is the safe side.
                let device = if self.place.birth_nanos.is_some() {
                    ANY_DEVICE
                } else {
                    device_id
                };
                format!("inode:{device:x}:{inode_number:x}")
            }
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
            .place
            .birth_nanos
            .map_or_else(|| "none".to_owned(), |nanos| format!("{nanos:x}"));
        crate::fingerprint::sqlite(&self.place.canonical, &id, &birth, self.application_id)
    }

    /// The file name without its extension.
    pub fn database_name(&self) -> String {
        self.place
            .canonical
            .file_stem()
            .map_or_else(|| "main".to_owned(), |s| s.to_string_lossy().into_owned())
    }
}

fn failed(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

/// Looks at the file at `path` without opening it.
///
/// Fails when the file is missing, is not a regular file, or is too short to be a database. The
/// message never contains the path.
pub(crate) fn locate(path: &Path) -> Result<Place, DriverError> {
    let canonical = fs::canonicalize(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => failed("The database file was not found."),
        ErrorKind::PermissionDenied => {
            failed("The database file cannot be read with the current permissions.")
        }
        _ => failed("The database file could not be opened."),
    })?;
    let uninspectable = || failed("The database file could not be inspected.");
    let before = get_file_id(&canonical).map_err(|_| uninspectable())?;
    let metadata = fs::metadata(&canonical).map_err(|_| uninspectable())?;
    if !metadata.is_file() {
        return Err(failed("The path is not a database file."));
    }
    if metadata.len() < HEADER_BYTES {
        return Err(not_a_database());
    }
    if get_file_id(&canonical).map_err(|_| uninspectable())? != before {
        return Err(changed_while_opening());
    }
    let birth_nanos = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_nanos());
    Ok(Place {
        canonical,
        file_id: before,
        birth_nanos,
    })
}

fn not_a_database() -> DriverError {
    failed("The file is not a SQLite database.")
}

fn changed_while_opening() -> DriverError {
    failed("The database file changed while it was being opened.")
}

/// Completes the identity of a file that was just opened from `place`. The file must still be the
/// one that was looked at before.
pub(crate) fn of_opened(
    configured: &Path,
    place: Place,
    db: &Connection,
) -> Result<Fingerprint, DriverError> {
    let application_id = application_id(db).map_err(|error| match error {
        rusqlite::Error::SqliteFailure(failure, _) => match failure.code {
            rusqlite::ErrorCode::NotADatabase | rusqlite::ErrorCode::DatabaseCorrupt => {
                not_a_database()
            }
            rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                failed(super::errors::LOCKED)
            }
            rusqlite::ErrorCode::CannotOpen | rusqlite::ErrorCode::PermissionDenied => {
                failed("The database file cannot be read with the current permissions.")
            }
            // A program stopped in the middle of a write. Finishing that takes a write.
            rusqlite::ErrorCode::ReadOnly => failed(
                "Another program stopped in the middle of a write to this file. Open the file with that program once, then try again.",
            ),
            _ => failed("The file is not a readable SQLite database."),
        },
        _ => failed("The file is not a readable SQLite database."),
    })?;
    if locate(configured)? != place {
        return Err(changed_while_opening());
    }
    Ok(Fingerprint {
        place,
        application_id,
    })
}

fn application_id(db: &Connection) -> rusqlite::Result<u32> {
    db.query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))?;
    let signed: i32 = db.query_row("PRAGMA application_id", [], |row| row.get(0))?;
    Ok(signed.cast_unsigned())
}

/// Compares the file now at `configured` with what was recorded at connect time. `db` is the
/// connection that was opened then.
pub(crate) fn verify(
    configured: &Path,
    recorded: &Fingerprint,
    db: &Connection,
) -> Result<(), DriverError> {
    let mismatch =
        |message: &str| DriverError::new(ErrorCode::IdentityMismatch, message).session_lost();
    let replaced = || mismatch("The database file was replaced since this connection was opened.");
    let gone = || mismatch("The database file was moved, deleted or is no longer a database.");
    if locate(configured).map_err(|_| gone())? != recorded.place {
        return Err(replaced());
    }
    match application_id(db) {
        Ok(found) if found == recorded.application_id => Ok(()),
        Ok(_) => Err(replaced()),
        Err(rusqlite::Error::SqliteFailure(failure, _))
            if matches!(
                failure.code,
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked
            ) =>
        {
            Err(DriverError::new(
                ErrorCode::DatabaseError,
                super::errors::LOCKED,
            ))
        }
        Err(_) => Err(gone()),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use crate::fingerprint::have_same_data;

    #[test]
    fn a_second_name_of_a_file_is_the_same_file_and_a_copy_is_not() {
        let dir = tempfile::tempdir().expect("a folder");
        let place = |name: &str| dir.path().join(name);
        Connection::open(place("first"))
            .and_then(|db| db.execute_batch("CREATE TABLE t (a)"))
            .expect("a database");
        fs::hard_link(place("first"), place("second")).expect("a second name");
        fs::copy(place("first"), place("copy")).expect("a copy");
        let [first, second, copy] = ["first", "second", "copy"].map(|name| {
            let place = locate(&place(name)).expect("a file");
            let application_id = 0;
            Fingerprint {
                place,
                application_id,
            }
            .render()
        });
        assert_ne!(first, second);
        assert!(have_same_data(&first, &second));
        assert!(!have_same_data(&first, &copy));
    }

    fn rendered(device_id: u64, inode_number: u64, birth_nanos: Option<u128>) -> String {
        Fingerprint {
            place: Place {
                canonical: PathBuf::from("/data/a.db"),
                file_id: FileId::Inode {
                    device_id,
                    inode_number,
                },
                birth_nanos,
            },
            application_id: 0,
        }
        .render()
    }

    #[test]
    fn a_restart_that_renumbers_the_disks_does_not_make_another_database() {
        let before = rendered(0x100_0012, 0x2a, Some(0x5f));
        let after = rendered(0x100_000f, 0x2a, Some(0x5f));
        assert_eq!(before, after);
        assert!(have_same_data(&before, &after));
        assert_ne!(before, rendered(0x100_0012, 0x2b, Some(0x5f)));
        assert_ne!(before, rendered(0x100_0012, 0x2a, Some(0x60)));
    }

    /// The number of a file is used again after it is deleted, so it is not enough alone.
    #[test]
    fn without_a_birth_time_the_disk_counts() {
        assert_ne!(rendered(1, 0x2a, None), rendered(2, 0x2a, None));
    }

    /// Closing a handle would drop the locks of a write that is going on in this process.
    #[test]
    fn nothing_here_opens_the_file() {
        let source = include_str!("identity.rs");
        let code = source
            .split("#[cfg(test)]")
            .next()
            .expect("the code before the tests");
        for opener in ["File::open", "OpenOptions", "fs::read"] {
            assert!(!code.contains(opener), "{opener}");
        }
    }
}
