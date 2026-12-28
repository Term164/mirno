//! The road to the server: a stream, TLS on top of it, and a guard that bounds what the server
//! may send.
//!
//! Streams and TLS settings come from `crate::net`, for the main connection, the second connection
//! and cancel requests alike, so all of them verify TLS the same way.

use super::limits;
use crate::{
    Credentials, DriverError, ServerEndpoint, TlsPolicy,
    net::{BoxedStream, Road, server_name, tls_config},
};
use mirno_contracts::ErrorCode;
use rustls::{ClientConfig, pki_types::ServerName};
use std::{
    future::Future,
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_postgres::{
    CancelToken, Client, Config, Connection,
    config::SslMode,
    tls::{ChannelBinding, TlsConnect, TlsStream},
};

fn refused(message: &str) -> DriverError {
    DriverError::new(ErrorCode::ConnectionFailed, message)
}

/// The request for the password as plain text, as the protocol numbers it.
const CLEARTEXT_PASSWORD: [u8; 4] = 3_i32.to_be_bytes();

/// Why the stream ended when the server made that request on an unencrypted network.
pub(super) const PLAIN_PASSWORD: &str = "the server asked for the password in plain text";

/// Watches the bytes the server sends, once the protocol is in its framed phase, and fails the
/// stream when a message is larger than any limit allows, or when it asks for the password as plain
/// text on a network that others can read. The client library would answer that.
#[derive(Debug, Default)]
struct Frames {
    header: [u8; 5],
    header_len: usize,
    remaining: u64,
    fetch_bytes: u64,
    keeps_password: bool,
    /// The kind of login the server asks for, and how much of it has arrived.
    login: [u8; 4],
    login_len: usize,
}

impl Frames {
    fn feed(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            if self.remaining > 0 {
                let take = usize::try_from(self.remaining)
                    .unwrap_or(usize::MAX)
                    .min(data.len());
                if self.keeps_password && self.header[0] == b'R' {
                    self.read_login(&data[..take])?;
                }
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
            self.login_len = 0;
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

    fn read_login(&mut self, data: &[u8]) -> io::Result<()> {
        let take = (self.login.len() - self.login_len).min(data.len());
        self.login[self.login_len..self.login_len + take].copy_from_slice(&data[..take]);
        self.login_len += take;
        if take > 0 && self.login_len == self.login.len() && self.login == CLEARTEXT_PASSWORD {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                PLAIN_PASSWORD,
            ));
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

/// Why the stream ended when the server answered the request for TLS with a clear no.
pub(super) const NO_TLS: &str = "the server offers no TLS";
/// The same when it answered with an error of its own.
pub(super) const TLS_ERROR: &str = "the server answered the request for TLS with an error";
/// The same when the answer is none that PostgreSQL gives.
pub(super) const NOT_POSTGRES: &str = "the answer to the request for TLS is not from PostgreSQL";

/// The client library takes everything but a yes for a server without TLS. Advice to go on
/// unencrypted has to wait for a clear no.
fn check_tls_answer(answer: u8) -> io::Result<()> {
    Err(io::Error::other(match answer {
        b'S' => return Ok(()),
        b'N' => NO_TLS,
        b'E' => TLS_ERROR,
        _ => NOT_POSTGRES,
    }))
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

    /// Without encryption, on a network that others can read.
    fn exposed(inner: S) -> Self {
        Self {
            inner,
            frames: Some(Frames {
                keeps_password: true,
                ..Frames::default()
            }),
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
                } else if let Some(answer) = buf.filled().get(before) {
                    check_tls_answer(*answer)?;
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

/// The task that reads from a connection, and whether it ended because the server sent more than
/// one row or message may hold.
pub(super) struct Task {
    pub(super) handle: tokio::task::JoinHandle<()>,
    pub(super) oversize: Arc<std::sync::atomic::AtomicBool>,
}

pub(super) type Live = Connection<Wire<Conn>, Secured>;

/// Everything needed to open another connection to the same server, for the main session, the
/// inspector and cancel requests.
pub(super) struct Dial {
    server: ServerEndpoint,
    credentials: Credentials,
    road: Road,
    tls: Option<Arc<ClientConfig>>,
    name: Option<ServerName<'static>>,
}

impl Dial {
    pub(super) fn new(
        server: &ServerEndpoint,
        credentials: &Credentials,
    ) -> Result<Self, DriverError> {
        let road = Road::new(server, credentials)?;
        let tls = tls_config(server)?;
        let name = if tls.is_some() {
            Some(server_name(server)?)
        } else {
            None
        };
        Ok(Self {
            server: server.clone(),
            credentials: credentials.clone(),
            road,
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
        let stream = Conn(self.road.open().await?);
        Ok(match self.server.tls {
            TlsPolicy::Verify { .. } => Wire::plain(stream),
            TlsPolicy::LoopbackOnly => Wire::framed(stream),
            TlsPolicy::Unencrypted => Wire::exposed(stream),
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
        // The road has time limits of its own. A slow SSH host must not look like a slow database.
        let stream = self.stream().await?;
        let attempt = async {
            config
                .connect_raw(stream, self.make_tls())
                .await
                .map_err(|error| super::error::connect_error(&error, &self.server))
        };
        let (client, connection) = tokio::time::timeout(
            Duration::from_millis(crate::limits::CONNECT_TIMEOUT_MS),
            attempt,
        )
        .await
        .map_err(|_| refused(crate::messages::SERVER_SILENT))??;
        Ok((client, drive(connection)))
    }

    /// Sends a cancel request for the backend behind `token` on a new connection.
    pub(super) async fn cancel(&self, token: &CancelToken) -> bool {
        let attempt = async {
            let stream = self.stream().await.ok()?;
            token.cancel_query_raw(stream, self.make_tls()).await.ok()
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
    let oversize = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = Arc::clone(&oversize);
    let handle = tokio::spawn(async move {
        loop {
            match std::future::poll_fn(|cx| connection.poll_message(cx)).await {
                Some(Ok(_)) => {}
                Some(Err(error)) => {
                    if super::error::too_large(&error) {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                    return;
                }
                None => return,
            }
        }
    });
    Task { handle, oversize }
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
    fn a_plain_password_is_refused_only_where_others_can_read_it() {
        let asks = |kind: i32| {
            let mut out = vec![b'R'];
            out.extend_from_slice(&8_i32.to_be_bytes());
            out.extend_from_slice(&kind.to_be_bytes());
            out
        };
        for step in [1, 2, 5, 7, 9] {
            let feed = |frames: &mut Frames, bytes: &[u8]| {
                bytes.chunks(step).try_for_each(|chunk| frames.feed(chunk))
            };
            let mut exposed = Wire::exposed(()).frames.expect("framed");
            feed(&mut exposed, &asks(0)).expect("no password is asked for");
            let error = feed(&mut exposed, &asks(3)).expect_err("refused");
            assert_eq!(error.to_string(), PLAIN_PASSWORD, "{step}");
            let mut framed = Wire::framed(()).frames.expect("framed");
            feed(&mut framed, &asks(3)).expect("nobody else can read it");
        }
    }

    /// A server that reads one message, sends `answer` and waits for the client to go. It returns
    /// what the client sent after that.
    async fn answering(answer: Vec<u8>) -> (u16, tokio::task::JoinHandle<Vec<u8>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let task = tokio::spawn(async move {
            let (mut client, _) = listener.accept().await.expect("a client");
            let length = client.read_i32().await.expect("a length");
            let mut message = vec![0; usize::try_from(length).expect("a length") - 4];
            client.read_exact(&mut message).await.expect("a message");
            client.write_all(&answer).await.expect("sent");
            let mut rest = Vec::new();
            let _ = client.read_to_end(&mut rest).await;
            rest
        });
        (port, task)
    }

    async fn refusal(port: u16, tls: TlsPolicy) -> DriverError {
        refusal_of(port, tls, Some("SENTINEL-PASSWORD")).await
    }

    async fn refusal_of(port: u16, tls: TlsPolicy, password: Option<&str>) -> DriverError {
        let server = ServerEndpoint {
            host: "127.0.0.1".to_owned(),
            port,
            database: "app".to_owned(),
            schema: None,
            user: "reader".to_owned(),
            tls,
            ssh: None,
        };
        let credentials = Credentials {
            password: password.map(crate::Secret::new),
            ssh_passphrase: None,
        };
        let dial = Dial::new(&server, &credentials).expect("settings");
        dial.connect("").await.err().expect("refused")
    }

    #[tokio::test]
    async fn a_server_without_tls_is_told_as_that_and_gets_nothing_more() {
        let (port, server) = answering(b"N".to_vec()).await;
        let error = refusal(port, TlsPolicy::Verify { ca_file: None }).await;
        assert_eq!(error.category, crate::FailureCategory::Tls);
        assert!(
            error.message.contains("does not offer encryption"),
            "{}",
            error.message
        );
        assert!(server.await.expect("ended").is_empty());
    }

    #[tokio::test]
    async fn only_a_clear_no_is_told_as_a_server_without_tls() {
        for (answer, words) in [
            (&b"E"[..], "refused the connection"),
            (b"J", "not PostgreSQL"),
            (b"\x4a\0\0\0", "not PostgreSQL"),
            (b"HTTP/1.1 400", "not PostgreSQL"),
            (b"", "ended the connection"),
        ] {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .expect("a port");
            let port = listener.local_addr().expect("an address").port();
            let server = async {
                let (mut client, _) = listener.accept().await.expect("a client");
                client.read_exact(&mut [0; 8]).await.expect("a request");
                client.write_all(answer).await.expect("sent");
            };
            let (error, ()) =
                tokio::join!(refusal(port, TlsPolicy::Verify { ca_file: None }), server);
            assert!(
                error.message.contains(words),
                "{answer:?}: {}",
                error.message
            );
            assert!(!error.message.contains("unencrypted"), "{}", error.message);
        }
    }

    #[tokio::test]
    async fn a_refusal_without_encryption_names_that_as_a_reason() {
        let fields = b"SFATAL\0VFATAL\0C28000\0Mno entry\0\0";
        let length = i32::try_from(fields.len() + 4)
            .expect("short")
            .to_be_bytes();
        let (port, _server) = answering([&b"E"[..], &length, fields].concat()).await;
        let error = refusal(port, TlsPolicy::Unencrypted).await;
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(
            error.message.contains("only encrypted connections"),
            "{}",
            error.message
        );
    }

    #[tokio::test]
    async fn a_login_mirno_cannot_make_is_told_as_that() {
        let ask = |kind: i32| [&b"R"[..], &8_i32.to_be_bytes(), &kind.to_be_bytes()].concat();
        // GSSAPI, which Mirno does not speak.
        let (port, _server) = answering(ask(7)).await;
        let error = refusal(port, TlsPolicy::LoopbackOnly).await;
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(error.message.contains("login method"), "{}", error.message);
        let (port, _server) = answering(ask(3)).await;
        let error = refusal_of(port, TlsPolicy::LoopbackOnly, None).await;
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(
            error.message.contains("wants a password"),
            "{}",
            error.message
        );
    }

    #[tokio::test]
    async fn an_unencrypted_server_that_asks_for_the_plain_password_does_not_get_it() {
        let ask = [&b"R"[..], &8_i32.to_be_bytes(), &3_i32.to_be_bytes()].concat();
        let (port, server) = answering(ask).await;
        let error = refusal(port, TlsPolicy::Unencrypted).await;
        assert_eq!(error.category, crate::FailureCategory::Login);
        assert!(error.message.contains("plain text"), "{}", error.message);
        let sent = server.await.expect("ended");
        assert!(!String::from_utf8_lossy(&sent).contains("SENTINEL"));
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
