//! The arithmetic every engine shares when it hands rows over: the row limit, the byte limit and
//! the size of a batch.
//!
//! Each engine keeps its own loop, because the order of the steps around the counting is part of
//! what it enforces: PostgreSQL decodes, counts and compares locks before it delivers, MySQL
//! counts, kills the statement at a limit and drains it, SQLite runs on a blocking thread.

use crate::ReadQuery;
use mirno_contracts::{Cell, ColumnType, ResultColumn, TruncationReason};

/// The identifier a result column has for the whole result, whatever the engine calls it.
#[must_use]
pub(crate) fn column_id(index: usize) -> String {
    format!("c{index}")
}

/// A result column as every engine reports it.
pub(crate) fn result_column(
    index: usize,
    name: String,
    column_type: ColumnType,
    database_type: String,
) -> ResultColumn {
    ResultColumn {
        id: column_id(index),
        name,
        column_type,
        database_type,
    }
}

/// Counts the rows and bytes of a result against the query's limits and cuts it into batches.
#[derive(Debug)]
pub(crate) struct Batcher {
    max_rows: u64,
    max_bytes: usize,
    batch_rows: usize,
    batch_bytes: usize,
    emitted: u64,
    total_bytes: usize,
    batch: Vec<Vec<Cell>>,
    batch_weight: usize,
}

impl Batcher {
    pub(crate) fn new(query: &ReadQuery) -> Self {
        Self {
            max_rows: u64::from(query.max_rows),
            max_bytes: query.max_bytes,
            batch_rows: usize::try_from(query.batch_rows)
                .unwrap_or(usize::MAX)
                .max(1),
            batch_bytes: query.batch_bytes,
            emitted: 0,
            total_bytes: 0,
            batch: Vec::new(),
            batch_weight: 0,
        }
    }

    /// Rows counted so far.
    pub(crate) fn emitted(&self) -> u64 {
        self.emitted
    }

    /// The most rows in one batch.
    pub(crate) fn batch_rows(&self) -> usize {
        self.batch_rows
    }

    /// True when one more row would pass the row limit. Checked before a row is decoded, so a
    /// row that is not wanted costs nothing.
    pub(crate) fn row_limit_reached(&self) -> bool {
        self.emitted >= self.max_rows
    }

    /// How many rows to ask for so that the limit shows whether it cut anything off: one more
    /// than are still allowed.
    pub(crate) fn rows_to_ask(&self) -> u64 {
        self.max_rows.saturating_sub(self.emitted) + 1
    }

    /// Counts one row. `Err` names the limit it would pass, and the row is not counted. `Ok`
    /// carries the batch that was full before this row, if any.
    pub(crate) fn push(
        &mut self,
        cells: Vec<Cell>,
        weight: usize,
    ) -> Result<Option<Vec<Vec<Cell>>>, TruncationReason> {
        if self.row_limit_reached() {
            return Err(TruncationReason::RowLimit);
        }
        if self.total_bytes.saturating_add(weight) > self.max_bytes {
            return Err(TruncationReason::ByteLimit);
        }
        let full = !self.batch.is_empty()
            && (self.batch.len() >= self.batch_rows
                || self.batch_weight + weight > self.batch_bytes);
        let out = full.then(|| {
            self.batch_weight = 0;
            std::mem::take(&mut self.batch)
        });
        self.batch.push(cells);
        self.batch_weight += weight;
        self.total_bytes += weight;
        self.emitted += 1;
        Ok(out)
    }

    /// The batch that is still open, if it holds anything.
    pub(crate) fn finish(&mut self) -> Option<Vec<Vec<Cell>>> {
        self.batch_weight = 0;
        (!self.batch.is_empty()).then(|| std::mem::take(&mut self.batch))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReadScope;
    use std::time::Duration;

    fn query(max_rows: u32, max_bytes: usize, batch_rows: u32, batch_bytes: usize) -> ReadQuery {
        ReadQuery {
            sql: String::new(),
            params: Vec::new(),
            timeout: Duration::from_secs(1),
            max_rows,
            max_bytes,
            batch_rows,
            batch_bytes,
            cell_preview_bytes: 16,
            scope: ReadScope::default(),
            names: None,
        }
    }

    fn row() -> Vec<Cell> {
        vec![Cell::Null]
    }

    #[test]
    fn a_batch_is_cut_by_rows() {
        let mut batcher = Batcher::new(&query(10, 1000, 2, 1000));
        assert_eq!(batcher.push(row(), 1), Ok(None));
        assert_eq!(batcher.push(row(), 1), Ok(None));
        assert_eq!(batcher.push(row(), 1), Ok(Some(vec![row(), row()])));
        assert_eq!(batcher.finish().map(|b| b.len()), Some(1));
        assert_eq!(batcher.finish(), None);
    }

    #[test]
    fn a_batch_is_cut_by_weight_and_a_single_heavy_row_still_goes() {
        let mut batcher = Batcher::new(&query(10, 1000, 100, 10));
        assert_eq!(batcher.push(row(), 50), Ok(None));
        assert_eq!(batcher.push(row(), 5), Ok(Some(vec![row()])));
        assert_eq!(batcher.finish().map(|b| b.len()), Some(1));
    }

    #[test]
    fn the_row_limit_wins_over_the_byte_limit() {
        let mut batcher = Batcher::new(&query(1, 1, 10, 100));
        assert!(batcher.push(row(), 1).is_ok());
        assert_eq!(batcher.push(row(), 5), Err(TruncationReason::RowLimit));
        assert_eq!(batcher.emitted(), 1);
        assert_eq!(batcher.rows_to_ask(), 1);
    }

    #[test]
    fn a_row_that_passes_the_byte_limit_is_not_counted() {
        let mut batcher = Batcher::new(&query(10, 10, 10, 100));
        assert!(batcher.push(row(), 6).is_ok());
        assert_eq!(batcher.push(row(), 6), Err(TruncationReason::ByteLimit));
        assert_eq!(batcher.emitted(), 1);
        assert_eq!(batcher.rows_to_ask(), 10);
    }

    #[test]
    fn column_ids_count_from_zero() {
        assert_eq!(column_id(0), "c0");
        assert_eq!(column_id(12), "c12");
    }
}
