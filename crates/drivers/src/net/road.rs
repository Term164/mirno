//! The road to one server, travelled more than once: for the session, and for each request to
//! cancel what it runs.

use super::{
    check, failure,
    limits::{SSH_AUTH_TIMEOUT, SSH_CHANNEL_TIMEOUT, SSH_HANDSHAKE_TIMEOUT, TCP_CONNECT_TIMEOUT},
    ssh,
    stream::{BoxedStream, SessionGuard, TunnelStream},
    tcp,
};
use crate::{Credentials, DriverError, ServerEndpoint, SshTunnel};
use mirno_contracts::ErrorCode;
use std::{
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};

/// The longest that reaching the server can take, before anyone signs in to the database.
pub(crate) fn longest(server: &ServerEndpoint) -> Duration {
    if server.ssh.is_some() {
        SSH_HANDSHAKE_TIMEOUT + SSH_AUTH_TIMEOUT + SSH_CHANNEL_TIMEOUT
    } else {
        TCP_CONNECT_TIMEOUT
    }
}

/// Opens streams to one server. Through a tunnel, every stream that is open at the same time
/// uses one login to the SSH host: a cancel must not wait for a second one.
pub(crate) struct Road {
    server: ServerEndpoint,
    credentials: Credentials,
    settings: ssh::Settings,
    /// Kept alive by the streams alone, so the login ends with the last of them.
    session: Mutex<Weak<SessionGuard>>,
}

impl Road {
    pub(crate) fn new(
        server: &ServerEndpoint,
        credentials: &Credentials,
    ) -> Result<Self, DriverError> {
        check(server)?;
        Ok(Self {
            server: server.clone(),
            credentials: credentials.clone(),
            settings: ssh::Settings::from_environment(),
            session: Mutex::default(),
        })
    }

    /// Raw TCP, or an SSH channel to `server.host:server.port` as the SSH host sees it. Each part
    /// has a time limit of its own, so a slow one is named.
    ///
    /// # Errors
    /// Returns the reason the server or the SSH host cannot be reached or refuses the login.
    pub(crate) async fn open(&self) -> Result<BoxedStream, DriverError> {
        match &self.server.ssh {
            Some(tunnel) => Ok(Box::new(self.through(tunnel).await?)),
            None => Ok(Box::new(
                tcp::connect(
                    &self.server.host,
                    self.server.port,
                    failure::Hop::Server,
                    TCP_CONNECT_TIMEOUT,
                    tcp::reach(&self.server),
                )
                .await?,
            )),
        }
    }

    async fn through(&self, tunnel: &SshTunnel) -> Result<TunnelStream, DriverError> {
        let open = self.session().upgrade();
        if let Some(session) = open {
            match ssh::open_channel(session, &self.server, &self.settings).await {
                // The SSH host closed the session in the meantime. A new login follows.
                Err(error) if error.code == ErrorCode::Disconnected => {}
                answered => return answered,
            }
        }
        let session = Arc::new(ssh::log_in(tunnel, &self.credentials, &self.settings).await?);
        *self.session() = Arc::downgrade(&session);
        ssh::open_channel(session, &self.server, &self.settings).await
    }

    fn session(&self) -> std::sync::MutexGuard<'_, Weak<SessionGuard>> {
        self.session.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
