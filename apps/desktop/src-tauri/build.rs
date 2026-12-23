use tauri_build::{AppManifest, Attributes};

/// The only commands a webview can call. Each one gets an `allow-<name>` permission. The
/// capability in `capabilities/main.json` grants `request` and `subscribe` to the main window,
/// `capabilities/setup.json` grants `setup_request` to the setup window, and
/// `capabilities/review.json` grants `review_request` to the review window. No window gets two of
/// those. `watch_close` and `answer_close` only ever concern the window that calls them.
const COMMANDS: &[&str] = &[
    "request",
    "subscribe",
    "setup_request",
    "review_request",
    "watch_close",
    "answer_close",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // `generate_context!` embeds the frontend build. A fresh checkout has none until the web app
    // is built, and `cargo check` must still work, so make sure the directory exists.
    // The directory is ignored by git and is replaced by the real build.
    std::fs::create_dir_all("../dist")?;
    tauri_build::try_build(Attributes::new().app_manifest(AppManifest::new().commands(COMMANDS)))?;
    Ok(())
}
