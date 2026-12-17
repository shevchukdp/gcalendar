// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;

use std::sync::Mutex;

use tauri::Manager;
use gcalendar_db::Db;

use crate::commands::AppState;

fn main() {
    let db = Db::open_in_memory_or_file();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _pre| {
            // second launch focuses the existing instance (spec §5.3)
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(Mutex::new(AppState::new(db)))
        .invoke_handler(tauri::generate_handler![
            commands::accounts_list,
            commands::accounts_add,
            commands::accounts_remove,
            commands::accounts_set_primary,
            commands::accounts_get_status,
            commands::calendars_list,
            commands::events_list,
            commands::events_create,
            commands::events_update,
            commands::events_delete,
            commands::events_move,
            commands::events_copy,
            commands::events_split_series,
            commands::task_lists_list,
            commands::tasks_list,
            commands::tasks_set,
            commands::tasks_snooze,
            commands::sync_now,
            commands::sync_status,
            commands::sync_backup,
            commands::conflicts_list,
            commands::conflicts_resolve,
            commands::resolve_conflict,
            commands::settings_get,
            commands::settings_update,
            commands::locale_set,
            commands::locale_list,
            commands::native_show_toast,
            commands::native_taskbar_set_enabled,
            commands::shortcuts_set,
            commands::quick_add,
            commands::export_ics,
            commands::import_ics
        ])
        .setup(|app| {
            build_tray(app)?;
            // the shell owns the locale: push it into every surface (§5.7)
            let tag = {
                let st = app.state::<Mutex<AppState>>();
                st.lock().unwrap().locale()
            };
            for label in ["main", "popover", "quickadd"] {
                if let Some(w) = app.get_webview_window(label) {
                    // The tag comes from the settings table, so it is escaped as
                    // a JSON string and set through the DOM API — never
                    // interpolated into a script (no injection surface).
                    let escaped = serde_json::to_string(&tag).unwrap_or_else(|_| "\"en\"".into());
                    let _ = w.eval(&format!(
                        "document.documentElement.setAttribute('lang', {escaped});"
                    ));
                }
            }
            // extra lightweight surfaces (spec §5.3)
            for (label, url) in [("popover", "popover.html"), ("quickadd", "quickadd.html")] {
                let _ = tauri::WebviewWindowBuilder::new(app, label, tauri::WebviewUrl::App(url.into()))
                    .title("gcalendar")
                    .inner_size(360.0, 480.0)
                    .always_on_top(true)
                    .visible(false)
                    .build();
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("gcalendar shell");

    app.run(|_, _| {});
}

/// Tray menu strings come from the same i18n catalog as the UI (spec §5.7).
fn build_tray(app: &mut tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    let locale = {
        let st = app.state::<Mutex<AppState>>();
        let st = st.lock().unwrap();
        st.locale()
    };
    let t = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "sync", t("sync_now"), true, None::<&str>)?,
            &MenuItem::with_id(app, "quickadd", t("quickadd"), true, None::<&str>)?,
            &MenuItem::with_id(app, "settings", t("settings"), true, None::<&str>)?,
            &MenuItem::with_id(app, "quit", t("quit"), true, None::<&str>)?,
        ],
    )?;
    let _tray = tauri::tray::TrayIconBuilder::with_id("gcalendar-tray")
        .menu(&menu)
        .on_menu_event(|app, e| match e.id.as_ref() {
            "sync" => {
                let st = app.state::<Mutex<AppState>>();
                let mut st = st.lock().unwrap();
                st.sync_now_blocking();
            }
            "quickadd" => {
                if let Some(w) = app.get_webview_window("quickadd") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            "settings" => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                    let _ = w.eval("window.dispatchEvent(new CustomEvent('gcalendar:settings'))");
                }
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    Ok(())
}

/// Small helper so `Db` open is one call in main.
trait DbExt {
    fn open_in_memory_or_file() -> Db;
}
impl DbExt for Db {
    fn open_in_memory_or_file() -> Db {
        let dir = std::env::var("GCAL_DATA").ok();
        if let Some(d) = dir {
            if let Ok(db) = Db::open(&d) {
                return db;
            }
        }
        Db::open_in_memory().expect("sqlite in-memory")
    }
}

/// Model types shared with the command layer (single source in `gcalendar-core`).
pub use gcalendar_core::models;
