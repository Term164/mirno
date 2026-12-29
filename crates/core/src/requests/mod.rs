//! Requests from a window. Each one is made as the person at the keyboard.
//!
//! [`Service::dispatch`] only routes. What a request does is in the module of its group.

mod agent_programs;
mod area_names;
mod artifacts;
mod grants;
mod projects;
mod proposals;
mod queries;
mod threads;

use crate::{Service, SetupTarget, turns::Asked};
use mirno_contracts::{Actor, Request, Response, ServiceError};
use std::sync::Arc;

impl Service {
    pub(crate) async fn dispatch(
        self: &Arc<Self>,
        request_id: &str,
        request: Request,
    ) -> Result<Response, ServiceError> {
        self.ensure_open()?;
        Ok(match request {
            // Projects and connections
            Request::Bootstrap => self.bootstrap().await?,
            Request::Connect { connection_id } => Response::Connect {
                connection: self.connect(&connection_id).await?,
            },
            Request::Disconnect { connection_id } => Response::Disconnect {
                connection: self.disconnect(&connection_id).await?,
            },
            Request::SetDefaultConnection {
                project_id,
                connection_id,
            } => Response::SetDefaultConnection {
                project: self
                    .set_default_connection(project_id, connection_id)
                    .await?,
            },
            Request::GetCatalog {
                connection_id,
                refresh,
            } => {
                let rt = self.runtime(&connection_id)?;
                let catalog = self.catalog(&rt, refresh).await?;
                Response::GetCatalog { catalog }
            }
            Request::GetDefinition {
                connection_id,
                object,
            } => {
                let rt = self.runtime(&connection_id)?;
                Response::GetDefinition {
                    definition: self.definition(&rt, object).await?,
                }
            }
            Request::GetAreaNames { connection_id } => Response::GetAreaNames {
                names: self.area_names(connection_id).await?,
            },
            Request::NameAreas {
                connection_id,
                names,
            } => Response::NameAreas {
                names: self.name_areas(connection_id, names).await?,
            },
            Request::OpenSetup {
                project_id,
                connection_id,
                other_databases,
            } => {
                self.open_setup(SetupTarget {
                    project_id,
                    connection_id,
                    other_databases,
                })
                .await?;
                Response::OpenSetup
            }
            Request::AddSample => Response::AddSample {
                connection: self.add_sample(request_id).await?,
            },

            // Help
            Request::CheckForUpdate => Response::CheckForUpdate {
                update: self.check_for_update().await?,
            },
            Request::GetProblemReport => Response::GetProblemReport {
                report: self.problem_report().await,
            },
            Request::OpenHelp { place } => {
                self.open_help(place).await?;
                Response::OpenHelp
            }

            // Conversations
            Request::ListThreads { project_id, search } => Response::ListThreads {
                threads: self
                    .db(move |db| db.list_threads(&project_id, search.as_deref()))
                    .await?,
            },
            Request::CreateThread { project_id, title } => Response::CreateThread {
                thread: self.create_thread(project_id, title).await?,
            },
            Request::GetThread { thread_id } => Response::GetThread {
                thread: self.thread(thread_id).await?,
            },
            Request::UpdateThread {
                thread_id,
                title,
                pinned,
            } => Response::UpdateThread {
                thread: self.update_thread(thread_id, title, pinned).await?,
            },
            Request::DeleteThread { thread_id } => {
                self.delete_thread(thread_id).await?;
                Response::DeleteThread
            }
            Request::ListProviders { refresh } => {
                if refresh {
                    self.providers.refresh().await;
                }
                Response::ListProviders {
                    providers: self.providers.list(),
                }
            }
            Request::ChooseProgram { provider_id } => Response::ChooseProgram {
                provider: self.choose_program(request_id, &provider_id).await?,
            },
            Request::ForgetProgram { provider_id } => Response::ForgetProgram {
                provider: self.forget_program(request_id, &provider_id).await?,
            },
            Request::SendPrompt {
                thread_id,
                connection_id,
                provider_id,
                model,
                effort,
                text,
                summary,
                attachments,
                about,
            } => {
                let asked = Asked {
                    model,
                    effort,
                    text,
                    summary,
                    attachments,
                    about,
                };
                Response::SendPrompt {
                    message: self
                        .send_prompt(&thread_id, &connection_id, &provider_id, asked)
                        .await?,
                }
            }
            Request::DraftSummary {
                thread_id,
                provider_id,
            } => Response::DraftSummary {
                draft: self.draft_summary(&thread_id, &provider_id).await?,
            },
            Request::StopTurn { thread_id } => {
                self.stop_turn(&thread_id);
                Response::StopTurn
            }

            // Tabs
            Request::ListArtifacts { project_id } => Response::ListArtifacts {
                artifacts: self.open_artifacts(project_id).await?,
            },
            Request::GetArtifact { artifact_id } => Response::GetArtifact {
                artifact: self.load_artifact(&artifact_id).await?,
            },
            Request::OpenArtifact { artifact_id } => Response::OpenArtifact {
                artifact: self.open_artifact(&artifact_id).await?,
            },
            Request::CreateArtifact {
                connection_id,
                thread_id,
                title,
                sql,
                params,
            } => Response::CreateArtifact {
                artifact: self
                    .create_artifact(&connection_id, thread_id, &title, sql, params)
                    .await?,
            },
            Request::UpdateDraft {
                artifact_id,
                title,
                sql,
                params,
            } => Response::UpdateDraft {
                artifact: self.update_draft(&artifact_id, title, sql, params).await?,
            },
            Request::SetChart {
                artifact_id,
                version,
                chart,
            } => Response::SetChart {
                artifact: self.set_chart(&artifact_id, version, chart).await?,
            },
            Request::CopyArtifact {
                artifact_id,
                connection_id,
            } => Response::CopyArtifact {
                artifact: self.copy_artifact(&artifact_id, &connection_id).await?,
            },
            Request::CloseArtifact { artifact_id } => {
                self.close_artifact(artifact_id).await?;
                Response::CloseArtifact
            }
            Request::ListSavedQueries { project_id } => Response::ListSavedQueries {
                saved_queries: self
                    .db(move |db| db.list_saved_queries(&project_id))
                    .await?,
            },
            Request::SaveQuery { artifact_id, title } => Response::SaveQuery {
                saved_query: self.save_query(&artifact_id, &title).await?,
            },
            Request::DeleteSavedQuery { saved_query_id } => {
                self.db(move |db| db.delete_saved_query(&saved_query_id))
                    .await?;
                Response::DeleteSavedQuery
            }

            // Queries
            Request::AnalyzeSql { dialect, sql } => Response::AnalyzeSql {
                statements: mirno_policy::analyze(dialect, &sql),
            },
            Request::RunArtifact {
                artifact_id,
                sql,
                params,
            } => {
                let (query_id, version) = self
                    .run_artifact(request_id, &artifact_id, sql, params)
                    .await?;
                Response::RunArtifact { query_id, version }
            }
            Request::ExplainArtifact {
                artifact_id,
                sql,
                params,
            } => Response::ExplainArtifact {
                plan: self
                    .explain_artifact(request_id, &artifact_id, sql, params)
                    .await?,
            },
            Request::CancelQuery { query_id } => {
                self.queries.stop(&query_id);
                Response::CancelQuery
            }
            Request::AcknowledgeBatch { query_id, sequence } => {
                self.queries.acknowledge(&query_id, sequence)?;
                Response::AcknowledgeBatch
            }
            Request::GetPage {
                result_id,
                sequence,
            } => Response::GetPage {
                page: self
                    .fetch_page(&Actor::Person, &result_id, sequence)
                    .await?,
            },

            Request::GetCellValue {
                result_id,
                row,
                column_id,
            } => Response::GetCellValue {
                value: self.fetch_cell_value(&result_id, row, &column_id).await?,
            },
            Request::FollowRow {
                result_id,
                row,
                link,
            } => Response::FollowRow {
                found: self
                    .follow_row(request_id, &result_id, row, link.as_ref())
                    .await?,
            },
            Request::SaveResult { result_id, format } => Response::SaveResult {
                saved: self.save_result(request_id, &result_id, format).await?,
            },

            // Access
            Request::ResolveAccess {
                access_request_id,
                allow,
                denied_columns,
            } => Response::ResolveAccess {
                grant: self
                    .resolve_access(&access_request_id, allow, &denied_columns)
                    .await?,
            },
            Request::ListGrants { project_id } => Response::ListGrants {
                grants: self.db(move |db| db.list_grants(&project_id)).await?,
            },
            Request::RevokeGrant { grant_id } => Response::RevokeGrant {
                grant: self.revoke_grant(request_id, grant_id).await?,
            },

            // Paired programs
            Request::ListClients => self.list_clients(),
            Request::PairClient { project_id, name } => Response::PairClient {
                client: self.pair_client(request_id, project_id, name).await?,
            },
            Request::RemoveClient { client_id } => {
                self.remove_client(request_id, client_id).await?;
                Response::RemoveClient
            }

            // Changes
            Request::ListProposals { project_id } => Response::ListProposals {
                proposals: self.db(move |db| db.list_proposals(&project_id)).await?,
            },
            Request::GetProposal { proposal_id } => Response::GetProposal {
                proposal: self.proposal(&proposal_id).await?,
            },
            Request::DiscardProposal { proposal_id } => Response::DiscardProposal {
                proposal: self.discard_proposal(&proposal_id).await?,
            },
            Request::CopyProposal {
                proposal_id,
                connection_id,
            } => Response::CopyProposal {
                proposal: self.copy_proposal(&proposal_id, &connection_id).await?,
            },
            Request::TestOnDump {
                proposal_id,
                connection_id,
            } => Response::TestOnDump {
                proposal: self.test_on_dump(&proposal_id, &connection_id).await?,
            },
            Request::DraftChange {
                connection_id,
                title,
                sql,
            } => Response::DraftChange {
                proposal: self.draft_change(&connection_id, &title, sql).await?,
            },
            Request::GetEditing { result_id } => Response::GetEditing {
                editing: self.editing_of(&result_id).await?,
                rows_of: self.rows_of(&result_id).await?,
            },
            Request::DraftEdits { result_id, edits } => Response::DraftEdits {
                proposal: self.draft_edits(&result_id, &edits).await?,
            },
            Request::DraftNewRow { result_id, values } => Response::DraftNewRow {
                proposal: self.draft_new_row(&result_id, &values).await?,
            },
            Request::DraftDeletion { result_id, rows } => Response::DraftDeletion {
                proposal: self.draft_deletion(&result_id, &rows).await?,
            },
            Request::OpenReview { proposal_id } => Response::OpenReview {
                window: self.open_review(request_id, &proposal_id).await?,
            },
            Request::ListReceipts { project_id } => Response::ListReceipts {
                receipts: self.db(move |db| db.list_receipts(&project_id)).await?,
            },
            Request::RevertReceipt { receipt_id } => Response::RevertReceipt {
                proposal: self.revert_receipt(&receipt_id).await?,
            },
            Request::CheckOutcome { receipt_id } => Response::CheckOutcome {
                receipt: self.check_outcome(&receipt_id).await?,
            },
            Request::SettleOutcome { receipt_id, saved } => Response::SettleOutcome {
                receipt: self.settle_outcome(request_id, &receipt_id, saved).await?,
            },
            Request::ForgetRecovery { receipt_id } => Response::ForgetRecovery {
                receipt: self.forget_recovery(request_id, &receipt_id).await?,
            },
        })
    }
}
