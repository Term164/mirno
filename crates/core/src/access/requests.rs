//! Asking a person for access, and what comes of the answer.

use super::{Asker, Coverage, Ended, Wanted};
use crate::{
    AccessPrompt, Service,
    audit::AllowedBy,
    runtime::ConnRuntime,
    state::{AccessAnswer, Asked, Question, Refused, TurnCtx},
    util::{Guard, broken_off, invalid, not_found},
};
use mirno_contracts::{
    AccessDecision, AccessRequest, AccessRequestId, Actor, AgentEvent, ErrorCode, Grant,
    GrantAction, Message, MessagePart, ServiceError, TableRef,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::oneshot;

/// All that an agent can do with a database before a change. Writing is never part of a grant.
const EVERY_READ: &[GrantAction] = &[GrantAction::ReadMetadata, GrantAction::RunQuery];

const DENIED: &str = "The person denied access.";

fn person_said_no() -> ServiceError {
    ServiceError::new(ErrorCode::PermissionDenied, DENIED)
}

/// How a question to a person ended when the person answered it.
enum Answer {
    Yes,
    No,
}

impl Answer {
    fn granted(self) -> Result<(), ServiceError> {
        match self {
            Self::Yes => Ok(()),
            Self::No => Err(person_said_no()),
        }
    }
}

/// Whether one question covers the conversation. A paired program has no conversation, and Mirno
/// cannot see where it sends what it reads, so it asks for each table.
fn asks_once(wanted: &Wanted<'_>) -> bool {
    matches!(wanted.actor, Actor::Agent { .. }) && wanted.rt.rules().asks_once_per_conversation
}

/// Whether a request is for a whole conversation, as `asks_once` makes them.
fn covers_the_conversation(request: &AccessRequest) -> bool {
    matches!(request.actor, Actor::Agent { .. })
        && request.tables.is_empty()
        && EVERY_READ
            .iter()
            .all(|action| request.actions.contains(action))
}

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
    /// Asks a person for `base` access to `tables` (empty means every table) once.
    pub(crate) async fn ask_access(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        base: &[GrantAction],
        tables: &[TableRef],
        purpose: &str,
    ) -> Result<(), ServiceError> {
        let wanted = Wanted {
            actor,
            rt,
            actions: &self.required_actions(actor, base),
            tables,
            columns: &[],
        };
        self.request_access(wanted, purpose).await
    }

    async fn project_scope_allows(
        &self,
        actor: &Actor,
        rt: &ConnRuntime,
    ) -> Result<(), ServiceError> {
        match self.actor_project(actor).await? {
            Some(project) if project != rt.seed.project_id => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                format!("{} belongs to a different project.", rt.name()),
            )),
            _ => Ok(()),
        }
    }

    /// Asks a person for what is wanted, one question at a time for each asker. An agent can make
    /// several calls at once, and one answer often settles all of them.
    pub(super) async fn request_access(
        self: &Arc<Self>,
        wanted: Wanted<'_>,
        purpose: &str,
    ) -> Result<(), ServiceError> {
        // What set the question off is said, also when the question is about more.
        let reason = format!("{purpose} on {}.", describe_tables(wanted.tables));
        let every_read = self.required_actions(wanted.actor, EVERY_READ);
        let question_about = if asks_once(&wanted) {
            Wanted {
                actions: &every_read,
                tables: &[],
                ..wanted
            }
        } else {
            wanted
        };
        let Some(asker) = self.asker(wanted.actor)? else {
            return self
                .ask_person(question_about, &reason, None)
                .await
                .and_then(Answer::granted);
        };
        let question = asker.asking().take_turn().await;
        if let Some(told) = question.ended_meanwhile(Asked::of_wanted(&question_about)) {
            return Err(told.clone());
        }
        if asker.asking().stopped() {
            return Err(ServiceError::new(
                ErrorCode::Cancelled,
                "This was stopped before it was allowed.",
            ));
        }
        if let Coverage::Covered(_) = self.check_grants(wanted).await? {
            return Ok(());
        }
        match asker {
            Asker::Turn(_) => {
                self.ask_one(question_about, &reason, &asker, question)
                    .await
            }
            Asker::Client(_) => {
                self.ask_beyond_the_call(question_about, &reason, asker, question)
                    .await
            }
        }
    }

    /// Other hosts give up on a call long before a person has read a question. The question then
    /// stays open for as long as the program is connected, and the answer counts for its next
    /// call. There is one at most, because it keeps holding its turn.
    async fn ask_beyond_the_call(
        self: &Arc<Self>,
        wanted: Wanted<'_>,
        reason: &str,
        asker: Asker,
        question: Question,
    ) -> Result<(), ServiceError> {
        let service = Arc::clone(self);
        let (actor, rt) = (wanted.actor.clone(), Arc::clone(wanted.rt));
        let (actions, tables) = (wanted.actions.to_vec(), wanted.tables.to_vec());
        let (columns, reason) = (wanted.columns.to_vec(), reason.to_owned());
        let asked = tokio::spawn(async move {
            let wanted = Wanted {
                actor: &actor,
                rt: &rt,
                actions: &actions,
                tables: &tables,
                columns: &columns,
            };
            service.ask_one(wanted, &reason, &asker, question).await
        });
        asked
            .await
            .map_err(|error| broken_off("access question", &error))?
    }

    async fn ask_one(
        self: &Arc<Self>,
        wanted: Wanted<'_>,
        reason: &str,
        asker: &Asker,
        question: Question,
    ) -> Result<(), ServiceError> {
        let answer = self.ask_person(wanted, reason, Some(asker)).await;
        // Calls that waited for this question are told how it ended, a no or running out of time.
        let ended = match &answer {
            Ok(Answer::Yes) => None,
            Ok(Answer::No) => Some(person_said_no()),
            Err(error) => Some(error.clone()),
        };
        question.settle(ended.map(|told| Refused::new(Asked::of_wanted(&wanted), told)));
        answer.and_then(Answer::granted)
    }

    async fn ask_person(
        self: &Arc<Self>,
        wanted: Wanted<'_>,
        reason: &str,
        asker: Option<&Asker>,
    ) -> Result<Answer, ServiceError> {
        let turn = asker.and_then(Asker::turn);
        let Wanted {
            actor, rt, tables, ..
        } = wanted;
        let known = rt.expected_identity.guard().clone();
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
            actions: wanted.actions.to_vec(),
            tables: tables.to_vec(),
            reason: reason.to_owned(),
            provider_name: leaves_device.then_some(provider_name).flatten(),
            leaves_device,
        };
        if matches!(actor, Actor::Agent { .. }) && rt.reads_without_asking() {
            self.create_grant(
                &request,
                rt,
                known,
                Vec::new(),
                AllowedBy::ConnectionSetting,
            )
            .await?;
            return Ok(Answer::Yes);
        }
        if rt.rules().grants_local_agents && !leaves_device {
            let grant = self
                .create_grant(&request, rt, known, Vec::new(), AllowedBy::LocalRule)
                .await?;
            if let Some(turn) = turn {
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
            return Ok(Answer::Yes);
        }

        if let Some(error) = self.clients.refusal(&request, self.clock.now()) {
            return Err(error);
        }
        let mut rx = self.pending_access.open(request.clone(), known);
        if let Some(turn) = turn {
            self.push_part(
                turn,
                MessagePart::Access {
                    request: request.clone(),
                    decision: AccessDecision::Pending,
                },
            )
            .await;
        }
        self.publish_agent(AgentEvent::AccessRequested {
            turn_id: turn.map(|t| t.turn_id.clone()),
            thread_id: turn.map(|t| t.thread_id.clone()),
            message_id: turn.map(|t| t.message_id.clone()),
            request: request.clone(),
        })
        .await;

        let wait = Duration::from_secs(self.grants.access_request_timeout_seconds);
        let mut stop = asker.map(|asker| asker.asking().watch());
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
                Ok(AccessAnswer::Allowed) => (Ok(Answer::Yes), AccessDecision::Allowed),
                Ok(AccessAnswer::Declined) => (Ok(Answer::No), AccessDecision::Denied),
                Ok(AccessAnswer::Denied(reason)) => (Err(reason), AccessDecision::Denied),
                Err(_) => (Err("The request was withdrawn.".to_owned()), AccessDecision::Denied),
            },
            () = tokio::time::sleep(wait) => self.withdraw(&request.id, &mut rx, AccessDecision::Expired, "No one answered the access request in time.").await,
            () = stopped => self.withdraw(&request.id, &mut rx, AccessDecision::Denied, "This was stopped before access was answered.").await,
        };
        if let Some(turn) = turn {
            self.set_access_decision(turn, &request.id, decision).await;
        }
        self.publish_agent(AgentEvent::AccessResolved {
            request_id: request.id.clone(),
            decision,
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
    ) -> (Result<Answer, String>, AccessDecision) {
        if self.pending_access.take(id).is_some() {
            return (Err(reason.to_owned()), decision);
        }
        match rx.await {
            Ok(AccessAnswer::Allowed) => (Ok(Answer::Yes), AccessDecision::Allowed),
            _ => (Err(reason.to_owned()), decision),
        }
    }

    /// Closes a question whose turn has ended, for example because the agent's program did.
    pub(crate) async fn expire_request(&self, turn: &TurnCtx, id: &AccessRequestId) {
        self.pending_access
            .deny(id, "The turn ended before access was answered.");
        let decision = AccessDecision::Expired;
        self.set_access_decision(turn, id, decision).await;
        self.publish_agent(AgentEvent::AccessResolved {
            request_id: id.clone(),
            decision,
        })
        .await;
    }

    /// A stored request nobody waits for any more, for example because Mirno was closed while it
    /// was open, has expired. Showing it as open would offer buttons that do nothing.
    pub(crate) fn settle_stored_requests(&self, mut messages: Vec<Message>) -> Vec<Message> {
        for part in messages.iter_mut().flat_map(|m| m.parts.iter_mut()) {
            if let MessagePart::Access { request, decision } = part
                && *decision == AccessDecision::Pending
                && !self.pending_access.is_open(&request.id)
            {
                *decision = AccessDecision::Expired;
            }
        }
        messages
    }

    pub(crate) fn validate_denied_columns(
        &self,
        columns: &[String],
    ) -> Result<Vec<String>, ServiceError> {
        if columns.len() > self.grants.denied_columns_max {
            return Err(invalid("Too many columns were listed."));
        }
        let rules = self.setup.rules();
        let mut out: Vec<String> = Vec::with_capacity(columns.len());
        for column in columns {
            let column = rules
                .identifier("column name", column)
                .map_err(|_| invalid("A column name contained characters that are not allowed."))?;
            if !out.iter().any(|c| c.eq_ignore_ascii_case(&column)) {
                out.push(column);
            }
        }
        Ok(out)
    }

    /// A person said no to a program. That also answers what its other connections ask, as far as
    /// it is the same. Comes before the program hears of it, so it cannot ask again in between.
    fn refused(&self, request: &AccessRequest) {
        let now = self.clock.now();
        self.clients.answered(request, Some(person_said_no()), now);
        for open in self.pending_access.of_clients() {
            if open.id != request.id
                && open.actor.client_id() == request.actor.client_id()
                && self.clients.refusal(&open, now).is_some()
            {
                self.pending_access.decline(&open.id);
            }
        }
    }

    /// The renderer's answer to an access request.
    pub(crate) async fn resolve_access(
        self: &Arc<Self>,
        id: &AccessRequestId,
        allow: bool,
        denied_columns: &[String],
    ) -> Result<Option<Grant>, ServiceError> {
        if !allow {
            if let Some(request) = self.pending_access.request(id) {
                self.refused(&request);
            }
            return if self.pending_access.decline(id) {
                Ok(None)
            } else {
                Err(not_found("access request"))
            };
        }
        let denied = self.validate_denied_columns(denied_columns)?;
        let prompt = self.pending_access.begin_prompt(id)?;
        let (request, known) = (prompt.request.clone(), prompt.known.clone());
        let project_name = {
            let project = request.target.project_id.clone();
            self.db(move |db| db.get_project(&project))
                .await?
                .map_or_else(|| request.target.project_id.to_string(), |p| p.name)
        };
        let rt = self.runtime(&request.target.connection_id);
        let (connection_name, environment) = match &rt {
            Ok(rt) => (rt.name(), rt.seed.environment),
            Err(_) => {
                self.pending_access
                    .deny(id, "The connection no longer exists.");
                return Err(not_found("connection"));
            }
        };
        let question = AccessPrompt {
            request: request.clone(),
            asker_name: self.asker_name(&request.actor),
            project_name,
            connection_name,
            environment,
            denied_columns: denied.clone(),
            whole_conversation: covers_the_conversation(&request).then(|| self.grant_lasts()),
        };
        let pressed = self.pressed(crate::Question::Access(question)).await;
        let confirmed = pressed == Some(true);

        let Some(answer) = prompt.end() else {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "That request is no longer open. Nothing was granted.",
            ));
        };
        let rt = match self.runtime(&request.target.connection_id) {
            Ok(rt) if confirmed && rt.revision() == request.target.revision => rt,
            Ok(_) if confirmed => {
                let _ = answer.send(AccessAnswer::Denied(
                    "The connection changed while the request was open.".to_owned(),
                ));
                return Err(ServiceError::new(
                    ErrorCode::TargetChanged,
                    "The connection changed while the request was open. Nothing was granted.",
                ));
            }
            _ => {
                // A dialog nobody pressed counts as a no for a program, so it cannot bring
                // the dialog up again and again for someone who is away.
                self.refused(&request);
                let _ = answer.send(if pressed == Some(false) {
                    AccessAnswer::Declined
                } else {
                    AccessAnswer::Denied(DENIED.to_owned())
                });
                return Ok(None);
            }
        };
        match self
            .create_grant(&request, &rt, known, denied, AllowedBy::Dialog)
            .await
        {
            Ok(grant) => {
                self.clients.answered(&request, None, self.clock.now());
                let _ = answer.send(AccessAnswer::Allowed);
                if self.client_session(&request.actor).is_err() {
                    // It left while the grant was made, so nobody else would end it.
                    return self
                        .end_grant(grant.id, Ended::WithItsHolder)
                        .await
                        .map(Some);
                }
                Ok(Some(grant))
            }
            Err(error) => {
                let reason = if error.code == ErrorCode::TargetChanged {
                    error.message.clone()
                } else {
                    "The grant could not be saved.".to_owned()
                };
                let _ = answer.send(AccessAnswer::Denied(reason));
                Err(error)
            }
        }
    }
}
