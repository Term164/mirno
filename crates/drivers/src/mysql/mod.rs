//! MySQL driver.
//!
//! One task owns the connection and runs one job at a time; the session only sends it jobs. A
//! second connection exists to cancel: `KILL QUERY` cannot be sent on the connection that is busy.
//!
//! Reads are kept inside their limits by the server, not by looking at SQL text. Every statement
//! runs in a read-only transaction on a prepared statement. The driver first explains the
//! statement (which takes the locks of every table it names and shows the tables that take none),
//! and after it ran it reads the metadata locks the statement took and the session's statement
//! counters, compares them with the scope and hands rows over only when both agree. Both
//! connections start with the same fixed session settings, and every list a decision depends on
//! has an explicit bound, so no default of the server changes what the driver reads. See
//! `docs/server-engines.md`.

mod account;
mod catalog;
mod change;
mod declared;
mod engine;
mod errors;
#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod fake_server;
mod grants;
#[cfg(test)]
mod live_tests;
mod locks;
mod names;
mod new_account;
mod objects;
mod plan;
mod rows;
mod transport;
mod value;
mod worker;

pub(crate) use change::{check_writer, open_writer};
pub(crate) use new_account::run as run_account_statements;

use crate::limits;
use crate::net::{ExposedAddresses, LocalRoute, Ways, server_name, tls_config, ways};
use crate::stop::closed;
use crate::{
    AccountMaker, CancelHandle, ChangeRequest, ChangeSet, Compared, Credentials, DriverError,
    DriverEvent, ExplainRequest, Plan, QueryStats, ReadQuery, Resolved, ServerEndpoint,
    ServerIdentity, Session, SessionRole, session_capabilities,
};
use async_trait::async_trait;
use errors::{Phase, map};
use futures_util::FutureExt;
use mirno_contracts::{
    Capabilities, Capability, CatalogTable, DatabaseObjects, DefinedObject, ErrorCode,
};
use mysql_async::{Conn, prelude::Queryable};
use std::{
    panic::AssertUnwindSafe,
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use transport::build_opts;
use worker::{Job, JobFlags, Shared, Worker};

/// A system schema is never a connection's database, and a connection needs one.
fn check_database(database: &str) -> Result<(), DriverError> {
    let named = !database.trim().is_empty();
    if named && !names::is_system_schema(database) {
        return Ok(());
    }
    Err(DriverError::new(
        ErrorCode::ConnectionFailed,
        if named {
            "A server's own schemas cannot be the database of a connection. Choose another database."
        } else {
            "A connection needs a database name."
        },
    ))
}

async fn open(
    server: &ServerEndpoint,
    credentials: &Credentials,
) -> Result<(Conn, LocalRoute), DriverError> {
    // The library reads the certificate file itself, and says only that connecting failed when the
    // file is no use.
    if tls_config(server)?.is_some() {
        server_name(server)?;
    }
    let (mut conn, route) = match ways(server, credentials).await? {
        Ways::Route(route) => (reach(server, credentials, &route).await?, route),
        Ways::Exposed(addresses) => reach_exposed(server, credentials, &addresses).await?,
    };
    // The same fixed settings on every connection, so no list is cut by a default that an
    // administrator chose for the server.
    let settled = tokio::time::timeout(
        Duration::from_millis(limits::CONNECT_TIMEOUT_MS),
        conn.query_drop(engine::fixed_session_settings()),
    )
    .await;
    match settled {
        Ok(Ok(())) => Ok((conn, route)),
        Ok(Err(error)) => Err(map(&error, Phase::Connect)),
        Err(_) => Err(silent()),
    }
}

fn silent() -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, crate::messages::SERVER_SILENT)
}

/// Signs in at the first address that answers. They share the time, so one that is silent leaves
/// some for the next. An answer of a server is final, also when it is a refusal.
async fn reach(
    server: &ServerEndpoint,
    credentials: &Credentials,
    route: &LocalRoute,
) -> Result<Conn, DriverError> {
    let share = share_of(route.addresses.len());
    let mut last = silent();
    for address in &route.addresses {
        let signing_in = sign_in(server, credentials, route, *address);
        match tokio::time::timeout(share, signing_in).await {
            Ok(Ok(conn)) => return Ok(conn),
            Ok(Err(Unanswered::Refused(told))) => return Err(told),
            Ok(Err(Unanswered::Unreachable(told))) => last = told,
            Err(_) => last = silent(),
        }
    }
    Err(last)
}

/// The same for a server that is reached unencrypted, with a guarded route for each address.
async fn reach_exposed(
    server: &ServerEndpoint,
    credentials: &Credentials,
    addresses: &ExposedAddresses,
) -> Result<(Conn, LocalRoute), DriverError> {
    let share = share_of(addresses.count());
    let mut last = silent();
    for index in 0..addresses.count() {
        let signing_in = async {
            let route = addresses
                .route(index)
                .await
                .map_err(Unanswered::Unreachable)?;
            let conn = sign_in(server, credentials, &route, route.addresses[0]).await?;
            Ok((conn, route))
        };
        match tokio::time::timeout(share, signing_in).await {
            Ok(Ok(reached)) => return Ok(reached),
            Ok(Err(Unanswered::Refused(told))) => return Err(told),
            Ok(Err(Unanswered::Unreachable(told))) => last = told,
            Err(_) => last = silent(),
        }
    }
    Err(last)
}

fn share_of(addresses: usize) -> Duration {
    let shares = u32::try_from(addresses).unwrap_or(u32::MAX).max(1);
    Duration::from_millis(limits::CONNECT_TIMEOUT_MS) / shares
}

/// Why nobody is signed in at an address.
enum Unanswered {
    /// The server answered, or Mirno ended the login itself. Another address changes nothing.
    Refused(DriverError),
    Unreachable(DriverError),
}

async fn sign_in(
    server: &ServerEndpoint,
    credentials: &Credentials,
    route: &LocalRoute,
    address: std::net::SocketAddr,
) -> Result<Conn, Unanswered> {
    let opts = build_opts(server, credentials, route, address);
    // The library panics when a server asks for a login method of MariaDB that it was built
    // without. A server, or anyone on an unencrypted way to it, can ask for that.
    let error = match AssertUnwindSafe(Conn::new(opts)).catch_unwind().await {
        Ok(Ok(conn)) => return Ok(conn),
        Ok(Err(error)) => error,
        Err(_) => return Err(Unanswered::Refused(errors::login_method_unsupported())),
    };
    let tunnelled = server.ssh.is_some();
    if let Some(refusal) = route.refusal(tunnelled) {
        return Err(Unanswered::Refused(refusal));
    }
    if matches!(
        error,
        mysql_async::Error::Driver(mysql_async::DriverError::NoClientSslFlagFromServer)
    ) {
        return Err(Unanswered::Refused(crate::net::tls_not_offered(tunnelled)));
    }
    let told = map(&error, Phase::Connect);
    Err(if is_unreachable(&error) {
        Unanswered::Unreachable(told)
    } else {
        Unanswered::Refused(told)
    })
}

/// True when nothing that speaks for the server was heard.
fn is_unreachable(error: &mysql_async::Error) -> bool {
    use mysql_async::{Error, IoError};
    matches!(error, Error::Io(IoError::Io(io)) if crate::net::tls_failure(io).is_none())
}

/// Opens a read-only session on a MySQL server. An agent session also needs a verified reader.
pub(crate) async fn connect(
    server: &ServerEndpoint,
    credentials: &Credentials,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    crate::net::check(server)?;
    check_database(&server.database)?;
    let (mut conn, route) = open(server, credentials).await?;
    // The second connection cancels statements and reads the lock list of the first. It is opened
    // now, so a server that allows only one connection for the account fails here and not at the
    // first cancel.
    let (mut control, control_route) = match open(server, credentials).await {
        Ok(control) => control,
        Err(error) => {
            let _ = conn.disconnect().await;
            return Err(DriverError::new(
                ErrorCode::ConnectionFailed,
                format!(
                    "A second connection is needed to cancel queries. {}",
                    error.message
                ),
            )
            .in_category(error.category));
        }
    };
    let established = match establish(&mut conn, &mut control, server, role).await {
        Ok(established) => established,
        Err(error) => {
            let _ = conn.disconnect().await;
            let _ = control.disconnect().await;
            return Err(error);
        }
    };
    let shared = Shared::new(
        server.clone(),
        credentials.clone(),
        (control, control_route),
        established.server_uuid.clone(),
    );
    let (jobs, inbox) = mpsc::unbounded_channel();
    let capabilities = established.capabilities.clone();
    let identity = established.identity.clone();
    let maker = established.maker.clone();
    let worker = Worker::new(conn, route, Arc::clone(&shared), role, established);
    tokio::spawn(worker.run(inbox));
    Ok(Box::new(MysqlSession {
        identity,
        capabilities,
        maker,
        jobs,
        shared,
        next_job: 0,
    }))
}

pub(crate) struct Established {
    /// The server itself. The identity a person sees also names the database.
    server_uuid: String,
    pub identity: ServerIdentity,
    pub names: names::Names,
    pub capabilities: Capabilities,
    maker: Option<AccountMaker>,
    /// False when the lock list cannot be used, so checked statements are refused.
    pub lock_list_ok: bool,
    /// Name of the user lock taken before each checked statement.
    pub probe: String,
}

async fn establish(
    conn: &mut Conn,
    control: &mut Conn,
    server: &ServerEndpoint,
    role: SessionRole,
) -> Result<Established, DriverError> {
    let facts = account::inspect(conn, &server.database).await?;
    // Both connections must reach the same server, or the second one would answer for another.
    match account::server_uuid(control).await {
        Ok(uuid) if uuid == facts.uuid => {}
        Ok(_) => {
            return Err(DriverError::new(
                ErrorCode::ConnectionFailed,
                "The second connection reached another server than the first. Mirno did not connect.",
            ));
        }
        Err(error) => return Err(map(&error, Phase::Connect)),
    }
    let (rights, violation) = account::load_rights(conn, None)
        .await
        .map_err(|e| map(&e, Phase::Connect))?;
    let probe = format!("mirno_{}", uuid::Uuid::new_v4().simple());
    let lock_list_ok = account::lock_list_works(conn, control, &probe).await;
    let reason = match (violation, lock_list_ok) {
        (Some(violation), _) => Some(violation.reason().to_owned()),
        (None, false) => Some(
            "The server did not report the locks of this connection, so statements cannot be checked."
                .to_owned(),
        ),
        (None, true) => None,
    };
    if role == SessionRole::AgentReader
        && let Some(reason) = &reason
    {
        return Err(DriverError::new(
            ErrorCode::CapabilityDisabled,
            format!("{reason} Agents need an account that can only read."),
        ));
    }
    let capabilities = session_capabilities(
        reason.map_or(Capability::Available, Capability::disabled),
        account::cannot_change(conn, &facts.version)
            .await
            .map_or(Capability::Available, Capability::disabled),
    );
    let maker = if role == SessionRole::Metadata && rights.makes_accounts() {
        account::signed_in_from(conn)
            .await
            .map(|host| AccountMaker { host: Some(host) })
    } else {
        None
    };
    Ok(Established {
        maker,
        identity: ServerIdentity {
            fingerprint: facts.fingerprint(),
            server_version: format!("MySQL {}", facts.version),
            database: facts.database,
        },
        server_uuid: facts.uuid,
        names: facts.names,
        capabilities,
        lock_list_ok,
        probe,
    })
}

struct MysqlSession {
    identity: ServerIdentity,
    capabilities: Capabilities,
    maker: Option<AccountMaker>,
    jobs: mpsc::UnboundedSender<Job>,
    shared: Arc<Shared>,
    next_job: u64,
}

/// Stops a job if the caller stops waiting for it.
struct JobGuard {
    flags: Arc<JobFlags>,
    armed: bool,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if self.armed {
            self.flags.abandoned.store(true, Ordering::SeqCst);
            self.flags.wake.notify_one();
        }
    }
}

struct MysqlCancel {
    shared: Arc<Shared>,
}

#[async_trait]
impl CancelHandle for MysqlCancel {
    async fn cancel(&self) -> bool {
        self.shared.cancel().await
    }
}

impl MysqlSession {
    /// Sends a job and waits for its answer. The worker does its own timing, so this only has to
    /// notice a dropped future.
    async fn submit<T>(
        &mut self,
        build: impl FnOnce(u64, Arc<JobFlags>, oneshot::Sender<Result<T, DriverError>>) -> Job,
    ) -> Result<T, DriverError> {
        self.next_job += 1;
        let flags = JobFlags::new();
        let (reply, answer) = oneshot::channel();
        self.jobs
            .send(build(self.next_job, Arc::clone(&flags), reply))
            .map_err(|_| closed())?;
        let mut guard = JobGuard { flags, armed: true };
        let result = answer.await.map_err(|_| closed())?;
        guard.armed = false;
        result
    }
}

#[async_trait]
impl Session for MysqlSession {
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
        Arc::new(MysqlCancel {
            shared: Arc::clone(&self.shared),
        })
    }

    async fn verify_identity(&mut self) -> Result<(), DriverError> {
        self.submit(|id, flags, reply| Job::Verify { id, flags, reply })
            .await
    }

    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        self.submit(|id, flags, reply| Job::Query {
            id,
            flags,
            query,
            sink,
            reply,
        })
        .await
    }

    async fn catalog(&mut self, timeout: Duration) -> Result<Vec<CatalogTable>, DriverError> {
        self.submit(|id, flags, reply| Job::Catalog {
            id,
            flags,
            timeout,
            reply,
        })
        .await
    }

    async fn objects(&mut self, timeout: Duration) -> Result<DatabaseObjects, DriverError> {
        self.submit(|id, flags, reply| Job::Objects {
            id,
            flags,
            timeout,
            reply,
        })
        .await
    }

    async fn definition(
        &mut self,
        object: DefinedObject,
        timeout: Duration,
    ) -> Result<Option<String>, DriverError> {
        self.submit(|id, flags, reply| Job::Definition {
            id,
            flags,
            object,
            timeout,
            reply,
        })
        .await
    }

    async fn explain(&mut self, request: ExplainRequest) -> Result<Plan, DriverError> {
        self.submit(|id, flags, reply| Job::Explain {
            id,
            flags,
            request,
            reply,
        })
        .await
    }

    async fn resolve_change(&mut self, request: ChangeRequest) -> Result<Resolved, DriverError> {
        self.submit(|id, flags, reply| Job::ResolveChange {
            id,
            flags,
            request: Box::new(request),
            reply,
        })
        .await
    }

    async fn compare_change(
        &mut self,
        set: ChangeSet,
        value_max_bytes: usize,
        timeout: Duration,
    ) -> Result<Compared, DriverError> {
        self.submit(|id, flags, reply| Job::CompareChange {
            id,
            flags,
            set: Box::new(set),
            value_max_bytes,
            timeout,
            reply,
        })
        .await
    }
}
