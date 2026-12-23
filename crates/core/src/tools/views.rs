//! What the view of a paired program gets. A model never calls this.

use crate::{
    Service,
    state::Shown,
    util::{internal, not_found},
};
use mirno_contracts::{
    Actor, Connection, ErrorCode, NextAction, ProjectId, ResultEnvelope, ResultSchema,
    ServiceError, ViewChoice, ViewPage, ViewRequest, ViewTarget,
};
use std::sync::Arc;

fn no_views() -> ServiceError {
    ServiceError::new(
        ErrorCode::PermissionDenied,
        "Only a paired program can show results.",
    )
}

/// The same for a ticket of another connection and for one that never was.
fn ended() -> ServiceError {
    ServiceError::new(
        ErrorCode::ResultExpired,
        "This view has ended. Ask the agent to show the result again.",
    )
    .with_action(NextAction::RunAgain)
}

impl Service {
    /// One page for a view. Who asks, whose result it is and what a person allowed are checked for
    /// every page, and nobody is asked for more.
    pub(super) async fn view_page(
        self: &Arc<Self>,
        actor: &Actor,
        request: ViewRequest,
    ) -> Result<ViewPage, ServiceError> {
        self.ensure_open()?;
        let session = self.client_session(actor)?.ok_or_else(no_views)?;
        let shown = session.views.get(&request.ticket).ok_or_else(ended)?;
        let (result, pages) = self.envelope(&shown).await?;
        // The rows come last, so that access taken back a moment ago still counts.
        let rows = if pages == 0 && request.page == 0 {
            self.authorize_result(actor, &shown.result_id).await?;
            Vec::new()
        } else {
            self.fetch_page(actor, &shown.result_id, request.page)
                .await?
                .rows
        };
        Ok(ViewPage {
            result,
            artifact_id: Some(shown.artifact_id),
            page: request.page,
            pages,
            rows,
        })
    }

    async fn envelope(
        self: &Arc<Self>,
        shown: &Shown,
    ) -> Result<(ResultEnvelope, u32), ServiceError> {
        let artifact = self.load_artifact(&shown.artifact_id).await?;
        let connection = self.runtime(&artifact.target.connection_id)?.view();
        let version = artifact
            .versions
            .into_iter()
            .find(|v| v.version == shown.version)
            .ok_or_else(|| not_found("version"))?;
        let summary = version
            .result
            .ok_or_else(|| internal("view", &"the version has no result"))?;
        let envelope = ResultEnvelope {
            schema: ResultSchema::V1,
            sample: false,
            title: artifact.title,
            target: self.view_target(connection).await?,
            sql: version.sql,
            params: version.params,
            note: version.note,
            executed_at: summary.executed_at,
            columns: summary.columns,
            row_count: summary.rows,
            truncated: summary.truncated.is_some(),
            view: match shown.chart {
                Some(_) => ViewChoice::Chart,
                None => ViewChoice::Table,
            },
            chart: shown.chart.clone(),
        };
        Ok((envelope, summary.pages))
    }

    async fn view_target(&self, connection: Connection) -> Result<ViewTarget, ServiceError> {
        Ok(ViewTarget {
            project: self.project_name_of(connection.project_id).await?,
            name: connection.name,
            environment: connection.environment,
            permission: connection.permission,
            snapshot_at: connection.snapshot_at,
        })
    }

    async fn project_name_of(&self, id: ProjectId) -> Result<Option<String>, ServiceError> {
        let project = self.db(move |db| db.get_project(&id)).await?;
        Ok(project.map(|project| project.name))
    }
}
