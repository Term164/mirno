use crate::{
    Service,
    artifacts::validate_chart,
    util::{Guard, invalid, not_found, stamp},
};
use mirno_contracts::{
    Actor, Artifact, ArtifactId, ChartSpec, ConnectionId, ProjectId, QueryParam, SavedQuery,
    SavedQueryId, ServiceError, ThreadId,
};
use mirno_store::scrub_params;

impl Service {
    pub(super) async fn open_artifacts(
        &self,
        project: ProjectId,
    ) -> Result<Vec<Artifact>, ServiceError> {
        let list = self.db(move |db| db.list_open_artifacts(&project)).await?;
        Ok(list.into_iter().map(|a| self.overlay(a)).collect())
    }

    pub(super) async fn create_artifact(
        &self,
        connection: &ConnectionId,
        thread: Option<ThreadId>,
        title: &str,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<Artifact, ServiceError> {
        let rt = self.runtime(connection)?;
        if let Some(id) = thread.clone() {
            match self.db(move |db| db.get_thread(&id)).await? {
                Some(t) if t.project_id == rt.seed.project_id => {}
                Some(_) => return Err(invalid("That thread belongs to a different project.")),
                None => return Err(not_found("thread")),
            }
        }
        let artifact = Artifact {
            id: ArtifactId::generate(),
            thread_id: thread,
            title: title.trim().to_owned(),
            target: rt.target(),
            copied_from: None,
            draft_sql: sql,
            draft_params: params.clone(),
            versions: Vec::new(),
            updated_at: stamp(self.clock.now()),
        };
        self.insert_artifact(&rt, &artifact, &Actor::Person).await?;
        self.remember_params(&artifact.id, None, &params, &rt);
        self.publish_artifact(&artifact).await;
        Ok(artifact)
    }

    pub(super) async fn update_draft(
        &self,
        id: &ArtifactId,
        title: Option<String>,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<Artifact, ServiceError> {
        let current = self.load_artifact(id).await?;
        let rt = self.runtime(&current.target.connection_id)?;
        let persist = rt.persists_values();
        self.remember_params(id, None, &params, &rt);
        let (stored, now) = (id.clone(), stamp(self.clock.now()));
        self.db(move |db| db.update_draft(&stored, title.as_deref(), &sql, &params, persist, &now))
            .await?;
        self.reload_artifact(id).await
    }

    pub(super) async fn set_chart(
        &self,
        id: &ArtifactId,
        version: u32,
        chart: Option<ChartSpec>,
    ) -> Result<Artifact, ServiceError> {
        let current = self.load_artifact(id).await?;
        let found = current
            .versions
            .iter()
            .find(|v| v.version == version)
            .ok_or_else(|| not_found("version"))?;
        if let Some(chart) = &chart {
            let summary = found
                .result
                .as_ref()
                .ok_or_else(|| invalid("Run the query before adding a chart."))?;
            let page = self.first_page(&summary.result_id);
            let sample = page.as_ref().map(|p| p.rows.as_slice());
            validate_chart(
                chart,
                &summary.columns,
                sample,
                self.limits.chart_text_max_chars,
            )?;
        }
        self.store_chart(id, version, chart).await
    }

    /// The same query on another connection, without the values that belong to the first one.
    pub(super) async fn copy_artifact(
        &self,
        source: &ArtifactId,
        connection: &ConnectionId,
    ) -> Result<Artifact, ServiceError> {
        let source = self.load_artifact(source).await?;
        let rt = self.runtime(connection)?;
        let last = source.versions.last().map(|v| v.sql.clone());
        let sql = if source.draft_sql.trim().is_empty() {
            last.unwrap_or_default()
        } else {
            source.draft_sql
        };
        let artifact = Artifact {
            id: ArtifactId::generate(),
            thread_id: None,
            title: format!("{} (copy)", source.title),
            target: rt.target(),
            copied_from: Some(source.target.connection_id),
            draft_sql: sql,
            draft_params: scrub_params(&source.draft_params),
            versions: Vec::new(),
            updated_at: stamp(self.clock.now()),
        };
        self.insert_artifact(&rt, &artifact, &Actor::Person).await?;
        self.publish_artifact(&artifact).await;
        Ok(artifact)
    }

    /// The person opened the tab, also one they closed before. From here on it runs again, and it
    /// is among the open ones after a restart.
    pub(super) async fn open_artifact(&self, id: &ArtifactId) -> Result<Artifact, ServiceError> {
        let artifact = self.load_artifact(id).await?;
        let key = id.clone();
        self.db(move |db| db.set_artifact_closed(&key, false))
            .await?;
        Ok(artifact)
    }

    pub(super) async fn close_artifact(&self, id: ArtifactId) -> Result<(), ServiceError> {
        let artifact = self.load_artifact(&id).await?;
        if let Ok(rt) = self.runtime(&artifact.target.connection_id) {
            rt.consoles.guard().remove(&id);
        }
        self.db(move |db| db.set_artifact_closed(&id, true)).await
    }

    pub(super) async fn save_query(
        &self,
        artifact: &ArtifactId,
        title: &str,
    ) -> Result<SavedQuery, ServiceError> {
        let artifact = self.load_artifact(artifact).await?;
        let last = artifact.versions.last().map(|v| v.sql.clone());
        let saved = SavedQuery {
            id: SavedQueryId::generate(),
            title: title.trim().to_owned(),
            sql: last.unwrap_or(artifact.draft_sql),
            target: artifact.target,
            updated_at: stamp(self.clock.now()),
        };
        let stored = saved.clone();
        self.db(move |db| db.insert_saved_query(&stored)).await?;
        Ok(saved)
    }
}
