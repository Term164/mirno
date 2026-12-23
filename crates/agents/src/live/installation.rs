//! A program a person installed: where it is, which version it is, and how it is shown.

use super::{process::Launch, program};
use mirno_contracts::{
    ErrorCode, NextAction, Provider, ProviderCapabilities, ProviderStatus, ServiceError, defaults,
    defaults::LiveAgent,
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

pub(super) struct Installation {
    pub settings: &'static LiveAgent,
    pub folders: Vec<PathBuf>,
}

/// A program that is there and recent enough.
pub(super) struct Found {
    pub program: PathBuf,
    pub version: String,
}

impl Installation {
    pub(super) fn new(settings: &'static LiveAgent) -> Self {
        Self {
            settings,
            folders: program::folders(&defaults().agents.search_folders),
        }
    }

    pub(super) fn launch<'a>(
        &'a self,
        program: &'a Path,
        folder: &'a Path,
        arguments: Vec<OsString>,
    ) -> Launch<'a> {
        Launch {
            program,
            arguments,
            folder,
            search: &self.folders,
            variables: Vec::new(),
        }
    }

    pub(super) fn is_installed(&self) -> bool {
        program::find(&self.settings.program, &self.folders).is_some()
    }

    /// The program for one answer.
    pub(super) fn program(&self) -> Result<PathBuf, ServiceError> {
        program::find(&self.settings.program, &self.folders).ok_or_else(|| {
            ServiceError::new(
                ErrorCode::ProviderUnavailable,
                format!("{} is not installed any more.", self.settings.name),
            )
            .with_action(NextAction::OpenProviderSetup)
        })
    }

    /// Finds the program and asks for its version, or says what is wrong with it.
    pub(super) async fn look(&self, folder: &Path) -> Result<Found, ProviderStatus> {
        let Some(program) = program::find(&self.settings.program, &self.folders) else {
            return Err(ProviderStatus::NotInstalled);
        };
        let asked = self
            .launch(&program, folder, vec!["--version".into()])
            .ask()
            .await;
        let version = asked
            .ok()
            .and_then(|text| program::version_in(&text).map(str::to_owned));
        let Some(version) = version else {
            return Err(self.unclear("which version it is"));
        };
        let least = &self.settings.minimum_version;
        if !program::at_least(&version, least) {
            return Err(ProviderStatus::UnsupportedVersion {
                version,
                reason: format!("Mirno needs {least} or later. Update it, then check again."),
            });
        }
        Ok(Found { program, version })
    }

    pub(super) fn unclear(&self, what: &str) -> ProviderStatus {
        ProviderStatus::Unavailable {
            reason: format!("{} did not say {what}.", self.settings.name),
        }
    }

    pub(super) fn described(&self, status: ProviderStatus, models: Vec<String>) -> Provider {
        Provider {
            id: self.settings.id.clone(),
            name: self.settings.name.clone(),
            status,
            capabilities: ProviderCapabilities {
                resume: true,
                partial_text: true,
                interrupt: true,
                isolated: true,
            },
            leaves_device: true,
            models,
            disclosure: Some(
                "It gets Mirno's tools only. Its own tools for files, commands and the web are off."
                    .to_owned(),
            ),
            examples: Vec::new(),
        }
    }
}
