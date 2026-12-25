//! A program a person installed: where it is, which version it is, and how it is shown.

use super::{process::Launch, program};
use crate::{
    ProgramChoice, Prompt,
    platform::{SUPPORTED, can_run},
};
use mirno_contracts::{
    AgentProgram, ErrorCode, NextAction, Provider, ProviderModel, ProviderSetup, ProviderStatus,
    ServiceError, defaults, defaults::LiveAgent,
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{PoisonError, RwLock},
};

pub(super) struct Installation {
    pub settings: &'static LiveAgent,
    pub folders: Vec<PathBuf>,
    pub choice: ProgramChoice,
    /// What the program offers. Empty until Mirno has asked it.
    models: RwLock<Vec<ProviderModel>>,
}

/// Which model answers and how hard it thinks, both as the program lists them. What is `None` is
/// left to the program.
pub(super) struct ModelChoice {
    pub id: Option<String>,
    pub effort: Option<String>,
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
            choice: ProgramChoice::default(),
            models: RwLock::default(),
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
            agent: self.settings,
            arguments,
            folder,
            search: &self.folders,
            variables: Vec::new(),
        }
    }

    /// The one a person picked, or else the first one in the folders. One that was picked and is
    /// gone is not replaced by another.
    fn find(&self, picked: Option<PathBuf>) -> Option<PathBuf> {
        match picked {
            Some(picked) => can_run(&picked).then_some(picked),
            None => program::find(&self.settings.program, &self.folders),
        }
    }

    /// The program, or what to say when there is none.
    pub(super) fn installed(&self) -> Result<PathBuf, ProviderStatus> {
        let picked = self.choice.get();
        let missing = if picked.is_some() {
            ProviderStatus::Unavailable {
                reason: "The program you chose is not there any more, or cannot be started. Choose it again, or let Mirno find it.".to_owned(),
            }
        } else {
            ProviderStatus::NotInstalled
        };
        self.find(picked).ok_or(missing)
    }

    /// The program for one answer. A choice that changed after the question was let through is
    /// refused here until Mirno has looked at the program.
    pub(super) fn program(&self) -> Result<PathBuf, ServiceError> {
        let choice = self.choice.current();
        let name = &self.settings.name;
        let refused = |message: String| {
            ServiceError::new(ErrorCode::ProviderUnavailable, message)
                .with_action(NextAction::OpenProviderSetup)
        };
        if choice.unchecked {
            return Err(refused(format!(
                "The program of {name} was changed and is not checked yet. Ask again when it is ready."
            )));
        }
        let missing = if choice.program.is_some() {
            format!("The program you chose for {name} is not there any more.")
        } else {
            format!("{name} is not installed any more.")
        };
        self.find(choice.program).ok_or_else(|| refused(missing))
    }

    /// What every status check starts with: the program, the folder it runs in, and its version.
    pub(super) async fn probe<'a>(
        &self,
        folder: Result<&'a Path, String>,
    ) -> Result<(Found, &'a Path), ProviderStatus> {
        self.installed()?;
        let folder = folder.map_err(|reason| ProviderStatus::Unavailable { reason })?;
        Ok((self.look(folder).await?, folder))
    }

    /// Finds the program and asks for its version, or says what is wrong with it.
    async fn look(&self, folder: &Path) -> Result<Found, ProviderStatus> {
        let program = self.installed()?;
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

    /// `None` where no agent can work, because a choice would change nothing there.
    pub(super) fn choice(&self) -> Option<&ProgramChoice> {
        SUPPORTED.then_some(&self.choice)
    }

    fn described_program(&self) -> Option<AgentProgram> {
        let chosen = self.choice()?.get();
        let (path, chosen) = match chosen {
            Some(path) => (Some(path), true),
            None => (self.find(None), false),
        };
        Some(AgentProgram {
            path: path.map(|path| path.display().to_string()),
            chosen,
        })
    }

    /// The program is named with its folder, because the terminal of a person may not look there
    /// right after it was installed.
    fn described_setup(&self) -> Option<ProviderSetup> {
        let picked = self.choice()?.get();
        let setup = &self.settings.setup;
        let home = std::env::home_dir();
        Some(ProviderSetup {
            install: setup.install.clone(),
            sign_in: self
                .find(picked)
                .map(|path| program::command(&path, &setup.sign_in, home.as_deref())),
            account: setup.account.clone(),
        })
    }

    pub(super) fn models(&self) -> Vec<ProviderModel> {
        self.models
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(super) fn set_models(&self, models: Vec<ProviderModel>) {
        *self.models.write().unwrap_or_else(PoisonError::into_inner) = models;
    }

    /// The model and the thinking level a person chose for an answer, if the program still offers
    /// them. Anything else is refused, so that the answer does not come from another model without
    /// a word.
    pub(super) fn model_for(&self, prompt: &Prompt) -> Result<ModelChoice, ServiceError> {
        let models = self.models();
        let name = &self.settings.name;
        let refused = |message: String| {
            Err(ServiceError::new(ErrorCode::ProviderUnavailable, message)
                .with_action(NextAction::OpenProviderSetup))
        };
        let model = match &prompt.model {
            Some(id) => models.iter().find(|model| model.id == *id),
            None => models.first(),
        };
        if let (Some(id), None) = (&prompt.model, model) {
            return refused(format!(
                "{name} does not offer the model {id} any more. Choose another model, then ask again."
            ));
        }
        if let Some(effort) = &prompt.effort
            && !model.is_some_and(|model| model.efforts.contains(effort))
        {
            return refused(format!(
                "{name} does not offer this thinking level for the model. Choose another one, then ask again."
            ));
        }
        Ok(ModelChoice {
            id: prompt.model.clone(),
            effort: prompt.effort.clone(),
        })
    }

    pub(super) fn described(&self, status: ProviderStatus) -> Provider {
        Provider {
            id: self.settings.id.clone(),
            name: self.settings.name.clone(),
            status,
            capabilities: self.settings.capabilities.clone(),
            program: self.described_program(),
            setup: self.described_setup(),
            leaves_device: self.settings.leaves_device,
            models: self.models(),
            disclosure: Some(self.settings.disclosure.clone()),
            examples: Vec::new(),
        }
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn install(folder: &Path) -> PathBuf {
        let program = folder.join(&defaults().agents.codex.program);
        std::fs::write(&program, "").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    #[test]
    fn each_program_gets_only_its_own_variables() {
        let agents = &defaults().agents;
        let (claude, codex) = (&agents.claude_code, &agents.codex);
        let launch = |agent| {
            let installation = Installation::new(agent);
            let folder = Path::new("/");
            let launched = installation.launch(Path::new("/bin/sh"), folder, Vec::new());
            launched.inherited().cloned().collect::<Vec<_>>()
        };
        let (for_claude, for_codex) = (launch(claude), launch(codex));
        assert!(for_claude.iter().any(|n| n == "CLAUDE_CONFIG_DIR"));
        assert!(!for_claude.iter().any(|n| n == "CODEX_HOME"));
        assert!(for_codex.iter().any(|n| n == "CODEX_HOME"));
        assert!(!for_codex.iter().any(|n| n == "CLAUDE_CONFIG_DIR"));
        assert!(for_claude.iter().any(|n| n == "HOME") && for_codex.iter().any(|n| n == "HOME"));
    }

    /// Another one that lies in the usual folders is not what the person picked.
    #[test]
    fn a_picked_program_waits_for_a_check_and_is_not_replaced_when_it_is_gone() {
        let (usual, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (found, picked) = (install(usual.path()), install(own.path()));
        let mut installation = Installation::new(&defaults().agents.codex);
        installation.folders = vec![usual.path().to_path_buf()];
        assert_eq!(installation.program().unwrap(), found);

        installation.choice.set(Some(picked.clone()));
        let error = installation.program().unwrap_err();
        assert!(error.message.contains("not checked yet"));
        installation.choice.found_ready();
        assert_eq!(installation.program().unwrap(), picked);
        std::fs::remove_file(&picked).unwrap();
        let error = installation.program().unwrap_err();
        assert_eq!(error.code, ErrorCode::ProviderUnavailable);
        assert!(!error.message.contains(picked.to_str().unwrap()));
        let status = installation.installed().unwrap_err();
        assert!(matches!(status, ProviderStatus::Unavailable { .. }));
        let shown = installation.described(status).program.unwrap();
        assert!(shown.chosen);
        assert_eq!(shown.path.as_deref(), picked.to_str());

        installation.choice.set(None);
        assert!(installation.program().is_err());
        installation.choice.found_ready();
        assert_eq!(installation.program().unwrap(), found);
    }
}
