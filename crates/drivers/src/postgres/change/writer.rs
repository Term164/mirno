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
    resolve::refers,
    rows::{RowReader, bound, references, stored},
    shape::{Chosen, Shape},
};
use crate::{
    ChangeSet, ChangeWriter, CommitOutcome, Credentials, DriverError, NotApplied, ServerEndpoint,
    ServerIdentity, StoredValue, WriteLimits, WriteRights,
    change::{
        common::{
            Confirmed, RowLock, cannot_write, not_as_reviewed, took_too_long, unfit_account,
            wrong_database,
        },
        server_writer::{Server, ServerWriter},
        table::{Table, all_after, all_before, as_added},
    },
    messages::change as say,
};
use async_trait::async_trait;
use futures_util::future::try_join_all;
use mirno_contracts::{ChangeAction, ErrorCode};
use std::{sync::Arc, time::Duration};
use tokio_postgres::{
    Client, Statement,
    error::{Severity, SqlState},
};

const BEGIN: &str = "BEGIN ISOLATION LEVEL READ COMMITTED READ WRITE";

/// Makes the server report a commit only once it is on the disk, whatever the account's own
/// setting is, and says whether foreign keys are checked for this session.
const DURABLE: &str = "SELECT CASE WHEN pg_catalog.current_setting('synchronous_commit') = 'off' \
       THEN pg_catalog.set_config('synchronous_commit', 'on', true) END, \
     pg_catalog.current_setting('session_replication_role') = 'origin'";

struct PgWriter {
    dial: Arc<Dial>,
    schema: String,
    fingerprint: String,
    pid: i32,
    set: ChangeSet,
    limits: WriteLimits,
}

/// Signs in with the account for changes, on the database `expected` and no other.
async fn admit(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    rights: WriteRights,
) -> Result<SignedIn, DriverError> {
    let signed_in = sign_in(server, credentials).await?;
    if signed_in.identity.fingerprint != expected.fingerprint {
        return Err(wrong_database());
    }
    if let Some(reason) = signed_in.cannot_change() {
        return Err(DriverError::new(ErrorCode::CapabilityDisabled, reason));
    }
    account::verify_writer(&signed_in.link.client, signed_in.version, rights)
        .await
        .map_err(|refusal| unfit_account(&refusal.for_people(), rights))?;
    Ok(signed_in)
}

pub(crate) async fn check(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    rights: WriteRights,
) -> Result<(), DriverError> {
    admit(server, credentials, expected, rights)
        .await
        .map(|_| ())
}

pub(crate) async fn open(
    server: &ServerEndpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    rights: WriteRights,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    let signed_in = admit(server, credentials, expected, rights).await?;
    let writer = PgWriter {
        dial: signed_in.dial,
        schema: signed_in.schema,
        fingerprint: signed_in.identity.fingerprint,
        pid: signed_in.identity.pid,
        set,
        limits,
    };
    Ok(Box::new(ServerWriter::new(writer, signed_in.link, limits)))
}

#[async_trait]
impl Server for PgWriter {
    type Link = Link;

    async fn write(&self, link: &mut Link) -> Result<ChangeSet, NotApplied> {
        self.write_set(&link.client).await
    }

    async fn roll_back(link: &mut Link) {
        let _ = link.client.batch_execute("ROLLBACK").await;
    }

    async fn give_up(&self, link: Link) {
        let token = link.client.cancel_token();
        drop(link);
        self.dial.cancel(&token).await;
    }

    fn is_open(link: &Link) -> bool {
        !link.client.is_closed()
    }

    async fn commit(link: Link) -> CommitOutcome {
        ask_to_commit(&link.client).await
    }
}

/// What a statement that fitted the table gets once the table is another one: its schema, the table
/// or a column is gone, a column has another type or is computed now, or a view took its place.
const TABLE_CHANGED: &[&str] = &[
    "3F000", "42P01", "42703", "42704", "42804", "42809", "42846", "42883", "428C9",
];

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
    async fn write_set(&self, client: &Client) -> Result<ChangeSet, NotApplied> {
        let set = &self.set;
        let engine = |error: tokio_postgres::Error| self.failed(&error);
        self.begin(client).await?;
        // The server locks the table while it reads this statement. Until the transaction ends
        // nobody can alter the table or give it a trigger, a rule or another foreign key.
        let unconfirmed = client.prepare(&set.sql).await.map_err(|error| {
            match error.code().map(|code| code.code()) {
                Some(code) if TABLE_CHANGED.contains(&code) => NotApplied::TableChanged,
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
        let Some(chosen) = shape.columns_of(client, set).await.map_err(engine)? else {
            return Err(NotApplied::TableChanged);
        };
        let built = shape.write_row(set.action, &chosen, &set.filled_in);
        let sql = Confirmed::of(unconfirmed, &set.sql, &built)?;
        let reader = RowReader::new(
            client,
            &shape,
            &chosen,
            &set.compared_columns,
            self.limits.value_max_bytes,
            RowLock::Held,
        )
        .await
        .map_err(engine)?;
        // Waits for other writers and then reads what they left, so nobody can write between
        // this comparison and the change. Rows that get their keys from the server are not there.
        if !set.gives_keys() {
            let before = reader.compare(set).await.map_err(engine)?;
            all_before(before)?;
        }
        let keys = match set.action {
            ChangeAction::Update => {
                self.update(client, &sql).await?;
                Vec::new()
            }
            ChangeAction::Insert => self.add(client, &shape, &sql).await?,
            ChangeAction::Delete => {
                self.delete(client, &shape, &sql).await?;
                Vec::new()
            }
        };
        // A rule that the table checks at the end is checked now, while the change can still be
        // refused with a reason.
        client
            .batch_execute("SET CONSTRAINTS ALL IMMEDIATE")
            .await
            .map_err(engine)?;
        if set.action == ChangeAction::Insert {
            let added = read_added(client, &shape, &chosen, set, keys);
            return added.await;
        }
        let after = reader.compare(set).await.map_err(engine)?;
        all_after(&after)?;
        Ok(set.clone())
    }

    /// A right that is missing to add or delete rows is named, because an account made for updates
    /// alone is a good one elsewhere.
    fn failed(&self, error: &tokio_postgres::Error) -> NotApplied {
        let refused = error
            .code()
            .is_some_and(|code| *code == SqlState::INSUFFICIENT_PRIVILEGE);
        NotApplied::Failed(if refused && self.set.action != ChangeAction::Update {
            DriverError::new(ErrorCode::PermissionDenied, say::ACCOUNT_ONLY_UPDATES)
        } else if self.set.action == ChangeAction::Delete
            && error
                .code()
                .is_some_and(|code| *code == SqlState::FOREIGN_KEY_VIOLATION)
        {
            cannot_write(say::STILL_REFERRED_TO)
        } else {
            write_error(error)
        })
    }

    /// Adds each row and gives the keys they have.
    async fn add(
        &self,
        client: &Client,
        shape: &Shape,
        sql: &Confirmed<Statement>,
    ) -> Result<Vec<Vec<StoredValue>>, NotApplied> {
        let set = &self.set;
        let engine = |error: tokio_postgres::Error| self.failed(&error);
        // What the server fills in, such as the time of day, is what any other program would get.
        client
            .batch_execute("SET LOCAL TimeZone TO DEFAULT")
            .await
            .map_err(engine)?;
        let kinds = shape.key_kinds();
        let mut keys = Vec::with_capacity(set.rows.len());
        for row in &set.rows {
            let values: Vec<_> = set.parameters(row).into_iter().map(bound).collect();
            if !set.gives_keys() {
                let written = client.execute(sql.get(), &references(&values)).await;
                if written.map_err(engine)? != 1 {
                    return Err(not_as_reviewed().into());
                }
                keys.push(row.key.clone());
                continue;
            }
            let answered = client.query(sql.get(), &references(&values)).await;
            let answered = answered.map_err(engine)?;
            let [answer] = answered.as_slice() else {
                return Err(not_as_reviewed().into());
            };
            let mut key = Vec::with_capacity(kinds.len());
            for (at, &kind) in kinds.iter().enumerate() {
                let text: Option<String> = answer.try_get(at).map_err(engine)?;
                key.extend(stored(kind, text, usize::MAX));
            }
            keys.push(key);
        }
        client
            .batch_execute("SET LOCAL TimeZone = 'UTC'")
            .await
            .map_err(engine)?;
        Ok(keys)
    }

    /// Deletes each row by its key, the other way round than they are added, so a row goes after
    /// those that refer to it. The rows are locked, so nobody can add one that does.
    async fn delete(
        &self,
        client: &Client,
        shape: &Shape,
        sql: &Confirmed<Statement>,
    ) -> Result<(), NotApplied> {
        let engine = |error: tokio_postgres::Error| self.failed(&error);
        let referrers = shape
            .referrers(client)
            .await
            .map_err(engine)?
            .map_err(|unfit| NotApplied::Failed(cannot_write(unfit.0)))?;
        for row in self.set.rows.iter().rev() {
            for referrer in &referrers {
                if refers(client, referrer, row).await.map_err(engine)? {
                    return Err(cannot_write(say::rows_refer(&referrer.table)).into());
                }
            }
            let key: Vec<_> = row.key.iter().map(bound).collect();
            let written = client.execute(sql.get(), &references(&key)).await;
            if written.map_err(engine)? != 1 {
                return Err(not_as_reviewed().into());
            }
        }
        Ok(())
    }

    /// Updates each row by its key.
    async fn update(
        &self,
        client: &Client,
        update: &Confirmed<Statement>,
    ) -> Result<(), NotApplied> {
        let written = try_join_all(self.set.rows.iter().map(|row| {
            let values: Vec<_> = self.set.parameters(row).into_iter().map(bound).collect();
            async move { client.execute(update.get(), &references(&values)).await }
        }))
        .await
        .map_err(|error| NotApplied::Failed(write_error(&error)))?;
        if written.iter().any(|&rows| rows != 1) {
            return Err(not_as_reviewed().into());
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
                + Duration::from_millis(crate::limits::IDLE_TRANSACTION_GRACE_MS),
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

/// Reads the rows that were added and puts them where the reviewed ones stood.
async fn read_added(
    client: &Client,
    shape: &Shape,
    rest: &Chosen,
    set: &ChangeSet,
    keys: Vec<Vec<StoredValue>>,
) -> Result<ChangeSet, NotApplied> {
    let engine = |error: tokio_postgres::Error| NotApplied::Failed(write_error(&error));
    // A value is kept whole here, however long the server made it.
    let bytes_max = usize::try_from(limits::MAX_ROW_BYTES).unwrap_or(usize::MAX);
    let compared = &set.compared_columns;
    let reader = RowReader::new(client, shape, rest, compared, bytes_max, RowLock::Held)
        .await
        .map_err(engine)?;
    let found = reader
        .read(keys.iter().map(Vec::as_slice))
        .await
        .map_err(engine)?;
    let kinds = shape.chosen_kinds(rest);
    let found = found
        .into_iter()
        .map(|row| row.map(|row| row.standing(&kinds, bytes_max).into()))
        .collect();
    Ok(as_added(set, keys, found, shape.insert_row(&[]))?)
}

/// Never repeats the server's text, which can quote values.
fn write_error(error: &tokio_postgres::Error) -> DriverError {
    let Some(db) = error.as_db_error() else {
        return cannot_write(say::CONNECTION_LOST);
    };
    let code = db.code().code();
    tracing::info!(sqlstate = code, "the server refused a change");
    match code {
        "57014" => took_too_long(),
        "42501" => DriverError::new(ErrorCode::PermissionDenied, say::ACCOUNT_REFUSED),
        "23505" => cannot_write(say::BREAKS_UNIQUE),
        "23514" => cannot_write(say::BREAKS_CHECK),
        "23502" => cannot_write(say::BREAKS_NOT_NULL),
        "23503" => cannot_write(say::BREAKS_FOREIGN_KEY),
        "23P01" => cannot_write("A new value overlaps with another row (EXCLUDE)."),
        "55P03" => cannot_write(say::IN_USE),
        "40P01" | "40001" => cannot_write(say::CONFLICT),
        "25006" => cannot_write(say::READ_ONLY_NOW),
        "53100" => cannot_write(say::SERVER_DISK_FULL),
        _ if code.starts_with("22") => cannot_write(say::NOT_OF_TYPE),
        _ => cannot_write(say::not_applied_with(code)),
    }
}
