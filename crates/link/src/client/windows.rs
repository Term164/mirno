use crate::door::{Door, Opened};
use std::{io, path::Path};

pub(super) async fn open(socket: &Path, most: usize) -> io::Result<Opened> {
    Door::read(socket)?.open(most).await
}
