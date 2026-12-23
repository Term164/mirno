//! The trusted confirmation for agent access grants.
//!
//! This is a native dialog opened from Rust. The webview cannot open it, answer it or change its
//! text: the dialog plugin has no permission in any capability. The dialog is parented to the main
//! window, and treats every outcome except a press of "Allow" as a refusal.
//!
//! The dialog is opened with `rfd` directly. The Tauri dialog plugin rewrites a plain Cancel
//! (Escape, closing the window) into a custom-button result carrying the label of the second
//! button, which would turn a dismissal into consent when "Allow" sits in that slot.
//!
//! What each rfd 0.18 backend reports for a two-button custom dialog (`OkCancelCustom(a, b)`):
//!
//! | Platform | First button | Second button | Escape, close, abort |
//! |---|---|---|---|
//! | macOS (NSAlert) | `Custom(a)`, default button | `Custom(b)` | Escape presses a button titled "Cancel"; anything else is `Cancel` |
//! | Windows (TaskDialog) | `Custom(a)`, default button | `Custom(b)` | `Cancel` |
//! | Linux, BSD (GTK 3) | `Custom(a)` | `Custom(b)` | `Cancel`, or `Custom(b)` if GTK turns Escape into the cancel response |
//! | Linux, BSD (zenity fallback) | `Custom(a)` | `Custom(b)` | `Custom(b)` (any non-zero exit) |
//!
//! So on macOS and Windows "Cancel" goes first and is the default, and "Allow" second, because a
//! dismissal never reports a custom label there. On the other platforms a dismissal can look
//! like the second button, so "Allow" goes first and "Cancel" second. The cost there is that
//! the default focus is on "Allow" rather than "Cancel": a safe result wins over default focus.
//! In every layout consent is exactly `Custom("Allow")`.

use async_trait::async_trait;
use mirno_contracts::{AccessRequest, Actor, Environment, GrantAction};
use mirno_core::{AccessPrompt, TrustedConfirmation};
use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::oneshot;

use crate::{MAIN_WINDOW, sanitize::single_line};

const TITLE: &str = "Allow agent access?";
const ALLOW_LABEL: &str = "Allow";
/// Named "Cancel" so macOS also maps the Escape key to it.
const CANCEL_LABEL: &str = "Cancel";

/// Whether the dialog lists "Cancel" first (and so focuses it by default).
const CANCEL_FIRST: bool = cfg!(any(target_os = "macos", target_os = "windows"));

const NAME_CHARS: usize = 64;
const REASON_CHARS: usize = 160;
const COLUMN_CHARS: usize = 96;
const MAX_TABLES: usize = 8;
const MAX_COLUMNS: usize = 8;

fn buttons(cancel_first: bool) -> MessageButtons {
    if cancel_first {
        MessageButtons::OkCancelCustom(CANCEL_LABEL.to_owned(), ALLOW_LABEL.to_owned())
    } else {
        MessageButtons::OkCancelCustom(ALLOW_LABEL.to_owned(), CANCEL_LABEL.to_owned())
    }
}

#[cfg(test)]
/// What the layout's backends report when the dialog is dismissed without a button, or `None`
/// when they report a plain `Cancel`. See the table in the module documentation.
fn dismissal_label(cancel_first: bool) -> Option<&'static str> {
    if cancel_first {
        None
    } else {
        Some(CANCEL_LABEL)
    }
}

/// The only place a raw dialog result becomes consent. Everything but a press of "Allow", and
/// every result this function does not know, is a refusal.
fn consent(raw: &MessageDialogResult) -> bool {
    matches!(raw, MessageDialogResult::Custom(label) if label == ALLOW_LABEL)
}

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
        // The system shows the dialog and the answer arrives through the channel, so no async
        // worker waits on it. rfd builds the dialog on the main thread (needed on macOS); the
        // wait for its result happens on a thread of its own.
        let scheduled = self.app.run_on_main_thread(move || {
            let dialog = AsyncMessageDialog::new()
                .set_title(TITLE)
                .set_description(message)
                .set_level(MessageLevel::Warning)
                .set_buttons(buttons(CANCEL_FIRST))
                .set_parent(&window)
                .show();
            std::thread::spawn(move || {
                let raw = tauri::async_runtime::block_on(dialog);
                let _ = answer.send(consent(&raw));
            });
        });
        if scheduled.is_err() {
            return false;
        }
        answered.await.unwrap_or(false)
    }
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
    let scope = if request.tables.is_empty() {
        "Every table in this database".to_owned()
    } else {
        let tables = list_capped(
            request
                .tables
                .iter()
                .map(|table| single_line(&format!("{}.{}", table.schema, table.name), COLUMN_CHARS))
                .collect(),
            MAX_TABLES,
        );
        format!("Tables: {tables}")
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
         {scope}\n\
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

    fn custom(label: &str) -> MessageDialogResult {
        MessageDialogResult::Custom(label.to_owned())
    }

    #[test]
    fn only_a_press_of_allow_is_consent() {
        assert!(consent(&custom(ALLOW_LABEL)));
        assert!(!consent(&custom(CANCEL_LABEL)));
        assert!(!consent(&custom("")));
        assert!(!consent(&custom("allow")));
        assert!(!consent(&custom("Allow ")));
        assert!(!consent(&MessageDialogResult::Cancel));
        assert!(!consent(&MessageDialogResult::Ok));
        assert!(!consent(&MessageDialogResult::Yes));
        assert!(!consent(&MessageDialogResult::No));
        assert!(!consent(&MessageDialogResult::default()));
    }

    /// The old bug: the dialog plugin turned a plain `Cancel` into `Custom(<second label>)`, and
    /// the second label was "Allow". Now, in each layout, the label a dismissal can report is
    /// never "Allow", and a plain `Cancel` is never consent.
    #[test]
    fn a_dismissal_is_never_consent_in_either_layout() {
        for cancel_first in [true, false] {
            let MessageButtons::OkCancelCustom(first, second) = buttons(cancel_first) else {
                panic!("two custom buttons expected");
            };
            // What the plugin's remapping would have produced from a plain Cancel.
            let remapped = custom(&second);
            if dismissal_label(cancel_first).is_none() {
                // Backends report a plain Cancel here; the remapping is never applied.
                assert_ne!(first, ALLOW_LABEL);
            } else {
                // Backends may report the second slot's label for a dismissal.
                assert_ne!(second, ALLOW_LABEL);
                assert!(!consent(&remapped));
            }
            assert!(!consent(&MessageDialogResult::Cancel));
        }
        assert_eq!(dismissal_label(true), None);
        assert_eq!(dismissal_label(false), Some(CANCEL_LABEL));
    }

    #[test]
    fn cancel_is_first_where_the_default_button_is_first() {
        assert_eq!(
            CANCEL_FIRST,
            cfg!(any(target_os = "macos", target_os = "windows"))
        );
    }

    #[test]
    fn an_empty_table_list_says_every_table_on_its_own_first_scope_line() {
        let mut every = prompt("Lumen", "Production", false);
        every.request.tables.clear();
        let text = render(&every);
        let lines: Vec<&str> = text.lines().collect();
        let position = |predicate: &dyn Fn(&str) -> bool| lines.iter().position(|l| predicate(l));
        let scope = position(&|l| l == "Every table in this database").expect("scope line");
        let allowed = position(&|l| l.starts_with("Allowed:")).expect("allowed line");
        let environment = position(&|l| l.starts_with("Environment:")).expect("environment line");
        assert!(environment < scope && scope < allowed);
        assert!(!text.contains("none named"));
        assert!(!text.contains("Tables:"));

        let named = render(&prompt("Lumen", "Production", false));
        assert!(named.lines().any(|l| l.starts_with("Tables: ")));
        assert!(!named.contains("Every table"));
    }
}
