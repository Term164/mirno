use crate::EachSecret;
use mirno_contracts::{
    Actor, AgentReads, ClientId, ConnectionId, Dialect, DraftEndpoint, Environment, ProjectId,
    SharedServer,
};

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
    /// Describes endpoint, environment, database, schema, restricted columns and what agents may do. A change bumps the revision.
    pub config_fingerprint: String,
    pub endpoint_label: String,
    pub database: String,
    pub schema: Option<String>,
    pub snapshot_at: Option<String>,
    pub restricted_columns: Vec<(String, String)>,
    pub agent_reads: AgentReads,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionUpsert {
    pub record: ConnectionRecord,
    /// True when the revision moved and dependent grants must be invalidated.
    pub revision_bumped: bool,
}

/// A program a person paired. The key it shows is not known here, only its digest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientRecord {
    pub id: ClientId,
    pub project_id: ProjectId,
    pub name: String,
    pub key_digest: String,
    pub created_at: String,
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

/// Where a secret is kept. The value is never recorded here.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SecretHome {
    #[default]
    None,
    /// In the operating system's credential store.
    Keychain,
    /// In memory only. After a restart it is gone.
    Session,
}

/// What a person configured for a connection, without its secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserConnectionRecord {
    pub id: ConnectionId,
    pub endpoint: DraftEndpoint,
    /// Moves when credentials change or the person accepts a different database. Part of the
    /// configuration fingerprint, so any move starts a new revision.
    pub epoch: u32,
    pub homes: EachSecret<SecretHome>,
    /// The server it was picked from together with others.
    pub server: Option<SharedServer>,
    /// A new copy under the same name on the same server takes the place of the known database.
    pub follows_replaced: bool,
}
