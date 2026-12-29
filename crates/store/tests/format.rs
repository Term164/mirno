//! What is in the files of people has to stay readable.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

use mirno_contracts::*;
use mirno_store::*;
use serde_json::{Value, json};
use std::path::Path;

/// The shape of a type without its documentation.
fn shape<T: schemars::JsonSchema>() -> Value {
    fn plain(value: Value) -> Value {
        match value {
            Value::Object(map) => map
                .into_iter()
                .filter(|(name, value)| {
                    !(value.is_string() && ["description", "title", "$schema"].contains(&&**name))
                })
                .map(|(name, value)| (name, plain(value)))
                .collect(),
            Value::Array(items) => items.into_iter().map(plain).collect(),
            other => other,
        }
    }
    plain(serde_json::to_value(schemars::schema_for!(T)).unwrap())
}

/// Fails when a type that is kept in the file looks different from what `pinned` says.
fn check_form(pinned: &str, now: &Value, otherwise: &str) {
    let place = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/format")
        .join(pinned);
    let kept = std::fs::read_to_string(&place).unwrap_or_default();
    if serde_json::from_str(&kept).ok().as_ref() == Some(now) {
        return;
    }
    let made = Path::new(env!("CARGO_TARGET_TMPDIR")).join(pinned);
    std::fs::write(&made, serde_json::to_string_pretty(now).unwrap() + "\n").unwrap();
    panic!(
        "What is kept in the file does not have the form in {}. If every file with the old form \
         can still be read, because something was only added and may be missing, copy {} over it. \
         If not, {otherwise}",
        place.display(),
        made.display()
    );
}

#[test]
fn the_form_of_changes_and_receipts_is_pinned() {
    let now = json!({ "proposal": shape::<Proposal>(), "receipt": shape::<Receipt>() });
    check_form(
        &format!("changes-{CHANGE_FORMAT}.json"),
        &now,
        "add 1 to CHANGE_FORMAT and teach `db/format.rs` to read the old form.",
    );
}

/// Every type besides those above that is written to a column as JSON or as the name of a variant.
#[test]
fn the_form_of_everything_else_is_pinned() {
    let now = json!({
        "actor": shape::<Actor>(),
        "chart": shape::<ChartSpec>(),
        "dialect": shape::<Dialect>(),
        "endpoint": shape::<DraftEndpoint>(),
        "environment": shape::<Environment>(),
        "grant": shape::<Grant>(),
        "messageParts": shape::<Vec<MessagePart>>(),
        "messageRole": shape::<MessageRole>(),
        "params": shape::<Vec<QueryParam>>(),
        "result": shape::<ResultSummary>(),
        "target": shape::<Target>(),
    });
    check_form(
        "records.json",
        &now,
        "add a migration to `migrations.rs` that brings old files to the new form.",
    );
}

/// Whether everything in `old` is in `new` as well. A later version may write more.
fn keeps(new: &Value, old: &Value) -> bool {
    match (new, old) {
        (Value::Object(new), Value::Object(old)) => old
            .iter()
            .all(|(name, old)| new.get(name).is_some_and(|new| keeps(new, old))),
        (Value::Array(new), Value::Array(old)) => {
            new.len() == old.len() && new.iter().zip(old).all(|(new, old)| keeps(new, old))
        }
        _ => new == old,
    }
}

/// Texts as an earlier version wrote them.
#[test]
fn a_change_from_an_earlier_version_can_be_read() {
    let texts = include_str!("format/changes-1.jsonl");
    let mut states = Vec::new();
    for text in texts.lines() {
        let proposal: Proposal = serde_json::from_str(text).unwrap();
        let old: Value = serde_json::from_str(text).unwrap();
        let new = serde_json::to_value(&proposal).unwrap();
        assert!(keeps(&new, &old), "{new} lost a part of {old}");
        let state = serde_json::to_value(&proposal.state).unwrap();
        states.push(state["kind"].as_str().unwrap().to_owned());
    }
    assert_eq!(
        states,
        [
            "draft",
            "previewed",
            "expired",
            "ineligible",
            "discarded",
            "executing",
            "committed",
            "conflict",
            "failed",
            "outcomeUnknown",
        ]
    );
}

/// Texts as an earlier version wrote them, one for each type and variant.
#[test]
fn a_record_from_an_earlier_version_can_be_read() {
    fn read<T: serde::de::DeserializeOwned + serde::Serialize>(old: &Value) {
        let record: T =
            serde_json::from_value(old.clone()).unwrap_or_else(|e| panic!("{e}: {old}"));
        let new = serde_json::to_value(&record).unwrap();
        assert!(keeps(&new, old), "{new} lost a part of {old}");
    }
    let texts: Value = serde_json::from_str(include_str!("format/records-old.json")).unwrap();
    for (kind, texts) in texts.as_object().unwrap() {
        for text in texts.as_array().unwrap() {
            match kind.as_str() {
                "actor" => read::<Actor>(text),
                "chart" => read::<ChartSpec>(text),
                "endpoint" => read::<DraftEndpoint>(text),
                "grant" => read::<Grant>(text),
                "messageParts" => read::<Vec<MessagePart>>(text),
                "params" => read::<Vec<QueryParam>>(text),
                "result" => read::<ResultSummary>(text),
                "target" => read::<Target>(text),
                other => panic!("no type for {other}"),
            }
        }
    }
}

fn proposal(id: &str) -> Proposal {
    let first = include_str!("format/changes-1.jsonl")
        .lines()
        .next()
        .unwrap();
    Proposal {
        id: id.into(),
        ..serde_json::from_str(first).unwrap()
    }
}

fn receipt(id: &str) -> Receipt {
    let proposal = proposal("prp_new");
    Receipt {
        id: id.into(),
        proposal_id: proposal.id,
        target: proposal.target,
        title: proposal.title,
        action: mirno_contracts::ChangeAction::Update,
        rows: 1,
        state: ReceiptState::Pending,
        committed_at: None,
        recovery: RecoveryCoverage::Revert { retention_days: 7 },
        recovery_expires_at: None,
        reverts: None,
        reverted_by: None,
        evidence: None,
    }
}

#[test]
fn a_record_that_cannot_be_read_does_not_hide_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mirno.db");
    let store = Store::open(&path, &MemorySecrets::new()).unwrap();
    store
        .with(|db| {
            for id in ["prp_old", "prp_new"] {
                db.insert_proposal(&proposal(id))?;
            }
            for id in ["rcp_old", "rcp_new"] {
                db.insert_receipt(&receipt(id))?;
                let recovery = Recovery {
                    expires_at: "2026-12-31".into(),
                    content: "values".to_owned(),
                };
                db.insert_recovery(&id.into(), &recovery)?;
            }
            Ok(())
        })
        .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "UPDATE proposals SET format = 99 WHERE id = 'prp_old';
             UPDATE receipts SET format = 99 WHERE id = 'rcp_old';
             UPDATE recoveries SET format = 99 WHERE receipt_id = 'rcp_old';",
        )
        .unwrap();
    store
        .with(|db| {
            let project = proposal("prp_new").target.project_id;
            assert_eq!(db.list_proposals(&project)?, [proposal("prp_new")]);
            assert_eq!(db.all_proposals()?, [proposal("prp_new")]);
            assert_eq!(db.list_receipts(&project)?, [receipt("rcp_new")]);
            assert_eq!(db.all_receipts()?, [receipt("rcp_new")]);
            let old = db.get_proposal(&"prp_old".into());
            assert!(matches!(old, Err(StoreError::Unreadable)));
            let old = db.get_recovery::<String>(&"rcp_old".into());
            assert!(matches!(old, Err(StoreError::Unreadable)));
            // It is left as it is, and does not stop a record that is written with it.
            let moved = db.move_proposal(&"prp_old".into(), |_| Some(ProposalState::Expired))?;
            assert!(moved.is_none());
            assert!(db.change_receipt(&"rcp_old".into(), |_| true)?.is_none());
            Ok(())
        })
        .unwrap();
}

/// Every file has records of its own kind that a person needs, so one bad record costs only itself.
#[test]
fn a_bad_record_does_not_keep_a_person_from_the_rest() {
    let old: Value = serde_json::from_str(include_str!("format/records-old.json")).unwrap();
    let grant = |id: &str| Grant {
        id: id.into(),
        ..serde_json::from_value(old["grant"][0].clone()).unwrap()
    };
    let target: Target = serde_json::from_value(old["target"][0].clone()).unwrap();
    let message = |id: &str| Message {
        id: id.into(),
        thread_id: "thr_a".into(),
        role: MessageRole::User,
        provider_id: None,
        author: None,
        target: target.clone(),
        parts: vec![MessagePart::Text { text: id.into() }],
        created_at: "2026-12-23T09:00:00.000Z".into(),
    };
    let query = |id: &str| SavedQuery {
        id: id.into(),
        title: id.into(),
        sql: "select 1".into(),
        target: target.clone(),
        updated_at: "2026-12-23T09:00:00.000Z".into(),
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mirno.db");
    let store = Store::open(&path, &MemorySecrets::new()).unwrap();
    store
        .with(|db| {
            db.upsert_project(&Project {
                id: target.project_id.clone(),
                name: "A".into(),
                default_connection_id: None,
                sample_data: false,
            })?;
            db.upsert_connection(&ConnectionRecord {
                id: target.connection_id.clone(),
                project_id: target.project_id.clone(),
                name: "Local".into(),
                environment: Environment::Local,
                dialect: Dialect::Sqlite,
                revision: 0,
                policy_version: 1,
                identity_fingerprint: None,
                config_fingerprint: "sqlite".into(),
                endpoint_label: "a.db".into(),
                database: target.database.clone(),
                schema: None,
                snapshot_at: None,
                restricted_columns: vec![],
                agent_reads: AgentReads::Ask,
            })?;
            let thread = ThreadSummary {
                id: "thr_a".into(),
                project_id: target.project_id.clone(),
                title: "t".into(),
                pinned: false,
                updated_at: "2026-12-23T09:00:00.000Z".into(),
            };
            db.insert_thread(&thread, &thread.updated_at)?;
            for id in ["bad", "good"] {
                assert!(db.insert_grant(&grant(id), None)?);
                db.insert_message(&message(id))?;
                db.insert_saved_query(&query(id))?;
            }
            Ok(())
        })
        .unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "UPDATE grants SET json = '{}' WHERE id = 'bad';
             UPDATE messages SET target_json = '{}' WHERE id = 'bad';
             UPDATE saved_queries SET target_json = '{}' WHERE id = 'bad';",
        )
        .unwrap();
    store
        .with(|db| {
            assert_eq!(db.list_messages(&"thr_a".into())?, [message("good")]);
            assert_eq!(db.list_saved_queries(&target.project_id)?, [query("good")]);
            assert_eq!(
                db.unrevoked_grants(&grant("good").connection_id)?,
                [grant("good")]
            );
            assert_eq!(
                db.unrevoked_grants_of(&grant("good").actor)?,
                [grant("good")]
            );
            // The start ends every grant. One that cannot be read does not stop the app.
            assert_eq!(db.revoke_all_grants("2026-12-24T09:00:00.000Z")?, 1);
            assert_eq!(db.revoke_all_grants("2026-12-24T09:00:00.000Z")?, 0);
            Ok(())
        })
        .unwrap();
}
