//! Writes one approved change set with the account for changes.
//!
//! The connection exists for this one change. Its transaction is the only one in this driver that
//! may write. It locks the table against alterations and the rows against other writers, and it
//! ends with the connection unless it was told to commit.

use super::{
    super::{
        account, limits,
        link::Link,
        run::{Waits, answered_by, setup_sql},
        session::{SignedIn, mismatch, sign_in},
        transport::Dial,
    },
    rows::{RowReader, bound, references},
    shape::Shape,
};
use crate::{
    ChangeSet, ChangeWriter, CommitOutcome, Credentials, DriverError, NotApplied, RowState,
    ServerEndpoint, ServerIdentity, WriteLimits,
};
use async_trait::async_trait;
use futures_util::future::try_join_all;
use mirno_contracts::ErrorCode;
use std::{sync::Arc, time::Duration};
use tokio::{sync::oneshot, time::timeout};
use tokio_postgres::{Client, error::Severity};

const BEGIN: &str = "BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE";

/// Makes the server report a commit only once it is on the disk, whatever the account's own
/// setting is, and says whether foreign keys are checked for this session.
const DURABLE: &str = "SELECT CASE WHEN pg_catalog.current_setting('synchronous_commit') = 'off' \
       THEN pg_catalog.set_config('synchronous_commit', 'on', true) END, \
     pg_catalog.current_setting('session_replication_role') = 'origin'";

struct PgWriter {
    /// Taken away once the change failed or its commit was asked for.
    link: Option<Link>,
    dial: Arc<Dial>,
    schema: String,
    fingerprint: String,
    pid: i32,
    set: ChangeSet,
    limits: WriteLimits,
    /// Every row is as the set says, and the transaction is open.
    applied: bool,
    /// Set once a commit was asked for.
    answer: Option<oneshot::Receiver<CommitOutcome>>,
}

fn cannot_write(message: impl Into<String>) -> DriverError {
    DriverError::new(ErrorCode::DatabaseError, message)
}

fn stopped() -> DriverError {
    DriverError::new(
        ErrorCode::Internal,
        "The writing connection ended before it was asked to commit.",
    )
}

fn took_too_long() -> DriverError {
    DriverError::new(ErrorCode::TimedOut, "The change took too long.")
}

fn unexpected() -> DriverError {
    cannot_write("The database did not store exactly what was reviewed, so the change was undone.")
}

/// Signs in with the account for changes, on the database `expected` and no other.
async fn admit(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
) -> Result<SignedIn, DriverError> {
    let signed_in = sign_in(server, credentials).await?;
    if signed_in.identity.fingerprint != expected.fingerprint {
        return Err(DriverError::new(
            ErrorCode::IdentityMismatch,
            "The account for changes reaches another database than the one that is read.",
        ));
    }
    let unfit = |reason: String| DriverError::new(ErrorCode::CapabilityDisabled, reason);
    if let Some(reason) = signed_in.cannot_change() {
        return Err(unfit(reason.to_owned()));
    }
    account::verify_writer(&signed_in.link.client, signed_in.version)
        .await
        .map_err(|reason| {
            unfit(format!(
                "{reason} Changes need an account that can only read and update rows."
            ))
        })?;
    Ok(signed_in)
}

pub(crate) async fn check(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
) -> Result<(), DriverError> {
    admit(server, credentials, expected).await.map(|_| ())
}

pub(crate) async fn open(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    let signed_in = admit(server, credentials, expected).await?;
    Ok(Box::new(PgWriter {
        link: Some(signed_in.link),
        dial: signed_in.dial,
        schema: signed_in.schema,
        fingerprint: signed_in.identity.fingerprint,
        pid: signed_in.identity.pid,
        set,
        limits,
        applied: false,
        answer: None,
    }))
}

#[async_trait]
impl ChangeWriter for PgWriter {
    async fn apply(&mut self) -> Result<(), NotApplied> {
        if self.applied {
            return Err(stopped().into());
        }
        let link = self.link.take().ok_or_else(stopped)?;
        let limit = self.limits.write + Duration::from_millis(crate::limits::SERVER_STOP_GRACE_MS);
        match timeout(limit, self.write(&link.client)).await {
            Ok(Ok(())) => {
                self.link = Some(link);
                self.applied = true;
                Ok(())
            }
            Ok(Err(why)) => {
                // The locks go at once. If this is not answered, they go with the connection.
                let cleanup = Duration::from_millis(limits::CLEANUP_TIMEOUT_MS);
                let _ = timeout(cleanup, link.client.batch_execute("ROLLBACK")).await;
                Err(why)
            }
            Err(_) => {
                let token = link.client.cancel_token();
                drop(link);
                self.dial.cancel(&token).await;
                Err(took_too_long().into())
            }
        }
    }

    async fn commit(&mut self) -> CommitOutcome {
        let link = match self.link.take() {
            // Nothing was sent, so the server undid the change when the connection ended.
            Some(link) if self.applied && !link.client.is_closed() => link,
            _ => return CommitOutcome::NotCommitted(stopped()),
        };
        let (reply, answer) = oneshot::channel();
        let longest = self.limits.commit + Duration::from_millis(limits::LAST_ANSWER_MS);
        // Apart from this call, so that the connection stays open when the answer is late.
        tokio::spawn(async move {
            let outcome = timeout(longest, ask_to_commit(&link.client)).await;
            let _ = reply.send(outcome.unwrap_or(CommitOutcome::Unknown));
        });
        let answer = self.answer.insert(answer);
        match timeout(self.limits.commit, answer).await {
            Ok(answered) => answered.unwrap_or(CommitOutcome::Unknown),
            Err(_) => CommitOutcome::Unanswered,
        }
    }

    async fn last_answer(mut self: Box<Self>) -> CommitOutcome {
        match self.answer.take() {
            Some(answer) => answer.await.unwrap_or(CommitOutcome::Unknown),
            None => CommitOutcome::NotCommitted(stopped()),
        }
    }
}

/// The server undoes everything when it reports a plain error. Any other end says nothing about
/// what is in the database: the commit may have happened before the connection went away.
async fn ask_to_commit(client: &Client) -> CommitOutcome {
    let Err(error) = client.batch_execute("COMMIT").await else {
        return CommitOutcome::Committed;
    };
    match error.as_db_error() {
        Some(db) if db.parsed_severity() == Some(Severity::Error) => {
            CommitOutcome::NotCommitted(write_error(&error))
        }
        _ => CommitOutcome::Unknown,
    }
}

impl PgWriter {
    async fn write(&self, client: &Client) -> Result<(), NotApplied> {
        let set = &self.set;
        let engine = |error: tokio_postgres::Error| NotApplied::Failed(write_error(&error));
        self.begin(client).await?;
        // The server locks the table while it reads this statement. Until the transaction ends
        // nobody can alter the table or give it a trigger, a rule or another foreign key.
        let update = client.prepare(&set.sql).await.map_err(|error| {
            match error.code().map(|code| code.code()) {
                // Not for a missing right, which nobody finds by looking at the table.
                Some(code) if code.starts_with("42") && code != "42501" => NotApplied::TableChanged,
                _ => engine(error),
            }
        })?;
        let Ok(shape) = Shape::load(client, &set.table, &self.schema)
            .await
            .map_err(engine)?
        else {
            return Err(NotApplied::TableChanged);
        };
        if shape.definition != set.definition {
            return Err(NotApplied::TableChanged);
        }
        let Ok(chosen) = shape
            .changeable(client, &set.changed_columns)
            .await
            .map_err(engine)?
        else {
            return Err(NotApplied::TableChanged);
        };
        if shape.update_row(&chosen) != set.sql {
            return Err(NotApplied::TableChanged);
        }
        let reader = RowReader::new(
            client,
            &shape,
            &chosen,
            &set.compared_columns,
            limits::CONFLICT_VALUE_BYTES,
            true,
        )
        .await
        .map_err(engine)?;
        // Waits for other writers and then reads what they left, so nobody can write between
        // this comparison and the update.
        let before = reader.compare(set).await.map_err(engine)?;
        if before.iter().any(|row| row.state != RowState::Before) {
            return Err(NotApplied::Conflict(before));
        }
        let written = try_join_all(set.rows.iter().map(|row| {
            let values: Vec<_> = row.after.iter().chain(&row.key).map(bound).collect();
            let update = &update;
            async move { client.execute(update, &references(&values)).await }
        }))
        .await
        .map_err(engine)?;
        if written.iter().any(|&rows| rows != 1) {
            return Err(unexpected().into());
        }
        // A rule that the table checks at the end is checked now, while the change can still be
        // refused with a reason.
        client
            .batch_execute("SET CONSTRAINTS ALL IMMEDIATE")
            .await
            .map_err(engine)?;
        let after = reader.compare(set).await.map_err(engine)?;
        if after.iter().any(|row| row.state != RowState::After) {
            return Err(unexpected().into());
        }
        Ok(())
    }

    /// Opens the transaction with the settings of every other one, but for writing.
    async fn begin(&self, client: &Client) -> Result<(), DriverError> {
        let engine = |error: tokio_postgres::Error| write_error(&error);
        client.batch_execute(BEGIN).await.map_err(engine)?;
        let waits = Waits {
            statement: self.limits.write,
            lock: self.limits.lock,
            // The way back is kept between the last statement and the commit.
            idle: self.limits.write
                + self.limits.commit
                + Duration::from_millis(limits::IDLE_TRANSACTION_GRACE_MS),
        };
        let answered = client
            .simple_query(&setup_sql(&self.schema, waits))
            .await
            .map_err(engine)?;
        if answered_by(&answered) != Some((self.fingerprint.as_str(), self.pid)) {
            return Err(mismatch());
        }
        let row = client.query_one(DURABLE, &[]).await.map_err(engine)?;
        if !row.try_get::<_, bool>(1).unwrap_or(false) {
            return Err(cannot_write(
                "The server does not check foreign keys for this account, so it was not used.",
            ));
        }
        Ok(())
    }
}

/// Never repeats the server's text, which can quote values.
fn write_error(error: &tokio_postgres::Error) -> DriverError {
    let Some(db) = error.as_db_error() else {
        return cannot_write(
            "The connection to the server was lost before the change was finished. It was undone.",
        );
    };
    let code = db.code().code();
    match code {
        "57014" => took_too_long(),
        "42501" => DriverError::new(
            ErrorCode::PermissionDenied,
            "The account for changes is not allowed to read or change that.",
        ),
        "23505" => cannot_write("A new value is already used by another row (UNIQUE)."),
        "23514" => cannot_write("A new value breaks a rule of the table (CHECK)."),
        "23502" => cannot_write("A new value is missing where the table needs one (NOT NULL)."),
        "23503" => cannot_write("A new value refers to a row that does not exist (FOREIGN KEY)."),
        "23P01" => cannot_write("A new value overlaps with another row (EXCLUDE)."),
        "55P03" => cannot_write("Another session is using these rows or this table. Try again."),
        "40P01" | "40001" => {
            cannot_write("The server stopped the change because of a conflict. Try again.")
        }
        "25006" => cannot_write("The server only allows reading right now."),
        "53100" => cannot_write("The server ran out of disk space."),
        _ if code.starts_with("22") => {
            cannot_write("A new value is not of the type the column takes.")
        }
        _ => cannot_write(format!(
            "The database could not apply the change. Code {code}."
        )),
    }
}
