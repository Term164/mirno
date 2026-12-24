//! Writes one approved change set with the account for changes.
//!
//! The connection exists for this one change. Its transaction is the only one in this driver that
//! may write. It locks the table against alterations and the rows against other writers, and it
//! ends with the connection unless it was told to commit.

use super::{
    column::bound,
    rows::RowReader,
    shape::{Chosen, Shape},
};
use crate::{
    ChangeSet, ChangeWriter, CommitOutcome, Credentials, DriverError, NotApplied, RowNow, RowState,
    ServerEndpoint, ServerIdentity, WriteLimits,
    change::common::{
        Commit, Confirmed, RowLock, cannot_write, ended_early, not_as_reviewed, took_too_long,
        unfit_account, wrong_database,
    },
    limits,
    mysql::{
        account::{self, Written},
        check_database, engine,
        errors::{Phase, is_missing_object, is_rolled_back, map, write_error},
        locks::judge_write_locks,
        names::Names,
        open as dial,
        rows::{ask, opt_text, opt_uint, text},
    },
    net::LocalRoute,
};
use async_trait::async_trait;
use mirno_contracts::ErrorCode;
use mysql_async::{Conn, Error, Params, Row, Value, prelude::Queryable};
use std::time::Duration;
use tokio::time::timeout;

struct Link {
    conn: Conn,
    /// Keeps the way to the server open.
    _route: LocalRoute,
}

struct MysqlWriter {
    /// Taken away once the change failed or its commit was asked for.
    link: Option<Link>,
    server: ServerEndpoint,
    credentials: Credentials,
    uuid: String,
    database: String,
    names: Names,
    set: ChangeSet,
    limits: WriteLimits,
    /// Every row is as the set says, and the transaction is open.
    applied: bool,
    commit: Commit,
}

/// Signs in with the account for changes, on the database `expected` and no other.
async fn admit(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
) -> Result<(Link, account::Server), DriverError> {
    crate::net::check(server)?;
    check_database(&server.database)?;
    let (mut conn, route) = dial(server, credentials).await?;
    let asked = Duration::from_millis(limits::CONNECT_TIMEOUT_MS);
    let facts = timeout(asked, questions(&mut conn, server, expected))
        .await
        .map_err(|_| {
            DriverError::new(ErrorCode::ConnectionFailed, crate::messages::SERVER_SILENT)
        })??;
    Ok((
        Link {
            conn,
            _route: route,
        },
        facts,
    ))
}

async fn questions(
    conn: &mut Conn,
    server: &ServerEndpoint,
    expected: &ServerIdentity,
) -> Result<account::Server, DriverError> {
    let facts = account::inspect(conn, &server.database).await?;
    if facts.fingerprint() != expected.fingerprint {
        return Err(wrong_database());
    }
    let failed = |error: Error| map(&error, Phase::Connect);
    if let Some(reason) = account::cannot_change(conn, &facts.version).await {
        return Err(DriverError::new(ErrorCode::CapabilityDisabled, reason));
    }
    if let Some(violation) = account::writer_violation(conn).await.map_err(failed)? {
        return Err(unfit_account(violation.reason()));
    }
    let probe = format!("mirno_{}", uuid::Uuid::new_v4().simple());
    if !account::own_locks_are_listed(conn, &probe).await {
        return Err(DriverError::new(
            ErrorCode::CapabilityDisabled,
            "The server does not report the locks of this connection, so Mirno could not see whether a change reaches other tables.",
        ));
    }
    Ok(facts)
}

pub(crate) async fn check(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
) -> Result<(), DriverError> {
    let (link, _) = admit(server, credentials, expected).await?;
    let grace = Duration::from_millis(limits::SERVER_STOP_GRACE_MS);
    let _ = timeout(grace, link.conn.disconnect()).await;
    Ok(())
}

pub(crate) async fn open(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    let (link, facts) = admit(server, credentials, expected).await?;
    Ok(Box::new(MysqlWriter {
        link: Some(link),
        server: server.clone(),
        credentials: credentials.clone(),
        uuid: facts.uuid,
        database: facts.database,
        names: facts.names,
        set,
        limits,
        applied: false,
        commit: Commit::default(),
    }))
}

#[async_trait]
impl ChangeWriter for MysqlWriter {
    async fn apply(&mut self) -> Result<(), NotApplied> {
        if self.applied {
            return Err(ended_early().into());
        }
        let mut link = self.link.take().ok_or_else(ended_early)?;
        let grace = Duration::from_millis(limits::SERVER_STOP_GRACE_MS);
        let written = timeout(self.limits.write + grace, self.write(&mut link.conn)).await;
        match written {
            Ok(Ok(())) => {
                self.link = Some(link);
                self.applied = true;
                Ok(())
            }
            Ok(Err(why)) => {
                // The locks go at once. If this is not answered, they go with the connection.
                let _ = timeout(grace, link.conn.query_drop("ROLLBACK")).await;
                Err(why)
            }
            Err(_) => {
                let id = link.conn.id();
                drop(link);
                self.end_connection(id).await;
                Err(took_too_long().into())
            }
        }
    }

    async fn commit(&mut self) -> CommitOutcome {
        let link = match self.link.take() {
            // Nothing was sent, so the server undid the change when the connection ended.
            Some(link) if self.applied && !link.conn.is_disconnected() => link,
            _ => return CommitOutcome::NotCommitted(ended_early()),
        };
        let longest = self.limits.commit + Duration::from_millis(limits::LAST_ANSWER_MS);
        self.commit
            .ask(ask_to_commit(link), self.limits.commit, longest)
            .await
    }

    async fn last_answer(mut self: Box<Self>) -> CommitOutcome {
        self.commit.last_answer().await
    }
}

/// A few errors say that the server undid everything. Any other end says nothing about what is in
/// the database: the commit may have happened before the error or before the connection went away.
async fn ask_to_commit(mut link: Link) -> CommitOutcome {
    match link.conn.query_drop("COMMIT").await {
        Ok(()) => CommitOutcome::Committed,
        Err(error) if is_rolled_back(&error) => CommitOutcome::NotCommitted(write_error(&error)),
        Err(_) => CommitOutcome::Unknown,
    }
}

impl MysqlWriter {
    async fn write(&self, conn: &mut Conn) -> Result<(), NotApplied> {
        let set = &self.set;
        let engine = |error: Error| NotApplied::Failed(write_error(&error));
        self.begin(conn).await?;
        let shape = self.hold_table(conn).await?;
        let (chosen, sql) = self.still_fits(&shape)?;
        let reader = RowReader {
            shape: &shape,
            chosen: &chosen,
            compared: &set.compared_columns,
            bytes_max: limits::CONFLICT_VALUE_BYTES,
            lock: RowLock::Held,
        };
        // Waits for other writers and then reads what they left, so nobody can write between
        // this comparison and the update.
        let before = reader.compare(conn, set).await.map_err(engine)?;
        if before.iter().any(|row| row.state != RowState::Before) {
            return Err(NotApplied::Conflict(before));
        }
        self.update(conn, &sql).await?;
        let after: Vec<RowNow> = reader.compare(conn, set).await.map_err(engine)?;
        if after.iter().any(|row| row.state != RowState::After) {
            return Err(not_as_reviewed().into());
        }
        Ok(())
    }

    /// Opens the transaction. Every setting that decides what is written, checked or undone is
    /// explicit, whatever the server's own defaults are.
    async fn begin(&self, conn: &mut Conn) -> Result<(), DriverError> {
        let failed = |error: Error| write_error(&error);
        let lock = self.limits.lock.as_secs().max(1);
        // The way back is kept between the last statement and the commit.
        let idle = (self.limits.write + self.limits.commit).as_secs()
            + limits::IDLE_TRANSACTION_GRACE_MS / 1000;
        let settings = format!(
            "{}; SET SESSION completion_type = 'NO_CHAIN', transaction_isolation = 'REPEATABLE-READ', \
             foreign_key_checks = ON, unique_checks = ON, lock_wait_timeout = {lock}, \
             innodb_lock_wait_timeout = {lock}, wait_timeout = {idle}; \
             START TRANSACTION READ WRITE",
            engine::fixed_session_settings()
        );
        conn.query_drop(settings).await.map_err(failed)?;
        // Something between Mirno and the server can hand the statements of one connection to
        // several. The locks and the way back would then be on another one.
        let row: Option<Row> = conn
            .query_first("SELECT @@server_uuid, DATABASE(), CONNECTION_ID()")
            .await
            .map_err(failed)?;
        let same = row.is_some_and(|row| {
            text(&row, 0) == self.uuid
                && opt_text(&row, 1).is_some_and(|name| self.names.same(&name, &self.database))
                && opt_uint(&row, 2) == Some(u64::from(conn.id()))
        });
        if same { Ok(()) } else { Err(wrong_database()) }
    }

    /// Takes the locks of the update without running it, and reads what it would reach. Until the
    /// transaction ends nobody can alter the table or give it a trigger or another foreign key.
    async fn hold_table(&self, conn: &mut Conn) -> Result<Shape, NotApplied> {
        let engine = |error: Error| NotApplied::Failed(write_error(&error));
        let failed = || NotApplied::Failed(cannot_write("The server did not report its locks."));
        let first = self.values_of_rows().next().ok_or_else(ended_early)?;
        let lost = account::read_lock_loss(conn).await.map_err(engine)?;
        ask(conn, &format!("EXPLAIN {}", self.set.sql), first)
            .await
            .map_err(|error| {
                // Not for a missing right, which nobody finds by looking at the table.
                if is_missing_object(&error) {
                    NotApplied::TableChanged
                } else {
                    engine(error)
                }
            })?;
        let id = conn.id();
        let held = account::read_locks(conn, id).await.map_err(engine)?;
        let lost_since = account::read_lock_loss(conn).await.map_err(engine)?;
        if lost.is_none() || lost != lost_since {
            return Err(failed());
        }
        let shape = Shape::load(conn, &self.set.table, &self.database, self.names)
            .await
            .map_err(engine)?
            .map_err(|_| NotApplied::TableChanged)?
            .seen_whole("the account for changes")
            .map_err(|unfit| NotApplied::Failed(cannot_write(unfit.0)))?;
        judge_write_locks(&held, self.names, &shape.table, |table| {
            shape.is_related(table)
        })
        .map_err(|refusal| NotApplied::Failed(cannot_write(refusal.reason())))?;
        Ok(shape)
    }

    /// The table must be the one that was reviewed, as far as the review saw it.
    fn still_fits(&self, shape: &Shape) -> Result<(Chosen, Confirmed<&str>), NotApplied> {
        let set = &self.set;
        let changed = || NotApplied::TableChanged;
        if shape.definition(&set.compared_columns).as_ref() != Some(&set.definition) {
            return Err(changed());
        }
        let chosen = shape
            .changeable(&set.changed_columns)
            .map_err(|_| changed())?;
        let sql = Confirmed::of(set.sql.as_str(), &set.sql, &shape.update_row(&chosen))?;
        Ok((chosen, sql))
    }

    /// New values and then the key, for each row.
    fn values_of_rows(&self) -> impl Iterator<Item = Params> {
        self.set.rows.iter().map(|row| {
            let values: Vec<Value> = row.after.iter().chain(&row.key).map(bound).collect();
            Params::Positional(values)
        })
    }

    /// Updates each row by its key. The server counts every row that it writes for this session,
    /// those of a trigger included, so one that is not in the set is noticed.
    async fn update(&self, conn: &mut Conn, sql: &Confirmed<&str>) -> Result<(), NotApplied> {
        let engine = |error: Error| NotApplied::Failed(write_error(&error));
        let before = account::read_written(conn).await.map_err(engine)?;
        let statement = conn.prep(*sql.get()).await.map_err(engine)?;
        for values in self.values_of_rows() {
            conn.exec_drop(&statement, values).await.map_err(engine)?;
            if conn.affected_rows() != 1 {
                return Err(not_as_reviewed().into());
            }
        }
        conn.close(statement).await.map_err(engine)?;
        let after = account::read_written(conn).await.map_err(engine)?;
        let expected = before.map(|written| Written {
            updated: written.updated + self.set.rows.len() as u64,
            ..written
        });
        if expected.is_none() || after != expected {
            return Err(cannot_write(
                "The table has a trigger that writes other rows. That could not be reviewed, so the change was undone.",
            )
            .into());
        }
        Ok(())
    }

    /// Ends the connection `id` of this account over another one, because the first is busy.
    async fn end_connection(&self, id: u32) {
        let work = async {
            let Ok((mut conn, _route)) = dial(&self.server, &self.credentials).await else {
                return;
            };
            // The number means another connection on another server.
            if account::server_uuid(&mut conn)
                .await
                .is_ok_and(|uuid| uuid == self.uuid)
            {
                let _ = conn.query_drop(format!("KILL CONNECTION {id}")).await;
            }
            let _ = conn.disconnect().await;
        };
        let _ = timeout(Duration::from_millis(limits::CHECK_TIMEOUT_MS), work).await;
    }
}
