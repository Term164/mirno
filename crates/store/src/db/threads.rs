//! Threads and their messages.

use super::{Db, json, label, unjson, unlabel};
use crate::StoreError;
use mirno_contracts::{
    Message, MessageId, MessagePart, MessageRole, ProjectId, Target, ThreadId, ThreadSummary,
};
use rusqlite::{OptionalExtension, Row, params};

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
        Ok(self
            .conn
            .query_row(
                &format!("{THREAD_SELECT} WHERE id = ?1"),
                [id.as_str()],
                thread_row,
            )
            .optional()?)
    }

    /// Newest first. A search matches title text or message text.
    pub fn list_threads(
        &self,
        project: &ProjectId,
        search: Option<&str>,
    ) -> Result<Vec<ThreadSummary>, StoreError> {
        let mut out = Vec::new();
        match search.map(str::trim).filter(|s| !s.is_empty()) {
            Some(text) => {
                let pattern = like_pattern(text);
                let mut stmt = self.conn.prepare(&format!(
                    "{THREAD_SELECT} WHERE project_id = ?1 AND
                        (mirno_open('threads.title', id, title) LIKE ?2 ESCAPE '\\' OR EXISTS
                            (SELECT 1 FROM messages WHERE thread_id = threads.id AND
                             mirno_open('messages.parts_json', messages.id, parts_json) LIKE ?2 ESCAPE '\\'))
                     ORDER BY pinned DESC, updated_at DESC, id DESC"
                ))?;
                for row in stmt.query_map(params![project.as_str(), pattern], thread_row)? {
                    out.push(row?);
                }
            }
            None => {
                let mut stmt = self.conn.prepare(&format!(
                    "{THREAD_SELECT} WHERE project_id = ?1 ORDER BY pinned DESC, updated_at DESC, id DESC"
                ))?;
                for row in stmt.query_map([project.as_str()], thread_row)? {
                    out.push(row?);
                }
            }
        }
        Ok(out)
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

    /// Removes the thread and its messages. Its artifacts stay, closed and detached.
    pub fn delete_thread(&self, id: &ThreadId) -> Result<(), StoreError> {
        self.transaction(|db| {
            db.conn.execute(
                "UPDATE artifacts SET closed = 1 WHERE thread_id = ?1",
                [id.as_str()],
            )?;
            let removed = db
                .conn
                .execute("DELETE FROM threads WHERE id = ?1", [id.as_str()])?;
            if removed == 0 {
                return Err(StoreError::NotFound);
            }
            Ok(())
        })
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
        let raw = self
            .conn
            .query_row(
                &format!("{MESSAGE_SELECT} WHERE id = ?1"),
                [id.as_str()],
                message_raw,
            )
            .optional()?;
        raw.map(message_from_raw).transpose()
    }

    pub fn list_messages(&self, thread: &ThreadId) -> Result<Vec<Message>, StoreError> {
        let mut stmt = self.conn.prepare(&format!(
            "{MESSAGE_SELECT} WHERE thread_id = ?1 ORDER BY seq"
        ))?;
        let raws = stmt
            .query_map([thread.as_str()], message_raw)?
            .collect::<Result<Vec<_>, _>>()?;
        raws.into_iter().map(message_from_raw).collect()
    }
}

const THREAD_SELECT: &str = "SELECT id, project_id, mirno_open('threads.title', id, title), pinned, updated_at FROM threads";

fn thread_row(r: &Row<'_>) -> rusqlite::Result<ThreadSummary> {
    Ok(ThreadSummary {
        id: ThreadId::from(r.get::<_, String>(0)?),
        project_id: ProjectId::from(r.get::<_, String>(1)?),
        title: r.get(2)?,
        pinned: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

const MESSAGE_SELECT: &str = "SELECT id, thread_id, role, author, target_json, mirno_open('messages.parts_json', id, parts_json), created_at, provider_id FROM messages";

type MessageRaw = (
    String,
    String,
    String,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
);

fn message_raw(r: &Row<'_>) -> rusqlite::Result<MessageRaw> {
    Ok((
        r.get(0)?,
        r.get(1)?,
        r.get(2)?,
        r.get(3)?,
        r.get(4)?,
        r.get(5)?,
        r.get(6)?,
        r.get(7)?,
    ))
}

fn message_from_raw(raw: MessageRaw) -> Result<Message, StoreError> {
    let role: MessageRole = unlabel(&raw.2)?;
    let target: Target = unjson(&raw.4)?;
    Ok(Message {
        id: MessageId::from(raw.0),
        thread_id: ThreadId::from(raw.1),
        role,
        provider_id: raw.7,
        author: raw.3,
        target,
        parts: unjson(&raw.5)?,
        created_at: raw.6,
    })
}

fn like_pattern(search: &str) -> String {
    let escaped = search
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}
