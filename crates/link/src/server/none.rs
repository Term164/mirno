use super::LinkServer;
use mirno_contracts::Defaults;
use std::{io, path::Path};

pub(super) async fn start(_data_dir: &Path, _defaults: &Defaults) -> io::Result<LinkServer> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "a private link is not available on this system yet",
    ))
}
