//! Removing a connection. Its history stays readable; nothing runs on it afterwards.

use super::denied;
use crate::{
    Question, Service,
    audit::Outcome,
    config::RemovalPrompt,
    util::{stamp, store_error},
};
use mirno_contracts::{ConnectionId, ServiceError, ServiceEvent, SetupResponse};
use mirno_store::{SecretHome, SecretKind};
use std::sync::Arc;

impl Service {
    pub(crate) async fn remove_connection(
        self: &Arc<Self>,
        request_id: &str,
        id: ConnectionId,
    ) -> Result<SetupResponse, ServiceError> {
        let _serial = self.setup.serial().await;
        let rt = self.runtime(&id)?;
        let Some(user) = &rt.user else {
            return Err(denied(
                "This connection comes with Mirno and cannot be removed.",
            ));
        };
        let project = self.project(&rt.seed.project_id).await?;
        let prompt = RemovalPrompt {
            project_name: project.name.clone(),
            connection_name: rt.name(),
            environment: rt.seed.environment,
            endpoint_label: rt.seed.endpoint_label.clone(),
            deletes_file: self.is_last_on_sample(&rt),
        };
        let deletes_file = prompt.deletes_file;
        if !self.confirm(Question::Removal(prompt)).await {
            return Err(denied(
                "The removal was not confirmed. Nothing was removed.",
            ));
        }
        // Stored secrets go first, and come back if anything after them fails.
        let kinds: Vec<SecretKind> = user
            .homes
            .iter()
            .filter_map(|(kind, home)| (*home == SecretHome::Keychain).then_some(kind))
            .collect();
        let undo = self.take_secrets(&id, &kinds).await?;
        // One that was let go while the store was locked. It never holds up the removal: what
        // stays now goes at the next start.
        self.sweep_secrets(&id, &user.homes).await;
        let at = stamp(self.clock.now());
        let (connection, project_id, was_default) = (
            id.clone(),
            project.id.clone(),
            project.default_connection_id.as_ref() == Some(&id),
        );
        let others: Vec<(String, ConnectionId)> = {
            let mut named: Vec<_> = self
                .connections
                .all()
                .iter()
                .filter(|other| other.seed.project_id == project.id && *other.id() != id)
                .map(|other| (other.name(), other.id().clone()))
                .collect();
            named.sort();
            named
        };
        let stored = self
            .store
            .call(move |db| {
                db.transaction(|db| {
                    db.mark_connection_removed(&connection, &at)?;
                    if was_default {
                        db.replace_default_connection(
                            &project_id,
                            others.first().map(|(_, other)| other).as_ref().copied(),
                        )?;
                    }
                    Ok(())
                })
            })
            .await;
        if let Err(error) = stored {
            self.undo_secrets(undo).await;
            return Err(store_error(error));
        }
        self.setup.mark_removed(&id);
        self.remove_runtime(&id).await;
        if deletes_file {
            self.delete_sample_file().await;
        }
        self.record_connection(request_id, &rt, Outcome::ConnectionRemoved)
            .await;
        self.hub
            .broadcast(ServiceEvent::ConnectionRemoved {
                connection_id: id.clone(),
            })
            .await;
        if was_default {
            self.republish_project(&project.id).await;
        }
        Ok(SetupResponse::RemoveConnection { connection_id: id })
    }
}
