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
use mirno_drivers::SessionRole;
use std::{sync::Arc, time::Duration};

impl Service {
    pub(crate) async fn connect_runtime(&self, rt: &Arc<ConnRuntime>) -> Result<(), ServiceError> {
        {
            let mut state = rt.state.guard();
            state.manually_disconnected = false;
            state.status = ConnectionStatus::Connecting;
        }
        self.publish_connection(rt).await;
        match self.reload_catalog(rt).await {
            Ok(version) => {
                rt.state.guard().status = ConnectionStatus::Connected {
                    server_version: version,
                };
                self.publish_connection(rt).await;
                Ok(())
            }
            Err(error) => {
                rt.state.guard().status = ConnectionStatus::Failed {
                    error: error.clone(),
                };
                self.publish_connection(rt).await;
                Err(error)
            }
        }
    }

    /// Reads the catalog through the metadata session and returns the server version.
    async fn reload_catalog(&self, rt: &Arc<ConnRuntime>) -> Result<String, ServiceError> {
        let mut slot = rt.metadata.lock().await;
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
        rt.state.guard().catalog = Some(catalog);
        *slot = Some(session);
        Ok(version)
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
        &self,
        rt: &Arc<ConnRuntime>,
        refresh: bool,
    ) -> Result<Catalog, ServiceError> {
        if !refresh && let Some(catalog) = rt.cached_catalog() {
            return Ok(catalog);
        }
        let version = self.reload_catalog(rt).await.inspect_err(|error| {
            tracing::debug!(code = ?error.code, "catalog load failed");
        })?;
        {
            let mut state = rt.state.guard();
            if !matches!(state.status, ConnectionStatus::Connected { .. }) {
                state.status = ConnectionStatus::Connected {
                    server_version: version,
                };
            }
        }
        self.publish_connection(rt).await;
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
