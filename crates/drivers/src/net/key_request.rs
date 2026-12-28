//! Keeps the password of a MySQL login from an unencrypted network.
//!
//! With `caching_sha2_password` a server can ask for the password itself. Without TLS the client
//! library then asks the peer for an RSA key and encrypts the password with whatever key comes
//! back, so anyone on the way can hand in a key of their own and read it. The library has no
//! setting against that. This stream ends the connection when the library asks for the key, before
//! the question leaves, and the password is never sent.

use std::{
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, ready},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// Asks for the key. No command of the protocol that Mirno sends is this one byte alone.
const ASKS_FOR_KEY: u8 = 0x02;
/// Three bytes of length and a sequence number.
const HEADER: usize = 4;

/// Where in the client's packets the stream is.
#[derive(Debug, Clone, Copy, Default)]
struct Packets {
    header: [u8; HEADER],
    header_len: usize,
    remaining: usize,
    /// The packet that is being sent holds a single byte.
    is_single: bool,
}

impl Packets {
    /// Takes the next bytes in. False when they ask for the key.
    fn feed(&mut self, mut data: &[u8]) -> bool {
        while let Some(first) = data.first() {
            if self.remaining > 0 {
                if self.is_single && *first == ASKS_FOR_KEY {
                    return false;
                }
                let take = self.remaining.min(data.len());
                self.remaining -= take;
                data = &data[take..];
                continue;
            }
            self.header[self.header_len] = *first;
            self.header_len += 1;
            data = &data[1..];
            if self.header_len == HEADER {
                let [a, b, c, _] = self.header;
                self.remaining = usize::from(a) | usize::from(b) << 8 | usize::from(c) << 16;
                self.is_single = self.remaining == 1;
                self.header_len = 0;
            }
        }
        true
    }
}

#[derive(Debug)]
pub(super) struct WithoutKeyRequest<S> {
    inner: S,
    packets: Packets,
    asked: Arc<AtomicBool>,
}

impl<S> WithoutKeyRequest<S> {
    /// `asked` turns true when the connection ended for this reason.
    pub(super) fn new(inner: S, asked: Arc<AtomicBool>) -> Self {
        Self {
            inner,
            packets: Packets::default(),
            asked,
        }
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for WithoutKeyRequest<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for WithoutKeyRequest<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let mut ahead = self.packets;
        if !ahead.feed(buf) {
            self.asked.store(true, Ordering::SeqCst);
            return Poll::Ready(Err(io::ErrorKind::PermissionDenied.into()));
        }
        let sent = ready!(Pin::new(&mut self.inner).poll_write(cx, buf))?;
        self.packets.feed(&buf[..sent]);
        Poll::Ready(Ok(sent))
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn packet(sequence: u8, payload: &[u8]) -> Vec<u8> {
        let length = u32::try_from(payload.len()).expect("short").to_le_bytes();
        [&length[..3], &[sequence], payload].concat()
    }

    /// What reaches the server when `bytes` are written in pieces of `step`.
    async fn sent(bytes: &[u8], step: usize) -> (Vec<u8>, bool) {
        // A small buffer, so that some writes are taken only in part.
        let (near, mut far) = tokio::io::duplex(3);
        let asked = Arc::new(AtomicBool::new(false));
        let mut stream = WithoutKeyRequest::new(near, Arc::clone(&asked));
        let server = tokio::spawn(async move {
            let mut heard = Vec::new();
            far.read_to_end(&mut heard).await.expect("readable");
            heard
        });
        for piece in bytes.chunks(step) {
            if stream.write_all(piece).await.is_err() {
                break;
            }
        }
        drop(stream);
        (server.await.expect("ended"), asked.load(Ordering::SeqCst))
    }

    #[tokio::test]
    async fn the_question_for_the_key_never_leaves_however_it_is_cut() {
        let login = packet(1, b"\x02 a longer packet that starts with the same byte");
        for sequence in [0, 3, 255] {
            let all = [login.clone(), packet(sequence, &[ASKS_FOR_KEY])].concat();
            for step in 1..=all.len() {
                let (heard, asked) = sent(&all, step).await;
                assert!(asked, "{sequence} {step}");
                assert!(heard.len() < all.len(), "{sequence} {step}");
                assert!(all.starts_with(&heard), "{sequence} {step}");
            }
        }
    }

    #[tokio::test]
    async fn everything_else_passes_unchanged() {
        let all = [
            packet(1, b"login"),
            packet(3, b""),
            packet(0, &[0x01]),
            packet(0, &[0x03, ASKS_FOR_KEY]),
            packet(0, &[0x0e]),
        ]
        .concat();
        for step in 1..=all.len() {
            assert_eq!(sent(&all, step).await, (all.clone(), false), "{step}");
        }
    }
}
