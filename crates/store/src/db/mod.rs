//! Typed access to the metadata tables, one module per area.

mod agent_programs;
mod area_names;
mod artifacts;
mod audit;
mod clients;
mod connections;
mod format;
mod grants;
mod projects;
mod proposals;
mod receipts;
mod saved_queries;
mod threads;

pub use artifacts::scrub_params;
pub use format::CHANGE_FORMAT;
pub use proposals::Moved;
pub use receipts::Recovery;

use crate::StoreError;
use rusqlite::{Connection, Params, Row, Transaction, TransactionBehavior};
use serde::{Serialize, de::DeserializeOwned};

/// How far ordinary writes go before they count as done.
pub(crate) const ORDINARY_SYNC: &str = "NORMAL";

/// Typed access to the metadata tables. Obtained through [`crate::Store::call`].
pub struct Db<'a> {
    conn: &'a Connection,
}

fn json<T: Serialize>(value: &T) -> Result<String, StoreError> {
    Ok(serde_json::to_string(value)?)
}

fn unjson<T: DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    serde_json::from_str(text).map_err(|_| StoreError::Unreadable)
}

fn label<T: Serialize>(value: &T) -> Result<String, StoreError> {
    match serde_json::to_value(value)? {
        serde_json::Value::String(s) => Ok(s),
        other => Ok(other.to_string()),
    }
}

fn unlabel<T: DeserializeOwned>(text: &str) -> Result<T, StoreError> {
    serde_json::from_value(serde_json::Value::String(text.to_owned()))
        .map_err(|_| StoreError::Unreadable)
}

impl<'a> Db<'a> {
    pub(crate) fn new(conn: &'a Connection) -> Self {
        Self { conn }
    }

    /// Every row of a query as a record. A record reads its columns by name, so a column that is
    /// added or moved in a query cannot give another column's value.
    fn query<T>(
        &self,
        sql: &str,
        params: impl Params,
        record: impl Fn(&Row<'_>) -> Result<T, StoreError>,
    ) -> Result<Vec<T>, StoreError> {
        let mut statement = self.conn.prepare(sql)?;
        statement.query_and_then(params, record)?.collect()
    }

    /// Like [`Self::query`], without the records this build cannot read. One of them must not keep
    /// the others, or the start of the app, from a person. It stays in the file as it is.
    fn query_readable<T>(
        &self,
        what: &'static str,
        sql: &str,
        params: impl Params,
        record: impl Fn(&Row<'_>) -> Result<T, StoreError>,
    ) -> Result<Vec<T>, StoreError> {
        let rows = self.query(sql, params, |row| match record(row) {
            Err(StoreError::Unreadable) => Ok(None),
            read => read.map(Some),
        })?;
        let unreadable = rows.iter().filter(|row| row.is_none()).count();
        if unreadable > 0 {
            tracing::warn!(what, unreadable, "stored records could not be read");
        }
        Ok(rows.into_iter().flatten().collect())
    }

    /// The first row of a query as a record, if there is one.
    fn query_one<T>(
        &self,
        sql: &str,
        params: impl Params,
        record: impl Fn(&Row<'_>) -> Result<T, StoreError>,
    ) -> Result<Option<T>, StoreError> {
        let mut statement = self.conn.prepare(sql)?;
        statement.query_and_then(params, record)?.next().transpose()
    }

    /// Runs several statements atomically.
    pub fn transaction<T>(
        &self,
        f: impl FnOnce(&Db<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        // Dropping it rolls back, also when the commit fails: the connection serves the whole run.
        let transaction = Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?;
        let value = f(self)?;
        transaction.commit()?;
        Ok(value)
    }

    /// Like [`Self::transaction`], and what it wrote is on the disk itself when this returns, not
    /// only on its way there. For records that something outside this file depends on.
    pub fn durable_transaction<T>(
        &self,
        f: impl FnOnce(&Db<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        // An ordinary flush on macOS stops at the drive's own memory. This one does not.
        self.conn.pragma_update(None, "fullfsync", true)?;
        self.conn.pragma_update(None, "synchronous", "FULL")?;
        let outcome = self.transaction(f);
        // Losing the last moments is acceptable for everything else. When this fails, later
        // writes are only slower, and what was just written stays written.
        let _ = self.conn.pragma_update(None, "synchronous", ORDINARY_SYNC);
        let _ = self.conn.pragma_update(None, "fullfsync", false);
        outcome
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]
    use super::*;

    #[test]
    fn a_commit_that_fails_leaves_the_connection_usable() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE owner (id INTEGER PRIMARY KEY);
             CREATE TABLE owned (id INTEGER REFERENCES owner(id) DEFERRABLE INITIALLY DEFERRED);",
        )
        .unwrap();
        let db = Db::new(&conn);
        let add = |id: i64| {
            db.transaction(|db| {
                db.conn.execute("INSERT INTO owned VALUES (?1)", [id])?;
                Ok(())
            })
        };
        // The missing owner is noticed only at the commit.
        add(1).unwrap_err();
        conn.execute("INSERT INTO owner VALUES (2)", []).unwrap();
        add(2).unwrap();
        let kept: i64 = conn
            .query_row("SELECT sum(id) FROM owned", [], |row| row.get(0))
            .unwrap();
        assert_eq!(kept, 2);
    }
}
