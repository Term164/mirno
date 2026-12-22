//! A plain TCP connection with a bounded wait and a reason when it fails.

use super::failure::{self, Hop};
use crate::DriverError;
use std::{io, net::SocketAddr, time::Duration};
use tokio::net::{TcpSocket, TcpStream, lookup_host};

pub(super) async fn connect(
    host: &str,
    port: u16,
    hop: Hop,
    wait: Duration,
) -> Result<TcpStream, DriverError> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    tokio::time::timeout(wait, connect_any(host, port, hop))
        .await
        .map_err(|_| failure::timed_out(hop))?
}

async fn connect_any(host: &str, port: u16, hop: Hop) -> Result<TcpStream, DriverError> {
    let addresses: Vec<SocketAddr> = lookup_host((host, port))
        .await
        .map_err(|_| failure::name_not_found(hop))?
        .collect();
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
