use super::{Fixture, endpoint, quick};
use crate::{
    Credentials,
    net::{
        LocalRoute, Ways, local_address, peer, route::route_through, ssh::open_tunnel_with,
        testkit::keys::Kind, ways,
    },
};
use mirno_contracts::ErrorCode;
use std::{
    net::SocketAddr,
    process::Stdio,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    process::Command,
};

async fn route(fixture: &Fixture, wait: Duration) -> LocalRoute {
    let server = fixture.endpoint(&fixture.pin(0));
    let ssh = server.ssh.clone().expect("a tunnel");
    let stream = open_tunnel_with(&server, &ssh, &Credentials::default(), &quick())
        .await
        .expect("a tunnel");
    route_through(stream, &server.host, wait)
        .await
        .expect("a route")
}

fn address(route: &LocalRoute) -> SocketAddr {
    route.addresses[0]
}

async fn refused_soon(address: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match TcpStream::connect(address).await {
            Err(_) => return,
            Ok(stream) => {
                drop(stream);
                assert!(Instant::now() < deadline, "the listener is still open");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    }
}

/// The route no longer serves anyone, but its port cannot be taken by another program, which
/// could otherwise wait there for the driver and its login.
async fn closed_but_still_held(address: SocketAddr) {
    for _ in 0..3 {
        let mut late = TcpStream::connect(address)
            .await
            .expect("the port is still held");
        let mut heard = Vec::new();
        let ended =
            tokio::time::timeout(Duration::from_secs(5), late.read_to_end(&mut heard)).await;
        assert!(ended.is_ok(), "a late connection was left waiting");
        assert!(heard.is_empty(), "a late connection heard {heard:?}");
    }
    let taken = std::net::TcpListener::bind(address);
    assert!(taken.is_err(), "another listener could take the port");
}

#[tokio::test]
async fn without_a_tunnel_the_route_is_the_server_itself() {
    let mut server = endpoint("[::1]", 5432, None);
    server.tls = crate::TlsPolicy::Verify { ca_file: None };
    let route = local_address(&server, &Credentials::default())
        .await
        .expect("a route");
    assert_eq!(route.addresses, ["[::1]:5432".parse().expect("an address")]);
    assert_eq!(route.server_name, "::1", "a certificate has no brackets");
}

#[tokio::test]
async fn without_encryption_the_name_localhost_becomes_its_loopback_addresses() {
    let server = endpoint("localhost", 5432, None);
    let route = local_address(&server, &Credentials::default())
        .await
        .expect("a route");
    assert!(!route.addresses.is_empty());
    assert!(route.addresses.iter().all(|a| a.ip().is_loopback()));
    assert_eq!(route.server_name, "localhost");
}

#[tokio::test]
async fn an_unencrypted_remote_server_is_refused_here_too() {
    let server = endpoint("db.example", 5432, None);
    assert!(
        local_address(&server, &Credentials::default())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn through_a_tunnel_the_route_is_a_loopback_port_that_serves_one_connection() {
    assert!(
        peer::available(),
        "this platform can tell whose connection it is"
    );
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let server = fixture.endpoint(&fixture.pin(0));
    let route = local_address(&server, &Credentials::default())
        .await
        .expect("a route");
    assert_eq!(route.addresses.len(), 1);
    assert!(address(&route).ip().is_loopback());
    assert_ne!(address(&route).port(), 0);
    assert_eq!(route.server_name, "127.0.0.1");
    let mut client = TcpStream::connect(address(&route)).await.expect("connects");
    client.write_all(b"through").await.expect("writable");
    let mut back = [0u8; 7];
    client.read_exact(&mut back).await.expect("echoed");
    assert_eq!(&back, b"through");
    // A second connection, from anyone, is closed without a word.
    closed_but_still_held(address(&route)).await;
    // The first connection still works.
    client.write_all(b"again").await.expect("writable");
    let mut back = [0u8; 5];
    client.read_exact(&mut back).await.expect("echoed");
    assert_eq!(&back, b"again");
    drop(client);
    wait_for_close(&fixture).await;
    closed_but_still_held(address(&route)).await;
}

#[tokio::test]
async fn an_unencrypted_way_beyond_the_ssh_host_is_guarded_too() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let mut server = fixture.endpoint(&fixture.pin(0));
    server.tls = crate::TlsPolicy::Unencrypted;
    let Ok(Ways::Route(route)) = ways(&server, &Credentials::default()).await else {
        panic!("no route");
    };
    let mut client = TcpStream::connect(address(&route)).await.expect("connects");
    client
        .write_all(&[2, 0, 0, 1, 7, 7])
        .await
        .expect("writable");
    let mut back = [0u8; 6];
    client.read_exact(&mut back).await.expect("echoed");
    assert!(route.refusal(true).is_none());
    // The question for the server's key.
    client.write_all(&[1, 0, 0, 3, 2]).await.expect("writable");
    let mut rest = Vec::new();
    let _ = client.read_to_end(&mut rest).await;
    assert!(rest.is_empty(), "the question came back from the server");
    let refusal = route.refusal(true).expect("the reason");
    assert!(
        refusal.message.contains("SSH encrypts only"),
        "{}",
        refusal.message
    );
}

#[tokio::test]
async fn a_route_nobody_uses_closes_its_tunnel_after_the_wait_and_keeps_its_port() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let route = route(&fixture, Duration::from_millis(300)).await;
    wait_for_close(&fixture).await;
    closed_but_still_held(address(&route)).await;
}

#[tokio::test]
async fn dropping_the_route_closes_the_listener_and_the_tunnel() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let route = route(&fixture, Duration::from_secs(30)).await;
    let address = address(&route);
    assert_eq!(fixture.server.stats.closed.load(Ordering::SeqCst), 0);
    drop(route);
    refused_soon(address).await;
    wait_for_close(&fixture).await;
}

#[tokio::test]
async fn a_failed_login_is_reported_before_any_listener_exists() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let mut server = fixture.endpoint(&fixture.pin(0));
    if let Some(ssh) = server.ssh.as_mut() {
        ssh.user = "somebody-else".to_owned();
    }
    let error = local_address(&server, &Credentials::default())
        .await
        .expect_err("refused");
    assert_eq!(error.code, ErrorCode::ConnectionFailed);
}

#[cfg(unix)]
#[tokio::test]
async fn a_program_that_is_not_this_one_cannot_use_the_route() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let route = route(&fixture, Duration::from_secs(20)).await;
    let address = address(&route);

    // `nc` is another process, on loopback, from the same user: the case the check exists for.
    let mut stranger = Command::new("nc")
        .arg("127.0.0.1")
        .arg(address.port().to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .expect("nc must be installed");
    let mut input = stranger.stdin.take().expect("stdin");
    let mut output = stranger.stdout.take().expect("stdout");
    let _ = input.write_all(b"let me in\n").await;
    let mut heard = Vec::new();
    let ended = tokio::time::timeout(Duration::from_secs(10), output.read_to_end(&mut heard)).await;
    assert!(
        ended.is_ok(),
        "the stranger was turned away, not left waiting"
    );
    assert!(
        heard.is_empty(),
        "the stranger heard {heard:?} from the database"
    );
    assert_eq!(
        fixture.server.stats.forwards.lock().expect("lock").len(),
        1,
        "only the one channel opened for the route exists"
    );
    drop(input);
    let _ = stranger.kill().await;

    // The route is still there for the program it was made for.
    let mut client = TcpStream::connect(address).await.expect("connects");
    client.write_all(b"mine").await.expect("writable");
    let mut back = [0u8; 4];
    client.read_exact(&mut back).await.expect("echoed");
    assert_eq!(&back, b"mine");
}

/// The same on Windows, where the owner of a connection is found in another way.
#[cfg(windows)]
#[tokio::test]
async fn a_program_that_is_not_this_one_cannot_use_the_route() {
    const TURNED_AWAY: i32 = 7;
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let route = route(&fixture, Duration::from_secs(20)).await;
    let address = address(&route);

    let script = format!(
        "$link = [Net.Sockets.TcpClient]::new('127.0.0.1', {}).GetStream(); \
         try {{ $link.Write([byte[]](1, 2, 3), 0, 3); $heard = $link.ReadByte() }} \
         catch {{ $heard = -1 }}; \
         if ($heard -eq -1) {{ exit {TURNED_AWAY} }} else {{ exit 1 }}",
        address.port()
    );
    let stranger = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .status();
    let ended = tokio::time::timeout(Duration::from_secs(20), stranger)
        .await
        .expect("the stranger was turned away, not left waiting")
        .expect("PowerShell is part of Windows");
    assert_eq!(ended.code(), Some(TURNED_AWAY));

    // The route is still there for the program it was made for.
    let mut client = TcpStream::connect(address).await.expect("connects");
    client.write_all(b"mine").await.expect("writable");
    let mut back = [0u8; 4];
    client.read_exact(&mut back).await.expect("echoed");
    assert_eq!(&back, b"mine");
}

#[cfg(unix)]
#[tokio::test]
async fn too_many_strangers_close_the_tunnel_but_cannot_take_the_port() {
    let fixture = Fixture::start(&[Kind::Ed25519]).await;
    let route = route(&fixture, Duration::from_secs(30)).await;
    let address = address(&route);
    for _ in 0..4 {
        let mut stranger = Command::new("nc")
            .arg("127.0.0.1")
            .arg(address.port().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("nc must be installed");
        let _input = stranger.stdin.take();
        let mut output = stranger.stdout.take().expect("stdout");
        let mut heard = Vec::new();
        let _ = tokio::time::timeout(Duration::from_secs(10), output.read_to_end(&mut heard)).await;
        let _ = stranger.kill().await;
    }
    wait_for_close(&fixture).await;
    closed_but_still_held(address).await;
}

async fn wait_for_close(fixture: &Fixture) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while fixture.server.stats.closed.load(Ordering::SeqCst) == 0 {
        assert!(Instant::now() < deadline, "the SSH session stayed open");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}
