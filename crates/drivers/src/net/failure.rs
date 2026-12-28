//! What a person reads when a connection fails. No host, user name, path or secret appears here.

use crate::{DriverError, FailureCategory};
use mirno_contracts::ErrorCode;
use rustls::{CertificateError, Error as TlsError};
use std::io;

/// Which machine a message is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Hop {
    Server,
    SshHost,
}

impl Hop {
    fn category(self) -> FailureCategory {
        match self {
            Self::Server => FailureCategory::Transport,
            Self::SshHost => FailureCategory::Ssh,
        }
    }

    fn noun(self) -> &'static str {
        match self {
            Self::Server => "server",
            Self::SshHost => "SSH host",
        }
    }
}

fn failed(message: impl Into<String>) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message).in_category(FailureCategory::Transport)
}

fn ssh_failed(message: impl Into<String>) -> DriverError {
    failed(message).in_category(FailureCategory::Ssh)
}

fn tls_failed(message: impl Into<String>) -> DriverError {
    failed(message).in_category(FailureCategory::Tls)
}

pub(super) fn name_not_found(hop: Hop) -> DriverError {
    failed(format!(
        "The {} name could not be found. Check the host name.",
        hop.noun()
    ))
    .in_category(hop.category())
}

pub(super) fn not_on_this_machine(hop: Hop) -> DriverError {
    failed(format!(
        "The {} name does not point to this machine, so Mirno does not connect. Enter the address of the {} instead.",
        hop.noun(),
        hop.noun()
    ))
    .in_category(hop.category())
}

pub(super) fn timed_out(hop: Hop) -> DriverError {
    DriverError::new(
        ErrorCode::TimedOut,
        format!("The {} did not answer in time.", hop.noun()),
    )
    .in_category(hop.category())
}

pub(super) fn dropped(hop: Hop) -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        format!("The connection to the {} was lost.", hop.noun()),
    )
    .in_category(hop.category())
    .session_lost()
}

/// A failed connect or read, told by what the operating system reported.
pub(super) fn io_failure(error: &io::Error, hop: Hop) -> DriverError {
    use io::ErrorKind::{
        BrokenPipe, ConnectionAborted, ConnectionRefused, ConnectionReset, HostUnreachable,
        NetworkUnreachable, TimedOut, UnexpectedEof,
    };
    let noun = hop.noun();
    let told = match error.kind() {
        ConnectionRefused => failed(format!(
            "The {noun} refused the connection. Check the port and that it is running."
        )),
        TimedOut => timed_out(hop),
        HostUnreachable | NetworkUnreachable => failed(format!(
            "The {noun} cannot be reached from this computer. Check your network."
        )),
        ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof => dropped(hop),
        _ => failed(format!("The {noun} could not be reached.")),
    };
    told.in_category(hop.category())
}

pub(super) fn host_key_changed() -> DriverError {
    DriverError::new(
        ErrorCode::IdentityMismatch,
        "The SSH host key is not the one pinned for this connection. Continue only if you changed the host.",
    )
    .in_category(FailureCategory::Ssh)
}

pub(super) fn host_key_pin_invalid() -> DriverError {
    ssh_failed("The pinned SSH host key is missing or malformed. Pin the host key again.")
}

pub(super) fn ssh_protocol(error: &russh::Error) -> DriverError {
    use russh::Error as Ssh;
    let told = match error {
        Ssh::NoCommonAlgo { .. } | Ssh::UnknownAlgo | Ssh::Kex | Ssh::KexInit => failed(
            "The SSH host and Mirno share no secure algorithm. The host needs a newer SSH setup.",
        ),
        Ssh::Version => failed("The SSH host did not answer like an SSH server."),
        Ssh::IO(error) => io_failure(error, Hop::SshHost),
        Ssh::ConnectionTimeout | Ssh::KeepaliveTimeout | Ssh::InactivityTimeout => {
            timed_out(Hop::SshHost)
        }
        Ssh::HUP | Ssh::Disconnect | Ssh::SendError | Ssh::Join(_) => dropped(Hop::SshHost),
        _ => failed("The SSH connection could not be set up."),
    };
    told.in_category(FailureCategory::Ssh)
}

pub(super) fn ssh_login_refused() -> DriverError {
    ssh_failed("The SSH host refused the login. Check the user name and the key.")
}

/// The agent holds more keys than a host lets anyone try.
pub(super) fn ssh_login_refused_after(tried: usize, held: usize) -> DriverError {
    ssh_failed(format!(
        "The SSH host refused the login. Mirno tried the first {tried} of the {held} keys in the SSH agent. Choose a key file instead."
    ))
}

pub(super) fn ssh_cannot_reach_server() -> DriverError {
    ssh_failed(
        "The SSH host could not reach the database. Check the host name and port as the SSH host sees them.",
    )
}

pub(super) fn key_file_unreadable() -> DriverError {
    ssh_failed("The SSH key file could not be read. Check that it exists and that you may read it.")
}

pub(super) fn key_file_unsupported() -> DriverError {
    ssh_failed("The SSH key file is not a private key that Mirno can use.")
}

pub(super) fn key_encryption_unsupported() -> DriverError {
    ssh_failed(
        "The SSH key file is encrypted in an old format that Mirno cannot read. Save the key again with ssh-keygen -p.",
    )
}

pub(super) fn passphrase_needed() -> DriverError {
    ssh_failed("The SSH key is protected by a passphrase. Enter it for this connection.")
}

pub(super) fn passphrase_wrong() -> DriverError {
    ssh_failed("The passphrase for the SSH key is wrong.")
}

pub(super) fn agent_not_running() -> DriverError {
    ssh_failed("No SSH agent is running. Start one, or choose a key file.")
}

pub(super) fn agent_has_no_keys() -> DriverError {
    ssh_failed("The SSH agent holds no key that Mirno can use. Add one with ssh-add.")
}

pub(super) fn agent_failed() -> DriverError {
    ssh_failed("The SSH agent did not answer properly.")
}

pub(super) fn weak_signatures_only() -> DriverError {
    ssh_failed(
        "The SSH host accepts only RSA keys with SHA-1 signatures, which Mirno does not use.",
    )
}

pub(super) fn ca_file_unreadable() -> DriverError {
    tls_failed(
        "The certificate authority file could not be read. Check that it exists and that you may read it.",
    )
}

pub(super) fn ca_file_empty() -> DriverError {
    tls_failed("The certificate authority file holds no usable certificate.")
}

pub(super) fn server_name_invalid() -> DriverError {
    tls_failed("The server name is not a valid host name.")
}

pub(super) fn route_unavailable() -> DriverError {
    ssh_failed(
        "This connection cannot be limited to Mirno on this computer, so the SSH tunnel is off for this driver.",
    )
}

/// The server answered that it has no TLS. Someone on the way can answer that too, so Mirno never
/// goes on without encryption by itself.
pub(crate) fn tls_not_offered(tunnelled: bool) -> DriverError {
    tls_failed(if tunnelled {
        "This server does not offer encryption. When it runs on the SSH host itself, use localhost as the host and choose no encryption. Otherwise turn on TLS on the server, or choose to connect unencrypted."
    } else {
        "This server does not offer encryption. Turn on TLS on the server, use an SSH tunnel, or choose to connect unencrypted."
    })
}

/// The MySQL server asked for the password itself on a connection that others can read.
pub(super) fn password_exposed(tunnelled: bool) -> DriverError {
    failed(if tunnelled {
        "The server asked for the password in a way that is safe only with encryption, so Mirno did not send it. SSH encrypts only the way to its host. Turn on TLS on the server."
    } else {
        "The server asked for the password in a way that is safe only with encryption, so Mirno did not send it. Turn on TLS on the server, or use an SSH tunnel to it."
    })
    .in_category(FailureCategory::Login)
}

/// The same for a connection that needs a local route to keep the password safe.
pub(super) fn guard_unavailable() -> DriverError {
    failed(
        "Mirno cannot keep the password safe without encryption on this computer, so it did not connect. Turn on TLS for the server.",
    )
}

/// The reason a certificate or handshake was refused.
pub(crate) fn tls_error(error: &TlsError) -> DriverError {
    let message = match error {
        TlsError::InvalidCertificate(reason) => match reason {
            CertificateError::UnknownIssuer => {
                "The server's certificate is not trusted. Choose the certificate authority file that signed it."
            }
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                "The server's certificate is for another name than the one configured. Check the host name."
            }
            CertificateError::Expired | CertificateError::ExpiredContext { .. } => {
                "The server's certificate has expired. Ask its owner to renew it."
            }
            CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
                "The server's certificate is not valid yet. Check the clock on this computer."
            }
            CertificateError::Revoked => "The server's certificate has been revoked.",
            _ => "The server's certificate could not be verified.",
        },
        _ => "The secure connection to the server could not be set up.",
    };
    tls_failed(message)
}

/// Maps a failure from a TLS handshake to a reason a person can act on.
///
/// The error is the `io::Error` that `tokio-rustls` returns, which carries the `rustls` error.
/// Returns `None` for every other `io::Error`, so a driver can go on with its own mapping.
pub(crate) fn tls_failure(error: &io::Error) -> Option<DriverError> {
    let mut source: Option<&(dyn std::error::Error + 'static)> = error.get_ref().map(|e| e as _);
    while let Some(current) = source {
        if let Some(tls) = current.downcast_ref::<TlsError>() {
            return Some(tls_error(tls));
        }
        source = current.source();
    }
    None
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn a_failed_handshake_is_told_by_its_cause() {
        let cases = [
            (CertificateError::UnknownIssuer, "not trusted"),
            (CertificateError::NotValidForName, "another name"),
            (CertificateError::Expired, "expired"),
            (CertificateError::NotValidYet, "not valid yet"),
            (CertificateError::BadSignature, "could not be verified"),
        ];
        for (cause, words) in cases {
            let error = io::Error::new(
                io::ErrorKind::InvalidData,
                TlsError::InvalidCertificate(cause),
            );
            let mapped = tls_failure(&error).expect("a TLS error");
            assert!(mapped.message.contains(words), "{}", mapped.message);
            assert_eq!(mapped.code, ErrorCode::ConnectionFailed);
            assert_eq!(mapped.category, FailureCategory::Tls);
        }
    }

    #[test]
    fn each_failure_names_the_hop_it_is_about() {
        assert_eq!(
            name_not_found(Hop::Server).category,
            FailureCategory::Transport
        );
        assert_eq!(timed_out(Hop::SshHost).category, FailureCategory::Ssh);
        assert_eq!(
            io_failure(
                &io::Error::from(io::ErrorKind::ConnectionRefused),
                Hop::SshHost
            )
            .category,
            FailureCategory::Ssh
        );
        assert_eq!(ssh_login_refused().category, FailureCategory::Ssh);
        assert_eq!(host_key_changed().category, FailureCategory::Ssh);
        assert_eq!(
            ssh_protocol(&russh::Error::Kex).category,
            FailureCategory::Ssh
        );
        assert_eq!(ca_file_unreadable().category, FailureCategory::Tls);
        assert_eq!(route_unavailable().category, FailureCategory::Ssh);
    }

    #[test]
    fn only_tls_errors_are_claimed() {
        assert!(tls_failure(&io::Error::from(io::ErrorKind::ConnectionReset)).is_none());
        assert!(tls_failure(&io::Error::other("plain text")).is_none());
        let other = io::Error::new(io::ErrorKind::InvalidData, TlsError::DecryptError);
        let mapped = tls_failure(&other).expect("a TLS error");
        assert!(mapped.message.contains("secure connection"));
    }

    #[test]
    fn messages_hold_no_endpoint_user_path_or_secret() {
        let errors = [
            name_not_found(Hop::Server),
            timed_out(Hop::SshHost),
            dropped(Hop::Server),
            io_failure(
                &io::Error::from(io::ErrorKind::ConnectionRefused),
                Hop::Server,
            ),
            host_key_changed(),
            host_key_pin_invalid(),
            ssh_protocol(&russh::Error::Kex),
            ssh_login_refused(),
            ssh_cannot_reach_server(),
            key_file_unreadable(),
            ssh_login_refused_after(5, 7),
            key_file_unsupported(),
            key_encryption_unsupported(),
            passphrase_needed(),
            passphrase_wrong(),
            agent_not_running(),
            agent_has_no_keys(),
            agent_failed(),
            weak_signatures_only(),
            ca_file_unreadable(),
            ca_file_empty(),
            server_name_invalid(),
            route_unavailable(),
        ];
        for error in errors {
            for forbidden in ["/", "\\", "@", "~", "127.0.0.1"] {
                assert!(!error.message.contains(forbidden), "{}", error.message);
            }
        }
    }
}
