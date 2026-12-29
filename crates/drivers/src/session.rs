use crate::{
    ChangeRequest, ChangeSet, ChangeWriter, Compared, Credentials, DriverError, Endpoint, Resolved,
    Secret, WriteLimits, WriteRights,
};
use async_trait::async_trait;
use chrono::NaiveDate;
use mirno_contracts::{
    Capabilities, Capability, CatalogTable, Cell, DatabaseObjects, DefinedObject, Dialect,
    ErrorCode, ExplainNode, QueryParam, ResultColumn, TableRef, TruncationReason,
};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::mpsc;

/// The most databases a server is asked to name. A list this long may have been cut.
pub const DATABASES_MAX: usize = 2_000;

/// Stable fingerprint of the server or file actually reached. Compared at every execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerIdentity {
    pub fingerprint: String,
    pub server_version: String,
    pub database: String,
}

impl ServerIdentity {
    /// Whether both lead to the same data, also under another name or over a server that replays
    /// the other one. MySQL gives such a server an identity of its own, so there it is not found.
    #[must_use]
    pub fn has_same_data(&self, other: &Self) -> bool {
        crate::fingerprint::have_same_data(&self.fingerprint, &other.fingerprint)
    }
}

/// Every role is read-only. A change is written by a [`ChangeWriter`], never by a session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRole {
    /// Agent and MCP reads.
    AgentReader,
    /// SQL typed by a person, on a pinned physical session.
    Console,
    Metadata,
}

/// Limits enforced by the engine itself, whatever the SQL text looks like.
///
/// Table references use the schema name the engine reports, which is the same name
/// `Session::catalog` returns: `main` for SQLite, the schema for PostgreSQL and the database for
/// MySQL. Names compare the way the engine compares them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReadScope {
    /// `None` allows every ordinary table and view. When listed, a view must be listed itself;
    /// a listed view may read its base tables. Denied columns still win.
    pub tables: Option<Vec<TableRef>>,
    /// Columns that no statement may read, directly or through views, generated columns or
    /// aliases. When any exist, virtual and shadow tables are refused entirely.
    pub denied_columns: Vec<DeniedColumn>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeniedColumn {
    /// `None` denies the column in every table that has one of that name.
    ///
    /// Neither the table nor the column has to exist or be visible to the account. An engine that
    /// cannot tell whether a table has the column must treat it as if it does, because a view can
    /// show what the account itself cannot see.
    pub table: Option<TableRef>,
    pub column: String,
}

impl ReadScope {
    /// True when the scope restricts nothing.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.tables.is_none() && self.denied_columns.is_empty()
    }
}

#[derive(Debug, Clone)]
pub struct ReadQuery {
    pub sql: String,
    pub params: Vec<QueryParam>,
    pub timeout: Duration,
    pub max_rows: u32,
    pub max_bytes: usize,
    pub batch_rows: u32,
    pub batch_bytes: usize,
    pub cell_preview_bytes: usize,
    pub long_values: LongValues,
    pub scope: ReadScope,
    /// See [`StatementNames`]. `None` when they are not known.
    pub names: Option<StatementNames>,
}

/// How much text a query hands over beyond the previews, so that a person can read a long value in
/// full. The default hands over none.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LongValues {
    /// A longer value is only ever a preview.
    pub value_max_bytes: usize,
    /// For the whole result. Once it is used up, later values are previews.
    pub total_max_bytes: usize,
}

/// A statement to plan. It is never executed.
#[derive(Debug, Clone)]
pub struct ExplainRequest {
    pub sql: String,
    pub params: Vec<QueryParam>,
    pub timeout: Duration,
    pub scope: ReadScope,
    /// See [`StatementNames`]. `None` when they are not known.
    pub names: Option<StatementNames>,
}

/// The plan as a tree, and as the engine wrote it.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub nodes: Vec<ExplainNode>,
    pub raw: String,
}

impl Plan {
    /// The node that stands where a plan went deeper than [`crate::limits::MAX_PLAN_DEPTH`].
    pub(crate) fn cut_off() -> ExplainNode {
        ExplainNode {
            label: "More levels".to_owned(),
            detail: Some("The plan goes deeper than this view shows.".to_owned()),
            estimated_cost: None,
            estimated_rows: None,
            children: Vec::new(),
        }
    }
}

/// The names a statement spells, as the SQL check read them.
///
/// Only PostgreSQL uses them: an agent session asks the server whether any of them is a function
/// of the connection's schema, and refuses a statement whose names are unknown. Other engines and
/// people's consoles ignore them.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatementNames {
    /// Every word, keywords included (see `SpelledNames` in the policy crate).
    pub all: Vec<String>,
    /// The words directly after a dot that may be calls.
    pub after_dot: Vec<String>,
}

/// The full text of a cell that is cut in its batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LongValue {
    /// Counted from the first row of the batch.
    pub row: usize,
    pub column: usize,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct RowBatch {
    pub rows: Vec<Vec<Cell>>,
    /// See [`LongValues`]. A cell that is cut and not here was too long, or came too late.
    pub long: Vec<LongValue>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DriverEvent {
    /// Always first, exactly once, even for an empty result.
    Columns(Vec<ResultColumn>),
    Rows(RowBatch),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryStats {
    pub rows: u32,
    pub elapsed: Duration,
    pub truncated: Option<TruncationReason>,
}

/// Usable while the session is borrowed by a running query.
#[async_trait]
pub trait CancelHandle: Send + Sync {
    /// Asks the engine to stop. Returns true when the engine accepted the request.
    async fn cancel(&self) -> bool;
}

/// An account that can make other accounts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountMaker {
    /// Where MySQL lets this account sign in from. An account made for the same computer gets the
    /// same place. PostgreSQL has none.
    pub host: Option<String>,
}

/// What has to be true after the statements about an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountGoal {
    /// It can read these tables of the connection's schema. PostgreSQL only warns when a right was
    /// not passed on, so the driver asks.
    Reads(Vec<String>),
    /// There is no such account, also when there was none before.
    Gone,
}

/// Statements that make an account or take it away.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountStatements {
    pub account: String,
    /// In order. One of them can hold a password, so none is ever printed.
    pub sql: Vec<Secret>,
    pub goal: AccountGoal,
}

#[async_trait]
pub trait Session: Send {
    fn identity(&self) -> &ServerIdentity;
    fn capabilities(&self) -> Capabilities;
    /// Whether this account can make others, as far as its rights say. Asked for a
    /// [`SessionRole::Metadata`] session only. The server has the last word.
    fn account_maker(&self) -> Option<AccountMaker> {
        None
    }
    fn cancel_handle(&self) -> Arc<dyn CancelHandle>;
    /// Re-reads the identity from the server or file. An open handle to a replaced file must fail.
    async fn verify_identity(&mut self) -> Result<(), DriverError>;
    /// Streams into a bounded channel. If the receiver is dropped the engine work is cancelled.
    ///
    /// The future resolves only after the engine has stopped working on the statement: rows
    /// exhausted, a failure, or a cancel or timeout that the engine has acted on. If the future is
    /// dropped instead, a stop is requested but the engine may still be running for up to one
    /// function call. The session's next call queues behind it, so a session never runs two jobs
    /// at once, but a caller that releases a concurrency permit when it drops the future must
    /// know the engine can briefly outlive it.
    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError>;
    async fn catalog(&mut self, timeout: Duration) -> Result<Vec<CatalogTable>, DriverError>;
    /// Names the databases of the server that this account can open. `None` for an engine that
    /// Mirno does not list them for.
    async fn databases(&mut self, _timeout: Duration) -> Result<Option<Vec<String>>, DriverError> {
        Ok(None)
    }
    /// Lists what the database defines besides tables and views.
    async fn objects(&mut self, timeout: Duration) -> Result<DatabaseObjects, DriverError>;
    /// The code of a view, a routine or a trigger as the engine gives it. `None` when it gives none
    /// to this account. Nothing of it runs.
    async fn definition(
        &mut self,
        object: DefinedObject,
        timeout: Duration,
    ) -> Result<Option<String>, DriverError>;
    /// Plans the statement. Never executes it.
    async fn explain(&mut self, request: ExplainRequest) -> Result<Plan, DriverError>;
    /// Finds the rows a change would touch, with their old and new values. Reads only.
    async fn resolve_change(&mut self, request: ChangeRequest) -> Result<Resolved, DriverError>;
    /// Says how the rows of a change are now. Reads only.
    async fn compare_change(
        &mut self,
        set: ChangeSet,
        value_max_bytes: usize,
        timeout: Duration,
    ) -> Result<Compared, DriverError>;
}

/// What every session can do itself: read, plan, list and cancel. No session changes data. The two
/// that differ are `safe_reads`, because an engine may be unable to prove the account only reads,
/// and `changes`, which says whether [`open_writer`] can apply a reviewed change there.
pub(crate) fn session_capabilities(safe_reads: Capability, changes: Capability) -> Capabilities {
    Capabilities {
        introspection: Capability::Available,
        cancellation: Capability::Available,
        safe_reads,
        explain: Capability::Available,
        transactional_writes: changes.clone(),
        recovery: changes,
    }
}

/// Opens a read-only session. Fails when read-only enforcement cannot be established.
///
/// A server session for [`SessionRole::AgentReader`] also fails when the account can do more than
/// read, because an agent must not depend on the SQL text alone.
pub async fn connect(
    endpoint: &Endpoint,
    credentials: &Credentials,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    match endpoint {
        Endpoint::Sqlite { path } => crate::sqlite::connect(path).await,
        Endpoint::Postgres(server) => crate::postgres::connect(server, credentials, role).await,
        Endpoint::Mysql(server) => crate::mysql::connect(server, credentials, role).await,
    }
}

/// Opens the connection that writes one approved change. `expected` is the database the change was
/// reviewed on. Any other one is refused. On a server the endpoint and the credentials are those of
/// the account for changes, never those of the one that reads.
///
/// # Errors
/// Fails when the engine has no writer, the database is another one or cannot be written, or the
/// change or the account can do more than `rights` allows.
pub async fn open_writer(
    endpoint: &Endpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    rights: WriteRights,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    rights.cover(set.action)?;
    match endpoint {
        Endpoint::Sqlite { path } => crate::sqlite::open_writer(path, expected, set, limits).await,
        Endpoint::Postgres(server) => {
            crate::postgres::open_writer(server, credentials, expected, rights, set, limits).await
        }
        Endpoint::Mysql(server) => {
            crate::mysql::open_writer(server, credentials, expected, rights, set, limits).await
        }
    }
}

/// Signs in with the account for changes and asks the same as [`open_writer`] does before it
/// writes. Changes nothing.
///
/// # Errors
/// Says why the account could not be used for changes on the `expected` database.
pub async fn check_writer(
    endpoint: &Endpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    rights: WriteRights,
) -> Result<(), DriverError> {
    match endpoint {
        // A file has no accounts.
        Endpoint::Sqlite { .. } => Ok(()),
        Endpoint::Postgres(server) => {
            crate::postgres::check_writer(server, credentials, expected, rights).await
        }
        Endpoint::Mysql(server) => {
            crate::mysql::check_writer(server, credentials, expected, rights).await
        }
    }
}

/// What stands in the statement that creates an account with this password. PostgreSQL takes what it
/// would store itself, so the password reaches neither its log nor its list of running statements.
/// MySQL leaves passwords out of its log.
#[must_use]
pub fn password_to_send(dialect: Dialect, password: &Secret) -> Secret {
    match dialect {
        Dialect::Postgres => Secret::new(postgres_protocol::password::scram_sha_256(
            password.expose().as_bytes(),
        )),
        Dialect::Mysql | Dialect::Sqlite => password.clone(),
    }
}

/// Runs statements that make an account or take one away, signed in as somebody who may. It is the
/// one thing Mirno writes to a server besides an approved change, and only the save of a connection
/// asks for it.
///
/// # Errors
/// Fails when another database than `expected` answers or the server refuses a statement.
/// PostgreSQL has done nothing then. On MySQL each statement stands by itself, so the caller has to
/// take the account away.
pub async fn run_account_statements(
    endpoint: &Endpoint,
    credentials: &Credentials,
    expected: &ServerIdentity,
    statements: &AccountStatements,
) -> Result<(), DriverError> {
    let limit = Duration::from_millis(crate::limits::ACCOUNT_TIMEOUT_MS);
    let work = async {
        match endpoint {
            Endpoint::Sqlite { .. } => Err(DriverError::new(
                ErrorCode::CapabilityDisabled,
                "A file has no accounts.",
            )),
            Endpoint::Postgres(server) => {
                crate::postgres::run_account_statements(server, credentials, expected, statements)
                    .await
            }
            Endpoint::Mysql(server) => {
                crate::mysql::run_account_statements(server, credentials, expected, statements)
                    .await
            }
        }
    };
    tokio::time::timeout(limit, work)
        .await
        .unwrap_or_else(|_| Err(crate::stop::timed_out()))
}

/// Lets the engine undo a write that a stopped program left half done, as it would for any program
/// that opens the database next. Changes nothing when there is none.
///
/// # Errors
/// Fails when the database cannot be opened for writing.
pub async fn finish_interrupted_write(endpoint: &Endpoint) -> Result<(), DriverError> {
    match endpoint {
        Endpoint::Sqlite { path } => crate::sqlite::finish_interrupted_write(path).await,
        // A server does this on its own.
        Endpoint::Postgres(_) | Endpoint::Mysql(_) => Ok(()),
    }
}

/// Writes the sample shop, a small SQLite database with made-up data. Its orders end the day before
/// `today`. A file that is at `path` goes.
///
/// # Errors
/// Fails when the file cannot be written. Nothing is left of it then.
pub async fn write_sample(path: &Path, today: NaiveDate) -> Result<(), DriverError> {
    crate::sqlite::write_sample(path, today).await
}
