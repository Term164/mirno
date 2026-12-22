use crate::{
    AuditEvent, ConnectionRecord, ConnectionUpsert, SecretHome, StoreError, UserConnectionRecord,
};
use mirno_contracts::{
    Actor, Artifact, ArtifactId, ArtifactVersion, ChartSpec, ConnectionId, Grant, GrantId, Message,
    MessageId, MessagePart, MessageRole, Project, ProjectId, Proposal, ProposalId, QueryParam,
    Receipt, ReceiptId, ResultSummary, SavedQuery, SavedQueryId, Target, ThreadId, ThreadSummary,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Serialize, de::DeserializeOwned};

/// Typed access to the metadata tables. Obtained through [`crate::Store::call`].
pub struct Db<'a> {
    conn: &'a Connection,
}

fn json<T: Serialize>(value: &T) -> Result<String, StoreError> {
    Ok(serde_json::to_string(value)?)
}

fn unjson<T: DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_str(text)?)
}

fn label<T: Serialize>(value: &T) -> Result<String, StoreError> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(s) => Ok(s),
        other => Ok(other.to_string()),
    }
}

fn unlabel<T: DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    Ok(serde_json::from_value(serde_json::Value::String(
        text.to_owned(),
    ))?)
}

/// Drops values so they are never written. The labels and types remain.
#[must_use]
pub fn scrub_params(params: &[QueryParam]) -> Vec<QueryParam> {
    params
        .iter()
        .map(|p| QueryParam {
            value: None,
            ..p.clone()
        })
        .collect()
}

fn params_json(params: &[QueryParam], persist_values: bool) -> Result<String, StoreError> {
    if persist_values {
        json(&params)
    } else {
        json(&scrub_params(params))
    }
}

fn like_pattern(search: &str) -> String {
    let escaped = search
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

impl<'a> Db<'a> {
    pub(crate) fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Runs several statements atomically.
    pub fn transaction<T>(
        &self,
        f: impl FnOnce(&Db<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        self.conn.execute_batch("BEGIN IMMEDIATE")?;
        match f(self) {
            Ok(value) => {
                self.conn.execute_batch("COMMIT")?;
                Ok(value)
            }
            Err(error) => {
                let _ = self.conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    // ---- projects ----

    /// Inserts or renames a project. A default connection the person chose is kept.
    pub fn upsert_project(&self, project: &Project) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO projects (id, name, default_connection_id, sample_data) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, sample_data = excluded.sample_data",
            params![
                project.id.as_str(),
                project.name,
                project.default_connection_id.as_ref().map(ConnectionId::as_str),
                project.sample_data
            ],
        )?;
        Ok(())
    }

    pub fn get_project(&self, id: &ProjectId) -> Result<Option<Project>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, name, default_connection_id, sample_data FROM projects WHERE id = ?1",
                [id.as_str()],
                project_row,
            )
            .optional()?)
    }

    pub fn list_projects(&self) -> Result<Vec<Project>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, default_connection_id, sample_data FROM projects ORDER BY name, id",
        )?;
        let rows = stmt.query_map([], project_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn set_default_connection(
        &self,
        project: &ProjectId,
        connection: &ConnectionId,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE projects SET default_connection_id = ?2 WHERE id = ?1",
            params![project.as_str(), connection.as_str()],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    // ---- connections ----

    /// Upserts by id. A changed endpoint, environment, restricted column set or policy version
    /// bumps the revision and forgets the recorded identity.
    pub fn upsert_connection(
        &self,
        incoming: &ConnectionRecord,
    ) -> Result<ConnectionUpsert, StoreError> {
        self.upsert_connection_keeping(incoming, false)
    }

    /// Like [`Self::upsert_connection`]. With `keep_identity` a revision bump still moves the
    /// recorded identity along, for changes that do not point the connection at another server.
    pub fn upsert_connection_keeping(
        &self,
        incoming: &ConnectionRecord,
        keep_identity: bool,
    ) -> Result<ConnectionUpsert, StoreError> {
        let existing = self.get_connection(&incoming.id)?;
        let mut record = incoming.clone();
        let mut bumped = false;
        if let Some(old) = existing {
            record.revision = old.revision;
            record.identity_fingerprint = old.identity_fingerprint;
            if old.config_fingerprint != incoming.config_fingerprint
                || old.policy_version != incoming.policy_version
            {
                record.revision = old.revision + 1;
                if !keep_identity {
                    record.identity_fingerprint = None;
                }
                bumped = true;
            }
        } else if record.revision == 0 {
            record.revision = 1;
        }
        self.conn.execute(
            "INSERT INTO connections (id, project_id, name, environment, dialect, revision, policy_version,
                identity_fingerprint, config_fingerprint, endpoint_label, database_name, schema_name, snapshot_at, restricted_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(id) DO UPDATE SET project_id = excluded.project_id, name = excluded.name,
                environment = excluded.environment, dialect = excluded.dialect, revision = excluded.revision,
                policy_version = excluded.policy_version, identity_fingerprint = excluded.identity_fingerprint,
                config_fingerprint = excluded.config_fingerprint, endpoint_label = excluded.endpoint_label,
                database_name = excluded.database_name, schema_name = excluded.schema_name,
                snapshot_at = excluded.snapshot_at, restricted_json = excluded.restricted_json",
            params![
                record.id.as_str(),
                record.project_id.as_str(),
                record.name,
                label(&record.environment)?,
                label(&record.dialect)?,
                record.revision,
                record.policy_version,
                record.identity_fingerprint,
                record.config_fingerprint,
                record.endpoint_label,
                record.database,
                record.schema,
                record.snapshot_at,
                json(&record.restricted_columns)?,
            ],
        )?;
        Ok(ConnectionUpsert {
            record,
            revision_bumped: bumped,
        })
    }

    pub fn get_connection(
        &self,
        id: &ConnectionId,
    ) -> Result<Option<ConnectionRecord>, StoreError> {
        let row = self
            .conn
            .query_row(
                &format!("{CONNECTION_SELECT} WHERE id = ?1"),
                [id.as_str()],
                connection_raw,
            )
            .optional()?;
        row.map(connection_from_raw).transpose()
    }

    pub fn list_connections(&self) -> Result<Vec<ConnectionRecord>, StoreError> {
        let mut stmt = self
            .conn
            .prepare(&format!("{CONNECTION_SELECT} ORDER BY name, id"))?;
        let raws = stmt
            .query_map([], connection_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(connection_from_raw).collect()
    }

    /// Records which database a connection reached first. False when the connection has moved on
    /// to another revision, or has already learned another database.
    pub fn learn_identity(
        &self,
        id: &ConnectionId,
        revision: u32,
        fingerprint: &str,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET identity_fingerprint = ?3
             WHERE id = ?1 AND revision = ?2 AND (identity_fingerprint IS NULL OR identity_fingerprint = ?3)",
            params![id.as_str(), revision, fingerprint],
        )?;
        Ok(changed == 1)
    }

    /// Replaces the recorded identity of a connection with one the person accepted.
    pub fn set_identity(&self, id: &ConnectionId, fingerprint: &str) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET identity_fingerprint = ?2 WHERE id = ?1",
            params![id.as_str(), fingerprint],
        )?;
        if changed == 1 {
            Ok(())
        } else {
            Err(StoreError::NotFound)
        }
    }

    // ---- connections people add ----

    /// Inserts or replaces the configuration of a connection the person added. The matching
    /// `connections` row must exist.
    pub fn put_user_connection(&self, record: &UserConnectionRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO user_connections (id, endpoint_json, epoch, password_home, passphrase_home)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET endpoint_json = excluded.endpoint_json, epoch = excluded.epoch,
                password_home = excluded.password_home, passphrase_home = excluded.passphrase_home",
            params![
                record.id.as_str(),
                json(&record.endpoint)?,
                record.epoch,
                home_label(record.password),
                home_label(record.ssh_passphrase),
            ],
        )?;
        Ok(())
    }

    pub fn get_user_connection(
        &self,
        id: &ConnectionId,
    ) -> Result<Option<UserConnectionRecord>, StoreError> {
        let raw = self
            .conn
            .query_row(
                &format!("{USER_SELECT} WHERE user_connections.id = ?1"),
                [id.as_str()],
                user_raw,
            )
            .optional()?;
        raw.map(user_from_raw).transpose()
    }

    /// Every connection people added and have not removed, with its general record.
    pub fn list_user_connections(
        &self,
    ) -> Result<Vec<(ConnectionRecord, UserConnectionRecord)>, StoreError> {
        let mut statement = self
            .conn
            .prepare(&format!("{USER_SELECT} ORDER BY user_connections.id"))?;
        let raws = statement
            .query_map([], user_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|raw| {
                let user = user_from_raw(raw)?;
                let record = self.get_connection(&user.id)?.ok_or(StoreError::NotFound)?;
                Ok((record, user))
            })
            .collect()
    }

    /// Ends a connection people added. Its general row stays, marked removed, because threads
    /// and artifacts point at it as history. Its configuration is deleted.
    pub fn mark_connection_removed(&self, id: &ConnectionId, at: &str) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE connections SET removed_at = ?2 WHERE id = ?1 AND removed_at IS NULL",
            params![id.as_str(), at],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        self.conn
            .execute("DELETE FROM user_connections WHERE id = ?1", [id.as_str()])?;
        Ok(())
    }

    /// Column names of a table. Used by tests that guard what the file can hold.
    pub fn table_columns(&self, table: &str) -> Result<Vec<String>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT name FROM pragma_table_info(?1)")?;
        let names = statement
            .query_map([table], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(names)
    }

    pub fn removed_connection_ids(&self) -> Result<Vec<ConnectionId>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM connections WHERE removed_at IS NOT NULL")?;
        let ids = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .map(|id| id.map(ConnectionId::from))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    pub fn is_connection_removed(&self, id: &ConnectionId) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT removed_at IS NOT NULL FROM connections WHERE id = ?1",
                [id.as_str()],
                |row| row.get::<_, bool>(0),
            )
            .optional()?
            .unwrap_or(false))
    }

    /// Renames a project. `None` when it does not exist.
    pub fn rename_project(
        &self,
        id: &ProjectId,
        name: &str,
    ) -> Result<Option<Project>, StoreError> {
        self.conn.execute(
            "UPDATE projects SET name = ?2 WHERE id = ?1",
            params![id.as_str(), name],
        )?;
        self.get_project(id)
    }

    /// Sets or clears a project's default connection.
    pub fn replace_default_connection(
        &self,
        project: &ProjectId,
        connection: Option<&ConnectionId>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE projects SET default_connection_id = ?2 WHERE id = ?1",
            params![project.as_str(), connection.map(ConnectionId::as_str)],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    // ---- threads and messages ----

    pub fn insert_thread(
        &self,
        thread: &ThreadSummary,
        created_at: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO threads (id, project_id, title, pinned, created_at, updated_at) VALUES (?1, ?2, mirno_seal('threads.title', ?1, ?3), ?4, ?5, ?5)",
            params![thread.id.as_str(), thread.project_id.as_str(), thread.title, thread.pinned, created_at],
        )?;
        Ok(())
    }

    pub fn get_thread(&self, id: &ThreadId) -> Result<Option<ThreadSummary>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("{THREAD_SELECT} WHERE id = ?1"),
                [id.as_str()],
                thread_row,
            )
            .optional()?)
    }

    /// Newest first. A search matches title text or message text.
    pub fn list_threads(
        &self,
        project: &ProjectId,
        search: Option<&str>,
    ) -> Result<Vec<ThreadSummary>, StoreError> {
        let mut out = Vec::new();
        match search.map(str::trim).filter(|s| !s.is_empty()) {
            Some(text) => {
                let pattern = like_pattern(text);
                let mut stmt = self.conn.prepare(&format!(
                    "{THREAD_SELECT} WHERE project_id = ?1 AND
                        (mirno_open('threads.title', id, title) LIKE ?2 ESCAPE '\\' OR EXISTS
                            (SELECT 1 FROM messages WHERE thread_id = threads.id AND
                             mirno_open('messages.parts_json', messages.id, parts_json) LIKE ?2 ESCAPE '\\'))
                     ORDER BY pinned DESC, updated_at DESC, id DESC"
                ))?;
                for row in stmt.query_map(params![project.as_str(), pattern], thread_row)? {
                    out.push(row?);
                }
            }
            None => {
                let mut stmt = self.conn.prepare(&format!(
                    "{THREAD_SELECT} WHERE project_id = ?1 ORDER BY pinned DESC, updated_at DESC, id DESC"
                ))?;
                for row in stmt.query_map([project.as_str()], thread_row)? {
                    out.push(row?);
                }
            }
        }
        Ok(out)
    }

    pub fn update_thread(
        &self,
        id: &ThreadId,
        title: Option<&str>,
        pinned: Option<bool>,
        now: &str,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE threads SET title = COALESCE(mirno_seal('threads.title', ?1, ?2), title), pinned = COALESCE(?3, pinned), updated_at = ?4 WHERE id = ?1",
            params![id.as_str(), title, pinned, now],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    pub fn touch_thread(&self, id: &ThreadId, now: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE threads SET updated_at = ?2 WHERE id = ?1",
            params![id.as_str(), now],
        )?;
        Ok(())
    }

    /// Removes the thread and its messages. Its artifacts stay, closed and detached.
    pub fn delete_thread(&self, id: &ThreadId) -> Result<(), StoreError> {
        self.transaction(|db| {
            db.conn.execute(
                "UPDATE artifacts SET closed = 1 WHERE thread_id = ?1",
                [id.as_str()],
            )?;
            let removed = db
                .conn
                .execute("DELETE FROM threads WHERE id = ?1", [id.as_str()])?;
            if removed == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(())
        })
    }

    pub fn insert_message(&self, message: &Message) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO messages (id, thread_id, role, author, target_json, parts_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, mirno_seal('messages.parts_json', ?1, ?6), ?7)",
            params![
                message.id.as_str(),
                message.thread_id.as_str(),
                label(&message.role)?,
                message.author,
                json(&message.target)?,
                json(&message.parts)?,
                message.created_at
            ],
        )?;
        Ok(())
    }

    pub fn set_message_parts(
        &self,
        id: &MessageId,
        parts: &[MessagePart],
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE messages SET parts_json = mirno_seal('messages.parts_json', ?1, ?2) WHERE id = ?1",
            params![id.as_str(), json(&parts)?],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    pub fn get_message(&self, id: &MessageId) -> Result<Option<Message>, StoreError> {
        let raw = self
            .conn
            .query_row(
                &format!("{MESSAGE_SELECT} WHERE id = ?1"),
                [id.as_str()],
                message_raw,
            )
            .optional()?;
        raw.map(message_from_raw).transpose()
    }

    pub fn list_messages(&self, thread: &ThreadId) -> Result<Vec<Message>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "{MESSAGE_SELECT} WHERE thread_id = ?1 ORDER BY seq"
        ))?;
        let raws = stmt
            .query_map([thread.as_str()], message_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(message_from_raw).collect()
    }

    // ---- artifacts ----

    /// `persist_values` is false on production-like, dump and unclassified targets.
    pub fn insert_artifact(
        &self,
        artifact: &Artifact,
        persist_values: bool,
        creator: &Actor,
    ) -> Result<(), StoreError> {
        self.transaction(|db| {
            db.conn.execute(
                "INSERT INTO artifacts (id, project_id, thread_id, title, target_json, copied_from, draft_sql, draft_params_json, closed, created_at, updated_at, created_by_json)
                 VALUES (?1, ?2, ?3, mirno_seal('artifacts.title', ?1, ?4), ?5, ?6, mirno_seal('artifacts.draft_sql', ?1, ?7), mirno_seal('artifacts.draft_params_json', ?1, ?8), 0, ?9, ?9, ?10)",
                params![
                    artifact.id.as_str(),
                    artifact.target.project_id.as_str(),
                    artifact.thread_id.as_ref().map(ThreadId::as_str),
                    artifact.title,
                    json(&artifact.target)?,
                    artifact.copied_from.as_ref().map(ConnectionId::as_str),
                    artifact.draft_sql,
                    params_json(&artifact.draft_params, persist_values)?,
                    artifact.updated_at,
                    json(creator)?
                ],
            )?;
            for version in &artifact.versions {
                db.insert_version(&artifact.id, version, persist_values)?;
            }
            Ok(())
        })
    }

    /// Who created the artifact. `None` when it does not exist; rows from before the column
    /// belong to a person.
    pub fn artifact_creator(&self, id: &ArtifactId) -> Result<Option<Actor>, StoreError> {
        let row: Option<Option<String>> = self
            .conn
            .query_row(
                "SELECT created_by_json FROM artifacts WHERE id = ?1",
                [id.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some(None) => Ok(Some(Actor::Person)),
            Some(Some(text)) => Ok(Some(serde_json::from_str(&text)?)),
        }
    }

    pub fn get_artifact(&self, id: &ArtifactId) -> Result<Option<Artifact>, StoreError> {
        let raw = self
            .conn
            .query_row(
                &format!("{ARTIFACT_SELECT} WHERE id = ?1"),
                [id.as_str()],
                artifact_raw,
            )
            .optional()?;
        raw.map(|raw| self.artifact_from_raw(raw)).transpose()
    }

    pub fn is_artifact_closed(&self, id: &ArtifactId) -> Result<bool, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT closed FROM artifacts WHERE id = ?1",
                [id.as_str()],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(true))
    }

    /// Open artifacts of a project, most recently changed first.
    pub fn list_open_artifacts(&self, project: &ProjectId) -> Result<Vec<Artifact>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "{ARTIFACT_SELECT} WHERE project_id = ?1 AND closed = 0 ORDER BY updated_at DESC, id DESC"
        ))?;
        let raws = stmt
            .query_map([project.as_str()], artifact_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter()
            .map(|raw| self.artifact_from_raw(raw))
            .collect()
    }

    pub fn list_thread_artifact_ids(
        &self,
        thread: &ThreadId,
    ) -> Result<Vec<ArtifactId>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id FROM artifacts WHERE thread_id = ?1 ORDER BY created_at, id")?;
        let rows = stmt.query_map([thread.as_str()], |r| r.get::<_, String>(0))?;
        Ok(rows
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .map(ArtifactId::from)
            .collect())
    }

    pub fn update_draft(
        &self,
        id: &ArtifactId,
        title: Option<&str>,
        sql: &str,
        params_in: &[QueryParam],
        persist_values: bool,
        now: &str,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE artifacts SET title = COALESCE(mirno_seal('artifacts.title', ?1, ?2), title), draft_sql = mirno_seal('artifacts.draft_sql', ?1, ?3), draft_params_json = mirno_seal('artifacts.draft_params_json', ?1, ?4), updated_at = ?5 WHERE id = ?1",
            params![id.as_str(), title, sql, params_json(params_in, persist_values)?, now],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    pub fn set_artifact_closed(&self, id: &ArtifactId, closed: bool) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE artifacts SET closed = ?2 WHERE id = ?1",
            params![id.as_str(), closed],
        )?;
        Ok(())
    }

    pub fn touch_artifact(&self, id: &ArtifactId, now: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE artifacts SET updated_at = ?2 WHERE id = ?1",
            params![id.as_str(), now],
        )?;
        Ok(())
    }

    /// Appends the next version and returns its number. Versions are immutable after this call,
    /// apart from attaching the finished result summary.
    pub fn add_version(
        &self,
        id: &ArtifactId,
        mut version: ArtifactVersion,
        persist_values: bool,
    ) -> Result<u32, StoreError> {
        self.transaction(|db| {
            let next: u32 = db.conn.query_row(
                "SELECT COALESCE(MAX(version), 0) + 1 FROM artifact_versions WHERE artifact_id = ?1",
                [id.as_str()],
                |r| r.get(0),
            )?;
            version.version = next;
            db.insert_version(id, &version, persist_values)?;
            db.touch_artifact(id, &version.created_at)?;
            Ok(next)
        })
    }

    fn insert_version(
        &self,
        id: &ArtifactId,
        version: &ArtifactVersion,
        persist_values: bool,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO artifact_versions (artifact_id, version, sql, params_json, chart_json, note, message_id, created_at, result_json)
             VALUES (?1, ?2, mirno_seal('artifact_versions.sql', ?1 || '#' || ?2, ?3), mirno_seal('artifact_versions.params_json', ?1 || '#' || ?2, ?4), mirno_seal('artifact_versions.chart_json', ?1 || '#' || ?2, ?5), mirno_seal('artifact_versions.note', ?1 || '#' || ?2, ?6), ?7, ?8, mirno_seal('artifact_versions.result_json', ?1 || '#' || ?2, ?9))",
            params![
                id.as_str(),
                version.version,
                version.sql,
                params_json(&version.params, persist_values)?,
                version.chart.as_ref().map(json).transpose()?,
                version.note,
                version.message_id.as_ref().map(MessageId::as_str),
                version.created_at,
                version.result.as_ref().map(json).transpose()?,
            ],
        )?;
        Ok(())
    }

    pub fn set_version_result(
        &self,
        id: &ArtifactId,
        version: u32,
        summary: &ResultSummary,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE artifact_versions SET result_json = mirno_seal('artifact_versions.result_json', artifact_id || '#' || version, ?3) WHERE artifact_id = ?1 AND version = ?2",
            params![id.as_str(), version, json(summary)?],
        )?;
        Ok(())
    }

    pub fn set_version_chart(
        &self,
        id: &ArtifactId,
        version: u32,
        chart: Option<&ChartSpec>,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE artifact_versions SET chart_json = mirno_seal('artifact_versions.chart_json', artifact_id || '#' || version, ?3) WHERE artifact_id = ?1 AND version = ?2",
            params![id.as_str(), version, chart.map(json).transpose()?],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    fn artifact_from_raw(&self, raw: ArtifactRaw) -> Result<Artifact, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT version, mirno_open('artifact_versions.sql', artifact_id || '#' || version, sql), mirno_open('artifact_versions.params_json', artifact_id || '#' || version, params_json), mirno_open('artifact_versions.chart_json', artifact_id || '#' || version, chart_json), mirno_open('artifact_versions.note', artifact_id || '#' || version, note), message_id, created_at, mirno_open('artifact_versions.result_json', artifact_id || '#' || version, result_json)
             FROM artifact_versions WHERE artifact_id = ?1 ORDER BY version",
        )?;
        let rows = stmt
            .query_map([&raw.id], |r| {
                Ok((
                    r.get::<_, u32>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, Option<String>>(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut versions = Vec::with_capacity(rows.len());
        for (version, sql, params_text, chart, note, message_id, created_at, result) in rows {
            versions.push(ArtifactVersion {
                version,
                sql,
                params: unjson(&params_text)?,
                chart: chart.as_deref().map(unjson).transpose()?,
                note,
                message_id: message_id.map(MessageId::from),
                created_at,
                result: result.as_deref().map(unjson).transpose()?,
                result_available: false,
            });
        }
        Ok(Artifact {
            id: ArtifactId::from(raw.id),
            thread_id: raw.thread_id.map(ThreadId::from),
            title: raw.title,
            target: unjson(&raw.target)?,
            copied_from: raw.copied_from.map(ConnectionId::from),
            draft_sql: raw.draft_sql,
            draft_params: unjson(&raw.draft_params)?,
            versions,
            updated_at: raw.updated_at,
        })
    }

    // ---- saved queries ----

    pub fn insert_saved_query(&self, query: &SavedQuery) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO saved_queries (id, project_id, title, sql, target_json, updated_at) VALUES (?1, ?2, mirno_seal('saved_queries.title', ?1, ?3), mirno_seal('saved_queries.sql', ?1, ?4), ?5, ?6)",
            params![
                query.id.as_str(),
                query.target.project_id.as_str(),
                query.title,
                query.sql,
                json(&query.target)?,
                query.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn list_saved_queries(&self, project: &ProjectId) -> Result<Vec<SavedQuery>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, mirno_open('saved_queries.title', id, title), mirno_open('saved_queries.sql', id, sql), target_json, updated_at FROM saved_queries WHERE project_id = ?1 ORDER BY updated_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([project.as_str()], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        rows.into_iter()
            .map(|(id, title, sql, target, updated_at)| {
                Ok(SavedQuery {
                    id: SavedQueryId::from(id),
                    title,
                    sql,
                    target: unjson(&target)?,
                    updated_at,
                })
            })
            .collect()
    }

    pub fn delete_saved_query(&self, id: &SavedQueryId) -> Result<(), StoreError> {
        let removed = self
            .conn
            .execute("DELETE FROM saved_queries WHERE id = ?1", [id.as_str()])?;
        if removed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    // ---- grants ----

    pub fn insert_grant(&self, grant: &Grant) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO grants (id, project_id, connection_id, revision, expires_at, revoked_at, json) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                grant.id.as_str(),
                grant.project_id.as_str(),
                grant.connection_id.as_str(),
                grant.revision,
                grant.expires_at,
                grant.revoked_at,
                json(grant)?
            ],
        )?;
        Ok(())
    }

    pub fn get_grant(&self, id: &GrantId) -> Result<Option<Grant>, StoreError> {
        let text = self
            .conn
            .query_row(
                "SELECT json FROM grants WHERE id = ?1",
                [id.as_str()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        text.as_deref().map(unjson).transpose()
    }

    pub fn list_grants(&self, project: &ProjectId) -> Result<Vec<Grant>, StoreError> {
        self.grants_where("project_id = ?1", project.as_str())
    }

    /// Grants for one connection that have not been revoked. Expiry is checked by the caller.
    pub fn unrevoked_grants(&self, connection: &ConnectionId) -> Result<Vec<Grant>, StoreError> {
        self.grants_where(
            "connection_id = ?1 AND revoked_at IS NULL",
            connection.as_str(),
        )
    }

    fn grants_where(&self, clause: &str, arg: &str) -> Result<Vec<Grant>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT json FROM grants WHERE {clause} ORDER BY id"
        ))?;
        let rows = stmt
            .query_map([arg], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter().map(|t| unjson(t)).collect()
    }

    /// Returns the updated grant, or `None` when it does not exist.
    pub fn revoke_grant(&self, id: &GrantId, at: &str) -> Result<Option<Grant>, StoreError> {
        let Some(mut grant) = self.get_grant(id)? else {
            return Ok(None);
        };
        if grant.revoked_at.is_none() {
            grant.revoked_at = Some(at.to_owned());
            self.conn.execute(
                "UPDATE grants SET revoked_at = ?2, json = ?3 WHERE id = ?1",
                params![id.as_str(), at, json(&grant)?],
            )?;
        }
        Ok(Some(grant))
    }

    /// Revokes every live grant on a connection whose revision differs from `current`.
    pub fn revoke_stale_grants(
        &self,
        connection: &ConnectionId,
        current: u32,
        at: &str,
    ) -> Result<Vec<Grant>, StoreError> {
        let stale: Vec<GrantId> = self
            .unrevoked_grants(connection)?
            .into_iter()
            .filter(|g| g.revision != current)
            .map(|g| g.id)
            .collect();
        let mut out = Vec::new();
        for id in stale {
            if let Some(grant) = self.revoke_grant(&id, at)? {
                out.push(grant);
            }
        }
        Ok(out)
    }

    /// Ends every grant that is still open. Grants never outlive the run that made them.
    pub fn revoke_all_grants(&self, at: &str) -> Result<usize, StoreError> {
        let open: Vec<GrantId> = {
            let mut statement = self
                .conn
                .prepare("SELECT id FROM grants WHERE revoked_at IS NULL")?;
            statement
                .query_map([], |row| row.get::<_, String>(0))?
                .map(|id| id.map(GrantId::from))
                .collect::<Result<_, _>>()?
        };
        let mut ended = 0;
        for id in open {
            if self.revoke_grant(&id, at)?.is_some() {
                ended += 1;
            }
        }
        Ok(ended)
    }

    // ---- audit ----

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

    // ---- proposals and receipts ----

    pub fn put_proposal(&self, proposal: &Proposal) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO proposals (id, project_id, created_at, json) VALUES (?1, ?2, ?3, mirno_seal('proposals.json', ?1, ?4))
             ON CONFLICT(id) DO UPDATE SET json = excluded.json",
            params![
                proposal.id.as_str(),
                proposal.target.project_id.as_str(),
                proposal.created_at,
                json(proposal)?
            ],
        )?;
        Ok(())
    }

    pub fn get_proposal(&self, id: &ProposalId) -> Result<Option<Proposal>, StoreError> {
        let text = self
            .conn
            .query_row(
                "SELECT mirno_open('proposals.json', id, json) FROM proposals WHERE id = ?1",
                [id.as_str()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        text.as_deref().map(unjson).transpose()
    }

    pub fn list_proposals(&self, project: &ProjectId) -> Result<Vec<Proposal>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT mirno_open('proposals.json', id, json) FROM proposals WHERE project_id = ?1 ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([project.as_str()], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter().map(|t| unjson(t)).collect()
    }

    pub fn put_receipt(&self, project: &ProjectId, receipt: &Receipt) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO receipts (id, project_id, json) VALUES (?1, ?2, mirno_seal('receipts.json', ?1, ?3))
             ON CONFLICT(id) DO UPDATE SET json = excluded.json",
            params![receipt.id.as_str(), project.as_str(), json(receipt)?],
        )?;
        Ok(())
    }

    pub fn get_receipt(&self, id: &ReceiptId) -> Result<Option<Receipt>, StoreError> {
        let text = self
            .conn
            .query_row(
                "SELECT mirno_open('receipts.json', id, json) FROM receipts WHERE id = ?1",
                [id.as_str()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        text.as_deref().map(unjson).transpose()
    }

    pub fn list_receipts(&self, project: &ProjectId) -> Result<Vec<Receipt>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT mirno_open('receipts.json', id, json) FROM receipts WHERE project_id = ?1 ORDER BY id DESC")?;
        let rows = stmt
            .query_map([project.as_str()], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter().map(|t| unjson(t)).collect()
    }
}

// ---- row decoding ----

fn project_row(r: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: ProjectId::from(r.get::<_, String>(0)?),
        name: r.get(1)?,
        default_connection_id: r.get::<_, Option<String>>(2)?.map(ConnectionId::from),
        sample_data: r.get(3)?,
    })
}

const THREAD_SELECT: &str = "SELECT id, project_id, mirno_open('threads.title', id, title), pinned, updated_at FROM threads";

fn thread_row(r: &Row<'_>) -> rusqlite::Result<ThreadSummary> {
    Ok(ThreadSummary {
        id: ThreadId::from(r.get::<_, String>(0)?),
        project_id: ProjectId::from(r.get::<_, String>(1)?),
        title: r.get(2)?,
        pinned: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

const CONNECTION_SELECT: &str = "SELECT id, project_id, name, environment, dialect, revision, policy_version, identity_fingerprint, config_fingerprint, endpoint_label, database_name, schema_name, snapshot_at, restricted_json FROM connections";

type ConnectionRaw = (
    String,
    String,
    String,
    String,
    String,
    u32,
    u32,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
    Option<String>,
    String,
);

fn connection_raw(r: &Row<'_>) -> rusqlite::Result<ConnectionRaw> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
        r.get(8)?,
        r.get(9)?,
        r.get(10)?,
        r.get(11)?,
        r.get(12)?,
        r.get(13)?,
    ))
}

fn connection_from_raw(raw: ConnectionRaw) -> Result<ConnectionRecord, StoreError> {
    Ok(ConnectionRecord {
        id: ConnectionId::from(raw.0),
        project_id: ProjectId::from(raw.1),
        name: raw.2,
        environment: unlabel(&raw.3)?,
        dialect: unlabel(&raw.4)?,
        revision: raw.5,
        policy_version: raw.6,
        identity_fingerprint: raw.7,
        config_fingerprint: raw.8,
        endpoint_label: raw.9,
        database: raw.10,
        schema: raw.11,
        snapshot_at: raw.12,
        restricted_columns: unjson(&raw.13)?,
    })
}

fn home_label(home: SecretHome) -> &'static str {
    match home {
        SecretHome::None => "none",
        SecretHome::Keychain => "keychain",
        SecretHome::Session => "session",
    }
}

fn home_from(text: &str) -> Result<SecretHome, StoreError> {
    match text {
        "none" => Ok(SecretHome::None),
        "keychain" => Ok(SecretHome::Keychain),
        "session" => Ok(SecretHome::Session),
        _ => Err(StoreError::Json(serde::de::Error::custom(
            "unknown secret home",
        ))),
    }
}

const USER_SELECT: &str = "SELECT user_connections.id, endpoint_json, epoch, password_home, passphrase_home
    FROM user_connections JOIN connections ON connections.id = user_connections.id AND connections.removed_at IS NULL";

type UserRaw = (String, String, u32, String, String);

fn user_raw(r: &Row<'_>) -> rusqlite::Result<UserRaw> {
    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
}

fn user_from_raw(raw: UserRaw) -> Result<UserConnectionRecord, StoreError> {
    Ok(UserConnectionRecord {
        id: ConnectionId::from(raw.0),
        endpoint: unjson(&raw.1)?,
        epoch: raw.2,
        password: home_from(&raw.3)?,
        ssh_passphrase: home_from(&raw.4)?,
    })
}

const MESSAGE_SELECT: &str = "SELECT id, thread_id, role, author, target_json, mirno_open('messages.parts_json', id, parts_json), created_at FROM messages";

type MessageRaw = (
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
);

fn message_raw(r: &Row<'_>) -> rusqlite::Result<MessageRaw> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
    ))
}

fn message_from_raw(raw: MessageRaw) -> Result<Message, StoreError> {
    let role: MessageRole = unlabel(&raw.2)?;
    let target: Target = unjson(&raw.4)?;
    Ok(Message {
        id: MessageId::from(raw.0),
        thread_id: ThreadId::from(raw.1),
        role,
        author: raw.3,
        target,
        parts: unjson(&raw.5)?,
        created_at: raw.6,
    })
}

const ARTIFACT_SELECT: &str = "SELECT id, thread_id, mirno_open('artifacts.title', id, title), target_json, copied_from, mirno_open('artifacts.draft_sql', id, draft_sql), mirno_open('artifacts.draft_params_json', id, draft_params_json), updated_at FROM artifacts";

struct ArtifactRaw {
    id: String,
    thread_id: Option<String>,
    title: String,
    target: String,
    copied_from: Option<String>,
    draft_sql: String,
    draft_params: String,
    updated_at: String,
}

fn artifact_raw(r: &Row<'_>) -> rusqlite::Result<ArtifactRaw> {
    Ok(ArtifactRaw {
        id: r.get(0)?,
        thread_id: r.get(1)?,
        title: r.get(2)?,
        target: r.get(3)?,
        copied_from: r.get(4)?,
        draft_sql: r.get(5)?,
        draft_params: r.get(6)?,
        updated_at: r.get(7)?,
    })
}
