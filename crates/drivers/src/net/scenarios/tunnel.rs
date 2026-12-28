use super::{Fixture, Settings, endpoint, open_stream, quick, tunnel};
use crate::{
    Credentials, SshAuth,
    net::{
        Road,
        ssh::{open_tunnel_with, probe_with},
        testkit::{
            keys::Kind,
            proxy::Proxy,
            ssh_server::{SilentServer, Spec, SshServer},
        },
    },
};
use mirno_contracts::ErrorCode;
use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[tokio::test]
async fn a_driver_gets_a_stream_that_reaches_the_database_through_the_tunnel() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let server = fixture.endpoint(&fixture.pin(0));
    let mut stream = open_stream(&server, &Credentials::default())
        .await
        .expect("a stream");
    // More than one window and one packet, both ways, to exercise flow control.
    let payload: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
    let writer = payload.clone();
    let (mut read_half, mut write_half) = tokio::io::split(&mut stream);
    let send = async move {
        write_half.write_all(&writer).await.expect("writable");
        write_half.flush().await.expect("flushed");
    };
    let receive = async {
        let mut back = vec![0u8; payload.len()];
        read_half.read_exact(&mut back).await.expect("echoed");
        back
    };
    let (_, back) = tokio::join!(send, receive);
    assert_eq!(back, payload);
    // The database was asked for by the configured name and port, as the SSH host sees them.
    let forwards = fixture.server.stats.forwards.lock().expect("lock").clone();
    assert_eq!(
        forwards,
        vec![(
            "127.0.0.1".to_owned(),
            u32::from(fixture.echo.address.port())
        )]
    );
}

#[tokio::test]
async fn without_a_tunnel_the_stream_is_plain_tcp() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let server = endpoint("127.0.0.1", fixture.echo.address.port(), None);
    let mut stream = open_stream(&server, &Credentials::default())
        .await
        .expect("a stream");
    stream.write_all(b"plain").await.expect("writable");
    let mut back = [0u8; 5];
    stream.read_exact(&mut back).await.expect("echoed");
    assert_eq!(&back, b"plain");
    assert_eq!(fixture.server.stats.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn the_ssh_host_is_asked_for_its_own_addresses_and_never_for_localhost() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let asked = || -> Vec<String> {
        let mut forwards = fixture.server.stats.forwards.lock().expect("lock");
        forwards.drain(..).map(|(host, _)| host).collect()
    };
    let mut server = fixture.endpoint(&fixture.pin(0));
    for name in ["localhost", "LocalHost"] {
        server.host = name.to_owned();
        let mut stream = open_stream(&server, &Credentials::default())
            .await
            .expect("a stream");
        stream.write_all(b"plain").await.expect("writable");
        let mut back = [0u8; 5];
        stream.read_exact(&mut back).await.expect("echoed");
        assert_eq!(asked(), ["127.0.0.1"], "{name}");
    }
    // Nothing answers at the first address, so the other one is tried before giving up.
    server.port = 1;
    open_stream(&server, &Credentials::default())
        .await
        .expect_err("nothing listens there");
    assert_eq!(asked(), ["127.0.0.1", "::1"]);
}

#[tokio::test]
async fn a_server_on_another_machine_without_encryption_is_refused_before_any_traffic() {
    let server = endpoint("db.example", 5432, None);
    let error = open_stream(&server, &Credentials::default())
        .await
        .expect_err("unencrypted");
    assert!(error.message.contains("encrypted"), "{}", error.message);
}

#[tokio::test]
async fn streams_on_one_road_share_the_login_and_a_lost_one_is_made_again() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let server = fixture.endpoint(&fixture.pin(0));
    let connections = || fixture.server.stats.connections.load(Ordering::SeqCst);
    let closed = || fixture.server.stats.closed.load(Ordering::SeqCst);
    let road = Road::new(&server, &Credentials::default()).expect("a road");
    let first = road.open().await.expect("a stream");
    let mut second = road.open().await.expect("another");
    assert_eq!(connections(), 1);
    // The login lives as long as the last stream on it.
    drop(first);
    second.write_all(b"still").await.expect("writable");
    let mut back = [0u8; 5];
    second.read_exact(&mut back).await.expect("echoed");
    assert_eq!(closed(), 0);
    drop(second);
    wait_until(|| closed() == 1).await;
    let _third = road.open().await.expect("a new login");
    assert_eq!(connections(), 2);
}

#[tokio::test]
async fn dropping_the_stream_closes_the_ssh_session() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let server = fixture.endpoint(&fixture.pin(0));
    let stream = open_stream(&server, &Credentials::default())
        .await
        .expect("a stream");
    assert_eq!(fixture.server.stats.closed.load(Ordering::SeqCst), 0);
    drop(stream);
    wait_until(|| fixture.server.stats.closed.load(Ordering::SeqCst) == 1).await;
}

#[tokio::test]
async fn a_database_the_ssh_host_may_not_reach_is_told_so() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let mut server = fixture.endpoint(&fixture.pin(0));
    server.port = server.port.wrapping_add(1);
    let error = open_stream(&server, &Credentials::default())
        .await
        .expect_err("not allowed");
    assert!(
        error.message.contains("could not reach the database"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn a_database_that_is_down_behind_the_ssh_host_is_told_so() {
    let dead = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = dead.local_addr().expect("address").port();
    drop(dead);
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    // The server allows the port the test just freed, and nothing listens on it.
    let server = SshServer::start(Spec {
        host_keys: vec![crate::net::testkit::keys::private(
            &fixture.dir.path().join("host0"),
            None,
        )],
        authorized: vec![fixture.user_public.clone()],
        user: super::USER.to_owned(),
        allowed_ports: vec![port],
        ..Spec::default()
    })
    .await;
    let mut endpoint = fixture.endpoint(&fixture.pin(0));
    endpoint.port = port;
    if let Some(ssh) = endpoint.ssh.as_mut() {
        ssh.port = server.port;
    }
    let ssh = endpoint.ssh.clone().expect("a tunnel");
    // Windows tries a closed port for two seconds, and the test's SSH host answers nothing else
    // until then.
    let patient = Settings {
        keepalive: Duration::from_secs(4),
        ..quick()
    };
    let error = open_tunnel_with(&endpoint, &ssh, &Credentials::default(), &patient)
        .await
        .expect_err("refused behind the host");
    assert!(
        error.message.contains("could not reach the database"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn an_ssh_host_that_never_speaks_times_out() {
    for banner in [false, true] {
        let silent = SilentServer::start(banner).await;
        let key = tunnel(
            silent.port,
            "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
            SshAuth::Agent,
        );
        let server = endpoint("127.0.0.1", 5432, Some(key.clone()));
        let mut settings = quick();
        settings.handshake = Duration::from_millis(400);
        let started = Instant::now();
        let error = open_tunnel_with(&server, &key, &Credentials::default(), &settings)
            .await
            .expect_err("silent");
        assert_eq!(error.code, ErrorCode::TimedOut, "banner {banner}");
        assert!(error.message.contains("SSH host"), "{}", error.message);
        assert!(started.elapsed() < Duration::from_secs(3));
        let probe = probe_with("127.0.0.1", silent.port, None, &settings)
            .await
            .expect_err("silent");
        assert_eq!(probe.code, ErrorCode::TimedOut);
        // Nothing is left open towards a host that was given up.
        wait_until(|| silent.closed.load(Ordering::SeqCst) == 2).await;
    }
}

#[tokio::test]
async fn an_ssh_host_that_stops_answering_during_login_times_out() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let slow = SshServer::start(Spec {
        host_keys: vec![crate::net::testkit::keys::private(
            &fixture.dir.path().join("host0"),
            None,
        )],
        authorized: vec![fixture.user_public.clone()],
        user: super::USER.to_owned(),
        login_delay: Duration::from_secs(30),
        ..Spec::default()
    })
    .await;
    let mut server = fixture.endpoint(&fixture.pin(0));
    if let Some(ssh) = server.ssh.as_mut() {
        ssh.port = slow.port;
    }
    let ssh = server.ssh.clone().expect("a tunnel");
    let mut settings = quick();
    settings.auth = Duration::from_millis(500);
    let started = Instant::now();
    let error = open_tunnel_with(&server, &ssh, &Credentials::default(), &settings)
        .await
        .expect_err("slow login");
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[tokio::test]
async fn refused_and_unknown_hosts_say_which_machine_and_why() {
    // Port 1 is below the range the system hands out to listeners, so no test running at the same
    // time can be given it, and nothing here listens on it. A port that was only released can be
    // handed to another test's listener, which accepts and then closes.
    let port = 1;
    let pin = "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s";

    let ssh = tunnel(port, pin, SshAuth::Agent);
    let server = endpoint("127.0.0.1", 5432, Some(ssh.clone()));
    let error = open_tunnel_with(&server, &ssh, &Credentials::default(), &quick())
        .await
        .expect_err("refused");
    assert!(
        error
            .message
            .contains("The SSH host refused the connection"),
        "{}",
        error.message
    );

    let mut unknown = ssh.clone();
    unknown.host = "no-such-host.invalid".to_owned();
    let error = open_tunnel_with(&server, &unknown, &Credentials::default(), &quick())
        .await
        .expect_err("not found");
    assert!(
        error
            .message
            .contains("The SSH host name could not be found"),
        "{}",
        error.message
    );
    assert!(!error.message.contains("no-such-host"));

    let direct = endpoint("127.0.0.1", port, None);
    let error = open_stream(&direct, &Credentials::default())
        .await
        .expect_err("refused");
    assert!(
        error.message.contains("The server refused the connection"),
        "{}",
        error.message
    );
    let direct = endpoint("no-such-host.invalid", 5432, None);
    let mut direct = direct;
    direct.tls = crate::TlsPolicy::Verify { ca_file: None };
    let error = open_stream(&direct, &Credentials::default())
        .await
        .expect_err("not found");
    assert!(
        error.message.contains("The server name could not be found"),
        "{}",
        error.message
    );
}

#[tokio::test]
async fn a_connection_cut_in_the_middle_ends_the_stream_instead_of_hanging() {
    let fixture = Fixture::start_with(&[Kind::Ed25519], Kind::Ed25519, Some(100)).await;
    let server = fixture.endpoint(&fixture.pin(0));
    let mut stream = open_stream(&server, &Credentials::default())
        .await
        .expect("a stream");
    stream.write_all(&[7u8; 1000]).await.expect("writable");
    let mut received = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut received))
        .await
        .expect("the stream ended and did not hang");
    assert!(received.len() <= 100, "{}", received.len());
    // End of stream or a reset: either is the driver's cue to give up the session.
    let _ = outcome;
}

#[tokio::test]
async fn a_tunnel_that_goes_dead_is_noticed_by_its_keepalives() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let proxy = Proxy::start(fixture.server.port).await;
    let mut server = fixture.endpoint(&fixture.pin(0));
    if let Some(ssh) = server.ssh.as_mut() {
        ssh.port = proxy.port;
    }
    let ssh = server.ssh.clone().expect("a tunnel");
    let mut stream = open_tunnel_with(&server, &ssh, &Credentials::default(), &quick())
        .await
        .expect("a stream");
    stream.write_all(b"alive").await.expect("writable");
    let mut back = [0u8; 5];
    stream.read_exact(&mut back).await.expect("echoed");
    proxy.freeze();
    let started = Instant::now();
    let mut rest = Vec::new();
    let outcome = tokio::time::timeout(Duration::from_secs(10), stream.read_to_end(&mut rest))
        .await
        .expect("noticed within seconds, not minutes");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    // The stream reports an end or an error, never data.
    assert!(rest.is_empty());
    let _ = outcome;
}

async fn wait_until(mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "the condition did not hold in time"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
