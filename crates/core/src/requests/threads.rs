use crate::{
    Service,
    turns::NEW_THREAD_TITLE,
    util::{not_found, stamp},
};
use mirno_contracts::{
    ActiveTurn, ErrorCode, ProjectId, ServiceError, Thread, ThreadId, ThreadSummary,
};

/// A title somebody typed, unless nothing is left of it.
fn typed_title(title: Option<String>) -> Option<String> {
    title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

impl Service {
    pub(super) async fn create_thread(
        &self,
        project: ProjectId,
        title: Option<String>,
    ) -> Result<ThreadSummary, ServiceError> {
        let now = stamp(self.clock.now());
        let summary = ThreadSummary {
            id: ThreadId::generate(),
            project_id: project.clone(),
            title: typed_title(title).unwrap_or_else(|| NEW_THREAD_TITLE.to_owned()),
            pinned: false,
            updated_at: now.clone(),
        };
        let stored = summary.clone();
        self.db(move |db| {
            if db.get_project(&project)?.is_none() {
                return Err(mirno_store::StoreError::NotFound);
            }
            db.insert_thread(&stored, &now)
        })
        .await?;
        self.publish_thread(&summary).await;
        Ok(summary)
    }

    pub(super) async fn thread(&self, id: ThreadId) -> Result<Thread, ServiceError> {
        loop {
            let (turn, before) = self.turns.observe(&id);
            let key = id.clone();
            let (summary, mut messages, artifact_ids) = self
                .db(move |db| {
                    Ok((
                        db.get_thread(&key)?,
                        db.list_messages(&key)?,
                        db.list_thread_artifact_ids(&key)?,
                    ))
                })
                .await?;
            // A turn that began or ended meanwhile may be half in what was read.
            if self.turns.observe(&id).1 != before {
                continue;
            }
            // Text is stored with the next part, so the turn knows more than the store. A turn
            // whose message is not stored yet may still be refused, and nothing would say it ended.
            let active_turn = turn.and_then(|turn| {
                let message = messages.iter_mut().find(|m| m.id == turn.message_id)?;
                let (parts, change) = turn.draft.read();
                message.parts = parts;
                Some(ActiveTurn {
                    turn_id: turn.turn_id.clone(),
                    message_id: turn.message_id.clone(),
                    change,
                })
            });
            return Ok(Thread {
                summary: summary.ok_or_else(|| not_found("thread"))?,
                messages: self.settle_stored_requests(messages),
                artifact_ids,
                active_turn,
            });
        }
    }

    pub(super) async fn update_thread(
        &self,
        id: ThreadId,
        title: Option<String>,
        pinned: Option<bool>,
    ) -> Result<ThreadSummary, ServiceError> {
        let title = typed_title(title);
        let now = stamp(self.clock.now());
        let thread = self
            .db(move |db| {
                db.update_thread(&id, title.as_deref(), pinned, &now)?;
                db.get_thread(&id)
            })
            .await?
            .ok_or_else(|| not_found("thread"))?;
        self.publish_thread(&thread).await;
        Ok(thread)
    }

    pub(super) async fn delete_thread(&self, id: ThreadId) -> Result<(), ServiceError> {
        if self.turns.get(&id).is_some() {
            return Err(ServiceError::new(
                ErrorCode::Busy,
                "The agent is still answering in this thread. Stop it first.",
            ));
        }
        self.db(move |db| db.delete_thread(&id)).await
    }
}
