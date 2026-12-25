//! Turns what the person typed about secrets into a plan, and runs the plan against the
//! operating system's credential store.
//!
//! A secret exists in three places only: the setup request while it is handled, the credential
//! store, and the in-memory [`Credentials`] of a runtime that needs it to connect. It is never
//! put into a record, a log line, an audit event or an error.

use crate::{ChangeLogin, Service, runtime::ConnRuntime, util::invalid};
use mirno_contracts::{
    DraftEndpoint, DraftSecrets, DraftServer, DraftSshAuth, DraftTls, ErrorCode, NextAction,
    SecretChange, SecretState, SecretStates, SecretText, SecureStorage, ServiceError,
};
use mirno_drivers::{Credentials, Secret};
use mirno_store::{EachSecret, SecretError, SecretHome, SecretKey, SecretKind, seal, unseal};
use std::sync::Arc;

use super::validate::ValidDraft;

/// What to do with one secret.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    pub home: SecretHome,
    pub state: SecretState,
    /// The value a connection attempt uses.
    pub value: Option<Secret>,
    /// What the secret was entered for. Stored with it and compared when it is read back.
    pub binding: Option<String>,
    /// A value to write to the credential store.
    pub write: Option<SecretText>,
    /// The old entry in the credential store has to go once the change is saved.
    pub delete_old: bool,
    /// The secret was set or cleared, so the connection moves to a new revision.
    pub changed: bool,
}

/// What is held for one secret.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    pub home: SecretHome,
    pub state: SecretState,
    pub value: Option<Secret>,
}

/// The accounts a connection signs in with: the one that reads, and the one for changes.
pub(crate) fn logins(
    endpoint: &DraftEndpoint,
    values: EachSecret<Option<Secret>>,
) -> (Credentials, Option<ChangeLogin>) {
    let user = server_of(endpoint).and_then(|(_, server)| server.change_user.clone());
    (
        Credentials {
            password: values.password,
            ssh_passphrase: values.ssh_passphrase,
        },
        user.map(|user| ChangeLogin {
            user,
            password: values.change_password,
        }),
    )
}

/// As the setup window hears it.
pub(crate) fn states_view(states: &EachSecret<SecretState>) -> SecretStates {
    SecretStates {
        password: states.password,
        change_password: states.change_password,
        ssh_passphrase: states.ssh_passphrase,
    }
}

/// What happens to every secret of a connection.
#[derive(Debug, Clone)]
pub(crate) struct SecretPlan(EachSecret<Resolved>);

impl SecretPlan {
    pub(crate) fn logins(&self, endpoint: &DraftEndpoint) -> (Credentials, Option<ChangeLogin>) {
        let value = |kind| self.0.get(kind).value.clone();
        logins(endpoint, EachSecret::from_fn(value))
    }

    pub(crate) fn states(&self) -> EachSecret<SecretState> {
        EachSecret::from_fn(|kind| self.0.get(kind).state)
    }

    pub(crate) fn homes(&self) -> EachSecret<SecretHome> {
        EachSecret::from_fn(|kind| self.0.get(kind).home)
    }

    pub(crate) fn changed(&self) -> bool {
        self.0.iter().any(|(_, item)| item.changed)
    }

    /// True when the credential store has to take a secret. One that only has to go does not need
    /// the store now: [`Service::sweep_secrets`] removes it at the next start.
    pub(crate) fn writes_to_store(&self) -> bool {
        self.0.iter().any(|(_, item)| item.write.is_some())
    }
}

/// Separates the parts of a binding. A control character, which validation keeps out of every
/// name, so two different bindings never read the same.
const SEP: char = '\u{1f}';

fn join(parts: &[String]) -> String {
    parts.join(&SEP.to_string())
}

fn ssh_route(ssh: &mirno_contracts::DraftSsh, with_key: bool) -> Vec<String> {
    let mut parts = vec![
        ssh.host.to_lowercase(),
        ssh.port.to_string(),
        ssh.user.clone(),
    ];
    if with_key {
        parts.push(ssh.host_key.clone().unwrap_or_default());
    }
    parts
}

fn server_of(endpoint: &DraftEndpoint) -> Option<(&'static str, &DraftServer)> {
    match endpoint {
        DraftEndpoint::Sqlite { .. } => None,
        DraftEndpoint::Postgres { server } => Some(("postgres", server)),
        DraftEndpoint::Mysql { server } => Some(("mysql", server)),
    }
}

/// What a stored password was entered for. The password goes to the database server, so it is
/// bound to everything that decides which server receives it: the engine, host, port and user;
/// the SSH host, port, user and pinned host key, because behind a tunnel `localhost:5432` is a
/// different server for each SSH host; and the TLS policy with its CA file, because they decide
/// whom Mirno accepts as that server. Any change asks for the password again.
///
/// `account` keeps the password of one account from being used for the other.
fn account_binding(
    account: &str,
    user: impl FnOnce(&DraftServer) -> Option<&String>,
    endpoint: &DraftEndpoint,
) -> Option<String> {
    let (dialect, server) = server_of(endpoint)?;
    let mut parts = vec![
        account.to_owned(),
        dialect.to_owned(),
        server.host.to_lowercase(),
        server.port.to_string(),
        user(server)?.clone(),
    ];
    match &server.ssh {
        Some(ssh) => {
            parts.push("ssh".to_owned());
            parts.extend(ssh_route(ssh, true));
        }
        None => parts.push("direct".to_owned()),
    }
    match &server.tls {
        DraftTls::Verify { ca_file } => {
            parts.push("verify".to_owned());
            parts.push(ca_file.clone().unwrap_or_default());
        }
        DraftTls::LoopbackOnly => parts.push("loopback".to_owned()),
    }
    Some(join(&parts))
}

/// What a stored SSH key passphrase was entered for: the key file and the SSH host, port and
/// user it signs in to. The pinned host key is left out on purpose. The passphrase only unlocks
/// the key on this computer and is never sent to the SSH host, so a different host key cannot
/// make it reach another party, and the key check itself already stops an impostor before login.
/// Asking again after a legitimate re-key would only teach people to retype it without thought.
fn passphrase_binding(endpoint: &DraftEndpoint) -> Option<String> {
    let (_, server) = server_of(endpoint)?;
    let ssh = server.ssh.as_ref()?;
    let DraftSshAuth::KeyFile { path } = &ssh.auth else {
        return None;
    };
    let mut parts = vec!["passphrase".to_owned()];
    parts.extend(ssh_route(ssh, false));
    parts.push(path.clone());
    Some(join(&parts))
}

/// What a secret of an endpoint is for. `None` when the endpoint takes none.
fn binding(endpoint: &DraftEndpoint, kind: SecretKind) -> Option<String> {
    match kind {
        SecretKind::Password => account_binding("password", |s| Some(&s.user), endpoint),
        SecretKind::ChangePassword => {
            account_binding("change-password", |s| s.change_user.as_ref(), endpoint)
        }
        SecretKind::SshPassphrase => passphrase_binding(endpoint),
    }
}

/// What a connection holds now for one secret.
fn held_by(rt: Option<&ConnRuntime>, kind: SecretKind) -> Held {
    let Some((rt, user)) = rt.and_then(|rt| rt.user.as_ref().map(|user| (rt, user))) else {
        return Held {
            home: SecretHome::None,
            state: SecretState::NotSet,
            value: None,
        };
    };
    let value = match kind {
        SecretKind::Password => &rt.seed.credentials.password,
        SecretKind::ChangePassword => match &rt.seed.change_login {
            Some(login) => &login.password,
            None => &None,
        },
        SecretKind::SshPassphrase => &rt.seed.credentials.ssh_passphrase,
    };
    Held {
        home: *user.homes.get(kind),
        state: *user.secrets.get(kind),
        value: value.clone(),
    }
}

/// One secret, with everything that decides what happens to it.
struct Decision<'a> {
    /// As it follows "Enter the" in a message.
    what: &'static str,
    change: &'a SecretChange,
    old: Held,
    /// What the secret is for now. `None` when the connection takes none.
    binding: Option<String>,
    /// Whether that is what the held secret was entered for.
    bound_unchanged: bool,
    needed: ErrorCode,
    /// Why a held secret cannot be used for a changed connection.
    moved: &'static str,
}

/// How secrets may be kept and how long one may be.
#[derive(Clone, Copy)]
struct Keeping {
    session_only: bool,
    max_chars: usize,
}

fn resolve_one(decision: Decision<'_>, keeping: Keeping) -> Result<Resolved, ServiceError> {
    let Decision {
        what,
        change,
        old,
        binding,
        bound_unchanged,
        needed,
        moved,
    } = decision;
    let Keeping {
        session_only,
        max_chars,
    } = keeping;
    let accepts_one = binding.is_some();
    let keep_binding = binding.clone();
    let keep_old = |old: Held| Resolved {
        home: old.home,
        state: old.state,
        value: old.value,
        binding: keep_binding,
        write: None,
        delete_old: false,
        changed: false,
    };
    match change {
        SecretChange::Keep => {
            // Decided by whether a secret is held, never by whether its value could be loaded:
            // a locked store must not let a changed host through.
            if old.home != SecretHome::None && !bound_unchanged {
                return Err(ServiceError::new(
                    needed,
                    format!("Enter the {what} again. {moved}"),
                ));
            }
            Ok(keep_old(old))
        }
        SecretChange::Clear => {
            let held = old.home != SecretHome::None;
            Ok(Resolved {
                home: SecretHome::None,
                state: SecretState::NotSet,
                value: None,
                binding: None,
                write: None,
                delete_old: old.home == SecretHome::Keychain,
                changed: held,
            })
        }
        SecretChange::Set { value } => {
            if !accepts_one {
                return Err(invalid(format!(
                    "This connection takes no {what}. Remove it from the form."
                )));
            }
            let text = value.expose();
            if text.is_empty() {
                return Err(invalid(format!(
                    "The {what} is empty. Clear it instead if there is none."
                )));
            }
            if text.chars().count() > max_chars {
                return Err(invalid(format!(
                    "The {what} is longer than {max_chars} characters."
                )));
            }
            if text.contains('\0') {
                return Err(invalid(format!(
                    "The {what} contains a character that cannot be stored."
                )));
            }
            let (home, state, write) = if session_only {
                (SecretHome::Session, SecretState::SessionOnly, None)
            } else {
                (
                    SecretHome::Keychain,
                    SecretState::Stored,
                    Some(value.clone()),
                )
            };
            Ok(Resolved {
                home,
                state,
                value: Some(Secret::new(text)),
                binding,
                write,
                delete_old: old.home == SecretHome::Keychain && home != SecretHome::Keychain,
                changed: true,
            })
        }
    }
}

/// Plans what happens to every secret. Pure: nothing is written.
pub(crate) fn resolve_secrets(
    existing: Option<&ConnRuntime>,
    draft: &ValidDraft,
    secrets: &DraftSecrets,
    session_only: bool,
    max_chars: usize,
) -> Result<SecretPlan, ServiceError> {
    let old_endpoint = existing
        .and_then(|rt| rt.user.as_ref())
        .map(|u| &u.endpoint);
    let keeping = Keeping {
        session_only,
        max_chars,
    };
    EachSecret::try_from_fn(|kind| {
        const MOVED: &str = "The stored one belongs to another server, user, route or TLS setting.";
        let new = binding(&draft.endpoint, kind);
        let (what, change, needed, moved) = match kind {
            SecretKind::Password => (
                "password",
                &secrets.password,
                ErrorCode::PasswordNeeded,
                MOVED,
            ),
            SecretKind::ChangePassword => (
                "password of the account for changes",
                &secrets.change_password,
                ErrorCode::ChangePasswordNeeded,
                MOVED,
            ),
            SecretKind::SshPassphrase => (
                "SSH key passphrase",
                &secrets.ssh_passphrase,
                ErrorCode::PassphraseNeeded,
                "The stored one belongs to another SSH host, user or key.",
            ),
        };
        resolve_one(
            Decision {
                what,
                change,
                old: held_by(existing, kind),
                bound_unchanged: old_endpoint.and_then(|old| binding(old, kind)) == new,
                binding: new,
                needed,
                moved,
            },
            keeping,
        )
    })
    .map(SecretPlan)
}

fn storage_error(error: &SecretError) -> ServiceError {
    ServiceError::new(
        ErrorCode::SecureStorageUnavailable,
        format!(
            "{error} Keep the password for this session only, or open your system's credential store and try again."
        ),
    )
    .with_action(NextAction::Retry)
}

impl Service {
    async fn blocking_secret<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn mirno_store::SecretStore) -> Result<T, SecretError> + Send + 'static,
    ) -> Result<T, SecretError> {
        let store = Arc::clone(&self.setup.config.secrets);
        tokio::task::spawn_blocking(move || work(store.as_ref()))
            .await
            .map_err(|_| {
                SecretError::Failed("The credential store stopped unexpectedly.".to_owned())
            })?
    }

    pub(crate) async fn secure_storage(&self) -> SecureStorage {
        match self.blocking_secret(|store| store.status()).await {
            Ok(()) => SecureStorage {
                available: true,
                reason: None,
            },
            Err(error) => SecureStorage {
                available: false,
                reason: Some(error.to_string()),
            },
        }
    }

    pub(crate) async fn secret_get(
        &self,
        key: SecretKey,
    ) -> Result<Option<SecretText>, SecretError> {
        self.blocking_secret(move |store| store.get(&key)).await
    }

    pub(crate) async fn secret_set(
        &self,
        key: SecretKey,
        value: SecretText,
    ) -> Result<(), SecretError> {
        self.blocking_secret(move |store| store.set(&key, &value))
            .await
    }

    pub(crate) async fn secret_delete(&self, key: SecretKey) -> Result<(), SecretError> {
        self.blocking_secret(move |store| store.delete(&key)).await
    }

    /// Writes what the plan asks for and returns what is needed to undo it.
    pub(crate) async fn write_secrets(
        &self,
        id: &mirno_contracts::ConnectionId,
        plan: &SecretPlan,
    ) -> Result<Vec<(SecretKey, Option<SecretText>)>, ServiceError> {
        let mut undo: Vec<(SecretKey, Option<SecretText>)> = Vec::new();
        for (kind, item) in plan.0.iter() {
            let (Some(value), Some(binding)) = (&item.write, &item.binding) else {
                continue;
            };
            let value = seal(binding, value);
            let key = SecretKey::new(id, kind);
            let before = match self.secret_get(key.clone()).await {
                Ok(before) => before,
                Err(error) => {
                    self.undo_secrets(undo).await;
                    return Err(storage_error(&error));
                }
            };
            if let Err(error) = self.secret_set(key.clone(), value).await {
                self.undo_secrets(undo).await;
                return Err(storage_error(&error));
            }
            undo.push((key, before));
        }
        Ok(undo)
    }

    /// Deletes stored secrets and returns what is needed to put them back. All go, or none.
    pub(crate) async fn take_secrets(
        &self,
        id: &mirno_contracts::ConnectionId,
        kinds: &[SecretKind],
    ) -> Result<Vec<(SecretKey, Option<SecretText>)>, ServiceError> {
        let mut undo = Vec::new();
        for kind in kinds {
            let key = SecretKey::new(id, *kind);
            let taken = match self.secret_get(key.clone()).await {
                Ok(before) => self.secret_delete(key.clone()).await.map(|()| before),
                Err(error) => Err(error),
            };
            match taken {
                Ok(before) => undo.push((key, before)),
                Err(error) => {
                    self.undo_secrets(undo).await;
                    return Err(ServiceError::new(
                        ErrorCode::SecureStorageUnavailable,
                        format!(
                            "{error} The stored login could not be removed, so the connection stays."
                        ),
                    )
                    .with_action(NextAction::Retry));
                }
            }
        }
        Ok(undo)
    }

    /// Deletes entries a connection no longer uses. They are left behind when the credential store
    /// fails during [`Self::delete_superseded`]; the connection's own record says what should exist.
    /// Stops at the first failure and answers false, because the store then fails for all of them.
    pub(crate) async fn sweep_secrets(
        &self,
        id: &mirno_contracts::ConnectionId,
        homes: &EachSecret<SecretHome>,
    ) -> bool {
        for (kind, home) in homes.iter() {
            if *home != SecretHome::Keychain
                && self.secret_delete(SecretKey::new(id, kind)).await.is_err()
            {
                tracing::warn!("an obsolete stored secret could not be removed");
                return false;
            }
        }
        true
    }

    /// Deletes what removed connections left in the credential store, for a store that was locked
    /// when the secret and then the connection went. Runs beside the start, which it must not hold
    /// up: the number of removed connections only grows.
    pub(crate) fn sweep_removed_connections(
        self: &Arc<Self>,
        removed: Vec<mirno_contracts::ConnectionId>,
    ) {
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let nothing = EachSecret::from_fn(|_| SecretHome::None);
            for id in removed {
                if !service.sweep_secrets(&id, &nothing).await {
                    return;
                }
            }
        });
    }

    /// Puts earlier values back, or removes what did not exist. Failures are logged without values.
    pub(crate) async fn undo_secrets(&self, undo: Vec<(SecretKey, Option<SecretText>)>) {
        for (key, before) in undo {
            let outcome = match before {
                Some(value) => self.secret_set(key, value).await,
                None => self.secret_delete(key).await,
            };
            if outcome.is_err() {
                tracing::warn!("a stored secret could not be put back");
            }
        }
    }

    /// Removes entries a saved change made obsolete. One that cannot be removed now goes at the
    /// next start.
    pub(crate) async fn delete_superseded(
        &self,
        id: &mirno_contracts::ConnectionId,
        plan: &SecretPlan,
    ) {
        for (kind, item) in plan.0.iter() {
            if item.delete_old && self.secret_delete(SecretKey::new(id, kind)).await.is_err() {
                tracing::warn!("an obsolete stored secret could not be removed");
            }
        }
    }

    /// Refuses before anything is written when the plan needs a credential store that is down.
    pub(crate) async fn require_storage_for(&self, plan: &SecretPlan) -> Result<(), ServiceError> {
        if !plan.writes_to_store() {
            return Ok(());
        }
        match self.blocking_secret(|store| store.status()).await {
            Ok(()) => Ok(()),
            Err(error) => Err(storage_error(&error)),
        }
    }

    /// Reads one stored secret and checks that it was entered for `expected`. A store that cannot
    /// be read is `Unavailable`, which is not the same as no entry. An entry made for another
    /// binding, or one that is not Mirno's, is `Missing` and is never used.
    pub(crate) async fn read_secret(
        &self,
        id: &mirno_contracts::ConnectionId,
        kind: SecretKind,
        expected: Option<&str>,
    ) -> (SecretState, Option<Secret>) {
        match self.secret_get(SecretKey::new(id, kind)).await {
            Err(_) => (SecretState::Unavailable, None),
            Ok(None) => (SecretState::Missing, None),
            Ok(Some(sealed)) => match unseal(&sealed) {
                Some((binding, value)) if Some(binding.as_str()) == expected => {
                    (SecretState::Stored, Some(Secret::new(value.expose())))
                }
                _ => (SecretState::Missing, None),
            },
        }
    }

    /// Reads the stored secrets of a connection into memory. A session-only secret is gone after
    /// a restart. A secret that cannot be found, or was entered for another server, is `Missing`,
    /// and one that could not be read is `Unavailable`, so a connection says what is wrong
    /// instead of failing to log in.
    pub(crate) async fn load_secrets(
        &self,
        id: &mirno_contracts::ConnectionId,
        homes: &EachSecret<SecretHome>,
        endpoint: &DraftEndpoint,
    ) -> EachSecret<Held> {
        let mut all = EachSecret::from_fn(|kind| {
            let home = *homes.get(kind);
            Held {
                home,
                state: match home {
                    SecretHome::None => SecretState::NotSet,
                    SecretHome::Session | SecretHome::Keychain => SecretState::Missing,
                },
                value: None,
            }
        });
        for (kind, held) in all.iter_mut() {
            if held.home == SecretHome::Keychain {
                let expected = binding(endpoint, kind);
                (held.state, held.value) = self.read_secret(id, kind, expected.as_deref()).await;
            }
        }
        all
    }

    /// After a save that kept a stored secret the runtime could not load earlier, tries again
    /// now. The binding was checked by the plan, so a value that reads back is the right one.
    pub(crate) async fn reload_unloaded(
        &self,
        id: &mirno_contracts::ConnectionId,
        plan: &mut SecretPlan,
    ) -> bool {
        let mut loaded = false;
        for (kind, item) in plan.0.iter_mut() {
            if item.home == SecretHome::Keychain && item.value.is_none() && item.write.is_none() {
                let (state, value) = self.read_secret(id, kind, item.binding.as_deref()).await;
                loaded |= value.is_some();
                item.state = state;
                item.value = value;
            }
        }
        loaded
    }
}
