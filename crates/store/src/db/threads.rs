//! Threads and their messages.

use super::{Db, json, label, unjson, unlabel};
use crate::StoreError;
use mirno_contracts::{Message, MessageId, MessagePart, ProjectId, ThreadId, ThreadSummary};
use rusqlite::{Row, params};

impl Db<'_> {
    pub fn insert_thread(
        &self,
        thread: &ThreadSummary,
        created_at: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO threads (id, project_id, title, pinned, created_at, updated_at) VALUES (?1, ?2, mirno_seal('threads.title', ?1, ?3), ?4, ?5, ?5)",
            params![thread.id.as_str(), thread.project_id.as_str(), thread.title, thread.pinned, created_at],
        )?;
        Ok(())
    }

    pub fn get_thread(&self, id: &ThreadId) -> Result<Option<ThreadSummary>, StoreError> {
        self.query_one(
            &format!("{THREAD_SELECT} WHERE id = ?1"),
            [id.as_str()],
            thread,
        )
    }

    /// Newest first. A search matches title text or message text.
    pub fn list_threads(
        &self,
        project: &ProjectId,
        search: Option<&str>,
    ) -> Result<Vec<ThreadSummary>, StoreError> {
        match search.map(str::trim).filter(|s| !s.is_empty()) {
            Some(text) => self.query(
                &format!(
                    "{THREAD_SELECT} WHERE project_id = ?1 AND
                        (mirno_open('threads.title', id, title) LIKE ?2 ESCAPE '\\' OR EXISTS
                            (SELECT 1 FROM messages WHERE thread_id = threads.id AND
                             mirno_open('messages.parts_json', messages.id, parts_json) LIKE ?2 ESCAPE '\\'))
                     ORDER BY pinned DESC, updated_at DESC, id DESC"
                ),
                params![project.as_str(), like_pattern(text)],
                thread,
            ),
            None => self.query(
                &format!(
                    "{THREAD_SELECT} WHERE project_id = ?1 ORDER BY pinned DESC, updated_at DESC, id DESC"
                ),
                [project.as_str()],
                thread,
            ),
        }
    }

    pub fn update_thread(
        &self,
        id: &ThreadId,
        title: Option<&str>,
        pinned: Option<bool>,
        now: &str,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE threads SET title = COALESCE(mirno_seal('threads.title', ?1, ?2), title), pinned = COALESCE(?3, pinned), updated_at = ?4 WHERE id = ?1",
            params![id.as_str(), title, pinned, now],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    pub fn touch_thread(&self, id: &ThreadId, now: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE threads SET updated_at = ?2 WHERE id = ?1",
            params![id.as_str(), now],
        )?;
        Ok(())
    }

    /// Removes the thread and its messages. Its artifacts stay as they are, open or closed, and
    /// belong to no thread from then on: a tab on the screen can hold SQL that a person wrote.
    pub fn delete_thread(&self, id: &ThreadId) -> Result<(), StoreError> {
        let removed = self
            .conn
            .execute("DELETE FROM threads WHERE id = ?1", [id.as_str()])?;
        if removed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    pub fn insert_message(&self, message: &Message) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO messages (id, thread_id, role, author, target_json, parts_json, created_at, provider_id) VALUES (?1, ?2, ?3, ?4, ?5, mirno_seal('messages.parts_json', ?1, ?6), ?7, ?8)",
            params![
                message.id.as_str(),
                message.thread_id.as_str(),
                label(&message.role)?,
                message.author,
                json(&message.target)?,
                json(&message.parts)?,
                message.created_at,
                message.provider_id
            ],
        )?;
        Ok(())
    }

    pub fn set_message_parts(
        &self,
        id: &MessageId,
        parts: &[MessagePart],
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE messages SET parts_json = mirno_seal('messages.parts_json', ?1, ?2) WHERE id = ?1",
            params![id.as_str(), json(&parts)?],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound);
        }
        Ok(())
    }

    pub fn get_message(&self, id: &MessageId) -> Result<Option<Message>, StoreError> {
        self.query_one(
            &format!("{MESSAGE_SELECT} WHERE id = ?1"),
            [id.as_str()],
            message,
        )
    }

    /// Whether anything was said in a thread yet.
    pub fn has_messages(&self, thread: &ThreadId) -> Result<bool, StoreError> {
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM messages WHERE thread_id = ?1)",
            [thread.as_str()],
            |r| r.get(0),
        )?)
    }

    pub fn list_messages(&self, thread: &ThreadId) -> Result<Vec<Message>, StoreError> {
        self.query_readable(
            "messages",
            &format!("{MESSAGE_SELECT} WHERE thread_id = ?1 ORDER BY seq"),
            [thread.as_str()],
            message,
        )
    }
}

const THREAD_SELECT: &str = "SELECT id, project_id, mirno_open('threads.title', id, title) AS title, pinned, updated_at FROM threads";

fn thread(r: &Row<'_>) -> Result<ThreadSummary, StoreError> {
    Ok(ThreadSummary {
        id: ThreadId::from(r.get::<_, String>("id")?),
        project_id: ProjectId::from(r.get::<_, String>("project_id")?),
        title: r.get("title")?,
        pinned: r.get("pinned")?,
        updated_at: r.get("updated_at")?,
    })
}

const UNREADABLE_MESSAGE: &str =
    "This message was written by another version of Mirno and cannot be shown here.";

const MESSAGE_SELECT: &str = "SELECT id, thread_id, role, author, target_json, mirno_open('messages.parts_json', id, parts_json) AS parts_json, created_at, provider_id FROM messages";

fn message(r: &Row<'_>) -> Result<Message, StoreError> {
    Ok(Message {
        id: MessageId::from(r.get::<_, String>("id")?),
        thread_id: ThreadId::from(r.get::<_, String>("thread_id")?),
        role: unlabel(&r.get::<_, String>("role")?)?,
        provider_id: r.get("provider_id")?,
        author: r.get("author")?,
        target: unjson(&r.get::<_, String>("target_json")?)?,
        parts: match unjson(&r.get::<_, String>("parts_json")?) {
            // Its place in the conversation stays, and says why it is empty.
            Err(StoreError::Unreadable) => vec![MessagePart::Notice {
                text: UNREADABLE_MESSAGE.to_owned(),
            }],
            parts => parts?,
        },
        created_at: r.get("created_at")?,
    })
}

fn like_pattern(search: &str) -> String {
    let escaped = search
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}
