mod key_files;
/// How a system lets programs of this user connect, and nobody else.
#[cfg_attr(unix, path = "server/unix.rs")]
#[cfg_attr(windows, path = "server/windows.rs")]
mod platform;
mod session;

use crate::{Guest, Key, KeyDigest, ToolHost};
use mirno_contracts::{Defaults, defaults::Link};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Semaphore, watch},
    task::JoinSet,
};

/// Says whether a program, as [`who_is`] knows it, is one that Mirno started or was started by it.
type Family = Arc<dyn Fn(u32) -> bool + Send + Sync>;

/// Whom a key lets in.
#[derive(Clone)]
enum Holder {
    /// A program Mirno started, once.
    Started {
        host: Arc<dyn ToolHost>,
        /// Who may use the key. Empty until that program has been started.
        owner: watch::Receiver<Option<Family>>,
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
    key_files: PathBuf,
    sessions_per_client: usize,
    sessions: Arc<Semaphore>,
    listening: tokio::task::JoinHandle<()>,
}

impl LinkServer {
    /// Starts to listen in a folder of `data_dir` that only this user can open.
    ///
    /// # Errors
    /// Returns an error when the folder or the socket cannot be made private, and when another
    /// Mirno already listens there.
    pub async fn start(data_dir: &Path, defaults: &Defaults) -> io::Result<Self> {
        let limits = defaults.link.clone();
        let folder = data_dir.join(&limits.folder);
        platform::private_folder(&folder).await?;
        let key_files = folder.join(&defaults.pairing.folder);
        platform::private_folder(&key_files).await?;
        let socket = folder.join(&limits.socket);
        let listener = platform::Listener::bind(&socket).await?;
        let keys = Keys::default();
        let listening = tokio::spawn(listen(listener, keys.clone(), limits));
        Ok(Self {
            keys,
            socket,
            key_files,
            sessions_per_client: defaults.pairing.sessions_per_client_max,
            sessions: Arc::new(Semaphore::new(defaults.pairing.sessions_max)),
            listening,
        })
    }

    /// Makes a key for `host`. It opens one connection, for the program named with
    /// [`Pass::hand_to`], which lasts until the pass is ended or dropped.
    #[must_use]
    pub fn admit(&self, host: Arc<dyn ToolHost>) -> Pass {
        let key = Key::generate();
        let (family, owner) = watch::channel(None);
        let holder = Holder::Started { host, owner };
        Pass {
            hold: Hold::new(&self.keys, key.digest(), holder),
            key,
            family,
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

/// How the link knows the program with this number: by its process group, or by the number itself
/// on Windows, which has no groups. `None` when it is gone.
#[must_use]
pub fn who_is(pid: u32) -> Option<u32> {
    platform::who_is(pid)
}

async fn listen(mut listener: platform::Listener, keys: Keys, limits: Link) {
    let places = Arc::new(Semaphore::new(limits.connections_max));
    let mut open = JoinSet::new();
    loop {
        while open.try_join_next().is_some() {}
        let Ok(place) = Arc::clone(&places).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok(caller) => {
                let (keys, limits) = (keys.clone(), limits.clone());
                open.spawn(async move {
                    let _place = place;
                    if let Err(error) = session::serve(caller, &keys, &limits).await {
                        tracing::debug!(%error, "a link ended with an error");
                    }
                });
            }
            Err(error) => {
                tracing::warn!(%error, "a link could not be accepted");
                // For example no free file handles. Trying again at once would spin.
                tokio::time::sleep(Duration::from_millis(limits.hello_timeout_ms)).await;
            }
        }
    }
}

fn not_a_folder() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "something else is in the place of the link folder",
    )
}

fn not_a_socket() -> io::Error {
    io::Error::new(
        io::ErrorKind::AlreadyExists,
        "something else is in the place of the socket",
    )
}

fn in_use() -> io::Error {
    io::Error::new(
        io::ErrorKind::AddrInUse,
        "another Mirno already listens here",
    )
}

impl Drop for LinkServer {
    fn drop(&mut self) {
        self.listening.abort();
        let _ = std::fs::remove_file(&self.socket);
    }
}

/// One key that is in force, for a program Mirno starts.
pub struct Pass {
    hold: Hold,
    key: Key,
    family: watch::Sender<Option<Family>>,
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

    /// Says which programs may use the key: the one it was made for and what that starts. Each is
    /// asked about as [`who_is`] knows it. A connection that comes earlier waits for this.
    pub fn hand_to(&self, includes: impl Fn(u32) -> bool + Send + Sync + 'static) {
        self.family.send_replace(Some(Arc::new(includes)));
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
