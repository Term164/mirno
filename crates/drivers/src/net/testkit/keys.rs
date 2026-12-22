//! Key files made by `ssh-keygen`, as a person would have them.

use russh::keys::{PrivateKey, PublicKey, load_secret_key};
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Debug, Clone, Copy)]
pub(in crate::net) enum Kind {
    Ed25519,
    Ecdsa,
    Rsa,
}

impl Kind {
    fn arguments(self) -> &'static [&'static str] {
        match self {
            Self::Ed25519 => &["-t", "ed25519"],
            Self::Ecdsa => &["-t", "ecdsa", "-b", "256"],
            Self::Rsa => &["-t", "rsa", "-b", "2048"],
        }
    }
}

/// Writes a key pair to `dir/name` and `dir/name.pub`. `format` is `None` for the OpenSSH format
/// or `Some("PKCS8")`.
pub(in crate::net) fn generate(
    dir: &Path,
    name: &str,
    kind: Kind,
    passphrase: &str,
    format: Option<&str>,
) -> PathBuf {
    let path = dir.join(name);
    let mut command = Command::new("ssh-keygen");
    command.args(["-q", "-N", passphrase, "-C", "mirno-test", "-f"]);
    command.arg(&path);
    command.args(kind.arguments());
    if let Some(format) = format {
        command.args(["-m", format]);
    }
    let status = command.status().expect("ssh-keygen must be installed");
    assert!(status.success(), "ssh-keygen failed");
    path
}

pub(in crate::net) fn private(path: &Path, passphrase: Option<&str>) -> PrivateKey {
    load_secret_key(path, passphrase).expect("a key ssh-keygen wrote")
}

/// A PKCS#8 key made by `openssl genpkey`, as most tools other than OpenSSH write them. With a
/// passphrase the file is an `ENCRYPTED PRIVATE KEY`.
pub(in crate::net) fn generate_pkcs8(
    dir: &Path,
    name: &str,
    kind: Kind,
    passphrase: &str,
) -> PathBuf {
    let path = dir.join(name);
    let mut command = Command::new("openssl");
    command.arg("genpkey").arg("-out").arg(&path);
    match kind {
        Kind::Ed25519 => command.args(["-algorithm", "ED25519"]),
        Kind::Ecdsa => command.args(["-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:P-256"]),
        Kind::Rsa => command.args(["-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048"]),
    };
    if !passphrase.is_empty() {
        command
            .args(["-aes-256-cbc", "-pass"])
            .arg(format!("pass:{passphrase}"));
    }
    let status = command.status().expect("openssl must be installed");
    assert!(status.success(), "openssl failed");
    path
}

pub(in crate::net) fn public(path: &Path) -> PublicKey {
    private(path, None).public_key().clone()
}

/// `SHA256:<base64>`, exactly as `ssh-keygen -l` prints it.
pub(in crate::net) fn fingerprint_of(key: &PublicKey) -> String {
    key.fingerprint(russh::keys::HashAlg::Sha256).to_string()
}

/// A private key as `ssh-keygen -l` reports its fingerprint, to compare with our own.
pub(in crate::net) fn fingerprint_by_tool(path: &Path) -> String {
    let output = Command::new("ssh-keygen")
        .args(["-l", "-E", "sha256", "-f"])
        .arg(path)
        .output()
        .expect("ssh-keygen must be installed");
    String::from_utf8(output.stdout)
        .expect("text")
        .split_whitespace()
        .nth(1)
        .expect("a fingerprint")
        .to_owned()
}
