//! The native shell. It owns the windows and the service. Each window has commands of its own.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

mod closing;
mod confirm;
mod help;
mod host;
mod logging;
#[cfg(target_os = "macos")]
mod menu;
mod notices;
mod open_panel;
mod place;
mod review;
mod sanitize;
mod setup;
mod startup;
mod updates;
mod windows;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tauri::{App, AppHandle, Manager, RunEvent, WebviewWindowBuilder};

use crate::closing::CloseDesk;
use crate::host::{Host, HostControl};
use crate::windows::{focus_main, guarded, on_window_event, request_close};

/// Label of the window defined in `tauri.conf.json`. Commands check it on every call.
pub const MAIN_WINDOW: &str = "main";

/// Label of the setup window, created by the host when the service asks for it. It has its own
/// capability and its own command.
pub const SETUP_WINDOW: &str = "setup";

/// Label of the window that shows one change before it is approved. Created by the host when the
/// service asks for it, with its own capability and its own command.
pub const REVIEW_WINDOW: &str = "review";

/// Starts the app. Returns when the app has exited.
pub fn run() {
    logging::init();
    let (host, control) = host::host();
    let control = Arc::new(control);
    let exiting = Arc::new(AtomicBool::new(false));

    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::build).on_menu_event({
        let control = control.clone();
        move |app, event| menu::on_event(app, &control, &event)
    });
    let built = builder
        // Must be first so a second launch is detected before anything else starts.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main(app)
        }))
        .manage(host)
        .manage(CloseDesk::default())
        .manage(confirm::DialogParent::default())
        .manage(place::WindowPlace::default())
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            host::request,
            host::subscribe,
            host::setup_request,
            host::review_request,
            host::watch_close,
            host::answer_close
        ])
        .setup({
            let control = control.clone();
            move |app| {
                if let Ok(folder) = app.path().app_log_dir() {
                    logging::keep_in(&folder);
                }
                create_main_window(app)?;
                start_service(app.handle().clone(), control.clone());
                Ok(())
            }
        })
        .build(tauri::generate_context!());

    let app = match built {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(%error, "the app could not be built");
            std::process::exit(1);
        }
    };

    app.run(move |handle, event| match event {
        RunEvent::ExitRequested { api, code, .. } => {
            // Quitting asks the windows first, by the same path as their close buttons. When the
            // last window has gone the request comes again, with nothing left to ask.
            if code.is_none()
                && !exiting.load(Ordering::SeqCst)
                && handle.get_webview_window(MAIN_WINDOW).is_some()
            {
                api.prevent_exit();
                request_close(handle, MAIN_WINDOW);
                return;
            }
            // The first request pauses the exit while the service stops; the second is ours.
            if exiting.swap(true, Ordering::SeqCst) {
                return;
            }
            api.prevent_exit();
            let handle = handle.clone();
            let control = control.clone();
            tauri::async_runtime::spawn(async move {
                stop_service(&handle, &control).await;
                handle.exit(0);
            });
        }
        // The system can quit the app (Quit in the Dock on macOS, or logging out) without an exit request.
        // Stop the service here, still bounded by the same grace period.
        RunEvent::Exit => {
            // Quit in the Dock ends the app without closing its windows.
            handle.state::<place::WindowPlace>().keep();
            if !exiting.swap(true, Ordering::SeqCst) {
                tauri::async_runtime::block_on(stop_service(handle, &control));
            }
        }
        _ => {}
    });
}

fn create_main_window(app: &mut App) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == MAIN_WINDOW)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    let builder = guarded(
        WebviewWindowBuilder::from_config(app.handle(), &config)?,
        app.handle(),
    );
    place::placed(builder, app.handle(), &config).build()?;
    Ok(())
}

/// Builds the service off the UI thread.
fn start_service(handle: AppHandle, control: Arc<HostControl>) {
    tauri::async_runtime::spawn(async move {
        match startup::build_service(&handle).await {
            Ok(service) => {
                tracing::info!("service started");
                control.ready(service);
            }
            Err(error) => {
                tracing::error!(code = ?error.code, "service failed to start");
                control.failed(error);
            }
        }
    });
}

async fn stop_service(handle: &AppHandle, control: &HostControl) {
    let shutdown = async {
        if let Some(host) = handle.try_state::<Host>() {
            host.close_window_session().await;
        }
        if let Some(service) = control.stop().await {
            service.shutdown().await;
        }
    };
    let limit = Duration::from_millis(mirno_contracts::defaults().limits.shutdown.total_ms);
    if tokio::time::timeout(limit, shutdown).await.is_err() {
        tracing::warn!("the service did not stop in time; exiting anyway");
    }
}

#[cfg(test)]
mod tests {
    use mirno_contracts::defaults;

    /// Tauri reads its own file, so what it repeats from the defaults is compared here.
    #[test]
    fn the_app_settings_match_the_defaults() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json is JSON");
        let product = &defaults().product;
        assert_eq!(config["identifier"], product.development_identifier);
        assert_eq!(config["productName"], product.name);
        assert_eq!(config["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(config["build"]["devUrl"], defaults().dev_server.origin());
    }
}
