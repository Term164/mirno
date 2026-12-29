//! Every number that bounds a connection, in one place.

use std::time::Duration;

/// Name lookup and TCP connect together, for one host.
pub(super) const TCP_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Silence from one address of a host before the next one is tried beside it.
pub(super) const TCP_NEXT_ADDRESS_AFTER: Duration = Duration::from_millis(250);
/// Addresses of a host given to a client library that tries them one after the other.
pub(super) const ROUTE_ADDRESSES_MAX: usize = 4;
/// From the first byte to an agreed host key, across every host key attempt.
pub(super) const SSH_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);
/// All login attempts together.
pub(super) const SSH_AUTH_TIMEOUT: Duration = Duration::from_secs(20);
/// Opening the channel to the database.
pub(super) const SSH_CHANNEL_TIMEOUT: Duration = Duration::from_secs(15);
/// Saying goodbye when a tunnel is dropped.
pub(super) const SSH_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Silence on a tunnel before a keepalive is sent.
pub(super) const SSH_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
/// Unanswered keepalives before the tunnel is given up.
pub(super) const SSH_KEEPALIVE_MAX_MISSED: usize = 3;
/// Bytes one channel may have in flight. With the queue below this bounds the tunnel's memory.
pub(super) const SSH_WINDOW_BYTES: u32 = 1024 * 1024;
pub(super) const SSH_PACKET_BYTES: u32 = 32 * 1024;
/// Messages queued per channel before the sender waits.
pub(super) const SSH_CHANNEL_QUEUE: usize = 32;
/// A private key is a few kilobytes. A larger file is not one.
pub(super) const KEY_FILE_MAX_BYTES: u64 = 64 * 1024;
/// A certificate authority file is a few certificates.
pub(super) const CA_FILE_MAX_BYTES: u64 = 1024 * 1024;
/// Keys offered from the agent. A server drops the login after about six.
pub(super) const AGENT_KEYS_MAX: usize = 5;
/// How long a local route waits for the connection it was made for.
pub(super) const ROUTE_ACCEPT_TIMEOUT: Duration = Duration::from_secs(15);
/// Pause after a failed accept, so a shortage of file handles does not become a busy loop.
pub(super) const ROUTE_ACCEPT_RETRY: Duration = Duration::from_millis(100);
/// Connections from other programs a route turns away before it gives its tunnel up.
pub(super) const ROUTE_REJECTED_PEERS_MAX: usize = 4;
/// Asking the system which program owns a connection.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) const PEER_LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);
/// The largest answer read from the program that lists connections.
#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(super) const PEER_LOOKUP_MAX_BYTES: usize = 8 * 1024 * 1024;
