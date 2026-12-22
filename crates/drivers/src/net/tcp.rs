//! A plain TCP connection with a bounded wait and a reason when it fails.

use super::failure::{self, Hop};
use crate::{DriverError, ServerEndpoint, TlsPolicy};
use std::{io, net::SocketAddr, time::Duration};
use tokio::net::{TcpSocket, TcpStream, lookup_host};

/// Which addresses a name may be connected to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Anywhere,
    /// The connection has no encryption, so only this machine may answer. A name is trusted for
    /// that only through the addresses it resolves to now.
    LoopbackOnly,
}

/// What the endpoint's encryption setting allows for the direct connection to the server.
pub(super) fn reach(server: &ServerEndpoint) -> Reach {
    if server.tls == TlsPolicy::LoopbackOnly {
        Reach::LoopbackOnly
    } else {
        Reach::Anywhere
    }
}

/// Keeps what the rule allows. An empty result is a refusal.
fn allowed(addresses: Vec<SocketAddr>, reach: Reach) -> Vec<SocketAddr> {
    match reach {
        Reach::Anywhere => addresses,
        Reach::LoopbackOnly => addresses
            .into_iter()
            .filter(|address| address.ip().is_loopback())
            .collect(),
    }
}

/// The addresses `host` resolves to that `reach` allows. Never empty.
pub(super) async fn resolve(
    host: &str,
    port: u16,
    hop: Hop,
    reach: Reach,
) -> Result<Vec<SocketAddr>, DriverError> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let found: Vec<SocketAddr> = lookup_host((host, port))
        .await
        .map_err(|_| failure::name_not_found(hop))?
        .collect();
    if found.is_empty() {
        return Err(failure::name_not_found(hop));
    }
    let addresses = allowed(found, reach);
    if addresses.is_empty() {
        return Err(failure::not_on_this_machine(hop));
    }
    Ok(addresses)
}

pub(super) async fn connect(
    host: &str,
    port: u16,
    hop: Hop,
    wait: Duration,
    reach: Reach,
) -> Result<TcpStream, DriverError> {
    tokio::time::timeout(wait, connect_any(host, port, hop, reach))
        .await
        .map_err(|_| failure::timed_out(hop))?
}

async fn connect_any(
    host: &str,
    port: u16,
    hop: Hop,
    reach: Reach,
) -> Result<TcpStream, DriverError> {
    let addresses = resolve(host, port, hop, reach).await?;
    let mut last = None;
    for address in addresses {
        match connect_address(address).await {
            Ok(stream) => return Ok(stream),
            Err(error) => last = Some(error),
        }
    }
    Err(match last {
        Some(error) => failure::io_failure(&error, hop),
        None => failure::name_not_found(hop),
    })
}

async fn connect_address(address: SocketAddr) -> io::Result<TcpStream> {
    let socket = if address.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        TcpSocket::new_v6()?
    };
    socket.set_keepalive(true)?;
    let stream = socket.connect(address).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn addresses(list: &[&str]) -> Vec<SocketAddr> {
        list.iter()
            .map(|a| a.parse().expect("an address"))
            .collect()
    }

    #[test]
    fn without_encryption_only_loopback_addresses_are_used() {
        let mixed = addresses(&[
            "203.0.113.7:5432",
            "127.0.0.1:5432",
            "[2001:db8::1]:5432",
            "[::1]:5432",
        ]);
        assert_eq!(
            allowed(mixed.clone(), Reach::LoopbackOnly),
            addresses(&["127.0.0.1:5432", "[::1]:5432"])
        );
        assert_eq!(allowed(mixed.clone(), Reach::Anywhere), mixed);
        assert!(allowed(addresses(&["203.0.113.7:5432"]), Reach::LoopbackOnly).is_empty());
    }

    #[tokio::test]
    async fn a_literal_address_that_is_not_loopback_is_refused_without_encryption() {
        let error = resolve("192.0.2.1", 5432, Hop::Server, Reach::LoopbackOnly)
            .await
            .expect_err("refused");
        assert!(error.message.contains("encrypt"), "{}", error.message);
        let found = resolve("localhost", 5432, Hop::Server, Reach::LoopbackOnly)
            .await
            .expect("loopback");
        assert!(found.iter().all(|a| a.ip().is_loopback()));
    }
}
