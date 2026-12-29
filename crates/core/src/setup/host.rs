//! What the host plugs into setup: windows, file dialogs, the credential store, the SSH probe.

use async_trait::async_trait;
use mirno_contracts::{ConnectionId, ErrorCode, FilePurpose, ProjectId, ProposalId, ServiceError};
use mirno_drivers::{DriverError, Endpoint};
use mirno_store::{MemorySecrets, SecretStore};
use std::{path::PathBuf, sync::Arc};

/// What the setup window should show when it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupTarget {
    pub project_id: Option<ProjectId>,
    pub connection_id: Option<ConnectionId>,
    /// Shows what else the server of that connection has, to add some of it.
    pub other_databases: bool,
}

/// The windows only the host can open. The webview reaches them only through requests.
#[async_trait]
pub trait HostWindows: Send + Sync {
    /// Opens the window labelled `setup`, or brings it forward and points it at `target`.
    async fn open_setup(&self, target: SetupTarget) -> Result<(), ServiceError>;
    /// Opens the window labelled `review`, or brings it forward and points it at this proposal.
    async fn open_review(&self, proposal: ProposalId) -> Result<(), ServiceError>;
}

/// The native file dialogs. Each gives `None` when the person closes it, and a window gets the
/// path only.
#[async_trait]
pub trait FileDialogs: Send + Sync {
    /// Over the setup window, for a file of a connection.
    async fn choose_file(&self, purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError>;
    /// Over the main window, for the program of the agent called `name`. `near` is the one in use
    /// now.
    async fn choose_program(
        &self,
        name: &str,
        near: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, ServiceError>;
    /// Over the main window, for where to save a file. `name` is what it suggests, with the ending
    /// the file has to have.
    async fn choose_save_path(&self, name: &str) -> Result<Option<PathBuf>, ServiceError>;
}

fn disabled(reason: &str) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, reason)
}

/// For hosts without windows, such as tests that do not exercise one.
pub struct NoWindows;

#[async_trait]
impl HostWindows for NoWindows {
    async fn open_setup(&self, _target: SetupTarget) -> Result<(), ServiceError> {
        Err(disabled("This build cannot open the setup window."))
    }

    async fn open_review(&self, _proposal: ProposalId) -> Result<(), ServiceError> {
        Err(disabled("This build cannot open the review window."))
    }
}

/// For hosts without file dialogs.
pub struct NoFileDialogs;

#[async_trait]
impl FileDialogs for NoFileDialogs {
    async fn choose_file(&self, _purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        Err(disabled(
            "This build cannot open a file dialog. Type the path instead.",
        ))
    }

    async fn choose_program(
        &self,
        _name: &str,
        _near: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, ServiceError> {
        Err(disabled("This build cannot open a file dialog."))
    }

    async fn choose_save_path(&self, _name: &str) -> Result<Option<PathBuf>, ServiceError> {
        Err(disabled("This build cannot open a file dialog."))
    }
}

/// Decides which endpoints this host will talk to. The desktop allows every endpoint that passes
/// the service's own rules. The development bridge allows its synthetic fixtures and nothing else.
pub trait EndpointPolicy: Send + Sync {
    /// # Errors
    /// Returns why this host does not talk to the endpoint.
    fn permit(&self, endpoint: &Endpoint) -> Result<(), EndpointRefused>;
}

/// Why a host does not talk to an endpoint. People see it. A fixed sentence, so it cannot hold a
/// part of the endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointRefused(pub &'static str);

impl From<EndpointRefused> for ServiceError {
    fn from(refused: EndpointRefused) -> Self {
        Self::new(ErrorCode::PermissionDenied, refused.0)
    }
}

pub struct AllowAllEndpoints;

impl EndpointPolicy for AllowAllEndpoints {
    fn permit(&self, _endpoint: &Endpoint) -> Result<(), EndpointRefused> {
        Ok(())
    }
}

/// Everything a host supplies for setup.
#[derive(Clone)]
pub struct SetupConfig {
    pub secrets: Arc<dyn SecretStore>,
    pub windows: Arc<dyn HostWindows>,
    pub files: Arc<dyn FileDialogs>,
    pub endpoints: Arc<dyn EndpointPolicy>,
}

impl SetupConfig {
    #[must_use]
    pub fn new(
        secrets: Arc<dyn SecretStore>,
        windows: Arc<dyn HostWindows>,
        files: Arc<dyn FileDialogs>,
    ) -> Self {
        Self {
            secrets,
            windows,
            files,
            endpoints: Arc::new(AllowAllEndpoints),
        }
    }

    #[must_use]
    pub fn with_endpoints(mut self, endpoints: Arc<dyn EndpointPolicy>) -> Self {
        self.endpoints = endpoints;
        self
    }

    /// An in-memory credential store and no windows. Never touches the real credential store.
    #[must_use]
    pub fn isolated() -> Self {
        Self::new(
            Arc::new(MemorySecrets::new()),
            Arc::new(NoWindows),
            Arc::new(NoFileDialogs),
        )
    }
}

/// The key an SSH host presented.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedHostKey {
    pub algorithm: String,
    /// `SHA256:` and 43 base64 characters.
    pub fingerprint: String,
}

/// Reads a host's SSH key without authenticating.
#[async_trait]
pub trait HostKeyProbe: Send + Sync {
    /// A host can have several keys. The answer is the `pinned` one when it is among them.
    async fn probe(
        &self,
        host: &str,
        port: u16,
        pinned: Option<&str>,
    ) -> Result<ObservedHostKey, DriverError>;
}

/// Reads a host's key with the driver crate's `probe_host_key`. This is the only place setup
/// reaches the real SSH probe.
pub struct DriverHostKeyProbe;

#[async_trait]
impl HostKeyProbe for DriverHostKeyProbe {
    async fn probe(
        &self,
        host: &str,
        port: u16,
        pinned: Option<&str>,
    ) -> Result<ObservedHostKey, DriverError> {
        let key = mirno_drivers::probe_host_key(host, port, pinned).await?;
        Ok(ObservedHostKey {
            algorithm: key.algorithm,
            fingerprint: key.fingerprint,
        })
    }
}
