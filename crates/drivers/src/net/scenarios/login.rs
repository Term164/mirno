use super::{Fixture, key_file, quick};
use crate::{
    Credentials, DriverError, Secret,
    net::{
        ssh::open_tunnel_with,
        testkit::keys::{self, Kind},
    },
};
use std::{path::Path, sync::atomic::Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn login(
    fixture: &Fixture,
    key: &Path,
    passphrase: Option<&str>,
) -> Result<Vec<u8>, DriverError> {
    let mut server = fixture.endpoint(&fixture.pin(0));
    if let Some(tunnel) = server.ssh.as_mut() {
        tunnel.auth = key_file(key);
    }
    let tunnel = server.ssh.clone().expect("a tunnel");
    let credentials = Credentials {
        password: None,
        ssh_passphrase: passphrase.map(Secret::new),
    };
    let mut stream = open_tunnel_with(&server, &tunnel, &credentials, &quick()).await?;
    stream.write_all(b"ping").await.expect("writable");
    let mut back = [0u8; 4];
    stream.read_exact(&mut back).await.expect("echoed");
    Ok(back.to_vec())
}

/// A server that accepts the given key kind, and the key file as `ssh-keygen` wrote it.
async fn with_user_key(
    kind: Kind,
    passphrase: &str,
    format: Option<&str>,
) -> (Fixture, std::path::PathBuf) {
    let fixture = Fixture::start_with(&[Kind::Ed25519], kind, None).await;
    // Replace the user's key by the variant under test, and authorise its public half.
    let path = match format {
        Some(_) => keys::generate_pkcs8(fixture.dir.path(), "variant", kind, passphrase),
        None => keys::generate(fixture.dir.path(), "variant", kind, passphrase, None),
    };
    let public = keys::private(&path, Some(passphrase).filter(|text| !text.is_empty()))
        .public_key()
        .clone();
    fixture.server.authorize(public);
    (fixture, path)
}

#[tokio::test]
async fn keys_of_every_supported_type_log_in() {
    for kind in [Kind::Ed25519, Kind::Ecdsa, Kind::Rsa] {
        let (fixture, path) = with_user_key(kind, "", None).await;
        assert_eq!(
            login(&fixture, &path, None).await.expect("accepted"),
            b"ping"
        );
    }
}

#[tokio::test]
async fn rsa_keys_sign_with_sha2_and_never_with_sha1() {
    let (fixture, path) = with_user_key(Kind::Rsa, "", None).await;
    login(&fixture, &path, None).await.expect("accepted");
    let algorithms = fixture.server.stats.algorithms();
    assert!(!algorithms.is_empty());
    for algorithm in algorithms {
        assert!(
            algorithm == "rsa-sha2-512" || algorithm == "rsa-sha2-256",
            "{algorithm}"
        );
    }
}

#[tokio::test]
async fn pkcs8_keys_log_in_too() {
    for kind in [Kind::Rsa, Kind::Ecdsa, Kind::Ed25519] {
        let (fixture, path) = with_user_key(kind, "", Some("PKCS8")).await;
        let text = std::fs::read_to_string(&path).expect("readable");
        assert!(text.contains("BEGIN PRIVATE KEY"), "{text}");
        assert_eq!(
            login(&fixture, &path, None)
                .await
                .unwrap_or_else(|e| panic!("{kind:?}: {e}")),
            b"ping"
        );
    }
}

#[tokio::test]
async fn a_key_with_a_passphrase_needs_it_and_rejects_a_wrong_one() {
    for (kind, format) in [
        (Kind::Ed25519, None),
        (Kind::Rsa, None),
        (Kind::Rsa, Some("PKCS8")),
        (Kind::Ecdsa, Some("PKCS8")),
        (Kind::Ed25519, Some("PKCS8")),
    ] {
        let (fixture, path) = with_user_key(kind, "correct horse", format).await;
        assert_eq!(
            login(&fixture, &path, Some("correct horse"))
                .await
                .unwrap_or_else(|e| panic!("{kind:?} {format:?}: {e}")),
            b"ping",
            "{kind:?} {format:?}"
        );
        let missing = login(&fixture, &path, None).await.expect_err("needed");
        assert!(
            missing.message.contains("passphrase"),
            "{}",
            missing.message
        );
        assert!(missing.message.contains("protected"), "{}", missing.message);
        let wrong = login(&fixture, &path, Some("wrong"))
            .await
            .expect_err("wrong");
        assert!(wrong.message.contains("wrong"), "{}", wrong.message);
        assert!(!wrong.message.contains("correct horse"));
        assert!(!wrong.message.contains("wrong\""));
    }
}

#[tokio::test]
async fn a_passphrase_for_a_key_that_has_none_is_ignored() {
    let (fixture, path) = with_user_key(Kind::Ed25519, "", None).await;
    assert_eq!(
        login(&fixture, &path, Some("unneeded"))
            .await
            .expect("accepted"),
        b"ping"
    );
}

#[tokio::test]
async fn a_key_the_server_does_not_know_is_a_refused_login() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let stranger = keys::generate(fixture.dir.path(), "stranger", Kind::Ed25519, "", None);
    let error = login(&fixture, &stranger, None).await.expect_err("refused");
    assert!(
        error.message.contains("refused the login"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn another_user_name_is_a_refused_login() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let server = fixture.endpoint(&fixture.pin(0));
    let mut ssh = server.ssh.clone().expect("a tunnel");
    ssh.user = "somebody-else".to_owned();
    let error = open_tunnel_with(&server, &ssh, &Credentials::default(), &quick())
        .await
        .expect_err("refused");
    assert!(
        error.message.contains("refused the login"),
        "{}",
        error.message
    );
    assert!(!error.message.contains("somebody-else"));
}

#[tokio::test]
async fn a_key_file_that_cannot_be_used_is_described_without_its_path() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let missing = fixture.dir.path().join("no-such-key");
    let garbage = fixture.dir.path().join("garbage");
    let huge = fixture.dir.path().join("huge");
    let public_only = fixture.dir.path().join("user.pub");
    std::fs::write(
        &garbage,
        "-----BEGIN OPENSSH PRIVATE KEY-----\nnope\n-----END OPENSSH PRIVATE KEY-----\n",
    )
    .expect("writable");
    std::fs::write(&huge, vec![b'a'; 100 * 1024]).expect("writable");
    let cases = [
        (missing, "could not be read"),
        (garbage, "not a private key"),
        (huge, "not a private key"),
        (public_only, "not a private key"),
    ];
    for (path, words) in cases {
        let error = login(&fixture, &path, None).await.expect_err("unusable");
        assert!(error.message.contains(words), "{}", error.message);
        assert!(
            !error
                .message
                .contains(fixture.dir.path().to_str().expect("text"))
        );
    }
    assert_eq!(
        fixture.server.stats.connections.load(Ordering::SeqCst),
        4,
        "the key is read after the host key is checked, and before any login"
    );
    assert_eq!(fixture.server.stats.login_requests(), 0);
}

#[tokio::test]
async fn only_public_keys_are_ever_offered_and_no_session_is_opened() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    login(&fixture, &fixture.user_key, None)
        .await
        .expect("accepted");
    // The server offers passwords and sessions, and would record a request for either.
    assert_eq!(fixture.server.stats.passwords.load(Ordering::SeqCst), 0);
    assert_eq!(fixture.server.stats.sessions.load(Ordering::SeqCst), 0);
}

#[test]
fn credentials_for_a_login_are_never_printed() {
    let credentials = Credentials {
        password: Some(Secret::new("SENTINEL-PASSWORD")),
        ssh_passphrase: Some(Secret::new("SENTINEL-PASSPHRASE")),
    };
    assert!(!format!("{credentials:?}").contains("SENTINEL"));
}

#[tokio::test]
async fn an_encryption_that_mirno_cannot_read_is_not_called_a_wrong_passphrase() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let old = keys::generate(
        fixture.dir.path(),
        "old",
        Kind::Ecdsa,
        "correct horse",
        Some("PEM"),
    );
    for passphrase in [None, Some("correct horse")] {
        let error = login(&fixture, &old, passphrase).await.expect_err("old");
        assert!(
            error.message.contains("cannot read"),
            "{passphrase:?}: {}",
            error.message
        );
    }
    // The one old way that can be read still asks for its passphrase.
    let rsa = keys::generate(
        fixture.dir.path(),
        "rsa",
        Kind::Rsa,
        "correct horse",
        Some("PEM"),
    );
    let wrong = login(&fixture, &rsa, Some("wrong"))
        .await
        .expect_err("wrong");
    assert!(wrong.message.contains("wrong"), "{}", wrong.message);
}
