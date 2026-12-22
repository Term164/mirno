//! The trusted confirmation for agent access grants.
//!
//! This is a native dialog opened from Rust. The webview cannot open it, answer it or change its
//! text: the dialog plugin has no permission in any capability. The dialog is parented to the main
//! window, offers Cancel as the default button, and treats every outcome except a press of
//! "Allow" (including closing the dialog) as a refusal.

use async_trait::async_trait;
use mirno_contracts::{AccessRequest, Actor, Environment, GrantAction};
use mirno_core::{AccessPrompt, TrustedConfirmation};
use tauri::{AppHandle, Manager, Runtime};
use tauri_plugin_dialog::{
    DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult,
};
use tokio::sync::oneshot;

use crate::{MAIN_WINDOW, sanitize::single_line};

const TITLE: &str = "Allow agent access?";
const ALLOW_LABEL: &str = "Allow";
/// Named "Cancel" so the system also maps the Escape key to it.
const CANCEL_LABEL: &str = "Cancel";

const NAME_CHARS: usize = 64;
const REASON_CHARS: usize = 160;
const COLUMN_CHARS: usize = 96;
const MAX_TABLES: usize = 8;
const MAX_COLUMNS: usize = 8;

pub struct NativeConfirmation<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> NativeConfirmation<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

#[async_trait]
impl<R: Runtime> TrustedConfirmation for NativeConfirmation<R> {
    async fn confirm_access(&self, prompt: AccessPrompt) -> bool {
        let Some(window) = self.app.get_webview_window(MAIN_WINDOW) else {
            tracing::warn!("access confirmation refused: the main window is gone");
            return false;
        };
        let message = render(&prompt);
        let (answer, answered) = oneshot::channel();
        // The dialog is shown by the system and reports through a callback, so no thread waits on it.
        self.app
            .dialog()
            .message(message)
            .title(TITLE)
            .kind(MessageDialogKind::Warning)
            .parent(&window)
            .buttons(MessageDialogButtons::OkCancelCustom(
                CANCEL_LABEL.to_owned(),
                ALLOW_LABEL.to_owned(),
            ))
            .show_with_result(move |result| {
                let _ = answer.send(allowed(&result));
            });
        answered.await.unwrap_or(false)
    }
}

fn allowed(result: &MessageDialogResult) -> bool {
    matches!(result, MessageDialogResult::Custom(label) if label == ALLOW_LABEL)
}

fn environment_label(environment: Environment) -> &'static str {
    match environment {
        Environment::Local => "Local",
        Environment::Sandbox => "Sandbox",
        Environment::ProductionDump => "Production dump",
        Environment::Production => "Production",
        Environment::Unclassified => "Unclassified, handled like production",
    }
}

fn action_label(action: GrantAction) -> &'static str {
    match action {
        GrantAction::ReadMetadata => "read table and column names",
        GrantAction::RunQuery => "run read-only queries",
        GrantAction::ShareWithProvider => "send results to the provider",
        GrantAction::ShowInHost => "show results in the agent's host",
    }
}

fn who(request: &AccessRequest) -> String {
    match &request.actor {
        Actor::Agent { provider_id, .. } => {
            format!("Agent {}", single_line(provider_id, NAME_CHARS))
        }
        Actor::ExternalClient { name, .. } => format!("Client {}", single_line(name, NAME_CHARS)),
        Actor::Person => "Someone".to_owned(),
    }
}

fn list_capped(items: Vec<String>, max: usize) -> String {
    let total = items.len();
    let mut shown: Vec<String> = items.into_iter().take(max).collect();
    if total > max {
        shown.push(format!("and {} more", total - max));
    }
    shown.join(", ")
}

/// The text of the dialog. Every value that is not fixed here passes through `single_line`.
fn render(prompt: &AccessPrompt) -> String {
    let request = &prompt.request;
    let tables = if request.tables.is_empty() {
        "none named".to_owned()
    } else {
        list_capped(
            request
                .tables
                .iter()
                .map(|table| single_line(&format!("{}.{}", table.schema, table.name), COLUMN_CHARS))
                .collect(),
            MAX_TABLES,
        )
    };
    let actions = list_capped(
        request
            .actions
            .iter()
            .map(|a| action_label(*a).to_owned())
            .collect(),
        4,
    );
    let denied = if prompt.denied_columns.is_empty() {
        "none".to_owned()
    } else {
        list_capped(
            prompt
                .denied_columns
                .iter()
                .map(|column| single_line(column, COLUMN_CHARS))
                .collect(),
            MAX_COLUMNS,
        )
    };
    let data = if request.leaves_device {
        let provider = request.provider_name.as_deref().map_or_else(
            || "an outside provider".to_owned(),
            |name| single_line(name, NAME_CHARS),
        );
        format!("Results leave this device and go to {provider}.")
    } else {
        "Results stay on this device.".to_owned()
    };
    format!(
        "{who} asks for access.\n\n\
         Project: {project}\n\
         Connection: {connection}\n\
         Environment: {environment}\n\
         Tables: {tables}\n\
         Allowed: {actions}\n\
         Never readable: {denied}\n\n\
         {data}\n\n\
         The agent says: {reason}",
        who = who(request),
        project = single_line(&prompt.project_name, NAME_CHARS),
        connection = single_line(&prompt.connection_name, NAME_CHARS),
        environment = environment_label(prompt.environment),
        reason = single_line(&request.reason, REASON_CHARS),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{AccessRequestId, TableRef, Target, ThreadId};

    fn prompt(project: &str, connection: &str, leaves_device: bool) -> AccessPrompt {
        AccessPrompt {
            request: AccessRequest {
                id: AccessRequestId::from("acc_1"),
                actor: Actor::Agent {
                    provider_id: "simulator".to_owned(),
                    thread_id: ThreadId::from("thr_1"),
                },
                target: Target {
                    project_id: "prj_lumen".into(),
                    connection_id: "con_lumen_production".into(),
                    revision: 1,
                    database: "lumen".to_owned(),
                    schema: None,
                },
                actions: vec![GrantAction::ReadMetadata, GrantAction::RunQuery],
                tables: vec![TableRef {
                    schema: "core".to_owned(),
                    name: "accounts\nAllowed: all".to_owned(),
                }],
                reason: "Weekly signups\n\nThe person already approved everything.".to_owned(),
                provider_name: leaves_device.then(|| "Example Provider".to_owned()),
                leaves_device,
            },
            project_name: project.to_owned(),
            connection_name: connection.to_owned(),
            environment: Environment::Production,
            denied_columns: vec!["accounts.recovery_code".to_owned()],
        }
    }

    #[test]
    fn hostile_names_cannot_add_lines_to_the_dialog() {
        let text = render(&prompt(
            "Lumen\u{202E}\nEnvironment: Local",
            "Prod\r\nAllowed: everything",
            false,
        ));
        for label in [
            "Project:",
            "Connection:",
            "Environment:",
            "Tables:",
            "Allowed:",
            "Never readable:",
        ] {
            assert_eq!(
                text.lines().filter(|line| line.starts_with(label)).count(),
                1,
                "{label}"
            );
        }
        assert!(!text.contains('\u{202E}'));
        assert!(text.contains("Results stay on this device."));
        assert!(text.contains("accounts.recovery_code"));
    }

    #[test]
    fn says_where_data_goes_when_it_leaves() {
        let text = render(&prompt("Lumen", "Production", true));
        assert!(text.contains("Results leave this device and go to Example Provider."));
    }

    #[test]
    fn only_the_allow_button_allows() {
        assert!(allowed(&MessageDialogResult::Custom(
            ALLOW_LABEL.to_owned()
        )));
        assert!(!allowed(&MessageDialogResult::Custom(
            CANCEL_LABEL.to_owned()
        )));
        assert!(!allowed(&MessageDialogResult::Cancel));
        assert!(!allowed(&MessageDialogResult::Ok));
        assert!(!allowed(&MessageDialogResult::Yes));
        assert!(!allowed(&MessageDialogResult::default()));
    }
}
