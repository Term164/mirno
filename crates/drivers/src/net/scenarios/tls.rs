use super::endpoint;
use crate::net::{
    server_name,
    testkit::tls_server::{self, Authority, GREETING},
    tls_config, tls_error, tls_failure,
};
use crate::{DriverError, TlsPolicy};
use mirno_contracts::ErrorCode;
use std::path::Path;
use tokio::{io::AsyncReadExt, net::TcpStream};
use tokio_rustls::TlsConnector;

fn verify(host: &str, port: u16, ca_file: Option<&Path>) -> crate::ServerEndpoint {
    let mut server = endpoint(host, port, None);
    server.tls = TlsPolicy::Verify {
        ca_file: ca_file.map(Path::to_owned),
    };
    server
}

/// Connects the way a driver does and returns the greeting, or the reason in words.
async fn handshake(server: &crate::ServerEndpoint) -> Result<Vec<u8>, DriverError> {
    let config = tls_config(server)?.expect("a policy that verifies");
    let name = server_name(server)?;
    let socket = TcpStream::connect(("127.0.0.1", server.port))
        .await
        .expect("a local server");
    let mut stream = TlsConnector::from(config)
        .connect(name, socket)
        .await
        .map_err(|error| tls_failure(&error).expect("a TLS error, not a socket error"))?;
    let mut greeting = Vec::new();
    let _ = stream.read_to_end(&mut greeting).await;
    Ok(greeting)
}

struct Setup {
    dir: tempfile::TempDir,
    authority: Authority,
}

impl Setup {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let authority = Authority::new("Test authority");
        authority.write_pem(&dir.path().join("ca.pem"));
        Self { dir, authority }
    }

    fn ca(&self) -> std::path::PathBuf {
        self.dir.path().join("ca.pem")
    }
}

#[tokio::test]
async fn a_certificate_from_the_chosen_authority_for_the_right_name_is_accepted() {
    let setup = Setup::new();
    let server = tls_server::serve(setup.authority.issue(&["db.example"])).await;
    let endpoint = verify("db.example", server.address.port(), Some(&setup.ca()));
    // The name is checked against the configured host, whatever address the socket goes to.
    assert_eq!(handshake(&endpoint).await.expect("trusted"), GREETING);
}

#[tokio::test]
async fn an_ip_address_host_is_checked_against_the_certificate_too() {
    let setup = Setup::new();
    let server = tls_server::serve(setup.authority.issue(&["127.0.0.1"])).await;
    let endpoint = verify("127.0.0.1", server.address.port(), Some(&setup.ca()));
    assert_eq!(handshake(&endpoint).await.expect("trusted"), GREETING);
    let wrong = verify("127.0.0.2", server.address.port(), Some(&setup.ca()));
    let error = handshake(&wrong).await.expect_err("another address");
    assert!(error.message.contains("another name"), "{}", error.message);
}

#[tokio::test]
async fn a_certificate_from_another_authority_is_not_trusted() {
    let setup = Setup::new();
    let other = Authority::new("Another authority");
    let server = tls_server::serve(other.issue(&["db.example"])).await;
    let error = handshake(&verify(
        "db.example",
        server.address.port(),
        Some(&setup.ca()),
    ))
    .await
    .expect_err("not trusted");
    assert_eq!(error.code, ErrorCode::ConnectionFailed);
    assert!(error.message.contains("not trusted"), "{}", error.message);
}

#[tokio::test]
async fn a_certificate_for_another_name_is_refused_with_that_reason() {
    let setup = Setup::new();
    let server = tls_server::serve(setup.authority.issue(&["other.example"])).await;
    let error = handshake(&verify(
        "db.example",
        server.address.port(),
        Some(&setup.ca()),
    ))
    .await
    .expect_err("wrong name");
    assert!(error.message.contains("another name"), "{}", error.message);
}

#[tokio::test]
async fn an_expired_certificate_is_refused_with_that_reason() {
    let setup = Setup::new();
    let server = tls_server::serve(setup.authority.issue_expired(&["db.example"])).await;
    let error = handshake(&verify(
        "db.example",
        server.address.port(),
        Some(&setup.ca()),
    ))
    .await
    .expect_err("expired");
    assert!(error.message.contains("expired"), "{}", error.message);
}

#[tokio::test]
async fn a_certificate_that_is_not_valid_yet_says_so() {
    let setup = Setup::new();
    let server = tls_server::serve(setup.authority.issue_future(&["db.example"])).await;
    let error = handshake(&verify(
        "db.example",
        server.address.port(),
        Some(&setup.ca()),
    ))
    .await
    .expect_err("not yet");
    assert!(error.message.contains("not valid yet"), "{}", error.message);
}

#[tokio::test]
async fn without_a_file_only_the_public_authorities_are_trusted() {
    let setup = Setup::new();
    let server = tls_server::serve(setup.authority.issue(&["db.example"])).await;
    let error = handshake(&verify("db.example", server.address.port(), None))
        .await
        .expect_err("a private authority is not public");
    assert!(error.message.contains("not trusted"), "{}", error.message);
}

#[tokio::test]
async fn a_file_may_hold_several_authorities_and_trusts_each() {
    let setup = Setup::new();
    let second = Authority::new("Second authority");
    let bundle = setup.dir.path().join("bundle.pem");
    let mut text = std::fs::read_to_string(setup.ca()).expect("readable");
    second.write_pem(&setup.dir.path().join("second.pem"));
    text.push_str(&std::fs::read_to_string(setup.dir.path().join("second.pem")).expect("readable"));
    std::fs::write(&bundle, text).expect("writable");
    for authority in [&setup.authority, &second] {
        let server = tls_server::serve(authority.issue(&["db.example"])).await;
        let endpoint = verify("db.example", server.address.port(), Some(&bundle));
        assert_eq!(handshake(&endpoint).await.expect("trusted"), GREETING);
    }
}

#[test]
fn no_encryption_means_no_settings() {
    let server = endpoint("localhost", 5432, None);
    assert!(tls_config(&server).expect("allowed").is_none());
}

#[test]
fn a_bad_authority_file_is_refused_in_words_without_its_path() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let path = dir.path().join("missing.pem");
    let empty = dir.path().join("empty.pem");
    let garbage = dir.path().join("garbage.pem");
    let huge = dir.path().join("huge.pem");
    std::fs::write(&empty, "").expect("writable");
    std::fs::write(&garbage, "not a certificate\n").expect("writable");
    std::fs::write(&huge, vec![b'a'; 2 * 1024 * 1024]).expect("writable");
    let cases = [
        (path, "could not be read"),
        (empty, "no usable certificate"),
        (garbage, "no usable certificate"),
        (huge, "could not be read"),
    ];
    for (file, words) in cases {
        let error = tls_config(&verify("db.example", 5432, Some(&file))).expect_err("refused");
        assert!(error.message.contains(words), "{}", error.message);
        assert!(!error.message.contains(dir.path().to_str().expect("text")));
    }
}

#[test]
fn a_host_that_is_not_a_name_is_refused() {
    for host in ["", "bad host", "a..b", "-"] {
        let server = verify(host, 5432, None);
        assert!(server_name(&server).is_err(), "{host:?}");
    }
    for host in ["db.example", "localhost", "127.0.0.1", "[::1]"] {
        assert!(server_name(&verify(host, 5432, None)).is_ok(), "{host:?}");
    }
}

#[test]
fn a_handshake_error_is_told_the_same_whichever_way_it_arrives() {
    let error = rustls::Error::InvalidCertificate(rustls::CertificateError::Expired);
    let wrapped = std::io::Error::new(std::io::ErrorKind::InvalidData, error.clone());
    assert_eq!(tls_failure(&wrapped), Some(tls_error(&error)));
}
