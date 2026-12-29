//! Tests for the pure boot/wake catch-up scheduler (`crate::scheduler`).
//!
//! Every pinned semantic from the module docs is mirrored here: drift
//! boundaries (45 s inclusive), per-row filter order (fired → missed →
//! not-due → stale), normal-tick vs catch-up behavior, multi-offset dedup
//! (largest offset wins, tie-break to the first dedupe key), drop-window
//! edges, and the dedupe-key format.

use chrono::{DateTime, NaiveDate, Utc};
use gcalendar_native::scheduler::{
    dedupe_key_for, plan_catch_up, sleep_detected, CatchUpInput, DiscardReason, ReminderDue,
    SLEEP_DRIFT_SECS,
};
use std::collections::HashSet;

fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
        .and_utc()
}

fn row(event_id: &str, offset_mins: i64, due_at: DateTime<Utc>) -> ReminderDue {
    ReminderDue {
        event_id: event_id.into(),
        offset_mins,
        due_at,
        dedupe_key: format!("{event_id}|{offset_mins}"),
    }
}

/// A normal tick: 30 s wall/monotonic elapsed (drift 0), 10-min drop window,
/// today_start 60 min before now.
fn normal_input(now: DateTime<Utc>, rows: Vec<ReminderDue>) -> CatchUpInput {
    CatchUpInput {
        now_wall: now,
        now_mono: 100.0,
        last_tick_wall: now - chrono::Duration::seconds(30),
        last_tick_mono: 70.0,
        due_reminders: rows,
        fired_keys: HashSet::new(),
        drop_after_mins: 10,
        today_start_utc: now - chrono::Duration::minutes(60),
    }
}

/// A catch-up tick: 2 h of wall drift with an unchanged monotonic clock.
fn catchup_input(
    now: DateTime<Utc>,
    rows: Vec<ReminderDue>,
    today_start: DateTime<Utc>,
) -> CatchUpInput {
    CatchUpInput {
        now_wall: now,
        now_mono: 100.0,
        last_tick_wall: now - chrono::Duration::hours(2),
        last_tick_mono: 100.0,
        due_reminders: rows,
        fired_keys: HashSet::new(),
        drop_after_mins: 10,
        today_start_utc: today_start,
    }
}

// ── drift detection ──────────────────────────────────────────────────────────

#[test]
fn sleep_drift_const_is_pinned_45s() {
    assert_eq!(SLEEP_DRIFT_SECS, 45.0);
}

#[test]
fn sleep_detected_true_for_two_hour_drift() {
    let now = dt(2026, 12, 17, 12, 0);
    assert!(sleep_detected(&catchup_input(now, vec![], now - chrono::Duration::hours(1))));
}

#[test]
fn sleep_detected_false_for_normal_tick() {
    let now = dt(2026, 12, 17, 12, 0);
    assert!(!sleep_detected(&normal_input(now, vec![])));
}

#[test]
fn drift_exactly_45s_is_normal() {
    let now = dt(2026, 12, 17, 12, 0);
    let input = CatchUpInput {
        now_wall: now,
        now_mono: 100.0,
        last_tick_wall: now - chrono::Duration::seconds(45),
        last_tick_mono: 100.0, // 0 monotonic elapsed → drift 45
        due_reminders: vec![],
        fired_keys: HashSet::new(),
        drop_after_mins: 10,
        today_start_utc: now - chrono::Duration::minutes(60),
    };
    assert!(!sleep_detected(&input));
}

#[test]
fn drift_46s_is_sleep() {
    let now = dt(2026, 12, 17, 12, 0);
    let input = CatchUpInput {
        now_wall: now,
        now_mono: 100.0,
        last_tick_wall: now - chrono::Duration::seconds(46),
        last_tick_mono: 100.0,
        due_reminders: vec![],
        fired_keys: HashSet::new(),
        drop_after_mins: 10,
        today_start_utc: now - chrono::Duration::minutes(60),
    };
    assert!(sleep_detected(&input));
}

#[test]
fn backwards_monotonic_epoch_counts_as_sleep() {
    // A process restart yields a fresh (smaller) monotonic epoch; that is
    // exactly the catch-up case, never "negative drift".
    let now = dt(2026, 12, 17, 12, 0);
    let input = CatchUpInput {
        now_wall: now,
        now_mono: 10.0,
        last_tick_wall: now - chrono::Duration::seconds(60),
        last_tick_mono: 1000.0,
        due_reminders: vec![],
        fired_keys: HashSet::new(),
        drop_after_mins: 10,
        today_start_utc: now - chrono::Duration::minutes(60),
    };
    assert!(sleep_detected(&input));
}

// ── normal tick ──────────────────────────────────────────────────────────────

#[test]
fn normal_tick_fires_due_unfired() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 30, dt(2026, 12, 17, 11, 55));
    let plan = plan_catch_up(normal_input(now, vec![r.clone()]));
    assert_eq!(plan.to_fire, vec![r]);
    assert!(plan.discarded.is_empty());
}

#[test]
fn normal_tick_not_yet_due_is_in_neither_list() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 15, dt(2026, 12, 17, 12, 10));
    let plan = plan_catch_up(normal_input(now, vec![r]));
    assert!(plan.to_fire.is_empty());
    assert!(plan.discarded.is_empty());
}

#[test]
fn normal_tick_already_fired_is_discarded() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 30, dt(2026, 12, 17, 11, 55));
    let mut input = normal_input(now, vec![r.clone()]);
    input.fired_keys.insert(r.dedupe_key.clone());
    let plan = plan_catch_up(input);
    assert!(plan.to_fire.is_empty());
    assert_eq!(plan.discarded, vec![(r, DiscardReason::AlreadyFired)]);
}

#[test]
fn normal_tick_missed_beyond_drop_is_discarded() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 30, dt(2026, 12, 17, 11, 40)); // 20 min ago > 10
    let plan = plan_catch_up(normal_input(now, vec![r.clone()]));
    assert!(plan.to_fire.is_empty());
    assert_eq!(plan.discarded, vec![(r, DiscardReason::MissedBeyondDrop)]);
}

#[test]
fn normal_tick_drop_boundary_inclusive() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 30, dt(2026, 12, 17, 11, 50)); // exactly 10 min
    let plan = plan_catch_up(normal_input(now, vec![r.clone()]));
    assert_eq!(plan.to_fire, vec![r]);
    assert!(plan.discarded.is_empty());
}

#[test]
fn normal_tick_multi_offset_each_fires_in_input_order() {
    // Live operation: every offset fires at its own due time — no dedup.
    let now = dt(2026, 12, 17, 12, 0);
    let r_small = row("e1", 15, dt(2026, 12, 17, 11, 59));
    let r_large = row("e1", 30, dt(2026, 12, 17, 11, 58));
    let plan = plan_catch_up(normal_input(now, vec![r_small.clone(), r_large.clone()]));
    assert_eq!(plan.to_fire, vec![r_small, r_large]);
    assert!(plan.discarded.is_empty());
}

#[test]
fn normal_tick_late_but_in_window_fires_without_stale_check() {
    // A normal tick (app ran continuously) never applies the same-day rule:
    // a yesterday-23:50 reminder within the drop window still fires late.
    let now = dt(2026, 12, 17, 0, 5);
    let mut input = normal_input(now, vec![row("e1", 30, dt(2026, 12, 16, 23, 50))]);
    input.drop_after_mins = 30; // 15 min late, within a 30-min window
    input.today_start_utc = dt(2026, 12, 17, 0, 0); // local midnight
    let plan = plan_catch_up(input);
    assert_eq!(plan.to_fire.len(), 1);
    assert!(plan.discarded.is_empty());
}

// ── catch-up pass ────────────────────────────────────────────────────────────

#[test]
fn catchup_same_day_candidate_fires() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 30, dt(2026, 12, 17, 11, 55));
    let plan = plan_catch_up(catchup_input(now, vec![r.clone()], dt(2026, 12, 17, 0, 0)));
    assert_eq!(plan.to_fire, vec![r]);
    assert!(plan.discarded.is_empty());
}

#[test]
fn catchup_yesterday_is_stale_when_within_drop_window() {
    // With a wide drop window the row survives the missed check and is then
    // judged by the same-day rule (filter order: missed → stale).
    let now = dt(2026, 12, 17, 0, 10);
    let mut input = catchup_input(
        now,
        vec![row("e1", 30, dt(2026, 12, 16, 23, 50))],
        dt(2026, 12, 17, 0, 0),
    );
    input.drop_after_mins = 60;
    let r = input.due_reminders[0].clone();
    let plan = plan_catch_up(input);
    assert!(plan.to_fire.is_empty());
    assert_eq!(plan.discarded, vec![(r, DiscardReason::Stale)]);
}

#[test]
fn catchup_missed_beyond_drop_wins_over_stale() {
    // Filter order pinned: a row that is both yesterday AND past the drop
    // window is reported as MissedBeyondDrop, not Stale.
    let now = dt(2026, 12, 17, 0, 10);
    let r = row("e1", 30, dt(2026, 12, 16, 23, 50)); // 20 min late > 10
    let plan = plan_catch_up(catchup_input(now, vec![r.clone()], dt(2026, 12, 17, 0, 0)));
    assert!(plan.to_fire.is_empty());
    assert_eq!(plan.discarded, vec![(r, DiscardReason::MissedBeyondDrop)]);
}

#[test]
fn catchup_already_fired_is_discarded() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 30, dt(2026, 12, 17, 11, 55));
    let mut input = catchup_input(now, vec![r.clone()], dt(2026, 12, 17, 0, 0));
    input.fired_keys.insert(r.dedupe_key.clone());
    let plan = plan_catch_up(input);
    assert!(plan.to_fire.is_empty());
    assert_eq!(plan.discarded, vec![(r, DiscardReason::AlreadyFired)]);
}

#[test]
fn catchup_multi_offset_collapses_to_one() {
    let now = dt(2026, 12, 17, 12, 0);
    let r_10 = row("A", 10, dt(2026, 12, 17, 11, 58));
    let r_60 = row("A", 60, dt(2026, 12, 17, 11, 50)); // boundary: 10 min
    let r_30 = row("A", 30, dt(2026, 12, 17, 11, 55));
    let plan = plan_catch_up(catchup_input(
        now,
        vec![r_10.clone(), r_60.clone(), r_30.clone()],
        dt(2026, 12, 17, 0, 0),
    ));
    assert_eq!(plan.to_fire, vec![r_60]);
    let discarded: Vec<DiscardReason> = plan.discarded.iter().map(|d| d.1).collect();
    assert_eq!(discarded, vec![DiscardReason::MultiOffsetDedup; 2]);
}

#[test]
fn catchup_offset_tie_breaks_to_first_dedupe_key() {
    let now = dt(2026, 12, 17, 12, 0);
    let b = row("A", 15, dt(2026, 12, 17, 11, 55));
    let mut a = b.clone();
    a.dedupe_key = "A|15|alt".to_string();
    a.dedupe_key = "Z|15".to_string(); // "Z|15" sorts after "A|15"
    let plan = plan_catch_up(catchup_input(
        now,
        vec![a.clone(), b.clone()],
        dt(2026, 12, 17, 0, 0),
    ));
    assert_eq!(plan.to_fire, vec![b]);
    assert_eq!(plan.discarded, vec![(a, DiscardReason::MultiOffsetDedup)]);
}

#[test]
fn catchup_fired_max_offset_lets_smaller_offset_fire() {
    // Dedup only applies to survivors: if the largest offset already fired,
    // the smaller surviving offset is not deduped away.
    let now = dt(2026, 12, 17, 12, 0);
    let r_60 = row("A", 60, dt(2026, 12, 17, 11, 50));
    let r_10 = row("A", 10, dt(2026, 12, 17, 11, 58));
    let mut input =
        catchup_input(now, vec![r_60.clone(), r_10.clone()], dt(2026, 12, 17, 0, 0));
    input.fired_keys.insert(r_60.dedupe_key.clone());
    let plan = plan_catch_up(input);
    assert_eq!(plan.to_fire, vec![r_10]);
    assert_eq!(
        plan.discarded,
        vec![(r_60, DiscardReason::AlreadyFired)]
    );
}

#[test]
fn catchup_two_events_are_independent() {
    let now = dt(2026, 12, 17, 12, 0);
    let a_10 = row("A", 10, dt(2026, 12, 17, 11, 58));
    let a_60 = row("A", 60, dt(2026, 12, 17, 11, 50));
    let b_10 = row("B", 10, dt(2026, 12, 17, 11, 56));
    let plan = plan_catch_up(
        catchup_input(
            now,
            vec![a_10.clone(), a_60.clone(), b_10.clone()],
            dt(2026, 12, 17, 0, 0),
        ),
    );
    let fired_ids: Vec<&str> = plan.to_fire.iter().map(|r| r.event_id.as_str()).collect();
    assert_eq!(fired_ids, vec!["A", "B"]); // BTreeMap order by event id
    let deduped: Vec<&str> = plan
        .discarded
        .iter()
        .map(|(r, reason)| {
            assert_eq!(*reason, DiscardReason::MultiOffsetDedup);
            r.event_id.as_str()
        })
        .collect();
    assert_eq!(deduped, vec!["A"]);
}

#[test]
fn catchup_midnight_crossing_is_dropped() {
    // gcalendar's "same-day catch-up": due 23:50 Dec 16, now 00:10 Dec 17 —
    // different local day → never caught up, even inside a wide window.
    let now = dt(2026, 12, 17, 0, 10);
    let r = row("e_midnight", 10, dt(2026, 12, 16, 23, 50));
    let mut input = catchup_input(now, vec![r.clone()], dt(2026, 12, 17, 0, 0));
    input.drop_after_mins = 60;
    let plan = plan_catch_up(input);
    assert!(plan.to_fire.is_empty());
    assert_eq!(plan.discarded, vec![(r, DiscardReason::Stale)]);
}

#[test]
fn catchup_not_yet_due_is_in_neither_list() {
    let now = dt(2026, 12, 17, 12, 0);
    let r = row("e1", 15, dt(2026, 12, 17, 12, 30));
    let plan = plan_catch_up(catchup_input(now, vec![r], dt(2026, 12, 17, 0, 0)));
    assert!(plan.to_fire.is_empty());
    assert!(plan.discarded.is_empty());
}

// ── full scenario ────────────────────────────────────────────────────────────

#[test]
fn full_scenario_mixed_events_and_reasons() {
    // A × 3 offsets all due yesterday evening → all MissedBeyondDrop (the
    // missed check runs before dedup, so no dedup reasons appear).
    // B due today, unfired → fires. B2 same, already fired → AlreadyFired.
    // C not due yet → in neither list.
    let now = dt(2026, 12, 17, 12, 0);
    let a_10 = row("A", 10, dt(2026, 12, 16, 23, 0));
    let a_30 = row("A", 30, dt(2026, 12, 16, 22, 0));
    let a_60 = row("A", 60, dt(2026, 12, 16, 21, 0));
    let b = row("B", 10, dt(2026, 12, 17, 11, 55));
    let b_fired = row("B2", 10, dt(2026, 12, 17, 11, 55));
    let c = row("C", 15, dt(2026, 12, 17, 12, 30));
    let mut input = catchup_input(
        now,
        vec![
            a_10.clone(),
            a_30.clone(),
            a_60.clone(),
            b.clone(),
            b_fired.clone(),
            c.clone(),
        ],
        dt(2026, 12, 17, 0, 0),
    );
    input.fired_keys.insert(b_fired.dedupe_key.clone());

    let plan = plan_catch_up(input);

    assert_eq!(plan.to_fire, vec![b]);
    let by_key: std::collections::HashMap<&str, DiscardReason> = plan
        .discarded
        .iter()
        .map(|(r, reason)| (r.dedupe_key.as_str(), *reason))
        .collect();
    assert_eq!(by_key.get("A|10"), Some(&DiscardReason::MissedBeyondDrop));
    assert_eq!(by_key.get("A|30"), Some(&DiscardReason::MissedBeyondDrop));
    assert_eq!(by_key.get("A|60"), Some(&DiscardReason::MissedBeyondDrop));
    assert_eq!(by_key.get("B2|10"), Some(&DiscardReason::AlreadyFired));
    assert_eq!(by_key.len(), 4);
}

// ── dedupe keys ──────────────────────────────────────────────────────────────

#[test]
fn dedupe_key_format_is_pinned() {
    let day = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    assert_eq!(
        dedupe_key_for("eventX", 10, &day),
        "eventX|10|2026-12-15"
    );
}

#[test]
fn dedupe_key_handles_negative_offsets() {
    let day = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    assert_eq!(dedupe_key_for("e", -5, &day), "e|-5|2026-12-15");
}

#[test]
fn dedupe_key_changes_with_day() {
    let d1 = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    let d2 = NaiveDate::from_ymd_opt(2026, 12, 16).unwrap();
    assert_ne!(
        dedupe_key_for("e", 10, &d1),
        dedupe_key_for("e", 10, &d2)
    );
}
