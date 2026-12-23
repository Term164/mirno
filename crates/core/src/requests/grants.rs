use crate::{
    Service,
    audit::{Audit, AuditKind, Outcome},
    util::{not_found, stamp, store_error},
};
use mirno_contracts::{Actor, Grant, GrantId, ServiceError};
use std::time::Duration;

impl Service {
    pub(super) async fn revoke_grant(
        &self,
        request_id: &str,
        id: GrantId,
    ) -> Result<Grant, ServiceError> {
        // It ends here and now, whatever happens to the record of it.
        self.grant_deadlines.end(&id);
        self.queries.stop_under(&id);
        let at = stamp(self.clock.now());
        let grant = self
            .store
            .call_patiently(self.record_patience(), move |db| db.revoke_grant(&id, &at))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("grant"))?;
        let rt = self.runtime(&grant.connection_id).ok();
        self.record(Audit {
            kind: AuditKind::Grant,
            actor: &Actor::Person,
            rt: rt.as_deref(),
            request_id,
            authorization: "person",
            elapsed: Duration::ZERO,
            rows: None,
            outcome: Outcome::Revoked,
        })
        .await;
        self.publish_grant(&grant).await;
        Ok(grant)
    }
}
