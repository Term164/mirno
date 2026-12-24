//! Receipts of changes, and the way back from each while it is kept.

use super::{CHANGE_FORMAT, Db, format, json};
use crate::StoreError;
use mirno_contracts::{ProjectId, Receipt, ReceiptId};
use rusqlite::params;
use serde::{Serialize, de::DeserializeOwned};

/// The way back from a change. Only the service knows what it holds, so the type is its own.
pub struct Recovery<T> {
    pub expires_at: String,
    pub content: T,
}

impl Db<'_> {
    pub fn insert_receipt(&self, receipt: &Receipt) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO receipts (id, project_id, format, json)
             VALUES (?1, ?2, ?3, mirno_seal('receipts.json', ?1, ?4))",
            params![
                receipt.id.as_str(),
                receipt.target.project_id.as_str(),
                CHANGE_FORMAT,
                json(receipt)?
            ],
        )?;
        Ok(())
    }

    /// The only way to change a receipt. `change` sees it as it is stored, and nothing can change
    /// it in between. It says whether it changed anything. The receipt as it is afterwards comes
    /// back, or `None` when it does not exist or cannot be read.
    ///
    /// Runs inside a transaction of the caller.
    pub fn change_receipt(
        &self,
        id: &ReceiptId,
        change: impl FnOnce(&mut Receipt) -> bool,
    ) -> Result<Option<Receipt>, StoreError> {
        let Some(mut receipt) = format::if_readable(self.get_receipt(id))? else {
            return Ok(None);
        };
        if change(&mut receipt) {
            self.conn.execute(
                "UPDATE receipts SET format = ?2, json = mirno_seal('receipts.json', ?1, ?3)
                 WHERE id = ?1",
                params![id.as_str(), CHANGE_FORMAT, json(&receipt)?],
            )?;
        }
        Ok(Some(receipt))
    }

    pub fn get_receipt(&self, id: &ReceiptId) -> Result<Option<Receipt>, StoreError> {
        self.query_one(
            "SELECT format, mirno_open('receipts.json', id, json) AS json FROM receipts
             WHERE id = ?1",
            [id.as_str()],
            format::read,
        )
    }

    /// Newest first, as far as they can be read.
    pub fn list_receipts(&self, project: &ProjectId) -> Result<Vec<Receipt>, StoreError> {
        self.query_readable(
            "receipt",
            "SELECT format, mirno_open('receipts.json', id, json) AS json FROM receipts
             WHERE project_id = ?1 ORDER BY id DESC",
            [project.as_str()],
            format::read,
        )
    }

    /// The receipts of every project, as far as they can be read.
    pub fn all_receipts(&self) -> Result<Vec<Receipt>, StoreError> {
        self.query_readable(
            "receipt",
            "SELECT format, mirno_open('receipts.json', id, json) AS json FROM receipts",
            [],
            format::read,
        )
    }

    pub fn insert_recovery<T: Serialize>(
        &self,
        id: &ReceiptId,
        recovery: &Recovery<T>,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO recoveries (receipt_id, expires_at, format, json)
             VALUES (?1, ?2, ?3, mirno_seal('recoveries.json', ?1, ?4))",
            params![
                id.as_str(),
                recovery.expires_at,
                CHANGE_FORMAT,
                json(&recovery.content)?
            ],
        )?;
        Ok(())
    }

    pub fn get_recovery<T: DeserializeOwned>(
        &self,
        id: &ReceiptId,
    ) -> Result<Option<Recovery<T>>, StoreError> {
        self.query_one(
            "SELECT expires_at, format, mirno_open('recoveries.json', receipt_id, json) AS json
             FROM recoveries WHERE receipt_id = ?1",
            [id.as_str()],
            |row| {
                Ok(Recovery {
                    expires_at: row.get("expires_at")?,
                    content: format::read(row)?,
                })
            },
        )
    }

    pub fn delete_recovery(&self, id: &ReceiptId) -> Result<bool, StoreError> {
        let deleted = self.conn.execute(
            "DELETE FROM recoveries WHERE receipt_id = ?1",
            [id.as_str()],
        )?;
        Ok(deleted > 0)
    }

    /// The receipts whose way back is over its time.
    pub fn expired_recoveries(&self, now: &str) -> Result<Vec<ReceiptId>, StoreError> {
        self.query(
            "SELECT receipt_id FROM recoveries WHERE expires_at <= ?1",
            [now],
            |row| Ok(ReceiptId::from(row.get::<_, String>("receipt_id")?)),
        )
    }
}
