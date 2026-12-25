//! The byte stream a driver speaks its protocol over.

use russh::client::{Handle, Msg};
use russh::{ChannelStream, Disconnect};
use std::{
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use super::{limits::SSH_CLOSE_TIMEOUT, ssh::HostKeyHandler};

/// Anything a driver can read and write. Dropping it closes the connection and anything behind it.
pub(crate) trait Duplex:
    AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug + 'static
{
}

impl<T: AsyncRead + AsyncWrite + Unpin + Send + std::fmt::Debug + 'static> Duplex for T {}

pub(crate) type BoxedStream = Box<dyn Duplex>;

/// Closes an SSH session when it is dropped, with a goodbye if a runtime is there to send it.
pub(super) struct SessionGuard {
    handle: Option<Handle<HostKeyHandler>>,
}

impl SessionGuard {
    pub(super) fn new(handle: Handle<HostKeyHandler>) -> Self {
        Self {
            handle: Some(handle),
        }
    }

    pub(super) fn handle(&self) -> Option<&Handle<HostKeyHandler>> {
        self.handle.as_ref()
    }

    /// For the login, which nothing else can use the session during.
    pub(super) fn handle_mut(&mut self) -> Option<&mut Handle<HostKeyHandler>> {
        self.handle.as_mut()
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        let Some(handle) = self.handle.take() else {
            return;
        };
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let goodbye = handle.disconnect(Disconnect::ByApplication, "", "en");
                let _ = tokio::time::timeout(SSH_CLOSE_TIMEOUT, goodbye).await;
            });
        }
    }
}

/// A channel to the database inside an SSH session, which lives as long as its last stream does.
pub(super) struct TunnelStream {
    channel: ChannelStream<Msg>,
    // Declared after the channel, so the channel closes first.
    _session: Arc<SessionGuard>,
}

impl TunnelStream {
    pub(super) fn new(channel: ChannelStream<Msg>, session: Arc<SessionGuard>) -> Self {
        Self {
            channel,
            _session: session,
        }
    }
}

impl std::fmt::Debug for TunnelStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TunnelStream")
    }
}

impl AsyncRead for TunnelStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.channel).poll_read(cx, buf)
    }
}

impl AsyncWrite for TunnelStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.channel).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.channel).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.channel).poll_shutdown(cx)
    }
}
