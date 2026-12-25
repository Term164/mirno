//! One connection of a paired program, from the moment it comes in until it leaves.

use crate::{
    Service,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    state::PairedSession,
};
use async_trait::async_trait;
use mirno_contracts::{Actor, ClientId, ClientSessionId, ErrorCode, ServiceError};
use mirno_link::{Guest, ToolHost};
use std::{
    sync::{Arc, Weak},
    time::Duration,
};

/// Where the connections of one program come in. Weak, because the service owns the link.
pub(super) struct Door {
    pub service: Weak<Service>,
    pub client: ClientId,
}

#[async_trait]
impl Guest for Door {
    async fn arrive(&self) -> Result<Arc<dyn ToolHost>, ServiceError> {
        let service = self
            .service
            .upgrade()
            .ok_or_else(|| ServiceError::new(ErrorCode::AppNotRunning, "Mirno is closing."))?;
        service.open_client(&self.client).await
    }
}

fn not_paired() -> ServiceError {
    ServiceError::new(
        ErrorCode::NotPaired,
        "This program is not paired with Mirno any more. Pair it again in Mirno's settings.",
    )
}

impl Service {
    /// The tools for one new connection of a paired program. Whoever gets them calls
    /// [`ToolHost::left`] when the connection ends.
    ///
    /// # Errors
    /// Returns an error when the program is not paired, or when Mirno is closing.
    pub async fn open_client(
        self: &Arc<Self>,
        client: &ClientId,
    ) -> Result<Arc<dyn ToolHost>, ServiceError> {
        self.ensure_open()?;
        let record = self.clients.get(client).ok_or_else(not_paired)?;
        let session = self.clients.begin_session(record);
        self.record_session(&session, Outcome::Connected).await;
        self.publish_client(&session.client).await;
        Ok(self.tool_host(session.actor()))
    }

    /// Takes everything back that the connection was given.
    pub(crate) async fn close_client_session(&self, id: &ClientSessionId) {
        // Once it is off the list, no call and no grant of it counts any more.
        let Some(session) = self.clients.end_session(id) else {
            return;
        };
        session.asking.stop();
        self.queries.stop_for_session(id);
        self.end_grants_of(session.actor()).await;
        self.record_session(&session, Outcome::Left).await;
        self.publish_client(&session.client).await;
    }

    /// The connection a paired program acts in, or `None` for anybody else.
    ///
    /// # Errors
    /// Returns an error when that connection has ended.
    pub(crate) fn client_session(
        &self,
        actor: &Actor,
    ) -> Result<Option<Arc<PairedSession>>, ServiceError> {
        actor
            .session_id()
            .map(|id| self.clients.session(id).ok_or_else(not_paired))
            .transpose()
    }

    async fn record_session(&self, session: &PairedSession, outcome: Outcome) {
        self.record(Audit {
            kind: AuditKind::Client,
            actor: &session.actor(),
            rt: None,
            request_id: "-",
            allowed_by: AllowedBy::Pairing,
            elapsed: Duration::ZERO,
            rows: None,
            outcome,
        })
        .await;
    }
}
