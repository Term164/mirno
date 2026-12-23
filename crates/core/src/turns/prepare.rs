//! What happens before an agent starts: both messages are stored, and attached tabs become lines
//! of context that hold no row values.

use super::{Asked, NEW_THREAD_TITLE};
use crate::{
    Service,
    access::{Coverage, Wanted},
    restricted::Lookup,
    runtime::ConnRuntime,
    state::TurnCtx,
    util::{quote, stamp, title_from_prompt, untrusted},
};
use mirno_contracts::{
    Actor, ArtifactId, ErrorCode, GrantAction, Message, MessageId, MessageRole, ProjectId,
    ServiceError, TableRef, ThreadSummary,
};
use std::sync::Arc;

impl Service {
    /// Stores both messages and returns the user's message and the reviewed context lines.
    pub(super) async fn prepare_turn(
        self: &Arc<Self>,
        thread: &ThreadSummary,
        rt: &Arc<ConnRuntime>,
        author: &str,
        asked: &Asked,
        turn: &Arc<TurnCtx>,
    ) -> Result<(Message, Vec<String>), ServiceError> {
        let actor = turn.actor();
        let mut context = Vec::with_capacity(asked.attachments.len());
        for id in &asked.attachments {
            context.push(
                self.attachment_line(id, &rt.seed.project_id, &actor)
                    .await?,
            );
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
                let first = db.list_messages(&thread_id)?.is_empty();
                db.insert_message(&user)?;
                db.insert_message(&agent)?;
                if first && default_title && !title.is_empty() {
                    db.update_thread(&thread_id, Some(&title), None, &now)?;
                } else {
                    db.touch_thread(&thread_id, &now)?;
                }
                db.get_thread(&thread_id)
            })
            .await?;
        if let Some(summary) = updated {
            self.publish_thread(&summary).await;
        }
        Ok((user_message, context))
    }

    /// The line that tells the agent about an attached tab. Everything in it follows the tab's own
    /// connection, not the one the conversation uses now.
    async fn attachment_line(
        self: &Arc<Self>,
        id: &ArtifactId,
        project: &ProjectId,
        actor: &Actor,
    ) -> Result<String, ServiceError> {
        let artifact = self.load_artifact(id).await?;
        if artifact.target.project_id != *project {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "A tab from another project cannot be attached to this conversation.",
            ));
        }
        let own = self.runtime(&artifact.target.connection_id)?;
        let last = artifact.versions.iter().rfind(|v| v.result.is_some());
        let columns = match last {
            None => "none".to_owned(),
            Some(version)
                if self.actor_provider(actor).0
                    && !self.may_share_columns(actor, &own, &version.sql).await? =>
            {
                "not shared with this provider".to_owned()
            }
            Some(version) => {
                let names: Vec<&str> = version
                    .result
                    .iter()
                    .flat_map(|summary| &summary.columns)
                    .map(|c| c.name.as_str())
                    .filter(|name| !self.is_restricted_name(&own, name))
                    .collect();
                if names.is_empty() {
                    "none".to_owned()
                } else {
                    untrusted(&serde_json::to_string(&names).unwrap_or_default())
                }
            }
        };
        Ok(format!(
            "Attached tab {}. Last result columns: {columns}. Row values are not included.",
            quote(&artifact.title)
        ))
    }

    /// Whether a provider that leaves the device may be told the column names `sql` produced. Its
    /// grants must already cover every table and column the statement reads. Anything Mirno cannot
    /// trace is withheld, and nobody is asked: attaching a tab never widens a grant.
    async fn may_share_columns(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        sql: &str,
    ) -> Result<bool, ServiceError> {
        let Ok(statement) = mirno_policy::classify_read(rt.seed.dialect, sql) else {
            return Ok(false);
        };
        let tables: Vec<TableRef> = self
            .lookup_tables(rt, &statement.tables)
            .await?
            .into_iter()
            .filter_map(|lookup| match lookup {
                Lookup::Found(table) => Some(table),
                Lookup::Missing(_) | Lookup::Ambiguous(_) => None,
            })
            .collect();
        if tables.is_empty() || tables.len() != statement.tables.len() {
            return Ok(false);
        }
        let refusal_or = |error: ServiceError| match error.code {
            ErrorCode::PermissionDenied => Ok(false),
            _ => Err(error),
        };
        if let Err(error) = self.check_restricted(rt, &tables, &statement.columns).await {
            return refusal_or(error);
        }
        let wanted = Wanted {
            actor,
            rt,
            actions: &[GrantAction::ReadMetadata, GrantAction::ShareWithProvider],
            tables: &tables,
            columns: &statement.columns,
        };
        match self.check_grants(wanted).await {
            Ok(coverage) => Ok(matches!(coverage, Coverage::Covered(_))),
            Err(error) => refusal_or(error),
        }
    }

    fn is_restricted_name(&self, rt: &ConnRuntime, column: &str) -> bool {
        let column = column.to_lowercase();
        rt.restricted.iter().any(|(_, c)| *c == column)
    }
}
