//! What people and agents write is unreadable in the file, and stays out of it without a key.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use mirno_contracts::{
    Actor, AreaName, Artifact, ArtifactVersion, Cell, ColumnType, ContentStorage, Message,
    MessagePart, MessageRole, Project, QueryParam, Receipt, ReceiptState, RecoveryCoverage,
    SavedQuery, SecretText, TableRef, Target, ThreadSummary,
};
use mirno_store::{MemorySecrets, Recovery, SecretKey, SecretStore, Store};
use std::path::{Path, PathBuf};

const NOW: &str = "2026-12-22T09:00:00Z";
const MARK: &str = "marker-in-text";

fn target() -> Target {
    Target {
        project_id: "prj".into(),
        connection_id: "con".into(),
        revision: 1,
        database: "main".into(),
        schema: None,
    }
}

fn thread(title: &str) -> ThreadSummary {
    ThreadSummary {
        id: "thr".into(),
        project_id: "prj".into(),
        title: title.into(),
        pinned: false,
        updated_at: NOW.into(),
    }
}

fn message(text: &str) -> Message {
    Message {
        id: "msg".into(),
        thread_id: "thr".into(),
        role: MessageRole::User,
        provider_id: None,
        author: None,
        target: target(),
        parts: vec![MessagePart::Text { text: text.into() }],
        created_at: NOW.into(),
    }
}

fn param(text: &str) -> QueryParam {
    QueryParam {
        label: "p".into(),
        param_type: ColumnType::Text,
        value: Some(Cell::Text {
            v: text.into(),
            truncated: false,
            bytes: 1,
        }),
    }
}

fn artifact() -> Artifact {
    Artifact {
        id: "art".into(),
        thread_id: Some("thr".into()),
        title: format!("{MARK} title"),
        target: target(),
        copied_from: None,
        draft_sql: format!("select '{MARK}'"),
        draft_params: vec![param(MARK)],
        versions: vec![ArtifactVersion {
            version: 1,
            sql: format!("select '{MARK}' -- one"),
            params: vec![param(MARK)],
            chart: None,
            note: Some(MARK.into()),
            message_id: None,
            author: None,
            created_at: NOW.into(),
            result: None,
            result_available: false,
        }],
        updated_at: NOW.into(),
    }
}

/// Fills every kind of content the app writes.
fn write(store: &Store) {
    store
        .with(|db| {
            db.upsert_project(&Project {
                id: "prj".into(),
                name: "Project".into(),
                default_connection_id: None,
                sample_data: false,
            })?;
            db.insert_thread(&thread(&format!("{MARK} thread")), NOW)?;
            db.insert_message(&message(&format!("{MARK} message")))?;
            db.insert_artifact(&artifact(), true, &Actor::Person)?;
            db.insert_saved_query(&SavedQuery {
                id: "sav".into(),
                title: format!("{MARK} saved"),
                sql: format!("select '{MARK}'"),
                target: target(),
                updated_at: NOW.into(),
            })?;
            db.insert_receipt(&receipt())?;
            db.insert_recovery(
                &"rcp".into(),
                &Recovery {
                    expires_at: NOW.into(),
                    content: format!("{MARK} old value"),
                },
            )
        })
        .unwrap();
}

fn receipt() -> Receipt {
    Receipt {
        id: "rcp".into(),
        proposal_id: "prp".into(),
        target: target(),
        title: format!("{MARK} change"),
        action: mirno_contracts::ChangeAction::Update,
        rows: 1,
        state: ReceiptState::Committed,
        committed_at: Some(NOW.into()),
        recovery: RecoveryCoverage::Revert { retention_days: 7 },
        recovery_expires_at: Some(NOW.into()),
        reverts: None,
        reverted_by: None,
        evidence: None,
    }
}

fn bytes_in(dir: &Path) -> Vec<u8> {
    std::fs::read_dir(dir)
        .unwrap()
        .flat_map(|entry| std::fs::read(entry.unwrap().path()).unwrap())
        .collect()
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|part| part == needle.as_bytes())
}

struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }
    fn path(&self) -> PathBuf {
        self.dir.path().join("mirno.db")
    }
    fn holds(&self, needle: &str) -> bool {
        contains(&bytes_in(self.dir.path()), needle)
    }
    fn count(&self) -> usize {
        std::fs::read_dir(self.dir.path())
            .unwrap()
            .filter(|e| {
                let name = e.as_ref().unwrap().file_name();
                name.to_string_lossy().ends_with(".db")
            })
            .count()
    }
}

#[test]
fn nothing_written_is_readable_in_the_file_and_all_of_it_comes_back() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    let store = Store::open(&files.path(), &secrets).unwrap();
    assert_eq!(store.content(), &ContentStorage::Kept);
    write(&store);
    store
        .with(|db| {
            db.update_draft(
                &"art".into(),
                Some(&format!("{MARK} renamed")),
                &format!("select '{MARK}' -- two"),
                &[param(MARK)],
                true,
                NOW,
            )?;
            db.update_thread(&"thr".into(), Some(&format!("{MARK} again")), None, NOW)?;
            db.set_message_parts(
                &"msg".into(),
                &[MessagePart::Text {
                    text: format!("{MARK} edited"),
                }],
            )
        })
        .unwrap();
    // While it is open the journal is a file of its own.
    assert!(!files.holds(MARK));
    assert!(files.holds("Project"), "the check reads the right files");
    drop(store);
    assert!(!files.holds(MARK));
    let key = secrets.get(&SecretKey::Content).unwrap().unwrap();
    assert!(!files.holds(key.expose()));

    let store = Store::open(&files.path(), &secrets).unwrap();
    store
        .with(|db| {
            let found = db.get_artifact(&"art".into())?.unwrap();
            assert_eq!(found.title, format!("{MARK} renamed"));
            assert_eq!(found.draft_sql, format!("select '{MARK}' -- two"));
            assert_eq!(found.draft_params, vec![param(MARK)]);
            assert_eq!(found.versions, artifact().versions);
            assert_eq!(db.list_messages(&"thr".into())?[0].parts.len(), 1);
            assert_eq!(db.list_saved_queries(&"prj".into())?.len(), 1);
            // A pinned change leaves the title alone.
            db.update_thread(&"thr".into(), None, Some(true), NOW)?;
            assert_eq!(
                db.get_thread(&"thr".into())?.unwrap().title,
                format!("{MARK} again")
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn a_search_still_finds_titles_and_messages() {
    let store = Store::open_in_memory().unwrap();
    write(&store);
    let found = |text: &str| {
        store
            .with(|db| db.list_threads(&"prj".into(), Some(text)))
            .unwrap()
            .len()
    };
    assert_eq!(found("MARKER-IN-TEXT thread"), 1);
    assert_eq!(found("text message"), 1);
    assert_eq!(found("100%"), 0);
    assert_eq!(found("nothing"), 0);
}

#[test]
fn without_a_credential_store_nothing_reaches_the_disk_and_nothing_is_lost() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    write(&Store::open(&files.path(), &secrets).unwrap());

    secrets.set_unavailable(true);
    let store = Store::open(&files.path(), &secrets).unwrap();
    assert!(matches!(
        store.content(),
        ContentStorage::SessionOnly { reason } if reason.contains("credential store")
    ));
    store
        .with(|db| {
            assert!(db.list_threads(&"prj".into(), None)?.is_empty());
            db.insert_thread(&thread("only now"), NOW)?;
            db.insert_message(&message("only now"))?;
            db.insert_artifact(&artifact(), true, &Actor::Person)?;
            assert_eq!(db.list_threads(&"prj".into(), Some("only"))?.len(), 1);
            db.delete_thread(&"thr".into())?;
            assert!(db.list_messages(&"thr".into())?.is_empty());
            assert!(!db.is_artifact_closed(&"art".into())?);
            // Connections and projects are not content and are still kept.
            db.upsert_project(&Project {
                id: "prj_two".into(),
                name: "Second".into(),
                default_connection_id: None,
                sample_data: false,
            })
        })
        .unwrap();
    drop(store);

    secrets.set_unavailable(false);
    let store = Store::open(&files.path(), &secrets).unwrap();
    assert_eq!(store.content(), &ContentStorage::Kept);
    store
        .with(|db| {
            assert_eq!(
                db.get_thread(&"thr".into())?.unwrap().title,
                format!("{MARK} thread")
            );
            assert_eq!(db.list_projects()?.len(), 2);
            Ok(())
        })
        .unwrap();
}

#[test]
fn content_whose_key_is_gone_is_set_aside_not_deleted() {
    for replacement in [None, Some(mirno_store::ContentKey::generate().1)] {
        let (files, secrets) = (Files::new(), MemorySecrets::new());
        write(&Store::open(&files.path(), &secrets).unwrap());
        let old = secrets.get(&SecretKey::Content).unwrap().unwrap();
        secrets.delete(&SecretKey::Content).unwrap();
        if let Some(other) = replacement {
            secrets.set(&SecretKey::Content, &other).unwrap();
        }

        let store = Store::open(&files.path(), &secrets).unwrap();
        let ContentStorage::SetAside { file } = store.content().clone() else {
            panic!("{:?}", store.content());
        };
        write(&store);
        drop(store);
        assert_eq!(files.count(), 2);
        assert_eq!(
            Store::open(&files.path(), &secrets).unwrap().content(),
            &ContentStorage::Kept
        );
        assert_eq!(files.count(), 2, "it happens once");

        // With the old key back, the copy opens like any other file.
        secrets.set(&SecretKey::Content, &old).unwrap();
        let copy = Store::open(&files.dir.path().join(file), &secrets).unwrap();
        assert_eq!(copy.content(), &ContentStorage::Kept);
        assert!(
            copy.with(|db| db.get_thread(&"thr".into()))
                .unwrap()
                .is_some()
        );
    }
}

/// The steps of `docs/backup.md`: copy the closed file, and later put the copy in its place.
#[test]
fn a_copy_of_the_closed_file_can_be_put_back() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    write(&Store::open(&files.path(), &secrets).unwrap());
    let kept = tempfile::tempdir().unwrap();
    let copy = kept.path().join("copy");
    assert_eq!(files.count(), 1);
    std::fs::copy(files.path(), &copy).unwrap();

    // Work goes on, and then the present file is moved away with its journal.
    let store = Store::open(&files.path(), &secrets).unwrap();
    store
        .with(|db| db.update_thread(&"thr".into(), Some("Later"), None, NOW))
        .unwrap();
    drop(store);
    for entry in std::fs::read_dir(files.dir.path()).unwrap() {
        let path = entry.unwrap().path();
        std::fs::rename(&path, kept.path().join(path.file_name().unwrap())).unwrap();
    }
    std::fs::copy(&copy, files.path()).unwrap();

    let store = Store::open(&files.path(), &secrets).unwrap();
    assert_eq!(store.content(), &ContentStorage::Kept);
    let thread = store.with(|db| db.get_thread(&"thr".into())).unwrap();
    assert!(thread.is_some_and(|thread| thread.title.contains(MARK)));
}

#[test]
fn text_from_before_sealing_is_sealed_when_the_file_is_opened() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    write(&Store::open(&files.path(), &secrets).unwrap());
    // The file as an earlier build left it.
    let raw = rusqlite::Connection::open(files.path()).unwrap();
    let target = serde_json::to_string(&target()).unwrap();
    let parts = serde_json::to_string(&message(&format!("{MARK} message")).parts).unwrap();
    raw.execute_batch(&format!(
        "DELETE FROM receipts; DELETE FROM messages; DELETE FROM artifacts; DELETE FROM saved_queries; DELETE FROM threads;
         INSERT INTO threads VALUES ('thr', 'prj', '{MARK} thread', 0, '{NOW}', '{NOW}');
         INSERT INTO messages (id, thread_id, role, target_json, parts_json, created_at)
             VALUES ('msg', 'thr', 'user', '{target}', '{parts}', '{NOW}');
         INSERT INTO threads VALUES ('gone', 'prj', '{MARK} deleted', 0, '{NOW}', '{NOW}');
         DELETE FROM threads WHERE id = 'gone';
         DROP TABLE content_key; DROP TABLE clients; DROP TABLE agent_programs; DROP TABLE recoveries; DROP TABLE area_names; ALTER TABLE user_connections DROP COLUMN change_password_home; ALTER TABLE user_connections DROP COLUMN server_json; ALTER TABLE user_connections DROP COLUMN follows_replaced; DROP TABLE seen_databases; ALTER TABLE messages DROP COLUMN provider_id;
         ALTER TABLE proposals DROP COLUMN format; ALTER TABLE receipts DROP COLUMN format;
         ALTER TABLE connections DROP COLUMN agent_reads;
         PRAGMA user_version = 3;"
    ))
    .unwrap();
    drop(raw);
    assert!(files.holds(MARK));

    let store = Store::open(&files.path(), &secrets).unwrap();
    assert!(!files.holds(MARK));
    assert_eq!(store.content(), &ContentStorage::Kept);
    store
        .with(|db| {
            assert_eq!(
                db.get_thread(&"thr".into())?.unwrap().title,
                format!("{MARK} thread")
            );
            assert_eq!(
                db.list_messages(&"thr".into())?,
                vec![message(&format!("{MARK} message"))]
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn cleaning_that_was_cut_short_is_done_at_the_next_start() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    write(&Store::open(&files.path(), &secrets).unwrap());
    // Sealed, but an old page with readable text is still in the file.
    let raw = rusqlite::Connection::open(files.path()).unwrap();
    raw.execute_batch(&format!(
        "PRAGMA secure_delete = OFF;
         INSERT INTO threads VALUES ('gone', 'prj', '{MARK} deleted', 0, '{NOW}', '{NOW}');
         DELETE FROM threads WHERE id = 'gone';
         UPDATE content_key SET cleaned = 0;"
    ))
    .unwrap();
    drop(raw);
    assert!(files.holds(MARK));
    let store = Store::open(&files.path(), &secrets).unwrap();
    assert!(!files.holds(MARK));
    assert_eq!(store.content(), &ContentStorage::Kept);
}

#[test]
fn a_sealed_value_cannot_be_moved_or_replaced() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    write(&Store::open(&files.path(), &secrets).unwrap());
    let raw = rusqlite::Connection::open(files.path()).unwrap();
    for change in [
        "UPDATE threads SET title = (SELECT title FROM artifacts)",
        "UPDATE threads SET title = 'plain'",
    ] {
        raw.execute(change, []).unwrap();
        let store = Store::open(&files.path(), &secrets).unwrap();
        assert!(store.with(|db| db.get_thread(&"thr".into())).is_err());
    }
}

#[test]
fn a_damaged_key_does_not_stop_the_app() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    write(&Store::open(&files.path(), &secrets).unwrap());
    for damaged in ["", "zz", "é"] {
        secrets
            .set(&SecretKey::Content, &SecretText::new(damaged))
            .unwrap();
        let store = Store::open(&files.path(), &secrets).unwrap();
        assert!(matches!(store.content(), ContentStorage::SetAside { .. }));
    }
}

fn area_name(table: &str, name: &str) -> AreaName {
    AreaName {
        table: TableRef {
            schema: "main".into(),
            name: table.into(),
        },
        name: name.into(),
    }
}

#[test]
fn names_of_areas_are_sealed_and_go_with_their_connection() {
    let (files, secrets) = (Files::new(), MemorySecrets::new());
    let store = Store::open(&files.path(), &secrets).unwrap();
    let names = vec![area_name("orders", MARK)];
    store
        .with(|db| {
            assert!(db.area_names(&"con".into())?.is_empty());
            db.set_area_names(&"con".into(), &names)?;
            assert_eq!(db.area_names(&"con".into())?, names);
            assert!(db.area_names(&"other".into())?.is_empty());
            Ok(())
        })
        .unwrap();
    drop(store);
    assert!(!files.holds(MARK));

    let store = Store::open(&files.path(), &secrets).unwrap();
    store
        .with(|db| {
            assert_eq!(db.area_names(&"con".into())?, names);
            db.set_area_names(&"con".into(), &[])?;
            assert!(db.area_names(&"con".into())?.is_empty());
            Ok(())
        })
        .unwrap();
}
