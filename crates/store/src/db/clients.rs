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
        self.query(
            "SELECT id, project_id, name, key_digest, created_at FROM clients ORDER BY id",
            [],
            |row| {
                Ok(ClientRecord {
                    id: row.get::<_, String>("id")?.into(),
                    project_id: row.get::<_, String>("project_id")?.into(),
                    name: row.get("name")?,
                    key_digest: row.get("key_digest")?,
                    created_at: row.get("created_at")?,
                })
            },
        )
    }

    /// False when there was none.
    pub fn delete_client(&self, id: &ClientId) -> Result<bool, StoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM clients WHERE id = ?1", [id.as_str()])?;
        Ok(deleted > 0)
    }
}
