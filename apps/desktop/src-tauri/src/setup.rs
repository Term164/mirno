//! The setup window and the native things only the host can do for the service.
//!
//! The window is labelled `setup` and has its own capability, so it can call `setup_request` and
//! nothing else. It loads the same bundle as the main window with `?surface=setup`, which is how
//! the page knows which surface it is. The window is created here, never by the webview.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use mirno_contracts::{ErrorCode, FilePurpose, ProposalId, ServiceError};
use mirno_core::{FileDialogs, HostWindows, SetupTarget};
use rfd::{AsyncFileDialog, FileHandle};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::oneshot;

use crate::open_panel::keep_links;
use crate::review;
use crate::windows::{bring_forward, open_child, page_query};
use crate::{MAIN_WINDOW, SETUP_WINDOW};

/// The page address the setup window opens: the app's own page plus its surface and target.
fn setup_query(target: &SetupTarget) -> String {
    let project = target
        .project_id
        .as_ref()
        .map(|id| ("projectId", id.as_str()));
    let connection = target
        .connection_id
        .as_ref()
        .map(|id| ("connectionId", id.as_str()));
    let others = target.other_databases.then_some(("otherDatabases", "true"));
    let named: Vec<(&str, &str)> = project
        .into_iter()
        .chain(connection)
        .chain(others)
        .collect();
    page_query("setup", &named)
}

pub(crate) fn disabled(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::CapabilityDisabled, message)
}

pub struct NativeHost<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> NativeHost<R> {
    pub fn new(app: AppHandle<R>) -> Self {
        Self { app }
    }
}

impl<R: Runtime> NativeHost<R> {
    /// Windows are created on the main thread.
    async fn on_main_thread(
        &self,
        failure: &'static str,
        work: impl FnOnce(&AppHandle<R>) -> Result<(), ServiceError> + Send + 'static,
    ) -> Result<(), ServiceError> {
        let app = self.app.clone();
        let (answer, answered) = oneshot::channel();
        self.app
            .run_on_main_thread(move || {
                let _ = answer.send(work(&app));
            })
            .map_err(|_| disabled(failure))?;
        answered.await.map_err(|_| disabled(failure))?
    }

    /// Shows a file dialog over a window. `None` when the person closes it. `opened` runs once
    /// the dialog is on screen.
    async fn pick<F>(
        &self,
        window: &'static str,
        no_window: &'static str,
        show: impl FnOnce(AsyncFileDialog) -> F + Send + 'static,
        opened: fn(),
    ) -> Result<Option<PathBuf>, ServiceError>
    where
        F: Future<Output = Option<FileHandle>> + Send + 'static,
    {
        let parent = self
            .app
            .get_webview_window(window)
            .ok_or_else(|| disabled(no_window))?;
        let (answer, answered) = oneshot::channel();
        // Same pattern as the confirmation dialogs: build on the main thread, wait elsewhere.
        self.app
            .run_on_main_thread(move || {
                let picked = show(AsyncFileDialog::new().set_parent(&parent));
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
impl<R: Runtime> HostWindows for NativeHost<R> {
    async fn open_setup(&self, target: SetupTarget) -> Result<(), ServiceError> {
        self.on_main_thread("The setup window could not be opened.", move |app| {
            open_or_focus(app, &target)
        })
        .await
    }

    async fn open_review(&self, proposal: ProposalId) -> Result<(), ServiceError> {
        self.on_main_thread(review::NOT_OPENED, move |app| {
            review::open_or_point(app, &proposal)
        })
        .await
    }
}

#[async_trait]
impl<R: Runtime> FileDialogs for NativeHost<R> {
    async fn choose_file(&self, purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        let prepared = move |dialog: AsyncFileDialog| {
            let dialog = dialog.set_title(dialog_title(purpose));
            match dialog_extensions(purpose) {
                Some(extensions) => dialog.add_filter("Supported files", extensions),
                None => dialog,
            }
            .pick_file()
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
            .pick_file()
        };
        self.pick(
            MAIN_WINDOW,
            "Open the main window to choose a program.",
            prepared,
            keep_links,
        )
        .await
    }

    async fn choose_save_path(&self, name: &str) -> Result<Option<PathBuf>, ServiceError> {
        let name = name.to_owned();
        let show = move |dialog: AsyncFileDialog| {
            let ending = Path::new(&name).extension().and_then(OsStr::to_str);
            let dialog = match ending {
                Some(ending) => dialog.add_filter(ending.to_uppercase(), &[ending]),
                None => dialog,
            };
            dialog
                .set_title("Save the rows as a file")
                .set_file_name(&name)
                .save_file()
        };
        self.pick(
            MAIN_WINDOW,
            "Open the main window to save a file.",
            show,
            || {},
        )
        .await
    }
}

fn open_or_focus<R: Runtime>(app: &AppHandle<R>, target: &SetupTarget) -> Result<(), ServiceError> {
    let query = setup_query(target);
    if let Some(window) = app.get_webview_window(SETUP_WINDOW) {
        // It may hold input nobody saved, so it is brought forward and never pointed elsewhere.
        let same = window
            .url()
            .is_ok_and(|url| url.query() == Some(query.as_str()));
        bring_forward(&window);
        return if same {
            Ok(())
        } else {
            Err(ServiceError::new(
                ErrorCode::Busy,
                "The connection window is already open. Finish or close it first.",
            ))
        };
    }
    let size = mirno_contracts::defaults().setup.window;
    open_child(app, SETUP_WINDOW, "Connection", size, &query).map_err(|error| {
        tracing::error!(%error, "the setup window could not be opened");
        disabled("The setup window could not be opened.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::Url;

    #[test]
    fn the_address_names_the_surface_and_encodes_the_target() {
        let target = SetupTarget {
            project_id: Some("prj_a b".into()),
            connection_id: Some("con&x=1".into()),
            other_databases: true,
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
                ("otherDatabases".to_owned(), "true".to_owned()),
            ]
        );
        assert_eq!(
            setup_query(&SetupTarget {
                project_id: None,
                connection_id: None,
                other_databases: false,
            }),
            "surface=setup"
        );
    }
}
