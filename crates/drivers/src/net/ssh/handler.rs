//! Host key pinning: the client side of the handshake.

use crate::DriverError;
use russh::{
    Preferred,
    client::Handler,
    keys::{
        Algorithm, EcdsaCurve, HashAlg, PublicKey, PublicKeyOrCertificate, ssh_key::Fingerprint,
    },
};
use std::{
    borrow::Cow,
    str::FromStr,
    sync::{Arc, Mutex, PoisonError},
};

use super::super::failure;

/// A host key as a person sees it before pinning it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKey {
    /// The key type as OpenSSH names it, such as `ssh-ed25519`.
    pub algorithm: String,
    /// `SHA256:<base64>`, as `ssh-keygen -l` prints it.
    pub fingerprint: String,
}

/// What the server presented, and whether it was the pinned key.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) key: HostKey,
    pub(super) kind: KeyKind,
    pub(super) matched: bool,
}

/// The families of host key a server may hold, in the order Mirno asks for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum KeyKind {
    Ed25519,
    Ecdsa,
    Rsa,
}

impl KeyKind {
    pub(super) const ALL: [Self; 3] = [Self::Ed25519, Self::Ecdsa, Self::Rsa];

    fn of(key: &PublicKey) -> Option<Self> {
        match key.algorithm() {
            Algorithm::Ed25519 => Some(Self::Ed25519),
            Algorithm::Ecdsa { .. } => Some(Self::Ecdsa),
            Algorithm::Rsa { .. } => Some(Self::Rsa),
            _ => None,
        }
    }

    fn algorithms(self) -> Vec<Algorithm> {
        match self {
            Self::Ed25519 => vec![Algorithm::Ed25519],
            Self::Ecdsa => [
                EcdsaCurve::NistP256,
                EcdsaCurve::NistP384,
                EcdsaCurve::NistP521,
            ]
            .into_iter()
            .map(|curve| Algorithm::Ecdsa { curve })
            .collect(),
            Self::Rsa => [HashAlg::Sha512, HashAlg::Sha256]
                .into_iter()
                .map(|hash| Algorithm::Rsa { hash: Some(hash) })
                .collect(),
        }
    }
}

/// The algorithms Mirno offers: no `ssh-rsa` (SHA-1), no DSA, no certificates, no SHA-1 MACs.
/// The probe and every connection use the same order, so a server with several host keys
/// presents the same one to both.
pub(super) fn preferred(kinds: &[KeyKind]) -> Preferred {
    let key: Vec<Algorithm> = kinds.iter().flat_map(|kind| kind.algorithms()).collect();
    Preferred {
        key: Cow::Owned(key),
        ..Preferred::DEFAULT
    }
}

/// Reads the pin. Empty, mistyped or non-canonical text is refused: there is no trust on first use.
pub(super) fn parse_pin(pin: &str) -> Result<Fingerprint, DriverError> {
    let fingerprint = Fingerprint::from_str(pin).map_err(|_| failure::host_key_pin_invalid())?;
    let canonical =
        matches!(fingerprint.algorithm(), HashAlg::Sha256) && fingerprint.to_string() == pin;
    if canonical {
        Ok(fingerprint)
    } else {
        Err(failure::host_key_pin_invalid())
    }
}

pub(crate) type SharedSeen = Arc<Mutex<Option<Seen>>>;

/// Accepts the one pinned key, or with no pin records the key and refuses to go on.
pub(crate) struct HostKeyHandler {
    expected: Option<Fingerprint>,
    seen: SharedSeen,
}

impl HostKeyHandler {
    pub(super) fn new(expected: Option<Fingerprint>) -> (Self, SharedSeen) {
        let seen = SharedSeen::default();
        (
            Self {
                expected,
                seen: Arc::clone(&seen),
            },
            seen,
        )
    }
}

impl Handler for HostKeyHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = server_public_key else {
            return Ok(false);
        };
        let Some(kind) = KeyKind::of(key) else {
            return Ok(false);
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256);
        let matched = self
            .expected
            .as_ref()
            .is_some_and(|expected| *expected == fingerprint);
        let seen = Seen {
            key: HostKey {
                algorithm: key.algorithm().as_str().to_owned(),
                fingerprint: fingerprint.to_string(),
            },
            kind,
            matched,
        };
        *self.seen.lock().unwrap_or_else(PoisonError::into_inner) = Some(seen);
        Ok(matched)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    const GOOD: &str = "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s";

    #[test]
    fn a_pin_is_exactly_what_openssh_prints() {
        assert!(parse_pin(GOOD).is_ok());
        for bad in [
            "",
            " ",
            "SHA256:",
            "uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
            "sha256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
            "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s ",
            " SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
            "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s=",
            "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2",
            "SHA256:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2t",
            "MD5:00:11:22:33:44:55:66:77:88:99:aa:bb:cc:dd:ee:ff",
            "SHA512:uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
        ] {
            let error = parse_pin(bad).expect_err(bad);
            assert!(error.message.contains("pinned"), "{bad}");
        }
    }

    #[test]
    fn no_algorithm_with_sha1_is_offered_for_host_keys() {
        let all = preferred(&KeyKind::ALL);
        assert!(!all.key.contains(&Algorithm::Rsa { hash: None }));
        assert_eq!(all.key.first(), Some(&Algorithm::Ed25519));
        assert!(all.key.iter().any(|a| matches!(a, Algorithm::Ecdsa { .. })));
        assert!(all.mac.iter().all(|name| !name.as_ref().contains("sha1")));
        assert!(all.kex.iter().all(|name| !name.as_ref().contains("sha1")));
    }
}
