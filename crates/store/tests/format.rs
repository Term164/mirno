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

#[test]
fn the_form_of_changes_and_receipts_is_pinned() {
    let now = json!({ "proposal": shape::<Proposal>(), "receipt": shape::<Receipt>() });
    let place = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/format/changes-{CHANGE_FORMAT}.json"));
    let pinned = std::fs::read_to_string(&place).unwrap_or_default();
    if serde_json::from_str(&pinned).ok().as_ref() == Some(&now) {
        return;
    }
    let made = Path::new(env!("CARGO_TARGET_TMPDIR")).join("changes.json");
    std::fs::write(&made, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
    panic!(
        "The form in which changes are kept is not the one in {}. If every file with the old form \
         can still be read, because something was only added and may be missing, copy {} over it. \
         If not, add 1 to CHANGE_FORMAT and teach `db/format.rs` to read the old form.",
        place.display(),
        made.display()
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
