use crate::{ConnectionId, ProjectId, ServerId, ServiceError, contract};

contract! {
    #[derive(Eq, Copy, Hash)]
    #[serde(rename_all = "camelCase")]
    pub enum Dialect { Sqlite, Postgres, Mysql }
}

contract! {
    /// Unclassified connections are treated like production.
    #[derive(Eq, Copy, Hash)]
    #[serde(rename_all = "camelCase")]
    pub enum Environment { Local, Sandbox, ProductionDump, Production, Unclassified }
}

impl Environment {
    /// What people call it, wherever it is shown outside the window.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::Sandbox => "Sandbox",
            Self::ProductionDump => "Production dump",
            Self::Production => "Production",
            Self::Unclassified => "Unknown",
        }
    }
}

contract! {
    /// What agents may do on a connection. The person decides it for each one.
    #[derive(Eq, Copy, Hash, Default)]
    #[serde(rename_all = "camelCase")]
    pub enum AgentReads {
        /// Agents in Mirno read every table without a question. Only for a local database, and
        /// only after a yes outside the window. Paired programs still ask.
        WithoutAsking,
        /// The person is asked before an agent or program reads anything.
        #[default]
        Ask,
        /// No agent or program can use the connection.
        Never,
    }
}

contract! {
    /// Immutable reference carried by every tab, job, result, tool call and proposal.
    #[derive(Eq, Hash)]
    pub struct Target {
        pub project_id: ProjectId,
        pub connection_id: ConnectionId,
        pub revision: u32,
        pub database: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[ts(optional)]
        pub schema: Option<String>,
    }
}

contract! {
    /// What the connection currently allows, shown separately from the environment name.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum Permission { ReadOnly, ReviewChanges, Restricted }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ConnectionStatus {
        Disconnected,
        Connecting,
        Connected { server_version: String },
        Indexing,
        Failed { error: ServiceError },
    }
}

contract! {
    /// A capability is either enforced or disabled with a reason people can read.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum Capability {
        Available,
        Disabled { reason: String },
    }
}

impl Capability {
    #[must_use]
    pub fn disabled(reason: impl Into<String>) -> Self {
        Self::Disabled {
            reason: reason.into(),
        }
    }
    #[must_use]
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
    /// Why it is not available.
    #[must_use]
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Available => None,
            Self::Disabled { reason } => Some(reason),
        }
    }
}

contract! {
    #[derive(Eq)]
    pub struct Capabilities {
        pub introspection: Capability,
        pub cancellation: Capability,
        pub safe_reads: Capability,
        pub explain: Capability,
        pub transactional_writes: Capability,
        pub recovery: Capability,
    }
}

contract! {
    /// The server that several connections were picked from. They share its address and login.
    #[derive(Eq)]
    pub struct SharedServer { pub id: ServerId, pub name: String }
}

contract! {
    #[derive(Eq)]
    pub struct Connection {
        pub id: ConnectionId,
        pub project_id: ProjectId,
        pub name: String,
        pub environment: Environment,
        pub dialect: Dialect,
        pub revision: u32,
        /// File name or host and port, led by "Unencrypted:" when others on the network can read
        /// along. Never includes a user name or secret.
        pub endpoint: String,
        pub database: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub schema: Option<String>,
        /// For dumps: when the snapshot was taken, as an RFC 3339 timestamp.
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub snapshot_at: Option<String>,
        /// Set when the database was picked from a server together with others.
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub server: Option<SharedServer>,
        /// When Mirno noticed that a new copy had taken the place of this database, as an RFC 3339
        /// timestamp. Rows and definitions from before it belong to the old copy. Until Mirno quits.
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub replaced_at: Option<String>,
        /// The server did not list this database when it was asked last.
        #[serde(default)]
        pub missing: bool,
        /// How many databases of its server appeared since a person last saw the list.
        #[serde(default)]
        pub new_on_server: u32,
        pub permission: Permission,
        #[serde(default)]
        pub agent_reads: AgentReads,
        /// True for a connection the person added. Only those can be edited or removed.
        #[serde(default)]
        pub user_defined: bool,
        pub status: ConnectionStatus,
        pub capabilities: Capabilities,
    }
}

contract! {
    #[derive(Eq)]
    pub struct Project {
        pub id: ProjectId,
        pub name: String,
        /// Seeds new tabs only. Existing work keeps its own target.
        pub default_connection_id: Option<ConnectionId>,
        pub sample_data: bool,
    }
}
