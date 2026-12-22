use super::{Ctx, Stop, Worker, stop_error};
use crate::mysql::{errors::Phase, value};
use crate::{DriverError, DriverEvent, ReadQuery};
use mirno_contracts::{Cell, ColumnType, ErrorCode, ResultColumn, TruncationReason};
use mysql_async::{BinaryProtocol, Column, QueryResult, Row};
use tokio::{sync::mpsc, time::Instant};

pub(super) type Streamed<'a> = QueryResult<'a, 'static, BinaryProtocol>;

/// Splits rows into batches by count and by weight.
pub(super) struct Batcher {
    pub(super) rows: usize,
    pub(super) bytes: usize,
    pub(super) batch: Vec<Vec<Cell>>,
    pub(super) weight: usize,
}

impl Batcher {
    pub(super) fn new(rows: u32, bytes: usize) -> Self {
        Self {
            rows: usize::try_from(rows).unwrap_or(usize::MAX).max(1),
            bytes,
            batch: Vec::new(),
            weight: 0,
        }
    }

    /// Adds a row. Returns the batch that was full, if any.
    pub(super) fn push(&mut self, cells: Vec<Cell>, weight: usize) -> Option<Vec<Vec<Cell>>> {
        let full = !self.batch.is_empty()
            && (self.batch.len() >= self.rows || self.weight + weight > self.bytes);
        let out = full.then(|| {
            self.weight = 0;
            std::mem::take(&mut self.batch)
        });
        self.batch.push(cells);
        self.weight += weight;
        out
    }

    pub(super) fn finish(&mut self) -> Option<Vec<Vec<Cell>>> {
        (!self.batch.is_empty()).then(|| std::mem::take(&mut self.batch))
    }
}

pub(super) struct Collected {
    pub(super) columns: Vec<ResultColumn>,
    /// Held back until the checks pass. Empty when rows were streamed.
    pub(super) held: Vec<Vec<Cell>>,
    pub(super) emitted: u64,
    pub(super) truncated: Option<TruncationReason>,
}

impl Worker {
    /// Hands an event to the consumer, noticing a stop while the consumer is slow.
    pub(super) async fn emit(
        &self,
        ctx: &Ctx,
        sink: &mpsc::Sender<DriverEvent>,
        event: DriverEvent,
    ) -> Result<(), DriverError> {
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        tokio::select! {
            biased;
            sent = sink.send(event) => sent.map_err(|_| stop_error(Stop::ReceiverGone)),
            // The send owns the event, so a wake-up ends the job.
            () = ctx.flags.wake.notified() => {
                Err(stop_error(ctx.pending_stop().unwrap_or(Stop::Cancel)))
            }
            () = tokio::time::sleep_until(ctx.deadline) => {
                ctx.record(Stop::Timeout);
                Err(stop_error(Stop::Timeout))
            }
        }
    }

    /// Reads the result set. Rows are held for the checks when `hold`, and streamed otherwise.
    /// Stops at the row and byte limits by killing the statement and draining what is in flight.
    pub(super) async fn stream(
        &self,
        ctx: &Ctx,
        mut result: Streamed<'_>,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        hold: bool,
    ) -> Result<Collected, DriverError> {
        let Some(shape) = result.columns() else {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        };
        let columns: Vec<ResultColumn> = shape
            .iter()
            .enumerate()
            .map(|(index, column)| ResultColumn {
                id: format!("c{index}"),
                name: column.name_str().into_owned(),
                column_type: value::column_type(column),
                database_type: value::type_name(column),
            })
            .collect();
        if !hold {
            self.emit_stop(
                ctx,
                &mut result,
                sink,
                DriverEvent::Columns(columns.clone()),
            )
            .await?;
        }
        let max_rows = u64::from(query.max_rows);
        let mut batcher = Batcher::new(query.batch_rows, query.batch_bytes);
        let mut held: Vec<Vec<Cell>> = Vec::new();
        let mut emitted = 0_u64;
        let mut total_bytes = 0_usize;
        let mut truncated = None;
        let mut cut_at = None;
        loop {
            if ctx.killed_at().is_some() {
                // The job is stopping: what is still coming is thrown away.
                return self.discard(ctx, result).await;
            }
            let next = match self.drive(ctx, result.next()).await {
                None => return Err(self.gave_up(ctx)),
                Some(next) => next,
            };
            let row = match next {
                Ok(Some(row)) => row,
                Ok(None) => break,
                Err(error) => return Err(self.failure(ctx, &error, Phase::Run)),
            };
            if emitted >= max_rows {
                truncated = Some(TruncationReason::RowLimit);
                cut_at = Some(self.cut(ctx).await);
                break;
            }
            let cells = convert(&shape, row, query.cell_preview_bytes);
            let weight: usize = cells.iter().map(Cell::weight).sum();
            if total_bytes.saturating_add(weight) > query.max_bytes {
                truncated = Some(TruncationReason::ByteLimit);
                cut_at = Some(self.cut(ctx).await);
                break;
            }
            total_bytes += weight;
            emitted += 1;
            if hold {
                held.push(cells);
            } else if let Some(batch) = batcher.push(cells, weight) {
                self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                    .await?;
            }
        }
        if let Some(cut_at) = cut_at
            && !self.drain_cut(ctx, &mut result, cut_at).await
        {
            return Err(self.gave_up(ctx));
        }
        if !hold && let Some(batch) = batcher.finish() {
            self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                .await?;
        }
        drop(result);
        Ok(Collected {
            columns,
            held,
            emitted,
            truncated,
        })
    }

    /// The result reached its row or byte limit. The statement is killed so the server stops
    /// producing rows, and what is still in flight is read and dropped. This is how a result is
    /// cut and not a stop of the job: it starts no stop clock, so the checks that follow are not
    /// held to the time the server takes to stop. Returns when the kill was answered.
    pub(super) async fn cut(&self, ctx: &Ctx) -> Instant {
        self.shared.kill_running(ctx.id).await;
        Instant::now()
    }

    /// Reads and drops the rest of a result that was cut, for as long as the grace allows after
    /// the cut. False when the server does not finish in that time, or the connection broke, or
    /// the job was stopped meanwhile and the server did not stop in time.
    pub(super) async fn drain_cut(
        &self,
        ctx: &Ctx,
        result: &mut Streamed<'_>,
        cut_at: Instant,
    ) -> bool {
        let until = cut_at + self.grace;
        loop {
            match tokio::time::timeout_at(until, self.drive(ctx, result.next())).await {
                Err(_) | Ok(None) => return false,
                Ok(Some(Ok(Some(_)))) => {}
                Ok(Some(Ok(None))) => return true,
                Ok(Some(Err(error))) => return !error.is_fatal(),
            }
        }
    }

    /// Emits during streaming. A stop kills the statement and drains it before the error returns,
    /// so the connection is clean.
    pub(super) async fn emit_stop(
        &self,
        ctx: &Ctx,
        result: &mut Streamed<'_>,
        sink: &mpsc::Sender<DriverEvent>,
        event: DriverEvent,
    ) -> Result<(), DriverError> {
        match self.emit(ctx, sink, event).await {
            Ok(()) => Ok(()),
            Err(error) => {
                self.kill(ctx).await;
                if self.drain(ctx, result).await {
                    Err(error)
                } else {
                    Err(self.gave_up(ctx))
                }
            }
        }
    }

    pub(super) async fn discard(
        &self,
        ctx: &Ctx,
        mut result: Streamed<'_>,
    ) -> Result<Collected, DriverError> {
        if self.drain(ctx, &mut result).await {
            Err(ctx
                .pending_stop()
                .map_or_else(|| self.gave_up(ctx), stop_error))
        } else {
            Err(self.gave_up(ctx))
        }
    }

    /// Reads and drops the rest of a result after the statement was killed. False when the server
    /// does not finish within the grace, or the connection broke.
    pub(super) async fn drain(&self, ctx: &Ctx, result: &mut Streamed<'_>) -> bool {
        loop {
            match self.drive(ctx, result.next()).await {
                None => return false,
                Some(Ok(Some(_))) => {}
                Some(Ok(None)) => return true,
                // A killed statement ends with an error. A broken connection ends with a fatal one.
                Some(Err(error)) => return !error.is_fatal(),
            }
        }
    }
}

pub(super) fn convert(columns: &[Column], row: Row, preview_bytes: usize) -> Vec<Cell> {
    let values = row.unwrap();
    columns
        .iter()
        .zip(values.iter())
        .map(|(column, value)| value::to_cell(column, value, preview_bytes))
        .collect()
}

#[allow(
    dead_code,
    reason = "keeps the contract type in view for the column mapping"
)]
pub(super) fn _column_type_is_contract(_: ColumnType) {}
