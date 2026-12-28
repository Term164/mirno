//! How the driver reaches the server: the local address to dial, and the connection options.

use super::engine;
use crate::{Credentials, ServerEndpoint, TlsPolicy, net::LocalRoute};
use mysql_async::{Opts, OptsBuilder, SslOpts};
use std::net::SocketAddr;

/// Options for a connection to one address of the route. TLS always verifies the certificate chain and `route.server_name`,
/// which is not the dialled address when the route is a local forward.
pub(crate) fn build_opts(
    server: &ServerEndpoint,
    credentials: &Credentials,
    route: &LocalRoute,
    address: SocketAddr,
) -> Opts {
    let ssl = match &server.tls {
        TlsPolicy::Verify { ca_file } => {
            let mut ssl = SslOpts::default()
                .with_danger_tls_hostname_override(Some(route.server_name.clone()));
            if let Some(path) = ca_file {
                // A CA file replaces the public roots.
                ssl = ssl
                    .with_root_certs(vec![path.clone().into()])
                    .with_disable_built_in_roots(true);
            }
            Some(ssl)
        }
        TlsPolicy::LoopbackOnly | TlsPolicy::Unencrypted => None,
    };
    OptsBuilder::default()
        .ip_or_hostname(address.ip().to_string())
        .tcp_port(address.port())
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
    use crate::{DriverError, Secret};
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

    async fn opts(server: &ServerEndpoint, credentials: &Credentials) -> Opts {
        let mut direct = self::server(TlsPolicy::Verify { ca_file: None });
        "[::1]".clone_into(&mut direct.host);
        let mut route = crate::net::local_address(&direct, &Credentials::default())
            .await
            .expect("direct route");
        server.host.clone_into(&mut route.server_name);
        build_opts(server, credentials, &route, route.addresses[0])
    }

    #[tokio::test]
    async fn tls_verifies_the_configured_name_not_the_dialled_address() {
        let opts = opts(
            &server(TlsPolicy::Verify { ca_file: None }),
            &Credentials::default(),
        )
        .await;
        assert_eq!(opts.ip_or_hostname(), "::1");
        assert_eq!(opts.tcp_port(), 3306);
        let ssl = opts.ssl_opts().expect("tls is on");
        assert_eq!(ssl.tls_hostname_override(), Some("db.example"));
        assert!(!ssl.skip_domain_validation());
        assert!(!ssl.accept_invalid_certs());
        assert!(!ssl.disable_built_in_roots());
    }

    #[tokio::test]
    async fn a_ca_file_replaces_the_public_roots() {
        let opts = opts(
            &server(TlsPolicy::Verify {
                ca_file: Some(PathBuf::from("/nonexistent/ca.pem")),
            }),
            &Credentials::default(),
        )
        .await;
        let ssl = opts.ssl_opts().expect("tls is on");
        assert!(ssl.disable_built_in_roots());
        assert_eq!(ssl.root_certs().len(), 1);
    }

    #[tokio::test]
    async fn without_tls_nothing_else_is_weakened() {
        let opts = opts(
            &server(TlsPolicy::LoopbackOnly),
            &Credentials {
                password: Some(Secret::new("x")),
                ssh_passphrase: None,
            },
        )
        .await;
        assert!(opts.ssl_opts().is_none());
        assert!(!opts.prefer_socket());
        assert!(opts.socket().is_none());
        assert!(opts.local_infile_handler().is_none());
        assert!(!opts.enable_cleartext_plugin());
        assert!(opts.compression().is_none());
        assert_eq!(opts.max_allowed_packet(), Some(engine::MAX_ROW_PACKET));
        assert_eq!(opts.stmt_cache_size(), 0);
    }

    /// The first packet of a MySQL 8.4 server without TLS.
    fn greeting() -> Vec<u8> {
        const CAPABILITIES: u32 = 0x1 | 0x8 | 0x200 | 0x2000 | 0x8000 | 0x8_0000;
        let [a, b, c, d] = CAPABILITIES.to_le_bytes();
        [
            &b"\x0a8.4.0\0"[..],
            &[1, 0, 0, 0],
            b"abcdefgh\0",
            &[a, b, 0xff, 2, 0, c, d, 21],
            &[0; 10],
            b"ijklmnopqrst\0",
            b"caching_sha2_password\0",
        ]
        .concat()
    }

    /// Answers a login by asking for the password itself. Returns what the client sent to that.
    async fn answer_to_full_authentication(tls: TlsPolicy) -> (DriverError, Vec<u8>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (listener, port) = listener().await;
        let mut server = server(tls);
        "127.0.0.1".clone_into(&mut server.host);
        server.port = port;
        let credentials = Credentials {
            password: Some(Secret::new("SENTINEL-PASSWORD")),
            ssh_passphrase: None,
        };
        let packet = |sequence: u8, payload: &[u8]| {
            let length = u32::try_from(payload.len()).expect("short").to_le_bytes();
            [&length[..3], &[sequence], payload].concat()
        };
        let speaks = async {
            let (mut client, _) = listener.accept().await.expect("a client");
            client
                .write_all(&packet(0, &greeting()))
                .await
                .expect("sent");
            let mut header = [0; 4];
            client.read_exact(&mut header).await.expect("a login");
            let length = usize::from(header[0]) | usize::from(header[1]) << 8;
            let mut login = vec![0; length];
            client.read_exact(&mut login).await.expect("a login");
            client.write_all(&packet(2, &[1, 4])).await.expect("sent");
            let mut answer = vec![0; 64];
            let read = client.read(&mut answer).await.unwrap_or(0);
            answer.truncate(read);
            answer
        };
        let (answer, opened) = tokio::join!(speaks, crate::mysql::open(&server, &credentials));
        (opened.expect_err("no login"), answer)
    }

    #[tokio::test]
    async fn unencrypted_the_password_is_not_given_to_a_key_from_the_network() {
        let (error, answer) = answer_to_full_authentication(TlsPolicy::Unencrypted).await;
        assert!(!answer.contains(&2), "the key was asked for: {answer:?}");
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(
            error.message.contains("did not send it"),
            "{}",
            error.message
        );
        // On this machine nobody is in between, and the library does ask. That shows the server
        // above gets as far as the question.
        let (_, answer) = answer_to_full_authentication(TlsPolicy::LoopbackOnly).await;
        assert_eq!(answer, [1, 0, 0, 3, 2]);
    }

    /// A server that takes a connection and says nothing useful.
    async fn listener() -> (tokio::net::TcpListener, u16) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("a port");
        let port = listener.local_addr().expect("an address").port();
        (listener, port)
    }

    #[tokio::test]
    async fn every_address_of_localhost_is_tried() {
        // The name can stand for `::1` first, and many servers listen on 127.0.0.1 alone.
        let (listener, port) = listener().await;
        let mut server = server(TlsPolicy::LoopbackOnly);
        "localhost".clone_into(&mut server.host);
        server.port = port;
        let credentials = Credentials::default();
        let (reached, _) = tokio::join!(
            async {
                let taken =
                    tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept());
                taken.await.is_ok()
            },
            crate::mysql::open(&server, &credentials)
        );
        assert!(reached, "the server on 127.0.0.1 was never asked");
    }

    #[tokio::test]
    async fn a_certificate_file_that_cannot_be_used_is_named_before_anything_is_sent() {
        let dir = tempfile::tempdir().expect("a temp dir");
        let empty = dir.path().join("empty.pem");
        std::fs::write(&empty, "no certificate").expect("writable");
        for (path, words) in [
            (dir.path().join("missing.pem"), "could not be read"),
            (empty, "no usable certificate"),
        ] {
            let mut server = server(TlsPolicy::Verify {
                ca_file: Some(path),
            });
            "127.0.0.1".clone_into(&mut server.host);
            let error = crate::mysql::open(&server, &Credentials::default())
                .await
                .expect_err("unusable");
            assert!(error.message.contains(words), "{}", error.message);
        }
    }
}
