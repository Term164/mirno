//! Writes one approved change set to a file.
//!
//! The connection lives on a thread of its own for this one change. An authorizer lets it read,
//! begin and end a transaction, and update the columns of the set in the table of the set. The
//! thread undoes everything unless it is told to commit.

use super::super::{
    errors::{LOCKED, fixed_message},
    guard::{self, Mode},
    identity,
    uri::{self, Access},
};
use super::{
    rows::{RowReader, bound},
    shape::{Chosen, Shape},
};
use crate::{
    ChangeSet, ChangeWriter, CommitOutcome, DriverError, NotApplied, RowState, ServerIdentity,
    WriteLimits,
};
use async_trait::async_trait;
use mirno_contracts::ErrorCode;
use rusqlite::{
    Connection, ErrorCode as Sq, OpenFlags,
    hooks::{AuthAction, AuthContext, Authorization},
    params_from_iter,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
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
    Apply(oneshot::Sender<Result<(), NotApplied>>),
    Commit(oneshot::Sender<CommitOutcome>),
}

struct SqliteWriter {
    steps: mpsc::UnboundedSender<Step>,
    limits: WriteLimits,
    /// Set once a commit was asked for.
    answer: Option<oneshot::Receiver<CommitOutcome>>,
}

fn cannot_write(message: &str) -> DriverError {
    DriverError::new(ErrorCode::DatabaseError, message)
}

fn stopped() -> DriverError {
    DriverError::new(
        ErrorCode::Internal,
        "The writing connection stopped before it was asked to commit.",
    )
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
    opened.await.unwrap_or_else(|_| Err(stopped()))?;
    Ok(Box::new(SqliteWriter {
        steps,
        limits,
        answer: None,
    }))
}

#[async_trait]
impl ChangeWriter for SqliteWriter {
    async fn apply(&mut self) -> Result<(), NotApplied> {
        let (reply, answer) = oneshot::channel();
        self.steps.send(Step::Apply(reply)).map_err(|_| stopped())?;
        let limit = self.limits.write + Duration::from_millis(guard::engine::STOP_GRACE_MS);
        match tokio::time::timeout(limit, answer).await {
            Ok(answered) => answered.unwrap_or_else(|_| Err(stopped().into())),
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
            return CommitOutcome::NotCommitted(stopped());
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
            None => CommitOutcome::NotCommitted(stopped()),
        }
    }
}

fn took_too_long() -> DriverError {
    DriverError::new(ErrorCode::TimedOut, "The change took too long.")
}

struct Worker {
    db: Connection,
    configured: PathBuf,
    fingerprint: identity::Fingerprint,
    set: ChangeSet,
    limits: WriteLimits,
    /// Every row is as the set says, and the transaction is open.
    applied: bool,
}

/// The statements this connection may run.
fn authorize(context: &AuthContext<'_>, starting: &AtomicBool, set: &ChangeSet) -> Authorization {
    let allowed = match context.action {
        AuthAction::Select | AuthAction::Read { .. } | AuthAction::Transaction { .. } => true,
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
            table_name == set.table.name
                && context.database_name == Some(set.table.schema.as_str())
                && set.changed_columns.iter().any(|name| name == column_name)
        }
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
    let not_writable = || cannot_write("The database file cannot be written.");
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
        let (db, fingerprint) = open_file(&configured, limits.lock, |db| {
            let (starting, set) = (Arc::clone(&starting), set.clone());
            db.authorizer(Some(move |context: AuthContext<'_>| {
                authorize(&context, &starting, &set)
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

    fn apply(&mut self) -> Result<(), NotApplied> {
        if self.applied || !self.db.is_autocommit() {
            return Err(stopped().into());
        }
        let deadline = Instant::now() + self.limits.write;
        self.db
            .progress_handler(PROGRESS_INTERVAL, Some(move || Instant::now() >= deadline))
            .map_err(|error| write_error(&error))?;
        let outcome = self.write();
        let _ = self.db.progress_handler(0, None::<fn() -> bool>);
        outcome
    }

    fn write(&self) -> Result<(), NotApplied> {
        let (db, set) = (&self.db, &self.set);
        let engine = |error: rusqlite::Error| NotApplied::Failed(write_error(&error));
        // Takes the lock at once, so nobody can write between the comparison and the update.
        db.execute_batch("BEGIN IMMEDIATE").map_err(engine)?;
        identity::verify(&self.configured, &self.fingerprint, db)?;
        let Ok(shape) = Shape::load(db, &set.table).map_err(engine)? else {
            return Err(NotApplied::TableChanged);
        };
        let Ok(changed) = shape.changeable(db, &set.changed_columns).map_err(engine)? else {
            return Err(NotApplied::TableChanged);
        };
        if shape.definition != set.definition || shape.update_row(&changed) != set.sql {
            return Err(NotApplied::TableChanged);
        }
        let mut reader = RowReader::new(db, &shape).map_err(engine)?;
        let before = reader
            .compare(set, changed.positions(), usize::MAX)
            .map_err(engine)?;
        if before.iter().any(|row| row.state != RowState::Before) {
            return Err(NotApplied::Conflict(before));
        }
        self.update(&changed).map_err(|error| match error {
            Some(error) => engine(error),
            None => unexpected().into(),
        })?;
        let after = reader
            .compare(set, changed.positions(), usize::MAX)
            .map_err(engine)?;
        if after.iter().any(|row| row.state != RowState::After) {
            return Err(unexpected().into());
        }
        identity::verify(&self.configured, &self.fingerprint, db)?;
        Ok(())
    }

    /// `None` when the database changed another number of rows than it was told to. A foreign key
    /// that reaches further would show here.
    fn update(&self, changed: &Chosen) -> Result<(), Option<rusqlite::Error>> {
        debug_assert_eq!(changed.positions().len(), self.set.changed_columns.len());
        let before = self.db.total_changes();
        let mut statement = self.db.prepare(&self.set.sql).map_err(Some)?;
        for row in &self.set.rows {
            let written = statement
                .execute(params_from_iter(
                    row.after.iter().chain(&row.key).map(bound),
                ))
                .map_err(Some)?;
            if written != 1 {
                return Err(None);
            }
        }
        let total = self.db.total_changes() - before;
        (total == self.set.rows.len() as u64)
            .then_some(())
            .ok_or(None)
    }

    fn commit(&mut self) -> CommitOutcome {
        if !std::mem::take(&mut self.applied) {
            return CommitOutcome::NotCommitted(stopped());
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

fn unexpected() -> DriverError {
    cannot_write("The database did not store exactly what was reviewed, so the change was undone.")
}

/// Never repeats the engine's text, which can quote values.
fn write_error(error: &rusqlite::Error) -> DriverError {
    let rusqlite::Error::SqliteFailure(failure, message) = error else {
        return cannot_write("The database could not apply the change.");
    };
    match failure.code {
        Sq::OperationInterrupted => took_too_long(),
        Sq::DatabaseBusy | Sq::DatabaseLocked => cannot_write(LOCKED),
        Sq::ConstraintViolation => cannot_write(match failure.extended_code.get() {
            rusqlite::ffi::SQLITE_CONSTRAINT_CHECK => {
                "A new value breaks a rule of the table (CHECK)."
            }
            rusqlite::ffi::SQLITE_CONSTRAINT_NOTNULL => {
                "A new value is missing where the table needs one (NOT NULL)."
            }
            rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
            | rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY => {
                "A new value is already used by another row (UNIQUE)."
            }
            rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY => {
                "A new value refers to a row that does not exist (FOREIGN KEY)."
            }
            rusqlite::ffi::SQLITE_CONSTRAINT_DATATYPE => {
                "A new value is not of the type the column takes."
            }
            _ => "A new value breaks a rule of the table.",
        }),
        Sq::ReadOnly | Sq::PermissionDenied => cannot_write("The database file cannot be written."),
        Sq::DiskFull => cannot_write("The disk is full."),
        Sq::AuthorizationForStatementDenied => {
            cannot_write("The change would reach further than what was reviewed.")
        }
        _ => cannot_write(fixed_message(message.as_deref())),
    }
}
