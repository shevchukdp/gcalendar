use chrono::{Duration, Utc};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::desktop::toast_xml::parse_toast_uri;
use crate::desktop::windows::request_open_window;
use crate::models::{ToastActionKind, ToastDeepLinkAction, ToastFocusPayload, WindowKind};
use crate::recurrence::extract_meeting_url;
use crate::state::{AppState, DesktopSignal};

fn extract_http_url_from_location(location: &str) -> Option<String> {
    for line in location.lines() {
        for token in line.split_whitespace() {
            let stripped = token.trim_start_matches(|c: char| matches!(c, '(' | '<' | '[' | '"' | '\''));
            let lower = stripped.to_ascii_lowercase();
            if lower.starts_with("http://") || lower.starts_with("https://") {
                let cleaned = stripped
                    .trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ')' | '>' | ']' | '"' | '\''));
                if !cleaned.is_empty() {
                    return Some(cleaned.to_string());
                }
            }
        }
    }
    None
}

pub fn handle_args(app: &AppHandle, argv: &[String]) {
    for raw in argv {
        let cleaned = raw.trim().trim_matches('"');
        let lower = cleaned.to_ascii_lowercase();
        if lower.starts_with("gcalendar://") || lower.starts_with("gcalender://") {
            handle_uri(app, cleaned);
        }
    }
}

pub fn handle_uri(app: &AppHandle, raw_uri: &str) {
    let Some(action) = parse_toast_uri(raw_uri) else {
        return;
    };

    match action {
        ToastDeepLinkAction::Open {
            event_id,
            instance_start,
        } => {
            request_open_window(
                app,
                WindowKind::Popover,
                Some(ToastFocusPayload {
                    event_id,
                    instance_start,
                    action: ToastActionKind::Open,
                }),
            );
        }
        ToastDeepLinkAction::OpenLocation {
            event_id,
            instance_start,
        } => {
            let location_url = app
                .try_state::<AppState>()
                .and_then(|state| state.db.get_event(&event_id).ok().flatten())
                .and_then(|ev| extract_http_url_from_location(&ev.location));

            if let Some(url) = location_url {
                let _ = app.opener().open_url(url, None::<&str>);
            } else {
                request_open_window(
                    app,
                    WindowKind::Popover,
                    Some(ToastFocusPayload {
                        event_id,
                        instance_start,
                        action: ToastActionKind::Open,
                    }),
                );
            }
        }
        ToastDeepLinkAction::Join {
            event_id,
            instance_start,
        } => {
            let meeting_url = app
                .try_state::<AppState>()
                .and_then(|state| state.db.get_event(&event_id).ok().flatten())
                .and_then(|ev| {
                    extract_meeting_url(
                        ev.conference_url.as_deref(),
                        ev.conference_data_json.as_deref(),
                        &ev.location,
                        &ev.description,
                    )
                    .0
                });

            if let Some(url) = meeting_url {
                let _ = app.opener().open_url(url, None::<&str>);
            } else {
                request_open_window(
                    app,
                    WindowKind::Popover,
                    Some(ToastFocusPayload {
                        event_id,
                        instance_start,
                        action: ToastActionKind::Join,
                    }),
                );
            }
        }
        ToastDeepLinkAction::Snooze {
            event_id,
            instance_start,
            minutes,
        } => {
            if let Some(state) = app.try_state::<AppState>() {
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
                let _ = state
                    .db
                    .insert_snoozed_reminder(&event_id, &instance_start, &fire_at);
                let _ = state
                    .desktop_tx
                    .send(DesktopSignal::RefreshTaskbarAndReminders);
            }
        }
        ToastDeepLinkAction::OpenTasks => {
            if let Some(state) = app.try_state::<AppState>() {
                if let Ok(mut settings) = state.db.get_settings() {
                    if !settings.right_sidebar_open {
                        settings.right_sidebar_open = true;
                        let _ = state.db.save_settings(&settings);
                        let _ = app.emit("gcal://settings-changed", &settings);
                    }
                }
            }
            request_open_window(app, WindowKind::Main, None);
        }
    }
}
