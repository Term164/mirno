//! Running one statement, one explain or one catalog read inside a read-only transaction.
//!
//! Every function here opens its own `BEGIN READ ONLY`, sets the session's rules with `SET LOCAL`,
//! checks the server's identity, and leaves the transaction to be rolled back by the caller's
//! reset. Nothing here commits.

use super::{
    catalog, error,
    error::unexpected,
    explain,
    inspect::{self, Failure},
    limits,
    link::Sup,
    objects,
    params::{self, Raw, RawParam},
    session::mismatch,
    value::{self, Decoded},
};
use crate::batching::{Batcher, result_column};
use crate::{DriverError, DriverEvent, Plan, QueryStats, ReadQuery, ReadScope, RowBatch};
use mirno_contracts::{
    CatalogTable, Cell, DatabaseObjects, DefinedObject, ErrorCode, QueryParam, ResultColumn,
    TruncationReason,
};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::time::Instant;
use tokio_postgres::{
    Client, IsolationLevel, Row, SimpleQueryMessage, Statement, Transaction,
    types::{ToSql, Type},
};

/// The server's identity as one text (see [`crate::fingerprint`]), the backend's process id and the
/// database name. Only functions are called, so the transaction takes no lock on a catalog.
pub(crate) const IDENTITY_SQL: &str = "SELECT 'postgres:' OPERATOR(pg_catalog.||) s.system_identifier::text OPERATOR(pg_catalog.||) ':' \
     OPERATOR(pg_catalog.||) a.datid::int8::text OPERATOR(pg_catalog.||) ':' \
     OPERATOR(pg_catalog.||) CASE WHEN pg_catalog.pg_is_in_recovery() THEN 'standby' ELSE 'primary' END, \
     pg_catalog.pg_backend_pid(), pg_catalog.current_database()::text \
     FROM pg_catalog.pg_control_system() s, pg_catalog.pg_stat_get_activity(pg_catalog.pg_backend_pid()) a";

/// A name as an identifier.
pub(super) fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// How long the server waits before it ends a statement, a wait for a lock and an idle transaction.
#[derive(Clone, Copy)]
pub(super) struct Waits {
    pub statement: Duration,
    pub lock: Duration,
    pub idle: Duration,
}

impl Waits {
    fn of_read(timeout: Duration) -> Self {
        Self {
            statement: timeout,
            lock: timeout.min(Duration::from_millis(limits::LOCK_TIMEOUT_MS)),
            idle: timeout + Duration::from_millis(crate::limits::IDLE_TRANSACTION_GRACE_MS),
        }
    }
}

/// The backend that answered [`setup_sql`], as its fingerprint and process id.
pub(super) fn answered_by(messages: &[SimpleQueryMessage]) -> Option<(&str, i32)> {
    messages.iter().find_map(|message| match message {
        SimpleQueryMessage::Row(row) => Some((row.get(0)?, row.get(1)?.parse().ok()?)),
        _ => None,
    })
}

/// The settings every transaction starts with. Set inside the transaction, so nothing a pooler
/// or an earlier statement left behind applies.
pub(super) fn setup_sql(schema: &str, waits: Waits) -> String {
    let millis = |wait: Duration| wait.as_millis().max(1);
    let (statement, lock, idle) = (
        millis(waits.statement),
        millis(waits.lock),
        millis(waits.idle),
    );
    format!(
        "SET LOCAL search_path = pg_catalog, {}, pg_temp; \
         SET LOCAL standard_conforming_strings = on; \
         SET LOCAL statement_timeout = {statement}; \
         SET LOCAL lock_timeout = {lock}; \
         SET LOCAL idle_in_transaction_session_timeout = {idle}; \
         SET LOCAL TimeZone = 'UTC'; \
         SET LOCAL row_security = on; \
         SET LOCAL DateStyle = 'ISO, YMD'; \
         SET LOCAL IntervalStyle = 'iso_8601'; \
         SET LOCAL bytea_output = 'hex'; \
         SET LOCAL lc_monetary = 'C'; \
         SET LOCAL extra_float_digits = 1; \
         {IDENTITY_SQL}",
        quote_ident(schema)
    )
}

/// Everything one operation needs besides the connection it runs on.
pub(super) struct Env<'a> {
    pub sup: Sup<'a>,
    pub inspector: Option<&'a Client>,
    pub inspector_failed: &'a AtomicBool,
    pub pid: i32,
    pub schema: &'a str,
    pub expected: &'a str,
    pub scope: &'a ReadScope,
    pub enforce: bool,
    pub timeout: Duration,
}

enum Check {
    Refused {
        error: DriverError,
        only_catalogs: bool,
    },
    Broken(DriverError),
}

impl Check {
    fn into_error(self) -> DriverError {
        match self {
            Self::Refused { error, .. } | Self::Broken(error) => error,
        }
    }
}

/// What the statements of a read-only transaction see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Reads {
    /// What was committed when each statement started.
    Latest,
    /// What was committed when the first statement started, for all of them.
    Snapshot,
}

impl Env<'_> {
    /// Starts the read-only transaction and applies the session rules.
    pub(super) async fn open<'c>(
        &self,
        client: &'c mut Client,
        reads: Reads,
    ) -> Result<Transaction<'c>, DriverError> {
        let mut builder = client.build_transaction().read_only(true);
        if reads == Reads::Snapshot {
            builder = builder.isolation_level(IsolationLevel::RepeatableRead);
        }
        let tx = self.sup.run(builder.start()).await?;
        let messages = self
            .sup
            .run(tx.simple_query(&setup_sql(self.schema, Waits::of_read(self.timeout))))
            .await?;
        // The lock list is read for `self.pid`, so the backend that runs this transaction must be
        // that one. Behind a pooler, or after a reconnect, it may not be.
        if answered_by(&messages) != Some((self.expected, self.pid)) {
            return Err(mismatch());
        }
        Ok(tx)
    }

    /// As [`Self::check`], for a caller that does not try again.
    pub(super) async fn confirm_scope(&self) -> Result<(), DriverError> {
        self.check().await.map_err(Check::into_error)
    }

    /// Compares what the statement has locked with the scope.
    async fn check(&self) -> Result<(), Check> {
        if !self.enforce {
            return Ok(());
        }
        let Some(client) = self.inspector else {
            return Err(Check::Broken(DriverError::new(
                ErrorCode::DatabaseError,
                "Mirno could not read which tables the statement uses, so it was not run.",
            )));
        };
        let outcome = self
            .sup
            .run(async { Ok::<_, DriverError>(inspect::check(client, self.pid, self.scope).await) })
            .await
            .map_err(Check::Broken)?;
        match outcome {
            Ok(()) => Ok(()),
            Err(Failure::Refused {
                error,
                only_catalogs,
            }) => Err(Check::Refused {
                error,
                only_catalogs,
            }),
            Err(Failure::Unavailable(error)) => {
                self.inspector_failed.store(true, Ordering::SeqCst);
                Err(Check::Broken(error))
            }
        }
    }
}

/// True when the statement uses a type the driver library has to look up in the catalogs, which
/// takes locks of its own on the first try.
fn needs_type_lookup(statement: &Statement) -> bool {
    statement
        .columns()
        .iter()
        .map(|c| c.type_())
        .chain(statement.params())
        .any(|ty| Type::from_oid(ty.oid()).is_none())
}

/// Prepares `sql` and runs the checks that need only the statement itself.
async fn prepare(env: &Env<'_>, tx: &Transaction<'_>, sql: &str) -> Result<Statement, DriverError> {
    let statement = env.sup.run(tx.prepare(sql)).await?;
    if statement.columns().is_empty() {
        return Err(crate::messages::only_row_reads());
    }
    if let Some(column) = statement
        .columns()
        .iter()
        .find(|c| value::has_no_binary_form(c.type_()))
    {
        return Err(DriverError::new(
            ErrorCode::DatabaseError,
            format!(
                "Column {} has a type the server cannot send in a readable form. Cast it to text.",
                error::label(column.name())
            ),
        ));
    }
    Ok(statement)
}

/// Opens the transaction, prepares `sql`, binds the values and compares what the statement
/// locked with the scope. Only then is `work` handed the transaction, the statement and the
/// bound values.
///
/// The driver library looks a type up in the catalogs the first time it meets it, and takes locks
/// of its own doing so. When only catalogs were refused and the statement uses such a type, the
/// types are cached by now and the whole sequence is tried once more without that noise.
///
/// With [`Reads::Snapshot`], everything `work` reads later comes from the state the statement saw.
pub(super) async fn checked<T>(
    env: &Env<'_>,
    client: &mut Client,
    reads: Reads,
    sql: &str,
    given: &[QueryParam],
    work: impl AsyncFnOnce(&Transaction<'_>, &Statement, &[params::TextParam]) -> Result<T, DriverError>,
) -> Result<T, DriverError> {
    for attempt in 0..2 {
        let tx = env.open(client, reads).await?;
        let statement = prepare(env, &tx, sql).await?;
        let bound = params::bind(statement.params().len(), given)?;
        match env.check().await {
            Ok(()) => return work(&tx, &statement, &bound).await,
            Err(Check::Refused {
                only_catalogs: true,
                ..
            }) if attempt == 0 && needs_type_lookup(&statement) => {}
            Err(other) => return Err(other.into_error()),
        }
    }
    Err(unexpected())
}

pub(super) async fn query(
    env: &Env<'_>,
    client: &mut Client,
    query: &ReadQuery,
    started: Instant,
) -> Result<QueryStats, DriverError> {
    checked(
        env,
        client,
        Reads::Latest,
        &query.sql,
        &query.params,
        async |tx, statement, bound| stream(env, tx, statement, bound, query, started).await,
    )
    .await
}

/// Renders the values the driver cannot decode, by asking the server.
struct Fallback {
    statements: HashMap<u32, Statement>,
    used: usize,
}

impl Fallback {
    async fn render(
        &mut self,
        env: &Env<'_>,
        tx: &Transaction<'_>,
        ty: &Type,
        raw: &[u8],
    ) -> Result<Option<String>, DriverError> {
        if self.used >= limits::MAX_SERVER_TEXT_CELLS || raw.len() > limits::MAX_SERVER_TEXT_BYTES {
            return Ok(None);
        }
        self.used += 1;
        let statement = match self.statements.get(&ty.oid()) {
            Some(statement) => statement.clone(),
            None => {
                let statement = env
                    .sup
                    .run(tx.prepare_typed("SELECT ($1)::pg_catalog.text", std::slice::from_ref(ty)))
                    .await?;
                self.statements.insert(ty.oid(), statement.clone());
                statement
            }
        };
        let row = env
            .sup
            .run(tx.query_one(&statement, &[&RawParam(raw) as &(dyn ToSql + Sync)]))
            .await?;
        Ok(row.try_get::<_, String>(0).ok())
    }
}

/// What one fetched chunk came to.
struct Taken {
    /// The batches that are full.
    batches: Vec<RowBatch>,
    /// The size of the largest row as the server sent it.
    largest: usize,
    truncated: Option<TruncationReason>,
}

/// Decodes a fetched chunk and counts every row before the next one is decoded, so a chunk whose
/// rows grow when they are decoded stops at the byte limit.
async fn take(
    env: &Env<'_>,
    tx: &Transaction<'_>,
    fallback: &mut Fallback,
    batcher: &mut Batcher,
    rows: &[Row],
    types: &[Type],
    preview: usize,
) -> Result<Taken, DriverError> {
    let mut taken = Taken {
        batches: Vec::new(),
        largest: 0,
        truncated: None,
    };
    for row in rows {
        if batcher.row_limit_reached() {
            taken.truncated = Some(TruncationReason::RowLimit);
            break;
        }
        let mut cells = Vec::with_capacity(types.len());
        let mut size = 0;
        let mut rendered = Vec::new();
        for (index, ty) in types.iter().enumerate() {
            let Raw(raw) = row.try_get(index).map_err(|_| unexpected())?;
            size += raw.map_or(0, <[u8]>::len);
            let cell = match value::decode(ty, raw, preview) {
                Decoded::Cell(cell) => cell,
                Decoded::ServerText => match raw {
                    None => Cell::Null,
                    Some(bytes) => match fallback.render(env, tx, ty, bytes).await? {
                        Some(text) => {
                            let cell = value::server_text_cell(&text, preview);
                            rendered.push((index, text));
                            cell
                        }
                        None => Cell::Unsupported {
                            type_name: value::type_name(ty),
                        },
                    },
                },
            };
            cells.push(cell);
        }
        taken.largest = taken.largest.max(size);
        let weight: usize = cells.iter().map(Cell::weight).sum();
        let again = |index: usize, max| {
            if let Some((_, text)) = rendered.iter().find(|(at, _)| *at == index) {
                return Some(value::server_text_cell(text, max));
            }
            let Raw(raw) = row.try_get(index).ok()?;
            match value::decode(types.get(index)?, raw, max) {
                Decoded::Cell(cell) => Some(cell),
                Decoded::ServerText => None,
            }
        };
        match batcher.push(cells, weight, again) {
            Ok(Some(full)) => taken.batches.push(full),
            Ok(None) => {}
            Err(reason) => {
                taken.truncated = Some(reason);
                break;
            }
        }
    }
    Ok(taken)
}

fn set_timeout(remaining: Duration) -> String {
    format!(
        "SET LOCAL statement_timeout = {}",
        remaining.as_millis().max(1)
    )
}

async fn stream(
    env: &Env<'_>,
    tx: &Transaction<'_>,
    statement: &Statement,
    bound: &[params::TextParam],
    query: &ReadQuery,
    started: Instant,
) -> Result<QueryStats, DriverError> {
    let refs: Vec<&(dyn ToSql + Sync)> = bound.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
    let portal = env.sup.run(tx.bind(statement, &refs)).await?;
    env.confirm_scope().await?;

    let types: Vec<Type> = statement
        .columns()
        .iter()
        .map(|c| c.type_().clone())
        .collect();
    let columns: Vec<ResultColumn> = statement
        .columns()
        .iter()
        .enumerate()
        .map(|(index, column)| {
            result_column(
                index,
                column.name().to_owned(),
                value::column_type(column.type_()),
                value::type_name(column.type_()),
            )
        })
        .collect();
    env.sup.deliver(DriverEvent::Columns(columns)).await?;

    let mut batcher = Batcher::new(query);
    let batch_rows = batcher.batch_rows();
    let mut chunk_rows = if types.iter().all(value::is_bounded) {
        batch_rows
    } else {
        batch_rows.min(limits::FIRST_FETCH_ROWS_UNBOUNDED as usize)
    };
    let mut fallback = Fallback {
        statements: HashMap::new(),
        used: 0,
    };
    let mut truncated = None;
    let mut exhausted = false;
    while !exhausted && truncated.is_none() {
        // One row more than allowed shows whether the limit cut anything off.
        let want = (chunk_rows as u64).min(batcher.rows_to_ask());
        let want = i32::try_from(want).unwrap_or(i32::MAX).max(1);
        let remaining = env.sup.deadline.saturating_duration_since(Instant::now());
        let timeout_sql = set_timeout(remaining);
        let rows = env
            .sup
            .run(async {
                tokio::try_join!(
                    tx.batch_execute(&timeout_sql),
                    tx.query_portal(&portal, want)
                )
                .map(|(_, rows)| rows)
            })
            .await?;
        exhausted = rows.len() < usize::try_from(want).unwrap_or(usize::MAX);
        let taken = take(
            env,
            tx,
            &mut fallback,
            &mut batcher,
            &rows,
            &types,
            query.cell_preview_bytes,
        )
        .await?;
        drop(rows);
        truncated = taken.truncated;
        // The rows leave the driver only after the server's lock list has been compared again.
        env.confirm_scope().await?;
        for rows in taken.batches {
            env.sup.deliver(DriverEvent::Rows(rows)).await?;
        }
        let fit = usize::try_from(limits::FETCH_TARGET_BYTES)
            .unwrap_or(usize::MAX)
            .checked_div(taken.largest.max(1))
            .unwrap_or(1)
            .max(1);
        chunk_rows = batch_rows.min(fit).min(chunk_rows.saturating_mul(2).max(1));
    }
    if let Some(batch) = batcher.finish() {
        env.sup.deliver(DriverEvent::Rows(batch)).await?;
    }
    Ok(QueryStats {
        rows: u32::try_from(batcher.emitted()).unwrap_or(u32::MAX),
        elapsed: started.elapsed(),
        truncated,
    })
}

pub(super) async fn explain(
    env: &Env<'_>,
    client: &mut Client,
    sql: &str,
    given: &[QueryParam],
) -> Result<Plan, DriverError> {
    checked(
        env,
        client,
        Reads::Latest,
        sql,
        given,
        async |tx, inner, bound| {
            let wrapped = env
                .sup
                .run(tx.prepare_typed(&format!("EXPLAIN (FORMAT JSON) {sql}"), inner.params()))
                .await?;
            env.confirm_scope().await?;
            let refs: Vec<&(dyn ToSql + Sync)> =
                bound.iter().map(|p| p as &(dyn ToSql + Sync)).collect();
            let portal = env.sup.run(tx.bind(&wrapped, &refs)).await?;
            env.confirm_scope().await?;
            let rows = env.sup.run(tx.query_portal(&portal, 2)).await?;
            env.confirm_scope().await?;
            let [row] = rows.as_slice() else {
                return Err(unexpected());
            };
            let Raw(Some(raw)) = row.try_get(0).map_err(|_| unexpected())? else {
                return Err(unexpected());
            };
            let json: &[u8] = match wrapped.columns().first().map(|c| c.type_().clone()) {
                Some(Type::JSONB) => raw.get(1..).ok_or_else(unexpected)?,
                Some(Type::JSON) => raw,
                _ => return Err(unexpected()),
            };
            let text = std::str::from_utf8(json).map_err(|_| unexpected())?;
            explain::parse(text).ok_or_else(unexpected)
        },
    )
    .await
}

pub(super) async fn catalog(
    env: &Env<'_>,
    client: &mut Client,
) -> Result<Vec<CatalogTable>, DriverError> {
    let tx = env.open(client, Reads::Snapshot).await?;
    env.sup.run(catalog::load(&tx)).await
}

pub(super) async fn databases(
    env: &Env<'_>,
    client: &mut Client,
) -> Result<Vec<String>, DriverError> {
    let tx = env.open(client, Reads::Snapshot).await?;
    env.sup.run(objects::databases(&tx)).await
}

pub(super) async fn objects(
    env: &Env<'_>,
    client: &mut Client,
) -> Result<DatabaseObjects, DriverError> {
    let tx = env.open(client, Reads::Snapshot).await?;
    env.sup.run(objects::load(&tx)).await
}

pub(super) async fn definition(
    env: &Env<'_>,
    client: &mut Client,
    object: &DefinedObject,
) -> Result<Option<String>, DriverError> {
    let tx = env.open(client, Reads::Snapshot).await?;
    env.sup.run(objects::definition(&tx, object)).await
}

/// Tests that need the fixture servers. They read `MIRNO_SERVERS` and fail without it.
#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod server_tests {
    use super::*;
    use crate::{
        Credentials, ReadScope, Secret, ServerEndpoint, TlsPolicy,
        postgres::{link::Shared, transport::Dial},
    };
    use mirno_fixtures::Servers;
    use std::sync::Arc;

    #[tokio::test]
    #[ignore = "needs a server"]
    async fn a_transaction_on_another_backend_than_the_inspected_one_is_refused() {
        let servers = Servers::from_env().expect("MIRNO_SERVERS describes the fixture servers");
        let login = servers.postgres.readers.get("lumen_local").expect("reader");
        let endpoint = ServerEndpoint {
            host: servers.postgres.host.clone(),
            port: servers.postgres.port,
            database: "lumen_local".to_owned(),
            schema: Some("core".to_owned()),
            user: login.user.clone(),
            tls: TlsPolicy::Verify {
                ca_file: Some(servers.ca_file.clone()),
            },
            ssh: None,
        };
        let credentials = Credentials {
            password: Some(Secret::new(login.password.clone())),
            ssh_passphrase: None,
        };
        let dial = Arc::new(Dial::new(&endpoint, &credentials).expect("dial"));
        let (mut client, task) = dial.connect("").await.expect("connect");
        let row = client.query_one(IDENTITY_SQL, &[]).await.expect("identity");
        let fingerprint: String = row.get(0);
        let pid: i32 = row.get(1);
        let shared = Shared::new(
            client.cancel_token(),
            Arc::clone(&dial),
            Arc::clone(&task.oversize),
        );
        let scope = ReadScope::default();
        let flag = AtomicBool::new(false);
        let env = |pid: i32| Env {
            sup: Sup {
                shared: &shared,
                deadline: Instant::now() + Duration::from_secs(10),
                sink: None,
                checked: false,
                own_text: false,
            },
            inspector: None,
            inspector_failed: &flag,
            pid,
            schema: "core",
            expected: &fingerprint,
            scope: &scope,
            enforce: false,
            timeout: Duration::from_secs(10),
        };
        let wrong = env(pid + 1)
            .open(&mut client, Reads::Latest)
            .await
            .err()
            .expect("refused");
        assert_eq!(wrong.code, ErrorCode::IdentityMismatch);
        assert!(wrong.session_lost);
        drop(wrong);
        let right = env(pid);
        let tx = right
            .open(&mut client, Reads::Latest)
            .await
            .expect("same backend");
        drop(tx);
        task.handle.abort();
    }
}
