//! Application metadata in a private SQLite file, separate from every user database.
//!
//! Only definitions and safe metadata are stored: never result rows, secrets or SQL literals in
//! audit events. Blocking calls run on `spawn_blocking` through [`Store::call`].

mod db;
mod error;
mod migrations;
mod records;
mod secrets;

pub use db::Db;
pub use error::StoreError;
pub use migrations::SCHEMA_VERSION;
pub use records::{
    AuditEvent, ConnectionRecord, ConnectionUpsert, SecretHome, UserConnectionRecord,
};
#[cfg(feature = "os-keyring")]
pub use secrets::KeyringStore;
pub use secrets::{MemorySecrets, SecretError, SecretKey, SecretKind, SecretStore, seal, unseal};

use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Pause between attempts when the engine has no memory left.
const MEMORY_RETRY: Duration = Duration::from_millis(50);

/// Handle to the metadata file. Cheap to clone.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
}

impl Store {
    /// Opens or creates the file, applies forward migrations and refuses a newer schema.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        create_private_file(path)?;
        let conn = Connection::open(path)?;
        Self::prepare(conn, true)
    }

    /// An in-memory store for tests of other crates.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::prepare(Connection::open_in_memory()?, false)
    }

    fn prepare(mut conn: Connection, wal: bool) -> Result<Self, StoreError> {
        conn.pragma_update(None, "foreign_keys", true)?;
        if wal {
            conn.pragma_update(None, "journal_mode", "WAL")?;
            conn.pragma_update(None, "synchronous", "NORMAL")?;
        }
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        migrations::migrate(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
        })
    }

    /// Runs a blocking closure against the database on a blocking thread.
    pub async fn call<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Db<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        let conn = Arc::clone(&self.conn);
        tokio::task::spawn_blocking(move || {
            let guard = conn.lock().map_err(|_| StoreError::Poisoned)?;
            f(&Db::new(&guard))
        })
        .await
        .map_err(|_| StoreError::Poisoned)?
    }

    /// Like [`Store::call`], for records that must not be lost. SQLite's memory limit is shared by
    /// the whole process, so a heavy query elsewhere can make a write fail for a moment. The
    /// write is tried again until it succeeds or `patience` runs out.
    pub async fn call_patiently<T, F>(&self, patience: Duration, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: Fn(&Db<'_>) -> Result<T, StoreError> + Send + Sync + 'static,
    {
        let f = Arc::new(f);
        let give_up = tokio::time::Instant::now() + patience;
        loop {
            let attempt = Arc::clone(&f);
            match self.call(move |db| attempt(db)).await {
                Err(error)
                    if error.is_out_of_memory()
                        && tokio::time::Instant::now() + MEMORY_RETRY < give_up =>
                {
                    tokio::time::sleep(MEMORY_RETRY).await;
                }
                outcome => return outcome,
            }
        }
    }

    /// Synchronous access for tests and start-up code that is not on an async thread.
    pub fn with<T>(
        &self,
        f: impl FnOnce(&Db<'_>) -> Result<T, StoreError>,
    ) -> Result<T, StoreError> {
        let guard = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        f(&Db::new(&guard))
    }
}

#[cfg(unix)]
fn create_private_file(path: &Path) -> Result<(), StoreError> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    Ok(())
}

#[cfg(not(unix))]
fn create_private_file(path: &Path) -> Result<(), StoreError> {
    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    Ok(())
}
