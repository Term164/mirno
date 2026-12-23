//! Artifacts and their versions.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{
    Actor, Artifact, ArtifactId, ArtifactVersion, ChartSpec, ConnectionId, MessageId, ProjectId,
    QueryParam, ResultSummary, ThreadId,
};
use rusqlite::{OptionalExtension, Row, params};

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

impl Db<'_> {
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
            "SELECT version, mirno_open('artifact_versions.sql', artifact_id || '#' || version, sql), mirno_open('artifact_versions.params_json', artifact_id || '#' || version, params_json), mirno_open('artifact_versions.chart_json', artifact_id || '#' || version, chart_json), mirno_open('artifact_versions.note', artifact_id || '#' || version, note), message_id, (SELECT author FROM messages WHERE messages.id = message_id), created_at, mirno_open('artifact_versions.result_json', artifact_id || '#' || version, result_json)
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
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let mut versions = Vec::with_capacity(rows.len());
        for (version, sql, params_text, chart, note, message_id, author, created_at, result) in rows
        {
            versions.push(ArtifactVersion {
                version,
                sql,
                params: unjson(&params_text)?,
                chart: chart.as_deref().map(unjson).transpose()?,
                note,
                message_id: message_id.map(MessageId::from),
                author,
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
