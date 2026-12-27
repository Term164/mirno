//! Queries people save.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{ProjectId, SavedQuery, SavedQueryId};
use rusqlite::params;

impl Db<'_> {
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
        self.query_readable(
            "saved queries",
            "SELECT id, mirno_open('saved_queries.title', id, title) AS title, mirno_open('saved_queries.sql', id, sql) AS sql, target_json, updated_at FROM saved_queries WHERE project_id = ?1 ORDER BY updated_at DESC, id DESC",
            [project.as_str()],
            |r| {
                Ok(SavedQuery {
                    id: SavedQueryId::from(r.get::<_, String>("id")?),
                    title: r.get("title")?,
                    sql: r.get("sql")?,
                    target: unjson(&r.get::<_, String>("target_json")?)?,
                    updated_at: r.get("updated_at")?,
                })
            },
        )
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
}
