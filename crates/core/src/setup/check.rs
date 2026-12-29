//! "Check" connects for real, as the metadata role, and says what it found step by step.

use crate::{
    ChangeLogin, Service,
    changes::write_rights,
    engine::EngineRules,
    restricted::RestrictedColumns,
    runtime::{ConnRuntime, is_new_copy},
    setup::{
        accounts::creation_of,
        databases::has_login_of,
        found::found_tables,
        script::{Purpose, ScriptInput, access_script},
        secrets::resolve_secrets,
        validate::{ValidDraft, endpoint_changed, to_endpoint, transport_problem, validate_draft},
    },
    util::{Guard, invalid},
};
use mirno_contracts::{
    AccountCreation, AgentAccess, Capability, CatalogTable, CheckOutcome, CheckReport, CheckStep,
    CheckStepKind, ConnectionDraft, DraftEndpoint, DraftSecrets, DraftServer, DraftSsh, DraftTls,
    ErrorCode, HostKeyFinding, IdentityFinding, ServerFacts, ServiceError, StepStatus,
};
use mirno_drivers::{
    Credentials, DriverError, Endpoint, FailureCategory, ServerIdentity, Session, SessionRole,
    WriteRights,
};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

/// Everything a check has learned so far. It outlives the check, so one that runs out of time still
/// reports the steps it finished.
struct Progress {
    steps: Vec<CheckStep>,
    current: CheckStepKind,
    host_key: Option<HostKeyFinding>,
    server: Option<ServerFacts>,
    identity: IdentityFinding,
    identity_token: Option<String>,
    agent_access: AgentAccess,
    account_creation: AccountCreation,
    databases: Option<Vec<String>>,
    new_databases: Vec<String>,
    catalog: Option<Vec<CatalogTable>>,
    outcome: CheckOutcome,
}

impl Progress {
    fn new() -> Self {
        Self {
            steps: Vec::new(),
            current: CheckStepKind::Connect,
            host_key: None,
            server: None,
            identity: IdentityFinding::NotChecked,
            identity_token: None,
            agent_access: AgentAccess::NotChecked,
            account_creation: AccountCreation::NotChecked,
            databases: None,
            new_databases: Vec::new(),
            catalog: None,
            outcome: CheckOutcome::Failed,
        }
    }
}

/// The accounts a check signs in with.
struct Logins {
    read: Credentials,
    change: Option<ChangeLogin>,
}

struct Findings(Mutex<Progress>);

impl Findings {
    fn new() -> Self {
        Self(Mutex::new(Progress::new()))
    }

    /// Names the step at work, which is the one to blame when time runs out.
    fn begin(&self, step: CheckStepKind) {
        self.0.guard().current = step;
    }

    fn add(&self, step: CheckStepKind, status: StepStatus, message: impl Into<String>) {
        self.0.guard().steps.push(CheckStep {
            step,
            status,
            message: message.into(),
        });
    }

    fn passed(&self, step: CheckStepKind, message: impl Into<String>) {
        self.add(step, StepStatus::Passed, message);
    }

    fn warned(&self, step: CheckStepKind, message: impl Into<String>) {
        self.add(step, StepStatus::Warning, message);
    }

    fn failed(&self, step: CheckStepKind, message: impl Into<String>) {
        self.add(step, StepStatus::Failed, message);
    }

    fn learn(&self, change: impl FnOnce(&mut Progress)) {
        change(&mut self.0.guard());
    }
}

/// Which step a failed connection belongs to. The drivers say it themselves; nothing here reads
/// message text.
pub(crate) fn classify_connect_failure(error: &DriverError) -> CheckStepKind {
    match error.category {
        FailureCategory::Ssh => CheckStepKind::Ssh,
        FailureCategory::Tls => CheckStepKind::Tls,
        FailureCategory::Login => CheckStepKind::Login,
        FailureCategory::Database => CheckStepKind::Database,
        FailureCategory::Transport | FailureCategory::Other => CheckStepKind::Connect,
    }
}

/// The key the saved connection has on file for this SSH host.
fn saved_host_key(existing: Option<&ConnRuntime>, host: &str, port: u16) -> Option<String> {
    let user = existing?.user.as_ref()?;
    let (DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server }) = &user.endpoint
    else {
        return None;
    };
    let ssh = server.ssh.as_ref()?;
    (ssh.port == port && ssh.host.eq_ignore_ascii_case(host))
        .then(|| ssh.host_key.clone())
        .flatten()
}

/// Whether the draft names no PostgreSQL database, so the check is there to list them. It then gets
/// one to sign in to. A schema belongs to a database that is not chosen yet.
fn lists_databases(draft: &mut ConnectionDraft, first: &str) -> bool {
    let DraftEndpoint::Postgres { server } = &mut draft.endpoint else {
        return false;
    };
    if !server.database.trim().is_empty() {
        return false;
    }
    first.clone_into(&mut server.database);
    server.schema = None;
    true
}

impl Service {
    pub(crate) fn permit_endpoint(&self, valid: &ValidDraft) -> Result<(), ServiceError> {
        let endpoint = to_endpoint(&valid.endpoint);
        Ok(self.setup.config.endpoints.permit(&endpoint)?)
    }

    /// The connection a draft edits, when it names one.
    pub(crate) fn editable_runtime(
        &self,
        valid: &ValidDraft,
    ) -> Result<Option<Arc<ConnRuntime>>, ServiceError> {
        let Some(id) = &valid.connection_id else {
            return Ok(None);
        };
        let rt = self.runtime(id)?;
        if rt.user.is_none() {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "This connection comes with Mirno and cannot be edited.",
            ));
        }
        if rt.seed.dialect != valid.dialect() {
            return Err(invalid(
                "The engine of a connection cannot change. Add a new connection to use another engine.",
            ));
        }
        Ok(Some(rt))
    }

    pub(crate) async fn check_draft(
        self: &Arc<Self>,
        draft: ConnectionDraft,
        secrets: DraftSecrets,
    ) -> Result<CheckReport, ServiceError> {
        let limits = &self.setup.limits;
        let mut draft = draft;
        let lists = lists_databases(&mut draft, &limits.postgres_first_database);
        let valid = validate_draft(&draft, limits, &self.setup.data_dir)?;
        self.permit_endpoint(&valid)?;
        let existing = self.editable_runtime(&valid)?;
        let mut plan = resolve_secrets(
            existing.as_deref(),
            &valid,
            &secrets,
            false,
            limits.entry_max_chars,
        )?;
        // A store that was locked at start may be open now. Read again, as a save does.
        if let Some(id) = &valid.connection_id {
            self.reload_unloaded(id, &mut plan).await;
        }
        let permit = Arc::clone(&self.setup.checks)
            .try_acquire_owned()
            .map_err(|_| {
                ServiceError::new(
                    ErrorCode::Busy,
                    "Other checks are still running. Try again in a moment.",
                )
            })?;
        let found = Findings::new();
        let deadline = Duration::from_millis(limits.check_deadline_ms);
        let (credentials, change_login) = plan.logins(&valid.endpoint);
        let logins = Logins {
            read: credentials,
            change: change_login,
        };
        let run = self.run_check(&valid, &logins, existing.as_deref(), lists, &found);
        if tokio::time::timeout(deadline, run).await.is_err() {
            let current = found.0.guard().current;
            found.failed(
                current,
                format!(
                    "The check ran out of time after {} seconds.",
                    limits.check_deadline_ms / 1000
                ),
            );
        }
        drop(permit);
        Ok(self.report_from(&valid, found))
    }

    fn report_from(&self, valid: &ValidDraft, found: Findings) -> CheckReport {
        let progress = found.0.into_inner().unwrap_or_else(PoisonError::into_inner);
        let schema = EngineRules::of(valid.dialect())
            .default_schema(valid.schema().as_deref(), &valid.database());
        let known_users: Vec<&str> = valid
            .server()
            .into_iter()
            .flat_map(|server| [Some(&server.user), server.change_user.as_ref()])
            .flatten()
            .map(String::as_str)
            .collect();
        let script_for = |purpose| {
            access_script(&ScriptInput {
                purpose,
                dialect: valid.dialect(),
                database: &valid.database(),
                schema: &schema,
                known_users: &known_users,
                restricted: &RestrictedColumns::new(&valid.restricted),
                catalog: progress.catalog.as_deref(),
                limits: &self.setup.limits,
            })
        };
        let (access_script, change_script) = (
            script_for(Purpose::Read),
            script_for(Purpose::Change(write_rights(valid.environment))),
        );
        CheckReport {
            outcome: progress.outcome,
            steps: progress.steps,
            host_key: progress.host_key,
            server: progress.server,
            identity: progress.identity,
            identity_token: progress.identity_token,
            agent_access: progress.agent_access,
            account_creation: progress.account_creation,
            databases: progress.databases,
            new_databases: progress.new_databases,
            tables: progress
                .catalog
                .as_deref()
                .map(|catalog| found_tables(catalog, &self.setup.limits.sensitive_column_names)),
            access_script,
            change_script,
        }
    }

    async fn run_check(
        &self,
        valid: &ValidDraft,
        logins: &Logins,
        existing: Option<&ConnRuntime>,
        lists: bool,
        found: &Findings,
    ) {
        let endpoint = to_endpoint(&valid.endpoint);
        let ready = match &valid.endpoint {
            DraftEndpoint::Sqlite { path } => self.check_file(path, found).await,
            DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
                Self::check_transport(valid, server, found)
                    && match &server.ssh {
                        Some(ssh) => {
                            let limit = self.connector.connect_limit(&endpoint);
                            self.check_host_key(ssh, existing, limit, found).await
                        }
                        None => true,
                    }
            }
        };
        if !ready {
            return;
        }
        found.begin(CheckStepKind::Connect);
        let timeout = self.connector.connect_limit(&endpoint);
        let connected = tokio::time::timeout(
            timeout,
            self.connector
                .connect(&endpoint, &logins.read, SessionRole::Metadata),
        )
        .await;
        let mut session = match connected {
            Ok(Ok(session)) => session,
            Ok(Err(error)) => {
                let step = classify_connect_failure(&error);
                let message = if lists && step == CheckStepKind::Database {
                    format!(
                        "{} Mirno signs in to {} to list the databases. Enter the name of a database that this login can open instead.",
                        error.message, self.setup.limits.postgres_first_database
                    )
                } else {
                    error.message
                };
                found.failed(step, message);
                return;
            }
            Err(_) => {
                found.failed(CheckStepKind::Connect, "The server did not answer in time.");
                return;
            }
        };
        if lists {
            return self.only_list(valid, session.as_mut(), found).await;
        }
        self.after_connect(valid, existing, session.as_mut(), found)
            .await;
        if let Some(login) = &logins.change {
            let credentials = Credentials {
                password: login.password.clone(),
                ssh_passphrase: logins.read.ssh_passphrase.clone(),
            };
            self.check_change_account(
                &endpoint.for_user(&login.user),
                &credentials,
                session.identity(),
                write_rights(valid.environment),
                found,
            )
            .await;
        }
    }

    /// Signs in as the account for changes and looks at what it may do. Writes nothing. A problem
    /// is a warning, because this connection can still read.
    async fn check_change_account(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        rights: WriteRights,
        found: &Findings,
    ) {
        found.begin(CheckStepKind::ChangeAccount);
        let timeout = self.connector.connect_limit(endpoint);
        let checked = tokio::time::timeout(
            timeout,
            self.connector
                .check_writer(endpoint, credentials, expected, rights),
        )
        .await;
        let problem = match checked {
            Ok(Ok(())) => {
                return found.passed(
                    CheckStepKind::ChangeAccount,
                    "Mirno can use this account for changes you approve.",
                );
            }
            Ok(Err(error)) => error.message,
            Err(_) => "The server did not answer in time.".to_owned(),
        };
        found.warned(
            CheckStepKind::ChangeAccount,
            format!("Changes will not work with this account. {problem}"),
        );
    }

    async fn check_file(&self, path: &str, found: &Findings) -> bool {
        found.begin(CheckStepKind::File);
        match tokio::fs::metadata(path).await {
            Ok(meta) if meta.is_file() => {
                found.passed(CheckStepKind::File, "File found.");
                true
            }
            Ok(_) => {
                found.failed(CheckStepKind::File, "That path is not a file.");
                false
            }
            Err(_) => {
                found.failed(
                    CheckStepKind::File,
                    "There is no file at that path, or Mirno cannot read it.",
                );
                false
            }
        }
    }

    /// The rule that a server elsewhere is reached without encryption only when a person chose that.
    fn check_transport(valid: &ValidDraft, server: &DraftServer, found: &Findings) -> bool {
        found.begin(CheckStepKind::Transport);
        if let Some(problem) = transport_problem(valid) {
            found.failed(CheckStepKind::Transport, problem);
            return false;
        }
        let message = match server.tls {
            DraftTls::Verify { .. } => {
                "Encrypted. Mirno verifies the certificate and the host name."
            }
            DraftTls::LoopbackOnly if server.ssh.is_some() => {
                "SSH encrypts the way to its host. From there it is not encrypted, which is allowed because the server is on that host."
            }
            DraftTls::LoopbackOnly => {
                "Not encrypted. That is allowed here because the server is on this machine."
            }
            DraftTls::Unencrypted => {
                found.warned(
                    CheckStepKind::Transport,
                    if server.ssh.is_some() {
                        "Not encrypted between the SSH host and the server. Others on that network can read and change what is sent."
                    } else {
                        "Not encrypted. Others on the network can read and change what is sent."
                    },
                );
                return true;
            }
        };
        found.passed(CheckStepKind::Transport, message);
        true
    }

    /// Compares the key the SSH server presents with the one on file. `false` stops the check.
    async fn check_host_key(
        &self,
        ssh: &DraftSsh,
        existing: Option<&ConnRuntime>,
        limit: Duration,
        found: &Findings,
    ) -> bool {
        found.begin(CheckStepKind::SshHostKey);
        // A draft without a key is not a first meeting when the saved connection has one.
        let on_file = ssh
            .host_key
            .clone()
            .or_else(|| saved_host_key(existing, &ssh.host, ssh.port));
        let probe = tokio::time::timeout(
            limit,
            self.setup
                .host_keys
                .probe(&ssh.host, ssh.port, on_file.as_deref()),
        )
        .await;
        let seen = match probe {
            Ok(Ok(seen)) => seen,
            Ok(Err(error)) => {
                found.failed(CheckStepKind::SshHostKey, error.message);
                return false;
            }
            Err(_) => {
                found.failed(
                    CheckStepKind::SshHostKey,
                    "The SSH server did not answer in time.",
                );
                return false;
            }
        };
        match &ssh.host_key {
            Some(pinned) if *pinned == seen.fingerprint => {
                found.passed(
                    CheckStepKind::SshHostKey,
                    "The SSH server presents the key Mirno has on file.",
                );
                true
            }
            _ => {
                let same = on_file.as_ref() == Some(&seen.fingerprint);
                let known = on_file.filter(|_| !same);
                let message = if same {
                    "The SSH server presents the key this connection was saved with. Accept it to keep using it."
                } else if known.is_some() {
                    "The SSH server presents a different key than the one on file. Accept it only if your administrator changed the key."
                } else {
                    "This is the first time Mirno sees this SSH server. Compare its fingerprint with the one your administrator gave you, then accept it."
                };
                found.add(
                    CheckStepKind::SshHostKey,
                    StepStatus::NeedsConfirmation,
                    message,
                );
                found.learn(|progress| {
                    progress.host_key = Some(HostKeyFinding {
                        algorithm: seen.algorithm,
                        fingerprint: seen.fingerprint,
                        pinned_fingerprint: known,
                    });
                    progress.outcome = CheckOutcome::NeedsHostKey;
                });
                false
            }
        }
    }

    fn signed_in(valid: &ValidDraft, found: &Findings) {
        match valid.server() {
            Some(server) => {
                if matches!(server.tls, DraftTls::Verify { .. }) {
                    found.passed(
                        CheckStepKind::Tls,
                        "The certificate and the host name check out.",
                    );
                }
                found.passed(CheckStepKind::Login, "Signed in.");
            }
            None => found.passed(CheckStepKind::Connect, "Opened the file read-only."),
        }
    }

    /// The databases that a connection can be made for. Names it would refuse are left out.
    async fn read_databases(
        &self,
        valid: &ValidDraft,
        session: &mut dyn Session,
    ) -> Result<Option<Vec<String>>, String> {
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        let rules = self.setup.rules();
        match tokio::time::timeout(timeout, session.databases(timeout)).await {
            Ok(Ok(found)) => Ok(found.map(|names| {
                names
                    .into_iter()
                    .filter(|name| {
                        rules
                            .namespace("database", name, valid.dialect())
                            .is_ok_and(|usable| usable == *name)
                    })
                    .collect()
            })),
            Ok(Err(error)) => Err(error.message),
            Err(_) => Err("The server did not answer in time.".to_owned()),
        }
    }

    /// Signed in without a database of the person's: says which ones there are, and nothing about
    /// the one that was only a way in.
    async fn only_list(&self, valid: &ValidDraft, session: &mut dyn Session, found: &Findings) {
        Self::signed_in(valid, found);
        found.begin(CheckStepKind::Database);
        match self.read_databases(valid, session).await {
            Ok(Some(names)) if !names.is_empty() => {
                found.passed(CheckStepKind::Database, "Choose the databases you want.");
                found.learn(|progress| {
                    progress.databases = Some(names);
                    progress.outcome = CheckOutcome::Connected;
                });
            }
            Ok(_) => found.failed(
                CheckStepKind::Database,
                "This login cannot open any database on the server.",
            ),
            Err(reason) => found.failed(
                CheckStepKind::Database,
                format!("The databases could not be listed. {reason} Enter the name of one."),
            ),
        }
    }

    async fn after_connect(
        &self,
        valid: &ValidDraft,
        existing: Option<&ConnRuntime>,
        session: &mut dyn Session,
        found: &Findings,
    ) {
        let identity = session.identity().clone();
        Self::signed_in(valid, found);
        found.learn(|progress| {
            progress.outcome = CheckOutcome::Connected;
            progress.identity_token = Some(identity.fingerprint.clone());
            progress.server = Some(ServerFacts {
                server_version: identity.server_version.clone(),
                database: identity.database.clone(),
            });
        });
        self.read_catalog(session, found).await;
        found.begin(CheckStepKind::Identity);
        self.compare_identity(valid, existing, &identity, found);
        found.begin(CheckStepKind::AgentAccess);
        Self::check_agent_access(session, found);
        if valid.server().is_some() {
            found.learn(|progress| progress.account_creation = creation_of(valid, session));
            // Only an offer to add more, so a server that does not say is no problem.
            if let Ok(names) = self.read_databases(valid, session).await {
                let new = match (existing, &names) {
                    (Some(rt), Some(names)) => self.show_databases(rt, valid, names).await,
                    _ => Vec::new(),
                };
                found.learn(|progress| {
                    progress.databases = names;
                    progress.new_databases = new;
                });
            }
        }
    }

    /// The databases that are news to the person, who sees this list now. Only for the server that
    /// the connection is stored with: the form can lead to another one.
    async fn show_databases(
        &self,
        rt: &ConnRuntime,
        valid: &ValidDraft,
        names: &[String],
    ) -> Vec<String> {
        if !has_login_of(rt, &valid.endpoint) {
            return Vec::new();
        }
        let shown = async {
            let new = self.note_databases(rt, names).await?;
            self.saw_databases(rt, names).await?;
            Ok::<_, ServiceError>(new)
        };
        shown.await.unwrap_or_else(|error| {
            tracing::warn!(code = ?error.code, "the databases of a server could not be compared");
            Vec::new()
        })
    }

    async fn read_catalog(&self, session: &mut dyn Session, found: &Findings) {
        found.begin(CheckStepKind::Catalog);
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        match tokio::time::timeout(timeout, session.catalog(timeout)).await {
            Ok(Ok(tables)) => {
                found.passed(
                    CheckStepKind::Catalog,
                    format!("Read {} tables and views.", tables.len()),
                );
                found.learn(|progress| progress.catalog = Some(tables));
            }
            Ok(Err(error)) => found.warned(
                CheckStepKind::Catalog,
                format!("The table definitions could not be read. {}", error.message),
            ),
            Err(_) => found.warned(
                CheckStepKind::Catalog,
                "Reading the table definitions took too long.",
            ),
        }
    }

    fn check_agent_access(session: &dyn Session, found: &Findings) {
        match session.capabilities().safe_reads {
            Capability::Available => {
                found.passed(
                    CheckStepKind::AgentAccess,
                    "Agents may use this account once you grant them access.",
                );
                found.learn(|progress| progress.agent_access = AgentAccess::Allowed);
            }
            Capability::Disabled { reason } => {
                let reasons: Vec<String> = reason
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect();
                found.warned(
                    CheckStepKind::AgentAccess,
                    "Agents cannot use this account. You can still run your own queries.",
                );
                found.learn(|progress| progress.agent_access = AgentAccess::Refused { reasons });
            }
        }
    }

    fn compare_identity(
        &self,
        valid: &ValidDraft,
        existing: Option<&ConnRuntime>,
        identity: &ServerIdentity,
        found: &Findings,
    ) {
        let known = existing
            .filter(|rt| {
                rt.user
                    .as_ref()
                    .is_some_and(|user| !endpoint_changed(&user.endpoint, &valid.endpoint))
            })
            .and_then(|rt| rt.expected_identity.guard().clone());
        let (finding, status, message) = match known {
            None => (
                IdentityFinding::WillBeLearned,
                StepStatus::Passed,
                "Mirno will remember this database the first time it uses the connection.",
            ),
            Some(known) if known == identity.fingerprint => (
                IdentityFinding::Same,
                StepStatus::Passed,
                "This is the same database as before.",
            ),
            Some(known) if is_new_copy(&known, identity, &valid.database()) => {
                if valid.follows_replaced {
                    (
                        IdentityFinding::Replaced,
                        StepStatus::Passed,
                        "The database was created again on the same server. Mirno uses the new copy, as you chose. Access granted for the old one ends.",
                    )
                } else {
                    (
                        IdentityFinding::Different,
                        StepStatus::NeedsConfirmation,
                        "The database was dropped and created again on the same server. To use the new copy, accept it when you save. Access granted for the old one ends.",
                    )
                }
            }
            Some(_) => (
                IdentityFinding::Different,
                StepStatus::NeedsConfirmation,
                "Another database answers at this address than the one Mirno knew. To use it, accept that it is a different database when you save. Access granted for the old one ends.",
            ),
        };
        found.learn(|progress| progress.identity = finding);
        found.add(CheckStepKind::Identity, status, message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(category: FailureCategory) -> DriverError {
        DriverError::new(ErrorCode::ConnectionFailed, "Failed.").in_category(category)
    }

    #[test]
    fn failures_are_told_apart_by_the_category_the_driver_set() {
        for (category, step) in [
            (FailureCategory::Ssh, CheckStepKind::Ssh),
            (FailureCategory::Tls, CheckStepKind::Tls),
            (FailureCategory::Login, CheckStepKind::Login),
            (FailureCategory::Database, CheckStepKind::Database),
            (FailureCategory::Transport, CheckStepKind::Connect),
            (FailureCategory::Other, CheckStepKind::Connect),
        ] {
            assert_eq!(classify_connect_failure(&failure(category)), step);
        }
        // Words in the message no longer decide anything.
        let worded = DriverError::new(ErrorCode::ConnectionFailed, "password certificate");
        assert_eq!(classify_connect_failure(&worded), CheckStepKind::Connect);
    }
}
