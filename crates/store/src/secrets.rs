//! Where passwords and SSH passphrases live: the operating system's credential store.
//!
//! Nothing in this crate ever writes a secret to the metadata file, a log line or an error. The
//! trait is small on purpose. [`MemorySecrets`] serves tests and the development bridge, which
//! must never touch the credential store of the machine they run on. The operating system
//! implementation, `KeyringStore`, is behind the `os-keyring` feature that only the desktop app
//! turns on, so no other build can even link it.

use mirno_contracts::{ConnectionId, SecretText};
use std::{
    collections::HashMap,
    fmt,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKind {
    Password,
    /// Of the account that makes approved changes.
    ChangePassword,
    SshPassphrase,
}

impl SecretKind {
    fn label(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::ChangePassword => "change-password",
            Self::SshPassphrase => "ssh-passphrase",
        }
    }
}

/// One thing for each secret a connection can have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EachSecret<T> {
    pub password: T,
    pub change_password: T,
    pub ssh_passphrase: T,
}

impl<T> EachSecret<T> {
    pub fn from_fn(mut make: impl FnMut(SecretKind) -> T) -> Self {
        Self {
            password: make(SecretKind::Password),
            change_password: make(SecretKind::ChangePassword),
            ssh_passphrase: make(SecretKind::SshPassphrase),
        }
    }

    pub fn try_from_fn<E>(mut make: impl FnMut(SecretKind) -> Result<T, E>) -> Result<Self, E> {
        Ok(Self {
            password: make(SecretKind::Password)?,
            change_password: make(SecretKind::ChangePassword)?,
            ssh_passphrase: make(SecretKind::SshPassphrase)?,
        })
    }

    pub fn get(&self, kind: SecretKind) -> &T {
        match kind {
            SecretKind::Password => &self.password,
            SecretKind::ChangePassword => &self.change_password,
            SecretKind::SshPassphrase => &self.ssh_passphrase,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (SecretKind, &T)> {
        [
            (SecretKind::Password, &self.password),
            (SecretKind::ChangePassword, &self.change_password),
            (SecretKind::SshPassphrase, &self.ssh_passphrase),
        ]
        .into_iter()
    }

    pub fn iter_mut(&mut self) -> impl Iterator<Item = (SecretKind, &mut T)> {
        [
            (SecretKind::Password, &mut self.password),
            (SecretKind::ChangePassword, &mut self.change_password),
            (SecretKind::SshPassphrase, &mut self.ssh_passphrase),
        ]
        .into_iter()
    }
}

/// Names one secret. Never holds the secret itself.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SecretKey {
    /// The key that seals messages and SQL in the metadata file.
    Content,
    Connection {
        connection_id: ConnectionId,
        kind: SecretKind,
    },
}

impl SecretKey {
    #[must_use]
    pub fn new(connection_id: &ConnectionId, kind: SecretKind) -> Self {
        Self::Connection {
            connection_id: connection_id.clone(),
            kind,
        }
    }

    /// The account name used in the credential store.
    #[must_use]
    pub fn account(&self) -> String {
        match self {
            Self::Content => "content-key".to_owned(),
            Self::Connection {
                connection_id,
                kind,
            } => format!("{connection_id}/{}", kind.label()),
        }
    }
}

/// Why the credential store could not be used. The text is safe to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecretError {
    /// There is no usable store, for example no running Secret Service or a locked keychain.
    Unavailable(String),
    Failed(String),
}

impl fmt::Display for SecretError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(reason) | Self::Failed(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for SecretError {}

/// A blocking credential store. Callers run it off the async threads.
pub trait SecretStore: Send + Sync {
    /// Ok when the store can be used right now.
    ///
    /// # Errors
    /// Returns [`SecretError::Unavailable`] with a readable reason.
    fn status(&self) -> Result<(), SecretError>;
    /// # Errors
    /// Returns an error when the store cannot be read. A missing entry is `Ok(None)`.
    fn get(&self, key: &SecretKey) -> Result<Option<SecretText>, SecretError>;
    /// # Errors
    /// Returns an error when the value could not be stored.
    fn set(&self, key: &SecretKey, value: &SecretText) -> Result<(), SecretError>;
    /// Deleting an entry that does not exist succeeds.
    ///
    /// # Errors
    /// Returns an error when the store cannot be written.
    fn delete(&self, key: &SecretKey) -> Result<(), SecretError>;
}

/// Holds secrets in this process only. For tests and the development bridge.
#[derive(Default)]
pub struct MemorySecrets {
    entries: Mutex<HashMap<SecretKey, SecretText>>,
    unavailable: AtomicBool,
}

impl MemorySecrets {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes every call fail the way a locked or missing credential store does.
    pub fn set_unavailable(&self, unavailable: bool) {
        self.unavailable.store(unavailable, Ordering::SeqCst);
    }

    /// How many secrets of connections are held. Tests use it to see that deleting really deletes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys()
            .filter(|key| matches!(key, SecretKey::Connection { .. }))
            .count()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn check(&self) -> Result<(), SecretError> {
        if self.unavailable.load(Ordering::SeqCst) {
            Err(SecretError::Unavailable(UNAVAILABLE.to_owned()))
        } else {
            Ok(())
        }
    }
}

const SEAL_TAG: &str = "mirno-secret-v1";

/// What goes into the credential store: the secret together with the binding it was entered for.
/// The binding never contains a newline, and the secret is last, so it may.
#[must_use]
pub fn seal(binding: &str, secret: &SecretText) -> SecretText {
    SecretText::new(format!("{SEAL_TAG}\n{binding}\n{}", secret.expose()))
}

/// Splits what [`seal`] made into its binding and secret. `None` for anything else, which the
/// caller treats as missing.
#[must_use]
pub fn unseal(sealed: &SecretText) -> Option<(String, SecretText)> {
    let mut parts = sealed.expose().splitn(3, '\n');
    if parts.next()? != SEAL_TAG {
        return None;
    }
    let binding = parts.next()?.to_owned();
    Some((binding, SecretText::new(parts.next()?)))
}

const UNAVAILABLE: &str = "The system's credential store is not available.";

impl SecretStore for MemorySecrets {
    fn status(&self) -> Result<(), SecretError> {
        self.check()
    }

    fn get(&self, key: &SecretKey) -> Result<Option<SecretText>, SecretError> {
        self.check()?;
        Ok(self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(key)
            .cloned())
    }

    fn set(&self, key: &SecretKey, value: &SecretText) -> Result<(), SecretError> {
        self.check()?;
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.clone(), value.clone());
        Ok(())
    }

    fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
        self.check()?;
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(key);
        Ok(())
    }
}

#[cfg(feature = "os-keyring")]
pub use os::KeyringStore;

#[cfg(feature = "os-keyring")]
mod os {
    use super::{SecretError, SecretKey, SecretStore, UNAVAILABLE};
    use mirno_contracts::SecretText;

    /// Account used to ask whether the store works, without writing anything.
    const PROBE_ACCOUNT: &str = "availability-probe";

    /// Apple Keychain, Windows Credential Manager or the Linux Secret Service.
    pub struct KeyringStore {
        service: String,
    }

    impl KeyringStore {
        /// `service` names Mirno's entries in the credential store.
        #[must_use]
        pub fn new(service: impl Into<String>) -> Self {
            Self {
                service: service.into(),
            }
        }

        fn entry(&self, account: &str) -> Result<keyring::Entry, SecretError> {
            keyring::Entry::new(&self.service, account).map_err(|error| map_error(&error))
        }
    }

    /// Keeps the text fixed. Platform errors can name services and accounts, never values, but the
    /// person needs a sentence, not a platform message.
    pub(super) fn map_error(error: &keyring::Error) -> SecretError {
        match error {
            keyring::Error::NoDefaultStore
            | keyring::Error::NoStorageAccess(_)
            | keyring::Error::PlatformFailure(_) => {
                SecretError::Unavailable(UNAVAILABLE.to_owned())
            }
            keyring::Error::TooLong(..) | keyring::Error::Invalid(..) => {
                SecretError::Failed("The credential store refused this value.".to_owned())
            }
            _ => SecretError::Failed("The credential store could not be used.".to_owned()),
        }
    }

    impl SecretStore for KeyringStore {
        fn status(&self) -> Result<(), SecretError> {
            match self.entry(PROBE_ACCOUNT)?.get_password() {
                Ok(_) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(map_error(&error)),
            }
        }

        fn get(&self, key: &SecretKey) -> Result<Option<SecretText>, SecretError> {
            match self.entry(&key.account())?.get_password() {
                Ok(value) => Ok(Some(SecretText::new(value))),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(error) => Err(map_error(&error)),
            }
        }

        fn set(&self, key: &SecretKey, value: &SecretText) -> Result<(), SecretError> {
            self.entry(&key.account())?
                .set_password(value.expose())
                .map_err(|error| map_error(&error))
        }

        fn delete(&self, key: &SecretKey) -> Result<(), SecretError> {
            match self.entry(&key.account())?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(error) => Err(map_error(&error)),
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn platform(text: &str) -> keyring::Error {
            keyring::Error::PlatformFailure(text.into())
        }

        #[test]
        fn platform_errors_become_fixed_sentences_without_their_details() {
            let detail = "service mirno account con_1/password user alice";
            for error in [
                platform(detail),
                keyring::Error::NoStorageAccess(detail.into()),
                keyring::Error::NoDefaultStore,
            ] {
                let mapped = map_error(&error);
                assert!(matches!(mapped, SecretError::Unavailable(_)));
                assert!(!mapped.to_string().contains("alice"));
            }
            for error in [
                keyring::Error::TooLong("account".into(), 3),
                keyring::Error::Invalid("service".into(), detail.into()),
            ] {
                let mapped = map_error(&error);
                assert!(matches!(mapped, SecretError::Failed(_)));
                assert!(!mapped.to_string().contains("alice"));
            }
            let other = map_error(&keyring::Error::BadStoreFormat(detail.into()));
            assert!(!other.to_string().contains("alice"));
        }
    }
}
