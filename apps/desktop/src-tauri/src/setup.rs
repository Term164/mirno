//! The setup window and the native things only the host can do for it.
//!
//! The window is labelled `setup` and has its own capability, so it can call `setup_request` and
//! nothing else. It loads the same bundle as the main window with `?surface=setup`, which is how
//! the page knows which surface it is. The window is created here, never by the webview.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
use mirno_contracts::{ErrorCode, FilePurpose, ServiceError};
use mirno_core::{SetupHost, SetupTarget};
use rfd::AsyncFileDialog;
use tauri::webview::NewWindowResponse;
use tauri::{AppHandle, Manager, Runtime, Url, WebviewUrl, WebviewWindowBuilder};
use tokio::sync::oneshot;

use crate::open_panel::keep_links;
use crate::{MAIN_WINDOW, SETUP_WINDOW, is_app_url};

/// The page address the setup window opens: the app's own page plus its surface and target.
fn setup_query(target: &SetupTarget) -> String {
    let mut query = String::from("surface=setup");
    let mut add = |key: &str, value: &str| {
        let encoded: String = Url::parse("http://x/")
            .map(|mut url| {
                url.query_pairs_mut().append_pair(key, value);
                url.query().unwrap_or_default().to_owned()
            })
            .unwrap_or_default();
        query.push('&');
        query.push_str(&encoded);
    };
    if let Some(project) = &target.project_id {
        add("projectId", project.as_str());
    }
    if let Some(connection) = &target.connection_id {
        add("connectionId", connection.as_str());
    }
    query
}

fn disabled(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

pub struct NativeSetupHost<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> NativeSetupHost<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> NativeSetupHost<R> {
    /// Shows a file dialog over a window. `None` when the person closes it. `opened` runs once
    /// the dialog is on screen.
    async fn pick(
        &self,
        window: &'static str,
        no_window: &'static str,
        prepared: impl FnOnce(AsyncFileDialog) -> AsyncFileDialog + Send + 'static,
        opened: fn(),
    ) -> Result<Option<PathBuf>, ServiceError> {
        let parent = self
            .app
            .get_webview_window(window)
            .ok_or_else(|| disabled(no_window))?;
        let (answer, answered) = oneshot::channel();
        // Same pattern as the confirmation dialogs: build on the main thread, wait elsewhere.
        self.app
            .run_on_main_thread(move || {
                let picked = prepared(AsyncFileDialog::new().set_parent(&parent)).pick_file();
                opened();
                std::thread::spawn(move || {
                    let handle = tauri::async_runtime::block_on(picked);
                    let _ = answer.send(handle.map(|file| file.path().to_path_buf()));
                });
            })
            .map_err(|_| disabled("The file dialog could not be opened."))?;
        answered
            .await
            .map_err(|_| disabled("The file dialog could not be opened."))
    }
}

fn dialog_title(purpose: FilePurpose) -> &'static str {
    match purpose {
        FilePurpose::SqliteFile => "Choose a SQLite file",
        FilePurpose::CaFile => "Choose a certificate authority file",
        FilePurpose::SshKeyFile => "Choose an SSH key file",
    }
}

/// The file endings the dialog offers. An SSH key has none of its own.
fn dialog_extensions(purpose: FilePurpose) -> Option<&'static [String]> {
    let known = &mirno_contracts::defaults().setup.file_extensions;
    match purpose {
        FilePurpose::SqliteFile => Some(&known.sqlite),
        FilePurpose::CaFile => Some(&known.certificate_authority),
        FilePurpose::SshKeyFile => None,
    }
}

#[async_trait]
impl<R: Runtime> SetupHost for NativeSetupHost<R> {
    async fn open_setup_window(&self, target: SetupTarget) -> Result<(), ServiceError> {
        let app = self.app.clone();
        let (answer, answered) = oneshot::channel();
        // Windows are created on the main thread.
        self.app
            .run_on_main_thread(move || {
                let _ = answer.send(open_or_focus(&app, &target));
            })
            .map_err(|_| disabled("The setup window could not be opened."))?;
        answered
            .await
            .map_err(|_| disabled("The setup window could not be opened."))?
    }

    async fn choose_file(&self, purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        let prepared = move |dialog: AsyncFileDialog| {
            let dialog = dialog.set_title(dialog_title(purpose));
            match dialog_extensions(purpose) {
                Some(extensions) => dialog.add_filter("Supported files", extensions),
                None => dialog,
            }
        };
        self.pick(
            SETUP_WINDOW,
            "Open the setup window to choose a file.",
            prepared,
            || {},
        )
        .await
    }

    async fn choose_program(
        &self,
        name: &str,
        near: Option<PathBuf>,
    ) -> Result<Option<PathBuf>, ServiceError> {
        let title = format!("Choose the program of {name}");
        let folder = near.as_deref().and_then(Path::parent).map(Path::to_owned);
        let prepared = move |dialog: AsyncFileDialog| {
            // Installers put programs in hidden folders.
            let dialog = dialog.set_title(title).set_show_hidden_files(true);
            match folder {
                Some(folder) => dialog.set_directory(folder),
                None => dialog,
            }
        };
        self.pick(
            MAIN_WINDOW,
            "Open the main window to choose a program.",
            prepared,
            keep_links,
        )
        .await
    }
}

fn open_or_focus<R: Runtime>(app: &AppHandle<R>, target: &SetupTarget) -> Result<(), ServiceError> {
    let query = setup_query(target);
    let failed = |error: &dyn std::fmt::Display| {
        tracing::error!(%error, "the setup window could not be opened");
        disabled("The setup window could not be opened.")
    };
    if let Some(window) = app.get_webview_window(SETUP_WINDOW) {
        // It may hold input nobody saved, so it is brought forward and never pointed elsewhere.
        let same = window
            .url()
            .is_ok_and(|url| url.query() == Some(query.as_str()));
        let _ = window.unminimize();
        let _ = window.show();
        window.set_focus().map_err(|e| failed(&e))?;
        return if same {
            Ok(())
        } else {
            Err(ServiceError::new(
                ErrorCode::Busy,
                "The connection window is already open. Finish or close it first.",
            ))
        };
    }
    let dev_url = if tauri::is_dev() {
        app.config().build.dev_url.clone()
    } else {
        None
    };
    let size = mirno_contracts::defaults().setup.window;
    let mut builder = WebviewWindowBuilder::new(
        app,
        SETUP_WINDOW,
        WebviewUrl::App(format!("index.html?{query}").into()),
    )
    .title("Connection")
    .inner_size(f64::from(size.width_px), f64::from(size.height_px))
    .min_inner_size(f64::from(size.min_width_px), f64::from(size.min_height_px))
    .on_navigation(move |url| {
        let allowed = is_app_url(url, dev_url.as_ref());
        if !allowed {
            tracing::warn!(scheme = url.scheme(), "navigation blocked");
        }
        allowed
    })
    .on_new_window(|_url, _features| NewWindowResponse::Deny);
    if let Some(main) = app.get_webview_window(MAIN_WINDOW) {
        builder = builder.parent(&main).map_err(|e| failed(&e))?;
    }
    builder.build().map_err(|e| failed(&e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_names_the_surface_and_encodes_the_target() {
        let target = SetupTarget {
            project_id: Some("prj_a b".into()),
            connection_id: Some("con&x=1".into()),
        };
        let query = setup_query(&target);
        assert!(query.starts_with("surface=setup&"));
        let parsed = Url::parse(&format!("http://x/?{query}")).expect("a url");
        let pairs: Vec<(String, String)> = parsed
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        assert_eq!(
            pairs,
            [
                ("surface".to_owned(), "setup".to_owned()),
                ("projectId".to_owned(), "prj_a b".to_owned()),
                ("connectionId".to_owned(), "con&x=1".to_owned()),
            ]
        );
        assert_eq!(
            setup_query(&SetupTarget {
                project_id: None,
                connection_id: None
            }),
            "surface=setup"
        );
    }
}
