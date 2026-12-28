//! Connecting: encryption is never optional, wrong certificates and names are refused, and no
//! error carries a secret.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod my_support;

use mirno_contracts::ErrorCode;
use mirno_drivers::{
    Credentials, Endpoint, Secret, ServerEndpoint, SessionRole, TlsPolicy, connect,
};
use my_support::*;
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

fn endpoint(database: &str, tls: TlsPolicy, host: &str, port: u16, user: &str) -> ServerEndpoint {
    ServerEndpoint {
        host: host.to_owned(),
        port,
        database: database.to_owned(),
        schema: None,
        user: user.to_owned(),
        tls,
        ssh: None,
    }
}

async fn try_connect(
    endpoint: ServerEndpoint,
    password: &str,
) -> Result<(), mirno_drivers::DriverError> {
    connect(
        &Endpoint::Mysql(endpoint),
        &Credentials {
            password: Some(Secret::new(password)),
            ssh_passphrase: None,
        },
        SessionRole::AgentReader,
    )
    .await
    .map(|_| ())
}

/// A server that speaks the MySQL handshake and offers no encryption. It records whether the
/// client sent anything after the greeting, which is where a password would travel.
async fn plain_server() -> (u16, tokio::task::JoinHandle<usize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let task = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.expect("accept");
        let mut payload = vec![10_u8];
        payload.extend_from_slice(b"8.4.0\0");
        payload.extend_from_slice(&7_u32.to_le_bytes());
        payload.extend_from_slice(b"abcdefgh");
        payload.push(0);
        // Capabilities without CLIENT_SSL (0x0800), with protocol 4.1, secure connection and
        // plugin authentication.
        payload.extend_from_slice(&0xF7FF_u16.to_le_bytes());
        payload.push(45);
        payload.extend_from_slice(&2_u16.to_le_bytes());
        payload.extend_from_slice(&0x0009_u16.to_le_bytes());
        payload.push(21);
        payload.extend_from_slice(&[0; 10]);
        payload.extend_from_slice(b"ijklmnopqrst\0");
        payload.extend_from_slice(b"caching_sha2_password\0");
        let mut packet = Vec::new();
        packet.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes()[..3]);
        packet.push(0);
        packet.extend_from_slice(&payload);
        socket.write_all(&packet).await.expect("greet");
        let mut received = Vec::new();
        let _ =
            tokio::time::timeout(Duration::from_secs(2), socket.read_to_end(&mut received)).await;
        received.len()
    });
    (port, task)
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_server_that_offers_no_encryption_is_refused_before_anything_is_sent() {
    let servers = servers();
    let (port, seen) = plain_server().await;
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            "localhost",
            port,
            "SENTINEL-USER",
        ),
        "SENTINEL-PASSWORD",
    )
    .await
    .expect_err("no fallback");
    assert_eq!(error.code, ErrorCode::ConnectionFailed, "{error:?}");
    assert!(
        error.message.contains("does not offer encryption"),
        "{}",
        error.message
    );
    assert_eq!(
        seen.await.unwrap(),
        0,
        "the client sent bytes to a server without encryption"
    );
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_certificate_from_another_authority_or_for_another_name_is_refused() {
    let servers = servers();
    let reader = servers.mysql.readers["lumen_production"].clone();
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::Verify {
                ca_file: Some(servers.other_ca_file.clone()),
            },
            &servers.mysql.host,
            servers.mysql.port,
            &reader.user,
        ),
        &reader.password,
    )
    .await
    .expect_err("wrong authority");
    assert_eq!(error.code, ErrorCode::ConnectionFailed);
    assert!(error.message.contains("not trusted"), "{}", error.message);

    // The certificate names `localhost` only.
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            "127.0.0.1",
            servers.mysql.port,
            &reader.user,
        ),
        &reader.password,
    )
    .await
    .expect_err("wrong name");
    assert_eq!(error.code, ErrorCode::ConnectionFailed);
    assert!(error.message.contains("another name"), "{}", error.message);

    // With the public roots only, the fixture authority is unknown.
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::Verify { ca_file: None },
            &servers.mysql.host,
            servers.mysql.port,
            &reader.user,
        ),
        &reader.password,
    )
    .await
    .expect_err("public roots only");
    assert!(error.message.contains("not trusted"), "{}", error.message);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn loopback_without_encryption_is_refused_by_a_server_that_requires_it() {
    let servers = servers();
    let reader = servers.mysql.readers["lumen_production"].clone();
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::LoopbackOnly,
            &servers.mysql.host,
            servers.mysql.port,
            &reader.user,
        ),
        &reader.password,
    )
    .await
    .expect_err("the account requires SSL");
    assert_eq!(error.code, ErrorCode::ConnectionFailed, "{error:?}");
    // And a host that is not on this machine may not skip encryption at all.
    let error = try_connect(
        endpoint("app", TlsPolicy::LoopbackOnly, "db.example.com", 3306, "u"),
        "p",
    )
    .await
    .expect_err("remote without TLS");
    assert!(error.message.contains("Turn on TLS"), "{}", error.message);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn no_error_carries_a_user_a_password_a_host_or_a_database() {
    let servers = servers();
    let sentinels = [
        "SENTINEL-USER",
        "SENTINEL-PASSWORD",
        "sentinel-db",
        "sentinel.example",
    ];
    let attempts = [
        endpoint(
            "sentinel-db",
            TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            "localhost",
            servers.mysql.port,
            "SENTINEL-USER",
        ),
        endpoint(
            "lumen_production",
            TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            "sentinel.example",
            servers.mysql.port,
            "SENTINEL-USER",
        ),
        endpoint(
            "sentinel-db",
            TlsPolicy::LoopbackOnly,
            "localhost",
            servers.mysql.port,
            "SENTINEL-USER",
        ),
        endpoint(
            "mysql",
            TlsPolicy::LoopbackOnly,
            "localhost",
            servers.mysql.port,
            "SENTINEL-USER",
        ),
    ];
    for attempt in attempts {
        let error = try_connect(attempt.clone(), "SENTINEL-PASSWORD")
            .await
            .expect_err("rejected");
        for text in [format!("{error:?}"), error.message.clone()] {
            for sentinel in sentinels {
                assert!(
                    !text.to_lowercase().contains(&sentinel.to_lowercase()),
                    "{sentinel} appears in {text}"
                );
            }
        }
        // The endpoint and the credentials print without the secret either.
        let debug = format!(
            "{attempt:?} {:?}",
            Credentials {
                password: Some(Secret::new("SENTINEL-PASSWORD")),
                ssh_passphrase: None
            }
        );
        assert!(!debug.contains("SENTINEL-PASSWORD"));
    }
    // A wrong password on the real server says so in plain words.
    let reader = servers.mysql.readers["lumen_production"].clone();
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            &servers.mysql.host,
            servers.mysql.port,
            &reader.user,
        ),
        "SENTINEL-PASSWORD",
    )
    .await
    .expect_err("wrong password");
    assert_eq!(error.code, ErrorCode::ConnectionFailed);
    assert!(!error.message.contains(&reader.user));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_closed_port_is_a_clean_error() {
    let servers = servers();
    let error = try_connect(
        endpoint(
            "lumen_production",
            TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            "localhost",
            1,
            "u",
        ),
        "p",
    )
    .await
    .expect_err("closed port");
    assert_eq!(error.code, ErrorCode::ConnectionFailed, "{error:?}");
}
