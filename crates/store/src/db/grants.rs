//! Access people granted to agents.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{Actor, ConnectionId, Grant, GrantId, ProjectId};
use rusqlite::{OptionalExtension, params};

impl Db<'_> {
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

    /// Grants of one actor that have not been revoked.
    pub fn unrevoked_grants_of(&self, actor: &Actor) -> Result<Vec<Grant>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT json FROM grants WHERE revoked_at IS NULL ORDER BY id")?;
        let rows = statement
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut grants = Vec::new();
        for row in rows {
            let grant: Grant = unjson(&row)?;
            if grant.actor == *actor {
                grants.push(grant);
            }
        }
        Ok(grants)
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
}
