//! What happens before an agent starts: both messages are stored, and attached tabs become
//! context without their rows.

use super::{Asked, NEW_THREAD_TITLE, bindings};
use crate::{
    Service,
    runtime::ConnRuntime,
    state::TurnCtx,
    util::{quote, stamp, title_from_prompt, untrusted},
};
use mirno_agents::{Attached, AttachedQuery};
use mirno_contracts::{
    Actor, ArtifactId, ErrorCode, GrantAction, Message, MessageId, MessageRole, ProjectId,
    QueryParam, ResultColumn, ServiceError, ThreadSummary,
};
use serde_json::{Value, json};
use std::sync::Arc;

impl Service {
    /// Stores both messages and returns the user's message and what the agent is told
    /// about each attached tab.
    pub(super) async fn prepare_turn(
        self: &Arc<Self>,
        thread: &ThreadSummary,
        rt: &Arc<ConnRuntime>,
        author: &str,
        asked: &Asked,
        turn: &Arc<TurnCtx>,
    ) -> Result<(Message, Vec<Attached>), ServiceError> {
        let actor = turn.actor();
        let mut attached = Vec::with_capacity(asked.attachments.len());
        for id in &asked.attachments {
            attached.push(self.attached(id, &rt.seed.project_id, &actor).await?);
        }
        let now = stamp(self.clock.now());
        let user_message = Message {
            id: MessageId::generate(),
            thread_id: thread.id.clone(),
            role: MessageRole::User,
            provider_id: None,
            author: None,
            target: rt.target(),
            parts: asked.parts(),
            created_at: now.clone(),
        };
        let agent_message = Message {
            id: turn.message_id.clone(),
            thread_id: thread.id.clone(),
            role: MessageRole::Agent,
            provider_id: Some(turn.provider_id.clone()),
            author: Some(author.to_owned()),
            target: rt.target(),
            parts: Vec::new(),
            created_at: now.clone(),
        };
        let (thread_id, title) = (
            thread.id.clone(),
            title_from_prompt(&asked.text, self.limits.thread_title_max_chars),
        );
        let (user, agent) = (user_message.clone(), agent_message);
        let default_title = thread.title == NEW_THREAD_TITLE || thread.title.is_empty();
        let updated = self
            .db(move |db| {
                // A question without the place for its answer would be left behind otherwise.
                db.transaction(|db| {
                    let first = !db.has_messages(&thread_id)?;
                    db.insert_message(&user)?;
                    db.insert_message(&agent)?;
                    if first && default_title && !title.is_empty() {
                        db.update_thread(&thread_id, Some(&title), None, &now)?;
                    } else {
                        db.touch_thread(&thread_id, &now)?;
                    }
                    db.get_thread(&thread_id)
                })
            })
            .await?;
        if let Some(summary) = updated {
            self.publish_thread(&summary).await;
        }
        Ok((user_message, attached))
    }

    /// What the agent is told about an attached tab. Everything in it follows the tab's own
    /// connection, not the one the conversation uses now.
    async fn attached(
        self: &Arc<Self>,
        id: &ArtifactId,
        project: &ProjectId,
        actor: &Actor,
    ) -> Result<Attached, ServiceError> {
        let artifact = self.load_artifact(id).await?;
        if artifact.target.project_id != *project {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "A tab from another project cannot be attached to this conversation.",
            ));
        }
        let own = self.runtime(&artifact.target.connection_id)?;
        let last = artifact
            .versions
            .iter()
            .rev()
            .find_map(|v| v.result.as_ref().map(|result| (v, result)));
        let (told, query) = match last {
            None => ("It has no result yet.".to_owned(), None),
            Some((version, result)) => {
                let columns: Vec<ResultColumn> = result
                    .columns
                    .iter()
                    .filter(|c| !own.restricted.has_column_anywhere(&c.name))
                    .cloned()
                    .collect();
                let shares = self
                    .shares(actor, &own, &version.sql, &version.params)
                    .await?;
                let query = shares.sql.then(|| AttachedQuery {
                    sql: version.sql.clone(),
                    params: version.params.clone(),
                    columns: columns.clone(),
                });
                (last_result(shares, &columns, query.as_ref()), query)
            }
        };
        Ok(Attached {
            line: format!(
                "Attached tab {}. {told} Row values are not included.",
                quote(&artifact.title)
            ),
            query,
        })
    }

    /// What the actor may be told about the statement behind an attached result.
    async fn shares(
        self: &Arc<Self>,
        actor: &Actor,
        own: &Arc<ConnRuntime>,
        sql: &str,
        params: &[QueryParam],
    ) -> Result<Shares, ServiceError> {
        let fits = bindings::length_with(sql, params) <= self.limits.attached_sql_max_chars
            && !self.names_restricted(own, sql)
            && !bindings::name_restricted(params, &own.restricted);
        if !self.actor_provider(actor).0 {
            return Ok(Shares {
                columns: true,
                sql: fits,
            });
        }
        let names = [GrantAction::ReadMetadata];
        // `coverage` adds the sharing that a query of this provider needs.
        let rows = [GrantAction::ReadMetadata, GrantAction::RunQuery];
        Ok(Shares {
            columns: self.may_be_told(actor, own, sql, &names).await?,
            sql: fits && self.may_be_told(actor, own, sql, &rows).await?,
        })
    }

    /// Whether the text of a statement names a restricted column. One that cannot be read might.
    fn names_restricted(&self, own: &ConnRuntime, sql: &str) -> bool {
        mirno_policy::classify_read(own.seed.dialect, sql).map_or(true, |statement| {
            statement
                .columns
                .iter()
                .any(|name| own.restricted.has_column_anywhere(name))
        })
    }
}

#[derive(Clone, Copy)]
struct Shares {
    columns: bool,
    sql: bool,
}

/// The sentence about the last result. Names and SQL stay inside a block that marks them as data.
fn last_result(shares: Shares, columns: &[ResultColumn], query: Option<&AttachedQuery>) -> String {
    if !shares.columns {
        return "Its columns and its SQL are not shared with this provider.".to_owned();
    }
    let mut about = serde_json::Map::new();
    if let Some(query) = query {
        about.insert("sql".to_owned(), json!(query.sql));
        if !query.params.is_empty() {
            let told = bindings::told(&query.params);
            about.insert("bindings".to_owned(), json!(told));
        }
    }
    let columns: Vec<Value> = columns
        .iter()
        .map(|c| json!({ "name": c.name, "type": c.column_type }))
        .collect();
    about.insert("columns".to_owned(), json!(columns));
    let withheld = if query.is_some() {
        ""
    } else {
        " Its SQL is not included."
    };
    format!(
        "Its last result: {}.{withheld}",
        untrusted(&Value::Object(about).to_string())
    )
}
