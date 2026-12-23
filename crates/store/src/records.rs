use mirno_contracts::{Actor, ConnectionId, Dialect, Environment, ProjectId};

/// Everything known about a connection except its credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionRecord {
    pub id: ConnectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub environment: Environment,
    pub dialect: Dialect,
    pub revision: u32,
    pub policy_version: u32,
    pub identity_fingerprint: Option<String>,
    /// Describes endpoint, environment, database, schema and restricted columns. A change bumps the revision.
    pub config_fingerprint: String,
    pub endpoint_label: String,
    pub database: String,
    pub schema: Option<String>,
    pub snapshot_at: Option<String>,
    pub restricted_columns: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionUpsert {
    pub record: ConnectionRecord,
    /// True when the revision moved and dependent grants must be invalidated.
    pub revision_bumped: bool,
}

/// A redacted audit event. It never holds SQL text, bound values or rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEvent {
    pub id: String,
    pub at: String,
    pub kind: String,
    pub actor: Actor,
    pub project_id: Option<ProjectId>,
    pub connection_id: Option<ConnectionId>,
    pub revision: Option<u32>,
    pub request_id: String,
    pub authorization: String,
    pub elapsed_ms: u32,
    pub rows: Option<u32>,
    pub outcome: String,
}
