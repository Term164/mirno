use super::Done;
use crate::{
    Service,
    access::Authorization,
    artifacts::NewRun,
    query::{Launch, ReadRequest, StopWhenDropped, Terminal},
    state::TurnCtx,
    util::{model_value, quote, untrusted},
};
use mirno_contracts::{
    Actor, ArtifactId, ConnectionId, ErrorCode, MessagePart, QueryParam, ResultPage, ResultSummary,
    ServiceError, ToolOutput, ToolView, TruncationReason, defaults::Limits,
};
use std::sync::Arc;

pub(super) struct ToolRun {
    pub connection: ConnectionId,
    pub sql: String,
    pub params: Vec<QueryParam>,
    pub title: String,
    pub note: Option<String>,
}

fn new_request_id() -> String {
    format!("tool_{}", uuid::Uuid::now_v7().simple())
}

/// A finished query as an agent reads it: a few rows, or none when values may not be shared.
fn result_text(
    summary: &ResultSummary,
    artifact: &ArtifactId,
    page: Option<&ResultPage>,
    auth: &Authorization,
    limits: &Limits,
) -> String {
    let completeness = match summary.truncated {
        Some(TruncationReason::RowLimit) => "The result was cut at the row limit; more rows exist.",
        Some(TruncationReason::ByteLimit) => {
            "The result was cut at the size limit; more rows exist."
        }
        None => "The result is complete.",
    };
    let header = format!(
        "Query finished. Result id: {}. Tab id: {artifact}. Rows returned: {}. {completeness}",
        summary.result_id, summary.rows
    );
    // A chart names its columns by id.
    let columns: Vec<serde_json::Value> = summary
        .columns
        .iter()
        .map(|c| serde_json::json!({ "id": c.id, "name": c.name, "type": c.column_type }))
        .collect();
    let mut block = format!(
        "columns: {}",
        serde_json::to_string(&columns).unwrap_or_default()
    );
    if auth.may_share_rows {
        let rows = page.map(|p| p.rows.as_slice()).unwrap_or_default();
        let mut shown = 0;
        for row in rows.iter().take(limits.agent_summary_rows) {
            let cells: Vec<serde_json::Value> = row.iter().map(model_value).collect();
            let line = serde_json::to_string(&cells).unwrap_or_default();
            if block.len() + line.len() > limits.agent_result_max_bytes {
                block.push_str("\n(The next rows are too long to show. Select fewer columns.)");
                break;
            }
            block.push_str("\nrow: ");
            block.push_str(&line);
            shown += 1;
        }
        if (summary.rows as usize) > shown {
            block.push_str(&format!("\n({shown} of {} rows shown)", summary.rows));
        }
    } else {
        block.push_str("\nRow values are not shared with you for this connection.");
    }
    format!("{header}\n{}", untrusted(&block))
}

impl Service {
    pub(super) async fn run_read_query(
        self: &Arc<Self>,
        actor: &Actor,
        turn: Option<&TurnCtx>,
        run: ToolRun,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, &run.connection).await?;
        let request_id = new_request_id();
        let prepared = self
            .prepare_read(ReadRequest {
                actor,
                rt: &rt,
                pinned_revision: None,
                sql: &run.sql,
                params: &run.params,
                request_id: &request_id,
                purpose: "run a read-only query",
            })
            .await?;
        let title = match run.title.trim() {
            "" => "Query",
            title => title,
        };
        let (artifact, version) = self
            .create_run(NewRun {
                rt: &rt,
                creator: actor,
                thread: actor.thread_id().cloned(),
                title,
                sql: &run.sql,
                params: &run.params,
                note: run.note,
                message_id: turn.map(|t| t.message_id.clone()),
            })
            .await?;
        if let Some(turn) = turn {
            self.push_part(
                turn,
                MessagePart::Artifact {
                    artifact_id: artifact.clone(),
                    version: Some(version),
                    title: title.to_owned(),
                },
            )
            .await;
        }
        let auth = prepared.auth.clone();
        let handle = self.launch(Launch {
            actor: actor.clone(),
            request_id,
            prepared,
            sql: run.sql,
            params: run.params,
            artifact: Some((artifact.clone(), version)),
            thread: actor.thread_id().cloned(),
        });
        let _given_up = StopWhenDropped::new(self, handle.query_id);
        let done = handle.done.await.map_err(|_| {
            ServiceError::new(ErrorCode::Internal, "The query stopped unexpectedly.")
        })?;
        let summary = match done.terminal {
            Terminal::Finished(summary) => summary,
            Terminal::Cancelled { .. } => {
                return Err(ServiceError::new(
                    ErrorCode::Cancelled,
                    "The query was stopped.",
                ));
            }
            Terminal::Failed(error) => return Err(error),
        };
        // The grants must still hold now that the rows exist, before any of them leave.
        self.authorize_result(actor, &summary.result_id).await?;
        self.query_output(&auth, &artifact, version, summary).await
    }

    async fn query_output(
        &self,
        auth: &Authorization,
        artifact: &ArtifactId,
        version: u32,
        summary: ResultSummary,
    ) -> Result<Done, ServiceError> {
        let page = self.first_page(&summary.result_id);
        let text = result_text(&summary, artifact, page.as_ref(), auth, &self.limits);
        let detail = format!("{} rows", summary.rows);
        let view = if auth.may_show_in_host {
            let artifact = self.load_artifact(artifact).await?;
            Some(self.result_view(&artifact, version, summary, None)?)
        } else {
            None
        };
        Ok(Done {
            summary: "Ran 1 query".to_owned(),
            detail: Some(detail),
            output: ToolOutput {
                text,
                view,
                ticket: None,
            },
        })
    }

    pub(super) async fn explain_query(
        self: &Arc<Self>,
        actor: &Actor,
        connection: &ConnectionId,
        sql: &str,
        params: Vec<QueryParam>,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        let prepared = self
            .prepare_read(ReadRequest {
                actor,
                rt: &rt,
                pinned_revision: None,
                sql,
                params: &params,
                request_id: &new_request_id(),
                purpose: "explain a query",
            })
            .await?;
        let plan = self
            .explain_for_agent(prepared, actor.clone(), sql.to_owned(), params)
            .await?;
        let raw = untrusted(&quote(&plan.raw));
        let caveats = plan.caveats.join(" ");
        Ok(Done {
            summary: "Explained 1 query".to_owned(),
            detail: None,
            output: ToolOutput {
                text: format!("Query plan. {caveats}\n{raw}"),
                view: Some(ToolView::Plan { plan }),
                ticket: None,
            },
        })
    }
}
