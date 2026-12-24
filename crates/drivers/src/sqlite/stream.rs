//! Steps a statement and hands its rows to the consumer in batches.

use super::{value, worker::Ctx};
use crate::batching::{Batcher, result_column};
use crate::stop::Stop;
use crate::{DriverError, DriverEvent, QueryStats, ReadQuery};
use mirno_contracts::{Cell, ColumnType, ResultColumn, TruncationReason};
use rusqlite::Connection;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{self, error::TrySendError};

/// Longest pause between attempts to hand a batch to a slow consumer.
const MAX_BACKPRESSURE_PAUSE: Duration = Duration::from_millis(4);

impl Ctx {
    pub(super) fn stream(
        &self,
        db: &Connection,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        started: Instant,
        deadline: Instant,
    ) -> Result<QueryStats, DriverError> {
        let mut statement = db
            .prepare(&query.sql)
            .map_err(|error| self.map_prepare(&error))?;
        self.verify_schema(db)?;
        if statement.column_count() == 0 || !statement.readonly() {
            return Err(crate::messages::only_row_reads());
        }
        crate::binding::check_arity(statement.parameter_count(), &query.params)?;
        self.bind(&mut statement, &query.params)?;
        let types: Vec<ColumnType> = statement
            .columns()
            .map(|column| value::column_type(column.decl_type()))
            .collect();
        self.send(
            sink,
            DriverEvent::Columns(result_columns(&statement, &types)),
            deadline,
        )?;
        let (emitted, truncated) =
            self.stream_rows(db, &mut statement, &types, query, sink, deadline)?;
        Ok(QueryStats {
            rows: u32::try_from(emitted).unwrap_or(u32::MAX),
            elapsed: started.elapsed(),
            truncated,
        })
    }

    /// Steps the statement and sends batches. Returns the rows sent and why the result was cut.
    pub(super) fn stream_rows(
        &self,
        db: &Connection,
        statement: &mut rusqlite::Statement<'_>,
        types: &[ColumnType],
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        deadline: Instant,
    ) -> Result<(u64, Option<TruncationReason>), DriverError> {
        let mut rows = statement.raw_query();
        let mut batcher = Batcher::new(query);
        let mut truncated = None;
        let mut first = true;
        loop {
            if let Some(stop) = self.control.check(deadline) {
                return Err(stop.error());
            }
            let Some(row) = rows.next().map_err(|error| self.map_error(&error))? else {
                break;
            };
            if std::mem::take(&mut first) {
                self.verify_schema(db)?;
            }
            if batcher.row_limit_reached() {
                truncated = Some(TruncationReason::RowLimit);
                break;
            }
            let mut cells = Vec::with_capacity(types.len());
            for (index, column_type) in types.iter().enumerate() {
                let raw = row.get_ref(index).map_err(|error| self.map_error(&error))?;
                cells.push(value::to_cell(raw, *column_type, query.cell_preview_bytes));
            }
            let weight: usize = cells.iter().map(Cell::weight).sum();
            let again = |index: usize, max| {
                let raw = row.get_ref(index).ok()?;
                Some(value::to_cell(raw, *types.get(index)?, max))
            };
            match batcher.push(cells, weight, again) {
                Ok(Some(batch)) => self.send(sink, DriverEvent::Rows(batch), deadline)?,
                Ok(None) => {}
                Err(reason) => {
                    truncated = Some(reason);
                    break;
                }
            }
        }
        if let Some(batch) = batcher.finish() {
            self.send(sink, DriverEvent::Rows(batch), deadline)?;
        }
        Ok((batcher.emitted(), truncated))
    }

    /// Hands an event to the consumer. A full channel is retried in short steps so the deadline,
    /// cancellation and a dropped receiver are all noticed while the consumer is slow.
    pub(super) fn send(
        &self,
        sink: &mpsc::Sender<DriverEvent>,
        mut event: DriverEvent,
        deadline: Instant,
    ) -> Result<(), DriverError> {
        let mut pause = Duration::from_micros(200);
        loop {
            match sink.try_send(event) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Closed(_)) => return Err(Stop::ReceiverGone.error()),
                Err(TrySendError::Full(returned)) => event = returned,
            }
            if let Some(stop) = self.control.check(deadline) {
                return Err(stop.error());
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(MAX_BACKPRESSURE_PAUSE);
        }
    }
}

fn result_columns(statement: &rusqlite::Statement<'_>, types: &[ColumnType]) -> Vec<ResultColumn> {
    statement
        .columns()
        .zip(types)
        .enumerate()
        .map(|(index, (column, column_type))| {
            result_column(
                index,
                column.name().to_owned(),
                *column_type,
                column.decl_type().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}
