//! Changing or removing a connection while the service runs.

use super::{config_fingerprint, record_for};
use crate::{ConnectionSeed, Service, query::CancelReason, runtime::ConnRuntime, util::stamp};
use mirno_contracts::{ConnectionId, ServiceError};
use std::sync::Arc;

impl Service {
    /// Replaces one connection's configuration. A changed endpoint, environment or restricted
    /// column set moves the revision on and invalidates its grants.
    pub async fn update_connection(
        self: &Arc<Self>,
        seed: ConnectionSeed,
    ) -> Result<(), ServiceError> {
        let record = record_for(&seed, &config_fingerprint(&seed));
        let upsert = self.db(move |db| db.upsert_connection(&record)).await?;
        let rt = Arc::new(ConnRuntime::new(
            seed,
            upsert.record,
            self.limits.concurrent_queries_per_target,
        ));
        self.install_runtime(Arc::clone(&rt)).await;
        self.publish_connection(&rt).await;
        Ok(())
    }

    /// Makes `rt` the runtime for its connection. The one it replaces is retired under the same
    /// lock that hands out runtimes, so nobody can be given the old one afterwards, and then
    /// everything that was accepted for it is stopped.
    ///
    /// Nothing here can undo what is already stored, so nothing here fails. A grant whose end could
    /// not be written is refused all the same, because it names an older revision.
    pub(crate) async fn install_runtime(&self, rt: Arc<ConnRuntime>) {
        let current = rt.revision();
        let old = self.connections.install(rt);
        if let Some(old) = old
            && let Err(error) = self.finish_retire(&old, current).await
        {
            tracing::error!(code = ?error.code, "grants of a changed connection could not be marked as ended");
        }
    }

    /// Takes a connection out. Everything accepted for it stops, its grants end and its sessions close.
    pub(crate) async fn remove_runtime(&self, id: &ConnectionId) -> Result<(), ServiceError> {
        match self.connections.remove(id) {
            Some(old) => self.finish_retire(&old, u32::MAX).await,
            None => Ok(()),
        }
    }

    /// Stops what a retired runtime still holds. `current` is the revision grants must match to
    /// survive; no grant matches `u32::MAX`.
    async fn finish_retire(
        &self,
        old: &Arc<ConnRuntime>,
        current: u32,
    ) -> Result<(), ServiceError> {
        self.queries
            .stop_on(old.id(), old.revision(), CancelReason::Reconfigured);
        old.drop_sessions();
        if let Ok(mut metadata) = old.metadata.try_lock() {
            *metadata = None;
        }
        // Open access requests stay: answering one compares its revision and refuses it.
        let now = stamp(self.clock.now());
        self.revoke_stale(old.id(), current, &now).await
    }

    pub(crate) async fn revoke_stale(
        &self,
        connection: &ConnectionId,
        current: u32,
        now: &str,
    ) -> Result<(), ServiceError> {
        let (connection_id, at) = (connection.clone(), now.to_owned());
        let revoked = self
            .db(move |db| db.revoke_stale_grants(&connection_id, current, &at))
            .await?;
        for grant in revoked {
            self.queries.stop_under(&grant.id);
            self.publish_grant(&grant).await;
        }
        Ok(())
    }
}
