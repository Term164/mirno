#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
use mirno_contracts::*;
use mirno_store::*;
use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
    time::Duration,
};

fn project() -> Project {
    Project {
        id: "prj_a".into(),
        name: "A".into(),
        default_connection_id: None,
        sample_data: true,
    }
}

fn record(restricted: Vec<(String, String)>) -> ConnectionRecord {
    ConnectionRecord {
        id: "con_a".into(),
        project_id: "prj_a".into(),
        name: "Local".into(),
        environment: Environment::Local,
        dialect: Dialect::Sqlite,
        revision: 0,
        policy_version: 1,
        identity_fingerprint: None,
        config_fingerprint: format!("sqlite|{restricted:?}"),
        endpoint_label: "a.db".into(),
        database: "main".into(),
        schema: None,
        snapshot_at: None,
        restricted_columns: restricted,
        agent_reads: AgentReads::Ask,
    }
}

fn target() -> Target {
    Target {
        project_id: "prj_a".into(),
        connection_id: "con_a".into(),
        revision: 1,
        database: "main".into(),
        schema: None,
    }
}

fn param(value: &str) -> QueryParam {
    QueryParam {
        label: "p".into(),
        param_type: ColumnType::Text,
        value: Some(Cell::text(value)),
    }
}

fn artifact(id: &str) -> Artifact {
    Artifact {
        id: id.into(),
        thread_id: None,
        title: "t".into(),
        target: target(),
        copied_from: None,
        draft_sql: "select ?".into(),
        draft_params: vec![param("secret-value")],
        versions: vec![],
        updated_at: "2026-12-22T09:00:00Z".into(),
    }
}

#[test]
fn newer_schema_is_refused_with_a_clear_error() {
    let secrets = MemorySecrets::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    drop(Store::open(&path, &secrets).unwrap());
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(raw);
    let err = Store::open(&path, &secrets).err().unwrap();
    assert!(matches!(err, StoreError::NewerSchema { .. }));
    assert!(err.to_string().contains("newer Mirno"));
}

#[cfg(unix)]
#[test]
fn file_is_private() {
    let secrets = MemorySecrets::new();
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    let store = Store::open(&path, &secrets).unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[test]
fn revision_bumps_only_when_configuration_changes() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let first = store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    assert_eq!(first.record.revision, 1);
    store
        .with(|db| db.learn_identity(&"con_a".into(), 1, "fp"))
        .unwrap();
    let same = store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    assert!(!same.revision_bumped);
    assert_eq!(same.record.identity_fingerprint.as_deref(), Some("fp"));
    let changed = store
        .with(|db| db.upsert_connection(&record(vec![("accounts".into(), "recovery_code".into())])))
        .unwrap();
    assert!(changed.revision_bumped);
    assert_eq!(changed.record.revision, 2);
    assert_eq!(changed.record.identity_fingerprint, None);
}

#[test]
fn an_identity_is_learned_once_and_only_by_the_current_revision() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    let learn = |revision, fingerprint: &str| {
        store
            .with(|db| db.learn_identity(&"con_a".into(), revision, fingerprint))
            .unwrap()
    };
    // A session opened for another revision cannot say which database this connection is.
    assert!(!learn(2, "old endpoint"));
    assert!(learn(1, "fp"));
    // The same answer again is fine. Another one does not replace it.
    assert!(learn(1, "fp"));
    assert!(!learn(1, "other"));
    let kept = store
        .with(|db| db.get_connection(&"con_a".into()))
        .unwrap()
        .unwrap();
    assert_eq!(kept.identity_fingerprint.as_deref(), Some("fp"));
}

#[test]
fn bound_values_are_not_persisted_when_asked_not_to() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.insert_artifact(&artifact("art_1"), false, &Actor::Person))
        .unwrap();
    let loaded = store
        .with(|db| db.get_artifact(&"art_1".into()))
        .unwrap()
        .unwrap();
    assert_eq!(loaded.draft_params[0].value, None);
    assert_eq!(loaded.draft_params[0].label, "p");
    store
        .with(|db| db.insert_artifact(&artifact("art_2"), true, &Actor::Person))
        .unwrap();
    let loaded = store
        .with(|db| db.get_artifact(&"art_2".into()))
        .unwrap()
        .unwrap();
    assert!(loaded.draft_params[0].value.is_some());
}

#[test]
fn versions_append_and_deleting_a_thread_closes_artifacts() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let thread = ThreadSummary {
        id: "thr_1".into(),
        project_id: "prj_a".into(),
        title: "T".into(),
        pinned: false,
        updated_at: "x".into(),
    };
    store.with(|db| db.insert_thread(&thread, "x")).unwrap();
    let mut a = artifact("art_1");
    a.thread_id = Some("thr_1".into());
    store
        .with(|db| db.insert_artifact(&a, true, &Actor::Person))
        .unwrap();
    let v = ArtifactVersion {
        version: 0,
        sql: "select 1".into(),
        params: vec![],
        chart: None,
        note: None,
        message_id: None,
        author: None,
        created_at: "y".into(),
        result: None,
        result_available: false,
    };
    assert_eq!(
        store
            .with(|db| db.add_version(&"art_1".into(), v.clone(), true))
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .with(|db| db.add_version(&"art_1".into(), v, true))
            .unwrap(),
        2
    );
    store.with(|db| db.delete_thread(&"thr_1".into())).unwrap();
    let loaded = store
        .with(|db| db.get_artifact(&"art_1".into()))
        .unwrap()
        .unwrap();
    assert_eq!(loaded.versions.len(), 2);
    assert_eq!(loaded.thread_id, None);
    let open = || store.with(|db| db.list_open_artifacts(&"prj_a".into()));
    assert_eq!(open().unwrap().len(), 1, "the tab outlives its thread");
    store
        .with(|db| db.set_artifact_closed(&"art_1".into(), true))
        .unwrap();
    assert!(open().unwrap().is_empty());
}

#[tokio::test]
async fn async_call_runs_on_a_blocking_thread() {
    let store = Store::open_in_memory().unwrap();
    store
        .call(|db| db.upsert_project(&project()))
        .await
        .unwrap();
    let projects = store.call(|db| db.list_projects()).await.unwrap();
    assert_eq!(projects.len(), 1);
}

#[test]
fn revoking_all_grants_ends_every_open_grant_once() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    let ended = store
        .with(|db| db.revoke_all_grants("2026-01-01T00:00:00Z"))
        .unwrap();
    assert_eq!(ended, 0);
}

/// The columns that are searched and the record that is returned say the same.
#[test]
fn a_revoked_grant_is_revoked_in_the_columns_and_in_the_record() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let connection = record(vec![]);
    store.with(|db| db.upsert_connection(&connection)).unwrap();
    let grant = Grant {
        id: GrantId::from("grt_1"),
        actor: Actor::Person,
        project_id: connection.project_id.clone(),
        connection_id: connection.id.clone(),
        revision: 1,
        actions: vec![GrantAction::RunQuery],
        tables: vec![],
        denied_columns: vec![],
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        expires_at: "2026-01-02T00:00:00Z".to_owned(),
        revoked_at: None,
    };
    assert!(store.with(|db| db.insert_grant(&grant, None)).unwrap());
    let open = store
        .with(|db| db.unrevoked_grants(&connection.id))
        .unwrap();
    assert_eq!(open, std::slice::from_ref(&grant));
    let revoked = store
        .with(|db| db.revoke_grant(&grant.id, "2026-01-01T01:00:00Z"))
        .unwrap();
    assert_eq!(
        revoked.unwrap().revoked_at.as_deref(),
        Some("2026-01-01T01:00:00Z")
    );
    assert!(
        store
            .with(|db| db.unrevoked_grants(&connection.id))
            .unwrap()
            .is_empty()
    );
    let kept = store.with(|db| db.get_grant(&grant.id)).unwrap().unwrap();
    assert_eq!(kept.revoked_at.as_deref(), Some("2026-01-01T01:00:00Z"));
}

#[test]
fn the_creator_is_stored_and_unknown_artifacts_have_none() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    let client = Actor::ExternalClient {
        client_id: "c".into(),
        session_id: "s".into(),
        name: "x".into(),
    };
    store
        .with(|db| db.insert_artifact(&artifact("art_c"), false, &client))
        .unwrap();
    assert_eq!(
        store
            .with(|db| db.artifact_creator(&"art_c".into()))
            .unwrap(),
        Some(client)
    );
    assert_eq!(
        store
            .with(|db| db.artifact_creator(&"art_none".into()))
            .unwrap(),
        None
    );
}

fn out_of_memory() -> StoreError {
    StoreError::Sqlite(rusqlite::Error::SqliteFailure(
        rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_NOMEM),
        None,
    ))
}

#[tokio::test]
async fn a_record_is_kept_when_memory_is_short_for_a_moment() {
    let store = Store::open_in_memory().unwrap();
    let tries = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&tries);
    let saved = store
        .call_patiently(Duration::from_secs(5), move |_| {
            if counted.fetch_add(1, Ordering::SeqCst) < 2 {
                Err(out_of_memory())
            } else {
                Ok("saved")
            }
        })
        .await;
    assert_eq!(saved.unwrap(), "saved");
    assert_eq!(tries.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn waiting_for_memory_ends_and_other_errors_are_not_retried() {
    let store = Store::open_in_memory().unwrap();
    let error = store
        .call_patiently(
            Duration::from_millis(120),
            |_| Err::<(), _>(out_of_memory()),
        )
        .await
        .unwrap_err();
    assert!(error.is_out_of_memory());

    let tries = Arc::new(AtomicU32::new(0));
    let counted = Arc::clone(&tries);
    let error = store
        .call_patiently(Duration::from_secs(5), move |_| {
            counted.fetch_add(1, Ordering::SeqCst);
            Err::<(), _>(StoreError::NotFound)
        })
        .await
        .unwrap_err();
    assert!(matches!(error, StoreError::NotFound));
    assert_eq!(tries.load(Ordering::SeqCst), 1);
}

fn user_record(id: &str) -> UserConnectionRecord {
    UserConnectionRecord {
        id: id.into(),
        endpoint: DraftEndpoint::Postgres {
            server: DraftServer {
                host: "db.test".into(),
                port: 5432,
                database: "app".into(),
                schema: None,
                user: "reader".into(),
                change_user: Some("writer".into()),
                tls: DraftTls::Verify { ca_file: None },
                ssh: None,
            },
        },
        epoch: 2,
        homes: EachSecret {
            password: SecretHome::Keychain,
            change_password: SecretHome::Session,
            ssh_passphrase: SecretHome::None,
        },
        server: None,
        follows_replaced: true,
    }
}

#[test]
fn the_server_of_a_connection_is_kept_and_can_come_later() {
    let store = Store::open_in_memory().unwrap();
    let shop = SharedServer {
        id: "srv_1".into(),
        name: "Dumps".into(),
    };
    store.with(|db| db.upsert_project(&project())).unwrap();
    let id: ConnectionId = "con_a".into();
    let early = store.with(|db| db.set_shared_server(&id, &shop));
    assert!(matches!(early, Err(StoreError::NotFound)));
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    store
        .with(|db| db.put_user_connection(&user_record("con_a")))
        .unwrap();
    store.with(|db| db.set_shared_server(&id, &shop)).unwrap();
    let expected = UserConnectionRecord {
        server: Some(shop),
        ..user_record("con_a")
    };
    let kept = store.with(|db| db.get_user_connection(&id)).unwrap();
    assert_eq!(kept, Some(expected));
}

#[test]
fn a_new_copy_takes_only_the_place_of_the_database_that_was_known() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let kept = store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap()
        .record;
    let revision = kept.revision;
    store
        .with(|db| db.learn_identity(&kept.id, revision, "one"))
        .unwrap();
    let replace = |revision, known: &str, now: &str| {
        store
            .with(|db| db.replace_identity(&kept.id, revision, known, now))
            .unwrap()
    };
    assert!(!replace(revision + 1, "one", "two"));
    assert!(!replace(revision, "other", "two"));
    assert!(replace(revision, "one", "two"));
    assert!(!replace(revision, "one", "three"));
}

#[test]
fn access_is_stored_only_for_the_database_it_was_asked_for() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let kept = store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap()
        .record;
    store
        .with(|db| db.learn_identity(&kept.id, kept.revision, "two"))
        .unwrap();
    let access = |id: &str, revision| Grant {
        id: GrantId::from(id),
        actor: Actor::Person,
        project_id: kept.project_id.clone(),
        connection_id: kept.id.clone(),
        revision,
        actions: vec![GrantAction::RunQuery],
        tables: vec![],
        denied_columns: vec![],
        created_at: "2026-01-01T00:00:00Z".to_owned(),
        expires_at: "2026-01-02T00:00:00Z".to_owned(),
        revoked_at: None,
    };
    let stored = |grant: Grant, known: Option<&str>| {
        store.with(|db| db.insert_grant(&grant, known)).unwrap()
    };
    assert!(!stored(access("grt_1", kept.revision), Some("one")));
    assert!(!stored(access("grt_2", kept.revision + 1), Some("two")));
    assert!(stored(access("grt_3", kept.revision), Some("two")));
    let open = store.with(|db| db.unrevoked_grants(&kept.id)).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, GrantId::from("grt_3"));
}

#[test]
fn the_seen_databases_of_a_server_go_with_its_last_connection() {
    let store = Store::open_in_memory().unwrap();
    let shop = SharedServer {
        id: "srv_1".into(),
        name: "Dumps".into(),
    };
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    let user = UserConnectionRecord {
        server: Some(shop.clone()),
        ..user_record("con_a")
    };
    store.with(|db| db.put_user_connection(&user)).unwrap();
    let seen = || store.with(|db| db.seen_databases(&shop.id)).unwrap();
    assert_eq!(seen(), None);
    let names = ["crm".to_owned(), "shop".to_owned()];
    store
        .with(|db| db.set_seen_databases(&shop.id, &names))
        .unwrap();
    assert_eq!(seen(), Some(names.to_vec()));
    store
        .with(|db| db.mark_connection_removed(&"con_a".into(), "2026-12-29T00:00:00Z"))
        .unwrap();
    assert_eq!(seen(), None);
}

#[test]
fn what_agents_may_do_with_a_connection_is_kept() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    for agent_reads in [
        AgentReads::WithoutAsking,
        AgentReads::Never,
        AgentReads::Ask,
    ] {
        let decided = ConnectionRecord {
            agent_reads,
            ..record(vec![])
        };
        store.with(|db| db.upsert_connection(&decided)).unwrap();
        let kept = store
            .with(|db| db.get_connection(&"con_a".into()))
            .unwrap()
            .unwrap();
        assert_eq!(kept.agent_reads, agent_reads);
    }
}

#[test]
fn a_user_connection_round_trips_and_removal_keeps_history() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    store
        .with(|db| db.put_user_connection(&user_record("con_a")))
        .unwrap();
    let listed = store.with(|db| db.list_user_connections()).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].1, user_record("con_a"));
    assert_eq!(listed[0].0.id, ConnectionId::from("con_a"));
    let mut next = user_record("con_a");
    next.epoch = 3;
    next.homes.password = SecretHome::Session;
    store.with(|db| db.put_user_connection(&next)).unwrap();
    assert_eq!(
        store
            .with(|db| db.get_user_connection(&"con_a".into()))
            .unwrap(),
        Some(next)
    );
    let name = AreaName {
        table: TableRef {
            schema: "main".into(),
            name: "orders".into(),
        },
        name: "Sales".into(),
    };
    store
        .with(|db| db.set_area_names(&"con_a".into(), &[name]))
        .unwrap();
    store
        .with(|db| db.mark_connection_removed(&"con_a".into(), "2026-01-01T00:00:00Z"))
        .unwrap();
    let left = store.with(|db| db.area_names(&"con_a".into())).unwrap();
    assert!(left.is_empty());
    assert!(
        store
            .with(|db| db.list_user_connections())
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        store
            .with(|db| db.get_user_connection(&"con_a".into()))
            .unwrap(),
        None
    );
    assert_eq!(
        store.with(|db| db.removed_connection_ids()).unwrap(),
        vec![ConnectionId::from("con_a")]
    );
    // The general row stays, so threads and artifacts keep their target.
    assert!(
        store
            .with(|db| db.get_connection(&"con_a".into()))
            .unwrap()
            .is_some()
    );
    assert!(
        store
            .with(|db| db.mark_connection_removed(&"con_a".into(), "2026-01-02T00:00:00Z"))
            .is_err()
    );
}

#[test]
fn later_migrations_run_forward_on_an_older_file_and_keeps_its_data() {
    let secrets = MemorySecrets::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    {
        let store = Store::open(&path, &secrets).unwrap();
        store.with(|db| db.upsert_project(&project())).unwrap();
        store
            .with(|db| db.upsert_connection(&record(vec![])))
            .unwrap();
    }
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "ALTER TABLE proposals DROP COLUMN format; ALTER TABLE receipts DROP COLUMN format; ALTER TABLE messages DROP COLUMN provider_id; DROP TABLE recoveries; DROP TABLE seen_databases; DROP TABLE area_names; DROP TABLE agent_programs; DROP TABLE clients; DROP TABLE content_key; DROP TABLE user_connections; ALTER TABLE connections DROP COLUMN removed_at; ALTER TABLE connections DROP COLUMN agent_reads; PRAGMA user_version = 2;",
    )
    .unwrap();
    drop(raw);
    let store = Store::open(&path, &secrets).unwrap();
    let kept = store
        .with(|db| db.get_connection(&"con_a".into()))
        .unwrap()
        .unwrap();
    assert_eq!(kept.name, "Local");
    // A connection from before the choice keeps asking.
    assert_eq!(kept.agent_reads, AgentReads::Ask);
    store
        .with(|db| db.put_user_connection(&user_record("con_a")))
        .unwrap();
    let raw = rusqlite::Connection::open(&path).unwrap();
    let version: u32 = raw
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
}

#[test]
fn an_older_answer_is_given_to_the_agent_that_its_name_meant() {
    let secrets = MemorySecrets::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    let names = ["Claude Code", "Codex", "Simulated agent", "Somebody"];
    {
        let store = Store::open(&path, &secrets).unwrap();
        store
            .with(|db| {
                db.upsert_project(&project())?;
                let thread = ThreadSummary {
                    id: "thr".into(),
                    project_id: "prj_a".into(),
                    title: "T".into(),
                    pinned: false,
                    updated_at: "x".into(),
                };
                db.insert_thread(&thread, "x")?;
                for name in names {
                    db.insert_message(&Message {
                        id: name.into(),
                        thread_id: "thr".into(),
                        role: MessageRole::Agent,
                        provider_id: None,
                        author: Some(name.into()),
                        target: proposal("any").target,
                        parts: vec![],
                        created_at: "x".into(),
                    })?;
                }
                Ok(())
            })
            .unwrap();
    }
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("ALTER TABLE proposals DROP COLUMN format; ALTER TABLE receipts DROP COLUMN format; ALTER TABLE messages DROP COLUMN provider_id; DROP TABLE recoveries; DROP TABLE area_names; ALTER TABLE user_connections DROP COLUMN change_password_home; ALTER TABLE user_connections DROP COLUMN server_json; ALTER TABLE user_connections DROP COLUMN follows_replaced; DROP TABLE seen_databases; ALTER TABLE connections DROP COLUMN agent_reads; PRAGMA user_version = 6;")
        .unwrap();
    drop(raw);
    let store = Store::open(&path, &secrets).unwrap();
    let messages = store.with(|db| db.list_messages(&"thr".into())).unwrap();
    let ids: Vec<Option<&str>> = messages.iter().map(|m| m.provider_id.as_deref()).collect();
    assert_eq!(
        ids,
        [Some("claude-code"), Some("codex"), Some("simulator"), None]
    );
}

#[test]
fn the_store_file_has_no_column_for_a_secret() {
    let store = Store::open_in_memory().unwrap();
    let columns = store.with(|db| db.columns()).unwrap();
    for (name, _) in &columns {
        for word in ["password", "secret", "passphrase", "credential"] {
            assert!(!name.contains(word) || name.ends_with("_home"), "{name}");
        }
    }
    assert!(!columns.is_empty());
}

#[test]
fn memory_secrets_keep_values_apart_and_can_be_made_unavailable() {
    let secrets = MemorySecrets::new();
    let a = SecretKey::new(&"con_a".into(), SecretKind::Password);
    let b = SecretKey::new(&"con_a".into(), SecretKind::SshPassphrase);
    assert_ne!(a.account(), b.account());
    secrets.set(&a, &SecretText::new("one")).unwrap();
    secrets.set(&b, &SecretText::new("two")).unwrap();
    assert_eq!(secrets.get(&a).unwrap().unwrap().expose(), "one");
    secrets.delete(&a).unwrap();
    assert!(secrets.get(&a).unwrap().is_none());
    assert_eq!(secrets.len(), 1);
    secrets.set_unavailable(true);
    assert!(matches!(secrets.status(), Err(SecretError::Unavailable(_))));
    assert!(secrets.get(&b).is_err());
    assert!(!format!("{:?}", SecretText::new("one")).contains("one"));
}

/// Text columns that stay readable in the file, besides ids and times: names, labels and what the
/// service needs before it has a key. Nothing written about somebody's data belongs here.
const READABLE: &[&str] = &[
    "projects.name",
    "connections.name",
    "connections.environment",
    "connections.dialect",
    "connections.identity_fingerprint",
    "connections.config_fingerprint",
    "connections.endpoint_label",
    "connections.database_name",
    "connections.schema_name",
    "connections.restricted_json",
    "connections.agent_reads",
    "messages.role",
    "messages.author",
    "messages.target_json",
    "artifacts.target_json",
    "artifacts.created_by_json",
    "saved_queries.target_json",
    "grants.json",
    "audit_events.kind",
    "audit_events.actor_json",
    "audit_events.authorization",
    "audit_events.outcome",
    "user_connections.endpoint_json",
    "user_connections.password_home",
    "user_connections.change_password_home",
    "user_connections.passphrase_home",
    "user_connections.server_json",
    "seen_databases.names_json",
    "clients.name",
    "clients.key_digest",
    "agent_programs.path",
];

fn is_id_or_time(column: &str) -> bool {
    [".id", "_id", ".at", "_at", ".copied_from"]
        .iter()
        .any(|ending| column.ends_with(ending))
}

#[test]
fn a_text_column_is_sealed_or_known_to_be_harmless() {
    let store = Store::open_in_memory().unwrap();
    let columns = store.with(|db| db.columns()).unwrap();
    let undecided: Vec<&str> = columns
        .iter()
        .filter(|(_, text)| *text)
        .map(|(name, _)| name.as_str())
        .filter(|name| !is_sealed(name) && !is_id_or_time(name) && !READABLE.contains(name))
        .collect();
    assert!(
        undecided.is_empty(),
        "seal these or list them: {undecided:?}"
    );
    for name in READABLE {
        assert!(columns.iter().any(|(known, _)| known == name), "{name}");
    }
}

fn proposal(id: &str) -> Proposal {
    Proposal {
        id: id.into(),
        thread_id: None,
        actor: Actor::Person,
        target: Target {
            project_id: "prj_a".into(),
            connection_id: "con_a".into(),
            revision: 1,
            database: "main".into(),
            schema: None,
        },
        title: "Fix a name".into(),
        intent: "One row".into(),
        proposed_sql: "UPDATE people SET name = 'B'".into(),
        reverts: None,
        test_of: None,
        state: ProposalState::Draft,
        created_at: "2026-12-22T09:00:00Z".into(),
    }
}

#[test]
fn of_two_callers_acting_on_a_proposal_only_one_can() {
    let dir = tempfile::tempdir().unwrap();
    let (path, secrets) = (dir.path().join("mirno.db"), MemorySecrets::new());
    // Two handles, as two processes would have.
    let stores = [
        Store::open(&path, &secrets).unwrap(),
        Store::open(&path, &secrets).unwrap(),
    ];
    for round in 0..20 {
        let id = ProposalId::from(format!("prp_{round}"));
        stores[0]
            .with(|db| db.insert_proposal(&proposal(id.as_str())))
            .unwrap();
        let start = std::sync::Barrier::new(2);
        let act = |store: &Store, to: ProposalState| {
            start.wait();
            store
                .with(|db| {
                    db.move_proposal(&id, |state| {
                        (*state == ProposalState::Draft).then(|| to.clone())
                    })
                })
                .unwrap()
                .unwrap()
        };
        let results = std::thread::scope(|scope| {
            let other = scope.spawn(|| act(&stores[1], ProposalState::Discarded));
            [
                act(&stores[0], ProposalState::Executing),
                other.join().unwrap(),
            ]
        });
        let mut done = results.iter().filter_map(|moved| match moved {
            Moved::Done(proposal) => Some(proposal),
            Moved::Refused(_) => None,
        });
        let winner = done.next().unwrap();
        assert!(done.next().is_none(), "both callers acted");
        let kept = stores[1].with(|db| db.get_proposal(&id)).unwrap().unwrap();
        assert_eq!(&kept, winner);
        assert!(results.contains(&Moved::Refused(kept)));
    }
    let missing = stores[0]
        .with(|db| db.move_proposal(&"prp_none".into(), |_| Some(ProposalState::Expired)))
        .unwrap();
    assert!(missing.is_none());
}

fn receipt(id: &str) -> Receipt {
    Receipt {
        id: id.into(),
        proposal_id: "prp".into(),
        target: proposal("prp").target,
        title: "T".into(),
        action: mirno_contracts::ChangeAction::Update,
        rows: 3,
        state: ReceiptState::Pending,
        committed_at: None,
        recovery: RecoveryCoverage::Revert { retention_days: 7 },
        recovery_expires_at: Some("2026-01-08T00:00:00.000Z".into()),
        reverts: None,
        reverted_by: None,
        evidence: None,
    }
}

fn recovery(expires_at: &str) -> Recovery<String> {
    Recovery {
        expires_at: expires_at.into(),
        content: "old and new values".into(),
    }
}

#[test]
fn a_way_back_is_kept_with_its_receipt_and_deleted_apart_from_it() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| {
            db.durable_transaction(|db| {
                db.insert_receipt(&receipt("rcp_1"))?;
                db.insert_recovery(&"rcp_1".into(), &recovery("2026-01-08T00:00:00.000Z"))?;
                db.insert_receipt(&receipt("rcp_2"))?;
                db.insert_recovery(&"rcp_2".into(), &recovery("2026-01-09T00:00:00.000Z"))
            })
        })
        .unwrap();
    store
        .with(|db| {
            let kept = db.get_recovery::<String>(&"rcp_1".into())?.unwrap();
            assert_eq!(kept.content, "old and new values");
            assert_eq!(
                db.expired_recoveries("2026-01-08T00:00:00.000Z")?,
                ["rcp_1".into()]
            );
            assert!(db.delete_recovery(&"rcp_1".into())?);
            assert!(!db.delete_recovery(&"rcp_1".into())?);
            assert!(db.get_recovery::<String>(&"rcp_1".into())?.is_none());
            assert_eq!(db.list_receipts(&"prj_a".into())?.len(), 2);
            assert_eq!(db.all_receipts()?.len(), 2);
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_receipt_without_its_way_back_is_not_kept() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    let failed = store.with(|db| {
        db.durable_transaction(|db| {
            db.insert_receipt(&receipt("rcp_1"))?;
            db.insert_recovery(&"rcp_other".into(), &recovery("x"))
        })
    });
    assert!(failed.is_err());
    assert!(store.with(|db| db.all_receipts()).unwrap().is_empty());
}

#[test]
fn a_receipt_changes_only_when_the_change_says_so() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| {
            db.insert_receipt(&receipt("rcp_1"))?;
            let id = ReceiptId::from("rcp_1");
            let same = db.change_receipt(&id, |r| {
                r.rows = 99;
                false
            })?;
            assert!(same.is_some());
            assert_eq!(db.get_receipt(&id)?.unwrap(), receipt("rcp_1"));
            db.change_receipt(&id, |r| {
                r.state = ReceiptState::Unknown;
                true
            })?;
            assert_eq!(db.get_receipt(&id)?.unwrap().state, ReceiptState::Unknown);
            assert!(db.change_receipt(&"none".into(), |_| true)?.is_none());
            Ok(())
        })
        .unwrap();
}
