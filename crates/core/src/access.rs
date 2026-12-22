//! Grants and access requests. A grant exists only after the trusted confirmation says yes.

use crate::{
    AccessPrompt, Service,
    runtime::ConnRuntime,
    turns::TurnCtx,
    util::{Guard, invalid, not_found, stamp, store_error},
};
use chrono::Duration as ChronoDuration;
use mirno_contracts::{
    AccessDecision, AccessRequest, AccessRequestId, Actor, AgentEvent, ErrorCode, Grant,
    GrantAction, GrantId, Message, MessagePart, NextAction, ServiceError, ServiceEvent, TableRef,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::oneshot;

pub(crate) enum AccessAnswer {
    Allowed,
    Denied(String),
}

pub(crate) struct PendingAccess {
    pub request: AccessRequest,
    pub tx: oneshot::Sender<AccessAnswer>,
    pub prompting: bool,
}

/// What authorized a call: every grant that contributed, with the scope the engine must enforce.
#[derive(Debug, Clone, Default)]
pub(crate) struct Authorization {
    pub grant_ids: Vec<GrantId>,
    pub label: String,
    pub may_share_rows: bool,
    pub may_show_in_host: bool,
    /// Tables the engine may read. `None` means the grant covers every table.
    pub tables: Option<Vec<TableRef>>,
    /// Columns the contributing grants deny.
    pub denied_columns: Vec<String>,
    /// The earliest moment a contributing grant ends.
    pub expires_at: Option<chrono::DateTime<chrono::Utc>>,
    /// The earliest monotonic end of a contributing grant.
    pub deadline: Option<tokio::time::Instant>,
}

impl Authorization {
    pub(crate) fn person() -> Self {
        Self {
            grant_ids: Vec::new(),
            label: "person".to_owned(),
            may_share_rows: true,
            may_show_in_host: true,
            tables: None,
            denied_columns: Vec::new(),
            expires_at: None,
            deadline: None,
        }
    }
}

const MAX_DENIED_COLUMNS: usize = 256;
const MAX_IDENTIFIER: usize = 128;

fn describe_tables(tables: &[TableRef]) -> String {
    if tables.is_empty() {
        "the tables it can see".to_owned()
    } else {
        tables
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Service {
    /// `(leaves_device, display name)` for an actor. An external host is assumed to send data off the device.
    pub(crate) fn actor_provider(&self, actor: &Actor) -> (bool, Option<String>) {
        match actor {
            Actor::Person => (false, None),
            Actor::Agent { provider_id, .. } => self
                .provider_infos()
                .into_iter()
                .find(|p| &p.id == provider_id)
                .map_or((true, None), |p| (p.leaves_device, Some(p.name))),
            Actor::ExternalClient { name, .. } => (true, Some(name.clone())),
        }
    }

    fn required_actions(&self, actor: &Actor, base: &[GrantAction]) -> Vec<GrantAction> {
        let mut actions = base.to_vec();
        if self.actor_provider(actor).0 {
            actions.push(GrantAction::ShareWithProvider);
        }
        if matches!(actor, Actor::ExternalClient { .. }) && base.contains(&GrantAction::RunQuery) {
            actions.push(GrantAction::ShowInHost);
        }
        actions
    }

    /// Resolves what authorizes `actor`, asking a person once when a grant is missing.
    pub(crate) async fn authorize_actor(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        base: &[GrantAction],
        tables: &[TableRef],
        columns: &[String],
        purpose: &str,
    ) -> Result<Authorization, ServiceError> {
        if matches!(actor, Actor::Person) {
            return Ok(Authorization::person());
        }
        let required = self.required_actions(actor, base);
        if tables.is_empty() {
            // Nothing is named, so nothing can be asked for. An all-tables grant is only ever made
            // on purpose, never because a statement happened to name no table.
            return self.authorize_tableless(actor, rt, &required).await;
        }
        for attempt in 0..2 {
            match self
                .check_grants(actor, rt, &required, tables, columns)
                .await?
            {
                Ok(auth) => return Ok(auth),
                Err(()) if attempt == 0 => {
                    self.request_access(actor, rt, &required, tables, purpose)
                        .await?;
                }
                Err(()) => break,
            }
        }
        Err(ServiceError::new(
            ErrorCode::PermissionDenied,
            "Access to this database was not granted.",
        ))
    }

    /// A statement that names no table, such as `SELECT 1`, runs only when the actor already
    /// holds a live grant to run queries on this connection.
    async fn authorize_tableless(
        &self,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        required: &[GrantAction],
    ) -> Result<Authorization, ServiceError> {
        match self.check_grants(actor, rt, required, &[], &[]).await? {
            Ok(auth) => Ok(auth),
            Err(()) => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "This query names no table, so there is nothing to ask access for. Run a query on a named table first, then try again.",
            )
            .with_action(NextAction::RequestAccess)),
        }
    }

    /// Inner `Err(())` means a grant is missing or expired. The outer error is a definite refusal.
    pub(crate) async fn check_grants(
        &self,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        required: &[GrantAction],
        tables: &[TableRef],
        columns: &[String],
    ) -> Result<Result<Authorization, ()>, ServiceError> {
        let connection = rt.id().clone();
        let grants = self
            .store
            .call(move |db| db.unrevoked_grants(&connection))
            .await
            .map_err(store_error)?;
        let grants = self.harden(grants);
        self.evaluate(actor, rt, required, tables, columns, &grants)
    }

    /// A grant ends when either clock says so. One without a monotonic deadline is from an earlier
    /// run or unknown, and counts as ended.
    pub(crate) fn harden(&self, mut grants: Vec<Grant>) -> Vec<Grant> {
        let deadlines = self.grant_deadlines.guard();
        let now = tokio::time::Instant::now();
        for grant in &mut grants {
            if deadlines.get(&grant.id).is_none_or(|end| now >= *end) {
                grant.expires_at = stamp(chrono::DateTime::<chrono::Utc>::UNIX_EPOCH);
            }
        }
        grants
    }

    /// Each action must be covered, for every table and column, by one grant on its own.
    /// Grants are never combined so that one supplies the table and another the action.
    pub(crate) fn evaluate(
        &self,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        required: &[GrantAction],
        tables: &[TableRef],
        columns: &[String],
        grants: &[Grant],
    ) -> Result<Result<Authorization, ()>, ServiceError> {
        let now = self.clock.now();
        let target = rt.target();
        let mut contributing: Vec<&Grant> = Vec::new();
        let mut run_query: Option<&Grant> = None;
        for action in required {
            let covering = grants
                .iter()
                .filter(|g| g.actions.contains(action))
                .find(|g| {
                    mirno_policy::authorize(
                        actor,
                        &target,
                        *action,
                        tables,
                        columns,
                        std::slice::from_ref(*g),
                        now,
                    )
                    .is_ok()
                });
            match covering {
                Some(grant) => {
                    if !contributing.iter().any(|c| c.id == grant.id) {
                        contributing.push(grant);
                    }
                    if *action == GrantAction::RunQuery {
                        run_query = Some(grant);
                    }
                }
                None => {
                    return match mirno_policy::authorize(
                        actor, &target, *action, tables, columns, grants, now,
                    ) {
                        Ok(()) => Ok(Err(())),
                        Err(e)
                            if matches!(
                                e.code,
                                ErrorCode::GrantRequired | ErrorCode::GrantExpired
                            ) =>
                        {
                            Ok(Err(()))
                        }
                        Err(e) if e.code == ErrorCode::PermissionDenied => {
                            // A denied column is a refusal. A table outside the grant is a missing grant.
                            let covered = !columns.is_empty()
                                && mirno_policy::authorize(
                                    actor,
                                    &target,
                                    *action,
                                    tables,
                                    &[],
                                    grants,
                                    now,
                                )
                                .is_ok();
                            if covered { Err(e) } else { Ok(Err(())) }
                        }
                        Err(e) => Err(e),
                    };
                }
            }
        }
        let expires_at = contributing
            .iter()
            .filter_map(|g| chrono::DateTime::parse_from_rfc3339(&g.expires_at).ok())
            .map(|t| t.with_timezone(&chrono::Utc))
            .min();
        let mut denied: Vec<String> = Vec::new();
        for grant in &contributing {
            for column in &grant.denied_columns {
                if !denied.contains(column) {
                    denied.push(column.clone());
                }
            }
        }
        let leaves_device = self.actor_provider(actor).0;
        let ids: Vec<GrantId> = contributing.iter().map(|g| g.id.clone()).collect();
        Ok(Ok(Authorization {
            label: if ids.is_empty() {
                "grant".to_owned()
            } else {
                format!(
                    "grant:{}",
                    ids.iter()
                        .map(GrantId::as_str)
                        .collect::<Vec<_>>()
                        .join("+")
                )
            },
            grant_ids: ids,
            may_share_rows: !leaves_device || required.contains(&GrantAction::ShareWithProvider),
            may_show_in_host: matches!(actor, Actor::Agent { .. })
                || required.contains(&GrantAction::ShowInHost),
            tables: run_query.and_then(|g| (!g.tables.is_empty()).then(|| g.tables.clone())),
            denied_columns: denied,
            expires_at,
            deadline: contributing
                .iter()
                .filter_map(|g| self.grant_deadlines.guard().get(&g.id).copied())
                .min(),
        }))
    }

    /// Asks a person for `base` access to `tables` (empty means every table) once.
    pub(crate) async fn ask_access(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        base: &[GrantAction],
        tables: &[TableRef],
        purpose: &str,
    ) -> Result<(), ServiceError> {
        let required = self.required_actions(actor, base);
        self.request_access(actor, rt, &required, tables, purpose)
            .await
    }

    /// The candidates this actor may see, each checked on its own. Nothing is inferred from an
    /// empty scope: a table-limited grant shows only its tables.
    pub(crate) async fn authorized_tables(
        &self,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        base: &[GrantAction],
        candidates: &[TableRef],
    ) -> Result<Vec<(TableRef, Authorization)>, ServiceError> {
        if matches!(actor, Actor::Person) {
            return Ok(candidates
                .iter()
                .map(|t| (t.clone(), Authorization::person()))
                .collect());
        }
        let required = self.required_actions(actor, base);
        let connection = rt.id().clone();
        let grants = self
            .store
            .call(move |db| db.unrevoked_grants(&connection))
            .await
            .map_err(store_error)?;
        let grants = self.harden(grants);
        let mut out = Vec::new();
        for table in candidates {
            if let Ok(auth) = self.evaluate(
                actor,
                rt,
                &required,
                std::slice::from_ref(table),
                &[],
                &grants,
            )? {
                out.push((table.clone(), auth));
            }
        }
        Ok(out)
    }

    /// Every grant that allowed work must still be live, unexpired and for the current revision.
    pub(crate) async fn grants_still_live(
        &self,
        ids: &[GrantId],
        revision: u32,
    ) -> Result<(), ServiceError> {
        let now = self.clock.now();
        for id in ids {
            let key = id.clone();
            let grant = self
                .store
                .call(move |db| db.get_grant(&key))
                .await
                .map_err(store_error)?;
            let live = grant
                .map(|g| self.harden(vec![g]))
                .as_ref()
                .and_then(|g| g.first())
                .is_some_and(|g| {
                    g.revoked_at.is_none()
                        && g.revision == revision
                        && chrono::DateTime::parse_from_rfc3339(&g.expires_at)
                            .is_ok_and(|t| t > now)
                });
            if !live {
                return Err(ServiceError::new(
                    ErrorCode::PermissionDenied,
                    "Access to this result ended. Ask again to see it.",
                ));
            }
        }
        Ok(())
    }

    async fn project_scope_allows(
        &self,
        actor: &Actor,
        rt: &ConnRuntime,
    ) -> Result<(), ServiceError> {
        if let Actor::Agent { thread_id, .. } = actor {
            let id = thread_id.clone();
            let thread = self
                .store
                .call(move |db| db.get_thread(&id))
                .await
                .map_err(store_error)?;
            match thread {
                Some(t) if t.project_id == rt.seed.project_id => {}
                _ => {
                    return Err(ServiceError::new(
                        ErrorCode::PermissionDenied,
                        format!(
                            "{} belongs to a different project than this conversation.",
                            rt.name()
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    pub(crate) async fn create_grant(
        &self,
        request: &AccessRequest,
        rt: &ConnRuntime,
        denied_columns: Vec<String>,
        authorization: &str,
    ) -> Result<Grant, ServiceError> {
        let now = self.clock.now();
        let ttl = self
            .grants
            .default_ttl_seconds
            .min(self.grants.maximum_ttl_seconds);
        let grant = Grant {
            id: GrantId::generate(),
            actor: request.actor.clone(),
            project_id: rt.seed.project_id.clone(),
            connection_id: rt.id().clone(),
            revision: rt.revision(),
            actions: request.actions.clone(),
            tables: request.tables.clone(),
            denied_columns,
            created_at: stamp(now),
            expires_at: stamp(now + ChronoDuration::seconds(ttl)),
            revoked_at: None,
        };
        {
            let now = tokio::time::Instant::now();
            let mut deadlines = self.grant_deadlines.guard();
            // A grant without a deadline counts as ended, so past ones need not be kept.
            deadlines.retain(|_, end| *end > now);
            deadlines.insert(
                grant.id.clone(),
                now + Duration::from_secs(u64::try_from(ttl).unwrap_or(0)),
            );
        }
        let stored = grant.clone();
        self.store
            .call(move |db| db.insert_grant(&stored))
            .await
            .map_err(store_error)?;
        let event = self.audit_event(
            "grant",
            &request.actor,
            Some(rt),
            "-",
            authorization,
            0,
            None,
            "granted",
        );
        self.audit(event).await;
        self.hub
            .broadcast(ServiceEvent::Grant {
                grant: grant.clone(),
            })
            .await;
        Ok(grant)
    }

    async fn request_access(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        actions: &[GrantAction],
        tables: &[TableRef],
        purpose: &str,
    ) -> Result<(), ServiceError> {
        self.project_scope_allows(actor, rt).await?;
        // The dialog names every table. A list too long to show cannot be agreed to.
        if tables.len() > self.grants.tables_per_request_max {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                format!(
                    "This needs access to {} tables. Mirno asks for at most {} at a time. Use fewer tables.",
                    tables.len(),
                    self.grants.tables_per_request_max
                ),
            ));
        }
        let (leaves_device, provider_name) = self.actor_provider(actor);
        let request = AccessRequest {
            id: AccessRequestId::generate(),
            actor: actor.clone(),
            target: rt.target(),
            actions: actions.to_vec(),
            tables: tables.to_vec(),
            reason: format!("{purpose} on {}.", describe_tables(tables)),
            provider_name: leaves_device.then_some(provider_name).flatten(),
            leaves_device,
        };
        let turn = self.turn_for(actor);

        if rt.seed.environment == mirno_contracts::Environment::Local && !leaves_device {
            // A local database is one scope: the grant covers every table.
            let local = AccessRequest {
                tables: Vec::new(),
                ..request.clone()
            };
            let grant = self
                .create_grant(&local, rt, Vec::new(), "auto-local")
                .await?;
            if let Some(turn) = &turn {
                self.push_part(
                    turn,
                    MessagePart::Notice {
                        text: format!(
                            "Allowed reads on {} automatically because it is a local database. The grant ends at {}.",
                            rt.name(), grant.expires_at
                        ),
                    },
                )
                .await;
            }
            return Ok(());
        }

        let (tx, mut rx) = oneshot::channel();
        self.pending_access.guard().insert(
            request.id.clone(),
            PendingAccess {
                request: request.clone(),
                tx,
                prompting: false,
            },
        );
        if let Some(turn) = &turn {
            self.push_part(
                turn,
                MessagePart::Access {
                    request: request.clone(),
                    decision: AccessDecision::Pending,
                },
            )
            .await;
        }
        self.hub
            .broadcast(ServiceEvent::Agent {
                event: AgentEvent::AccessRequested {
                    turn_id: turn.as_ref().map(|t| t.turn_id.clone()),
                    thread_id: turn.as_ref().map(|t| t.thread_id.clone()),
                    message_id: turn.as_ref().map(|t| t.message_id.clone()),
                    request: request.clone(),
                },
            })
            .await;

        let wait = Duration::from_secs(self.grants.access_request_timeout_seconds);
        let mut stop = turn.as_ref().map(|t| t.stop.subscribe());
        let stopped = async {
            match stop.as_mut() {
                Some(rx) => {
                    let _ = rx.wait_for(|s| *s).await;
                }
                None => std::future::pending().await,
            }
        };
        let (answer, decision) = tokio::select! {
            answer = &mut rx => match answer {
                Ok(AccessAnswer::Allowed) => (Ok(()), AccessDecision::Allowed),
                Ok(AccessAnswer::Denied(reason)) => (Err(reason), AccessDecision::Denied),
                Err(_) => (Err("The request was withdrawn.".to_owned()), AccessDecision::Denied),
            },
            () = tokio::time::sleep(wait) => self.withdraw(&request.id, &mut rx, AccessDecision::Expired, "No one answered the access request in time.").await,
            () = stopped => self.withdraw(&request.id, &mut rx, AccessDecision::Denied, "The turn was stopped before access was answered.").await,
        };
        if let Some(turn) = &turn {
            self.set_access_decision(turn, &request.id, decision).await;
        }
        self.hub
            .broadcast(ServiceEvent::Agent {
                event: AgentEvent::AccessResolved {
                    request_id: request.id.clone(),
                    decision,
                },
            })
            .await;
        answer.map_err(|reason| ServiceError::new(ErrorCode::PermissionDenied, reason))
    }

    /// Takes the request off the table. If an answer was already on its way, that answer wins.
    async fn withdraw(
        &self,
        id: &AccessRequestId,
        rx: &mut oneshot::Receiver<AccessAnswer>,
        decision: AccessDecision,
        reason: &str,
    ) -> (Result<(), String>, AccessDecision) {
        let removed = self.pending_access.guard().remove(id).is_some();
        if removed {
            return (Err(reason.to_owned()), decision);
        }
        match rx.await {
            Ok(AccessAnswer::Allowed) => (Ok(()), AccessDecision::Allowed),
            _ => (Err(reason.to_owned()), decision),
        }
    }

    /// A stored request nobody waits for any more, for example because Mirno was closed while it
    /// was open, has expired. Showing it as open would offer buttons that do nothing.
    pub(crate) fn settle_stored_requests(&self, mut messages: Vec<Message>) -> Vec<Message> {
        let open = self.pending_access.guard();
        for part in messages.iter_mut().flat_map(|m| m.parts.iter_mut()) {
            if let MessagePart::Access { request, decision } = part
                && *decision == AccessDecision::Pending
                && !open.contains_key(&request.id)
            {
                *decision = AccessDecision::Expired;
            }
        }
        messages
    }

    /// Denies one request without a prompt.
    pub(crate) fn deny_pending(&self, id: &AccessRequestId, reason: &str) -> bool {
        match self.pending_access.guard().remove(id) {
            Some(entry) => {
                let _ = entry.tx.send(AccessAnswer::Denied(reason.to_owned()));
                true
            }
            None => false,
        }
    }

    pub(crate) fn validate_denied_columns(columns: &[String]) -> Result<Vec<String>, ServiceError> {
        if columns.len() > MAX_DENIED_COLUMNS {
            return Err(invalid("Too many columns were listed."));
        }
        let mut out: Vec<String> = Vec::with_capacity(columns.len());
        for column in columns {
            let ok = !column.is_empty()
                && column.len() <= MAX_IDENTIFIER
                && !column.chars().any(crate::util::is_unsafe_char);
            if !ok {
                return Err(invalid(
                    "A column name contained characters that are not allowed.",
                ));
            }
            if !out.iter().any(|c| c.eq_ignore_ascii_case(column)) {
                out.push(column.clone());
            }
        }
        Ok(out)
    }

    /// The renderer's answer to an access request.
    pub(crate) async fn resolve_access(
        self: &Arc<Self>,
        id: &AccessRequestId,
        allow: bool,
        denied_columns: &[String],
    ) -> Result<Option<Grant>, ServiceError> {
        if !allow {
            return if self.deny_pending(id, "The person denied access.") {
                Ok(None)
            } else {
                Err(not_found("access request"))
            };
        }
        let denied = Self::validate_denied_columns(denied_columns)?;
        let request = self
            .pending_access
            .guard()
            .get(id)
            .map(|entry| entry.request.clone())
            .ok_or_else(|| not_found("access request"))?;
        let project_name = {
            let project = request.target.project_id.clone();
            self.store
                .call(move |db| db.get_project(&project))
                .await
                .map_err(store_error)?
                .map_or_else(|| request.target.project_id.to_string(), |p| p.name)
        };
        // From here on every path takes the request off the table, so it cannot stay marked.
        match self.pending_access.guard().get_mut(id) {
            None => return Err(not_found("access request")),
            Some(entry) if entry.prompting => {
                return Err(ServiceError::new(
                    ErrorCode::Busy,
                    "This request is already waiting for confirmation.",
                ));
            }
            Some(entry) => entry.prompting = true,
        }
        let rt = self.runtime(&request.target.connection_id);
        let (connection_name, environment) = match &rt {
            Ok(rt) => (rt.name(), rt.seed.environment),
            Err(_) => {
                self.deny_pending(id, "The connection no longer exists.");
                return Err(not_found("connection"));
            }
        };
        let prompt = AccessPrompt {
            request: request.clone(),
            project_name,
            connection_name,
            environment,
            denied_columns: denied.clone(),
        };
        let wait = Duration::from_secs(self.grants.access_request_timeout_seconds);
        let confirmed = tokio::time::timeout(wait, self.confirmation.confirm_access(prompt))
            .await
            .unwrap_or(false);

        let entry = self.pending_access.guard().remove(id);
        let Some(entry) = entry else {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "That request is no longer open. Nothing was granted.",
            ));
        };
        let rt = match self.runtime(&request.target.connection_id) {
            Ok(rt) if confirmed && rt.revision() == request.target.revision => rt,
            Ok(_) if confirmed => {
                let _ = entry.tx.send(AccessAnswer::Denied(
                    "The connection changed while the request was open.".to_owned(),
                ));
                return Err(ServiceError::new(
                    ErrorCode::TargetChanged,
                    "The connection changed while the request was open. Nothing was granted.",
                ));
            }
            _ => {
                let _ = entry
                    .tx
                    .send(AccessAnswer::Denied("The person denied access.".to_owned()));
                return Ok(None);
            }
        };
        match self.create_grant(&request, &rt, denied, "confirmed").await {
            Ok(grant) => {
                let _ = entry.tx.send(AccessAnswer::Allowed);
                Ok(Some(grant))
            }
            Err(error) => {
                let _ = entry.tx.send(AccessAnswer::Denied(
                    "The grant could not be saved.".to_owned(),
                ));
                Err(error)
            }
        }
    }

    pub(crate) fn turn_for(&self, actor: &Actor) -> Option<Arc<TurnCtx>> {
        match actor {
            Actor::Agent { thread_id, .. } => self.turns.guard().get(thread_id).cloned(),
            _ => None,
        }
    }
}
