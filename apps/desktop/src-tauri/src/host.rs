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
//! Command for the review window, a third window labelled `review`:
//! - `review_request(envelope)` returns the service's `ReviewResponseEnvelope`. It can show a
//!   change and ask for its approval. Only the native dialog approves.
//!
//! Commands for the main and the setup window, which only ever concern the window that calls them.
//! The review window has the second one, to close itself:
//! - `watch_close(channel)` lets the page be asked when its window is asked to close.
//! - `answer_close(decision)` ends the window ("close") or keeps it ("stay"). See `closing.rs`.
//!
//! The windows do not share service commands. What a window may do is decided by which
//! commands its capability grants, and each command checks the window label again, so a mistake
//! in one capability file does not open the other surface. [`may_call`] is that rule in one
//! place.
//!
//! When the host cannot serve (startup failed or is shutting down) the command promise rejects
//! with a `ServiceError` whose code is `APP_NOT_RUNNING`. A resolved promise is always an answer
//! from the service, including answers that carry an error outcome.

use std::sync::Arc;

use mirno_contracts::{
    ErrorCode, RequestEnvelope, ResponseEnvelope, ReviewRequestEnvelope, ReviewResponseEnvelope,
    ServiceError, ServiceEvent, SetupRequestEnvelope, SetupResponseEnvelope,
};
use mirno_core::{ClientSession, Service, SetupSession};
use tauri::async_runtime::JoinHandle;
use tauri::ipc::Channel;
use tauri::{Manager, State, Window};
use tokio::sync::{Mutex, mpsc, watch};

use crate::closing::{CloseAsk, CloseDesk, Decision};
use crate::notices::{notice_of, tell};
use crate::{MAIN_WINDOW, REVIEW_WINDOW, SETUP_WINDOW};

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

    /// The service, if it runs now. Asked by the menu bar.
    #[cfg(target_os = "macos")]
    pub fn running(&self) -> Option<Arc<Service>> {
        match &*self.startup.borrow() {
            Startup::Ready(service) => Some(Arc::clone(service)),
            _ => None,
        }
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
pub const MAIN_COMMANDS: &[&str] = &["request", "subscribe", "watch_close", "answer_close"];
pub const SETUP_COMMANDS: &[&str] = &["setup_request", "watch_close", "answer_close"];
/// Nothing is typed in the review window, so it is never asked before it closes. It can close
/// itself.
pub const REVIEW_COMMANDS: &[&str] = &["review_request", "answer_close"];
/// Commands the main and the setup window have. They act on the window that calls them and on no other. A test
/// keeps this list equal to what the two lists above share.
#[cfg(test)]
const WINDOW_COMMANDS: &[&str] = &["watch_close", "answer_close"];

/// Whether the window with `label` may call `command`. Unknown labels may call nothing.
pub fn may_call(label: &str, command: &str) -> bool {
    match label {
        MAIN_WINDOW => MAIN_COMMANDS.contains(&command),
        SETUP_WINDOW => SETUP_COMMANDS.contains(&command),
        REVIEW_WINDOW => REVIEW_COMMANDS.contains(&command),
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

/// The page opens the channel the host asks on when the person asks to close its window.
#[tauri::command]
pub fn watch_close(
    window: Window,
    desk: State<'_, CloseDesk>,
    channel: Channel<CloseAsk>,
) -> Result<(), ServiceError> {
    require(&window, "watch_close")?;
    desk.watch(
        window.label(),
        Arc::new(move || channel.send(CloseAsk {}).is_ok()),
    );
    Ok(())
}

/// The page's answer. "Close" ends the window that calls, whether or not it was asked. "Stay"
/// ends the question and keeps the window.
#[tauri::command]
pub fn answer_close(
    window: Window,
    desk: State<'_, CloseDesk>,
    decision: Decision,
) -> Result<(), ServiceError> {
    require(&window, "answer_close")?;
    desk.answered(window.label(), decision);
    if decision == Decision::Close {
        window.destroy().map_err(|error| {
            tracing::error!(%error, "a window could not be closed");
            ServiceError::new(ErrorCode::Internal, "The window could not be closed.")
        })?;
    }
    Ok(())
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
pub async fn review_request(
    window: Window,
    host: State<'_, Host>,
    envelope: ReviewRequestEnvelope,
) -> Result<ReviewResponseEnvelope, ServiceError> {
    require(&window, "review_request")?;
    let session = host.service().await?.open_review_session();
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
    let answer = session.handle(envelope).await;
    // `scripts/measure.mjs` reads when the window has what it asked for at the start.
    tracing::debug!("answered the window");
    Ok(answer)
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
    let forwarder = tauri::async_runtime::spawn(forward(window.clone(), events, channel));
    if let Some(existing) = slot.as_mut() {
        existing.forwarder = Some(forwarder);
    }
    Ok(())
}

/// Whether the main window has to come forward for this.
fn wants_front(event: &ServiceEvent) -> bool {
    matches!(
        event,
        ServiceEvent::ArtifactRequested { .. }
            | ServiceEvent::ConnectionRequested { .. }
            | ServiceEvent::Menu { .. }
    )
}

/// Ends when the window goes away (a failed send) or the service stops.
async fn forward(
    window: Window,
    mut events: mpsc::Receiver<ServiceEvent>,
    channel: Channel<ServiceEvent>,
) {
    while let Some(event) = events.recv().await {
        let wanted_in_front = wants_front(&event);
        // Each window has its own events. One of them tells the person.
        let notice = (window.label() == MAIN_WINDOW)
            .then(|| notice_of(&event))
            .flatten();
        if channel.send(event).is_err() {
            break;
        }
        if wanted_in_front {
            crate::windows::focus_main(window.app_handle());
        }
        if let Some(notice) = notice {
            tell(window.app_handle(), notice);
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

    /// Every window with its commands and its capability file.
    const WINDOWS: [(&str, &[&str], &str); 3] = [
        (
            MAIN_WINDOW,
            MAIN_COMMANDS,
            include_str!("../capabilities/main.json"),
        ),
        (
            SETUP_WINDOW,
            SETUP_COMMANDS,
            include_str!("../capabilities/setup.json"),
        ),
        (
            REVIEW_WINDOW,
            REVIEW_COMMANDS,
            include_str!("../capabilities/review.json"),
        ),
    ];

    #[test]
    fn the_main_window_comes_forward_for_what_the_person_asked_to_see_there() {
        let available = serde_json::json!({ "kind": "available" });
        let connection = serde_json::json!({
            "id": "connection",
            "projectId": "project",
            "name": "Shop",
            "environment": "local",
            "dialect": "sqlite",
            "revision": 1,
            "endpoint": "shop.sqlite",
            "database": "shop",
            "permission": "readOnly",
            "status": { "kind": "disconnected" },
            "capabilities": {
                "introspection": available,
                "cancellation": available,
                "safeReads": available,
                "explain": available,
                "transactionalWrites": available,
                "recovery": available,
            },
        });
        let event = |kind: &str| -> ServiceEvent {
            serde_json::from_value(serde_json::json!({ "kind": kind, "connection": connection }))
                .expect("an event")
        };
        assert!(wants_front(&event("connectionRequested")));
        // A connection that only changed must not take the screen.
        assert!(!wants_front(&event("connection")));
    }

    #[test]
    fn each_window_may_call_only_its_own_commands() {
        for (label, own, _) in WINDOWS {
            for (_, commands, _) in WINDOWS {
                for command in commands {
                    assert_eq!(
                        may_call(label, command),
                        own.contains(command),
                        "{label} {command}"
                    );
                }
            }
        }
        for label in ["", "review2", "main ", "SETUP", "setup2"] {
            for (_, commands, _) in WINDOWS {
                for command in commands {
                    assert!(!may_call(label, command), "{label} {command}");
                }
            }
        }
    }

    #[test]
    fn only_the_review_window_can_ask_about_a_change() {
        let who: Vec<&str> = WINDOWS
            .iter()
            .filter(|(_, commands, _)| commands.contains(&"review_request"))
            .map(|(label, _, _)| *label)
            .collect();
        assert_eq!(who, [REVIEW_WINDOW]);
        assert_eq!(REVIEW_COMMANDS, ["review_request", "answer_close"]);
    }

    #[test]
    fn what_the_windows_share_is_only_what_concerns_their_own_window() {
        let shared: Vec<&str> = MAIN_COMMANDS
            .iter()
            .copied()
            .filter(|command| SETUP_COMMANDS.contains(command))
            .collect();
        assert_eq!(shared, WINDOW_COMMANDS);
        // Neither shared command takes a label, so a page cannot name another window.
        let source = include_str!("host.rs");
        for command in WINDOW_COMMANDS {
            let start = source
                .find(&format!("pub fn {command}("))
                .expect("the command is defined");
            let signature = &source[start..start + source[start..].find(')').expect("a signature")];
            assert!(!signature.contains("label"), "{command}");
        }
    }

    #[test]
    fn the_capability_files_grant_what_may_call_says() {
        for (label, commands, file) in WINDOWS {
            let (windows, permissions) = capability(file);
            assert_eq!(windows, [label]);
            let expected: Vec<String> = commands
                .iter()
                .map(|c| format!("allow-{}", c.replace('_', "-")))
                .collect();
            assert_eq!(permissions, expected);
        }
    }

    #[test]
    fn every_command_is_declared_to_the_build_and_no_other_capability_exists() {
        let build = include_str!("../build.rs");
        for command in WINDOWS.iter().flat_map(|(_, commands, _)| *commands) {
            assert!(build.contains(&format!("\"{command}\"")), "{command}");
        }
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("capabilities");
        let mut files: Vec<String> = std::fs::read_dir(dir)
            .expect("capabilities folder")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        files.sort();
        assert_eq!(files, ["main.json", "review.json", "setup.json"]);
    }
}
