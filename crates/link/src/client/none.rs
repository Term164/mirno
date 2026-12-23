use super::{Client, ConnectError};
use mirno_contracts::Defaults;
use std::path::Path;

/// Nobody can listen on this system, so the app is never there.
pub(super) async fn connect(
    _socket: &Path,
    _key: &str,
    _defaults: &Defaults,
) -> Result<Client, ConnectError> {
    Err(ConnectError::NotRunning)
}
