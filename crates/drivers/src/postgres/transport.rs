//! The road to the server: a stream, TLS on top of it, and a guard that bounds what the server
//! may send.
//!
//! `open_stream`, `tls_config` and `BoxedStream` are the seam to `crate::net`. They are private
//! here until that module provides them; switching is one `use` line.

use super::limits;
use crate::{Credentials, DriverError, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;
use rustls::{
    ClientConfig, RootCertStore,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use std::{
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
};
use tokio_postgres::{
    CancelToken, Client, Config, Connection,
    config::SslMode,
    tls::{ChannelBinding, TlsConnect, TlsStream},
};

pub(crate) trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}
/// Raw TCP, or later an SSH channel.
pub(crate) type BoxedStream = Box<dyn Duplex>;

fn refused(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

pub(crate) async fn open_stream(
    server: &ServerEndpoint,
    _credentials: &Credentials,
) -> Result<BoxedStream, DriverError> {
    if server.ssh.is_some() {
        return Err(refused("SSH tunnels are not available in this build."));
    }
    let stream = TcpStream::connect((server.host.as_str(), server.port))
        .await
        .map_err(|_| refused("The server could not be reached."))?;
    let _ = stream.set_nodelay(true);
    Ok(Box::new(stream))
}

pub(crate) fn tls_config(
    server: &ServerEndpoint,
) -> Result<Option<Arc<ClientConfig>>, DriverError> {
    let TlsPolicy::Verify { ca_file } = &server.tls else {
        return Ok(None);
    };
    let mut roots = RootCertStore::empty();
    match ca_file {
        Some(path) => {
            let mut added = 0;
            for cert in CertificateDer::pem_file_iter(path)
                .map_err(|_| refused("The certificate authority file could not be read."))?
            {
                let cert = cert
                    .map_err(|_| refused("The certificate authority file could not be read."))?;
                roots
                    .add(cert)
                    .map_err(|_| refused("The certificate authority file holds a bad certificate."))?;
                added += 1;
            }
            if added == 0 {
                return Err(refused(
                    "The certificate authority file holds no certificate.",
                ));
            }
        }
        None => roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
    }
    #[expect(deprecated, reason = "the post-quantum provider is not part of the workspace features")]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| refused("TLS could not be set up."))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Some(Arc::new(config)))
}

/// Watches the bytes the server sends, once the protocol is in its framed phase, and fails the
/// stream when a message is larger than any limit allows.
#[derive(Debug, Default)]
struct Frames {
    header: [u8; 5],
    header_len: usize,
    remaining: u64,
    fetch_bytes: u64,
}

impl Frames {
    fn feed(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            if self.remaining > 0 {
                let take = usize::try_from(self.remaining)
                    .unwrap_or(usize::MAX)
                    .min(data.len());
                self.remaining -= take as u64;
                data = &data[take..];
                continue;
            }
            let need = 5 - self.header_len;
            let take = need.min(data.len());
            self.header[self.header_len..self.header_len + take].copy_from_slice(&data[..take]);
            self.header_len += take;
            data = &data[take..];
            if self.header_len < 5 {
                break;
            }
            self.header_len = 0;
            let length = i32::from_be_bytes([
                self.header[1],
                self.header[2],
                self.header[3],
                self.header[4],
            ]);
            let payload = length
                .checked_sub(4)
                .and_then(|p| u64::try_from(p).ok())
                .ok_or_else(too_large)?;
            match self.header[0] {
                b'D' => {
                    self.fetch_bytes += payload;
                    if payload > limits::MAX_ROW_BYTES || self.fetch_bytes > limits::MAX_FETCH_BYTES
                    {
                        return Err(too_large());
                    }
                }
                tag => {
                    if matches!(tag, b's' | b'C' | b'Z' | b'E') {
                        self.fetch_bytes = 0;
                    }
                    if payload > limits::MAX_MESSAGE_BYTES {
                        return Err(too_large());
                    }
                }
            }
            self.remaining = payload;
        }
        Ok(())
    }
}

fn too_large() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "the server sent more data than one row or message may hold",
    )
}

/// A stream that is unframed until TLS is settled (the SSL request answer is a single byte).
pub(super) struct Wire<S> {
    inner: S,
    frames: Option<Frames>,
}

impl<S> Wire<S> {
    fn plain(inner: S) -> Self {
        Self {
            inner,
            frames: None,
        }
    }

    fn framed(inner: S) -> Self {
        Self {
            inner,
            frames: Some(Frames::default()),
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Wire<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let this = &mut *self;
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                if let Some(frames) = &mut this.frames {
                    frames.feed(&buf.filled()[before..])?;
                }
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Wire<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// The seam's stream as a type without a lifetime parameter, which the driver library's generic
/// signatures need to stay `Send` across tasks.
pub(super) struct Conn(BoxedStream);

impl AsyncRead for Conn {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

pub(super) type Secured = Wire<tokio_rustls::client::TlsStream<Conn>>;

impl TlsStream for Secured {
    fn channel_binding(&self) -> ChannelBinding {
        ChannelBinding::none()
    }
}

/// Wraps the stream in TLS, checking the certificate against the configured host name.
pub(super) struct Tls {
    connector: Option<tokio_rustls::TlsConnector>,
    name: Option<ServerName<'static>>,
}

impl TlsConnect<Wire<Conn>> for Tls {
    type Stream = Secured;
    type Error = io::Error;
    type Future = Pin<Box<dyn Future<Output = io::Result<Secured>> + Send>>;

    fn connect(self, stream: Wire<Conn>) -> Self::Future {
        Box::pin(async move {
            let (Some(connector), Some(name)) = (self.connector, self.name) else {
                return Err(io::Error::other("TLS is off for this connection"));
            };
            let secured = connector.connect(name, stream.inner).await?;
            Ok(Wire::framed(secured))
        })
    }
}

type Task = tokio::task::JoinHandle<()>;
pub(super) type Live = Connection<Wire<Conn>, Secured>;

/// Everything needed to open another connection to the same server, for the main session, the
/// inspector and cancel requests.
pub(super) struct Dial {
    server: ServerEndpoint,
    credentials: Credentials,
    tls: Option<Arc<ClientConfig>>,
    name: Option<ServerName<'static>>,
}

impl Dial {
    pub(super) fn new(
        server: &ServerEndpoint,
        credentials: &Credentials,
    ) -> Result<Self, DriverError> {
        crate::net::check(server)?;
        let tls = tls_config(server)?;
        let name = if tls.is_some() {
            Some(
                ServerName::try_from(server.host.clone())
                    .map_err(|_| refused("The server name is not valid for TLS."))?,
            )
        } else {
            None
        };
        Ok(Self {
            server: server.clone(),
            credentials: credentials.clone(),
            tls,
            name,
        })
    }

    fn make_tls(&self) -> Tls {
        Tls {
            connector: self.tls.clone().map(tokio_rustls::TlsConnector::from),
            name: self.name.clone(),
        }
    }

    async fn stream(&self) -> Result<Wire<Conn>, DriverError> {
        let stream = Conn(open_stream(&self.server, &self.credentials).await?);
        Ok(if self.tls.is_some() {
            Wire::plain(stream)
        } else {
            Wire::framed(stream)
        })
    }

    /// Opens a connection, logs in and starts the task that reads from it.
    pub(super) async fn connect(&self, options: &str) -> Result<(Client, Task), DriverError> {
        let mut config = Config::new();
        config
            .user(&self.server.user)
            .dbname(&self.server.database)
            .application_name(limits::APPLICATION_NAME)
            .options(options)
            .ssl_mode(if self.tls.is_some() {
                SslMode::Require
            } else {
                SslMode::Disable
            });
        if let Some(password) = &self.credentials.password {
            config.password(password.expose());
        }
        let attempt = async {
            let stream = self.stream().await?;
            config
                .connect_raw(stream, self.make_tls())
                .await
                .map_err(|error| super::error::connect_error(&error))
        };
        let (client, connection) = tokio::time::timeout(
            Duration::from_millis(limits::CONNECT_TIMEOUT_MS),
            attempt,
        )
        .await
        .map_err(|_| refused("The server did not answer in time."))??;
        Ok((client, drive(connection)))
    }

    /// Sends a cancel request for the backend behind `token` on a new connection.
    pub(super) async fn cancel(&self, token: &CancelToken) -> bool {
        let attempt = async {
            let stream = self.stream().await.ok()?;
            token
                .cancel_query_raw(stream, self.make_tls())
                .await
                .ok()
        };
        matches!(
            tokio::time::timeout(Duration::from_millis(limits::CANCEL_TIMEOUT_MS), attempt).await,
            Ok(Some(()))
        )
    }
}

/// Reads what the server sends on its own (notices, notifications) and drops it. A notice can
/// carry a value, so none of it is logged, and nothing is kept.
fn drive(mut connection: Live) -> Task {
    tokio::spawn(async move {
        while let Some(Ok(_)) = std::future::poll_fn(|cx| connection.poll_message(cx)).await {}
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn message(tag: u8, payload: usize) -> Vec<u8> {
        let mut out = vec![tag];
        out.extend_from_slice(&((payload + 4) as i32).to_be_bytes());
        out.extend(std::iter::repeat_n(0, payload));
        out
    }

    #[test]
    fn frames_accept_messages_in_any_slicing() {
        let mut bytes = message(b'T', 10);
        bytes.extend(message(b'D', 100));
        bytes.extend(message(b'Z', 1));
        bytes.extend(message(b'1', 0));
        for step in [1, 2, 3, 7, 64, 1000] {
            let mut frames = Frames::default();
            for chunk in bytes.chunks(step) {
                frames.feed(chunk).expect("valid");
            }
            assert_eq!(frames.remaining, 0, "{step}");
            assert_eq!(frames.header_len, 0, "{step}");
        }
    }

    #[test]
    fn frames_refuse_oversized_rows_and_messages() {
        let mut frames = Frames::default();
        let huge = {
            let mut out = vec![b'D'];
            out.extend_from_slice(&((limits::MAX_ROW_BYTES + 5) as i32).to_be_bytes());
            out
        };
        assert!(frames.feed(&huge).is_err());
        let mut frames = Frames::default();
        let notice = {
            let mut out = vec![b'N'];
            out.extend_from_slice(&((limits::MAX_MESSAGE_BYTES + 5) as i32).to_be_bytes());
            out
        };
        assert!(frames.feed(&notice).is_err());
        let mut frames = Frames::default();
        assert!(frames.feed(&[b'D', 0, 0, 0, 2]).is_err());
    }

    #[test]
    fn a_fetch_is_bounded_in_total_and_reset_when_it_ends() {
        let mut frames = Frames::default();
        let row = limits::MAX_ROW_BYTES as usize;
        let rows = (limits::MAX_FETCH_BYTES / limits::MAX_ROW_BYTES) as usize;
        for _ in 0..rows {
            // Only the header is fed; the payload is skipped by feeding zeros in a streaming way.
            let mut header = vec![b'D'];
            header.extend_from_slice(&((row + 4) as i32).to_be_bytes());
            frames.feed(&header).expect("within the fetch limit");
            frames.remaining = 0;
        }
        let mut header = vec![b'D'];
        header.extend_from_slice(&(5_i32).to_be_bytes());
        assert!(frames.feed(&header).is_err(), "one more byte is too many");
        let mut frames = Frames::default();
        let mut header = vec![b'D'];
        header.extend_from_slice(&((row + 4) as i32).to_be_bytes());
        frames.feed(&header).expect("row");
        frames.remaining = 0;
        frames.feed(&message(b's', 0)).expect("suspended");
        assert_eq!(frames.fetch_bytes, 0);
    }
}
