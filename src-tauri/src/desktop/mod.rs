pub mod autostart;
#[cfg(windows)]
pub mod d2d_renderer;
pub mod deep_link;
#[cfg(windows)]
pub mod floating_pill;
pub mod next_event;
pub mod scheduler;
pub mod shortcuts;
pub mod taskbar_widget;
pub mod theme;
pub mod toast_winrt;
pub mod toast_xml;
pub mod tray;
pub mod windows;

use std::sync::Arc;

use tauri::{AppHandle, Manager};
use tokio::sync::Notify;
use tokio::sync::mpsc::UnboundedReceiver;

use crate::models::{AppError, WindowKind};
use crate::state::{AppState, DesktopSignal};

pub fn init_desktop(
    app: &AppHandle,
    rx: UnboundedReceiver<DesktopSignal>,
) -> Result<(), AppError> {
    toast_winrt::ensure_toast_registration(app);

    let settings = app
        .try_state::<AppState>()
        .and_then(|s| s.db.get_settings().ok())
        .unwrap_or_default();

    tray::init_tray(app, settings.language, &settings.quick_add_shortcut)?;

    let wake_notify = Arc::new(Notify::new());
    let shared = Arc::new(taskbar_widget::WidgetSharedState::new(
        settings.theme,
        settings.language,
        settings.taskbar_placement,
        settings.animation_mode,
        settings.quick_add_shortcut.clone(),
        settings.taskbar_widget_enabled,
        theme::read_windows_theme(),
        wake_notify,
    ));

    taskbar_widget::init_taskbar_widget(app, shared.clone());
    autostart::sync_autostart(app, settings.autostart);
    shortcuts::sync_global_shortcut(app, &settings.quick_add_shortcut);
    scheduler::spawn_desktop_loop(app.clone(), rx, shared);
    windows::schedule_prewarm_popover(app);

    let args: Vec<String> = std::env::args().collect();
    deep_link::handle_args(app, &args);
    if windows::should_open_main_on_startup(&args) {
        windows::request_open_window(app, WindowKind::Main, None);
    }

    Ok(())
}

pub fn handle_single_instance_args(app: &AppHandle, argv: &[String]) {
    let has_deep_link = argv.iter().any(|arg| {
        let lower = arg.trim().trim_matches('"').to_ascii_lowercase();
        lower.starts_with("gcalendar://") || lower.starts_with("gcalender://")
    });
    if has_deep_link {
        deep_link::handle_args(app, argv);
        return;
    }
    if windows::should_open_main_on_startup(argv) {
        windows::request_open_window(app, WindowKind::Main, None);
    }
}
