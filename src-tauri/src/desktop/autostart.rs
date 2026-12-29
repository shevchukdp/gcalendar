use tauri::AppHandle;
use tauri_plugin_autostart::ManagerExt;

pub fn sync_autostart(app: &AppHandle, enabled: bool) {
    let manager = app.autolaunch();
    let currently = manager.is_enabled().unwrap_or(false);
    if enabled && !currently {
        let _ = manager.enable();
    } else if !enabled && currently {
        let _ = manager.disable();
    }
}
