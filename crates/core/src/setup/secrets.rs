//! Turns what the person typed about secrets into a plan, and runs the plan against the
//! operating system's credential store.
//!
//! A secret exists in three places only: the setup request while it is handled, the credential
//! store, and the in-memory [`Credentials`] of a runtime that needs it to connect. It is never
//! put into a record, a log line, an audit event or an error.

use crate::{Service, runtime::ConnRuntime, util::invalid};
use mirno_contracts::{
    DraftEndpoint, DraftSecrets, DraftSshAuth, DraftTls, ErrorCode, NextAction, SecretChange,
    SecretState, SecretStates, SecretText, SecureStorage, ServiceError,
};
use mirno_drivers::{Credentials, Secret};
use mirno_store::{SecretError, SecretHome, SecretKey, SecretKind, seal, unseal};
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

#[derive(Debug, Clone)]
pub(crate) struct ResolvedSecrets {
    pub password: Resolved,
    pub ssh_passphrase: Resolved,
}

impl ResolvedSecrets {
    pub(crate) fn credentials(&self) -> Credentials {
        Credentials {
            password: self.password.value.clone(),
            ssh_passphrase: self.ssh_passphrase.value.clone(),
        }
    }

    pub(crate) fn states(&self) -> SecretStates {
        SecretStates {
            password: self.password.state,
            ssh_passphrase: self.ssh_passphrase.state,
        }
    }

    pub(crate) fn changed(&self) -> bool {
        self.password.changed || self.ssh_passphrase.changed
    }

    /// True when the credential store has to be written or cleaned.
    pub(crate) fn touches_store(&self) -> bool {
        [&self.password, &self.ssh_passphrase]
            .iter()
            .any(|r| r.write.is_some() || r.delete_old)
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

/// What a stored password was entered for. The password goes to the database server, so it is
/// bound to everything that decides which server receives it: the engine, host, port and user;
/// the SSH host, port, user and pinned host key, because behind a tunnel `localhost:5432` is a
/// different server for each SSH host; and the TLS policy with its CA file, because they decide
/// whom Mirno accepts as that server. Any change asks for the password again.
pub(crate) fn password_binding(endpoint: &DraftEndpoint) -> Option<String> {
    let (dialect, server) = match endpoint {
        DraftEndpoint::Sqlite { .. } => return None,
        DraftEndpoint::Postgres { server } => ("postgres", server),
        DraftEndpoint::Mysql { server } => ("mysql", server),
    };
    let mut parts = vec![
        "password".to_owned(),
        dialect.to_owned(),
        server.host.to_lowercase(),
        server.port.to_string(),
        server.user.clone(),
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
pub(crate) fn passphrase_binding(endpoint: &DraftEndpoint) -> Option<String> {
    let server = match endpoint {
        DraftEndpoint::Sqlite { .. } => return None,
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => server,
    };
    let ssh = server.ssh.as_ref()?;
    let DraftSshAuth::KeyFile { path } = &ssh.auth else {
        return None;
    };
    let mut parts = vec!["passphrase".to_owned()];
    parts.extend(ssh_route(ssh, false));
    parts.push(path.clone());
    Some(join(&parts))
}

/// Both bindings of an endpoint, password first.
pub(crate) fn bindings(endpoint: &DraftEndpoint) -> (Option<String>, Option<String>) {
    (password_binding(endpoint), passphrase_binding(endpoint))
}

/// What is held now for one secret.
struct Old {
    home: SecretHome,
    state: SecretState,
    value: Option<Secret>,
}

fn old_of(rt: Option<&ConnRuntime>, kind: SecretKind) -> Old {
    let none = Old {
        home: SecretHome::None,
        state: SecretState::NotSet,
        value: None,
    };
    let Some(user) = rt.and_then(|rt| rt.user.as_ref().map(|u| (rt, u))) else {
        return none;
    };
    let (rt, user) = user;
    match kind {
        SecretKind::Password => Old {
            home: user.password_home,
            state: user.secrets.password,
            value: rt.seed.credentials.password.clone(),
        },
        SecretKind::SshPassphrase => Old {
            home: user.ssh_passphrase_home,
            state: user.secrets.ssh_passphrase,
            value: rt.seed.credentials.ssh_passphrase.clone(),
        },
    }
}

/// One of the two secrets, with everything that decides what happens to it.
struct Decision<'a> {
    /// As it follows "Enter the" in a message.
    what: &'static str,
    change: &'a SecretChange,
    old: Old,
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
    let keep_old = |old: Old| Resolved {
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

/// Plans what happens to both secrets. Pure: nothing is written.
pub(crate) fn resolve_secrets(
    existing: Option<&ConnRuntime>,
    draft: &ValidDraft,
    secrets: &DraftSecrets,
    session_only: bool,
    max_chars: usize,
) -> Result<ResolvedSecrets, ServiceError> {
    let old_endpoint = existing
        .and_then(|rt| rt.user.as_ref())
        .map(|u| &u.endpoint);
    let (new_password, new_passphrase) = bindings(&draft.endpoint);
    let (old_password, old_passphrase) = old_endpoint.map_or((None, None), bindings);
    let keeping = Keeping {
        session_only,
        max_chars,
    };
    let password = Decision {
        what: "password",
        change: &secrets.password,
        old: old_of(existing, SecretKind::Password),
        bound_unchanged: old_password == new_password,
        binding: new_password,
        needed: ErrorCode::PasswordNeeded,
        moved: "The stored one belongs to another server, user, route or TLS setting.",
    };
    let ssh_passphrase = Decision {
        what: "SSH key passphrase",
        change: &secrets.ssh_passphrase,
        old: old_of(existing, SecretKind::SshPassphrase),
        bound_unchanged: old_passphrase == new_passphrase,
        binding: new_passphrase,
        needed: ErrorCode::PassphraseNeeded,
        moved: "The stored one belongs to another SSH host, user or key.",
    };
    Ok(ResolvedSecrets {
        password: resolve_one(password, keeping)?,
        ssh_passphrase: resolve_one(ssh_passphrase, keeping)?,
    })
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
        plan: &ResolvedSecrets,
    ) -> Result<Vec<(SecretKey, Option<SecretText>)>, ServiceError> {
        let mut undo: Vec<(SecretKey, Option<SecretText>)> = Vec::new();
        for (kind, item) in [
            (SecretKind::Password, &plan.password),
            (SecretKind::SshPassphrase, &plan.ssh_passphrase),
        ] {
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
    pub(crate) async fn sweep_secrets(
        &self,
        id: &mirno_contracts::ConnectionId,
        homes: (SecretHome, SecretHome),
    ) {
        for (home, kind) in [
            (homes.0, SecretKind::Password),
            (homes.1, SecretKind::SshPassphrase),
        ] {
            if home != SecretHome::Keychain
                && self.secret_delete(SecretKey::new(id, kind)).await.is_err()
            {
                tracing::warn!("an obsolete stored secret could not be removed");
            }
        }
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

    /// Removes entries a saved change made obsolete.
    pub(crate) async fn delete_superseded(
        &self,
        id: &mirno_contracts::ConnectionId,
        plan: &ResolvedSecrets,
    ) {
        for (kind, item) in [
            (SecretKind::Password, &plan.password),
            (SecretKind::SshPassphrase, &plan.ssh_passphrase),
        ] {
            if item.delete_old && self.secret_delete(SecretKey::new(id, kind)).await.is_err() {
                tracing::warn!("an obsolete stored secret could not be removed");
            }
        }
    }

    /// Refuses before anything is written when the plan needs a credential store that is down.
    pub(crate) async fn require_storage_for(
        &self,
        plan: &ResolvedSecrets,
    ) -> Result<(), ServiceError> {
        if !plan.touches_store() {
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
        homes: (SecretHome, SecretHome),
        endpoint: &DraftEndpoint,
    ) -> (Credentials, SecretStates) {
        let expected = bindings(endpoint);
        let mut credentials = Credentials::default();
        let mut states = SecretStates {
            password: SecretState::NotSet,
            ssh_passphrase: SecretState::NotSet,
        };
        for (kind, home, expected) in [
            (SecretKind::Password, homes.0, expected.0),
            (SecretKind::SshPassphrase, homes.1, expected.1),
        ] {
            let (state, value) = match home {
                SecretHome::None => (SecretState::NotSet, None),
                SecretHome::Session => (SecretState::Missing, None),
                SecretHome::Keychain => self.read_secret(id, kind, expected.as_deref()).await,
            };
            match kind {
                SecretKind::Password => {
                    states.password = state;
                    credentials.password = value;
                }
                SecretKind::SshPassphrase => {
                    states.ssh_passphrase = state;
                    credentials.ssh_passphrase = value;
                }
            }
        }
        (credentials, states)
    }

    /// After a save that kept a stored secret the runtime could not load earlier, tries again
    /// now. The binding was checked by the plan, so a value that reads back is the right one.
    pub(crate) async fn reload_unloaded(
        &self,
        id: &mirno_contracts::ConnectionId,
        plan: &mut ResolvedSecrets,
    ) -> bool {
        let mut loaded = false;
        for (kind, item) in [
            (SecretKind::Password, &mut plan.password),
            (SecretKind::SshPassphrase, &mut plan.ssh_passphrase),
        ] {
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
