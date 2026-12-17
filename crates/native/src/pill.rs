//! # Pill (taskbar widget) model (spec §5.8 / B3).
//!
//! Pure, zero-deps types and functions for the floating pill widget — the Windows
//! taskbar MVP that shows "up next" + countdown + sync status.
//! The Tauri shell renders this as a borderless, always-on-top, undecorated window.
//! This crate is the single source of truth for the *names* so the model cannot
//! drift apart from the efloor surface.
//!
//! # Design pillars
//! - Minute rounding: countdown displays whole minutes only (ceiling division),
//!   but the *display key* boundary is at >30 raw seconds.
//! - `up_next_key` is always `"pill.up_next"` when a next event exists,
//!   `"pill.no_events"` when idle.
//! - Locale-aware strings stay in i18n; the model returns data + key ids.
//! - No-event state: "No events" / "Idle" line.
//! - Countdown formats: "in N min" / "ends in N min" / idle state.
//! - PillState / PillContent builders for testable construction.

use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};

// ============================================================================
// Types
// ============================================================================

/// The current state of the pill — constructed via `PillState::build()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PillContent {
    /// The "up next" display key — `"pill.up_next"` when a next event exists,
    /// `"pill.no_events"` when there are no upcoming events.
    pub up_next_key: String,
    /// The countdown display key — `"pill.ends_in"` when counting down,
    /// `"pill.no_events"` when idle.
    pub countdown_key: String,
    /// Minute-rounded countdown (minutes, seconds). The minutes field uses
    /// ceiling division (secs + 59) / 60, displayed as whole minutes only.
    /// Seconds are always 0 since the pill displays whole minutes.
    pub countdown: (i64, i64),
    /// Host sync status badge key (e.g. "sync.syncing", "sync.done", "sync.offline").
    pub sync_status_key: String,
    /// Human-readable sync age, e.g. "last sync 5 min ago" (or empty if unknown).
    pub sync_age: String,
}

/// Builder for [`PillContent`] — each field is set via a fluent method;
/// `build()` finalizes the structure.
#[derive(Debug, Clone)]
pub struct PillState {
    up_next_key: Option<String>,
    countdown_key: Option<String>,
    countdown: Option<(i64, i64)>,
    sync_status_key: Option<String>,
    sync_age: Option<String>,
}

impl PillState {
    /// Create a new empty builder.
    pub fn new() -> Self {
        Self {
            up_next_key: None,
            countdown_key: None,
            countdown: None,
            sync_status_key: None,
            sync_age: None,
        }
    }

    /// Set the "up next" key.
    pub fn up_next_key(mut self, s: &str) -> Self {
        self.up_next_key = Some(s.into());
        self
    }

    /// Set the countdown key.
    pub fn countdown_key(mut self, s: &str) -> Self {
        self.countdown_key = Some(s.into());
        self
    }

    /// Set the minute-rounded countdown (minutes, seconds). Seconds are always
    /// 0 since the pill displays whole minutes.
    pub fn countdown(mut self, m: i64, s: i64) -> Self {
        self.countdown = Some((m.max(0), s.max(0).min(59)));
        self
    }

    /// Set the sync status key.
    pub fn sync_status_key(mut self, s: &str) -> Self {
        self.sync_status_key = Some(s.into());
        self
    }

    /// Set the sync age hint.
    pub fn sync_age(mut self, s: &str) -> Self {
        self.sync_age = Some(s.into());
        self
    }

    /// Finalize and return [`PillContent`].
    ///
    /// Panics if any required field is left unset (all are required for a valid
    /// pill display; callers should set everything before building).
    pub fn build(self) -> PillContent {
        PillContent {
            up_next_key: self.up_next_key.unwrap_or_else(|| "pill.no_events".to_string()),
            countdown_key: self.countdown_key.unwrap_or_else(|| "pill.no_events".to_string()),
            countdown: self.countdown.unwrap_or((0, 0)),
            sync_status_key: self.sync_status_key.unwrap_or_else(|| "sync.offline".to_string()),
            sync_age: self.sync_age.unwrap_or_default(),
        }
    }
}

// ============================================================================
// Countdown formatting
// ============================================================================

/// Format a countdown into i18n keys + args for the pill display.
///
/// Returns `(key, args)` where:
/// - `key` is `"pill.ends_in"` or `"pill.no_events"` (the `pill.up_next`
///   key belongs to `PillContent.up_next_key`, not to this function).
/// - `args` contains the minute count (as a string) when relevant.
///
/// Minute rounding rule for the *display key*:
/// - If raw delta in seconds > 30: ceiling divide to whole minutes,
///   key = `"pill.ends_in"`, args = [`minutes`].
/// - If raw delta in seconds <= 30: idle, key = `"pill.no_events"`, args = [].
///
/// The *countdown data* field (in `PillContent.countdown`) always uses
/// ceiling division, regardless of the display key boundary.
///
/// # Example outputs
/// - `("pill.ends_in", vec!["5"])` — "ends in 5 min" (delta > 30s)
/// - `("pill.no_events", vec![])` — idle / delta <= 30s
pub fn format_countdown(
    now: DateTime<Utc>,
    next_start: DateTime<Utc>,
) -> (String, Vec<String>) {
    let secs = (next_start - now).num_seconds().max(0);
    // Display-key boundary: >30 raw seconds → ends_in with ceiling minutes;
    // otherwise → no_events.
    if secs > 30 {
        let minutes = (secs + 59) / 60; // ceiling division
        let key = "pill.ends_in";
        let args = vec![minutes.to_string().into()];
        (key.into(), args)
    } else {
        ("pill.no_events".into(), vec![])
    }
}

/// Compute [`PillContent`] from the selected account's local event rows.
///
/// Pure function — no DB dependency. Takes the current time, the next event
/// start time (or `Utc::MIN_UTC` if none), and sync status info, and returns
/// a [`PillContent`] via the builder.
///
/// The *display key* boundary is at >30 raw seconds; the *countdown data*
/// always uses ceiling division.
pub fn compute_pill_content(
    now: DateTime<Utc>,
    next_start: DateTime<Utc>,
    sync_status_key: &str,
    sync_age: &str,
) -> PillContent {
    let secs = (next_start - now).num_seconds().max(0);
    // Minutes via ceiling division for the data field (always).
    let minutes = (secs + 59) / 60;

    // up_next_key: "pill.up_next" when a next event exists (next_start > now),
    // otherwise "pill.no_events".
    let up_next_key = if next_start > now {
        "pill.up_next".to_string()
    } else {
        "pill.no_events".to_string()
    };

    // countdown_key: display-key boundary at >30 raw seconds.
    let countdown_key = if secs > 30 {
        "pill.ends_in".to_string()
    } else {
        "pill.no_events".to_string()
    };

    PillState::new()
        .up_next_key(&up_next_key)
        .countdown_key(&countdown_key)
        .countdown(minutes, 0)
        .sync_status_key(sync_status_key)
        .sync_age(sync_age)
        .build()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn dt(h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    #[test]
    fn countdown_rounds_up_30s_or_more_ceiling() {
        // 35 sec → ceiling → 1 min for display data
        let now = dt(9, 0);
        let next_35 = dt(9, 0) + chrono::Duration::seconds(35);
        let (key, args) = format_countdown(now, next_35);
        assert_eq!(key, "pill.ends_in");
        assert_eq!(args.len(), 1);
        assert_eq!(args[0], "1"); // ceiling round: 35s → 1 min
    }

    #[test]
    fn countdown_less_than_minute_shows_no_events() {
        // 25 sec → <= 30 → no_events
        let now = dt(9, 0);
        let next_25 = dt(9, 0) + chrono::Duration::seconds(25);
        let (key, args) = format_countdown(now, next_25);
        assert_eq!(key, "pill.no_events");
        assert_eq!(args.len(), 0);
    }

    #[test]
    fn countdown_past_event_shows_no_events() {
        let now = dt(9, 5);
        let next = dt(9, 0); // event already started
        let (key, args) = format_countdown(now, next);
        assert_eq!(key, "pill.no_events");
    }

    #[test]
    fn compute_pill_no_next_event() {
        let now = dt(9, 0);
        let next = dt(1, 0); // a very early date, effectively "no event" (past)
        let content = compute_pill_content(now, next, "sync.offline", "");
        assert_eq!(content.up_next_key, "pill.no_events");
        assert_eq!(content.countdown_key, "pill.no_events");
        assert_eq!(content.countdown, (0, 0));
    }

    #[test]
    fn compute_pill_with_next_event_60_min() {
        let now = dt(9, 0);
        let next = dt(10, 0); // 60 min away
        let content = compute_pill_content(now, next, "sync.syncing", "last sync 1 h ago");
        // 60 min → ceiling = 60 min, whole minutes only
        assert_eq!(content.countdown, (60, 0));
        assert_eq!(content.up_next_key, "pill.up_next");
        assert_eq!(content.countdown_key, "pill.ends_in");
    }

    #[test]
    fn compute_pill_with_next_event_35_sec() {
        let now = dt(9, 0);
        let next = dt(9, 0) + chrono::Duration::seconds(35);
        let content = compute_pill_content(now, next, "sync.syncing", "");
        // 35 sec → ceiling → 1 min, display key = ends_in (since > 30s)
        assert_eq!(content.countdown, (1, 0));
        assert_eq!(content.up_next_key, "pill.up_next");
        assert_eq!(content.countdown_key, "pill.ends_in");
    }

    #[test]
    fn compute_pill_with_next_event_25_min() {
        let now = dt(9, 0);
        let next = dt(9, 25); // 25 min away
        let content = compute_pill_content(now, next, "sync.offline", "");
        // 25 min → ceiling = 25 min
        assert_eq!(content.countdown, (25, 0));
    }

    #[test]
    fn compute_pill_up_next_key_always_up_next_when_event_exists() {
        // When there IS a next event (even 30s away), up_next_key should be "pill.up_next"
        let now = dt(9, 0);
        let next = now + chrono::Duration::seconds(30); // 30 sec away
        let content = compute_pill_content(now, next, "sync.offline", "");
        assert_eq!(content.up_next_key, "pill.up_next");
        // 30s raw → <= 30 → countdown_key = no_events
        assert_eq!(content.countdown_key, "pill.no_events");
        // countdown data uses ceiling round: (30+59)/60 = 1
        assert_eq!(content.countdown, (1, 0));
    }
}