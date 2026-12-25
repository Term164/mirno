//! What was done, by whom and with which permission.

use super::{Db, json, unjson};
use crate::{AuditEvent, StoreError};
use mirno_contracts::{ConnectionId, ProjectId};
use rusqlite::params;

impl Db<'_> {
    pub fn insert_audit(&self, event: &AuditEvent) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO audit_events (id, at, kind, actor_json, project_id, connection_id, revision, request_id, authorization, elapsed_ms, row_count, outcome)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                event.id,
                event.at,
                event.kind,
                json(&event.actor)?,
                event.project_id.as_ref().map(ProjectId::as_str),
                event.connection_id.as_ref().map(ConnectionId::as_str),
                event.revision,
                event.request_id,
                event.authorization,
                event.elapsed_ms,
                event.rows,
                event.outcome
            ],
        )?;
        Ok(())
    }

    /// Oldest first.
    pub fn list_audit(&self) -> Result<Vec<AuditEvent>, StoreError> {
        self.query_readable(
            "audit events",
            "SELECT id, at, kind, actor_json, project_id, connection_id, revision, request_id, authorization, elapsed_ms, row_count, outcome
             FROM audit_events ORDER BY seq",
            [],
            |r| {
                Ok(AuditEvent {
                    id: r.get("id")?,
                    at: r.get("at")?,
                    kind: r.get("kind")?,
                    actor: unjson(&r.get::<_, String>("actor_json")?)?,
                    project_id: r.get::<_, Option<String>>("project_id")?.map(ProjectId::from),
                    connection_id: r
                        .get::<_, Option<String>>("connection_id")?
                        .map(ConnectionId::from),
                    revision: r.get("revision")?,
                    request_id: r.get("request_id")?,
                    authorization: r.get("authorization")?,
                    elapsed_ms: r.get("elapsed_ms")?,
                    rows: r.get("row_count")?,
                    outcome: r.get("outcome")?,
                })
            },
        )
    }
}
