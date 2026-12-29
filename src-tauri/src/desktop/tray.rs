use std::sync::atomic::Ordering;

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

use crate::desktop::taskbar_widget::shutdown_widget_and_exit;
use crate::desktop::windows::{request_open_window, toggle_popover};
use crate::i18n::strings_for;
use crate::models::{AppError, Language, WindowKind};
use crate::state::{AppState, SyncSignal};

pub const TRAY_ID: &str = "gcalendar-tray";
const MENU_OPEN: &str = "tray_open";
const MENU_QUICKADD: &str = "tray_quickadd";
const MENU_SYNC: &str = "tray_sync";
const MENU_QUIT: &str = "tray_quit";

fn build_tray_menu(app: &AppHandle, lang: Language, shortcut: &str) -> tauri::Result<Menu<Wry>> {
    let s = strings_for(lang);
    let quick_label = s.tray_quick_add.replace("{shortcut}", shortcut);
    let open_item = MenuItem::with_id(app, MENU_OPEN, s.tray_open, true, None::<&str>)?;
    let quickadd_item = MenuItem::with_id(app, MENU_QUICKADD, &quick_label, true, None::<&str>)?;
    let sync_item = MenuItem::with_id(app, MENU_SYNC, s.tray_sync_now, true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let quit_item = MenuItem::with_id(app, MENU_QUIT, s.tray_quit, true, None::<&str>)?;

    Menu::with_items(
        app,
        &[&open_item, &quickadd_item, &sync_item, &sep, &quit_item],
    )
}

pub fn init_tray(app: &AppHandle, lang: Language, shortcut: &str) -> Result<(), AppError> {
    let menu = build_tray_menu(app, lang, shortcut)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .menu(&menu)
        .tooltip("gcalendar")
        .show_menu_on_left_click(false)
        .on_menu_event(|app_handle, event| match event.id().as_ref() {
            MENU_OPEN => {
                request_open_window(app_handle, WindowKind::Main, None);
            }
            MENU_QUICKADD => {
                request_open_window(app_handle, WindowKind::Quickadd, None);
            }
            MENU_SYNC => {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    let _ = state.sync_tx.send(SyncSignal::PullNow {
                        reason: "manual".to_string(),
                    });
                }
            }
            MENU_QUIT => {
                if let Some(state) = app_handle.try_state::<AppState>() {
                    state.tray_quit_requested.store(true, Ordering::SeqCst);
                }
                shutdown_widget_and_exit(app_handle);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_popover(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app)?;
    Ok(())
}

pub fn rebuild_tray_menu(app: &AppHandle, lang: Language, shortcut: &str) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        if let Ok(menu) = build_tray_menu(app, lang, shortcut) {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

pub fn update_tray_tooltip(app: &AppHandle, tooltip: &str) {
    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_tooltip(Some(tooltip));
    }
}
