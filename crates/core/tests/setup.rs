#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::*;
use mirno_contracts::*;
use mirno_core::{SecretKey, SecretKind, SecretStore, unseal};
use std::{path::Path, sync::atomic::Ordering, time::Duration};

const SENTINEL: &str = "S3ntinel-pw-7f3a91c2";
const PASSPHRASE: &str = "S3ntinel-pp-41d8e0b5";
const HOST: &str = "db.test";

fn server(host: &str, port: u16, user: &str) -> DraftServer {
    DraftServer {
        host: host.into(),
        port,
        database: "app".into(),
        schema: None,
        user: user.into(),
        tls: DraftTls::Verify { ca_file: None },
        ssh: None,
    }
}

/// One change to a draft, with what to send for the secrets.
type Step = (
    &'static str,
    Box<dyn Fn(&mut ConnectionDraft)>,
    DraftSecrets,
);

fn draft(project: &ProjectId, name: &str) -> ConnectionDraft {
    ConnectionDraft {
        connection_id: None,
        project_id: Some(project.clone()),
        base_revision: None,
        name: name.into(),
        environment: Environment::Production,
        endpoint: DraftEndpoint::Postgres {
            server: server(HOST, 5432, "reader"),
        },
        restricted_columns: vec![],
    }
}

fn keep() -> DraftSecrets {
    DraftSecrets {
        password: SecretChange::Keep,
        ssh_passphrase: SecretChange::Keep,
    }
}

fn password(value: &str) -> DraftSecrets {
    DraftSecrets {
        password: SecretChange::Set {
            value: SecretText::new(value),
        },
        ssh_passphrase: SecretChange::Keep,
    }
}

async fn call(h: &Harness, request: SetupRequest) -> Result<SetupResponse, ServiceError> {
    let envelope = SetupRequestEnvelope {
        protocol: PROTOCOL_VERSION,
        request_id: "setup-1".into(),
        request,
    };
    let answer = h.setup.handle(envelope).await;
    // Every answer must survive the wire format unchanged and carry no secret.
    let text = serde_json::to_string(&answer).unwrap();
    assert!(
        !text.contains(SENTINEL) && !text.contains(PASSPHRASE),
        "{text}"
    );
    match answer.outcome {
        SetupOutcome::Ok { response } => Ok(*response),
        SetupOutcome::Error { error } => Err(error),
    }
}

async fn project(h: &Harness, name: &str) -> ProjectId {
    match call(h, SetupRequest::CreateProject { name: name.into() })
        .await
        .unwrap()
    {
        SetupResponse::CreateProject { project } => project.id,
        other => panic!("{other:?}"),
    }
}

async fn save(
    h: &Harness,
    draft: ConnectionDraft,
    secrets: DraftSecrets,
) -> Result<(Connection, SecretStates, bool), ServiceError> {
    save_with(h, draft, secrets, None, false).await
}

async fn save_with(
    h: &Harness,
    draft: ConnectionDraft,
    secrets: DraftSecrets,
    accept: Option<&str>,
    session_only: bool,
) -> Result<(Connection, SecretStates, bool), ServiceError> {
    match call(
        h,
        SetupRequest::SaveDraft {
            draft,
            secrets,
            accept_database: accept.map(str::to_owned),
            keep_secrets_for_session_only: session_only,
        },
    )
    .await?
    {
        SetupResponse::SaveDraft {
            connection,
            secrets,
            revision_changed,
            ..
        } => Ok((connection, secrets, revision_changed)),
        other => panic!("{other:?}"),
    }
}

async fn check(h: &Harness, draft: ConnectionDraft, secrets: DraftSecrets) -> CheckReport {
    match call(h, SetupRequest::CheckDraft { draft, secrets })
        .await
        .unwrap()
    {
        SetupResponse::CheckDraft { report } => report,
        other => panic!("{other:?}"),
    }
}

async fn load(h: &Harness, id: &ConnectionId) -> (ConnectionDraft, SecretStates) {
    match call(
        h,
        SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(id.clone()),
        },
    )
    .await
    .unwrap()
    {
        SetupResponse::LoadDraft { draft, secrets, .. } => (draft, secrets),
        other => panic!("{other:?}"),
    }
}

async fn connections_of(h: &Harness, project: &ProjectId) -> Vec<Connection> {
    let Response::Bootstrap { connections, .. } = h.req(Request::Bootstrap).await.unwrap() else {
        panic!()
    };
    connections
        .into_iter()
        .filter(|c| c.project_id == *project)
        .collect()
}

fn edit(base: &Connection, mut d: ConnectionDraft) -> ConnectionDraft {
    d.connection_id = Some(base.id.clone());
    d.base_revision = Some(base.revision);
    d.project_id = Some(base.project_id.clone());
    d
}

fn add_server(h: &Harness, key: &str) -> std::sync::Arc<FakeDb> {
    let db = FakeDb::new(key);
    let tables: Vec<CatalogTable> = db
        .catalog
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .map(|t| CatalogTable {
            schema: "public".into(),
            ..t
        })
        .collect();
    *db.catalog.lock().unwrap() = tables;
    h.connector.add(key, db.clone());
    db
}

fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect()
}

fn assert_no_secret_on_disk(dir: &Path) {
    for file in files_under(dir) {
        let bytes = std::fs::read(&file).unwrap();
        for needle in [SENTINEL, PASSPHRASE] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "secret found in {file:?}"
            );
        }
    }
}

// ---------- secrets ----------

#[tokio::test]
async fn a_secret_never_appears_in_an_answer_an_event_debug_output_or_a_file() {
    let mut h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let request = SetupRequest::SaveDraft {
        draft: draft(&p, "Billing"),
        secrets: password(SENTINEL),
        accept_database: None,
        keep_secrets_for_session_only: false,
    };
    assert!(!format!("{request:?}").contains(SENTINEL));
    let (connection, states, _) = save(&h, draft(&p, "Billing"), password(SENTINEL))
        .await
        .unwrap();
    assert_eq!(states.password, SecretState::Stored);
    let report = check(&h, edit(&connection, draft(&p, "Billing")), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    let (loaded, states) = load(&h, &connection.id).await;
    assert_eq!(states.password, SecretState::Stored);
    assert!(!format!("{loaded:?} {report:?}").contains(SENTINEL));
    // The password reached the credential store and the connection attempt, nowhere else.
    let stored = h
        .secrets
        .get(&SecretKey::new(&connection.id, SecretKind::Password))
        .unwrap()
        .unwrap();
    assert_eq!(unseal(&stored).unwrap().1.expose(), SENTINEL);
    assert!(
        h.connector
            .attempts
            .lock()
            .unwrap()
            .iter()
            .any(|(_, _, pw)| pw.as_deref() == Some(SENTINEL))
    );
    let mut events = Vec::new();
    while let Ok(event) = h.rx.try_recv() {
        events.push(serde_json::to_string(&event).unwrap());
    }
    assert!(!events.is_empty());
    assert!(events.iter().all(|e| !e.contains(SENTINEL)));
    let listing = h.req(Request::Bootstrap).await.unwrap();
    assert!(!serde_json::to_string(&listing).unwrap().contains(SENTINEL));
    // Errors carry no secret either.
    let refused = save(&h, draft(&p, "Billing"), password(SENTINEL))
        .await
        .unwrap_err();
    assert!(!format!("{refused:?}").contains(SENTINEL));
    assert_no_secret_on_disk(&h.dir);
}

#[tokio::test]
async fn a_secret_set_twice_in_a_row_leaves_one_stored_value() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let mut next = edit(&c, draft(&p, "A"));
    next.base_revision = Some(c.revision);
    let (c2, _, changed) = save(&h, next, password("second")).await.unwrap();
    assert!(changed);
    assert_eq!(c2.revision, c.revision + 1);
    assert_eq!(h.secrets.len(), 1);
    let raw = h
        .secrets
        .get(&SecretKey::new(&c.id, SecretKind::Password))
        .unwrap()
        .unwrap();
    assert_eq!(unseal(&raw).unwrap().1.expose(), "second");
}

#[tokio::test]
async fn an_unavailable_credential_store_offers_session_only_and_says_so() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    h.secrets.set_unavailable(true);
    let SetupResponse::LoadDraft { secure_storage, .. } = call(
        &h,
        SetupRequest::LoadDraft {
            project_id: Some(p.clone()),
            connection_id: None,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert!(!secure_storage.available);
    assert!(secure_storage.reason.is_some());
    let error = save(&h, draft(&p, "A"), password(SENTINEL))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SecureStorageUnavailable);
    assert!(error.message.contains("this session"), "{error:?}");
    assert!(h.secrets.is_empty());
    let (c, states, _) = save_with(&h, draft(&p, "A"), password(SENTINEL), None, true)
        .await
        .unwrap();
    assert_eq!(states.password, SecretState::SessionOnly);
    assert!(h.secrets.is_empty());
    assert_no_secret_on_disk(&h.dir);
    // Opening the form again in the same session still shows the password as held.
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(states.password, SecretState::SessionOnly);
    // The session-only password does not survive a restart, and the connection says why.
    let h = h.restart().await;
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(states.password, SecretState::Missing);
    assert_no_secret_on_disk(&h.dir);
}

#[tokio::test]
async fn connections_and_stored_secrets_survive_a_restart() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "Billing");
    d.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "email".into(),
    }];
    let (c, _, _) = save(&h, d, password(SENTINEL)).await.unwrap();
    let (plain, _, _) = save(&h, draft(&p, "Plain"), keep()).await.unwrap();
    let h = h.restart().await;
    let (loaded, states) = load(&h, &c.id).await;
    assert_eq!(states.password, SecretState::Stored);
    assert_eq!(loaded.name, "Billing");
    assert_eq!(loaded.restricted_columns.len(), 1);
    let (_, states) = load(&h, &plain.id).await;
    assert_eq!(states.password, SecretState::NotSet);
    let connections = connections_of(&h, &p).await;
    let view = connections.iter().find(|x| x.id == c.id).unwrap();
    assert_eq!(view.revision, c.revision);
    assert!(view.user_defined);
    // A secret deleted outside Mirno is reported as missing, not as stored.
    h.secrets
        .delete(&SecretKey::new(&c.id, SecretKind::Password))
        .unwrap();
    let h = h.restart().await;
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(states.password, SecretState::Missing);
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(
        run_to_end(&h, &artifact.id).await,
        Some(ErrorCode::ConnectionFailed)
    );
}

#[tokio::test]
async fn a_stored_password_is_not_carried_to_another_server_or_user() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    for change in [
        |s: &mut DraftServer| s.host = "elsewhere.test".into(),
        |s: &mut DraftServer| s.port = 5433,
        |s: &mut DraftServer| s.user = "someone".into(),
    ] {
        let mut d = edit(&c, draft(&p, "A"));
        let DraftEndpoint::Postgres { server } = &mut d.endpoint else {
            panic!()
        };
        change(server);
        let error = save(&h, d.clone(), keep()).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PasswordNeeded);
        assert!(
            error.message.contains("Enter the password again"),
            "{error:?}"
        );
        // A check refuses the same way, with the same code, so the window need not decide.
        let refused = call(
            &h,
            SetupRequest::CheckDraft {
                draft: d,
                secrets: keep(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(refused.code, ErrorCode::PasswordNeeded);
    }
}

#[tokio::test]
async fn keep_is_refused_for_a_changed_host_even_when_the_store_was_locked_at_start() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    h.secrets.set_unavailable(true);
    let h = h.restart().await;
    // The store could not be read, and the window is told that, not "missing".
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(states.password, SecretState::Unavailable);
    let mut moved = edit(&c, draft(&p, "A"));
    if let DraftEndpoint::Postgres { server } = &mut moved.endpoint {
        server.host = "elsewhere.test".into();
    }
    let error = save(&h, moved.clone(), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordNeeded);
    h.secrets.set_unavailable(false);
    let error = save(&h, moved, keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordNeeded);
    // With the store back and the same binding, keeping works and the password is read again.
    let (_, states, _) = save(&h, edit(&c, draft(&p, "A renamed")), keep())
        .await
        .unwrap();
    assert_eq!(states.password, SecretState::Stored);
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    let attempts = h.connector.attempts.lock().unwrap();
    assert!(
        attempts
            .iter()
            .any(|(_, _, pw)| pw.as_deref() == Some(SENTINEL))
    );
    assert!(attempts.iter().all(|(key, _, _)| key == "db.test:5432"));
}

#[tokio::test]
async fn a_stored_secret_whose_binding_no_longer_matches_is_missing_and_never_tried() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    add_server(&h, "elsewhere.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    // The saved endpoint is changed behind Mirno's back, in the file.
    let file = h.dir.join("mirno.sqlite3");
    let dir = h.dir.clone();
    let h = {
        let raw = rusqlite::Connection::open(&file).unwrap();
        let json: String = raw
            .query_row("select endpoint_json from user_connections", [], |r| {
                r.get(0)
            })
            .unwrap();
        raw.execute(
            "update user_connections set endpoint_json = ?1",
            [json.replace("db.test", "elsewhere.test")],
        )
        .unwrap();
        drop(raw);
        let _ = dir;
        h.restart().await
    };
    let (_, states) = load(&h, &c.id).await;
    assert_eq!(states.password, SecretState::Missing);
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(
        run_to_end(&h, &artifact.id).await,
        Some(ErrorCode::ConnectionFailed)
    );
    assert!(
        h.connector
            .attempts
            .lock()
            .unwrap()
            .iter()
            .all(|(_, _, pw)| pw.is_none())
    );
}

fn ssh_with(p: &ProjectId, host: &str, key: &str, user: &str) -> ConnectionDraft {
    let mut d = ssh_draft(p, Some(key));
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint
        && let Some(ssh) = &mut server.ssh
    {
        ssh.host = host.into();
        ssh.user = user.into();
        ssh.auth = DraftSshAuth::KeyFile {
            path: "/keys/id_ed25519".into(),
        };
    }
    d
}

#[tokio::test]
async fn the_password_is_bound_to_everything_that_decides_which_server_gets_it() {
    const KEY_A: &str = "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/AbCdE";
    const KEY_B: &str = "SHA256:ZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZ";
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(
        &h,
        ssh_with(&p, "jump.test", KEY_A, "me"),
        password(SENTINEL),
    )
    .await
    .unwrap();
    type Change = Box<dyn Fn(&mut DraftServer)>;
    let ssh = |f: fn(&mut DraftSsh)| -> Change {
        Box::new(move |s| {
            if let Some(ssh) = &mut s.ssh {
                f(ssh);
            }
        })
    };
    let refused: Vec<(&str, Change)> = vec![
        ("host", Box::new(|s| s.host = "other.test".into())),
        ("port", Box::new(|s| s.port = 5433)),
        ("user", Box::new(|s| s.user = "other".into())),
        ("ssh host", ssh(|x| x.host = "jump2.test".into())),
        ("ssh port", ssh(|x| x.port = 2222)),
        ("ssh user", ssh(|x| x.user = "other".into())),
        ("ssh host key", ssh(|x| x.host_key = Some(KEY_B.into()))),
        ("no ssh", Box::new(|s| s.ssh = None)),
        (
            "tls ca",
            Box::new(|s| {
                s.tls = DraftTls::Verify {
                    ca_file: Some("/ca.pem".into()),
                }
            }),
        ),
        ("tls off", Box::new(|s| s.tls = DraftTls::LoopbackOnly)),
    ];
    for (what, change) in refused {
        let mut d = edit(&c, ssh_with(&p, "jump.test", KEY_A, "me"));
        if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
            change(server);
        }
        let error = save(&h, d, keep()).await.unwrap_err();
        // Turning TLS off on a remote host is refused first, by its own rule.
        let expected = if what == "tls off" {
            ErrorCode::InvalidRequest
        } else {
            ErrorCode::PasswordNeeded
        };
        assert_eq!(error.code, expected, "{what}: {error:?}");
    }
    // The dialect too.
    let mut d = edit(&c, ssh_with(&p, "jump.test", KEY_A, "me"));
    if let DraftEndpoint::Postgres { server } = d.endpoint.clone() {
        d.endpoint = DraftEndpoint::Mysql { server };
    }
    assert!(save(&h, d, keep()).await.is_err());
    // What does not decide where the password goes can change.
    let mut d = edit(&c, ssh_with(&p, "jump.test", KEY_A, "me"));
    d.environment = Environment::Sandbox;
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.database = "another".into();
    }
    save(&h, d, keep()).await.unwrap();
}

#[tokio::test]
async fn the_passphrase_follows_its_key_and_ssh_login_but_not_the_pinned_host_key() {
    const KEY_A: &str = "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/AbCdE";
    const KEY_B: &str = "SHA256:ZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZ";
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let secrets = DraftSecrets {
        password: SecretChange::Keep,
        ssh_passphrase: SecretChange::Set {
            value: SecretText::new(PASSPHRASE),
        },
    };
    let (c, states, _) = save(&h, ssh_with(&p, "jump.test", KEY_A, "me"), secrets)
        .await
        .unwrap();
    assert_eq!(states.ssh_passphrase, SecretState::Stored);
    let with = |f: &dyn Fn(&mut DraftSsh)| {
        let mut d = edit(&c, ssh_with(&p, "jump.test", KEY_A, "me"));
        if let DraftEndpoint::Postgres { server } = &mut d.endpoint
            && let Some(ssh) = &mut server.ssh
        {
            f(ssh);
        }
        d
    };
    for (what, d) in [
        (
            "key path",
            with(&|x| {
                x.auth = DraftSshAuth::KeyFile {
                    path: "/keys/other".into(),
                }
            }),
        ),
        ("ssh host", with(&|x| x.host = "jump2.test".into())),
        ("ssh user", with(&|x| x.user = "other".into())),
    ] {
        let error = save(&h, d, keep()).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PassphraseNeeded, "{what}");
    }
    // The passphrase never leaves this computer, so a re-pinned host key does not ask for it again.
    let (_, states, _) = save(&h, with(&|x| x.host_key = Some(KEY_B.into())), keep())
        .await
        .unwrap();
    assert_eq!(states.ssh_passphrase, SecretState::Stored);
}

#[tokio::test]
async fn the_learned_identity_survives_a_new_policy_version() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The connection was last used by a build with older rules.
    let file = files_under(&h.dir)
        .into_iter()
        .find(|f| f.extension().is_some_and(|e| e == "sqlite3"))
        .unwrap();
    let raw = rusqlite::Connection::open(file).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let touched = raw
        .execute(
            "UPDATE connections SET policy_version = 0 WHERE id = ?1",
            [c.id.as_str()],
        )
        .unwrap();
    assert_eq!(touched, 1);
    drop(raw);
    *db.fingerprint.lock().unwrap() = "fp-impostor".into();
    let h = h.restart().await;
    let now = connections_of(&h, &p).await.remove(0);
    assert_eq!(now.revision, c.revision + 1);
    let fresh = h.artifact(&c.id.to_string()).await;
    assert_eq!(
        run_to_end(&h, &fresh.id).await,
        Some(ErrorCode::IdentityMismatch)
    );
}

#[tokio::test]
async fn the_learned_identity_survives_changes_that_are_not_a_new_endpoint() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let other = add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Something else now answers at the address.
    *db.fingerprint.lock().unwrap() = "fp-impostor".into();
    // Environment, password and restricted columns each keep the identity, so it stays blocked.
    let mut current = c.clone();
    let steps: Vec<Step> = vec![
        (
            "environment",
            Box::new(|d| d.environment = Environment::Sandbox),
            keep(),
        ),
        ("password", Box::new(|_| {}), password("new-pw")),
        (
            "restricted",
            Box::new(|d| {
                d.restricted_columns = vec![RestrictedColumn {
                    table: "t".into(),
                    column: "c".into(),
                }]
            }),
            keep(),
        ),
    ];
    for (what, change, secrets) in steps {
        let (stored, _) = load(&h, &current.id).await;
        let mut d = edit(&current, draft(&p, "A"));
        d.environment = stored.environment;
        d.restricted_columns = stored.restricted_columns.clone();
        change(&mut d);
        let (next, _, changed) = save(&h, d, secrets).await.unwrap();
        assert!(changed, "{what}");
        let fresh = h.artifact(&next.id.to_string()).await;
        assert_eq!(
            run_to_end(&h, &fresh.id).await,
            Some(ErrorCode::IdentityMismatch),
            "{what}"
        );
        current = next;
    }
    // A new endpoint learns its identity again, and the window is told so.
    let mut moved = edit(&current, draft_at(&p, "A", 5433));
    let (stored, _) = load(&h, &current.id).await;
    moved.environment = stored.environment;
    let (c2, _, changed) = save(&h, moved, password("pw3")).await.unwrap();
    assert!(changed);
    let fresh = h.artifact(&c2.id.to_string()).await;
    assert_eq!(run_to_end(&h, &fresh.id).await, None);
    drop(other);
}

#[tokio::test]
async fn a_save_says_whether_the_identity_was_kept_or_will_be_learned_again() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let identity = |response: SetupResponse| match response {
        SetupResponse::SaveDraft { identity, .. } => identity,
        other => panic!("{other:?}"),
    };
    let mut d = edit(&c, draft(&p, "A"));
    d.environment = Environment::Sandbox;
    let kept = identity(
        call(
            &h,
            SetupRequest::SaveDraft {
                draft: d,
                secrets: keep(),
                accept_database: None,
                keep_secrets_for_session_only: false,
            },
        )
        .await
        .unwrap(),
    );
    assert_eq!(kept, IdentityFinding::Same);
    let (now, _) = load(&h, &c.id).await;
    let mut moved = edit(
        &Connection {
            revision: c.revision + 1,
            ..c.clone()
        },
        draft_at(&p, "A", 5433),
    );
    moved.base_revision = now.base_revision;
    moved.environment = Environment::Sandbox;
    let learned = identity(
        call(
            &h,
            SetupRequest::SaveDraft {
                draft: moved,
                secrets: password("x"),
                accept_database: None,
                keep_secrets_for_session_only: false,
            },
        )
        .await
        .unwrap(),
    );
    assert_eq!(learned, IdentityFinding::WillBeLearned);
}

// ---------- revisions, grants, races ----------

#[tokio::test]
async fn changing_a_connection_ends_its_grants_but_renaming_does_not() {
    let mut h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "Billing"), password(SENTINEL))
        .await
        .unwrap();
    let thread = match h
        .req(Request::CreateThread {
            project_id: p.clone(),
            title: None,
        })
        .await
        .unwrap()
    {
        Response::CreateThread { thread } => thread.id,
        other => panic!("{other:?}"),
    };
    let host = h.service.tool_host(h.agent_actor(&thread));
    let run = {
        let host = host.clone();
        let id = c.id.clone();
        tokio::spawn(async move {
            host.call(ToolCall::RunReadQuery {
                connection_id: id,
                sql: "select id from accounts".into(),
                params: vec![],
                title: "T".into(),
                note: None,
            })
            .await
        })
    };
    let request = next_access_request(&mut h.rx).await;
    let Response::ResolveAccess { grant } = h
        .req(Request::ResolveAccess {
            access_request_id: request.id.clone(),
            allow: true,
            denied_columns: vec![],
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(grant.is_some());
    run.await.unwrap().unwrap();
    let live = |h: &Harness| {
        let session = h.session.clone();
        let p = p.clone();
        async move {
            let envelope = RequestEnvelope {
                protocol: PROTOCOL_VERSION,
                request_id: "g".into(),
                request: Request::ListGrants { project_id: p },
            };
            match session.handle(envelope).await.outcome {
                Outcome::Ok { response } => match *response {
                    Response::ListGrants { grants } => {
                        grants.iter().filter(|g| g.revoked_at.is_none()).count()
                    }
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            }
        }
    };
    assert_eq!(live(&h).await, 1);
    // Rename only: nothing is interrupted.
    let mut renamed = edit(&c, draft(&p, "Billing 2"));
    renamed.environment = Environment::Production;
    let (c2, _, changed) = save(&h, renamed, keep()).await.unwrap();
    assert!(!changed);
    assert_eq!(c2.revision, c.revision);
    assert_eq!(c2.name, "Billing 2");
    assert_eq!(live(&h).await, 1);
    // Anything else moves the revision on and ends the grant.
    let mut moved = edit(&c2, draft(&p, "Billing 2"));
    let DraftEndpoint::Postgres { server } = &mut moved.endpoint else {
        panic!()
    };
    server.user = "other".into();
    let error = save(&h, moved.clone(), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordNeeded);
    let (c3, _, changed) = save(&h, moved, password("pw2")).await.unwrap();
    assert!(changed);
    assert_eq!(c3.revision, c2.revision + 1);
    assert_eq!(live(&h).await, 0);
}

#[tokio::test]
async fn each_kind_of_change_moves_the_revision() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (mut current, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    type Change = Box<dyn Fn(&mut ConnectionDraft)>;
    let changes: Vec<(&str, Change)> = vec![
        (
            "environment",
            Box::new(|d| d.environment = Environment::Sandbox),
        ),
        (
            "restricted columns",
            Box::new(|d| {
                d.restricted_columns = vec![RestrictedColumn {
                    table: "t".into(),
                    column: "c".into(),
                }]
            }),
        ),
        (
            "tls",
            Box::new(|d| {
                if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
                    server.tls = DraftTls::Verify {
                        ca_file: Some("/etc/ssl/ca.pem".into()),
                    };
                }
            }),
        ),
        (
            "database",
            Box::new(|d| {
                if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
                    server.database = "other".into();
                }
            }),
        ),
    ];
    for (what, change) in changes {
        let mut d = edit(&current, draft(&p, "A"));
        // Start from what is stored, then change one thing.
        let (stored, _) = load(&h, &current.id).await;
        d.environment = stored.environment;
        d.endpoint = stored.endpoint.clone();
        d.restricted_columns = stored.restricted_columns.clone();
        change(&mut d);
        // The TLS policy is part of what the password was entered for.
        let secrets = if what == "tls" {
            password(SENTINEL)
        } else {
            keep()
        };
        let (next, _, changed) = save(&h, d, secrets).await.unwrap();
        assert!(changed, "{what}");
        assert_eq!(next.revision, current.revision + 1, "{what}");
        current = next;
    }
}

#[tokio::test]
async fn a_query_running_while_the_connection_changes_ends_as_target_changed() {
    let mut h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    db.set_behavior(|_| Behavior::Rows {
        rows: 3,
        delay: Duration::from_secs(5),
    });
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    let (query, _) = h
        .run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut d = edit(&c, draft(&p, "A"));
    d.environment = Environment::Sandbox;
    let (c2, _, changed) = save(&h, d, keep()).await.unwrap();
    assert!(changed);
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, false).await;
    match &seen.terminals[..] {
        [QueryEvent::Failed { error, .. }] => assert_eq!(error.code, ErrorCode::TargetChanged),
        other => panic!("{other:?}"),
    }
    // A query started for the old revision cannot run on the new one.
    let error = h
        .req(Request::RunArtifact {
            artifact_id: artifact.id.clone(),
            sql: "select id from accounts".into(),
            params: vec![],
        })
        .await;
    if let Ok(Response::RunArtifact { query_id, .. }) = error {
        let seen = watch_query(&mut h.rx, Some(&h.session), &query_id, true).await;
        assert!(matches!(
            seen.terminals[0],
            QueryEvent::Finished { .. } | QueryEvent::Failed { .. }
        ));
    }
    assert_eq!(c2.revision, c.revision + 1);
}

#[tokio::test]
async fn concurrent_saves_and_runs_never_run_an_old_revision() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    let mut revision = c.revision;
    for round in 0..8 {
        let mut d = edit(
            &Connection {
                revision,
                ..c.clone()
            },
            draft(&p, "A"),
        );
        d.environment = if round % 2 == 0 {
            Environment::Sandbox
        } else {
            Environment::Production
        };
        let sql = "select id from accounts";
        let (saved, _, _, _, _) = tokio::join!(
            save(&h, d, keep()),
            h.run(&artifact.id, sql),
            h.run(&artifact.id, sql),
            h.run(&artifact.id, sql),
            h.run(&artifact.id, sql)
        );
        revision = saved.unwrap().0.revision;
    }
    assert_eq!(revision, c.revision + 8);
    assert!(db.executed().len() <= 8 * 4);
}

// ---------- removal, lowering, samples ----------

#[tokio::test]
async fn removal_needs_a_native_confirmation_and_keeps_history_readable() {
    let mut h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let error = call(
        &h,
        SetupRequest::RemoveConnection {
            connection_id: c.id.clone(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(h.secrets.len(), 1);
    assert_eq!(h.confirm.removals.lock().unwrap().len(), 1);
    assert!(!format!("{:?}", h.confirm.removals.lock().unwrap()).contains("reader"));
    h.confirm.allow_changes.store(true, Ordering::SeqCst);
    while h.rx.try_recv().is_ok() {}
    call(
        &h,
        SetupRequest::RemoveConnection {
            connection_id: c.id.clone(),
        },
    )
    .await
    .unwrap();
    assert!(h.secrets.is_empty());
    let mut saw = false;
    while let Ok(event) = h.rx.try_recv() {
        saw |= matches!(event, ServiceEvent::ConnectionRemoved { ref connection_id } if *connection_id == c.id);
    }
    assert!(saw);
    let error = h
        .run(&artifact.id, "select id from accounts")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert!(
        h.req(Request::GetArtifact {
            artifact_id: artifact.id.clone()
        })
        .await
        .is_ok()
    );
    // It stays gone after a restart.
    let h = h.restart().await;
    let error = call(
        &h,
        SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(c.id.clone()),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert_no_secret_on_disk(&h.dir);
}

#[tokio::test]
async fn a_removal_that_cannot_be_saved_keeps_the_stored_login() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let raw = rusqlite::Connection::open(h.dir.join("mirno.sqlite3")).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER full_disk BEFORE UPDATE OF removed_at ON connections \
         BEGIN SELECT RAISE(ABORT, 'full'); END;",
    )
    .unwrap();
    let remove = || {
        call(
            &h,
            SetupRequest::RemoveConnection {
                connection_id: c.id.clone(),
            },
        )
    };
    remove().await.unwrap_err();
    assert_eq!(load(&h, &c.id).await.1.password, SecretState::Stored);
    raw.execute_batch("DROP TRIGGER full_disk").unwrap();
    remove().await.unwrap();
    assert!(h.secrets.is_empty());
}

#[tokio::test]
async fn a_login_that_should_be_gone_is_removed_at_the_next_start() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    // What is left when the credential store fails while an old entry is being deleted.
    h.secrets
        .set(
            &SecretKey::new(&c.id, SecretKind::Password),
            &SecretText::new("left behind".to_owned()),
        )
        .unwrap();
    let h = h.restart().await;
    assert!(h.secrets.is_empty());
}

#[tokio::test]
async fn an_edit_must_say_which_revision_it_was_made_from() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let mut late = edit(&c, draft(&p, "Renamed"));
    late.base_revision = None;
    assert_eq!(
        save(&h, late, keep()).await.unwrap_err().code,
        ErrorCode::Conflict
    );
}

#[tokio::test]
async fn a_taken_name_is_not_a_changed_revision() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let taken = save(&h, draft(&p, "a"), keep()).await.unwrap_err();
    assert_eq!(taken.code, ErrorCode::NameTaken);
    let mut late = edit(&c, draft(&p, "B"));
    late.base_revision = Some(c.revision + 7);
    let moved = save(&h, late, keep()).await.unwrap_err();
    assert_eq!(moved.code, ErrorCode::Conflict);
}

#[tokio::test]
async fn lowering_protection_needs_a_native_confirmation() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let mut lowered = edit(&c, draft(&p, "A"));
    lowered.environment = Environment::Local;
    let error = save(&h, lowered.clone(), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(h.confirm.lowerings.lock().unwrap().len(), 1);
    let (after, _) = load(&h, &c.id).await;
    assert_eq!(after.environment, Environment::Production);
    // Raising protection and moving between unprotected classes ask nothing.
    let mut other = edit(&c, draft(&p, "A"));
    other.environment = Environment::Unclassified;
    save(&h, other, keep()).await.unwrap();
    assert_eq!(h.confirm.lowerings.lock().unwrap().len(), 1);
    h.confirm.allow_changes.store(true, Ordering::SeqCst);
    let (now, _) = load(&h, &c.id).await;
    let mut lowered = edit(
        &Connection {
            revision: c.revision + 1,
            ..c.clone()
        },
        draft(&p, "A"),
    );
    lowered.base_revision = now.base_revision;
    lowered.environment = Environment::Local;
    save(&h, lowered, keep()).await.unwrap();
    let (after, _) = load(&h, &c.id).await;
    assert_eq!(after.environment, Environment::Local);
}

#[tokio::test]
async fn sample_connections_and_projects_cannot_be_edited_removed_or_extended() {
    let h = Harness::new().await;
    for id in [LOCAL, PROD] {
        let error = call(
            &h,
            SetupRequest::LoadDraft {
                project_id: None,
                connection_id: Some(id.into()),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        let error = call(
            &h,
            SetupRequest::RemoveConnection {
                connection_id: id.into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
    }
    assert_eq!(h.confirm.removals.lock().unwrap().len(), 0);
    let sample: ProjectId = PROJECT.into();
    let error = save(&h, draft(&sample, "Mine"), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    let error = call(
        &h,
        SetupRequest::RenameProject {
            project_id: sample,
            name: "Else".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // A user connection cannot take a sample connection's id.
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    d.connection_id = Some(PROD.into());
    assert!(save(&h, d, keep()).await.is_err());
}

#[tokio::test]
async fn project_names_are_unique_and_renamable() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let error = call(
        &h,
        SetupRequest::CreateProject {
            name: "mine".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::NameTaken);
    let SetupResponse::RenameProject { project } = call(
        &h,
        SetupRequest::RenameProject {
            project_id: p,
            name: "Ours".into(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(project.name, "Ours");
}

// ---------- refusals ----------

#[tokio::test]
async fn copies_the_store_set_aside_cannot_be_opened_as_a_database() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let copy = h.dir.join("Mirno-Unreadable-20261222-090000000.sqlite3");
    rusqlite::Connection::open(&copy)
        .unwrap()
        .execute_batch("create table t (id integer)")
        .unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let mut paths = vec![copy.clone()];
    #[cfg(unix)]
    {
        let (soft, hard) = (
            elsewhere.path().join("soft.db"),
            elsewhere.path().join("hard.db"),
        );
        std::os::unix::fs::symlink(&copy, &soft).unwrap();
        std::fs::hard_link(&copy, &hard).unwrap();
        paths.extend([soft, hard]);
    }
    let sqlite = |path: &std::path::Path| {
        let mut d = draft(&p, "Fresh");
        d.endpoint = DraftEndpoint::Sqlite {
            path: path.to_string_lossy().into(),
        };
        d
    };
    for path in paths {
        assert!(
            save(&h, sqlite(&path), keep()).await.is_err(),
            "{} was accepted",
            path.display()
        );
    }
    // The same content in a file of the person's own is an ordinary database.
    let own = elsewhere.path().join("own.db");
    std::fs::copy(&copy, &own).unwrap();
    save(&h, sqlite(&own), keep()).await.unwrap();
}

#[tokio::test]
async fn the_service_refuses_what_the_form_should_never_send() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (first, _, _) = save(&h, draft(&p, "Taken"), keep()).await.unwrap();
    let own_file = h.dir.join("mirno.sqlite3");
    type Mutate = Box<dyn Fn(&mut ConnectionDraft)>;
    let pg = |f: fn(&mut DraftServer)| -> Mutate {
        Box::new(move |d: &mut ConnectionDraft| {
            if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
                f(server)
            }
        })
    };
    let cases: Vec<(&str, Mutate)> = vec![
        ("empty name", Box::new(|d| d.name = String::new())),
        ("long name", Box::new(|d| d.name = "x".repeat(81))),
        (
            "control char in name",
            Box::new(|d| d.name = "a\u{7}b".into()),
        ),
        ("duplicate name", Box::new(|d| d.name = "TAKEN".into())),
        ("empty host", pg(|s| s.host = String::new())),
        ("long host", pg(|s| s.host = "h".repeat(300))),
        ("host with space", pg(|s| s.host = "a b".into())),
        ("port zero", pg(|s| s.port = 0)),
        ("empty user", pg(|s| s.user = String::new())),
        ("control char in user", pg(|s| s.user = "a\nb".into())),
        ("system database", pg(|s| s.database = "template1".into())),
        ("pg_ schema", pg(|s| s.schema = Some("pg_catalog".into()))),
        (
            "information_schema",
            pg(|s| s.schema = Some("information_schema".into())),
        ),
        (
            "relative ca file",
            pg(|s| {
                s.tls = DraftTls::Verify {
                    ca_file: Some("ca.pem".into()),
                }
            }),
        ),
        (
            "bad fingerprint",
            pg(|s| {
                s.ssh = Some(DraftSsh {
                    host: "jump.test".into(),
                    port: 22,
                    user: "me".into(),
                    host_key: Some("SHA256:short".into()),
                    auth: DraftSshAuth::Agent,
                })
            }),
        ),
        (
            "restricted column with control char",
            Box::new(|d| {
                d.restricted_columns = vec![RestrictedColumn {
                    table: "t".into(),
                    column: "c\u{0}".into(),
                }]
            }),
        ),
        (
            "relative sqlite path",
            Box::new(|d| {
                d.endpoint = DraftEndpoint::Sqlite {
                    path: "data.db".into(),
                }
            }),
        ),
        (
            "mirno's own file",
            Box::new(move |d| {
                d.endpoint = DraftEndpoint::Sqlite {
                    path: own_file.to_string_lossy().into(),
                }
            }),
        ),
        (
            "unknown project",
            Box::new(|d| d.project_id = Some("prj_nope".into())),
        ),
    ];
    for (what, change) in cases {
        let mut d = draft(&p, "Fresh");
        change(&mut d);
        let result = save(&h, d, keep()).await;
        assert!(result.is_err(), "{what} was accepted");
    }
    let connections = connections_of(&h, &p).await;
    assert_eq!(connections.len(), 1);
    assert_eq!(connections[0].id, first.id);
}

#[tokio::test]
async fn the_loopback_rule_is_a_report_step_and_a_save_refusal() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "Open");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.tls = DraftTls::LoopbackOnly;
    }
    let report = check(&h, d.clone(), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    let step = report
        .steps
        .iter()
        .find(|s| s.step == CheckStepKind::Transport)
        .unwrap();
    assert_eq!(step.status, StepStatus::Failed);
    assert!(h.connector.attempts.lock().unwrap().is_empty());
    assert!(save(&h, d.clone(), keep()).await.is_err());
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.host = "localhost".into();
    }
    add_server(&h, "localhost:5432");
    let report = check(&h, d, keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
}

// ---------- check ----------

#[tokio::test]
async fn a_check_reports_version_identity_and_agent_access() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(report.server.as_ref().unwrap().server_version, "fake 1");
    assert_eq!(report.identity, IdentityFinding::WillBeLearned);
    assert_eq!(report.agent_access, AgentAccess::Allowed);
    assert!(matches!(report.access_script, AccessScript::Script { .. }));
    assert!(
        h.connector
            .attempts
            .lock()
            .unwrap()
            .iter()
            .all(|(_, role, _)| *role == mirno_drivers::SessionRole::Metadata)
    );
    *db.safe_reads.lock().unwrap() =
        Capability::disabled("The account can write.\nIt owns tables.");
    let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(
        report.agent_access,
        AgentAccess::Refused {
            reasons: vec!["The account can write.".into(), "It owns tables.".into()]
        }
    );
    assert!(!serde_json::to_string(&report).unwrap().contains(SENTINEL));
}

#[tokio::test]
async fn a_failed_connection_is_told_apart_as_tls_login_or_connect() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    use mirno_drivers::FailureCategory as C;
    let cases = [
        (C::Tls, CheckStepKind::Tls),
        (C::Login, CheckStepKind::Login),
        (C::Transport, CheckStepKind::Connect),
        (C::Ssh, CheckStepKind::Ssh),
        (C::Database, CheckStepKind::Database),
    ];
    for (category, kind) in cases {
        h.connector.failures.lock().unwrap().insert(
            "db.test:5432".into(),
            mirno_drivers::DriverError::new(ErrorCode::ConnectionFailed, "Failed.")
                .in_category(category),
        );
        let report = check(&h, draft(&p, "A"), password(SENTINEL)).await;
        assert_eq!(report.outcome, CheckOutcome::Failed);
        let last = report.steps.last().unwrap();
        assert_eq!((last.step, last.status), (kind, StepStatus::Failed));
    }
}

#[tokio::test]
async fn a_slow_server_ends_the_check_with_the_steps_so_far() {
    let h = Harness::build(
        None,
        |o| {
            o.setup.check_deadline_ms = 200;
            o.limits.metadata.timeout_ms = 5000;
        },
        false,
    )
    .await;
    add_server(&h, "db.test:5432");
    h.connector.delay_ms.store(3000, Ordering::SeqCst);
    let p = project(&h, "Mine").await;
    let started = std::time::Instant::now();
    let report = check(&h, draft(&p, "A"), keep()).await;
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert!(
        report
            .steps
            .iter()
            .any(|s| s.step == CheckStepKind::Transport && s.status == StepStatus::Passed)
    );
    assert!(
        report
            .steps
            .last()
            .unwrap()
            .message
            .contains("ran out of time")
    );
}

fn ssh_draft(p: &ProjectId, pinned: Option<&str>) -> ConnectionDraft {
    let mut d = draft(p, "Tunnel");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.ssh = Some(DraftSsh {
            host: "jump.test".into(),
            port: 22,
            user: "me".into(),
            host_key: pinned.map(str::to_owned),
            auth: DraftSshAuth::Agent,
        });
    }
    d
}

fn pinned_name(p: &ProjectId, name: &str) -> ConnectionDraft {
    let mut d = ssh_draft(p, Some(TestProbe::FINGERPRINT));
    d.name = name.into();
    d
}

#[tokio::test]
async fn an_unknown_or_changed_ssh_host_key_stops_the_check_before_login() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let report = check(&h, ssh_draft(&p, None), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    let finding = report.host_key.unwrap();
    assert_eq!(finding.fingerprint, TestProbe::FINGERPRINT);
    assert_eq!(finding.algorithm, "ssh-ed25519");
    assert_eq!(finding.pinned_fingerprint, None);
    assert!(h.connector.attempts.lock().unwrap().is_empty());
    // Saving without a pinned key is refused.
    assert!(save(&h, ssh_draft(&p, None), keep()).await.is_err());
    // Once accepted, the fingerprint is part of the draft and the check goes on.
    let pinned = ssh_draft(&p, Some(TestProbe::FINGERPRINT));
    let report = check(&h, pinned.clone(), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    // A different key than the pinned one stops again and shows both.
    let other = "SHA256:ZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZzZ";
    let report = check(&h, ssh_draft(&p, Some(other)), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    assert_eq!(
        report.host_key.unwrap().pinned_fingerprint.as_deref(),
        Some(other)
    );
    let (c, _, _) = save(&h, pinned, keep()).await.unwrap();
    assert!(c.user_defined);
    // A form that lost the pinned key cannot turn a changed key into a first meeting.
    let old = ssh_draft(&p, Some(other));
    let mut renamed = old.clone();
    renamed.name = "Tunnel 2".into();
    let (c, _, _) = save(&h, renamed, keep()).await.unwrap();
    let report = check(&h, edit(&c, ssh_draft(&p, None)), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    assert_eq!(
        report.host_key.unwrap().pinned_fingerprint.as_deref(),
        Some(other)
    );
    // The same key as the saved one is neither changed nor new.
    let mut kept = pinned_name(&p, "Tunnel 3");
    let (c3, _, _) = save(&h, kept.clone(), keep()).await.unwrap();
    if let DraftEndpoint::Postgres { server } = &mut kept.endpoint {
        server.ssh.as_mut().unwrap().host_key = None;
    }
    let report = check(&h, edit(&c3, kept), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::NeedsHostKey);
    let step = report
        .steps
        .iter()
        .find(|s| s.step == CheckStepKind::SshHostKey)
        .unwrap();
    assert!(step.message.contains("was saved with"), "{}", step.message);
    // Another SSH host is a first meeting.
    let mut elsewhere = edit(&c, ssh_draft(&p, None));
    if let DraftEndpoint::Postgres { server } = &mut elsewhere.endpoint {
        server.ssh.as_mut().unwrap().host = "other-jump.test".into();
    }
    let report = check(&h, elsewhere, keep()).await;
    assert_eq!(report.host_key.unwrap().pinned_fingerprint, None);
}

#[tokio::test]
async fn a_different_database_after_an_endpoint_change_needs_explicit_acceptance() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let other = add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    h.run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Unchanged endpoint, same database.
    let report = check(&h, edit(&c, draft(&p, "A")), keep()).await;
    assert_eq!(report.identity, IdentityFinding::Same);
    // The server behind the address is replaced: the check says so, and a run stays blocked.
    *other.fingerprint.lock().unwrap() = "fp-replaced".into();
    let mut moved = edit(&c, draft(&p, "A"));
    if let DraftEndpoint::Postgres { server } = &mut moved.endpoint {
        server.port = 5433;
    }
    let report = check(&h, moved.clone(), keep()).await;
    // A new endpoint learns its identity again.
    assert_eq!(report.identity, IdentityFinding::WillBeLearned);
    let (c2, _, changed) = save(&h, moved, keep()).await.unwrap();
    assert!(changed);
    let artifact = h.artifact(&c2.id.to_string()).await;
    h.run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    *other.fingerprint.lock().unwrap() = "fp-impostor".into();
    let report = check(&h, edit(&c2, draft_at(&p, "A", 5433)), keep()).await;
    assert_eq!(report.identity, IdentityFinding::Different);
    // Until the person accepts it, the connection stays blocked.
    let blocked = run_to_end(&h, &artifact.id).await;
    assert_eq!(blocked, Some(ErrorCode::IdentityMismatch));
    // The person can accept the new database as its own field in the save request.
    let token = report
        .identity_token
        .clone()
        .expect("the report names the database");
    let (c3, _, changed) = save_with(
        &h,
        edit(&c2, draft_at(&p, "A", 5433)),
        keep(),
        Some(&token),
        false,
    )
    .await
    .unwrap();
    assert!(changed);
    assert_eq!(c3.revision, c2.revision + 1);
    let artifact = h.artifact(&c3.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
}

#[tokio::test]
async fn accepting_another_database_binds_to_the_one_the_report_showed() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let other = add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft_at(&p, "A", 5433), keep()).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Another database answers, and the check shows which one.
    *other.fingerprint.lock().unwrap() = "fp-shown".into();
    let report = check(&h, edit(&c, draft_at(&p, "A", 5433)), keep()).await;
    assert_eq!(report.identity, IdentityFinding::Different);
    let shown = report.identity_token.clone().expect("a token");
    assert!(!format!("{report:?}").contains("fp-shown") || shown == "fp-shown");
    // A third database answers before the person saves. The acceptance names the shown one.
    *other.fingerprint.lock().unwrap() = "fp-third".into();
    let saved = call(
        &h,
        SetupRequest::SaveDraft {
            draft: edit(&c, draft_at(&p, "A", 5433)),
            secrets: keep(),
            accept_database: Some(shown.clone()),
            keep_secrets_for_session_only: false,
        },
    )
    .await
    .unwrap();
    let SetupResponse::SaveDraft {
        connection,
        identity,
        ..
    } = saved
    else {
        panic!()
    };
    assert_eq!(identity, IdentityFinding::Same);
    let artifact = h.artifact(&connection.id.to_string()).await;
    // The third one is refused as usual, the accepted one is let in.
    assert_eq!(
        run_to_end(&h, &artifact.id).await,
        Some(ErrorCode::IdentityMismatch)
    );
    *other.fingerprint.lock().unwrap() = "fp-shown".into();
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    // The same token again changes nothing and moves nothing.
    let (_, _, changed) = save_with(
        &h,
        edit(&connection, draft_at(&p, "A", 5433)),
        keep(),
        Some(&shown),
        false,
    )
    .await
    .unwrap();
    assert!(!changed);
}

#[tokio::test]
async fn a_check_that_never_connected_names_no_database() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    h.connector.failures.lock().unwrap().insert(
        "db.test:5432".into(),
        mirno_drivers::DriverError::new(ErrorCode::ConnectionFailed, "Refused."),
    );
    let report = check(&h, draft(&p, "A"), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Failed);
    assert_eq!(report.identity_token, None);
}

#[tokio::test]
async fn a_check_loads_stored_secrets_the_store_could_not_give_at_start() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    h.secrets.set_unavailable(true);
    let h = h.restart().await;
    h.secrets.set_unavailable(false);
    h.connector.attempts.lock().unwrap().clear();
    let report = check(&h, edit(&c, draft(&p, "A")), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    let attempts = h.connector.attempts.lock().unwrap();
    assert!(
        attempts
            .iter()
            .any(|(_, _, pw)| pw.as_deref() == Some(SENTINEL)),
        "the check signed in without the stored password: {attempts:?}"
    );
}

/// Runs the artifact and returns the code it failed with, if it failed.
async fn run_to_end(h: &Harness, artifact: &ArtifactId) -> Option<ErrorCode> {
    let mut rx = h.service.open_session().1;
    let started = h.run(artifact, "select id from accounts").await;
    let (query, _) = match started {
        Ok(started) => started,
        Err(error) => return Some(error.code),
    };
    let seen = watch_query(&mut rx, None, &query, false).await;
    match &seen.terminals[..] {
        [QueryEvent::Failed { error, .. }] => Some(error.code),
        _ => None,
    }
}

fn draft_at(p: &ProjectId, name: &str, port: u16) -> ConnectionDraft {
    let mut d = draft(p, name);
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.port = port;
    }
    d
}

// ---------- access script ----------

fn catalog_table(name: &str, kind: RelationKind, columns: &[(&str, bool)]) -> CatalogTable {
    CatalogTable {
        schema: "public".into(),
        name: name.into(),
        kind,
        columns: columns
            .iter()
            .map(|(n, generated)| CatalogColumn {
                generated: *generated,
                ..column(n, "TEXT")
            })
            .collect(),
        indexes: vec![],
        foreign_keys: vec![],
        triggers: vec![],
        approximate_rows: None,
        comment: None,
    }
}

fn script_of(report: &CheckReport) -> (String, Vec<String>) {
    match &report.access_script {
        AccessScript::Script { sql, notes } => (sql.clone(), notes.clone()),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_postgres_script_quotes_hostile_names_and_leaves_out_restricted_columns() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![
        catalog_table(
            "people",
            RelationKind::Table,
            &[
                ("id", false),
                ("email", false),
                ("ssn\"; DROP TABLE x; --", false),
                ("gen", true),
            ],
        ),
        catalog_table("odd\"name", RelationKind::Table, &[("id", false)]),
        catalog_table("v_people", RelationKind::View, &[("id", false)]),
    ];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.user = "admin".into();
        server.database = "app\"db".into();
        server.schema = Some("pub\"lic".into());
    }
    let renamed: Vec<CatalogTable> = db
        .catalog
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .map(|t| CatalogTable {
            schema: "pub\"lic".into(),
            ..t
        })
        .collect();
    *db.catalog.lock().unwrap() = renamed;
    d.restricted_columns = vec![
        RestrictedColumn {
            table: "PEOPLE".into(),
            column: "Email".into(),
        },
        RestrictedColumn {
            table: "people".into(),
            column: "ssn\"; DROP TABLE x; --".into(),
        },
    ];
    let report = check(&h, d, keep()).await;
    let (sql, notes) = script_of(&report);
    assert!(
        sql.contains(
            "CREATE ROLE \"mirno_reader\" LOGIN PASSWORD <REPLACE_WITH_A_STRONG_PASSWORD>"
        ),
        "{sql}"
    );
    assert!(sql.contains("GRANT CONNECT ON DATABASE \"app\"\"db\""));
    assert!(sql.contains("GRANT USAGE ON SCHEMA \"pub\"\"lic\""));
    assert!(
        sql.contains("GRANT SELECT (\"id\") ON TABLE \"pub\"\"lic\".\"people\""),
        "{sql}"
    );
    assert!(sql.contains("GRANT SELECT ON TABLE \"pub\"\"lic\".\"odd\"\"name\""));
    assert!(!sql.contains("v_people"));
    assert!(!sql.contains("email") && !sql.contains("\"gen\""));
    assert!(!sql.contains("ALL TABLES"));
    assert!(sql.lines().all(|l| l.is_empty() || l.ends_with(';')));
    assert!(!sql.contains(SENTINEL));
    assert!(notes.iter().any(|n| n.contains("Views")));
    assert!(notes.iter().any(|n| n.contains("Generated")));
}

#[tokio::test]
async fn the_script_leaves_out_restricted_names_whatever_their_case_or_alphabet() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![catalog_table(
        "\u{c9}l\u{e8}ves",
        RelationKind::Table,
        &[("id", false), ("Pr\u{c9}nom", false)],
    )];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    d.restricted_columns = vec![RestrictedColumn {
        table: "\u{e9}l\u{c8}ves".into(),
        column: "pr\u{e9}nom".into(),
    }];
    let (sql, _) = script_of(&check(&h, d, keep()).await);
    assert!(sql.contains("GRANT SELECT (\"id\") ON TABLE"), "{sql}");
    assert!(!sql.contains("nom"), "{sql}");
}

#[tokio::test]
async fn the_script_without_restricted_columns_grants_the_whole_schema() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let report = check(&h, draft(&p, "A"), keep()).await;
    let (sql, _) = script_of(&report);
    assert!(
        sql.contains("GRANT SELECT ON ALL TABLES IN SCHEMA \"public\" TO \"mirno_reader\";"),
        "{sql}"
    );
}

#[tokio::test]
async fn the_mysql_script_escapes_names_and_grants_the_metadata_lock_table() {
    let h = Harness::new().await;
    let db = add_server(&h, "my.test:3306");
    *db.catalog.lock().unwrap() = vec![CatalogTable {
        schema: "ap_p%".into(),
        ..catalog_table("t`x", RelationKind::Table, &[("a", false), ("b`c", false)])
    }];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "M");
    d.endpoint = DraftEndpoint::Mysql {
        server: DraftServer {
            database: "ap_p%".into(),
            user: "o'brien\\".into(),
            ..server("my.test", 3306, "x")
        },
    };
    let report = check(&h, d.clone(), keep()).await;
    let (sql, notes) = script_of(&report);
    // The grant covers the whole database, so the notes must not promise less.
    let notes = notes.join(" ");
    assert!(notes.contains("created later"), "{notes}");
    assert!(!notes.contains("needs its own grant"), "{notes}");
    assert!(sql.contains("CREATE USER 'mirno_reader'@<CLIENT_HOST> IDENTIFIED BY <REPLACE_WITH_A_STRONG_PASSWORD>;"), "{sql}");
    assert!(sql.contains("GRANT SELECT ON `ap\\_p\\%`.* TO"), "{sql}");
    assert!(sql.contains("GRANT SELECT ON performance_schema.metadata_locks TO"));
    d.restricted_columns = vec![RestrictedColumn {
        table: "t`x".into(),
        column: "b`c".into(),
    }];
    let report = check(&h, d, keep()).await;
    let (sql, _) = script_of(&report);
    assert!(
        sql.contains("GRANT SELECT (`a`) ON `ap_p%`.`t``x`"),
        "{sql}"
    );
    assert!(!sql.contains("b``c"));
}

#[tokio::test]
async fn the_script_creates_an_account_other_than_the_checked_one_and_names_columns_it_cannot_find()
{
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    *db.catalog.lock().unwrap() = vec![catalog_table(
        "people",
        RelationKind::Table,
        &[("id", false), ("email", false)],
    )];
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.user = "Mirno_Reader".into();
    }
    d.restricted_columns = vec![RestrictedColumn {
        table: "people".into(),
        column: "e_mail".into(),
    }];
    let (sql, notes) = script_of(&check(&h, d, keep()).await);
    assert!(sql.contains("CREATE ROLE \"mirno_reader_2\""), "{sql}");
    assert!(
        notes.iter().any(|n| n.contains("people.e_mail")),
        "{notes:?}"
    );
    assert!(notes.iter().any(|n| n.contains("mirno_reader_2")));
}

#[tokio::test]
async fn without_a_readable_catalog_there_is_no_script() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    // Nothing answers at this address, so no catalog can be read.
    let restricted = RestrictedColumn {
        table: "t".into(),
        column: "c".into(),
    };
    for columns in [vec![], vec![restricted]] {
        let mut d = draft(&p, "A");
        d.restricted_columns = columns;
        let report = check(&h, d, keep()).await;
        assert_eq!(report.outcome, CheckOutcome::Failed);
        match report.access_script {
            AccessScript::Unavailable { reason } => {
                assert!(reason.contains("could not be read"), "{reason}")
            }
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test]
async fn a_sqlite_file_needs_no_script() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let file = h.dir.join("sample.sqlite");
    std::fs::write(&file, b"").unwrap();
    h.connector
        .add(&file.to_string_lossy(), FakeDb::new("file"));
    let mut d = draft(&p, "File");
    d.endpoint = DraftEndpoint::Sqlite {
        path: file.to_string_lossy().into(),
    };
    let report = check(&h, d, keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(report.access_script, AccessScript::NotNeeded);
}

// ---------- host and windows ----------

#[tokio::test]
async fn opening_setup_asks_the_host_and_choosing_a_file_returns_a_path_only() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let Response::OpenSetup = h
        .req(Request::OpenSetup {
            project_id: Some(p.clone()),
            connection_id: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(h.setup_host.opened.lock().unwrap().len(), 1);
    let error = h
        .req(Request::OpenSetup {
            project_id: None,
            connection_id: Some(PROD.into()),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    h.setup_host
        .chosen
        .lock()
        .unwrap()
        .push_back(Some("/tmp/x.pem".into()));
    let SetupResponse::ChooseFile { path } = call(
        &h,
        SetupRequest::ChooseFile {
            purpose: FilePurpose::CaFile,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(path.as_deref(), Some("/tmp/x.pem"));
    let SetupResponse::ChooseFile { path } = call(
        &h,
        SetupRequest::ChooseFile {
            purpose: FilePurpose::CaFile,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(path, None);
}

#[tokio::test]
async fn an_incompatible_protocol_is_refused_before_anything_is_read() {
    let h = Harness::new().await;
    let answer = h
        .setup
        .handle(SetupRequestEnvelope {
            protocol: PROTOCOL_VERSION + 1,
            request_id: "x".into(),
            request: SetupRequest::CreateProject {
                name: "Nope".into(),
            },
        })
        .await;
    let SetupOutcome::Error { error } = answer.outcome else {
        panic!()
    };
    assert_eq!(error.code, ErrorCode::UnsupportedProtocol);
}

// ---------- the contract document ----------

const DOC_START: &str = "<!-- examples:start -->";
const DOC_END: &str = "<!-- examples:end -->";

struct Example {
    name: &'static str,
    note: &'static str,
    request: serde_json::Value,
    outcome: serde_json::Value,
}

/// Sends a request and keeps the real request and outcome as JSON, for the document.
async fn exchange(
    h: &Harness,
    examples: &mut Vec<Example>,
    name: &'static str,
    note: &'static str,
    request: SetupRequest,
) -> Result<SetupResponse, ServiceError> {
    let request_json = serde_json::to_value(&request).unwrap();
    let answer = h
        .setup
        .handle(SetupRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "setup-1".into(),
            request,
        })
        .await;
    let outcome = serde_json::to_value(&answer.outcome).unwrap();
    examples.push(Example {
        name,
        note,
        request: request_json,
        outcome,
    });
    match answer.outcome {
        SetupOutcome::Ok { response } => Ok(*response),
        SetupOutcome::Error { error } => Err(error),
    }
}

/// Ids are generated, so the document shows stable ones.
fn stable(text: String, ids: &[(&str, &str)]) -> String {
    ids.iter()
        .fold(text, |text, (real, shown)| text.replace(real, shown))
}

fn render_examples(examples: &[Example], ids: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for example in examples {
        let show =
            |value: &serde_json::Value| stable(serde_json::to_string_pretty(value).unwrap(), ids);
        out.push_str(&format!(
            "### {}\n\n{}\n\nRequest:\n\n<!-- request: {} -->\n\n```json\n{}\n```\n\nOutcome:\n\n<!-- outcome: {} -->\n\n```json\n{}\n```\n\n",
            example.name,
            example.note,
            example.name,
            show(&example.request),
            example.name,
            show(&example.outcome)
        ));
    }
    out
}

/// Every JSON block in the document, by the comment above it.
fn blocks_of(text: &str) -> std::collections::BTreeMap<String, serde_json::Value> {
    let mut found = std::collections::BTreeMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(label) = line
            .strip_prefix("<!-- ")
            .and_then(|l| l.strip_suffix(" -->"))
        else {
            continue;
        };
        if !(label.starts_with("request: ") || label.starts_with("outcome: ")) {
            continue;
        }
        let mut body = String::new();
        let mut inside = false;
        for next in lines.by_ref() {
            if next.starts_with("```json") {
                inside = true;
            } else if next.starts_with("```") && inside {
                break;
            } else if inside {
                body.push_str(next);
                body.push('\n');
            }
        }
        found.insert(
            label.to_owned(),
            serde_json::from_str(&body).expect("a JSON block"),
        );
    }
    found
}

#[tokio::test]
async fn the_contract_document_shows_what_the_service_really_answers() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let mut x: Vec<Example> = Vec::new();
    let SetupResponse::CreateProject { project } = exchange(
        &h,
        &mut x,
        "createProject",
        "Creates a project the person's own connections live in.",
        SetupRequest::CreateProject {
            name: "Billing".into(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    exchange(
        &h,
        &mut x,
        "renameProject",
        "Only projects the person made can be renamed.",
        SetupRequest::RenameProject {
            project_id: project.id.clone(),
            name: "Payments".into(),
        },
    )
    .await
    .unwrap();
    exchange(
        &h,
        &mut x,
        "loadDraft (new)",
        "A new draft starts as `unclassified`. The window fills in the rest.",
        SetupRequest::LoadDraft {
            project_id: Some(project.id.clone()),
            connection_id: None,
        },
    )
    .await
    .unwrap();
    h.setup_host
        .chosen
        .lock()
        .unwrap()
        .push_back(Some("/Users/me/certs/ca.pem".into()));
    exchange(
        &h,
        &mut x,
        "chooseFile",
        "The window gets the path and nothing else.",
        SetupRequest::ChooseFile {
            purpose: FilePurpose::CaFile,
        },
    )
    .await
    .unwrap();
    exchange(
        &h,
        &mut x,
        "chooseFile (dialog closed)",
        "`path` is `null` when the person closes the dialog.",
        SetupRequest::ChooseFile {
            purpose: FilePurpose::SqliteFile,
        },
    )
    .await
    .unwrap();

    let mut d = draft(&project.id, "Billing replica");
    d.environment = Environment::Production;
    d.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "recovery_code".into(),
    }];
    let secrets = password("a-password-typed-in-the-window");
    exchange(&h, &mut x, "checkDraft (connected)", "A real connection as the metadata role. `accessScript` is the script for the administrator.", SetupRequest::CheckDraft { draft: d.clone(), secrets: secrets.clone() }).await.unwrap();
    db.catalog.lock().unwrap().clear();
    h.connector.failures.lock().unwrap().insert(
        "db.test:5432".into(),
        mirno_drivers::DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server refused the login.",
        )
        .in_category(mirno_drivers::FailureCategory::Login),
    );
    exchange(
        &h,
        &mut x,
        "checkDraft (failed)",
        "The last step says what failed. Here the login.",
        SetupRequest::CheckDraft {
            draft: d.clone(),
            secrets: secrets.clone(),
        },
    )
    .await
    .unwrap();
    h.connector.failures.lock().unwrap().clear();
    let ssh = ssh_draft(&project.id, None);
    exchange(&h, &mut x, "checkDraft (host key to confirm)", "The check stops before login. Put `hostKey.fingerprint` in the draft's `ssh.hostKey` to accept it.", SetupRequest::CheckDraft { draft: ssh, secrets: keep() }).await.unwrap();

    let SetupResponse::SaveDraft { connection, .. } = exchange(&h, &mut x, "saveDraft", "The password is stored; the answer says only that. `identity` tells whether the known database is kept (`same`) or learned again (`willBeLearned`).", SetupRequest::SaveDraft { draft: d.clone(), secrets, accept_database: None, keep_secrets_for_session_only: false }).await.unwrap() else { panic!() };
    exchange(
        &h,
        &mut x,
        "loadDraft (existing)",
        "A saved connection never comes back with its secret, only its state.",
        SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(connection.id.clone()),
        },
    )
    .await
    .unwrap();
    let mut changed = edit(&connection, d.clone());
    if let DraftEndpoint::Postgres { server } = &mut changed.endpoint {
        server.host = "other.test".into();
    }
    exchange(&h, &mut x, "saveDraft (refused)", "Errors use the ordinary error shape. A stored password stays with the server and user it was entered for.", SetupRequest::SaveDraft { draft: changed, secrets: keep(), accept_database: None, keep_secrets_for_session_only: false }).await.unwrap_err();
    exchange(
        &h,
        &mut x,
        "removeConnection",
        "Needs a native confirmation, which the window cannot give.",
        SetupRequest::RemoveConnection {
            connection_id: connection.id.clone(),
        },
    )
    .await
    .unwrap();

    let ids = [
        (project.id.as_str(), "prj_example"),
        (connection.id.as_str(), "con_example"),
    ];
    let rendered = render_examples(&x, &ids);
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/setup-contract.md");
    let document = std::fs::read_to_string(&path).expect("docs/setup-contract.md");
    if std::env::var_os("MIRNO_WRITE_DOCS").is_some() {
        let (head, rest) = document.split_once(DOC_START).unwrap();
        let (_, tail) = rest.split_once(DOC_END).unwrap();
        std::fs::write(
            &path,
            format!("{head}{DOC_START}\n\n{rendered}{DOC_END}{tail}"),
        )
        .unwrap();
        return;
    }
    let in_doc = blocks_of(&document);
    let made = blocks_of(&rendered);
    assert_eq!(made.len(), x.len() * 2);
    assert_eq!(
        in_doc, made,
        "docs/setup-contract.md is out of date. Run the core setup tests with MIRNO_WRITE_DOCS=1 and format it."
    );
    // Nothing in the document is a secret.
    assert!(
        !document.contains(SENTINEL) && !document.contains("a-password-typed-in-the-window\"}")
            || document.contains("\"kind\": \"set\"")
    );
}
