//! The session: connecting, the checks that gate it, and the work it hands to [`super::run`].

use super::{
    account, change, error, limits,
    link::{Abandon, Link, Shared, Sup},
    new_account, run, shadow,
    transport::Dial,
};
use crate::stop::{self, closed};
use crate::{
    AccountMaker, CancelHandle, ChangeRequest, ChangeSet, Compared, Credentials, DriverError,
    DriverEvent, ExplainRequest, Plan, QueryStats, ReadQuery, ReadScope, Resolved, ServerEndpoint,
    ServerIdentity, Session, SessionRole, StatementNames, session_capabilities,
};
use async_trait::async_trait;
use mirno_contracts::{
    Capabilities, Capability, CatalogTable, DatabaseObjects, DefinedObject, ErrorCode,
};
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
        crate::limits::CHECK_TIMEOUT_MS,
        limits::LOCK_TIMEOUT_MS,
        crate::limits::CHECK_TIMEOUT_MS + crate::limits::IDLE_TRANSACTION_GRACE_MS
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

/// Schemas that belong to the server, by their exact name: the catalogs, the TOAST schemas and
/// the temporary ones.
pub(super) fn is_system_schema(schema: &str) -> bool {
    matches!(schema, "pg_catalog" | "information_schema")
        || schema.starts_with("pg_toast")
        || schema.starts_with("pg_temp")
}

fn refuse(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

/// The schema unqualified names resolve to. System schemas are refused.
fn effective_schema(server: &ServerEndpoint) -> Result<String, DriverError> {
    let schema = server.schema.as_deref().unwrap_or("public");
    if schema.is_empty() || schema.contains('\0') || is_system_schema(&schema.to_ascii_lowercase())
    {
        return Err(refuse(
            "That schema is a system schema and cannot be the default for a connection.",
        ));
    }
    Ok(schema.to_owned())
}

/// A template database is never the database of a connection.
fn validate_database(server: &ServerEndpoint) -> Result<(), DriverError> {
    if matches!(
        server.database.to_ascii_lowercase().as_str(),
        "template0" | "template1"
    ) || server.database.contains('\0')
    {
        return Err(refuse(
            "That database is a template and cannot be used for a connection.",
        ));
    }
    Ok(())
}

async fn ask<T>(
    work: impl std::future::Future<Output = Result<T, tokio_postgres::Error>>,
) -> Result<T, DriverError> {
    match tokio::time::timeout(Duration::from_millis(crate::limits::CHECK_TIMEOUT_MS), work).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error::query_error(&error, error::Cause::NONE)),
        Err(_) => Err(DriverError::new(
            ErrorCode::TimedOut,
            crate::messages::SERVER_SILENT,
        )),
    }
}

pub(super) struct Identity {
    pub(super) fingerprint: String,
    pub(super) pid: i32,
    pub(super) database: String,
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

pub(super) fn mismatch() -> DriverError {
    DriverError::new(
        ErrorCode::IdentityMismatch,
        "The server behind this connection is not the one that was configured.",
    )
    .session_lost()
}

/// A connection whose server and account are the configured ones. It is set to read only.
pub(super) struct SignedIn {
    pub(super) link: Link,
    pub(super) dial: Arc<Dial>,
    /// As `server_version_num`.
    pub(super) version: i32,
    version_text: String,
    pub(super) schema: String,
    pub(super) identity: Identity,
    is_utf8: bool,
}

/// Whether changes were tested on this version, given as `server_version_num`.
fn changes_tested(version: i32) -> bool {
    limits::CHANGE_VERSIONS.contains(&(version / 10_000))
}

impl SignedIn {
    /// Why no change can be applied on this database, whatever the account.
    pub(super) fn cannot_change(&self) -> Option<&'static str> {
        if !changes_tested(self.version) {
            Some(&limits::CHANGE_VERSION_UNTESTED)
        } else if !self.is_utf8 {
            Some("This database does not store text as UTF8, so Mirno does not change its data.")
        } else if crate::fingerprint::is_standby(&self.identity.fingerprint) {
            Some("This server is a standby copy, which cannot be written.")
        } else {
            None
        }
    }
}

/// Connects, and checks the server, the schema and the account. What the account may do is for
/// the caller to ask.
pub(super) async fn sign_in(
    server: &ServerEndpoint,
    credentials: &Credentials,
) -> Result<SignedIn, DriverError> {
    let schema = effective_schema(server)?;
    validate_database(server)?;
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
    Ok(SignedIn {
        link: main,
        dial,
        version,
        version_text,
        schema,
        identity,
        is_utf8: encoding == "UTF8",
    })
}

/// Opens a read-only session. Fails when read-only enforcement cannot be established.
pub(crate) async fn connect(
    server: &ServerEndpoint,
    credentials: &Credentials,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    let signed_in = sign_in(server, credentials).await?;
    // The name check folds and cuts names as a UTF-8 server does. Other encodings fold and cut
    // differently, and a person's statements do not depend on it.
    if role == SessionRole::AgentReader && !signed_in.is_utf8 {
        return Err(DriverError::new(
            ErrorCode::CapabilityDisabled,
            "This database does not store text as UTF8. Agents cannot use this database.",
        ));
    }
    let changes = signed_in
        .cannot_change()
        .map_or(Capability::Available, Capability::disabled);
    let SignedIn {
        link: main,
        dial,
        version,
        version_text,
        schema,
        identity,
        ..
    } = signed_in;

    let verdict = account::verify(&main.client, version, &schema).await;
    let safe_reads = match verdict {
        account::Verdict::Verified => Capability::Available,
        account::Verdict::AccountRefused(refusal) if role == SessionRole::AgentReader => {
            return Err(DriverError::new(
                ErrorCode::CapabilityDisabled,
                format!(
                    "{} Agents need an account that can only read.",
                    refusal.reason
                ),
            ));
        }
        account::Verdict::DatabaseRefused(refusal) if role == SessionRole::AgentReader => {
            return Err(DriverError::new(
                ErrorCode::CapabilityDisabled,
                format!("{} Agents cannot use this database.", refusal.reason),
            ));
        }
        account::Verdict::AccountRefused(refusal) | account::Verdict::DatabaseRefused(refusal) => {
            Capability::disabled(refusal.for_people())
        }
    };
    let maker = (role == SessionRole::Metadata && new_account::may_create(&main.client).await)
        .then(AccountMaker::default);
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
        capabilities: session_capabilities(safe_reads, changes),
        maker,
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
    maker: Option<AccountMaker>,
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
            let window = Duration::from_millis(
                limits::CLEANUP_TIMEOUT_MS + crate::limits::SERVER_STOP_GRACE_MS,
            );
            match tokio::time::timeout(window, cleanup).await {
                Ok(Ok(_)) => {
                    client.clear_type_cache();
                    self.shared.clear_dirty();
                    self.shared.end();
                }
                _ => {
                    self.lost = true;
                    return Err(stop::lost());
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

    /// Asks the server whether the statement's function names mean the built-in functions. Needs the
    /// second connection to be open.
    async fn check_statement(
        &mut self,
        names: Option<&StatementNames>,
        budget: Duration,
    ) -> Result<(), DriverError> {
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

    /// Runs one operation on the main connection, with everything every operation needs around
    /// it. The order is fixed here and nowhere else: the session is made usable, a statement is
    /// held to the second connection's checks, the operation is marked as running, `work` runs
    /// inside its environment, and the connection is reset whatever the outcome.
    async fn operate<T>(
        &mut self,
        job: Job<'_>,
        work: impl AsyncFnOnce(&run::Env<'_>, &mut Client) -> Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        self.ready().await?;
        // An agent can have written a change that a person reviews, so it counts as an agent's.
        let (statement, untrusted) = match job.kind {
            Kind::Statement { names } => (Some(names), self.role == SessionRole::AgentReader),
            Kind::Change { names } => (Some(Some(names)), true),
            Kind::Own => (None, false),
        };
        let enforce = statement.is_some() && (untrusted || !job.scope.is_open());
        if enforce {
            self.ensure_inspector().await?;
        }
        if untrusted && let Some(names) = statement {
            self.check_statement(names, job.timeout).await?;
        }
        let abandon = Abandon::new(&self.shared);
        self.shared.begin();
        let failed = AtomicBool::new(false);
        let result = {
            let env = run::Env {
                sup: Sup {
                    shared: &self.shared,
                    deadline: Instant::now() + job.timeout,
                    sink: job.sink,
                    checked: enforce,
                    own_text: !matches!(job.kind, Kind::Statement { .. }),
                },
                inspector: statement
                    .and(self.inspector.as_ref())
                    .map(|link| &link.client),
                inspector_failed: &failed,
                pid: self.pid,
                schema: &self.schema,
                expected: &self.identity.fingerprint,
                scope: job.scope,
                enforce,
                timeout: job.timeout,
            };
            work(&env, &mut self.main.client).await
        };
        self.finish(result, abandon, failed.load(Ordering::SeqCst))
            .await
    }
}

/// What one operation asks for.
struct Job<'a> {
    scope: &'a ReadScope,
    timeout: Duration,
    sink: Option<&'a mpsc::Sender<DriverEvent>>,
    kind: Kind<'a>,
}

enum Kind<'a> {
    /// A caller's statement, which is held to the checks of the second connection.
    Statement { names: Option<&'a StatementNames> },
    /// The conditions and new values of a change, inside a statement of the driver's.
    Change { names: &'a StatementNames },
    /// Only statements of the driver's own.
    Own,
}

#[async_trait]
impl Session for PgSession {
    fn identity(&self) -> &ServerIdentity {
        &self.identity
    }

    fn capabilities(&self) -> Capabilities {
        self.capabilities.clone()
    }

    fn account_maker(&self) -> Option<AccountMaker> {
        self.maker.clone()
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
        let job = Job {
            scope: &query.scope,
            timeout: query.timeout,
            sink: Some(&sink),
            kind: Kind::Statement {
                names: query.names.as_ref(),
            },
        };
        self.operate(job, async |env, client| {
            run::query(env, client, &query, Instant::now()).await
        })
        .await
    }

    async fn catalog(&mut self, timeout: Duration) -> Result<Vec<CatalogTable>, DriverError> {
        let scope = ReadScope::default();
        let job = Job {
            scope: &scope,
            timeout,
            sink: None,
            kind: Kind::Own,
        };
        self.operate(job, run::catalog).await
    }

    async fn databases(&mut self, timeout: Duration) -> Result<Option<Vec<String>>, DriverError> {
        let scope = ReadScope::default();
        let job = Job {
            scope: &scope,
            timeout,
            sink: None,
            kind: Kind::Own,
        };
        self.operate(job, run::databases).await.map(Some)
    }

    async fn objects(&mut self, timeout: Duration) -> Result<DatabaseObjects, DriverError> {
        let scope = ReadScope::default();
        let job = Job {
            scope: &scope,
            timeout,
            sink: None,
            kind: Kind::Own,
        };
        self.operate(job, run::objects).await
    }

    async fn definition(
        &mut self,
        object: DefinedObject,
        timeout: Duration,
    ) -> Result<Option<String>, DriverError> {
        let scope = ReadScope::default();
        let job = Job {
            scope: &scope,
            timeout,
            sink: None,
            kind: Kind::Own,
        };
        self.operate(job, async |env, client| {
            run::definition(env, client, &object).await
        })
        .await
    }

    async fn explain(&mut self, request: ExplainRequest) -> Result<Plan, DriverError> {
        let job = Job {
            scope: &request.scope,
            timeout: request.timeout,
            sink: None,
            kind: Kind::Statement {
                names: request.names.as_ref(),
            },
        };
        self.operate(job, async |env, client| {
            run::explain(env, client, &request.sql, &request.params).await
        })
        .await
    }

    async fn resolve_change(&mut self, request: ChangeRequest) -> Result<Resolved, DriverError> {
        let names = change::names_in(&request.statement)?;
        let job = Job {
            scope: &request.scope,
            timeout: request.timeout,
            sink: None,
            kind: Kind::Change { names: &names },
        };
        self.operate(job, async |env, client| {
            change::resolve(env, client, &request).await
        })
        .await
    }

    async fn compare_change(
        &mut self,
        set: ChangeSet,
        value_max_bytes: usize,
        timeout: Duration,
    ) -> Result<Compared, DriverError> {
        let scope = ReadScope::default();
        let job = Job {
            scope: &scope,
            timeout,
            sink: None,
            kind: Kind::Own,
        };
        self.operate(job, async |env, client| {
            change::compare(env, client, &set, value_max_bytes).await
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_is_only_changed_on_a_tested_version() {
        for tested in [180_000, 180_001, 180_012] {
            assert!(changes_tested(tested), "{tested}");
        }
        for other in [140_000, 150_010, 170_006, 190_000, 0] {
            assert!(!changes_tested(other), "{other}");
        }
    }
}
