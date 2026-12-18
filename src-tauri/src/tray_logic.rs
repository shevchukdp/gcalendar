//! Pure tray logic for D14: toggle state machine, position clamping, tooltip formatting.
//! All functions are side-effect free and unit-testable.

use chrono::{DateTime, Utc};
use gcalendar_native::countdown;

/// Timing constants for popover lifecycle (spec D14).
pub const PREWARM_DELAY_MS: u64 = 300;
pub const BLUR_HIDE_GRACE_MS: u64 = 150;
pub const TOGGLE_DEBOUNCE_MS: u64 = 180;
pub const BLUR_REOPEN_GUARD_MS: u64 = 260;

/// Action returned by the toggle state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleAction {
    Show,
    Hide,
    Ignore,
}

/// Internal state for the popover toggle logic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToggleState {
    /// Whether the popover is currently visible.
    pub visible: bool,
    /// Last time a toggle was processed (millis since epoch).
    pub last_toggle_ms: u64,
    /// Last time the popover was hidden due to blur (millis since epoch).
    pub last_hide_ms: u64,
}

impl Default for ToggleState {
    fn default() -> Self {
        Self {
            visible: false,
            last_toggle_ms: 0,
            last_hide_ms: 0,
        }
    }
}

/// Pure toggle decision function.
/// Returns the action to take and the updated state.
pub fn toggle_decision(
    now_ms: u64,
    mut state: ToggleState,
) -> (ToggleAction, ToggleState) {
    // Debounce: ignore if last toggle was within TOGGLE_DEBOUNCE_MS
    if now_ms.saturating_sub(state.last_toggle_ms) < TOGGLE_DEBOUNCE_MS {
        return (ToggleAction::Ignore, state);
    }

    // Blur-reopen guard: ignore show if last blur-hide was within BLUR_REOPEN_GUARD_MS
    if !state.visible
        && now_ms.saturating_sub(state.last_hide_ms) < BLUR_REOPEN_GUARD_MS
    {
        state.last_toggle_ms = now_ms;
        return (ToggleAction::Ignore, state);
    }

    state.last_toggle_ms = now_ms;

    if state.visible {
        state.visible = false;
        state.last_hide_ms = now_ms;
        (ToggleAction::Hide, state)
    } else {
        state.visible = true;
        (ToggleAction::Show, state)
    }
}

/// Compute the clamped popover position so it stays inside the monitor work area.
/// 
/// `anchor_x`, `anchor_y`: preferred top-left position (e.g., near tray icon or cursor)
/// `popover_w`, `popover_h`: popover size in logical pixels
/// `monitor_x`, `monitor_y`: monitor work area top-left
/// `monitor_w`, `monitor_h`: monitor work area size
/// 
/// Returns (clamped_x, clamped_y) — the top-left position of the popover.
pub fn clamp_popover_position(
    anchor_x: i32,
    anchor_y: i32,
    popover_w: i32,
    popover_h: i32,
    monitor_x: i32,
    monitor_y: i32,
    monitor_w: i32,
    monitor_h: i32,
) -> (i32, i32) {
    // Clamp X: ensure popover fits within [monitor_x, monitor_x + monitor_w]
    let max_x = monitor_x + monitor_w - popover_w;
    let clamped_x = anchor_x.clamp(monitor_x, max_x);

    // Clamp Y: ensure popover fits within [monitor_y, monitor_y + monitor_h]
    let max_y = monitor_y + monitor_h - popover_h;
    let clamped_y = anchor_y.clamp(monitor_y, max_y);

    (clamped_x, clamped_y)
}

/// Format the tooltip text for the tray icon.
/// 
/// `locale`: BCP-47 tag (en/ru/uk/de)
/// `next_title`: title of the next upcoming event, if any
/// `next_start`: start time of the next event, if any
/// `now`: current time
/// 
/// Returns formatted tooltip string. Falls back to app name "gcalendar" when no event.
pub fn tooltip_text(
    locale: &str,
    next_title: Option<&str>,
    next_start: Option<DateTime<Utc>>,
    now: DateTime<Utc>,
) -> String {
    let app_name = "gcalendar"; // NEVER "Tempora" per spec

    match (next_title, next_start) {
        (Some(title), Some(start)) => {
            let (mins, secs) = countdown(now, start);
            let countdown_str = if mins > 0 {
                format!("{}m {}s", mins, secs)
            } else {
                format!("{}s", secs)
            };
            let template = gcalendar_i18n::tr(locale, "tray.tooltip_countdown")
                .unwrap_or_else(|| "Next: {} in {}".to_string());
            gcalendar_i18n::fmt_msg(&template, &[title, &countdown_str])
        }
        _ => {
            // No upcoming event: use app name
            gcalendar_i18n::tr(locale, "app.title")
                .unwrap_or_else(|| app_name.to_string())
        }
    }
}

/// Format the quick-add label with the shortcut interpolated.
/// 
/// `locale`: BCP-47 tag
/// `shortcut`: the current global shortcut (e.g., "Ctrl+Alt+Space")
/// 
/// Returns the formatted label, e.g. "Quick-Add (Ctrl+Alt+Space)".
pub fn quick_add_label(locale: &str, shortcut: &str) -> String {
    let template = gcalendar_i18n::tr(locale, "tray.quick_add")
        .unwrap_or_else(|| "Quick-Add ({})".to_string());
    gcalendar_i18n::fmt_msg(&template, &[shortcut])
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn dt(h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, h, mi, s).unwrap()
    }

    #[test]
    fn toggle_show_then_hide() {
        let mut state = ToggleState::default();
        let now = 1000u64;

        // First toggle -> Show
        let (action, new_state) = toggle_decision(now, state);
        assert_eq!(action, ToggleAction::Show);
        assert!(new_state.visible);
        state = new_state;

        // Second toggle (after debounce) -> Hide
        let (action, new_state) = toggle_decision(now + TOGGLE_DEBOUNCE_MS + 1, state);
        assert_eq!(action, ToggleAction::Hide);
        assert!(!new_state.visible);
        state = new_state;
    }

    #[test]
    fn toggle_debounce_ignores_rapid_toggles() {
        let mut state = ToggleState::default();
        let now = 1000u64;

        // First toggle -> Show
        let (action, new_state) = toggle_decision(now, state);
        assert_eq!(action, ToggleAction::Show);
        state = new_state;

        // Immediate second toggle (within debounce) -> Ignore
        let (action, new_state) = toggle_decision(now + 50, state);
        assert_eq!(action, ToggleAction::Ignore);
        assert!(new_state.visible); // still visible
        state = new_state;

        // After debounce -> Hide
        let (action, new_state) = toggle_decision(now + TOGGLE_DEBOUNCE_MS + 1, state);
        assert_eq!(action, ToggleAction::Hide);
        state = new_state;
    }

    #[test]
    fn toggle_blur_reopen_guard() {
        let mut state = ToggleState::default();
        let now = 1000u64;

        // Show
        let (action, new_state) = toggle_decision(now, state);
        assert_eq!(action, ToggleAction::Show);
        state = new_state;

        // Simulate blur-hide (caller sets last_hide_ms on Hide action)
        state.last_hide_ms = now + 100;
        state.visible = false;

        // Immediate toggle (within guard) -> Ignore
        let (action, new_state) = toggle_decision(now + 100 + 50, state);
        assert_eq!(action, ToggleAction::Ignore);
        assert!(!new_state.visible);
        state = new_state;

        // After guard -> Show
        let (action, new_state) = toggle_decision(now + 100 + BLUR_REOPEN_GUARD_MS + 1, state);
        assert_eq!(action, ToggleAction::Show);
        assert!(new_state.visible);
    }

    #[test]
    fn clamp_popover_position_inside_monitor() {
        // Monitor: 1920x1080 at (0,0), popover: 380x540
        let (x, y) = clamp_popover_position(100, 100, 380, 540, 0, 0, 1920, 1080);
        assert_eq!((x, y), (100, 100));

        // Anchor near right edge -> clamped
        let (x, y) = clamp_popover_position(1600, 100, 380, 540, 0, 0, 1920, 1080);
        assert_eq!(x, 1920 - 380); // 1540
        assert_eq!(y, 100);

        // Anchor near bottom edge -> clamped
        let (x, y) = clamp_popover_position(100, 600, 380, 540, 0, 0, 1920, 1080);
        assert_eq!(x, 100);
        assert_eq!(y, 1080 - 540); // 540

        // Anchor completely outside -> clamped to corner
        let (x, y) = clamp_popover_position(-100, -100, 380, 540, 0, 0, 1920, 1080);
        assert_eq!((x, y), (0, 0));

        // Multi-monitor: monitor at (1920, 0) size 1920x1080
        let (x, y) = clamp_popover_position(2000, 100, 380, 540, 1920, 0, 1920, 1080);
        assert_eq!(x, 2000);
        assert_eq!(y, 100);
    }

    #[test]
    fn tooltip_text_with_event() {
        let now = dt(12, 0, 0);
        let next = dt(12, 30, 0); // 30 min from now
        let text = tooltip_text("en", Some("Meeting"), Some(next), now);
        assert!(text.contains("Meeting"));
        assert!(text.contains("30m") || text.contains("30m 0s"));
    }

    #[test]
    fn tooltip_text_no_event_fallback_app_name() {
        let now = dt(12, 0, 0);
        let text = tooltip_text("en", None, None, now);
        assert_eq!(text, "gcalendar");

        let text_ru = tooltip_text("ru", None, None, now);
        assert_eq!(text_ru, "gcalendar"); // app.title is "gcalendar" in all locales
    }

    #[test]
    fn quick_add_label_interpolates_shortcut() {
        let label = quick_add_label("en", "Ctrl+Alt+Space");
        assert_eq!(label, "Quick-Add (Ctrl+Alt+Space)");

        let label_ru = quick_add_label("ru", "Ctrl+Shift+Q");
        assert_eq!(label_ru, "Быстрое добавление (Ctrl+Shift+Q)");
    }
}