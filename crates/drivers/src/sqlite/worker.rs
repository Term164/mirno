//! The thread that owns the SQLite connection. Async callers send jobs over a channel and never
//! touch the connection, so no Tokio worker is ever blocked by the engine.

use super::{
    catalog,
    control::{Control, StuckGauge},
    guard::{self, Guard, Mode},
    identity::{self, Fingerprint},
    scope::ActiveScope,
    uri::{self, Access},
};
use crate::stop::Stop;
use crate::{
    ChangeRequest, ChangeSet, Compared, DriverError, DriverEvent, ExplainRequest, Plan, QueryStats,
    ReadQuery, ReadScope, Resolved, ServerIdentity,
};
use mirno_contracts::{CatalogTable, DefinedObject, ErrorCode};
use rusqlite::{Connection, OpenFlags};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{
    mpsc::{self, UnboundedReceiver, UnboundedSender},
    oneshot,
};

/// How many VM instructions pass between checks for cancellation and deadlines.
const PROGRESS_INTERVAL: i32 = 1_000;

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
    Definition {
        id: u64,
        object: DefinedObject,
        timeout: Duration,
        reply: oneshot::Sender<Result<Option<String>, DriverError>>,
    },
    Explain {
        id: u64,
        request: ExplainRequest,
        reply: oneshot::Sender<Result<Plan, DriverError>>,
    },
    Resolve {
        id: u64,
        request: ChangeRequest,
        reply: oneshot::Sender<Result<Resolved, DriverError>>,
    },
    Compare {
        id: u64,
        set: ChangeSet,
        value_max_bytes: usize,
        timeout: Duration,
        reply: oneshot::Sender<Result<Compared, DriverError>>,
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
    /// Whether the file may be written, as far as its permissions say.
    pub writable: bool,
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
pub(super) struct Ctx {
    pub(super) guard: Arc<Guard>,
    pub(super) control: Arc<Control>,
}

/// Opens the file on a new thread and waits for the result.
pub(crate) async fn start(path: PathBuf, stuck: Arc<StuckGauge>) -> Result<Started, DriverError> {
    let (ready_tx, ready_rx) = oneshot::channel();
    let (jobs_tx, jobs_rx) = mpsc::unbounded_channel();
    let spawned = std::thread::Builder::new()
        .name("mirno-sqlite".to_owned())
        .spawn(move || match open(&path, stuck) {
            Ok(worker) => {
                let started = Started {
                    identity: ServerIdentity {
                        fingerprint: worker.fingerprint.render(),
                        server_version: format!("SQLite {}", rusqlite::version()),
                        database: worker.fingerprint.database_name(),
                    },
                    writable: worker.fingerprint.place.writable(),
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

fn open(path: &Path, stuck: Arc<StuckGauge>) -> Result<Worker, DriverError> {
    let place = identity::locate(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let mut db = Connection::open_with_flags(uri::uri(&place.canonical, Access::ReadOnly), flags)
        .map_err(|_| {
        DriverError::new(
            ErrorCode::ConnectionFailed,
            "The database file could not be opened.",
        )
    })?;
    let guard = Guard::new();
    guard::harden(&mut db, &guard)?;
    guard.set_mode(Mode::Internal);
    let fingerprint = identity::of_opened(path, place, &db)?;
    let control = Arc::new(Control::new(db.get_interrupt_handle(), stuck));
    Ok(Worker {
        db,
        ctx: Ctx { guard, control },
        configured: path.to_path_buf(),
        fingerprint,
    })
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
                Job::Definition {
                    id,
                    object,
                    timeout,
                    reply,
                } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.definition(&mut self.db, id, &object, timeout));
                }
                Job::Explain { id, request, reply } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.explain(&mut self.db, id, &request));
                }
                Job::Resolve { id, request, reply } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.resolve_change(&mut self.db, id, &request));
                }
                Job::Compare {
                    id,
                    set,
                    value_max_bytes,
                    timeout,
                    reply,
                } => {
                    if reply.is_closed() {
                        continue;
                    }
                    let _ = reply.send(self.ctx.compare_change(
                        &mut self.db,
                        id,
                        &set,
                        value_max_bytes,
                        timeout,
                    ));
                }
                Job::Verify { reply } => {
                    let _ = reply.send(identity::verify(
                        &self.configured,
                        &self.fingerprint,
                        &self.db,
                    ));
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
    pub(super) fn verify_schema(&self, db: &Connection) -> Result<(), DriverError> {
        let Some(expected) = self.guard.scope_schema_version() else {
            return Ok(());
        };
        let found: Result<i64, rusqlite::Error> = {
            let _internal = self.guard.enter(Mode::Internal);
            db.query_row("PRAGMA schema_version", [], |row| row.get(0))
        };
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
    pub(super) fn supervised<T>(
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

    fn definition(
        &self,
        db: &mut Connection,
        id: u64,
        object: &DefinedObject,
        timeout: Duration,
    ) -> Result<Option<String>, DriverError> {
        self.supervised(db, id, Instant::now() + timeout, None, None, |db| {
            catalog::definition(db, object).map_err(|error| self.map_error(&error))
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
}
