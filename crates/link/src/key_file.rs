//! The file a paired program shows itself with.

use crate::Key;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Where Mirno listens and the key to get in. Has no `Serialize` or `Debug` of its own, so the key
/// is written in one place only.
pub struct KeyFile {
    pub socket: PathBuf,
    pub key: Key,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    socket: PathBuf,
    key: String,
}

/// Far more than a path and a key take.
const FILE_BYTES_MAX: u64 = 16 * 1024;

impl KeyFile {
    /// # Errors
    /// Returns an error when there is no such file or it is not a key file of Mirno.
    pub fn read(path: &Path) -> io::Result<Self> {
        let not_one = || io::Error::new(io::ErrorKind::InvalidData, "not a key file");
        // A pipe would keep the caller waiting for ever.
        let about = fs::metadata(path)?;
        if !about.is_file() || about.len() > FILE_BYTES_MAX {
            return Err(not_one());
        }
        // The cause can quote the file, so it is left out.
        let Written { socket, key } =
            serde_json::from_slice(&fs::read(path)?).map_err(|_| not_one())?;
        Ok(Self {
            socket,
            key: key.into(),
        })
    }

    /// Writes a new file that only this user can read. One that is there already is not touched.
    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        use std::io::Write;
        let written = Written {
            socket: self.socket.clone(),
            key: self.key.expose().to_owned(),
        };
        let mut file = new_private_file(path)?;
        let stored = serde_json::to_vec(&written)
            .map_err(io::Error::other)
            .and_then(|text| file.write_all(&text))
            .and_then(|()| file.sync_all());
        if stored.is_err() {
            let _ = fs::remove_file(path);
        }
        stored
    }
}

/// A new file that only this user can read.
#[cfg(unix)]
fn new_private_file(path: &Path) -> io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// A new file in a folder that was made private. On Windows a file gets the permissions of its
/// folder.
#[cfg(windows)]
fn new_private_file(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}
