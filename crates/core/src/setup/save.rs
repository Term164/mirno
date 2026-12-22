//! Loading, saving and removing connections, and creating projects.

use crate::{
    ConnectionSeed, Service,
    config::{LoweringPrompt, RemovalPrompt},
    runtime::{ConnRuntime, UserMeta},
    service::{config_fingerprint, record_for},
    setup::{
        secrets::resolve_secrets,
        validate::{
            Rules, endpoint_changed, require_pinned_host_key, to_endpoint, transport_problem,
            validate_draft,
        },
    },
    util::{Guard, invalid, not_found, stamp, store_error},
};
use mirno_contracts::{
    Actor, ConnectionDraft, ConnectionId, DraftEndpoint, DraftSecrets, DraftServer, DraftTls,
    Environment, ErrorCode, IdentityFinding, Project, ProjectId, RestrictedColumn, SecretState,
    ServiceError, ServiceEvent, SetupLimits, SetupResponse, defaults::Setup,
};
use mirno_store::{SecretHome, SecretKind, UserConnectionRecord};
use std::{sync::Arc, time::Duration};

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

/// Lowering means moving from a class that gets the strictest rules to one that does not.
fn is_lowering(from: Environment, to: Environment) -> bool {
    from.is_production_like() && !to.is_production_like()
}

fn denied(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::PermissionDenied, message)
}

impl Service {
    fn is_user_project(&self, project: &Project) -> bool {
        !project.sample_data && !self.project_order.contains(&project.id)
    }

    async fn project(&self, id: &ProjectId) -> Result<Project, ServiceError> {
        let id = id.clone();
        self.store
            .call(move |db| db.get_project(&id))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("project"))
    }

    pub(crate) async fn load_draft(
        self: &Arc<Self>,
        project_id: Option<ProjectId>,
        connection_id: Option<ConnectionId>,
    ) -> Result<SetupResponse, ServiceError> {
        let projects = self
            .store
            .call(|db| db.list_projects())
            .await
            .map_err(store_error)?;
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
                let secrets = mirno_contracts::SecretStates {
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

    fn ensure_name_free(
        &self,
        project: &ProjectId,
        name: &str,
        own: Option<&ConnectionId>,
    ) -> Result<(), ServiceError> {
        let wanted = name.to_lowercase();
        let taken = self.all_runtimes().iter().any(|rt| {
            rt.seed.project_id == *project
                && Some(rt.id()) != own
                && rt.name().trim().to_lowercase() == wanted
        });
        if taken {
            return Err(ServiceError::new(
                ErrorCode::NameTaken,
                format!(
                    "This project already has a connection called {name}. Choose another name."
                ),
            ));
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one save, in the order the steps must happen"
    )]
    pub(crate) async fn save_draft(
        self: &Arc<Self>,
        request_id: &str,
        draft: ConnectionDraft,
        secrets: DraftSecrets,
        accept_database: Option<String>,
        keep_secrets_for_session_only: bool,
    ) -> Result<SetupResponse, ServiceError> {
        let _serial = self.setup.lock.lock().await;
        let limits = &self.setup.limits;
        let valid = validate_draft(&draft, limits, &self.setup.data_dir)?;
        self.permit_endpoint(&valid)?;
        require_pinned_host_key(&valid)?;
        if let Some(problem) = transport_problem(&valid) {
            return Err(invalid(problem));
        }
        let existing = self.editable_runtime(&valid)?;
        // An edit that does not say what it was made from counts as an old one.
        if let Some(rt) = &existing
            && valid.base_revision != Some(rt.revision())
        {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "This connection was changed after you opened it. Close the form and open it again.",
            ));
        }
        let project = match &existing {
            Some(rt) => {
                if valid
                    .project_id
                    .as_ref()
                    .is_some_and(|p| *p != rt.seed.project_id)
                {
                    return Err(invalid(
                        "A connection stays in its project. Create a new connection to use another project.",
                    ));
                }
                self.project(&rt.seed.project_id).await?
            }
            None => {
                let id = valid
                    .project_id
                    .as_ref()
                    .ok_or_else(|| invalid("Choose a project for this connection."))?;
                self.project(id).await?
            }
        };
        if !self.is_user_project(&project) {
            return Err(denied(
                "A sample project takes no connections of your own. Create a project first.",
            ));
        }
        self.ensure_name_free(&project.id, &valid.name, valid.connection_id.as_ref())?;
        if existing.is_none()
            && self
                .all_runtimes()
                .iter()
                .filter(|rt| rt.user.is_some())
                .count()
                >= limits.connections_max
        {
            return Err(invalid(format!(
                "Mirno holds at most {} connections of your own. Remove one first.",
                limits.connections_max
            )));
        }
        let plan = resolve_secrets(
            existing.as_deref(),
            &valid,
            &secrets,
            keep_secrets_for_session_only,
            limits.entry_max_chars,
        )?;
        self.require_storage_for(&plan).await?;
        let mut plan = plan;

        if let Some(rt) = &existing
            && is_lowering(rt.seed.environment, valid.environment)
        {
            let prompt = LoweringPrompt {
                project_name: project.name.clone(),
                connection_name: rt.name(),
                from: rt.seed.environment,
                to: valid.environment,
            };
            if !self
                .confirm(self.confirmation.confirm_lowering(prompt))
                .await
            {
                return Err(denied(
                    "The change was not confirmed, so the connection keeps its protection. Nothing was changed.",
                ));
            }
        }

        let id = valid
            .connection_id
            .clone()
            .unwrap_or_else(ConnectionId::generate);
        if self.setup.sample_ids.contains(&id) {
            return Err(denied(
                "That connection comes with Mirno and cannot be edited.",
            ));
        }
        let old_epoch = existing
            .as_ref()
            .and_then(|rt| rt.user.as_ref())
            .map_or(0, |u| u.epoch);
        let known_identity = existing
            .as_ref()
            .and_then(|rt| rt.expected_identity.guard().clone());
        let had_identity = known_identity.is_some();
        // The database Mirno learned stays the expected one unless the connection now points at
        // another server. A database the person accepted becomes the expected one, and only that
        // one: the token names what the report showed, not whatever answers at save time.
        let new_endpoint = existing
            .as_ref()
            .and_then(|rt| rt.user.as_ref())
            .is_none_or(|user| endpoint_changed(&user.endpoint, &valid.endpoint));
        let keep_identity = existing.is_some() && !new_endpoint;
        let replaces_identity = accept_database
            .as_ref()
            .is_some_and(|token| known_identity.as_ref() != Some(token));
        let reloaded = self.reload_unloaded(&id, &mut plan).await;
        let epoch = old_epoch + u32::from(plan.changed() || (replaces_identity && had_identity));

        let seed = ConnectionSeed {
            connection_id: id.clone(),
            project_id: project.id.clone(),
            name: valid.name.clone(),
            environment: valid.environment,
            dialect: valid.dialect(),
            endpoint: to_endpoint(&valid.endpoint),
            credentials: plan.credentials(),
            endpoint_label: valid.label(),
            database: valid.database(),
            schema: valid.schema(),
            snapshot_at: None,
            restricted_columns: valid.restricted.clone(),
        };
        let record = record_for(
            &seed,
            &format!("{}|cred:{epoch}", config_fingerprint(&seed)),
        );
        let user_record = UserConnectionRecord {
            id: id.clone(),
            endpoint: valid.endpoint.clone(),
            epoch,
            password: plan.password.home,
            ssh_passphrase: plan.ssh_passphrase.home,
        };
        let set_default = existing.is_none() && project.default_connection_id.is_none();

        let undo = self.write_secrets(&id, &plan).await?;
        let (project_for_tx, id_for_tx) = (project.id.clone(), id.clone());
        let accepted = accept_database.clone();
        let stored = self
            .store
            .call(move |db| {
                db.transaction(|db| {
                    let mut upsert = db.upsert_connection_keeping(&record, keep_identity)?;
                    if let Some(token) = &accepted {
                        db.set_identity(&id_for_tx, token)?;
                        upsert.record.identity_fingerprint = Some(token.clone());
                    }
                    db.put_user_connection(&user_record)?;
                    if set_default {
                        db.replace_default_connection(&project_for_tx, Some(&id_for_tx))?;
                    }
                    Ok(upsert)
                })
            })
            .await;
        let upsert = match stored {
            Ok(upsert) => upsert,
            Err(error) => {
                self.undo_secrets(undo).await;
                return Err(store_error(error));
            }
        };
        self.delete_superseded(&id, &plan).await;

        let meta = UserMeta {
            endpoint: valid.endpoint.clone(),
            epoch,
            secrets: plan.states(),
            password_home: plan.password.home,
            ssh_passphrase_home: plan.ssh_passphrase.home,
        };
        let (rt, revision_changed) = match (existing, upsert.revision_bumped) {
            (Some(rt), false) if !reloaded => {
                rt.rename(&valid.name);
                if let Some(token) = &accept_database {
                    *rt.expected_identity.guard() = Some(token.clone());
                }
                (rt, false)
            }
            (_, bumped) => {
                let rt = Arc::new(
                    ConnRuntime::new(
                        seed,
                        upsert.record,
                        self.limits.concurrent_queries_per_target,
                    )
                    .with_user(meta),
                );
                self.install_runtime(Arc::clone(&rt)).await;
                (rt, bumped)
            }
        };
        let outcome = match (valid.connection_id.is_some(), revision_changed) {
            (false, _) => "created",
            (true, true) => "changed",
            (true, false) => "renamed",
        };
        let event = self.audit_event(
            "connection",
            &Actor::Person,
            Some(&rt),
            request_id,
            "person",
            0,
            None,
            outcome,
        );
        self.audit(event).await;
        self.publish_connection(&rt).await;
        if set_default {
            self.publish_project(&project.id).await;
        }
        Ok(SetupResponse::SaveDraft {
            connection: rt.view(),
            secrets: plan.states(),
            revision_changed,
            identity: if accept_database.is_some() || (keep_identity && had_identity) {
                IdentityFinding::Same
            } else {
                IdentityFinding::WillBeLearned
            },
        })
    }

    /// Waits for a native confirmation, for as long as an access request may wait.
    async fn confirm(&self, answer: impl std::future::Future<Output = bool>) -> bool {
        let wait = Duration::from_secs(self.grants.access_request_timeout_seconds);
        tokio::time::timeout(wait, answer).await.unwrap_or(false)
    }

    pub(crate) async fn remove_connection(
        self: &Arc<Self>,
        request_id: &str,
        id: ConnectionId,
    ) -> Result<SetupResponse, ServiceError> {
        let _serial = self.setup.lock.lock().await;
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
        };
        if !self
            .confirm(self.confirmation.confirm_removal(prompt))
            .await
        {
            return Err(denied(
                "The removal was not confirmed. Nothing was removed.",
            ));
        }
        // Stored secrets go first, and come back if anything after them fails.
        let kinds: Vec<SecretKind> = [
            (user.password_home, SecretKind::Password),
            (user.ssh_passphrase_home, SecretKind::SshPassphrase),
        ]
        .into_iter()
        .filter_map(|(home, kind)| (home == SecretHome::Keychain).then_some(kind))
        .collect();
        let undo = self.take_secrets(&id, &kinds).await?;
        let at = stamp(self.clock.now());
        let (connection, project_id, was_default) = (
            id.clone(),
            project.id.clone(),
            project.default_connection_id.as_ref() == Some(&id),
        );
        let others: Vec<(String, ConnectionId)> = {
            let mut named: Vec<_> = self
                .all_runtimes()
                .iter()
                .filter(|other| other.seed.project_id == project.id && *other.id() != id)
                .map(|other| (other.name(), other.id().clone()))
                .collect();
            named.sort();
            named
        };
        let stored_at = at.clone();
        let stored = self
            .store
            .call(move |db| {
                db.transaction(|db| {
                    db.mark_connection_removed(&connection, &stored_at)?;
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
        self.remove_runtime(&id, &at).await?;
        let event = self.audit_event(
            "connection",
            &Actor::Person,
            Some(&rt),
            request_id,
            "person",
            0,
            None,
            "removed",
        );
        self.audit(event).await;
        self.hub
            .broadcast(ServiceEvent::ConnectionRemoved {
                connection_id: id.clone(),
            })
            .await;
        if was_default {
            self.publish_project(&project.id).await;
        }
        Ok(SetupResponse::RemoveConnection { connection_id: id })
    }

    pub(crate) async fn publish_project(&self, id: &ProjectId) {
        if let Ok(project) = self.project(id).await {
            self.hub.broadcast(ServiceEvent::Project { project }).await;
        }
    }

    async fn project_name(&self, name: &str) -> Result<String, ServiceError> {
        let rules = Rules {
            limits: &self.setup.limits,
        };
        rules.name(
            "project name",
            name,
            self.setup.limits.project_name_max_chars,
        )
    }

    pub(crate) async fn create_project(
        self: &Arc<Self>,
        name: String,
    ) -> Result<SetupResponse, ServiceError> {
        let _serial = self.setup.lock.lock().await;
        let name = self.project_name(&name).await?;
        let projects = self
            .store
            .call(|db| db.list_projects())
            .await
            .map_err(store_error)?;
        if projects.len() >= self.setup.limits.projects_max {
            return Err(invalid(format!(
                "Mirno holds at most {} projects. Remove one first.",
                self.setup.limits.projects_max
            )));
        }
        ensure_project_name_free(&projects, &name, None)?;
        let project = Project {
            id: ProjectId::generate(),
            name,
            default_connection_id: None,
            sample_data: false,
        };
        let stored = project.clone();
        self.store
            .call(move |db| db.upsert_project(&stored))
            .await
            .map_err(store_error)?;
        self.hub
            .broadcast(ServiceEvent::Project {
                project: project.clone(),
            })
            .await;
        Ok(SetupResponse::CreateProject { project })
    }

    pub(crate) async fn rename_project(
        self: &Arc<Self>,
        id: ProjectId,
        name: String,
    ) -> Result<SetupResponse, ServiceError> {
        let _serial = self.setup.lock.lock().await;
        let name = self.project_name(&name).await?;
        let current = self.project(&id).await?;
        if !self.is_user_project(&current) {
            return Err(denied("A sample project keeps its name."));
        }
        let projects = self
            .store
            .call(|db| db.list_projects())
            .await
            .map_err(store_error)?;
        ensure_project_name_free(&projects, &name, Some(&id))?;
        let (target, new_name) = (id.clone(), name);
        let project = self
            .store
            .call(move |db| db.rename_project(&target, &new_name))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("project"))?;
        self.hub
            .broadcast(ServiceEvent::Project {
                project: project.clone(),
            })
            .await;
        Ok(SetupResponse::RenameProject { project })
    }
}

fn ensure_project_name_free(
    projects: &[Project],
    name: &str,
    own: Option<&ProjectId>,
) -> Result<(), ServiceError> {
    let wanted = name.to_lowercase();
    let taken = projects
        .iter()
        .any(|p| Some(&p.id) != own && p.name.trim().to_lowercase() == wanted);
    if taken {
        return Err(ServiceError::new(
            ErrorCode::NameTaken,
            format!("A project called {name} already exists. Choose another name."),
        ));
    }
    Ok(())
}
