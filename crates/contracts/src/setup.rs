//! The trusted setup surface: adding, checking, editing and removing connections.
//!
//! Setup is a separate contract on purpose. The ordinary [`crate::Request`] and every agent tool
//! carry no credential, and no response or event anywhere carries one. A secret travels one way:
//! setup window, service, operating system credential store. The service answers only with a
//! [`SecretState`], never with the value.
//!
//! Only a window labelled `setup` may send these requests, through its own command. The ordinary
//! window can do one thing about setup: ask the host to open that window
//! ([`crate::Request::OpenSetup`]).

use crate::{
    AgentReads, Connection, ConnectionId, Dialect, Environment, Project, ProjectId, ServiceError,
    contract,
};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Text that is never printed. `Debug` shows a placeholder and there is no `Display`.
///
/// It exists in this contract only to carry a typed password or passphrase into the service. It
/// appears in no response and no event.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema, ts_rs::TS)]
#[serde(transparent)]
#[ts(export)]
pub struct SecretText(String);

impl SecretText {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Hands out the value. Call it only where the value enters a connection attempt or the
    /// credential store.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretText(hidden)")
    }
}

contract! {
    pub struct SetupRequestEnvelope { pub protocol: u32, pub request_id: String, pub request: SetupRequest }
}

contract! {
    pub struct SetupResponseEnvelope { pub protocol: u32, pub request_id: String, pub outcome: SetupOutcome }
}

contract! {
    #[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
    pub enum SetupOutcome { Ok { response: Box<SetupResponse> }, Error { error: ServiceError } }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum FilePurpose { SqliteFile, CaFile, SshKeyFile }
}

contract! {
    /// What to do with one secret when saving or checking.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum SecretChange {
        /// Leave what is stored as it is. For a new connection this means no secret. Refused when
        /// the host, port or user changed, because a stored secret belongs to the account it was
        /// typed for.
        Keep,
        /// Forget the stored secret.
        Clear,
        Set { value: SecretText },
    }
}

contract! {
    /// The only place a secret enters the service. Never returned.
    #[derive(Eq)]
    pub struct DraftSecrets {
        pub password: SecretChange,
        /// Of the account in `DraftServer::change_user`.
        pub change_password: SecretChange,
        pub ssh_passphrase: SecretChange,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum DraftTls {
        /// Verifies the certificate chain and host name. There is no "encrypt without checking".
        Verify { ca_file: Option<String> },
        /// No encryption. Allowed only when the server is on a loopback address.
        LoopbackOnly,
        /// No encryption, to a server anywhere. Only a person chooses it, for a server that offers
        /// none. Whoever is on the way can read and change what is sent.
        Unencrypted,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum DraftSshAuth { Agent, KeyFile { path: String } }
}

contract! {
    #[derive(Eq)]
    pub struct DraftSsh {
        pub host: String,
        pub port: u16,
        pub user: String,
        /// The pinned host key as `SHA256:` and 43 base64 characters. Empty until the person has
        /// accepted the key a check returned. A connection cannot be saved without it.
        pub host_key: Option<String>,
        pub auth: DraftSshAuth,
    }
}

contract! {
    #[derive(Eq)]
    pub struct DraftServer {
        pub host: String,
        pub port: u16,
        pub database: String,
        /// PostgreSQL only. Empty means `public`. MySQL uses the database.
        pub schema: Option<String>,
        pub user: String,
        /// Another account of the same server, used only to make a change the person approved.
        /// Without one this connection only reads.
        pub change_user: Option<String>,
        pub tls: DraftTls,
        pub ssh: Option<DraftSsh>,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum DraftEndpoint {
        /// An absolute path to a SQLite file. The database name is the file name.
        Sqlite { path: String },
        Postgres { server: DraftServer },
        Mysql { server: DraftServer },
    }
}

contract! {
    #[derive(Eq)]
    pub struct RestrictedColumn { pub table: String, pub column: String }
}

contract! {
    /// Everything about a connection except its secrets. The same shape is loaded, checked and saved.
    #[derive(Eq)]
    pub struct ConnectionDraft {
        /// `None` for a new connection.
        pub connection_id: Option<ConnectionId>,
        /// A new connection needs a project. An existing connection keeps its own.
        pub project_id: Option<ProjectId>,
        /// The revision this draft was loaded from. A save refuses when the connection moved on.
        pub base_revision: Option<u32>,
        pub name: String,
        /// New drafts start as `unclassified`, which is treated like production. Only the
        /// person's own choice changes it.
        pub environment: Environment,
        pub endpoint: DraftEndpoint,
        /// Refused as `withoutAsking` unless the environment is `local`.
        #[serde(default)]
        pub agent_reads: AgentReads,
        /// Values of these columns never reach agents or MCP clients.
        pub restricted_columns: Vec<RestrictedColumn>,
        /// A database that was dropped and created again under the same name on the same server takes
        /// the place of the known one without a question. PostgreSQL only, and refused where
        /// production's rules apply. Access of agents ends each time.
        #[serde(default)]
        pub follows_replaced: bool,
    }
}

contract! {
    /// Whether a secret is held, never the secret.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum SecretState {
        NotSet,
        /// In the operating system's credential store.
        Stored,
        /// In memory until Mirno quits.
        SessionOnly,
        /// Expected but not found, for example after a restart for a session-only secret. The
        /// connection cannot log in until the person enters it again.
        Missing,
        /// Expected, but the credential store could not be read, for example because it is
        /// locked. The secret may be fine. Unlock the store and try again.
        Unavailable,
    }
}

contract! {
    #[derive(Eq, Copy)]
    pub struct SecretStates {
        pub password: SecretState,
        pub change_password: SecretState,
        pub ssh_passphrase: SecretState,
    }
}

contract! {
    /// Whether the operating system's credential store can be used.
    #[derive(Eq)]
    pub struct SecureStorage {
        pub available: bool,
        /// Readable reason when it is not. Offer "keep for this session only" then.
        pub reason: Option<String>,
    }
}

contract! {
    /// Limits the window enforces for early feedback. The service enforces them again.
    #[derive(Eq)]
    pub struct SetupLimits {
        pub name_max_chars: usize,
        pub project_name_max_chars: usize,
        pub host_max_chars: usize,
        pub identifier_max_chars: usize,
        pub user_max_chars: usize,
        pub path_max_chars: usize,
            /// Longest password or passphrase.
        pub entry_max_chars: usize,
        pub restricted_columns_max: usize,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum CheckStepKind {
        /// The SQLite file exists and is a regular file.
        File,
        /// The loopback rule for unencrypted connections.
        Transport,
        SshHostKey,
        /// Reaching or signing in to the SSH host, after its key was accepted.
        Ssh,
        Tls,
        Login,
        /// The server answered, but the database or schema is not available to the account.
        Database,
        /// The network or the server's port: name, route, refusal, timeout.
        Connect,
        Catalog,
        Identity,
        AgentAccess,
        /// Signing in as the account for changes, and what that account may do.
        ChangeAccount,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum StepStatus {
        Passed,
        /// It worked, with a limit the person should know about.
        Warning,
        Failed,
        /// The person must decide, for example accept an SSH host key.
        NeedsConfirmation,
        /// Not reached because an earlier step stopped the check.
        Skipped,
    }
}

contract! {
    #[derive(Eq)]
    pub struct CheckStep { pub step: CheckStepKind, pub status: StepStatus, pub message: String }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum CheckOutcome {
        /// Connected and read the catalog.
        Connected,
        /// Stopped before authentication until the person accepts the SSH host key.
        NeedsHostKey,
        Failed,
    }
}

contract! {
    /// The key an SSH host presented. Accepting it copies `fingerprint` into the draft.
    #[derive(Eq)]
    pub struct HostKeyFinding {
        pub algorithm: String,
        /// `SHA256:` and 43 base64 characters.
        pub fingerprint: String,
        /// Set when a key was pinned and the host now presents another. Accept only if the
        /// administrator confirms the change.
        pub pinned_fingerprint: Option<String>,
    }
}

contract! {
    #[derive(Eq)]
    pub struct ServerFacts { pub server_version: String, pub database: String }
}

contract! {
    /// Whether the server behind the endpoint is the one Mirno knew.
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum IdentityFinding {
        /// Not connected, so not compared.
        NotChecked,
        /// A new connection or a changed endpoint. The identity is learned again on first use.
        WillBeLearned,
        Same,
        /// The database was dropped and created again, and the draft says that the new copy is used.
        Replaced,
        /// The endpoint is the same but another database answered. Saving needs
        /// `acceptDatabase` with the report's `identityToken`.
        Different,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum AgentAccess {
        NotChecked,
        /// The account is a verified reader. Agents still need a grant.
        Allowed,
        /// One entry per reason the driver gave.
        Refused { reasons: Vec<String> },
    }
}

contract! {
    /// A script for the database administrator. Mirno never runs it.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum AccessScript {
        /// SQLite has no accounts.
        NotNeeded,
        /// SQL that creates an account. The password is a placeholder that is not valid SQL until
        /// the administrator replaces it.
        Script { sql: String, notes: Vec<String> },
        /// No script, with the reason. A script is never guessed.
        Unavailable { reason: String },
    }
}

contract! {
    /// Whether the login that was checked can make the accounts Mirno works with, so that a save
    /// may ask for them. It says nothing about the environment, which can forbid it.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum AccountCreation {
        /// Not connected, or a file, which has no accounts.
        NotChecked,
        Possible,
        Impossible { reason: String },
    }
}

contract! {
    /// The accounts a save made on the server. The connection signs in with them from now on.
    #[derive(Eq)]
    pub struct CreatedAccounts {
        /// The account that only reads.
        pub reader: String,
        /// The account for changes. `None` when the connection has one already, or the server
        /// gave none.
        pub change: Option<String>,
        /// Why the server gave none.
        pub change_refused: Option<String>,
    }
}

contract! {
    #[derive(Eq)]
    pub struct FoundColumn {
        pub name: String,
        /// The name reads like a password, a key or a code.
        pub looks_sensitive: bool,
    }
}

contract! {
    /// A name that tables and views of the database have, with the columns of all of them.
    #[derive(Eq)]
    pub struct FoundTable { pub name: String, pub columns: Vec<FoundColumn> }
}

contract! {
    #[derive(Eq)]
    pub struct CheckReport {
        pub outcome: CheckOutcome,
        /// In the order they ran, ending at the step that stopped the check.
        pub steps: Vec<CheckStep>,
        pub host_key: Option<HostKeyFinding>,
        pub server: Option<ServerFacts>,
        pub identity: IdentityFinding,
        /// Names the database that answered, when one did. Opaque: carry it into
        /// `acceptDatabase` and never show it. A save that accepts it binds to exactly this database.
        pub identity_token: Option<String>,
        pub agent_access: AgentAccess,
        pub account_creation: AccountCreation,
        /// The databases of this server that the login can open. `None` when the engine has no such
        /// list or it was not read. A PostgreSQL draft without a database is checked for this alone.
        pub databases: Option<Vec<String>>,
        /// Those of `databases` that appeared since a person last saw the list of this server.
        pub new_databases: Vec<String>,
        /// What a person can hide from agents. `None` when the definitions were not read.
        pub tables: Option<Vec<FoundTable>>,
        /// Creates an account that can only read.
        pub access_script: AccessScript,
        /// Creates an account for changes.
        pub change_script: AccessScript,
    }
}

contract! {
    /// Where the address and the login of picked databases come from.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum DatabaseSource {
        /// A server typed in the setup window. The draft's name is the name of the server, and its
        /// own database is ignored.
        New {
            draft: ConnectionDraft,
            secrets: DraftSecrets,
            keep_secrets_for_session_only: bool,
        },
        /// The server and login of a stored connection. What agents may do there and the hidden
        /// columns are taken over too, except reading without asking.
        Existing { connection_id: ConnectionId },
    }
}

contract! {
    /// A picked database that could not be saved.
    #[derive(Eq)]
    pub struct NotAdded { pub database: String, pub error: ServiceError }
}

contract! {
    /// The other databases of the server, by the names of their connections, after the address or
    /// the login of one of them changed.
    #[derive(Eq, Default)]
    pub struct SameServer { pub changed: Vec<String>, pub failed: Vec<String> }
}

contract! {
    /// Everything the setup window may ask for.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum SetupRequest {
        /// A new draft (no `connectionId`) or an existing connection's draft, without secrets.
        LoadDraft { project_id: Option<ProjectId>, connection_id: Option<ConnectionId> },
        /// Connects for real as the metadata role, within a deadline. Saves nothing.
        CheckDraft { draft: ConnectionDraft, secrets: DraftSecrets },
        /// Validates, then saves. Letting agents read a database on another computer without asking
        /// needs a native confirmation, and so does making accounts there.
        /// Changing the endpoint, user, TLS, SSH, secrets, environment, what agents may do or
        /// restricted columns moves the connection to a new revision: its grants end, its
        /// sessions close and its running queries stop. A new name alone does none of that.
        SaveDraft {
            draft: ConnectionDraft,
            secrets: DraftSecrets,
            /// The `identityToken` of a report that showed another database, after the person
            /// chose to use it. The service stores it as the database this connection expects, so
            /// whichever database answers later is compared with the one that was shown.
            accept_database: Option<String>,
            /// Keep new secrets in memory only. Needed when the credential store is unavailable.
            keep_secrets_for_session_only: bool,
            /// Signs in once with this login, makes an account that only reads and, where the
            /// connection has none, one for changes, and saves the connection with those. The
            /// login itself is not kept. Refused where production's rules apply. Nothing is saved
            /// and nothing stays on the server when the account that reads cannot be made.
            #[serde(default)]
            create_accounts: bool,
        },
        /// Adds one connection for each picked PostgreSQL database, grouped under their server. Asks
        /// nothing outside the window, so it lets no agent read without asking and makes no accounts.
        AddDatabases {
            source: DatabaseSource,
            databases: Vec<String>,
            /// Every name the person could pick from. One that is not among them counts as new.
            #[serde(default)]
            listed: Vec<String>,
        },
        /// Asks for a native confirmation, then removes the connection. Threads and artifacts
        /// stay readable as history, but nothing can run on them.
        RemoveConnection { connection_id: ConnectionId },
        CreateProject { name: String },
        RenameProject { project_id: ProjectId, name: String },
        /// Opens a native file dialog. The window gets the chosen path and nothing else.
        ChooseFile { purpose: FilePurpose },
        /// Asks the main window to come forward with this connection as the current one of its
        /// project. Changes nothing itself.
        ShowConnection { connection_id: ConnectionId },
    }
}

contract! {
    /// Each variant answers the request with the same `kind`.
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum SetupResponse {
        LoadDraft {
            draft: ConnectionDraft,
            secrets: SecretStates,
            /// The databases that other connections were picked for from the same server.
            same_server: Vec<String>,
            projects: Vec<Project>,
            limits: SetupLimits,
            secure_storage: SecureStorage,
        },
        CheckDraft { report: CheckReport },
        SaveDraft {
            connection: Connection,
            secrets: SecretStates,
            /// False for a rename: nothing was interrupted.
            revision_changed: bool,
            /// `same` when the database Mirno expects is known after the save: it stayed, or it is
            /// the one the person accepted. `willBeLearned` when the endpoint changed or nothing
            /// was known yet, so the next connection decides which database this is.
            identity: IdentityFinding,
            /// `None` when none were asked for.
            accounts: Option<CreatedAccounts>,
            /// `None` when nothing the databases of one server share has changed.
            same_server: Option<SameServer>,
        },
        /// Those before one that failed stay. Those after it were not tried.
        AddDatabases { added: Vec<Connection>, failed: Option<NotAdded> },
        RemoveConnection { connection_id: ConnectionId },
        CreateProject { project: Project },
        RenameProject { project: Project },
        /// `None` when the person closed the dialog.
        ChooseFile { path: Option<String> },
        ShowConnection { connection_id: ConnectionId },
    }
}

impl SetupRequestEnvelope {
    /// Rejects requests from an incompatible client before anything is interpreted.
    ///
    /// # Errors
    /// Returns `UnsupportedProtocol` when the version differs.
    pub fn check_protocol(&self) -> Result<(), ServiceError> {
        if self.protocol == crate::PROTOCOL_VERSION {
            Ok(())
        } else {
            Err(ServiceError::new(
                crate::ErrorCode::UnsupportedProtocol,
                format!(
                    "Protocol {} is not supported. This build uses {}.",
                    self.protocol,
                    crate::PROTOCOL_VERSION
                ),
            ))
        }
    }
}

impl SetupResponseEnvelope {
    #[must_use]
    pub fn from_result(request_id: String, result: Result<SetupResponse, ServiceError>) -> Self {
        let outcome = match result {
            Ok(response) => SetupOutcome::Ok {
                response: Box::new(response),
            },
            Err(error) => SetupOutcome::Error { error },
        };
        Self {
            protocol: crate::PROTOCOL_VERSION,
            request_id,
            outcome,
        }
    }
}

impl DraftEndpoint {
    #[must_use]
    pub fn dialect(&self) -> Dialect {
        match self {
            Self::Sqlite { .. } => Dialect::Sqlite,
            Self::Postgres { .. } => Dialect::Postgres,
            Self::Mysql { .. } => Dialect::Mysql,
        }
    }
}
