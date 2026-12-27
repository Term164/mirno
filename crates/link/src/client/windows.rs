use crate::{
    door::{Door, Shown},
    wire::read,
};
use std::{io, path::Path, time::Duration};
use tokio::{
    io::{BufReader, ReadHalf, WriteHalf},
    net::windows::named_pipe::NamedPipeClient,
};

/// How often to look whether there is room for one more.
const LOOK_AGAIN: Duration = Duration::from_millis(20);

/// Waits while Mirno is busy, for as long as the caller has patience. Nothing is sent to one that
/// does not show the proof.
pub(super) async fn open(
    socket: &Path,
    most: usize,
) -> io::Result<(
    BufReader<ReadHalf<NamedPipeClient>>,
    WriteHalf<NamedPipeClient>,
)> {
    let door = Door::read(socket)?;
    let pipe = loop {
        if let Some(pipe) = door.knock()? {
            break pipe;
        }
        tokio::time::sleep(LOOK_AGAIN).await;
    };
    let (reader, writer) = tokio::io::split(pipe);
    let mut reader = BufReader::new(reader);
    let shown = read::<Shown>(&mut reader, most).await?;
    if shown.is_none_or(|shown| shown.proof != door.proof) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok((reader, writer))
}
