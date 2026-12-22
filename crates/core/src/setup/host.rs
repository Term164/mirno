//! What the host plugs into setup: windows, file dialogs, the credential store, the SSH probe.

use async_trait::async_trait;
use mirno_contracts::{ConnectionId, ErrorCode, FilePurpose, ProjectId, ServiceError};
use mirno_drivers::{DriverError, Endpoint};
use mirno_store::{MemorySecrets, SecretStore};
use std::{path::PathBuf, sync::Arc};

/// What the setup window should show when it opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupTarget {
    pub project_id: Option<ProjectId>,
    pub connection_id: Option<ConnectionId>,
}

/// Native things only the host can do. The webview reaches them only through setup requests.
#[async_trait]
pub trait SetupHost: Send + Sync {
    /// Opens the window labelled `setup`, or brings it forward and points it at `target`.
    async fn open_setup_window(&self, target: SetupTarget) -> Result<(), ServiceError>;
    /// A native file dialog. `None` when the person closes it. The window gets the path only.
    async fn choose_file(&self, purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError>;
}

/// For hosts without a setup window, such as tests that do not exercise one.
pub struct NoSetupHost;

#[async_trait]
impl SetupHost for NoSetupHost {
    async fn open_setup_window(&self, _target: SetupTarget) -> Result<(), ServiceError> {
        Err(ServiceError::new(
            ErrorCode::CapabilityDisabled,
            "This build cannot open the setup window.",
        ))
    }

    async fn choose_file(&self, _purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        Err(ServiceError::new(
            ErrorCode::CapabilityDisabled,
            "This build cannot open a file dialog. Type the path instead.",
        ))
    }
}

/// Decides which endpoints this host will talk to. The desktop allows every endpoint that passes
/// the service's own rules. The development bridge allows its synthetic fixtures and nothing else.
pub trait EndpointPolicy: Send + Sync {
    /// # Errors
    /// Returns a readable refusal. It is shown to people and must not hold a secret.
    fn permit(&self, endpoint: &Endpoint) -> Result<(), String>;
}

pub struct AllowAllEndpoints;

impl EndpointPolicy for AllowAllEndpoints {
    fn permit(&self, _endpoint: &Endpoint) -> Result<(), String> {
        Ok(())
    }
}

/// Everything a host supplies for setup.
#[derive(Clone)]
pub struct SetupConfig {
    pub secrets: Arc<dyn SecretStore>,
    pub host: Arc<dyn SetupHost>,
    pub endpoints: Arc<dyn EndpointPolicy>,
}

impl SetupConfig {
    #[must_use]
    pub fn new(secrets: Arc<dyn SecretStore>, host: Arc<dyn SetupHost>) -> Self {
        Self {
            secrets,
            host,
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
        Self::new(Arc::new(MemorySecrets::new()), Arc::new(NoSetupHost))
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
    async fn probe(&self, host: &str, port: u16) -> Result<ObservedHostKey, DriverError>;
}

/// The one place that reaches the real SSH probe. It lives in the driver crate as
/// `mirno_drivers::probe_host_key(host, port)`; until that function exists in this build the
/// check reports that SSH host keys cannot be read, and the capability stays disabled.
pub struct DriverHostKeyProbe;

#[async_trait]
impl HostKeyProbe for DriverHostKeyProbe {
    async fn probe(&self, _host: &str, _port: u16) -> Result<ObservedHostKey, DriverError> {
        Err(DriverError::new(
            ErrorCode::CapabilityDisabled,
            "This build cannot read SSH host keys yet, so connections through SSH cannot be checked.",
        ))
    }
}
