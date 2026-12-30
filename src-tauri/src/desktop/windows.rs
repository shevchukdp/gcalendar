use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::window::Color;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};

use crate::desktop::theme::{read_windows_theme, resolve_pill_is_dark};
use crate::models::{
    AnimationMode, AppError, PopoverShownPayload, ThemeMode, ToastFocusPayload, WindowKind,
};
use crate::state::AppState;

const POPOVER_W: f64 = 380.0;
const POPOVER_H: f64 = 540.0;
const POPOVER_MARGIN: f64 = 12.0;
const QUICKADD_W: f64 = 540.0;
const QUICKADD_H: f64 = 360.0;
const BLUR_HIDE_GRACE_MS: u64 = 150;
const TOGGLE_DEBOUNCE_MS: u64 = 180;
const BLUR_REOPEN_GUARD_MS: u64 = 260;
const PREWARM_DELAY_MS: u64 = 300;

static POPOVER_FOCUS_GEN: AtomicU64 = AtomicU64::new(0);
static QUICKADD_FOCUS_GEN: AtomicU64 = AtomicU64::new(0);
static LAST_POPOVER_BLUR_MS: AtomicU64 = AtomicU64::new(0);
static LAST_POPOVER_TOGGLE_MS: AtomicU64 = AtomicU64::new(0);
static POPOVER_VISIBLE: AtomicBool = AtomicBool::new(false);
static POPOVER_TRANSITION_LOCK: AtomicBool = AtomicBool::new(false);

struct TransitionGuard(&'static AtomicBool);

impl TransitionGuard {
    fn try_acquire(lock: &'static AtomicBool) -> Option<Self> {
        lock.compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Self(lock))
    }
}

impl Drop for TransitionGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn epoch_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn window_label(kind: WindowKind) -> &'static str {
    match kind {
        WindowKind::Main => "main",
        WindowKind::Popover => "popover",
        WindowKind::Quickadd => "quickadd",
    }
}

pub fn should_open_main_on_startup(args: &[String]) -> bool {
    !args.iter().any(|raw| {
        let cleaned = raw.trim().trim_matches('"');
        let lower = cleaned.to_ascii_lowercase();
        cleaned.eq_ignore_ascii_case("--minimized")
            || lower.starts_with("gcalendar://")
            || lower.starts_with("gcalender://")
    })
}

pub fn resolve_window_bg_color(app: &AppHandle) -> Color {
    let theme_mode = app
        .try_state::<AppState>()
        .and_then(|s| s.db.get_settings().ok())
        .map(|cfg| cfg.theme)
        .unwrap_or(ThemeMode::System);
    let os_theme = read_windows_theme();
    if resolve_pill_is_dark(theme_mode, os_theme) {
        Color(19, 19, 20, 255)
    } else {
        Color(255, 255, 255, 255)
    }
}

fn popover_animate_enabled(app: &AppHandle) -> bool {
    app.try_state::<AppState>()
        .and_then(|s| s.db.get_settings().ok())
        .map(|cfg| cfg.animation_mode != AnimationMode::Off)
        .unwrap_or(true)
}

fn logical_work_area(app: &AppHandle) -> (f64, f64, f64, f64) {
    if let Ok(Some(mon)) = app.primary_monitor() {
        let scale = mon.scale_factor().max(1.0);
        let wa = mon.work_area();
        let x = f64::from(wa.position.x) / scale;
        let y = f64::from(wa.position.y) / scale;
        let w = f64::from(wa.size.width) / scale;
        let h = f64::from(wa.size.height) / scale;
        return (x, y, w, h);
    }
    (0.0, 0.0, 1280.0, 720.0)
}

pub fn clamp_popover_bounds(wa_x: f64, wa_y: f64, wa_w: f64, wa_h: f64) -> (f64, f64, f64, f64) {
    let w = (wa_w - POPOVER_MARGIN * 2.0).min(POPOVER_W).max(320.0);
    let h = (wa_h - POPOVER_MARGIN * 2.0).min(POPOVER_H).max(360.0);
    let x = (wa_x + wa_w - w - POPOVER_MARGIN).max(wa_x + POPOVER_MARGIN);
    let y = (wa_y + wa_h - h - POPOVER_MARGIN).max(wa_y + POPOVER_MARGIN);
    (x, y, w, h)
}

pub fn clamp_quickadd_bounds(wa_x: f64, wa_y: f64, wa_w: f64, wa_h: f64) -> (f64, f64, f64, f64) {
    let w = QUICKADD_W.min((wa_w - 24.0).max(320.0));
    let h = QUICKADD_H.min((wa_h - 24.0).max(240.0));
    let x = (wa_x + (wa_w - w) * 0.5).max(wa_x + 12.0);
    let y = (wa_y + (wa_h - h) * 0.28).max(wa_y + 12.0);
    (x, y, w, h)
}

fn popover_bounds(app: &AppHandle) -> (f64, f64, f64, f64) {
    let (wa_x, wa_y, wa_w, wa_h) = logical_work_area(app);
    clamp_popover_bounds(wa_x, wa_y, wa_w, wa_h)
}

fn quickadd_bounds(app: &AppHandle) -> (f64, f64, f64, f64) {
    let (wa_x, wa_y, wa_w, wa_h) = logical_work_area(app);
    clamp_quickadd_bounds(wa_x, wa_y, wa_w, wa_h)
}

fn attach_popover_events(win: &WebviewWindow, app: &AppHandle) {
    let app_ev = app.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::Focused(focused) => {
            if *focused {
                POPOVER_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
            } else {
                let epoch = POPOVER_FOCUS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
                let app_task = app_ev.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(BLUR_HIDE_GRACE_MS)).await;
                    if POPOVER_FOCUS_GEN.load(Ordering::SeqCst) == epoch {
                        LAST_POPOVER_BLUR_MS.store(epoch_millis(), Ordering::SeqCst);
                        let app_main = app_task.clone();
                        let _ = app_task.run_on_main_thread(move || {
                            if POPOVER_FOCUS_GEN.load(Ordering::SeqCst) == epoch {
                                hide_popover_on_main(&app_main);
                            }
                        });
                    }
                });
            }
        }
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let app_hide = app_ev.clone();
            let _ = app_ev.run_on_main_thread(move || {
                hide_popover_on_main(&app_hide);
            });
        }
        _ => {}
    });
}

fn attach_quickadd_blur_destroy(win: &WebviewWindow, app: &AppHandle) {
    let app_ev = app.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::Focused(focused) = event {
            if *focused {
                QUICKADD_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
            } else {
                let epoch = QUICKADD_FOCUS_GEN.fetch_add(1, Ordering::SeqCst) + 1;
                let app_task = app_ev.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(BLUR_HIDE_GRACE_MS)).await;
                    if QUICKADD_FOCUS_GEN.load(Ordering::SeqCst) == epoch {
                        let app_main = app_task.clone();
                        let _ = app_task.run_on_main_thread(move || {
                            if let Some(w) = app_main.get_webview_window("quickadd") {
                                let _ = w.destroy();
                            }
                        });
                    }
                });
            }
        }
    });
}

fn build_popover_window(app: &AppHandle, visible: bool) -> Result<WebviewWindow, AppError> {
    let (x, y, w, h) = popover_bounds(app);
    let bg = resolve_window_bg_color(app);
    let win = WebviewWindowBuilder::new(app, "popover", WebviewUrl::App("popover.html".into()))
        .title("gcalendar")
        .inner_size(w, h)
        .position(x, y)
        .decorations(false)
        .resizable(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .background_color(bg)
        .focused(visible)
        .visible(visible)
        .build()?;

    attach_popover_events(&win, app);
    Ok(win)
}

fn hide_popover_on_main(app: &AppHandle) {
    POPOVER_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
    POPOVER_VISIBLE.store(false, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("popover") {
        let _ = win.hide();
    }
}

fn set_pending_focus(app: &AppHandle, focus: Option<ToastFocusPayload>) {
    if let Some(state) = app.try_state::<AppState>() {
        if let Ok(mut guard) = state.pending_focus.lock() {
            *guard = focus;
        }
    }
}

fn show_popover_on_main(
    app: &AppHandle,
    focus: Option<ToastFocusPayload>,
) -> Result<(), AppError> {
    POPOVER_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
    let bg = resolve_window_bg_color(app);
    let animate = popover_animate_enabled(app);
    let (x, y, w, h) = popover_bounds(app);

    // Always replace any stale notification focus, including when a new popover
    // window is created, before emitting popover-shown/toast-focus.
    set_pending_focus(app, focus.clone());

    if let Some(win) = app.get_webview_window("popover") {
        let _ = win.set_background_color(Some(bg));
        let _ = win.set_size(LogicalSize::new(w, h));
        let _ = win.set_position(LogicalPosition::new(x, y));
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
        POPOVER_VISIBLE.store(true, Ordering::SeqCst);

        let _ = app.emit("gcal://popover-shown", PopoverShownPayload { animate });
        if let Some(payload) = focus {
            let _ = app.emit("gcal://toast-focus", &payload);
        }
        return Ok(());
    }

    build_popover_window(app, true)?;
    POPOVER_VISIBLE.store(true, Ordering::SeqCst);
    let _ = app.emit("gcal://popover-shown", PopoverShownPayload { animate });
    Ok(())
}

/// Deskband click semantics: always show/focus the pill popover and clear any stale
/// notification focus (unlike toggle_popover, which hides when already visible).
pub fn show_pill_popover(app: &AppHandle) {
    set_pending_focus(app, None);
    let now_ms = epoch_millis();
    if now_ms.saturating_sub(LAST_POPOVER_TOGGLE_MS.load(Ordering::SeqCst)) < TOGGLE_DEBOUNCE_MS {
        return;
    }
    let Some(guard) = TransitionGuard::try_acquire(&POPOVER_TRANSITION_LOCK) else {
        return;
    };

    let app_clone = app.clone();
    if app
        .run_on_main_thread(move || {
            let _guard = guard;
            LAST_POPOVER_TOGGLE_MS.store(epoch_millis(), Ordering::SeqCst);
            let _ = show_popover_on_main(&app_clone, None);
        })
        .is_err()
    {
        // `guard` drops automatically here if run_on_main_thread fails
    }
}

pub fn schedule_prewarm_popover(app: &AppHandle) {
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(PREWARM_DELAY_MS)).await;
        let app_main = app_clone.clone();
        let _ = app_clone.run_on_main_thread(move || {
            let Some(_guard) = TransitionGuard::try_acquire(&POPOVER_TRANSITION_LOCK) else {
                return;
            };
            if app_main.get_webview_window("popover").is_some() {
                return;
            }
            if build_popover_window(&app_main, false).is_ok() {
                POPOVER_VISIBLE.store(false, Ordering::SeqCst);
            }
        });
    });
}

pub fn update_popover_theme_bg(app: &AppHandle) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_clone.get_webview_window("popover") {
            let _ = win.set_background_color(Some(resolve_window_bg_color(&app_clone)));
        }
    });
}

fn build_or_focus_on_main(
    app: &AppHandle,
    kind: WindowKind,
    focus: Option<ToastFocusPayload>,
) -> Result<(), AppError> {
    if kind == WindowKind::Popover {
        return show_popover_on_main(app, focus);
    }

    let label = window_label(kind);

    if let Some(win) = app.get_webview_window(label) {
        if kind == WindowKind::Quickadd {
            QUICKADD_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
            let (x, y, w, h) = quickadd_bounds(app);
            let _ = win.set_size(LogicalSize::new(w, h));
            let _ = win.set_position(LogicalPosition::new(x, y));
        }

        let _ = win.set_background_color(Some(resolve_window_bg_color(app)));
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();

        if let Some(payload) = focus {
            if let Some(state) = app.try_state::<AppState>() {
                if let Ok(mut guard) = state.pending_focus.lock() {
                    *guard = None;
                }
            }
            let _ = app.emit("gcal://toast-focus", &payload);
        }
        return Ok(());
    }

    if let Some(payload) = focus {
        if let Some(state) = app.try_state::<AppState>() {
            if let Ok(mut guard) = state.pending_focus.lock() {
                *guard = Some(payload);
            }
        }
    }

    let bg = resolve_window_bg_color(app);

    match kind {
        WindowKind::Main => {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("gcalendar")
                .inner_size(1200.0, 780.0)
                .min_inner_size(720.0, 560.0)
                .decorations(true)
                .resizable(true)
                .background_color(bg)
                .center()
                .visible(true)
                .build()?;
        }
        WindowKind::Popover => unreachable!("handled above"),
        WindowKind::Quickadd => {
            QUICKADD_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
            let (x, y, w, h) = quickadd_bounds(app);

            let win = WebviewWindowBuilder::new(
                app,
                "quickadd",
                WebviewUrl::App("quickadd.html".into()),
            )
            .title("gcalendar Quick-Add")
            .inner_size(w, h)
            .position(x, y)
            .decorations(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            .background_color(bg)
            .focused(true)
            .visible(true)
            .build()?;

            attach_quickadd_blur_destroy(&win, app);
        }
    }

    Ok(())
}

pub fn request_open_window(
    app: &AppHandle,
    kind: WindowKind,
    focus: Option<ToastFocusPayload>,
) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = build_or_focus_on_main(&app_clone, kind, focus);
    });
}

pub async fn open_window_async(
    app: &AppHandle,
    kind: WindowKind,
    focus: Option<ToastFocusPayload>,
) -> Result<(), AppError> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let app_clone = app.clone();
    app.run_on_main_thread(move || {
        let res = build_or_focus_on_main(&app_clone, kind, focus);
        let _ = tx.send(res);
    })?;
    rx.await
        .map_err(|_| AppError::desktop("Main thread window builder dropped"))?
}

pub fn toggle_popover(app: &AppHandle) {
    let now_ms = epoch_millis();
    if now_ms.saturating_sub(LAST_POPOVER_TOGGLE_MS.load(Ordering::SeqCst)) < TOGGLE_DEBOUNCE_MS {
        return;
    }
    let Some(guard) = TransitionGuard::try_acquire(&POPOVER_TRANSITION_LOCK) else {
        return;
    };

    let app_clone = app.clone();
    if app
        .run_on_main_thread(move || {
            let _guard = guard;
            let now_main = epoch_millis();
            if POPOVER_VISIBLE.load(Ordering::SeqCst)
                && app_clone.get_webview_window("popover").is_some()
            {
                LAST_POPOVER_TOGGLE_MS.store(now_main, Ordering::SeqCst);
                hide_popover_on_main(&app_clone);
                return;
            }
            if now_main.saturating_sub(LAST_POPOVER_BLUR_MS.load(Ordering::SeqCst))
                < BLUR_REOPEN_GUARD_MS
            {
                return;
            }
            LAST_POPOVER_TOGGLE_MS.store(now_main, Ordering::SeqCst);
            let _ = show_popover_on_main(&app_clone, None);
        })
        .is_err()
    {
        // `guard` drops automatically here if run_on_main_thread fails
    }
}

pub fn toggle_quickadd(app: &AppHandle) {
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(win) = app_clone.get_webview_window("quickadd") {
            QUICKADD_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
            let _ = win.destroy();
            return;
        }
        let _ = build_or_focus_on_main(&app_clone, WindowKind::Quickadd, None);
    });
}

pub fn hide_popover(win: &WebviewWindow) -> Result<(), AppError> {
    POPOVER_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
    POPOVER_VISIBLE.store(false, Ordering::SeqCst);
    win.hide().map_err(AppError::from)
}

pub fn destroy_window(win: &WebviewWindow) -> Result<(), AppError> {
    if win.label() == "popover" {
        return hide_popover(win);
    }
    if win.label() == "quickadd" {
        QUICKADD_FOCUS_GEN.fetch_add(1, Ordering::SeqCst);
    }
    win.destroy().map_err(AppError::from)
}
