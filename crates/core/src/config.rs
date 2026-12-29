use crate::{
    Clock, SystemClock,
    help::{HelpHost, NoHelpHost},
    setup::{DriverHostKeyProbe, HostKeyProbe, SetupConfig},
};
use async_trait::async_trait;
use mirno_agents::AgentProvider;
use mirno_contracts::{
    AccessRequest, AgentReads, ChangeAction, ConnectionId, Dialect, Environment, OutcomeEvidence,
    Project, ProjectId, RowChange, TableRef,
    defaults::{Changes, Grants, Help, Limits, Pairing, Repository, Setup, defaults},
};
use mirno_drivers::{
    AccountStatements, ChangeSet, ChangeWriter, Credentials, Endpoint, Secret, ServerIdentity,
    Session, SessionRole, WriteLimits, WriteRights,
};
use mirno_link::Gateway;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

/// The account that makes approved changes. Reading never uses it.
#[derive(Debug, Clone)]
pub struct ChangeLogin {
    pub user: String,
    pub password: Option<Secret>,
}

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
    /// On a server, changes need an account of their own. Without one this connection only reads.
    pub change_login: Option<ChangeLogin>,
    /// File name or host and port, with a warning when it is reached unencrypted. Safe to show.
    pub endpoint_label: String,
    pub database: String,
    pub schema: Option<String>,
    pub snapshot_at: Option<String>,
    /// `(table, column)` pairs whose values agents and MCP clients can never read.
    pub restricted_columns: Vec<(String, String)>,
    pub agent_reads: AgentReads,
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
    /// What only the host knows for help: the system, the log and how to open a page.
    pub help: Arc<dyn HelpHost>,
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
            help: Arc::new(NoHelpHost),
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
    /// How long the access lasts, when one yes covers everything the agent reads in its
    /// conversation. `None` when the question is about what the request names.
    pub whole_conversation: Option<Duration>,
}

/// What the person is asked before a connection is removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovalPrompt {
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    /// File name or host and port. Never a user name.
    pub endpoint_label: String,
    /// Whether the database goes too. Only the sample's, which Mirno wrote itself.
    pub deletes_file: bool,
}

/// What the person is asked before a connection gets less protection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweringPrompt {
    pub project_name: String,
    pub connection_name: String,
    pub from: Environment,
    pub to: Environment,
}

/// What the person is asked before agents may read a connection without a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadingPrompt {
    pub project_name: String,
    pub connection_name: String,
    /// File name or host and port. Never a user name.
    pub endpoint_label: String,
    pub database: String,
    /// `table.column` of each column that stays hidden.
    pub hidden_columns: Vec<String>,
    /// Mirno makes its own accounts on that server too.
    pub makes_accounts: bool,
    /// Agents go on with each new copy that takes the place of this database.
    pub follows_replaced: bool,
}

/// What the person is asked before Mirno makes accounts on a server elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountsPrompt {
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    /// Host and port. Never a user name.
    pub endpoint_label: String,
    pub database: String,
}

/// What the person is asked before a program is paired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingPrompt {
    pub project_name: String,
    pub client_name: String,
}

/// Where the person is looking at a change when its dialog opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewedIn {
    /// The window of its own that production has.
    ReviewWindow,
    /// The tab of the change.
    MainWindow,
}

/// What the person is asked before a change is written. The rows and values are exactly the ones
/// that are applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangePrompt {
    /// The dialog belongs to this window and to no other.
    pub reviewed_in: ReviewedIn,
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    pub endpoint_label: String,
    pub database: String,
    pub table: TableRef,
    pub action: ChangeAction,
    /// All of them. A host shows as many as fit and says how many more there are.
    pub rows: Vec<RowChange>,
    /// What the person has to know besides the rows, such as a change without a condition.
    pub warnings: Vec<String>,
    /// Columns of rows to add that the database fills in. The rows leave them out.
    pub filled_in: Vec<String>,
    pub retention_days: u32,
    /// Whether this takes an earlier change back.
    pub is_revert: bool,
}

/// What the person is asked before an unknown outcome counts as known.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettlePrompt {
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    pub title: String,
    pub action: ChangeAction,
    pub rows: u32,
    /// What it will count as: saved, or not saved.
    pub saved: bool,
    pub evidence: Option<OutcomeEvidence>,
}

/// What the person is asked before the old and new values of a change are deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForgetPrompt {
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
    pub title: String,
    pub rows: u32,
    /// Then nothing is left to compare the rows with.
    pub outcome_unknown: bool,
}

/// Everything Mirno asks a person before it acts.
#[derive(Debug, Clone)]
pub enum Question {
    Access(AccessPrompt),
    Removal(RemovalPrompt),
    Lowering(LoweringPrompt),
    Reading(ReadingPrompt),
    Accounts(AccountsPrompt),
    Pairing(PairingPrompt),
    Change(ChangePrompt),
    Settlement(SettlePrompt),
    Forgetting(ForgetPrompt),
}

/// A surface the renderer cannot reach, such as a native dialog.
#[async_trait]
pub trait TrustedConfirmation: Send + Sync {
    /// Whether the person said yes to exactly this question. A host that cannot show a question
    /// answers `false`.
    async fn confirm(&self, question: Question) -> bool;

    /// Whether [`Question::Change`] shows the change to a person and waits for the answer. Where it
    /// does not, the review window is the only place to decide, so no environment goes without it.
    fn shows_changes(&self) -> bool {
        false
    }
}

/// Opens read-only sessions, and the writer of one approved change. The default is
/// `mirno_drivers`; tests substitute their own.
#[async_trait]
pub trait Connector: Send + Sync {
    /// See [`mirno_drivers::connect_limit`]. Each part of connecting gives up by itself and says
    /// what was slow, so this is only for one that does not.
    fn connect_limit(&self, endpoint: &Endpoint) -> Duration {
        mirno_drivers::connect_limit(endpoint)
    }

    async fn connect(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, mirno_drivers::DriverError>;

    /// See [`mirno_drivers::open_writer`]. Only an approved change gets here.
    async fn open_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
        set: ChangeSet,
        limits: WriteLimits,
    ) -> Result<Box<dyn ChangeWriter>, mirno_drivers::DriverError>;

    /// See [`mirno_drivers::check_writer`]. Writes nothing.
    async fn check_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
    ) -> Result<(), mirno_drivers::DriverError>;

    /// See [`mirno_drivers::run_account_statements`]. Only a save that was asked to make accounts
    /// gets here.
    async fn run_account_statements(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        statements: &AccountStatements,
    ) -> Result<(), mirno_drivers::DriverError>;

    /// See [`mirno_drivers::finish_interrupted_write`].
    async fn finish_interrupted_write(
        &self,
        endpoint: &Endpoint,
    ) -> Result<(), mirno_drivers::DriverError>;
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

    async fn open_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
        set: ChangeSet,
        limits: WriteLimits,
    ) -> Result<Box<dyn ChangeWriter>, mirno_drivers::DriverError> {
        mirno_drivers::open_writer(endpoint, credentials, expected, rights, set, limits).await
    }

    async fn check_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
    ) -> Result<(), mirno_drivers::DriverError> {
        mirno_drivers::check_writer(endpoint, credentials, expected, rights).await
    }

    async fn run_account_statements(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        statements: &AccountStatements,
    ) -> Result<(), mirno_drivers::DriverError> {
        mirno_drivers::run_account_statements(endpoint, credentials, expected, statements).await
    }

    async fn finish_interrupted_write(
        &self,
        endpoint: &Endpoint,
    ) -> Result<(), mirno_drivers::DriverError> {
        mirno_drivers::finish_interrupted_write(endpoint).await
    }
}

/// Behaviour that normally comes from `config/defaults.json` and the real drivers.
#[derive(Clone)]
pub struct ServiceOptions {
    pub limits: Limits,
    pub grants: Grants,
    pub setup: Setup,
    pub pairing: Pairing,
    pub changes: Changes,
    pub help: Help,
    pub repository: Repository,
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
            changes: defaults.changes,
            help: defaults.help,
            repository: defaults.product.repository,
            connector: Arc::new(DriverConnector),
            host_keys: Arc::new(DriverHostKeyProbe),
        }
    }
}
