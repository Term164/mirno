//! What the setup window shows when it opens.

use super::denied;
use crate::Service;
use mirno_contracts::{
    ConnectionDraft, ConnectionId, DraftEndpoint, DraftServer, DraftTls, Environment, ProjectId,
    RestrictedColumn, SecretState, SecretStates, ServiceError, SetupLimits, SetupResponse,
    defaults::Setup,
};
use mirno_store::SecretHome;
use std::sync::Arc;

fn limits_view(limits: &Setup) -> SetupLimits {
    SetupLimits {
        name_max_chars: limits.name_max_chars,
        project_name_max_chars: limits.project_name_max_chars,
        host_max_chars: limits.host_max_chars,
        identifier_max_chars: limits.identifier_max_chars,
        user_max_chars: limits.user_max_chars,
        path_max_chars: limits.path_max_chars,
        entry_max_chars: limits.entry_max_chars,
        restricted_columns_max: limits.restricted_columns_max,
    }
}

impl Service {
    pub(crate) async fn load_draft(
        self: &Arc<Self>,
        project_id: Option<ProjectId>,
        connection_id: Option<ConnectionId>,
    ) -> Result<SetupResponse, ServiceError> {
        let projects = self.db(|db| db.list_projects()).await?;
        let secure_storage = self.secure_storage().await;
        let limits = limits_view(&self.setup.limits);
        let (draft, secrets) = match connection_id {
            Some(id) => {
                let rt = self.runtime(&id)?;
                let Some(user) = &rt.user else {
                    return Err(denied(
                        "This connection comes with Mirno and cannot be edited.",
                    ));
                };
                // Read again, so a secret removed or a store locked since start shows as it is now.
                let (_, mut secrets) = self
                    .load_secrets(
                        &id,
                        (user.password_home, user.ssh_passphrase_home),
                        &user.endpoint,
                    )
                    .await;
                // A secret kept for this session is not in the store. The runtime knows it.
                if user.password_home == SecretHome::Session {
                    secrets.password = user.secrets.password;
                }
                if user.ssh_passphrase_home == SecretHome::Session {
                    secrets.ssh_passphrase = user.secrets.ssh_passphrase;
                }
                let draft = ConnectionDraft {
                    connection_id: Some(id),
                    project_id: Some(rt.seed.project_id.clone()),
                    base_revision: Some(rt.revision()),
                    name: rt.name(),
                    environment: rt.seed.environment,
                    endpoint: user.endpoint.clone(),
                    restricted_columns: rt
                        .seed
                        .restricted_columns
                        .iter()
                        .map(|(table, column)| RestrictedColumn {
                            table: table.clone(),
                            column: column.clone(),
                        })
                        .collect(),
                };
                (draft, secrets)
            }
            None => {
                if let Some(id) = &project_id {
                    let project = self.project(id).await?;
                    if !self.is_user_project(&project) {
                        return Err(denied(
                            "A sample project takes no connections of your own. Create a project first.",
                        ));
                    }
                }
                let draft = ConnectionDraft {
                    connection_id: None,
                    project_id,
                    base_revision: None,
                    name: String::new(),
                    environment: Environment::Unclassified,
                    endpoint: DraftEndpoint::Postgres {
                        server: DraftServer {
                            host: String::new(),
                            port: self.setup.limits.default_ports.postgres,
                            database: String::new(),
                            schema: None,
                            user: String::new(),
                            tls: DraftTls::Verify { ca_file: None },
                            ssh: None,
                        },
                    },
                    restricted_columns: Vec::new(),
                };
                let secrets = SecretStates {
                    password: SecretState::NotSet,
                    ssh_passphrase: SecretState::NotSet,
                };
                (draft, secrets)
            }
        };
        Ok(SetupResponse::LoadDraft {
            draft,
            secrets,
            projects,
            limits,
            secure_storage,
        })
    }
}
