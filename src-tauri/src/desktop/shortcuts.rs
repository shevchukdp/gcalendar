use std::str::FromStr;

use tauri::AppHandle;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use crate::desktop::windows::toggle_quickadd;

pub fn sync_global_shortcut(app: &AppHandle, shortcut_str: &str) {
    let trimmed = shortcut_str.trim().to_string();
    let app_clone = app.clone();

    // Must run off the setup/main-thread call stack because GlobalShortcut::register uses run_on_main_thread + recv().
    tauri::async_runtime::spawn(async move {
        let gs = app_clone.global_shortcut();
        let _ = gs.unregister_all();

        if trimmed.is_empty() {
            return;
        }

        let Ok(parsed) = Shortcut::from_str(&trimmed) else {
            return;
        };

        let _ = gs.on_shortcut(parsed, move |app_handle, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                toggle_quickadd(app_handle);
            }
        });
    });
}
