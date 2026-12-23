//! Pairing and removing a program.

use super::session::Door;
use crate::{
    PairingPrompt, Service,
    audit::{Audit, AuditKind, Outcome},
    setup::Rules,
    util::{internal, invalid, not_found, stamp, store_error},
};
use mirno_contracts::{
    Actor, ClientId, ClientStart, ErrorCode, PairedClient, Project, ProjectId, Response,
    ServiceError, ServiceEvent,
};
use mirno_link::{Key, KeyDigest, LinkServer, PAIRING_ARGUMENT, Standing};
use mirno_store::ClientRecord;
use std::{sync::Arc, time::Duration};

impl Service {
    /// Lets the programs in that were paired in an earlier run.
    pub(crate) async fn load_clients(self: &Arc<Self>) -> Result<(), ServiceError> {
        let records = self.db(|db| db.list_clients()).await?;
        let link = self.clients.gateway.link().ok();
        if let Some(link) = link {
            let ids: Vec<&str> = records.iter().map(|r| r.id.as_str()).collect();
            link.sweep_key_files(&ids);
        }
        for record in records {
            // Without its key file a program was being removed. It is listed, so the person can
            // finish that, and a copy of the key opens nothing.
            let standing = link
                .filter(|link| link.key_file_path(record.id.as_str()).is_file())
                .map(|link| self.let_in(link, &record));
            self.clients.add(record, standing);
        }
        if let Some(link) = link {
            link.set_complete(true);
        }
        Ok(())
    }

    fn let_in(self: &Arc<Self>, link: &LinkServer, client: &ClientRecord) -> Standing {
        let door = Door {
            service: Arc::downgrade(self),
            client: client.id.clone(),
        };
        link.admit_paired(KeyDigest::stored(client.key_digest.clone()), Arc::new(door))
    }

    pub(crate) fn client_view(&self, client: &ClientRecord) -> PairedClient {
        let gateway = &self.clients.gateway;
        let start = gateway.link().ok().and_then(|link| {
            let ticket = link.key_file_path(client.id.as_str());
            Some(ClientStart {
                program: gateway.tool_server().to_str()?.to_owned(),
                arguments: vec![PAIRING_ARGUMENT.to_owned(), ticket.to_str()?.to_owned()],
            })
        });
        PairedClient {
            id: client.id.clone(),
            project_id: client.project_id.clone(),
            name: client.name.clone(),
            created_at: client.created_at.clone(),
            sessions: u32::try_from(self.clients.sessions_of(&client.id)).unwrap_or(u32::MAX),
            start,
        }
    }

    pub(crate) fn list_clients(&self) -> Response {
        let clients = self.clients.list();
        Response::ListClients {
            clients: clients.iter().map(|c| self.client_view(c)).collect(),
            unavailable: self.clients.gateway.link().err(),
        }
    }

    pub(crate) async fn publish_client(&self, client: &ClientRecord) {
        let client = self.client_view(client);
        self.hub.broadcast(ServiceEvent::Client { client }).await;
    }

    /// The name as it is kept, and the project. Refuses what could not be paired.
    async fn check_pairing(
        &self,
        project: &ProjectId,
        name: &str,
    ) -> Result<(String, Project), ServiceError> {
        let rules = Rules {
            limits: &self.setup.limits,
        };
        let limits = &self.clients.limits;
        let name = rules.name("program name", name, limits.name_max_chars)?;
        let clients = self.clients.list();
        if clients.len() >= limits.clients_max {
            return Err(invalid(format!(
                "Mirno pairs with at most {} programs. Remove one first.",
                limits.clients_max
            )));
        }
        // Dialogs tell programs apart by name.
        let wanted = name.to_lowercase();
        if clients.iter().any(|c| c.name.to_lowercase() == wanted) {
            return Err(ServiceError::new(
                ErrorCode::NameTaken,
                format!("A program called {name} is already paired. Choose another name."),
            ));
        }
        let id = project.clone();
        let project = self
            .db(move |db| db.get_project(&id))
            .await?
            .ok_or_else(|| not_found("project"))?;
        Ok((name, project))
    }

    pub(crate) async fn pair_client(
        self: &Arc<Self>,
        request_id: &str,
        project: ProjectId,
        name: String,
    ) -> Result<PairedClient, ServiceError> {
        let unavailable = |reason| ServiceError::new(ErrorCode::CapabilityDisabled, reason);
        self.clients.gateway.link().map_err(unavailable)?;
        let Ok(_asking) = self.clients.asking.try_lock() else {
            return Err(ServiceError::new(
                ErrorCode::Busy,
                "Answer the open question about pairing first.",
            ));
        };
        let (name, project) = self.check_pairing(&project, &name).await?;
        let prompt = PairingPrompt {
            project_name: project.name.clone(),
            client_name: name.clone(),
        };
        if !self
            .confirm(self.confirmation.confirm_pairing(prompt))
            .await
        {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Pairing was not confirmed. Nothing was paired.",
            ));
        }
        // Runs to its end once it began, so no program is ever let in that the list does not show.
        let service = Arc::clone(self);
        let request_id = request_id.to_owned();
        let kept =
            tokio::spawn(async move { service.keep_client(&request_id, project.id, name).await });
        kept.await.map_err(|error| internal("pairing", &error))?
    }

    async fn keep_client(
        self: &Arc<Self>,
        request_id: &str,
        project_id: ProjectId,
        name: String,
    ) -> Result<PairedClient, ServiceError> {
        let unavailable = |reason| ServiceError::new(ErrorCode::CapabilityDisabled, reason);
        let link = self.clients.gateway.link().map_err(unavailable)?;
        let _serial = self.clients.lock.lock().await;
        self.ensure_open()?;
        let key = Key::generate();
        let client = ClientRecord {
            id: ClientId::generate(),
            project_id,
            name,
            key_digest: key.digest().as_str().to_owned(),
            created_at: stamp(self.clock.now()),
        };
        link.write_key_file(client.id.as_str(), &key)
            .map_err(|error| internal("key file", &error))?;
        let stored = client.clone();
        if let Err(error) = self.db(move |db| db.insert_client(&stored)).await {
            if let Err(error) = link.remove_key_file(client.id.as_str()) {
                tracing::warn!(%error, "a key file is left behind until the next start");
            }
            return Err(error);
        }
        let standing = self.let_in(link, &client);
        self.clients.add(client.clone(), Some(standing));
        self.record_pairing(request_id, &client.id, Outcome::Paired)
            .await;
        self.publish_client(&client).await;
        Ok(self.client_view(&client))
    }

    /// Ends every connection of the program before anything else, so a failure later on never
    /// leaves it with access.
    pub(crate) async fn remove_client(
        &self,
        request_id: &str,
        id: ClientId,
    ) -> Result<(), ServiceError> {
        if let Some(standing) = self.clients.take_standing(&id) {
            standing.end().await;
        }
        let _serial = self.clients.lock.lock().await;
        if self.clients.get(&id).is_none() {
            return Err(not_found("program"));
        }
        // The key goes before the record. If the record then stays, the next start lets nobody in with it.
        if let Ok(link) = self.clients.gateway.link()
            && let Err(error) = link.remove_key_file(id.as_str())
        {
            tracing::warn!(%error, "the key file of a removed program could not be deleted");
        }
        let key = id.clone();
        self.store
            .call_patiently(self.record_patience(), move |db| db.delete_client(&key))
            .await
            .map_err(store_error)?;
        self.clients.forget(&id);
        self.record_pairing(request_id, &id, Outcome::Unpaired)
            .await;
        self.hub
            .broadcast(ServiceEvent::ClientRemoved { client_id: id })
            .await;
        Ok(())
    }

    async fn record_pairing(&self, request_id: &str, client: &ClientId, outcome: Outcome) {
        self.record(Audit {
            kind: AuditKind::Client,
            actor: &Actor::Person,
            rt: None,
            request_id,
            authorization: &format!("person:{client}"),
            elapsed: Duration::ZERO,
            rows: None,
            outcome,
        })
        .await;
    }

    /// Ends every connection of every program. Used when Mirno closes.
    pub(crate) async fn close_clients(&self) {
        if let Ok(link) = self.clients.gateway.link() {
            link.set_complete(false);
        }
        for client in self.clients.list() {
            if let Some(standing) = self.clients.take_standing(&client.id) {
                standing.end().await;
            }
        }
    }
}
