//! The road to a server: which transports are allowed, TLS and SSH tunnels.
//!
//! A driver opens its streams with a [`Road`] (or asks for the [`ways`] when its client
//! library can only connect to an address), then wraps the stream in TLS with [`tls_config`] and
//! [`server_name`]. A failed handshake goes through [`tls_failure`] to be told in words.

mod failure;
mod key_request;
mod limits;
mod peer;
mod road;
mod route;
mod ssh;
mod stream;
mod tcp;
mod tls;

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod scenarios;
#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod testkit;

use crate::{DriverError, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;

pub use ssh::{HostKey, probe_host_key};

pub(crate) use failure::{tls_error, tls_failure, tls_not_offered};
pub(crate) use road::{Road, longest};
#[cfg(test)]
pub(crate) use route::local_address;
pub(crate) use route::{ExposedAddresses, LocalRoute, Ways, ways};
pub(crate) use stream::BoxedStream;
pub(crate) use tls::{server_name, tls_config};

/// The host without the brackets that an IPv6 address may have been typed with.
pub(crate) fn bare_host(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

/// True for `localhost` and literal loopback addresses. A name that merely resolves to loopback
/// does not count, because what it resolves to can change.
#[must_use]
pub fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || bare_host(host)
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Refuses an endpoint whose traffic would cross a network unprotected, unless a person chose that.
pub(crate) fn check(server: &ServerEndpoint) -> Result<(), DriverError> {
    if server.tls == TlsPolicy::LoopbackOnly && !is_loopback(&server.host) {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "This server is on another machine. Turn on TLS for it, or choose to connect unencrypted.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_server_elsewhere_goes_without_encryption_only_when_that_was_chosen() {
        let server = |tls| ServerEndpoint {
            host: "db.example".to_owned(),
            port: 5432,
            database: "app".to_owned(),
            schema: None,
            user: "reader".to_owned(),
            tls,
            ssh: None,
        };
        assert!(check(&server(TlsPolicy::LoopbackOnly)).is_err());
        assert!(check(&server(TlsPolicy::Unencrypted)).is_ok());
        assert!(tcp::reach(&server(TlsPolicy::LoopbackOnly)) == tcp::Reach::LoopbackOnly);
        assert!(tcp::reach(&server(TlsPolicy::Unencrypted)) == tcp::Reach::Anywhere);
        // What counts as this computer elsewhere in Mirno may not lead to another one.
        for tls in [TlsPolicy::Unencrypted, TlsPolicy::Verify { ca_file: None }] {
            let mut here = server(tls);
            here.host = "localhost".to_owned();
            assert!(tcp::reach(&here) == tcp::Reach::LoopbackOnly);
        }
    }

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
