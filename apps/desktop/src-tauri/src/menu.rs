//! The macOS menu bar.
//!
//! The standard Quit item ends the process without asking any window, so unsaved input would be
//! lost. This one closes the windows the way their close buttons do.
//!
//! The standard Close Window item takes Cmd+W, which closes a tab here as in other programs with
//! tabs. The page handles that key, and the window closes with Shift added.

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem as Item, Submenu};
use tauri::{AppHandle, Manager, Wry};

use crate::MAIN_WINDOW;
use crate::windows::request_close;

const QUIT: &str = "quit";
const CLOSE_WINDOW: &str = "close-window";

pub fn build(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let name = app.package_info().name.clone();
    let quit = MenuItem::with_id(app, QUIT, format!("Quit {name}"), true, Some("Cmd+Q"))?;
    let application = Submenu::with_items(
        app,
        name,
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
    Menu::with_items(app, &[&application, &edit, &window])
}

pub fn on_event(app: &AppHandle, event: MenuEvent) {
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
    }
}
