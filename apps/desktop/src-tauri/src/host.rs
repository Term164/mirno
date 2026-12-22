//! Owns the service for the life of the app and answers the two window commands.
//!
//! Commands for the main window (the only window today):
//! - `request(envelope)` returns the service's `ResponseEnvelope`.
//! - `subscribe(channel)` streams `ServiceEvent` values to the window.
//!
//! A future `review` window gets its own command set and its own capability. It will not share
//! these commands, so that what it may do is decided by which commands exist for its label.
//!
//! When the host cannot serve (startup failed or is shutting down) the command promise rejects
//! with a `ServiceError` whose code is `APP_NOT_RUNNING`. A resolved promise is always an answer
//! from the service, including answers that carry an error outcome.

use std::sync::Arc;
use std::time::Duration;

use mirno_contracts::{ErrorCode, RequestEnvelope, ResponseEnvelope, ServiceError, ServiceEvent};
use mirno_core::{ClientSession, Service};
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::{State, Window};
use tokio::sync::{Mutex, mpsc, watch};

use crate::MAIN_WINDOW;

/// How long a clean shutdown may take before the app exits anyway.
pub const SHUTDOWN_GRACE: Duration = Duration::from_secs(5);

#[derive(Clone)]
pub enum Startup {
    Starting,
    Ready(Arc<Service>),
    Failed(ServiceError),
    Stopped,
}

struct WindowSession {
    session: Arc<ClientSession>,
    /// Held until the window subscribes.
    events: Option<mpsc::Receiver<ServiceEvent>>,
    forwarder: Option<JoinHandle<()>>,
}

pub struct Host {
    startup: watch::Receiver<Startup>,
    window: Mutex<Option<WindowSession>>,
}

/// The sending side, kept by the app so it can publish startup, failure and shutdown.
pub struct HostControl {
    startup: watch::Sender<Startup>,
}

pub fn host() -> (Host, HostControl) {
    let (sender, receiver) = watch::channel(Startup::Starting);
    (
        Host {
            startup: receiver,
            window: Mutex::new(None),
        },
        HostControl { startup: sender },
    )
}

impl HostControl {
    pub fn ready(&self, service: Arc<Service>) {
        self.startup.send_replace(Startup::Ready(service));
    }

    pub fn failed(&self, error: ServiceError) {
        self.startup.send_replace(Startup::Failed(error));
    }

    /// Stops accepting commands and returns the service, if one was running, after waiting for a
    /// start that is still in progress.
    pub async fn stop(&self) -> Option<Arc<Service>> {
        let mut state = self.startup.subscribe();
        let current = state
            .wait_for(|s| !matches!(s, Startup::Starting))
            .await
            .ok()?
            .clone();
        self.startup.send_replace(Startup::Stopped);
        match current {
            Startup::Ready(service) => Some(service),
            _ => None,
        }
    }
}

fn not_running(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::AppNotRunning, message)
}

fn startup_failure(cause: &ServiceError) -> ServiceError {
    not_running(&format!("Mirno could not start. {}", cause.message))
}

impl Host {
    async fn service(&self) -> Result<Arc<Service>, ServiceError> {
        let mut state = self.startup.clone();
        let current = state
            .wait_for(|s| !matches!(s, Startup::Starting))
            .await
            .map_err(|_| not_running("Mirno is closing."))?
            .clone();
        match current {
            Startup::Ready(service) => Ok(service),
            Startup::Failed(cause) => Err(startup_failure(&cause)),
            Startup::Stopped | Startup::Starting => Err(not_running("Mirno is closing.")),
        }
    }

    /// Ends the window's session and its event forwarder.
    pub async fn close_window_session(&self) {
        if let Some(old) = self.window.lock().await.take() {
            if let Some(task) = old.forwarder {
                task.abort();
            }
        }
    }
}

fn require_main(window: &Window) -> Result<(), ServiceError> {
    if window.label() == MAIN_WINDOW {
        Ok(())
    } else {
        tracing::warn!(label = window.label(), "command refused for another window");
        Err(ServiceError::new(
            ErrorCode::PermissionDenied,
            "This window cannot use the service.",
        ))
    }
}

#[tauri::command]
pub async fn request(
    window: Window,
    host: State<'_, Host>,
    envelope: RequestEnvelope,
) -> Result<ResponseEnvelope, ServiceError> {
    require_main(&window)?;
    let service = host.service().await?;
    let session = {
        let mut slot = host.window.lock().await;
        match slot.as_ref() {
            Some(existing) => existing.session.clone(),
            None => {
                let (session, events) = service.open_session();
                let session = Arc::new(session);
                *slot = Some(WindowSession {
                    session: session.clone(),
                    events: Some(events),
                    forwarder: None,
                });
                session
            }
        }
    };
    Ok(session.handle(envelope).await)
}

#[tauri::command]
pub async fn subscribe(
    window: Window,
    host: State<'_, Host>,
    channel: Channel<ServiceEvent>,
) -> Result<(), ServiceError> {
    require_main(&window)?;
    let service = host.service().await?;
    let mut slot = host.window.lock().await;
    // A reloaded page subscribes again. Its old forwarder is dropped and a fresh session starts,
    // unless requests already created one whose events nobody has taken.
    let events = match slot.as_mut().and_then(|existing| existing.events.take()) {
        Some(events) => events,
        None => {
            if let Some(old) = slot.take() {
                if let Some(task) = old.forwarder {
                    task.abort();
                }
            }
            let (session, events) = service.open_session();
            *slot = Some(WindowSession {
                session: Arc::new(session),
                events: None,
                forwarder: None,
            });
            events
        }
    };
    let forwarder = tauri::async_runtime::spawn(forward(events, channel));
    if let Some(existing) = slot.as_mut() {
        existing.forwarder = Some(forwarder);
    }
    Ok(())
}

/// Ends when the window goes away (a failed send) or the service stops.
async fn forward(mut events: mpsc::Receiver<ServiceEvent>, channel: Channel<ServiceEvent>) {
    while let Some(event) = events.recv().await {
        if channel.send(event).is_err() {
            break;
        }
    }
}
