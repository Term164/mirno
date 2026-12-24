//! Application metadata in a private SQLite file, separate from every user database.
//!
//! Only definitions and safe metadata are stored: never result rows, secrets or SQL literals in
//! audit events. What people and agents write is sealed, see [`content`]. Blocking calls run on `spawn_blocking` through [`Store::call`].

mod content;
mod db;
mod error;
mod migrations;
mod records;
mod secrets;

pub use content::{ContentKey, is_sealed};
pub use db::{CHANGE_FORMAT, Db, Moved, Recovery, scrub_params};
pub use error::StoreError;
pub use migrations::SCHEMA_VERSION;
pub use records::{
    AuditEvent, ClientRecord, ConnectionRecord, ConnectionUpsert, SecretHome, UserConnectionRecord,
};
#[cfg(feature = "os-keyring")]
pub use secrets::KeyringStore;
pub use secrets::{
    EachSecret, MemorySecrets, SecretError, SecretKey, SecretKind, SecretStore, seal, unseal,
};

use mirno_contracts::ContentStorage;
use rusqlite::Connection;
use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

/// How long to wait for another process that holds the file.
const BUSY_WAIT: Duration = Duration::from_secs(5);

/// Pause between attempts when the engine has no memory left.
const MEMORY_RETRY: Duration = Duration::from_millis(50);

/// Handle to the metadata file. Cheap to clone.
#[derive(Clone)]
pub struct Store {
    conn: Arc<Mutex<Connection>>,
    content: ContentStorage,
}

impl Store {
    /// Opens or creates the file, applies forward migrations and refuses a newer schema. The key
    /// for sealed content comes from `secrets`.
    pub fn open(path: &Path, secrets: &dyn SecretStore) -> Result<Self, StoreError> {
        create_private_file(path)?;
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", db::ORDINARY_SYNC)?;
        // Deleted text is overwritten, not only forgotten.
        conn.pragma_update(None, "secure_delete", true)?;
        Self::prepare(conn, |conn| content::prepare(conn, path, secrets))
    }

    /// An in-memory store for tests of other crates.
    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::prepare(Connection::open_in_memory()?, |conn| {
            content::prepare_in_memory(conn)?;
            Ok(ContentStorage::Kept)
        })
    }

    /// What happens to messages and SQL when the app closes.
    #[must_use]
    pub fn content(&self) -> &ContentStorage {
        &self.content
    }

    fn prepare(
        mut conn: Connection,
        content: impl FnOnce(&Connection) -> Result<ContentStorage, StoreError>,
    ) -> Result<Self, StoreError> {
        conn.pragma_update(None, "foreign_keys", true)?;
        // Sorting and temporary tables work on opened text, so they never use a file.
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.busy_timeout(BUSY_WAIT)?;
        migrations::migrate(&mut conn)?;
        let content = content(&conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            content,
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
