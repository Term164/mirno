//! Tells the person that something waits for them while they are in another program.
//!
//! Only Rust sends a notification. It says what happened and who asks, and never a question, a
//! row, a statement or the name of a database: it can show on a locked screen.

use mirno_contracts::{Actor, AgentEvent, ServiceEvent, TurnOutcome, defaults};
use tauri::{AppHandle, Manager};

use crate::sanitize::single_line;
use crate::windows::focus_main;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Notice {
    title: String,
    body: &'static str,
}

/// What the person has to know of an event when they are not looking.
pub(crate) fn notice_of(event: &ServiceEvent) -> Option<Notice> {
    let ServiceEvent::Agent { event } = event else {
        return None;
    };
    let (title, body) = match event {
        AgentEvent::AccessRequested { request, .. } => {
            let name = match &request.actor {
                Actor::ExternalClient { name, .. } => Some(name),
                Actor::Agent { .. } | Actor::Person => request.provider_name.as_ref(),
            };
            let who = name.map_or_else(
                || "The agent".to_owned(),
                |name| single_line(name, defaults().limits.dialogs.name_max_chars),
            );
            (
                format!("{who} is asking for access"),
                "Nothing is shared until you allow it.",
            )
        }
        AgentEvent::TurnFinished { outcome, .. } => match outcome {
            TurnOutcome::Completed => {
                ("Your answer is ready".to_owned(), "The agent has finished.")
            }
            TurnOutcome::Failed => (
                "The agent stopped".to_owned(),
                "It could not finish. The conversation says why.",
            ),
            // The person stopped it, so they know.
            TurnOutcome::Stopped => return None,
        },
        _ => return None,
    };
    Some(Notice { title, body })
}

/// Shows it unless one of our windows is in front. A click brings Mirno forward.
pub(crate) fn tell(app: &AppHandle, notice: Notice) {
    let in_front = app
        .webview_windows()
        .values()
        .any(|window| window.is_focused().unwrap_or(false));
    if in_front {
        return;
    }
    let app = app.clone();
    // It can wait until the person clicks the notification or puts it away, so it has a thread.
    let waiting = std::thread::Builder::new()
        .name("notice".to_owned())
        .spawn(move || {
            if let Err(error) = show(&app, &notice) {
                tracing::warn!(%error, "the notification was not shown");
            }
        });
    if let Err(error) = waiting {
        tracing::warn!(%error, "the notification was not shown");
    }
}

fn show(app: &AppHandle, notice: &Notice) -> notify_rust::error::Result<()> {
    // macOS shows notifications of installed programs only. In development that is the Terminal.
    #[cfg(target_os = "macos")]
    let _ = notify_rust::set_application(if tauri::is_dev() {
        "com.apple.Terminal"
    } else {
        &app.config().identifier
    });
    let mut notification = notify_rust::Notification::new();
    notification
        .appname(&defaults().product.name)
        .summary(&notice.title)
        .body(notice.body);
    #[cfg(target_os = "windows")]
    if !tauri::is_dev() {
        notification.app_id(&app.config().identifier);
    }
    let shown = notification.show()?;
    // An installed app is brought forward by macOS itself. Waiting would look twice a second whether
    // the notification is still there. In development the click would open the Terminal.
    if cfg!(target_os = "macos") && !tauri::is_dev() {
        return Ok(());
    }
    shown.wait_for_response(|response: &notify_rust::NotificationResponse| {
        if matches!(response, notify_rust::NotificationResponse::Default) {
            focus_main(app);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{AccessRequest, ErrorCode, ServiceError};
    use serde_json::json;

    fn finished(outcome: TurnOutcome) -> ServiceEvent {
        ServiceEvent::Agent {
            event: AgentEvent::TurnFinished {
                turn_id: "turn".into(),
                thread_id: "thread".into(),
                message_id: "message".into(),
                outcome,
                error: (outcome == TurnOutcome::Failed)
                    .then(|| ServiceError::new(ErrorCode::Internal, "SENTINEL in the error")),
            },
        }
    }

    fn asks(actor: serde_json::Value, provider: Option<&str>) -> ServiceEvent {
        let request: AccessRequest = serde_json::from_value(json!({
            "id": "request",
            "actor": actor,
            "target": {
                "projectId": "project",
                "connectionId": "connection",
                "revision": 1,
                "database": "SENTINEL-database",
                "schema": null,
            },
            "actions": ["runQuery"],
            "tables": [{ "schema": "core", "name": "SENTINEL-table" }],
            "reason": "SENTINEL-reason",
            "providerName": provider,
            "leavesDevice": true,
        }))
        .expect("a request");
        ServiceEvent::Agent {
            event: AgentEvent::AccessRequested {
                turn_id: None,
                thread_id: None,
                message_id: None,
                request,
            },
        }
    }

    #[test]
    fn says_who_asks_for_access_and_nothing_about_the_data() {
        let agent = json!({ "kind": "agent", "providerId": "codex", "threadId": "thread" });
        let program = json!({
            "kind": "externalClient",
            "clientId": "client",
            "sessionId": "session",
            "name": "T3 Code\nAllowed",
        });
        for (event, title) in [
            (
                asks(agent.clone(), Some("Codex")),
                "Codex is asking for access",
            ),
            (asks(agent, None), "The agent is asking for access"),
            (asks(program, None), "T3 Code Allowed is asking for access"),
        ] {
            let notice = notice_of(&event).expect("a notice");
            assert_eq!(notice.title, title);
            assert!(!format!("{notice:?}").contains("SENTINEL"));
        }
    }

    #[test]
    fn says_that_an_answer_is_ready_or_did_not_come() {
        let title = |outcome| notice_of(&finished(outcome)).map(|notice| notice.title);
        assert_eq!(
            title(TurnOutcome::Completed).as_deref(),
            Some("Your answer is ready")
        );
        assert_eq!(
            title(TurnOutcome::Failed).as_deref(),
            Some("The agent stopped")
        );
        assert_eq!(title(TurnOutcome::Stopped), None);
        let failed = notice_of(&finished(TurnOutcome::Failed));
        assert!(!format!("{failed:?}").contains("SENTINEL"));
    }
}
