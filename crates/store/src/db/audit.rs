//! What was done, by whom and with which permission.

use super::{Db, json, unjson};
use crate::{AuditEvent, StoreError};
use mirno_contracts::{Actor, ConnectionId, ProjectId};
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
        let mut stmt = self.conn.prepare(
            "SELECT id, at, kind, actor_json, project_id, connection_id, revision, request_id, authorization, elapsed_ms, row_count, outcome
             FROM audit_events ORDER BY seq",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<u32>>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, u32>(9)?,
                    r.get::<_, Option<u32>>(10)?,
                    r.get::<_, String>(11)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(
                |(
                    id,
                    at,
                    kind,
                    actor,
                    project,
                    connection,
                    revision,
                    request_id,
                    authorization,
                    elapsed_ms,
                    rows,
                    outcome,
                )| {
                    Ok(AuditEvent {
                        id,
                        at,
                        kind,
                        actor: unjson::<Actor>(&actor)?,
                        project_id: project.map(ProjectId::from),
                        connection_id: connection.map(ConnectionId::from),
                        revision,
                        request_id,
                        authorization,
                        elapsed_ms,
                        rows,
                        outcome,
                    })
                },
            )
            .collect()
    }
}
