//! Several databases of one server: adding the ones a person picked, and passing a new address or
//! login on to the others.
//!
//! Each database stays a connection of its own, with its own history, access and revision, so
//! nothing that is allowed on one is allowed on another. They share only a name to be listed under.

use super::{accounts::is_made_here, save::SaveDraft, validate::validate_draft};
use crate::{
    Service,
    runtime::ConnRuntime,
    state::Serial,
    util::{Guard, invalid, store_error},
};
use mirno_contracts::{
    AgentReads, Connection, ConnectionDraft, ConnectionId, DatabaseSource, DraftEndpoint,
    DraftSecrets, DraftServer, NotAdded, ProjectId, RestrictedColumn, SameServer, SecretChange,
    SecretText, ServerId, ServiceError, SetupResponse, SharedServer,
};
use mirno_drivers::{DATABASES_MAX, Secret};
use mirno_store::SecretHome;
use std::{collections::HashSet, sync::Arc};

const POSTGRES_ONLY: &str = "Databases can be picked from a list only on PostgreSQL.";

/// What every picked database is saved with.
struct Common {
    draft: ConnectionDraft,
    secrets: DraftSecrets,
    session_only: bool,
    server: SharedServer,
    /// A stored connection that comes under the server together with the picked ones.
    joins: Option<Arc<ConnRuntime>>,
}

/// The address and login of a connection before it was saved, and what was typed for it.
pub(super) struct SharedLogin {
    id: ConnectionId,
    server: SharedServer,
    login: DraftServer,
    secrets: DraftSecrets,
    session_only: bool,
}

fn postgres(endpoint: &DraftEndpoint) -> Option<&DraftServer> {
    match endpoint {
        DraftEndpoint::Postgres { server } => Some(server),
        _ => None,
    }
}

/// Whether two connections sign in to one server in the same way, so they see the same databases.
pub(crate) fn same_login(one: &ConnRuntime, other: &ConnRuntime) -> bool {
    one.user
        .as_ref()
        .is_some_and(|user| has_login_of(other, &user.endpoint))
}

/// Whether a form signs in to the server in the way the connection is stored with.
pub(super) fn has_login_of(rt: &ConnRuntime, endpoint: &DraftEndpoint) -> bool {
    let stored = rt.user.as_ref().and_then(|user| postgres(&user.endpoint));
    match (stored, postgres(endpoint)) {
        (Some(stored), Some(typed)) => login_of(stored) == login_of(typed),
        _ => false,
    }
}

/// What the databases of one server have in common.
fn login_of(server: &DraftServer) -> DraftServer {
    DraftServer {
        database: String::new(),
        schema: None,
        change_user: None,
        ..server.clone()
    }
}

fn is_typed(change: &SecretChange) -> bool {
    !matches!(change, SecretChange::Keep)
}

fn again(secret: Option<&Secret>) -> SecretChange {
    secret.map_or(SecretChange::Keep, |secret| SecretChange::Set {
        value: SecretText::new(secret.expose()),
    })
}

fn for_database(draft: &ConnectionDraft, database: &str, name: String) -> ConnectionDraft {
    let mut draft = draft.clone();
    draft.name = name;
    if let DraftEndpoint::Postgres { server } = &mut draft.endpoint {
        database.clone_into(&mut server.database);
    }
    draft
}

/// The name of the database, or one with the server in it when a connection has that already.
fn free_name(database: &str, server: &str, taken: &HashSet<String>, most: usize) -> String {
    let clip = |text: String, most: usize| -> String {
        let clipped: String = text.chars().take(most).collect();
        clipped.trim().to_owned()
    };
    let is_free = |name: &String| !taken.contains(&name.to_lowercase());
    let plain = clip(database.to_owned(), most);
    if is_free(&plain) {
        return plain;
    }
    let longer = clip(format!("{database} on {server}"), most);
    if is_free(&longer) {
        return longer;
    }
    (2..)
        .map(|number| {
            let ending = format!(" {number}");
            clip(longer.clone(), most.saturating_sub(ending.len())) + &ending
        })
        .find(is_free)
        .unwrap_or(longer)
}

impl Service {
    /// The other connections under a server, by name.
    pub(super) fn siblings(&self, server: &ServerId, own: &ConnectionId) -> Vec<Arc<ConnRuntime>> {
        let mut found: Vec<_> = self
            .connections
            .all()
            .into_iter()
            .filter(|rt| rt.id() != own && rt.server().is_some_and(|shared| shared.id == *server))
            .collect();
        found.sort_by_key(|rt| rt.name());
        found
    }

    fn names_in(&self, project: Option<&ProjectId>) -> HashSet<String> {
        self.connections
            .all()
            .iter()
            .filter(|rt| Some(&rt.seed.project_id) == project)
            .map(|rt| rt.name().trim().to_lowercase())
            .collect()
    }

    /// The server and login of a stored connection, for more of its databases.
    fn stored_source(&self, id: &ConnectionId) -> Result<Common, ServiceError> {
        let rt = self.runtime(id)?;
        let Some(user) = &rt.user else {
            return Err(super::denied(
                "This connection comes with Mirno and cannot be edited.",
            ));
        };
        let Some(server) = postgres(&user.endpoint) else {
            return Err(invalid(POSTGRES_ONLY));
        };
        if is_made_here(&server.user, &self.setup.limits) {
            return Err(invalid(
                "Mirno made the account of this connection for one database. Add a new connection with your own login to pick others.",
            ));
        }
        if let Some(error) = rt.missing_secret() {
            return Err(error);
        }
        let shared = rt.server();
        let joins = shared.is_none().then(|| Arc::clone(&rt));
        let session_only =
            [user.homes.password, user.homes.ssh_passphrase].contains(&SecretHome::Session);
        Ok(Common {
            draft: ConnectionDraft {
                connection_id: None,
                project_id: Some(rt.seed.project_id.clone()),
                base_revision: None,
                name: rt.name(),
                environment: rt.seed.environment,
                endpoint: DraftEndpoint::Postgres {
                    // The account for changes was given its rights in one database.
                    server: DraftServer {
                        change_user: None,
                        ..server.clone()
                    },
                },
                agent_reads: match rt.seed.agent_reads {
                    AgentReads::WithoutAsking => AgentReads::Ask,
                    other => other,
                },
                restricted_columns: rt
                    .seed
                    .restricted_columns
                    .iter()
                    .map(|(table, column)| RestrictedColumn {
                        table: table.clone(),
                        column: column.clone(),
                    })
                    .collect(),
                follows_replaced: user.follows_replaced,
            },
            secrets: DraftSecrets {
                password: again(rt.seed.credentials.password.as_ref()),
                change_password: SecretChange::Keep,
                ssh_passphrase: again(rt.seed.credentials.ssh_passphrase.as_ref()),
            },
            session_only,
            server: shared.unwrap_or_else(|| SharedServer {
                id: ServerId::generate(),
                name: server.host.clone(),
            }),
            joins,
        })
    }

    fn typed_source(
        draft: ConnectionDraft,
        secrets: DraftSecrets,
        session_only: bool,
    ) -> Result<Common, ServiceError> {
        if draft.connection_id.is_some() {
            return Err(invalid("This connection is stored already."));
        }
        if postgres(&draft.endpoint).is_none() {
            return Err(invalid(POSTGRES_ONLY));
        }
        if draft.agent_reads == AgentReads::WithoutAsking {
            return Err(invalid(
                "Agents can read without asking only on one database at a time. Choose it with Edit connection.",
            ));
        }
        Ok(Common {
            server: SharedServer {
                id: ServerId::generate(),
                name: draft.name.trim().to_owned(),
            },
            draft,
            secrets,
            session_only,
            joins: None,
        })
    }

    pub(super) async fn add_databases(
        self: &Arc<Self>,
        request_id: &str,
        source: DatabaseSource,
        databases: Vec<String>,
        listed: Vec<String>,
    ) -> Result<SetupResponse, ServiceError> {
        if listed.len() > DATABASES_MAX {
            return Err(invalid("The list of databases is too long."));
        }
        let serial = self.setup.serial().await;
        let common = match source {
            DatabaseSource::New {
                draft,
                secrets,
                keep_secrets_for_session_only,
            } => Self::typed_source(draft, secrets, keep_secrets_for_session_only)?,
            DatabaseSource::Existing { connection_id } => self.stored_source(&connection_id)?,
        };
        let drafts = self.drafts_for(&common, &databases)?;
        let mut added: Vec<Connection> = Vec::new();
        for (database, draft) in drafts {
            let save = SaveDraft {
                draft,
                secrets: common.secrets.clone(),
                accept_database: None,
                keep_secrets_for_session_only: common.session_only,
                create_accounts: false,
                server: Some(common.server.clone()),
            };
            let saved = match self.save_draft_in(&serial, request_id, save).await {
                Ok(saved) => saved,
                Err(error) if added.is_empty() => return Err(error),
                Err(error) => {
                    return Ok(SetupResponse::AddDatabases {
                        added,
                        failed: Some(NotAdded { database, error }),
                    });
                }
            };
            if added.is_empty()
                && let Some(rt) = &common.joins
            {
                self.join(rt, &common.server).await?;
            }
            if added.is_empty() && !listed.is_empty() {
                self.saw_databases(&saved.rt, &listed).await?;
            }
            added.push(saved.rt.view());
        }
        Ok(SetupResponse::AddDatabases {
            added,
            failed: None,
        })
    }

    /// One draft for each picked database. Everything that can be refused beforehand is refused
    /// here, so that a wrong name does not leave half of them behind.
    fn drafts_for(
        &self,
        common: &Common,
        databases: &[String],
    ) -> Result<Vec<(String, ConnectionDraft)>, ServiceError> {
        let limits = &self.setup.limits;
        let mut here: HashSet<String> = self
            .connections
            .all()
            .iter()
            .filter(|rt| {
                common.joins.as_ref().is_some_and(|own| own.id() == rt.id())
                    || rt
                        .server()
                        .is_some_and(|shared| shared.id == common.server.id)
            })
            .map(|rt| rt.seed.database.clone())
            .collect();
        let mut names = self.names_in(common.draft.project_id.as_ref());
        let mut drafts = Vec::new();
        for database in databases {
            // The name of the server is checked here with everything else that was typed.
            let typed = for_database(&common.draft, database, common.draft.name.clone());
            let database = validate_draft(&typed, limits, &self.setup.data_dir)?.database();
            if !here.insert(database.clone()) {
                return Err(invalid(format!("{database} was added already.")));
            }
            let name = free_name(
                &database,
                &common.server.name,
                &names,
                limits.name_max_chars,
            );
            names.insert(name.to_lowercase());
            let draft = for_database(&common.draft, &database, name);
            drafts.push((database, draft));
        }
        if drafts.is_empty() {
            return Err(invalid("Choose at least one database."));
        }
        self.ensure_room(drafts.len())?;
        Ok(drafts)
    }

    async fn join(&self, rt: &ConnRuntime, server: &SharedServer) -> Result<(), ServiceError> {
        let Some(user) = &rt.user else {
            return Ok(());
        };
        let (id, stored) = (rt.id().clone(), server.clone());
        self.store
            .call(move |db| db.set_shared_server(&id, &stored))
            .await
            .map_err(store_error)?;
        *user.server.guard() = Some(server.clone());
        self.publish_connection(rt).await;
        Ok(())
    }

    /// What a save may have to pass on. `None` for a connection without others beside it. Accounts
    /// that Mirno makes belong to one database, so a save that makes them passes nothing on.
    pub(super) fn shared_before(&self, save: &SaveDraft) -> Option<SharedLogin> {
        if save.create_accounts {
            return None;
        }
        let rt = self.runtime(save.draft.connection_id.as_ref()?).ok()?;
        Some(SharedLogin {
            id: rt.id().clone(),
            server: rt.server()?,
            login: login_of(postgres(&rt.user.as_ref()?.endpoint)?),
            secrets: save.secrets.clone(),
            session_only: save.keep_secrets_for_session_only,
        })
    }

    /// Gives the new address and login to the databases that had the same ones before.
    pub(super) async fn pass_on(
        self: &Arc<Self>,
        serial: &Serial<'_>,
        request_id: &str,
        before: SharedLogin,
        saved: &ConnRuntime,
    ) -> Option<SameServer> {
        let now = postgres(&saved.user.as_ref()?.endpoint)?.clone();
        let is_same = login_of(&now) == before.login
            && !is_typed(&before.secrets.password)
            && !is_typed(&before.secrets.ssh_passphrase);
        if is_same {
            return None;
        }
        let mut same_server = SameServer::default();
        for rt in self.siblings(&before.server.id, &before.id) {
            let Some(own) = rt.user.as_ref().and_then(|user| postgres(&user.endpoint)) else {
                continue;
            };
            if login_of(own) != before.login {
                continue;
            }
            let save = SaveDraft {
                draft: ConnectionDraft {
                    connection_id: Some(rt.id().clone()),
                    project_id: Some(rt.seed.project_id.clone()),
                    base_revision: Some(rt.revision()),
                    name: rt.name(),
                    environment: rt.seed.environment,
                    endpoint: DraftEndpoint::Postgres {
                        server: DraftServer {
                            database: own.database.clone(),
                            schema: own.schema.clone(),
                            change_user: own.change_user.clone(),
                            ..now.clone()
                        },
                    },
                    agent_reads: rt.seed.agent_reads,
                    restricted_columns: rt
                        .seed
                        .restricted_columns
                        .iter()
                        .map(|(table, column)| RestrictedColumn {
                            table: table.clone(),
                            column: column.clone(),
                        })
                        .collect(),
                    follows_replaced: rt.user.as_ref().is_some_and(|user| user.follows_replaced),
                },
                secrets: DraftSecrets {
                    change_password: SecretChange::Keep,
                    ..before.secrets.clone()
                },
                accept_database: None,
                keep_secrets_for_session_only: before.session_only,
                create_accounts: false,
                server: None,
            };
            let name = rt.name();
            match self.save_draft_in(serial, request_id, save).await {
                Ok(_) => same_server.changed.push(name),
                Err(_) => same_server.failed.push(name),
            }
        }
        (same_server != SameServer::default()).then_some(same_server)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_name_gets_the_server_and_then_a_number() {
        let mut taken = HashSet::new();
        let mut next = |most| {
            let name = free_name("Shop", "db.test", &taken, most);
            taken.insert(name.to_lowercase());
            name
        };
        assert_eq!(next(80), "Shop");
        assert_eq!(next(80), "Shop on db.test");
        assert_eq!(next(80), "Shop on db.test 2");
        assert_eq!(next(80), "Shop on db.test 3");
        // A number still fits where the name has to be cut.
        assert_eq!(next(9), "Shop on d");
        assert_eq!(next(9), "Shop on 2");
    }
}
