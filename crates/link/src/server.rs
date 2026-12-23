mod tickets;
#[cfg(unix)]
mod unix;

use crate::{Guest, Key, KeyDigest, ToolHost};
use mirno_contracts::Defaults;
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{Semaphore, watch};

/// Whom a key lets in.
#[derive(Clone)]
enum Holder {
    /// A program Mirno started, once.
    Started {
        host: Arc<dyn ToolHost>,
        /// The process group the key is for. Empty until that program has been started.
        group: watch::Receiver<Option<u32>>,
    },
    /// A program a person paired, as often as there are places.
    Paired {
        guest: Arc<dyn Guest>,
        /// Its own places, and those of all paired programs together.
        places: [Arc<Semaphore>; 2],
    },
}

/// What a key opens.
#[derive(Clone)]
struct Admission {
    holder: Holder,
    /// Turns true when the key is taken back. A connection made with it holds this receiver until
    /// its last call has ended.
    ended: watch::Receiver<bool>,
}

/// Only digests are kept, so nothing Mirno holds in memory or logs can be used as a key.
#[derive(Clone, Default)]
struct Keys {
    map: Arc<Mutex<HashMap<KeyDigest, Admission>>>,
    /// Whether the keys of all paired programs are here. Before that, one that is missing says
    /// nothing about the program that shows it.
    complete: Arc<AtomicBool>,
}

impl Keys {
    fn get(&self, id: &KeyDigest) -> Option<Admission> {
        self.map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    fn put(&self, id: KeyDigest, admission: Admission) {
        self.map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, admission);
    }

    fn take(&self, id: &KeyDigest) -> Option<Admission> {
        self.map
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id)
    }
}

/// A key that is in force. It ends when this is dropped.
struct Hold {
    id: KeyDigest,
    end: watch::Sender<bool>,
    keys: Keys,
}

impl Hold {
    fn new(keys: &Keys, id: KeyDigest, holder: Holder) -> Self {
        let (end, ended) = watch::channel(false);
        keys.put(id.clone(), Admission { holder, ended });
        Self {
            id,
            end,
            keys: keys.clone(),
        }
    }

    fn revoke(&self) {
        self.keys.take(&self.id);
        let _ = self.end.send(true);
    }

    async fn end(self) {
        self.revoke();
        self.end.closed().await;
    }
}

impl Drop for Hold {
    fn drop(&mut self) {
        self.revoke();
    }
}

/// Listens until it is dropped.
pub struct LinkServer {
    keys: Keys,
    socket: PathBuf,
    /// The key files of paired programs.
    tickets: PathBuf,
    sessions_per_client: usize,
    sessions: Arc<Semaphore>,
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
            unix::start(data_dir, defaults).await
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
        let key = Key::generate();
        let (owner, group) = watch::channel(None);
        let holder = Holder::Started { host, group };
        Pass {
            hold: Hold::new(&self.keys, key.digest(), holder),
            key,
            owner,
            socket: self.socket.clone(),
        }
    }

    /// Lets in whoever shows the key with this digest, until the answer is ended or dropped.
    #[must_use]
    pub fn admit_paired(&self, key: KeyDigest, guest: Arc<dyn Guest>) -> Standing {
        let own = Arc::new(Semaphore::new(self.sessions_per_client));
        let places = [own, Arc::clone(&self.sessions)];
        Standing(Hold::new(&self.keys, key, Holder::Paired { guest, places }))
    }

    /// Says whether every paired program has been let in. Until then, and once Mirno closes, an
    /// unknown key is told to try again and not that it is not paired.
    pub fn set_complete(&self, complete: bool) {
        self.keys.complete.store(complete, Ordering::SeqCst);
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

/// One key that is in force, for a program Mirno starts.
pub struct Pass {
    hold: Hold,
    key: Key,
    owner: watch::Sender<Option<u32>>,
    socket: PathBuf,
}

impl Pass {
    #[must_use]
    pub fn key(&self) -> &str {
        self.key.expose()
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
        self.hold.end().await;
    }
}

impl std::fmt::Debug for Pass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pass").finish_non_exhaustive()
    }
}

/// One key that is in force, for a program a person paired.
pub struct Standing(Hold);

impl Standing {
    /// Takes the key back and waits until each connection made with it has ended.
    pub async fn end(self) {
        self.0.end().await;
    }
}
