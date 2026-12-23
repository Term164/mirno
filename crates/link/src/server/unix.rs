use super::{Admission, Holder, Keys, LinkServer};
use crate::{
    KeyDigest, Limited, Place, ToolHost,
    wire::{FromClient, FromServer, LINK_VERSION, read, write},
};
use mirno_contracts::{Defaults, ErrorCode, ServiceError, ToolCall, ViewRequest, defaults::Link};
use rustix::process::{Pid, getpgid};
use std::{
    collections::HashMap,
    fs::{DirBuilder, Permissions, set_permissions, symlink_metadata},
    io,
    os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt},
    path::Path,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::{
    io::BufReader,
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{Mutex, OwnedSemaphorePermit, Semaphore, oneshot, watch},
    task::JoinSet,
};

const FOLDER_MODE: u32 = 0o700;
const SOCKET_MODE: u32 = 0o600;

/// Makes the folder private before anything is put in it. A link in its place is refused, because
/// it could lead to a folder others can open.
fn private_folder(folder: &Path) -> io::Result<()> {
    match symlink_metadata(folder) {
        Ok(found) if found.is_dir() => set_permissions(folder, Permissions::from_mode(FOLDER_MODE)),
        Ok(_) => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "something else is in the place of the link folder",
        )),
        Err(error) if error.kind() == io::ErrorKind::NotFound => DirBuilder::new()
            .recursive(true)
            .mode(FOLDER_MODE)
            .create(folder),
        Err(error) => Err(error),
    }
}

/// Removes the socket of a run that ended without cleaning up. One that answers is in use.
async fn clear_stale(socket: &Path) -> io::Result<()> {
    match symlink_metadata(socket) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
        Ok(found) if !found.file_type().is_socket() => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "something else is in the place of the socket",
            ));
        }
        Ok(_) => {}
    }
    if UnixStream::connect(socket).await.is_ok() {
        return Err(io::Error::new(
            io::ErrorKind::AddrInUse,
            "another Mirno already listens here",
        ));
    }
    std::fs::remove_file(socket)
}

pub(super) async fn start(data_dir: &Path, defaults: &Defaults) -> io::Result<LinkServer> {
    let limits = defaults.link.clone();
    let folder = data_dir.join(&limits.folder);
    private_folder(&folder)?;
    let key_files = folder.join(&defaults.pairing.folder);
    private_folder(&key_files)?;
    let socket = folder.join(&limits.socket);
    clear_stale(&socket).await?;
    let listener = UnixListener::bind(&socket)?;
    set_permissions(&socket, Permissions::from_mode(SOCKET_MODE))?;
    let keys = Keys::default();
    let listening = tokio::spawn(listen(listener, keys.clone(), limits));
    Ok(LinkServer {
        keys,
        socket,
        key_files,
        sessions_per_client: defaults.pairing.sessions_per_client_max,
        sessions: Arc::new(Semaphore::new(defaults.pairing.sessions_max)),
        listening,
    })
}

async fn listen(listener: UnixListener, keys: Keys, limits: Link) {
    let places = Arc::new(Semaphore::new(limits.connections_max));
    let mut open = JoinSet::new();
    loop {
        while open.try_join_next().is_some() {}
        let Ok(place) = Arc::clone(&places).acquire_owned().await else {
            return;
        };
        match listener.accept().await {
            Ok((stream, _)) => {
                let (keys, limits) = (keys.clone(), limits.clone());
                open.spawn(async move {
                    let _place = place;
                    if let Err(error) = serve(stream, &keys, &limits).await {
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

fn refuse(code: ErrorCode, message: &str) -> FromServer {
    FromServer::Refused {
        error: ServiceError::new(code, message),
    }
}

fn unknown_key(keys: &Keys) -> FromServer {
    if keys.complete.load(Ordering::SeqCst) {
        return not_accepted();
    }
    refuse(
        ErrorCode::AppNotRunning,
        "Mirno is starting or closing. Try again in a moment.",
    )
}

fn not_accepted() -> FromServer {
    refuse(
        ErrorCode::NotPaired,
        "Mirno does not accept this key. It was used, has ended or is for another program.",
    )
}

/// The process group of the program at the other end, as the system reports it.
fn group_of(stream: &UnixStream) -> Option<u32> {
    let peer = Pid::from_raw(stream.peer_cred().ok()?.pid()?)?;
    let group = getpgid(Some(peer)).ok()?;
    u32::try_from(group.as_raw_nonzero().get()).ok()
}

/// A caller that was let in.
struct Visit {
    host: Arc<dyn ToolHost>,
    ended: watch::Receiver<bool>,
    /// The places a paired program takes up.
    _places: Vec<OwnedSemaphorePermit>,
}

async fn greeting(
    reader: &mut BufReader<OwnedReadHalf>,
    limits: &Link,
) -> io::Result<Result<KeyDigest, FromServer>> {
    let hello = read::<FromClient>(reader, limits.message_max_bytes);
    let hello = tokio::time::timeout(Duration::from_millis(limits.hello_timeout_ms), hello)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no greeting came"))??;
    let Some(FromClient::Hello { version, key }) = hello else {
        return Ok(Err(refuse(
            ErrorCode::PermissionDenied,
            "Mirno needs a key first.",
        )));
    };
    if version != LINK_VERSION {
        return Ok(Err(refuse(
            ErrorCode::UnsupportedProtocol,
            "This program and Mirno are of different versions. Use the one that came with Mirno.",
        )));
    }
    Ok(Ok(KeyDigest::of(&key)))
}

async fn admit(
    key: &KeyDigest,
    peer: Option<u32>,
    keys: &Keys,
    limits: &Link,
) -> Result<Visit, FromServer> {
    let Admission { holder, ended } = keys.get(key).ok_or_else(|| unknown_key(keys))?;
    match holder {
        Holder::Started { host, group } => {
            // This copy would keep the pass from ending while the program is still unknown.
            drop(ended);
            let ended = admit_started(key, peer, group, keys, limits).await?;
            Ok(Visit {
                host,
                ended,
                _places: Vec::new(),
            })
        }
        Holder::Paired { guest, places } => {
            let places = places
                .map(Semaphore::try_acquire_owned)
                .into_iter()
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| {
                    refuse(
                        ErrorCode::Busy,
                        "Too many connections to Mirno are open. Close a session in this program, then try again.",
                    )
                })?;
            let host = guest
                .arrive()
                .await
                .map_err(|error| FromServer::Refused { error })?;
            Ok(Visit {
                host,
                ended,
                _places: places,
            })
        }
    }
}

/// The key of a program Mirno started opens one connection, for the program it was handed to.
/// Other programs of this user can read the environment it is passed in. Showing it does not help
/// them, and does not use it up.
async fn admit_started(
    key: &KeyDigest,
    peer: Option<u32>,
    mut group: watch::Receiver<Option<u32>>,
    keys: &Keys,
    limits: &Link,
) -> Result<watch::Receiver<bool>, FromServer> {
    let patience = Duration::from_millis(limits.hello_timeout_ms);
    let handed = tokio::time::timeout(patience, group.wait_for(Option::is_some)).await;
    let owner = match handed {
        Ok(Ok(owner)) => *owner,
        _ => None,
    };
    if owner.is_none() || owner != peer {
        tracing::warn!("a program that a key was not made for tried to use it");
        return Err(not_accepted());
    }
    keys.take(key)
        .map(|admission| admission.ended)
        .ok_or_else(not_accepted)
}

async fn serve(stream: UnixStream, keys: &Keys, limits: &Link) -> io::Result<()> {
    let most = limits.message_max_bytes;
    let peer = group_of(&stream);
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let visit = match greeting(&mut reader, limits).await? {
        Ok(key) => admit(&key, peer, keys, limits).await,
        Err(refusal) => Err(refusal),
    };
    let Visit {
        host,
        mut ended,
        _places,
    } = match visit {
        Ok(visit) => visit,
        Err(refusal) => return write(&mut writer, &refusal, most).await,
    };
    let result = async {
        write(&mut writer, &FromServer::Welcome, most).await?;
        let mut calls = Calls::new(Arc::clone(&host), writer, limits);
        let result = tokio::select! {
            _ = ended.wait_for(|over| *over) => Ok(()),
            result = calls.take(&mut reader) => result,
        };
        // Waits until each call has really stopped.
        calls.running.shutdown().await;
        result
    }
    .await;
    host.left().await;
    // `ended` is dropped only now, which is what taking the key back waits for.
    drop(ended);
    result
}

/// An answer that is too long is replaced by an error. Sending it would end the link, and with it
/// every other call.
async fn deliver(
    writer: &mut OwnedWriteHalf,
    id: u64,
    answer: &FromServer,
    most: usize,
) -> io::Result<()> {
    match write(writer, answer, most).await {
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => {
            let error = ServiceError::new(
                ErrorCode::InvalidRequest,
                "The answer is too long to pass on. Ask for less, for example fewer columns.",
            );
            write(writer, &FromServer::Failed { id, error }, most).await
        }
        result => result,
    }
}

/// What a connection can ask for.
enum Asked {
    Call(ToolCall),
    View(ViewRequest),
}

impl Asked {
    async fn answer(self, place: &Place, id: u64) -> FromServer {
        let answer = match self {
            Self::Call(call) => place.call(call).await.map(|output| FromServer::Answer {
                id,
                text: output.text,
                ticket: output.ticket,
            }),
            Self::View(request) => place.view(request).await.map(|page| FromServer::Page {
                id,
                page: Box::new(page),
            }),
        };
        answer.unwrap_or_else(|error| FromServer::Failed { id, error })
    }
}

/// The calls of one connection.
struct Calls {
    limited: Arc<Limited>,
    writer: Arc<Mutex<OwnedWriteHalf>>,
    running: JoinSet<()>,
    /// Drops the call when it is sent. An answer that is being written is still finished, because
    /// half a line would end the link.
    cancel: HashMap<u64, oneshot::Sender<()>>,
    most: usize,
}

impl Calls {
    fn new(host: Arc<dyn ToolHost>, writer: OwnedWriteHalf, limits: &Link) -> Self {
        Self {
            limited: Limited::new(host, limits),
            writer: Arc::new(Mutex::new(writer)),
            running: JoinSet::new(),
            cancel: HashMap::new(),
            most: limits.message_max_bytes,
        }
    }

    /// Reads until the other side leaves or breaks the rules.
    async fn take(&mut self, reader: &mut BufReader<OwnedReadHalf>) -> io::Result<()> {
        while let Some(message) = read::<FromClient>(reader, self.most).await? {
            match message {
                FromClient::Call { id, call } => self.start(id, Asked::Call(call)).await?,
                FromClient::View { id, request } => self.start(id, Asked::View(request)).await?,
                FromClient::Cancel { id } => {
                    if let Some(cancel) = self.cancel.remove(&id) {
                        let _ = cancel.send(());
                    }
                }
                FromClient::Hello { .. } => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "a second greeting came",
                    ));
                }
            }
        }
        Ok(())
    }

    async fn start(&mut self, id: u64, asked: Asked) -> io::Result<()> {
        while self.running.try_join_next().is_some() {}
        self.cancel.retain(|_, cancel| !cancel.is_closed());
        // A call beyond the limit is refused here, and the refusal is written before the next
        // message is read. A program that does not read its answers is held back by that.
        let place = match self.limited.reserve() {
            Ok(place) => place,
            Err(error) => {
                let refusal = FromServer::Failed { id, error };
                return write(&mut *self.writer.lock().await, &refusal, self.most).await;
            }
        };
        let writer = Arc::clone(&self.writer);
        let most = self.most;
        let (cancel, cancelled) = oneshot::channel();
        self.cancel.insert(id, cancel);
        self.running.spawn(async move {
            let answer = tokio::select! {
                Ok(()) = cancelled => return,
                answer = asked.answer(&place, id) => answer,
            };
            if let Err(error) = deliver(&mut *writer.lock().await, id, &answer, most).await {
                tracing::debug!(%error, "an answer could not be delivered");
            }
        });
        Ok(())
    }
}
