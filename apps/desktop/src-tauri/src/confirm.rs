//! The trusted confirmations: agent access, connections, pairings, and in `changes` every write.
//!
//! This is a native dialog opened from Rust. The webview cannot open it, answer it or change its
//! text: the dialog plugin has no permission in any capability. The dialog belongs to the window
//! the person is looking at, and treats every outcome except a press of "Allow" as a refusal.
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

mod changes;

use async_trait::async_trait;
use mirno_contracts::{
    Actor, Environment, GrantAction,
    defaults::{DialogLimits, defaults},
};
use mirno_core::{
    AccessPrompt, AccountsPrompt, LoweringPrompt, PairingPrompt, Question, ReadingPrompt,
    RemovalPrompt, TrustedConfirmation,
};
use rfd::{AsyncMessageDialog, MessageButtons, MessageDialogResult, MessageLevel};
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::{Mutex, Notify, oneshot};

use crate::{MAIN_WINDOW, SETUP_WINDOW, sanitize::single_line};

/// Shown when the button that agrees was pressed after Mirno stopped waiting for it.
const LATE_TITLE: &str = "This question was over";
const LATE_MESSAGE: &str = "It was open for too long, so your answer was not used. Nothing was changed. Start again if you still want it.";
const TITLE: &str = "Allow agent access?";
const ALLOW_LABEL: &str = "Allow";
const REMOVAL_TITLE: &str = "Remove connection?";
const REMOVE_LABEL: &str = "Remove";
const LOWERING_TITLE: &str = "Lower protection?";
const LOWER_LABEL: &str = "Lower protection";
const READING_TITLE: &str = "Let agents read without asking?";
const READING_LABEL: &str = "Allow reading";
const ACCOUNTS_TITLE: &str = "Create accounts on this server?";
const ACCOUNTS_LABEL: &str = "Create accounts";
const PAIRING_TITLE: &str = "Pair program?";
const PAIR_LABEL: &str = "Pair";
/// Named "Cancel" so macOS also maps the Escape key to it.
const CANCEL_LABEL: &str = "Cancel";

/// The setup window comes first, because when it is open the person is looking at it.
const SETUP_OR_MAIN: &[&str] = &[SETUP_WINDOW, MAIN_WINDOW];
const ONLY_MAIN: &[&str] = &[MAIN_WINDOW];

/// Whether the dialog lists "Cancel" first (and so focuses it by default).
const CANCEL_FIRST: bool = cfg!(any(target_os = "macos", target_os = "windows"));

fn limits() -> DialogLimits {
    defaults().limits.dialogs
}

/// The name of a project, connection, agent or endpoint, on one line.
fn name(text: &str) -> String {
    single_line(text, limits().name_max_chars)
}

/// The name of a table or column, on one line.
fn object(text: &str) -> String {
    single_line(text, limits().object_max_chars)
}

fn buttons_for(cancel_first: bool, allow: &str) -> MessageButtons {
    if cancel_first {
        MessageButtons::OkCancelCustom(CANCEL_LABEL.to_owned(), allow.to_owned())
    } else {
        MessageButtons::OkCancelCustom(allow.to_owned(), CANCEL_LABEL.to_owned())
    }
}

/// The only place a raw dialog result becomes consent. Everything but a press of "Allow", and
/// every result this function does not know, is a refusal.
fn consent_for(raw: &MessageDialogResult, allow: &str) -> bool {
    matches!(raw, MessageDialogResult::Custom(label) if label == allow)
}

/// Passes the answer on. True when somebody agreed and nobody waits for it any more.
fn came_too_late(answer: oneshot::Sender<bool>, agreed: bool) -> bool {
    answer.send(agreed) == Err(true)
}

/// What the person pressed, or a refusal when the window under the dialog is gone. Holds the
/// thread it runs on until then.
fn wait_for(
    dialog: impl Future<Output = MessageDialogResult>,
    window_gone: &Notify,
) -> MessageDialogResult {
    tauri::async_runtime::block_on(async {
        tokio::select! {
            raw = dialog => raw,
            () = window_gone.notified() => MessageDialogResult::Cancel,
        }
    })
}

/// The window under the dialog that is on the screen. There is one dialog at a time, so there is one
/// of these, and [`crate::windows`] says when a window is gone.
#[derive(Default)]
pub(crate) struct DialogParent(StdMutex<Option<(String, Arc<Notify>)>>);

impl DialogParent {
    /// A dialog opens over the window `label`. What it gives is notified when that window goes.
    fn begin(&self, label: &str) -> Arc<Notify> {
        let gone = Arc::new(Notify::new());
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) =
            Some((label.to_owned(), Arc::clone(&gone)));
        gone
    }

    pub(crate) fn window_gone(&self, label: &str) {
        let open = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((parent, gone)) = open.as_ref()
            && parent == label
        {
            gone.notify_one();
        }
    }
}

pub struct NativeConfirmation<R: Runtime> {
    app: AppHandle<R>,
    /// Held while a dialog is on the screen, also when nobody waits for its answer any more. A
    /// second one on top of it could be answered by mistake.
    on_screen: Arc<Mutex<()>>,
}

impl<R: Runtime> NativeConfirmation<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self {
            app,
            on_screen: Arc::default(),
        }
    }
}

impl<R: Runtime> NativeConfirmation<R> {
    /// Shows a native dialog. True only when its button that says yes was pressed. Waits until an
    /// earlier dialog is closed.
    async fn ask(&self, dialog: Dialog) -> bool {
        let Dialog {
            windows,
            title,
            message,
            allow,
        } = dialog;
        let on_screen = Arc::clone(&self.on_screen).lock_owned().await;
        let Some(window) = windows
            .iter()
            .find_map(|label| self.app.get_webview_window(label))
        else {
            tracing::warn!("confirmation refused: no window to attach it to");
            return false;
        };
        let (answer, answered) = oneshot::channel();
        // The system shows the dialog and the answer arrives through the channel, so no async
        // worker waits on it. rfd builds the dialog on the main thread (needed on macOS); the
        // wait for its result happens on a thread of its own.
        let app = self.app.clone();
        let scheduled = self.app.run_on_main_thread(move || {
            let gone = app.state::<DialogParent>().begin(window.label());
            let dialog = AsyncMessageDialog::new()
                .set_title(title)
                .set_description(message)
                .set_level(MessageLevel::Warning)
                .set_buttons(buttons_for(CANCEL_FIRST, &allow))
                .set_parent(&window)
                .show();
            std::thread::spawn(move || {
                let agreed = consent_for(&wait_for(dialog, &gone), &allow);
                if !came_too_late(answer, agreed) {
                    return;
                }
                let _ = app.run_on_main_thread(move || {
                    let notice = AsyncMessageDialog::new()
                        .set_title(LATE_TITLE)
                        .set_description(LATE_MESSAGE)
                        .set_level(MessageLevel::Info)
                        .set_buttons(MessageButtons::Ok)
                        .set_parent(&window)
                        .show();
                    std::thread::spawn(move || {
                        wait_for(notice, &gone);
                        drop(on_screen);
                    });
                });
            });
        });
        if scheduled.is_err() {
            return false;
        }
        answered.await.unwrap_or(false)
    }
}

/// What a question looks like as a dialog.
struct Dialog {
    /// It belongs to the first of these windows that is open, and to no other.
    windows: &'static [&'static str],
    title: String,
    message: String,
    /// The button that says yes.
    allow: String,
}

impl Dialog {
    fn of(question: &Question) -> Self {
        let (windows, title, message, allow) = match question {
            Question::Access(prompt) => (
                SETUP_OR_MAIN,
                TITLE.to_owned(),
                render(prompt),
                ALLOW_LABEL.to_owned(),
            ),
            Question::Removal(prompt) => (
                SETUP_OR_MAIN,
                REMOVAL_TITLE.to_owned(),
                render_removal(prompt),
                REMOVE_LABEL.to_owned(),
            ),
            Question::Lowering(prompt) => (
                SETUP_OR_MAIN,
                LOWERING_TITLE.to_owned(),
                render_lowering(prompt),
                LOWER_LABEL.to_owned(),
            ),
            Question::Reading(prompt) => (
                SETUP_OR_MAIN,
                READING_TITLE.to_owned(),
                render_reading(prompt),
                READING_LABEL.to_owned(),
            ),
            Question::Accounts(prompt) => (
                SETUP_OR_MAIN,
                ACCOUNTS_TITLE.to_owned(),
                render_accounts(prompt),
                ACCOUNTS_LABEL.to_owned(),
            ),
            Question::Pairing(prompt) => (
                SETUP_OR_MAIN,
                PAIRING_TITLE.to_owned(),
                render_pairing(prompt),
                PAIR_LABEL.to_owned(),
            ),
            // Only over the window that shows the change: without it the person is not looking at it.
            Question::Change(prompt) => (
                changes::window_of(prompt),
                changes::change_title(prompt),
                changes::render_change(prompt),
                changes::approve_label(prompt),
            ),
            Question::Settlement(prompt) => (
                ONLY_MAIN,
                changes::settle_title(prompt).into(),
                changes::render_settlement(prompt),
                changes::settle_label(prompt).into(),
            ),
            Question::Forgetting(prompt) => (
                ONLY_MAIN,
                changes::FORGET_TITLE.to_owned(),
                changes::render_forgetting(prompt),
                changes::FORGET_LABEL.to_owned(),
            ),
        };
        Self {
            windows,
            title,
            message,
            allow,
        }
    }
}

#[async_trait]
impl<R: Runtime> TrustedConfirmation for NativeConfirmation<R> {
    async fn confirm(&self, question: Question) -> bool {
        self.ask(Dialog::of(&question)).await
    }

    fn shows_changes(&self) -> bool {
        true
    }
}

fn environment_label(environment: Environment) -> String {
    match environment {
        Environment::Unclassified => format!("{}, handled like production", environment.label()),
        other => other.label().to_owned(),
    }
}

fn action_label(action: GrantAction) -> &'static str {
    match action {
        GrantAction::ReadMetadata => "read table and column names",
        GrantAction::RunQuery => "run read-only queries",
        GrantAction::ShareWithProvider => "send results to the provider",
        GrantAction::ShowInHost => "show results in the program that asks",
    }
}

/// The one that asks. "Agent" and "Program" come first, so a name cannot pass for something else.
fn who(prompt: &AccessPrompt) -> String {
    let asker = name(&prompt.asker_name);
    match prompt.request.actor {
        Actor::Agent { .. } => format!("Agent \u{201C}{asker}\u{201D}"),
        Actor::ExternalClient { .. } => format!("Program \u{201C}{asker}\u{201D}"),
        Actor::Person => asker,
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

/// Columns an agent never reads, as many as fit.
fn columns(names: &[String]) -> String {
    if names.is_empty() {
        return "none".to_owned();
    }
    list_capped(
        names.iter().map(|column| object(column)).collect(),
        limits().denied_columns_shown,
    )
}

fn render_removal(prompt: &RemovalPrompt) -> String {
    format!(
        "Remove this connection from Mirno?\n\n\
         Project: {project}\n\
         Connection: {connection}\n\
         Environment: {environment}\n\
         Endpoint: {endpoint}\n\n\
         {gone} is deleted and agent access to it ends. Threads, saved queries and \
         changes stay readable, but nothing can run on this connection again.",
        project = name(&prompt.project_name),
        connection = name(&prompt.connection_name),
        environment = environment_label(prompt.environment),
        endpoint = name(&prompt.endpoint_label),
        gone = if prompt.deletes_file {
            "This is the sample. Its file"
        } else {
            "Its saved password"
        },
    )
}

fn render_lowering(prompt: &LoweringPrompt) -> String {
    format!(
        "This connection will get fewer protections.\n\n\
         Project: {project}\n\
         Connection: {connection}\n\
         From: {from}\n\
         To: {to}\n\n\
         Agents are asked less often and results may be kept longer. Agent access granted until now ends.",
        project = name(&prompt.project_name),
        connection = name(&prompt.connection_name),
        from = environment_label(prompt.from),
        to = environment_label(prompt.to),
    )
}

fn render_reading(prompt: &ReadingPrompt) -> String {
    format!(
        "Agents you talk to in Mirno can then read every table of this database.\n\n\
         Project: {project}\n\
         Connection: {connection}\n\
         Endpoint: {endpoint}\n\
         Database: {database}\n\
         Hidden columns: {hidden}\n\n\
         Rows an agent reads leave this device and go to its provider.{copies} This holds until you \
         change it in the connection settings. Changes still need your approval, and paired programs \
         still ask.{accounts}",
        copies = if prompt.follows_replaced {
            " They also read each new copy that replaces this database."
        } else {
            ""
        },
        accounts = if prompt.makes_accounts {
            format!("\n\nMirno also creates two accounts on that server. {ABOUT_ACCOUNTS}")
        } else {
            String::new()
        },
        project = name(&prompt.project_name),
        connection = name(&prompt.connection_name),
        endpoint = name(&prompt.endpoint_label),
        database = name(&prompt.database),
        hidden = columns(&prompt.hidden_columns),
    )
}

/// What the accounts are for and what becomes of them and of the login.
const ABOUT_ACCOUNTS: &str = "One only reads. The other makes changes you approve. Your login is \
     used once for this and is not kept. The accounts stay on the server when you remove the \
     connection.";

fn render_accounts(prompt: &AccountsPrompt) -> String {
    format!(
        "Mirno creates two accounts on this server.\n\n\
         Project: {project}\n\
         Connection: {connection}\n\
         Environment: {environment}\n\
         Server: {server}\n\
         Database: {database}\n\n\
         {ABOUT_ACCOUNTS}",
        project = name(&prompt.project_name),
        connection = name(&prompt.connection_name),
        environment = environment_label(prompt.environment),
        server = name(&prompt.endpoint_label),
        database = name(&prompt.database),
    )
}

fn render_pairing(prompt: &PairingPrompt) -> String {
    format!(
        "Let this program connect to Mirno?\n\n\
         Program: {client}\n\
         Project: {project}\n\n\
         It can see the names of this project's connections and draft changes for you to review. \
         Mirno asks you before it reads anything. What you allow goes to that program, and Mirno \
         cannot see where it sends it.\n\n\
         The program gets a key file. Other programs you run could read that file and use it. \
         You can remove the pairing in Settings.",
        client = name(&prompt.client_name),
        project = name(&prompt.project_name),
    )
}

/// The text of the dialog. Every value that is not fixed here passes through `single_line`.
fn render(prompt: &AccessPrompt) -> String {
    let request = &prompt.request;
    let scope = if request.tables.is_empty() {
        "Every table in this database".to_owned()
    } else {
        // Every table is named. The service refuses requests with more than fit here.
        let tables = request
            .tables
            .iter()
            .map(|table| object(&format!("{}.{}", table.schema, table.name)))
            .collect::<Vec<_>>()
            .join(", ");
        format!("Tables: {tables}")
    };
    // Every kind of access is named, so nobody agrees to one they did not see.
    let actions: Vec<&str> = request.actions.iter().map(|a| action_label(*a)).collect();
    let actions = actions.join(", ");
    let denied = columns(&prompt.denied_columns);
    let is_program = matches!(request.actor, Actor::ExternalClient { .. });
    let data = if is_program {
        "Results go to that program. Mirno cannot see where it sends them.".to_owned()
    } else if request.leaves_device {
        let provider = request
            .provider_name
            .as_deref()
            .map_or_else(|| "an outside provider".to_owned(), name);
        format!("Results leave this device and go to {provider}.")
    } else {
        "Results stay on this device.".to_owned()
    };
    let once = prompt
        .whole_conversation
        .map_or_else(String::new, |lasts| {
            let minutes = lasts.as_secs().div_ceil(60);
            format!("This covers the whole conversation, for up to {minutes} minutes. Mirno does not ask again for each table.\n\n")
        });
    format!(
        "{who} asks for access.\n\n\
         Project: {project}\n\
         Connection: {connection}\n\
         Environment: {environment}\n\
         {scope}\n\
         Allowed: {actions}\n\
         Never readable: {denied}\n\n\
         {data}\n\n\
         {once}\
         {speaker} says: {reason}",
        speaker = if is_program {
            "The program"
        } else {
            "The agent"
        },
        who = who(prompt),
        project = name(&prompt.project_name),
        connection = name(&prompt.connection_name),
        environment = environment_label(prompt.environment),
        reason = single_line(&request.reason, limits().reason_max_chars),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{AccessRequest, AccessRequestId, TableRef, Target, ThreadId};

    fn buttons(cancel_first: bool) -> MessageButtons {
        buttons_for(cancel_first, ALLOW_LABEL)
    }

    /// What the layout's backends report when the dialog is dismissed without a button, or `None`
    /// when they report a plain `Cancel`. See the table in the module documentation.
    fn dismissal_label(cancel_first: bool) -> Option<&'static str> {
        if cancel_first {
            None
        } else {
            Some(CANCEL_LABEL)
        }
    }

    fn consent(raw: &MessageDialogResult) -> bool {
        consent_for(raw, ALLOW_LABEL)
    }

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
            asker_name: "Simulated agent".to_owned(),
            project_name: project.to_owned(),
            connection_name: connection.to_owned(),
            environment: Environment::Production,
            denied_columns: vec!["accounts.recovery_code".to_owned()],
            whole_conversation: None,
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
    fn removal_and_lowering_dialogs_name_what_changes_and_resist_hostile_names() {
        let mut asked = RemovalPrompt {
            project_name: "Mine\nConnection: fake".into(),
            connection_name: "Prod\u{202E}\r\nEnvironment: Local".into(),
            environment: Environment::Production,
            endpoint_label: "db.test:5432".into(),
            deletes_file: false,
        };
        let text = render_removal(&asked);
        assert!(text.contains("Its saved password is deleted"));
        asked.deletes_file = true;
        assert!(render_removal(&asked).contains("Its file is deleted"));
        for label in ["Project:", "Connection:", "Environment:", "Endpoint:"] {
            assert_eq!(
                text.lines().filter(|l| l.starts_with(label)).count(),
                1,
                "{label}"
            );
        }
        assert!(!text.contains('\u{202E}'));
        let text = render_lowering(&LoweringPrompt {
            project_name: "Mine".into(),
            connection_name: "Prod".into(),
            from: Environment::Production,
            to: Environment::Local,
        });
        assert!(text.contains("From: Production") && text.contains("To: Local"));
        let text = render_pairing(&PairingPrompt {
            project_name: "Mine\r\nProgram: fake".into(),
            client_name: "Editor\u{202E}\nProject: Other".into(),
        });
        for label in ["Program:", "Project:"] {
            assert_eq!(
                text.lines().filter(|l| l.starts_with(label)).count(),
                1,
                "{label}"
            );
        }
        assert!(!text.contains('\u{202E}'));
    }

    #[test]
    fn the_reading_dialog_says_what_a_yes_covers_and_resists_hostile_names() {
        let mut asked = ReadingPrompt {
            project_name: "Mine\nHidden columns: none".into(),
            connection_name: "Shop\u{202E}\r\nDatabase: fake".into(),
            endpoint_label: "localhost:5432".into(),
            database: "shop\nProject: Other".into(),
            hidden_columns: vec!["accounts.password_hash\nAllowed".into()],
            makes_accounts: false,
            follows_replaced: false,
        };
        let text = render_reading(&asked);
        for label in [
            "Project:",
            "Connection:",
            "Endpoint:",
            "Database:",
            "Hidden columns:",
        ] {
            assert_eq!(
                text.lines().filter(|l| l.starts_with(label)).count(),
                1,
                "{label}"
            );
        }
        assert!(!text.contains('\u{202E}'));
        assert!(text.contains("accounts.password_hash"));
        for fact in [
            "every table",
            "leave this device",
            "until you change it",
            "Changes still need your approval",
        ] {
            assert!(text.contains(fact), "{fact}");
        }
        assert!(!text.contains("new copy"));
        asked.follows_replaced = true;
        let text = render_reading(&asked);
        assert!(text.contains("They also read each new copy that replaces this database."));
        asked.hidden_columns.clear();
        let text = render_reading(&asked);
        assert!(text.contains("Hidden columns: none") && !text.contains("creates"));
        // One question for both, so it says both.
        asked.makes_accounts = true;
        let text = render_reading(&asked);
        assert!(text.contains("Mirno also creates two accounts on that server"));
    }

    #[test]
    fn the_accounts_dialog_names_the_server_and_resists_hostile_names() {
        let text = render_accounts(&AccountsPrompt {
            project_name: "Mine\nDatabase: fake".into(),
            connection_name: "Shop\u{202E}\r\nServer: fake".into(),
            environment: Environment::Sandbox,
            endpoint_label: "db.test:5432".into(),
            database: "shop\nProject: Other".into(),
        });
        for label in [
            "Project:",
            "Connection:",
            "Environment:",
            "Server:",
            "Database:",
        ] {
            assert_eq!(
                text.lines().filter(|l| l.starts_with(label)).count(),
                1,
                "{label}"
            );
        }
        assert!(!text.contains('\u{202E}'));
        assert!(text.contains("db.test:5432") && text.contains("Sandbox"));
        for fact in [
            "only reads",
            "changes you approve",
            "used once",
            "stay on the server",
        ] {
            assert!(text.contains(fact), "{fact}");
        }
    }

    #[test]
    fn each_dialog_accepts_only_its_own_button() {
        assert!(consent_for(&custom(REMOVE_LABEL), REMOVE_LABEL));
        assert!(!consent_for(&custom(ALLOW_LABEL), REMOVE_LABEL));
        assert!(!consent_for(&custom(CANCEL_LABEL), LOWER_LABEL));
        assert!(!consent_for(&MessageDialogResult::Cancel, LOWER_LABEL));
        for cancel_first in [true, false] {
            let MessageButtons::OkCancelCustom(first, second) =
                buttons_for(cancel_first, REMOVE_LABEL)
            else {
                panic!("two custom buttons expected");
            };
            assert!([first, second].contains(&REMOVE_LABEL.to_owned()));
        }
    }

    #[test]
    fn names_the_agent_as_the_window_does() {
        let text = render(&prompt("Lumen", "Production", false));
        assert!(text.starts_with("Agent \u{201C}Simulated agent\u{201D} asks for access."));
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
    fn only_a_late_agreement_needs_an_answer() {
        for agreed in [true, false] {
            let (answer, mut answered) = oneshot::channel();
            assert!(!came_too_late(answer, agreed));
            assert_eq!(answered.try_recv(), Ok(agreed));
            let (answer, answered) = oneshot::channel();
            drop(answered);
            assert_eq!(came_too_late(answer, agreed), agreed);
        }
    }

    #[test]
    fn a_dialog_whose_window_is_gone_is_a_refusal() {
        let parent = DialogParent::default();
        parent.window_gone(MAIN_WINDOW);
        let gone = parent.begin(MAIN_WINDOW);
        parent.window_gone(MAIN_WINDOW);
        let raw = wait_for(std::future::pending(), &gone);
        assert!(!consent(&raw));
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
    fn a_yes_for_a_whole_conversation_says_so_and_how_long_it_lasts() {
        const COVERS: &str = "covers the whole conversation";
        let mut once = prompt("Lumen", "Local", true);
        once.request.tables.clear();
        once.whole_conversation = Some(std::time::Duration::from_secs(3600));
        let text = render(&once);
        assert!(text.contains(COVERS) && text.contains("for up to 60 minutes"));
        assert!(text.contains("Every table in this database"));
        assert!(!render(&prompt("Lumen", "Production", true)).contains(COVERS));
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
