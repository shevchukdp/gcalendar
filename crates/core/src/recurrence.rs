//! RFC 5545 recurrence expansion (spec §5.6 / FR-7).
//!
//! Display expansion happens locally; Google pushes use the raw RRULE string.
//! EXDATE removes occurrences, RDATE adds them. “This and following” splits
//! are expressed as new masters with `UNTIL` — see [`split_this_and_following`].

use chrono::{DateTime, Months, NaiveDateTime, TimeZone, Utc};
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
    // An all-day series' UNTIL is an RFC 5545 DATE token (`UNTIL=20260414`,
    // see `close_rrule_until_with`). The `rrule` crate reads a bare DATE as
    // `Tz::Local` and rejects it against the UTC DTSTART — so a cut all-day
    // series returned only `first_start` (and nothing at all for later
    // months). Expand the rule with the DATE UNTIL stripped and apply the
    // date bound ourselves: keep occurrences on or before that calendar date.
    let (rule_src, date_until) = match strip_date_until(rrule_str.trim()) {
        Some((stripped, until)) => (stripped, Some(until)),
        None => (rrule_str.trim().to_string(), None),
    };
    let Ok(rr) = rule_src.parse::<RRule<Unvalidated>>() else {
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
    // The effective end is the earlier of the query window and a DATE UNTIL.
    let effective_to = match date_until {
        Some(d) => {
            let cut_end = d
                .and_hms_opt(23, 59, 59)
                .unwrap_or_else(|| d.and_hms_opt(0, 0, 0).unwrap_or(to));
            to.min(cut_end)
        }
        None => to,
    };
    let set = RRuleSet::new(dt_start)
        .rrule(validated)
        .after(Tz::UTC.from_utc_datetime(&from))
        .before(Tz::UTC.from_utc_datetime(&effective_to));
    let result = set.all(OCCURRENCE_LIMIT);
    let mut out: Vec<NaiveDateTime> = result.dates.iter().map(|dt| dt.naive_utc()).collect();
    if let Some(d) = date_until {
        out.retain(|s| s.date() <= d);
    }
    // The window may start after the anchor's own time, so keep the anchor as a
    // safety net whenever the expansion comes back empty.
    if out.is_empty()
        && first_start >= from
        && first_start <= to
        // A cut series must stay cut even at its anchor: a DATE UNTIL earlier
        // than the anchor (end-at-first-occurrence) keeps the anchor out.
        && date_until.map_or(true, |d| first_start.date() <= d)
    {
        out.push(first_start);
    }
    out.sort();
    out
}

/// If `rrule` ends with a bare RFC 5545 DATE `UNTIL=YYYYMMDD` token (the
/// shape written for all-day series), return the rule with that token removed
/// plus the date itself. Returns `None` for DATE-TIME `UNTIL`s (timed series)
/// and for rules without `UNTIL` — those go through the rrule engine as-is.
fn strip_date_until(rrule: &str) -> Option<(String, chrono::NaiveDate)> {
    let mut parts: Vec<&str> = Vec::new();
    let mut date = None;
    for p in rrule.split(';') {
        let t = p.trim();
        if t.is_empty() {
            continue;
        }
        let up = t.to_ascii_uppercase();
        if let Some(val) = up.strip_prefix("UNTIL=") {
            // A DATE token is exactly 8 digits; anything with `T` (or other
            // length) is a DATE-TIME and stays with the rrule engine.
            if val.len() == 8
                && val.bytes().all(|b| b.is_ascii_digit())
                && let Ok(d) = chrono::NaiveDate::parse_from_str(val, "%Y%m%d")
            {
                date = Some(d);
                continue;
            }
        }
        parts.push(t);
    }
    date.map(|d| (parts.join(";"), d))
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
        *rr = close_rrule_until(rr, occurrence);
    }

    SplitResult { this, new_master, old_until: until }
}

/// RFC 5545 §3.3.10/§3.8.5.1: an all-day series' `UNTIL`/`EXDATE` values are
/// DATE values (`YYYYMMDD`), never DATE-TIME; their occurrence starts sit at
/// 00:00 UTC.
fn is_all_day_series(ev: &Event) -> bool {
    ev.all_day
}

/// Close an RRULE at (inclusive) `until` with the same rule shape
/// [`split_this_and_following`] writes: drop any previous `UNTIL`
/// (case-insensitively) and every empty segment, so a sloppy source rule such
/// as `FREQ=DAILY;` cannot produce a doubled `;;` separator once the closing
/// `UNTIL` is appended.
pub fn close_rrule_until(rrule: &str, until: DateTime<Utc>) -> String {
    close_rrule_until_with(rrule, until, true)
}

/// Shared UNTIL-close writer. `timed = true` writes a UTC DATE-TIME
/// (`YYYYMMDDTHHMMSSZ`); `timed = false` (all-day, RFC 5545 DATE value)
/// writes the DATE of `until − 1 day` (`YYYYMMDD`) — a DATE `UNTIL` is
/// inclusive of that whole date, so [`end_series_at`] passes the cut date and
/// the writer steps back one day. See [`close_rrule_until`].
fn close_rrule_until_with(rrule: &str, until: DateTime<Utc>, timed: bool) -> String {
    let stamp = if timed {
        until.format("%Y%m%dT%H%M%SZ").to_string()
    } else {
        until
            .date_naive()
            .pred_opt()
            .map(|d| d.format("%Y%m%d").to_string())
            .unwrap_or_else(|| until.format("%Y%m%d").to_string())
    };
    let without = rrule
        .trim()
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty() && !p.to_ascii_uppercase().starts_with("UNTIL"))
        .collect::<Vec<_>>()
        .join(";");
    format!("{without};UNTIL={stamp}")
}

/// “Skip this occurrence” (FR-7b): exclude `occurrence` from the series by
/// appending its start instant to the event's EXDATE list (RFC 5545 §3.8.5.3,
/// the same list [`expand_occurrences`] honours). Idempotent — an instant
/// already excluded (in any of the accepted `exdates` formats) leaves the
/// list untouched and returns `false`.
///
/// All-day events (RFC 5545 §3.3.10) write a DATE token (`YYYYMMDD`); timed
/// events write a UTC DATE-TIME token (`YYYYMMDDTHHMMSSZ`).
pub fn skip_occurrence(ev: &mut Event, occurrence: DateTime<Utc>) -> bool {
    let inst = occurrence.naive_utc();
    if ev.exdates.iter().any(|s| parse_naive(s) == Some(inst)) {
        return false;
    }
    let token = if is_all_day_series(ev) {
        occurrence.format("%Y%m%d").to_string()
    } else {
        occurrence.format("%Y%m%dT%H%M%SZ").to_string()
    };
    ev.exdates.push(token);
    true
}

/// “End this and following” (FR-7b): the cut is **exclusive** — close the
/// series strictly before `occurrence`, so every occurrence from it onward
/// (the opened one included) is gone and only the earlier ones remain.
/// Timed events: `UNTIL = occurrence − 1s` (the last instant before the cut
/// start, so the cut occurrence never matches the rule). All-day events:
/// `UNTIL = (cut date − 1 day)` as a DATE token. Applied to the master in
/// place.
pub fn end_series_at(ev: &mut Event, occurrence: DateTime<Utc>) {
    let timed = !is_all_day_series(ev);
    let until = if timed {
        occurrence - chrono::Duration::seconds(1)
    } else {
        occurrence
    };
    if let Some(rr) = ev.rrule.as_mut() {
        *rr = close_rrule_until_with(rr, until, timed);
    }
}

/// 0.10.0 Duplicate: the start shift for the copy of an event. One unit of
/// the event's recurrence: `FREQ=WEEKLY` → +7 days, `FREQ=MONTHLY` → +1
/// month (the day is clamped to the target month's last day — Jan 31 →
/// Feb 28/29 via chrono's clamping `Months` arithmetic), `FREQ=DAILY` → +1 day,
/// `FREQ=YEARLY` → +1 year. Non-recurring or unparseable rules: +1 day.
pub fn duplicate_shift(start: DateTime<Utc>, rrule: Option<&str>) -> DateTime<Utc> {
    let freq = rrule
        .filter(|s| !s.trim().is_empty())
        .map(parse_rrule)
        .and_then(|parts| parts.freq);
    match freq {
        Some(RecurrenceFreq::Daily) | None => start + chrono::Duration::days(1),
        Some(RecurrenceFreq::Weekly) => start + chrono::Duration::days(7),
        Some(RecurrenceFreq::Monthly) => (start.naive_utc() + Months::new(1)).and_utc(),
        Some(RecurrenceFreq::Yearly) => (start.naive_utc() + Months::new(12)).and_utc(),
    }
}

/// 0.10.0 Duplicate: build the independent copy of `ev` under the fresh
/// local `new_id`. Every field is copied (location, description, color,
/// calendar, reminders, RRULE/EXDATE/RDATE); the title gains `title_suffix`
/// (the localized "(copy)" marker, a leading space added here unless the
/// original title is empty), `start` moves to [`duplicate_shift`] and the
/// original duration is preserved. Identity fields reset so the copy is a
/// brand-new local event (no Google id / etag / series linkage) — it is
/// persisted and queued for insert exactly like a Quick-Add event, and
/// `ev` stays untouched.
pub fn duplicate_event(ev: &Event, new_id: &str, title_suffix: &str) -> Event {
    let start = duplicate_shift(ev.start, ev.rrule.as_deref());
    let dur = ev.end.signed_duration_since(ev.start).num_minutes().max(0);
    let summary = if ev.summary.trim().is_empty() {
        title_suffix.to_string()
    } else {
        format!("{} {}", ev.summary, title_suffix)
    };
    Event {
        id: new_id.to_string(),
        external_id: None,
        source_key: None,
        summary,
        start,
        end: start + chrono::Duration::minutes(dur),
        rrule: ev.rrule.clone(),
        exdates: ev.exdates.clone(),
        rdates: ev.rdates.clone(),
        recurring_event_id: None,
        original_start_time: None,
        etag: None,
        deleted_at: None,
        ..ev.clone()
    }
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

    /// Weekly series on 13/20/27 Dec 2026 (09:00 UTC each).
    fn weekly_dec() -> (Event, DateTime<Utc>, DateTime<Utc>) {
        let from = Utc.with_ymd_and_hms(2026, 12, 13, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
        let m = Event {
            start: from + chrono::Duration::hours(9),
            end: from + chrono::Duration::hours(10),
            ..master()
        };
        (m, from, to)
    }

    #[test]
    fn skip_occurrence_removes_exactly_that_occurrence() {
        let (mut m, from, to) = weekly_dec();
        let before: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.day()).collect();
        assert_eq!(before, vec![13, 20, 27]);
        // Skip the 20th: only that occurrence disappears, the rest is kept.
        let occ = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        assert!(skip_occurrence(&mut m, occ));
        assert_eq!(m.exdates, vec!["20261220T090000Z".to_string()]);
        let after: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.day()).collect();
        assert_eq!(after, vec![13, 27]);
        // Other series fields are untouched by the EXDATE append.
        assert_eq!(m.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
    }

    #[test]
    fn skip_occurrence_is_idempotent() {
        let (mut m, from, _) = weekly_dec();
        let occ = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        assert!(skip_occurrence(&mut m, occ));
        // Same instant again — a duplicate is a no-op (no second EXDATE).
        assert!(!skip_occurrence(&mut m, occ));
        assert_eq!(m.exdates.len(), 1);
        // …and a differently-formatted spelling of the same instant is
        // recognised as the same exclusion, not a new one.
        let mut spelled = m.clone();
        spelled.exdates[0] = "2026-12-20T09:00:00Z".to_string();
        assert!(!skip_occurrence(&mut spelled, occ));
        assert_eq!(spelled.exdates.len(), 1);
        let days: Vec<u32> = expand_occurrences(&m, from, Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap()).iter().map(|d| d.day()).collect();
        assert_eq!(days, vec![13, 27]);
    }

    #[test]
    fn end_series_at_is_exclusive_and_drops_the_cut_and_after() {
        let (mut m, from, to) = weekly_dec();
        assert_eq!(expand_occurrences(&m, from, to).len(), 3);
        // End "this and following" at the 20th: the cut is exclusive — the
        // 20th AND the 27th are gone, only the 13th stays.
        let cut = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        end_series_at(&mut m, cut);
        assert_eq!(m.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU;UNTIL=20261220T085959Z"));
        let days: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.day()).collect();
        assert_eq!(days, vec![13]);
        // Closing earlier still keeps everything before; the previous UNTIL
        // is replaced, never doubled.
        let earlier = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        end_series_at(&mut m, earlier);
        assert_eq!(m.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU;UNTIL=20261220T085959Z"));
        let days: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.day()).collect();
        assert_eq!(days, vec![13], "second cut at the same instant is stable");
    }

    /// All-day MONTHLY series on the 15th (00:00 UTC starts, `all_day`).
    fn all_day_monthly() -> (Event, DateTime<Utc>, DateTime<Utc>) {
        let from = Utc.with_ymd_and_hms(2025, 12, 1, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 6, 30, 0, 0, 0).unwrap();
        let m = Event {
            start: Utc.with_ymd_and_hms(2026, 1, 15, 0, 0, 0).unwrap(),
            end: Utc.with_ymd_and_hms(2026, 1, 16, 0, 0, 0).unwrap(),
            all_day: true,
            rrule: Some("FREQ=MONTHLY;BYMONTHDAY=15".into()),
            ..master()
        };
        (m, from, to)
    }

    #[test]
    fn all_day_skip_writes_a_date_exdate_token() {
        let (mut m, from, to) = all_day_monthly();
        let before: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.day()).collect();
        assert_eq!(before, vec![15, 15, 15, 15, 15, 15]);
        // Skip March 15 (all-day): EXDATE is a DATE token, not a DATE-TIME.
        let occ = Utc.with_ymd_and_hms(2026, 3, 15, 0, 0, 0).unwrap();
        assert!(skip_occurrence(&mut m, occ));
        assert_eq!(m.exdates, vec!["20260315".to_string()]);
        assert!(!m.exdates[0].contains('T'), "all-day EXDATE must be a DATE token");
        let months: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.month()).collect();
        assert_eq!(months, vec![1, 2, 4, 5, 6]);
        assert!(expand_occurrences(&m, from, to).iter().all(|d| d.day() == 15));
        // Idempotent on the same instant (DATE spelling recognised).
        assert!(!skip_occurrence(&mut m, occ));
    }

    #[test]
    fn all_day_end_series_writes_a_date_until_token_and_cuts_exclusively() {
        let (mut m, from, to) = all_day_monthly();
        assert_eq!(expand_occurrences(&m, from, to).len(), 6);
        // End "this and following" at the April 15 occurrence: the cut is
        // exclusive, so the series closes on April 14 — an RFC 5545 DATE
        // token (`UNTIL=20260414`), never a DATE-TIME. April 15 and everything
        // after it is gone.
        let cut = Utc.with_ymd_and_hms(2026, 4, 15, 0, 0, 0).unwrap();
        end_series_at(&mut m, cut);
        let rule = m.rrule.clone().unwrap();
        assert!(rule.ends_with(";UNTIL=20260414"), "all-day UNTIL must be a DATE token: {rule}");
        assert!(rule.starts_with("FREQ=MONTHLY;BYMONTHDAY=15"), "{rule}");
        assert!(!rule.contains("T00"), "DATE UNTIL must not carry a time: {rule}");
    }

    #[test]
    fn all_day_date_until_still_expands_occurrences_before_the_cut() {
        let (mut m, _, _) = all_day_monthly();
        let cut = Utc.with_ymd_and_hms(2026, 4, 15, 0, 0, 0).unwrap();
        end_series_at(&mut m, cut);
        assert!(m.rrule.as_deref().unwrap().ends_with(";UNTIL=20260414"));
        // February–March window: Feb 15 and Mar 15 survive the April cut.
        let from = Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 3, 31, 23, 59, 59).unwrap();
        let got: Vec<u32> = expand_occurrences(&m, from, to).iter().map(|d| d.day()).collect();
        assert_eq!(got, vec![15, 15], "Feb 15 and Mar 15 must expand under a DATE UNTIL");
        // March alone (the reviewer's repro window).
        let mar_from = Utc.with_ymd_and_hms(2026, 3, 1, 0, 0, 0).unwrap();
        let mar_to = Utc.with_ymd_and_hms(2026, 3, 31, 23, 59, 59).unwrap();
        let mar = expand_occurrences(&m, mar_from, mar_to);
        assert_eq!(mar.len(), 1);
        assert_eq!(mar[0], Utc.with_ymd_and_hms(2026, 3, 15, 0, 0, 0).unwrap());
        // April window: the cut occurrence (Apr 15) and anything later is gone.
        let apr_from = Utc.with_ymd_and_hms(2026, 4, 1, 0, 0, 0).unwrap();
        let apr_to = Utc.with_ymd_and_hms(2026, 4, 30, 23, 59, 59).unwrap();
        assert!(expand_occurrences(&m, apr_from, apr_to).is_empty(), "April cut must be exclusive");
        // And nothing after April either.
        let may_from = Utc.with_ymd_and_hms(2026, 5, 1, 0, 0, 0).unwrap();
        let may_to = Utc.with_ymd_and_hms(2026, 12, 31, 23, 59, 59).unwrap();
        assert!(expand_occurrences(&m, may_from, may_to).is_empty());
    }

    #[test]
    fn all_day_end_at_first_occurrence_hides_the_anchor() {
        // Ending the series at its FIRST occurrence writes UNTIL = anchor-1d;
        // the anchor window must come back empty (the empty-result safety net
        // does not resurrect an anchor the cut already excluded).
        let (mut m, _, _) = all_day_monthly();
        let first = m.start;
        end_series_at(&mut m, first);
        assert!(m.rrule.as_deref().unwrap().ends_with(";UNTIL=20260114"));
        let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 3, 31, 23, 59, 59).unwrap();
        assert!(
            expand_occurrences(&m, from, to).is_empty(),
            "a series ended at its first occurrence must expand to nothing"
        );
    }

    #[test]
    fn close_rrule_until_all_day_steps_back_one_day() {
        let cut = Utc.with_ymd_and_hms(2026, 4, 15, 0, 0, 0).unwrap();
        let rule = "FREQ=MONTHLY;BYMONTHDAY=15;UNTIL=20261231";
        assert_eq!(
            close_rrule_until_with(rule, cut, false),
            "FREQ=MONTHLY;BYMONTHDAY=15;UNTIL=20260414"
        );
        // Year boundary: cut on Jan 1 → last matching date Dec 31 of prev year.
        let jan1 = Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap();
        assert_eq!(close_rrule_until_with("FREQ=DAILY", jan1, false), "FREQ=DAILY;UNTIL=20261231");
    }

    #[test]
    fn close_rrule_until_replaces_existing_until_and_keeps_other_tokens() {
        let until = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        let rule = "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU;UNTIL=20261231T000000Z";
        assert_eq!(close_rrule_until(rule, until), "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU;UNTIL=20261220T090000Z");
        // lowercase `until=` and a trailing `;` from a sloppy source
        let sloppy = "FREQ=DAILY;until=20261231T000000Z;";
        assert_eq!(close_rrule_until(sloppy, until), "FREQ=DAILY;UNTIL=20261220T090000Z");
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

    // ---- 0.10.0 duplicate: next-occurrence shift ----

    #[test]
    fn duplicate_shift_follows_the_recurrence_unit() {
        let start = Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0).unwrap();
        // weekly → +7 days
        assert_eq!(
            duplicate_shift(start, Some("FREQ=WEEKLY;BYDAY=MO")),
            start + chrono::Duration::days(7)
        );
        // daily → +1 day; no rule → +1 day; unparseable rule → +1 day
        assert_eq!(duplicate_shift(start, Some("FREQ=DAILY")), start + chrono::Duration::days(1));
        assert_eq!(duplicate_shift(start, None), start + chrono::Duration::days(1));
        assert_eq!(duplicate_shift(start, Some("NOT-A-RULE")), start + chrono::Duration::days(1));
        assert_eq!(duplicate_shift(start, Some("  ")), start + chrono::Duration::days(1));
        // yearly → +1 year (month-end clamp applies, see below)
        let jan31 = Utc.with_ymd_and_hms(2027, 1, 31, 9, 0, 0).unwrap();
        assert_eq!(
            duplicate_shift(jan31, Some("FREQ=YEARLY")),
            (jan31.naive_utc() + chrono::Months::new(12)).and_utc()
        );
    }

    #[test]
    fn duplicate_shift_month_overflow_clamps_to_last_day() {
        // Jan 31 2027 + 1 month → Feb 28 2027 (not a leap year)
        let jan31 = Utc.with_ymd_and_hms(2027, 1, 31, 10, 30, 0).unwrap();
        let shifted = duplicate_shift(jan31, Some("FREQ=MONTHLY"));
        assert_eq!(shifted, Utc.with_ymd_and_hms(2027, 2, 28, 10, 30, 0).unwrap());
        // Jan 31 2028 + 1 month → Feb 29 2028 (leap year)
        let jan31_28 = Utc.with_ymd_and_hms(2028, 1, 31, 10, 30, 0).unwrap();
        assert_eq!(
            duplicate_shift(jan31_28, Some("FREQ=MONTHLY")),
            Utc.with_ymd_and_hms(2028, 2, 29, 10, 30, 0).unwrap()
        );
    }

    #[test]
    fn duplicate_event_copies_fields_resets_identity_and_keeps_original() {
        let src = Event {
            id: "m1".into(),
            external_id: Some("g-m1".into()),
            summary: "Standup".into(),
            start: Utc.with_ymd_and_hms(2027, 1, 31, 9, 0, 0).unwrap(),
            end: Utc.with_ymd_and_hms(2027, 1, 31, 9, 30, 0).unwrap(),
            rrule: Some("FREQ=MONTHLY".into()),
            exdates: vec!["20270228T090000Z".into()],
            rdates: vec!["20270315T090000Z".into()],
            color_id: Some(3),
            etag: Some("etag-1".into()),
            recurring_event_id: Some("m0".into()),
            original_start_time: Some("20270131T090000Z".into()),
            ..master()
        };
        let copy = duplicate_event(&src, "local-1", "(copy)");
        // identity reset: a fresh local event
        assert_eq!(copy.id, "local-1");
        assert!(copy.external_id.is_none());
        assert!(copy.source_key.is_none());
        assert!(copy.etag.is_none());
        assert!(copy.recurring_event_id.is_none());
        assert!(copy.original_start_time.is_none());
        assert!(copy.deleted_at.is_none());
        // title gains the suffix; start clamps to Feb 28; duration kept
        assert_eq!(copy.summary, "Standup (copy)");
        assert_eq!(copy.start, Utc.with_ymd_and_hms(2027, 2, 28, 9, 0, 0).unwrap());
        assert_eq!(copy.end - copy.start, chrono::Duration::minutes(30));
        // everything else copied
        assert_eq!(copy.rrule, Some("FREQ=MONTHLY".into()));
        assert_eq!(copy.exdates, src.exdates);
        assert_eq!(copy.rdates, src.rdates);
        assert_eq!(copy.reminders, src.reminders);
        assert_eq!(copy.color_id, Some(3));
        assert_eq!(copy.calendar_id, "c1");
        // original untouched
        assert_eq!(src.id, "m1");
        assert_eq!(src.external_id.as_deref(), Some("g-m1"));
        assert_eq!(src.summary, "Standup");
    }

    #[test]
    fn duplicate_event_empty_title_uses_suffix_without_leading_space() {
        let src = Event {
            id: "m1".into(),
            summary: "   ".into(),
            rrule: None,
            ..master()
        };
        let copy = duplicate_event(&src, "local-2", "(copy)");
        assert_eq!(copy.summary, "(copy)");
    }
}

// ---------------------------------------------------------------------------
// RRULE builder + human-description fragments (task B6)
// ---------------------------------------------------------------------------
//
// # Why fragments, not a `describe_rrule(rrule, locale) -> String` here
//
// The crate graph and the crate's own docs decide this: `gcalendar-core` is
// “pure data + logic … locale-neutral formatting policies” (see `lib.rs`),
// it does not depend on `gcalendar-i18n`, and the NL quick-add feature sets
// the precedent — `nlp` warnings are stable `nlp.warn.*` ids that the shell
// resolves through `gcalendar_i18n`. So the pure half (tokenise, extract,
// keep unknown tokens verbatim) lives here and the shell (`src/ui.rs`,
// `describe_recurrence`) composes the sentence with the `rec.*` catalog
// fragments. The pure part below is fully tested, including a round-trip of
// [`rrule_from_builder`] output through the expander's own parser.

/// The frequencies the builder supports. Mirrors [`crate::nlp::RecurrenceHint`]
/// (`Daily`/`Weekly`) and adds `Monthly`/`Yearly` (task D31: full parity with
/// the RRULE-builder reference layout, which offers all four); kept a separate
/// enum because `nlp.rs` is the quick-add feature's file and its enum must not
/// grow under it. Compatibility with the hint prefill is pinned by a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecurrenceFreq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

impl Default for RecurrenceFreq {
    fn default() -> Self {
        RecurrenceFreq::Daily
    }
}

/// Structured, locale-free view of an RRULE string — the pure half of the
/// human description.
///
/// Every token the builder grammar does not cover lands in [`Self::extras`]
/// verbatim, in source order (pinned by tests): a description built from
/// these fragments never silently drops anything, even when the rule uses
/// frequencies, weekday ordinals or parameters this crate's editor does not
/// produce. Keys and values are matched case-insensitively; `extras` keeps
/// the original text.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecurrenceParts {
    /// `FREQ` when it is one of the four builder frequencies; `None` when
    /// absent or unsupported — the raw `FREQ=…` token then lives in `extras`.
    pub freq: Option<RecurrenceFreq>,
    /// `INTERVAL=n` (n ≥ 1); `None` = absent or 1.
    pub interval: Option<u32>,
    /// `BYDAY` bare weekdays as ISO numbers (1 = Mon … 7 = Sun), sorted and
    /// deduped. An ordinal value (`1MO`) goes to [`Self::byday_nth`] (monthly
    /// rules) or to `extras` (anything else).
    pub byday: Vec<u32>,
    /// `BYMONTHDAY` when it is a single day in `-31..=31` (negative counts
    /// from the end); lists, zero and out-of-range values go to `extras`.
    pub bymonthday: Option<i64>,
    /// `COUNT=n`.
    pub count: Option<u32>,
    /// `UNTIL` as a calendar date — the time part (when present) is ignored
    /// for description purposes; an unparseable value goes to `extras`.
    pub until: Option<chrono::NaiveDate>,
    /// Monthly "on the Nth <weekday>": `(pos, ISO weekday)` parsed from a
    /// single ordinal `BYDAY` entry (`3FR`, `-1SU`) on a `FREQ=MONTHLY` rule —
    /// `pos` is `1..=4` or `-1` (last). Mixed, multiple or non-monthly ordinal
    /// entries send their whole `BYDAY` token to `extras` (task D31).
    pub byday_nth: Option<(i64, u32)>,
    /// Every token outside the builder grammar, verbatim, in source order.
    pub extras: Vec<String>,
}

impl RecurrenceParts {
    /// True when the rule carries nothing the builder understands and no
    /// extras either (empty / whitespace-only input). The editor shows
    /// nothing for this.
    pub fn is_empty(&self) -> bool {
        self.freq.is_none()
            && self.interval.is_none()
            && self.byday.is_empty()
            && self.bymonthday.is_none()
            && self.count.is_none()
            && self.until.is_none()
            && self.byday_nth.is_none()
            && self.extras.is_empty()
    }

    /// True when the rule carries tokens the builder cannot round-trip. The
    /// editor UI locks its controls on this — a lossy rebuild that drops
    /// them would be a silent overwrite, which is pinned against.
    pub fn has_unsupported(&self) -> bool {
        !self.extras.is_empty()
    }
}

/// Parse an RRULE string into [`RecurrenceParts`]. Tolerant by design: the
/// expander ([`occurrence_starts`]) falls back to a single occurrence when
/// the `rrule` crate rejects a rule, but a description must still show what
/// the rule says — known fragments plus every unknown token verbatim.
pub fn parse_rrule(rrule: &str) -> RecurrenceParts {
    let mut parts = RecurrenceParts::default();
    // An ordinal `BYDAY` entry (`3FR`, `-1SU`) is the builder's "monthly on
    // the Nth <weekday>" shape only when the rule is monthly; pre-scanning
    // the frequency lets `extras` keep exact source order either way.
    let mut scan_freq: Option<RecurrenceFreq> = None;
    for token in rrule.split(';') {
        let Some((k, v)) = token.trim().split_once('=') else {
            continue;
        };
        if k.trim().eq_ignore_ascii_case("FREQ") {
            scan_freq = match v.trim().to_ascii_uppercase().as_str() {
                "DAILY" => Some(RecurrenceFreq::Daily),
                "WEEKLY" => Some(RecurrenceFreq::Weekly),
                "MONTHLY" => Some(RecurrenceFreq::Monthly),
                "YEARLY" => Some(RecurrenceFreq::Yearly),
                _ => None,
            };
        }
    }
    for token in rrule.split(';') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        let Some((raw_key, raw_value)) = token.split_once('=') else {
            parts.extras.push(token.to_string());
            continue;
        };
        let key = raw_key.trim();
        let value = raw_value.trim();
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => match value.to_ascii_uppercase().as_str() {
                "DAILY" => parts.freq = Some(RecurrenceFreq::Daily),
                "WEEKLY" => parts.freq = Some(RecurrenceFreq::Weekly),
                "MONTHLY" => parts.freq = Some(RecurrenceFreq::Monthly),
                "YEARLY" => parts.freq = Some(RecurrenceFreq::Yearly),
                _ => parts.extras.push(token.to_string()),
            },
            "INTERVAL" => match value.parse::<u32>() {
                Ok(n) if n >= 1 => parts.interval = Some(n),
                _ => parts.extras.push(token.to_string()),
            },
            "BYDAY" => {
                // Bare weekdays and (monthly, single) ordinal entries are
                // structured; junk or an unusable mix sends the whole token
                // to extras verbatim - never half-drop.
                let mut days: Vec<u32> = Vec::new();
                let mut ord: Option<(i64, u32)> = None;
                let mut ok = true;
                for d in value.split(',') {
                    let d = d.trim();
                    if let Some((pos, iso)) = byday_nth_from_token(d) {
                        // ordinal entry (1MO, -1SU): only alone
                        if ord.is_none() && days.is_empty() {
                            ord = Some((pos, iso));
                        } else {
                            ok = false;
                            break;
                        }
                        continue;
                    }
                    match iso_from_byday(d) {
                        Some(n) => {
                            if ord.is_some() {
                                ok = false;
                                break;
                            }
                            if !days.contains(&n) {
                                days.push(n);
                            }
                        }
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok || (days.is_empty() && ord.is_none()) {
                    parts.extras.push(token.to_string());
                } else if let Some((pos, iso)) = ord {
                    // a second ordinal BYDAY token must not silently
                    // overwrite the first (never silently drop - pinned)
                    if scan_freq == Some(RecurrenceFreq::Monthly) && parts.byday_nth.is_none() {
                        parts.byday_nth = Some((pos, iso));
                    } else {
                        parts.extras.push(token.to_string());
                    }
                } else {
                    days.sort_unstable();
                    parts.byday = days;
                }
            }
            "BYMONTHDAY" => {
                let n = value
                    .parse::<i64>()
                    .ok()
                    .filter(|n| *n != 0 && (-31..=31).contains(n));
                match (n, value.contains(',')) {
                    (Some(n), false) => parts.bymonthday = Some(n),
                    _ => parts.extras.push(token.to_string()),
                }
            }
            "COUNT" => match value.parse::<u32>() {
                Ok(n) => parts.count = Some(n),
                _ => parts.extras.push(token.to_string()),
            },
            "UNTIL" => match parse_until_date(value) {
                Some(d) => parts.until = Some(d),
                None => parts.extras.push(token.to_string()),
            },
            // WKST, BYSETPOS, BYMONTH, unknown keys, duplicate FREQ values —
            // all verbatim.
            _ => parts.extras.push(token.to_string()),
        }
    }
    parts
}

fn iso_from_byday(s: &str) -> Option<u32> {
    match s.to_ascii_uppercase().as_str() {
        "MO" => Some(1),
        "TU" => Some(2),
        "WE" => Some(3),
        "TH" => Some(4),
        "FR" => Some(5),
        "SA" => Some(6),
        "SU" => Some(7),
        _ => None,
    }
}

fn byday_token(iso: u32) -> &'static str {
    const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    DAYS.get(iso.saturating_sub(1) as usize).copied().unwrap_or("MO")
}

/// One ordinal `BYDAY` entry - `(pos, ISO weekday)` for `3FR` / `-1SU` /
/// `1MO`; `None` for a bare weekday or junk. `pos` is `1..=4` or `-1`
/// (the builder's "monthly on the Nth <weekday>" grammar, task D31).
fn byday_nth_from_token(s: &str) -> Option<(i64, u32)> {
    let s = s.trim();
    let i = s.find(|c: char| c.is_ascii_alphabetic())?;
    let pos = s[..i].parse::<i64>().ok()?;
    let iso = iso_from_byday(&s[i..])?;
    if (1..=4).contains(&pos) || pos == -1 {
        Some((pos, iso))
    } else {
        None
    }
}

/// `UNTIL` value → calendar date. Accepts the forms the app produces or
/// consumes: `YYYYMMDD` and `YYYYMMDDTHHMMSS` with an optional trailing `Z`
/// (the time part is irrelevant for a one-line description).
fn parse_until_date(value: &str) -> Option<chrono::NaiveDate> {
    let v = value.trim().trim_end_matches(['Z', 'z']);
    if let Ok(d) = chrono::NaiveDate::parse_from_str(v, "%Y%m%d") {
        return Some(d);
    }
    // char-boundary safe split (the value may be arbitrary text)
    let head = match v.char_indices().nth(8) {
        Some((i, _)) => &v[..i],
        None => v,
    };
    let rest = &v[head.len()..];
    if (rest.is_empty() || rest.starts_with(['T', 't']))
        && let Ok(d) = chrono::NaiveDate::parse_from_str(head, "%Y%m%d")
    {
        return Some(d);
    }
    None
}

/// The editor builder's configuration — [`rrule_from_builder`] renders it as
/// the canonical RRULE string the expander's parser accepts.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecurrenceConfig {
    /// The frequency; `Default` = [`RecurrenceFreq::Daily`].
    pub freq: RecurrenceFreq,
    /// ×1..×99 in the UI; `1` = every day/week/month/year (omitted from the
    /// string, mirroring [`crate::nlp::RecurrenceHint::to_rrule`]).
    pub interval: u32,
    /// ISO weekdays 1–7; weekly only, empty = the event's own weekday.
    /// Emitted sorted and deduped; ignored for non-weekly frequencies.
    pub byday: Vec<u32>,
    /// Monthly: day of month `1..=31` (or `-31..=-1`); `None` = the event's
    /// own day (RFC 5545 default). Out-of-range values are dropped.
    pub bymonthday: Option<i64>,
    /// Monthly: "on the Nth <weekday>" — `(pos, ISO weekday)` with `pos` in
    /// `1..=4` or `-1` (last weekday of the month) → `BYDAY=<pos><DAY>`.
    /// Takes precedence over `bymonthday`; out-of-range values are dropped.
    pub byday_nth: Option<(i64, u32)>,
    /// `COUNT=n`; `None` or `0` = open-ended (omitted).
    pub count: Option<u32>,
    /// Inclusive end date → `UNTIL=<date>T235959Z` (UTC end of the chosen
    /// day, so the date is covered regardless of the event's zone).
    pub until: Option<chrono::NaiveDate>,
}

/// Render a [`RecurrenceConfig`] as a canonical RRULE string.
///
/// Output order: `FREQ` → `INTERVAL` (only when > 1) → `BYDAY` (weekly
/// weekdays, or monthly "Nth weekday") → `BYMONTHDAY` (monthly, when no
/// `byday_nth`) → `COUNT` → `UNTIL`. For the shapes
/// [`crate::nlp::RecurrenceHint::to_rrule`] covers (daily, weekly, weekly
/// with one byday, optional count) the output is byte-identical — pinned by
/// `builder_output_matches_nlp_hint_shape`. Every output round-trips through
/// the expander's parser — pinned by `builder_output_round_trips_through_parser`.
pub fn rrule_from_builder(cfg: RecurrenceConfig) -> String {
    let mut s = match cfg.freq {
        RecurrenceFreq::Daily => "FREQ=DAILY".to_string(),
        RecurrenceFreq::Weekly => "FREQ=WEEKLY".to_string(),
        RecurrenceFreq::Monthly => "FREQ=MONTHLY".to_string(),
        RecurrenceFreq::Yearly => "FREQ=YEARLY".to_string(),
    };
    if cfg.interval > 1 {
        s.push_str(";INTERVAL=");
        s.push_str(&cfg.interval.to_string());
    }
    if cfg.freq == RecurrenceFreq::Weekly {
        let mut days: Vec<u32> = cfg.byday.iter().copied().filter(|d| (1..=7).contains(d)).collect();
        days.sort_unstable();
        days.dedup();
        if !days.is_empty() {
            s.push_str(";BYDAY=");
            s.push_str(
                &days
                    .iter()
                    .map(|d| byday_token(*d))
                    .collect::<Vec<_>>()
                    .join(","),
            );
        }
    }
    if cfg.freq == RecurrenceFreq::Monthly {
        let nth = cfg
            .byday_nth
            .filter(|(p, d)| (*p == -1 || (1..=4).contains(p)) && (1..=7).contains(d));
        if let Some((pos, iso)) = nth {
            s.push_str(";BYDAY=");
            s.push_str(&pos.to_string());
            s.push_str(byday_token(iso));
        } else if let Some(n) = cfg.bymonthday.filter(|n| *n != 0 && (-31..=31).contains(n)) {
            s.push_str(";BYMONTHDAY=");
            s.push_str(&n.to_string());
        }
    }
    if let Some(n) = cfg.count.filter(|n| *n > 0) {
        s.push_str(";COUNT=");
        s.push_str(&n.to_string());
    }
    if let Some(d) = cfg.until {
        s.push_str(";UNTIL=");
        s.push_str(&d.format("%Y%m%d").to_string());
        s.push_str("T235959Z");
    }
    s
}

/// Preset: “every day” — `FREQ=DAILY`.
pub const PRESET_DAILY: RecurrenceConfig = RecurrenceConfig {
    freq: RecurrenceFreq::Daily,
    interval: 1,
    byday: Vec::new(),
    bymonthday: None,
    byday_nth: None,
    count: None,
    until: None,
};

/// Preset: “every week” — `FREQ=WEEKLY` (the event's own weekday).
pub const PRESET_WEEKLY: RecurrenceConfig = RecurrenceConfig {
    freq: RecurrenceFreq::Weekly,
    interval: 1,
    byday: Vec::new(),
    bymonthday: None,
    byday_nth: None,
    count: None,
    until: None,
};

/// Preset: “every month” — `FREQ=MONTHLY` (the event's own day of month).
pub const PRESET_MONTHLY: RecurrenceConfig = RecurrenceConfig {
    freq: RecurrenceFreq::Monthly,
    interval: 1,
    byday: Vec::new(),
    bymonthday: None,
    byday_nth: None,
    count: None,
    until: None,
};

/// Preset: “every year” — `FREQ=YEARLY` (the event's own date).
pub const PRESET_YEARLY: RecurrenceConfig = RecurrenceConfig {
    freq: RecurrenceFreq::Yearly,
    interval: 1,
    byday: Vec::new(),
    bymonthday: None,
    byday_nth: None,
    count: None,
    until: None,
};

/// Preset: “weekdays” — weekly Mon–Fri (`BYDAY=MO,TU,WE,TH,FR`).
pub fn preset_weekdays() -> RecurrenceConfig {
    RecurrenceConfig {
        freq: RecurrenceFreq::Weekly,
        interval: 1,
        byday: vec![1, 2, 3, 4, 5],
        bymonthday: None,
        byday_nth: None,
        count: None,
        until: None,
    }
}

/// Preset: “monthly on day N” — `FREQ=MONTHLY;BYMONTHDAY=N`. The editor
/// passes the event's own day of month as `N`.
pub fn preset_monthly_day(day: i64) -> RecurrenceConfig {
    RecurrenceConfig {
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        byday: Vec::new(),
        bymonthday: Some(day),
        byday_nth: None,
        count: None,
        until: None,
    }
}

/// Preset: “monthly on the Nth <weekday>” — `FREQ=MONTHLY;BYDAY=<pos><DAY>`
/// (`pos` 1..=4 or -1 = last). The editor's dropdown feeds the event's own
/// weekday as the initial anchor.
pub fn preset_monthly_nth(pos: i64, weekday: u32) -> RecurrenceConfig {
    RecurrenceConfig {
        freq: RecurrenceFreq::Monthly,
        interval: 1,
        byday: Vec::new(),
        bymonthday: None,
        byday_nth: Some((pos, weekday)),
        count: None,
        until: None,
    }
}

/// 0.14.0: convert a one-off event into the master of a new recurring series.
///
/// Renders `cfg` through [`rrule_from_builder`]; on success:
/// - `ev.rrule` becomes the rendered rule (start/end and every other
///   field are untouched);
/// - `ev.exdates` is cleared — a freshly made series has no exceptions,
///   and stale EXDATE rows would silently drop occurrences of the new
///   series;
/// - `ev.recurring_event_id` is set to `None` — the converted event IS
///   the series master, mirroring the create-time NLP path (masters never
///   reference themselves; only split-off occurrence rows point back at
///   their master).
///
/// Returns `false`, leaving `ev` completely untouched, when `cfg` is
/// unbuildable: a zero interval, a weekly `byday` entry outside the ISO
/// 1..=7 weekday range, or a monthly `bymonthday` / `byday_nth` outside
/// the ranges the builder itself accepts — the builder would silently
/// drop such a value, turning the user's day/weekday choice into the RFC
/// 5545 "event's own day" default.
pub fn make_recurring(ev: &mut Event, cfg: &RecurrenceConfig) -> bool {
    if cfg.interval == 0 {
        return false;
    }
    if cfg.freq == RecurrenceFreq::Weekly && !cfg.byday.iter().all(|d| (1..=7).contains(d)) {
        return false;
    }
    if cfg.freq == RecurrenceFreq::Monthly {
        if cfg.bymonthday.is_some_and(|n| n == 0 || !(-31..=31).contains(&n)) {
            return false;
        }
        if cfg
            .byday_nth
            .is_some_and(|(p, d)| !(p == -1 || (1..=4).contains(&p)) || !(1..=7).contains(&d))
        {
            return false;
        }
    }
    ev.rrule = Some(rrule_from_builder(cfg.clone()));
    ev.exdates.clear();
    ev.recurring_event_id = None;
    true
}

/// 0.16.0: the inverse of [`make_recurring`] — turn a recurring series back
/// into a plain one-off event.
///
/// On success (the event actually carried a rule):
/// - `ev.rrule` becomes `None` and `ev.exdates` is cleared — the event is a
///   single one-off at its own start/end, and the skipped occurrences no
///   longer apply (EXDATEs are the only dropped data; start, end, title,
///   location, colour, reminders, attendees and every other field are
///   untouched);
/// - `ev.recurring_event_id` is set to `None` — the inverse of
///   [`make_recurring`], which stamps master identity the same way (a
///   single event never points back at a master, mirroring the create-time
///   NLP path).
///
/// Returns `false`, leaving `ev` completely untouched, when the event has
/// no RRULE — there is nothing to one-off.
pub fn make_one_off(ev: &mut Event) -> bool {
    if ev.rrule.is_none() {
        return false;
    }
    ev.rrule = None;
    ev.exdates.clear();
    ev.recurring_event_id = None;
    true
}

#[cfg(test)]
mod builder_tests {
    use super::*;
    use crate::nlp::{RecurrenceHint, RecurFreq};
    use rrule::{Frequency, NWeekday, RRule, Unvalidated};

    fn date(y: i32, mo: u32, d: u32) -> chrono::NaiveDate {
        chrono::NaiveDate::from_ymd_opt(y, mo, d).unwrap()
    }

    // ------------------------------------------------------- parse_rrule

    #[test]
    fn empty_rule_is_empty_parts() {
        for s in ["", "   ", ";;", " ; "] {
            let p = parse_rrule(s);
            assert!(p.is_empty(), "{s:?}");
            assert!(!p.has_unsupported());
        }
    }

    #[test]
    fn parse_freq_interval_count_until() {
        let p = parse_rrule("FREQ=WEEKLY;INTERVAL=2;COUNT=5;UNTIL=20261212T235959Z");
        assert_eq!(p.freq, Some(RecurrenceFreq::Weekly));
        assert_eq!(p.interval, Some(2));
        assert_eq!(p.count, Some(5));
        assert_eq!(p.until, Some(date(2026, 12, 12)));
        assert!(p.extras.is_empty());
        // date-only UNTIL and a plain date both parse
        assert_eq!(parse_rrule("FREQ=DAILY;UNTIL=20261231").until, Some(date(2026, 12, 31)));
        assert_eq!(parse_rrule("FREQ=DAILY;UNTIL=20261231T000000").until, Some(date(2026, 12, 31)));
    }

    #[test]
    fn parse_byday_is_sorted_and_deduped() {
        let p = parse_rrule("FREQ=WEEKLY;BYDAY=WE,MO,MO,FR");
        assert_eq!(p.byday, vec![1, 3, 5]);
        assert!(p.extras.is_empty());
    }

    #[test]
    fn parse_bymonthday_single_negative_and_rejects() {
        assert_eq!(parse_rrule("FREQ=MONTHLY;BYMONTHDAY=15").bymonthday, Some(15));
        assert_eq!(parse_rrule("FREQ=MONTHLY;BYMONTHDAY=-1").bymonthday, Some(-1));
        // lists, zero, out of range → verbatim extras, never half-parsed
        for bad in ["FREQ=MONTHLY;BYMONTHDAY=1,15", "FREQ=MONTHLY;BYMONTHDAY=0", "FREQ=MONTHLY;BYMONTHDAY=32"] {
            let p = parse_rrule(bad);
            assert_eq!(p.bymonthday, None, "{bad}");
            assert_eq!(p.extras, vec![bad.split(';').nth(1).unwrap().to_string()], "{bad}");
        }
    }

    #[test]
    fn unknown_tokens_stay_verbatim() {
        // pinned: never silently drop — WKST/BYSETPOS/ordinal byday/unknown
        // freq/value-less tokens all come back exactly as written
        let p = parse_rrule("FREQ=WEEKLY;WKST=SU;BYSETPOS=1;BYDAY=1MO;JUNK");
        assert_eq!(p.freq, Some(RecurrenceFreq::Weekly));
        assert!(p.byday.is_empty());
        assert_eq!(
            p.extras,
            vec!["WKST=SU".to_string(), "BYSETPOS=1".to_string(), "BYDAY=1MO".to_string(), "JUNK".to_string()]
        );
        assert!(p.has_unsupported());
        // FREQ=YEARLY is a builder frequency now (task D31)
        let p = parse_rrule("FREQ=YEARLY");
        assert_eq!(p.freq, Some(RecurrenceFreq::Yearly));
        assert!(p.extras.is_empty());
        // an unsupported FREQ value → the whole token is verbatim
        let p = parse_rrule("FREQ=HOURLY");
        assert_eq!(p.freq, None);
        assert_eq!(p.extras, vec!["FREQ=HOURLY".to_string()]);
        // unparseable values → verbatim
        let p = parse_rrule("FREQ=WEEKLY;INTERVAL=x;COUNT=;UNTIL=not-a-date");
        assert_eq!(p.freq, Some(RecurrenceFreq::Weekly));
        assert_eq!(
            p.extras,
            vec![
                "INTERVAL=x".to_string(),
                "COUNT=".to_string(),
                "UNTIL=not-a-date".to_string()
            ]
        );
    }

    #[test]
    fn parse_is_case_insensitive_on_keys_and_values() {
        let p = parse_rrule("freq=weekly;byday=fr;count=3");
        assert_eq!(p.freq, Some(RecurrenceFreq::Weekly));
        assert_eq!(p.byday, vec![5]);
        assert_eq!(p.count, Some(3));
        assert!(p.extras.is_empty());
    }

    #[test]
    fn parse_accepts_empty_segments_like_the_crate_parser() {
        // "FREQ=DAILY;" must not become a phantom extra (the crate's
        // parse_parameters skips empty segments the same way)
        let p = parse_rrule("FREQ=DAILY;");
        assert_eq!(p.freq, Some(RecurrenceFreq::Daily));
        assert!(p.extras.is_empty());
    }

    // ------------------------------------------------ rrule_from_builder

    #[test]
    fn builder_output_matches_nlp_hint_shape() {
        // pinned: the builder's output for the shapes the quick-add hint
        // covers is byte-identical to RecurrenceHint::to_rrule
        let hint = |freq: RecurFreq, byday: Option<u32>, count: Option<u32>| {
            RecurrenceHint { freq, byday, count }.to_rrule()
        };
        let cfg = |freq: RecurrenceFreq, byday: Vec<u32>, count: Option<u32>| RecurrenceConfig {
            freq,
            interval: 1,
            byday,
            bymonthday: None,
            byday_nth: None,
            count,
            until: None,
        };
        assert_eq!(rrule_from_builder(PRESET_DAILY), hint(RecurFreq::Daily, None, None));
        assert_eq!(rrule_from_builder(PRESET_DAILY), "FREQ=DAILY");
        assert_eq!(rrule_from_builder(PRESET_WEEKLY), hint(RecurFreq::Weekly, None, None));
        assert_eq!(rrule_from_builder(PRESET_WEEKLY), "FREQ=WEEKLY");
        assert_eq!(
            rrule_from_builder(cfg(RecurrenceFreq::Weekly, vec![5], None)),
            hint(RecurFreq::Weekly, Some(5), None)
        );
        assert_eq!(
            rrule_from_builder(cfg(RecurrenceFreq::Weekly, vec![5], None)),
            "FREQ=WEEKLY;BYDAY=FR"
        );
        assert_eq!(
            rrule_from_builder(cfg(RecurrenceFreq::Weekly, vec![1], Some(3))),
            hint(RecurFreq::Weekly, Some(1), Some(3))
        );
        assert_eq!(
            rrule_from_builder(cfg(RecurrenceFreq::Weekly, vec![1], Some(3))),
            "FREQ=WEEKLY;BYDAY=MO;COUNT=3"
        );
        assert_eq!(
            rrule_from_builder(cfg(RecurrenceFreq::Daily, vec![], Some(10))),
            hint(RecurFreq::Daily, None, Some(10))
        );
        assert_eq!(rrule_from_builder(cfg(RecurrenceFreq::Daily, vec![], Some(10))), "FREQ=DAILY;COUNT=10");
    }

    #[test]
    fn builder_presets_and_full_config_strings() {
        assert_eq!(rrule_from_builder(PRESET_MONTHLY), "FREQ=MONTHLY");
        assert_eq!(rrule_from_builder(PRESET_YEARLY), "FREQ=YEARLY");
        assert_eq!(rrule_from_builder(preset_weekdays()), "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR");
        assert_eq!(rrule_from_builder(preset_monthly_day(15)), "FREQ=MONTHLY;BYMONTHDAY=15");
        // task D31: monthly on the Nth <weekday> (and last = -1)
        assert_eq!(rrule_from_builder(preset_monthly_nth(1, 5)), "FREQ=MONTHLY;BYDAY=1FR");
        assert_eq!(rrule_from_builder(preset_monthly_nth(3, 7)), "FREQ=MONTHLY;BYDAY=3SU");
        assert_eq!(rrule_from_builder(preset_monthly_nth(-1, 1)), "FREQ=MONTHLY;BYDAY=-1MO");
        // out-of-range ordinal / weekday are dropped (no BYDAY emitted)
        assert_eq!(rrule_from_builder(preset_monthly_nth(5, 1)), "FREQ=MONTHLY");
        assert_eq!(rrule_from_builder(preset_monthly_nth(0, 1)), "FREQ=MONTHLY");
        assert_eq!(rrule_from_builder(preset_monthly_nth(1, 8)), "FREQ=MONTHLY");
        // byday_nth wins over bymonthday on a monthly config; yearly ignores both
        assert_eq!(
            rrule_from_builder(RecurrenceConfig {
                byday_nth: Some((2, 3)),
                bymonthday: Some(15),
                ..preset_monthly_nth(2, 3)
            }),
            "FREQ=MONTHLY;BYDAY=2WE"
        );
        assert_eq!(
            rrule_from_builder(RecurrenceConfig {
                byday_nth: Some((2, 3)),
                ..PRESET_YEARLY
            }),
            "FREQ=YEARLY"
        );
        // interval omitted at 1, emitted above it; byday sorted + deduped
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Weekly,
            interval: 2,
            byday: vec![3, 1, 3],
            bymonthday: None,
            byday_nth: None,
            count: None,
            until: Some(date(2026, 12, 12)),
        };
        assert_eq!(rrule_from_builder(cfg), "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;UNTIL=20261212T235959Z");
        // count 0 and out-of-range bymonthday are dropped, never emitted
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Monthly,
            interval: 1,
            byday: vec![],
            bymonthday: Some(99),
            byday_nth: None,
            count: Some(0),
            until: None,
        };
        assert_eq!(rrule_from_builder(cfg), "FREQ=MONTHLY");
        // byday is weekly-only: a monthly config with byday ignores it
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Monthly,
            interval: 1,
            byday: vec![1, 5],
            bymonthday: None,
            byday_nth: None,
            count: None,
            until: None,
        };
        assert_eq!(rrule_from_builder(cfg), "FREQ=MONTHLY");
    }

    #[test]
    fn builder_output_round_trips_through_parser() {
        // pinned: every builder output parses with the SAME parser the
        // expander uses (occurrence_starts), and the parsed fields match
        let cases: Vec<(String, Frequency, u16, Option<u32>, Vec<NWeekday>, Vec<i8>, Option<chrono::NaiveDateTime>)> = vec![
            (rrule_from_builder(PRESET_DAILY), Frequency::Daily, 1, None, vec![], vec![], None),
            (rrule_from_builder(PRESET_WEEKLY), Frequency::Weekly, 1, None, vec![], vec![], None),
            (rrule_from_builder(PRESET_MONTHLY), Frequency::Monthly, 1, None, vec![], vec![], None),
            (rrule_from_builder(preset_weekdays()), Frequency::Weekly, 1, None,
                vec![
                    NWeekday::Every(chrono::Weekday::Mon),
                    NWeekday::Every(chrono::Weekday::Tue),
                    NWeekday::Every(chrono::Weekday::Wed),
                    NWeekday::Every(chrono::Weekday::Thu),
                    NWeekday::Every(chrono::Weekday::Fri),
                ],
                vec![], None),
            (rrule_from_builder(preset_monthly_day(15)), Frequency::Monthly, 1, None, vec![], vec![15], None),
            (
                rrule_from_builder(RecurrenceConfig {
                    freq: RecurrenceFreq::Weekly,
                    interval: 2,
                    byday: vec![1, 3],
                    bymonthday: None,
                    byday_nth: None,
                    count: Some(5),
                    until: Some(date(2026, 12, 12)),
                }),
                Frequency::Weekly,
                2,
                Some(5),
                vec![NWeekday::Every(chrono::Weekday::Mon), NWeekday::Every(chrono::Weekday::Wed)],
                vec![],
                Some(date(2026, 12, 12).and_hms_opt(23, 59, 59).unwrap()),
            ),
            (
                rrule_from_builder(RecurrenceConfig {
                    freq: RecurrenceFreq::Daily,
                    interval: 1,
                    byday: vec![],
                    bymonthday: None,
                    byday_nth: None,
                    count: Some(10),
                    until: None,
                }),
                Frequency::Daily,
                1,
                Some(10),
                vec![],
                vec![],
                None,
            ),
        ];
        for (s, freq, interval, count, byday, bymonthday, until) in cases {
            let rr: RRule<Unvalidated> = s.parse().unwrap_or_else(|e| panic!("{s:?}: {e}"));
            assert_eq!(rr.get_freq(), freq, "{s}");
            assert_eq!(rr.get_interval(), interval, "{s}");
            assert_eq!(rr.get_count(), count, "{s}");
            assert_eq!(rr.get_by_weekday(), byday.as_slice(), "{s}");
            assert_eq!(rr.get_by_month_day(), bymonthday.as_slice(), "{s}");
            assert_eq!(
                rr.get_until().map(|u| u.naive_utc()),
                until,
                "{s}"
            );
        }
    }

    #[test]
    fn builder_output_reparses_to_the_same_parts() {
        // the builder grammar is self-consistent: parse(build(cfg)) recovers
        // every known field and leaves extras empty
        let cfgs = vec![
            PRESET_DAILY,
            PRESET_WEEKLY,
            PRESET_MONTHLY,
            preset_weekdays(),
            preset_monthly_day(29),
            PRESET_YEARLY,
            preset_monthly_nth(2, 5),
            preset_monthly_nth(-1, 7),
            RecurrenceConfig {
                freq: RecurrenceFreq::Weekly,
                interval: 4,
                byday: vec![6, 7],
                bymonthday: None,
                byday_nth: None,
                count: Some(12),
                until: Some(date(2027, 1, 3)),
            },
            RecurrenceConfig {
                freq: RecurrenceFreq::Monthly,
                interval: 3,
                byday: vec![],
                bymonthday: Some(-1),
                byday_nth: None,
                count: None,
                until: None,
            },
        ];
        for cfg in cfgs {
            let s = rrule_from_builder(cfg.clone());
            let p = parse_rrule(&s);
            assert!(!p.has_unsupported(), "{s}");
            assert_eq!(p.freq, Some(cfg.freq), "{s}");
            assert_eq!(p.interval, if cfg.interval > 1 { Some(cfg.interval) } else { None }, "{s}");
            assert_eq!(
                p.byday,
                if cfg.freq == RecurrenceFreq::Weekly {
                    let mut d = cfg.byday.clone();
                    d.sort_unstable();
                    d.dedup();
                    d
                } else {
                    vec![]
                },
                "{s}"
            );
            assert_eq!(
                p.bymonthday,
                if cfg.freq == RecurrenceFreq::Monthly && cfg.byday_nth.is_none() {
                    cfg.bymonthday
                } else {
                    None
                },
                "{s}"
            );
            assert_eq!(
                p.byday_nth,
                if cfg.freq == RecurrenceFreq::Monthly { cfg.byday_nth } else { None },
                "{s}"
            );
            assert_eq!(p.count, cfg.count.filter(|n| *n > 0), "{s}");
            assert_eq!(p.until, cfg.until, "{s}");
        }
    }

    #[test]
    fn parse_byday_nth_monthly_only() {
        // task D31: a single ordinal entry on FREQ=MONTHLY is structured
        let p = parse_rrule("FREQ=MONTHLY;BYDAY=3FR");
        assert_eq!(p.byday_nth, Some((3, 5)));
        assert!(p.byday.is_empty());
        assert!(p.extras.is_empty());
        assert!(!p.has_unsupported());
        assert_eq!(parse_rrule("FREQ=MONTHLY;BYDAY=-1SU").byday_nth, Some((-1, 7)));
        assert_eq!(parse_rrule("FREQ=MONTHLY;INTERVAL=2;BYDAY=1MO").byday_nth, Some((1, 1)));
        // anything else sends the whole BYDAY token to extras, in source order
        for (bad, token) in [
            ("FREQ=MONTHLY;BYDAY=1MO,1TU", "BYDAY=1MO,1TU"),
            ("FREQ=MONTHLY;BYDAY=MO,1TU", "BYDAY=MO,1TU"),
            ("FREQ=MONTHLY;BYDAY=1MO,FR", "BYDAY=1MO,FR"),
            ("FREQ=MONTHLY;BYDAY=5MO", "BYDAY=5MO"),
            ("FREQ=MONTHLY;BYDAY=0MO", "BYDAY=0MO"),
            ("FREQ=MONTHLY;BYDAY=1XX", "BYDAY=1XX"),
            ("FREQ=WEEKLY;BYDAY=1MO", "BYDAY=1MO"),
            ("FREQ=DAILY;BYDAY=-1SU", "BYDAY=-1SU"),
            ("FREQ=YEARLY;BYDAY=2WE", "BYDAY=2WE"),
        ] {
            let p = parse_rrule(bad);
            assert_eq!(p.byday_nth, None, "{bad}");
            assert!(p.byday.is_empty(), "{bad}");
            assert_eq!(p.extras, vec![token.to_string()], "{bad}");
            assert!(p.has_unsupported(), "{bad}");
        }
        // a second ordinal BYDAY token never silently overwrites the first:
        // it rides along verbatim in extras and locks the editor
        let p = parse_rrule("FREQ=MONTHLY;BYDAY=3FR;BYDAY=-1SU");
        assert_eq!(p.byday_nth, Some((3, 5)));
        assert_eq!(p.extras, vec!["BYDAY=-1SU".to_string()]);
        assert!(p.has_unsupported());
        // extras keep their exact source position around an ordinal token
        let p = parse_rrule("FREQ=WEEKLY;WKST=SU;BYDAY=1MO;JUNK");
        assert_eq!(
            p.extras,
            vec!["WKST=SU".to_string(), "BYDAY=1MO".to_string(), "JUNK".to_string()]
        );
        // monthly ordinal + an unrelated extra
        let p = parse_rrule("FREQ=MONTHLY;WKST=SU;BYDAY=2WE");
        assert_eq!(p.byday_nth, Some((2, 3)));
        assert_eq!(p.extras, vec!["WKST=SU".to_string()]);
    }

    #[test]
    fn parse_of_builder_output_feeds_the_expander() {
        // end-to-end smoke: a built weekly rule expands like a hand-written one
        let s = rrule_from_builder(preset_weekdays());
        assert_eq!(s, "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR");
        let from = chrono::Utc.with_ymd_and_hms(2026, 12, 14, 0, 0, 0).unwrap(); // Monday
        let to = chrono::Utc.with_ymd_and_hms(2026, 12, 20, 23, 59, 59).unwrap();
        let starts = occurrence_starts(
            &s,
            from.naive_utc(),
            from.naive_utc(),
            to.naive_utc(),
        );
        assert_eq!(starts.len(), 5); // Mon–Fri of that week
        assert_eq!(starts[0].date(), date(2026, 12, 14));
        assert_eq!(starts[4].date(), date(2026, 12, 18));
    }

    #[test]
    fn builder_until_form_validates_and_cuts_the_series() {
        // the builder emits a full RFC 5545 date-time UNTIL (`T235959Z`, the
        // same shape `split_this_and_following` writes): the expander's
        // `validate()` accepts it and the chosen end date is inclusive —
        // a date-only UNTIL would be rejected by the validator
        let s = rrule_from_builder(RecurrenceConfig {
            freq: RecurrenceFreq::Daily,
            interval: 1,
            byday: vec![],
            bymonthday: None,
            byday_nth: None,
            count: None,
            until: Some(date(2026, 12, 16)),
        });
        assert_eq!(s, "FREQ=DAILY;UNTIL=20261216T235959Z");
        let rr: RRule<Unvalidated> = s.parse().unwrap();
        let anchor = chrono::Utc.with_ymd_and_hms(2026, 12, 14, 0, 0, 0).unwrap();
        assert!(rr.validate(Tz::UTC.from_utc_datetime(&anchor.naive_utc())).is_ok());
        let from = anchor;
        let to = chrono::Utc.with_ymd_and_hms(2027, 1, 31, 0, 0, 0).unwrap();
        let starts = occurrence_starts(&s, from.naive_utc(), from.naive_utc(), to.naive_utc());
        assert_eq!(starts.len(), 3); // 14, 15, 16 Dec — the window runs to Jan
        assert_eq!(starts[2].date(), date(2026, 12, 16));
    }
}

// ------------------------------------------------------- 0.14.0 make_recurring

#[cfg(test)]
mod make_recurring_tests {
    use super::*;
    use crate::models::{EventStatus, Visibility};

    /// A one-off event: no rrule, no exdates, master identity. 2026-12-23 is
    /// a Wednesday, so the "own weekday" default is Wednesday.
    fn one_off() -> Event {
        Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "One-off".into(),
            description: None,
            location: None,
            start: Utc.with_ymd_and_hms(2026, 12, 23, 9, 0, 0).unwrap(),
            end: Utc.with_ymd_and_hms(2026, 12, 23, 10, 0, 0).unwrap(),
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
        }
    }

    #[test]
    fn weekly_default_empty_byday_is_fired_as_bare_weekly() {
        // Weekly with an empty byday is the documented "own weekday" shape:
        // the builder emits a bare FREQ=WEEKLY (no BYDAY).
        let mut ev = one_off();
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Weekly,
            interval: 1,
            byday: vec![],
            ..Default::default()
        };
        assert!(make_recurring(&mut ev, &cfg));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=WEEKLY"));
        assert!(ev.exdates.is_empty());
        // The converted event becomes the series master: it no longer points
        // back at any other master (mirrors the create-time NLP path).
        assert_eq!(ev.recurring_event_id, None);
    }

    #[test]
    fn monthly_bymonthday_is_fired() {
        let mut ev = one_off();
        assert!(make_recurring(&mut ev, &preset_monthly_day(15)));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=MONTHLY;BYMONTHDAY=15"));
    }

    #[test]
    fn monthly_nth_weekday_is_fired() {
        let mut ev = one_off();
        assert!(make_recurring(&mut ev, &preset_monthly_nth(1, 5)));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=MONTHLY;BYDAY=1FR"));
    }

    #[test]
    fn yearly_is_fired() {
        let mut ev = one_off();
        assert!(make_recurring(&mut ev, &PRESET_YEARLY));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=YEARLY"));
    }

    #[test]
    fn interval_gt_1_is_emitted() {
        let mut ev = one_off();
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Weekly,
            interval: 2,
            byday: vec![1, 3],
            ..Default::default()
        };
        assert!(make_recurring(&mut ev, &cfg));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE"));
    }

    #[test]
    fn interval_1_is_omitted() {
        let mut ev = one_off();
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Daily,
            interval: 1,
            ..Default::default()
        };
        assert!(make_recurring(&mut ev, &cfg));
        // Interval 1 is the default cadence and is omitted from the string.
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=DAILY"));
        assert!(!ev.rrule.as_deref().unwrap().contains("INTERVAL"));
    }

    #[test]
    fn unbuildable_cfg_is_false_and_leaves_rrule_untouched() {
        // Weekly with a byday outside the ISO 1..=7 range is unbuildable.
        let mut ev = one_off();
        // Pre-set a rule so we can prove an unbuildable cfg leaves it alone.
        ev.rrule = Some("FREQ=DAILY".into());
        ev.recurring_event_id = Some("master-1".into());
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Weekly,
            interval: 1,
            byday: vec![8],
            ..Default::default()
        };
        assert!(!make_recurring(&mut ev, &cfg));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=DAILY"));
        // untouched identity too
        assert_eq!(ev.recurring_event_id.as_deref(), Some("master-1"));

        // Synthetic: the one-off shape (rrule pre-set to None) stays None on
        // an unbuildable cfg.
        let mut fresh = one_off();
        assert!(fresh.rrule.is_none());
        assert!(!make_recurring(&mut fresh, &cfg));
        assert!(fresh.rrule.is_none());
    }

    #[test]
    fn unbuildable_zero_interval_is_false() {
        let mut ev = one_off();
        ev.rrule = Some("FREQ=DAILY".into());
        let cfg = RecurrenceConfig {
            freq: RecurrenceFreq::Daily,
            interval: 0,
            ..Default::default()
        };
        assert!(!make_recurring(&mut ev, &cfg));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=DAILY"));
    }

    #[test]
    fn conversion_clears_stale_exdates_and_keeps_the_event_fields() {
        let mut ev = one_off();
        // A stale EXDATE (e.g. from a split-off occurrence) must not survive
        // the conversion.
        ev.exdates = vec!["20270104T090000Z".into()];
        ev.recurring_event_id = Some("master-1".into());
        let start = ev.start;
        let end = ev.end;
        let summary = ev.summary.clone();
        assert!(make_recurring(&mut ev, &PRESET_DAILY));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=DAILY"));
        assert!(ev.exdates.is_empty(), "stale EXDATEs must be cleared");
        assert_eq!(ev.recurring_event_id, None);
        // start / end / summary are untouched by the conversion.
        assert_eq!(ev.start, start);
        assert_eq!(ev.end, end);
        assert_eq!(ev.summary, summary);
    }
}

// ------------------------------------------------------- 0.16.0 make_one_off

#[cfg(test)]
mod make_one_off_tests {
    use super::*;
    use crate::models::{EventStatus, Visibility};

    /// A recurring series master: weekly rule, one skipped occurrence,
    /// occurrence-row identity pointing back at itself's split parent.
    fn series() -> Event {
        Event {
            id: "m1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Weekly sync".into(),
            description: None,
            location: None,
            start: Utc.with_ymd_and_hms(2026, 12, 22, 9, 0, 0).unwrap(),
            end: Utc.with_ymd_and_hms(2026, 12, 22, 9, 30, 0).unwrap(),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
            exdates: vec!["20261229T090000Z".into()],
            rdates: vec![],
            recurring_event_id: Some("master-0".into()),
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
    fn recurring_with_exdates_is_cleared() {
        let mut ev = series();
        let start = ev.start;
        let end = ev.end;
        assert!(make_one_off(&mut ev));
        assert!(ev.rrule.is_none());
        assert!(ev.exdates.is_empty(), "EXDATEs are the only dropped data");
        // a one-off never points back at a master (inverse of make_recurring)
        assert_eq!(ev.recurring_event_id, None);
        // everything else stays: the event is a single one-off at its own
        // start/end.
        assert_eq!(ev.start, start);
        assert_eq!(ev.end, end);
        assert_eq!(ev.summary, "Weekly sync");
    }

    #[test]
    fn no_rrule_is_false_and_untouched() {
        let mut ev = series();
        ev.rrule = None;
        ev.exdates = vec!["20261229T090000Z".into()];
        let summary = ev.summary.clone();
        assert!(!make_one_off(&mut ev));
        // a one-off without a rule is already one-off: nothing changed
        assert!(ev.rrule.is_none());
        assert_eq!(ev.exdates, vec!["20261229T090000Z".to_string()]);
        assert_eq!(ev.recurring_event_id.as_deref(), Some("master-0"));
        assert_eq!(ev.summary, summary);
    }

    #[test]
    fn rrule_only_without_exdates_is_cleared() {
        let mut ev = series();
        ev.exdates.clear();
        assert!(make_one_off(&mut ev));
        assert!(ev.rrule.is_none());
        assert!(ev.exdates.is_empty());
        assert_eq!(ev.recurring_event_id, None);
    }

    #[test]
    fn make_recurring_after_one_off_round_trips_a_valid_series() {
        let mut ev = series();
        assert!(make_one_off(&mut ev));
        assert!(ev.rrule.is_none());
        // the inverse conversion back to a series works on the plain event
        assert!(make_recurring(&mut ev, &PRESET_DAILY));
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=DAILY"));
        assert!(ev.exdates.is_empty());
        assert_eq!(ev.recurring_event_id, None);
    }
}
