//! Keeps what people and agents write unreadable in the metadata file.
//!
//! Messages, SQL, titles, parameter values, proposals, receipts and ways back from a
//! change, and what people call the areas of a map, are sealed with AES-256-GCM.
//! The key is made here and lives in the operating system's credential store, never in the file.
//! Names of projects, connections, tables and columns, times, grants and audit events stay
//! readable: the service needs them before it has a key.
//!
//! Sealing happens inside SQL through two functions that only this connection has. Each value is
//! bound to its column and row, so it cannot be moved to another place in the file.
//!
//! Without a usable key nothing sensitive reaches the disk. The content tables then exist in
//! memory only, under the same names, and what an earlier run kept stays untouched in the file.

use crate::{SecretKey, SecretStore, StoreError, create_private_file};
use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, Generate, Key, KeyInit, Payload},
};
use mirno_contracts::{ContentStorage, SecretText};
use rusqlite::{
    Connection, OptionalExtension,
    functions::{Context, FunctionFlags},
    types::ValueRef,
};
use std::path::Path;

/// First byte of every sealed value.
const FORMAT: u8 = 1;
const NONCE_BYTES: usize = 12;
const KEY_BYTES: usize = 32;
/// Sealed with the key and kept in the file, to recognise the key again.
const KEY_CHECK_PLACE: &str = "content_key.sealed";
const KEY_CHECK_TEXT: &str = "mirno";

/// The row of `artifact_versions` that a sealed value is bound to, as a column expression and as
/// the two bound values of an insert.
pub(crate) const VERSION_ROW: &str = "artifact_id || '#' || version";
pub(crate) const VERSION_ROW_BOUND: &str = "?1 || '#' || ?2";

/// Tables with sealed columns, parents first. The second entry names a row.
const SEALED: &[(&str, &str, &[&str])] = &[
    ("threads", "id", &["title"]),
    ("messages", "id", &["parts_json"]),
    (
        "artifacts",
        "id",
        &["title", "draft_sql", "draft_params_json"],
    ),
    (
        "artifact_versions",
        VERSION_ROW,
        &["sql", "params_json", "chart_json", "note", "result_json"],
    ),
    ("saved_queries", "id", &["title", "sql"]),
    ("proposals", "id", &["json"]),
    ("receipts", "id", &["json"]),
    ("recoveries", "receipt_id", &["json"]),
    ("area_names", "connection_id", &["json"]),
];

/// The key for sealed content.
pub struct ContentKey {
    cipher: Aes256Gcm,
}

impl ContentKey {
    /// A new random key, and the text that goes into the credential store.
    #[must_use]
    pub fn generate() -> (Self, SecretText) {
        let key = Key::<Aes256Gcm>::generate();
        let text: String = key.iter().map(|byte| format!("{byte:02x}")).collect();
        let cipher = Aes256Gcm::new(&key);
        (Self { cipher }, SecretText::new(text))
    }

    fn parse(text: &SecretText) -> Option<Self> {
        let text = text.expose();
        if text.len() != KEY_BYTES * 2 || !text.is_ascii() {
            return None;
        }
        let bytes = (0..KEY_BYTES)
            .map(|at| u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok())
            .collect::<Option<Vec<u8>>>()?;
        let cipher = Aes256Gcm::new_from_slice(&bytes).ok()?;
        Some(Self { cipher })
    }

    fn seal(&self, place: &str, text: &[u8]) -> Option<Vec<u8>> {
        let nonce = Nonce::generate();
        let payload = Payload {
            msg: text,
            aad: place.as_bytes(),
        };
        let sealed = self.cipher.encrypt(&nonce, payload).ok()?;
        let mut out = Vec::with_capacity(1 + NONCE_BYTES + sealed.len());
        out.push(FORMAT);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Some(out)
    }

    fn open(&self, place: &str, value: &[u8]) -> Option<String> {
        let (format, rest) = value.split_first()?;
        if *format != FORMAT {
            return None;
        }
        let (nonce, sealed) = rest.split_at_checked(NONCE_BYTES)?;
        let payload = Payload {
            msg: sealed,
            aad: place.as_bytes(),
        };
        let nonce = Nonce::try_from(nonce).ok()?;
        let text = self.cipher.decrypt(&nonce, payload).ok()?;
        String::from_utf8(text).ok()
    }

    fn check(&self) -> Option<Vec<u8>> {
        self.seal(KEY_CHECK_PLACE, KEY_CHECK_TEXT.as_bytes())
    }

    fn made(&self, check: &[u8]) -> bool {
        self.open(KEY_CHECK_PLACE, check).as_deref() == Some(KEY_CHECK_TEXT)
    }
}

fn failed(what: &'static str) -> rusqlite::Error {
    rusqlite::Error::UserFunctionError(what.into())
}

/// Whether a column, named `table.column`, holds sealed text.
#[must_use]
pub fn is_sealed(column: &str) -> bool {
    column.split_once('.').is_some_and(|(table, name)| {
        SEALED
            .iter()
            .any(|(sealed, _, columns)| *sealed == table && columns.contains(&name))
    })
}

/// `<table>.<column>` and the row, which together are the place a value is bound to. A column
/// that is not in [`SEALED`] is refused, because a new key would leave it out.
fn place(ctx: &Context<'_>) -> rusqlite::Result<String> {
    let column = ctx.get::<String>(0)?;
    if !is_sealed(&column) {
        return Err(failed("this column is not listed as sealed"));
    }
    Ok(format!("{column}/{}", ctx.get::<String>(1)?))
}

/// Gives the connection `mirno_seal(column, row, text)` and `mirno_open(column, row, sealed)`.
/// NULL stays NULL.
fn install(conn: &Connection, key: ContentKey) -> Result<(), StoreError> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY;
    let key = std::sync::Arc::new(key);
    let sealing = std::sync::Arc::clone(&key);
    conn.create_scalar_function("mirno_seal", 3, flags, move |ctx| match ctx.get_raw(2) {
        ValueRef::Null => Ok(None),
        ValueRef::Text(text) => sealing
            .seal(&place(ctx)?, text)
            .map(Some)
            .ok_or_else(|| failed("a value could not be sealed")),
        _ => Err(failed("only text can be sealed")),
    })?;
    conn.create_scalar_function("mirno_open", 3, flags, move |ctx| match ctx.get_raw(2) {
        ValueRef::Null => Ok(None),
        ValueRef::Blob(sealed) => key
            .open(&place(ctx)?, sealed)
            .map(Some)
            .ok_or_else(|| failed("a sealed value could not be opened")),
        _ => Err(failed("a value was not sealed")),
    })?;
    Ok(())
}

/// Finds or makes the key and prepares the connection for content. A problem with the credential
/// store is not an error: the content then stays in memory, and the answer says why.
pub(crate) fn prepare(
    conn: &Connection,
    path: &Path,
    secrets: &dyn SecretStore,
) -> Result<ContentStorage, StoreError> {
    let check: Option<Vec<u8>> = conn
        .query_row("SELECT sealed FROM content_key", [], |row| row.get(0))
        .optional()?;
    let stored = match secrets.get(&SecretKey::Content) {
        Ok(stored) => stored,
        Err(error) => return keep_in_memory(conn, error.to_string()),
    };
    match (stored.as_ref().and_then(ContentKey::parse), check) {
        (Some(key), Some(check)) if key.made(&check) => {
            install(conn, key)?;
            clean(conn)?;
            Ok(ContentStorage::Kept)
        }
        (Some(key), check) => adopt(conn, path, key, check.is_some()),
        (None, check) => {
            let (key, text) = ContentKey::generate();
            // The key has to be safe before anything is sealed with it.
            let kept = secrets
                .set(&SecretKey::Content, &text)
                .and_then(|()| secrets.get(&SecretKey::Content));
            match kept {
                Ok(Some(read)) if read.expose() == text.expose() => {
                    adopt(conn, path, key, check.is_some())
                }
                Ok(_) => keep_in_memory(
                    conn,
                    "The system's credential store did not keep the key.".to_owned(),
                ),
                Err(error) => keep_in_memory(conn, error.to_string()),
            }
        }
    }
}

/// Starts using a key this file has not seen. Text from before sealing is sealed now. Content
/// sealed with a key that is gone cannot be read, so it is set aside in a copy of the file.
fn adopt(
    conn: &Connection,
    path: &Path,
    key: ContentKey,
    unreadable: bool,
) -> Result<ContentStorage, StoreError> {
    let check = key
        .check()
        .ok_or_else(|| failed("a value could not be sealed"))?;
    let aside = if unreadable {
        Some(copy_aside(conn, path)?)
    } else {
        None
    };
    install(conn, key)?;
    let tx = conn.unchecked_transaction()?;
    for (table, row, columns) in SEALED {
        if unreadable {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
            continue;
        }
        let sealed: Vec<String> = columns
            .iter()
            .map(|column| format!("{column} = mirno_seal('{table}.{column}', {row}, {column})"))
            .collect();
        tx.execute(&format!("UPDATE {table} SET {}", sealed.join(", ")), [])?;
    }
    tx.execute(
        "INSERT INTO content_key (id, sealed) VALUES (1, ?1)
         ON CONFLICT(id) DO UPDATE SET sealed = excluded.sealed, cleaned = 0",
        [check],
    )?;
    tx.commit()?;
    clean(conn)?;
    Ok(match aside {
        Some(file) => ContentStorage::SetAside { file },
        None => ContentStorage::Kept,
    })
}

/// Rewrites the pages that held readable text, in the file and in its journal. When that is cut
/// short, the next start does it.
fn clean(conn: &Connection) -> Result<(), StoreError> {
    let cleaned: bool = conn.query_row("SELECT cleaned FROM content_key", [], |row| row.get(0))?;
    if cleaned {
        return Ok(());
    }
    conn.execute_batch("VACUUM")?;
    let busy: bool = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    if !busy {
        conn.execute("UPDATE content_key SET cleaned = 1", [])?;
    }
    Ok(())
}

/// Copies the whole file next to itself and returns the name of the copy.
fn copy_aside(conn: &Connection, path: &Path) -> Result<String, StoreError> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ending = path.extension().unwrap_or_default().to_string_lossy();
    let name = format!(
        "{stem}-unreadable-{}.{ending}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S%3f")
    );
    let copy = path.with_file_name(&name);
    create_private_file(&copy)?;
    conn.execute("VACUUM INTO ?1", [copy.to_string_lossy()])?;
    Ok(name)
}

/// What a sealed table refers to that is not itself sealed, as table and column.
fn outside_references(conn: &Connection, table: &str) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement =
        conn.prepare("SELECT \"table\", \"to\" FROM pragma_foreign_key_list(?1)")?;
    let all = statement
        .query_map([table], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(all
        .into_iter()
        .filter(|(target, _)| !SEALED.iter().any(|(name, _, _)| name == target))
        .collect())
}

/// Puts empty content tables in memory in front of those in the file. SQLite finds temporary
/// tables first, so every query works on them and the file keeps what it has.
fn keep_in_memory(conn: &Connection, reason: String) -> Result<ContentStorage, StoreError> {
    for (table, _, _) in SEALED {
        let made_by: String = conn.query_row(
            "SELECT sql FROM main.sqlite_schema WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get(0),
        )?;
        // A temporary table cannot refer to one in the file.
        let mut in_memory = made_by.replacen("CREATE TABLE", "CREATE TEMP TABLE", 1);
        for (target, column) in outside_references(conn, table)? {
            in_memory = in_memory.replace(&format!(" REFERENCES {target}({column})"), "");
        }
        conn.execute_batch(&in_memory)?;
    }
    install(conn, ContentKey::generate().0)?;
    Ok(ContentStorage::SessionOnly { reason })
}

/// A key for a store that lives in memory anyway.
pub(crate) fn prepare_in_memory(conn: &Connection) -> Result<(), StoreError> {
    install(conn, ContentKey::generate().0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]
    use super::*;

    fn migrated() -> Connection {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::migrations::migrate(&mut conn).unwrap();
        conn
    }

    /// A sealed table that refers to another table of the file would break the memory-only
    /// tables, so the only references to the outside are the ones that are cut off for them.
    #[test]
    fn sealed_tables_refer_only_to_each_other_and_to_projects() {
        let conn = migrated();
        for (table, _, _) in SEALED {
            for (target, _) in outside_references(&conn, table).unwrap() {
                assert_eq!(target, "projects", "{table} refers to {target}");
            }
        }
    }

    #[test]
    fn memory_only_tables_take_every_sealed_table_of_the_schema() {
        let conn = migrated();
        keep_in_memory(&conn, "test".to_owned()).unwrap();
        for (table, _, _) in SEALED {
            let found: i64 = conn
                .query_row(
                    "SELECT count(*) FROM temp.sqlite_schema WHERE type = 'table' AND name = ?1",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(found, 1, "{table}");
        }
    }
}
