//! The shared PostgreSQL server, which speaks TLS only after a request in plain text. Needs the
//! servers described by `MIRNO_SERVERS`, which are started outside the tests.

use super::{Fixture, endpoint, open_stream, quick, tunnel};
use crate::{
    Credentials, DriverError, ServerEndpoint, SshAuth, TlsPolicy,
    net::{
        ssh::open_tunnel_with,
        stream::BoxedStream,
        testkit::{
            keys::Kind,
            ssh_server::{Spec, SshServer},
        },
        tls::{server_name, tls_config},
        tls_failure,
    },
};
use mirno_fixtures::Servers;
use std::path::Path;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::TlsConnector;

/// What a client sends first to ask a PostgreSQL server for TLS.
const SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xD2, 0x16, 0x2F];

fn servers() -> Servers {
    Servers::from_env().expect("MIRNO_SERVERS names the running servers")
}

fn postgres(servers: &Servers, ca_file: &Path) -> ServerEndpoint {
    let mut server = endpoint(&servers.postgres.host, servers.postgres.port, None);
    server.tls = TlsPolicy::Verify {
        ca_file: Some(ca_file.to_owned()),
    };
    server
}

/// The handshake a PostgreSQL driver performs: ask, hear `S`, then TLS. Returns the protocol
/// version negotiated.
async fn negotiate(
    server: &ServerEndpoint,
    mut stream: BoxedStream,
) -> Result<String, DriverError> {
    stream.write_all(&SSL_REQUEST).await.expect("writable");
    let mut answer = [0u8; 1];
    stream.read_exact(&mut answer).await.expect("an answer");
    assert_eq!(answer[0], b'S', "the server agrees to TLS");
    let config = tls_config(server)?.expect("a policy that verifies");
    let tls = TlsConnector::from(config)
        .connect(server_name(server)?, stream)
        .await
        .map_err(|error| tls_failure(&error).expect("a TLS error"))?;
    Ok(format!(
        "{:?}",
        tls.get_ref().1.protocol_version().expect("negotiated")
    ))
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_accepts_the_right_authority_and_refuses_another_directly() {
    let servers = servers();
    let server = postgres(&servers, &servers.ca_file);
    let stream = open_stream(&server, &Credentials::default())
        .await
        .expect("a stream");
    let version = negotiate(&server, stream).await.expect("trusted");
    assert!(version.starts_with("TLSv1_"), "{version}");

    let wrong = postgres(&servers, &servers.other_ca_file);
    let stream = open_stream(&wrong, &Credentials::default())
        .await
        .expect("a stream");
    let error = negotiate(&wrong, stream).await.expect_err("not trusted");
    assert!(error.message.contains("not trusted"), "{}", error.message);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn postgres_behind_an_ssh_tunnel_keeps_its_own_certificate_name() {
    let servers = servers();
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let ssh = SshServer::start(Spec {
        host_keys: vec![crate::net::testkit::keys::private(
            &fixture.dir.path().join("host0"),
            None,
        )],
        authorized: vec![fixture.user_public.clone()],
        user: super::USER.to_owned(),
        allowed_ports: vec![servers.postgres.port],
        ..Spec::default()
    })
    .await;
    let auth = SshAuth::KeyFile {
        path: fixture.user_key.clone(),
    };
    let through = |ca: &Path| {
        let mut server = postgres(&servers, ca);
        server.ssh = Some(tunnel(ssh.port, &fixture.pin(0), auth.clone()));
        server
    };

    let server = through(&servers.ca_file);
    let ssh_tunnel = server.ssh.clone().expect("a tunnel");
    let stream = open_tunnel_with(&server, &ssh_tunnel, &Credentials::default(), &quick())
        .await
        .expect("a tunnel");
    let version = negotiate(&server, Box::new(stream)).await.expect("trusted");
    assert!(version.starts_with("TLSv1_"), "{version}");
    // The certificate was checked for the configured name, although the SSH host was asked for the
    // address that `localhost` stands for.
    assert_eq!(servers.postgres.host, "localhost");
    let forwards = ssh.stats.forwards.lock().expect("lock").clone();
    assert_eq!(
        forwards,
        vec![("127.0.0.1".to_owned(), u32::from(servers.postgres.port))]
    );

    let wrong = through(&servers.other_ca_file);
    let ssh_tunnel = wrong.ssh.clone().expect("a tunnel");
    let stream = open_tunnel_with(&wrong, &ssh_tunnel, &Credentials::default(), &quick())
        .await
        .expect("a tunnel");
    let error = negotiate(&wrong, Box::new(stream))
        .await
        .expect_err("not trusted");
    assert!(error.message.contains("not trusted"), "{}", error.message);
}
