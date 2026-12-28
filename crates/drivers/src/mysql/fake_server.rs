//! As much of a MySQL server as a login needs, for answers that a real one gives rarely or never.

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const PLUGIN: &[u8] = b"caching_sha2_password\0";

fn packet(sequence: u8, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).expect("short").to_le_bytes();
    [&length[..3], &[sequence], payload].concat()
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
        PLUGIN,
    ]
    .concat()
}

/// Asks for the password itself.
pub(super) const FULL_AUTHENTICATION: &[u8] = &[1, 4];
/// Asks for another login method.
pub(super) fn switch_to(plugin: &str) -> Vec<u8> {
    let nonce = [b'n'; 32];
    [&[0xfe], plugin.as_bytes(), &[0], &nonce, &[0]].concat()
}
/// Signs the client in, and also the answer to a statement that returns nothing.
pub(super) const OK: &[u8] = &[0, 0, 0, 2, 0, 0, 0];

pub(super) async fn listener() -> (TcpListener, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let port = listener.local_addr().expect("an address").port();
    (listener, port)
}

async fn read_packet(client: &mut TcpStream) -> Option<Vec<u8>> {
    let mut header = [0; 4];
    client.read_exact(&mut header).await.ok()?;
    let [a, b, c, _] = header;
    let length = usize::from(a) | usize::from(b) << 8 | usize::from(c) << 16;
    let mut payload = vec![0; length];
    client.read_exact(&mut payload).await.ok()?;
    Some(payload)
}

/// Takes a client and gives `answer` to its login.
pub(super) async fn answer_login(listener: &TcpListener, answer: &[u8]) -> TcpStream {
    let (mut client, _) = listener.accept().await.expect("a client");
    client
        .write_all(&packet(0, &greeting()))
        .await
        .expect("sent");
    read_packet(&mut client).await.expect("a login");
    client.write_all(&packet(2, answer)).await.expect("sent");
    client
}

pub(super) async fn send(client: &mut TcpStream, sequence: u8, payload: &[u8]) {
    client
        .write_all(&packet(sequence, payload))
        .await
        .expect("sent");
}

/// The next packet of the client, or `None` when it went without one.
pub(super) async fn next(client: &mut TcpStream) -> Option<Vec<u8>> {
    tokio::time::timeout(std::time::Duration::from_secs(5), read_packet(client))
        .await
        .expect("an answer or the end")
}

/// Answers statements until the client goes: a question about a setting with a number, everything
/// else with nothing. A statement that has `silent_on` in it gets no answer.
pub(super) async fn serve(client: &mut TcpStream, silent_on: Option<&str>) {
    while let Some(command) = read_packet(client).await {
        let text = String::from_utf8_lossy(&command).into_owned();
        if silent_on.is_some_and(|part| text.contains(part)) {
            continue;
        }
        let answer = if text.contains("SELECT @@") {
            number()
        } else {
            packet(1, OK)
        };
        if client.write_all(&answer).await.is_err() {
            return;
        }
    }
}

/// One row with one number.
fn number() -> Vec<u8> {
    const END: &[u8] = &[0xfe, 0, 0, 2, 0];
    let column = [
        &b"\x03def\0\0\0\x01n\0\x0c"[..],
        &[63, 0, 20, 0, 0, 0, 8, 0x81, 0, 0, 0, 0],
    ]
    .concat();
    [
        packet(1, &[1]),
        packet(2, &column),
        packet(3, END),
        packet(4, b"\x0528800"),
        packet(5, END),
    ]
    .concat()
}
