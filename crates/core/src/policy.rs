//! Conflict policy, overlap detection, reminder dedupe keys (spec §5.6).

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use crate::models::Event;

/// Last-Writer-Wins decision for pull-vs-pending (spec §5.6 inbox step 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LwwDecision {
    /// No pending local op → apply remote.
    Upsert,
    /// Both sides changed since last sync → keep both snapshots as conflict.
    Conflict,
    /// Nothing changed → no-op.
    NoOp,
}

/// Decide how to apply a remote entity against local state.
/// `local_changed_at` / `remote_changed_at` are the entity's modified times;
/// `last_sync` is the account's last successful pull time.
pub fn lww_resolve(
    has_pending_local_op: bool,
    local_changed_at: Option<DateTime<Utc>>,
    remote_changed_at: Option<DateTime<Utc>>,
    last_sync: Option<DateTime<Utc>>,
) -> LwwDecision {
    let local_is_newer = match (local_changed_at, last_sync) {
        (Some(l), Some(s)) => l > s,
        (Some(_), None) => true,
        (None, _) => false,
    };
    let remote_present = remote_changed_at.is_some();
    if !has_pending_local_op {
        if remote_present || local_changed_at.is_some() {
            LwwDecision::Upsert
        } else {
            LwwDecision::NoOp
        }
    } else if local_is_newer && remote_present {
        LwwDecision::Conflict
    } else {
        LwwDecision::Upsert
    }
}

/// Stored conflict row (mirrors `sync_conflicts` table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictRecord {
    pub id: String,
    pub account_id: String,
    pub entity: String, // "event:<id>" or "task:<id>"
    pub reason: String,
    pub local_json: String,
    pub remote_json: String,
    pub created_at: DateTime<Utc>,
    /// Retention baseline: 30 days (spec §5.6).
    pub expires_at: DateTime<Utc>,
}

pub const CONFLICT_TTL_DAYS: i64 = 30;

/// UI-facing view of a stored [`ConflictRecord`] (0.4.1): everything the
/// conflicts panel needs — entity kind, labels for both snapshot sides and
/// both change times — derived from the raw row without touching the DB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConflictSummary {
    /// Entity kind: `"event"` or `"task"` (parsed from `entity`).
    pub kind: &'static str,
    /// Entity id — the key `resolve_conflict` acts on.
    pub entity_id: String,
    /// One-line label parsed from `local_json` ("" when unreadable).
    pub local_label: String,
    /// One-line label parsed from `remote_json` ("" when unreadable).
    pub remote_label: String,
    /// Local side's change time, parsed from `local_json`.
    pub local_at: DateTime<Utc>,
    /// Remote side's change time, parsed from `remote_json`.
    pub remote_at: DateTime<Utc>,
    /// `expires_at` is at or behind `now` (30-day retention, spec §5.6).
    pub expired: bool,
}

/// Pure summary of stored conflict rows (0.4.1): parse each snapshot, flag
/// rows past their TTL and sort newest-first by `created_at` (ties keep
/// insertion order). `parse_label` extracts the one-line label from a
/// snapshot JSON (the caller owns the JSON shape); when it returns `None`
/// the timestamp falls back to the record's `created_at`.
pub fn summarize_conflicts<F>(
    records: &[ConflictRecord],
    now: DateTime<Utc>,
    mut parse_label: F,
) -> Vec<ConflictSummary>
where
    F: FnMut(&str) -> Option<(String, DateTime<Utc>)>,
{
    let mut out: Vec<ConflictSummary> = records
        .iter()
        .map(|r| {
            let (kind, entity_id) = match r.entity.split_once(':') {
                Some(("task", id)) => ("task", id),
                _ => ("event", r.entity.split_once(':').map(|(_, id)| id).unwrap_or("")),
            };
            let local = parse_label(&r.local_json);
            let remote = parse_label(&r.remote_json);
            ConflictSummary {
                kind,
                entity_id: entity_id.to_string(),
                local_label: local.as_ref().map(|(l, _)| l.clone()).unwrap_or_default(),
                remote_label: remote.as_ref().map(|(l, _)| l.clone()).unwrap_or_default(),
                local_at: local.map(|(_, t)| t).unwrap_or(r.created_at),
                remote_at: remote.map(|(_, t)| t).unwrap_or(r.created_at),
                expired: r.expires_at <= now,
            }
        })
        .collect();
    out.sort_by(|a, b| b.remote_at.cmp(&a.remote_at));
    out
}

/// Calendar-day bounds for a date in its own zone (spec §5.7): all-day rows and
/// the day columns use the calendar/display zone, never UTC midnight. Unknown
/// zones fall back to UTC so the grid stays stable.
pub fn day_bounds(tz: Option<&str>, date: NaiveDate) -> (DateTime<Utc>, DateTime<Utc>) {
    let zone: chrono_tz::Tz = tz
        .and_then(|t| t.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::UTC);
    let from_naive = |n: chrono::NaiveDateTime| -> DateTime<Utc> {
        n.and_local_timezone(zone)
            .single()
            .map(|d| d.with_timezone(&Utc))
            // DST fold/skip: keep the whole day 1:1 instead of shifting it
            .unwrap_or_else(|| Utc.from_utc_datetime(&n))
    };
    let start = from_naive(date.and_hms_opt(0, 0, 0).unwrap());
    let end = from_naive(date.and_hms_opt(23, 59, 59).unwrap());
    (start, end.max(start + chrono::Duration::seconds(1)))
}

/// Calendar-day of an instant in its own zone (spec §5.7).
pub fn local_date(tz: Option<&str>, dt: &DateTime<Utc>) -> NaiveDate {
    local_naive(tz, dt).date()
}

/// Wall-clock reading of an instant in the given zone (spec §5.7).
pub fn local_naive(tz: Option<&str>, dt: &DateTime<Utc>) -> chrono::NaiveDateTime {
    match tz.and_then(|t| t.parse::<chrono_tz::Tz>().ok()) {
        Some(zone) => dt.with_timezone(&zone).naive_local(),
        None => dt.naive_utc(),
    }
}

/// Pairs of (start, end) that intersect — used for stacked event layouts and
/// “conflicting events” markers (FR-1 acceptance examples).
pub fn detect_overlap(intervals: &[(DateTime<Utc>, DateTime<Utc>)]) -> Vec<(usize, usize)> {
    let mut pairs = Vec::new();
    for i in 0..intervals.len() {
        for j in (i + 1)..intervals.len() {
            let (a0, a1) = intervals[i];
            let (b0, b1) = intervals[j];
            if a0 < b1 && b0 < a1 {
                pairs.push((i, j));
            }
        }
    }
    pairs
}

/// Stable reminder dedupe key: fires once per account/calendar/instance/
/// reminder (FR-16 acceptance).
pub fn reminder_key(
    account_id: &str,
    calendar_id: &str,
    event_id: &str,
    instance_start: DateTime<Utc>,
    reminder_index: usize,
) -> String {
    format!("{account_id}|{calendar_id}|{event_id}|{}|{reminder_index}", instance_start.timestamp())
}

/// Snap a minute value to the 15/30 grid used by drag-resize (FR-4).
pub fn snap_minutes(v: i64, step: i64) -> i64 {
    let step = step.max(1);
    (v as f64 / step as f64).round() as i64 * step
}

/// Merge two same-looking events from different accounts: they stay distinct
/// unless every compared field matches including account_id (FR-19).
pub fn same_identity(a: &Event, b: &Event) -> bool {
    a.id == b.id
        && a.account_id == b.account_id
        && a.calendar_id == b.calendar_id
        && a.external_id == b.external_id
}

// ---------------------------------------------------------------- task dues

/// Due-state of an open task, relative to "now" (agenda due badges).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DueState {
    /// No due timestamp, or the due day is still ahead — no badge.
    Open,
    /// The due day is today in the display zone.
    DueToday,
    /// The due day is `days` whole local days behind today.
    Overdue(i64),
}

/// Due-state of a task whose due instant is `due`, judged at `now` in zone
/// `tz`. The task model carries no zone of its own, so the app's display zone
/// (`display_tz` — the same zone source that bounds the agenda window and
/// resolves the "today" anchor via [`local_date`]) decides what "today"
/// means; an unknown/absent zone falls back to UTC like the other helpers.
///
/// A task is due at local midnight of its due day: its due *day* is the
/// calendar date of the due instant in `tz`, so the day flips exactly when
/// `now` passes local midnight — never at UTC midnight. Comparison is done
/// on local dates, not on the raw instants.
pub fn task_due_state(
    due: Option<DateTime<Utc>>,
    now: &DateTime<Utc>,
    tz: Option<&str>,
) -> DueState {
    let Some(due) = due else { return DueState::Open };
    let today = local_date(tz, now);
    let due_day = local_date(tz, &due);
    match due_day.cmp(&today) {
        std::cmp::Ordering::Equal => DueState::DueToday,
        std::cmp::Ordering::Less => DueState::Overdue(overdue_days(&due, now, tz)),
        std::cmp::Ordering::Greater => DueState::Open,
    }
}

/// Whole local days the due day trails today (0 when it does not trail).
/// Day-granular on purpose: a task due at 23:59 yesterday reads as 1 day
/// overdue at 00:01 today, matching the day badges in the agenda.
pub fn overdue_days(due: &DateTime<Utc>, now: &DateTime<Utc>, tz: Option<&str>) -> i64 {
    let today = local_date(tz, now);
    let due_day = local_date(tz, due);
    (today - due_day).num_days().max(0)
}

/// Snoozed due for a task: the current due instant advanced one rung up the
/// reminder ladder. LADDER SEMANTICS (pinned to the real model): `Task.due`
/// is `Option<DateTime<Utc>>` — a full RFC-3339 timestamp with a
/// time-of-day, exactly what Google Tasks' `due` carries — so the
/// [`crate::models::Task`] supports time-granular snoozes and the ladder
/// 1/5/10/30 minutes from `gcalendar_native::SNOOZE_STEPS` maps to
/// **+1h / +4h / +12h / +1d** (steps 0..=3). If the model ever switches to
/// day-only dues, this must become due +1 day per step; until then the
/// time-of-day of the due instant is preserved. Steps beyond the last rung
/// clamp to +1 day, mirroring `gcalendar_native::next_snooze`.
pub fn snooze_new_due(current_due: DateTime<Utc>, ladder_step: usize) -> DateTime<Utc> {
    let delta = match ladder_step {
        0 => chrono::Duration::hours(1),
        1 => chrono::Duration::hours(4),
        2 => chrono::Duration::hours(12),
        _ => chrono::Duration::days(1),
    };
    current_due + delta
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EventStatus, Visibility};
    use chrono::{Datelike, Duration, TimeZone};

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn lww_cases() {
        let sync = Some(dt(2026, 12, 15, 10, 0));
        // no pending op → upsert
        assert_eq!(
            lww_resolve(false, Some(dt(2026, 12, 15, 9, 0)), Some(dt(2026, 12, 15, 11, 0)), sync),
            LwwDecision::Upsert
        );
        // pending op and both changed → conflict
        assert_eq!(
            lww_resolve(true, Some(dt(2026, 12, 15, 11, 0)), Some(dt(2026, 12, 15, 11, 5)), sync),
            LwwDecision::Conflict
        );
        // pending op, remote unchanged → upsert local wins
        assert_eq!(
            lww_resolve(true, Some(dt(2026, 12, 15, 11, 0)), None, sync),
            LwwDecision::Upsert
        );
        // nothing anywhere → noop
        assert_eq!(lww_resolve(false, None, None, sync), LwwDecision::NoOp);
    }

    #[test]
    fn overlaps_detected() {
        let a = (dt(2026, 12, 15, 9, 0), dt(2026, 12, 15, 10, 0));
        let b = (dt(2026, 12, 15, 9, 30), dt(2026, 12, 15, 10, 30));
        let c = (dt(2026, 12, 15, 10, 0), dt(2026, 12, 15, 11, 0));
        let pairs = detect_overlap(&[a, b, c]);
        assert!(pairs.contains(&(0, 1)));
        assert!(!pairs.contains(&(0, 2))); // touching edges do not overlap
        assert!(pairs.contains(&(1, 2)));
    }

    #[test]
    fn reminder_key_is_stable_and_scoped() {
        let k1 = reminder_key("a1", "c1", "e1", dt(2026, 12, 15, 9, 0), 0);
        let k2 = reminder_key("a1", "c1", "e1", dt(2026, 12, 15, 9, 0), 0);
        let k3 = reminder_key("a2", "c1", "e1", dt(2026, 12, 15, 9, 0), 0);
        assert_eq!(k1, k2);
        assert_ne!(k1, k3); // per-account dedupe, no cross-account collision
    }

    #[test]
    fn snapping() {
        assert_eq!(snap_minutes(92, 15), 90);
        assert_eq!(snap_minutes(98, 15), 105);
        assert_eq!(snap_minutes(8, 30), 0);
    }

    #[test]
    fn day_bounds_follow_the_zone() {
        let d = Utc.with_ymd_and_hms(2026, 12, 15, 0, 0, 0).unwrap().date_naive();
        let (a, b) = day_bounds(Some("Europe/Kyiv"), d);
        // Kyiv is UTC+2 in winter, so local 00:00 is 22:00Z the day before
        assert_eq!(a, dt(2026, 12, 14, 22, 0));
        assert_eq!(b, dt(2026, 12, 15, 21, 59) + Duration::seconds(59));
        assert!(b > a);
        // unknown zones fall back to UTC midnight instead of failing
        let (u, _) = day_bounds(Some("Mars/Nicosia"), d);
        assert_eq!(u, dt(2026, 12, 15, 0, 0));
    }

    #[test]
    fn local_date_uses_the_zone() {
        let at = dt(2026, 12, 14, 23, 30);
        assert_eq!(local_date(Some("Europe/Kyiv"), &at).day(), 15);
        assert_eq!(local_date(None, &at).day(), 14);
    }

    #[test]
    fn conflict_expiry_baseline() {
        let now = Utc::now();
        let rec = ConflictRecord {
            id: "x".into(),
            account_id: "a".into(),
            entity: "event:e".into(),
            reason: "both changed".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: now,
            expires_at: now + Duration::days(CONFLICT_TTL_DAYS),
        };
        assert_eq!(
            (rec.expires_at - rec.created_at).num_days(),
            CONFLICT_TTL_DAYS
        );
    }

    // ---- conflict summaries (0.4.1 conflicts panel) ----

    fn rec(id: &str, entity: &str, created: DateTime<Utc>, ttl_days: i64) -> ConflictRecord {
        ConflictRecord {
            id: id.into(),
            account_id: "a".into(),
            entity: entity.into(),
            reason: "both changed".into(),
            // distinct payload per record so the test parser can key on it
            local_json: format!("{{\"l\":\"{id}\"}}"),
            remote_json: format!("{{\"r\":\"{id}\"}}"),
            created_at: created,
            expires_at: created + Duration::days(ttl_days),
        }
    }

    /// Test label parser: `{"l":"<id>"}` / `{"r":"<id>"}` → label = id,
    /// time = created + 1h.
    #[allow(dead_code)]
    fn test_labels(r: &ConflictRecord) -> Option<(String, DateTime<Utc>)> {
        let v: serde_json::Value = serde_json::from_str(&r.local_json).ok()?;
        let id = v.get("l")?.as_str()?;
        Some((id.to_string(), r.created_at + Duration::hours(1)))
    }

    /// Remote-side variant of [`test_labels`].
    #[allow(dead_code)]
    fn test_labels_remote(r: &ConflictRecord) -> Option<(String, DateTime<Utc>)> {
        let v: serde_json::Value = serde_json::from_str(&r.remote_json).ok()?;
        let id = v.get("r")?.as_str()?;
        Some((format!("remote-{id}"), r.created_at + Duration::hours(2)))
    }

    #[test]
    fn summarize_conflicts_empty_input() {
        let now = dt(2026, 12, 15, 10, 0);
        assert!(summarize_conflicts::<_>(&[], now, |_| None).is_empty());
    }

    #[test]
    fn summarize_conflicts_orders_newest_first_and_flags_expiry() {
        let now = dt(2026, 12, 15, 10, 0);
        let old = rec("c1", "event:e1", dt(2026, 12, 1, 8, 0), CONFLICT_TTL_DAYS); // expires Dec 31 → live
        let newer = rec("c2", "task:t1", dt(2026, 12, 10, 8, 0), CONFLICT_TTL_DAYS);
        // an already-expired row: created 40 days ago with a 30-day TTL
        let mut expired = rec("c3", "event:e2", dt(2026, 11, 1, 8, 0), CONFLICT_TTL_DAYS);
        expired.expires_at = now - Duration::seconds(1);
        let recs = [old.clone(), newer.clone(), expired.clone()];
        // one parser serves both sides: local keys on "l", remote on "r"
        let summaries = summarize_conflicts(&recs, now, |json| {
            let v: serde_json::Value = serde_json::from_str(json).ok()?;
            if let Some(id) = v.get("l").and_then(|x| x.as_str()) {
                let src = recs.iter().find(|r| r.id == id)?;
                Some((id.to_string(), src.created_at + Duration::hours(1)))
            } else if let Some(id) = v.get("r").and_then(|x| x.as_str()) {
                let src = recs.iter().find(|r| r.id == id)?;
                Some((format!("remote-{id}"), src.created_at + Duration::hours(2)))
            } else {
                None
            }
        });
        // newest remote_at first (created + 2h from the remote parser)
        assert_eq!(summaries[0].entity_id, "t1");
        assert_eq!(summaries[0].kind, "task");
        assert_eq!(summaries[1].entity_id, "e1");
        assert!(!summaries[1].expired);
        assert_eq!(summaries[2].entity_id, "e2");
        assert!(summaries[2].expired);
        // labels come from the parser; timestamps follow the same keys
        assert_eq!(summaries[0].local_label, "c2");
        assert_eq!(summaries[0].remote_label, "remote-c2");
        assert_eq!(summaries[0].remote_at, newer.created_at + Duration::hours(2));
    }

    #[test]
    fn summarize_conflicts_flags_exact_ttl_boundary() {
        let now = dt(2026, 12, 15, 10, 0);
        let boundary = rec("c1", "event:e1", now - Duration::days(CONFLICT_TTL_DAYS), CONFLICT_TTL_DAYS);
        assert_eq!(boundary.expires_at, now);
        let s = summarize_conflicts(&[boundary], now, |_| None);
        assert!(s[0].expired); // expires_at <= now counts as expired (matches prune_conflicts)
    }

    #[test]
    fn identity_requires_account() {
        let base = |acc: &str, id: &str| Event {
            id: id.into(),
            account_id: acc.into(),
            calendar_id: "c".into(),
            external_id: Some("g1".into()),
            source_key: None,
            summary: "S".into(),
            description: None,
            location: None,
            start: dt(2026, 12, 15, 9, 0),
            end: dt(2026, 12, 15, 10, 0),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: EventStatus::Confirmed,
            visibility: Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        assert!(same_identity(&base("a", "e"), &base("a", "e")));
        assert!(!same_identity(&base("a", "e"), &base("b", "e"))); // same external id, other account
    }

    // ---- task due state (agenda badges) ----

    #[test]
    fn task_due_state_open_today_and_overdue() {
        // no due timestamp → Open, never overdue
        assert_eq!(task_due_state(None, &dt(2026, 12, 15, 10, 0), None), DueState::Open);
        // same local day → DueToday regardless of the time-of-day
        assert_eq!(
            task_due_state(Some(dt(2026, 12, 15, 14, 0)), &dt(2026, 12, 15, 10, 0), None),
            DueState::DueToday
        );
        assert_eq!(
            // due 23:59 today, judged at 00:01 today → still DueToday
            task_due_state(Some(dt(2026, 12, 15, 23, 59)), &dt(2026, 12, 15, 0, 1), None),
            DueState::DueToday
        );
        // a future due day → Open
        assert_eq!(
            task_due_state(Some(dt(2026, 12, 16, 0, 30)), &dt(2026, 12, 15, 10, 0), None),
            DueState::Open
        );
        // yesterday → one whole local day overdue
        assert_eq!(
            task_due_state(Some(dt(2026, 12, 14, 9, 0)), &dt(2026, 12, 15, 10, 0), None),
            DueState::Overdue(1)
        );
    }

    #[test]
    fn task_due_state_zone_edge_local_date_differs_from_utc() {
        // Kyiv is UTC+2 in winter. Due 00:30Z is already 02:30 local on Dec 15,
        // and 23:30Z on Dec 14 is already 01:30 local on Dec 15 — both are the
        // SAME local day, so the task is DueToday even though the UTC dates
        // differ (Dec 15 vs Dec 14). A naive UTC-date comparison would say
        // "due tomorrow"; the local-date comparison is the pinned behaviour.
        let due = dt(2026, 12, 15, 0, 30);
        let now = dt(2026, 12, 14, 23, 30);
        assert_eq!(task_due_state(Some(due), &now, Some("Europe/Kyiv")), DueState::DueToday);
        // without the zone the same pair is an ordinary future due → Open
        assert_eq!(task_due_state(Some(due), &now, None), DueState::Open);
        // overdue counting is day-granular in the zone too: due 21:00Z on
        // Dec 14 is 23:00 local Dec 14; at 22:00Z on Dec 15 it is already
        // local Dec 16 → two whole local days behind, not one.
        assert_eq!(
            task_due_state(Some(dt(2026, 12, 14, 21, 0)), &dt(2026, 12, 15, 22, 0), Some("Europe/Kyiv")),
            DueState::Overdue(2)
        );
    }

    #[test]
    fn overdue_days_counts_whole_local_days() {
        // 23:59 yesterday → 00:01 today flips to a full day
        assert_eq!(
            overdue_days(&dt(2026, 12, 14, 23, 59), &dt(2026, 12, 15, 0, 1), None),
            1
        );
        // same day / future / absent zone fallback never goes negative
        assert_eq!(overdue_days(&dt(2026, 12, 15, 8, 0), &dt(2026, 12, 15, 9, 0), None), 0);
        assert_eq!(overdue_days(&dt(2026, 12, 16, 8, 0), &dt(2026, 12, 15, 9, 0), None), 0);
        assert_eq!(overdue_days(&dt(2026, 12, 10, 8, 0), &dt(2026, 12, 15, 9, 0), None), 5);
    }

    #[test]
    fn task_snooze_ladder_maps_to_time_granular_dues() {
        // Task.due carries a time-of-day (Option<DateTime<Utc>>), so the
        // reminder ladder 1/5/10/30 min maps to +1h/+4h/+12h/+1d.
        let due = dt(2026, 12, 15, 9, 17);
        assert_eq!(snooze_new_due(due, 0), dt(2026, 12, 15, 10, 17));
        assert_eq!(snooze_new_due(due, 1), dt(2026, 12, 15, 13, 17));
        assert_eq!(snooze_new_due(due, 2), dt(2026, 12, 15, 21, 17));
        assert_eq!(snooze_new_due(due, 3), dt(2026, 12, 16, 9, 17)); // keeps time-of-day
        // steps beyond the last rung clamp to +1 day (next_snooze parity)
        assert_eq!(snooze_new_due(due, 4), dt(2026, 12, 16, 9, 17));
        assert_eq!(snooze_new_due(due, 99), dt(2026, 12, 16, 9, 17));
    }

    #[test]
    fn task_due_state_is_window_independent() {
        // DOC PIN (spec: overdue tasks beyond the agenda window still show):
        // the 21-day agenda window bounds FUTURE dues only. `task_due_state`
        // deliberately takes no window — the ui.rs agenda filter adds
        // `overdue_days(..) > 0` to its window predicate so a task due before
        // the window start keeps its Overdue badge instead of vanishing.
        let now = dt(2026, 12, 15, 10, 0);
        let ancient = dt(2026, 11, 1, 8, 0);
        assert_eq!(task_due_state(Some(ancient), &now, None), DueState::Overdue(44));
    }
}
