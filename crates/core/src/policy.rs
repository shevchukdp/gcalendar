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
}
