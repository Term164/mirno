//! What stands in the place of the socket on Windows.
//!
//! A pipe has no folder that could protect it: every user can see the names of all pipes, and make
//! one with a name that is free. So Mirno makes a new name each time it starts and writes it into
//! a file that only this user can read, together with a proof. The app shows the proof first, and
//! only then does a program show its key. Someone else who takes the name after Mirno has ended
//! does not know the proof, and gets no key.

use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeClient};

/// A name with a computer in it would send this user's sign-in there.
const PREFIX: &str = r"\\.\pipe\mirno-";
/// Far more than a name and a proof take.
const FILE_BYTES_MAX: u64 = 4 * 1024;
/// The system says this while Mirno makes room for the next caller.
const PIPE_BUSY: i32 = 231;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Door {
    pub pipe: String,
    pub proof: String,
}

/// The first line on a pipe, from the app.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Shown {
    pub proof: String,
}

impl Door {
    pub(crate) fn new() -> Self {
        Self {
            pipe: format!("{PREFIX}{}", uuid::Uuid::new_v4().simple()),
            proof: crate::Key::generate().expose().to_owned(),
        }
    }

    pub(crate) fn read(path: &Path) -> io::Result<Self> {
        let not_one = || io::Error::new(io::ErrorKind::InvalidData, "not a file of the link");
        let about = fs::metadata(path)?;
        if !about.is_file() || about.len() > FILE_BYTES_MAX {
            return Err(not_one());
        }
        // The cause can quote the file, so it is left out.
        let door: Self = serde_json::from_slice(&fs::read(path)?).map_err(|_| not_one())?;
        let name = door.pipe.strip_prefix(PREFIX).ok_or_else(not_one)?;
        if !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(not_one());
        }
        Ok(door)
    }

    /// Puts it in the place of one that is there. The folder is private already.
    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        fs::write(path, serde_json::to_vec(self).map_err(io::Error::other)?)
    }

    /// `None` while all places at the door are taken for a moment. Whoever listens cannot act as
    /// this user, which is what the options of Tokio say unless they are changed.
    pub(crate) fn knock(&self) -> io::Result<Option<NamedPipeClient>> {
        match ClientOptions::new().open(&self.pipe) {
            Ok(pipe) => Ok(Some(pipe)),
            Err(error) if error.raw_os_error() == Some(PIPE_BUSY) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
