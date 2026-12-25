//! Setup for the development bridge, held to the same promise as the rest of it: synthetic
//! fixtures only.
//!
//! The service enforces this policy on every check, every save and every stored connection it
//! loads at start, so a request cannot get past it by being sent to a different place. The bridge
//! accepts:
//! - a SQLite file inside its own data directory,
//! - a PostgreSQL or MySQL endpoint whose host and port are exactly one of the running fixture
//!   servers, of the matching engine, with no CA file or one the fixtures ship, or one inside the
//!   data directory.
//!
//! It refuses SSH, every other endpoint, and keeps connection secrets in memory only. The file chooser
//! returns a fixture file instead of opening a dialog.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use mirno_contracts::{ErrorCode, FilePurpose, ProposalId, ServiceError};
use mirno_core::{
    ContentKey, EndpointPolicy, EndpointRefused, FileDialogs, HostWindows, MemorySecrets,
    SecretKey, SecretStore, SetupConfig, SetupTarget,
};
use mirno_drivers::{Endpoint, ServerEndpoint, TlsPolicy};
use mirno_fixtures::Servers;

/// Which endpoints the bridge allows.
pub struct FixtureEndpoints {
    data_dir: PathBuf,
    servers: Option<Servers>,
}

impl FixtureEndpoints {
    #[must_use]
    pub fn new(data_dir: &Path, servers: Option<Servers>) -> Self {
        Self {
            data_dir: std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf()),
            servers,
        }
    }

    fn inside_data_dir(&self, path: &Path) -> bool {
        if !path.is_absolute()
            || path
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return false;
        }
        // A link is followed to where it points. A file that does not exist yet is judged by its
        // folder, and a link to nowhere is refused.
        let resolved = match (std::fs::canonicalize(path), path.parent()) {
            (Ok(target), _) => target,
            (Err(_), Some(parent)) if std::fs::symlink_metadata(path).is_err() => {
                match std::fs::canonicalize(parent) {
                    Ok(parent) => parent.join(path.file_name().unwrap_or_default()),
                    Err(_) => return false,
                }
            }
            _ => return false,
        };
        resolved.starts_with(&self.data_dir)
    }

    fn server_allowed(&self, server: &ServerEndpoint, mysql: bool) -> Result<(), EndpointRefused> {
        let Some(servers) = &self.servers else {
            return Err(EndpointRefused(
                "The development bridge has no disposable servers to connect to. Start them with the servers script.",
            ));
        };
        let fixture = if mysql {
            &servers.mysql
        } else {
            &servers.postgres
        };
        if server.host != fixture.host || server.port != fixture.port {
            return Err(EndpointRefused(
                "The development bridge connects only to its disposable servers.",
            ));
        }
        if server.ssh.is_some() {
            return Err(EndpointRefused("The development bridge does not use SSH."));
        }
        match &server.tls {
            TlsPolicy::Verify { ca_file: None } => Ok(()),
            TlsPolicy::Verify {
                ca_file: Some(file),
            } if *file == servers.ca_file
                || *file == servers.other_ca_file
                || self.inside_data_dir(file) =>
            {
                Ok(())
            }
            _ => Err(EndpointRefused(
                "The development bridge uses the certificates its disposable servers ship.",
            )),
        }
    }
}

impl EndpointPolicy for FixtureEndpoints {
    fn permit(&self, endpoint: &Endpoint) -> Result<(), EndpointRefused> {
        match endpoint {
            Endpoint::Sqlite { path } if self.inside_data_dir(path) => Ok(()),
            Endpoint::Sqlite { .. } => Err(EndpointRefused(
                "The development bridge opens only SQLite files inside its own data folder.",
            )),
            Endpoint::Postgres(server) => self.server_allowed(server, false),
            Endpoint::Mysql(server) => self.server_allowed(server, true),
        }
    }
}

/// Where the bridge saves files, inside its data folder. A browser has no dialog to ask in.
const EXPORTS: &str = "exports";

/// The browser opens the setup and the review page itself, so there is no window to manage. The chooser returns
/// a file the fixtures own, so no dialog and no path from the person.
pub struct BridgeSetupHost {
    data_dir: PathBuf,
    servers: Option<Servers>,
    /// What the dialog for the program of an agent answers. Set where the bridge is started.
    program: Option<PathBuf>,
}

impl BridgeSetupHost {
    #[must_use]
    pub fn new(data_dir: &Path, servers: Option<Servers>) -> Self {
        Self {
            data_dir: data_dir.to_path_buf(),
            servers,
            program: None,
        }
    }

    #[must_use]
    pub fn with_program(mut self, program: PathBuf) -> Self {
        self.program = Some(program);
        self
    }
}

#[async_trait]
impl HostWindows for BridgeSetupHost {
    async fn open_setup(&self, _target: SetupTarget) -> Result<(), ServiceError> {
        Ok(())
    }

    async fn open_review(&self, _proposal: ProposalId) -> Result<(), ServiceError> {
        Ok(())
    }
}

#[async_trait]
impl FileDialogs for BridgeSetupHost {
    async fn choose_file(&self, purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        match purpose {
            FilePurpose::CaFile => Ok(self.servers.as_ref().map(|s| s.ca_file.clone())),
            FilePurpose::SqliteFile => {
                let dir = mirno_samples::folder(&self.data_dir);
                let known = &mirno_contracts::defaults().setup.file_extensions.sqlite;
                let is_sqlite = |path: &PathBuf| {
                    path.extension()
                        .is_some_and(|e| known.iter().any(|k| e == k.as_str()))
                };
                let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)
                    .map(|entries| {
                        entries
                            .filter_map(Result::ok)
                            .map(|entry| entry.path())
                            .filter(is_sqlite)
                            .collect()
                    })
                    .unwrap_or_default();
                files.sort();
                Ok(files.into_iter().next())
            }
            FilePurpose::SshKeyFile => Err(ServiceError::new(
                ErrorCode::CapabilityDisabled,
                "The development bridge does not use SSH.",
            )),
        }
    }

    async fn choose_program(
        &self,
        _name: &str,
        _near: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, ServiceError> {
        self.program.clone().map(Some).ok_or_else(|| {
            ServiceError::new(
                ErrorCode::CapabilityDisabled,
                "The development bridge has no file dialog. Start it with --program-file.",
            )
        })
    }

    async fn choose_save_path(&self, name: &str) -> Result<Option<PathBuf>, ServiceError> {
        let folder = self.data_dir.join(EXPORTS);
        std::fs::create_dir_all(&folder).map_err(|_| {
            ServiceError::new(
                ErrorCode::CapabilityDisabled,
                "The development bridge could not make its folder for saved files.",
            )
        })?;
        Ok(Some(folder.join(name)))
    }
}

/// Holds the key for the bridge's own synthetic conversations, so they survive a restart. The app
/// keeps its key in the system's credential store, which the bridge must never touch.
const DEV_KEY_FILE: &str = "dev-content-key";

fn dev_secrets(data_dir: &Path) -> MemorySecrets {
    let secrets = MemorySecrets::new();
    let path = data_dir.join(DEV_KEY_FILE);
    let key = std::fs::read_to_string(&path).or_else(|_| {
        let (_, key) = ContentKey::generate();
        std::fs::create_dir_all(data_dir)?;
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path)?.write_all(key.expose().as_bytes())?;
        Ok::<_, std::io::Error>(key.expose().to_owned())
    });
    match key.map(|key| secrets.set(&SecretKey::Content, &mirno_contracts::SecretText::new(key))) {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::warn!(%error, "the development key could not be used"),
        Err(error) => tracing::warn!(%error, "the development key could not be kept"),
    }
    secrets
}

/// Setup for the bridge: fixtures only, secrets in memory, nothing from the real keychain.
#[must_use]
pub fn bridge_setup(
    data_dir: &Path,
    servers: Option<Servers>,
    program_file: Option<PathBuf>,
) -> SetupConfig {
    let mut dialogs = BridgeSetupHost::new(data_dir, servers.clone());
    if let Some(program) = program_file {
        dialogs = dialogs.with_program(program);
    }
    let host = Arc::new(dialogs);
    SetupConfig::new(Arc::new(dev_secrets(data_dir)), host.clone(), host)
        .with_endpoints(Arc::new(FixtureEndpoints::new(data_dir, servers)))
}
