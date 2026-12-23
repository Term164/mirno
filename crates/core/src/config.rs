use crate::{
    Clock, SystemClock,
    setup::{DriverHostKeyProbe, HostKeyProbe, SetupConfig},
};
use async_trait::async_trait;
use mirno_agents::AgentProvider;
use mirno_contracts::{
    AccessRequest, ConnectionId, Dialect, Environment, Project, ProjectId,
    defaults::{Grants, Limits, Pairing, Setup, defaults},
};
use mirno_drivers::{Credentials, Endpoint, Session, SessionRole};
use mirno_link::Gateway;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Configuration of one connection. Secrets print as a placeholder and are never stored.
#[derive(Debug, Clone)]
pub struct ConnectionSeed {
    pub connection_id: ConnectionId,
    pub project_id: ProjectId,
    pub name: String,
    pub environment: Environment,
    pub dialect: Dialect,
    pub endpoint: Endpoint,
    pub credentials: Credentials,
    /// File name or host and port, safe to show.
    pub endpoint_label: String,
    pub database: String,
    pub schema: Option<String>,
    pub snapshot_at: Option<String>,
    /// `(table, column)` pairs whose values agents and MCP clients can never read.
    pub restricted_columns: Vec<(String, String)>,
}

pub struct ServiceConfig {
    pub data_dir: PathBuf,
    pub app_version: String,
    /// Security and audit time: grant expiry, access requests, queries and audit events.
    pub clock: Arc<dyn Clock>,
    /// Time shown to agents in their prompts. Never used for any security decision.
    pub agent_clock: Arc<dyn Clock>,
    pub projects: Vec<Project>,
    pub connections: Vec<ConnectionSeed>,
    pub providers: Vec<Arc<dyn AgentProvider>>,
    /// The only path to a grant. See [`TrustedConfirmation`].
    pub confirmation: Arc<dyn TrustedConfirmation>,
    /// Credential store, windows, file dialogs and the endpoints this host will talk to.
    pub setup: SetupConfig,
    /// The link other programs reach Mirno through. A host that opens none pairs with nobody.
    pub gateway: Arc<Gateway>,
}

impl ServiceConfig {
    /// What every host needs. It holds no projects, connections or agents yet: those a person
    /// adds come from the data folder, and a host adds its own to the lists.
    #[must_use]
    pub fn new(
        data_dir: &Path,
        app_version: &str,
        confirmation: Arc<dyn TrustedConfirmation>,
        setup: SetupConfig,
    ) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            app_version: app_version.to_owned(),
            clock: Arc::new(SystemClock),
            agent_clock: Arc::new(SystemClock),
            projects: Vec::new(),
            connections: Vec::new(),
            providers: Vec::new(),
            confirmation,
            setup,
            gateway: Arc::new(Gateway::closed(
                "This build cannot be reached by other programs.",
            )),
        }
    }
}

/// Everything the person is shown in the native confirmation. Built by the service, never by
/// the renderer, apart from the validated column names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPrompt {
    pub request: AccessRequest,
    /// The agent or program that asks, by the name the window shows.
    pub asker_name: String,
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    pub denied_columns: Vec<String>,
}

/// What the person is asked before a connection is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalPrompt {
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    /// File name or host and port. Never a user name.
    pub endpoint_label: String,
}

/// What the person is asked before a connection gets less protection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweringPrompt {
    pub project_name: String,
    pub connection_name: String,
    pub from: Environment,
    pub to: Environment,
}

/// What the person is asked before a program is paired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingPrompt {
    pub project_name: String,
    pub client_name: String,
}

/// A surface the renderer cannot reach, such as a native dialog. Only `true` allows the change.
///
/// The questions added after access have a default of "no", so a host that does not implement
/// one refuses the change instead of allowing it.
#[async_trait]
pub trait TrustedConfirmation: Send + Sync {
    async fn confirm_access(&self, prompt: AccessPrompt) -> bool;

    async fn confirm_removal(&self, _prompt: RemovalPrompt) -> bool {
        false
    }

    async fn confirm_lowering(&self, _prompt: LoweringPrompt) -> bool {
        false
    }

    async fn confirm_pairing(&self, _prompt: PairingPrompt) -> bool {
        false
    }
}

/// Opens read-only sessions. The default is `mirno_drivers::connect`; tests substitute their own.
#[async_trait]
pub trait Connector: Send + Sync {
    async fn connect(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, mirno_drivers::DriverError>;
}

pub struct DriverConnector;

#[async_trait]
impl Connector for DriverConnector {
    async fn connect(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, mirno_drivers::DriverError> {
        mirno_drivers::connect(endpoint, credentials, role).await
    }
}

/// Behaviour that normally comes from `config/defaults.json` and the real drivers.
#[derive(Clone)]
pub struct ServiceOptions {
    pub limits: Limits,
    pub grants: Grants,
    pub setup: Setup,
    pub pairing: Pairing,
    pub connector: Arc<dyn Connector>,
    /// Reads an SSH host's key for a check. See [`DriverHostKeyProbe`].
    pub host_keys: Arc<dyn HostKeyProbe>,
}

impl ServiceOptions {
    #[must_use]
    pub fn standard() -> Self {
        let defaults = defaults().clone();
        Self {
            limits: defaults.limits,
            grants: defaults.grants,
            setup: defaults.setup,
            pairing: defaults.pairing,
            connector: Arc::new(DriverConnector),
            host_keys: Arc::new(DriverHostKeyProbe),
        }
    }
}
