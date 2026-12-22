//! 0.5.0 pure due-reminder scan: which reminder occurrences are due at
//! `now` and not already shown/snoozed.
//!
//! No I/O here — the shell owns the wall clock, the event rows and the
//! persisted "already shown" / snooze state. This module decides, for one
//! clock reading, which scheduled reminder rows fire now.
//!
//! Semantics (pinned by the tests below):
//! * **Exactly due** — a row due at `now` fires (`due_at <= now`).
//! * **Not yet** — a row due after `now` never fires.
//! * **Overdue** — a row due before `now` fires only while it is inside the
//!   overdue window (`OVERDUE_WINDOW_MINS`, a row older than the window is
//!   dropped and never dumped late).
//! * **Already shown** — a row whose dedupe key is in the shown set is
//!   skipped (restart-safe: no re-toast).
//! * **Snoozed** — a row whose snooze `until` is still after `now` is
//!   skipped; once the snooze has elapsed the row fires again.
//! * The scan is pure: an injected [`Clock`] supplies `now`, nothing is
//!   mutated, input order is preserved.

use chrono::{DateTime, Utc};

use crate::clock::Clock;

/// How far in the past an overdue reminder may still fire, in minutes. A
/// row older than this is dropped (never dumped late after a long offline
/// stretch or machine sleep).
pub const OVERDUE_WINDOW_MINS: i64 = 2;

/// One scheduled reminder occurrence fed into the scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReminder {
    /// Dedupe key (see [`crate::policy::reminder_key`] / the native
    /// scheduler's `dedupe_key_for`).
    pub dedupe_key: String,
    /// Absolute due instant, UTC.
    pub due_at: DateTime<Utc>,
}

/// Persisted per-key state the shell reads from the store: keys already
/// shown (fired) and snooze `until` instants still pending.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReminderState {
    /// Dedupe keys already shown — skipped forever for this occurrence.
    pub shown: Vec<String>,
    /// `(dedupe_key, until)` snooze rows. A key with `until > now` is
    /// skipped; once `now >= until` it fires again.
    pub snoozed: Vec<(String, DateTime<Utc>)>,
}

/// Inputs for one scan. All clock readings belong to the same tick.
#[derive(Debug, Clone)]
pub struct DueScanInput {
    /// Reminder rows the shell has scheduled (dedupe key + due instant).
    pub rows: Vec<DueReminder>,
    /// Persisted shown / snoozed state.
    pub state: ReminderState,
    /// Overdue window in minutes (rows older than this are dropped).
    pub overdue_window_mins: i64,
}

/// One tick's decision: rows that fire now, in input order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueScan {
    pub due: Vec<DueReminder>,
}

/// Why a row was not fired (useful for tests + callers' diagnostics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    /// Due after `now` — not due yet.
    NotYet,
    /// Due further in the past than the overdue window — dropped.
    Overdue,
    /// Already recorded as shown.
    AlreadyShown,
    /// A snooze row is still active (`until > now`).
    Snoozed,
}

/// A [`Clock`] pinned to one instant: lets a shell that already read the
/// wall clock (one tick = one reading) feed the pure scan without reading
/// the clock a second time.
#[derive(Debug, Clone, Copy)]
pub struct FixedInstant(pub DateTime<Utc>);

impl Clock for FixedInstant {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

/// Scan `input.rows` at the clock's `now`. Pure: no mutation, input order
/// preserved.
pub fn scan_due(clock: &dyn Clock, input: &DueScanInput) -> DueScan {
    let now = clock.now();
    let window = chrono::Duration::minutes(input.overdue_window_mins.max(0));
    let mut due = Vec::new();
    for row in &input.rows {
        match skip_reason(row, &input.state, now, window) {
            None => due.push(row.clone()),
            Some(_) => {}
        }
    }
    DueScan { due }
}

/// Scan with the pinned [`OVERDUE_WINDOW_MINS`] window.
pub fn scan_due_default(clock: &dyn Clock, rows: Vec<DueReminder>, state: &ReminderState) -> DueScan {
    scan_due(
        clock,
        &DueScanInput {
            rows,
            state: state.clone(),
            overdue_window_mins: OVERDUE_WINDOW_MINS,
        },
    )
}

/// Reason a row is skipped at `now`, or `None` when it fires.
pub fn skip_reason(
    row: &DueReminder,
    state: &ReminderState,
    now: DateTime<Utc>,
    overdue_window: chrono::Duration,
) -> Option<SkipReason> {
    if row.due_at > now {
        return Some(SkipReason::NotYet);
    }
    if now.signed_duration_since(row.due_at) > overdue_window {
        return Some(SkipReason::Overdue);
    }
    if state.shown.iter().any(|k| k == &row.dedupe_key) {
        return Some(SkipReason::AlreadyShown);
    }
    if state
        .snoozed
        .iter()
        .any(|(k, until)| k == &row.dedupe_key && *until > now)
    {
        return Some(SkipReason::Snoozed);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::FixedClock;
    use chrono::TimeZone;

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 22, h, m, 0).unwrap()
    }

    fn row(key: &str, due: DateTime<Utc>) -> DueReminder {
        DueReminder {
            dedupe_key: key.to_string(),
            due_at: due,
        }
    }

    #[test]
    fn exactly_due_fires() {
        let now = at(9, 45);
        let clock = FixedClock(now);
        let scan = scan_due_default(&clock, vec![row("k", now)], &ReminderState::default());
        assert_eq!(scan.due.len(), 1);
        assert_eq!(scan.due[0].dedupe_key, "k");
    }

    #[test]
    fn not_yet_does_not_fire() {
        let now = at(9, 45);
        let clock = FixedClock(now);
        let later = at(9, 46);
        let scan = scan_due_default(&clock, vec![row("k", later)], &ReminderState::default());
        assert!(scan.due.is_empty());
        assert_eq!(
            skip_reason(&row("k", later), &ReminderState::default(), now, chrono::Duration::minutes(2)),
            Some(SkipReason::NotYet)
        );
    }

    #[test]
    fn overdue_inside_window_fires() {
        let now = at(9, 45);
        let clock = FixedClock(now);
        // Due 2 minutes ago — exactly on the window edge still fires.
        let due = at(9, 43);
        let scan = scan_due_default(&clock, vec![row("k", due)], &ReminderState::default());
        assert_eq!(scan.due.len(), 1);
    }

    #[test]
    fn overdue_outside_window_is_dropped() {
        let now = at(9, 45);
        let clock = FixedClock(now);
        // Due 3 minutes ago — past the 2-minute window.
        let due = at(9, 42);
        let scan = scan_due_default(&clock, vec![row("k", due)], &ReminderState::default());
        assert!(scan.due.is_empty());
        assert_eq!(
            skip_reason(&row("k", due), &ReminderState::default(), now, chrono::Duration::minutes(2)),
            Some(SkipReason::Overdue)
        );
    }

    #[test]
    fn already_shown_is_skipped() {
        let now = at(9, 45);
        let clock = FixedClock(now);
        let state = ReminderState {
            shown: vec!["k".into()],
            snoozed: vec![],
        };
        let scan = scan_due_default(&clock, vec![row("k", now)], &state);
        assert!(scan.due.is_empty());
    }

    #[test]
    fn active_snooze_is_skipped_elapsed_snooze_fires() {
        let due = at(9, 45);
        let state = ReminderState {
            shown: vec![],
            snoozed: vec![("k".into(), at(9, 50))],
        };
        // 9:45 — snooze until 9:50 is still active.
        let clock = FixedClock(at(9, 45));
        assert!(scan_due_default(&clock, vec![row("k", due)], &state).due.is_empty());
        // 9:50 — snooze elapsed, the row fires again.
        let clock = FixedClock(at(9, 50));
        let scan = scan_due(&clock, &DueScanInput {
            rows: vec![row("k", due)],
            state,
            overdue_window_mins: 60,
        });
        assert_eq!(scan.due.len(), 1);
    }

    #[test]
    fn scan_is_pure_and_preserves_order() {
        let now = at(9, 45);
        let clock = FixedClock(now);
        let rows = vec![row("b", now), row("a", at(9, 44)), row("c", at(9, 46))];
        let state = ReminderState::default();
        let scan = scan_due_default(&clock, rows.clone(), &state);
        let keys: Vec<&str> = scan.due.iter().map(|r| r.dedupe_key.as_str()).collect();
        assert_eq!(keys, vec!["b", "a"]);
        // Inputs are untouched (pure).
        assert_eq!(rows.len(), 3);
        assert!(state.shown.is_empty());
    }

    #[test]
    fn clock_trait_is_injectable() {
        // The scan reads `now` through the Clock trait, never Utc::now():
        // a FixedClock ten hours away sees the same row as not due.
        struct Shifted(DateTime<Utc>);
        impl Clock for Shifted {
            fn now(&self) -> DateTime<Utc> {
                self.0
            }
        }
        let due = at(10, 0);
        let early = scan_due_default(&Shifted(at(9, 0)), vec![row("k", due)], &ReminderState::default());
        assert!(early.due.is_empty());
        let on_time = scan_due_default(&Shifted(at(10, 0)), vec![row("k", due)], &ReminderState::default());
        assert_eq!(on_time.due.len(), 1);
    }
}
