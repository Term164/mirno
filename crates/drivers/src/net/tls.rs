//! Client TLS settings. The certificate and the host name are always verified.

use super::{failure, limits::CA_FILE_MAX_BYTES};
use crate::{DriverError, ServerEndpoint, TlsPolicy};
use rustls::{
    ClientConfig, RootCertStore,
    crypto::ring,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use std::{fs, io::Read, path::Path, sync::Arc};

/// The settings for the TLS handshake, or `None` when the policy is no encryption on this machine.
///
/// The provider is `ring`, chosen here, so the result does not depend on what another crate
/// installed as the process default.
#[expect(
    deprecated,
    reason = "the ring provider has no post-quantum groups, which only aws-lc offers"
)]
pub(crate) fn tls_config(
    server: &ServerEndpoint,
) -> Result<Option<Arc<ClientConfig>>, DriverError> {
    let TlsPolicy::Verify { ca_file } = &server.tls else {
        return Ok(None);
    };
    let roots = match ca_file {
        Some(path) => roots_from_file(path)?,
        None => RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        },
    };
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|_| failure::tls_error(&rustls::Error::HandshakeNotComplete))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Some(Arc::new(config)))
}

/// The name the certificate must be valid for: always the configured host, never the address
/// the traffic happens to be sent to.
pub(crate) fn server_name(server: &ServerEndpoint) -> Result<ServerName<'static>, DriverError> {
    let host = server.host.trim_start_matches('[').trim_end_matches(']');
    ServerName::try_from(host.to_owned()).map_err(|_| failure::server_name_invalid())
}

fn roots_from_file(path: &Path) -> Result<RootCertStore, DriverError> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(CA_FILE_MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| failure::ca_file_unreadable())?;
    if bytes.len() as u64 > CA_FILE_MAX_BYTES {
        return Err(failure::ca_file_unreadable());
    }
    let certificates = CertificateDer::pem_slice_iter(&bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| failure::ca_file_empty())?;
    let mut roots = RootCertStore::empty();
    let (added, _ignored) = roots.add_parsable_certificates(certificates);
    if added == 0 {
        return Err(failure::ca_file_empty());
    }
    Ok(roots)
}
