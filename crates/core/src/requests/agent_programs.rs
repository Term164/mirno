//! The program a person picks for an agent. The path comes from a file dialog of the host. A window
//! only names the agent.

use crate::{
    Service,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    util::{invalid, not_found},
};
use mirno_agents::ProgramChoice;
use mirno_contracts::{Actor, ErrorCode, Provider, ServiceError};
use std::{path::PathBuf, time::Duration};
use tokio::sync::MutexGuard;

impl Service {
    /// Before anything is looked for, so that no other program is started first.
    pub(crate) async fn load_agent_programs(&self) -> Result<(), ServiceError> {
        for (provider_id, path) in self.db(|db| db.agent_programs()).await? {
            self.providers
                .restore_program(&provider_id, PathBuf::from(path));
        }
        Ok(())
    }

    /// `None` when the person closed the dialog.
    pub(crate) async fn choose_program(
        &self,
        request_id: &str,
        provider_id: &str,
    ) -> Result<Option<Provider>, ServiceError> {
        let provider = self.with_program(provider_id)?;
        let _alone = self.no_open_dialog()?;
        let near = provider.program.and_then(|program| program.path);
        let files = &self.setup.config.files;
        let picked = files
            .choose_program(&provider.name, near.map(PathBuf::from))
            .await?;
        let Some(program) = picked else {
            return Ok(None);
        };
        self.ensure_open()?;
        if !ProgramChoice::accepts(&program) {
            return Err(invalid(format!(
                "That file is not a program that can be started. Choose the program file of {}.",
                provider.name
            )));
        }
        let path = program
            .to_str()
            .ok_or_else(|| invalid("That path cannot be used."))?
            .to_owned();
        let id = provider_id.to_owned();
        self.db(move |db| db.set_agent_program(&id, &path)).await?;
        let used = self
            .use_program(request_id, provider_id, Some(program))
            .await?;
        Ok(Some(used))
    }

    pub(crate) async fn forget_program(
        &self,
        request_id: &str,
        provider_id: &str,
    ) -> Result<Provider, ServiceError> {
        self.with_program(provider_id)?;
        let _alone = self.no_open_dialog()?;
        let id = provider_id.to_owned();
        self.db(move |db| db.delete_agent_program(&id)).await?;
        self.use_program(request_id, provider_id, None).await
    }

    /// Two file dialogs on top of each other could be mixed up.
    pub(crate) fn no_open_dialog(&self) -> Result<MutexGuard<'_, ()>, ServiceError> {
        self.file_dialog
            .try_lock()
            .map_err(|_| ServiceError::new(ErrorCode::Busy, "Finish the open file dialog first."))
    }

    fn with_program(&self, provider_id: &str) -> Result<Provider, ServiceError> {
        let (adapter, provider) = self
            .providers
            .get(provider_id)
            .ok_or_else(|| not_found("provider"))?;
        if adapter.program_choice().is_none() {
            return Err(ServiceError::new(
                ErrorCode::CapabilityDisabled,
                format!("{} has no program to choose here.", provider.name),
            ));
        }
        Ok(provider)
    }

    /// An answer that is being written keeps the program it began with.
    async fn use_program(
        &self,
        request_id: &str,
        provider_id: &str,
        program: Option<PathBuf>,
    ) -> Result<Provider, ServiceError> {
        let outcome = match &program {
            Some(_) => Outcome::ProgramChosen,
            None => Outcome::ProgramForgotten,
        };
        self.record(Audit {
            kind: AuditKind::AgentProgram,
            actor: &Actor::Person,
            rt: None,
            request_id,
            allowed_by: AllowedBy::PersonFor(provider_id.to_owned()),
            elapsed: Duration::ZERO,
            rows: None,
            outcome,
        })
        .await;
        let found = self
            .providers
            .use_program(provider_id, program)
            .await
            .ok_or_else(|| not_found("provider"))?;
        self.publish_providers().await;
        Ok(found)
    }
}
