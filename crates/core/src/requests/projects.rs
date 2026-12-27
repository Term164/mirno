use crate::{
    Service,
    util::{invalid, not_found},
};
use mirno_contracts::{Connection, ConnectionId, Project, ProjectId, Response, ServiceError};
use std::sync::Arc;

impl Service {
    pub(super) async fn bootstrap(&self) -> Result<Response, ServiceError> {
        let mut projects = self.db(|db| db.list_projects()).await?;
        // A build without the samples opens the same data folder. Their databases are not there.
        projects.retain(|p| !p.sample_data || self.project_order.contains(&p.id));
        // Configured order first; anything else keeps the store's order after them.
        projects.sort_by_key(|p| {
            self.project_order
                .iter()
                .position(|id| *id == p.id)
                .unwrap_or(usize::MAX)
        });
        Ok(Response::Bootstrap {
            app_version: self.app_version.clone(),
            public_pages: self.help.repository.public,
            content_storage: self.store.content().clone(),
            projects,
            connections: self.connections.all().iter().map(|rt| rt.view()).collect(),
            providers: self.providers.list(),
            access_requests: self.pending_access.of_clients(),
        })
    }

    pub(super) async fn connect(
        self: &Arc<Self>,
        id: &ConnectionId,
    ) -> Result<Connection, ServiceError> {
        let rt = self.runtime(id)?;
        self.connect_runtime(&rt).await?;
        Ok(rt.view())
    }

    pub(super) async fn disconnect(&self, id: &ConnectionId) -> Result<Connection, ServiceError> {
        let rt = self.runtime(id)?;
        self.disconnect_runtime(&rt).await;
        Ok(rt.view())
    }

    pub(super) async fn set_default_connection(
        &self,
        project: ProjectId,
        connection: ConnectionId,
    ) -> Result<Project, ServiceError> {
        if self.runtime(&connection)?.seed.project_id != project {
            return Err(invalid("That connection belongs to a different project."));
        }
        self.db(move |db| {
            db.set_default_connection(&project, &connection)?;
            db.get_project(&project)
        })
        .await?
        .ok_or_else(|| not_found("project"))
    }
}
