//! Quitting with unsaved editor buffers asks first: they live only in the main webview.

use std::sync::atomic::{AtomicUsize, Ordering};

use tauri::AppHandle;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

static UNSAVED: AtomicUsize = AtomicUsize::new(0);

/// The UI reports how many editor tabs have unsaved changes.
#[tauri::command]
pub fn app_set_unsaved(count: usize) {
    UNSAVED.store(count, Ordering::Relaxed);
}

/// Quit, after a confirmation when there are unsaved changes.
pub fn request_quit(app: &AppHandle) {
    let count = UNSAVED.load(Ordering::Relaxed);
    if count == 0 {
        app.exit(0);
        return;
    }
    crate::background::show_main(app);
    let files = if count == 1 { "file has" } else { "files have" };
    let handle = app.clone();
    app.dialog()
        .message(format!(
            "{count} {files} unsaved changes. They will be lost if you quit."
        ))
        .title("Unsaved changes")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            "Quit Anyway".into(),
            "Cancel".into(),
        ))
        .show(move |quit| {
            if quit {
                handle.exit(0);
            }
        });
}
