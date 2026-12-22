//! Turns what the person typed about secrets into a plan, and runs the plan against the
//! operating system's credential store.
//!
//! A secret exists in three places only: the setup request while it is handled, the credential
//! store, and the in-memory [`Credentials`] of a runtime that needs it to connect. It is never
//! put into a record, a log line, an audit event or an error.

use crate::{Service, runtime::ConnRuntime, util::invalid};
use mirno_contracts::{
    DraftEndpoint, DraftSecrets, DraftSshAuth, ErrorCode, NextAction, SecretChange, SecretState,
    SecretStates, SecretText, SecureStorage, ServiceError,
};
use mirno_drivers::{Credentials, Secret};
use mirno_store::{SecretError, SecretHome, SecretKey, SecretKind};
use std::sync::Arc;

use super::validate::ValidDraft;

/// What to do with one secret.
#[derive(Debug, Clone)]
pub(crate) struct Resolved {
    pub home: SecretHome,
    pub state: SecretState,
    /// The value a connection attempt uses.
    pub value: Option<Secret>,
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

/// What the stored secret belongs to. A stored secret is never carried to another server or user.
fn password_binding(endpoint: &DraftEndpoint) -> Option<(String, u16, String)> {
    match endpoint {
        DraftEndpoint::Sqlite { .. } => None,
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
            Some((server.host.to_lowercase(), server.port, server.user.clone()))
        }
    }
}

fn passphrase_binding(endpoint: &DraftEndpoint) -> Option<(String, u16, String, String)> {
    match endpoint {
        DraftEndpoint::Sqlite { .. } => None,
        DraftEndpoint::Postgres { server } | DraftEndpoint::Mysql { server } => {
            let ssh = server.ssh.as_ref()?;
            match &ssh.auth {
                DraftSshAuth::KeyFile { path } => Some((
                    ssh.host.to_lowercase(),
                    ssh.port,
                    ssh.user.clone(),
                    path.clone(),
                )),
                DraftSshAuth::Agent => None,
            }
        }
    }
}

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

#[expect(
    clippy::too_many_arguments,
    reason = "one decision with its inputs spelled out"
)]
fn resolve_one(
    what: &str,
    change: &SecretChange,
    old: Old,
    accepts_one: bool,
    bound_unchanged: bool,
    session_only: bool,
    max_chars: usize,
    refusal: &str,
) -> Result<Resolved, ServiceError> {
    let keep_old = |old: Old| Resolved {
        home: old.home,
        state: old.state,
        value: old.value,
        write: None,
        delete_old: false,
        changed: false,
    };
    match change {
        SecretChange::Keep => {
            if old.value.is_some() && !bound_unchanged {
                return Err(invalid(format!("Enter the {what} again. {refusal}")));
            }
            Ok(keep_old(old))
        }
        SecretChange::Clear => {
            let held = old.home != SecretHome::None;
            Ok(Resolved {
                home: SecretHome::None,
                state: SecretState::NotSet,
                value: None,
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
    let password_same = match (old_endpoint, password_binding(&draft.endpoint)) {
        (Some(old), Some(new)) => password_binding(old) == Some(new),
        (None, _) => true,
        (Some(_), None) => false,
    };
    let passphrase_same = match (old_endpoint, passphrase_binding(&draft.endpoint)) {
        (Some(old), Some(new)) => passphrase_binding(old) == Some(new),
        (None, _) => true,
        (Some(_), None) => false,
    };
    let password = resolve_one(
        "password",
        &secrets.password,
        old_of(existing, SecretKind::Password),
        draft.server().is_some(),
        password_same,
        session_only,
        max_chars,
        "The stored one belongs to another server or user.",
    )?;
    let ssh_passphrase = resolve_one(
        "SSH key passphrase",
        &secrets.ssh_passphrase,
        old_of(existing, SecretKind::SshPassphrase),
        passphrase_binding(&draft.endpoint).is_some(),
        passphrase_same,
        session_only,
        max_chars,
        "The stored one belongs to another SSH host, user or key.",
    )?;
    Ok(ResolvedSecrets {
        password,
        ssh_passphrase,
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
            let Some(value) = &item.write else { continue };
            let key = SecretKey::new(id, kind);
            let before = match self.secret_get(key.clone()).await {
                Ok(before) => before,
                Err(error) => {
                    self.undo_secrets(undo).await;
                    return Err(storage_error(&error));
                }
            };
            if let Err(error) = self.secret_set(key.clone(), value.clone()).await {
                self.undo_secrets(undo).await;
                return Err(storage_error(&error));
            }
            undo.push((key, before));
        }
        Ok(undo)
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

    /// Reads the stored secrets of a connection into memory. A secret that cannot be found makes
    /// its state `Missing`, so the connection says what is wrong instead of failing to log in.
    pub(crate) async fn load_secrets(
        &self,
        id: &mirno_contracts::ConnectionId,
        password: SecretHome,
        passphrase: SecretHome,
    ) -> (Credentials, SecretStates) {
        let mut credentials = Credentials::default();
        let mut states = SecretStates {
            password: SecretState::NotSet,
            ssh_passphrase: SecretState::NotSet,
        };
        for (kind, home) in [
            (SecretKind::Password, password),
            (SecretKind::SshPassphrase, passphrase),
        ] {
            let (state, value) = match home {
                SecretHome::None => (SecretState::NotSet, None),
                // A secret kept for one session does not survive a restart.
                SecretHome::Session => (SecretState::Missing, None),
                SecretHome::Keychain => match self.secret_get(SecretKey::new(id, kind)).await {
                    Ok(Some(value)) => (SecretState::Stored, Some(Secret::new(value.expose()))),
                    Ok(None) => (SecretState::Missing, None),
                    Err(_) => (SecretState::Missing, None),
                },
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
}
