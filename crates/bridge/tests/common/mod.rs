//! A running bridge on fixture files, and sockets that speak to it.
#![allow(dead_code, reason = "each test file uses its own part")]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mirno_bridge::bridge_config;
use mirno_bridge::server::{self, FixtureConfirmation, ServerOptions};
use mirno_contracts::Dialect;
use mirno_core::Service;
use mirno_fixtures::Servers;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const ORIGIN: &str = "http://127.0.0.1:5177";
const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
const PROTOCOL: u32 = mirno_contracts::PROTOCOL_VERSION;

pub type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

pub struct Bridge {
    addr: SocketAddr,
    service: Arc<Service>,
    stop: watch::Sender<bool>,
    pub dir: tempfile::TempDir,
}

impl Bridge {
    pub async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = bridge_config(
            dir.path(),
            FixtureConfirmation::new(true),
            Dialect::Sqlite,
            Servers::from_env().ok(),
            None,
        )
        .unwrap();
        let service = Service::start(config).await.unwrap();
        let listener = server::bind(0).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let options = ServerOptions::new(ORIGIN.to_owned(), TOKEN.to_owned());
        let (stop, stopped) = watch::channel(false);
        tokio::spawn(server::serve(service.clone(), listener, options, stopped));
        Self {
            addr,
            service,
            stop,
            dir,
        }
    }

    pub async fn finish(self) {
        let _ = self.stop.send(true);
        self.service.shutdown().await;
    }

    pub async fn open(&self, surface: Option<&str>) -> Socket {
        let mut request = format!("ws://127.0.0.1:{}/ws", self.addr.port())
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Origin", ORIGIN.parse().unwrap());
        let (mut socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let hello = match surface {
            Some(surface) => json!({"type": "hello", "token": TOKEN, "surface": surface}),
            None => json!({"type": "hello", "token": TOKEN}),
        };
        socket
            .send(Message::Text(hello.to_string().into()))
            .await
            .unwrap();
        socket
    }

    /// A socket of that surface that has been let in.
    pub async fn ready(&self, surface: Option<&str>) -> Socket {
        let mut socket = self.open(surface).await;
        assert_eq!(next_json(&mut socket).await.unwrap()["type"], "ready");
        socket
    }
}

pub async fn next_json(socket: &mut Socket) -> Option<Value> {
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

/// The names of a surface's messages. The main one has none of its own.
fn names(surface: &str) -> (String, String) {
    match surface {
        "main" => ("request".into(), "response".into()),
        other => (format!("{other}Request"), format!("{other}Response")),
    }
}

/// Sends a request under the name that `surface` uses, on any socket.
pub async fn send(socket: &mut Socket, surface: &str, request: Value) {
    let envelope = json!({"protocol": PROTOCOL, "requestId": "r", "request": request});
    let message = json!({"type": names(surface).0, "envelope": envelope});
    socket
        .send(Message::Text(message.to_string().into()))
        .await
        .unwrap();
}

/// The outcome of a request on a socket of that surface.
pub async fn call(socket: &mut Socket, surface: &str, request: Value) -> Value {
    send(socket, surface, request).await;
    let answer = next_json(socket).await.unwrap();
    assert_eq!(answer["type"], names(surface).1);
    answer["envelope"]["outcome"].clone()
}
