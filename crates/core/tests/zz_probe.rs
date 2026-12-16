//! Reference probes: pin the `rrule` crate's windowed expansion so the
//! hand-rolled expander in `gcalendar_core::recurrence` can be checked against
//! a third-party implementation (see `zz_probe2.rs` for the parity diff).
use chrono::{NaiveDate, NaiveDateTime, TimeZone, Utc};
use rrule::{RRule, RRuleSet, Tz, Unvalidated};

fn n(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
}

/// Windowed expansion through the `rrule` crate, as `(count, first, last)`.
fn probe(rule: &str, d0: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime) -> (usize, Option<String>, Option<String>) {
    let rr = rule.trim().parse::<RRule<Unvalidated>>().unwrap();
    let dt_start = Tz::UTC.from_utc_datetime(&d0);
    let v = rr.validate(dt_start).unwrap();
    let set = RRuleSet::new(dt_start)
        .rrule(v)
        .after(Tz::UTC.from_utc_datetime(&from))
        .before(Tz::UTC.from_utc_datetime(&to));
    let res = set.all(1000);
    assert!(!res.limited, "{rule} hit the occurrence limit");
    (
        res.dates.len(),
        res.dates.first().map(|d| d.naive_utc().format("%Y-%m-%dT%H:%M").to_string()),
        res.dates.last().map(|d| d.naive_utc().format("%Y-%m-%dT%H:%M").to_string()),
    )
}

#[test]
fn probe_after_before() {
    let dec = (n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));

    // Long-running series: only the window is reported, not the whole history.
    assert_eq!(
        probe("FREQ=DAILY", n(2024, 1, 1, 9, 0), dec.0, dec.1),
        (31, Some("2026-12-01T09:00".into()), Some("2026-12-31T09:00".into()))
    );
    assert_eq!(
        probe("FREQ=WEEKLY;BYDAY=SU", n(2024, 1, 7, 9, 0), dec.0, dec.1),
        (4, Some("2026-12-06T09:00".into()), Some("2026-12-27T09:00".into()))
    );
    assert_eq!(
        probe("FREQ=MONTHLY;BYMONTHDAY=15", n(2020, 1, 15, 9, 0), dec.0, dec.1),
        (1, Some("2026-12-15T09:00".into()), Some("2026-12-15T09:00".into()))
    );
    assert_eq!(
        probe("FREQ=YEARLY", n(1990, 12, 15, 9, 0), n(2026, 1, 1, 0, 0), n(2030, 12, 31, 23, 59)),
        (5, Some("2026-12-15T09:00".into()), Some("2030-12-15T09:00".into()))
    );
    // A series that starts inside the window begins at dtstart, not at `from`.
    assert_eq!(
        probe("FREQ=DAILY", n(2026, 12, 15, 9, 0), dec.0, dec.1),
        (17, Some("2026-12-15T09:00".into()), Some("2026-12-31T09:00".into()))
    );
}

#[test]
fn probe_date_only_until_is_rejected_by_the_reference_crate() {
    // `UNTIL=20261220` (no time part) is parsed with a `Local` zone while
    // dtstart is `UTC`, so the reference crate rejects the rule outright.
    // `gcalendar_core` normalises both to UTC and keeps the last day, which is
    // why the expander does not delegate to `rrule::RRuleSet::all`.
    let rr = "FREQ=DAILY;UNTIL=20261220"
        .parse::<RRule<Unvalidated>>()
        .unwrap();
    let dt_start = Tz::UTC.from_utc_datetime(&n(2026, 12, 15, 9, 0));
    assert!(rr.validate(dt_start).is_err(), "date-only UNTIL must not validate");

    // The core expander normalises through the same bounded iterator, so the
    // window is reported even for a series that started long before it.
    let starts = gcalendar_core::recurrence::occurrence_starts(
        "FREQ=DAILY",
        n(2024, 1, 1, 9, 0),
        n(2026, 12, 1, 0, 0),
        n(2026, 12, 31, 23, 59),
    );
    assert_eq!(starts.len(), 31, "31 daily occurrences in December 2026");
    assert_eq!(starts.first().map(|d| d.format("%Y-%m-%d").to_string()), Some("2026-12-01".into()));
    assert_eq!(starts.last().map(|d| d.format("%Y-%m-%d").to_string()), Some("2026-12-31".into()));
}

#[test]
fn probe_date_only_until_falls_back_to_the_anchor() {
    // `UNTIL=20261220` (no time part) is parsed with a `Local` zone while
    // dtstart is `UTC`, so the reference crate rejects the rule and the core
    // expander degrades to the single anchor occurrence.
    let rr = "FREQ=DAILY;UNTIL=20261220"
        .parse::<RRule<Unvalidated>>()
        .unwrap();
    let dt_start = Tz::UTC.from_utc_datetime(&n(2026, 12, 15, 9, 0));
    assert!(rr.validate(dt_start).is_err(), "date-only UNTIL must not validate");

    let starts = gcalendar_core::recurrence::occurrence_starts(
        "FREQ=DAILY;UNTIL=20261220",
        n(2026, 12, 15, 9, 0),
        n(2026, 12, 1, 0, 0),
        n(2026, 12, 31, 23, 59),
    );
    assert_eq!(starts, vec![n(2026, 12, 15, 9, 0)], "anchor only");

    // The full form validates and expands normally.
    let full = gcalendar_core::recurrence::occurrence_starts(
        "FREQ=DAILY;UNTIL=20261220T090000Z",
        n(2026, 12, 15, 9, 0),
        n(2026, 12, 1, 0, 0),
        n(2026, 12, 31, 23, 59),
    );
    assert_eq!(full.len(), 6, "Dec 15..=Dec 20 inclusive");
    let _ = Utc::now();
}
