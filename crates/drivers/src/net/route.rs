//! An address on this machine for a driver that can only connect to an address.
//!
//! Without a tunnel it is the server itself, unless the person chose to connect
//! unencrypted. With one it is a listener on `127.0.0.1` that
//! serves a single connection through the tunnel. A listener on a local port is reachable by
//! every program on the machine, so it is kept as narrow as the platform allows:
//!
//! - it serves one connection, made by this process, and closes every later one unread;
//! - it listens with a backlog of one, and gives the tunnel up after a fixed wait;
//! - it turns away a connection that another program made, and gives up after a few of those;
//! - it keeps its port until the route is dropped, even when it has given up. A freed port could
//!   be taken by another program, which would then receive the driver's login;
//! - the tunnel to the SSH host is opened first, so its failures are shown before anything
//!   connects, and the database sees the SSH host, not this machine;
//! - ending the route, by dropping it, ends the listener and the tunnel.
//!
//! What remains: a program running as the same user can read this process's memory and the
//! credentials in it anyway, and a program that connects first and is turned away can use up the
//! route, which then fails the driver's connect. It cannot use the tunnel.

use super::{
    bare_host, check, failure,
    key_request::WithoutKeyRequest,
    limits::{
        ROUTE_ACCEPT_RETRY, ROUTE_ACCEPT_TIMEOUT, ROUTE_ADDRESSES_MAX, ROUTE_REJECTED_PEERS_MAX,
        TCP_CONNECT_TIMEOUT,
    },
    peer, ssh,
    stream::Duplex,
    tcp,
};
use crate::{Credentials, DriverError, ServerEndpoint, TlsPolicy};
use std::{
    net::{Ipv4Addr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    net::{TcpListener, TcpSocket, TcpStream},
    task::JoinHandle,
};

/// Where a driver connects. Keep the value alive as long as the connection is.
#[derive(Debug)]
pub(crate) struct LocalRoute {
    /// To be tried in this order. Never empty. They were checked here: the client library must not
    /// resolve a name again to whatever the resolver answers by then.
    pub addresses: Vec<SocketAddr>,
    /// The name the server's certificate must be valid for, whatever the addresses are.
    pub server_name: String,
    /// The connection ended because the library was about to give the password away.
    key_requested: Arc<AtomicBool>,
    _task: Option<AbortOnDrop>,
}

impl LocalRoute {
    /// Why the route ended the connection, when it did so to keep the password safe.
    pub(crate) fn refusal(&self, tunnelled: bool) -> Option<DriverError> {
        self.key_requested
            .load(Ordering::SeqCst)
            .then(|| failure::password_exposed(tunnelled))
    }
}

#[derive(Debug)]
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// How a driver gets to the server.
pub(crate) enum Ways {
    Route(LocalRoute),
    /// Unencrypted to another machine. The client library alone would send the password to whoever
    /// asks for it, so each address is reached through a guarded route of its own.
    Exposed(ExposedAddresses),
}

/// Never empty. The addresses themselves are not given out.
pub(crate) struct ExposedAddresses {
    addresses: Vec<SocketAddr>,
    server_name: String,
}

impl ExposedAddresses {
    pub(crate) fn count(&self) -> usize {
        self.addresses.len()
    }

    /// Connects to one address, behind the guard.
    pub(crate) async fn route(&self, index: usize) -> Result<LocalRoute, DriverError> {
        let stream = tcp::connect_address(self.addresses[index])
            .await
            .map_err(|error| failure::io_failure(&error, failure::Hop::Server))?;
        guarded(stream, &self.server_name)
            .await
            .map_err(|_| failure::guard_unavailable())
    }

    #[cfg(test)]
    pub(crate) fn of(addresses: Vec<SocketAddr>) -> Self {
        Self {
            addresses,
            server_name: "db.example".to_owned(),
        }
    }
}

pub(crate) async fn ways(
    server: &ServerEndpoint,
    credentials: &Credentials,
) -> Result<Ways, DriverError> {
    if server.ssh.is_some() || server.tls != TlsPolicy::Unencrypted {
        return Ok(Ways::Route(local_address(server, credentials).await?));
    }
    check(server)?;
    if !peer::available() {
        return Err(failure::guard_unavailable());
    }
    Ok(Ways::Exposed(ExposedAddresses {
        addresses: direct_addresses(server).await?,
        server_name: server.host.clone(),
    }))
}

async fn direct_addresses(server: &ServerEndpoint) -> Result<Vec<SocketAddr>, DriverError> {
    let mut addresses = tokio::time::timeout(
        TCP_CONNECT_TIMEOUT,
        tcp::resolve(
            &server.host,
            server.port,
            failure::Hop::Server,
            tcp::reach(server),
        ),
    )
    .await
    .map_err(|_| failure::timed_out(failure::Hop::Server))??;
    addresses.truncate(ROUTE_ADDRESSES_MAX);
    Ok(addresses)
}

/// The address a driver should connect to for this server, for every way but an exposed one.
pub(crate) async fn local_address(
    server: &ServerEndpoint,
    credentials: &Credentials,
) -> Result<LocalRoute, DriverError> {
    check(server)?;
    let exposed = server.tls == TlsPolicy::Unencrypted;
    let Some(tunnel) = &server.ssh else {
        if exposed {
            // Its addresses are given out only behind the guard, by `ways`.
            return Err(failure::guard_unavailable());
        }
        return Ok(LocalRoute {
            addresses: direct_addresses(server).await?,
            server_name: bare_host(&server.host).to_owned(),
            key_requested: Arc::default(),
            _task: None,
        });
    };
    if !peer::available() {
        return Err(failure::route_unavailable());
    }
    let stream = ssh::open_tunnel(server, tunnel, credentials).await?;
    if exposed {
        return guarded(stream, &server.host).await;
    }
    route_through(stream, &server.host, ROUTE_ACCEPT_TIMEOUT).await
}

async fn guarded(stream: impl Duplex, server_name: &str) -> Result<LocalRoute, DriverError> {
    let asked = Arc::new(AtomicBool::new(false));
    let stream = WithoutKeyRequest::new(stream, Arc::clone(&asked));
    let mut route = route_through(stream, server_name, ROUTE_ACCEPT_TIMEOUT).await?;
    route.key_requested = asked;
    Ok(route)
}

pub(super) async fn route_through(
    stream: impl Duplex,
    server_name: &str,
    wait: Duration,
) -> Result<LocalRoute, DriverError> {
    let socket = TcpSocket::new_v4().map_err(|_| failure::route_unavailable())?;
    socket
        .bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .map_err(|_| failure::route_unavailable())?;
    let listener = socket.listen(1).map_err(|_| failure::route_unavailable())?;
    let address = listener
        .local_addr()
        .map_err(|_| failure::route_unavailable())?;
    let task = tokio::spawn(serve_once(listener, address, stream, wait));
    Ok(LocalRoute {
        addresses: vec![address],
        server_name: bare_host(server_name).to_owned(),
        key_requested: Arc::default(),
        _task: Some(AbortOnDrop(task)),
    })
}

async fn serve_once(
    listener: TcpListener,
    address: SocketAddr,
    mut tunnel: impl Duplex,
    wait: Duration,
) {
    if let Some(mut client) = accept_ours(&listener, address, wait).await {
        tokio::select! {
            _ = tokio::io::copy_bidirectional(&mut client, &mut tunnel) => {}
            () = turn_everyone_away(&listener) => {}
        }
    }
    drop(tunnel);
    turn_everyone_away(&listener).await;
}

/// Holds the port and closes whatever connects. Ends only when the route is dropped.
async fn turn_everyone_away(listener: &TcpListener) {
    loop {
        if listener.accept().await.is_err() {
            // Out of file handles, for example. The port stays held in the meantime.
            tokio::time::sleep(ROUTE_ACCEPT_RETRY).await;
        }
    }
}

/// The first connection that this process made, or `None` on time out or too many strangers.
async fn accept_ours(
    listener: &TcpListener,
    address: SocketAddr,
    wait: Duration,
) -> Option<TcpStream> {
    let waiting = async {
        let mut turned_away = 0;
        loop {
            let (client, from) = listener.accept().await.ok()?;
            if peer::is_this_process(address, from).await {
                return Some(client);
            }
            drop(client);
            turned_away += 1;
            if turned_away >= ROUTE_REJECTED_PEERS_MAX {
                return None;
            }
        }
    };
    tokio::time::timeout(wait, waiting).await.ok().flatten()
}
