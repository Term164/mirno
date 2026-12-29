//! The service side of adding, checking, editing and removing connections.
//!
//! Setup is a trusted surface of its own. [`SetupSession`] is what a window labelled `setup`
//! gets; it is not reachable from [`crate::ClientSession`] and no agent tool leads here. Secrets
//! enter through [`SetupSession::handle`] and leave only into the credential store or into a
//! connection attempt. Nothing in this module logs, stores or returns one.

mod accounts;
mod check;
mod databases;
mod found;
mod host;
mod load;
mod projects;
mod remove;
mod sample;
mod save;
mod script;
mod secrets;
mod validate;

pub use host::{
    AllowAllEndpoints, DriverHostKeyProbe, EndpointPolicy, EndpointRefused, FileDialogs,
    HostKeyProbe, HostWindows, NoFileDialogs, NoWindows, ObservedHostKey, SetupConfig, SetupTarget,
};

pub(crate) use databases::same_login;
pub(crate) use secrets::logins;
pub(crate) use validate::{endpoint_label, to_endpoint};

use crate::{Service, rules::Rules, state::Serial, util::invalid};
use mirno_contracts::{
    ConnectionId, ErrorCode, ServiceError, SetupRequest, SetupRequestEnvelope, SetupResponse,
    SetupResponseEnvelope, defaults::Setup,
};
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};
use tokio::sync::Semaphore;

fn denied(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::PermissionDenied, message)
}

/// Everything the service keeps for setup. One per service.
pub(crate) struct SetupState {
    pub config: SetupConfig,
    pub host_keys: Arc<dyn HostKeyProbe>,
    pub limits: Setup,
    /// Saves, removals and project changes run one at a time, so a change never reads what
    /// another one is about to replace.
    lock: tokio::sync::Mutex<()>,
    pub checks: Arc<Semaphore>,
    /// Connections the person removed. Their history stays readable; nothing runs on them.
    pub removed: Mutex<HashSet<ConnectionId>>,
    /// Mirno's own data folder, as the operating system names it.
    pub data_dir: PathBuf,
    /// Connections that come from the host's configuration.
    pub sample_ids: HashSet<ConnectionId>,
}

impl SetupState {
    pub(crate) fn new(
        config: SetupConfig,
        host_keys: Arc<dyn HostKeyProbe>,
        limits: Setup,
        removed: HashSet<ConnectionId>,
        data_dir: PathBuf,
        sample_ids: HashSet<ConnectionId>,
    ) -> Self {
        Self {
            config,
            host_keys,
            checks: Arc::new(Semaphore::new(limits.max_concurrent_checks.max(1))),
            limits,
            lock: tokio::sync::Mutex::new(()),
            removed: Mutex::new(removed),
            data_dir,
            sample_ids,
        }
    }

    pub(crate) fn rules(&self) -> Rules<'_> {
        Rules {
            limits: &self.limits,
        }
    }

    /// Waits until no other save, removal or project change is running.
    pub(crate) async fn serial(&self) -> Serial<'_> {
        Serial::wait_for(&self.lock).await
    }

    pub(crate) fn is_removed(&self, id: &ConnectionId) -> bool {
        self.removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(id)
    }

    pub(crate) fn mark_removed(&self, id: &ConnectionId) {
        self.removed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.clone());
    }
}

/// A setup window's handle on the service.
#[derive(Clone)]
pub struct SetupSession {
    pub(crate) service: Arc<Service>,
}

impl SetupSession {
    pub async fn handle(&self, envelope: SetupRequestEnvelope) -> SetupResponseEnvelope {
        let request_id = envelope.request_id.clone();
        let result = match envelope.check_protocol() {
            Err(error) => Err(error),
            Ok(()) => {
                self.service
                    .dispatch_setup(&request_id, envelope.request)
                    .await
            }
        };
        SetupResponseEnvelope::from_result(request_id, result)
    }
}

impl Service {
    /// Opens the session a window labelled `setup` uses.
    #[must_use]
    pub fn open_setup_session(self: &Arc<Self>) -> SetupSession {
        SetupSession {
            service: Arc::clone(self),
        }
    }

    pub(crate) async fn dispatch_setup(
        self: &Arc<Self>,
        request_id: &str,
        request: SetupRequest,
    ) -> Result<SetupResponse, ServiceError> {
        self.ensure_open()?;
        match request {
            SetupRequest::LoadDraft {
                project_id,
                connection_id,
            } => self.load_draft(project_id, connection_id).await,
            SetupRequest::CheckDraft { draft, secrets } => {
                let report = self.check_draft(draft, secrets).await?;
                Ok(SetupResponse::CheckDraft { report })
            }
            SetupRequest::SaveDraft {
                draft,
                secrets,
                accept_database,
                keep_secrets_for_session_only,
                create_accounts,
            } => {
                let save = save::SaveDraft {
                    draft,
                    secrets,
                    accept_database,
                    keep_secrets_for_session_only,
                    create_accounts,
                    server: None,
                };
                self.save_draft(request_id, save).await
            }
            SetupRequest::AddDatabases {
                source,
                databases,
                listed,
            } => {
                self.add_databases(request_id, source, databases, listed)
                    .await
            }
            SetupRequest::RemoveConnection { connection_id } => {
                self.remove_connection(request_id, connection_id).await
            }
            SetupRequest::CreateProject { name } => self.create_project(name).await,
            SetupRequest::RenameProject { project_id, name } => {
                self.rename_project(project_id, name).await
            }
            SetupRequest::ChooseFile { purpose } => {
                let path = self.setup.config.files.choose_file(purpose).await?;
                let path = match path {
                    Some(path) => Some(
                        path.to_str()
                            .ok_or_else(|| invalid("That path cannot be used."))?
                            .to_owned(),
                    ),
                    None => None,
                };
                Ok(SetupResponse::ChooseFile { path })
            }
            SetupRequest::ShowConnection { connection_id } => {
                let rt = self.runtime(&connection_id)?;
                self.publish_connection_request(&rt).await;
                Ok(SetupResponse::ShowConnection { connection_id })
            }
        }
    }

    /// Asks the host to open the setup window. Does nothing else.
    pub(crate) async fn open_setup(&self, target: SetupTarget) -> Result<(), ServiceError> {
        if let Some(id) = &target.connection_id {
            let rt = self.runtime(id)?;
            if rt.user.is_none() {
                return Err(ServiceError::new(
                    ErrorCode::PermissionDenied,
                    "This connection comes with Mirno and cannot be edited.",
                ));
            }
        }
        if let Some(id) = &target.project_id {
            let id = id.clone();
            let found = self.db(move |db| db.get_project(&id)).await?;
            if found.is_none() {
                return Err(crate::util::not_found("project"));
            }
        }
        self.setup.config.windows.open_setup(target).await
    }
}
