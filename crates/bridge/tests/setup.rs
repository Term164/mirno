#![allow(clippy::unwrap_used, clippy::expect_used)]

//! The bridge serves setup only for fixtures.

mod common;

use common::{Bridge, Socket, call};
use mirno_bridge::FixtureEndpoints;
use mirno_core::EndpointPolicy;
use mirno_drivers::{Endpoint, ServerEndpoint, TlsPolicy};
use mirno_fixtures::Servers;
use serde_json::{Value, json};

async fn setup_call(socket: &mut Socket, request: Value) -> Value {
    call(socket, "setup", request).await
}

#[tokio::test]
async fn the_setup_surface_accepts_a_sqlite_file_in_the_data_folder_and_refuses_everything_else() {
    let bridge = Bridge::start().await;
    let mut socket = bridge.ready(Some("setup")).await;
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
    let secrets = json!({"password": {"kind": "keep"}, "changePassword": {"kind": "keep"}, "sshPassphrase": {"kind": "keep"}});
    let check = |endpoint: Value| json!({"kind": "checkDraft", "draft": draft(endpoint), "secrets": secrets});
    let outcome = setup_call(&mut socket, check(json!({"kind": "sqlite", "path": file}))).await;
    assert_eq!(
        outcome["response"]["report"]["outcome"], "connected",
        "{outcome}"
    );
    let save = json!({"kind": "saveDraft", "draft": draft(json!({"kind": "sqlite", "path": file})),
        "secrets": secrets, "acceptDatabase": null, "keepSecretsForSessionOnly": false});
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
            "user": "u", "changeUser": null, "tls": {"kind": "verify", "caFile": null}, "ssh": ssh}})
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
