//! Connecting, and the table definitions a connection keeps.

use super::ConnRuntime;
use crate::{
    Service,
    query::CancelReason,
    util::{Guard, internal, same_ignoring_case, stamp},
};
use mirno_contracts::{
    Catalog, CatalogTable, ConnectionStatus, ErrorCode, NextAction, RelationKind, ServiceError,
};
use mirno_drivers::{Session, SessionRole};
use std::{sync::Arc, time::Duration};

impl Service {
    pub(crate) async fn connect_runtime(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
    ) -> Result<(), ServiceError> {
        {
            let mut state = rt.state.guard();
            state.manually_disconnected = false;
            state.status = ConnectionStatus::Connecting;
        }
        self.publish_connection(rt).await;
        self.reload_catalog(rt).await
    }

    /// Reads the table definitions and leaves the status that is true afterwards, also when the
    /// caller gives up on it. A connection that was in use stays connected when the read fails,
    /// because its queries have sessions of their own.
    async fn reload_catalog(self: &Arc<Self>, rt: &Arc<ConnRuntime>) -> Result<(), ServiceError> {
        let (service, rt) = (Arc::clone(self), Arc::clone(rt));
        tokio::spawn(async move {
            let mut slot = rt.metadata.lock().await;
            let before = rt.state.guard().status.clone();
            let read = service.read_definitions(&rt, &mut slot).await;
            let result = {
                let mut state = rt.state.guard();
                let (status, result) = match read {
                    Ok((server_version, catalog)) => {
                        state.catalog = Some(catalog);
                        (ConnectionStatus::Connected { server_version }, Ok(()))
                    }
                    Err(error) => {
                        tracing::debug!(code = ?error.code, "catalog load failed");
                        let status = match before {
                            ConnectionStatus::Connected { .. } => before,
                            _ => ConnectionStatus::Failed {
                                error: error.clone(),
                            },
                        };
                        (status, Err(error))
                    }
                };
                // Disconnecting has said so already, and that stays true.
                if !state.manually_disconnected {
                    state.status = status;
                }
                result
            };
            drop(slot);
            service.publish_connection(&rt).await;
            result
        })
        .await
        .map_err(|error| internal("catalog task", &error))?
    }

    /// Asks the metadata session for its server version and the table definitions.
    async fn read_definitions(
        &self,
        rt: &Arc<ConnRuntime>,
        slot: &mut Option<Box<dyn Session>>,
    ) -> Result<(String, Catalog), ServiceError> {
        let mut session = match slot.take() {
            Some(mut session) => match session.verify_identity().await {
                Ok(()) => session,
                Err(_) => self.open_db_session(rt, SessionRole::Metadata).await?,
            },
            None => self.open_db_session(rt, SessionRole::Metadata).await?,
        };
        rt.state.guard().status = ConnectionStatus::Indexing;
        self.publish_connection(rt).await;
        let version = session.identity().server_version.clone();
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        let tables = tokio::time::timeout(timeout, session.catalog(timeout))
            .await
            .map_err(|_| {
                ServiceError::new(
                    ErrorCode::TimedOut,
                    "Reading the table definitions took too long.",
                )
                .with_action(NextAction::Retry)
            })?
            .map_err(ServiceError::from)?;
        let catalog = Catalog {
            target: rt.target(),
            indexed_at: stamp(self.clock.now()),
            tables: self.mark_restricted(rt, tables),
        };
        *slot = Some(session);
        Ok((version, catalog))
    }

    fn mark_restricted(
        &self,
        rt: &ConnRuntime,
        mut tables: Vec<CatalogTable>,
    ) -> Vec<CatalogTable> {
        for table in &mut tables {
            let name = table.name.to_lowercase();
            for column in &mut table.columns {
                column.restricted = rt
                    .restricted
                    .contains(&(name.clone(), column.name.to_lowercase()));
            }
        }
        tables
    }

    /// The cached catalog, loaded on first use. Metadata work uses its own session.
    pub(crate) async fn catalog(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        refresh: bool,
    ) -> Result<Catalog, ServiceError> {
        if !refresh && let Some(catalog) = rt.cached_catalog() {
            return Ok(catalog);
        }
        self.reload_catalog(rt).await?;
        rt.cached_catalog()
            .ok_or_else(|| internal("catalog", &"catalog missing after load"))
    }

    pub(crate) async fn disconnect_runtime(&self, rt: &Arc<ConnRuntime>) {
        {
            let mut state = rt.state.guard();
            state.manually_disconnected = true;
            state.status = ConnectionStatus::Disconnected;
        }
        self.queries
            .stop_on(rt.id(), rt.revision(), CancelReason::Disconnected);
        rt.drop_sessions();
        *rt.metadata.lock().await = None;
        self.publish_connection(rt).await;
    }

    /// True when the relation is a view in the cached catalog.
    pub(crate) fn is_view(catalog: &Catalog, table: &str) -> bool {
        catalog
            .tables
            .iter()
            .any(|t| t.kind != RelationKind::Table && same_ignoring_case(&t.name, table))
    }
}
