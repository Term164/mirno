//! A plain TCP connection with a bounded wait and a reason when it fails.

use super::{
    bare_host,
    failure::{self, Hop},
    is_loopback,
    limits::TCP_NEXT_ADDRESS_AFTER,
};
use crate::{DriverError, ServerEndpoint, TlsPolicy};
use std::{io, net::SocketAddr, time::Duration};
use tokio::{
    net::{TcpSocket, TcpStream, lookup_host},
    task::JoinSet,
};

/// Which addresses a name may be connected to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reach {
    Anywhere,
    /// Only this machine may answer. A name is trusted for that only through the addresses it
    /// resolves to now.
    LoopbackOnly,
}

/// What is allowed for the direct connection to the server. A name for this machine never leads to
/// another one, whatever the encryption: less is asked of the person for a server that is here.
pub(super) fn reach(server: &ServerEndpoint) -> Reach {
    if server.tls == TlsPolicy::LoopbackOnly || is_loopback(&server.host) {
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
    let host = bare_host(host);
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
    first_to_answer(addresses, connect_address)
        .await
        .map_err(|error| match error {
            Some(error) => failure::io_failure(&error, hop),
            None => failure::name_not_found(hop),
        })
}

/// Tries the addresses in their order. The next one starts when the one before it failed or has
/// been silent for a moment, so an address that never answers does not use up the time of one
/// that would. The first connection wins and the others are given up.
async fn first_to_answer<T, F>(
    addresses: Vec<SocketAddr>,
    connect: impl Fn(SocketAddr) -> F,
) -> Result<T, Option<io::Error>>
where
    T: Send + 'static,
    F: Future<Output = io::Result<T>> + Send + 'static,
{
    let mut waiting = addresses.into_iter();
    let mut attempts = JoinSet::new();
    let mut last = None;
    loop {
        let next = waiting.next();
        let more = next.is_some();
        if let Some(address) = next {
            attempts.spawn(connect(address));
        }
        let ended = if more && waiting.len() > 0 {
            match tokio::time::timeout(TCP_NEXT_ADDRESS_AFTER, attempts.join_next()).await {
                Ok(ended) => ended,
                Err(_) => continue,
            }
        } else {
            attempts.join_next().await
        };
        match ended {
            Some(Ok(Ok(stream))) => return Ok(stream),
            Some(Ok(Err(error))) => last = Some(error),
            Some(Err(_)) => {}
            None => return Err(last),
        }
    }
}

pub(super) async fn connect_address(address: SocketAddr) -> io::Result<TcpStream> {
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
        assert!(error.message.contains("this machine"), "{}", error.message);
        let found = resolve("localhost", 5432, Hop::Server, Reach::LoopbackOnly)
            .await
            .expect("loopback");
        assert!(found.iter().all(|a| a.ip().is_loopback()));
    }

    #[tokio::test]
    async fn an_address_that_never_answers_does_not_use_up_the_time_of_the_next() {
        let list = addresses(&["192.0.2.1:1", "192.0.2.2:1", "192.0.2.3:1"]);
        let started = tokio::time::Instant::now();
        let found = first_to_answer(list.clone(), |address| async move {
            match address.ip().to_string().as_str() {
                "192.0.2.1" => std::future::pending().await,
                "192.0.2.2" => Err(io::Error::from(io::ErrorKind::ConnectionRefused)),
                _ => Ok(address),
            }
        })
        .await
        .expect("the last one answers");
        assert_eq!(found, list[2]);
        assert!(started.elapsed() < TCP_NEXT_ADDRESS_AFTER * 8);
    }

    #[tokio::test]
    async fn when_no_address_answers_the_last_reason_is_told() {
        let list = addresses(&["192.0.2.1:1", "192.0.2.2:1"]);
        let error = first_to_answer(list, |_| async {
            Err::<(), _>(io::Error::from(io::ErrorKind::ConnectionRefused))
        })
        .await
        .expect_err("refused");
        assert_eq!(
            error.map(|error| error.kind()),
            Some(io::ErrorKind::ConnectionRefused)
        );
    }
}
