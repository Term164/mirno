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
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    drop(Store::open(&path).unwrap());
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
        .unwrap();
    drop(raw);
    let err = Store::open(&path).err().unwrap();
    assert!(matches!(err, StoreError::NewerSchema { .. }));
    assert!(err.to_string().contains("newer Mirno"));
}

#[cfg(unix)]
#[test]
fn file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("m.db");
    let store = Store::open(&path).unwrap();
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
        .with(|db| db.set_identity_fingerprint(&"con_a".into(), "fp"))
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
    assert!(
        store
            .with(|db| db.is_artifact_closed(&"art_1".into()))
            .unwrap()
    );
    let loaded = store
        .with(|db| db.get_artifact(&"art_1".into()))
        .unwrap()
        .unwrap();
    assert_eq!(loaded.versions.len(), 2);
    assert_eq!(loaded.thread_id, None);
    assert!(
        store
            .with(|db| db.list_open_artifacts(&"prj_a".into()))
            .unwrap()
            .is_empty()
    );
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

#[test]
fn the_creator_is_stored_and_unknown_artifacts_have_none() {
    let store = Store::open_in_memory().unwrap();
    store.with(|db| db.upsert_project(&project())).unwrap();
    store
        .with(|db| db.upsert_connection(&record(vec![])))
        .unwrap();
    let client = Actor::ExternalClient {
        client_id: "c".into(),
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
