pub mod commands;
pub mod db;
pub mod desktop;
pub mod google;
pub mod i18n;
pub mod ics;
pub mod models;
pub mod obsidian;
pub mod recurrence;
pub mod state;

use std::path::Path;
use std::sync::atomic::Ordering;
use tauri::{Manager, RunEvent};
use tokio::sync::mpsc::unbounded_channel;

use crate::db::Db;
use crate::state::{AppState, DesktopSignal, SyncSignal};

pub fn migrate_legacy_db_if_needed(new_app_data_dir: &Path, legacy_app_data_dir: &Path) {
    let new_db = new_app_data_dir.join("gcalendar.db");
    let legacy_db = legacy_app_data_dir.join("gcalender.db");
    if new_db.exists() || !legacy_db.is_file() {
        return;
    }
    if std::fs::create_dir_all(new_app_data_dir).is_err() {
        return;
    }
    if std::fs::copy(&legacy_db, &new_db).is_err() {
        return;
    }
    for suffix in ["-wal", "-shm"] {
        let legacy_sidecar = legacy_app_data_dir.join(format!("gcalender.db{suffix}"));
        if legacy_sidecar.is_file() {
            let new_sidecar = new_app_data_dir.join(format!("gcalendar.db{suffix}"));
            let _ = std::fs::copy(legacy_sidecar, new_sidecar);
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            desktop::handle_single_instance_args(app, &argv);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::Builder::new().args(["--minimized"]).build())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let app_data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&app_data_dir)?;
            if let Some(parent) = app_data_dir.parent() {
                let legacy_app_data_dir = parent.join("com.gcalender.desktop");
                migrate_legacy_db_if_needed(&app_data_dir, &legacy_app_data_dir);
            }
            let db_path = app_data_dir.join("gcalendar.db");
            let db = Db::open(&db_path).map_err(|e| std::io::Error::other(e.to_string()))?;
            let _ = db.ensure_demo_seed_if_empty(chrono::Utc::now());
            let mut settings = db.get_settings().unwrap_or_default();
            google::proxy::set_http_proxy(if settings.proxy_url.trim().is_empty() {
                None
            } else {
                Some(settings.proxy_url.clone())
            });

            let local_tz = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_string());
            let obsidian_tz: chrono_tz::Tz = local_tz.parse().unwrap_or(chrono_tz::UTC);
            let (obsidian, obsidian_rx) = obsidian::ObsidianHandle::new();
            let obsidian_enabled_before = settings.obsidian_enabled;
            let _ = obsidian::prepare_startup_settings(
                &mut settings,
                &obsidian,
                chrono::Utc::now(),
                obsidian_tz,
            );
            if settings.obsidian_enabled != obsidian_enabled_before {
                let _ = db.save_settings(&settings);
            }

            let (sync_tx, sync_rx) = unbounded_channel::<SyncSignal>();
            let (desktop_tx, desktop_rx) = unbounded_channel::<DesktopSignal>();

            let state = AppState::new(
                db,
                sync_tx,
                desktop_tx,
                local_tz.clone(),
                obsidian.clone(),
            );
            app.manage(state);

            google::spawn_sync_worker(app.handle().clone(), sync_rx);
            obsidian::spawn_obsidian_worker(
                app.handle().clone(),
                obsidian.clone(),
                obsidian_rx,
                local_tz,
            );
            if settings.obsidian_enabled {
                obsidian.send_reload(
                    settings.obsidian_enabled,
                    settings.obsidian_vault_path.clone(),
                    settings.obsidian_note_folder.clone(),
                );
            }
            desktop::init_desktop(app.handle(), desktop_rx)
                .map_err(|e| std::io::Error::other(e.to_string()))?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::core::get_bootstrap_state,
            commands::core::query_event_instances,
            commands::core::search_fts,
            commands::core::create_event,
            commands::core::update_event,
            commands::core::delete_event,
            commands::core::duplicate_event,
            commands::core::make_one_off_event,
            commands::core::skip_event_occurrence,
            commands::core::end_series_event,
            commands::core::rsvp_event,
            commands::core::create_calendar,
            commands::core::update_calendar,
            commands::core::delete_calendar,
            commands::core::list_task_lists,
            commands::core::list_tasks,
            commands::core::create_task,
            commands::core::toggle_task,
            commands::core::update_task,
            commands::core::delete_task,
            commands::core::get_settings,
            commands::core::update_settings,
            commands::core::list_accounts,
            commands::core::add_account,
            commands::core::remove_account,
            commands::core::obsidian_status,
            commands::core::obsidian_rescan,
            commands::core::oauth_start,
            commands::core::oauth_status,
            commands::core::oauth_disconnect,
            commands::core::sync_now,
            commands::core::get_sync_status,
            commands::core::list_conflicts,
            commands::core::restore_conflict,
            commands::core::dismiss_conflict,
            commands::core::list_sync_issues,
            commands::core::clear_sync_issue,
            commands::core::list_sync_log_lines,
            commands::core::clear_sync_log_lines,
            commands::core::list_saved_searches,
            commands::core::save_saved_search,
            commands::core::delete_saved_search,
            commands::core::list_event_templates,
            commands::core::save_event_template,
            commands::core::delete_event_template,
            commands::core::restore_event_template,
            commands::core::restore_deleted_event,
            commands::core::default_backup_path,
            commands::core::export_backup,
            commands::core::inspect_backup,
            commands::core::restore_backup,
            commands::core::import_ics,
            commands::core::export_ics,
            commands::core::get_busy_ranges,
            commands::core::migrate_local_to_google,
            commands::core::discard_local_data,
            commands::desktop::open_window,
            commands::desktop::close_current_window,
            commands::desktop::get_taskbar_host_status,
            commands::desktop::test_toast_notification,
            commands::desktop::snooze_reminder,
        ]);

    let app = builder
        .build(tauri::generate_context!())
        .expect("error while building gcalendar application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { code, api, .. } = event {
            if code.is_none() {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    if !state.tray_quit_requested.load(Ordering::SeqCst) {
                        api.prevent_exit();
                    }
                } else {
                    api.prevent_exit();
                }
            }
        }
    });
}
