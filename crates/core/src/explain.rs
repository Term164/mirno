//! Planning a statement on a read-only session. A plan never executes it.

use crate::{
    Service,
    audit::{Audit, AuditKind, Outcome},
    query::{
        CancelReason, Prepared, Recheck, Registered, StopWhenDropped, at, role_of, wait_cancel,
    },
    runtime::Pin,
    util::broken_off,
};
use mirno_contracts::{
    Actor, ArtifactId, ErrorCode, ExplainPlan, NextAction, QueryParam, ServiceError,
};
use mirno_drivers::ExplainRequest;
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

fn changed_while() -> ServiceError {
    ServiceError::new(
        ErrorCode::TargetChanged,
        "The connection changed while the query was being planned.",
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
        self.plan(prepared, &Actor::Person, sql, params, Some(tab))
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
        let Registered {
            id: key,
            cancel: stop,
            ..
        } = self.register_query(&prepared, &actor, actor.thread_id().cloned());
        let _given_up = StopWhenDropped::new(self, key.clone());
        let service = Arc::clone(self);
        let planned = tokio::spawn(async move {
            let started = Instant::now();
            let result = service
                .plan_until(stop, &prepared, &actor, &sql, params)
                .await;
            service.queries.remove(&key);
            service
                .record(Audit {
                    kind: AuditKind::Explain,
                    actor: &actor,
                    rt: Some(&prepared.rt),
                    request_id: key.as_str(),
                    allowed_by: prepared.auth.by.clone(),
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
            .map_err(|error| broken_off("explain task", &error))?
    }

    /// Plans until it is stopped or the access behind it ends.
    async fn plan_until(
        &self,
        mut stop: watch::Receiver<Option<CancelReason>>,
        prepared: &Prepared,
        actor: &Actor,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<ExplainPlan, ServiceError> {
        tokio::select! {
            planned = self.plan_with_grants(prepared, actor, sql, params) => planned,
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
        actor: &Actor,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<ExplainPlan, ServiceError> {
        let plan = self.plan(prepared, actor, sql, params, None).await?;
        self.recheck(prepared, actor)
            .await
            .map_err(|failed| match failed {
                Recheck::Outdated => changed_while(),
                Recheck::Refused(error) => error,
            })?;
        Ok(plan)
    }

    async fn plan(
        &self,
        prepared: &Prepared,
        actor: &Actor,
        sql: &str,
        params: Vec<QueryParam>,
        tab: Option<&ArtifactId>,
    ) -> Result<ExplainPlan, ServiceError> {
        let rt = &prepared.rt;
        let role = role_of(actor);
        let _place = rt.place(role).await?;
        // Waiting for a place can take a while: look again before touching the database.
        self.recheck(prepared, actor)
            .await
            .map_err(|failed| match failed {
                Recheck::Outdated => changed_before(),
                Recheck::Refused(error) => error,
            })?;
        let mut lease = self.lease(rt, role, tab.cloned().map(Pin::Tab)).await?;
        let timeout = Duration::from_millis(self.budget_for(actor).timeout_ms);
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
