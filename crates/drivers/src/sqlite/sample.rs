//! Writes the sample shop: a small database with made-up customers, products and orders.

use crate::DriverError;
use chrono::NaiveDate;
use mirno_contracts::ErrorCode;
use rusqlite::Connection;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

const SHOP: &str = include_str!("sample/shop.sql");

/// Writes it beside its place and moves it there when it is whole, so half a shop is never opened.
/// Whatever was in that place goes.
pub(super) fn write(path: &Path, today: NaiveDate) -> Result<(), DriverError> {
    let unfinished = beside(path);
    let written = remove(&unfinished)
        .map_err(|_| failed())
        .and_then(|()| fill(&unfinished, today).map_err(|_| failed()))
        .and_then(|()| fs::rename(&unfinished, path).map_err(|_| failed()));
    if written.is_err() {
        let _ = remove(&unfinished);
    }
    written
}

fn beside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".new");
    PathBuf::from(name)
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn fill(path: &Path, today: NaiveDate) -> rusqlite::Result<()> {
    let mut db = Connection::open(path)?;
    // The file is thrown away when this fails, so it needs no way back on the disk.
    db.execute_batch("PRAGMA journal_mode = MEMORY; PRAGMA foreign_keys = ON;")?;
    let shop = db.transaction()?;
    shop.execute_batch("CREATE TEMP TABLE start (day TEXT NOT NULL)")?;
    shop.execute(
        "INSERT INTO temp.start (day) VALUES (?1)",
        [today.format("%Y-%m-%d").to_string()],
    )?;
    shop.execute_batch(SHOP)?;
    shop.commit()?;
    db.close().map_err(|(_, error)| error)
}

fn failed() -> DriverError {
    DriverError::new(
        ErrorCode::Internal,
        "The sample could not be written. Check that this computer has free space, then try again.",
    )
}
