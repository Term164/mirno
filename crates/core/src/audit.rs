//! The redacted audit trail. A record never holds SQL text, bound values or rows.

use crate::{Service, runtime::ConnRuntime, util::stamp};
use mirno_contracts::{Actor, ErrorCode, GrantId, ServiceError};
use mirno_store::AuditEvent;
use std::{fmt, time::Duration};

#[derive(Debug, Clone, Copy)]
pub(crate) enum AuditKind {
    /// The program of an agent.
    AgentProgram,
    /// A change to data, from its preview to what became of it.
    Change,
    /// A paired program.
    Client,
    Connection,
    Explain,
    /// Rows saved as a file.
    Export,
    Grant,
    Query,
    Refused,
}

impl AuditKind {
    /// As stored. Existing records use these words.
    fn as_str(self) -> &'static str {
        match self {
            Self::AgentProgram => "agent_program",
            Self::Change => "change",
            Self::Client => "client",
            Self::Connection => "connection",
            Self::Explain => "explain",
            Self::Export => "export",
            Self::Grant => "grant",
            Self::Query => "query",
            Self::Refused => "refused",
        }
    }
}

/// What allowed it.
#[derive(Debug, Clone)]
pub(crate) enum AllowedBy {
    /// The person, who asked for it.
    Person,
    /// The person, about the thing with this id.
    PersonFor(String),
    /// The person, in the trusted dialog.
    Dialog,
    /// The rule that a local connection needs no question.
    LocalRule,
    /// The person, who set the connection to be read without a question.
    ConnectionSetting,
    Grants(Vec<GrantId>),
    /// The pairing of a program.
    Pairing,
    /// Nobody had to: the one who held it is gone.
    HolderLeft,
    Nothing,
}

impl fmt::Display for AllowedBy {
    /// As stored. Existing records use these words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Person => f.write_str("person"),
            Self::PersonFor(id) => write!(f, "person:{id}"),
            Self::Dialog => f.write_str("confirmed"),
            Self::LocalRule => f.write_str("auto-local"),
            Self::ConnectionSetting => f.write_str("connection-setting"),
            Self::Grants(ids) => {
                let ids: Vec<&str> = ids.iter().map(GrantId::as_str).collect();
                write!(f, "grant:{}", ids.join("+"))
            }
            Self::Pairing => f.write_str("paired"),
            Self::HolderLeft => f.write_str("left"),
            Self::Nothing => f.write_str("none"),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Outcome {
    Finished {
        truncated: bool,
    },
    Cancelled {
        confirmed: bool,
    },
    Failed(ErrorCode),
    Refused(ErrorCode),
    Planned,
    Granted,
    Revoked,
    ConnectionCreated,
    ConnectionChanged,
    ConnectionRenamed,
    ConnectionRemoved,
    /// A new copy took the place of the database, as the person chose for this connection.
    DatabaseReplaced,
    /// Mirno made the accounts a connection signs in with.
    AccountsCreated,
    Paired,
    Unpaired,
    Connected,
    Left,
    ProgramChosen,
    ProgramForgotten,
    Previewed,
    Committed,
    NotCommitted(ErrorCode),
    /// The answer to a commit was lost.
    Unanswered,
    SettledSaved,
    SettledNotSaved,
    WayBackDeleted,
}

impl fmt::Display for Outcome {
    /// As stored. Existing records use these words. The codes are the names of the variants, which
    /// also reach the file with a change, so `tests/format.rs` of the store pins them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Finished { truncated: false } => "finished",
            Self::Finished { truncated: true } => "finished_truncated",
            Self::Cancelled { confirmed: true } => "cancelled",
            Self::Cancelled { confirmed: false } => "cancelled_unconfirmed",
            Self::Failed(code) => return write!(f, "failed:{code:?}"),
            Self::Refused(code) => return write!(f, "refused:{code:?}"),
            Self::Planned => "planned",
            Self::Granted => "granted",
            Self::Revoked => "revoked",
            Self::ConnectionCreated => "created",
            Self::AccountsCreated => "accounts_created",
            Self::ConnectionChanged => "changed",
            Self::DatabaseReplaced => "database_replaced",
            Self::ConnectionRenamed => "renamed",
            Self::ConnectionRemoved | Self::Unpaired => "removed",
            Self::Paired => "paired",
            Self::Connected => "connected",
            Self::Left => "left",
            Self::ProgramChosen => "chosen",
            Self::ProgramForgotten => "forgotten",
            Self::Previewed => "previewed",
            Self::Committed => "committed",
            Self::NotCommitted(code) => return write!(f, "not_committed:{code:?}"),
            Self::Unanswered => "outcome_unknown",
            Self::SettledSaved => "settled_saved",
            Self::SettledNotSaved => "settled_not_saved",
            Self::WayBackDeleted => "way_back_deleted",
        })
    }
}

/// One thing that happened, before it is stored.
pub(crate) struct Audit<'a> {
    pub kind: AuditKind,
    pub actor: &'a Actor,
    pub rt: Option<&'a ConnRuntime>,
    pub request_id: &'a str,
    pub allowed_by: AllowedBy,
    pub elapsed: Duration,
    pub rows: Option<u32>,
    pub outcome: Outcome,
}

/// Whole milliseconds, as records and summaries keep them.
pub(crate) fn millis(elapsed: Duration) -> u32 {
    u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX)
}

impl Service {
    /// How long a record waits for memory: as long as the longest query may hold it.
    pub(crate) fn record_patience(&self) -> Duration {
        Duration::from_millis(
            self.limits
                .manual
                .timeout_ms
                .max(self.limits.agent.timeout_ms),
        )
    }

    pub(crate) async fn record(&self, audit: Audit<'_>) {
        let event = AuditEvent {
            id: format!("aud_{}", uuid::Uuid::now_v7().simple()),
            at: stamp(self.clock.now()),
            kind: audit.kind.as_str().to_owned(),
            actor: audit.actor.clone(),
            project_id: audit.rt.map(|rt| rt.seed.project_id.clone()),
            connection_id: audit.rt.map(|rt| rt.id().clone()),
            revision: audit.rt.map(ConnRuntime::revision),
            request_id: audit.request_id.to_owned(),
            authorization: audit.allowed_by.to_string(),
            elapsed_ms: millis(audit.elapsed),
            rows: audit.rows,
            outcome: audit.outcome.to_string(),
        };
        let stored = self
            .store
            .call_patiently(self.record_patience(), move |db| db.insert_audit(&event))
            .await;
        if let Err(error) = stored {
            tracing::error!(error = %error, "audit event could not be stored");
        }
    }

    /// The redacted audit trail, oldest first.
    pub async fn audit_events(&self) -> Result<Vec<AuditEvent>, ServiceError> {
        self.db(|db| db.list_audit()).await
    }
}
