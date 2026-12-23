#[cfg(unix)]
mod unix;

use crate::ToolHost;
use mirno_contracts::Defaults;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::watch;

type Digested = [u8; 32];

/// What a key opens.
struct Admission {
    host: Arc<dyn ToolHost>,
    /// The process group the key is for. Empty until that program has been started.
    group: watch::Receiver<Option<u32>>,
    /// Turns true when the key is taken back. The connection made with it holds this receiver until
    /// its last call has ended.
    ended: watch::Receiver<bool>,
}

/// Only digests are kept, so nothing Mirno holds in memory or logs can be used as a key.
type Keys = Arc<Mutex<HashMap<Digested, Admission>>>;

fn digest(key: &str) -> Digested {
    Sha256::digest(key.as_bytes()).into()
}

/// Two random UUIDs: 244 random bits from the operating system.
fn new_key() -> String {
    format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}

/// Listens until it is dropped.
pub struct LinkServer {
    keys: Keys,
    socket: PathBuf,
    #[cfg(unix)]
    listening: tokio::task::JoinHandle<()>,
}

impl LinkServer {
    /// Starts to listen in a folder of `data_dir` that only this user can open.
    ///
    /// # Errors
    /// Returns an error when the folder or the socket cannot be made private, when another Mirno
    /// already listens there, and on systems where a private socket is not supported yet.
    pub async fn start(data_dir: &Path, defaults: &Defaults) -> io::Result<Self> {
        #[cfg(unix)]
        {
            unix::start(data_dir, defaults.link.clone()).await
        }
        #[cfg(not(unix))]
        {
            let _ = (data_dir, defaults);
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "a private link is not available on this system yet",
            ))
        }
    }

    /// Makes a key for `host`. It opens one connection, for the program named with
    /// [`Pass::hand_to`], which lasts until the pass is ended or dropped.
    #[must_use]
    pub fn admit(&self, host: Arc<dyn ToolHost>) -> Pass {
        let key = new_key();
        let id = digest(&key);
        let (end, ended) = watch::channel(false);
        let (owner, group) = watch::channel(None);
        self.keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, Admission { host, group, ended });
        Pass {
            key,
            id,
            owner,
            end,
            keys: Arc::clone(&self.keys),
            socket: self.socket.clone(),
        }
    }
}

impl Drop for LinkServer {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            self.listening.abort();
            let _ = std::fs::remove_file(&self.socket);
        }
    }
}

/// One key that is in force.
pub struct Pass {
    key: String,
    id: Digested,
    owner: watch::Sender<Option<u32>>,
    end: watch::Sender<bool>,
    keys: Keys,
    socket: PathBuf,
}

impl Pass {
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }

    #[must_use]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// Names the process group that may use the key: the program it was made for and what that
    /// starts. A connection that comes earlier waits for this.
    pub fn hand_to(&self, group: u32) {
        self.owner.send_replace(Some(group));
    }

    /// Takes the key back and waits until no call made with it is running.
    pub async fn end(self) {
        self.revoke();
        self.end.closed().await;
    }

    fn revoke(&self) {
        self.keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
        let _ = self.end.send(true);
    }
}

impl Drop for Pass {
    fn drop(&mut self) {
        self.revoke();
    }
}

impl std::fmt::Debug for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pass").finish_non_exhaustive()
    }
}
