//! Pure boot/wake catch-up scheduler for event reminders.
//!
//! The shell (Tauri or eframe) owns the wall clock, the monotonic clock, the
//! reminder rows and the persisted "fired" keys; this module decides — given
//! one tick's readings — which reminders to fire, which to discard and why.
//!
//! Pinned semantics (mirrored in `tests/scheduler_test.rs`):
//! * **Drift** — wall-elapsed minus monotonic-elapsed between the last tick
//!   and now. Strictly `> 45 s` means the machine slept (or the process
//!   restarted with a fresh monotonic epoch) → *catch-up* pass.
//!   `<= 45 s` means a *normal* tick. A backwards monotonic reading counts
//!   as 0 elapsed (a restart is exactly the case that must catch up).
//! * **Per-row filter order (both passes)** — `AlreadyFired` (dedupe key in
//!   `fired_keys`) → `MissedBeyondDrop` (due more than `drop_after_mins` in
//!   the past, strictly) → not-yet-due (in neither list) →
//!   `Stale` (catch-up pass only: due on a local day before the current one,
//!   i.e. `due_at < today_start_utc`).
//! * **Normal tick** — every due, unfired, in-window reminder fires at its
//!   own due time; multiple offsets of one event each fire (Google's
//!   live-operation behavior), no dedup. Input order is preserved.
//! * **Catch-up pass** — survivors of the same event are collapsed to ONE
//!   fire: the LARGEST `offset_mins` (longest lead) wins; equal offsets tie
//!   break to the lexicographically first `dedupe_key`; the rest are
//!   discarded `MultiOffsetDedup`. `to_fire` is ordered by event id
//!   (deterministic).

use chrono::{DateTime, NaiveDate, Utc};
use std::collections::{BTreeMap, HashSet};

/// Why a reminder row was not fired in this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscardReason {
    /// The dedupe key was already recorded as fired (restart-safe: no re-fire).
    AlreadyFired,
    /// Due more than `drop_after_mins` before `now_wall` — dropped, never
    /// dumped late.
    MissedBeyondDrop,
    /// Due on a local calendar day earlier than the current one (judged in
    /// the catch-up pass only).
    Stale,
    /// Another offset of the same event fired instead (catch-up dedup).
    MultiOffsetDedup,
}

/// A reminder row the shell has not fired yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReminderDue {
    pub event_id: String,
    /// Offset of the reminder before the event start, in minutes; larger
    /// values fire earlier.
    pub offset_mins: i64,
    /// Absolute due instant, UTC.
    pub due_at: DateTime<Utc>,
    /// Deterministic key the shell persists after firing (see
    /// [`dedupe_key_for`]).
    pub dedupe_key: String,
}

/// One tick's inputs; all clock readings belong to the same tick.
#[derive(Debug, Clone)]
pub struct CatchUpInput {
    /// Current wall clock, UTC.
    pub now_wall: DateTime<Utc>,
    /// Current monotonic seconds (process epoch).
    pub now_mono: f64,
    /// Wall clock of the last tick, UTC.
    pub last_tick_wall: DateTime<Utc>,
    /// Monotonic seconds of the last tick. A process restart yields a fresh
    /// monotonic epoch; treat that as "no monotonic elapsed".
    pub last_tick_mono: f64,
    /// Reminder rows the shell has not fired yet.
    pub due_reminders: Vec<ReminderDue>,
    /// Dedupe keys the shell persisted as fired (they survive restarts).
    pub fired_keys: HashSet<String>,
    /// Missed-by window: a reminder whose due instant is more than this many
    /// minutes in the past is dropped instead of being dumped late.
    pub drop_after_mins: u32,
    /// Start of the current LOCAL calendar day (local midnight), expressed in
    /// UTC. The shell resolves it from the account's zone; this module does
    /// no tz math. Must be `<= now_wall`.
    pub today_start_utc: DateTime<Utc>,
}

/// One tick's decision. Rows still not due appear in neither list.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchUpPlan {
    pub to_fire: Vec<ReminderDue>,
    /// One `(row, reason)` per discarded row.
    pub discarded: Vec<(ReminderDue, DiscardReason)>,
}

/// Wall-vs-monotonic drift above this many seconds means the machine slept.
/// Pinned: strictly greater is sleep, exactly 45.0 is a normal tick.
pub const SLEEP_DRIFT_SECS: f64 = 45.0;

/// Pinned dedupe-key format: `{event_id}|{offset_mins}|{day:%F}`.
pub fn dedupe_key_for(event_id: &str, offset_mins: i64, day: &NaiveDate) -> String {
    format!("{event_id}|{offset_mins}|{}", day.format("%F"))
}

/// True when wall time ran far ahead of monotonic time between the last tick
/// and now (machine sleep, or a fresh monotonic epoch after a restart).
pub fn sleep_detected(input: &CatchUpInput) -> bool {
    let wall_elapsed = (input.now_wall - input.last_tick_wall).num_seconds() as f64;
    let mono_elapsed = (input.now_mono - input.last_tick_mono).max(0.0);
    wall_elapsed.max(0.0) - mono_elapsed > SLEEP_DRIFT_SECS
}

/// Decide what to fire and what to discard this tick. See the module docs
/// for the pinned semantics.
pub fn plan_catch_up(input: CatchUpInput) -> CatchUpPlan {
    let catch_up = sleep_detected(&input);
    let drop_after = chrono::Duration::minutes(input.drop_after_mins as i64);

    let mut to_fire: Vec<ReminderDue> = Vec::new();
    let mut discarded: Vec<(ReminderDue, DiscardReason)> = Vec::new();
    let mut survivors: Vec<ReminderDue> = Vec::new();

    for row in &input.due_reminders {
        if input.fired_keys.contains(&row.dedupe_key) {
            discarded.push((row.clone(), DiscardReason::AlreadyFired));
            continue;
        }
        let age = input.now_wall.signed_duration_since(row.due_at);
        if age > drop_after {
            discarded.push((row.clone(), DiscardReason::MissedBeyondDrop));
            continue;
        }
        if age.num_seconds() < 0 {
            continue; // not due yet: in neither list
        }
        if catch_up && row.due_at < input.today_start_utc {
            discarded.push((row.clone(), DiscardReason::Stale));
            continue;
        }
        survivors.push(row.clone());
    }

    if catch_up {
        // Multi-offset dedup: at most ONE toast per event; the LARGEST
        // offset (longest lead) is the one shown.
        let mut groups: BTreeMap<String, Vec<ReminderDue>> = BTreeMap::new();
        for row in survivors {
            groups.entry(row.event_id.clone()).or_default().push(row);
        }
        for (_event_id, group) in groups {
            let max_offset = group
                .iter()
                .map(|r| r.offset_mins)
                .max()
                .expect("group is non-empty");
            let winner = group
                .iter()
                .filter(|r| r.offset_mins == max_offset)
                .min_by_key(|r| r.dedupe_key.as_str())
                .expect("at least one row at the max offset")
                .clone();
            to_fire.push(winner.clone());
            for other in &group {
                if other.dedupe_key != winner.dedupe_key {
                    discarded.push((other.clone(), DiscardReason::MultiOffsetDedup));
                }
            }
        }
    } else {
        // Normal tick: every due, unfired, in-window reminder fires at its
        // own due time — multiple offsets of one event each fire (no dedup),
        // input order preserved.
        to_fire = survivors;
    }

    CatchUpPlan { to_fire, discarded }
}
