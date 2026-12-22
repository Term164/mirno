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
}
