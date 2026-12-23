//! Planning a statement on a read-only session. A plan never executes it.

use crate::{
    Service,
    audit::{Audit, AuditKind, Outcome},
    query::{AckTracker, CancelReason, Prepared, StopWhenDropped, at, wait_cancel},
    service::WorkGuard,
    state::ActiveQuery,
    util::internal,
};
use mirno_contracts::{
    Actor, ArtifactId, ErrorCode, ExplainPlan, NextAction, QueryId, QueryParam, ServiceError,
    defaults::QueryBudget,
};
use mirno_drivers::{ExplainRequest, SessionRole};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::watch;

const CAVEAT: &str = "These are the database's own estimates. Nothing was run or timed.";

fn changed_before() -> ServiceError {
    ServiceError::new(
        ErrorCode::TargetChanged,
        "The connection changed before the query could be planned.",
    )
}

impl Service {
    /// Plans on the tab's own session.
    pub(crate) async fn explain_for_person(
        &self,
        prepared: &Prepared,
        sql: &str,
        params: Vec<QueryParam>,
        tab: &ArtifactId,
    ) -> Result<ExplainPlan, ServiceError> {
        let budget = self.limits.manual;
        self.plan(
            prepared,
            SessionRole::Console,
            budget,
            sql,
            params,
            Some(tab),
        )
        .await
    }

    /// Planning for an agent or external client follows the same rules as running: it can be
    /// stopped, it ends with its grants, and it is recorded.
    ///
    /// It runs in a task of its own, so that one the caller gives up on is still stopped and
    /// recorded.
    pub(crate) async fn explain_for_agent(
        self: &Arc<Self>,
        prepared: Prepared,
        actor: Actor,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<ExplainPlan, ServiceError> {
        let (cancel, stop) = watch::channel(None);
        let key = QueryId::generate();
        self.queries.add(
            key.clone(),
            ActiveQuery {
                connection: prepared.rt.id().clone(),
                revision: prepared.target.revision,
                cancel,
                thread: actor.thread_id().cloned(),
                session: actor.session_id().cloned(),
                grants: prepared.auth.grant_ids.clone(),
                acks: Arc::new(AckTracker::new()),
            },
        );
        let _given_up = StopWhenDropped::new(self, key.clone());
        let guard = WorkGuard::new(self);
        let service = Arc::clone(self);
        let planned = tokio::spawn(async move {
            let _guard = guard;
            let started = Instant::now();
            let result = service.plan_until(stop, &prepared, &sql, params).await;
            service.queries.remove(&key);
            service
                .record(Audit {
                    kind: AuditKind::Explain,
                    actor: &actor,
                    rt: Some(&prepared.rt),
                    request_id: key.as_str(),
                    authorization: &prepared.auth.label,
                    elapsed: started.elapsed(),
                    rows: None,
                    outcome: match &result {
                        Ok(_) => Outcome::Planned,
                        Err(error) => Outcome::Failed(error.code),
                    },
                })
                .await;
            result
        });
        planned
            .await
            .map_err(|error| internal("explain task", &error))?
    }

    /// Plans until it is stopped or the access behind it ends.
    async fn plan_until(
        &self,
        mut stop: watch::Receiver<Option<CancelReason>>,
        prepared: &Prepared,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<ExplainPlan, ServiceError> {
        tokio::select! {
            planned = self.plan_with_grants(prepared, self.limits.agent, sql, params) => planned,
            _ = wait_cancel(&mut stop) => Err(ServiceError::new(
                ErrorCode::Cancelled,
                "Planning was stopped because the access behind it ended or was withdrawn.",
            )),
            () = at(self.access_ends(&prepared.auth)) => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Access ended while the query was being planned.",
            )),
        }
    }

    /// The grants must hold before the engine is asked, and at the same revision before the plan
    /// leaves.
    async fn plan_with_grants(
        &self,
        prepared: &Prepared,
        budget: QueryBudget,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<ExplainPlan, ServiceError> {
        let role = SessionRole::AgentReader;
        let plan = self.plan(prepared, role, budget, sql, params, None).await?;
        self.grants_still_live(&prepared.auth.grant_ids, prepared.target.revision)
            .await?;
        if prepared.is_outdated() {
            return Err(ServiceError::new(
                ErrorCode::TargetChanged,
                "The connection changed while the query was being planned.",
            ));
        }
        Ok(plan)
    }

    async fn plan(
        &self,
        prepared: &Prepared,
        role: SessionRole,
        budget: QueryBudget,
        sql: &str,
        params: Vec<QueryParam>,
        tab: Option<&ArtifactId>,
    ) -> Result<ExplainPlan, ServiceError> {
        let rt = &prepared.rt;
        let _permit = Arc::clone(&rt.permits)
            .acquire_owned()
            .await
            .map_err(|_| internal("permit", &"semaphore closed"))?;
        // Waiting for the permit can take a while: look again before touching the database.
        if prepared.is_outdated() {
            return Err(changed_before());
        }
        if role == SessionRole::AgentReader {
            self.grants_still_live(&prepared.auth.grant_ids, prepared.target.revision)
                .await?;
        }
        let mut lease = self.lease(rt, role, tab).await?;
        let timeout = Duration::from_millis(budget.timeout_ms);
        let grace = Duration::from_millis(self.limits.metadata.timeout_ms);
        let request = ExplainRequest {
            sql: sql.to_owned(),
            params,
            scope: prepared.scope.clone(),
            names: Some(prepared.names.clone()),
            timeout,
        };
        let planned = tokio::time::timeout(timeout + grace, lease.session().explain(request))
            .await
            .map_err(|_| {
                ServiceError::new(ErrorCode::TimedOut, "Planning the query took too long.")
                    .with_action(NextAction::Retry)
            })?
            .map_err(ServiceError::from)?;
        lease.release();
        Ok(ExplainPlan {
            target: rt.target(),
            nodes: planned.nodes,
            raw: planned.raw,
            caveats: vec![CAVEAT.to_owned()],
        })
    }
}
