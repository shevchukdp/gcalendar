use chrono::{Duration, Utc};
use tauri::{AppHandle, State, WebviewWindow};

use crate::desktop::scheduler::send_test_toast;
use crate::desktop::windows::{destroy_window, hide_popover, open_window_async};
use crate::models::{
    AppError, Language, TaskbarHostStatus, ToastActionKind, ToastFocusPayload, WindowKind,
};
use crate::state::{AppState, DesktopSignal};

#[tauri::command]
pub async fn open_window(
    app: AppHandle,
    _state: State<'_, AppState>,
    window: WindowKind,
    focus_event_id: Option<String>,
    focus_instance_start: Option<String>,
) -> Result<(), AppError> {
    let focus = focus_event_id.and_then(|id| {
        let trimmed = id.trim().to_string();
        if trimmed.is_empty() {
            None
        } else {
            Some(ToastFocusPayload {
                event_id: trimmed,
                instance_start: focus_instance_start.unwrap_or_default(),
                action: ToastActionKind::Open,
            })
        }
    });
    open_window_async(&app, window, focus).await
}

#[tauri::command]
pub async fn close_current_window(window: WebviewWindow) -> Result<(), AppError> {
    if window.label() == "popover" {
        hide_popover(&window)
    } else {
        destroy_window(&window)
    }
}

#[tauri::command]
pub async fn get_taskbar_host_status(
    state: State<'_, AppState>,
) -> Result<TaskbarHostStatus, AppError> {
    let guard = state
        .taskbar_status
        .read()
        .map_err(|_| AppError::internal("Taskbar status lock poisoned"))?;
    Ok(guard.clone())
}

#[tauri::command]
pub async fn test_toast_notification(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    let lang = state
        .db
        .get_settings()
        .map(|s| s.language)
        .unwrap_or(Language::Id);
    send_test_toast(&app, lang)
}

#[tauri::command]
pub async fn snooze_reminder(
    _app: AppHandle,
    state: State<'_, AppState>,
    event_id: String,
    instance_start: String,
    minutes: Option<u32>,
) -> Result<(), AppError> {
    let trimmed_id = event_id.trim();
    if trimmed_id.is_empty() {
        return Err(AppError::validation("eventId cannot be empty"));
    }
    let resolved_id = state.db.resolve_event_id(trimmed_id);

    let mins = minutes
        .unwrap_or_else(|| {
            state
                .db
                .get_settings()
                .map(|s| s.snooze_minutes)
                .unwrap_or(5)
        })
        .clamp(1, 120);

    let fire_at = (Utc::now() + Duration::minutes(i64::from(mins)))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();

    state
        .db
        .insert_snoozed_reminder(&resolved_id, &instance_start, &fire_at)?;

    let _ = state
        .desktop_tx
        .send(DesktopSignal::RefreshTaskbarAndReminders);
    Ok(())
}
