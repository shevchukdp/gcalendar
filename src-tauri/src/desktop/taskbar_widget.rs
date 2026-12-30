use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize};
use std::sync::RwLock;

use tokio::sync::Notify;

use crate::desktop::theme::WindowsThemeState;
use crate::models::{AnimationMode, Language, TaskbarPlacement, TaskbarRenderModel, ThemeMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    ShowFocusPopover,
    Ignore,
}

impl ClickAction {
    /// Routes a taskbar slot click using the GWLP_USERDATA pointer value.
    pub fn from_user_data(raw: isize) -> Self {
        if raw == 0 {
            Self::Ignore
        } else {
            Self::ShowFocusPopover
        }
    }
}

/// True when DestroyWindow failed while a live GWLP_USERDATA pointer is still attached,
/// so the pointer must be detached and dropped explicitly instead of leaking.
pub fn should_clear_user_data_on_destroy_failure(
    raw_user_data: isize,
    destroy_succeeded: bool,
) -> bool {
    !destroy_succeeded && raw_user_data != 0
}

impl Default for TaskbarRenderModel {
    fn default() -> Self {
        Self {
            primary_text: "gcalendar".to_string(),
            secondary_text: String::new(),
            tooltip: "gcalendar".to_string(),
            accent_hex: "#1A73E8".to_string(),
            is_live: false,
            is_urgent: false,
            target_event_id: None,
            target_instance_start: None,
        }
    }
}

pub struct WidgetSharedState {
    pub model: RwLock<TaskbarRenderModel>,
    pub theme_mode: RwLock<ThemeMode>,
    pub lang: RwLock<Language>,
    pub placement: RwLock<TaskbarPlacement>,
    pub animation_mode: RwLock<AnimationMode>,
    pub quick_add_shortcut: RwLock<String>,
    pub os_theme: RwLock<WindowsThemeState>,
    pub enabled: AtomicBool,
    pub active_hwnd: AtomicIsize,
    pub wake_notify: Arc<Notify>,
}

impl WidgetSharedState {
    pub fn new(
        theme_mode: ThemeMode,
        lang: Language,
        placement: TaskbarPlacement,
        animation_mode: AnimationMode,
        quick_add_shortcut: String,
        enabled: bool,
        os_theme: WindowsThemeState,
        wake_notify: Arc<Notify>,
    ) -> Self {
        Self {
            model: RwLock::new(TaskbarRenderModel::default()),
            theme_mode: RwLock::new(theme_mode),
            lang: RwLock::new(lang),
            placement: RwLock::new(placement),
            animation_mode: RwLock::new(animation_mode),
            quick_add_shortcut: RwLock::new(quick_add_shortcut),
            os_theme: RwLock::new(os_theme),
            enabled: AtomicBool::new(enabled),
            active_hwnd: AtomicIsize::new(0),
            wake_notify,
        }
    }
}

#[cfg(windows)]
mod win_impl {
    use std::cell::{Cell, RefCell};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use deskband11lib::{
        HostEvent, TaskbarContentHost, TaskbarContentHostOptions, TaskbarContentPlacement,
    };
    use tauri::{AppHandle, Manager};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetDpiForWindow};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, CreatePopupMenu, CreateWindowExW,
        DefWindowProcW, DestroyMenu, DestroyWindow, GWLP_USERDATA, GetClientRect, GetCursorPos,
        GetWindowLongPtrW, IDC_HAND, IsWindow, LoadCursorW, MF_STRING, PBT_APMRESUMEAUTOMATIC,
        PBT_APMRESUMESUSPEND, PostMessageW, RegisterClassExW, SW_SHOWNOACTIVATE,
        SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, WM_DPICHANGED, WM_ERASEBKGND,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_NCDESTROY, WM_PAINT, WM_POWERBROADCAST,
        WM_RBUTTONUP, WM_SETTINGCHANGE, WNDCLASSEXW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
        WS_POPUP,
    };
    use windows::core::w;

    use crate::desktop::d2d_renderer::{D2dRenderSurface, D2dRenderer, with_pcwstr};
    use crate::desktop::floating_pill::{
        WM_APP_UPDATE_MODEL, create_floating_pill, destroy_floating_pill,
    };
    use crate::desktop::theme::{read_windows_theme, resolve_pill_is_dark, resolve_taskbar_is_dark};
    use crate::desktop::windows::show_pill_popover;
    use crate::i18n::strings_for;
    use crate::models::{
        TaskbarHostMode, TaskbarHostStatus, TaskbarPlacement, TaskbarRenderModel, WindowKind,
    };
    use crate::state::{AppState, DesktopSignal, SyncSignal};

    use super::{ClickAction, WidgetSharedState, should_clear_user_data_on_destroy_failure};

    const WM_MOUSELEAVE: u32 = 0x02A3;
    const MAX_RECREATE_FAILURES: u32 = 3;
    const MENU_CMD_OPEN: usize = 1001;
    const MENU_CMD_QUICKADD: usize = 1002;
    const MENU_CMD_SYNC: usize = 1003;

    struct SlotWindowState {
        app: AppHandle,
        shared: Arc<WidgetSharedState>,
        renderer: Rc<RefCell<Option<D2dRenderer>>>,
        hovered: Cell<bool>,
    }

    struct MainThreadHostController {
        app: AppHandle,
        shared: Arc<WidgetSharedState>,
        slot_hwnd: Option<HWND>,
        host: Option<TaskbarContentHost>,
        pill_hwnd: Option<HWND>,
        recreate_failures: u32,
        generation: u64,
    }

    thread_local! {
        static CONTROLLER: RefCell<Option<MainThreadHostController>> = const { RefCell::new(None) };
    }

    static SLOT_CLASS_REG: std::sync::Once = std::sync::Once::new();

    fn ensure_slot_class_registered() {
        SLOT_CLASS_REG.call_once(|| unsafe {
            let hinst = GetModuleHandleW(None).ok().map(|m| m.into());
            let cursor = LoadCursorW(None, IDC_HAND).ok().unwrap_or_default();
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(slot_wnd_proc),
                hInstance: hinst.unwrap_or_default(),
                hCursor: cursor,
                lpszClassName: w!("gcalendarTaskbarSlotWnd"),
                ..Default::default()
            };
            let _ = RegisterClassExW(&wc);
        });
    }

    /// Takes ownership of `Option<Box<T>>` passed via `lpCreateParams` during `WM_NCCREATE`.
    /// If `CreateWindowExW` fails before `WM_NCCREATE`, the caller's `Option` drops cleanly;
    /// if it fails after `WM_NCCREATE`, `WM_NCDESTROY` drops the pointer once with zero double-free.
    pub unsafe fn take_create_param<T>(hwnd: HWND, lparam: LPARAM) {
        let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        if !cs.lpCreateParams.is_null() {
            let opt = unsafe { &mut *(cs.lpCreateParams as *mut Option<Box<T>>) };
            if let Some(boxed) = opt.take() {
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(boxed) as isize);
                }
            }
        }
    }

    pub unsafe fn drop_wnd_user_data<T>(hwnd: HWND) {
        let ptr = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) as *mut T };
        if !ptr.is_null() {
            unsafe {
                drop(Box::from_raw(ptr));
            }
        }
    }

    fn destroy_slot_window(hwnd: HWND) {
        let raw_user_data = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) };
        let destroy_succeeded = unsafe { DestroyWindow(hwnd) }.is_ok();
        if should_clear_user_data_on_destroy_failure(raw_user_data, destroy_succeeded) {
            unsafe { drop_wnd_user_data::<SlotWindowState>(hwnd) };
        }
    }

    fn map_placement(p: TaskbarPlacement) -> TaskbarContentPlacement {
        match p {
            TaskbarPlacement::Auto => TaskbarContentPlacement::Auto,
            TaskbarPlacement::LeftEdge => TaskbarContentPlacement::LeftEdge,
            TaskbarPlacement::BeforeNotificationArea => {
                TaskbarContentPlacement::BeforeNotificationArea
            }
            TaskbarPlacement::BeforeStartButton => TaskbarContentPlacement::BeforeStartButton,
        }
    }

    pub fn set_host_status(app: &AppHandle, status: TaskbarHostStatus) {
        if let Some(app_state) = app.try_state::<AppState>() {
            if let Ok(mut guard) = app_state.taskbar_status.write() {
                *guard = status;
            }
        }
    }

    impl MainThreadHostController {
        fn teardown_all(&mut self) {
            self.generation = self.generation.wrapping_add(1);
            if let Some(host) = self.host.take() {
                let _ = host.close();
                drop(host);
            }
            if let Some(hwnd) = self.slot_hwnd.take() {
                let raw = hwnd.0 as isize;
                let _ = self.shared.active_hwnd.compare_exchange(
                    raw,
                    0,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                );
                destroy_slot_window(hwnd);
            }
            if let Some(pill) = self.pill_hwnd.take() {
                destroy_floating_pill(pill, &self.shared);
            }
        }

        fn activate_fallback(&mut self, reason: Option<String>) {
            self.teardown_all();
            if !self.shared.enabled.load(Ordering::SeqCst) {
                set_host_status(
                    &self.app,
                    TaskbarHostStatus {
                        mode: TaskbarHostMode::Disabled,
                        width: 0.0,
                        height: 0.0,
                        dpi: unsafe { GetDpiForSystem().max(96) },
                        reason: None,
                    },
                );
                return;
            }
            self.pill_hwnd = create_floating_pill(&self.app, self.shared.clone(), reason);
        }

        fn attach_taskbar_slot(&mut self) {
            self.teardown_all();
            if !self.shared.enabled.load(Ordering::SeqCst) {
                set_host_status(
                    &self.app,
                    TaskbarHostStatus {
                        mode: TaskbarHostMode::Disabled,
                        width: 0.0,
                        height: 0.0,
                        dpi: unsafe { GetDpiForSystem().max(96) },
                        reason: None,
                    },
                );
                return;
            }

            ensure_slot_class_registered();

            let mut state_opt = Some(Box::new(SlotWindowState {
                app: self.app.clone(),
                shared: self.shared.clone(),
                renderer: Rc::new(RefCell::new(D2dRenderer::new().ok())),
                hovered: Cell::new(false),
            }));
            let param_ptr: *mut Option<Box<SlotWindowState>> = &mut state_opt;
            let hinst = unsafe { GetModuleHandleW(None).ok().map(|m| m.into()) };

            let hwnd = match unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                    w!("gcalendarTaskbarSlotWnd"),
                    w!("gcalendar Taskbar"),
                    WS_POPUP,
                    0,
                    0,
                    250,
                    42,
                    None,
                    None,
                    hinst,
                    Some(param_ptr.cast()),
                )
            } {
                Ok(h) => h,
                Err(e) => {
                    drop(state_opt);
                    self.activate_fallback(Some(format!("CreateWindowExW failed: {e}")));
                    return;
                }
            };

            let placement = *self
                .shared
                .placement
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let anim_mode = *self
                .shared
                .animation_mode
                .read()
                .unwrap_or_else(|e| e.into_inner());
            let opts = TaskbarContentHostOptions {
                preferred_width: Some(250.0),
                preferred_height: Some(44.0),
                placement: Some(map_placement(placement)),
                allow_fixed_slot_resize: Some(true),
                animate_layout_changes: Some(anim_mode != crate::models::AnimationMode::Off),
                ..Default::default()
            };

            let host = match TaskbarContentHost::new(hwnd.0 as isize, &opts) {
                Ok(h) => h,
                Err(e) => {
                    destroy_slot_window(hwnd);
                    self.activate_fallback(Some(format!("deskband11lib init failed: {e}")));
                    return;
                }
            };

            self.slot_hwnd = Some(hwnd);
            self.shared
                .active_hwnd
                .store(hwnd.0 as isize, Ordering::SeqCst);

            let epoch = self.generation;
            let app_cb = self.app.clone();
            let hwnd_raw = hwnd.0 as isize;

            host.set_event_handler(move |event| match event {
                HostEvent::Attached => {
                    let app_main = app_cb.clone();
                    let _ = app_cb.run_on_main_thread(move || {
                        let h = HWND(hwnd_raw as *mut _);
                        let valid = CONTROLLER.with(|cell| {
                            if let Some(ctrl) = cell.borrow_mut().as_mut() {
                                if ctrl.generation == epoch
                                    && ctrl.slot_hwnd == Some(h)
                                    && unsafe { IsWindow(Some(h)).as_bool() }
                                {
                                    ctrl.recreate_failures = 0;
                                    return true;
                                }
                            }
                            false
                        });
                        if !valid {
                            return;
                        }
                        unsafe {
                            let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                        let dpi = unsafe { GetDpiForWindow(h).max(96) };
                        let mut rect = RECT::default();
                        let _ = unsafe { GetClientRect(h, &mut rect) };
                        let scale = f64::from(dpi) / 96.0;
                        let w_dip = f64::from((rect.right - rect.left).max(1)) / scale;
                        let h_dip = f64::from((rect.bottom - rect.top).max(1)) / scale;
                        set_host_status(
                            &app_main,
                            TaskbarHostStatus {
                                mode: TaskbarHostMode::Docked,
                                width: w_dip,
                                height: h_dip,
                                dpi,
                                reason: None,
                            },
                        );
                    });
                }
                HostEvent::ContentBoundsChanged { width, height, .. } => {
                    let w = *width;
                    let h_dip = *height;
                    let app_main = app_cb.clone();
                    let _ = app_cb.run_on_main_thread(move || {
                        let h = HWND(hwnd_raw as *mut _);
                        let valid = CONTROLLER.with(|cell| {
                            cell.borrow().as_ref().is_some_and(|ctrl| {
                                ctrl.generation == epoch
                                    && ctrl.slot_hwnd == Some(h)
                                    && unsafe { IsWindow(Some(h)).as_bool() }
                            })
                        });
                        if !valid {
                            return;
                        }
                        let dpi = unsafe { GetDpiForWindow(h).max(96) };
                        set_host_status(
                            &app_main,
                            TaskbarHostStatus {
                                mode: TaskbarHostMode::Docked,
                                width: w,
                                height: h_dip,
                                dpi,
                                reason: None,
                            },
                        );
                        unsafe {
                            let _ = InvalidateRect(Some(h), None, false);
                        }
                    });
                }
                HostEvent::TaskbarWindowRecreationRequired => {
                    let app_re = app_cb.clone();
                    let _ = app_cb.run_on_main_thread(move || {
                        schedule_recreation_on_main(&app_re, epoch);
                    });
                }
                HostEvent::AttachFailed(err) => {
                    let reason = format!("Taskbar attach failed: {err}");
                    let _ = app_cb.run_on_main_thread(move || {
                        CONTROLLER.with(|cell| {
                            if let Some(ctrl) = cell.borrow_mut().as_mut() {
                                if ctrl.generation == epoch {
                                    ctrl.activate_fallback(Some(reason));
                                }
                            }
                        });
                    });
                }
                HostEvent::LayoutError(err) => {
                    let reason = format!("Taskbar layout error: {err}");
                    let app_main = app_cb.clone();
                    let _ = app_cb.run_on_main_thread(move || {
                        let h = HWND(hwnd_raw as *mut _);
                        let valid = CONTROLLER.with(|cell| {
                            cell.borrow().as_ref().is_some_and(|ctrl| {
                                ctrl.generation == epoch
                                    && ctrl.slot_hwnd == Some(h)
                                    && unsafe { IsWindow(Some(h)).as_bool() }
                            })
                        });
                        if valid {
                            set_host_status(
                                &app_main,
                                TaskbarHostStatus {
                                    mode: TaskbarHostMode::Docked,
                                    width: 250.0,
                                    height: 42.0,
                                    dpi: unsafe { GetDpiForWindow(h).max(96) },
                                    reason: Some(reason),
                                },
                            );
                        }
                    });
                }
                _ => {}
            });

            if let Err(e) = host.attach_when_layout_ready() {
                drop(host);
                self.slot_hwnd = None;
                self.shared.active_hwnd.store(0, Ordering::SeqCst);
                destroy_slot_window(hwnd);
                self.activate_fallback(Some(format!("attach_when_layout_ready failed: {e}")));
                return;
            }

            self.host = Some(host);
        }
    }

    fn schedule_recreation_on_main(app: &AppHandle, expected_gen: u64) {
        let should_schedule = CONTROLLER.with(|cell| {
            let mut borrow = cell.borrow_mut();
            let Some(ctrl) = borrow.as_mut() else {
                return false;
            };
            if ctrl.generation != expected_gen {
                return false;
            }
            ctrl.teardown_all();
            ctrl.recreate_failures = ctrl.recreate_failures.saturating_add(1);
            if ctrl.recreate_failures >= MAX_RECREATE_FAILURES {
                ctrl.activate_fallback(Some(
                    "Taskbar host recreation failed 3 times; switched to floating pill".to_string(),
                ));
                return false;
            }
            true
        });

        if !should_schedule {
            return;
        }

        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let _ = app_clone.run_on_main_thread(move || {
                CONTROLLER.with(|cell| {
                    if let Some(ctrl) = cell.borrow_mut().as_mut() {
                        if ctrl.shared.enabled.load(Ordering::SeqCst)
                            && ctrl.slot_hwnd.is_none()
                            && ctrl.pill_hwnd.is_none()
                        {
                            ctrl.attach_taskbar_slot();
                        }
                    }
                });
            });
        });
    }

    pub fn init_taskbar_widget(app: &AppHandle, shared: Arc<WidgetSharedState>) {
        let app_clone = app.clone();
        let _ = app.run_on_main_thread(move || {
            CONTROLLER.with(|cell| {
                let mut ctrl = MainThreadHostController {
                    app: app_clone.clone(),
                    shared,
                    slot_hwnd: None,
                    host: None,
                    pill_hwnd: None,
                    recreate_failures: 0,
                    generation: 0,
                };
                ctrl.attach_taskbar_slot();
                *cell.borrow_mut() = Some(ctrl);
            });
        });
    }

    pub fn set_taskbar_enabled(app: &AppHandle, shared: &Arc<WidgetSharedState>, enabled: bool) {
        shared.enabled.store(enabled, Ordering::SeqCst);
        let _ = app.run_on_main_thread(move || {
            CONTROLLER.with(|cell| {
                if let Some(ctrl) = cell.borrow_mut().as_mut() {
                    if enabled {
                        ctrl.recreate_failures = 0;
                        ctrl.attach_taskbar_slot();
                    } else {
                        ctrl.teardown_all();
                        set_host_status(
                            &ctrl.app,
                            TaskbarHostStatus {
                                mode: TaskbarHostMode::Disabled,
                                width: 0.0,
                                height: 0.0,
                                dpi: unsafe { GetDpiForSystem().max(96) },
                                reason: None,
                            },
                        );
                    }
                }
            });
        });
    }

    pub fn recreate_taskbar_if_docked(app: &AppHandle) {
        let _ = app.run_on_main_thread(|| {
            CONTROLLER.with(|cell| {
                if let Some(ctrl) = cell.borrow_mut().as_mut() {
                    if ctrl.shared.enabled.load(Ordering::SeqCst) && ctrl.slot_hwnd.is_some() {
                        ctrl.attach_taskbar_slot();
                    }
                }
            });
        });
    }

    pub fn shutdown_widget_and_exit(app: &AppHandle) {
        let app_clone = app.clone();
        let _ = app.run_on_main_thread(move || {
            CONTROLLER.with(|cell| {
                if let Some(mut ctrl) = cell.borrow_mut().take() {
                    ctrl.teardown_all();
                }
            });
            app_clone.exit(0);
        });
    }

    pub fn track_mouse_leave(hwnd: HWND) {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut tme) };
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }

    pub fn paint_widget_hwnd(
        hwnd: HWND,
        renderer_cell: &RefCell<Option<D2dRenderer>>,
        shared: &WidgetSharedState,
        hovered: bool,
        is_floating: bool,
    ) {
        let mut ps = PAINTSTRUCT::default();
        let _hdc = unsafe { BeginPaint(hwnd, &mut ps) };
        let mut rect = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut rect) };
        let px_w = (rect.right - rect.left).max(1) as u32;
        let px_h = (rect.bottom - rect.top).max(1) as u32;
        let dpi = unsafe { GetDpiForWindow(hwnd).max(96) };

        let model = shared.model.read().map(|g| g.clone()).unwrap_or_default();
        let theme_mode = *shared.theme_mode.read().unwrap_or_else(|e| e.into_inner());
        let os_theme = *shared.os_theme.read().unwrap_or_else(|e| e.into_inner());
        let surface = if is_floating {
            D2dRenderSurface::FloatingPill {
                is_dark: resolve_pill_is_dark(theme_mode, os_theme),
                hovered,
            }
        } else {
            D2dRenderSurface::TaskbarSlot {
                is_dark: resolve_taskbar_is_dark(theme_mode, os_theme),
                hovered,
            }
        };

        if let Ok(mut renderer_opt) = renderer_cell.try_borrow_mut() {
            if let Some(renderer) = renderer_opt.as_mut() {
                renderer.paint(hwnd, px_w, px_h, dpi, &model, surface);
            }
        }
        let _ = unsafe { EndPaint(hwnd, &ps) };
    }

    pub fn update_widget_model(shared: &WidgetSharedState, model: TaskbarRenderModel) {
        if let Ok(mut guard) = shared.model.write() {
            *guard = model;
        }
        notify_widget_redraw(shared);
    }

    pub fn notify_widget_redraw(shared: &WidgetSharedState) {
        let raw = shared.active_hwnd.load(Ordering::SeqCst);
        if raw != 0 {
            let hwnd = HWND(raw as *mut _);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_UPDATE_MODEL, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn handle_setting_change(shared: &WidgetSharedState, hwnd: HWND) {
        let next_theme = read_windows_theme();
        if let Ok(mut guard) = shared.os_theme.write() {
            *guard = next_theme;
        }
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }

    pub fn handle_power_broadcast(app: &AppHandle, shared: &WidgetSharedState, wparam: WPARAM) {
        let code = wparam.0 as u32;
        if code == PBT_APMRESUMEAUTOMATIC || code == PBT_APMRESUMESUSPEND {
            if let Some(state) = app.try_state::<AppState>() {
                let _ = state.sync_tx.send(SyncSignal::PullNow {
                    reason: "os_wake".to_string(),
                });
                let _ = state.desktop_tx.send(DesktopSignal::RefreshTaskbarAndReminders);
            }
            shared.wake_notify.notify_one();
        }
    }

    /// Runs a Win32 modal popup menu using owned `AppHandle` + `Arc<WidgetSharedState>`
    /// so no reference into `GWLP_USERDATA` lives across `TrackPopupMenu`.
    pub fn show_native_context_menu(hwnd: HWND, app: AppHandle, shared: Arc<WidgetSharedState>) {
        let lang = *shared.lang.read().unwrap_or_else(|e| e.into_inner());
        let shortcut = shared
            .quick_add_shortcut
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let s = strings_for(lang);
        let quick_label = s.tray_quick_add.replace("{shortcut}", &shortcut);

        unsafe {
            let Ok(hmenu) = CreatePopupMenu() else {
                return;
            };
            with_pcwstr(s.tray_open, |text| {
                let _ = AppendMenuW(hmenu, MF_STRING, MENU_CMD_OPEN, text);
            });
            with_pcwstr(&quick_label, |text| {
                let _ = AppendMenuW(hmenu, MF_STRING, MENU_CMD_QUICKADD, text);
            });
            with_pcwstr(s.tray_sync_now, |text| {
                let _ = AppendMenuW(hmenu, MF_STRING, MENU_CMD_SYNC, text);
            });

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);
            let cmd = TrackPopupMenu(
                hmenu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                None,
                hwnd,
                None,
            );
            let _ = DestroyMenu(hmenu);

            if let Some(state) = app.try_state::<AppState>() {
                match cmd.0 as usize {
                    MENU_CMD_OPEN => {
                        let _ = state.desktop_tx.send(DesktopSignal::OpenWindow {
                            kind: WindowKind::Main,
                            focus: None,
                        });
                    }
                    MENU_CMD_QUICKADD => {
                        let _ = state.desktop_tx.send(DesktopSignal::OpenWindow {
                            kind: WindowKind::Quickadd,
                            focus: None,
                        });
                    }
                    MENU_CMD_SYNC => {
                        let _ = state.sync_tx.send(SyncSignal::PullNow {
                            reason: "manual".to_string(),
                        });
                    }
                    _ => {}
                }
            }
        }
    }

    unsafe extern "system" fn slot_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let res = catch_unwind(AssertUnwindSafe(|| unsafe {
            slot_wnd_proc_inner(hwnd, msg, wparam, lparam)
        }));
        match res {
            Ok(lr) => lr,
            Err(_) => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    unsafe fn slot_wnd_proc_inner(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_NCCREATE {
            unsafe { take_create_param::<SlotWindowState>(hwnd, lparam) };
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        if msg == WM_NCDESTROY {
            unsafe { drop_wnd_user_data::<SlotWindowState>(hwnd) };
            return LRESULT(0);
        }

        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const SlotWindowState };
        if state_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }

        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_APP_UPDATE_MODEL => {
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                LRESULT(0)
            }
            WM_PAINT => {
                let (renderer, shared, hovered) = {
                    let state = unsafe { &*state_ptr };
                    (
                        state.renderer.clone(),
                        state.shared.clone(),
                        state.hovered.get(),
                    )
                };
                paint_widget_hwnd(hwnd, &renderer, &shared, hovered, false);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let should_track = {
                    let state = unsafe { &*state_ptr };
                    if !state.hovered.get() {
                        state.hovered.set(true);
                        true
                    } else {
                        false
                    }
                };
                if should_track {
                    track_mouse_leave(hwnd);
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE => {
                {
                    let state = unsafe { &*state_ptr };
                    state.hovered.set(false);
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let raw_user_data = state_ptr as isize;
                if ClickAction::from_user_data(raw_user_data) == ClickAction::ShowFocusPopover {
                    let app = {
                        let state = unsafe { &*state_ptr };
                        state.app.clone()
                    };
                    show_pill_popover(&app);
                }
                LRESULT(0)
            }
            WM_RBUTTONUP => {
                let (app, shared) = {
                    let state = unsafe { &*state_ptr };
                    (state.app.clone(), state.shared.clone())
                };
                show_native_context_menu(hwnd, app, shared);
                LRESULT(0)
            }
            WM_DPICHANGED => {
                let renderer = {
                    let state = unsafe { &*state_ptr };
                    state.renderer.clone()
                };
                if let Ok(mut renderer_opt) = renderer.try_borrow_mut() {
                    if let Some(r) = renderer_opt.as_mut() {
                        r.invalidate_target();
                    }
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                LRESULT(0)
            }
            WM_SETTINGCHANGE => {
                let shared = {
                    let state = unsafe { &*state_ptr };
                    state.shared.clone()
                };
                handle_setting_change(&shared, hwnd);
                LRESULT(0)
            }
            WM_POWERBROADCAST => {
                let (app, shared) = {
                    let state = unsafe { &*state_ptr };
                    (state.app.clone(), state.shared.clone())
                };
                handle_power_broadcast(&app, &shared, wparam);
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }
}

#[cfg(windows)]
pub use win_impl::{
    drop_wnd_user_data, handle_power_broadcast, handle_setting_change, init_taskbar_widget,
    notify_widget_redraw, paint_widget_hwnd, recreate_taskbar_if_docked, set_host_status,
    set_taskbar_enabled, show_native_context_menu, shutdown_widget_and_exit, take_create_param,
    track_mouse_leave, update_widget_model,
};

#[cfg(not(windows))]
pub fn init_taskbar_widget(_app: &tauri::AppHandle, _shared: Arc<WidgetSharedState>) {}
#[cfg(not(windows))]
pub fn set_taskbar_enabled(
    _app: &tauri::AppHandle,
    _shared: &Arc<WidgetSharedState>,
    _enabled: bool,
) {
}
#[cfg(not(windows))]
pub fn recreate_taskbar_if_docked(_app: &tauri::AppHandle) {}
#[cfg(not(windows))]
pub fn shutdown_widget_and_exit(app: &tauri::AppHandle) {
    app.exit(0);
}
#[cfg(not(windows))]
pub fn update_widget_model(_shared: &WidgetSharedState, _model: TaskbarRenderModel) {}
#[cfg(not(windows))]
pub fn notify_widget_redraw(_shared: &WidgetSharedState) {}
