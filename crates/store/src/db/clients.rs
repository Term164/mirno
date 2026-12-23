//! Programs a person paired with Mirno.

use super::Db;
use crate::{ClientRecord, StoreError};
use mirno_contracts::ClientId;
use rusqlite::params;

impl Db<'_> {
    pub fn insert_client(&self, client: &ClientRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO clients (id, project_id, name, key_digest, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                client.id.as_str(),
                client.project_id.as_str(),
                client.name,
                client.key_digest,
                client.created_at
            ],
        )?;
        Ok(())
    }

    /// Oldest first.
    pub fn list_clients(&self) -> Result<Vec<ClientRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, project_id, name, key_digest, created_at FROM clients ORDER BY id",
        )?;
        let clients = statement
            .query_map([], |row| {
                Ok(ClientRecord {
                    id: row.get::<_, String>(0)?.into(),
                    project_id: row.get::<_, String>(1)?.into(),
                    name: row.get(2)?,
                    key_digest: row.get(3)?,
                    created_at: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(clients)
    }

    /// False when there was none.
    pub fn delete_client(&self, id: &ClientId) -> Result<bool, StoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM clients WHERE id = ?1", [id.as_str()])?;
        Ok(deleted > 0)
    }
}
