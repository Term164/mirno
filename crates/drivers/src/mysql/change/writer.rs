//! Writes one approved change set with the account for changes.
//!
//! The connection exists for this one change. Its transaction is the only one in this driver that
//! may write. It locks the table against alterations and the rows against other writers, and it
//! ends with the connection unless it was told to commit.

use super::{
    column::bound,
    rows::{RowReader, refers},
    shape::{Chosen, Shape},
};
use crate::{
    ChangeSet, ChangeWriter, ChangedRow, CommitOutcome, Credentials, DriverError, NotApplied,
    RowNow, RowState, ServerEndpoint, ServerIdentity, StoredValue, WriteLimits, WriteRights,
    change::common::{
        Added, Commit, Confirmed, RowLock, as_added, cannot_write, ended_early, not_as_reviewed,
        took_too_long, unfit_account, wrong_database,
    },
    limits,
    messages::change as say,
    mysql::{
        account, check_database, engine,
        errors::{Phase, is_missing_object, is_refused_right, is_rolled_back, map, write_error},
        locks::judge_write_locks,
        names::Names,
        open as dial,
        rows::{ask, opt_text, opt_uint, text},
    },
    net::LocalRoute,
};
use async_trait::async_trait;
use mirno_contracts::{ChangeAction, ErrorCode};
use mysql_async::{Conn, Error, Params, Row, prelude::Queryable};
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
    rights: WriteRights,
) -> Result<(Link, account::Server), DriverError> {
    crate::net::check(server)?;
    check_database(&server.database)?;
    let (mut conn, route) = dial(server, credentials).await?;
    let asked = Duration::from_millis(limits::CONNECT_TIMEOUT_MS);
    let facts = timeout(asked, questions(&mut conn, server, expected, rights))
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
    rights: WriteRights,
) -> Result<account::Server, DriverError> {
    let facts = account::inspect(conn, &server.database).await?;
    if facts.fingerprint() != expected.fingerprint {
        return Err(wrong_database());
    }
    let failed = |error: Error| map(&error, Phase::Connect);
    if let Some(reason) = account::cannot_change(conn, &facts.version).await {
        return Err(DriverError::new(ErrorCode::CapabilityDisabled, reason));
    }
    let violation = account::writer_violation(conn, rights)
        .await
        .map_err(failed)?;
    if let Some(violation) = violation {
        return Err(unfit_account(violation.reason(), rights));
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
    rights: WriteRights,
) -> Result<(), DriverError> {
    let (link, _) = admit(server, credentials, expected, rights).await?;
    let grace = Duration::from_millis(limits::SERVER_STOP_GRACE_MS);
    let _ = timeout(grace, link.conn.disconnect()).await;
    Ok(())
}

pub(crate) async fn open(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    rights: WriteRights,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    let (link, facts) = admit(server, credentials, expected, rights).await?;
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
    async fn apply(&mut self) -> Result<ChangeSet, NotApplied> {
        if self.applied {
            return Err(ended_early().into());
        }
        let mut link = self.link.take().ok_or_else(ended_early)?;
        let grace = Duration::from_millis(limits::SERVER_STOP_GRACE_MS);
        let written = timeout(self.limits.write + grace, self.write(&mut link.conn)).await;
        match written {
            Ok(Ok(made)) => {
                self.link = Some(link);
                self.applied = true;
                Ok(made)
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
    /// A right that is missing to add or delete rows is named, because an account made for updates
    /// alone is a good one elsewhere.
    fn failed(&self, error: &Error) -> NotApplied {
        NotApplied::Failed(
            if is_refused_right(error) && self.set.action != ChangeAction::Update {
                DriverError::new(ErrorCode::PermissionDenied, say::ACCOUNT_ONLY_UPDATES)
            } else {
                write_error(error)
            },
        )
    }

    async fn write(&self, conn: &mut Conn) -> Result<ChangeSet, NotApplied> {
        let set = &self.set;
        let engine = |error: Error| self.failed(&error);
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
        // this comparison and the change. Rows that get their keys from the server are not there.
        if !set.gives_keys() {
            let before = reader.compare(conn, set).await.map_err(engine)?;
            if before.iter().any(|row| row.state != RowState::Before) {
                return Err(NotApplied::Conflict(before));
            }
        }
        let keys = self.write_rows(conn, &shape, &sql).await?;
        if set.action == ChangeAction::Insert {
            return self.read_added(conn, &reader, keys).await;
        }
        let after: Vec<RowNow> = reader.compare(conn, set).await.map_err(engine)?;
        if after.iter().any(|row| row.state != RowState::After) {
            return Err(not_as_reviewed().into());
        }
        Ok(set.clone())
    }

    /// Reads the rows that were added and puts them where the reviewed ones stood.
    async fn read_added(
        &self,
        conn: &mut Conn,
        reader: &RowReader<'_>,
        keys: Vec<Vec<StoredValue>>,
    ) -> Result<ChangeSet, NotApplied> {
        // A value is kept whole here, however long the server made it.
        let reader = RowReader {
            bytes_max: engine::MAX_ROW_PACKET,
            ..*reader
        };
        let wanted: Vec<&[StoredValue]> = keys.iter().map(Vec::as_slice).collect();
        let found = reader
            .standing(conn, &wanted)
            .await
            .map_err(|error| self.failed(&error))?;
        let mut added = Vec::with_capacity(keys.len());
        for (key, row) in keys.into_iter().zip(found) {
            let row = row.ok_or_else(not_as_reviewed)?;
            added.push(Added {
                key,
                values: row.before.map_err(|unfit| cannot_write(unfit.0))?,
                print: row.marks.print(),
            });
        }
        Ok(as_added(&self.set, added, reader.shape.insert_row(&[]))?)
    }

    /// Opens the transaction. Every setting that decides what is written, checked or undone is
    /// explicit, whatever the server's own defaults are.
    async fn begin(&self, conn: &mut Conn) -> Result<(), DriverError> {
        let failed = |error: Error| write_error(&error);
        let lock = self.limits.lock.as_secs().max(1);
        // The way back is kept between the last statement and the commit.
        let idle = (self.limits.write + self.limits.commit).as_secs()
            + limits::IDLE_TRANSACTION_GRACE_MS / 1000;
        // A row that is put back can have the number 0, which would otherwise mean the next one.
        let zero = if self.set.action == ChangeAction::Insert {
            format!(
                "; SET SESSION sql_mode = '{},NO_AUTO_VALUE_ON_ZERO'",
                engine::SQL_MODE
            )
        } else {
            String::new()
        };
        let settings = format!(
            "{}{zero}; SET SESSION completion_type = 'NO_CHAIN', transaction_isolation = 'REPEATABLE-READ', \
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

    /// Takes the locks of the change without running it, and reads what it would reach. Until the
    /// transaction ends nobody can alter the table or give it a trigger or another foreign key.
    async fn hold_table(&self, conn: &mut Conn) -> Result<Shape, NotApplied> {
        let engine = |error: Error| self.failed(&error);
        let failed = || NotApplied::Failed(cannot_write("The server did not report its locks."));
        let first = self.set.rows.first().ok_or_else(ended_early)?;
        let first = self.values_of(first);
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
        let chosen = shape.columns_of(set).ok_or_else(changed)?;
        let built = match set.action {
            ChangeAction::Update => shape.update_row(&chosen),
            ChangeAction::Insert => shape.insert_row(&set.filled_in),
            ChangeAction::Delete => shape.delete_row(),
        };
        let sql = Confirmed::of(set.sql.as_str(), &set.sql, &built)?;
        Ok((chosen, sql))
    }

    fn values_of(&self, row: &ChangedRow) -> Params {
        Params::Positional(self.set.parameters(row).into_iter().map(bound).collect())
    }

    /// Changes each row and gives the keys of those that were added. The server counts every row
    /// that it writes for this session, those of a trigger included, so one that is not in the set
    /// is noticed. Rows are deleted the other way round than they are added, so one goes after
    /// those that refer to it.
    async fn write_rows(
        &self,
        conn: &mut Conn,
        shape: &Shape,
        sql: &Confirmed<&str>,
    ) -> Result<Vec<Vec<StoredValue>>, NotApplied> {
        let engine = |error: Error| self.failed(&error);
        let set = &self.set;
        let deletes = set.action == ChangeAction::Delete;
        let referrers = if deletes {
            shape.referrers()
        } else {
            Vec::new()
        };
        let mut rows: Vec<&ChangedRow> = set.rows.iter().collect();
        if deletes {
            rows.reverse();
        }
        let mut keys = Vec::new();
        let before = account::read_written(conn).await.map_err(engine)?;
        let statement = conn.prep(*sql.get()).await.map_err(engine)?;
        for row in rows {
            for referrer in &referrers {
                let asked = refers(conn, referrer, row, RowLock::Held).await;
                if asked.map_err(engine)? {
                    return Err(cannot_write(say::rows_refer(&referrer.table)).into());
                }
            }
            let written = conn.exec_drop(&statement, self.values_of(row)).await;
            written.map_err(engine)?;
            if conn.affected_rows() != 1 {
                return Err(not_as_reviewed().into());
            }
            if set.action == ChangeAction::Insert {
                keys.push(shape.key_with(&set.filled_in, &row.key, conn.last_insert_id())?);
            }
        }
        conn.close(statement).await.map_err(engine)?;
        let after = account::read_written(conn).await.map_err(engine)?;
        let count = set.rows.len() as u64;
        let expected = before.map(|mut written| {
            *match set.action {
                ChangeAction::Update => &mut written.updated,
                ChangeAction::Insert => &mut written.inserted,
                ChangeAction::Delete => &mut written.deleted,
            } += count;
            written
        });
        if expected.is_none() || after != expected {
            return Err(cannot_write(
                "The table has a trigger that writes other rows. That could not be reviewed, so the change was undone.",
            )
            .into());
        }
        Ok(keys)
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
