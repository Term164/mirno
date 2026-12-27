//! The macOS menu bar.
//!
//! The standard Quit item ends the process without asking any window, so unsaved input would be
//! lost. This one closes the windows the way their close buttons do.
//!
//! The standard Close Window item takes Cmd+W, which closes a tab here as in other programs with
//! tabs. The page handles that key, and the window closes with Shift added.

use mirno_contracts::{HelpPlace, MenuAction, defaults};
use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem as Item, Submenu};
use tauri::{AppHandle, Manager, Wry};

use crate::MAIN_WINDOW;
use crate::host::HostControl;
use crate::windows::request_close;

const QUIT: &str = "quit";
const CLOSE_WINDOW: &str = "close-window";
const CHECK_FOR_UPDATE: &str = "check-for-update";
const GUIDE: &str = "guide";
const SHORTCUTS: &str = "shortcuts";
const REPORT_PROBLEM: &str = "report-problem";
const LOG_FILE: &str = "log-file";

pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let name = app.package_info().name.clone();
    let quit = MenuItem::with_id(app, QUIT, format!("Quit {name}"), true, Some("Cmd+Q"))?;
    // Nothing leads to pages that not everyone can open yet.
    let public = defaults().product.repository.public;
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let application = Submenu::with_items(
        app,
        &name,
        true,
        &[
            &Item::about(app, None, None)?,
            &Item::separator(app)?,
            &Item::services(app, None)?,
            &Item::separator(app)?,
            &Item::hide(app, None)?,
            &Item::hide_others(app, None)?,
            &Item::show_all(app, None)?,
            &Item::separator(app)?,
            &quit,
        ],
    )?;
    // Without these items the usual editing shortcuts do nothing in a webview.
    let edit = Submenu::with_items(
        app,
        "Edit",
        true,
        &[
            &Item::undo(app, None)?,
            &Item::redo(app, None)?,
            &Item::separator(app)?,
            &Item::cut(app, None)?,
            &Item::copy(app, None)?,
            &Item::paste(app, None)?,
            &Item::select_all(app, None)?,
        ],
    )?;
    let close_window =
        MenuItem::with_id(app, CLOSE_WINDOW, "Close Window", true, Some("Shift+Cmd+W"))?;
    let window = Submenu::with_items(
        app,
        "Window",
        true,
        &[
            &Item::minimize(app, None)?,
            &Item::maximize(app, None)?,
            &Item::fullscreen(app, None)?,
            &Item::separator(app)?,
            &close_window,
        ],
    )?;
    let help = Submenu::with_items(
        app,
        "Help",
        true,
        &[
            &item(SHORTCUTS, "Keyboard Shortcuts")?,
            &Item::separator(app)?,
            &item(REPORT_PROBLEM, "Report a Problem…")?,
            &item(LOG_FILE, "Show Log File")?,
        ],
    )?;
    if public {
        application.insert(&item(CHECK_FOR_UPDATE, "Check for Updates…")?, 1)?;
        help.prepend(&item(GUIDE, &format!("{name} Guide"))?)?;
    }
    // The system adds its search field to this one.
    help.set_as_help_menu_for_nsapp()?;
    Menu::with_items(app, &[&application, &edit, &window, &help])
}

/// The log and the guide open without the service, because a service that does not start is when
/// they are needed. The rest is done in the window.
fn on_help(control: &HostControl, event: &MenuEvent) {
    let place = match event.id().as_ref() {
        GUIDE => Some(HelpPlace::Guide),
        LOG_FILE => Some(HelpPlace::LogFile),
        _ => None,
    };
    if let Some(place) = place {
        tauri::async_runtime::spawn(async move {
            if let Err(error) = crate::help::open(place).await {
                tracing::warn!(code = ?error.code, ?place, "a place of help could not be opened");
            }
        });
        return;
    }
    let action = match event.id().as_ref() {
        CHECK_FOR_UPDATE => MenuAction::CheckForUpdate,
        REPORT_PROBLEM => MenuAction::ReportProblem,
        SHORTCUTS => MenuAction::ShowShortcuts,
        _ => return,
    };
    if let Some(service) = control.running() {
        tauri::async_runtime::spawn(async move { service.menu(action).await });
    }
}

pub fn on_event(app: &AppHandle, control: &HostControl, event: &MenuEvent) {
    if event.id() == QUIT {
        request_close(app, MAIN_WINDOW);
    } else if event.id() == CLOSE_WINDOW {
        let windows = app.webview_windows();
        let front = windows
            .into_iter()
            .find(|(_, window)| window.is_focused().unwrap_or(false));
        if let Some((label, _)) = front {
            request_close(app, &label);
        }
    } else {
        on_help(control, event);
    }
}
