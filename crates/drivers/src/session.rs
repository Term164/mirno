use crate::{Credentials, DriverError, Endpoint};
use async_trait::async_trait;
use mirno_contracts::{
    Capabilities, CatalogTable, Cell, ExplainNode, QueryParam, ResultColumn, TableRef,
    TruncationReason,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::mpsc;

/// Stable fingerprint of the server or file actually reached. Compared at every execution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerIdentity {
    pub fingerprint: String,
    pub server_version: String,
    pub database: String,
}

/// Every role is read-only. Writers belong to `mirno-changes` and do not exist yet.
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
    pub scope: ReadScope,
    /// The names the statement spells, as the SQL check read them. `None` when they are not
    /// known. A PostgreSQL agent session asks the server whether any of them is a function of the
    /// connection's schema, and refuses a statement whose names are unknown. Other engines and
    /// people's consoles do not use it.
    pub names: Option<StatementNames>,
}

/// What the SQL check read from a PostgreSQL statement's words.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StatementNames {
    /// Every word, keywords included (see `ReadStatement::identifiers`).
    pub all: Vec<String>,
    /// The words directly after a dot that may be calls (see `ReadStatement::after_dot`).
    pub after_dot: Vec<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DriverEvent {
    /// Always first, exactly once, even for an empty result.
    Columns(Vec<ResultColumn>),
    Rows(Vec<Vec<Cell>>),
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

#[async_trait]
pub trait Session: Send {
    fn identity(&self) -> &ServerIdentity;
    fn capabilities(&self) -> Capabilities;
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
    /// Returns the plan tree and the raw plan text. Never executes the statement.
    async fn explain(
        &mut self,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError>;
    /// As [`Session::explain`], for a statement whose names are given (see [`ReadQuery::names`]).
    /// Engines that do not look at names plan it as it is.
    async fn explain_with(
        &mut self,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        names: Option<StatementNames>,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        let _ = names;
        self.explain(sql, params, scope, timeout).await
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
