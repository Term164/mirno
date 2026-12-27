//! An SSH server run inside the test, built on the server side of `russh`. It forwards
//! `direct-tcpip` channels to an allow-listed local port, and records what the client did so a
//! test can say what was and was not sent.

use russh::{
    Channel, ChannelId,
    keys::{PrivateKey, PublicKey},
    server::{Auth, Config, Handler, Msg, PublicKeyOffer, Session, VerifiedPublicKey},
};
use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Notify,
    task::JoinHandle,
};

/// What the server saw. Every counter starts at zero.
#[derive(Default)]
pub(in crate::net) struct Stats {
    /// Connections that reached the SSH banner exchange.
    pub(in crate::net) connections: AtomicUsize,
    /// Every login request of any kind, including the first probe for methods.
    pub(in crate::net) login_requests: AtomicUsize,
    pub(in crate::net) passwords: AtomicUsize,
    /// Connections that have ended, however they ended.
    pub(in crate::net) closed: AtomicUsize,
    /// Session channels, which is what a shell or an agent forwarding request needs.
    pub(in crate::net) sessions: AtomicUsize,
    /// The signature algorithm of each accepted or refused public key login.
    pub(in crate::net) algorithms: Mutex<Vec<String>>,
    /// Each direct-tcpip request: host and port as asked.
    pub(in crate::net) forwards: Mutex<Vec<(String, u32)>>,
}

impl Stats {
    pub(in crate::net) fn login_requests(&self) -> usize {
        self.login_requests.load(Ordering::SeqCst)
    }

    pub(in crate::net) fn algorithms(&self) -> Vec<String> {
        self.algorithms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[derive(Default)]
pub(in crate::net) struct Spec {
    pub(in crate::net) host_keys: Vec<PrivateKey>,
    /// Keys that may log in. More can be added while the server runs.
    pub(in crate::net) authorized: Vec<PublicKey>,
    pub(in crate::net) user: String,
    /// Local ports a direct-tcpip channel may reach.
    pub(in crate::net) allowed_ports: Vec<u16>,
    /// Close the whole connection abruptly after this many bytes went back to the client.
    pub(in crate::net) cut_after: Option<usize>,
    /// Hang up on every connection after this many.
    pub(in crate::net) serve_only: Option<usize>,
    /// Wait this long before answering a public key offer.
    pub(in crate::net) login_delay: Duration,
}

type Authorized = Arc<Mutex<Vec<PublicKey>>>;

pub(in crate::net) struct SshServer {
    pub(in crate::net) port: u16,
    pub(in crate::net) stats: Arc<Stats>,
    authorized: Authorized,
    task: JoinHandle<()>,
}

impl Drop for SshServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SshServer {
    pub(in crate::net) async fn start(spec: Spec) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let stats = Arc::new(Stats::default());
        let config = Arc::new(Config {
            keys: spec.host_keys.clone(),
            auth_rejection_time: Duration::from_millis(1),
            auth_rejection_time_initial: Some(Duration::ZERO),
            inactivity_timeout: None,
            ..Config::default()
        });
        let authorized: Authorized = Arc::new(Mutex::new(spec.authorized.clone()));
        let shared = Arc::new(spec);
        let task = {
            let stats = Arc::clone(&stats);
            let authorized = Arc::clone(&authorized);
            tokio::spawn(async move {
                loop {
                    let Ok((socket, _)) = listener.accept().await else {
                        return;
                    };
                    let before = stats.connections.fetch_add(1, Ordering::SeqCst);
                    if shared.serve_only.is_some_and(|most| before >= most) {
                        continue;
                    }
                    let kill = Arc::new(Notify::new());
                    let handler = TestHandler {
                        spec: Arc::clone(&shared),
                        authorized: Arc::clone(&authorized),
                        stats: Arc::clone(&stats),
                        kill: Arc::clone(&kill),
                    };
                    let config = Arc::clone(&config);
                    let finished = Arc::clone(&stats);
                    tokio::spawn(async move {
                        if let Ok((_handle, session)) =
                            russh::server::start_stream(config, socket, handler).await
                        {
                            tokio::select! {
                                _ = session => {}
                                () = kill.notified() => {}
                            }
                        }
                        finished.closed.fetch_add(1, Ordering::SeqCst);
                    });
                }
            })
        };
        Self {
            port,
            stats,
            authorized,
            task,
        }
    }

    pub(in crate::net) fn authorize(&self, key: PublicKey) {
        self.authorized
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(key);
    }
}

struct TestHandler {
    spec: Arc<Spec>,
    authorized: Authorized,
    stats: Arc<Stats>,
    kill: Arc<Notify>,
}

impl TestHandler {
    fn count_login(&self) {
        self.stats.login_requests.fetch_add(1, Ordering::SeqCst);
    }

    fn knows(&self, user: &str, key: &PublicKey) -> bool {
        user == self.spec.user
            && self
                .authorized
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .any(|known| known.key_data() == key.key_data())
    }
}

impl Handler for TestHandler {
    type Error = russh::Error;

    async fn auth_none(&mut self, _user: &str) -> Result<Auth, Self::Error> {
        self.count_login();
        Ok(Auth::reject())
    }

    async fn auth_password(&mut self, _user: &str, _password: &str) -> Result<Auth, Self::Error> {
        self.count_login();
        self.stats.passwords.fetch_add(1, Ordering::SeqCst);
        Ok(Auth::reject())
    }

    async fn auth_publickey_offered(
        &mut self,
        user: &str,
        offer: PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        self.count_login();
        tokio::time::sleep(self.spec.login_delay).await;
        if self.knows(user, offer.public_key) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.count_login();
        self.stats
            .algorithms
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(key.algorithm.to_string());
        if self.knows(user, key.public_key) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<Msg>,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.stats.sessions.fetch_add(1, Ordering::SeqCst);
        reply
            .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
            .await;
        Ok(())
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: russh::server::ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.stats
            .forwards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((host_to_connect.to_owned(), port_to_connect));
        let local = matches!(host_to_connect, "127.0.0.1" | "localhost");
        let port = u16::try_from(port_to_connect)
            .ok()
            .filter(|port| local && self.spec.allowed_ports.contains(port));
        let Some(port) = port else {
            reply
                .reject(russh::ChannelOpenFailure::AdministrativelyProhibited)
                .await;
            return Ok(());
        };
        let Ok(target) = TcpStream::connect(("127.0.0.1", port)).await else {
            reply.reject(russh::ChannelOpenFailure::ConnectFailed).await;
            return Ok(());
        };
        reply.accept().await;
        let kill = Arc::clone(&self.kill);
        let cut_after = self.spec.cut_after;
        tokio::spawn(bridge(channel, target, cut_after, kill));
        Ok(())
    }

    async fn channel_close(
        &mut self,
        _channel: ChannelId,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        Ok(())
    }
}

async fn bridge(
    channel: Channel<Msg>,
    target: TcpStream,
    cut_after: Option<usize>,
    kill: Arc<Notify>,
) {
    let stream = channel.into_stream();
    let Some(limit) = cut_after else {
        let (mut stream, mut target) = (stream, target);
        let _ = tokio::io::copy_bidirectional(&mut stream, &mut target).await;
        return;
    };
    let (mut from_client, mut to_client) = tokio::io::split(stream);
    let (mut from_target, mut to_target) = target.into_split();
    tokio::spawn(async move {
        let _ = tokio::io::copy(&mut from_client, &mut to_target).await;
    });
    let mut sent = 0usize;
    let mut buffer = [0u8; 1024];
    while let Ok(read) = from_target.read(&mut buffer).await {
        if read == 0 {
            return;
        }
        let allowed = read.min(limit.saturating_sub(sent));
        if to_client.write_all(&buffer[..allowed]).await.is_err() {
            return;
        }
        let _ = to_client.flush().await;
        sent += allowed;
        if sent >= limit {
            kill.notify_one();
            return;
        }
    }
}

/// A TCP server that accepts and never says a word, or says only the SSH banner.
pub(in crate::net) struct SilentServer {
    pub(in crate::net) port: u16,
    /// Connections that the other side has closed.
    pub(in crate::net) closed: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for SilentServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SilentServer {
    pub(in crate::net) async fn start(banner: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("an address").port();
        let closed = Arc::new(AtomicUsize::new(0));
        let ended = Arc::clone(&closed);
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let ended = Arc::clone(&ended);
                tokio::spawn(async move {
                    if banner {
                        let _ = socket.write_all(b"SSH-2.0-silent\r\n").await;
                    }
                    let _ = tokio::io::copy(&mut socket, &mut tokio::io::sink()).await;
                    ended.fetch_add(1, Ordering::SeqCst);
                });
            }
        });
        Self { port, closed, task }
    }
}

/// A TCP echo server, standing in for the database behind the SSH host.
pub(in crate::net) struct EchoServer {
    pub(in crate::net) address: SocketAddr,
    task: JoinHandle<()>,
}

impl Drop for EchoServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl EchoServer {
    pub(in crate::net) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let address = listener.local_addr().expect("an address");
        let task = tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buffer = [0u8; 4096];
                    while let Ok(read) = socket.read(&mut buffer).await {
                        if read == 0 || socket.write_all(&buffer[..read]).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        Self { address, task }
    }
}
