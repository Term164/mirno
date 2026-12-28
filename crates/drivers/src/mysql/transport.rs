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
    use crate::{
        DriverError, Secret,
        mysql::fake_server::{
            FULL_AUTHENTICATION, OK, answer_login, listener, next, send, serve, switch_to,
        },
    };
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

    fn fake(tls: TlsPolicy, port: u16) -> (ServerEndpoint, Credentials) {
        let mut server = server(tls);
        "127.0.0.1".clone_into(&mut server.host);
        server.port = port;
        let credentials = Credentials {
            password: Some(Secret::new("SENTINEL-PASSWORD")),
            ssh_passphrase: None,
        };
        (server, credentials)
    }

    /// Answers a login by asking for the password itself. Returns what the client sent to that.
    async fn answer_to_full_authentication(tls: TlsPolicy) -> (DriverError, Option<Vec<u8>>) {
        let (listener, port) = listener().await;
        let (server, credentials) = fake(tls, port);
        let speaks = async {
            let mut client = answer_login(&listener, FULL_AUTHENTICATION).await;
            next(&mut client).await
        };
        let (answer, opened) = tokio::join!(speaks, crate::mysql::open(&server, &credentials));
        (opened.expect_err("no login"), answer)
    }

    #[tokio::test]
    async fn unencrypted_the_password_is_not_given_to_a_key_from_the_network() {
        let (error, answer) = answer_to_full_authentication(TlsPolicy::Unencrypted).await;
        assert_eq!(answer, None, "the key was asked for");
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(
            error.message.contains("did not send it"),
            "{}",
            error.message
        );
        // On this machine nobody is in between, and the library does ask. That shows the server
        // above gets as far as the question.
        let (_, answer) = answer_to_full_authentication(TlsPolicy::LoopbackOnly).await;
        assert_eq!(answer, Some(vec![2]));
    }

    #[tokio::test]
    async fn a_login_method_the_library_lacks_is_a_refusal_and_no_crash() {
        for method in ["client_ed25519", "parsec", "something_else"] {
            let (listener, port) = listener().await;
            let (server, credentials) = fake(TlsPolicy::LoopbackOnly, port);
            let speaks = async {
                let mut client = answer_login(&listener, &switch_to(method)).await;
                // Parsec begins with an empty packet and sends its salt after that.
                if next(&mut client).await.is_some() {
                    send(&mut client, 4, &[b"P\0".as_slice(), &[7; 18]].concat()).await;
                    let _ = next(&mut client).await;
                }
            };
            let (opened, ()) = tokio::join!(crate::mysql::open(&server, &credentials), speaks);
            let error = opened.expect_err("no login");
            assert_eq!(error.category, crate::FailureCategory::Login, "{method}");
            assert!(
                error.message.contains("login method"),
                "{method}: {}",
                error.message
            );
        }
    }

    #[tokio::test]
    async fn the_second_connection_tells_the_same_reason() {
        // The server forgot the login between the two.
        let (listener, port) = listener().await;
        let (server, credentials) = fake(TlsPolicy::Unencrypted, port);
        let speaks = async {
            let mut first = answer_login(&listener, OK).await;
            let second = async {
                let mut client = answer_login(&listener, FULL_AUTHENTICATION).await;
                next(&mut client).await
            };
            tokio::join!(serve(&mut first, None), second).1
        };
        let connecting = crate::mysql::connect(&server, &credentials, crate::SessionRole::Console);
        let (answer, connected) = tokio::join!(speaks, connecting);
        assert_eq!(answer, None);
        let error = connected.err().expect("refused");
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(
            error.message.contains("second connection"),
            "{}",
            error.message
        );
        assert!(
            error.message.contains("did not send it"),
            "{}",
            error.message
        );
    }

    #[tokio::test]
    async fn an_exposed_address_that_is_silent_leaves_time_for_the_next() {
        let (_silent, silent_port) = listener().await;
        let (listener, port) = listener().await;
        let (server, credentials) = fake(TlsPolicy::Unencrypted, port);
        let addresses = crate::net::ExposedAddresses::of(
            [silent_port, port]
                .map(|port| SocketAddr::from(([127, 0, 0, 1], port)))
                .to_vec(),
        );
        let speaks = async {
            let mut client = answer_login(&listener, OK).await;
            serve(&mut client, None).await;
        };
        tokio::select! {
            reached = crate::mysql::reach_exposed(&server, &credentials, &addresses) => {
                assert!(reached.is_ok(), "{:?}", reached.err());
            }
            () = speaks => panic!("the client left"),
        }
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
