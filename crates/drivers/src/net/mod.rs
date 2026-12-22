//! The road to a server: which transports are allowed, TLS and SSH tunnels.

use crate::{DriverError, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;

/// True for `localhost` and literal loopback addresses. A name that merely resolves to loopback
/// does not count, because what it resolves to can change.
pub(crate) fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Refuses an endpoint whose traffic would cross a network unprotected.
pub(crate) fn check(server: &ServerEndpoint) -> Result<(), DriverError> {
    if server.tls == TlsPolicy::LoopbackOnly && !is_loopback(&server.host) {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "This server is on another machine, so the connection must be encrypted. Turn on TLS for it.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_literal_loopback_hosts_may_skip_encryption() {
        for host in [
            "localhost",
            "LOCALHOST",
            "127.0.0.1",
            "127.8.8.8",
            "::1",
            "[::1]",
        ] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "",
            "db",
            "localhost.example.com",
            "10.0.0.1",
            "0.0.0.0",
            "127.0.0.1.nip.io",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }
}
