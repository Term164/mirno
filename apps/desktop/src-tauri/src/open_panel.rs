//! The one setting of the file dialog that `rfd` does not offer.

/// Makes the open file dialog return the link a person picks instead of the file behind it. An
/// agent's installer keeps a link in one place and moves it to each new version, so the file
/// behind it is gone after an update.
///
/// Call it on the main thread after the dialog was opened. It does nothing anywhere else.
#[cfg(target_os = "macos")]
pub fn keep_links() {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSOpenPanel};

    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    for window in NSApplication::sharedApplication(main_thread).windows() {
        if let Some(panel) = window.downcast_ref::<NSOpenPanel>() {
            panel.setResolvesAliases(false);
        }
    }
}

/// Only the macOS dialog follows links.
#[cfg(not(target_os = "macos"))]
pub fn keep_links() {}
