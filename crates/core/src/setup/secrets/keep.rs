//! Carries out a plan in the operating system's credential store, and reads from it.

use super::plan::{Held, SecretPlan, binding};
use crate::Service;
use mirno_contracts::{
    ConnectionId, DraftEndpoint, ErrorCode, NextAction, SecretState, SecretText, SecureStorage,
    ServiceError,
};
use mirno_drivers::Secret;
use mirno_store::{EachSecret, SecretError, SecretHome, SecretKey, SecretKind, seal, unseal};
use std::sync::Arc;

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
        id: &ConnectionId,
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
        id: &ConnectionId,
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
        id: &ConnectionId,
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
    pub(crate) fn sweep_removed_connections(self: &Arc<Self>, removed: Vec<ConnectionId>) {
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
    pub(crate) async fn delete_superseded(&self, id: &ConnectionId, plan: &SecretPlan) {
        for (kind, item) in plan.0.iter() {
            if item.delete_old && self.secret_delete(SecretKey::new(id, kind)).await.is_err() {
                tracing::warn!("an obsolete stored secret could not be removed");
            }
        }
    }

    /// Refuses before anything is written when the plan needs a credential store that is down.
    pub(crate) async fn require_storage_for(&self, plan: &SecretPlan) -> Result<(), ServiceError> {
        if plan.writes_to_store() {
            self.require_storage().await
        } else {
            Ok(())
        }
    }

    /// Refuses when the credential store cannot take a secret now.
    pub(crate) async fn require_storage(&self) -> Result<(), ServiceError> {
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
        id: &ConnectionId,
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
        id: &ConnectionId,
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
    pub(crate) async fn reload_unloaded(&self, id: &ConnectionId, plan: &mut SecretPlan) -> bool {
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
