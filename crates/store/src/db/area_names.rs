//! What a person calls the areas of a map. The names of a connection are one record.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{AreaName, ConnectionId};
use rusqlite::params;

impl Db<'_> {
    pub fn area_names(&self, connection: &ConnectionId) -> Result<Vec<AreaName>, StoreError> {
        let kept = self.query_readable(
            "names of areas",
            "SELECT mirno_open('area_names.json', connection_id, json) AS json
             FROM area_names WHERE connection_id = ?1",
            [connection.as_str()],
            |row| unjson::<Vec<AreaName>>(&row.get::<_, String>("json")?),
        )?;
        Ok(kept.into_iter().flatten().collect())
    }

    /// Replaces all names of the connection.
    pub fn set_area_names(
        &self,
        connection: &ConnectionId,
        names: &[AreaName],
    ) -> Result<(), StoreError> {
        if names.is_empty() {
            self.conn.execute(
                "DELETE FROM area_names WHERE connection_id = ?1",
                [connection.as_str()],
            )?;
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO area_names (connection_id, json)
             VALUES (?1, mirno_seal('area_names.json', ?1, ?2))
             ON CONFLICT (connection_id) DO UPDATE SET json = excluded.json",
            params![connection.as_str(), json(&names)?],
        )?;
        Ok(())
    }
}
