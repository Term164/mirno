use super::Done;
use crate::{
    Service,
    access::Wanted,
    artifacts::validate_chart,
    state::Shown,
    util::{invalid, not_found},
};
use mirno_contracts::{
    Actor, Artifact, ArtifactId, ChartSpec, ErrorCode, GrantAction, ResultId, ResultSummary,
    ServiceError, ToolOutput, ToolView,
};
use std::sync::Arc;

const IN_WORKSPACE: &str = "The result is now shown in the workspace. The rows stay on the device.";

impl Service {
    /// One version of a tab with its rows, for a host that may show them. Never for a model.
    pub(super) fn result_view(
        &self,
        artifact: &Artifact,
        version: u32,
        summary: ResultSummary,
        chart: Option<ChartSpec>,
    ) -> Result<ToolView, ServiceError> {
        let rt = self.runtime(&artifact.target.connection_id)?;
        let shown = artifact
            .versions
            .iter()
            .find(|v| v.version == version)
            .ok_or_else(|| not_found("version"))?;
        Ok(ToolView::Result {
            artifact_id: artifact.id.clone(),
            title: artifact.title.clone(),
            connection_name: rt.name(),
            environment: rt.seed.environment,
            permission: rt.rules().permission,
            sql: shown.sql.clone(),
            note: shown.note.clone(),
            first_page: self.first_page(&summary.result_id),
            summary,
            chart,
        })
    }

    pub(super) async fn show_result(
        self: &Arc<Self>,
        actor: &Actor,
        result_id: &ResultId,
        chart: Option<ChartSpec>,
    ) -> Result<Done, ServiceError> {
        let meta = self.authorize_result(actor, result_id).await?;
        let (artifact_id, version) = meta
            .artifact
            .ok_or_else(|| invalid("That result is not attached to a tab."))?;
        let rt = self.runtime(&meta.target.connection_id)?;
        let auth = self
            .authorize_actor(
                Wanted {
                    actor,
                    rt: &rt,
                    actions: &[GrantAction::RunQuery],
                    tables: &meta.tables,
                    columns: &[],
                },
                "show a result",
            )
            .await?;
        if let Some(chart) = &chart {
            let page = self.first_page(result_id);
            let sample = page.as_ref().map(|p| p.rows.as_slice());
            validate_chart(
                chart,
                &meta.columns,
                sample,
                self.limits.chart_text_max_chars,
            )?;
        }
        let summary = meta
            .summary
            .ok_or_else(|| invalid("That result has not finished yet."))?;
        let artifact = self
            .store_chart(&artifact_id, version, chart.clone())
            .await?;
        let title = artifact.title.clone();
        let output = match self.client_session(actor)? {
            Some(session) if auth.may_show_in_host => {
                let shown = Shown {
                    result_id: result_id.clone(),
                    artifact_id,
                    version,
                    chart,
                };
                ToolOutput {
                    text: "The result is now shown in Mirno, and here if this program shows views. The rows in a view are not given to you."
                        .to_owned(),
                    view: None,
                    ticket: Some(session.views.open(shown, self.clients.limits.views_per_session_max)),
                }
            }
            Some(_) => ToolOutput {
                text: IN_WORKSPACE.to_owned(),
                view: None,
                ticket: None,
            },
            None => ToolOutput {
                text: IN_WORKSPACE.to_owned(),
                view: Some(self.result_view(&artifact, version, summary, chart)?),
                ticket: None,
            },
        };
        Ok(Done {
            summary: "Showed 1 result".to_owned(),
            detail: Some(title),
            output,
        })
    }

    pub(super) async fn open_workspace(
        self: &Arc<Self>,
        actor: &Actor,
        artifact_id: &ArtifactId,
    ) -> Result<Done, ServiceError> {
        // Ownership comes first, before anything about the tab is read or parsed. A tab that is
        // someone else's and a tab that does not exist get the same answer.
        let refused = || {
            ServiceError::new(
                ErrorCode::PermissionDenied,
                "That tab was not created by this caller.",
            )
        };
        let key = artifact_id.clone();
        let creator = self.db(move |db| db.artifact_creator(&key)).await?;
        match (&creator, actor) {
            (Some(created), actor) if created == actor => {}
            _ => return Err(refused()),
        }
        let artifact = self.load_artifact(artifact_id).await?;
        if matches!(actor, Actor::ExternalClient { .. }) {
            let rt = self.runtime(&artifact.target.connection_id)?;
            let statement = mirno_policy::classify_read(rt.seed.dialect, &artifact.draft_sql)?;
            self.authorize_statement(
                actor,
                &rt,
                &statement,
                &[GrantAction::RunQuery],
                "open a result in the app",
            )
            .await?;
            self.clients.count_opening(actor, self.clock.now())?;
        }
        let id = artifact_id.clone();
        self.db(move |db| db.set_artifact_closed(&id, false))
            .await?;
        let artifact = self.reload_artifact(artifact_id).await?;
        if matches!(actor, Actor::ExternalClient { .. }) {
            self.publish_artifact_request(&artifact).await;
        }
        Ok(Done {
            summary: "Opened 1 workspace tab".to_owned(),
            detail: Some(artifact.title),
            output: ToolOutput {
                text: "Asked Mirno to open the tab. Nothing was run.".to_owned(),
                view: None,
                ticket: None,
            },
        })
    }
}
