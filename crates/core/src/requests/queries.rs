use crate::{
    Service,
    artifacts::unrun_version,
    query::{Launch, ReadRequest},
    util::stamp,
};
use mirno_contracts::{
    Actor, ArtifactId, ErrorCode, ExplainPlan, QueryId, QueryParam, ServiceError,
};
use std::sync::Arc;

impl Service {
    pub(super) async fn run_artifact(
        self: &Arc<Self>,
        request_id: &str,
        id: &ArtifactId,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<(QueryId, u32), ServiceError> {
        let artifact = self.load_artifact(id).await?;
        let key = id.clone();
        if self.db(move |db| db.is_artifact_closed(&key)).await? {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "This tab is closed. Reopen it to run it.",
            ));
        }
        // Always the artifact's own target, never the selected environment.
        let rt = self.runtime(&artifact.target.connection_id)?;
        let prepared = self
            .prepare_read(ReadRequest {
                actor: &Actor::Person,
                rt: &rt,
                pinned_revision: Some(artifact.target.revision),
                sql: &sql,
                params: &params,
                request_id,
                purpose: "run a query",
            })
            .await?;
        let added = unrun_version(0, &sql, &params, stamp(self.clock.now()));
        let (key, persist) = (id.clone(), rt.persists_values());
        let version = self
            .db(move |db| db.add_version(&key, added, persist))
            .await?;
        self.remember_params(id, Some(version), &params, &rt);
        // The version is stored. A window that misses this update sees it when the query ends.
        let _ = self.reload_artifact(id).await;
        let handle = self.launch(Launch {
            actor: Actor::Person,
            request_id: request_id.to_owned(),
            prepared,
            sql,
            params,
            artifact: Some((id.clone(), version)),
            thread: None,
            budget: self.budget_for(&Actor::Person),
        });
        Ok((handle.query_id, version))
    }

    pub(super) async fn explain_artifact(
        self: &Arc<Self>,
        request_id: &str,
        id: &ArtifactId,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<ExplainPlan, ServiceError> {
        let artifact = self.load_artifact(id).await?;
        let rt = self.runtime(&artifact.target.connection_id)?;
        let prepared = self
            .prepare_read(ReadRequest {
                actor: &Actor::Person,
                rt: &rt,
                pinned_revision: Some(artifact.target.revision),
                sql: &sql,
                params: &params,
                request_id,
                purpose: "explain a query",
            })
            .await?;
        self.explain_for_person(&prepared, &sql, params, id).await
    }
}
