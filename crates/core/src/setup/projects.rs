//! Creating and renaming projects.

use crate::{
    Service,
    state::Serial,
    util::{invalid, not_found},
};
use mirno_contracts::{ErrorCode, Project, ProjectId, ServiceError, SetupResponse};
use std::sync::Arc;

impl Service {
    pub(super) fn is_user_project(&self, project: &Project) -> bool {
        !project.sample_data && !self.project_order.contains(&project.id)
    }

    pub(crate) async fn project(&self, id: &ProjectId) -> Result<Project, ServiceError> {
        let id = id.clone();
        self.db(move |db| db.get_project(&id))
            .await?
            .ok_or_else(|| not_found("project"))
    }

    /// Shows a project as it is stored now.
    pub(super) async fn republish_project(&self, id: &ProjectId) {
        if let Ok(project) = self.project(id).await {
            self.publish_project(&project).await;
        }
    }

    async fn project_name(&self, name: &str) -> Result<String, ServiceError> {
        self.setup.rules().text(
            "project name",
            name,
            self.setup.limits.project_name_max_chars,
        )
    }

    pub(crate) async fn create_project(
        self: &Arc<Self>,
        name: String,
    ) -> Result<SetupResponse, ServiceError> {
        let serial = self.setup.serial().await;
        let project = self.create_project_in(&serial, &name).await?;
        Ok(SetupResponse::CreateProject { project })
    }

    pub(super) async fn create_project_in(
        &self,
        _alone: &Serial<'_>,
        name: &str,
    ) -> Result<Project, ServiceError> {
        let name = self.project_name(name).await?;
        let projects = self.db(|db| db.list_projects()).await?;
        if projects.len() >= self.setup.limits.projects_max {
            return Err(invalid(format!(
                "Mirno holds at most {} projects. Use one of them.",
                self.setup.limits.projects_max
            )));
        }
        ensure_project_name_free(&projects, &name, None)?;
        let project = Project {
            id: ProjectId::generate(),
            name,
            default_connection_id: None,
            sample_data: false,
        };
        let stored = project.clone();
        self.db(move |db| db.upsert_project(&stored)).await?;
        self.publish_project(&project).await;
        Ok(project)
    }

    pub(crate) async fn rename_project(
        self: &Arc<Self>,
        id: ProjectId,
        name: String,
    ) -> Result<SetupResponse, ServiceError> {
        let _serial = self.setup.serial().await;
        let name = self.project_name(&name).await?;
        let current = self.project(&id).await?;
        if !self.is_user_project(&current) {
            return Err(super::denied("A sample project keeps its name."));
        }
        let projects = self.db(|db| db.list_projects()).await?;
        ensure_project_name_free(&projects, &name, Some(&id))?;
        let (target, new_name) = (id.clone(), name);
        let project = self
            .db(move |db| db.rename_project(&target, &new_name))
            .await?
            .ok_or_else(|| not_found("project"))?;
        self.publish_project(&project).await;
        Ok(SetupResponse::RenameProject { project })
    }
}

pub(super) fn is_project_name_taken(
    projects: &[Project],
    name: &str,
    own: Option<&ProjectId>,
) -> bool {
    let wanted = name.to_lowercase();
    projects
        .iter()
        .any(|p| Some(&p.id) != own && p.name.trim().to_lowercase() == wanted)
}

fn ensure_project_name_free(
    projects: &[Project],
    name: &str,
    own: Option<&ProjectId>,
) -> Result<(), ServiceError> {
    if is_project_name_taken(projects, name, own) {
        return Err(ServiceError::new(
            ErrorCode::NameTaken,
            format!("A project called {name} already exists. Choose another name."),
        ));
    }
    Ok(())
}
