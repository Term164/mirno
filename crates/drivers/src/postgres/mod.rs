//! PostgreSQL driver.

use crate::{Credentials, DriverError, ServerEndpoint, Session, SessionRole, net};

pub(crate) async fn connect(
    server: &ServerEndpoint,
    _credentials: &Credentials,
    _role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    net::check(server)?;
    Err(DriverError::new(
        mirno_contracts::ErrorCode::ConnectionFailed,
        "PostgreSQL connections are not available in this build.",
    ))
}
