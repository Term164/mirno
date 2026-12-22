use crate::DriverError;
use async_trait::async_trait;
use mirno_contracts::{
    Capabilities, CatalogTable, Cell, ExplainNode, QueryParam, ResultColumn, TruncationReason,
};
use std::{path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::mpsc;

/// Where to connect. Secrets are resolved by the store just before use.
#[derive(Debug, Clone)]
pub enum Endpoint {
    Sqlite { path: PathBuf },
}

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
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError>;
}

/// Opens a read-only session. Fails when read-only enforcement cannot be established.
pub async fn connect(
    endpoint: &Endpoint,
    role: SessionRole,
) -> Result<Box<dyn Session>, DriverError> {
    let _ = role;
    match endpoint {
        Endpoint::Sqlite { .. } => Err(DriverError::new(
            mirno_contracts::ErrorCode::CapabilityDisabled,
            "SQLite support is not built yet.",
        )),
    }
}
