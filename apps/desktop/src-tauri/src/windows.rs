//! What every window of the app has in common: what it may show, how it is brought forward, and
//! how it is closed.

use std::time::Duration;

use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Window,
    WindowEvent,
};

use crate::closing::{CloseDesk, Step};
use crate::confirm::DialogParent;
use crate::place::WindowPlace;
use mirno_contracts::defaults::WindowSize;

use crate::{MAIN_WINDOW, REVIEW_WINDOW, SETUP_WINDOW};

fn is_ours(label: &str) -> bool {
    [MAIN_WINDOW, SETUP_WINDOW, REVIEW_WINDOW].contains(&label)
}

/// The host holds every close, asks the page, and closes the window only when the page says so,
/// has not answered in time, or cannot be asked.
pub(crate) fn on_window_event(window: &Window, event: &WindowEvent) {
    let label = window.label();
    if !is_ours(label) {
        return;
    }
    if label == MAIN_WINDOW {
        let place = window.state::<WindowPlace>();
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => place.note(window),
            WindowEvent::Focused(false) | WindowEvent::Destroyed => place.keep(),
            _ => {}
        }
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            request_close(window.app_handle(), label);
        }
        WindowEvent::Destroyed => {
            window.state::<DialogParent>().window_gone(label);
            // Nothing is typed in the review window, so it goes with the main window.
            if label == MAIN_WINDOW
                && let Some(review) = window.app_handle().get_webview_window(REVIEW_WINDOW)
            {
                let _ = review.destroy();
            }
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

pub(crate) fn bring_forward<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

pub(crate) fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        bring_forward(&window);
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

/// Where a window opens that has no place of its own. Windows puts each a step further down, also
/// when it does not fit there.
pub(crate) fn placed_new<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
) -> WebviewWindowBuilder<'a, R, M> {
    if cfg!(windows) {
        builder.center()
    } else {
        builder
    }
}

/// The page address of a second window: the app's own page, the surface it is and what to show.
pub(crate) fn page_query(surface: &str, target: &[(&str, &str)]) -> String {
    let mut query = format!("surface={surface}");
    for (key, value) in target {
        let encoded = Url::parse("http://x/")
            .map(|mut url| {
                url.query_pairs_mut().append_pair(key, value);
                url.query().unwrap_or_default().to_owned()
            })
            .unwrap_or_default();
        query.push('&');
        query.push_str(&encoded);
    }
    query
}

/// Makes a second window that belongs to the main one. Has to run on the main thread.
pub(crate) fn open_child<R: Runtime>(
    app: &AppHandle<R>,
    label: &str,
    title: &str,
    size: WindowSize,
    query: &str,
) -> tauri::Result<()> {
    let builder = WebviewWindowBuilder::new(
        app,
        label,
        WebviewUrl::App(format!("index.html?{query}").into()),
    )
    .title(title)
    .inner_size(f64::from(size.width_px), f64::from(size.height_px))
    .min_inner_size(f64::from(size.min_width_px), f64::from(size.min_height_px));
    let mut builder = placed_new(guarded(builder, app));
    if let Some(main) = app.get_webview_window(MAIN_WINDOW) {
        builder = builder.parent(&main)?;
    }
    builder.build()?;
    Ok(())
}

/// A window that cannot be pointed anywhere but at the app, and cannot open another one. It is
/// never larger than the screen, with the title bar that Windows adds. Every window is made through
/// this.
pub(crate) fn guarded<'a, R: Runtime, M: Manager<R>>(
    builder: WebviewWindowBuilder<'a, R, M>,
    manager: &M,
) -> WebviewWindowBuilder<'a, R, M> {
    let dev_url = if tauri::is_dev() {
        manager.config().build.dev_url.clone()
    } else {
        None
    };
    builder
        .on_navigation(move |url| {
            let allowed = is_app_url(url, dev_url.as_ref());
            if !allowed {
                tracing::warn!(scheme = url.scheme(), "navigation blocked");
            }
            allowed
        })
        .on_new_window(|_url, _features| NewWindowResponse::Deny)
        .prevent_overflow()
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
}
