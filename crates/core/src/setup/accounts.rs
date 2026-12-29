//! Makes the accounts a connection signs in with, when a person asks for it as they save.
//!
//! The login they typed is used once: it makes an account that only reads and one for changes. Both
//! are looked at the way every account is before the connection is saved with them, and an account
//! that does not pass is taken away again. Their passwords are made here, go to the server and the
//! credential store, and are never shown.

use super::{
    denied,
    script::{AccountSql, NewAccount, Purpose, ScriptInput, account_sql},
    validate::{ValidDraft, is_exposed, to_endpoint},
};
use crate::{
    Service,
    changes::write_rights,
    engine::EngineRules,
    restricted::RestrictedColumns,
    runtime::{ConnRuntime, is_new_copy},
    util::invalid,
};
use mirno_contracts::{
    AccountCreation, Capability, CatalogTable, CreatedAccounts, DraftEndpoint, DraftSecrets,
    ErrorCode, SecretChange, SecretText, ServiceError, defaults::Setup,
};
use mirno_drivers::{
    AccountMaker, AccountStatements, Credentials, DriverError, Endpoint, Secret, ServerIdentity,
    Session, SessionRole, password_to_send,
};
use mirno_policy::EnvironmentRules;
use std::{future::Future, time::Duration};

const CANNOT_MAKE: &str = "This login cannot create accounts on the server.";
const SILENT: &str = "The server did not answer in time.";

/// MySQL takes the password of a new account as it is. PostgreSQL gets a verifier.
const PASSWORDS_READABLE: &str = "The passwords of new MySQL accounts would cross the network readable. Run the script over a protected connection instead.";

fn sends_readable_passwords(valid: &ValidDraft) -> bool {
    matches!(valid.endpoint, DraftEndpoint::Mysql { .. }) && is_exposed(&valid.endpoint)
}

/// What a check says about it.
pub(super) fn creation_of(valid: &ValidDraft, session: &dyn Session) -> AccountCreation {
    if sends_readable_passwords(valid) {
        return AccountCreation::Impossible {
            reason: PASSWORDS_READABLE.to_owned(),
        };
    }
    match session.account_maker() {
        Some(_) => AccountCreation::Possible,
        None => AccountCreation::Impossible {
            reason: CANNOT_MAKE.to_owned(),
        },
    }
}

/// Everything a refusal needs besides its reason: nothing happened.
fn refused(code: ErrorCode, reason: &str) -> ServiceError {
    ServiceError::new(
        code,
        format!("Mirno could not create the accounts. {reason} Nothing was saved."),
    )
}

/// Letters of both cases, a digit and a sign, which password rules of servers ask for, before 244
/// random bits.
fn new_password() -> Secret {
    Secret::new(format!(
        "Mi-1{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    ))
}

/// A name nobody has: the one of the script and a random ending.
fn new_name(prefix: &str, limits: &Setup) -> String {
    let random = uuid::Uuid::new_v4().simple().to_string();
    let ending: String = random.chars().take(limits.account_suffix_chars).collect();
    format!("{prefix}_{ending}")
}

/// Whether Mirno made the account of this name.
pub(super) fn is_made_here(name: &str, limits: &Setup) -> bool {
    [&limits.script_user, &limits.script_change_user]
        .into_iter()
        .filter_map(|prefix| name.strip_prefix(prefix.as_str())?.strip_prefix('_'))
        .any(|ending| {
            ending.len() == limits.account_suffix_chars
                && ending.bytes().all(|b| b.is_ascii_hexdigit())
        })
}

/// The login the person typed, on the server it reached.
struct Maker {
    endpoint: Endpoint,
    credentials: Credentials,
    identity: ServerIdentity,
    host: String,
}

struct Made {
    name: String,
    password: Secret,
    undo: AccountStatements,
}

pub(super) struct MadeAccounts {
    maker: Maker,
    reader: Made,
    change: Option<Made>,
    change_refused: Option<String>,
}

impl MadeAccounts {
    /// Puts the new accounts where the typed login was.
    pub(super) fn put_into(&self, valid: &mut ValidDraft, secrets: &mut DraftSecrets) {
        let (DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server }) =
            &mut valid.endpoint
        else {
            return;
        };
        let set = |made: &Made| SecretChange::Set {
            value: SecretText::new(made.password.expose()),
        };
        server.user.clone_from(&self.reader.name);
        secrets.password = set(&self.reader);
        if let Some(change) = &self.change {
            server.change_user = Some(change.name.clone());
            secrets.change_password = set(change);
        }
    }

    pub(super) fn view(&self) -> CreatedAccounts {
        CreatedAccounts {
            reader: self.reader.name.clone(),
            change: self.change.as_ref().map(|made| made.name.clone()),
            change_refused: self.change_refused.clone(),
        }
    }
}

/// What the grants of a new account depend on.
struct Wanted<'a> {
    valid: &'a ValidDraft,
    database: String,
    schema: String,
    restricted: RestrictedColumns,
    catalog: Vec<CatalogTable>,
}

impl Service {
    /// Gives up on a server that says nothing. The drivers do so themselves as a rule.
    async fn within<T>(
        &self,
        endpoint: &Endpoint,
        work: impl Future<Output = Result<T, DriverError>> + Send,
    ) -> Result<T, DriverError> {
        tokio::time::timeout(self.connector.connect_limit(endpoint), work)
            .await
            .unwrap_or_else(|_| Err(DriverError::new(ErrorCode::TimedOut, SILENT)))
    }

    /// Whether accounts can be made for this draft at all, before anybody is asked and before the
    /// server is reached.
    pub(super) async fn permit_accounts(
        &self,
        valid: &ValidDraft,
        session_only: bool,
    ) -> Result<(), ServiceError> {
        if valid.server().is_none() {
            return Err(invalid("A file has no accounts."));
        }
        if !EnvironmentRules::of(valid.environment).makes_accounts {
            return Err(invalid(
                "Mirno creates no accounts in production. Give the script to your database administrator.",
            ));
        }
        if sends_readable_passwords(valid) {
            return Err(invalid(PASSWORDS_READABLE));
        }
        if session_only {
            return Err(invalid(
                "Mirno creates accounts only when it can store their passwords.",
            ));
        }
        self.require_storage().await
    }

    /// Makes the account that reads and, unless somebody gave the connection one, the account for
    /// changes.
    /// `expected` is the database the connection knows. After an error nothing stays on the server.
    pub(super) async fn make_accounts(
        &self,
        valid: &ValidDraft,
        typed: Credentials,
        expected: Option<&str>,
    ) -> Result<MadeAccounts, ServiceError> {
        let endpoint = to_endpoint(&valid.endpoint);
        let connect = self
            .connector
            .connect(&endpoint, &typed, SessionRole::Metadata);
        let mut session = self
            .within(&endpoint, connect)
            .await
            .map_err(|error| refused(error.code, &error.message))?;
        let Some(AccountMaker { host }) = session.account_maker() else {
            return Err(refused(ErrorCode::PermissionDenied, CANNOT_MAKE));
        };
        let identity = session.identity().clone();
        let is_expected = |expected: &str| {
            expected == identity.fingerprint
                || (valid.follows_replaced && is_new_copy(expected, &identity, &valid.database()))
        };
        if expected.is_some_and(|expected| !is_expected(expected)) {
            return Err(refused(
                ErrorCode::IdentityMismatch,
                "Another database answers at this address than the one Mirno knew. Test the connection and decide about it first.",
            ));
        }
        let limit = Duration::from_millis(self.limits.metadata.timeout_ms);
        let catalog = tokio::time::timeout(limit, session.catalog(limit))
            .await
            .unwrap_or_else(|_| Err(DriverError::new(ErrorCode::TimedOut, SILENT)))
            .map_err(|error| refused(error.code, &error.message))?;
        drop(session);
        let maker = Maker {
            endpoint,
            credentials: typed,
            identity,
            host: host.unwrap_or_default(),
        };
        let wanted = Wanted {
            valid,
            database: valid.database(),
            schema: EngineRules::of(valid.dialect())
                .default_schema(valid.schema().as_deref(), &valid.database()),
            restricted: RestrictedColumns::new(&valid.restricted),
            catalog,
        };
        let reader = self
            .make_one(&maker, &wanted, Purpose::Read)
            .await
            .map_err(|error| refused(error.code, &error.message))?;
        let (change, change_refused) = if has_own_change_account(valid, &self.setup.limits) {
            (None, None)
        } else {
            let purpose = Purpose::Change(write_rights(valid.environment));
            match self.make_one(&maker, &wanted, purpose).await {
                Ok(made) => (Some(made), None),
                // A connection without it reads, which is what was asked for first.
                Err(error) => (None, Some(error.message)),
            }
        };
        Ok(MadeAccounts {
            maker,
            reader,
            change,
            change_refused,
        })
    }

    async fn make_one(
        &self,
        maker: &Maker,
        wanted: &Wanted<'_>,
        purpose: Purpose,
    ) -> Result<Made, DriverError> {
        let limits = &self.setup.limits;
        let dialect = wanted.valid.dialect();
        let name = new_name(purpose.account_name(limits), limits);
        let password = new_password();
        let input = ScriptInput {
            purpose,
            dialect,
            database: &wanted.database,
            schema: &wanted.schema,
            known_users: &[],
            restricted: &wanted.restricted,
            catalog: Some(&wanted.catalog),
            limits,
        };
        let new = NewAccount {
            name: &name,
            password: &password_to_send(dialect, &password),
            host: &maker.host,
        };
        let AccountSql { create, undo } = account_sql(&input, &new)
            .map_err(|reason| DriverError::new(ErrorCode::CapabilityDisabled, reason))?;
        let made = Made {
            name,
            password,
            undo,
        };
        let usable = match self.run(maker, &create).await {
            Ok(()) => self.look_at(maker, &made, purpose).await,
            Err(error) => Err(error),
        };
        if let Err(error) = usable {
            self.take_away(maker, &made.undo).await;
            return Err(error);
        }
        Ok(made)
    }

    async fn run(&self, maker: &Maker, statements: &AccountStatements) -> Result<(), DriverError> {
        self.connector
            .run_account_statements(
                &maker.endpoint,
                &maker.credentials,
                &maker.identity,
                statements,
            )
            .await
    }

    /// Signs in as the new account and asks what every account is asked.
    async fn look_at(
        &self,
        maker: &Maker,
        made: &Made,
        purpose: Purpose,
    ) -> Result<(), DriverError> {
        let endpoint = maker.endpoint.for_user(&made.name);
        let credentials = Credentials {
            password: Some(made.password.clone()),
            ssh_passphrase: maker.credentials.ssh_passphrase.clone(),
        };
        if let Purpose::Change(rights) = purpose {
            let check =
                self.connector
                    .check_writer(&endpoint, &credentials, &maker.identity, rights);
            return self.within(&endpoint, check).await;
        }
        let connect = self
            .connector
            .connect(&endpoint, &credentials, SessionRole::Metadata);
        let session = self.within(&endpoint, connect).await?;
        match session.capabilities().safe_reads {
            Capability::Available => Ok(()),
            Capability::Disabled { reason } => {
                Err(DriverError::new(ErrorCode::CapabilityDisabled, reason))
            }
        }
    }

    async fn take_away(&self, maker: &Maker, undo: &AccountStatements) {
        if self.run(maker, undo).await.is_err() {
            tracing::warn!("an account Mirno made could not be taken away again");
        }
    }

    /// After a save that failed. The connection never used them.
    pub(super) async fn take_back(&self, made: &MadeAccounts) {
        for account in [Some(&made.reader), made.change.as_ref()]
            .into_iter()
            .flatten()
        {
            self.take_away(&made.maker, &account.undo).await;
        }
    }

    /// Takes away what Mirno made for this connection before, now that it signs in with other
    /// accounts. One that another connection to this server uses stays.
    pub(super) async fn retire_accounts(&self, before: &DraftEndpoint, made: &MadeAccounts) {
        let (DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server }) = before else {
            return;
        };
        let in_use: Vec<String> = self
            .connections
            .all()
            .iter()
            .filter(|rt| is_at(rt, &made.maker.endpoint))
            .filter_map(|rt| users_of(&rt.user.as_ref()?.endpoint))
            .flatten()
            .collect();
        for name in [Some(&server.user), server.change_user.as_ref()]
            .into_iter()
            .flatten()
        {
            if is_made_here(name, &self.setup.limits) && !in_use.contains(name) {
                let undo = super::script::undo_sql(before.dialect(), name, &made.maker.host);
                self.take_away(&made.maker, &undo).await;
            }
        }
    }
}

/// Whether somebody else gave the connection an account for changes. One Mirno made before is made
/// again, because its rights follow the hidden columns and the environment.
fn has_own_change_account(valid: &ValidDraft, limits: &Setup) -> bool {
    valid
        .server()
        .and_then(|server| server.change_user.as_deref())
        .is_some_and(|user| !is_made_here(user, limits))
}

fn users_of(endpoint: &DraftEndpoint) -> Option<Vec<String>> {
    match endpoint {
        DraftEndpoint::Sqlite { .. } => None,
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => Some(
            [Some(server.user.clone()), server.change_user.clone()]
                .into_iter()
                .flatten()
                .collect(),
        ),
    }
}

/// Whether a connection leads to the same server, whichever database it opens there.
fn is_at(rt: &ConnRuntime, endpoint: &Endpoint) -> bool {
    match (&rt.seed.endpoint, endpoint) {
        (Endpoint::Postgres(a), Endpoint::Postgres(b))
        | (Endpoint::Mysql(a), Endpoint::Mysql(b)) => {
            a.host.eq_ignore_ascii_case(&b.host) && a.port == b.port
        }
        _ => false,
    }
}

/// Said when the person did not agree to accounts on a server elsewhere.
pub(super) fn not_confirmed() -> ServiceError {
    denied("The new accounts were not confirmed. Nothing was saved.")
}
