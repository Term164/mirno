//! A throwaway certificate authority and a server certificate for it.

use super::SERVER_HOST;
use std::{fs, path::Path};

pub(super) fn write_certificates(
    dir: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    };
    let authority = |name: &str| -> Result<(CertificateParams, KeyPair), rcgen::Error> {
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        Ok((params, KeyPair::generate()?))
    };
    let (ca, ca_key) = authority("Mirno fixture authority")?;
    fs::write(dir.join("ca.pem"), ca.self_signed(&ca_key)?.pem())?;
    let (other, other_key) = authority("Mirno unrelated authority")?;
    fs::write(
        dir.join("other-ca.pem"),
        other.self_signed(&other_key)?.pem(),
    )?;

    let mut server = CertificateParams::new(vec![SERVER_HOST.to_owned()])?;
    server
        .distinguished_name
        .push(DnType::CommonName, "Mirno fixture server");
    let server_key = KeyPair::generate()?;
    let certificate = server.signed_by(&server_key, &Issuer::new(ca, ca_key))?;
    fs::write(dir.join("server.pem"), certificate.pem())?;
    fs::write(dir.join("server.key"), server_key.serialize_pem())?;
    Ok(())
}
