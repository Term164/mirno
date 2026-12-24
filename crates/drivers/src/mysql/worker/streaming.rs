use super::{Ctx, Worker};
use crate::batching::{Batcher, result_column};
use crate::mysql::{errors::Phase, value};
use crate::stop::Stop;
use crate::{DriverError, DriverEvent, ReadQuery, RowBatch};
use mirno_contracts::{Cell, ResultColumn, TruncationReason};
use mysql_async::{BinaryProtocol, Column, QueryResult, Value};
use tokio::{sync::mpsc, time::Instant};

pub(super) type Streamed<'a> = QueryResult<'a, 'static, BinaryProtocol>;

/// Where the rows of a job go, and the limits they are held to.
#[derive(Clone, Copy)]
pub(super) struct Delivery<'a> {
    pub(super) query: &'a ReadQuery,
    pub(super) sink: &'a mpsc::Sender<DriverEvent>,
}

pub(super) struct Collected {
    pub(super) columns: Vec<ResultColumn>,
    /// Batches held back until the checks pass. Empty when rows were streamed.
    pub(super) held: Vec<RowBatch>,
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
            return Err(stop.error());
        }
        tokio::select! {
            biased;
            sent = sink.send(event) => sent.map_err(|_| Stop::ReceiverGone.error()),
            // The send owns the event, so a wake-up ends the job.
            () = ctx.flags.wake.notified() => {
                Err(ctx.pending_stop().unwrap_or(Stop::Cancel).error())
            }
            () = tokio::time::sleep_until(ctx.deadline) => {
                ctx.record(Stop::Timeout);
                Err(Stop::Timeout.error())
            }
        }
    }

    /// Reads the result set. Rows are held for the checks when `hold`, and streamed otherwise.
    /// Stops at the row and byte limits by killing the statement and draining what is in flight.
    pub(super) async fn stream(
        &self,
        ctx: &Ctx,
        mut result: Streamed<'_>,
        delivery: Delivery<'_>,
        hold: bool,
    ) -> Result<Collected, DriverError> {
        let Delivery { query, sink } = delivery;
        let Some(shape) = result.columns() else {
            return Err(crate::messages::only_row_reads());
        };
        let columns: Vec<ResultColumn> = shape
            .iter()
            .enumerate()
            .map(|(index, column)| {
                result_column(
                    index,
                    column.name_str().into_owned(),
                    value::column_type(column),
                    value::type_name(column),
                )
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
        let mut batcher = Batcher::new(query);
        let mut held: Vec<RowBatch> = Vec::new();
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
            if batcher.row_limit_reached() {
                truncated = Some(TruncationReason::RowLimit);
                cut_at = Some(self.cut(ctx).await);
                break;
            }
            let values = row.unwrap();
            let cells = convert(&shape, &values, query.cell_preview_bytes);
            let weight: usize = cells.iter().map(Cell::weight).sum();
            let again = |index: usize, max| {
                Some(value::to_cell(shape.get(index)?, values.get(index)?, max))
            };
            match batcher.push(cells, weight, again) {
                Err(reason) => {
                    truncated = Some(reason);
                    cut_at = Some(self.cut(ctx).await);
                    break;
                }
                Ok(None) => {}
                Ok(Some(batch)) if hold => held.push(batch),
                Ok(Some(batch)) => {
                    self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                        .await?;
                }
            }
        }
        if let Some(cut_at) = cut_at
            && !self.drain_cut(ctx, &mut result, cut_at).await
        {
            return Err(self.gave_up(ctx));
        }
        if let Some(batch) = batcher.finish() {
            if hold {
                held.push(batch);
            } else {
                self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                    .await?;
            }
        }
        drop(result);
        Ok(Collected {
            columns,
            held,
            emitted: batcher.emitted(),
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
                .map_or_else(|| self.gave_up(ctx), Stop::error))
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

pub(super) fn convert(columns: &[Column], values: &[Value], preview_bytes: usize) -> Vec<Cell> {
    columns
        .iter()
        .zip(values.iter())
        .map(|(column, value)| value::to_cell(column, value, preview_bytes))
        .collect()
}
