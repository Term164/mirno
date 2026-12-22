//! The tool surface offered to agents and MCP clients. No tool approves, commits or grants.

use crate::{
    Service,
    access::Authorization,
    query::{Launch, Terminal},
    runtime::ConnRuntime,
    turns::TurnCtx,
    util::{
        invalid, model_value, not_found, quote, same_ignoring_case, stamp, store_error, untrusted,
    },
};
use async_trait::async_trait;
use mirno_agents::ToolHost;
use mirno_contracts::{
    Actor, ArtifactId, Catalog, CatalogTable, ChartSpec, Classification, ColumnType, ConnectionId,
    ErrorCode, GrantAction, MessagePart, Proposal, ProposalId, ProposalState, QueryParam, ResultId,
    ResultSummary, ServiceError, ServiceEvent, TableRef, ToolActivity, ToolCall, ToolOutput,
    ToolState, ToolTarget, ToolView, TruncationReason,
};
use std::sync::Arc;

const SEARCH_RESULT_TABLES: usize = 25;
const MAX_CHART_TEXT: usize = 200;

pub(crate) struct Host {
    pub service: Arc<Service>,
    pub actor: Actor,
}

#[async_trait]
impl ToolHost for Host {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        self.service.run_tool(&self.actor, call).await
    }
}

struct Done {
    output: ToolOutput,
    summary: String,
    detail: Option<String>,
}

fn names(call: &ToolCall) -> (&'static str, &'static str) {
    match call {
        ToolCall::ListTargets {} => ("list_targets", "list targets"),
        ToolCall::SearchSchema { .. } => ("search_schema", "search table definitions"),
        ToolCall::DescribeTable { .. } => ("describe_table", "read a table definition"),
        ToolCall::RunReadQuery { .. } => ("run_read_query", "run a query"),
        ToolCall::ExplainQuery { .. } => ("explain_query", "explain a query"),
        ToolCall::ShowResult { .. } => ("show_result", "show a result"),
        ToolCall::OpenWorkspace { .. } => ("open_workspace", "open a workspace tab"),
        ToolCall::ProposeChange { .. } => ("propose_change", "draft a change proposal"),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

fn table_text(table: &CatalogTable) -> String {
    let list = |items: &[String]| {
        items
            .iter()
            .map(|i| quote(i))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut out = format!(
        "{}.{} ({})",
        quote(&table.schema),
        quote(&table.name),
        match table.kind {
            mirno_contracts::RelationKind::Table => "table",
            mirno_contracts::RelationKind::View => "view",
            mirno_contracts::RelationKind::Virtual => "virtual table",
        }
    );
    if let Some(rows) = table.approximate_rows {
        out.push_str(&format!(", about {rows} rows"));
    }
    out.push('\n');
    for column in &table.columns {
        out.push_str(&format!(
            "  {} {}",
            quote(&column.name),
            quote(&column.database_type)
        ));
        if let Some(position) = column.primary_key_position {
            out.push_str(&format!(" primary key {position}"));
        }
        if !column.nullable {
            out.push_str(" not null");
        }
        if column.restricted {
            out.push_str(" RESTRICTED: values cannot be read");
        }
        if let Some(comment) = &column.comment {
            out.push_str(&format!(" -- {}", quote(comment)));
        }
        out.push('\n');
    }
    for index in &table.indexes {
        out.push_str(&format!(
            "  index {}{} on ({})\n",
            quote(&index.name),
            if index.unique { " unique" } else { "" },
            list(&index.columns)
        ));
    }
    for fk in &table.foreign_keys {
        out.push_str(&format!(
            "  foreign key ({}) references {} ({})\n",
            list(&fk.columns),
            quote(&fk.referenced_table),
            list(&fk.referenced_columns)
        ));
    }
    if !table.triggers.is_empty() {
        out.push_str(&format!("  triggers: {}\n", list(&table.triggers)));
    }
    if let Some(comment) = &table.comment {
        out.push_str(&format!("  table comment: {}\n", quote(comment)));
    }
    out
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
        let (tool, verb) = names(&call);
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
            if turn.stopped() {
                return Err(ServiceError::new(
                    ErrorCode::Cancelled,
                    "The turn was stopped.",
                ));
            }
            self.upsert_tool(
                turn,
                activity(format!("Working: {verb}"), None, ToolState::Running),
            )
            .await;
        }
        let result = self.dispatch_tool(actor, call, turn.as_deref()).await;
        let (final_activity, outcome) = match result {
            Ok(done) => (
                activity(done.summary, done.detail, ToolState::Succeeded),
                Ok(done.output),
            ),
            Err(error) => {
                let state = match error.code {
                    ErrorCode::PermissionDenied
                    | ErrorCode::GrantRequired
                    | ErrorCode::GrantExpired => ToolState::Denied,
                    ErrorCode::Cancelled => ToolState::Cancelled,
                    _ => ToolState::Failed,
                };
                let summary = match state {
                    ToolState::Denied => format!("Was not allowed to {verb}"),
                    ToolState::Cancelled => format!("Stopped before it could {verb}"),
                    _ => format!("Could not {verb}"),
                };
                (
                    activity(summary, Some(error.message.clone()), state),
                    Err(error),
                )
            }
        };
        if let Some(turn) = &turn {
            self.upsert_tool(turn, final_activity).await;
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
            ToolCall::ListTargets {} => self.tool_list_targets(actor).await,
            ToolCall::SearchSchema {
                connection_id,
                query,
            } => self.tool_search(actor, &connection_id, &query).await,
            ToolCall::DescribeTable {
                connection_id,
                schema,
                table,
            } => {
                self.tool_describe(actor, &connection_id, schema.as_deref(), &table)
                    .await
            }
            ToolCall::RunReadQuery {
                connection_id,
                sql,
                params,
                title,
                note,
            } => {
                self.tool_run_query(actor, turn, &connection_id, sql, params, title, note)
                    .await
            }
            ToolCall::ExplainQuery {
                connection_id,
                sql,
                params,
            } => self.tool_explain(actor, &connection_id, &sql, params).await,
            ToolCall::ShowResult { result_id, chart } => {
                self.tool_show(actor, &result_id, chart).await
            }
            ToolCall::OpenWorkspace { artifact_id } => self.tool_open(actor, &artifact_id).await,
            ToolCall::ProposeChange {
                connection_id,
                title,
                intent,
                sql,
            } => {
                self.tool_propose(actor, turn, &connection_id, title, intent, sql)
                    .await
            }
        }
    }

    async fn actor_project(
        &self,
        actor: &Actor,
    ) -> Result<Option<mirno_contracts::ProjectId>, ServiceError> {
        match actor {
            Actor::Agent { thread_id, .. } => {
                let id = thread_id.clone();
                let thread = self
                    .store
                    .call(move |db| db.get_thread(&id))
                    .await
                    .map_err(store_error)?;
                thread
                    .map(|t| Some(t.project_id))
                    .ok_or_else(|| not_found("thread"))
            }
            _ => Ok(None),
        }
    }

    async fn scoped_runtime(
        &self,
        actor: &Actor,
        id: &ConnectionId,
    ) -> Result<Arc<ConnRuntime>, ServiceError> {
        let rt = self.runtime(id)?;
        if let Some(project) = self.actor_project(actor).await?
            && rt.seed.project_id != project
        {
            // The same answer as for a connection that does not exist.
            return Err(not_found("connection"));
        }
        Ok(rt)
    }

    async fn tool_list_targets(&self, actor: &Actor) -> Result<Done, ServiceError> {
        let project = self.actor_project(actor).await?;
        let targets: Vec<ToolTarget> = self
            .all_runtimes()
            .into_iter()
            .filter(|rt| project.as_ref().is_none_or(|p| &rt.seed.project_id == p))
            .map(|rt| ToolTarget {
                connection_id: rt.id().clone(),
                name: rt.name(),
                environment: rt.seed.environment,
                dialect: rt.seed.dialect,
                permission: mirno_policy::permission_for(rt.seed.environment),
            })
            .collect();
        let mut text = String::from("Targets you can ask about:\n");
        for t in &targets {
            text.push_str(&format!(
                "- {} (connection_id {}, environment {:?}, dialect {:?}, permission {:?})\n",
                t.name, t.connection_id, t.environment, t.dialect, t.permission
            ));
        }
        Ok(Done {
            summary: format!("Listed {}", plural(targets.len(), "target", "targets")),
            detail: None,
            output: ToolOutput {
                text,
                view: Some(ToolView::Targets { targets }),
            },
        })
    }

    async fn visible_catalog(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
    ) -> Result<Catalog, ServiceError> {
        self.catalog(rt, false).await
    }

    /// Applies what the grants allow to one table: denied columns disappear, and so do indexes and
    /// foreign keys that would name a hidden column or a table outside the grants.
    fn redact(
        rt: &ConnRuntime,
        table: &CatalogTable,
        visible: &[(TableRef, Authorization)],
        auth: &Authorization,
    ) -> CatalogTable {
        let hidden = |auth: &Authorization, name: &str| {
            auth.denied_columns
                .iter()
                .any(|denied| same_ignoring_case(denied, name))
        };
        let mut out = table.clone();
        out.columns.retain(|c| !hidden(auth, &c.name));
        out.indexes
            .retain(|i| !i.columns.iter().any(|c| hidden(auth, c)));
        out.foreign_keys.retain(|fk| {
            // Definitions name a table in another schema as `schema.table`.
            let target = visible.iter().find(|(v, _)| {
                if rt.same_name(&v.schema, &table.schema) {
                    rt.same_name(&v.name, &fk.referenced_table)
                } else {
                    rt.same_name(&format!("{}.{}", v.schema, v.name), &fk.referenced_table)
                }
            });
            !fk.columns.iter().any(|c| hidden(auth, c))
                && target.is_some_and(|(_, theirs)| {
                    !fk.referenced_columns.iter().any(|c| hidden(theirs, c))
                })
        });
        out
    }

    async fn tool_search(
        self: &Arc<Self>,
        actor: &Actor,
        connection: &ConnectionId,
        query: &str,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let catalog = self.visible_catalog(&rt).await?;
        let candidates: Vec<TableRef> = catalog
            .tables
            .iter()
            .map(|t| TableRef {
                schema: t.schema.clone(),
                name: t.name.clone(),
            })
            .collect();
        let mut allowed = self
            .authorized_tables(actor, &rt, &[GrantAction::ReadMetadata], &candidates)
            .await?;
        if allowed.is_empty() {
            self.ask_access(
                actor,
                &rt,
                &[GrantAction::ReadMetadata],
                &[],
                "read table definitions",
            )
            .await?;
            allowed = self
                .authorized_tables(actor, &rt, &[GrantAction::ReadMetadata], &candidates)
                .await?;
            if allowed.is_empty() {
                return Err(ServiceError::new(
                    ErrorCode::PermissionDenied,
                    "Access to table definitions was not granted.",
                ));
            }
        }
        let needle = query.trim().to_lowercase();
        let mut matches: Vec<CatalogTable> = catalog
            .tables
            .iter()
            .filter_map(|t| {
                let (_, auth) = allowed
                    .iter()
                    .find(|(r, _)| r.schema == t.schema && r.name == t.name)?;
                Some(Self::redact(&rt, t, &allowed, auth))
            })
            .filter(|t| {
                needle.is_empty()
                    || t.name.to_lowercase().contains(&needle)
                    || t.columns
                        .iter()
                        .any(|c| c.name.to_lowercase().contains(&needle))
            })
            .collect();
        let found = matches.len();
        matches.truncate(SEARCH_RESULT_TABLES);
        let more = if found > matches.len() {
            format!(
                "\nShowing {} of {found} matching tables. Search for a longer name to narrow it down.",
                matches.len()
            )
        } else {
            String::new()
        };
        let body: String = matches
            .iter()
            .map(table_text)
            .collect::<Vec<_>>()
            .join("\n");
        let text = if matches.is_empty() {
            "No table definitions matched.".to_owned()
        } else {
            format!(
                "Table definitions as of {}. Columns marked RESTRICTED cannot be read.\n{}{more}",
                catalog.indexed_at,
                untrusted(&body)
            )
        };
        Ok(Done {
            summary: format!(
                "Read {}",
                plural(matches.len(), "table definition", "table definitions")
            ),
            detail: None,
            output: ToolOutput {
                text,
                view: Some(ToolView::Tables {
                    tables: matches,
                    indexed_at: catalog.indexed_at,
                }),
            },
        })
    }

    async fn tool_describe(
        self: &Arc<Self>,
        actor: &Actor,
        connection: &ConnectionId,
        schema: Option<&str>,
        table: &str,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let catalog = self.visible_catalog(&rt).await?;
        let found = catalog.tables.iter().find(|t| {
            rt.same_name(&t.name, table)
                && rt.same_name(&t.schema, schema.unwrap_or(&rt.default_schema()))
        });
        // The question is the same whether or not the table exists, so a missing answer
        // never reveals a table the grants hide.
        let scope = found.map_or_else(
            || TableRef {
                schema: schema.map_or_else(|| rt.default_schema(), str::to_owned),
                name: table.to_owned(),
            },
            |t| TableRef {
                schema: t.schema.clone(),
                name: t.name.clone(),
            },
        );
        let unavailable = || {
            ServiceError::new(
                ErrorCode::NotFound,
                format!("No table definition named {table} is available to you."),
            )
        };
        let mut allowed = self
            .authorized_tables(
                actor,
                &rt,
                &[GrantAction::ReadMetadata],
                std::slice::from_ref(&scope),
            )
            .await?;
        if allowed.is_empty() {
            // One question per table: the definition and the first read are asked together.
            self.ask_access(
                actor,
                &rt,
                &[GrantAction::ReadMetadata, GrantAction::RunQuery],
                std::slice::from_ref(&scope),
                "read a table definition",
            )
            .await?;
            allowed = self
                .authorized_tables(
                    actor,
                    &rt,
                    &[GrantAction::ReadMetadata],
                    std::slice::from_ref(&scope),
                )
                .await?;
        }
        let (Some(found), Some((_, auth))) = (found, allowed.first()) else {
            return Err(unavailable());
        };
        let all: Vec<TableRef> = catalog
            .tables
            .iter()
            .map(|t| TableRef {
                schema: t.schema.clone(),
                name: t.name.clone(),
            })
            .collect();
        let visible = self
            .authorized_tables(actor, &rt, &[GrantAction::ReadMetadata], &all)
            .await?;
        let found = Self::redact(&rt, found, &visible, auth);
        let text = format!(
            "Table definition as of {}. Columns marked RESTRICTED cannot be read.\n{}",
            catalog.indexed_at,
            untrusted(&table_text(&found))
        );
        Ok(Done {
            summary: "Read 1 table definition".to_owned(),
            detail: Some(found.name.clone()),
            output: ToolOutput {
                text,
                view: Some(ToolView::Tables {
                    tables: vec![found],
                    indexed_at: catalog.indexed_at,
                }),
            },
        })
    }

    #[expect(clippy::too_many_arguments, reason = "mirrors the tool call")]
    async fn tool_run_query(
        self: &Arc<Self>,
        actor: &Actor,
        turn: Option<&TurnCtx>,
        connection: &ConnectionId,
        sql: String,
        params: Vec<QueryParam>,
        title: String,
        note: Option<String>,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let request_id = format!("tool_{}", uuid::Uuid::now_v7().simple());
        let prepared = self
            .prepare_read(
                actor,
                Arc::clone(&rt),
                None,
                &sql,
                &params,
                &request_id,
                "run a read-only query",
            )
            .await?;
        let title = match title.trim() {
            "" => "Query".to_owned(),
            t => t.to_owned(),
        };
        let thread = match actor {
            Actor::Agent { thread_id, .. } => Some(thread_id.clone()),
            _ => None,
        };
        let (artifact, version) = self
            .create_artifact_with_version(
                &rt,
                actor,
                thread.clone(),
                &title,
                &sql,
                &params,
                note.clone(),
                turn.map(|t| t.message_id.clone()),
            )
            .await?;
        if let Some(turn) = turn {
            self.push_part(
                turn,
                MessagePart::Artifact {
                    artifact_id: artifact.clone(),
                    version: Some(version),
                    title: title.clone(),
                },
            )
            .await;
        }
        let auth = prepared.auth.clone();
        let handle = self.launch(Launch {
            actor: actor.clone(),
            request_id,
            prepared,
            sql: sql.clone(),
            params,
            artifact: Some((artifact.clone(), version)),
            thread,
        });
        let result_id = handle.result_id.clone();
        let done = handle.done.await.map_err(|_| {
            ServiceError::new(ErrorCode::Internal, "The query stopped unexpectedly.")
        })?;
        match done.terminal {
            Terminal::Finished(summary) => {
                // The grants must still hold now that the rows exist, before any of them leave.
                self.authorize_result(actor, &summary.result_id).await?;
                let output = self.query_output(&rt, &title, &sql, note, &summary, &artifact, &auth);
                Ok(Done {
                    summary: "Ran 1 query".to_owned(),
                    detail: Some(format!("{} rows", summary.rows)),
                    output,
                })
            }
            Terminal::Cancelled { .. } => {
                let _ = result_id;
                Err(ServiceError::new(
                    ErrorCode::Cancelled,
                    "The query was stopped.",
                ))
            }
            Terminal::Failed(error) => Err(error),
        }
    }

    #[expect(clippy::too_many_arguments, reason = "assembles one output")]
    fn query_output(
        &self,
        rt: &Arc<ConnRuntime>,
        title: &str,
        sql: &str,
        note: Option<String>,
        summary: &ResultSummary,
        artifact: &ArtifactId,
        auth: &Authorization,
    ) -> ToolOutput {
        let page = self.first_page(&summary.result_id);
        let columns: Vec<&str> = summary.columns.iter().map(|c| c.name.as_str()).collect();
        let mut header = format!(
            "Query finished. Result id: {}. Rows returned: {}.",
            summary.result_id, summary.rows
        );
        match summary.truncated {
            Some(TruncationReason::RowLimit) => {
                header.push_str(" The result was cut at the row limit; more rows exist.")
            }
            Some(TruncationReason::ByteLimit) => {
                header.push_str(" The result was cut at the size limit; more rows exist.")
            }
            None => header.push_str(" The result is complete."),
        }
        let mut block = format!(
            "columns: {}",
            serde_json::to_string(&columns).unwrap_or_default()
        );
        let mut shown = 0usize;
        if auth.may_share_rows {
            if let Some(page) = &page {
                for row in Self::rows_of(page, self.limits.agent_summary_rows) {
                    let cells: Vec<serde_json::Value> = row.iter().map(model_value).collect();
                    block.push_str(&format!(
                        "\nrow: {}",
                        serde_json::to_string(&cells).unwrap_or_default()
                    ));
                    shown += 1;
                }
            }
            if (summary.rows as usize) > shown {
                block.push_str(&format!("\n({shown} of {} rows shown)", summary.rows));
            }
        } else {
            block.push_str("\nRow values are not shared with you for this connection.");
        }
        let text = format!("{header}\n{}", untrusted(&block));
        let view = auth.may_show_in_host.then(|| ToolView::Result {
            artifact_id: artifact.clone(),
            title: title.to_owned(),
            connection_name: rt.name(),
            environment: rt.seed.environment,
            permission: mirno_policy::permission_for(rt.seed.environment),
            sql: sql.to_owned(),
            note,
            summary: summary.clone(),
            first_page: page,
            chart: None,
        });
        ToolOutput { text, view }
    }

    async fn tool_explain(
        self: &Arc<Self>,
        actor: &Actor,
        connection: &ConnectionId,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let request_id = format!("tool_{}", uuid::Uuid::now_v7().simple());
        let prepared = self
            .prepare_read(
                actor,
                Arc::clone(&rt),
                None,
                sql,
                &params,
                &request_id,
                "explain a query",
            )
            .await?;
        let plan = self.explain_on(&prepared, actor, sql, params, None).await?;
        let raw = untrusted(&quote(&plan.raw));
        let caveats = plan.caveats.join(" ");
        Ok(Done {
            summary: "Explained 1 query".to_owned(),
            detail: None,
            output: ToolOutput {
                text: format!("Query plan. {caveats}\n{raw}"),
                view: Some(ToolView::Plan { plan }),
            },
        })
    }

    async fn tool_show(
        self: &Arc<Self>,
        actor: &Actor,
        result_id: &ResultId,
        chart: Option<ChartSpec>,
    ) -> Result<Done, ServiceError> {
        let meta = self.authorize_result(actor, result_id).await?;
        let (artifact_id, version) = meta
            .artifact
            .clone()
            .ok_or_else(|| invalid("That result is not attached to a tab."))?;
        let rt = self.runtime(&meta.target.connection_id)?;
        let auth = self
            .authorize_actor(
                actor,
                &rt,
                &[GrantAction::RunQuery],
                &meta.tables,
                &[],
                "show a result",
            )
            .await?;
        if let Some(chart) = &chart {
            validate_chart(
                chart,
                &meta.columns,
                self.first_page(result_id)
                    .as_ref()
                    .map(|p| p.rows.as_slice()),
            )?;
        }
        let (a, v, c) = (artifact_id.clone(), version, chart.clone());
        self.store
            .call(move |db| db.set_version_chart(&a, v, c.as_ref()))
            .await
            .map_err(store_error)?;
        let artifact = self.load_artifact(&artifact_id).await?;
        self.hub
            .broadcast(ServiceEvent::Artifact {
                artifact: artifact.clone(),
            })
            .await;
        let summary = meta
            .summary
            .clone()
            .ok_or_else(|| invalid("That result has not finished yet."))?;
        let view = auth.may_show_in_host.then(|| ToolView::Result {
            artifact_id: artifact_id.clone(),
            title: artifact.title.clone(),
            connection_name: rt.name(),
            environment: rt.seed.environment,
            permission: mirno_policy::permission_for(rt.seed.environment),
            sql: artifact
                .versions
                .iter()
                .find(|x| x.version == version)
                .map(|x| x.sql.clone())
                .unwrap_or_default(),
            note: artifact
                .versions
                .iter()
                .find(|x| x.version == version)
                .and_then(|x| x.note.clone()),
            summary,
            first_page: self.first_page(result_id),
            chart,
        });
        Ok(Done {
            summary: "Showed 1 result".to_owned(),
            detail: Some(artifact.title),
            output: ToolOutput {
                text: "The result is now shown in the workspace. The rows stay on the device."
                    .to_owned(),
                view,
            },
        })
    }

    async fn tool_open(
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
        let creator = self
            .store
            .call(move |db| db.artifact_creator(&key))
            .await
            .map_err(store_error)?;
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
        }
        let id = artifact_id.clone();
        self.store
            .call(move |db| db.set_artifact_closed(&id, false))
            .await
            .map_err(store_error)?;
        let artifact = self.load_artifact(artifact_id).await?;
        self.hub
            .broadcast(ServiceEvent::Artifact {
                artifact: artifact.clone(),
            })
            .await;
        Ok(Done {
            summary: "Opened 1 workspace tab".to_owned(),
            detail: Some(artifact.title),
            output: ToolOutput {
                text: "Asked Mirno to open the tab. Nothing was run.".to_owned(),
                view: None,
            },
        })
    }

    async fn tool_propose(
        self: &Arc<Self>,
        actor: &Actor,
        turn: Option<&TurnCtx>,
        connection: &ConnectionId,
        title: String,
        intent: String,
        sql: String,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        match mirno_policy::classify(rt.seed.dialect, &sql) {
            Classification::Write { .. } => {}
            Classification::Read { .. } => {
                return Err(invalid(
                    "That statement only reads data. Use run_read_query for it.",
                ));
            }
            Classification::Rejected { error } => return Err(error),
        }
        let proposal = Proposal {
            id: ProposalId::generate(),
            thread_id: match actor {
                Actor::Agent { thread_id, .. } => Some(thread_id.clone()),
                _ => None,
            },
            actor: actor.clone(),
            target: rt.target(),
            title: title.trim().to_owned(),
            intent,
            proposed_sql: sql,
            reverts: None,
            state: ProposalState::Draft,
            created_at: stamp(self.clock.now()),
        };
        let stored = proposal.clone();
        self.store
            .call(move |db| db.put_proposal(&stored))
            .await
            .map_err(store_error)?;
        self.hub
            .broadcast(ServiceEvent::Proposal {
                proposal: Box::new(proposal.clone()),
            })
            .await;
        if let Some(turn) = turn {
            self.push_part(
                turn,
                MessagePart::Proposal {
                    proposal_id: proposal.id.clone(),
                    title: proposal.title.clone(),
                },
            )
            .await;
        }
        Ok(Done {
            summary: "Drafted 1 change proposal".to_owned(),
            detail: Some(proposal.title.clone()),
            output: ToolOutput {
                text: format!(
                    "Saved a draft proposal ({}). Nothing was changed, and this build cannot change data. A person can review the draft in Mirno.",
                    proposal.id
                ),
                view: Some(ToolView::Proposal {
                    proposal_id: proposal.id,
                    title: proposal.title,
                }),
            },
        })
    }
}

/// Checks a chart against the columns of the result it will be drawn from.
///
/// Engines report no type for computed columns. Then the loaded rows must prove the column is numeric.
pub(crate) fn validate_chart(
    chart: &ChartSpec,
    columns: &[mirno_contracts::ResultColumn],
    sample: Option<&[Vec<mirno_contracts::Cell>]>,
) -> Result<(), ServiceError> {
    let find = |id: &str| columns.iter().find(|c| c.id == id);
    if find(&chart.x_column_id).is_none() {
        return Err(invalid("The chart's x column is not in the result."));
    }
    match find(&chart.y_column_id) {
        None => return Err(invalid("The chart's y column is not in the result.")),
        Some(c)
            if matches!(
                c.column_type,
                ColumnType::Int | ColumnType::Decimal | ColumnType::Float
            ) => {}
        Some(c) if c.column_type == ColumnType::Unknown => {
            let index = columns
                .iter()
                .position(|x| x.id == c.id)
                .unwrap_or_default();
            let numeric = sample.is_some_and(|rows| {
                rows.iter().any(|r| {
                    r.get(index)
                        .is_some_and(|v| !matches!(v, mirno_contracts::Cell::Null))
                }) && rows.iter().all(|r| {
                    matches!(
                        r.get(index),
                        Some(
                            mirno_contracts::Cell::Int { .. }
                                | mirno_contracts::Cell::Decimal { .. }
                                | mirno_contracts::Cell::Float { .. }
                                | mirno_contracts::Cell::Null
                        )
                    )
                })
            });
            if !numeric {
                return Err(invalid("The chart's y column must hold numbers."));
            }
        }
        Some(_) => return Err(invalid("The chart's y column must hold numbers.")),
    }
    if let Some(series) = &chart.series_column_id
        && find(series).is_none()
    {
        return Err(invalid("The chart's series column is not in the result."));
    }
    if chart.title.chars().count() > MAX_CHART_TEXT
        || chart.measure.chars().count() > MAX_CHART_TEXT
    {
        return Err(invalid("The chart's title or description is too long."));
    }
    Ok(())
}
