//! A TLS server with certificates made on the spot.

use rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    date_time_ymd,
};
use rustls::{
    ServerConfig,
    crypto::ring,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};
use std::{net::SocketAddr, path::Path, sync::Arc};
use tokio::{io::AsyncWriteExt, net::TcpListener, task::JoinHandle};
use tokio_rustls::TlsAcceptor;

/// A certificate authority that can sign server certificates.
pub(in crate::net) struct Authority {
    params: CertificateParams,
    key: KeyPair,
}

pub(in crate::net) struct Issued {
    pub(in crate::net) certificate: CertificateDer<'static>,
    pub(in crate::net) key: PrivateKeyDer<'static>,
}

impl Authority {
    pub(in crate::net) fn new(name: &str) -> Self {
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        Self {
            params,
            key: KeyPair::generate().expect("a key"),
        }
    }

    pub(in crate::net) fn write_pem(&self, path: &Path) {
        let certificate = self.params.self_signed(&self.key).expect("a certificate");
        std::fs::write(path, certificate.pem()).expect("writable");
    }

    pub(in crate::net) fn issue(&self, names: &[&str]) -> Issued {
        self.issue_between(names, None)
    }

    /// A certificate that expired on the first of January 2020.
    pub(in crate::net) fn issue_expired(&self, names: &[&str]) -> Issued {
        self.issue_between(names, Some((2019, 2020)))
    }

    /// A certificate that becomes valid on the first of January 2100.
    pub(in crate::net) fn issue_future(&self, names: &[&str]) -> Issued {
        self.issue_between(names, Some((2100, 2101)))
    }

    fn issue_between(&self, names: &[&str], years: Option<(i32, i32)>) -> Issued {
        let mut params = CertificateParams::new(
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>(),
        )
        .expect("names");
        params
            .distinguished_name
            .push(DnType::CommonName, "Mirno test server");
        if let Some((from, to)) = years {
            params.not_before = date_time_ymd(from, 1, 1);
            params.not_after = date_time_ymd(to, 1, 1);
        }
        let key = KeyPair::generate().expect("a key");
        let issuer = Issuer::from_params(&self.params, &self.key);
        let certificate = params.signed_by(&key, &issuer).expect("a certificate");
        Issued {
            certificate: certificate.der().clone(),
            key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
        }
    }
}

/// Completes the handshake, then sends a greeting and closes.
pub(in crate::net) struct TlsServer {
    pub(in crate::net) address: SocketAddr,
    _task: JoinHandle<()>,
}

impl Drop for TlsServer {
    fn drop(&mut self) {
        self._task.abort();
    }
}

pub(in crate::net) const GREETING: &[u8] = b"hello from tls";

pub(in crate::net) async fn serve(issued: Issued) -> TlsServer {
    let config = ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![issued.certificate], issued.key)
        .expect("a certificate");
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
    let address = listener.local_addr().expect("an address");
    let task = tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                if let Ok(mut stream) = acceptor.accept(socket).await {
                    let _ = stream.write_all(GREETING).await;
                    let _ = stream.shutdown().await;
                }
            });
        }
    });
    TlsServer {
        address,
        _task: task,
    }
}

#[expect(deprecated, reason = "the ring provider has no post-quantum groups")]
fn provider() -> rustls::crypto::CryptoProvider {
    ring::default_provider()
}
