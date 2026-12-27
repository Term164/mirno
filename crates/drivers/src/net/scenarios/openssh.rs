//! The same transport against a real OpenSSH server, to catch what a second implementation of
//! the protocol would hide.

use super::{endpoint, key_file, quick, tunnel};
use crate::{
    Credentials, SshAuth,
    net::{
        ssh::{AgentSocket, open_tunnel_with, probe_with},
        testkit::{
            agent::Agent,
            keys::{self, Kind},
            ssh_server::EchoServer,
            sshd::Sshd,
        },
    },
};
use mirno_contracts::ErrorCode;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn echo(
    sshd: &Sshd,
    echo_port: u16,
    pin: &str,
    auth: SshAuth,
    agent: Option<&Agent>,
) -> Result<Vec<u8>, crate::DriverError> {
    let mut ssh = tunnel(sshd.port, pin, auth);
    ssh.user = sshd.user.clone();
    let server = endpoint("127.0.0.1", echo_port, Some(ssh.clone()));
    let mut settings = quick();
    settings.handshake = std::time::Duration::from_secs(10);
    settings.auth = std::time::Duration::from_secs(10);
    if let Some(agent) = agent {
        settings.agent = AgentSocket::at(&agent.socket);
    }
    let mut stream = open_tunnel_with(&server, &ssh, &Credentials::default(), &settings).await?;
    stream.write_all(b"openssh").await.expect("writable");
    let mut back = [0u8; 7];
    stream.read_exact(&mut back).await.expect("echoed");
    Ok(back.to_vec())
}

#[tokio::test]
#[ignore = "needs OpenSSH's sshd"]
async fn openssh_shows_the_key_we_pin_and_forwards_with_a_key_file() {
    if !Sshd::installed() {
        eprintln!("skipped: OpenSSH's sshd is not installed");
        return;
    }
    let echo_server = EchoServer::start().await;
    let sshd = Sshd::start(echo_server.address.port()).await;

    // The probe and the tool agree on the fingerprint of the key OpenSSH prefers.
    let shown = probe_with("127.0.0.1", sshd.port, None, &quick())
        .await
        .expect("a key");
    let by_tool = keys::fingerprint_by_tool(&sshd.dir.path().join("host0.pub"));
    assert_eq!(shown.algorithm, "ssh-ed25519");
    assert_eq!(shown.fingerprint, by_tool);

    let auth = key_file(&sshd.user_key);
    // The shown key, and the pin from each of the other host keys, all connect.
    for pin in [
        shown.fingerprint.clone(),
        keys::fingerprint_by_tool(&sshd.dir.path().join("host1.pub")),
        keys::fingerprint_by_tool(&sshd.dir.path().join("host2.pub")),
    ] {
        let back = echo(&sshd, echo_server.address.port(), &pin, auth.clone(), None)
            .await
            .expect("forwarded");
        assert_eq!(back, b"openssh");
    }

    // Another pin is a changed key.
    keys::generate(sshd.dir.path(), "stranger", Kind::Ed25519, "", None);
    let wrong = keys::fingerprint_by_tool(&sshd.dir.path().join("stranger.pub"));
    let error = echo(
        &sshd,
        echo_server.address.port(),
        &wrong,
        auth.clone(),
        None,
    )
    .await
    .expect_err("changed");
    assert_eq!(error.code, ErrorCode::IdentityMismatch);

    // A forward OpenSSH does not allow is refused in words.
    let error = echo(
        &sshd,
        echo_server.address.port().wrapping_add(1),
        &shown.fingerprint,
        auth,
        None,
    )
    .await
    .expect_err("not permitted");
    assert!(
        error.message.contains("could not reach the database"),
        "{}",
        error.message
    );
}

#[tokio::test]
#[ignore = "needs OpenSSH's sshd"]
async fn openssh_accepts_rsa_keys_signed_with_sha2_and_keys_from_an_agent() {
    if !Sshd::installed() {
        eprintln!("skipped: OpenSSH's sshd is not installed");
        return;
    }
    let echo_server = EchoServer::start().await;
    let sshd = Sshd::start(echo_server.address.port()).await;
    let pin = keys::fingerprint_by_tool(&sshd.dir.path().join("host0.pub"));

    let rsa = keys::generate(sshd.dir.path(), "rsa-user", Kind::Rsa, "", None);
    let mut authorized =
        std::fs::read_to_string(sshd.dir.path().join("authorized_keys")).expect("readable");
    authorized.push_str(
        &std::fs::read_to_string(sshd.dir.path().join("rsa-user.pub")).expect("readable"),
    );
    std::fs::write(sshd.dir.path().join("authorized_keys"), authorized).expect("writable");
    let back = echo(
        &sshd,
        echo_server.address.port(),
        &pin,
        key_file(&rsa),
        None,
    )
    .await
    .expect("an RSA key logs in to OpenSSH");
    assert_eq!(back, b"openssh");

    let agent = Agent::start().await;
    agent.add(&rsa).await;
    let back = echo(
        &sshd,
        echo_server.address.port(),
        &pin,
        SshAuth::Agent,
        Some(&agent),
    )
    .await
    .expect("a key from the agent logs in to OpenSSH");
    assert_eq!(back, b"openssh");

    let passphrase = keys::generate(
        sshd.dir.path(),
        "locked",
        Kind::Ed25519,
        "open sesame",
        None,
    );
    let mut authorized =
        std::fs::read_to_string(sshd.dir.path().join("authorized_keys")).expect("readable");
    authorized
        .push_str(&std::fs::read_to_string(sshd.dir.path().join("locked.pub")).expect("readable"));
    std::fs::write(sshd.dir.path().join("authorized_keys"), authorized).expect("writable");
    let mut ssh = tunnel(sshd.port, &pin, key_file(&passphrase));
    ssh.user = sshd.user.clone();
    let server = endpoint("127.0.0.1", echo_server.address.port(), Some(ssh.clone()));
    let credentials = Credentials {
        password: None,
        ssh_passphrase: Some(crate::Secret::new("open sesame")),
    };
    let stream = open_tunnel_with(&server, &ssh, &credentials, &quick()).await;
    assert!(stream.is_ok(), "{:?}", stream.err());
}
