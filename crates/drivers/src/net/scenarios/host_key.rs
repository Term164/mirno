use super::{Fixture, USER, quick};
use crate::{
    Credentials, DriverError,
    net::{
        ssh::{open_tunnel_with, probe_with},
        testkit::{
            keys::{self, Kind},
            ssh_server::{Spec, SshServer},
        },
    },
};
use mirno_contracts::ErrorCode;
use std::sync::atomic::Ordering;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ALL: [Kind; 3] = [Kind::Ed25519, Kind::Ecdsa, Kind::Rsa];

async fn echo_through(fixture: &Fixture, pin: &str) -> Result<Vec<u8>, DriverError> {
    let server = fixture.endpoint(pin);
    let tunnel = server.ssh.clone().expect("a tunnel");
    let mut stream = open_tunnel_with(&server, &tunnel, &Credentials::default(), &quick()).await?;
    stream.write_all(b"ping").await.expect("writable");
    let mut back = [0u8; 4];
    stream.read_exact(&mut back).await.expect("echoed");
    Ok(back.to_vec())
}

#[tokio::test]
async fn the_probe_reads_the_key_and_leaves_without_logging_in() {
    let fixture = Fixture::start(&ALL).await;
    let key = probe_with("127.0.0.1", fixture.server.port, None, &quick())
        .await
        .expect("a key");
    assert_eq!(key.algorithm, "ssh-ed25519");
    assert_eq!(key.fingerprint, fixture.pin(0));
    assert_eq!(fixture.server.stats.login_requests(), 0);
    assert_eq!(fixture.server.stats.connections.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_fingerprint_is_the_one_openssh_prints() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let by_tool = keys::fingerprint_by_tool(&fixture.dir.path().join("host0.pub"));
    let key = probe_with("127.0.0.1", fixture.server.port, None, &quick())
        .await
        .expect("a key");
    assert_eq!(key.fingerprint, by_tool);
}

#[tokio::test]
async fn the_key_the_probe_shows_is_the_key_the_connection_accepts() {
    // A server with all three key types must not look changed because another algorithm was
    // negotiated the second time.
    let fixture = Fixture::start(&ALL).await;
    let shown = probe_with("127.0.0.1", fixture.server.port, None, &quick())
        .await
        .expect("a key");
    let connections = fixture.server.stats.connections.load(Ordering::SeqCst);
    assert_eq!(
        echo_through(&fixture, &shown.fingerprint)
            .await
            .expect("pinned"),
        b"ping"
    );
    assert_eq!(
        fixture.server.stats.connections.load(Ordering::SeqCst),
        connections + 1,
        "one connection, no retry with another key type"
    );
}

#[tokio::test]
async fn a_server_with_only_an_rsa_key_is_probed_and_pinned() {
    let fixture = Fixture::start(&[Kind::Rsa]).await;
    let shown = probe_with("127.0.0.1", fixture.server.port, None, &quick())
        .await
        .expect("a key");
    assert_eq!(shown.algorithm, "ssh-rsa");
    assert_eq!(
        echo_through(&fixture, &shown.fingerprint)
            .await
            .expect("pinned"),
        b"ping"
    );
}

#[tokio::test]
async fn a_pin_taken_from_any_of_the_hosts_keys_matches() {
    let fixture = Fixture::start(&ALL).await;
    for index in 0..3 {
        let pin = fixture.pin(index);
        assert_eq!(
            echo_through(&fixture, &pin).await.expect("one of its keys"),
            b"ping"
        );
    }
}

#[tokio::test]
async fn another_key_ends_the_connection_before_any_login() {
    let fixture = Fixture::start(&ALL).await;
    let other = Fixture::start(&[Kind::Ed25519]).await;
    let server = fixture.endpoint(&other.pin(0));
    let tunnel = server.ssh.clone().expect("a tunnel");
    let error = open_tunnel_with(&server, &tunnel, &Credentials::default(), &quick())
        .await
        .expect_err("a different key");
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert!(error.message.contains("host key"), "{}", error.message);
    assert_eq!(
        fixture.server.stats.login_requests(),
        0,
        "nothing was sent to a host whose key is not the pin"
    );
    assert_eq!(fixture.server.stats.sessions.load(Ordering::SeqCst), 0);
    assert!(
        fixture
            .server
            .stats
            .forwards
            .lock()
            .expect("lock")
            .is_empty()
    );
}

#[tokio::test]
async fn a_pin_that_is_empty_or_malformed_is_refused_before_connecting() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let good = fixture.pin(0);
    let bad = [
        String::new(),
        " ".to_owned(),
        "SHA256:".to_owned(),
        good.trim_start_matches("SHA256:").to_owned(),
        format!("{good} "),
        good.to_lowercase(),
        "ssh-ed25519 AAAA".to_owned(),
    ];
    for pin in bad {
        let server = fixture.endpoint(&pin);
        let tunnel = server.ssh.clone().expect("a tunnel");
        let error = open_tunnel_with(&server, &tunnel, &Credentials::default(), &quick())
            .await
            .expect_err("no trust on first use");
        assert!(
            error.message.contains("pinned"),
            "{pin:?}: {}",
            error.message
        );
        assert_ne!(error.code, ErrorCode::IdentityMismatch);
    }
    assert_eq!(fixture.server.stats.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_pin_that_is_one_character_off_is_a_changed_key() {
    let fixture = Fixture::start(&ALL).await;
    let mut pin = fixture.pin(0).into_bytes();
    let middle = pin.len() / 2;
    pin[middle] = if pin[middle] == b'A' { b'B' } else { b'A' };
    let server = fixture.endpoint(&String::from_utf8(pin).expect("text"));
    let tunnel = server.ssh.clone().expect("a tunnel");
    let error = open_tunnel_with(&server, &tunnel, &Credentials::default(), &quick())
        .await
        .expect_err("not the pin");
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert_eq!(fixture.server.stats.login_requests(), 0);
}

#[tokio::test]
async fn a_host_that_hangs_up_while_its_other_keys_are_asked_for_is_not_called_changed() {
    let fixture = Fixture::start(&ALL).await;
    let host_keys = (0..ALL.len())
        .map(|index| keys::private(&fixture.dir.path().join(format!("host{index}")), None))
        .collect();
    let busy = SshServer::start(Spec {
        host_keys,
        authorized: vec![fixture.user_public.clone()],
        user: USER.to_owned(),
        serve_only: Some(1),
        ..Spec::default()
    })
    .await;
    // The pin is the last of its keys, so the first connection cannot settle it.
    let mut server = fixture.endpoint(&fixture.pin(2));
    if let Some(ssh) = server.ssh.as_mut() {
        ssh.port = busy.port;
    }
    let tunnel = server.ssh.clone().expect("a tunnel");
    let error = open_tunnel_with(&server, &tunnel, &Credentials::default(), &quick())
        .await
        .expect_err("hung up");
    assert_eq!(error.code, ErrorCode::Disconnected, "{}", error.message);
    assert!(error.message.contains("SSH host"), "{}", error.message);
}

#[tokio::test]
async fn the_probe_finds_the_pinned_key_behind_the_one_a_host_prefers() {
    let fixture = Fixture::start(&ALL).await;
    for index in 0..ALL.len() {
        let pin = fixture.pin(index);
        let key = probe_with("127.0.0.1", fixture.server.port, Some(&pin), &quick())
            .await
            .expect("a key");
        assert_eq!(key.fingerprint, pin);
    }
    let other = Fixture::start(&[Kind::Ed25519]).await;
    let key = probe_with(
        "127.0.0.1",
        fixture.server.port,
        Some(&other.pin(0)),
        &quick(),
    )
    .await
    .expect("a key");
    assert_eq!(key.fingerprint, fixture.pin(0), "the key to show a person");
    assert_eq!(fixture.server.stats.login_requests(), 0);
}
