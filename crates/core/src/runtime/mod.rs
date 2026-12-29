//! What Mirno keeps for one connection while it runs.

mod catalog;
mod replaced;
mod server_list;
mod sessions;

pub(crate) use catalog::Lookup;
pub(crate) use replaced::{is_new_copy, may_follow};
pub(crate) use server_list::ServerDatabases;
use sessions::{Held, Pinned};
pub(crate) use sessions::{Lease, Pin};

use crate::{
    ConnectionSeed,
    engine::{EngineRules, Schemas},
    restricted::RestrictedColumns,
    util::{Guard, internal},
};
use mirno_contracts::{
    AgentReads, Capabilities, Capability, Catalog, Connection, ConnectionId, ConnectionStatus,
    DraftEndpoint, ErrorCode, NextAction, SecretState, ServiceError, SharedServer, TableRef,
    Target,
};
use mirno_drivers::{Credentials, Endpoint, Session, SessionRole};
use mirno_policy::EnvironmentRules;
use mirno_store::{ConnectionRecord, EachSecret, SecretHome};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{AcquireError, Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore};

pub(crate) struct RtState {
    pub status: ConnectionStatus,
    pub capabilities: Capabilities,
    pub catalog: Option<Catalog>,
    pub manually_disconnected: bool,
    /// When a new copy took the place of the database, and how often that happened.
    pub replaced_at: Option<String>,
    pub copies: u32,
    /// The server did not list the database when it was asked last.
    pub missing: bool,
    /// Databases of the server that appeared since a person last saw the list.
    pub new_on_server: u32,
}

/// What is known about a connection the person added, beyond its seed.
#[derive(Debug, Clone)]
pub(crate) struct UserMeta {
    /// As the setup window edits it. Holds no secret.
    pub endpoint: DraftEndpoint,
    /// Moves when credentials change or a different database is accepted.
    pub epoch: u32,
    pub secrets: EachSecret<SecretState>,
    pub homes: EachSecret<SecretHome>,
    /// The server it was picked from together with others. A connection can come under one later,
    /// which changes nothing about how it works.
    pub server: Arc<Mutex<Option<SharedServer>>>,
    /// A new copy under the same name on the same server takes the place of the known database.
    pub follows_replaced: bool,
}

pub(crate) struct ConnRuntime {
    /// Shown to people; the only part of a connection that can change without a new runtime.
    name: Mutex<String>,
    /// Set once this runtime has been replaced or removed. Nothing may start on it afterwards.
    retired: AtomicBool,
    pub user: Option<UserMeta>,
    pub seed: ConnectionSeed,
    pub record: ConnectionRecord,
    pub restricted: RestrictedColumns,
    places: Places,
    pub max_idle: usize,
    pub state: Mutex<RtState>,
    pub metadata: AsyncMutex<Option<Box<dyn Session>>>,
    pub idle_agents: Mutex<Vec<Held>>,
    pub consoles: Mutex<HashMap<Pin, Pinned>>,
    pub expected_identity: Mutex<Option<String>>,
}

/// How many statements run on a connection at once. One place is kept for the person, so agents and
/// programs cannot make them wait for all of theirs.
struct Places {
    all: Arc<Semaphore>,
    others: Arc<Semaphore>,
}

/// Held while a statement runs.
pub(crate) struct Place {
    _place: OwnedSemaphorePermit,
    _of_others: Option<OwnedSemaphorePermit>,
}

impl Places {
    fn new(places: usize) -> Self {
        let places = places.max(1);
        Self {
            all: Arc::new(Semaphore::new(places)),
            others: Arc::new(Semaphore::new((places - 1).max(1))),
        }
    }

    async fn take(&self, role: SessionRole) -> Result<Place, AcquireError> {
        let of_others = match role {
            SessionRole::AgentReader => Some(Arc::clone(&self.others).acquire_owned().await?),
            _ => None,
        };
        Ok(Place {
            _place: Arc::clone(&self.all).acquire_owned().await?,
            _of_others: of_others,
        })
    }
}

fn not_connected() -> Capabilities {
    let off = || Capability::disabled("Connect to the database first.");
    Capabilities {
        introspection: off(),
        cancellation: off(),
        safe_reads: off(),
        explain: off(),
        transactional_writes: off(),
        recovery: off(),
    }
}

impl ConnRuntime {
    /// Waits until a statement in this role may run.
    pub(crate) async fn place(&self, role: SessionRole) -> Result<Place, ServiceError> {
        self.places
            .take(role)
            .await
            .map_err(|error| internal("place", &error))
    }

    pub(crate) fn new(seed: ConnectionSeed, record: ConnectionRecord, permits: usize) -> Self {
        let restricted = RestrictedColumns::new(&seed.restricted_columns);
        let expected = record.identity_fingerprint.clone();
        Self {
            name: Mutex::new(seed.name.clone()),
            retired: AtomicBool::new(false),
            user: None,
            seed,
            record,
            restricted,
            places: Places::new(permits),
            max_idle: permits.max(1),
            state: Mutex::new(RtState {
                status: ConnectionStatus::Disconnected,
                capabilities: not_connected(),
                catalog: None,
                manually_disconnected: false,
                replaced_at: None,
                copies: 0,
                missing: false,
                new_on_server: 0,
            }),
            metadata: AsyncMutex::new(None),
            idle_agents: Mutex::new(Vec::new()),
            consoles: Mutex::new(HashMap::new()),
            expected_identity: Mutex::new(expected),
        }
    }

    pub(crate) fn with_user(mut self, meta: UserMeta) -> Self {
        self.user = Some(meta);
        self
    }

    pub(crate) fn id(&self) -> &ConnectionId {
        &self.seed.connection_id
    }

    pub(crate) fn name(&self) -> String {
        self.name.guard().clone()
    }

    pub(crate) fn rename(&self, name: &str) {
        *self.name.guard() = name.to_owned();
    }

    pub(crate) fn server(&self) -> Option<SharedServer> {
        self.user.as_ref()?.server.guard().clone()
    }

    /// Ends this runtime's right to start work. Call it under the map lock, then stop what runs.
    pub(crate) fn retire(&self) {
        self.retired.store(true, Ordering::SeqCst);
    }

    pub(crate) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::SeqCst)
    }

    /// The error for work that reached a runtime after it was replaced or removed.
    pub(crate) fn retired_error(&self) -> ServiceError {
        ServiceError::new(
            ErrorCode::TargetChanged,
            format!(
                "{} was reconfigured before the query could start.",
                self.name()
            ),
        )
        .with_action(NextAction::CopyToCurrentRevision)
    }

    pub(crate) fn revision(&self) -> u32 {
        self.record.revision
    }

    /// The schema unqualified names resolve to.
    pub(crate) fn default_schema(&self) -> String {
        self.engine()
            .default_schema(self.seed.schema.as_deref(), &self.seed.database)
    }

    /// What differs on the engine behind this connection.
    pub(crate) fn engine(&self) -> EngineRules {
        EngineRules::of(self.seed.dialect)
    }

    /// Whether two names are the same to the database.
    pub(crate) fn same_name(&self, a: &str, b: &str) -> bool {
        self.engine().same_name(a, b)
    }

    /// The table that a name an agent wrote means: without a schema it is one of the default schema.
    /// A name that is not known stays as it is.
    pub(crate) fn known_as(&self, named: &TableRef, tables: &[TableRef]) -> TableRef {
        let schema = if named.schema.is_empty() {
            self.default_schema()
        } else {
            named.schema.clone()
        };
        tables
            .iter()
            .find(|t| self.same_name(&t.schema, &schema) && self.same_name(&t.name, &named.name))
            .cloned()
            .unwrap_or_else(|| TableRef {
                schema,
                name: named.name.clone(),
            })
    }

    pub(crate) fn target(&self) -> Target {
        Target {
            project_id: self.seed.project_id.clone(),
            connection_id: self.seed.connection_id.clone(),
            revision: self.record.revision,
            database: self.seed.database.clone(),
            schema: Some(self.default_schema()),
        }
    }

    pub(crate) fn rules(&self) -> EnvironmentRules {
        EnvironmentRules::of(self.seed.environment)
    }

    /// Whether the person let agents in Mirno read this connection without a question. The
    /// environment is asked again here, so no stored setting can open another kind of database.
    pub(crate) fn reads_without_asking(&self) -> bool {
        self.seed.agent_reads == AgentReads::WithoutAsking && self.rules().may_read_without_asking
    }

    pub(crate) fn is_closed_to_agents(&self) -> bool {
        self.seed.agent_reads == AgentReads::Never
    }

    /// Refuses agents and programs on a connection the person closed to them.
    pub(crate) fn ensure_open_to_agents(&self) -> Result<(), ServiceError> {
        if !self.is_closed_to_agents() {
            return Ok(());
        }
        Err(ServiceError::new(
            ErrorCode::PermissionDenied,
            format!(
                "Agents cannot use {}. A person can change that in the connection settings.",
                self.name()
            ),
        )
        .with_action(NextAction::OpenConnectionSettings))
    }

    /// Whether bound values may stay on disk.
    pub(crate) fn persists_values(&self) -> bool {
        self.rules().keeps_values
    }

    pub(crate) fn view(&self) -> Connection {
        let state = self.state.guard();
        Connection {
            id: self.seed.connection_id.clone(),
            project_id: self.seed.project_id.clone(),
            name: self.name(),
            environment: self.seed.environment,
            dialect: self.seed.dialect,
            revision: self.record.revision,
            endpoint: self.seed.endpoint_label.clone(),
            database: self.seed.database.clone(),
            schema: match self.engine().schemas {
                Schemas::One(name) => Some(name.to_owned()),
                Schemas::Several(_) | Schemas::Database => self.seed.schema.clone(),
            },
            snapshot_at: self.seed.snapshot_at.clone(),
            server: self.server(),
            replaced_at: state.replaced_at.clone(),
            missing: state.missing,
            new_on_server: state.new_on_server,
            permission: self.rules().permission,
            agent_reads: self.seed.agent_reads,
            user_defined: self.user.is_some(),
            status: state.status.clone(),
            capabilities: state.capabilities.clone(),
        }
    }

    /// A readable error when a password or passphrase the person configured is not available,
    /// for example a session-only secret after a restart.
    pub(crate) fn missing_secret(&self) -> Option<ServiceError> {
        use SecretState::{Missing, Unavailable};
        let user = self.user.as_ref()?;
        let (what, state) = if matches!(user.secrets.password, Missing | Unavailable) {
            ("password", user.secrets.password)
        } else if matches!(user.secrets.ssh_passphrase, Missing | Unavailable) {
            ("SSH key passphrase", user.secrets.ssh_passphrase)
        } else {
            return None;
        };
        let message = if state == Unavailable {
            format!(
                "The credential store could not be read, so the {what} for {} is not available. Unlock it, then save this connection again.",
                self.name()
            )
        } else {
            format!(
                "The {what} for {} is not stored. Enter it again in the connection settings.",
                self.name()
            )
        };
        Some(
            ServiceError::new(ErrorCode::ConnectionFailed, message)
                .with_action(NextAction::OpenConnectionSettings),
        )
    }

    /// Where an approved change is written and with which account. On a server that is never the
    /// account that reads. The error says why this connection only reads.
    pub(crate) fn change_access(&self) -> Result<(Endpoint, Credentials), &'static str> {
        let endpoint = &self.seed.endpoint;
        if matches!(endpoint, Endpoint::Sqlite { .. }) {
            return Ok((endpoint.clone(), Credentials::default()));
        }
        let Some(login) = &self.seed.change_login else {
            return Err(
                "This connection only reads. To change data, add an account for changes in the connection settings.",
            );
        };
        match self.user.as_ref().map(|user| user.secrets.change_password) {
            Some(SecretState::Missing) => Err(
                "The password of the account for changes is not stored. Enter it again in the connection settings.",
            ),
            Some(SecretState::Unavailable) => Err(
                "The credential store could not be read, so the password of the account for changes is not available. Unlock it, then save this connection again.",
            ),
            _ => Ok((
                endpoint.for_user(&login.user),
                Credentials {
                    password: login.password.clone(),
                    ssh_passphrase: self.seed.credentials.ssh_passphrase.clone(),
                },
            )),
        }
    }

    pub(crate) fn cached_catalog(&self) -> Option<Catalog> {
        self.state.guard().catalog.clone()
    }
}
