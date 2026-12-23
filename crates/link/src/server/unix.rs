use super::{Admission, Keys, LinkServer, digest};
use crate::wire::{FromClient, FromServer, LINK_VERSION, read, write};
use mirno_contracts::{ErrorCode, ServiceError, defaults::Link};
use rustix::process::{Pid, getpgid};
use std::{
    fs::{DirBuilder, Permissions, set_permissions, symlink_metadata},
    io,
    os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt},
    path::Path,
    sync::{Arc, PoisonError},
    time::Duration,
};
use tokio::{
    io::BufReader,
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{Mutex, Semaphore},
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

pub(super) async fn start(data_dir: &Path, limits: Link) -> io::Result<LinkServer> {
    let folder = data_dir.join(&limits.folder);
    private_folder(&folder)?;
    let socket = folder.join(&limits.socket);
    clear_stale(&socket).await?;
    let listener = UnixListener::bind(&socket)?;
    set_permissions(&socket, Permissions::from_mode(SOCKET_MODE))?;
    let keys = Keys::default();
    let listening = tokio::spawn(listen(listener, Arc::clone(&keys), limits));
    Ok(LinkServer {
        keys,
        socket,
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
                let (keys, limits) = (Arc::clone(&keys), limits.clone());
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

fn refuse(message: &str) -> FromServer {
    FromServer::Refused {
        error: ServiceError::new(ErrorCode::PermissionDenied, message),
    }
}

fn not_accepted() -> FromServer {
    refuse("Mirno does not accept this key. It was used, has ended or is for another program.")
}

/// The process group of the program at the other end, as the system reports it.
fn group_of(stream: &UnixStream) -> Option<u32> {
    let peer = Pid::from_raw(stream.peer_cred().ok()?.pid()?)?;
    let group = getpgid(Some(peer)).ok()?;
    u32::try_from(group.as_raw_nonzero().get()).ok()
}

/// A key opens one connection, for the program it was handed to. Other programs of this user can
/// read the environment it is passed in. Showing it does not help them, and does not use it up.
async fn admit(
    reader: &mut BufReader<OwnedReadHalf>,
    peer: Option<u32>,
    keys: &Keys,
    limits: &Link,
) -> io::Result<Result<Admission, FromServer>> {
    let patience = Duration::from_millis(limits.hello_timeout_ms);
    let hello = read::<FromClient>(reader, limits.message_max_bytes);
    let hello = tokio::time::timeout(patience, hello)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "no greeting came"))??;
    let Some(FromClient::Hello { version, key }) = hello else {
        return Ok(Err(refuse("Mirno needs a key first.")));
    };
    if version != LINK_VERSION {
        return Ok(Err(FromServer::Refused {
            error: ServiceError::new(
                ErrorCode::UnsupportedProtocol,
                "This program and Mirno are of different versions. Use the one that came with Mirno.",
            ),
        }));
    }
    let id = digest(&key);
    let known = keys
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&id)
        .map(|admission| admission.group.clone());
    let Some(mut group) = known else {
        return Ok(Err(not_accepted()));
    };
    let handed = tokio::time::timeout(patience, group.wait_for(Option::is_some)).await;
    let owner = match handed {
        Ok(Ok(owner)) => *owner,
        _ => None,
    };
    if owner.is_none() || owner != peer {
        tracing::warn!("a program that a key was not made for tried to use it");
        return Ok(Err(not_accepted()));
    }
    let found = keys
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id);
    Ok(found.ok_or_else(not_accepted))
}

async fn serve(stream: UnixStream, keys: &Keys, limits: &Link) -> io::Result<()> {
    let most = limits.message_max_bytes;
    let peer = group_of(&stream);
    let (reader, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader);
    let Admission {
        host, mut ended, ..
    } = match admit(&mut reader, peer, keys, limits).await? {
        Ok(admission) => admission,
        Err(refusal) => return write(&mut writer, &refusal, most).await,
    };
    write(&mut writer, &FromServer::Welcome, most).await?;
    let writer = Arc::new(Mutex::new(writer));
    let mut calls = JoinSet::new();
    let result = tokio::select! {
        _ = ended.wait_for(|over| *over) => Ok(()),
        result = take_calls(&mut reader, &host, &writer, &mut calls, limits) => result,
    };
    // Waits until each call has really stopped. `ended` is dropped after that, which is what
    // `Pass::end` waits for.
    calls.shutdown().await;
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

async fn take_calls(
    reader: &mut BufReader<OwnedReadHalf>,
    host: &Arc<dyn crate::ToolHost>,
    writer: &Arc<Mutex<OwnedWriteHalf>>,
    calls: &mut JoinSet<()>,
    limits: &Link,
) -> io::Result<()> {
    let most = limits.message_max_bytes;
    while let Some(message) = read::<FromClient>(reader, most).await? {
        let FromClient::Call { id, call } = message else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "a second greeting came",
            ));
        };
        while calls.len() >= limits.calls_per_connection_max {
            calls.join_next().await;
        }
        let (host, writer) = (Arc::clone(host), Arc::clone(writer));
        calls.spawn(async move {
            let answer = match host.call(call).await {
                Ok(output) => FromServer::Answer {
                    id,
                    text: output.text,
                },
                Err(error) => FromServer::Failed { id, error },
            };
            if let Err(error) = deliver(&mut *writer.lock().await, id, &answer, most).await {
                tracing::debug!(%error, "an answer could not be delivered");
            }
        });
    }
    Ok(())
}
