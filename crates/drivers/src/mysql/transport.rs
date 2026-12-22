//! How the driver reaches the server: the local address to dial, and the connection options.

use super::guard::engine;
use crate::{Credentials, DriverError, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;
use mysql_async::{Opts, OptsBuilder, SslOpts};

/// Where to dial. Holds whatever keeps the route open for as long as the value lives.
#[derive(Debug)]
pub(crate) struct LocalRoute {
    pub host: String,
    pub port: u16,
}

/// The address `mysql_async` connects to: the server itself, or the local end of a tunnel.
///
/// This build reaches servers directly only.
pub(crate) async fn local_address(
    server: &ServerEndpoint,
    _credentials: &Credentials,
) -> Result<LocalRoute, DriverError> {
    crate::net::check(server)?;
    if server.ssh.is_some() {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "SSH tunnels are not available in this build.",
        ));
    }
    Ok(LocalRoute {
        host: server.host.clone(),
        port: server.port,
    })
}

/// Options for one connection. TLS always verifies the certificate chain and the name in
/// `server.host`, which is not the dialled address when the route is a local forward.
pub(crate) fn build_opts(
    server: &ServerEndpoint,
    credentials: &Credentials,
    route: &LocalRoute,
) -> Opts {
    let ssl = match &server.tls {
        TlsPolicy::Verify { ca_file } => {
            let mut ssl = SslOpts::default()
                .with_danger_tls_hostname_override(Some(server.host.clone()));
            if let Some(path) = ca_file {
                // A CA file replaces the public roots.
                ssl = ssl
                    .with_root_certs(vec![path.clone().into()])
                    .with_disable_built_in_roots(true);
            }
            Some(ssl)
        }
        TlsPolicy::LoopbackOnly => None,
    };
    OptsBuilder::default()
        .ip_or_hostname(route.host.clone())
        .tcp_port(route.port)
        .user(Some(server.user.clone()))
        .pass(credentials.password.as_ref().map(|p| p.expose().to_owned()))
        .db_name(Some(server.database.clone()))
        .ssl_opts(ssl)
        .prefer_socket(false)
        .stmt_cache_size(0_usize)
        .enable_cleartext_plugin(false)
        .secure_auth(true)
        .compression(None)
        .tcp_nodelay(true)
        .max_allowed_packet(Some(engine::MAX_ROW_PACKET))
        .into()
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use crate::Secret;
    use std::path::PathBuf;

    fn server(tls: TlsPolicy) -> ServerEndpoint {
        ServerEndpoint {
            host: "db.example".to_owned(),
            port: 3306,
            database: "app".to_owned(),
            schema: None,
            user: "reader".to_owned(),
            tls,
            ssh: None,
        }
    }

    fn route() -> LocalRoute {
        LocalRoute {
            host: "127.0.0.1".to_owned(),
            port: 41_000,
        }
    }

    #[test]
    fn tls_verifies_the_configured_name_not_the_dialled_address() {
        let opts = build_opts(
            &server(TlsPolicy::Verify { ca_file: None }),
            &Credentials::default(),
            &route(),
        );
        assert_eq!(opts.ip_or_hostname(), "127.0.0.1");
        assert_eq!(opts.tcp_port(), 41_000);
        let ssl = opts.ssl_opts().expect("tls is on");
        assert_eq!(ssl.tls_hostname_override(), Some("db.example"));
        assert!(!ssl.skip_domain_validation());
        assert!(!ssl.accept_invalid_certs());
        assert!(!ssl.disable_built_in_roots());
    }

    #[test]
    fn a_ca_file_replaces_the_public_roots() {
        let opts = build_opts(
            &server(TlsPolicy::Verify {
                ca_file: Some(PathBuf::from("/nonexistent/ca.pem")),
            }),
            &Credentials::default(),
            &route(),
        );
        let ssl = opts.ssl_opts().expect("tls is on");
        assert!(ssl.disable_built_in_roots());
        assert_eq!(ssl.root_certs().len(), 1);
    }

    #[test]
    fn only_loopback_servers_connect_without_tls_and_nothing_weakens_the_rest() {
        let opts = build_opts(
            &server(TlsPolicy::LoopbackOnly),
            &Credentials {
                password: Some(Secret::new("x")),
                ssh_passphrase: None,
            },
            &route(),
        );
        assert!(opts.ssl_opts().is_none());
        assert!(!opts.prefer_socket());
        assert!(opts.socket().is_none());
        assert!(opts.local_infile_handler().is_none());
        assert!(!opts.enable_cleartext_plugin());
        assert!(opts.compression().is_none());
        assert_eq!(opts.max_allowed_packet(), Some(engine::MAX_ROW_PACKET));
        assert_eq!(opts.stmt_cache_size(), 0);
    }
}
