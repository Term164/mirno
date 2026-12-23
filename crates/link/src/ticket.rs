//! The file a paired program shows itself with.

use crate::Key;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

/// Where Mirno listens and the key to get in. Has no `Serialize` or `Debug` of its own, so the key
/// is written in one place only.
pub struct Ticket {
    pub socket: PathBuf,
    pub key: Key,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    socket: PathBuf,
    key: String,
}

impl Ticket {
    /// # Errors
    /// Returns an error when there is no such file or it is not a key file of Mirno.
    pub fn read(path: &Path) -> io::Result<Self> {
        let Written { socket, key } = serde_json::from_slice(&fs::read(path)?)
            // The cause can quote the file, so it is left out.
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "not a key file"))?;
        Ok(Self {
            socket,
            key: key.into(),
        })
    }

    /// Writes a new file that only this user can read. One that is there already is not touched.
    #[cfg(unix)]
    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        use std::{io::Write, os::unix::fs::OpenOptionsExt};
        let written = Written {
            socket: self.socket.clone(),
            key: self.key.expose().to_owned(),
        };
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)?;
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
