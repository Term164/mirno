//! Connecting, and the table definitions a connection keeps.

use super::ConnRuntime;
use crate::{
    Service,
    query::CancelReason,
    util::{Guard, broken_off, internal, same_ignoring_case, stamp},
};
use mirno_contracts::{
    Catalog, CatalogTable, ConnectionStatus, DatabaseObjects, DefinedObject, ErrorCode, NextAction,
    ObjectDefinition, RelationKind, ServiceError, TableRef,
};
use mirno_drivers::{Session, SessionRole};
use std::{sync::Arc, time::Duration};

/// What the catalog says about one table a statement names.
pub(crate) enum Lookup {
    Found(TableRef),
    Missing(TableRef),
    Ambiguous(TableRef),
}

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
        .map_err(|error| broken_off("catalog task", &error))?
    }

    /// The session that was kept, when it still reaches the same database, or a new one.
    async fn metadata_session(
        &self,
        rt: &Arc<ConnRuntime>,
        slot: &mut Option<Box<dyn Session>>,
    ) -> Result<Box<dyn Session>, ServiceError> {
        if let Some(mut session) = slot.take()
            && session.verify_identity().await.is_ok()
        {
            return Ok(session);
        }
        self.open_db_session(rt, SessionRole::Metadata).await
    }

    /// Asks the metadata session for its server version and the table definitions.
    async fn read_definitions(
        &self,
        rt: &Arc<ConnRuntime>,
        slot: &mut Option<Box<dyn Session>>,
    ) -> Result<(String, Catalog), ServiceError> {
        let mut session = self.metadata_session(rt, slot).await?;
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
            objects: Self::read_objects(session.as_mut(), timeout).await,
        };
        self.look_at_server(rt, session.as_mut(), timeout).await;
        *slot = rt.keeps_sessions().then_some(session);
        Ok((version, catalog))
    }

    /// Tables are what a query needs, so they stay usable when the other lists cannot be read.
    async fn read_objects(session: &mut dyn Session, timeout: Duration) -> DatabaseObjects {
        let why = match tokio::time::timeout(timeout, session.objects(timeout)).await {
            Ok(Ok(objects)) => return objects,
            Ok(Err(error)) => error.message,
            Err(_) => "The database took too long to answer.".to_owned(),
        };
        DatabaseObjects {
            incomplete: Some(format!(
                "Functions, types and sequences could not be read. {why}"
            )),
            ..DatabaseObjects::default()
        }
    }

    /// Reads the code of one object on the metadata session.
    pub(crate) async fn definition(
        &self,
        rt: &Arc<ConnRuntime>,
        object: DefinedObject,
    ) -> Result<ObjectDefinition, ServiceError> {
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        let mut slot = rt.metadata.lock().await;
        let mut session = self.metadata_session(rt, &mut slot).await?;
        let sql = tokio::time::timeout(timeout, session.definition(object, timeout))
            .await
            .map_err(|_| {
                ServiceError::new(ErrorCode::TimedOut, "Reading the definition took too long.")
                    .with_action(NextAction::Retry)
            })?
            .map_err(ServiceError::from)?;
        *slot = rt.keeps_sessions().then_some(session);
        drop(slot);
        let most = self.limits.definition_max_bytes;
        let truncated = sql.as_ref().is_some_and(|sql| sql.len() > most);
        Ok(ObjectDefinition {
            sql: sql.map(|mut sql| {
                sql.truncate(sql.floor_char_boundary(most));
                sql
            }),
            truncated,
        })
    }

    fn mark_restricted(
        &self,
        rt: &ConnRuntime,
        mut tables: Vec<CatalogTable>,
    ) -> Vec<CatalogTable> {
        for table in &mut tables {
            table.has_restricted_columns = rt.restricted.has_table(&table.name);
            for column in &mut table.columns {
                column.restricted = rt.restricted.contains(&table.name, &column.name);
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

    /// Looks each named table up in the catalog, after one refresh when it is not found. It
    /// says nothing about why a lookup failed: callers decide what the actor may be told.
    pub(crate) async fn lookup_tables(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        named: &[TableRef],
    ) -> Result<Vec<Lookup>, ServiceError> {
        let mut catalog = self.catalog(rt, false).await?;
        let mut refreshed = false;
        let mut out = Vec::with_capacity(named.len());
        for table in named {
            let wanted_schema = if table.schema.is_empty() {
                rt.default_schema()
            } else {
                table.schema.clone()
            };
            let requested = TableRef {
                schema: wanted_schema.clone(),
                name: table.name.clone(),
            };
            loop {
                let found: Vec<&CatalogTable> = catalog
                    .tables
                    .iter()
                    .filter(|t| {
                        rt.same_name(&t.name, &table.name)
                            && rt.same_name(&t.schema, &wanted_schema)
                    })
                    .collect();
                match found.as_slice() {
                    [one] => {
                        out.push(Lookup::Found(TableRef {
                            schema: one.schema.clone(),
                            name: one.name.clone(),
                        }));
                        break;
                    }
                    [] if !refreshed => {
                        refreshed = true;
                        catalog = self.catalog(rt, true).await?;
                    }
                    [] => {
                        out.push(Lookup::Missing(requested));
                        break;
                    }
                    _ => {
                        out.push(Lookup::Ambiguous(requested));
                        break;
                    }
                }
            }
        }
        Ok(out)
    }
}
