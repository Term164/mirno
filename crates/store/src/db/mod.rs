//! Typed access to the metadata tables, one module per area.

mod agent_programs;
mod artifacts;
mod audit;
mod clients;
mod connections;
mod grants;
mod projects;
mod proposals;
mod saved_queries;
mod threads;

pub use artifacts::scrub_params;
pub use proposals::Moved;

use crate::StoreError;
use rusqlite::Connection;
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

    /// Every column of the file as `table.column`, with whether it holds text. Used by tests that
    /// guard what the file can hold.
    pub fn columns(&self) -> Result<Vec<(String, bool)>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT tables.name || '.' || columns.name, columns.type = 'TEXT'
             FROM sqlite_schema AS tables, pragma_table_info(tables.name) AS columns
             WHERE tables.type = 'table' AND tables.name NOT LIKE 'sqlite_%'",
        )?;
        let columns = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(columns)
    }
}
