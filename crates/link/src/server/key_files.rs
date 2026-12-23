//! The key files of paired programs, one for each, in a folder only this user can open.

use super::LinkServer;
use crate::Key;
use std::{fs, io, path::PathBuf};

const ENDING: &str = "json";

impl LinkServer {
    /// Where the key file of a paired program is. `id` is made by Mirno and holds no separators.
    #[must_use]
    pub fn key_file_path(&self, id: &str) -> PathBuf {
        self.key_files.join(format!("{id}.{ENDING}"))
    }

    /// Writes the key file of a paired program.
    ///
    /// # Errors
    /// Returns an error when the file is there already or cannot be written.
    pub fn write_key_file(&self, id: &str, key: &Key) -> io::Result<()> {
        crate::KeyFile {
            socket: self.socket.clone(),
            key: key.clone(),
        }
        .write(&self.key_file_path(id))
    }

    /// Deletes every key file but those of `paired`. One can be left when Mirno was ended while it
    /// paired a program.
    pub fn sweep_key_files(&self, paired: &[&str]) {
        let keep: Vec<PathBuf> = paired.iter().map(|id| self.key_file_path(id)).collect();
        let Ok(files) = fs::read_dir(&self.key_files) else {
            return;
        };
        for file in files.flatten().map(|file| file.path()) {
            if !keep.contains(&file)
                && let Err(error) = fs::remove_file(&file)
            {
                tracing::warn!(%error, "an old key file could not be deleted");
            }
        }
    }

    /// Deletes the key file of a program that is not paired any more.
    ///
    /// # Errors
    /// Returns an error when the file is there and cannot be deleted.
    pub fn remove_key_file(&self, id: &str) -> io::Result<()> {
        match fs::remove_file(self.key_file_path(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}
