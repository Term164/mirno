//! "Check" connects for real, as the metadata role, and says what it found step by step.

use crate::{
    Service,
    runtime::ConnRuntime,
    setup::{
        script::{ScriptInput, access_script},
        secrets::resolve_secrets,
        validate::{ValidDraft, to_endpoint, transport_problem, validate_draft},
    },
    util::Guard,
};
use mirno_contracts::{
    AccessScript, AgentAccess, Capability, CatalogTable, CheckOutcome, CheckReport, CheckStep,
    CheckStepKind, ConnectionDraft, DraftSecrets, DraftTls, ErrorCode, HostKeyFinding,
    IdentityFinding, ServerFacts, ServiceError, StepStatus,
};
use mirno_drivers::{Credentials, DriverError, Endpoint, Session, SessionRole};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

/// The schema PostgreSQL resolves names to when the person names none.
pub(crate) const POSTGRES_DEFAULT_SCHEMA: &str = "public";

/// Everything a check has learned so far. Shared with the deadline, so a check that runs out of
/// time still reports the steps it finished.
struct Progress {
    steps: Vec<CheckStep>,
    current: CheckStepKind,
    host_key: Option<HostKeyFinding>,
    server: Option<ServerFacts>,
    identity: IdentityFinding,
    agent_access: AgentAccess,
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
            agent_access: AgentAccess::NotChecked,
            catalog: None,
            outcome: CheckOutcome::Failed,
        }
    }
}

type Shared = Arc<Mutex<Progress>>;

fn record(shared: &Shared, step: CheckStepKind, status: StepStatus, message: impl Into<String>) {
    shared.guard().steps.push(CheckStep {
        step,
        status,
        message: message.into(),
    });
}

fn begin(shared: &Shared, step: CheckStepKind) {
    shared.guard().current = step;
}

/// The drivers report a failed connection with one code and a message. Until they classify
/// failures themselves, this reads the message for the two causes people can fix: the
/// certificate and the login. Anything else is a plain connection failure.
pub(crate) fn classify_connect_failure(error: &DriverError) -> CheckStepKind {
    let message = error.message.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| message.contains(word));
    if has(&["certificate", "tls", "ssl", "handshake", "host name"]) {
        CheckStepKind::Tls
    } else if error.code == ErrorCode::PermissionDenied
        || has(&[
            "password",
            "authentication",
            "access denied",
            "login",
            "credentials",
            "sign in",
            "not allowed to connect",
        ])
    {
        CheckStepKind::Login
    } else {
        CheckStepKind::Connect
    }
}

impl Service {
    pub(crate) fn permit_endpoint(&self, valid: &ValidDraft) -> Result<(), ServiceError> {
        self.setup
            .config
            .endpoints
            .permit(&to_endpoint(&valid.endpoint))
            .map_err(|reason| ServiceError::new(ErrorCode::PermissionDenied, reason))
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
        Ok(Some(rt))
    }

    pub(crate) async fn check_draft(
        self: &Arc<Self>,
        draft: ConnectionDraft,
        secrets: DraftSecrets,
    ) -> Result<CheckReport, ServiceError> {
        let limits = &self.setup.limits;
        let valid = validate_draft(&draft, limits, &self.setup.data_dir)?;
        self.permit_endpoint(&valid)?;
        let existing = self.editable_runtime(&valid)?;
        let plan = resolve_secrets(
            existing.as_deref(),
            &valid,
            &secrets,
            false,
            limits.entry_max_chars,
        )?;
        let permit = Arc::clone(&self.setup.checks)
            .try_acquire_owned()
            .map_err(|_| {
                ServiceError::new(
                    ErrorCode::Busy,
                    "Other checks are still running. Try again in a moment.",
                )
            })?;
        let shared: Shared = Arc::new(Mutex::new(Progress::new()));
        let deadline = Duration::from_millis(limits.check_deadline_ms);
        let run = self.run_check(&valid, plan.credentials(), existing, Arc::clone(&shared));
        if tokio::time::timeout(deadline, run).await.is_err() {
            let current = shared.guard().current;
            record(
                &shared,
                current,
                StepStatus::Failed,
                format!(
                    "The check ran out of time after {} seconds.",
                    limits.check_deadline_ms / 1000
                ),
            );
        }
        drop(permit);
        Ok(self.report_from(&valid, &shared))
    }

    fn report_from(&self, valid: &ValidDraft, shared: &Shared) -> CheckReport {
        let mut progress = shared.guard();
        let schema = valid
            .schema()
            .unwrap_or_else(|| POSTGRES_DEFAULT_SCHEMA.to_owned());
        let (schema, user) = match valid.server() {
            Some(server) => (
                match valid.dialect() {
                    mirno_contracts::Dialect::Mysql => server.database.clone(),
                    _ => schema,
                },
                server.user.clone(),
            ),
            None => (String::new(), String::new()),
        };
        let script = access_script(&ScriptInput {
            dialect: valid.dialect(),
            database: &valid.database(),
            schema: &schema,
            user: &user,
            restricted: &valid.restricted,
            catalog: progress.catalog.as_deref(),
            limits: &self.setup.limits,
        });
        let script = match (&script, valid.dialect()) {
            (AccessScript::NotNeeded, mirno_contracts::Dialect::Sqlite) => AccessScript::NotNeeded,
            _ => script,
        };
        CheckReport {
            outcome: progress.outcome,
            steps: std::mem::take(&mut progress.steps),
            host_key: progress.host_key.take(),
            server: progress.server.take(),
            identity: progress.identity,
            agent_access: std::mem::replace(&mut progress.agent_access, AgentAccess::NotChecked),
            access_script: script,
        }
    }

    async fn run_check(
        &self,
        valid: &ValidDraft,
        credentials: Credentials,
        existing: Option<Arc<ConnRuntime>>,
        shared: Shared,
    ) {
        let endpoint = to_endpoint(&valid.endpoint);
        match &valid.endpoint {
            mirno_contracts::DraftEndpoint::Sqlite { path } => {
                begin(&shared, CheckStepKind::File);
                if !self.check_file(path, &shared).await {
                    return;
                }
            }
            _ => {
                if !self.check_transport(valid, &shared).await {
                    return;
                }
            }
        }
        begin(&shared, CheckStepKind::Connect);
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        let connected = tokio::time::timeout(
            timeout,
            self.connector
                .connect(&endpoint, &credentials, SessionRole::Metadata),
        )
        .await;
        let mut session = match connected {
            Ok(Ok(session)) => session,
            Ok(Err(error)) => {
                record(
                    &shared,
                    classify_connect_failure(&error),
                    StepStatus::Failed,
                    error.message,
                );
                return;
            }
            Err(_) => {
                record(
                    &shared,
                    CheckStepKind::Connect,
                    StepStatus::Failed,
                    "The server did not answer in time.",
                );
                return;
            }
        };
        self.after_connect(
            valid,
            &endpoint,
            existing.as_deref(),
            session.as_mut(),
            &shared,
        )
        .await;
    }

    async fn check_file(&self, path: &str, shared: &Shared) -> bool {
        match tokio::fs::metadata(path).await {
            Ok(meta) if meta.is_file() => {
                record(
                    shared,
                    CheckStepKind::File,
                    StepStatus::Passed,
                    "File found.",
                );
                true
            }
            Ok(_) => {
                record(
                    shared,
                    CheckStepKind::File,
                    StepStatus::Failed,
                    "That path is not a file.",
                );
                false
            }
            Err(_) => {
                record(
                    shared,
                    CheckStepKind::File,
                    StepStatus::Failed,
                    "There is no file at that path, or Mirno cannot read it.",
                );
                false
            }
        }
    }

    /// The loopback rule, then the SSH host key. `false` stops the check.
    async fn check_transport(&self, valid: &ValidDraft, shared: &Shared) -> bool {
        begin(shared, CheckStepKind::Transport);
        if let Some(problem) = transport_problem(valid) {
            record(
                shared,
                CheckStepKind::Transport,
                StepStatus::Failed,
                problem,
            );
            return false;
        }
        let Some(server) = valid.server() else {
            return true;
        };
        let message = match server.tls {
            DraftTls::Verify { .. } => {
                "Encrypted. Mirno verifies the certificate and the host name."
            }
            DraftTls::LoopbackOnly => {
                "Not encrypted. That is allowed here because the server is on this machine."
            }
        };
        record(
            shared,
            CheckStepKind::Transport,
            StepStatus::Passed,
            message,
        );
        let Some(ssh) = &server.ssh else {
            return true;
        };
        begin(shared, CheckStepKind::SshHostKey);
        let probe = tokio::time::timeout(
            Duration::from_millis(self.limits.metadata.timeout_ms),
            self.setup.host_keys.probe(&ssh.host, ssh.port),
        )
        .await;
        let seen = match probe {
            Ok(Ok(seen)) => seen,
            Ok(Err(error)) => {
                record(
                    shared,
                    CheckStepKind::SshHostKey,
                    StepStatus::Failed,
                    error.message,
                );
                return false;
            }
            Err(_) => {
                record(
                    shared,
                    CheckStepKind::SshHostKey,
                    StepStatus::Failed,
                    "The SSH server did not answer in time.",
                );
                return false;
            }
        };
        match &ssh.host_key {
            Some(pinned) if *pinned == seen.fingerprint => {
                record(
                    shared,
                    CheckStepKind::SshHostKey,
                    StepStatus::Passed,
                    "The SSH server presents the key Mirno has on file.",
                );
                true
            }
            pinned => {
                let changed = pinned.is_some();
                let message = if changed {
                    "The SSH server presents a different key than the one on file. Accept it only if your administrator changed the key."
                } else {
                    "This is the first time Mirno sees this SSH server. Compare its fingerprint with the one your administrator gave you, then accept it."
                };
                record(
                    shared,
                    CheckStepKind::SshHostKey,
                    StepStatus::NeedsConfirmation,
                    message,
                );
                let mut progress = shared.guard();
                progress.host_key = Some(HostKeyFinding {
                    algorithm: seen.algorithm,
                    fingerprint: seen.fingerprint,
                    pinned_fingerprint: pinned.clone(),
                });
                progress.outcome = CheckOutcome::NeedsHostKey;
                false
            }
        }
    }

    async fn after_connect(
        &self,
        valid: &ValidDraft,
        endpoint: &Endpoint,
        existing: Option<&ConnRuntime>,
        session: &mut dyn Session,
        shared: &Shared,
    ) {
        let identity = session.identity().clone();
        match valid.server() {
            Some(server) => {
                if matches!(server.tls, DraftTls::Verify { .. }) {
                    record(
                        shared,
                        CheckStepKind::Tls,
                        StepStatus::Passed,
                        "The certificate and the host name check out.",
                    );
                }
                record(
                    shared,
                    CheckStepKind::Login,
                    StepStatus::Passed,
                    "Signed in.",
                );
            }
            None => record(
                shared,
                CheckStepKind::Connect,
                StepStatus::Passed,
                "Opened the file read-only.",
            ),
        }
        {
            let mut progress = shared.guard();
            progress.outcome = CheckOutcome::Connected;
            progress.server = Some(ServerFacts {
                server_version: identity.server_version.clone(),
                database: identity.database.clone(),
            });
        }
        begin(shared, CheckStepKind::Catalog);
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        match tokio::time::timeout(timeout, session.catalog(timeout)).await {
            Ok(Ok(tables)) => {
                record(
                    shared,
                    CheckStepKind::Catalog,
                    StepStatus::Passed,
                    format!("Read {} tables and views.", tables.len()),
                );
                shared.guard().catalog = Some(tables);
            }
            Ok(Err(error)) => record(
                shared,
                CheckStepKind::Catalog,
                StepStatus::Warning,
                format!("The table definitions could not be read. {}", error.message),
            ),
            Err(_) => record(
                shared,
                CheckStepKind::Catalog,
                StepStatus::Warning,
                "Reading the table definitions took too long.",
            ),
        }
        begin(shared, CheckStepKind::Identity);
        self.compare_identity(valid, endpoint, existing, &identity.fingerprint, shared);
        begin(shared, CheckStepKind::AgentAccess);
        match session.capabilities().safe_reads {
            Capability::Available => {
                record(
                    shared,
                    CheckStepKind::AgentAccess,
                    StepStatus::Passed,
                    "Agents may use this account once you grant them access.",
                );
                shared.guard().agent_access = AgentAccess::Allowed;
            }
            Capability::Disabled { reason } => {
                let reasons: Vec<String> = reason
                    .lines()
                    .map(str::trim)
                    .filter(|line| !line.is_empty())
                    .map(str::to_owned)
                    .collect();
                record(
                    shared,
                    CheckStepKind::AgentAccess,
                    StepStatus::Warning,
                    "Agents cannot use this account. You can still run your own queries.",
                );
                shared.guard().agent_access = AgentAccess::Refused { reasons };
            }
        }
    }

    fn compare_identity(
        &self,
        valid: &ValidDraft,
        endpoint: &Endpoint,
        existing: Option<&ConnRuntime>,
        fingerprint: &str,
        shared: &Shared,
    ) {
        let known = existing
            .filter(|rt| {
                rt.seed.endpoint == *endpoint
                    && rt.seed.database == valid.database()
                    && rt.seed.schema == valid.schema()
            })
            .and_then(|rt| rt.expected_identity.guard().clone());
        let (finding, status, message) = match known {
            None => (
                IdentityFinding::WillBeLearned,
                StepStatus::Passed,
                "Mirno will remember this database the first time it uses the connection.",
            ),
            Some(known) if known == fingerprint => (
                IdentityFinding::Same,
                StepStatus::Passed,
                "This is the same database as before.",
            ),
            Some(_) => (
                IdentityFinding::Different,
                StepStatus::NeedsConfirmation,
                "Another database answers at this address than the one Mirno knew. To use it, accept that it is a different database when you save. Access granted for the old one ends.",
            ),
        };
        shared.guard().identity = finding;
        record(shared, CheckStepKind::Identity, status, message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failure(code: ErrorCode, message: &str) -> DriverError {
        DriverError::new(code, message)
    }

    #[test]
    fn failures_are_told_apart_by_what_people_can_fix() {
        assert_eq!(
            classify_connect_failure(&failure(
                ErrorCode::ConnectionFailed,
                "The server's certificate is not valid for this host name."
            )),
            CheckStepKind::Tls
        );
        assert_eq!(
            classify_connect_failure(&failure(
                ErrorCode::ConnectionFailed,
                "Password authentication failed."
            )),
            CheckStepKind::Login
        );
        assert_eq!(
            classify_connect_failure(&failure(ErrorCode::PermissionDenied, "Refused.")),
            CheckStepKind::Login
        );
        assert_eq!(
            classify_connect_failure(&failure(ErrorCode::ConnectionFailed, "Connection refused.")),
            CheckStepKind::Connect
        );
    }
}
