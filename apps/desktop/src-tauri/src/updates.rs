//! Asks the repository of Mirno for its newest release.
//!
//! The page of the newest release leads on to the page of one version, so the address in the
//! answer already names it. Mirno asks for the head of that answer and reads nothing else, which
//! is why it needs no library for the web. It sends the name of the program and no more.

use mirno_contracts::{
    ErrorCode, ServiceError,
    defaults::{Defaults, Product},
};
use semver::Version;
use std::{io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::TcpStream,
};
use tokio_rustls::{
    TlsConnector,
    rustls::{ClientConfig, RootCertStore, crypto::ring, pki_types::ServerName},
};

const HTTPS: &str = "https://";
const PORT: u16 = 443;
/// The head of an answer is a few thousand bytes.
const HEAD_MAX_BYTES: u64 = 64 * 1024;

/// `None` while there is no release.
pub async fn newest(defaults: &Defaults) -> Result<Option<Version>, ServiceError> {
    let limit = Duration::from_millis(defaults.help.update_timeout_ms);
    let asked = tokio::time::timeout(limit, async {
        let (host, path) = address(&defaults.product, &defaults.help.newest_release_path)?;
        let stream = connect(host).await?;
        let head = ask(stream, host, &path, &defaults.product.name).await?;
        version_in(&head, &defaults.product.repository.url)
    });
    match asked.await {
        Ok(Ok(newest)) => Ok(newest),
        Ok(Err(error)) => {
            tracing::warn!(%error, "the newest release could not be read");
            Err(no_answer())
        }
        Err(_) => {
            tracing::warn!("the question for the newest release took too long");
            Err(no_answer())
        }
    }
}

fn no_answer() -> ServiceError {
    ServiceError::new(
        ErrorCode::ConnectionFailed,
        "Mirno could not find out whether there is a newer version. Check your network and try again.",
    )
}

fn unreadable(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn address<'a>(product: &'a Product, path: &str) -> io::Result<(&'a str, String)> {
    let (host, repository) = product
        .repository
        .url
        .strip_prefix(HTTPS)
        .and_then(|rest| rest.split_once('/'))
        .ok_or_else(|| unreadable("the address of the repository is not on the web"))?;
    Ok((host, format!("/{repository}{path}")))
}

/// The provider is the one the drivers use, for the same reason.
#[expect(
    deprecated,
    reason = "the ring provider has no post-quantum groups, which only aws-lc offers"
)]
async fn connect(host: &str) -> io::Result<impl AsyncRead + AsyncWrite + Unpin + use<>> {
    let roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let name = ServerName::try_from(host.to_owned()).map_err(io::Error::other)?;
    let stream = TcpStream::connect((host, PORT)).await?;
    TlsConnector::from(Arc::new(config))
        .connect(name, stream)
        .await
}

/// Reads up to the empty line that ends the head.
async fn ask(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    host: &str,
    path: &str,
    program: &str,
) -> io::Result<String> {
    let question = format!(
        "HEAD {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {program}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(question.as_bytes()).await?;
    stream.flush().await?;
    let mut answer = stream.take(HEAD_MAX_BYTES);
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        match answer.read_u8().await {
            Ok(byte) => head.push(byte),
            Err(_) => return Err(unreadable("the answer has no end")),
        }
    }
    String::from_utf8(head).map_err(|_| unreadable("the answer is not text"))
}

fn version_in(head: &str, repository: &str) -> io::Result<Option<Version>> {
    let mut lines = head.lines();
    let status = lines.next().and_then(|line| line.split(' ').nth(1));
    if !matches!(status, Some("301" | "302" | "303" | "307" | "308")) {
        return Err(unreadable("the answer leads nowhere"));
    }
    let page = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("location"))
        .and_then(|(_, to)| to.trim().strip_prefix(repository))
        .ok_or_else(|| unreadable("the answer leads to another place"))?;
    // Without a release the page of all releases answers, which then is empty.
    if page == "/releases" {
        return Ok(None);
    }
    page.strip_prefix("/releases/tag/")
        .and_then(|tag| Version::parse(tag.strip_prefix('v').unwrap_or(tag)).ok())
        .map(Some)
        .ok_or_else(|| unreadable("the newest release has no version"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::defaults;

    const REPOSITORY: &str = "https://example.test/someone/thing";

    fn leads_to(to: &str) -> io::Result<Option<Version>> {
        version_in(
            &format!("HTTP/1.1 302 Found\r\nServer: x\r\nlocation: {to}\r\n\r\n"),
            REPOSITORY,
        )
    }

    #[test]
    fn the_version_is_in_the_address_the_answer_leads_to() {
        let found = leads_to("https://example.test/someone/thing/releases/tag/v1.20.3");
        assert_eq!(found.unwrap(), Some(Version::new(1, 20, 3)));
        assert_eq!(
            leads_to("https://example.test/someone/thing/releases").unwrap(),
            None
        );
    }

    #[test]
    fn an_answer_from_elsewhere_or_without_a_version_is_no_version() {
        for to in [
            "https://elsewhere.test/someone/thing/releases/tag/v9.0.0",
            "https://example.test/someone/thing/releases/tag/nightly",
            "https://example.test/someone/thing/releases/tag/v9.0.0%20now",
            "https://example.test/login",
        ] {
            assert!(leads_to(to).is_err(), "{to}");
        }
        assert!(version_in("HTTP/1.1 404 Not Found\r\n\r\n", REPOSITORY).is_err());
        assert!(version_in("", REPOSITORY).is_err());
    }

    #[tokio::test]
    async fn the_question_names_the_program_and_nothing_else() {
        let (near, mut far) = tokio::io::duplex(1024);
        let answered =
            tokio::spawn(async move { ask(near, "example.test", "/a/b", "Mirno").await });
        let mut asked = Vec::new();
        while !asked.ends_with(b"\r\n\r\n") {
            asked.push(far.read_u8().await.unwrap());
        }
        assert_eq!(
            String::from_utf8(asked).unwrap(),
            "HEAD /a/b HTTP/1.1\r\nHost: example.test\r\nUser-Agent: Mirno\r\nConnection: close\r\n\r\n"
        );
        far.write_all(b"HTTP/1.1 302 Found\r\n\r\nleft over")
            .await
            .unwrap();
        assert_eq!(
            answered.await.unwrap().unwrap(),
            "HTTP/1.1 302 Found\r\n\r\n"
        );
    }

    #[tokio::test]
    async fn an_answer_that_never_ends_is_refused() {
        let (near, mut far) = tokio::io::duplex(1024);
        tokio::spawn(async move { while far.write_all(&[b'x'; 512]).await.is_ok() {} });
        assert!(ask(near, "example.test", "/", "Mirno").await.is_err());
    }

    #[test]
    fn the_address_comes_from_the_settings() {
        let (host, path) =
            address(&defaults().product, &defaults().help.newest_release_path).unwrap();
        assert_eq!(
            format!("{HTTPS}{host}{path}"),
            format!("{}/releases/latest", defaults().product.repository.url)
        );
        assert_eq!(
            defaults().product.repository.url,
            env!("CARGO_PKG_REPOSITORY")
        );
    }
}
