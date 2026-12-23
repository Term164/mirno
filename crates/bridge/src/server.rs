//! WebSocket and minimal HTTP server for the development bridge.
//!
//! The server only ever hands out a [`Service`] that the caller built, and the binary builds it
//! from [`crate::bridge_config`], so there is no path here to a connection that is not a fixture.
//!
//! Wire protocol, one JSON object per text frame:
//! - client: `{"type":"hello","token":"...","surface":"main"|"setup"|"review"}` must be the first frame
//!   (`surface` defaults to `main`). A `main` socket then sends `{"type":"subscribe"}` and
//!   `{"type":"request","envelope":<RequestEnvelope>}`. A `setup` socket sends only
//!   `{"type":"setupRequest","envelope":<SetupRequestEnvelope>}`, and a `review` socket only
//!   `{"type":"reviewRequest","envelope":<ReviewRequestEnvelope>}`.
//! - server: `{"type":"ready"}`, `{"type":"subscribed"}`,
//!   `{"type":"response","envelope":<ResponseEnvelope>}`, `{"type":"event","event":<ServiceEvent>}`,
//!   `{"type":"setupResponse","envelope":<SetupResponseEnvelope>}`,
//!   `{"type":"reviewResponse","envelope":<ReviewResponseEnvelope>}`.
//!
//! The surfaces never mix. A socket can send only the requests of its own surface, so a tool call
//! or any ordinary request cannot reach setup or a review. A page learns which window it is from
//! its address, `?surface=setup` or `?surface=review`, and asks for that surface in its hello. Whatever the surface, the service still enforces its
//! own rules and the bridge's endpoint policy.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use mirno_contracts::{
    RequestEnvelope, ResponseEnvelope, ReviewRequestEnvelope, ReviewResponseEnvelope, ServiceEvent,
    SetupRequestEnvelope, SetupResponseEnvelope, defaults,
};
use mirno_core::{AccessPrompt, ReviewSession, Service, SetupSession, TrustedConfirmation};
use serde::{Deserialize, Serialize};
use tokio::net::TcpListener;
use tokio::sync::{Semaphore, mpsc, watch};
use tokio::task::JoinSet;

/// Close code for policy violations (RFC 6455).
const CLOSE_POLICY: u16 = 1008;
const CLOSE_NORMAL: u16 = 1000;

#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// Exact origin of the dev server, for example `http://127.0.0.1:5177`.
    pub origin: String,
    /// Shared secret the first WebSocket frame must carry.
    pub token: String,
    pub max_message_bytes: usize,
    pub max_connections: usize,
    pub max_in_flight_per_connection: usize,
    pub hello_timeout: Duration,
}

impl ServerOptions {
    pub fn new(origin: String, token: String) -> Self {
        let limits = &defaults().bridge;
        Self {
            origin,
            token,
            max_message_bytes: limits.message_max_bytes,
            max_connections: limits.connections_max,
            max_in_flight_per_connection: limits.in_flight_per_connection_max,
            hello_timeout: Duration::from_millis(limits.hello_timeout_ms),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ServerError {
    #[error("the bridge token is too short")]
    WeakToken,
    #[error("the allowed origin must be an http(s) origin without a path")]
    InvalidOrigin,
    #[error("could not listen: {0}")]
    Bind(#[from] std::io::Error),
}

/// Answers every dialog without asking anyone.
///
/// This is safe only because the bridge serves nothing but synthetic fixtures: there is no real
/// data behind a grant or a change. It exists in the server feature so the desktop build cannot link it.
pub struct FixtureConfirmation {
    allow: bool,
}

impl FixtureConfirmation {
    pub fn new(allow: bool) -> Self {
        Self { allow }
    }
}

#[async_trait]
impl TrustedConfirmation for FixtureConfirmation {
    async fn confirm_access(&self, _prompt: AccessPrompt) -> bool {
        self.allow
    }

    async fn confirm_removal(&self, _prompt: mirno_core::RemovalPrompt) -> bool {
        self.allow
    }

    async fn confirm_lowering(&self, _prompt: mirno_core::LoweringPrompt) -> bool {
        self.allow
    }

    async fn confirm_pairing(&self, _prompt: mirno_core::PairingPrompt) -> bool {
        self.allow
    }

    async fn confirm_change(&self, _prompt: mirno_core::ChangePrompt) -> bool {
        self.allow
    }

    async fn confirm_settlement(&self, _prompt: mirno_core::SettlePrompt) -> bool {
        self.allow
    }

    async fn confirm_forgetting(&self, _prompt: mirno_core::ForgetPrompt) -> bool {
        self.allow
    }
}

/// Binds the loopback interface. Port 0 picks a free port.
pub async fn bind(port: u16) -> Result<TcpListener, ServerError> {
    Ok(TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).await?)
}

struct Shared {
    service: Arc<Service>,
    options: ServerOptions,
    allowed_hosts: [String; 2],
    connections: Arc<Semaphore>,
}

/// Serves until `shutdown` turns true.
pub async fn serve(
    service: Arc<Service>,
    listener: TcpListener,
    options: ServerOptions,
    mut shutdown: watch::Receiver<bool>,
) -> Result<(), ServerError> {
    if options.token.len() < defaults().bridge.token_min_chars {
        return Err(ServerError::WeakToken);
    }
    if !is_plain_origin(&options.origin) {
        return Err(ServerError::InvalidOrigin);
    }
    let port = listener.local_addr()?.port();
    let shared = Arc::new(Shared {
        service,
        allowed_hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        connections: Arc::new(Semaphore::new(options.max_connections)),
        options,
    });
    let app = router(shared);
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            // A closed channel also means stop.
            let _ = shutdown.wait_for(|stop| *stop).await;
        })
        .await?;
    Ok(())
}

fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/ws", get(ws_upgrade))
        .layer(middleware::from_fn_with_state(shared.clone(), check_host))
        .with_state(shared)
}

fn is_plain_origin(origin: &str) -> bool {
    let Some(rest) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    !rest.is_empty() && !rest.contains(['/', '?', '#', ' '])
}

/// Rejects any request whose Host is not this server's loopback address. This stops DNS rebinding,
/// where a hostile page resolves its own name to 127.0.0.1.
async fn check_host(State(shared): State<Arc<Shared>>, request: Request, next: Next) -> Response {
    let host = request
        .headers()
        .get(header::HOST)
        .and_then(|value| value.to_str().ok());
    match host {
        Some(host) if shared.allowed_hosts.iter().any(|allowed| allowed == host) => {
            next.run(request).await
        }
        _ => (StatusCode::MISDIRECTED_REQUEST, "unexpected host").into_response(),
    }
}

async fn health() -> impl IntoResponse {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn ws_upgrade(
    State(shared): State<Arc<Shared>>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    // Browsers always send Origin on WebSocket handshakes and page scripts cannot change it.
    // A missing or different origin is a cross-site page or a non-browser client.
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    if origin != Some(shared.options.origin.as_str()) {
        return (StatusCode::FORBIDDEN, "origin not allowed").into_response();
    }
    let Ok(permit) = shared.connections.clone().try_acquire_owned() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "too many connections").into_response();
    };
    let max = shared.options.max_message_bytes;
    upgrade
        .max_message_size(max)
        .max_frame_size(max)
        .on_upgrade(move |socket| async move {
            run_socket(socket, shared).await;
            drop(permit);
        })
}

/// Which window a socket belongs to. Chosen in the hello, then fixed for the connection.
#[derive(Deserialize, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
enum Surface {
    #[default]
    Main,
    Setup,
    Review,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Inbound {
    Hello {
        token: String,
        #[serde(default)]
        surface: Surface,
    },
    Subscribe,
    Request {
        envelope: Box<RequestEnvelope>,
    },
    SetupRequest {
        envelope: Box<SetupRequestEnvelope>,
    },
    ReviewRequest {
        envelope: Box<ReviewRequestEnvelope>,
    },
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Outbound<'a> {
    Ready,
    Subscribed,
    Response {
        envelope: &'a ResponseEnvelope,
    },
    Event {
        event: &'a ServiceEvent,
    },
    SetupResponse {
        envelope: &'a SetupResponseEnvelope,
    },
    ReviewResponse {
        envelope: &'a ReviewResponseEnvelope,
    },
}

/// An answer on its way back to the socket that asked.
enum Answer {
    Main(ResponseEnvelope),
    Setup(SetupResponseEnvelope),
    Review(ReviewResponseEnvelope),
}

fn encode(message: &Outbound<'_>) -> Option<Message> {
    serde_json::to_string(message)
        .ok()
        .map(|text| Message::Text(text.into()))
}

async fn close(socket: &mut WebSocket, code: u16, reason: &'static str) {
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await;
}

/// Compares without stopping at the first differing byte.
fn tokens_match(given: &str, expected: &str) -> bool {
    let (a, b) = (given.as_bytes(), expected.as_bytes());
    let mut difference = a.len() ^ b.len();
    for (index, byte) in b.iter().enumerate() {
        difference |= usize::from(byte ^ a.get(index).copied().unwrap_or(0));
    }
    difference == 0
}

async fn authenticate(socket: &mut WebSocket, shared: &Shared) -> Option<Surface> {
    let first = tokio::time::timeout(shared.options.hello_timeout, socket.recv()).await;
    let Ok(Some(Ok(Message::Text(text)))) = first else {
        close(socket, CLOSE_POLICY, "hello required").await;
        return None;
    };
    match serde_json::from_str::<Inbound>(&text) {
        Ok(Inbound::Hello { token, surface }) if tokens_match(&token, &shared.options.token) => {
            Some(surface)
        }
        _ => {
            close(socket, CLOSE_POLICY, "not authorised").await;
            None
        }
    }
}

async fn send(socket: &mut WebSocket, message: &Outbound<'_>) -> bool {
    match encode(message) {
        Some(frame) => socket.send(frame).await.is_ok(),
        None => false,
    }
}

/// What a socket holds, by surface. Only the matching one exists.
enum Handle {
    Main(Arc<mirno_core::ClientSession>),
    Setup(Arc<SetupSession>),
    Review(Arc<ReviewSession>),
}

/// The requests of one socket that are still being answered.
struct Requests {
    in_flight: Arc<Semaphore>,
    responses: mpsc::Sender<Answer>,
    tasks: JoinSet<()>,
}

/// What a text frame asked for, once it was allowed.
enum Accepted {
    Subscribe,
    Started,
}

impl Requests {
    /// Starts what one text frame asks for. The error is the reason the socket is closed with.
    fn accept(&mut self, text: &str, handle: &Handle) -> Result<Accepted, &'static str> {
        match (serde_json::from_str::<Inbound>(text), handle) {
            (Ok(Inbound::Subscribe), Handle::Main(_)) => return Ok(Accepted::Subscribe),
            (Ok(Inbound::Request { envelope }), Handle::Main(session)) => {
                let session = Arc::clone(session);
                self.start(async move { Answer::Main(session.handle(*envelope).await) })?;
            }
            (Ok(Inbound::SetupRequest { envelope }), Handle::Setup(session)) => {
                let session = Arc::clone(session);
                self.start(async move { Answer::Setup(session.handle(*envelope).await) })?;
            }
            (Ok(Inbound::ReviewRequest { envelope }), Handle::Review(session)) => {
                let session = Arc::clone(session);
                self.start(async move { Answer::Review(session.handle(*envelope).await) })?;
            }
            _ => return Err("unexpected message"),
        }
        Ok(Accepted::Started)
    }

    fn start(
        &mut self,
        work: impl Future<Output = Answer> + Send + 'static,
    ) -> Result<(), &'static str> {
        let permit = Arc::clone(&self.in_flight)
            .try_acquire_owned()
            .map_err(|_| "too many requests in flight")?;
        let responses = self.responses.clone();
        self.tasks.spawn(async move {
            let _ = responses.send(work.await).await;
            drop(permit);
        });
        Ok(())
    }
}

/// The next event, or never on a socket that has none.
async fn next_event(events: &mut Option<mpsc::Receiver<ServiceEvent>>) -> Option<ServiceEvent> {
    match events {
        Some(events) => events.recv().await,
        None => std::future::pending().await,
    }
}

async fn run_socket(mut socket: WebSocket, shared: Arc<Shared>) {
    let Some(surface) = authenticate(&mut socket, &shared).await else {
        return;
    };
    let (handle, mut events) = match surface {
        Surface::Main => {
            let (session, events) = shared.service.open_session();
            (Handle::Main(Arc::new(session)), Some(events))
        }
        Surface::Setup => (
            Handle::Setup(Arc::new(shared.service.open_setup_session())),
            None,
        ),
        Surface::Review => (
            Handle::Review(Arc::new(shared.service.open_review_session())),
            None,
        ),
    };
    let (responses, mut answers) = mpsc::channel::<Answer>(defaults().bridge.outbound_queue);
    let mut requests = Requests {
        in_flight: Arc::new(Semaphore::new(shared.options.max_in_flight_per_connection)),
        responses,
        tasks: JoinSet::new(),
    };
    let mut subscribed = false;

    let mut open = send(&mut socket, &Outbound::Ready).await;
    while open {
        open = tokio::select! {
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) => match requests.accept(&text, &handle) {
                    Ok(Accepted::Started) => true,
                    Ok(Accepted::Subscribe) => {
                        subscribed = true;
                        send(&mut socket, &Outbound::Subscribed).await
                    }
                    Err(reason) => {
                        close(&mut socket, CLOSE_POLICY, reason).await;
                        false
                    }
                },
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => true,
                Some(Ok(Message::Binary(_))) => {
                    close(&mut socket, CLOSE_POLICY, "text frames only").await;
                    false
                }
                Some(Ok(Message::Close(_)) | Err(_)) | None => false,
            },
            Some(answer) = answers.recv() => match &answer {
                Answer::Main(envelope) => send(&mut socket, &Outbound::Response { envelope }).await,
                Answer::Setup(envelope) => {
                    send(&mut socket, &Outbound::SetupResponse { envelope }).await
                }
                Answer::Review(envelope) => {
                    send(&mut socket, &Outbound::ReviewResponse { envelope }).await
                }
            },
            event = next_event(&mut events), if subscribed => match event {
                Some(event) => send(&mut socket, &Outbound::Event { event: &event }).await,
                None => {
                    close(&mut socket, CLOSE_NORMAL, "service stopped").await;
                    false
                }
            },
            Some(_) = requests.tasks.join_next(), if !requests.tasks.is_empty() => true,
        };
    }
    requests.tasks.abort_all();
    tracing::debug!("bridge connection closed");
}
