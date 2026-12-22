//! Owns the service for the life of the app and answers the window commands.
//!
//! Commands for the main window:
//! - `request(envelope)` returns the service's `ResponseEnvelope`.
//! - `subscribe(channel)` streams `ServiceEvent` values to the window.
//!
//! Command for the setup window, a second window labelled `setup`:
//! - `setup_request(envelope)` returns the service's `SetupResponseEnvelope`. This is the only
//!   place a secret can arrive, and the answer never holds one.
//!
//! The two windows do not share commands. What a window may do is decided by which commands its
//! capability grants, and each command checks the window label again, so a mistake in one
//! capability file does not open the other surface. [`may_call`] is that rule in one place.
//!
//! When the host cannot serve (startup failed or is shutting down) the command promise rejects
//! with a `ServiceError` whose code is `APP_NOT_RUNNING`. A resolved promise is always an answer
//! from the service, including answers that carry an error outcome.

use std::sync::Arc;
use std::time::Duration;

use mirno_contracts::{
    ErrorCode, RequestEnvelope, ResponseEnvelope, ServiceError, ServiceEvent, SetupRequestEnvelope,
    SetupResponseEnvelope,
};
use mirno_core::{ClientSession, Service, SetupSession};
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::{State, Window};
use tokio::sync::{Mutex, mpsc, watch};

use crate::{MAIN_WINDOW, SETUP_WINDOW};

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
    setup: Mutex<Option<Arc<SetupSession>>>,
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
            setup: Mutex::new(None),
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
        if let Some(task) = self
            .window
            .lock()
            .await
            .take()
            .and_then(|old| old.forwarder)
        {
            task.abort();
        }
    }
}

/// The commands each window label may call. The capability files grant the same sets; a test
/// keeps the two in step.
pub const MAIN_COMMANDS: &[&str] = &["request", "subscribe"];
pub const SETUP_COMMANDS: &[&str] = &["setup_request"];

/// Whether the window with `label` may call `command`. Unknown labels may call nothing.
pub fn may_call(label: &str, command: &str) -> bool {
    match label {
        MAIN_WINDOW => MAIN_COMMANDS.contains(&command),
        SETUP_WINDOW => SETUP_COMMANDS.contains(&command),
        _ => false,
    }
}

fn require(window: &Window, command: &str) -> Result<(), ServiceError> {
    if may_call(window.label(), command) {
        Ok(())
    } else {
        tracing::warn!(
            label = window.label(),
            command,
            "command refused for this window"
        );
        Err(ServiceError::new(
            ErrorCode::PermissionDenied,
            "This window cannot use the service.",
        ))
    }
}

#[tauri::command]
pub async fn setup_request(
    window: Window,
    host: State<'_, Host>,
    envelope: SetupRequestEnvelope,
) -> Result<SetupResponseEnvelope, ServiceError> {
    require(&window, "setup_request")?;
    let service = host.service().await?;
    let session = {
        let mut slot = host.setup.lock().await;
        match slot.as_ref() {
            Some(existing) => existing.clone(),
            None => {
                let session = Arc::new(service.open_setup_session());
                *slot = Some(session.clone());
                session
            }
        }
    };
    Ok(session.handle(envelope).await)
}

#[tauri::command]
pub async fn request(
    window: Window,
    host: State<'_, Host>,
    envelope: RequestEnvelope,
) -> Result<ResponseEnvelope, ServiceError> {
    require(&window, "request")?;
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
    require(&window, "subscribe")?;
    let service = host.service().await?;
    let mut slot = host.window.lock().await;
    // A reloaded page subscribes again. Its old forwarder is dropped and a fresh session starts,
    // unless requests already created one whose events nobody has taken.
    let events = match slot.as_mut().and_then(|existing| existing.events.take()) {
        Some(events) => events,
        None => {
            if let Some(task) = slot.take().and_then(|old| old.forwarder) {
                task.abort();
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn capability(text: &str) -> (Vec<String>, Vec<String>) {
        let json: Value = serde_json::from_str(text).expect("capability is JSON");
        let list = |key: &str| {
            json[key]
                .as_array()
                .expect("a list")
                .iter()
                .map(|v| v.as_str().expect("text").to_owned())
                .collect()
        };
        (list("windows"), list("permissions"))
    }

    #[test]
    fn each_window_may_call_only_its_own_commands() {
        for command in MAIN_COMMANDS {
            assert!(may_call(MAIN_WINDOW, command));
            assert!(!may_call(SETUP_WINDOW, command), "{command}");
        }
        for command in SETUP_COMMANDS {
            assert!(may_call(SETUP_WINDOW, command));
            assert!(!may_call(MAIN_WINDOW, command), "{command}");
        }
        for label in ["", "review", "main ", "SETUP", "setup2"] {
            for command in MAIN_COMMANDS.iter().chain(SETUP_COMMANDS) {
                assert!(!may_call(label, command), "{label} {command}");
            }
        }
    }

    #[test]
    fn the_capability_files_grant_what_may_call_says() {
        let (windows, permissions) = capability(include_str!("../capabilities/main.json"));
        assert_eq!(windows, [MAIN_WINDOW]);
        let expected: Vec<String> = MAIN_COMMANDS
            .iter()
            .map(|c| format!("allow-{}", c.replace('_', "-")))
            .collect();
        assert_eq!(permissions, expected);
        let (windows, permissions) = capability(include_str!("../capabilities/setup.json"));
        assert_eq!(windows, [SETUP_WINDOW]);
        let expected: Vec<String> = SETUP_COMMANDS
            .iter()
            .map(|c| format!("allow-{}", c.replace('_', "-")))
            .collect();
        assert_eq!(permissions, expected);
    }

    #[test]
    fn every_command_is_declared_to_the_build_and_no_other_capability_exists() {
        let build = include_str!("../build.rs");
        for command in MAIN_COMMANDS.iter().chain(SETUP_COMMANDS) {
            assert!(build.contains(&format!("\"{command}\"")), "{command}");
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("capabilities folder")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(files, ["main.json", "setup.json"]);
    }
}
