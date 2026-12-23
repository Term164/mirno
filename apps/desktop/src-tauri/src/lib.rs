//! The native shell. It owns the window and the service and exposes two commands to the webview.
#![cfg_attr(test, allow(clippy::expect_used, clippy::unwrap_used))]

mod closing;
mod confirm;
mod host;
mod logging;
#[cfg(target_os = "macos")]
mod menu;
mod sanitize;
mod setup;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mirno_bridge::sample_config;
use mirno_contracts::{ErrorCode, ServiceError};
use mirno_core::{Service, SetupConfig};
use mirno_store::KeyringStore;
use tauri::webview::NewWindowResponse;
use tauri::{App, AppHandle, Manager, RunEvent, Url, WebviewWindowBuilder, Window, WindowEvent};

use crate::closing::{CloseDesk, Step};
use crate::confirm::NativeConfirmation;
use crate::host::{Host, HostControl, SHUTDOWN_GRACE};
use crate::setup::NativeSetupHost;

/// Label of the window defined in `tauri.conf.json`. Commands check it on every call.
pub const MAIN_WINDOW: &str = "main";

/// Label of the setup window, created by the host when the service asks for it. It has its own
/// capability and its own command.
pub const SETUP_WINDOW: &str = "setup";

/// Starts the app. Returns when the app has exited.
pub fn run() {
    logging::init();
    let (host, control) = host::host();
    let control = Arc::new(control);
    let exiting = Arc::new(AtomicBool::new(false));

    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.menu(menu::build).on_menu_event(menu::on_event);
    let built = builder
        // Must be first so a second launch is detected before anything else starts.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            focus_main(app)
        }))
        .manage(host)
        .manage(CloseDesk::default())
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![
            host::request,
            host::subscribe,
            host::setup_request,
            host::watch_close,
            host::answer_close
        ])
        .setup({
            let control = control.clone();
            move |app| {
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
        RunEvent::Exit if !exiting.swap(true, Ordering::SeqCst) => {
            tauri::async_runtime::block_on(stop_service(handle, &control));
        }
        _ => {}
    });
}

fn is_ours(label: &str) -> bool {
    label == MAIN_WINDOW || label == SETUP_WINDOW
}

/// The host holds every close, asks the page, and closes the window only when the page says so,
/// has not answered in time, or cannot be asked.
fn on_window_event(window: &Window, event: &WindowEvent) {
    let label = window.label();
    if !is_ours(label) {
        return;
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            request_close(window.app_handle(), label);
        }
        WindowEvent::Destroyed => {
            // Closing the main window waited for the setup window. Now it can go on.
            if let Some(next) = window.state::<CloseDesk>().gone(label) {
                request_close(window.app_handle(), &next);
            }
        }
        _ => {}
    }
}

/// Starts the close of one window. The setup window belongs to the main window, so closing the
/// main window asks the setup window first, which may hold input nobody saved.
pub(crate) fn request_close(app: &AppHandle, label: &str) {
    let Some(window) = app.get_webview_window(label) else {
        return;
    };
    let desk = app.state::<CloseDesk>();
    if label == MAIN_WINDOW && app.get_webview_window(SETUP_WINDOW).is_some() {
        desk.close_after(SETUP_WINDOW, MAIN_WINDOW);
        request_close(app, SETUP_WINDOW);
        return;
    }
    match desk.requested(label) {
        Step::CloseNow => {
            let _ = window.destroy();
        }
        Step::Asking => bring_forward(&window),
        Step::Wait(id) => {
            // The person is asked something, so they have to see the window.
            bring_forward(&window);
            let limit = Duration::from_millis(mirno_contracts::defaults().windows.close_answer_ms);
            let (app, label) = (app.clone(), label.to_owned());
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(limit).await;
                if app.state::<CloseDesk>().expired(&label, id) {
                    tracing::warn!(label, "the page did not answer in time; closing the window");
                    if let Some(window) = app.get_webview_window(&label) {
                        let _ = window.destroy();
                    }
                }
            });
        }
    }
}

fn bring_forward(window: &tauri::WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

/// Origins the webview may show. In development that is the dev server; otherwise only the
/// bundled app.
pub(crate) fn is_app_url(url: &Url, dev_url: Option<&Url>) -> bool {
    if let Some(dev) = dev_url {
        return url.origin() == dev.origin();
    }
    matches!(
        (url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    )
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
    let dev_url = if tauri::is_dev() {
        app.config().build.dev_url.clone()
    } else {
        None
    };
    WebviewWindowBuilder::from_config(app.handle(), &config)?
        .on_navigation(move |url| {
            let allowed = is_app_url(url, dev_url.as_ref());
            if !allowed {
                tracing::warn!(scheme = url.scheme(), "navigation blocked");
            }
            allowed
        })
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .build()?;
    Ok(())
}

/// Builds the service off the UI thread. The sample project is the only data source for now.
fn start_service(handle: AppHandle, control: Arc<HostControl>) {
    tauri::async_runtime::spawn(async move {
        match build_service(&handle).await {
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

async fn build_service(handle: &AppHandle) -> Result<Arc<Service>, ServiceError> {
    let data_dir = handle.path().app_data_dir().map_err(|_| {
        ServiceError::new(
            ErrorCode::Internal,
            "The app data folder could not be found.",
        )
    })?;
    let confirmation = Arc::new(NativeConfirmation::new(handle.clone()));
    // Building the sample databases touches the disk, so keep it off the async threads.
    let version = handle.package_info().version.to_string();
    // Secrets go to the operating system credential store and nowhere else.
    let setup = SetupConfig::new(
        Arc::new(KeyringStore::new(
            mirno_contracts::defaults().product.slug.clone(),
        )),
        Arc::new(NativeSetupHost::new(handle.clone())),
    );
    let config = tauri::async_runtime::spawn_blocking(move || {
        sample_config(&data_dir, &version, confirmation, setup)
    })
    .await
    .map_err(|_| ServiceError::new(ErrorCode::Internal, "Preparing the sample data failed."))?
    .map_err(|error| start_failure("Preparing the sample data failed.", &error))?;
    Service::start(config).await
}

/// The window gets a fixed sentence. The cause can hold paths of the home folder, so it is only
/// written to the terminal Mirno was started from.
fn start_failure(message: &str, error: &dyn std::fmt::Display) -> ServiceError {
    tracing::error!(%error, "{message}");
    ServiceError::new(
        ErrorCode::Internal,
        format!("{message} Start Mirno from a terminal to read the cause."),
    )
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
    if tokio::time::timeout(SHUTDOWN_GRACE, shutdown)
        .await
        .is_err()
    {
        tracing::warn!("the service did not stop in time; exiting anyway");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Url {
        Url::parse(text).expect("valid test url")
    }

    #[test]
    fn production_origins_are_the_bundle_only() {
        assert!(is_app_url(&url("tauri://localhost/index.html"), None));
        assert!(is_app_url(&url("http://tauri.localhost/"), None));
        assert!(!is_app_url(&url("https://example.com/"), None));
        assert!(!is_app_url(&url("http://127.0.0.1:5177/"), None));
        assert!(!is_app_url(&url("file:///etc/passwd"), None));
        assert!(!is_app_url(&url("http://tauri.localhost.evil.test/"), None));
    }

    #[test]
    fn development_allows_only_the_dev_server() {
        let dev = url("http://127.0.0.1:5177");
        assert!(is_app_url(&url("http://127.0.0.1:5177/app"), Some(&dev)));
        assert!(!is_app_url(&url("http://127.0.0.1:5178/"), Some(&dev)));
        assert!(!is_app_url(&url("https://example.com/"), Some(&dev)));
    }

    #[test]
    fn the_identifier_matches_config_defaults() {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))
            .expect("tauri.conf.json is JSON");
        assert_eq!(
            config["identifier"].as_str(),
            Some(
                mirno_contracts::defaults()
                    .product
                    .development_identifier
                    .as_str()
            )
        );
        assert_eq!(
            config["productName"].as_str(),
            Some(mirno_contracts::defaults().product.name.as_str())
        );
    }
}
