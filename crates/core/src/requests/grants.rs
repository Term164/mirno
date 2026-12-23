use crate::{Service, access::Ended};
use mirno_contracts::{Grant, GrantId, ServiceError};

impl Service {
    pub(super) async fn revoke_grant(
        &self,
        request_id: &str,
        id: GrantId,
    ) -> Result<Grant, ServiceError> {
        self.end_grant(id, Ended::ByPerson { request_id }).await
    }
}
