//! The tool surface offered to agents and MCP clients. No tool approves, commits or grants.

mod area_names;
mod artifacts;
mod proposals;
mod queries;
mod relationships;
mod schema;
mod views;

use crate::{Service, runtime::ConnRuntime, state::TurnCtx, util::not_found};
use async_trait::async_trait;
use mirno_agents::ToolHost;
use mirno_contracts::{
    Actor, ConnectionId, ErrorCode, ProjectId, ServiceError, ToolActivity, ToolCall, ToolOutput,
    ToolState, ToolTarget, ToolView, ViewPage, ViewRequest,
};
use std::sync::Arc;

pub(crate) struct Host {
    pub service: Arc<Service>,
    pub actor: Actor,
}

#[async_trait]
impl ToolHost for Host {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        self.service.run_tool(&self.actor, call).await
    }

    async fn view(&self, request: ViewRequest) -> Result<ViewPage, ServiceError> {
        self.service.view_page(&self.actor, request).await
    }

    async fn left(&self) {
        if let Some(session) = self.actor.session_id() {
            self.service.close_client_session(session).await;
        }
    }
}

/// A finished call: what the agent gets, and the line people see in the conversation.
struct Done {
    output: ToolOutput,
    summary: String,
    detail: Option<String>,
}

/// What a call does, as it follows "Could not" in the conversation.
fn verb(call: &ToolCall) -> &'static str {
    match call {
        ToolCall::ListTargets {} => "list targets",
        ToolCall::SearchSchema { .. } => "search table definitions",
        ToolCall::DescribeTable { .. } => "read a table definition",
        ToolCall::ShowRelationships { .. } => "show how tables connect",
        ToolCall::SuggestAreaNames { .. } => "suggest names",
        ToolCall::RunReadQuery { .. } => "run a query",
        ToolCall::ExplainQuery { .. } => "explain a query",
        ToolCall::ShowResult { .. } => "show a result",
        ToolCall::OpenWorkspace { .. } => "open a workspace tab",
        ToolCall::ProposeChange { .. } => "draft a change proposal",
    }
}

/// How a call that runs is shown. The window puts the time beside it.
fn doing(call: &ToolCall) -> &'static str {
    match call {
        ToolCall::ListTargets {} => "Listing targets",
        ToolCall::SearchSchema { .. } => "Searching table definitions",
        ToolCall::DescribeTable { .. } => "Reading a table definition",
        ToolCall::ShowRelationships { .. } => "Looking up how tables connect",
        ToolCall::SuggestAreaNames { .. } => "Suggesting names",
        ToolCall::RunReadQuery { .. } => "Running a query",
        ToolCall::ExplainQuery { .. } => "Explaining a query",
        ToolCall::ShowResult { .. } => "Preparing a result",
        ToolCall::OpenWorkspace { .. } => "Opening a workspace tab",
        ToolCall::ProposeChange { .. } => "Drafting a change proposal",
    }
}

/// How a call that failed is shown.
fn failed_activity(verb: &str, error: &ServiceError) -> (ToolState, String) {
    match error.code {
        ErrorCode::PermissionDenied | ErrorCode::GrantRequired | ErrorCode::GrantExpired => {
            (ToolState::Denied, format!("Was not allowed to {verb}"))
        }
        ErrorCode::Cancelled => (
            ToolState::Cancelled,
            format!("Stopped before it could {verb}"),
        ),
        _ => (ToolState::Failed, format!("Could not {verb}")),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

impl Service {
    pub(crate) async fn run_tool(
        self: &Arc<Self>,
        actor: &Actor,
        call: ToolCall,
    ) -> Result<ToolOutput, ServiceError> {
        self.ensure_open()?;
        if matches!(actor, Actor::Person) {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Tools are for agents and external clients.",
            ));
        }
        // A connection that has ended calls nothing any more.
        self.client_session(actor)?;
        let (tool, verb, doing) = (call.name(), verb(&call), doing(&call));
        let call_id = format!("call_{}", uuid::Uuid::now_v7().simple());
        let turn = self.turn_for(actor);
        let activity = |summary: String, detail: Option<String>, state: ToolState| ToolActivity {
            call_id: call_id.clone(),
            tool: tool.to_owned(),
            summary,
            detail,
            state,
        };
        if let Some(turn) = &turn {
            if turn.asking.stopped() {
                return Err(ServiceError::new(
                    ErrorCode::Cancelled,
                    "The turn was stopped.",
                ));
            }
            self.upsert_tool(turn, activity(doing.to_owned(), None, ToolState::Running))
                .await;
        }
        let result = self.dispatch_tool(actor, call, turn.as_deref()).await;
        let (last, outcome) = match result {
            Ok(done) => (
                activity(done.summary, done.detail, ToolState::Succeeded),
                Ok(done.output),
            ),
            Err(error) => {
                let (state, summary) = failed_activity(verb, &error);
                let detail = Some(error.message.clone());
                (activity(summary, detail, state), Err(error))
            }
        };
        if let Some(turn) = &turn {
            self.upsert_tool(turn, last).await;
        }
        outcome
    }

    async fn dispatch_tool(
        self: &Arc<Self>,
        actor: &Actor,
        call: ToolCall,
        turn: Option<&TurnCtx>,
    ) -> Result<Done, ServiceError> {
        match call {
            ToolCall::ListTargets {} => self.list_targets(actor).await,
            ToolCall::SearchSchema {
                connection_id,
                query,
            } => self.search_tables(actor, &connection_id, &query).await,
            ToolCall::DescribeTable {
                connection_id,
                schema,
                table,
            } => {
                self.describe_table(actor, &connection_id, schema.as_deref(), &table)
                    .await
            }
            ToolCall::ShowRelationships {
                connection_id,
                tables,
            } => {
                self.show_relationships(actor, turn, &connection_id, &tables)
                    .await
            }
            ToolCall::SuggestAreaNames {
                connection_id,
                names,
            } => {
                self.suggest_area_names(actor, turn, &connection_id, names)
                    .await
            }
            ToolCall::RunReadQuery {
                connection_id,
                sql,
                params,
                title,
                note,
            } => {
                let run = queries::ToolRun {
                    connection: connection_id,
                    sql,
                    params,
                    title,
                    note,
                };
                self.run_read_query(actor, turn, run).await
            }
            ToolCall::ExplainQuery {
                connection_id,
                sql,
                params,
            } => {
                self.explain_query(actor, &connection_id, &sql, params)
                    .await
            }
            ToolCall::ShowResult { result_id, chart } => {
                self.show_result(actor, &result_id, chart).await
            }
            ToolCall::OpenWorkspace { artifact_id } => {
                self.open_workspace(actor, &artifact_id).await
            }
            ToolCall::ProposeChange {
                connection_id,
                title,
                intent,
                sql,
            } => {
                let draft = proposals::Draft { title, intent, sql };
                self.propose_change(actor, turn, &connection_id, draft)
                    .await
            }
        }
    }

    /// The project an agent's conversation or a paired program belongs to. A person is not tied
    /// to one.
    pub(crate) async fn actor_project(
        &self,
        actor: &Actor,
    ) -> Result<Option<ProjectId>, ServiceError> {
        if let Some(session) = self.client_session(actor)? {
            return Ok(Some(session.client.project_id.clone()));
        }
        let Some(id) = actor.thread_id().cloned() else {
            return Ok(None);
        };
        let thread = self.db(move |db| db.get_thread(&id)).await?;
        thread
            .map(|t| Some(t.project_id))
            .ok_or_else(|| not_found("thread"))
    }

    async fn scoped_runtime(
        &self,
        actor: &Actor,
        id: &ConnectionId,
    ) -> Result<Arc<ConnRuntime>, ServiceError> {
        let project = self.actor_project(actor).await?;
        let rt = match self.runtime(id) {
            // It may have been in another project, which a program is told nothing about.
            Err(_) if actor.client_id().is_some() => return Err(not_found("connection")),
            found => found?,
        };
        if project.is_some_and(|project| rt.seed.project_id != project) {
            // The same answer as for a connection that does not exist.
            return Err(not_found("connection"));
        }
        rt.ensure_open_to_agents()?;
        Ok(rt)
    }

    async fn list_targets(&self, actor: &Actor) -> Result<Done, ServiceError> {
        let project = self.actor_project(actor).await?;
        let targets: Vec<ToolTarget> = self
            .connections
            .all()
            .into_iter()
            .filter(|rt| project.as_ref().is_none_or(|p| &rt.seed.project_id == p))
            .filter(|rt| !rt.is_closed_to_agents())
            .map(|rt| ToolTarget {
                connection_id: rt.id().clone(),
                name: rt.name(),
                environment: rt.seed.environment,
                dialect: rt.seed.dialect,
                permission: rt.rules().permission,
            })
            .collect();
        let mut text = String::from("Targets you can ask about:\n");
        for t in &targets {
            text.push_str(&format!(
                "- {} (connectionId {}, environment {:?}, dialect {:?}, permission {:?})\n",
                t.name, t.connection_id, t.environment, t.dialect, t.permission
            ));
        }
        Ok(Done {
            summary: format!("Listed {}", plural(targets.len(), "target", "targets")),
            detail: None,
            output: ToolOutput {
                text,
                view: Some(ToolView::Targets { targets }),
                ticket: None,
            },
        })
    }
}
