//! Request handling for the window-facing session.

use crate::{
    Service,
    query::Launch,
    runtime::ConnRuntime,
    tools::validate_chart,
    util::{Guard, invalid, not_found, stamp, store_error},
};
use mirno_contracts::{
    Actor, Artifact, ArtifactId, ArtifactVersion, ConnectionId, ErrorCode, ExplainPlan, NextAction,
    Proposal, ProposalId, ProposalState, QueryParam, Request, Response, SavedQuery, SavedQueryId,
    ServiceError, ServiceEvent, Thread, ThreadId, ThreadSummary,
};
use mirno_drivers::{ExplainRequest, SessionRole};
use std::{sync::Arc, time::Duration};

const NEW_THREAD_TITLE: &str = "New thread";

fn scrub(params: &[QueryParam]) -> Vec<QueryParam> {
    params
        .iter()
        .map(|p| QueryParam {
            value: None,
            ..p.clone()
        })
        .collect()
}

impl Service {
    pub(crate) async fn dispatch(
        self: &Arc<Self>,
        request_id: &str,
        request: Request,
    ) -> Result<Response, ServiceError> {
        self.ensure_open()?;
        let person = Actor::Person;
        match request {
            Request::Bootstrap => {
                let mut projects = self
                    .store
                    .call(|db| db.list_projects())
                    .await
                    .map_err(store_error)?;
                // Configured order first; anything else keeps the store's order after them.
                projects.sort_by_key(|p| {
                    self.project_order
                        .iter()
                        .position(|id| *id == p.id)
                        .unwrap_or(usize::MAX)
                });
                Ok(Response::Bootstrap {
                    app_version: self.app_version.clone(),
                    content_storage: self.store.content().clone(),
                    projects,
                    connections: self.all_runtimes().iter().map(|rt| rt.view()).collect(),
                    providers: self.provider_infos(),
                })
            }
            Request::Connect { connection_id } => {
                let rt = self.runtime(&connection_id)?;
                self.connect_runtime(&rt).await?;
                Ok(Response::Connect {
                    connection: rt.view(),
                })
            }
            Request::Disconnect { connection_id } => {
                let rt = self.runtime(&connection_id)?;
                self.disconnect_runtime(&rt).await;
                Ok(Response::Disconnect {
                    connection: rt.view(),
                })
            }
            Request::SetDefaultConnection {
                project_id,
                connection_id,
            } => {
                let rt = self.runtime(&connection_id)?;
                if rt.seed.project_id != project_id {
                    return Err(invalid("That connection belongs to a different project."));
                }
                let id = project_id.clone();
                let project = self
                    .store
                    .call(move |db| {
                        db.set_default_connection(&id, &connection_id)?;
                        db.get_project(&id)
                    })
                    .await
                    .map_err(store_error)?
                    .ok_or_else(|| not_found("project"))?;
                Ok(Response::SetDefaultConnection { project })
            }
            Request::GetCatalog {
                connection_id,
                refresh,
            } => {
                let rt = self.runtime(&connection_id)?;
                Ok(Response::GetCatalog {
                    catalog: self.catalog(&rt, refresh).await?,
                })
            }

            Request::ListThreads { project_id, search } => {
                let threads = self
                    .store
                    .call(move |db| db.list_threads(&project_id, search.as_deref()))
                    .await
                    .map_err(store_error)?;
                Ok(Response::ListThreads { threads })
            }
            Request::CreateThread { project_id, title } => {
                let thread = self.create_thread(project_id, title).await?;
                Ok(Response::CreateThread { thread })
            }
            Request::GetThread { thread_id } => {
                let id = thread_id.clone();
                let (summary, messages, artifact_ids) = self
                    .store
                    .call(move |db| {
                        Ok((
                            db.get_thread(&id)?,
                            db.list_messages(&id)?,
                            db.list_thread_artifact_ids(&id)?,
                        ))
                    })
                    .await
                    .map_err(store_error)?;
                let summary = summary.ok_or_else(|| not_found("thread"))?;
                let messages = self.settle_stored_requests(messages);
                Ok(Response::GetThread {
                    thread: Thread {
                        summary,
                        messages,
                        artifact_ids,
                    },
                })
            }
            Request::UpdateThread {
                thread_id,
                title,
                pinned,
            } => {
                let title = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
                let now = stamp(self.clock.now());
                let id = thread_id.clone();
                let thread = self
                    .store
                    .call(move |db| {
                        db.update_thread(&id, title.as_deref(), pinned, &now)?;
                        db.get_thread(&id)
                    })
                    .await
                    .map_err(store_error)?
                    .ok_or_else(|| not_found("thread"))?;
                self.hub
                    .broadcast(ServiceEvent::Thread {
                        thread: thread.clone(),
                    })
                    .await;
                Ok(Response::UpdateThread { thread })
            }
            Request::DeleteThread { thread_id } => {
                if self.turns.guard().contains_key(&thread_id) {
                    return Err(ServiceError::new(
                        ErrorCode::Busy,
                        "The agent is still answering in this thread. Stop it first.",
                    ));
                }
                self.store
                    .call(move |db| db.delete_thread(&thread_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::DeleteThread)
            }

            Request::ListArtifacts { project_id } => {
                let list = self
                    .store
                    .call(move |db| db.list_open_artifacts(&project_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::ListArtifacts {
                    artifacts: list.into_iter().map(|a| self.overlay(a)).collect(),
                })
            }
            Request::GetArtifact { artifact_id } => Ok(Response::GetArtifact {
                artifact: self.load_artifact(&artifact_id).await?,
            }),
            Request::CreateArtifact {
                connection_id,
                thread_id,
                title,
                sql,
                params,
            } => {
                let artifact = self
                    .create_artifact(&connection_id, thread_id, title, sql, params)
                    .await?;
                Ok(Response::CreateArtifact { artifact })
            }
            Request::UpdateDraft {
                artifact_id,
                title,
                sql,
                params,
            } => {
                let current = self.load_artifact(&artifact_id).await?;
                let rt = self.runtime(&current.target.connection_id)?;
                let persist = rt.persists_values();
                self.remember_params(&artifact_id, None, &params, &rt);
                let (id, now) = (artifact_id.clone(), stamp(self.clock.now()));
                self.store
                    .call(move |db| {
                        db.update_draft(&id, title.as_deref(), &sql, &params, persist, &now)
                    })
                    .await
                    .map_err(store_error)?;
                let artifact = self.load_artifact(&artifact_id).await?;
                self.hub
                    .broadcast(ServiceEvent::Artifact {
                        artifact: artifact.clone(),
                    })
                    .await;
                Ok(Response::UpdateDraft { artifact })
            }
            Request::SetChart {
                artifact_id,
                version,
                chart,
            } => {
                let current = self.load_artifact(&artifact_id).await?;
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
                    validate_chart(
                        chart,
                        &summary.columns,
                        page.as_ref().map(|p| p.rows.as_slice()),
                    )?;
                }
                let id = artifact_id.clone();
                self.store
                    .call(move |db| db.set_version_chart(&id, version, chart.as_ref()))
                    .await
                    .map_err(store_error)?;
                let artifact = self.load_artifact(&artifact_id).await?;
                self.hub
                    .broadcast(ServiceEvent::Artifact {
                        artifact: artifact.clone(),
                    })
                    .await;
                Ok(Response::SetChart { artifact })
            }
            Request::CopyArtifact {
                artifact_id,
                connection_id,
            } => {
                let artifact = self.copy_artifact(&artifact_id, &connection_id).await?;
                Ok(Response::CopyArtifact { artifact })
            }
            Request::CloseArtifact { artifact_id } => {
                let artifact = self.load_artifact(&artifact_id).await?;
                if let Ok(rt) = self.runtime(&artifact.target.connection_id) {
                    rt.consoles.guard().remove(&artifact_id);
                }
                self.store
                    .call(move |db| db.set_artifact_closed(&artifact_id, true))
                    .await
                    .map_err(store_error)?;
                Ok(Response::CloseArtifact)
            }

            Request::AnalyzeSql { dialect, sql } => Ok(Response::AnalyzeSql {
                statements: mirno_policy::analyze(dialect, &sql),
            }),
            Request::RunArtifact {
                artifact_id,
                sql,
                params,
            } => {
                self.run_artifact(request_id, &artifact_id, sql, params)
                    .await
            }
            Request::CancelQuery { query_id } => {
                self.cancel_query(&query_id);
                Ok(Response::CancelQuery)
            }
            Request::AcknowledgeBatch { query_id, sequence } => {
                self.acknowledge(&query_id, sequence)?;
                Ok(Response::AcknowledgeBatch)
            }
            Request::GetPage {
                result_id,
                sequence,
            } => Ok(Response::GetPage {
                page: self.fetch_page(&person, &result_id, sequence).await?,
            }),
            Request::ExplainArtifact {
                artifact_id,
                sql,
                params,
            } => {
                let artifact = self.load_artifact(&artifact_id).await?;
                let rt = self.runtime(&artifact.target.connection_id)?;
                let prepared = self
                    .prepare_read(
                        &person,
                        Arc::clone(&rt),
                        Some(artifact.target.revision),
                        &sql,
                        &params,
                        request_id,
                        "explain a query",
                    )
                    .await?;
                let plan = self
                    .explain_on(&prepared, &person, &sql, params, Some(&artifact_id))
                    .await?;
                Ok(Response::ExplainArtifact { plan })
            }

            Request::ListSavedQueries { project_id } => {
                let saved_queries = self
                    .store
                    .call(move |db| db.list_saved_queries(&project_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::ListSavedQueries { saved_queries })
            }
            Request::SaveQuery { artifact_id, title } => {
                let artifact = self.load_artifact(&artifact_id).await?;
                let sql = artifact
                    .versions
                    .last()
                    .map_or_else(|| artifact.draft_sql.clone(), |v| v.sql.clone());
                let saved = SavedQuery {
                    id: SavedQueryId::generate(),
                    title: title.trim().to_owned(),
                    sql,
                    target: artifact.target,
                    updated_at: stamp(self.clock.now()),
                };
                let stored = saved.clone();
                self.store
                    .call(move |db| db.insert_saved_query(&stored))
                    .await
                    .map_err(store_error)?;
                Ok(Response::SaveQuery { saved_query: saved })
            }
            Request::DeleteSavedQuery { saved_query_id } => {
                self.store
                    .call(move |db| db.delete_saved_query(&saved_query_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::DeleteSavedQuery)
            }

            Request::ListProviders { refresh } => {
                if refresh {
                    self.refresh_providers().await;
                }
                Ok(Response::ListProviders {
                    providers: self.provider_infos(),
                })
            }
            Request::SendPrompt {
                thread_id,
                connection_id,
                provider_id,
                model,
                text,
                attachments,
            } => {
                let message = self
                    .send_prompt(
                        &thread_id,
                        &connection_id,
                        &provider_id,
                        model,
                        &text,
                        &attachments,
                    )
                    .await?;
                Ok(Response::SendPrompt { message })
            }
            Request::StopTurn { thread_id } => {
                self.stop_turn(&thread_id);
                Ok(Response::StopTurn)
            }
            Request::ResolveAccess {
                access_request_id,
                allow,
                denied_columns,
            } => {
                let grant = self
                    .resolve_access(&access_request_id, allow, &denied_columns)
                    .await?;
                Ok(Response::ResolveAccess { grant })
            }
            Request::ListGrants { project_id } => {
                let grants = self
                    .store
                    .call(move |db| db.list_grants(&project_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::ListGrants { grants })
            }
            Request::RevokeGrant { grant_id } => {
                let at = stamp(self.clock.now());
                let id = grant_id.clone();
                // It ends here and now, whatever happens to the record of it.
                self.grant_deadlines.guard().remove(&grant_id);
                self.cancel_queries_under(&grant_id);
                let grant = self
                    .store
                    .call_patiently(self.record_patience(), move |db| db.revoke_grant(&id, &at))
                    .await
                    .map_err(store_error)?
                    .ok_or_else(|| not_found("grant"))?;
                let rt = self.runtime(&grant.connection_id).ok();
                let event = self.audit_event(
                    "grant",
                    &person,
                    rt.as_deref(),
                    request_id,
                    "person",
                    0,
                    None,
                    "revoked",
                );
                self.audit(event).await;
                self.hub
                    .broadcast(ServiceEvent::Grant {
                        grant: grant.clone(),
                    })
                    .await;
                Ok(Response::RevokeGrant { grant })
            }

            Request::ListProposals { project_id } => {
                let proposals = self
                    .store
                    .call(move |db| db.list_proposals(&project_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::ListProposals { proposals })
            }
            Request::GetProposal { proposal_id } => Ok(Response::GetProposal {
                proposal: self.proposal(&proposal_id).await?,
            }),
            Request::DiscardProposal { proposal_id } => {
                let mut proposal = self.proposal(&proposal_id).await?;
                match proposal.state {
                    ProposalState::Draft
                    | ProposalState::Previewed { .. }
                    | ProposalState::Expired
                    | ProposalState::Ineligible { .. }
                    | ProposalState::Discarded => proposal.state = ProposalState::Discarded,
                    _ => {
                        return Err(ServiceError::new(
                            ErrorCode::Conflict,
                            "This proposal has already been acted on and cannot be discarded.",
                        ));
                    }
                }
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
                Ok(Response::DiscardProposal { proposal })
            }
            Request::CopyProposal {
                proposal_id,
                connection_id,
            } => {
                let source = self.proposal(&proposal_id).await?;
                let rt = self.runtime(&connection_id)?;
                let copy = Proposal {
                    id: ProposalId::generate(),
                    thread_id: None,
                    actor: source.actor,
                    target: rt.target(),
                    title: source.title,
                    intent: source.intent,
                    proposed_sql: source.proposed_sql,
                    reverts: None,
                    state: ProposalState::Draft,
                    created_at: stamp(self.clock.now()),
                };
                let stored = copy.clone();
                self.store
                    .call(move |db| db.put_proposal(&stored))
                    .await
                    .map_err(store_error)?;
                self.hub
                    .broadcast(ServiceEvent::Proposal {
                        proposal: Box::new(copy.clone()),
                    })
                    .await;
                Ok(Response::CopyProposal { proposal: copy })
            }
            Request::OpenReview { proposal_id } => {
                self.proposal(&proposal_id).await?;
                Err(ServiceError::new(
                    ErrorCode::CapabilityDisabled,
                    "Reviewing and applying changes is not available in this version. Mirno cannot change data yet, so the draft stays as it is.",
                ))
            }
            Request::OpenSetup {
                project_id,
                connection_id,
            } => {
                self.open_setup(project_id, connection_id).await?;
                Ok(Response::OpenSetup)
            }
            Request::ListReceipts { project_id } => {
                let receipts = self
                    .store
                    .call(move |db| db.list_receipts(&project_id))
                    .await
                    .map_err(store_error)?;
                Ok(Response::ListReceipts { receipts })
            }
        }
    }

    async fn proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let id = id.clone();
        self.store
            .call(move |db| db.get_proposal(&id))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("proposal"))
    }

    async fn create_thread(
        &self,
        project: mirno_contracts::ProjectId,
        title: Option<String>,
    ) -> Result<ThreadSummary, ServiceError> {
        let now = stamp(self.clock.now());
        let summary = ThreadSummary {
            id: ThreadId::generate(),
            project_id: project.clone(),
            title: title
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| NEW_THREAD_TITLE.to_owned()),
            pinned: false,
            updated_at: now.clone(),
        };
        let stored = summary.clone();
        self.store
            .call(move |db| {
                if db.get_project(&project)?.is_none() {
                    return Err(mirno_store::StoreError::NotFound);
                }
                db.insert_thread(&stored, &now)
            })
            .await
            .map_err(store_error)?;
        self.hub
            .broadcast(ServiceEvent::Thread {
                thread: summary.clone(),
            })
            .await;
        Ok(summary)
    }

    /// Applies in-memory values and result availability to a stored artifact.
    pub(crate) fn overlay(&self, mut artifact: Artifact) -> Artifact {
        {
            let ephemeral = self.ephemeral.guard();
            if let Some(values) = ephemeral.get(&(artifact.id.clone(), None))
                && values.len() == artifact.draft_params.len()
            {
                artifact.draft_params = values.clone();
            }
            for version in &mut artifact.versions {
                if let Some(values) = ephemeral.get(&(artifact.id.clone(), Some(version.version)))
                    && values.len() == version.params.len()
                {
                    version.params = values.clone();
                }
            }
        }
        for version in &mut artifact.versions {
            version.result_available = version
                .result
                .as_ref()
                .is_some_and(|r| self.results.is_available(&r.result_id));
        }
        artifact
    }

    pub(crate) async fn load_artifact(&self, id: &ArtifactId) -> Result<Artifact, ServiceError> {
        let id = id.clone();
        let artifact = self
            .store
            .call(move |db| db.get_artifact(&id))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("tab"))?;
        Ok(self.overlay(artifact))
    }

    pub(crate) fn remember_params(
        &self,
        artifact: &ArtifactId,
        version: Option<u32>,
        params: &[QueryParam],
        rt: &ConnRuntime,
    ) {
        if !rt.persists_values() && params.iter().any(|p| p.value.is_some()) {
            self.ephemeral
                .guard()
                .insert((artifact.clone(), version), params.to_vec());
        }
    }

    async fn create_artifact(
        &self,
        connection: &ConnectionId,
        thread: Option<ThreadId>,
        title: String,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<Artifact, ServiceError> {
        let rt = self.runtime(connection)?;
        if let Some(thread_id) = &thread {
            let id = thread_id.clone();
            let found = self
                .store
                .call(move |db| db.get_thread(&id))
                .await
                .map_err(store_error)?;
            match found {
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
        self.hub
            .broadcast(ServiceEvent::Artifact {
                artifact: artifact.clone(),
            })
            .await;
        Ok(artifact)
    }

    async fn insert_artifact(
        &self,
        rt: &ConnRuntime,
        artifact: &Artifact,
        creator: &Actor,
    ) -> Result<(), ServiceError> {
        let (stored, persist, creator) = (artifact.clone(), rt.persists_values(), creator.clone());
        self.store
            .call(move |db| db.insert_artifact(&stored, persist, &creator))
            .await
            .map_err(store_error)
    }

    /// A tab with its first version, created for an agent's query.
    #[expect(clippy::too_many_arguments, reason = "one record")]
    pub(crate) async fn create_artifact_with_version(
        &self,
        rt: &Arc<ConnRuntime>,
        creator: &Actor,
        thread: Option<ThreadId>,
        title: &str,
        sql: &str,
        params: &[QueryParam],
        note: Option<String>,
        message_id: Option<mirno_contracts::MessageId>,
    ) -> Result<(ArtifactId, u32), ServiceError> {
        let now = stamp(self.clock.now());
        let artifact = Artifact {
            id: ArtifactId::generate(),
            thread_id: thread,
            title: title.to_owned(),
            target: rt.target(),
            copied_from: None,
            draft_sql: sql.to_owned(),
            draft_params: params.to_vec(),
            versions: vec![ArtifactVersion {
                version: 1,
                sql: sql.to_owned(),
                params: params.to_vec(),
                chart: None,
                note,
                message_id,
                created_at: now.clone(),
                result: None,
                result_available: false,
            }],
            updated_at: now,
        };
        self.insert_artifact(rt, &artifact, creator).await?;
        self.remember_params(&artifact.id, None, params, rt);
        self.remember_params(&artifact.id, Some(1), params, rt);
        if let Ok(view) = self.load_artifact(&artifact.id).await {
            self.hub
                .broadcast(ServiceEvent::Artifact { artifact: view })
                .await;
        }
        Ok((artifact.id, 1))
    }

    async fn copy_artifact(
        &self,
        source: &ArtifactId,
        connection: &ConnectionId,
    ) -> Result<Artifact, ServiceError> {
        let source = self.load_artifact(source).await?;
        let rt = self.runtime(connection)?;
        let sql = if source.draft_sql.trim().is_empty() {
            source
                .versions
                .last()
                .map(|v| v.sql.clone())
                .unwrap_or_default()
        } else {
            source.draft_sql.clone()
        };
        let artifact = Artifact {
            id: ArtifactId::generate(),
            thread_id: None,
            title: format!("{} (copy)", source.title),
            target: rt.target(),
            copied_from: Some(source.target.connection_id.clone()),
            draft_sql: sql,
            draft_params: scrub(&source.draft_params),
            versions: Vec::new(),
            updated_at: stamp(self.clock.now()),
        };
        self.insert_artifact(&rt, &artifact, &Actor::Person).await?;
        self.hub
            .broadcast(ServiceEvent::Artifact {
                artifact: artifact.clone(),
            })
            .await;
        Ok(artifact)
    }

    async fn run_artifact(
        self: &Arc<Self>,
        request_id: &str,
        artifact_id: &ArtifactId,
        sql: String,
        params: Vec<QueryParam>,
    ) -> Result<Response, ServiceError> {
        let person = Actor::Person;
        let artifact = self.load_artifact(artifact_id).await?;
        let closed = {
            let id = artifact_id.clone();
            self.store
                .call(move |db| db.is_artifact_closed(&id))
                .await
                .map_err(store_error)?
        };
        if closed {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "This tab is closed. Reopen it to run it.",
            ));
        }
        // Always the artifact's own target, never the selected environment.
        let rt = self.runtime(&artifact.target.connection_id)?;
        let prepared = self
            .prepare_read(
                &person,
                Arc::clone(&rt),
                Some(artifact.target.revision),
                &sql,
                &params,
                request_id,
                "run a query",
            )
            .await?;
        let now = stamp(self.clock.now());
        let (id, persist) = (artifact_id.clone(), rt.persists_values());
        let (version_sql, version_params, created) = (sql.clone(), params.clone(), now.clone());
        let version = self
            .store
            .call(move |db| {
                db.add_version(
                    &id,
                    ArtifactVersion {
                        version: 0,
                        sql: version_sql,
                        params: version_params,
                        chart: None,
                        note: None,
                        message_id: None,
                        created_at: created,
                        result: None,
                        result_available: false,
                    },
                    persist,
                )
            })
            .await
            .map_err(store_error)?;
        self.remember_params(artifact_id, Some(version), &params, &rt);
        if let Ok(view) = self.load_artifact(artifact_id).await {
            self.hub
                .broadcast(ServiceEvent::Artifact { artifact: view })
                .await;
        }
        let handle = self.launch(Launch {
            actor: person,
            request_id: request_id.to_owned(),
            prepared,
            sql,
            params,
            artifact: Some((artifact_id.clone(), version)),
            thread: None,
        });
        Ok(Response::RunArtifact {
            query_id: handle.query_id,
            version,
        })
    }

    /// Plans a statement on a read-only session. Never executes it.
    pub(crate) async fn explain_on(
        self: &Arc<Self>,
        prepared: &crate::query::Prepared,
        actor: &Actor,
        sql: &str,
        params: Vec<QueryParam>,
        pin: Option<&ArtifactId>,
    ) -> Result<ExplainPlan, ServiceError> {
        if matches!(actor, Actor::Person) {
            return self
                .explain_session(prepared, actor, sql, params, pin)
                .await;
        }
        // For agents and external clients planning follows the same rules as running: it can be
        // stopped, it ends with its grants, and it is recorded.
        let started = std::time::Instant::now();
        let (cancel, mut stop) = tokio::sync::watch::channel(None);
        let key = mirno_contracts::QueryId::generate();
        self.queries.guard().insert(
            key.clone(),
            crate::query::ActiveQuery {
                connection: prepared.rt.id().clone(),
                revision: prepared.target.revision,
                cancel,
                thread: match actor {
                    Actor::Agent { thread_id, .. } => Some(thread_id.clone()),
                    _ => None,
                },
                grants: prepared.auth.grant_ids.clone(),
                acks: Arc::new(crate::query::AckTracker::new()),
            },
        );
        let wall_end = prepared.auth.expires_at.map(|end| {
            let remaining = (end - self.clock.now()).to_std().unwrap_or(Duration::ZERO);
            tokio::time::Instant::now() + remaining
        });
        let expiry = [wall_end, prepared.auth.deadline]
            .into_iter()
            .flatten()
            .min();
        let work = self.explain_session(prepared, actor, sql, params, pin);
        let result = tokio::select! {
            planned = work => planned,
            _ = crate::query::wait_cancel(&mut stop) => Err(ServiceError::new(
                ErrorCode::Cancelled,
                "Planning was stopped because the access behind it ended or was withdrawn.",
            )),
            () = async {
                match expiry {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            } => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Access ended while the query was being planned.",
            )),
        };
        self.queries.guard().remove(&key);
        // The grants must still hold, at the same revision, before the plan leaves.
        let checked = match result {
            Ok(plan) => match self
                .grants_still_live(&prepared.auth.grant_ids, prepared.target.revision)
                .await
            {
                Ok(())
                    if !prepared.rt.is_retired()
                        && prepared.rt.revision() == prepared.target.revision =>
                {
                    Ok(plan)
                }
                Ok(()) => Err(ServiceError::new(
                    ErrorCode::TargetChanged,
                    "The connection changed while the query was being planned.",
                )),
                Err(error) => Err(error),
            },
            Err(error) => Err(error),
        };
        let event = self.audit_event(
            "explain",
            actor,
            Some(&prepared.rt),
            &key.to_string(),
            &prepared.auth.label,
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
            None,
            &match &checked {
                Ok(_) => "planned".to_owned(),
                Err(error) => format!("failed:{:?}", error.code),
            },
        );
        self.audit(event).await;
        checked
    }

    async fn explain_session(
        self: &Arc<Self>,
        prepared: &crate::query::Prepared,
        actor: &Actor,
        sql: &str,
        params: Vec<QueryParam>,
        pin: Option<&ArtifactId>,
    ) -> Result<ExplainPlan, ServiceError> {
        let rt = &prepared.rt;
        let person = matches!(actor, Actor::Person);
        let budget = if person {
            self.limits.manual
        } else {
            self.limits.agent
        };
        let role = if person {
            SessionRole::Console
        } else {
            SessionRole::AgentReader
        };
        let _permit = Arc::clone(&rt.permits)
            .acquire_owned()
            .await
            .map_err(|_| crate::util::internal("permit", &"semaphore closed"))?;
        // Waiting for the permit can take a while: look again before touching the database.
        if rt.revision() != prepared.target.revision {
            return Err(ServiceError::new(
                ErrorCode::TargetChanged,
                "The connection changed before the query could be planned.",
            ));
        }
        if !person {
            self.grants_still_live(&prepared.auth.grant_ids, prepared.target.revision)
                .await?;
        }
        let mut lease = self.lease(rt, role, pin).await?;
        let timeout = Duration::from_millis(budget.timeout_ms);
        let planned = tokio::time::timeout(
            timeout + Duration::from_millis(self.limits.metadata.timeout_ms),
            lease.session().explain(ExplainRequest {
                sql: sql.to_owned(),
                params,
                scope: prepared.scope.clone(),
                names: Some(prepared.names.clone()),
                timeout,
            }),
        )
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
            caveats: vec![
                "These are the database's own estimates. Nothing was run or timed.".to_owned(),
            ],
        })
    }
}
