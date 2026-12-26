//! Saving a connection.

use super::{
    denied,
    secrets::{SecretPlan, resolve_secrets, states_view},
    validate::{
        ValidDraft, endpoint_changed, require_pinned_host_key, to_endpoint, transport_problem,
        validate_draft,
    },
};
use crate::{
    ConnectionSeed, Question, Service,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    config::{LoweringPrompt, ReadingPrompt},
    restricted::RestrictedColumns,
    runtime::{ConnRuntime, UserMeta},
    service::{record_for, user_fingerprint},
    state::Serial,
    util::{Guard, invalid, store_error},
};
use mirno_contracts::{
    Actor, AgentReads, ConnectionDraft, ConnectionId, DraftEndpoint, DraftSecrets, Environment,
    ErrorCode, IdentityFinding, Project, ProjectId, SecretStates, ServiceError, SetupResponse,
};
use mirno_policy::EnvironmentRules;
use mirno_store::{ConnectionUpsert, UserConnectionRecord};
use std::{sync::Arc, time::Duration};

/// Lowering means moving from a class that gets the strictest rules to one that does not.
fn is_lowering(from: Environment, to: Environment) -> bool {
    EnvironmentRules::of(from).production_like && !EnvironmentRules::of(to).production_like
}

/// What a save does to the database Mirno expects at the address.
///
/// The one it learned stays the expected one unless the connection now points at another server. A
/// database the person accepted becomes the expected one, and only that one: the token names what
/// the report showed, not whatever answers at save time.
struct IdentityChange {
    accepted: Option<String>,
    was_known: bool,
    is_kept: bool,
    /// Another database takes the place of one that was known.
    is_replaced: bool,
}

impl IdentityChange {
    fn new(
        existing: Option<&ConnRuntime>,
        endpoint: &DraftEndpoint,
        accepted: Option<&str>,
    ) -> Self {
        let known = existing.and_then(|rt| rt.expected_identity.guard().clone());
        let same_place = existing
            .and_then(|rt| rt.user.as_ref())
            .is_some_and(|user| !endpoint_changed(&user.endpoint, endpoint));
        Self {
            accepted: accepted.map(str::to_owned),
            was_known: known.is_some(),
            is_kept: same_place,
            is_replaced: known.is_some() && accepted.is_some_and(|a| known.as_deref() != Some(a)),
        }
    }

    fn finding(&self) -> IdentityFinding {
        if self.accepted.is_some() || (self.is_kept && self.was_known) {
            IdentityFinding::Same
        } else {
            IdentityFinding::WillBeLearned
        }
    }
}

/// Whether a save lets agents read something without a question that they could not read so before.
fn opens_reading(
    existing: Option<&ConnRuntime>,
    valid: &ValidDraft,
    identity: &IdentityChange,
) -> bool {
    if valid.agent_reads != AgentReads::WithoutAsking {
        return false;
    }
    let Some(rt) = existing else {
        return true;
    };
    let hidden = RestrictedColumns::new(&valid.restricted);
    let shows_more = rt
        .restricted
        .entries()
        .iter()
        .any(|(table, column)| !hidden.contains(table, column));
    !rt.reads_without_asking() || !identity.is_kept || identity.is_replaced || shows_more
}

fn seed_from(
    valid: &ValidDraft,
    id: &ConnectionId,
    project: &ProjectId,
    plan: &SecretPlan,
) -> ConnectionSeed {
    let (credentials, change_login) = plan.logins(&valid.endpoint);
    ConnectionSeed {
        connection_id: id.clone(),
        project_id: project.clone(),
        name: valid.name.clone(),
        environment: valid.environment,
        dialect: valid.dialect(),
        endpoint: to_endpoint(&valid.endpoint),
        credentials,
        change_login,
        endpoint_label: valid.label(),
        database: valid.database(),
        schema: valid.schema(),
        snapshot_at: None,
        restricted_columns: valid.restricted.clone(),
        agent_reads: valid.agent_reads,
    }
}

/// A save as the setup window asks for it.
pub(super) struct SaveDraft {
    pub draft: ConnectionDraft,
    pub secrets: DraftSecrets,
    /// The database a check reported and the person accepted.
    pub accept_database: Option<String>,
    pub keep_secrets_for_session_only: bool,
}

pub(super) struct Saved {
    pub rt: Arc<ConnRuntime>,
    secrets: SecretStates,
    revision_changed: bool,
    identity: IdentityFinding,
}

impl Service {
    pub(super) async fn record_connection(
        &self,
        request_id: &str,
        rt: &ConnRuntime,
        outcome: Outcome,
    ) {
        self.record(Audit {
            kind: AuditKind::Connection,
            actor: &Actor::Person,
            rt: Some(rt),
            request_id,
            allowed_by: AllowedBy::Person,
            elapsed: Duration::ZERO,
            rows: None,
            outcome,
        })
        .await;
    }

    fn ensure_name_free(
        &self,
        project: &ProjectId,
        name: &str,
        own: Option<&ConnectionId>,
    ) -> Result<(), ServiceError> {
        let wanted = name.to_lowercase();
        let taken = self.connections.all().iter().any(|rt| {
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

    /// The connection a save edits, unless it changed since the form was opened. An edit that does
    /// not say what it was made from counts as an old one.
    fn unchanged_runtime(
        &self,
        valid: &ValidDraft,
    ) -> Result<Option<Arc<ConnRuntime>>, ServiceError> {
        let existing = self.editable_runtime(valid)?;
        if let Some(rt) = &existing
            && valid.base_revision != Some(rt.revision())
        {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "This connection was changed after you opened it. Close the form and open it again.",
            ));
        }
        Ok(existing)
    }

    /// The project the connection belongs to, or will.
    async fn home_project(
        &self,
        valid: &ValidDraft,
        existing: Option<&ConnRuntime>,
    ) -> Result<Project, ServiceError> {
        let named = valid.project_id.as_ref();
        let id = match existing.map(|rt| &rt.seed.project_id) {
            Some(own) if named.is_some_and(|p| p != own) => {
                return Err(invalid(
                    "A connection stays in its project. Create a new connection to use another project.",
                ));
            }
            Some(own) => own,
            None => named.ok_or_else(|| invalid("Choose a project for this connection."))?,
        };
        let project = self.project(id).await?;
        if !self.is_user_project(&project) {
            return Err(denied(
                "A sample project takes no connections of your own. Create a project first.",
            ));
        }
        Ok(project)
    }

    fn ensure_room(&self) -> Result<(), ServiceError> {
        let most = self.setup.limits.connections_max;
        let own = self
            .connections
            .all()
            .iter()
            .filter(|rt| rt.user.is_some())
            .count();
        if own >= most {
            return Err(invalid(format!(
                "Mirno holds at most {most} connections of your own. Remove one first."
            )));
        }
        Ok(())
    }

    /// Moving a connection out of the strictest rules needs a yes outside the window.
    async fn confirm_if_lowered(
        &self,
        project: &Project,
        rt: &ConnRuntime,
        to: Environment,
    ) -> Result<(), ServiceError> {
        let from = rt.seed.environment;
        if !is_lowering(from, to) {
            return Ok(());
        }
        let prompt = LoweringPrompt {
            project_name: project.name.clone(),
            connection_name: rt.name(),
            from,
            to,
        };
        if self.confirm(Question::Lowering(prompt)).await {
            Ok(())
        } else {
            Err(denied(
                "The change was not confirmed, so the connection keeps its protection. Nothing was changed.",
            ))
        }
    }

    /// Rows leave the computer without another question after this, so the window alone cannot
    /// decide it.
    async fn confirm_reading(
        &self,
        project: &Project,
        valid: &ValidDraft,
    ) -> Result<(), ServiceError> {
        let prompt = ReadingPrompt {
            project_name: project.name.clone(),
            connection_name: valid.name.clone(),
            endpoint_label: valid.label(),
            database: valid.database(),
            hidden_columns: valid
                .restricted
                .iter()
                .map(|(table, column)| format!("{table}.{column}"))
                .collect(),
        };
        if self.confirm(Question::Reading(prompt)).await {
            Ok(())
        } else {
            Err(denied(
                "Reading without asking was not confirmed. Nothing was saved.",
            ))
        }
    }

    pub(super) async fn save_draft(
        self: &Arc<Self>,
        request_id: &str,
        save: SaveDraft,
    ) -> Result<SetupResponse, ServiceError> {
        let serial = self.setup.serial().await;
        let saved = self.save_draft_in(&serial, request_id, save).await?;
        Ok(SetupResponse::SaveDraft {
            connection: saved.rt.view(),
            secrets: saved.secrets,
            revision_changed: saved.revision_changed,
            identity: saved.identity,
        })
    }

    pub(super) async fn save_draft_in(
        self: &Arc<Self>,
        _alone: &Serial<'_>,
        request_id: &str,
        save: SaveDraft,
    ) -> Result<Saved, ServiceError> {
        let limits = &self.setup.limits;
        let valid = validate_draft(&save.draft, limits, &self.setup.data_dir)?;
        self.permit_endpoint(&valid)?;
        require_pinned_host_key(&valid)?;
        if let Some(problem) = transport_problem(&valid) {
            return Err(invalid(problem));
        }
        let existing = self.unchanged_runtime(&valid)?;
        let project = self.home_project(&valid, existing.as_deref()).await?;
        self.ensure_name_free(&project.id, &valid.name, valid.connection_id.as_ref())?;
        if existing.is_none() {
            self.ensure_room()?;
        }
        let mut plan = resolve_secrets(
            existing.as_deref(),
            &valid,
            &save.secrets,
            save.keep_secrets_for_session_only,
            limits.entry_max_chars,
        )?;
        self.require_storage_for(&plan).await?;
        if let Some(rt) = &existing {
            self.confirm_if_lowered(&project, rt, valid.environment)
                .await?;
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
        let identity = IdentityChange::new(
            existing.as_deref(),
            &valid.endpoint,
            save.accept_database.as_deref(),
        );
        if opens_reading(existing.as_deref(), &valid, &identity) {
            self.confirm_reading(&project, &valid).await?;
        }
        let reloaded = self.reload_unloaded(&id, &mut plan).await;
        let old_epoch = existing
            .as_ref()
            .and_then(|rt| rt.user.as_ref())
            .map_or(0, |u| u.epoch);
        let epoch = old_epoch + u32::from(plan.changed() || identity.is_replaced);
        let seed = seed_from(&valid, &id, &project.id, &plan);
        let set_default = existing.is_none() && project.default_connection_id.is_none();
        let upsert = self
            .store_connection(&seed, &valid, epoch, &plan, &identity, set_default)
            .await?;

        let meta = UserMeta {
            endpoint: valid.endpoint.clone(),
            epoch,
            secrets: plan.states(),
            homes: plan.homes(),
        };
        let outcome = match (valid.connection_id.is_some(), upsert.revision_bumped) {
            (false, _) => Outcome::ConnectionCreated,
            (true, true) => Outcome::ConnectionChanged,
            (true, false) => Outcome::ConnectionRenamed,
        };
        let revision_changed = upsert.revision_bumped;
        let rt = match existing {
            Some(rt) if !revision_changed && !reloaded => {
                rt.rename(&valid.name);
                if let Some(token) = &identity.accepted {
                    *rt.expected_identity.guard() = Some(token.clone());
                }
                rt
            }
            _ => {
                let permits = self.limits.concurrent_queries_per_target;
                let rt = Arc::new(ConnRuntime::new(seed, upsert.record, permits).with_user(meta));
                self.install_runtime(Arc::clone(&rt)).await;
                rt
            }
        };
        self.record_connection(request_id, &rt, outcome).await;
        self.publish_connection(&rt).await;
        if set_default {
            self.republish_project(&project.id).await;
        }
        Ok(Saved {
            rt,
            secrets: states_view(&plan.states()),
            revision_changed,
            identity: identity.finding(),
        })
    }

    /// Writes the secrets and the connection. The secrets go back when the record cannot be saved.
    async fn store_connection(
        &self,
        seed: &ConnectionSeed,
        valid: &ValidDraft,
        epoch: u32,
        plan: &SecretPlan,
        identity: &IdentityChange,
        set_default: bool,
    ) -> Result<ConnectionUpsert, ServiceError> {
        let id = seed.connection_id.clone();
        let record = record_for(seed, &user_fingerprint(seed, epoch));
        let user_record = UserConnectionRecord {
            id: id.clone(),
            endpoint: valid.endpoint.clone(),
            epoch,
            homes: plan.homes(),
        };
        let (keep, accepted) = (identity.is_kept, identity.accepted.clone());
        let undo = self.write_secrets(&id, plan).await?;
        let stored = self
            .store
            .call(move |db| {
                db.transaction(|db| {
                    let mut upsert = db.upsert_connection_keeping(&record, keep)?;
                    if let Some(token) = &accepted {
                        db.set_identity(&record.id, token)?;
                        upsert.record.identity_fingerprint = Some(token.clone());
                    }
                    db.put_user_connection(&user_record)?;
                    if set_default {
                        db.replace_default_connection(&record.project_id, Some(&record.id))?;
                    }
                    Ok(upsert)
                })
            })
            .await;
        match stored {
            Ok(upsert) => {
                self.delete_superseded(&id, plan).await;
                Ok(upsert)
            }
            Err(error) => {
                self.undo_secrets(undo).await;
                Err(store_error(error))
            }
        }
    }
}
