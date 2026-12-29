//! Access people granted to agents.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{Actor, ConnectionId, Grant, GrantId, ProjectId};
use rusqlite::{OptionalExtension, Params, params};

impl Db<'_> {
    /// Stores access to the database that was `known` when it was asked for. False when the
    /// connection has moved on, or reaches another database by now. `None` is a connection that
    /// had not reached one yet.
    pub fn insert_grant(&self, grant: &Grant, known: Option<&str>) -> Result<bool, StoreError> {
        let stored = self.conn.execute(
            "INSERT INTO grants (id, project_id, connection_id, revision, expires_at, revoked_at, json)
             SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7 FROM connections
             WHERE id = ?3 AND revision = ?4 AND (?8 IS NULL OR identity_fingerprint = ?8)",
            params![
                grant.id.as_str(),
                grant.project_id.as_str(),
                grant.connection_id.as_str(),
                grant.revision,
                grant.expires_at,
                grant.revoked_at,
                json(grant)?,
                known
            ],
        )?;
        Ok(stored == 1)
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
        let mut grants = self.readable_grants("revoked_at IS NULL", [])?;
        grants.retain(|grant| grant.actor == *actor);
        Ok(grants)
    }

    fn grants_where(&self, clause: &str, arg: &str) -> Result<Vec<Grant>, StoreError> {
        self.readable_grants(clause, [arg])
    }

    /// One that cannot be read allows nothing, so it is left out.
    fn readable_grants(&self, clause: &str, params: impl Params) -> Result<Vec<Grant>, StoreError> {
        self.query_readable(
            "grants",
            &format!("SELECT json FROM grants WHERE {clause} ORDER BY id"),
            params,
            |row| unjson(&row.get::<_, String>("json")?),
        )
    }

    /// Returns the updated grant, or `None` when it does not exist or cannot be read. One that
    /// cannot be read ends as well.
    pub fn revoke_grant(&self, id: &GrantId, at: &str) -> Result<Option<Grant>, StoreError> {
        let mut grant = match self.get_grant(id) {
            Ok(Some(grant)) => grant,
            Ok(None) => return Ok(None),
            Err(StoreError::Unreadable) => {
                self.conn.execute(
                    "UPDATE grants SET revoked_at = ?2 WHERE id = ?1 AND revoked_at IS NULL",
                    params![id.as_str(), at],
                )?;
                return Ok(None);
            }
            Err(other) => return Err(other),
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
