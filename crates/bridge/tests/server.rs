#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The bridge refuses anything that is not the dev page with the right token, and answers
//! bootstrap for the one that is.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mirno_bridge::server::{self, FixtureConfirmation, ServerError, ServerOptions};
use mirno_bridge::{bridge_setup, sample_config};
use mirno_contracts::{Outcome, PROTOCOL_VERSION, Response, ResponseEnvelope};
use mirno_core::Service;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const ORIGIN: &str = "http://127.0.0.1:5177";
const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
const SMALL_CAP: usize = 16 * 1024;

struct Bridge {
    addr: SocketAddr,
    service: Arc<Service>,
    stop: watch::Sender<bool>,
    _dir: tempfile::TempDir,
}

impl Bridge {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = sample_config(
            dir.path(),
            "test",
            Arc::new(FixtureConfirmation::new(true)),
            bridge_setup(dir.path(), mirno_fixtures::Servers::from_env().ok()),
        )
        .unwrap();
        let service = Service::start(config).await.unwrap();
        let listener = server::bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut options = ServerOptions::new(ORIGIN.to_owned(), TOKEN.to_owned());
        options.max_message_bytes = SMALL_CAP;
        let (stop, stopped) = watch::channel(false);
        tokio::spawn(server::serve(service.clone(), listener, options, stopped));
        Self {
            addr,
            service,
            stop,
            _dir: dir,
        }
    }

    async fn finish(self) {
        let _ = self.stop.send(true);
        self.service.shutdown().await;
    }

    /// Sends a raw upgrade request and returns the status code.
    async fn upgrade_status(&self, host: &str, origin: Option<&str>) -> u16 {
        let mut request = format!(
            "GET /ws HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n\
             Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
        );
        if let Some(origin) = origin {
            request.push_str(&format!("Origin: {origin}\r\n"));
        }
        request.push_str("\r\n");
        self.raw(&request).await
    }

    async fn raw(&self, request: &str) -> u16 {
        let mut stream = TcpStream::connect(self.addr).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut buffer = vec![0u8; 256];
        let read = tokio::time::timeout(Duration::from_secs(5), stream.read(&mut buffer))
            .await
            .unwrap()
            .unwrap();
        let head = String::from_utf8_lossy(&buffer[..read]);
        head.split(' ').nth(1).unwrap().parse().unwrap()
    }

    fn own_host(&self) -> String {
        format!("127.0.0.1:{}", self.addr.port())
    }

    async fn connect(
        &self,
    ) -> tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>> {
        let mut request = format!("ws://{}/ws", self.own_host())
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Origin", ORIGIN.parse().unwrap());
        let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        socket
    }
}

async fn next_json(
    socket: &mut tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
) -> Option<Value> {
    loop {
        match tokio::time::timeout(Duration::from_secs(5), socket.next())
            .await
            .unwrap()
        {
            Some(Ok(Message::Text(text))) => return Some(serde_json::from_str(&text).unwrap()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return None,
        }
    }
}

#[tokio::test]
async fn rejects_other_origins_and_a_missing_origin() {
    let bridge = Bridge::start().await;
    let host = bridge.own_host();
    assert_eq!(
        bridge
            .upgrade_status(&host, Some("http://evil.example"))
            .await,
        403
    );
    assert_eq!(
        bridge
            .upgrade_status(&host, Some("http://127.0.0.1:5178"))
            .await,
        403
    );
    assert_eq!(
        bridge
            .upgrade_status(&host, Some("http://127.0.0.1:5177/"))
            .await,
        403
    );
    assert_eq!(bridge.upgrade_status(&host, None).await, 403);
    bridge.finish().await;
}

#[tokio::test]
async fn rejects_a_foreign_host_header() {
    let bridge = Bridge::start().await;
    // A rebinding page reaches 127.0.0.1 under its own name.
    assert_eq!(
        bridge
            .upgrade_status("attacker.example", Some(ORIGIN))
            .await,
        421
    );
    assert_eq!(bridge.upgrade_status("127.0.0.1", Some(ORIGIN)).await, 421);
    let health = |host: String| format!("GET /health HTTP/1.1\r\nHost: {host}\r\n\r\n");
    assert_eq!(
        bridge.raw(&health("attacker.example".to_owned())).await,
        421
    );
    assert_eq!(bridge.raw(&health(bridge.own_host())).await, 200);
    bridge.finish().await;
}

#[tokio::test]
async fn closes_on_a_wrong_token_and_on_a_first_message_that_is_not_hello() {
    let bridge = Bridge::start().await;

    let mut wrong = bridge.connect().await;
    wrong
        .send(Message::text(
            json!({"type": "hello", "token": "x".repeat(48)}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(next_json(&mut wrong).await, None);

    let mut no_hello = bridge.connect().await;
    no_hello
        .send(Message::text(json!({"type": "subscribe"}).to_string()))
        .await
        .unwrap();
    assert_eq!(next_json(&mut no_hello).await, None);

    // The token must not be accepted from the URL.
    let mut request = format!("ws://{}/ws?token={TOKEN}", bridge.own_host())
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", ORIGIN.parse().unwrap());
    let (mut in_url, _) = tokio_tungstenite::connect_async(request).await.unwrap();
    in_url
        .send(Message::text(json!({"type": "subscribe"}).to_string()))
        .await
        .unwrap();
    assert_eq!(next_json(&mut in_url).await, None);
    bridge.finish().await;
}

#[tokio::test]
async fn closes_when_a_message_exceeds_the_cap() {
    let bridge = Bridge::start().await;
    let mut socket = bridge.connect().await;
    socket
        .send(Message::text(
            json!({"type": "hello", "token": TOKEN}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(next_json(&mut socket).await, Some(json!({"type": "ready"})));
    let oversized = json!({"type": "request", "envelope": {"pad": "a".repeat(SMALL_CAP * 2)}});
    let _ = socket.send(Message::text(oversized.to_string())).await;
    assert_eq!(next_json(&mut socket).await, None);
    bridge.finish().await;
}

#[tokio::test]
async fn answers_bootstrap_with_the_sample_projects() {
    let bridge = Bridge::start().await;
    let mut socket = bridge.connect().await;
    socket
        .send(Message::text(
            json!({"type": "hello", "token": TOKEN}).to_string(),
        ))
        .await
        .unwrap();
    assert_eq!(next_json(&mut socket).await, Some(json!({"type": "ready"})));

    let envelope =
        json!({"protocol": PROTOCOL_VERSION, "requestId": "r1", "request": {"kind": "bootstrap"}});
    socket
        .send(Message::text(
            json!({"type": "request", "envelope": envelope}).to_string(),
        ))
        .await
        .unwrap();
    let reply = next_json(&mut socket).await.unwrap();
    assert_eq!(reply["type"], "response");
    let answer: ResponseEnvelope = serde_json::from_value(reply["envelope"].clone()).unwrap();
    assert_eq!(answer.request_id, "r1");
    let Outcome::Ok { response } = answer.outcome else {
        panic!("bootstrap did not succeed");
    };
    let Response::Bootstrap {
        projects,
        connections,
        ..
    } = *response
    else {
        panic!("bootstrap answered with another response");
    };
    assert!(projects.iter().all(|project| project.sample_data));
    assert_eq!(connections.len(), 6);
    bridge.finish().await;
}

#[tokio::test]
async fn refuses_a_weak_token() {
    let dir = tempfile::tempdir().unwrap();
    let config = sample_config(
        dir.path(),
        "test",
        Arc::new(FixtureConfirmation::new(false)),
        bridge_setup(dir.path(), None),
    )
    .unwrap();
    let service = Service::start(config).await.unwrap();
    let listener = server::bind(0).await.unwrap();
    let (_stop, stopped) = watch::channel(false);
    let options = ServerOptions::new(ORIGIN.to_owned(), "short".to_owned());
    let result = server::serve(service.clone(), listener, options, stopped).await;
    assert!(matches!(result, Err(ServerError::WeakToken)));
    service.shutdown().await;
}
