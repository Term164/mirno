use super::{Fixture, quick};
use crate::{
    Credentials, DriverError, SshAuth,
    net::{
        ssh::{AgentSocket, open_tunnel_with},
        testkit::{
            agent::Agent,
            keys::{self, Kind},
        },
    },
};
use std::{path::Path, sync::atomic::Ordering};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

async fn login(fixture: &Fixture, socket: &Path) -> Result<Vec<u8>, DriverError> {
    let mut server = fixture.endpoint(&fixture.pin(0));
    if let Some(ssh) = server.ssh.as_mut() {
        ssh.auth = SshAuth::Agent;
    }
    let ssh = server.ssh.clone().expect("a tunnel");
    let mut settings = quick();
    settings.agent = AgentSocket::at(socket);
    let mut stream = open_tunnel_with(&server, &ssh, &Credentials::default(), &settings).await?;
    stream.write_all(b"ping").await.expect("writable");
    let mut back = [0u8; 4];
    stream.read_exact(&mut back).await.expect("echoed");
    Ok(back.to_vec())
}

#[tokio::test]
async fn a_key_held_by_the_agent_logs_in() {
    for kind in [Kind::Ed25519, Kind::Ecdsa, Kind::Rsa] {
        let fixture = Fixture::start_with(&[Kind::Ed25519], kind, None).await;
        let agent = Agent::start().await;
        agent.add(&fixture.user_key).await;
        assert_eq!(
            login(&fixture, &agent.socket).await.expect("accepted"),
            b"ping"
        );
    }
}

#[tokio::test]
async fn an_rsa_key_in_the_agent_signs_with_sha2() {
    let fixture = Fixture::start_with(&[Kind::Ed25519], Kind::Rsa, None).await;
    let agent = Agent::start().await;
    agent.add(&fixture.user_key).await;
    login(&fixture, &agent.socket).await.expect("accepted");
    let algorithms = fixture.server.stats.algorithms();
    assert!(!algorithms.is_empty());
    assert!(
        algorithms
            .iter()
            .all(|name| name == "rsa-sha2-512" || name == "rsa-sha2-256"),
        "{algorithms:?}"
    );
}

#[tokio::test]
async fn the_agent_may_hold_other_keys_first() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let agent = Agent::start().await;
    for (index, kind) in [Kind::Ed25519, Kind::Ecdsa].into_iter().enumerate() {
        let other = keys::generate(fixture.dir.path(), &format!("other{index}"), kind, "", None);
        agent.add(&other).await;
    }
    agent.add(&fixture.user_key).await;
    assert_eq!(
        login(&fixture, &agent.socket).await.expect("accepted"),
        b"ping"
    );
}

#[tokio::test]
async fn an_agent_without_the_right_key_is_a_refused_login() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let agent = Agent::start().await;
    let other = keys::generate(fixture.dir.path(), "other", Kind::Ed25519, "", None);
    agent.add(&other).await;
    let error = login(&fixture, &agent.socket).await.expect_err("refused");
    assert!(
        error.message.contains("refused the login"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn an_agent_with_no_keys_says_so() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let agent = Agent::start().await;
    let error = login(&fixture, &agent.socket).await.expect_err("no keys");
    assert!(error.message.contains("holds no key"), "{}", error.message);
}

#[tokio::test]
async fn no_agent_is_a_readable_reason_and_names_no_path() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let missing = fixture.dir.path().join("no-agent.sock");
    let error = login(&fixture, &missing).await.expect_err("no agent");
    assert!(
        error.message.contains("No SSH agent is running"),
        "{}",
        error.message
    );
    assert!(
        !error
            .message
            .contains(fixture.dir.path().to_str().expect("text"))
    );

    let mut server = fixture.endpoint(&fixture.pin(0));
    if let Some(ssh) = server.ssh.as_mut() {
        ssh.auth = SshAuth::Agent;
    }
    let ssh = server.ssh.clone().expect("a tunnel");
    let mut settings = quick();
    settings.agent = AgentSocket::missing();
    let error = open_tunnel_with(&server, &ssh, &Credentials::default(), &settings)
        .await
        .expect_err("no variable");
    assert!(
        error.message.contains("No SSH agent is running"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn the_agent_is_asked_to_sign_and_never_forwarded() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let agent = Agent::start().await;
    agent.add(&fixture.user_key).await;
    login(&fixture, &agent.socket).await.expect("accepted");
    assert_eq!(
        fixture.server.stats.sessions.load(Ordering::SeqCst),
        0,
        "agent forwarding is requested on a session channel, and none was opened"
    );
    assert_eq!(fixture.server.stats.passwords.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_agent_with_more_keys_than_are_tried_says_how_many_were() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let agent = Agent::start().await;
    for index in 0..6 {
        let name = format!("other{index}");
        let other = keys::generate(fixture.dir.path(), &name, Kind::Ed25519, "", None);
        agent.add(&other).await;
    }
    agent.add(&fixture.user_key).await;
    let error = login(&fixture, &agent.socket).await.expect_err("refused");
    assert!(
        error.message.contains("first 5 of the 7 keys"),
        "{}",
        error.message
    );
    assert!(error.message.contains("key file"), "{}", error.message);
}
