//! The programs a person picked for agents.

use super::Db;
use crate::StoreError;
use rusqlite::params;

impl Db<'_> {
    /// Replaces the one picked before.
    pub fn set_agent_program(&self, provider_id: &str, path: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO agent_programs (provider_id, path) VALUES (?1, ?2)
             ON CONFLICT (provider_id) DO UPDATE SET path = excluded.path",
            params![provider_id, path],
        )?;
        Ok(())
    }

    /// Provider and path.
    pub fn agent_programs(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT provider_id, path FROM agent_programs ORDER BY provider_id")?;
        let programs = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(programs)
    }

    pub fn delete_agent_program(&self, provider_id: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM agent_programs WHERE provider_id = ?1",
            [provider_id],
        )?;
        Ok(())
    }
}
