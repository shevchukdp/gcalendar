//! RFC 5545 recurrence expansion (spec §5.6 / FR-7).
//!
//! Display expansion happens locally; Google pushes use the raw RRULE string.
//! EXDATE removes occurrences, RDATE adds them. “This and following” splits
//! are expressed as new masters with `UNTIL` — see [`split_this_and_following`].

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use rrule::{RRule, RRuleSet, Tz, Unvalidated};

use crate::models::Event;

/// Highest number of occurrences the expander will materialise per query.
pub const OCCURRENCE_LIMIT: u16 = 1000;

/// Start times of occurrences whose interval intersects `[from, to]`.
/// All-day events expand on their local calendar dates (date-only semantics).
pub fn occurrence_starts(
    rrule_str: &str,
    first_start: NaiveDateTime,
    from: NaiveDateTime,
    to: NaiveDateTime,
) -> Vec<NaiveDateTime> {
    let Ok(rr) = rrule_str.trim().parse::<RRule<Unvalidated>>() else {
        return vec![first_start];
    };
    let dt_start = Tz::UTC.from_utc_datetime(&first_start);
    let Ok(validated) = rr.validate(dt_start) else {
        return vec![first_start];
    };
    // Bound generation with the query window. Without `after`/`before`,
    // `all(OCCURRENCE_LIMIT)` counts from DTSTART, so a series started more than
    // `OCCURRENCE_LIMIT` occurrences ago produced nothing for a recent window
    // (a long-running daily event vanished from the month grid). With the bounds
    // the iterator collects only hits inside `[from, to]` and stops at `to`.
    let set = RRuleSet::new(dt_start)
        .rrule(validated)
        .after(Tz::UTC.from_utc_datetime(&from))
        .before(Tz::UTC.from_utc_datetime(&to));
    let result = set.all(OCCURRENCE_LIMIT);
    let mut out: Vec<NaiveDateTime> = result.dates.iter().map(|dt| dt.naive_utc()).collect();
    // The window may start after the anchor's own time, so keep the anchor as a
    // safety net whenever the expansion comes back empty.
    if out.is_empty() && first_start >= from && first_start <= to {
        out.push(first_start);
    }
    out.sort();
    out
}

/// All occurrence start times for an event, with EXDATE/RDATE applied.
pub fn expand_occurrences(ev: &Event, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<DateTime<Utc>> {
    let fromn = from.naive_utc();
    let ton = to.naive_utc();
    let mut starts = match ev.rrule.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(rr) => occurrence_starts(rr, ev.start.naive_utc(), fromn, ton),
        None => {
            if ev.end.naive_utc() >= fromn && ev.start.naive_utc() <= ton {
                vec![ev.start.naive_utc()]
            } else {
                vec![]
            }
        }
    };
    for ex in &ev.exdates {
        if let Some(n) = parse_naive(ex) {
            starts.retain(|s| *s != n);
        }
    }
    for rd in &ev.rdates {
        if let Some(n) = parse_naive(rd)
            && n >= fromn
            && n <= ton
            && !starts.contains(&n)
        {
            starts.push(n);
        }
    }
    starts.sort();
    starts.into_iter().map(|n| Utc.from_utc_datetime(&n)).collect()
}

fn parse_naive(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim();
    // RFC 3339 with an explicit offset (`Z` or `±hh:mm`): apply the offset so
    // the stamp lands on the UTC instant it denotes. Google's `exDate`/`rDate`
    // carry RFC 3339 values; a `+02:00` offset must match the occurrence at
    // that same instant, not the local wall-clock time read as UTC.
    if let Ok(dt) = s.parse::<chrono::DateTime<chrono::FixedOffset>>() {
        return Some(dt.naive_utc());
    }
    if let Ok(dt) = s.parse::<chrono::DateTime<Utc>>() {
        return Some(dt.naive_utc());
    }
    let s = s.trim_end_matches(['Z', 'z']);
    chrono::NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S")
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f"))
        .or_else(|_| {
            chrono::NaiveDate::parse_from_str(s, "%Y%m%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap())
        })
        .or_else(|_| {
            chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap())
        })
        .ok()
}

/// Atomic “this and following” split (FR-7): the current occurrence keeps the
/// old series (as `this`), and a new master is created from `occurrence`
/// forward with the field edits applied. Returns (this-event, new-master,
/// boundary) — all three rows are written in one DB transaction group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitResult {
    pub this: Event,
    pub new_master: Event,
    /// UNTIL value (inclusive) closing the old series.
    pub old_until: String,
}

pub fn split_this_and_following(
    master: &Event,
    occurrence: DateTime<Utc>,
    edits: Event,
) -> SplitResult {
    let until = occurrence.format("%Y%m%dT%H%M%SZ").to_string();
    let old_until = format!(";UNTIL={until}");

    let mut this = master.clone();
    this.id = format!("{}-this", master.id);
    this.rrule = None; // single occurrence
    this.start = occurrence;
    let dur = master.end.signed_duration_since(master.start).num_minutes().max(0);
    this.end = occurrence + chrono::Duration::minutes(dur);
    this.original_start_time = Some(occurrence.format("%Y%m%dT%H%M%SZ").to_string());
    this.recurring_event_id = Some(master.id.clone());
    // Split rows are new local entities; the old master keeps the Google identity.
    this.external_id = None;
    this.source_key = None;
    this.etag = None;

    let mut new_master = edits.clone();
    new_master.id = format!("{}-next", master.id);
    new_master.recurring_event_id = None;
    new_master.original_start_time = None;
    new_master.external_id = None;
    new_master.source_key = None;
    new_master.etag = None;
    new_master.start = occurrence;
    new_master.end = occurrence + chrono::Duration::minutes(dur);
    // An edit without an explicit RRULE keeps the series' recurrence.
    if new_master.rrule.is_none() {
        new_master.rrule = master.rrule.clone();
    }
    if let Some(rr) = new_master.rrule.as_mut() {
        // Drop any previous UNTIL (case-insensitively) and every empty segment,
        // so a sloppy source rule such as `FREQ=DAILY;` cannot produce a doubled
        // `;;` separator once the closing UNTIL is appended.
        let without = rr
            .trim()
            .split(';')
            .map(str::trim)
            .filter(|p| !p.is_empty() && !p.to_ascii_uppercase().starts_with("UNTIL"))
            .collect::<Vec<_>>()
            .join(";");
        *rr = format!("{without}{old_until}");
    }

    SplitResult { this, new_master, old_until: until }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EventStatus, ReminderMethod, Reminder, ReminderUnit, Visibility};
    use chrono::{Datelike, TimeZone};

    fn dt(mi: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(mi, 0).unwrap()
    }

    fn master() -> Event {
        Event {
            id: "m1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Weekly".into(),
            description: None,
            location: None,
            start: dt(1_734_254_400), // 2024-12-15T04:00Z
            end: dt(1_734_255_300),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("FREQ=WEEKLY;BYDAY=SU".into()),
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
        }
    }

    #[test]
    fn weekly_expansion_between_bounds() {
        let from = Utc.with_ymd_and_hms(2026, 12, 13, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap();
        let m = Event { start: from + chrono::Duration::hours(9), ..master() };
        let starts = expand_occurrences(&m, from, to);
        assert_eq!(starts.len(), 3); // 13, 20, 27 Dec 2026 (Sundays)
        assert_eq!(starts[0].day(), 13);
        assert_eq!(starts[2].day(), 27);
    }

    #[test]
    fn exdate_removes_and_rdate_adds() {
        let from = Utc.with_ymd_and_hms(2026, 12, 13, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
        let m = Event {
            start: from + chrono::Duration::hours(9),
            exdates: vec!["20261220T090000Z".into()],
            rdates: vec!["20261222T090000Z".into()],
            ..master()
        };
        let starts = expand_occurrences(&m, from, to);
        let days: Vec<u32> = starts.iter().map(|d| d.day()).collect();
        assert_eq!(days, vec![13, 22, 27]);
    }

    #[test]
    fn non_recurring_single_occurrence() {
        let m = Event { rrule: None, ..master() };
        let starts = expand_occurrences(&m, m.start, m.end);
        assert_eq!(starts, vec![m.start]);
    }

    #[test]
    fn split_this_and_following_is_atomic_and_closed() {
        let occ = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        let edits = Event { summary: "Edited".into(), ..master() };
        let r = split_this_and_following(&master(), occ, edits);
        assert_eq!(r.this.rrule, None);
        assert_eq!(r.this.recurring_event_id.as_deref(), Some("m1"));
        assert_eq!(r.this.original_start_time.as_deref(), Some("20261220T090000Z"));
        let nm = &r.new_master;
        assert_eq!(nm.summary, "Edited");
        assert!(nm.rrule.as_ref().unwrap().contains("UNTIL=20261220T090000Z"));
        assert!(nm.rrule.as_ref().unwrap().contains("FREQ=WEEKLY"));
    }

    #[test]
    fn invalid_rrule_falls_back_to_first() {
        let from = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
        let starts = occurrence_starts("NOT-A-RULE", from.naive_utc(), from.naive_utc(), to.naive_utc());
        assert_eq!(starts, vec![from.naive_utc()]);
    }

    #[test]
    fn daily_rule_with_count() {
        let from = Utc.with_ymd_and_hms(2026, 12, 15, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 31, 23, 59, 0).unwrap();
        let m = Event {
            start: from + chrono::Duration::hours(8),
            end: from + chrono::Duration::hours(9),
            rrule: Some("FREQ=DAILY;COUNT=5".into()),
            reminders: vec![Reminder {
                method: ReminderMethod::Popup,
                amount: 5,
                unit: ReminderUnit::Minute,
            }],
            ..master()
        };
        let starts = expand_occurrences(&m, from, to);
        assert_eq!(starts.len(), 5);
        assert_eq!(m.reminders[0].minutes_before(), 5);
    }
}
