//! Where passwords and passphrases go, and what they are bound to.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use mirno_core::{SecretKey, SecretKind, SecretStore, unseal};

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
        create_accounts: false,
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

/// Only a secret that has to be written needs the store. The entry it replaces goes as soon as the
/// store answers again.
#[tokio::test]
async fn a_stored_password_can_be_replaced_for_the_session_or_cleared_while_the_store_is_locked() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let mut saved = Vec::new();
    for name in ["A", "B"] {
        let (c, _, _) = save(&h, draft(&p, name), password(SENTINEL)).await.unwrap();
        saved.push(c);
    }
    h.secrets.set_unavailable(true);
    let error = save(&h, edit(&saved[0], draft(&p, "A")), password("other"))
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::SecureStorageUnavailable);
    let for_now = edit(&saved[0], draft(&p, "A"));
    let (_, states, _) = save_with(&h, for_now, password("other"), None, true)
        .await
        .unwrap();
    assert_eq!(states.password, SecretState::SessionOnly);
    let mut none = keep();
    none.password = SecretChange::Clear;
    let (_, states, _) = save(&h, edit(&saved[1], draft(&p, "B")), none)
        .await
        .unwrap();
    assert_eq!(states.password, SecretState::NotSet);
    h.secrets.set_unavailable(false);
    assert!(!h.secrets.is_empty());
    let h = h.restart().await;
    assert!(h.secrets.is_empty(), "the old entries are gone");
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
            path: full_path("keys/id_ed25519"),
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
                    ca_file: Some(full_path("ca.pem")),
                }
            }),
        ),
        ("tls off", Box::new(|s| s.tls = DraftTls::LoopbackOnly)),
        ("unencrypted", Box::new(|s| s.tls = DraftTls::Unencrypted)),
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
        change_password: SecretChange::Keep,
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
                    path: full_path("keys/other"),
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
