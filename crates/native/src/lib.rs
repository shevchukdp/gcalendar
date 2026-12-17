//! Windows 11 native surfaces logic (spec §5.8): reminder schedule plan,
//! tray model, taskbar fallback, shortcut map. Win32/WinRT wiring itself
//! lives in the Tauri shell; this crate is pure and testable.

/// Per-popover pre-warm delay (spec §5.8 / B4): the window is pre-warmed
/// 300 ms after the tray hover before being shown, so the initial render is
/// instantaneous. The window is created once and then hidden (never destroyed).
/// Hover pre-warm budget (ms) for the tray popover: the window is kept
/// alive (hidden, not destroyed) and shown within this budget on tray
/// interaction. Reserved for the platform pre-warm hook — Tauri v2's tray
/// API exposes no hover event, so the shell currently shows the window
/// directly (hide-not-destroy makes the cost just a WebView2 warm-up).
pub const POPOVER_PREWARM_MS: u64 = 300;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use gcalendar_core::models::Event;

/// One scheduled reminder occurrence with its dedupe key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScheduledReminder {
    pub dedupe_key: String,
    pub fire_at: DateTime<Utc>,
    pub method_popup: bool,
    pub actions: Vec<String>,
}

/// Compute the fire schedule for an event (all occurrences already expanded
/// externally): every reminder offset fires once; “join” action appears only
/// when a conference link exists (FR-8/FR-9).
pub fn schedule_for(
    ev: &Event,
    instance_starts: &[DateTime<Utc>],
) -> Vec<ScheduledReminder> {
    let mut out = Vec::new();
    for (idx, start) in instance_starts.iter().enumerate() {
        for (ri, r) in ev.reminders.iter().enumerate() {
            let mut actions = vec!["open".to_string()];
            if let Some(c) = ev.conferences.first() {
                actions.push(format!("join:{}", c.name));
            }
            out.push(ScheduledReminder {
                dedupe_key: gcalendar_core::policy::reminder_key(
                    &ev.account_id,
                    &ev.calendar_id,
                    &ev.id,
                    *start,
                    ri,
                ),
                fire_at: *start - chrono::Duration::minutes(r.minutes_before()),
                method_popup: r.method == gcalendar_core::models::ReminderMethod::Popup,
                actions,
            });
        }
        // occurrence index kept for debugging only
        let _ = idx;
    }
    out.sort_by_key(|s| s.fire_at);
    out
}

/// Window-filtered schedule (spec §5.8): only occurrences whose start lies in
/// the half-open window `[from, to)` are scheduled, so an occurrence starting
/// exactly at `from` is included and one starting exactly at `to` belongs to
/// the next window (no double-scheduling at the seam). A reminder whose
/// `fire_at` lands before `from` (e.g. "1 day before" for an occurrence at
/// `from`) is still scheduled: it is overdue and fires immediately, exactly
/// once — the dedupe key guards repeats. Callers pass UTC instants; DST/wall
/// clock expansion is done upstream in `gcalendar_core`.
pub fn schedule_for_window(
    ev: &Event,
    instance_starts: &[DateTime<Utc>],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
) -> Vec<ScheduledReminder> {
    let picked: Vec<DateTime<Utc>> =
        instance_starts.iter().copied().filter(|s| *s >= from && *s < to).collect();
    schedule_for(ev, &picked)
}

/// Snooze steps in minutes (repeatable, independent per key).
pub const SNOOZE_STEPS: [i64; 4] = [1, 5, 10, 30];

pub fn next_snooze(step_idx: usize) -> i64 {
    SNOOZE_STEPS[step_idx.min(SNOOZE_STEPS.len() - 1)]
}

/// Tray popover model (spec §5.3/§5.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayModel {
    pub accounts: Vec<TrayAccount>,
    pub up_next: Vec<TrayItem>,
    pub pending_changes: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayAccount {
    pub id: String,
    pub label: String,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayItem {
    pub account_id: String,
    pub summary: String,
    pub start: DateTime<Utc>,
    pub is_task: bool,
}

/// "Up Next" = soonest N starts across the selected scope, stable order:
/// start time, then account id (deterministic across accounts).
pub fn up_next(items: &[TrayItem], n: usize) -> Vec<TrayItem> {
    let mut v: Vec<TrayItem> = items.to_vec();
    v.sort_by(|a, b| (a.start, &a.account_id).cmp(&(b.start, &b.account_id)));
    v.truncate(n);
    v
}

/// Taskbar band decision (spec §5.8): feature flag + graceful fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarState {
    Disabled,
    Ready,
    FallbackToTray,
}

pub fn taskbar_decision(flag_on: bool, spike_ok: bool) -> TaskbarState {
    if !flag_on {
        TaskbarState::Disabled
    } else if spike_ok {
        TaskbarState::Ready
    } else {
        TaskbarState::FallbackToTray
    }
}

/// Default shortcut map (spec README parity).
pub fn default_shortcuts() -> Vec<(&'static str, &'static str)> {
    vec![
        ("Ctrl+Alt+N", "quick_add"),
        ("Ctrl+K", "search"),
        ("C", "create"),
        ("D", "view_day"),
        ("W", "view_week"),
        ("M", "view_month"),
        ("A", "view_agenda"),
        ("T", "today"),
        ("S", "toggle_sidebar"),
        ("R", "sync_now"),
        ("Esc", "dismiss"),
    ]
}

/// Countdown for the taskbar mini-toolbar / popover hero.
pub fn countdown(now: DateTime<Utc>, next: DateTime<Utc>) -> (i64, i64) {
    let secs = (next - now).num_seconds().max(0);
    (secs / 60, secs % 60)
}

pub mod scheduler;
pub mod toast;
pub mod pill;

//
// This crate never touches the keyring or the registry — the shells (egui
// app, Tauri commands) own the IO. These constants/helpers are the single
// source of truth for the *names* so the surfaces cannot drift apart.

/// OS keyring service for OAuth tokens (spec §5.5): one service per app.
pub const KEYRING_SERVICE: &str = "com.gcalendar.desktop";

/// Per-account token key: `account:<account_id>/oauth_tokens` (spec §5.5).
/// Tokens live in the OS keyring only — never in SQLite or logs.
pub fn keyring_token_key(account_id: &str) -> String {
    format!("account:{account_id}/oauth_tokens")
}

/// Keyring key for the install's OAuth *client* credentials (task B7):
/// `oauth_client` in the same [`KEYRING_SERVICE`] as the per-account tokens.
/// The stored value is the JSON shape of [`OAuthClientCreds`]. Like the
/// tokens, the IO is owned by the shells (egui: `src/main.rs`, resolution:
/// `gcalendar_google::auth`); this crate pins the name + shape only.
pub const KEYRING_OAUTH_CLIENT_KEY: &str = "oauth_client";

/// The install's Google OAuth client credentials as stored under
/// [`KEYRING_OAUTH_CLIENT_KEY`]: JSON `{"client_id": ..., "client_secret": ...}`
/// (field order = declaration order). Secrets live in the OS keyring only —
/// never in SQLite or logs. The secret may be empty (public clients,
/// SECURITY.md); only the client id gates sign-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OAuthClientCreds {
    pub client_id: String,
    pub client_secret: String,
}

/// New account id, unified across shells: `acc-<epoch-nanoseconds>` — the
/// human-readable shape the eframe shell has always used. The Tauri shell
/// previously minted uuid-shaped ids there; existing uuid-shaped rows stay
/// valid (ids are opaque strings everywhere — nothing parses the shape) and
/// the keyring key format (`account:<id>/oauth_tokens`) is unchanged, so both
/// shells keep reading rows minted by either. Both shells must mint new ids
/// through this helper so the shapes cannot drift apart again.
pub fn new_account_id() -> String {
    format!("acc-{}", Utc::now().timestamp_nanos_opt().unwrap_or_default())
}

/// Catalog key for a shortcut label: `shortcut.<what>` (rendered by the
/// sidebar shortcuts panel, which falls back to the raw `what` when the
/// catalog entry is missing).
pub fn shortcut_catalog_key(what: &str) -> String {
    format!("shortcut.{what}")
}

/// Launch-at-startup naming (Windows): the HKCU `Run` sub-key and the value
/// name. The value name matches the app identifier so the Tauri autostart
/// plugin and manual registry inspection agree. Pure naming — no IO here.
pub const AUTOSTART_REG_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const AUTOSTART_VALUE_NAME: &str = "com.gcalendar.desktop";

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use gcalendar_core::models::{
        Conference, EventStatus, Reminder, ReminderMethod, ReminderUnit, Visibility,
    };

    fn dt(h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    fn ev() -> Event {
        Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "S".into(),
            description: None,
            location: None,
            start: dt(9, 0),
            end: dt(9, 30),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![
                Reminder { method: ReminderMethod::Popup, amount: 10, unit: ReminderUnit::Minute },
                Reminder { method: ReminderMethod::Email, amount: 1, unit: ReminderUnit::Day },
            ],
            attendees: vec![],
            organizer: None,
            conferences: vec![Conference {
                name: "Meet".into(),
                entry_point: "https://meet.google.com/a".into(),
            }],
            status: EventStatus::Confirmed,
            visibility: Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn schedule_offsets_and_join_action() {
        let sched = schedule_for(&ev(), &[dt(9, 0)]);
        assert_eq!(sched.len(), 2);
        assert_eq!(
            sched[0].fire_at,
            Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap()
        ); // 1 day before
        assert_eq!(sched[1].fire_at, dt(8, 50)); // 10 min before, sorted
        assert!(!sched[0].method_popup); // email
        assert!(sched[1].method_popup);
        assert!(sched[1].actions.iter().any(|a| a == "join:Meet"));
    }

    #[test]
    fn schedule_dedupe_key_scoped_by_reminder() {
        let sched = schedule_for(&ev(), &[dt(9, 0)]);
        assert_ne!(sched[0].dedupe_key, sched[1].dedupe_key);
    }

    #[test]
    fn snooze_steps_progress() {
        assert_eq!(next_snooze(0), 1);
        assert_eq!(next_snooze(3), 30);
        assert_eq!(next_snooze(9), 30); // clamped
    }

    #[test]
    fn up_next_merges_accounts_deterministically() {
        let items = vec![
            TrayItem { account_id: "b".into(), summary: "later".into(), start: dt(11, 0), is_task: false },
            TrayItem { account_id: "a".into(), summary: "first".into(), start: dt(9, 0), is_task: false },
            TrayItem { account_id: "a".into(), summary: "task".into(), start: dt(9, 0), is_task: true },
        ];
        let top = up_next(&items, 2);
        assert_eq!(top[0].summary, "first"); // same time, account "a" first
        assert_eq!(top[1].summary, "task");
        assert_eq!(up_next(&items, 99).len(), 3);
    }

    #[test]
    fn taskbar_fallback_matrix() {
        assert_eq!(taskbar_decision(false, true), TaskbarState::Disabled);
        assert_eq!(taskbar_decision(true, true), TaskbarState::Ready);
        assert_eq!(taskbar_decision(true, false), TaskbarState::FallbackToTray);
    }

    #[test]
    fn shortcuts_cover_core_flows() {
        let m = default_shortcuts();
        assert!(m.iter().any(|(k, _)| *k == "Ctrl+Alt+N"));
        assert!(m.iter().any(|(_, v)| *v == "sync_now"));
    }

    #[test]
    fn countdown_math() {
        assert_eq!(countdown(dt(9, 0), dt(9, 30)), (30, 0));
        // 90 minutes = 5400 s → (90, 0)
        assert_eq!(countdown(dt(9, 0), dt(10, 30)), (90, 0));
        assert_eq!(countdown(dt(10, 0), dt(9, 0)), (0, 0)); // past → zero
    }

    // ---- window scheduling (§5.8) ----

    #[test]
    fn window_includes_occurrence_exactly_at_from_excludes_to() {
        let e = ev();
        let sched = schedule_for_window(&e, &[dt(9, 0), dt(10, 0), dt(11, 0)], dt(9, 0), dt(11, 0));
        // half-open [from, to): the 09:00 occurrence is in, the 11:00 one belongs
        // to the next window so the seam never double-schedules
        let starts: Vec<_> = sched.iter().map(|s| s.fire_at).collect();
        assert!(starts.contains(&dt(8, 50))); // popup for the 09:00 instance
        assert!(starts.contains(&dt(9, 50))); // popup for the 10:00 instance
        assert!(!starts.contains(&dt(10, 50))); // 11:00 instance excluded
        assert_eq!(sched.len(), 4); // 2 instances × 2 reminders
    }

    #[test]
    fn window_keeps_reminder_that_fires_before_from() {
        // "1 day before" for a 09:00 occurrence in a window starting 08:55
        // fires way before `from`; it is overdue and must still be scheduled
        let e = ev();
        let sched = schedule_for_window(&e, &[dt(9, 0)], dt(8, 55), dt(10, 0));
        assert!(sched.iter().any(|s| s.fire_at == Utc.with_ymd_and_hms(2026, 12, 14, 9, 0, 0).unwrap()));
    }

    #[test]
    fn window_multi_day_all_day_instances_stay_in_bounds() {
        let mut e = ev();
        e.all_day = true;
        e.reminders = vec![Reminder { method: ReminderMethod::Popup, amount: 10, unit: ReminderUnit::Minute }];
        // occurrence expansion is external: three midnights passed as instants
        let day = |d: u32| Utc.with_ymd_and_hms(2026, 12, d, 0, 0, 0).unwrap();
        let sched = schedule_for_window(&e, &[day(15), day(16), day(17)], day(16), day(17));
        assert_eq!(sched.len(), 1);
        assert_eq!(
            sched[0].dedupe_key,
            gcalendar_core::policy::reminder_key("a1", "c1", "e1", day(16), 0)
        );
    }

    #[test]
    fn window_keys_stay_instance_scoped() {
        let e = ev();
        let sched = schedule_for_window(&e, &[dt(9, 0), dt(10, 0)], dt(8, 0), dt(11, 0));
        let k9 = sched.iter().find(|s| s.fire_at == dt(8, 50)).unwrap();
        let k10 = sched.iter().find(|s| s.fire_at == dt(9, 50)).unwrap();
        assert_ne!(k9.dedupe_key, k10.dedupe_key);
        // same inputs → same keys across calls (dedupe across restarts)
        let again = schedule_for_window(&e, &[dt(9, 0), dt(10, 0)], dt(8, 0), dt(11, 0));
        assert_eq!(k9.dedupe_key, again.iter().find(|s| s.fire_at == dt(8, 50)).unwrap().dedupe_key);
    }

    #[test]
    fn window_edges_inclusive_relative_to_raw_schedule() {
        // the raw schedule has no window; windowing only ever removes rows
        let e = ev();
        let starts = [dt(8, 0), dt(9, 0)];
        let raw = schedule_for(&e, &starts);
        let win = schedule_for_window(&e, &starts, dt(8, 0), dt(10, 0));
        assert!(win.len() <= raw.len());
        for w in &win {
            assert!(raw.iter().any(|r| r.dedupe_key == w.dedupe_key && r.fire_at == w.fire_at));
        }
    }

    // ---- snooze ladder (repeatable per dedupe key) ----

    #[test]
    fn snooze_ladder_full_sequence_with_clamp() {
        // first snooze 1 min, then 5, 10, 30, then clamp at 30 forever
        let seq: Vec<i64> = (0..7).map(next_snooze).collect();
        assert_eq!(seq, vec![1, 5, 10, 30, 30, 30, 30]);
    }

    #[test]
    fn snooze_matches_reference_ladder() {
        assert_eq!(SNOOZE_STEPS, [1, 5, 10, 30]); // MECHANICS.md value
        assert_eq!(next_snooze(4), 30);
        assert_eq!(next_snooze(usize::MAX), 30); // saturating, no panic
    }

    // ---- dedupe key stability (via schedule rows) ----

    #[test]
    fn dedupe_key_scopes_by_account_and_calendar() {
        let mut other = ev();
        other.account_id = "a2".into();
        other.calendar_id = "c2".into();
        let a = schedule_for(&ev(), &[dt(9, 0)]);
        let b = schedule_for(&other, &[dt(9, 0)]);
        assert_ne!(a[0].dedupe_key, b[0].dedupe_key);
        assert_ne!(a[0].dedupe_key, b[1].dedupe_key);
    }

    #[test]
    fn dedupe_key_encodes_instance_start() {
        let e = ev();
        let a = schedule_for(&e, &[dt(9, 0)]);
        let b = schedule_for(&e, &[dt(10, 0)]);
        // same reminder index, different instance → different key
        assert_ne!(a[1].dedupe_key, b[1].dedupe_key);
        // key carries the start timestamp so restarts dedupe correctly
        assert!(a[1].dedupe_key.contains(&dt(9, 0).timestamp().to_string()));
    }

    // ---- unified account-id shape (both shells mint through here) ----

    #[test]
    fn new_account_id_keeps_the_eframe_shape_and_stays_unique() {
        let a = new_account_id();
        // prefix + all-digit epoch-nanoseconds tail: the eframe shape
        let tail = a.trim_prefix("acc-");
        assert!(a.starts_with("acc-"), "{a}");
        assert!(!tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()), "{a}");
        // two calls differ; the sleep steps past the clock granularity so the
        // uniqueness pin never flakes on a coarse system clock
        std::thread::sleep(std::time::Duration::from_millis(2));
        assert_ne!(a, new_account_id());
        // the keyring key contract is unchanged for the new shape
        assert_eq!(keyring_token_key(&a), format!("account:{a}/oauth_tokens"));
    }
}
