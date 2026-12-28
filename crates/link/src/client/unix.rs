use std::{io, path::Path};
use tokio::net::{
    UnixStream,
    unix::{OwnedReadHalf, OwnedWriteHalf},
};

/// Only this user can put a socket there, so whoever answers is Mirno.
pub(super) async fn open(
    socket: &Path,
    _most: usize,
) -> io::Result<(OwnedReadHalf, OwnedWriteHalf)> {
    Ok(UnixStream::connect(socket).await?.into_split())
}
