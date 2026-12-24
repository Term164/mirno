//! Writes one approved change set to a file.
//!
//! The connection lives on a thread of its own for this one change. An authorizer lets it read,
//! begin and end a transaction, and change the table of the set in the one way the set does. The
//! thread undoes everything unless it is told to commit.

use super::super::{
    errors::{LOCKED, fixed_message},
    guard::{self, Mode},
    identity,
    uri::{self, Access},
};
use super::{
    resolve::refers,
    rows::{Found, RowReader, bound, owned, stored},
    shape::{Referrer, Shape},
};
use crate::{
    ChangeSet, ChangeWriter, ChangedRow, CommitOutcome, DriverError, NotApplied, RowState,
    ServerIdentity, StoredValue, WriteLimits,
    change::common::{
        Added, Confirmed, as_added, cannot_write, ended_early, not_as_reviewed, took_too_long,
    },
    messages::change as say,
};
use async_trait::async_trait;
use mirno_contracts::{ChangeAction, ErrorCode};
use rusqlite::{
    Connection, ErrorCode as Sq, OpenFlags,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    params_from_iter,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};

/// How many VM instructions pass between looks at the deadline.
const PROGRESS_INTERVAL: i32 = 1_000;

/// Settings of the writer. A commit is on the disk before it is reported.
const DURABLE: &str = "PRAGMA synchronous = EXTRA; PRAGMA fullfsync = ON; \
     PRAGMA checkpoint_fullfsync = ON; PRAGMA foreign_keys = ON;";
const DURABLE_PRAGMAS: &[&str] = &[
    "synchronous",
    "fullfsync",
    "checkpoint_fullfsync",
    "foreign_keys",
];

enum Step {
    Apply(oneshot::Sender<Result<ChangeSet, NotApplied>>),
    Commit(oneshot::Sender<CommitOutcome>),
}

struct SqliteWriter {
    steps: mpsc::UnboundedSender<Step>,
    limits: WriteLimits,
    /// Set once a commit was asked for.
    answer: Option<oneshot::Receiver<CommitOutcome>>,
}

pub(in crate::sqlite) async fn open(
    path: &Path,
    expected: &ServerIdentity,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    let (ready, opened) = oneshot::channel();
    let (steps, inbox) = mpsc::unbounded_channel();
    let (path, expected) = (path.to_path_buf(), expected.fingerprint.clone());
    std::thread::Builder::new()
        .name("mirno-sqlite-writer".to_owned())
        .spawn(move || match Worker::open(path, &expected, set, limits) {
            Ok(worker) => {
                if ready.send(Ok(())).is_ok() {
                    worker.run(inbox);
                }
            }
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        })
        .map_err(|_| cannot_write("The database thread could not be started."))?;
    opened.await.unwrap_or_else(|_| Err(ended_early()))?;
    Ok(Box::new(SqliteWriter {
        steps,
        limits,
        answer: None,
    }))
}

#[async_trait]
impl ChangeWriter for SqliteWriter {
    async fn apply(&mut self) -> Result<ChangeSet, NotApplied> {
        let (reply, answer) = oneshot::channel();
        self.steps
            .send(Step::Apply(reply))
            .map_err(|_| ended_early())?;
        let limit = self.limits.write + Duration::from_millis(guard::engine::STOP_GRACE_MS);
        match tokio::time::timeout(limit, answer).await {
            Ok(answered) => answered.unwrap_or_else(|_| Err(ended_early().into())),
            Err(_) => {
                // Without a sender the thread is never told to commit, so it undoes its work.
                self.steps = mpsc::unbounded_channel().0;
                Err(took_too_long().into())
            }
        }
    }

    async fn commit(&mut self) -> CommitOutcome {
        let (reply, answer) = oneshot::channel();
        if self.steps.send(Step::Commit(reply)).is_err() {
            return CommitOutcome::NotCommitted(ended_early());
        }
        let answer = self.answer.insert(answer);
        match tokio::time::timeout(self.limits.commit, answer).await {
            Ok(answered) => answered.unwrap_or(CommitOutcome::Unknown),
            Err(_) => CommitOutcome::Unanswered,
        }
    }

    async fn last_answer(mut self: Box<Self>) -> CommitOutcome {
        match self.answer.take() {
            // The thread ended without a word, which does not say what is in the file.
            Some(answer) => answer.await.unwrap_or(CommitOutcome::Unknown),
            None => CommitOutcome::NotCommitted(ended_early()),
        }
    }
}

struct Worker {
    db: Connection,
    configured: PathBuf,
    fingerprint: identity::Fingerprint,
    set: ChangeSet,
    /// See [`Reach`].
    reach: Arc<Reach>,
    limits: WriteLimits,
    /// Every row is as the set says, and the transaction is open.
    applied: bool,
}

/// The tables that foreign keys lead to from the one whose rows are deleted. SQLite reads what it
/// would do to their rows along with the statement, so those parts must be allowed for it to be
/// read at all. No such row exists when it runs, and every row that is written is counted.
type Reach = OnceLock<Vec<String>>;

/// The statements this connection may run.
fn authorize(
    context: &AuthContext<'_>,
    starting: &AtomicBool,
    set: &ChangeSet,
    reach: &Reach,
) -> Authorization {
    let in_schema = context.database_name == Some(set.table.schema.as_str());
    let is_reached = |table: &str| {
        set.action == ChangeAction::Delete
            && in_schema
            && reach
                .get()
                .is_some_and(|tables| tables.iter().any(|name| name == table))
    };
    let allowed = match context.action {
        AuthAction::Select
        | AuthAction::Read { .. }
        | AuthAction::Recursive
        | AuthAction::Transaction { .. } => true,
        AuthAction::Function { function_name } => guard::function_allowed(function_name),
        AuthAction::Pragma { pragma_name, .. } => {
            let is = |name: &&str| name.eq_ignore_ascii_case(pragma_name);
            guard::pragma_allowed(Mode::Internal, pragma_name)
                || starting.load(Ordering::SeqCst)
                    && (guard::pragma_allowed(Mode::Setup, pragma_name)
                        || DURABLE_PRAGMAS.iter().any(is))
        }
        AuthAction::Update {
            table_name,
            column_name,
        } => {
            set.action == ChangeAction::Update
                && in_schema
                && table_name == set.table.name
                && set.changed_columns.iter().any(|name| name == column_name)
                || is_reached(table_name)
        }
        AuthAction::Insert { table_name } => {
            set.action == ChangeAction::Insert && in_schema && table_name == set.table.name
        }
        AuthAction::Delete { table_name } => is_reached(table_name),
        _ => false,
    };
    if allowed {
        Authorization::Allow
    } else {
        Authorization::Deny
    }
}

/// Opens the file for writing. SQLite undoes a half-done write of a stopped program at the first
/// read, which is why this is also how such a write is finished.
fn open_file(
    path: &Path,
    lock: Duration,
    protect: impl FnOnce(&mut Connection) -> rusqlite::Result<()>,
) -> Result<(Connection, identity::Fingerprint), DriverError> {
    let place = identity::locate(path)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_URI
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let not_writable = || cannot_write(say::FILE_NOT_WRITABLE);
    let mut db = Connection::open_with_flags(uri::uri(&place.canonical, Access::ReadWrite), flags)
        .map_err(|_| not_writable())?;
    let unprotected =
        |_| cannot_write("The writing connection could not be protected, so it was not used.");
    db.busy_timeout(lock).map_err(unprotected)?;
    protect(&mut db).map_err(unprotected)?;
    // SQLite falls back to reading when it may not write.
    if db.is_readonly("main").unwrap_or(true) {
        return Err(not_writable());
    }
    let fingerprint = identity::of_opened(path, place, &db)?;
    Ok((db, fingerprint))
}

pub(in crate::sqlite) fn finish_interrupted_write(path: &Path) -> Result<(), DriverError> {
    let lock = Duration::from_millis(guard::engine::BUSY_TIMEOUT_MS);
    open_file(path, lock, |db| {
        guard::bound(db)?;
        db.execute_batch(DURABLE)?;
        db.execute_batch("PRAGMA query_only = ON")
    })
    .map(|_| ())
}

impl Worker {
    fn open(
        configured: PathBuf,
        expected: &str,
        set: ChangeSet,
        limits: WriteLimits,
    ) -> Result<Self, DriverError> {
        let starting = Arc::new(AtomicBool::new(true));
        let reach = Arc::new(Reach::new());
        let (db, fingerprint) = open_file(&configured, limits.lock, |db| {
            let (starting, set) = (Arc::clone(&starting), set.clone());
            let reach = Arc::clone(&reach);
            db.authorizer(Some(move |context: AuthContext<'_>| {
                authorize(&context, &starting, &set, &reach)
            }))?;
            guard::bound(db)?;
            db.execute_batch(DURABLE)
        })?;
        starting.store(false, Ordering::SeqCst);
        if fingerprint.render() != expected {
            return Err(DriverError::new(
                ErrorCode::IdentityMismatch,
                "The database file is not the one the change was reviewed on.",
            ));
        }
        Ok(Self {
            db,
            configured,
            fingerprint,
            set,
            reach,
            limits,
            applied: false,
        })
    }

    /// Ends, and undoes what is not committed, when nobody can tell it to commit any more.
    fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Step>) {
        while let Some(step) = inbox.blocking_recv() {
            match step {
                Step::Apply(reply) => {
                    let outcome = self.apply();
                    self.applied = outcome.is_ok();
                    if !self.applied {
                        self.roll_back();
                    }
                    if reply.send(outcome).is_err() {
                        break;
                    }
                }
                Step::Commit(reply) => {
                    let outcome = self.commit();
                    let _ = reply.send(outcome);
                    break;
                }
            }
        }
        self.roll_back();
    }

    fn roll_back(&self) {
        if !self.db.is_autocommit() {
            let _ = self.db.execute_batch("ROLLBACK");
        }
    }

    fn apply(&mut self) -> Result<ChangeSet, NotApplied> {
        if self.applied || !self.db.is_autocommit() {
            return Err(ended_early().into());
        }
        let deadline = Instant::now() + self.limits.write;
        self.db
            .progress_handler(PROGRESS_INTERVAL, Some(move || Instant::now() >= deadline))
            .map_err(|error| write_error(&error))?;
        let outcome = self.write();
        let _ = self.db.progress_handler(0, None::<fn() -> bool>);
        outcome
    }

    fn write(&self) -> Result<ChangeSet, NotApplied> {
        let (db, set) = (&self.db, &self.set);
        // Takes the lock at once, so nobody can write between the comparison and the change.
        db.execute_batch("BEGIN IMMEDIATE").map_err(engine)?;
        identity::verify(&self.configured, &self.fingerprint, db)?;
        let Ok(shape) = Shape::load(db, &set.table).map_err(engine)? else {
            return Err(NotApplied::TableChanged);
        };
        let Some(changed) = shape.columns_of(db, set).map_err(engine)? else {
            return Err(NotApplied::TableChanged);
        };
        if shape.definition != set.definition {
            return Err(NotApplied::TableChanged);
        }
        let built = match set.action {
            ChangeAction::Update => shape.update_row(&changed),
            ChangeAction::Insert => shape.insert_row(&set.filled_in),
            ChangeAction::Delete => shape.delete_row(),
        };
        let sql = Confirmed::of(set.sql.as_str(), &set.sql, &built)?;
        let mut reader = RowReader::new(db, &shape).map_err(engine)?;
        // Rows that get their keys from the database are not there for certain.
        if !set.gives_keys() {
            let before = reader
                .compare(set, changed.positions(), usize::MAX)
                .map_err(engine)?;
            if before.iter().any(|row| row.state != RowState::Before) {
                return Err(NotApplied::Conflict(before));
            }
        }
        let made = if set.action == ChangeAction::Insert {
            let keys = self.add(&sql)?;
            self.read_added(&shape, &mut reader, changed.positions(), keys)?
        } else {
            self.write_rows(&shape, &sql)?;
            let after = reader
                .compare(set, changed.positions(), usize::MAX)
                .map_err(engine)?;
            if after.iter().any(|row| row.state != RowState::After) {
                return Err(not_as_reviewed().into());
            }
            set.clone()
        };
        identity::verify(&self.configured, &self.fingerprint, db)?;
        Ok(made)
    }

    /// Fails when the database wrote another number of rows than it was told to. A foreign key that
    /// reaches further would show here.
    fn counted(&self, before: u64) -> Result<(), NotApplied> {
        if self.db.total_changes() - before == self.set.rows.len() as u64 {
            Ok(())
        } else {
            Err(not_as_reviewed().into())
        }
    }

    /// Updates or deletes each row by its key.
    fn write_rows(&self, shape: &Shape, sql: &Confirmed<&str>) -> Result<(), NotApplied> {
        let (db, set) = (&self.db, &self.set);
        let deletes = set.action == ChangeAction::Delete;
        let referrers = if deletes {
            // What a foreign key would do to other rows counts as a trigger, also when there is no
            // such row. One step is enough, because there is none.
            db.set_limit(Limit::SQLITE_LIMIT_TRIGGER_DEPTH, 1)
                .map_err(engine)?;
            let _ = self.reach.set(shape.reached(db).map_err(engine)?);
            shape.referrers(db).map_err(engine)?
        } else {
            Vec::new()
        };
        let before = db.total_changes();
        let mut statement = db.prepare(sql.get()).map_err(engine)?;
        let write = |row: &ChangedRow| -> Result<(), NotApplied> {
            still_free(db, &referrers, row)?;
            let values = set.parameters(row).into_iter().map(bound);
            match statement.execute(params_from_iter(values)) {
                Ok(1) => Ok(()),
                Ok(_) => Err(not_as_reviewed().into()),
                Err(error) => Err(engine(error)),
            }
        };
        if deletes {
            // The other way round than they are added, so a row goes after those that refer to it.
            set.rows.iter().rev().try_for_each(write)?;
        } else {
            set.rows.iter().try_for_each(write)?;
        }
        self.counted(before)
    }

    /// Adds each row and gives the keys they have.
    fn add(&self, sql: &Confirmed<&str>) -> Result<Vec<Vec<StoredValue>>, NotApplied> {
        let (db, set) = (&self.db, &self.set);
        let before = db.total_changes();
        let mut statement = db.prepare(sql.get()).map_err(engine)?;
        let mut keys = Vec::with_capacity(set.rows.len());
        for row in &set.rows {
            let values = params_from_iter(set.parameters(row).into_iter().map(bound));
            if !set.gives_keys() {
                statement.execute(values).map_err(engine)?;
                keys.push(row.key.clone());
                continue;
            }
            let answered: Vec<_> = statement
                .query_map(values, |answer| {
                    (0..set.key_columns.len())
                        .map(|at| answer.get_ref(at).map(owned))
                        .collect::<rusqlite::Result<Vec<_>>>()
                })
                .and_then(Iterator::collect)
                .map_err(engine)?;
            let [key] = answered.as_slice() else {
                return Err(not_as_reviewed().into());
            };
            let key: Option<Vec<StoredValue>> =
                key.iter().map(|value| stored(value, usize::MAX)).collect();
            keys.push(key.ok_or_else(|| cannot_write(say::KEY_NOT_SHOWN))?);
        }
        self.counted(before)?;
        Ok(keys)
    }

    /// Reads the rows that were added and puts them where the reviewed ones stood.
    fn read_added(
        &self,
        shape: &Shape,
        reader: &mut RowReader<'_>,
        rest: &[usize],
        keys: Vec<Vec<StoredValue>>,
    ) -> Result<ChangeSet, NotApplied> {
        let set = &self.set;
        let mut added = Vec::with_capacity(keys.len());
        for key in keys {
            let Found::One(row) = reader.read(&key).map_err(engine)? else {
                return Err(not_as_reviewed().into());
            };
            let mut values = Vec::with_capacity(rest.len());
            for (value, name) in row.picked(rest).into_iter().zip(&set.changed_columns) {
                let value = stored(value, usize::MAX);
                values.push(value.ok_or_else(|| cannot_write(say::filled_in_unseen(name)))?);
            }
            added.push(Added {
                key,
                values,
                print: row.print(),
            });
        }
        Ok(as_added(set, added, shape.insert_row(&[]))?)
    }

    fn commit(&mut self) -> CommitOutcome {
        if !std::mem::take(&mut self.applied) {
            return CommitOutcome::NotCommitted(ended_early());
        }
        // Keeping the way back took a moment, and the file can have been replaced meanwhile.
        if let Err(error) = identity::verify(&self.configured, &self.fingerprint, &self.db) {
            self.roll_back();
            return if self.db.is_autocommit() {
                CommitOutcome::NotCommitted(error)
            } else {
                CommitOutcome::Unknown
            };
        }
        let Err(error) = self.db.execute_batch("COMMIT") else {
            return CommitOutcome::Committed;
        };
        // These leave the transaction open. The change is known not to be there once it is undone.
        let refused = matches!(
            error.sqlite_error_code(),
            Some(Sq::DatabaseBusy | Sq::DatabaseLocked | Sq::ConstraintViolation)
        );
        let open = !self.db.is_autocommit();
        self.roll_back();
        if refused && open && self.db.is_autocommit() {
            CommitOutcome::NotCommitted(write_error(&error))
        } else {
            CommitOutcome::Unknown
        }
    }
}

/// Refuses to delete a row that another one refers to. What the table says would happen to that one
/// was not reviewed.
fn still_free(db: &Connection, referrers: &[Referrer], row: &ChangedRow) -> Result<(), NotApplied> {
    for referrer in referrers {
        if refers(db, referrer, std::slice::from_ref(row)).map_err(engine)? {
            return Err(cannot_write(say::rows_refer(&referrer.table)).into());
        }
    }
    Ok(())
}

fn engine(error: rusqlite::Error) -> NotApplied {
    NotApplied::Failed(write_error(&error))
}

/// Never repeats the engine's text, which can quote values.
fn write_error(error: &rusqlite::Error) -> DriverError {
    let rusqlite::Error::SqliteFailure(failure, message) = error else {
        return cannot_write(say::NOT_APPLIED);
    };
    match failure.code {
        Sq::OperationInterrupted => took_too_long(),
        Sq::DatabaseBusy | Sq::DatabaseLocked => cannot_write(LOCKED),
        Sq::ConstraintViolation => cannot_write(match failure.extended_code.get() {
            rusqlite::ffi::SQLITE_CONSTRAINT_CHECK => say::BREAKS_CHECK,
            rusqlite::ffi::SQLITE_CONSTRAINT_NOTNULL => say::BREAKS_NOT_NULL,
            rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
            | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY => say::BREAKS_UNIQUE,
            rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY => say::BREAKS_FOREIGN_KEY,
            rusqlite::ffi::SQLITE_CONSTRAINT_DATATYPE => say::NOT_OF_TYPE,
            _ => "A new value breaks a rule of the table.",
        }),
        Sq::ReadOnly | Sq::PermissionDenied => cannot_write(say::FILE_NOT_WRITABLE),
        Sq::DiskFull => cannot_write(say::FILE_DISK_FULL),
        Sq::AuthorizationForStatementDenied => {
            cannot_write("The change would reach further than what was reviewed.")
        }
        _ => cannot_write(fixed_message(message.as_deref())),
    }
}
