//! The session: connecting, the checks that gate it, and the work it hands to [`super::run`].

use super::{
    error::{self, closed},
    limits,
    link::{Abandon, Link, Shared, Sup},
    reader, run, shadow,
    transport::Dial,
};
use crate::{
    CancelHandle, Credentials, DriverError, DriverEvent, QueryStats, ReadQuery, ReadScope,
    ServerEndpoint, ServerIdentity, Session, SessionRole, StatementNames,
};
use async_trait::async_trait;
use mirno_contracts::{Capabilities, Capability, CatalogTable, ErrorCode, ExplainNode, QueryParam};
use std::{
    sync::{Arc, atomic::AtomicBool, atomic::Ordering},
    time::Duration,
};
use tokio::{sync::mpsc, time::Instant};
use tokio_postgres::Client;

/// Options sent when a connection starts. They are defaults for a session that is not inside one
/// of the driver's own transactions, and what the reset between operations returns to. The search
/// path holds only the system schema, so no operator or function of a user's schema takes part in
/// the driver's own questions: an operator with the same argument types as one of a question's
/// comparisons would be chosen over the system's.
fn startup_options() -> String {
    format!(
        "-c default_transaction_read_only=on -c search_path=pg_catalog,pg_temp \
         -c statement_timeout={} -c lock_timeout={} -c idle_in_transaction_session_timeout={}",
        limits::CHECK_TIMEOUT_MS,
        limits::LOCK_TIMEOUT_MS,
        limits::CHECK_TIMEOUT_MS + limits::IDLE_TRANSACTION_GRACE_MS
    )
}

/// Returns the connection to the state it had after login. This is `DISCARD ALL` without its
/// `DEALLOCATE ALL`: the driver library keeps statements of its own for looking up types, and they
/// must stay. Statements made by SQL `PREPARE` are the only ones with `from_sql` set, and those are
/// removed one by one.
const RESET_SQL: &str = "RESET ALL; UNLISTEN *; CLOSE ALL; DISCARD PLANS; DISCARD SEQUENCES; \
     DISCARD TEMP; SELECT pg_catalog.pg_advisory_unlock_all(); \
     DO $reset$ DECLARE n pg_catalog.text; BEGIN \
       FOR n IN SELECT name FROM pg_catalog.pg_prepared_statements WHERE from_sql LOOP \
         EXECUTE pg_catalog.format('DEALLOCATE %I', n); \
       END LOOP; END $reset$";

const SYSTEM_SCHEMAS: &[&str] = &["pg_catalog", "pg_toast", "information_schema"];

fn refuse(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

/// The schema unqualified names resolve to. System schemas are refused.
fn effective_schema(server: &ServerEndpoint) -> Result<String, DriverError> {
    let schema = server.schema.as_deref().unwrap_or("public");
    let lower = schema.to_ascii_lowercase();
    if schema.is_empty()
        || schema.contains('\0')
        || SYSTEM_SCHEMAS.contains(&lower.as_str())
        || lower.starts_with("pg_toast")
        || lower.starts_with("pg_temp")
    {
        return Err(refuse(
            "That schema is a system schema and cannot be the default for a connection.",
        ));
    }
    if matches!(
        server.database.to_ascii_lowercase().as_str(),
        "template0" | "template1"
    ) || server.database.contains('\0')
    {
        return Err(refuse(
            "That database is a template and cannot be used for a connection.",
        ));
    }
    Ok(schema.to_owned())
}

async fn ask<T>(
    work: impl std::future::Future<Output = Result<T, tokio_postgres::Error>>,
) -> Result<T, DriverError> {
    match tokio::time::timeout(Duration::from_millis(limits::CHECK_TIMEOUT_MS), work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error::query_error(&error, error::Cause::NONE)),
        Err(_) => Err(DriverError::new(
            ErrorCode::TimedOut,
            "The server did not answer in time.",
        )),
    }
}

struct Identity {
    fingerprint: String,
    pid: i32,
    database: String,
}

async fn read_identity(client: &Client) -> Result<Identity, DriverError> {
    let row = ask(client.query_one(run::IDENTITY_SQL, &[])).await.map_err(|error| {
        if error.session_lost || error.code == ErrorCode::TimedOut {
            error
        } else {
            refuse("Mirno could not read the server's identity, so it cannot tell which server this is.")
        }
    })?;
    let read = || -> Result<Identity, tokio_postgres::Error> {
        Ok(Identity {
            fingerprint: row.try_get(0)?,
            pid: row.try_get(1)?,
            database: row.try_get(2)?,
        })
    };
    read().map_err(|_| error::unexpected())
}

fn mismatch() -> DriverError {
    DriverError::new(
        ErrorCode::IdentityMismatch,
        "The server behind this connection is not the one that was configured.",
    )
    .session_lost()
}

/// Opens a read-only session. Fails when read-only enforcement cannot be established.
pub(crate) async fn connect(
    server: &ServerEndpoint,
    credentials: &Credentials,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    let schema = effective_schema(server)?;
    let dial = Arc::new(Dial::new(server, credentials)?);
    let (client, task) = dial.connect(&startup_options()).await?;
    let main = Link::new(client, task);

    let row = ask(main.client.query_one(
        "SELECT pg_catalog.current_setting('server_version_num')::int4, pg_catalog.version(), \
         pg_catalog.current_setting('server_version'), pg_catalog.current_setting('server_encoding')",
        &[],
    ))
    .await?;
    let (version, banner, version_text, encoding): (i32, String, String, String) = (|| {
        Ok::<_, tokio_postgres::Error>((
            row.try_get(0)?,
            row.try_get(1)?,
            row.try_get(2)?,
            row.try_get(3)?,
        ))
    })()
    .map_err(|_| error::unexpected())?;
    if !banner.starts_with("PostgreSQL ") {
        return Err(refuse("This server is not PostgreSQL."));
    }
    if version < limits::MIN_SERVER_VERSION {
        return Err(refuse(&format!(
            "This server runs PostgreSQL {}. Mirno needs PostgreSQL {} or newer.",
            error::label(&version_text),
            limits::MIN_SERVER_VERSION / 10_000
        )));
    }
    // The name check folds and cuts names as a UTF-8 server does. Other encodings fold and cut
    // differently, and a person's statements do not depend on it.
    if role == SessionRole::AgentReader && encoding != "UTF8" {
        return Err(DriverError::new(
            ErrorCode::CapabilityDisabled,
            "This database does not store text as UTF8. Agents cannot use this database.",
        ));
    }
    let row = ask(main.client.query_one(
        "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_namespace WHERE nspname = $1), \
         session_user::text, current_user::text",
        &[&schema],
    ))
    .await?;
    let (schema_exists, session_user, current_user): (bool, String, String) =
        (|| Ok::<_, tokio_postgres::Error>((row.try_get(0)?, row.try_get(1)?, row.try_get(2)?)))()
            .map_err(|_| error::unexpected())?;
    if !schema_exists {
        return Err(refuse("The schema was not found in this database."));
    }
    if session_user != server.user || current_user != session_user {
        return Err(refuse(
            "The server runs this connection as a different account than the one configured.",
        ));
    }
    let identity = read_identity(&main.client).await?;

    let verdict = reader::verify(&main.client, version, &schema).await;
    let safe_reads = match verdict.reason {
        None => Capability::Available,
        Some(reason) if role == SessionRole::AgentReader => {
            return Err(DriverError::new(
                ErrorCode::CapabilityDisabled,
                format!(
                    "{reason} {}",
                    if verdict.account {
                        "Agents need an account that can only read."
                    } else {
                        "Agents cannot use this database."
                    }
                ),
            ));
        }
        Some(reason) => Capability::disabled(reason),
    };
    let reviewed_changes = "Reviewed changes are not available in this build.";
    let shared = Shared::new(
        main.client.cancel_token(),
        Arc::clone(&dial),
        main.oversize(),
    );
    Ok(Box::new(PgSession {
        identity: ServerIdentity {
            fingerprint: identity.fingerprint,
            server_version: format!("PostgreSQL {}", error::label(&version_text)),
            database: identity.database,
        },
        capabilities: Capabilities {
            introspection: Capability::Available,
            cancellation: Capability::Available,
            safe_reads,
            explain: Capability::Available,
            transactional_writes: Capability::disabled(reviewed_changes),
            recovery: Capability::disabled(reviewed_changes),
        },
        role,
        dial,
        shared,
        main,
        pid: identity.pid,
        schema,
        inspector: None,
        lost: false,
    }))
}

struct PgSession {
    identity: ServerIdentity,
    capabilities: Capabilities,
    role: SessionRole,
    dial: Arc<Dial>,
    shared: Arc<Shared>,
    main: Link,
    pid: i32,
    schema: String,
    /// A second connection for the same account, opened when the first scoped statement needs it.
    inspector: Option<Link>,
    lost: bool,
}

impl Drop for PgSession {
    fn drop(&mut self) {
        if self.shared.is_dirty() || self.main.client.is_closed() {
            return;
        }
        // The server may still be working for a statement that was in flight.
        self.shared.stop_work();
    }
}

struct PgCancel {
    shared: Arc<Shared>,
}

#[async_trait]
impl CancelHandle for PgCancel {
    async fn cancel(&self) -> bool {
        self.shared.cancel().await
    }
}

impl PgSession {
    /// Makes the connection usable: refuses a lost session, and rolls back and resets a
    /// connection whose statement was abandoned.
    async fn ready(&mut self) -> Result<(), DriverError> {
        if self.lost || self.main.client.is_closed() {
            self.lost = true;
            return Err(closed());
        }
        if self.shared.is_dirty() {
            self.shared.settle().await;
            let client = &self.main.client;
            let cleanup = async {
                tokio::try_join!(
                    client.batch_execute("ROLLBACK"),
                    client.batch_execute(RESET_SQL)
                )
            };
            let window = Duration::from_millis(limits::CLEANUP_TIMEOUT_MS + limits::STOP_GRACE_MS);
            match tokio::time::timeout(window, cleanup).await {
                Ok(Ok(_)) => {
                    client.clear_type_cache();
                    self.shared.clear_dirty();
                    self.shared.end();
                }
                _ => {
                    self.lost = true;
                    return Err(error::lost());
                }
            }
        }
        Ok(())
    }

    /// Opens the second connection if it is not open, and checks it reaches the same server.
    async fn ensure_inspector(&mut self) -> Result<(), DriverError> {
        if self
            .inspector
            .as_ref()
            .is_some_and(|l| !l.client.is_closed())
        {
            return Ok(());
        }
        self.inspector = None;
        let unavailable = |_| {
            DriverError::new(
                ErrorCode::DatabaseError,
                "Mirno could not read which tables the statement uses, so it was not run.",
            )
        };
        let (client, task) = self
            .dial
            .connect(&startup_options())
            .await
            .map_err(unavailable)?;
        let link = Link::new(client, task);
        let identity = read_identity(&link.client).await.map_err(unavailable)?;
        if identity.fingerprint != self.identity.fingerprint {
            return Err(mismatch());
        }
        self.inspector = Some(link);
        Ok(())
    }

    /// For an agent, asks the server whether the statement's function names mean the built-in
    /// functions. A person's console is not held to it. Needs the second connection to be open.
    async fn check_statement(
        &mut self,
        names: Option<&StatementNames>,
        budget: Duration,
    ) -> Result<(), DriverError> {
        if self.role != SessionRole::AgentReader {
            return Ok(());
        }
        let inspector = self.inspector.as_ref().ok_or_else(|| {
            DriverError::new(
                ErrorCode::DatabaseError,
                "Mirno could not check which functions the statement calls, so it was not run.",
            )
        })?;
        let checked = shadow::check(&inspector.client, &self.schema, names, budget).await;
        if checked.as_ref().is_err_and(|error| error.session_lost) {
            self.lost = true;
            self.inspector = None;
        }
        checked
    }

    /// Resets the connection after an operation, whatever its outcome, so nothing a statement did
    /// to the session reaches the next one.
    async fn finish<T>(
        &mut self,
        result: Result<T, DriverError>,
        abandon: Abandon,
        inspector_failed: bool,
    ) -> Result<T, DriverError> {
        self.shared.end();
        if inspector_failed {
            self.inspector = None;
        }
        let lost = matches!(&result, Err(error) if error.session_lost);
        if lost {
            self.lost = true;
            abandon.disarm();
            return result;
        }
        // The transaction was dropped by now, which queued its rollback; this waits behind it.
        let reset = tokio::time::timeout(
            Duration::from_millis(limits::CLEANUP_TIMEOUT_MS),
            self.main.client.batch_execute(RESET_SQL),
        )
        .await;
        match reset {
            Ok(Ok(())) => self.main.client.clear_type_cache(),
            _ => self.lost = true,
        }
        abandon.disarm();
        result
    }

    fn open_env<'a>(
        shared: &'a Arc<Shared>,
        inspector: Option<&'a Client>,
        inspector_failed: &'a AtomicBool,
        parts: (i32, &'a str, &'a str),
        job: Job<'a>,
    ) -> run::Env<'a> {
        run::Env {
            sup: Sup {
                shared,
                deadline: Instant::now() + job.timeout,
                sink: job.sink,
                checked: job.enforce,
            },
            inspector,
            inspector_failed,
            pid: parts.0,
            schema: parts.1,
            expected: parts.2,
            scope: job.scope,
            enforce: job.enforce,
            timeout: job.timeout,
        }
    }
}

/// What one operation asks for.
struct Job<'a> {
    scope: &'a ReadScope,
    enforce: bool,
    timeout: Duration,
    sink: Option<&'a mpsc::Sender<DriverEvent>>,
}

#[async_trait]
impl Session for PgSession {
    fn identity(&self) -> &ServerIdentity {
        &self.identity
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    fn cancel_handle(&self) -> Arc<dyn CancelHandle> {
        Arc::new(PgCancel {
            shared: Arc::clone(&self.shared),
        })
    }

    async fn verify_identity(&mut self) -> Result<(), DriverError> {
        self.ready().await?;
        let abandon = Abandon::new(&self.shared);
        let found = read_identity(&self.main.client).await;
        let result = match found {
            Ok(identity) if identity.fingerprint == self.identity.fingerprint => Ok(()),
            Ok(_) => Err(mismatch()),
            Err(error) if error.session_lost => Err(error),
            Err(error) => Err(DriverError::new(error.code, error.message).session_lost()),
        };
        abandon.disarm();
        if result.is_err() {
            self.lost = true;
        }
        result
    }

    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        self.ready().await?;
        let enforce = self.role == SessionRole::AgentReader || !query.scope.is_open();
        if enforce {
            self.ensure_inspector().await?;
        }
        self.check_statement(query.names.as_ref(), query.timeout)
            .await?;
        let abandon = Abandon::new(&self.shared);
        self.shared.begin();
        let started = Instant::now();
        let failed = AtomicBool::new(false);
        let result = {
            let env = Self::open_env(
                &self.shared,
                self.inspector.as_ref().map(|l| &l.client),
                &failed,
                (self.pid, &self.schema, &self.identity.fingerprint),
                Job {
                    scope: &query.scope,
                    enforce,
                    timeout: query.timeout,
                    sink: Some(&sink),
                },
            );
            run::query(&env, &mut self.main.client, &query, started).await
        };
        self.finish(result, abandon, failed.load(Ordering::SeqCst))
            .await
    }

    async fn catalog(&mut self, timeout: Duration) -> Result<Vec<CatalogTable>, DriverError> {
        self.ready().await?;
        let abandon = Abandon::new(&self.shared);
        self.shared.begin();
        let failed = AtomicBool::new(false);
        let scope = ReadScope::default();
        let result = {
            let env = Self::open_env(
                &self.shared,
                None,
                &failed,
                (self.pid, &self.schema, &self.identity.fingerprint),
                Job {
                    scope: &scope,
                    enforce: false,
                    timeout,
                    sink: None,
                },
            );
            run::catalog(&env, &mut self.main.client).await
        };
        self.finish(result, abandon, false).await
    }

    async fn explain(
        &mut self,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        self.explain_with(sql, params, scope, None, timeout).await
    }

    async fn explain_with(
        &mut self,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        names: Option<StatementNames>,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        self.ready().await?;
        let enforce = self.role == SessionRole::AgentReader || !scope.is_open();
        if enforce {
            self.ensure_inspector().await?;
        }
        self.check_statement(names.as_ref(), timeout).await?;
        let abandon = Abandon::new(&self.shared);
        self.shared.begin();
        let failed = AtomicBool::new(false);
        let result = {
            let env = Self::open_env(
                &self.shared,
                self.inspector.as_ref().map(|l| &l.client),
                &failed,
                (self.pid, &self.schema, &self.identity.fingerprint),
                Job {
                    scope: &scope,
                    enforce,
                    timeout,
                    sink: None,
                },
            );
            run::explain(&env, &mut self.main.client, &sql, &params).await
        };
        self.finish(result, abandon, failed.load(Ordering::SeqCst))
            .await
    }
}
