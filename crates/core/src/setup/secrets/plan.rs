//! What happens to each secret of a connection, decided from what is held and what was typed.
//! Nothing here reads or writes the credential store.

use crate::{ChangeLogin, runtime::ConnRuntime, setup::validate::ValidDraft, util::invalid};
use mirno_contracts::{
    DraftEndpoint, DraftSecrets, DraftServer, DraftSshAuth, DraftTls, ErrorCode, SecretChange,
    SecretState, SecretStates, SecretText, ServiceError,
};
use mirno_drivers::{Credentials, Secret};
use mirno_store::{EachSecret, SecretHome, SecretKind};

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
pub(crate) struct SecretPlan(pub(super) EachSecret<Resolved>);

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
        DraftTls::Unencrypted => parts.push("unencrypted".to_owned()),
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
pub(super) fn binding(endpoint: &DraftEndpoint, kind: SecretKind) -> Option<String> {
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
