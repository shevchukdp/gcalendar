// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod deep_link;
mod scheduler_host;
mod taskbar_widget;
mod toast_winrt;
mod tray_logic;

use std::sync::Mutex;

use tauri::Manager;
use gcalendar_db::Db;

use crate::commands::AppState;
use crate::taskbar_widget::DeskbandHost;

// Thread-local to hold the deskband host for the app lifetime (main thread only).
// DeskbandHost is not Send/Sync (contains HWND and Rc-based TaskbarContentHost),
// so we use thread_local! which doesn't require Sync. The Drop impl runs when
// the main thread exits.
#[cfg(target_os = "windows")]
thread_local! {
    static DESKBAND_HOST: std::cell::RefCell<Option<DeskbandHost>> = const { std::cell::RefCell::new(None) };
}

fn main() {
    let db = Db::open_in_memory_or_file();
    // 0.23.0: seed the process-wide proxy from the persisted row so the
    // shell's Google clients (sync, ACL, OAuth exchange/userinfo — all built
    // on `HttpGoogle::new` / `http_client`) route through it like the main
    // binary. `settings_update("proxy_url", …)` keeps it current while the
    // shell runs; an unparseable value degrades safely (the client build
    // logs and talks direct).
    if let Ok(Some(v)) = db.setting("proxy_url") {
        if !v.trim().is_empty() {
            gcalendar_google::client::set_http_proxy(Some(v));
        }
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _pre| {
            // second launch focuses the existing instance (spec §5.3)
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.set_focus();
            }
            // Theme A1: a second-instance launch may carry a `gcal://` URL
            // (a toast button click while the app is running) — the same
            // funnel as the first-instance launch args.
            for arg in args {
                if let Some(url) = crate::deep_link::gcal_url_arg(&arg) {
                    crate::deep_link::route(app, &url);
                }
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
            commands::calendar_save,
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
            commands::quick_add_parse,
            commands::export_ics,
            commands::import_ics,
            commands::popover_hide,
            commands::open_window
        ])
        .setup(|app| {
            build_tray(app)?;
            // the shell owns the locale: push it into every surface (§5.7)
            let tag = {
                let st = app.state::<Mutex<AppState>>();
                st.lock().unwrap().locale()
            };
            for label in ["main", "popover", "quickadd", "pill-popover"] {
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
            let _ = tauri::WebviewWindowBuilder::new(app, "popover", tauri::WebviewUrl::App("popover.html".into()))
                .title("gcalendar")
                .inner_size(360.0, 480.0)
                .always_on_top(true)
                .visible(false)
                .build();
            // D16: standalone Quick-Add card is frameless and exactly 540×360.
            let _ = tauri::WebviewWindowBuilder::new(app, "quickadd", tauri::WebviewUrl::App("quickadd.html".into()))
                .title("gcalendar")
                .inner_size(540.0, 360.0)
                .decorations(false)
                .always_on_top(true)
                .visible(false)
                .build();
            // B4 — keep-alive tray popover (380×540 per D7), created once then hidden.
            // We use a separate label so it doesn't conflict with the original §5.3 popover.
            // Window background from Windows theme (no white flash).
            let pill_popover = tauri::WebviewWindowBuilder::new(app, "pill-popover", tauri::WebviewUrl::App("popover.html".into()))
                .title("gcalendar")
                .inner_size(380.0, 540.0)
                .always_on_top(true)
                .visible(false);
            #[cfg(target_os = "windows")]
            let pill_popover = {
                let is_dark = is_windows_dark_mode();
                pill_popover.theme(if is_dark { Some(tauri::Theme::Dark) } else { Some(tauri::Theme::Light) })
            };
            #[cfg(not(target_os = "windows"))]
            let pill_popover = pill_popover;
            let _ = pill_popover.build();

            // Listen for system theme changes on the pill-popover window
            if let Some(w) = app.get_webview_window("pill-popover") {
                let app_handle = app.handle().clone();
                w.on_window_event(move |event| {
                    use tauri::WindowEvent;
                    if let WindowEvent::ThemeChanged(theme) = event {
                        propagate_theme_to_popover(&app_handle, matches!(theme, tauri::Theme::Dark));
                    }
                });
            }

            // Global hotkey for the keep-alive popover (B4): persisted
            // `shortcut:global` binding (written by `shortcuts_set`, which
            // live-reapplies it), default Ctrl+Alt+Space.
            crate::reapply_global_shortcut(app.handle());
            // Theme A1: register the `gcal://` protocol handler (Windows
            // registry; no-op elsewhere) and route any first-instance
            // `gcal://` launch arg (a toast click with the app not running).
            register_gcal_protocol();
            for arg in std::env::args().skip(1) {
                if let Some(url) = crate::deep_link::gcal_url_arg(&arg) {
                    crate::deep_link::route(app.handle(), &url);
                }
            }
            // Theme A2 (0.2): the reminder scheduler host — one async task
            // on the Tauri runtime (boot/wake catch-up + 15 s phase-aligned
            // ticks over the pure `gcalendar_native::scheduler` model).
            // Spawn failure is logged, never fatal: the tray and the manual
            // `native_show_toast` command keep working without it. The task
            // lives until process exit (Tauri's runtime drops it); no
            // manual stop API — `scheduler_host::request_shutdown` exists
            // for embedders.
            match tokio::runtime::Handle::try_current() {
                Ok(_) => {
                    let handle = app.handle().clone();
                    tokio::spawn(async move { crate::scheduler_host::run(handle).await });
                }
                Err(e) => eprintln!(
                    "gcalendar: scheduler host not spawned ({e}); \
                     reminders stay manual until restart"
                ),
            }

            // Theme C1 (0.2): Windows 11 taskbar widget (deskband) registration.
            // Runs on the Tauri main thread (which has a Win32 message loop),
            // same as tray/global-shortcut. The DeskbandHost is NOT Send/Sync
            // (contains HWND and Rc-based TaskbarContentHost), so we store it
            // in a thread_local RefCell — the Drop impl runs when the main
            // thread exits and cleans up the deskband.
            #[cfg(target_os = "windows")]
            {
                let app_handle = app.handle().clone();
                let st = app.state::<Mutex<AppState>>();
                // Db doesn't implement Clone; just borrow the setting values.
                let (taskbar_enabled, spike_ok) = {
                    let db = &st.lock().unwrap().db;
                    let taskbar_enabled = db
                        .setting("taskbar_enabled")
                        .ok()
                        .flatten()
                        .map(|v| v == "1")
                        .unwrap_or(false);
                    let spike_ok = db
                        .setting("taskbar_spike_ok")
                        .ok()
                        .flatten()
                        .map(|v| v == "1")
                        .unwrap_or(false);
                    (taskbar_enabled, spike_ok)
                };

                if crate::taskbar_widget::should_attempt_registration(taskbar_enabled, spike_ok) {
                    match DeskbandHost::register(app_handle.clone()) {
                        Ok(host) => {
                            // Store in thread_local for app lifetime.
                            DESKBAND_HOST.with(|cell| *cell.borrow_mut() = Some(host));
                            eprintln!("gcalendar: deskband host registered");
                        }
                        Err(e) => {
                            eprintln!("gcalendar: deskband registration failed: {e}");
                            // Do NOT write taskbar_spike_ok on failure — tray stays fallback.
                        }
                    }
                } else {
                    eprintln!(
                        "gcalendar: deskband not attempted (enabled={}, win11={}, spike_ok={})",
                        taskbar_enabled,
                        crate::taskbar_widget::is_windows_11(),
                        spike_ok
                    );
                }
            }

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("gcalendar shell");

    app.run(|_, _| {});
}

/// Show + focus the keep-alive pill popover (single instance, hide-not-destroy).
/// Generic over the runtime: the tray handler passes the Wry `&App` (deref to
/// `&AppHandle`), the global-shortcut callback passes its `&AppHandle<R>`.
pub(crate) fn show_pill_popover<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::Emitter;
    if let Some(w) = app.get_webview_window("pill-popover") {
        let _ = w.show();
        let _ = w.set_focus();
        // D15: a plain open (tray / hotkey) clears any stale notification focus.
        let _ = app.emit("popover-shown", serde_json::json!({}));
    }
}

/// Register (or re-register) the keep-alive popover hotkey (B4).
///
/// The binding is the persisted `shortcut:global` setting (written by the
/// `shortcuts_set` command, which live-reapplies it via this function);
/// when unset the default is `Ctrl+Alt+Space`. `unregister_all` first, so
/// at most one live binding exists and rebinds swap combos cleanly.
/// `try_state` makes this a no-op when the plugin is not loaded (bare
/// mock-app unit tests, or builds without the plugin).
pub fn reapply_global_shortcut<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri_plugin_global_shortcut::{GlobalShortcut, ShortcutState};

    let Some(gs_state) = app.try_state::<GlobalShortcut<R>>() else {
        return; // plugin not loaded for this runtime (e.g. unit-test mock)
    };
    let combo = {
        let st = app.state::<Mutex<AppState>>();
        commands::settings_get(st, "shortcut:global".into())
            .ok()
            .flatten()
    };
    let combo = match combo {
        Some(c) if !c.trim().is_empty() => c,
        _ => "Ctrl+Alt+Space".to_string(),
    };

    let gs = gs_state.inner();
    let _ = gs.unregister_all();
    if let Err(e) = gs.on_shortcut(combo.as_str(), |app, _shortcut, event| {
        if event.state == ShortcutState::Pressed {
            show_pill_popover(app);
        }
    }) {
        // Registration failure must never take the app down: the tray menu
        // item keeps the popover reachable.
        eprintln!("gcalendar: global shortcut '{combo}' registration failed: {e}");
    }
}

use tray_logic::{
    clamp_popover_position, quick_add_label, toggle_decision, tooltip_text, ToggleState,
    BLUR_HIDE_GRACE_MS, PREWARM_DELAY_MS,
};

/// Tray menu order: Open · Quick-Add ({shortcut}) · Sync Now · separator · Quit.
/// Left-click toggles popover; right-click shows menu.
fn build_tray(app: &mut tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{TrayIconEvent, MouseButton, MouseButtonState};
    use tauri::Manager;

    let app_handle = app.handle().clone();
    let locale = {
        let st = app.state::<Mutex<AppState>>();
        let st = st.lock().unwrap();
        st.locale()
    };
    let shortcut = {
        let st = app.state::<Mutex<AppState>>();
        commands::settings_get(st, "shortcut:global".into())
            .ok()
            .flatten()
            .unwrap_or_else(|| "Ctrl+Alt+Space".to_string())
    };

    // Build menu items with interpolated shortcut for Quick-Add
    let t = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let quick_add_label = quick_add_label(&locale, &shortcut);

    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", t("tray.open"), true, None::<&str>)?,
            &MenuItem::with_id(app, "quickadd", quick_add_label, true, None::<&str>)?,
            &MenuItem::with_id(app, "sync", t("tray.sync_now"), true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", t("tray.quit"), true, None::<&str>)?,
        ],
    )?;

    // Initial tooltip (app name fallback)
    let initial_tooltip = tooltip_text(&locale, None, None, chrono::Utc::now());

    let tray = tauri::tray::TrayIconBuilder::with_id("gcalendar-tray")
        .menu(&menu)
        .show_menu_on_left_click(false) // left-click handled manually
        .tooltip(&initial_tooltip)
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                // Toggle pill-popover on left-click
                toggle_pill_popover(tray.app_handle());
            }
        })
        .on_menu_event(move |app, e| match e.id.as_ref() {
            "open" => {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            "quickadd" => {
                if let Some(w) = app.get_webview_window("quickadd") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            "sync" => {
                let st = app.state::<Mutex<AppState>>();
                let mut st = st.lock().unwrap();
                st.sync_now_blocking();
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;

    // Start tooltip update thread
    start_tooltip_updater(app_handle.clone(), locale);

    // Start pre-warm for pill-popover
    start_prewarm(app_handle.clone());

    // Set up window event handler for blur-hide with grace period
    setup_popover_blur_handler(app_handle);

    Ok(())
}

/// Toggle the pill-popover with debounce and blur-reopen guard.
fn toggle_pill_popover<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use std::sync::Mutex as StdMutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    // Static state for toggle debounce / blur guard
    static TOGGLE_STATE: StdMutex<ToggleState> = StdMutex::new(ToggleState {
        visible: false,
        last_toggle_ms: 0,
        last_hide_ms: 0,
    });

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;

    let mut state = TOGGLE_STATE.lock().unwrap();
    let (action, new_state) = toggle_decision(now_ms, *state);
    *state = new_state;

    match action {
        tray_logic::ToggleAction::Show => show_pill_popover_positioned(&app),
        tray_logic::ToggleAction::Hide => {
            if let Some(w) = app.get_webview_window("pill-popover") {
                let _ = w.hide();
            }
        }
        tray_logic::ToggleAction::Ignore => {}
    }
}

/// Show the pill-popover positioned near the tray / clamped to work area.
fn show_pill_popover_positioned<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    use tauri::{Emitter, PhysicalPosition, Position};

    if let Some(w) = app.get_webview_window("pill-popover") {
        // Get current monitor and work area
        let monitor = w.current_monitor().ok().flatten();
        let (anchor_x, anchor_y) = if let Some(ref m) = monitor {
            let pos = m.position();
            let size = m.size();
            // Anchor near tray: bottom-right of monitor work area minus popover size
            // (tray is typically at bottom-right on Windows)
            let popover_size = w.outer_size().unwrap_or_default();
            let x = (pos.x + size.width as i32 - popover_size.width as i32).max(pos.x);
            let y = (pos.y + size.height as i32 - popover_size.height as i32).max(pos.y);
            (x, y)
        } else {
            // Fallback: center of primary monitor
            (0, 0)
        };

        // Clamp to work area
        if let Some(ref m) = monitor {
            let pos = m.position();
            let size = m.size();
            let popover_size = w.outer_size().unwrap_or_default();
            let (clamped_x, clamped_y) = clamp_popover_position(
                anchor_x,
                anchor_y,
                popover_size.width as i32,
                popover_size.height as i32,
                pos.x,
                pos.y,
                size.width as i32,
                size.height as i32,
            );
            let _ = w.set_position(Position::Physical(PhysicalPosition::new(clamped_x, clamped_y)));
        }

        let _ = w.show();
        let _ = w.set_focus();
        // D15: a plain open (tray / hotkey) clears any stale notification focus.
        let _ = app.emit("popover-shown", serde_json::json!({}));
    }
}

/// Start the tooltip update thread (updates every ~30s + on sync).
fn start_tooltip_updater<R: tauri::Runtime>(app: tauri::AppHandle<R>, locale: String) {
    std::thread::spawn(move || {
        let mut interval = std::time::Duration::from_secs(30);
        loop {
            std::thread::sleep(interval);
            let now = chrono::Utc::now();

            // Get next event from db (lightweight query)
            let (next_title, next_start) = {
                let st = app.state::<Mutex<AppState>>();
                let Ok(guard) = st.lock() else { continue };
                get_next_event_for_tooltip(&guard.db, now)
            };

            let tooltip = tooltip_text(&locale, next_title.as_deref(), next_start, now);

            if let Some(tray) = app.tray_by_id("gcalendar-tray") {
                let _ = tray.set_tooltip(Some(tooltip));
            }
        }
    });
}

/// Lightweight next-event lookup for tooltip (doesn't block async runtime).
fn get_next_event_for_tooltip(db: &gcalendar_db::Db, now: chrono::DateTime<chrono::Utc>) -> (Option<String>, Option<chrono::DateTime<chrono::Utc>>) {
    use gcalendar_core::expand_occurrences;

    let from = now;
    let to = now + chrono::Duration::days(7);

    let events = match db.list_events(None, from, to) {
        Ok(e) => e,
        Err(_) => return (None, None),
    };

    let mut next_event = None;
    let mut next_start = None;

    for ev in &events {
        let starts = expand_occurrences(ev, from, to);
        for s in starts {
            if s > now {
                if next_start.is_none_or(|ns| s < ns) {
                    next_start = Some(s);
                    next_event = Some(ev.summary.clone());
                }
            }
        }
    }

    (next_event, next_start)
}

/// Pre-warm the pill-popover ~300ms after boot.
fn start_prewarm<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(PREWARM_DELAY_MS));
        let app_clone = app.clone();
        let _ = app.run_on_main_thread(move || {
            // Window already created in setup (hidden), just ensure it exists
            if app_clone.get_webview_window("pill-popover").is_none() {
                // Should not happen - window is created in setup
                eprintln!("gcalendar: pill-popover not found during prewarm");
            }
        });
    });
}

/// Set up blur-hide handler for pill-popover with grace period.
fn setup_popover_blur_handler<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    if let Some(w) = app.get_webview_window("pill-popover") {
        let app_handle = app.clone();
        w.on_window_event(move |event| {
            use tauri::WindowEvent;
            if let WindowEvent::Focused(focused) = event {
                if !focused {
                    // Blur: schedule hide after grace period
                    let app_clone = app_handle.clone();
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_millis(BLUR_HIDE_GRACE_MS));
                        let app_inner = app_clone.clone();
                        let _ = app_clone.run_on_main_thread(move || {
                            // Check if still not focused
                            if let Some(w) = app_inner.get_webview_window("pill-popover") {
                                if !w.is_focused().unwrap_or(true) {
                                    let _ = w.hide();
                                }
                            }
                        });
                    });
                }
            }
        });
    }
}

/// Check if Windows is in dark mode (reads registry).
#[cfg(target_os = "windows")]
fn is_windows_dark_mode() -> bool {
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };
    use windows::core::PCWSTR;
    use std::ptr;

    let sub_key = windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
    let value_name = windows::core::w!("AppsUseLightTheme");
    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;

    unsafe {
        let result = RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(sub_key.as_ptr()),
            PCWSTR(value_name.as_ptr()),
            RRF_RT_REG_DWORD,
            Some(ptr::null_mut()),
            Some(&mut value as *mut _ as *mut _),
            Some(&mut size),
        );
        result.is_ok() && value == 0
    }
}

#[cfg(not(target_os = "windows"))]
fn is_windows_dark_mode() -> bool {
    false // no-op on non-Windows
}

/// Propagate theme changes to the pill-popover window.
fn propagate_theme_to_popover<R: tauri::Runtime>(app: &tauri::AppHandle<R>, dark: bool) {
    if let Some(w) = app.get_webview_window("pill-popover") {
        let _ = w.set_theme(Some(if dark { tauri::Theme::Dark } else { tauri::Theme::Light }));
        // background_color is set via theme in Tauri 2.13
    }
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

/// `gcal://` protocol registration (Theme A1).
///
/// Tauri v2's `app.fileAssociations` covers file extensions / MIME types —
/// the `FileAssociation` struct in `tauri-utils 2.11` has
/// `ext`/`content_types`/`mime_type`/`role`/`rank`/`exported_type` but no
/// `protocol` field — so the scheme is registered in the Windows registry
/// instead: `HKEY_CLASSES_ROOT\gcal` → `shell\open\command` →
/// `"<exe>" "%1"` (non-admin users: the write lands in
/// `HKCU\Software\Classes` via registry redirection). A missing/failed
/// registry is a no-op: it is logged, startup continues — the toast
/// buttons simply won't activate until the handler exists.
#[cfg(target_os = "windows")]
fn register_gcal_protocol() {
    let exe = std::env::current_exe()
        .unwrap_or_else(|_| std::path::PathBuf::from("gcalendar.exe"));
    if let Err(e) = crate::deep_link::register_protocol(&exe) {
        eprintln!("gcalendar: gcal:// registration no-op ({e})");
    }
}

#[cfg(not(target_os = "windows"))]
fn register_gcal_protocol() {
    // No registry on Linux/macOS: the bundle-time association is the 0.2
    // story; the deep-link routing itself already works cross-platform.
}

/// Model types shared with the command layer (single source in `gcalendar-core`).
pub use gcalendar_core::models;
