//! Receipts of changes, and the way back from each while it is kept.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{ProjectId, Receipt, ReceiptId, SecretText};
use rusqlite::{Row, params};

/// The way back from a change. What it holds is for the service alone, so this is only text here.
#[derive(Debug, Clone)]
pub struct Recovery {
    pub expires_at: String,
    /// Holds values of rows, so it is redacted like a secret when printed.
    pub content: SecretText,
}

fn receipt(row: &Row<'_>) -> Result<Receipt, StoreError> {
    unjson(&row.get::<_, String>("json")?)
}

impl Db<'_> {
    pub fn insert_receipt(&self, receipt: &Receipt) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO receipts (id, project_id, json) VALUES (?1, ?2, mirno_seal('receipts.json', ?1, ?3))",
            params![
                receipt.id.as_str(),
                receipt.target.project_id.as_str(),
                json(receipt)?
            ],
        )?;
        Ok(())
    }

    /// The only way to change a receipt. `change` sees it as it is stored, and nothing can change
    /// it in between. It says whether it changed anything. The receipt as it is afterwards comes
    /// back, or `None` when it does not exist.
    ///
    /// Runs inside a transaction of the caller.
    pub fn change_receipt(
        &self,
        id: &ReceiptId,
        change: impl FnOnce(&mut Receipt) -> bool,
    ) -> Result<Option<Receipt>, StoreError> {
        let Some(mut receipt) = self.get_receipt(id)? else {
            return Ok(None);
        };
        if change(&mut receipt) {
            self.conn.execute(
                "UPDATE receipts SET json = mirno_seal('receipts.json', ?1, ?2) WHERE id = ?1",
                params![id.as_str(), json(&receipt)?],
            )?;
        }
        Ok(Some(receipt))
    }

    pub fn get_receipt(&self, id: &ReceiptId) -> Result<Option<Receipt>, StoreError> {
        self.query_one(
            "SELECT mirno_open('receipts.json', id, json) AS json FROM receipts WHERE id = ?1",
            [id.as_str()],
            receipt,
        )
    }

    /// Newest first.
    pub fn list_receipts(&self, project: &ProjectId) -> Result<Vec<Receipt>, StoreError> {
        self.query(
            "SELECT mirno_open('receipts.json', id, json) AS json FROM receipts
             WHERE project_id = ?1 ORDER BY id DESC",
            [project.as_str()],
            receipt,
        )
    }

    /// The receipts of every project.
    pub fn all_receipts(&self) -> Result<Vec<Receipt>, StoreError> {
        self.query(
            "SELECT mirno_open('receipts.json', id, json) AS json FROM receipts",
            [],
            receipt,
        )
    }

    pub fn insert_recovery(&self, id: &ReceiptId, recovery: &Recovery) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO recoveries (receipt_id, expires_at, json)
             VALUES (?1, ?2, mirno_seal('recoveries.json', ?1, ?3))",
            params![id.as_str(), recovery.expires_at, recovery.content.expose()],
        )?;
        Ok(())
    }

    pub fn get_recovery(&self, id: &ReceiptId) -> Result<Option<Recovery>, StoreError> {
        self.query_one(
            "SELECT expires_at, mirno_open('recoveries.json', receipt_id, json) AS json
             FROM recoveries WHERE receipt_id = ?1",
            [id.as_str()],
            |row| {
                Ok(Recovery {
                    expires_at: row.get("expires_at")?,
                    content: SecretText::new(row.get::<_, String>("json")?),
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
