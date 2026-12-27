//! What stands in the place of the socket on Windows.
//!
//! A pipe has no folder that could protect it: every user can see the names of all pipes, and make
//! one with a name that is free. So Mirno makes a new name each time it starts and writes it into
//! a file that only this user can read, together with a proof. The app shows the proof first, and
//! only then does a program show its key. Someone else who takes the name after Mirno has ended
//! does not know the proof, and gets no key.

use crate::wire::read;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::Duration,
};
use tokio::{
    io::{BufReader, ReadHalf, WriteHalf},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
};

/// A name with a computer in it would send this user's sign-in there.
const PREFIX: &str = r"\\.\pipe\mirno-";
/// Far more than a name and a proof take.
const FILE_BYTES_MAX: u64 = 4 * 1024;
/// The system says this while Mirno makes room for the next caller.
const PIPE_BUSY: i32 = 231;
/// How often to look whether there is room for one more.
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Both directions of a pipe whose other end has shown the proof.
pub(crate) type Opened = (
    BufReader<ReadHalf<NamedPipeClient>>,
    WriteHalf<NamedPipeClient>,
);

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

    /// Writes a new file, which gets the permissions of its private folder.
    pub(crate) fn write(&self, path: &Path) -> io::Result<()> {
        let text = serde_json::to_vec(self).map_err(io::Error::other)?;
        fs::File::create_new(path)?.write_all(&text)
    }

    /// Goes through once whoever listens has shown the proof. Waits while Mirno is busy, for as
    /// long as the caller has patience. Nothing is sent to one that does not know the proof.
    pub(crate) async fn open(&self, most: usize) -> io::Result<Opened> {
        let pipe = loop {
            if let Some(pipe) = self.knock()? {
                break pipe;
            }
            tokio::time::sleep(LOOK_AGAIN).await;
        };
        let (reader, writer) = tokio::io::split(pipe);
        let mut reader = BufReader::new(reader);
        let shown = read::<Shown>(&mut reader, most).await?;
        if shown.is_none_or(|shown| shown.proof != self.proof) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok((reader, writer))
    }

    /// `None` while all places at the door are taken for a moment. Whoever listens cannot act as
    /// this user, which is what the options of Tokio say unless they are changed.
    fn knock(&self) -> io::Result<Option<NamedPipeClient>> {
        match ClientOptions::new().open(&self.pipe) {
            Ok(pipe) => Ok(Some(pipe)),
            Err(error) if error.raw_os_error() == Some(PIPE_BUSY) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
