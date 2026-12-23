use tauri_build::{AppManifest, Attributes};

/// The only commands the webview can call. Each one gets an `allow-<name>` permission that the
/// capability in `capabilities/main.json` grants to the main window and to nothing else.
const COMMANDS: &[&str] = &["request", "subscribe"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // `generate_context!` embeds the frontend build. A fresh checkout has none until the web app
    // is built, and `cargo check` must still work, so make sure the directory exists.
    // The directory is ignored by git and is replaced by the real build.
    std::fs::create_dir_all("../dist")?;
    tauri_build::try_build(Attributes::new().app_manifest(AppManifest::new().commands(COMMANDS)))?;
    Ok(())
}
