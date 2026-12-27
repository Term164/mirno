//! A socket in a folder that only this user can open.

use std::{
    fs::{DirBuilder, Permissions, set_permissions, symlink_metadata},
    io,
    os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt},
    path::Path,
};
use tokio::net::{
    UnixListener, UnixStream,
    unix::{OwnedReadHalf, OwnedWriteHalf},
};

const FOLDER_MODE: u32 = 0o700;
const SOCKET_MODE: u32 = 0o600;

pub(super) type Outgoing = OwnedWriteHalf;

/// Someone who connected.
pub(super) struct Caller {
    pub reader: OwnedReadHalf,
    pub writer: Outgoing,
    /// The number of the program, as the system reports it.
    pub program: Option<u32>,
}

/// Makes the folder private before anything is put in it. A link in its place is refused, because
/// it could lead to a folder others can open.
pub(super) async fn private_folder(folder: &Path) -> io::Result<()> {
    match symlink_metadata(folder) {
        Ok(found) if found.is_dir() => set_permissions(folder, Permissions::from_mode(FOLDER_MODE)),
        Ok(_) => Err(super::not_a_folder()),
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
        Ok(found) if !found.file_type().is_socket() => return Err(super::not_a_socket()),
        Ok(_) => {}
    }
    if UnixStream::connect(socket).await.is_ok() {
        return Err(super::in_use());
    }
    std::fs::remove_file(socket)
}

pub(super) struct Listener(UnixListener);

impl Listener {
    pub(super) async fn bind(socket: &Path) -> io::Result<Self> {
        clear_stale(socket).await?;
        let listener = UnixListener::bind(socket)?;
        set_permissions(socket, Permissions::from_mode(SOCKET_MODE))?;
        Ok(Self(listener))
    }

    pub(super) async fn accept(&mut self) -> io::Result<Caller> {
        let (stream, _) = self.0.accept().await?;
        let program = stream.peer_cred().ok().and_then(|peer| peer.pid());
        let (reader, writer) = stream.into_split();
        Ok(Caller {
            reader,
            writer,
            program: program.and_then(|pid| u32::try_from(pid).ok()),
        })
    }
}
