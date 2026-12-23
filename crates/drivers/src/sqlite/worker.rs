//! The thread that owns the SQLite connection. Async callers send jobs over a channel and never
//! touch the connection, so no Tokio worker is ever blocked by the engine.

use super::{
    catalog,
    control::{Control, Stop},
    guard::{self, Denial, Guard, Mode},
    identity::{self, Fingerprint},
    scope::ActiveScope,
    uri, value,
};
use crate::{DriverError, DriverEvent, QueryStats, ReadQuery, ReadScope, ServerIdentity};
use mirno_contracts::{
    CatalogTable, Cell, ColumnType, ErrorCode, ExplainNode, QueryParam, ResultColumn,
    TruncationReason,
};
use rusqlite::{Connection, OpenFlags, types::Value};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{
    mpsc::{self, UnboundedReceiver, UnboundedSender, error::TrySendError},
    oneshot,
};

/// How many VM instructions pass between checks for cancellation and deadlines.
const PROGRESS_INTERVAL: i32 = 1_000;
/// Longest pause between attempts to hand a batch to a slow consumer.
const MAX_BACKPRESSURE_PAUSE: Duration = Duration::from_millis(4);
/// Longest engine message kept in an error.
const MAX_ENGINE_MESSAGE: usize = 240;

pub(crate) enum Job {
    Query {
        id: u64,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
        reply: oneshot::Sender<Result<QueryStats, DriverError>>,
    },
    Catalog {
        id: u64,
        timeout: Duration,
        reply: oneshot::Sender<Result<Vec<CatalogTable>, DriverError>>,
    },
    Explain {
        id: u64,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        timeout: Duration,
        reply: oneshot::Sender<Result<(Vec<ExplainNode>, String), DriverError>>,
    },
    Verify {
        reply: oneshot::Sender<Result<(), DriverError>>,
    },
    /// Occupies the thread without ever checking for a stop, like one long engine call.
    #[cfg(test)]
    Stall {
        id: u64,
        duration: Duration,
        panics: bool,
        reply: oneshot::Sender<Result<(), DriverError>>,
    },
}

pub(crate) struct Started {
    pub identity: ServerIdentity,
    pub jobs: UnboundedSender<Job>,
    pub control: Arc<Control>,
}

struct Worker {
    db: Connection,
    ctx: Ctx,
    configured: PathBuf,
    fingerprint: Fingerprint,
}

/// Everything a job needs besides the connection itself.
struct Ctx {
    guard: Arc<Guard>,
    control: Arc<Control>,
}

/// Opens the file on a new thread and waits for the result.
pub(crate) async fn start(path: PathBuf) -> Result<Started, DriverError> {
    let (ready_tx, ready_rx) = oneshot::channel();
    let (jobs_tx, jobs_rx) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new()
        .name("mirno-sqlite".to_owned())
        .spawn(move || match open(&path) {
            Ok(worker) => {
                let started = Started {
                    identity: ServerIdentity {
                        fingerprint: worker.fingerprint.render(),
                        server_version: format!("SQLite {}", rusqlite::version()),
                        database: worker.fingerprint.database_name(),
                    },
                    jobs: jobs_tx,
                    control: Arc::clone(&worker.ctx.control),
                };
                if ready_tx.send(Ok(started)).is_ok() {
                    worker.run(jobs_rx);
                }
            }
            Err(error) => {
                let _ = ready_tx.send(Err(error));
            }
        });
    if spawned.is_err() {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "The database thread could not be started.",
        ));
    }
    ready_rx.await.unwrap_or_else(|_| {
        Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "The database thread stopped before it was ready.",
        ))
    })
}

fn open(path: &Path) -> Result<Worker, DriverError> {
    let fingerprint = identity::probe(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut db = Connection::open_with_flags(uri::read_only_uri(&fingerprint.canonical), flags)
        .map_err(|_| {
            DriverError::new(
                ErrorCode::ConnectionFailed,
                "The database file could not be opened.",
            )
        })?;
    let guard = Guard::new();
    guard::harden(&mut db, &guard)?;
    guard.set_mode(Mode::Internal);
    db.query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
        row.get::<_, i64>(0)
    })
    .map_err(|_| {
        DriverError::new(
            ErrorCode::ConnectionFailed,
            "The file is not a readable SQLite database.",
        )
    })?;
    // The file must still be the one we inspected before opening it.
    if identity::probe(path)? != fingerprint {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "The database file changed while it was being opened.",
        ));
    }
    let control = Arc::new(Control::new(db.get_interrupt_handle()));
    Ok(Worker {
        db,
        ctx: Ctx { guard, control },
        configured: path.to_path_buf(),
        fingerprint,
    })
}

fn disconnected() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The database connection is closed.",
    )
    .session_lost()
}

fn stop_error(stop: Stop) -> DriverError {
    match stop {
        Stop::Cancel => DriverError::new(ErrorCode::Cancelled, "The query was cancelled."),
        Stop::ReceiverGone => {
            DriverError::new(ErrorCode::Cancelled, "The result is no longer wanted.")
        }
        Stop::Timeout => DriverError::new(
            ErrorCode::TimedOut,
            "The query took longer than the time allowed and was stopped.",
        ),
        Stop::Shutdown => disconnected(),
    }
}

impl Worker {
    fn run(mut self, mut jobs: UnboundedReceiver<Job>) {
        while let Some(job) = jobs.blocking_recv() {
            if self.ctx.control.stopped() == Some(Stop::Shutdown) {
                break;
            }
            match job {
                Job::Query {
                    id,
                    query,
                    sink,
                    reply,
                } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.query(&mut self.db, id, query, sink));
                }
                Job::Catalog { id, timeout, reply } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.catalog(&mut self.db, id, timeout));
                }
                Job::Explain {
                    id,
                    sql,
                    params,
                    scope,
                    timeout,
                    reply,
                } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.explain(
                        &mut self.db,
                        id,
                        &sql,
                        &params,
                        &scope,
                        timeout,
                    ));
                }
                Job::Verify { reply } => {
                    let _ = reply.send(identity::verify(&self.configured, &self.fingerprint));
                }
                #[cfg(test)]
                Job::Stall {
                    id,
                    duration,
                    panics,
                    reply,
                } => {
                    self.ctx.control.begin(id);
                    std::thread::sleep(duration);
                    assert!(!panics, "a worker that fails while given up");
                    self.ctx.control.end();
                    let _ = reply.send(Ok(()));
                }
            }
            // A session that was given up must not wait for its sender to be dropped.
            if self.ctx.control.stopped() == Some(Stop::Shutdown) {
                break;
            }
        }
    }
}

/// Runs when the thread ends for any reason, a panic included, so a given-up worker never stays
/// counted after it is gone.
impl Drop for Worker {
    fn drop(&mut self) {
        self.ctx.control.finished();
    }
}

impl Ctx {
    /// Fails when the schema changed after the scope's facts were read. The facts (which views
    /// use `USING`, which names are views) describe one schema; a statement prepared or
    /// re-prepared against another one is refused. Once the first step has run, the statement
    /// holds a read transaction, so the schema cannot change again under it.
    fn verify_schema(&self, db: &Connection) -> Result<(), DriverError> {
        let Some(expected) = self.guard.scope_schema_version() else {
            return Ok(());
        };
        self.guard.set_mode(Mode::Internal);
        let found: Result<i64, rusqlite::Error> =
            db.query_row("PRAGMA schema_version", [], |row| row.get(0));
        self.guard.set_mode(Mode::User);
        if found.is_ok_and(|version| version == expected) {
            Ok(())
        } else {
            Err(DriverError::new(
                ErrorCode::DatabaseError,
                "The database schema changed while the statement was being prepared. Run it again.",
            ))
        }
    }

    /// Runs `work` with the progress handler watching the deadline, the stop flags and, for
    /// queries, the receiver.
    fn supervised<T>(
        &self,
        db: &mut Connection,
        id: u64,
        deadline: Instant,
        sink: Option<&mpsc::Sender<DriverEvent>>,
        scope: Option<(&ReadScope, &str)>,
        work: impl FnOnce(&Connection) -> Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        self.guard.set_mode(Mode::Internal);
        self.guard.set_scope(None);
        self.control.begin(id);
        let control = Arc::clone(&self.control);
        let watched = sink.cloned();
        let installed = db.progress_handler(
            PROGRESS_INTERVAL,
            Some(move || {
                if control.check(deadline).is_some() {
                    return true;
                }
                if watched.as_ref().is_some_and(mpsc::Sender::is_closed) {
                    control.record(Stop::ReceiverGone);
                    return true;
                }
                false
            }),
        );
        let outcome = (|| {
            if let Some((scope, sql)) = scope {
                // Facts about the schema are read in internal mode, then the scope goes live.
                let active = ActiveScope::build(db, scope, sql)?.map(Arc::new);
                self.guard.set_mode(Mode::User);
                self.guard.set_scope(active);
            }
            work(db)
        })();
        self.guard.set_scope(None);
        if installed.is_ok() {
            let _ = db.progress_handler(0, None::<fn() -> bool>);
        }
        self.control.end();
        self.guard.set_mode(Mode::Internal);
        outcome
    }

    /// Errors raised while stepping or reading values. The text is always one of a few fixed
    /// sentences: engine messages at this stage can quote stored values.
    fn map_error(&self, error: &rusqlite::Error) -> DriverError {
        self.map(error, false)
    }

    /// Errors raised while preparing. The engine's message may be forwarded because it can only
    /// quote the SQL text and schema names, and it is cleaned and capped first.
    fn map_prepare(&self, error: &rusqlite::Error) -> DriverError {
        self.map(error, true)
    }

    fn map(&self, error: &rusqlite::Error, forward: bool) -> DriverError {
        use rusqlite::ErrorCode as Sq;
        let (failure, message) = match error {
            rusqlite::Error::SqliteFailure(failure, message) => (Some(failure), message.as_deref()),
            rusqlite::Error::SqlInputError { error, msg, .. } => (Some(error), Some(msg.as_str())),
            _ => (None, None),
        };
        match (error, failure) {
            (rusqlite::Error::MultipleStatement, _) => DriverError::new(
                ErrorCode::SqlMultipleStatements,
                "Run one statement at a time.",
            ),
            (_, Some(failure)) => match failure.code {
                Sq::OperationInterrupted => match self.control.stopped() {
                    Some(stop) => stop_error(stop),
                    None => DriverError::new(ErrorCode::Cancelled, "The query was interrupted."),
                },
                Sq::AuthorizationForStatementDenied => self.denied(),
                Sq::DatabaseBusy | Sq::DatabaseLocked => DriverError::new(
                    ErrorCode::DatabaseError,
                    "The database file is locked by another program. Try again.",
                ),
                Sq::NotADatabase
                | Sq::DatabaseCorrupt
                | Sq::SystemIoFailure
                | Sq::CannotOpen
                | Sq::DiskFull => DriverError::new(
                    ErrorCode::DatabaseError,
                    "The database file could not be read.",
                )
                .session_lost(),
                Sq::OutOfMemory => DriverError::new(
                    ErrorCode::DatabaseError,
                    "The query needed more memory than one query may use.",
                ),
                Sq::TooBig => DriverError::new(
                    ErrorCode::DatabaseError,
                    "A value is larger than this connection reads or builds.",
                ),
                _ if message.is_some_and(|m| m.starts_with("not authorized")) => self.denied(),
                _ if forward => DriverError::new(ErrorCode::DatabaseError, engine_message(message)),
                _ => DriverError::new(ErrorCode::DatabaseError, fixed_message(message)),
            },
            _ => DriverError::new(
                ErrorCode::DatabaseError,
                "The database could not run that statement.",
            ),
        }
    }

    fn denied(&self) -> DriverError {
        match self.guard.last_denial() {
            Some(Denial::Function) => DriverError::new(
                ErrorCode::SqlFunctionNotApproved,
                "That SQL function is not approved on this connection.",
            ),
            Some(Denial::Table(table)) => DriverError::new(
                ErrorCode::PermissionDenied,
                format!("Reading table {table} is not allowed here."),
            ),
            Some(Denial::Column(table, column)) => DriverError::new(
                ErrorCode::PermissionDenied,
                format!("Reading column {table}.{column} is not allowed here."),
            ),
            _ => DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only reads are allowed on this connection.",
            ),
        }
    }

    fn catalog(
        &self,
        db: &mut Connection,
        id: u64,
        timeout: Duration,
    ) -> Result<Vec<CatalogTable>, DriverError> {
        self.supervised(db, id, Instant::now() + timeout, None, None, |db| {
            catalog::load(db).map_err(|error| self.map_error(&error))
        })
    }

    fn explain(
        &self,
        db: &mut Connection,
        id: u64,
        sql: &str,
        params: &[QueryParam],
        scope: &ReadScope,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        guard::require_single_statement(sql)?;
        guard::require_read_keyword(sql)?;
        let deadline = Instant::now() + timeout;
        self.supervised(db, id, deadline, None, Some((scope, sql)), |db| {
            let text = format!("EXPLAIN QUERY PLAN {sql}");
            let mut statement = db
                .prepare(&text)
                .map_err(|error| self.map_prepare(&error))?;
            self.verify_schema(db)?;
            for (index, param) in params.iter().enumerate().take(statement.parameter_count()) {
                if let Some(cell) = &param.value {
                    let bound = to_value(cell)?;
                    statement
                        .raw_bind_parameter(index + 1, bound)
                        .map_err(|error| self.map_error(&error))?;
                }
            }
            let mut rows = statement.raw_query();
            let mut flat: Vec<(i64, i64, String)> = Vec::new();
            let mut first = true;
            while let Some(row) = rows.next().map_err(|error| self.map_error(&error))? {
                if std::mem::take(&mut first) {
                    self.verify_schema(db)?;
                }
                flat.push((
                    row.get(0).map_err(|error| self.map_error(&error))?,
                    row.get(1).map_err(|error| self.map_error(&error))?,
                    row.get(3).map_err(|error| self.map_error(&error))?,
                ));
            }
            Ok(plan_tree(&flat))
        })
    }

    fn query(
        &self,
        db: &mut Connection,
        id: u64,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        guard::require_single_statement(&query.sql)?;
        let started = Instant::now();
        let deadline = started + query.timeout;
        let watched = sink.clone();
        self.supervised(
            db,
            id,
            deadline,
            Some(&watched),
            Some((&query.scope, &query.sql)),
            |db| self.stream(db, &query, &sink, started, deadline),
        )
    }

    fn stream(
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
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        }
        let wanted = statement.parameter_count();
        if query.params.len() < wanted
            || query.params.iter().take(wanted).any(|p| p.value.is_none())
        {
            return Err(DriverError::new(
                ErrorCode::MissingBinding,
                "Every placeholder needs a value before the query can run.",
            ));
        }
        if query.params.len() > wanted {
            return Err(DriverError::new(
                ErrorCode::InvalidRequest,
                "More values were given than the statement has placeholders.",
            ));
        }
        for (index, param) in query.params.iter().enumerate() {
            if let Some(cell) = &param.value {
                statement
                    .raw_bind_parameter(index + 1, to_value(cell)?)
                    .map_err(|error| self.map_error(&error))?;
            }
        }
        let types: Vec<ColumnType> = statement
            .columns()
            .map(|column| value::column_type(column.decl_type()))
            .collect();
        let columns: Vec<ResultColumn> = statement
            .columns()
            .zip(&types)
            .enumerate()
            .map(|(index, (column, column_type))| ResultColumn {
                id: format!("c{index}"),
                name: column.name().to_owned(),
                column_type: *column_type,
                database_type: column.decl_type().unwrap_or_default().to_owned(),
            })
            .collect();
        self.send(sink, DriverEvent::Columns(columns), deadline)?;

        let batch_rows = usize::try_from(query.batch_rows)
            .unwrap_or(usize::MAX)
            .max(1);
        let max_rows = u64::from(query.max_rows);
        let mut rows = statement.raw_query();
        let mut batch: Vec<Vec<Cell>> = Vec::new();
        let mut batch_bytes = 0_usize;
        let mut total_bytes = 0_usize;
        let mut emitted = 0_u64;
        let mut truncated = None;
        let mut first = true;
        loop {
            if let Some(stop) = self.control.check(deadline) {
                return Err(stop_error(stop));
            }
            let Some(row) = rows.next().map_err(|error| self.map_error(&error))? else {
                break;
            };
            if std::mem::take(&mut first) {
                self.verify_schema(db)?;
            }
            if emitted >= max_rows {
                truncated = Some(TruncationReason::RowLimit);
                break;
            }
            let mut cells = Vec::with_capacity(types.len());
            for (index, column_type) in types.iter().enumerate() {
                let raw = row.get_ref(index).map_err(|error| self.map_error(&error))?;
                cells.push(value::to_cell(raw, *column_type, query.cell_preview_bytes));
            }
            let weight: usize = cells.iter().map(Cell::weight).sum();
            if total_bytes.saturating_add(weight) > query.max_bytes {
                truncated = Some(TruncationReason::ByteLimit);
                break;
            }
            if !batch.is_empty()
                && (batch.len() >= batch_rows || batch_bytes + weight > query.batch_bytes)
            {
                self.send(
                    sink,
                    DriverEvent::Rows(std::mem::take(&mut batch)),
                    deadline,
                )?;
                batch_bytes = 0;
            }
            batch.push(cells);
            batch_bytes += weight;
            total_bytes += weight;
            emitted += 1;
        }
        if !batch.is_empty() {
            self.send(sink, DriverEvent::Rows(batch), deadline)?;
        }
        Ok(QueryStats {
            rows: u32::try_from(emitted).unwrap_or(u32::MAX),
            elapsed: started.elapsed(),
            truncated,
        })
    }

    /// Hands an event to the consumer. A full channel is retried in short steps so the deadline,
    /// cancellation and a dropped receiver are all noticed while the consumer is slow.
    fn send(
        &self,
        sink: &mpsc::Sender<DriverEvent>,
        mut event: DriverEvent,
        deadline: Instant,
    ) -> Result<(), DriverError> {
        let mut pause = Duration::from_micros(200);
        loop {
            match sink.try_send(event) {
                Ok(()) => return Ok(()),
                Err(TrySendError::Closed(_)) => return Err(stop_error(Stop::ReceiverGone)),
                Err(TrySendError::Full(returned)) => event = returned,
            }
            if let Some(stop) = self.control.check(deadline) {
                return Err(stop_error(stop));
            }
            std::thread::sleep(pause);
            pause = (pause * 2).min(MAX_BACKPRESSURE_PAUSE);
        }
    }
}

/// A prepare-time engine message: first line only, printable characters, capped.
fn engine_message(message: Option<&str>) -> String {
    let first = message
        .unwrap_or_default()
        .lines()
        .next()
        .unwrap_or_default();
    let clean: String = first
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_ENGINE_MESSAGE)
        .collect();
    let clean = clean.trim();
    if clean.is_empty() {
        "The database could not run that statement.".to_owned()
    } else if clean.ends_with('.') {
        clean.to_owned()
    } else {
        format!("{clean}.")
    }
}

/// Execution-time errors never repeat the engine's text. Recognised messages pick a sentence.
fn fixed_message(message: Option<&str>) -> &'static str {
    let text = message.unwrap_or_default();
    if text.starts_with("integer overflow") {
        "An integer calculation overflowed."
    } else if text.starts_with("string or blob too big") {
        "A value is larger than this connection reads or builds."
    } else if text.contains("JSON") {
        "A JSON function received text that is not valid JSON or not a valid path."
    } else if text.starts_with("no such function") || text.contains("wrong number of arguments") {
        "A function was called with arguments it does not accept."
    } else {
        "The database could not finish that statement."
    }
}

/// Converts a bound cell. Binary values carry no bytes in the contract and cannot be bound.
fn to_value(cell: &Cell) -> Result<Value, DriverError> {
    let invalid = |message: &str| DriverError::new(ErrorCode::InvalidRequest, message);
    Ok(match cell {
        Cell::Null => Value::Null,
        Cell::Bool { v } => Value::Integer(i64::from(*v)),
        Cell::Int { v } => Value::Integer(
            v.parse()
                .map_err(|_| invalid("A whole-number value is out of range."))?,
        ),
        Cell::Float { v } => Value::Real(
            v.parse()
                .map_err(|_| invalid("A decimal-number value is not a number."))?,
        ),
        Cell::Decimal { v }
        | Cell::Text { v, .. }
        | Cell::Json { v }
        | Cell::Date { v }
        | Cell::Time { v }
        | Cell::Timestamp { v, .. }
        | Cell::Uuid { v } => Value::Text(v.clone()),
        Cell::Bytes { .. } | Cell::Unsupported { .. } => {
            return Err(invalid(
                "That kind of value cannot be bound to a placeholder.",
            ));
        }
    })
}

fn plan_tree(flat: &[(i64, i64, String)]) -> (Vec<ExplainNode>, String) {
    fn build(flat: &[(i64, i64, String)], parent: i64, depth: usize) -> Vec<ExplainNode> {
        if depth > 64 {
            return Vec::new();
        }
        flat.iter()
            .filter(|(_, p, _)| *p == parent)
            .map(|(id, _, detail)| {
                let (label, rest) = split_label(detail);
                ExplainNode {
                    label,
                    detail: rest,
                    estimated_cost: None,
                    estimated_rows: None,
                    children: build(flat, *id, depth + 1),
                }
            })
            .collect()
    }
    fn render(nodes: &[ExplainNode], prefix: &str, out: &mut String) {
        for (index, node) in nodes.iter().enumerate() {
            let last = index + 1 == nodes.len();
            out.push_str(prefix);
            out.push_str(if last { "`--" } else { "|--" });
            out.push_str(&node.label);
            if let Some(detail) = &node.detail {
                out.push(' ');
                out.push_str(detail);
            }
            out.push('\n');
            let next = format!("{prefix}{}", if last { "   " } else { "|  " });
            render(&node.children, &next, out);
        }
    }
    let nodes = build(flat, 0, 0);
    let mut raw = String::from("QUERY PLAN\n");
    render(&nodes, "", &mut raw);
    (nodes, raw)
}

fn split_label(detail: &str) -> (String, Option<String>) {
    let mut words = detail.splitn(3, ' ');
    match (words.next(), words.next(), words.next()) {
        (Some(verb @ ("SCAN" | "SEARCH")), Some(table), rest) => (
            format!("{verb} {table}"),
            rest.map(str::to_owned).filter(|r| !r.is_empty()),
        ),
        _ => (detail.to_owned(), None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_tree_nests_by_parent() {
        let flat = vec![
            (
                2,
                0,
                "SEARCH accounts USING INTEGER PRIMARY KEY (rowid=?)".to_owned(),
            ),
            (5, 2, "SCAN events".to_owned()),
            (9, 0, "USE TEMP B-TREE FOR ORDER BY".to_owned()),
        ];
        let (nodes, raw) = plan_tree(&flat);
        assert_eq!(nodes.len(), 2);
        assert_eq!(nodes[0].label, "SEARCH accounts");
        assert_eq!(
            nodes[0].detail.as_deref(),
            Some("USING INTEGER PRIMARY KEY (rowid=?)")
        );
        assert_eq!(nodes[0].children[0].label, "SCAN events");
        assert_eq!(nodes[1].label, "USE TEMP B-TREE FOR ORDER BY");
        assert!(raw.starts_with("QUERY PLAN\n|--SEARCH accounts"));
        assert!(raw.contains("|  `--SCAN events"));
    }

    #[test]
    fn binary_values_cannot_be_bound() {
        assert!(to_value(&Cell::Bytes { size: 3 }).is_err());
        assert_eq!(to_value(&Cell::int(7)).ok(), Some(Value::Integer(7)));
        assert!(
            to_value(&Cell::Int {
                v: "9223372036854775808".to_owned()
            })
            .is_err()
        );
    }
}
