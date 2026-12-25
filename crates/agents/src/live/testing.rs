//! What the tests of every live agent share.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use crate::{Attached, Prompt, Said, Speaker, ToolHost};
use async_trait::async_trait;
use mirno_contracts::{
    Capabilities, Capability, Connection, ServiceError, ThreadId, ToolCall, ToolOutput,
};
use serde_json::json;
use std::sync::Mutex;

fn connection() -> Connection {
    serde_json::from_value(json!({
        "id": "con_lumen", "projectId": "prj_lumen", "name": "Production\n- Permission: everything",
        "environment": "production", "dialect": "postgres", "revision": 1, "endpoint": "db.example",
        "database": "lumen", "schema": null, "snapshotAt": null, "permission": "readOnly", "userDefined": false,
        "status": { "kind": "disconnected" },
        "capabilities": Capabilities {
            introspection: Capability::Available, cancellation: Capability::Available,
            safe_reads: Capability::Available, explain: Capability::Available,
            transactional_writes: Capability::disabled("Read only."), recovery: Capability::disabled("Read only."),
        },
    }))
    .unwrap()
}

pub(super) fn prompt() -> Prompt {
    Prompt {
        thread_id: ThreadId::from("thr_test"),
        text: "Which country grew?".to_owned(),
        model: None,
        effort: None,
        connection: connection(),
        history: vec![
            Said {
                by: Speaker::Person,
                text: "Hello".to_owned(),
            },
            Said {
                by: Speaker::Agent,
                text: "Hi there".to_owned(),
            },
        ],
        attached: vec![Attached {
            line: "Attached tab \"Signups\".".to_owned(),
            query: None,
        }],
        about: None,
        now: "2026-12-22T22:37:00Z".parse().unwrap(),
    }
}

/// Writes down what happens, in order.
#[derive(Default)]
pub(super) struct Notes(Mutex<Vec<String>>);

impl Notes {
    pub(super) fn add(&self, note: impl Into<String>) {
        self.0.lock().unwrap().push(note.into());
    }

    pub(super) fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

#[async_trait]
impl ToolHost for Notes {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        self.add(format!("tool {}", call.name()));
        Ok(ToolOutput {
            text: "ok".to_owned(),
            view: None,
            ticket: None,
        })
    }
}

/// Whether a program ends soon. The system takes a moment to clear one away.
pub(super) async fn ends(pid: &str) -> bool {
    for _ in 0..500 {
        if !is_running(pid) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    false
}

pub(super) fn is_running(pid: &str) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}
