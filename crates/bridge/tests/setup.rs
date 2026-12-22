#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The bridge serves setup only on its own surface, and only for fixtures.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use mirno_bridge::server::{self, FixtureConfirmation, ServerOptions};
use mirno_bridge::{FixtureEndpoints, bridge_setup, sample_config};
use mirno_core::{EndpointPolicy, Service};
use mirno_drivers::{Endpoint, ServerEndpoint, TlsPolicy};
use mirno_fixtures::Servers;
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const ORIGIN: &str = "http://127.0.0.1:5177";
const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef";
const PROTOCOL: u32 = mirno_contracts::PROTOCOL_VERSION;

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

struct Bridge {
    addr: SocketAddr,
    service: Arc<Service>,
    stop: watch::Sender<bool>,
    dir: tempfile::TempDir,
}

impl Bridge {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = sample_config(
            dir.path(),
            "test",
            Arc::new(FixtureConfirmation::new(true)),
            bridge_setup(dir.path(), Servers::from_env().ok()),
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

    async fn finish(self) {
        let _ = self.stop.send(true);
        self.service.shutdown().await;
    }

    async fn open(&self, surface: Option<&str>) -> Socket {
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
}

async fn next_json(socket: &mut Socket) -> Option<Value> {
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

async fn ready(socket: &mut Socket) {
    assert_eq!(next_json(socket).await.unwrap()["type"], "ready");
}

async fn setup_call(socket: &mut Socket, request: Value) -> Value {
    let envelope = json!({"protocol": PROTOCOL, "requestId": "r", "request": request});
    socket
        .send(Message::Text(
            json!({"type": "setupRequest", "envelope": envelope})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let answer = next_json(socket).await.unwrap();
    assert_eq!(answer["type"], "setupResponse");
    answer["envelope"]["outcome"].clone()
}

#[tokio::test]
async fn the_main_surface_cannot_send_a_setup_request() {
    let bridge = Bridge::start().await;
    for surface in [None, Some("main")] {
        let mut socket = bridge.open(surface).await;
        ready(&mut socket).await;
        let envelope = json!({"protocol": PROTOCOL, "requestId": "r", "request": {"kind": "createProject", "name": "X"}});
        socket
            .send(Message::Text(
                json!({"type": "setupRequest", "envelope": envelope})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        assert_eq!(next_json(&mut socket).await, None);
    }
    bridge.finish().await;
}

#[tokio::test]
async fn the_setup_surface_cannot_send_ordinary_requests_or_subscribe() {
    let bridge = Bridge::start().await;
    let mut socket = bridge.open(Some("setup")).await;
    ready(&mut socket).await;
    let envelope =
        json!({"protocol": PROTOCOL, "requestId": "r", "request": {"kind": "bootstrap"}});
    socket
        .send(Message::Text(
            json!({"type": "request", "envelope": envelope})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    assert_eq!(next_json(&mut socket).await, None);
    let mut socket = bridge.open(Some("setup")).await;
    ready(&mut socket).await;
    socket
        .send(Message::Text(
            json!({"type": "subscribe"}).to_string().into(),
        ))
        .await
        .unwrap();
    assert_eq!(next_json(&mut socket).await, None);
    let mut socket = bridge.open(Some("elsewhere")).await;
    assert_eq!(next_json(&mut socket).await, None);
    bridge.finish().await;
}

#[tokio::test]
async fn the_setup_surface_accepts_a_sqlite_file_in_the_data_folder_and_refuses_everything_else() {
    let bridge = Bridge::start().await;
    let mut socket = bridge.open(Some("setup")).await;
    ready(&mut socket).await;
    let outcome = setup_call(
        &mut socket,
        json!({"kind": "createProject", "name": "Mine"}),
    )
    .await;
    let project = outcome["response"]["project"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    // Over the surface, the chooser answers with a fixture file, never a dialog.
    let outcome = setup_call(
        &mut socket,
        json!({"kind": "chooseFile", "purpose": "sqliteFile"}),
    )
    .await;
    let file = outcome["response"]["path"].as_str().unwrap().to_owned();
    assert!(file.starts_with(bridge.dir.path().to_str().unwrap()));
    let draft = |endpoint: Value| {
        json!({"connectionId": null, "projectId": project, "baseRevision": null, "name": "Local file",
               "environment": "sandbox", "endpoint": endpoint, "restrictedColumns": []})
    };
    let secrets = json!({"password": {"kind": "keep"}, "sshPassphrase": {"kind": "keep"}});
    let check = |endpoint: Value| json!({"kind": "checkDraft", "draft": draft(endpoint), "secrets": secrets});
    let outcome = setup_call(&mut socket, check(json!({"kind": "sqlite", "path": file}))).await;
    assert_eq!(
        outcome["response"]["report"]["outcome"], "connected",
        "{outcome}"
    );
    let save = json!({"kind": "saveDraft", "draft": draft(json!({"kind": "sqlite", "path": file})),
        "secrets": secrets, "acceptDifferentDatabase": false, "keepSecretsForSessionOnly": false});
    let outcome = setup_call(&mut socket, save).await;
    assert_eq!(
        outcome["response"]["connection"]["userDefined"], true,
        "{outcome}"
    );
    // A file outside the data folder, a foreign server and SSH are all refused, before any connection.
    let outside = tempfile::tempdir().unwrap();
    let elsewhere = outside.path().join("x.sqlite");
    std::fs::write(&elsewhere, b"").unwrap();
    let server = |host: &str, port: u16, ssh: Value| {
        json!({"kind": "postgres", "server": {"host": host, "port": port, "database": "app", "schema": null,
            "user": "u", "tls": {"kind": "verify", "caFile": null}, "ssh": ssh}})
    };
    for endpoint in [
        json!({"kind": "sqlite", "path": elsewhere.to_string_lossy()}),
        server("db.example.com", 5432, Value::Null),
        server("127.0.0.1", 1, Value::Null),
        server(
            "127.0.0.1",
            1,
            json!({"host": "jump.test", "port": 22, "user": "me",
            "hostKey": "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/AbCdE", "auth": {"kind": "agent"}}),
        ),
    ] {
        let outcome = setup_call(&mut socket, check(endpoint.clone())).await;
        assert_eq!(
            outcome["error"]["code"], "PERMISSION_DENIED",
            "{endpoint}: {outcome}"
        );
    }
    bridge.finish().await;
}

fn server_endpoint(host: &str, port: u16, tls: TlsPolicy) -> ServerEndpoint {
    ServerEndpoint {
        host: host.to_owned(),
        port,
        database: "app".into(),
        schema: None,
        user: "u".into(),
        tls,
        ssh: None,
    }
}

#[cfg(unix)]
#[test]
fn a_link_that_leaves_the_data_folder_is_refused() {
    let data = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let real = outside.path().join("real.sqlite");
    std::fs::write(&real, b"").unwrap();
    std::fs::write(data.path().join("inside.sqlite"), b"").unwrap();
    let link = |name: &str, to: &std::path::Path| {
        let path = data.path().join(name);
        std::os::unix::fs::symlink(to, &path).unwrap();
        path
    };
    let policy = FixtureEndpoints::new(data.path(), None);
    let allowed = |path: std::path::PathBuf| policy.permit(&Endpoint::Sqlite { path }).is_ok();
    assert!(allowed(data.path().join("inside.sqlite")));
    assert!(allowed(data.path().join("not-yet.sqlite")));
    assert!(allowed(link("near", &data.path().join("inside.sqlite"))));
    assert!(!allowed(link("far", &real)));
    assert!(!allowed(link("nowhere", &outside.path().join("missing"))));
}

#[test]
#[ignore = "needs a server"]
fn the_policy_allows_exactly_the_running_fixture_servers() {
    let servers = Servers::from_env().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let policy = FixtureEndpoints::new(dir.path(), Some(servers.clone()));
    let verify = || TlsPolicy::Verify { ca_file: None };
    let (pg, my) = (&servers.postgres, &servers.mysql);
    assert!(
        policy
            .permit(&Endpoint::Postgres(server_endpoint(
                &pg.host,
                pg.port,
                verify()
            )))
            .is_ok()
    );
    assert!(
        policy
            .permit(&Endpoint::Mysql(server_endpoint(
                &my.host,
                my.port,
                verify()
            )))
            .is_ok()
    );
    // The right address for the wrong engine, another port, another host.
    assert!(
        policy
            .permit(&Endpoint::Mysql(server_endpoint(
                &pg.host,
                pg.port,
                verify()
            )))
            .is_err()
    );
    assert!(
        policy
            .permit(&Endpoint::Postgres(server_endpoint(
                &pg.host,
                pg.port + 1,
                verify()
            )))
            .is_err()
    );
    assert!(
        policy
            .permit(&Endpoint::Postgres(server_endpoint(
                "example.com",
                pg.port,
                verify()
            )))
            .is_err()
    );
    // Only the fixture certificates, or a file inside the data folder.
    for ca in [&servers.ca_file, &servers.other_ca_file] {
        let tls = TlsPolicy::Verify {
            ca_file: Some(ca.clone()),
        };
        assert!(
            policy
                .permit(&Endpoint::Postgres(server_endpoint(&pg.host, pg.port, tls)))
                .is_ok()
        );
    }
    let tls = TlsPolicy::Verify {
        ca_file: Some("/etc/ssl/cert.pem".into()),
    };
    assert!(
        policy
            .permit(&Endpoint::Postgres(server_endpoint(&pg.host, pg.port, tls)))
            .is_err()
    );
    assert!(
        policy
            .permit(&Endpoint::Postgres(server_endpoint(
                &pg.host,
                pg.port,
                TlsPolicy::LoopbackOnly
            )))
            .is_err()
    );
    // SQLite: inside the data folder yes, a traversal or another folder no.
    let inside = dir.path().join("a.sqlite");
    assert!(policy.permit(&Endpoint::Sqlite { path: inside }).is_ok());
    let traversal = dir.path().join("..").join("a.sqlite");
    assert!(
        policy
            .permit(&Endpoint::Sqlite { path: traversal })
            .is_err()
    );
    assert!(
        policy
            .permit(&Endpoint::Sqlite {
                path: "/etc/hosts".into()
            })
            .is_err()
    );
    assert!(
        policy
            .permit(&Endpoint::Sqlite {
                path: "relative.sqlite".into()
            })
            .is_err()
    );
    // Without servers nothing remote is allowed.
    let none = FixtureEndpoints::new(dir.path(), None);
    assert!(
        none.permit(&Endpoint::Postgres(server_endpoint(
            &pg.host,
            pg.port,
            verify()
        )))
        .is_err()
    );
}
