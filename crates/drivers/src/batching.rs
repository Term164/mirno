//! The arithmetic every engine shares when it hands rows over: the row limit, the byte limit and
//! the size of a batch.
//!
//! Each engine keeps its own loop, because the order of the steps around the counting is part of
//! what it enforces: PostgreSQL decodes, counts and compares locks before it delivers, MySQL
//! counts, kills the statement at a limit and drains it, SQLite runs on a blocking thread.

use crate::{LongValue, LongValues, ReadQuery, RowBatch};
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
    batch: RowBatch,
    batch_weight: usize,
    long: LongValues,
    long_bytes: usize,
}

/// The text of a value that was converted again without cutting it. `None` when it was cut all the
/// same.
fn whole_text(cell: Cell) -> Option<String> {
    match cell {
        Cell::Text {
            v,
            truncated: false,
            ..
        }
        | Cell::Json { v }
        | Cell::Decimal { v } => Some(v),
        _ => None,
    }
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
            batch: RowBatch::default(),
            batch_weight: 0,
            long: query.long_values,
            long_bytes: 0,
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
    ///
    /// `again` converts the value of a column once more, cut only at the given length. It is asked
    /// for the cells that were cut, while there is room for their whole text.
    pub(crate) fn push(
        &mut self,
        cells: Vec<Cell>,
        weight: usize,
        again: impl FnMut(usize, usize) -> Option<Cell>,
    ) -> Result<Option<RowBatch>, TruncationReason> {
        if self.row_limit_reached() {
            return Err(TruncationReason::RowLimit);
        }
        if self.total_bytes.saturating_add(weight) > self.max_bytes {
            return Err(TruncationReason::ByteLimit);
        }
        let full = !self.batch.rows.is_empty()
            && (self.batch.rows.len() >= self.batch_rows
                || self.batch_weight + weight > self.batch_bytes);
        let out = full.then(|| {
            self.batch_weight = 0;
            std::mem::take(&mut self.batch)
        });
        self.keep_long(&cells, again);
        self.batch.rows.push(cells);
        self.batch_weight += weight;
        self.total_bytes += weight;
        self.emitted += 1;
        Ok(out)
    }

    /// Keeps the whole text of the cells of the next row that were cut.
    fn keep_long(&mut self, cells: &[Cell], mut again: impl FnMut(usize, usize) -> Option<Cell>) {
        let row = self.batch.rows.len();
        for (column, cell) in cells.iter().enumerate() {
            let Cell::Text {
                truncated: true,
                bytes,
                ..
            } = cell
            else {
                continue;
            };
            let room = self.long.total_max_bytes.saturating_sub(self.long_bytes);
            let most = self.long.value_max_bytes.min(room);
            if usize::try_from(*bytes).is_ok_and(|bytes| bytes <= most)
                && let Some(text) = again(column, most).and_then(whole_text)
            {
                self.long_bytes = self.long_bytes.saturating_add(text.len());
                self.batch.long.push(LongValue { row, column, text });
            }
        }
    }

    /// The batch that is still open, if it holds anything.
    pub(crate) fn finish(&mut self) -> Option<RowBatch> {
        self.batch_weight = 0;
        (!self.batch.rows.is_empty()).then(|| std::mem::take(&mut self.batch))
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
            long_values: LongValues::default(),
            scope: ReadScope::default(),
            names: None,
        }
    }

    fn row() -> Vec<Cell> {
        vec![Cell::Null]
    }

    fn rows(count: usize) -> RowBatch {
        RowBatch {
            rows: vec![row(); count],
            long: Vec::new(),
        }
    }

    fn push(batcher: &mut Batcher, weight: usize) -> Result<Option<RowBatch>, TruncationReason> {
        batcher.push(row(), weight, |_, _| None)
    }

    #[test]
    fn the_whole_text_of_a_cut_cell_goes_with_its_batch_while_there_is_room() {
        let texts = [
            "a".repeat(20),
            "b".repeat(60),
            "c".repeat(30),
            "d".repeat(30),
        ];
        let mut query = query(10, 1000, 2, 1000);
        query.long_values = LongValues {
            value_max_bytes: 50,
            total_max_bytes: 60,
        };
        let mut batcher = Batcher::new(&query);
        let mut batches = Vec::new();
        for text in &texts {
            let cell =
                |max| crate::cells::text_cell(text.as_bytes(), max, crate::cells::NotUtf8::Bytes);
            let cells = vec![Cell::text("short".to_owned()), cell(16)];
            batches.extend(
                batcher
                    .push(cells, 1, |column, max| (column == 1).then(|| cell(max)))
                    .ok()
                    .flatten(),
            );
        }
        batches.extend(batcher.finish());
        let long = |row, text: &String| LongValue {
            row,
            column: 1,
            text: text.clone(),
        };
        // The second is longer than one value may be, and the fourth finds no room.
        assert_eq!(batches[0].long, [long(0, &texts[0])]);
        assert_eq!(batches[1].long, [long(0, &texts[2])]);
        assert_eq!(batches[1].rows.len(), 2);
    }

    #[test]
    fn a_batch_is_cut_by_rows() {
        let mut batcher = Batcher::new(&query(10, 1000, 2, 1000));
        assert_eq!(push(&mut batcher, 1), Ok(None));
        assert_eq!(push(&mut batcher, 1), Ok(None));
        assert_eq!(push(&mut batcher, 1), Ok(Some(rows(2))));
        assert_eq!(batcher.finish().map(|b| b.rows.len()), Some(1));
        assert_eq!(batcher.finish(), None);
    }

    #[test]
    fn a_batch_is_cut_by_weight_and_a_single_heavy_row_still_goes() {
        let mut batcher = Batcher::new(&query(10, 1000, 100, 10));
        assert_eq!(push(&mut batcher, 50), Ok(None));
        assert_eq!(push(&mut batcher, 5), Ok(Some(rows(1))));
        assert_eq!(batcher.finish().map(|b| b.rows.len()), Some(1));
    }

    #[test]
    fn the_row_limit_wins_over_the_byte_limit() {
        let mut batcher = Batcher::new(&query(1, 1, 10, 100));
        assert!(push(&mut batcher, 1).is_ok());
        assert_eq!(push(&mut batcher, 5), Err(TruncationReason::RowLimit));
        assert_eq!(batcher.emitted(), 1);
        assert_eq!(batcher.rows_to_ask(), 1);
    }

    #[test]
    fn a_row_that_passes_the_byte_limit_is_not_counted() {
        let mut batcher = Batcher::new(&query(10, 10, 10, 100));
        assert!(push(&mut batcher, 6).is_ok());
        assert_eq!(push(&mut batcher, 6), Err(TruncationReason::ByteLimit));
        assert_eq!(batcher.emitted(), 1);
        assert_eq!(batcher.rows_to_ask(), 10);
    }

    #[test]
    fn column_ids_count_from_zero() {
        assert_eq!(column_id(0), "c0");
        assert_eq!(column_id(12), "c12");
    }
}
