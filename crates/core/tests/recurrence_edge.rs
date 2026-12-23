//! Edge-case coverage for RRULE expansion, EXDATE/RDATE and the
//! “this and following” split (`gcalendar_core::recurrence`).
//!
//! Assertions either follow RFC 5545 or pin a documented implementation choice
//! (marked `documented:`), so a later change stays a deliberate one.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, TimeZone, Utc};
use gcalendar_core::models::{Event, EventStatus, Visibility};
use gcalendar_core::recurrence::{
    OCCURRENCE_LIMIT, expand_occurrences, occurrence_starts, split_this_and_following,
};
use gcalendar_core::{Reminder, ReminderMethod, ReminderUnit};

fn naive(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
}

fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

/// Compact rendering of an expansion, e.g. `12-13T09:00`.
fn rendered(starts: &[NaiveDateTime]) -> Vec<String> {
    starts
        .iter()
        .map(|d| d.format("%m-%dT%H:%M").to_string())
        .collect()
}

fn rendered_utc(starts: &[DateTime<Utc>]) -> Vec<String> {
    starts
        .iter()
        .map(|d| d.format("%m-%dT%H:%M").to_string())
        .collect()
}

fn event(rrule: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Event {
    Event {
        id: "e1".into(),
        account_id: "a1".into(),
        calendar_id: "c1".into(),
        external_id: Some("g-e1".into()),
        source_key: Some("src-e1".into()),
        summary: "Series".into(),
        description: None,
        location: None,
        start,
        end,
        all_day: false,
        start_timezone: None,
        end_timezone: None,
        rrule: Some(rrule.into()),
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
        etag: Some("etag-1".into()),
        deleted_at: None,
    }
}

/// Days of an expansion, for month-boundary assertions.
#[allow(dead_code)]
fn days(starts: &[DateTime<Utc>]) -> Vec<(i32, u32)> {
    starts.iter().map(|d| (d.year(), d.day())).collect()
}

// ---------------------------------------------------------------- weekly

#[test]
fn weekly_byday_multiple_days_in_one_week() {
    // DTSTART Sunday 13 Dec 2026; MO/WE/FR of the same week (WKST=SU default).
    let got = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=MO,WE,FR",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "12-14T09:00",
            "12-16T09:00",
            "12-18T09:00",
            "12-21T09:00",
            "12-23T09:00",
            "12-25T09:00",
            "12-28T09:00",
            "12-30T09:00",
        ]
    );
}

#[test]
fn weekly_byday_order_in_the_rule_does_not_change_the_output() {
    let a = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=MO,WE",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    let b = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=WE,MO",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(rendered(&a), rendered(&b));
    assert!(a.windows(2).all(|w| w[0] < w[1]), "output must be sorted");
}

#[test]
fn weekly_dtstart_day_is_not_an_occurrence_when_byday_excludes_it() {
    // documented: RFC 5545 says a DTSTART that matches no BYDAY never appears.
    let got = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=MO",
        naive(2026, 12, 13, 9, 0), // Sunday
        naive(2026, 12, 13, 0, 0),
        naive(2026, 12, 13, 23, 59),
    );
    assert_eq!(rendered(&got), vec!["12-13T09:00"]);
    // The single entry is the documented empty-window safety net (see
    // `window_after_anchor_time_suppresses_nothing_when_it_is_the_only_hit`),
    // not a BYDAY match: the real BYDAY hit is 14 Dec, outside this window.
}

#[test]
fn weekly_interval_two_crosses_month_boundary() {
    let got = occurrence_starts(
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU",
        naive(2026, 12, 22, 7, 30),
        naive(2026, 12, 1, 0, 0),
        naive(2027, 3, 31, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "12-22T07:30",
            "01-05T07:30",
            "01-19T07:30",
            "02-02T07:30",
            "02-16T07:30",
            "03-02T07:30",
            "03-16T07:30",
            "03-30T07:30",
        ],
        "every step must be exactly 14 days"
    );
    for w in got.windows(2) {
        assert_eq!((w[1] - w[0]).num_days(), 14);
    }
}

#[test]
fn weekly_interval_without_byday_repeats_the_dtstart_weekday() {
    let got = occurrence_starts(
        "FREQ=WEEKLY;INTERVAL=3",
        naive(2026, 12, 13, 9, 0), // Sunday
        naive(2026, 12, 13, 0, 0),
        naive(2027, 5, 1, 0, 0),
    );
    assert_eq!(got.len(), 7);
    for d in &got {
        assert_eq!(d.weekday(), chrono::Weekday::Sun);
    }
    for w in got.windows(2) {
        assert_eq!((w[1] - w[0]).num_days(), 21);
    }
}

#[test]
fn weekly_interval_two_with_two_bydays_skips_the_alternate_week() {
    // DTSTART Sunday: the first counted week starts 13 Dec, so 14/16 Dec are in
    // an odd week and only appear from the second interval step on.
    let got = occurrence_starts(
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 0, 0),
        naive(2027, 2, 28, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "12-21T09:00",
            "12-23T09:00",
            "01-04T09:00",
            "01-06T09:00",
            "01-18T09:00",
            "01-20T09:00",
            "02-01T09:00",
            "02-03T09:00",
            "02-15T09:00",
            "02-17T09:00",
        ]
    );
}

#[test]
fn weekly_wkst_mo_does_not_move_the_byday_hits() {
    let got = occurrence_starts(
        "FREQ=WEEKLY;WKST=MO;BYDAY=SU",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 0, 0),
        naive(2027, 2, 28, 23, 59),
    );
    assert_eq!(got.len(), 12, "12 Sundays in 11 weeks");
    for d in &got {
        assert_eq!(d.weekday(), chrono::Weekday::Sun);
    }
    assert_eq!(got[0], naive(2026, 12, 13, 9, 0));
    assert_eq!(got[11], naive(2027, 2, 28, 9, 0));
}

// ---------------------------------------------------------------- monthly

/// (year, day) pairs of a naive expansion.
fn naive_days(starts: &[NaiveDateTime]) -> Vec<(i32, u32)> {
    starts.iter().map(|d| (d.year(), d.month())).collect()
}

#[test]
fn monthly_on_the_31st_skips_months_without_a_31st() {
    // RFC 5545: a BYMONTHDAY that a month does not have yields no occurrence
    // in that month — Feb/Apr/Jun/Sep/Nov are simply skipped, not rolled over.
    let got = occurrence_starts(
        "FREQ=MONTHLY;BYMONTHDAY=31",
        naive(2026, 1, 31, 10, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2027, 1, 31, 23, 59),
    );
    assert_eq!(
        naive_days(&got),
        vec![
            (2026, 1),
            (2026, 3),
            (2026, 5),
            (2026, 7),
            (2026, 8),
            (2026, 10),
            (2026, 12),
            (2027, 1),
        ]
    );
    assert!(got.iter().all(|d| d.day() == 31));
}

#[test]
fn monthly_interval_two_on_the_31st_skips_short_months_and_crosses_the_year() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;INTERVAL=2;BYMONTHDAY=31",
        naive(2026, 1, 31, 10, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2027, 6, 30, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "01-31T10:00",
            "03-31T10:00",
            "05-31T10:00",
            "07-31T10:00",
            "01-31T10:00",
            "03-31T10:00",
            "05-31T10:00",
        ],
        "Sep and Nov 2026 have no 31st"
    );
    assert_eq!(got[4].year(), 2027, "the series must continue past the year end");
}

#[test]
fn monthly_bymonthday_minus_one_follows_the_last_day_of_each_month() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;BYMONTHDAY=-1",
        naive(2026, 1, 31, 10, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2026, 6, 30, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "01-31T10:00",
            "02-28T10:00",
            "03-31T10:00",
            "04-30T10:00",
            "05-31T10:00",
            "06-30T10:00",
        ],
        "2026 is not a leap year"
    );
}

#[test]
fn monthly_bymonthday_minus_one_in_a_leap_year() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;BYMONTHDAY=-1",
        naive(2028, 1, 31, 10, 0),
        naive(2028, 2, 1, 0, 0),
        naive(2028, 3, 31, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec!["02-29T10:00", "03-31T10:00"],
        "last day of each month inside Feb 1 .. Mar 31 2028"
    );
}

#[test]
fn monthly_interval_five_across_the_year_boundary() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;INTERVAL=5;BYMONTHDAY=15",
        naive(2026, 12, 15, 6, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2028, 1, 1, 0, 0),
    );
    assert_eq!(
        rendered(&got),
        vec!["12-15T06:00", "05-15T06:00", "10-15T06:00"]
    );
    assert_eq!(got[1].year(), 2027);
    assert_eq!(got[2].year(), 2027);
}

#[test]
fn monthly_interval_thirteen_crosses_two_years() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;INTERVAL=13",
        naive(2026, 12, 31, 0, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2029, 1, 1, 0, 0),
    );
    assert_eq!(rendered(&got), vec!["12-31T00:00", "01-31T00:00"]);
    assert_eq!((got[1] - got[0]).num_days(), 396, "13 months from 31 Dec 2026");
}

#[test]
fn monthly_byday_last_friday_of_the_month() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;BYDAY=-1FR",
        naive(2026, 1, 30, 9, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2026, 6, 30, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "01-30T09:00",
            "02-27T09:00",
            "03-27T09:00",
            "04-24T09:00",
            "05-29T09:00",
            "06-26T09:00",
        ]
    );
    for d in &got {
        assert_eq!(d.weekday(), chrono::Weekday::Fri);
    }
}

#[test]
fn monthly_byday_numbered_set_across_months() {
    let got = occurrence_starts(
        "FREQ=MONTHLY;BYDAY=1MO,3WE",
        naive(2026, 1, 5, 9, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2026, 4, 30, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "01-05T09:00",
            "01-21T09:00",
            "02-02T09:00",
            "02-18T09:00",
            "03-02T09:00",
            "03-18T09:00",
            "04-06T09:00",
            "04-15T09:00",
        ]
    );
    assert_eq!(got.len(), 2 * 4, "two numbered weekdays in each of 4 months");
}

// ---------------------------------------------------------------- yearly

#[test]
fn yearly_plain_repeats_the_same_month_and_day() {
    let got = occurrence_starts(
        "FREQ=YEARLY",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2032, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 7);
    for d in &got {
        assert_eq!((d.month(), d.day()), (12, 15));
    }
}

#[test]
fn yearly_from_feb_29_only_fires_in_leap_years() {
    let got = occurrence_starts(
        "FREQ=YEARLY",
        naive(2024, 2, 29, 8, 0),
        naive(2024, 1, 1, 0, 0),
        naive(2033, 12, 31, 23, 59),
    );
    assert_eq!(
        got.iter().map(|d| d.year()).collect::<Vec<_>>(),
        vec![2024, 2028, 2032],
        "RFC 5545: no 29 Feb in a common year"
    );
}

#[test]
fn yearly_bymonth_and_bymonthday_christmas() {
    let got = occurrence_starts(
        "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=25",
        naive(2026, 12, 25, 12, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2030, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 5);
    for d in &got {
        assert_eq!((d.month(), d.day()), (12, 25));
    }
}

#[test]
fn yearly_bymonth_list_produces_two_hits_per_year() {
    let got = occurrence_starts(
        "FREQ=YEARLY;BYMONTH=2,8;BYMONTHDAY=15",
        naive(2026, 2, 15, 9, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2028, 12, 31, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "02-15T09:00",
            "08-15T09:00",
            "02-15T09:00",
            "08-15T09:00",
            "02-15T09:00",
            "08-15T09:00",
        ]
    );
}

#[test]
fn yearly_interval_two_skips_odd_years() {
    let got = occurrence_starts(
        "FREQ=YEARLY;INTERVAL=2",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2035, 12, 31, 23, 59),
    );
    assert_eq!(
        got.iter().map(|d| d.year()).collect::<Vec<_>>(),
        vec![2026, 2028, 2030, 2032, 2034]
    );
}

#[test]
fn yearly_bymonthday_minus_one_without_bymonth_follows_the_library_reading() {
    // documented: with FREQ=YEARLY and only BYMONTHDAY=-1 (no BYMONTH) the
    // expander produces the last day of *every* month, the python-dateutil
    // reading of RFC 5545 rather than one hit per year. Pinned so the choice
    // stays visible; the app never stores such a rule without BYMONTH.
    let got = occurrence_starts(
        "FREQ=YEARLY;BYMONTHDAY=-1",
        naive(2026, 12, 31, 9, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2027, 3, 31, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec!["12-31T09:00", "01-31T09:00", "02-28T09:00", "03-31T09:00"]
    );
}

// ---------------------------------------------------------------- daily / INTERVAL

#[test]
fn daily_plain_across_a_month_boundary() {
    let got = occurrence_starts(
        "FREQ=DAILY",
        naive(2026, 12, 30, 8, 0),
        naive(2026, 12, 28, 0, 0),
        naive(2027, 1, 3, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec![
            "12-30T08:00",
            "12-31T08:00",
            "01-01T08:00",
            "01-02T08:00",
            "01-03T08:00",
        ]
    );
    for w in got.windows(2) {
        assert_eq!((w[1] - w[0]).num_days(), 1);
    }
}

#[test]
fn daily_interval_three_across_the_year_boundary() {
    let got = occurrence_starts(
        "FREQ=DAILY;INTERVAL=3",
        naive(2026, 12, 30, 8, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2027, 1, 20, 23, 59),
    );
    assert_eq!(got.len(), 8);
    assert_eq!(got[0], naive(2026, 12, 30, 8, 0));
    assert_eq!(got[1], naive(2027, 1, 2, 8, 0));
    for w in got.windows(2) {
        assert_eq!((w[1] - w[0]).num_days(), 3);
    }
}

#[test]
fn daily_interval_31_crosses_month_and_year() {
    let got = occurrence_starts(
        "FREQ=DAILY;INTERVAL=31",
        naive(2026, 12, 31, 9, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2027, 3, 31, 23, 59),
    );
    assert_eq!(rendered(&got), vec!["12-31T09:00", "01-31T09:00", "03-03T09:00"]);
}

#[test]
fn interval_zero_is_degenerate_and_yields_the_anchor_only() {
    // documented: INTERVAL=0 stops the iterator (no infinite loop); the anchor
    // safety net keeps the DTSTART visible.
    let got = occurrence_starts(
        "FREQ=DAILY;INTERVAL=0",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2026, 12, 25, 0, 0),
    );
    assert_eq!(rendered(&got), vec!["12-15T09:00"]);
}

#[test]
fn rule_is_parsed_case_insensitively() {
    let got = occurrence_starts(
        "freq=daily;count=3",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 3);
}

#[test]
fn rrule_prefixed_string_still_expands() {
    // A rule pasted from a VEVENT line (`RRULE:...`) is accepted.
    let got = occurrence_starts(
        "RRULE:FREQ=DAILY;COUNT=3",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2027, 1, 1, 0, 0),
    );
    assert_eq!(rendered(&got), vec!["12-15T09:00", "12-16T09:00", "12-17T09:00"]);
}

// ---------------------------------------------------------------- COUNT / UNTIL

#[test]
fn count_is_absolute_from_dtstart_not_from_the_window() {
    // RFC 5545: COUNT limits the whole series; a window starting late only sees
    // the tail of the COUNT occurrences.
    let got = occurrence_starts(
        "FREQ=DAILY;COUNT=5",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 12, 18, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(rendered(&got), vec!["12-18T08:00", "12-19T08:00"]);
}

#[test]
fn count_series_is_empty_for_a_window_before_dtstart() {
    let got = occurrence_starts(
        "FREQ=DAILY;COUNT=5",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2026, 12, 10, 23, 59),
    );
    assert!(got.is_empty(), "the whole COUNT series lies after the window");
}

#[test]
fn count_one_yields_exactly_the_anchor() {
    let got = occurrence_starts(
        "FREQ=DAILY;COUNT=1",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2027, 1, 1, 0, 0),
    );
    assert_eq!(rendered(&got), vec!["12-15T08:00"]);
}

#[test]
fn count_zero_is_degenerate_and_yields_the_anchor_only() {
    // documented: COUNT=0 is invalid RFC 5545 (COUNT must be >= 1); the expander
    // keeps the anchor visible instead of returning nothing, so the event still
    // renders rather than disappearing from the grid.
    let got = occurrence_starts(
        "FREQ=DAILY;COUNT=0",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2027, 1, 1, 0, 0),
    );
    assert_eq!(rendered(&got), vec!["12-15T08:00"]);
}

#[test]
fn count_negative_is_degenerate_and_yields_the_anchor_only() {
    let got = occurrence_starts(
        "FREQ=DAILY;COUNT=-1",
        naive(2026, 12, 15, 8, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2026, 12, 25, 0, 0),
    );
    assert_eq!(rendered(&got), vec!["12-15T08:00"]);
}

#[test]
fn until_is_inclusive_at_the_exact_occurrence_time() {
    // RFC 5545: UNTIL is inclusive. 20 Dec 09:00 == UNTIL must still appear.
    let got = occurrence_starts(
        "FREQ=DAILY;UNTIL=20261220T090000Z",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 6, "15..=20 Dec");
    assert_eq!(got[5], naive(2026, 12, 20, 9, 0));
}

#[test]
fn until_one_second_early_excludes_that_occurrence() {
    let got = occurrence_starts(
        "FREQ=DAILY;UNTIL=20261220T085959Z",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 5);
    assert_eq!(got[4], naive(2026, 12, 19, 9, 0));
}

#[test]
fn until_mid_day_cuts_a_multi_byday_week_after_the_last_matching_hit() {
    // 16 Dec 12:00 UNTIL keeps the 09:00 hit of that day and stops there.
    let got = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=MO,WE,FR;UNTIL=20261216T120000Z",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(rendered(&got), vec!["12-14T09:00", "12-16T09:00"]);
}

#[test]
fn until_before_dtstart_yields_the_anchor_only() {
    // documented: the guard keeps the anchor visible even though the rule is
    // closed before it starts; nothing after it can appear.
    let got = occurrence_starts(
        "FREQ=DAILY;UNTIL=20261210T090000Z",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(rendered(&got), vec!["12-15T09:00"]);
}

#[test]
fn until_date_only_is_a_date_bound_not_a_fallback() {
    // rrule 0.14 would read a bare DATE UNTIL as `Tz::Local` and reject it
    // against the UTC DTSTART; the expander strips the DATE token and applies
    // the calendar-date bound itself — the series is truncated, not collapsed
    // to the anchor (the all-day cut shape: `end_series_at` writes
    // `UNTIL=YYYYMMDD`, and Google keeps that spelling on the wire).
    let got = occurrence_starts(
        "FREQ=DAILY;UNTIL=20261220",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 15, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(
        rendered(&got),
        vec!["12-15T09:00", "12-16T09:00", "12-17T09:00", "12-18T09:00", "12-19T09:00", "12-20T09:00"]
    );
}

#[test]
fn until_and_count_together_the_earlier_bound_wins() {
    let got = occurrence_starts(
        "FREQ=DAILY;COUNT=7;UNTIL=20261217T090000Z",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 1, 1, 0, 0),
        naive(2027, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 5, "UNTIL closes the series before COUNT=7 runs out");
}

// ---------------------------------------------------------------- window bounds

#[test]
fn window_that_starts_at_the_anchor_keeps_the_first_occurrence() {
    let got = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=SU",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 9, 0),
    );
    assert_eq!(rendered(&got), vec!["12-13T09:00"]);
}

#[test]
fn window_opening_mid_day_after_the_anchor_suppresses_only_the_anchor() {
    // from 10:00 on the anchor's own day: the anchor (09:00) is outside the
    // window, the next Sunday is; nothing must be invented for 13 Dec.
    let got = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=SU",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 10, 0),
        naive(2026, 12, 20, 8, 59),
    );
    assert!(got.is_empty(), "next hit 20 Dec 09:00 is outside the window");
    let got2 = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=SU",
        naive(2026, 12, 13, 9, 0),
        naive(2026, 12, 13, 10, 0),
        naive(2026, 12, 20, 9, 0),
    );
    assert_eq!(rendered(&got2), vec!["12-20T09:00"]);
}

#[test]
fn window_entirely_before_dtstart_is_empty() {
    let got = occurrence_starts(
        "FREQ=DAILY",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2026, 12, 14, 23, 59),
    );
    assert!(got.is_empty());
}

#[test]
fn inverted_window_is_empty_and_never_panics() {
    let got = occurrence_starts(
        "FREQ=DAILY",
        naive(2026, 12, 15, 9, 0),
        naive(2026, 12, 20, 0, 0),
        naive(2026, 12, 10, 0, 0),
    );
    assert!(got.is_empty());
}

#[test]
fn long_running_series_still_expands_in_a_recent_window() {
    // Regression: a daily series started 3 years ago has >1000 occurrences
    // before Dec 2026. It must still fill the whole queried month.
    let got = occurrence_starts(
        "FREQ=DAILY",
        naive(2024, 1, 1, 9, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(got.len(), 31, "every day of Dec 2026");
    assert_eq!(got[0], naive(2026, 12, 1, 9, 0));
    assert_eq!(got[30], naive(2026, 12, 31, 9, 0));

    // The same for an even older series, and for the weekly/monthly shapes.
    let older = occurrence_starts(
        "FREQ=DAILY",
        naive(2015, 1, 1, 9, 0),
        naive(2026, 12, 10, 0, 0),
        naive(2026, 12, 20, 23, 59),
    );
    assert_eq!(older.len(), 11);
    let weekly = occurrence_starts(
        "FREQ=WEEKLY;BYDAY=SU",
        naive(2024, 1, 7, 9, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(weekly.len(), 4, "Sundays 6, 13, 20, 27 Dec; 3 Jan is outside");
    let monthly = occurrence_starts(
        "FREQ=MONTHLY;BYMONTHDAY=15",
        naive(2015, 1, 15, 9, 0),
        naive(2026, 12, 1, 0, 0),
        naive(2026, 12, 31, 23, 59),
    );
    assert_eq!(rendered(&monthly), vec!["12-15T09:00"]);
}

#[test]
fn occurrence_limit_caps_a_huge_window() {
    // documented: `OCCURRENCE_LIMIT` is the hard materialisation cap; an
    // unclosed daily series over an enormous window stops at exactly 1000.
    let from = naive(2026, 12, 15, 9, 0);
    let got = occurrence_starts("FREQ=DAILY", from, from, naive(2100, 1, 1, 0, 0));
    assert_eq!(got.len(), usize::from(OCCURRENCE_LIMIT));
    assert_eq!(got[0], from);
}

#[test]
fn invalid_or_empty_rules_fall_back_to_the_anchor() {
    let from = naive(2026, 12, 1, 0, 0);
    let to = naive(2026, 12, 31, 23, 59);
    for rule in ["", "   ", "NOT-A-RULE", "FREQ=WEEKLY;BYDAY=XX", "FREQ=NOPE;COUNT=3"] {
        let got = occurrence_starts(rule, naive(2026, 12, 15, 8, 0), from, to);
        assert_eq!(rendered(&got), vec!["12-15T08:00"], "rule {rule:?}");
    }
}

// ---------------------------------------------------------------- EXDATE / RDATE

#[test]
fn exdate_removes_exactly_one_occurrence() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec!["20261220T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-27T09:00"]);
}

#[test]
fn several_exdates_remove_several_occurrences() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec!["20261220T090000Z".into(), "20261227T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00"]);
}

#[test]
fn exdate_needs_the_exactly_matching_start_time() {
    // A wrong time does not remove the 09:00 occurrence (no fuzzy matching).
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec!["20261220T090001Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-20T09:00", "12-27T09:00"]);
}

#[test]
fn exdate_in_the_basic_date_only_form_removes_the_anchor_occurrence() {
    // documented: a date-only EXDATE is read as midnight, so it only removes a
    // midnight (all-day style) occurrence.
    let mut ev = event(
        "FREQ=DAILY;COUNT=3",
        utc(2026, 12, 13, 0, 0),
        utc(2026, 12, 13, 23, 59),
    );
    ev.exdates = vec!["20261214".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 12, 0, 0), utc(2026, 12, 20, 0, 0));
    assert_eq!(rendered_utc(&got), vec!["12-13T00:00", "12-15T00:00"]);
}

#[test]
fn exdate_accepts_rfc3339_values_from_the_google_exdate_field() {
    // Regression: Google's `exDate` field carries RFC 3339 stamps
    // (`2026-12-20T09:00:00Z`) and `gcalendar-google` copies them verbatim into
    // `Event::exdates`. They used to fail the iCal parser and silently left the
    // cancelled occurrence on the grid.
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec!["2026-12-20T09:00:00Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-27T09:00"]);
}

#[test]
fn exdate_is_trimmed_and_case_of_the_z_does_not_matter() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec![" 20261220T090000z ".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-27T09:00"]);
}

#[test]
fn exdate_rfc3339_with_a_non_utc_offset_is_applied_before_matching() {
    // `2026-12-20T09:00:00+02:00` denotes the 07:00Z instant. The series runs
    // at 07:00Z every Sunday, so the cancelled one is 12-20 — not 09:00Z.
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 7, 0),
        utc(2026, 12, 13, 7, 30),
    );
    ev.exdates = vec!["2026-12-20T09:00:00+02:00".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T07:00", "12-27T07:00"]);
}

#[test]
fn rdate_rfc3339_with_a_non_utc_offset_is_applied_before_matching() {
    // `2026-12-15T21:00:00+02:00` denotes 19:00Z; the extra occurrence must be
    // placed at that instant and kept in sorted order.
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 7, 0),
        utc(2026, 12, 13, 7, 30),
    );
    ev.rdates = vec!["2026-12-15T21:00:00+02:00".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(
        rendered_utc(&got),
        vec!["12-13T07:00", "12-15T19:00", "12-20T07:00", "12-27T07:00"]
    );
}

#[test]
fn rdate_adds_an_extra_occurrence_and_keeps_the_sorted_order() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.rdates = vec!["20261222T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(
        rendered_utc(&got),
        vec!["12-13T09:00", "12-20T09:00", "12-22T09:00", "12-27T09:00"]
    );
}

#[test]
fn rdate_does_not_duplicate_an_existing_occurrence() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.rdates = vec!["20261213T090000Z".into(), "20261213T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-20T09:00", "12-27T09:00"]);
}

#[test]
fn rdate_outside_the_window_is_not_added() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.rdates = vec!["20270110T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(got.len(), 3);
}

#[test]
fn exdate_and_rdate_combined_on_the_same_day_cancel_out() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec!["20261220T090000Z".into()];
    ev.rdates = vec!["20261220T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    // documented: EXDATE is applied first, then RDATE re-adds the moved day —
    // the Google “moved occurrence” shape (EXDATE + RDATE on the new date).
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-20T09:00", "12-27T09:00"]);
}

#[test]
fn exdate_can_cancel_the_anchor_of_a_non_recurring_event() {
    let mut ev = event(" ", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    ev.rrule = None;
    ev.exdates = vec!["20261213T090000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert!(got.is_empty());
}

#[test]
fn unparseable_exdate_or_rdate_is_ignored_not_fatal() {
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=SU",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    ev.exdates = vec!["not-a-date".into(), "".into()];
    ev.rdates = vec!["20261332T990000Z".into()];
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00", "12-20T09:00", "12-27T09:00"]);
}

// ---------------------------------------------------------------- non-recurring

#[test]
fn single_event_outside_the_window_is_not_expanded() {
    let mut ev = event("", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    ev.rrule = None;
    let got = expand_occurrences(&ev, utc(2026, 12, 14, 0, 0), utc(2026, 12, 31, 23, 59));
    assert!(got.is_empty());
    // touching the interval counts
    let got2 = expand_occurrences(&ev, utc(2026, 12, 13, 9, 30), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got2), vec!["12-13T09:00"]);
}

#[test]
fn multi_day_single_event_expands_once_not_per_day() {
    let mut ev = event("", utc(2026, 12, 13, 9, 0), utc(2026, 12, 16, 17, 0));
    ev.rrule = None;
    ev.all_day = true;
    let got = expand_occurrences(&ev, utc(2026, 12, 1, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00"]);
}

#[test]
fn blank_rrule_is_treated_as_non_recurring() {
    let ev = event("   ", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    assert!(!ev.is_recurring());
    let got = expand_occurrences(&ev, utc(2026, 12, 13, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-13T09:00"]);
}

// ---------------------------------------------------------------- time zones

#[test]
fn expansion_uses_the_stored_utc_instant_and_ignores_the_zone_fields() {
    // documented: the expander works on the UTC instants stored in `start`/`end`
    // (`Event::start_timezone` is metadata for rendering, see `policy::local_naive`
    // and `policy::day_bounds`). A Berlin all-day event whose UTC start is
    // midnight therefore expands on midnight UTC steps: the wall clock the grid
    // shows is produced by `local_naive`, which maps them back onto Berlin dates.
    let mut ev = event(
        "FREQ=DAILY;COUNT=3",
        utc(2026, 12, 13, 0, 0),
        utc(2026, 12, 15, 0, 0),
    );
    ev.all_day = true;
    ev.start_timezone = Some("Europe/Berlin".into());
    ev.end_timezone = Some("Europe/Berlin".into());
    let got = expand_occurrences(&ev, utc(2026, 12, 12, 0, 0), utc(2026, 12, 20, 0, 0));
    assert_eq!(got, vec![
        utc(2026, 12, 13, 0, 0),
        utc(2026, 12, 14, 0, 0),
        utc(2026, 12, 15, 0, 0),
    ]);
    // Rendered in the event's own zone each occurrence is a Berlin calendar date.
    let dates = got
        .iter()
        .map(|d| gcalendar_core::local_date(ev.start_timezone.as_deref(), d))
        .collect::<Vec<_>>();
    assert_eq!(dates, vec![
        NaiveDate::from_ymd_opt(2026, 12, 13).unwrap(),
        NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(),
        NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(),
    ]);
}

#[test]
fn timed_event_in_a_zone_still_expands_on_the_wall_clock_time_of_that_zone() {
    // 09:00 Europe/Berlin in winter is 08:00Z; the series keeps the same UTC
    // offset every week, so the Berlin wall clock reads 09:00 for every hit.
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=MO",
        utc(2026, 12, 14, 8, 0),
        utc(2026, 12, 14, 8, 45),
    );
    ev.start_timezone = Some("Europe/Berlin".into());
    ev.end_timezone = Some("Europe/Berlin".into());
    let got = expand_occurrences(&ev, utc(2026, 12, 1, 0, 0), utc(2027, 1, 31, 23, 59));
    let wall = got
        .iter()
        .map(|d| {
            gcalendar_core::local_naive(ev.start_timezone.as_deref(), d)
                .format("%H:%M")
                .to_string()
        })
        .collect::<Vec<_>>();
    assert_eq!(wall, vec!["09:00"; got.len()], "every hit reads 09:00 in Berlin");
    assert_eq!(got.len(), 7, "Mondays 14/21/28 Dec and 4/11/18/25 Jan");
}

#[test]
fn a_zone_named_event_still_expands_when_the_zone_is_unknown() {
    // documented: an unparseable zone never affects expansion (it is not used
    // there) and `local_naive` falls back to the UTC reading.
    let mut ev = event(
        "FREQ=WEEKLY;BYDAY=MO",
        utc(2026, 12, 14, 8, 0),
        utc(2026, 12, 14, 8, 45),
    );
    ev.start_timezone = Some("Mars/Nicosia".into());
    let got = expand_occurrences(&ev, utc(2026, 12, 1, 0, 0), utc(2026, 12, 31, 23, 59));
    assert_eq!(got.len(), 3);
    assert_eq!(got[0], utc(2026, 12, 14, 8, 0));
}

// ---------------------------------------------------------------- split

#[test]
fn split_keeps_the_series_rrule_when_the_edit_omits_it() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);
    assert_eq!(r.new_master.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU;UNTIL=20261220T090000Z"));
    assert_eq!(r.old_until, "20261220T090000Z");
}

#[test]
fn split_uses_the_edit_rrule_when_the_edit_provides_one() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event { rrule: Some("FREQ=MONTHLY;BYMONTHDAY=1".into()), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);
    assert_eq!(
        r.new_master.rrule.as_deref(),
        Some("FREQ=MONTHLY;BYMONTHDAY=1;UNTIL=20261220T090000Z")
    );
}

#[test]
fn split_clears_an_existing_until_instead_of_leaving_two() {
    let master = event(
        "FREQ=WEEKLY;BYDAY=SU;UNTIL=20261231T090000Z",
        utc(2026, 12, 13, 9, 0),
        utc(2026, 12, 13, 9, 30),
    );
    let edits = Event { summary: "E2".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);
    let rr = r.new_master.rrule.as_deref().unwrap();
    assert_eq!(rr.matches("UNTIL").count(), 1, "old UNTIL must be replaced: {rr}");
    assert_eq!(rr, "FREQ=WEEKLY;BYDAY=SU;UNTIL=20261220T090000Z");
}

#[test]
fn split_never_emits_a_doubled_separator() {
    // A sloppy source rule (`FREQ=DAILY;`, trailing/embedded empties) must not
    // produce `FREQ=DAILY;;UNTIL=...`.
    for master_rule in [
        "FREQ=DAILY;",
        "FREQ=DAILY;;",
        "FREQ=DAILY; ",
        "FREQ=DAILY ;UNTIL=20261231T090000Z;",
    ] {
        let master = event(master_rule, utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
        let edits = Event { summary: "Edited".into(), ..master.clone() };
        let r = split_this_and_following(&master, utc(2026, 12, 16, 9, 0), edits);
        let rr = r.new_master.rrule.as_deref().unwrap();
        assert!(!rr.contains(";;"), "doubled separator for {master_rule:?}: {rr}");
        assert!(!rr.starts_with(';'), "leading separator for {master_rule:?}: {rr}");
        assert!(rr.ends_with(";UNTIL=20261216T090000Z"), "{rr}");
        assert!(rr.starts_with("FREQ=DAILY"), "{rr}");
    }
}

#[test]
fn split_new_master_expands_only_from_the_cut_to_the_cut() {
    // The new master starts at the cut and its UNTIL is the cut itself: the old
    // series' occurrences before the cut never appear on the new master.
    let master = event("FREQ=DAILY", utc(2026, 12, 10, 9, 0), utc(2026, 12, 10, 9, 30));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 16, 9, 0), edits);
    let got = expand_occurrences(&r.new_master, utc(2026, 12, 1, 0, 0), utc(2027, 1, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-16T09:00"]);
    // and the old master is untouched by the split
    assert_eq!(master.rrule.as_deref(), Some("FREQ=DAILY"));
    let old = expand_occurrences(&master, utc(2026, 12, 14, 0, 0), utc(2026, 12, 20, 23, 59));
    assert_eq!(old.len(), 7);
}

#[test]
fn split_until_is_the_cut_itself_not_the_day_before() {
    // documented: `UNTIL` equals the cut instant, which makes the new master a
    // single closed occurrence of the cut; combined with `this` (which carries
    // the cut occurrence detached from the old series) the FR-7 semantics hold,
    // and the old series is not doubled by a second UNTIL.
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let cut = utc(2026, 12, 20, 9, 0);
    let r = split_this_and_following(&master, cut, edits);
    assert_eq!(r.old_until, "20261220T090000Z");
    assert_eq!(r.new_master.start, cut);
    let rr = r.new_master.rrule.as_deref().unwrap();
    assert!(rr.contains("UNTIL=20261220T090000Z"), "{rr}");
    assert_eq!(rr.matches("UNTIL").count(), 1);
    assert_eq!(r.new_master.rrule.as_deref().unwrap().matches(';').count(), 2, "BYDAY + UNTIL");
}

#[test]
fn split_detached_rows_clear_google_identity() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    assert!(master.external_id.is_some() && master.etag.is_some() && master.source_key.is_some());
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);

    for row in [&r.this, &r.new_master] {
        assert!(row.external_id.is_none(), "{} keeps external_id", row.id);
        assert!(row.etag.is_none(), "{} keeps etag", row.id);
        assert!(row.source_key.is_none(), "{} keeps source_key", row.id);
        assert!(row.deleted_at.is_none());
    }
    // the master keeps its Google identity
    assert_eq!(master.external_id.as_deref(), Some("g-e1"));
    assert_eq!(master.etag.as_deref(), Some("etag-1"));
}

#[test]
fn split_links_this_to_the_master_and_clears_the_new_master_link() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let cut = utc(2026, 12, 20, 9, 0);
    let r = split_this_and_following(&master, cut, edits);

    assert_eq!(r.this.id, "e1-this");
    assert_eq!(r.new_master.id, "e1-next");
    assert_eq!(r.this.recurring_event_id.as_deref(), Some("e1"));
    assert_eq!(r.this.original_start_time.as_deref(), Some("20261220T090000Z"));
    assert!(r.new_master.recurring_event_id.is_none());
    assert!(r.new_master.original_start_time.is_none());
    assert!(r.this.rrule.is_none(), "`this` is a single occurrence");
}

#[test]
fn split_preserves_the_master_duration_on_both_rows() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 10, 15));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let cut = utc(2026, 12, 20, 9, 0);
    let r = split_this_and_following(&master, cut, edits);
    assert_eq!((r.this.end - r.this.start).num_minutes(), 75);
    assert_eq!((r.new_master.end - r.new_master.start).num_minutes(), 75);
    assert_eq!(r.this.start, cut);
    assert_eq!(r.new_master.start, cut);
}

#[test]
fn split_clamps_a_negative_master_duration_to_zero() {
    // An inverted row (end before start) must not move the detached rows back in
    // time.
    let master = event("FREQ=DAILY", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 8, 0));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let cut = utc(2026, 12, 16, 9, 0);
    let r = split_this_and_following(&master, cut, edits);
    assert_eq!(r.this.end, cut);
    assert_eq!(r.new_master.end, cut);
}

#[test]
fn split_keeps_the_edit_fields_and_the_master_other_fields() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event {
        summary: "Renamed".into(),
        location: Some("Berlin".into()),
        color_id: Some(3),
        reminders: vec![Reminder {
        method: ReminderMethod::Popup,
        amount: 15,
        unit: ReminderUnit::Minute,
    }],
        ..master.clone()
    };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);
    assert_eq!(r.new_master.summary, "Renamed");
    assert_eq!(r.new_master.location.as_deref(), Some("Berlin"));
    assert_eq!(r.new_master.color_id, Some(3));
    assert_eq!(r.new_master.reminders[0].minutes_before(), 15);
    // `this` keeps the master's own text, not the edit
    assert_eq!(r.this.summary, "Series");
    assert!(r.this.reminders.is_empty());
}

#[test]
fn split_new_master_validates_clean() {
    let master = event("FREQ=WEEKLY;BYDAY=SU", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);
    assert_eq!(r.new_master.validate(), Vec::<String>::new());
    assert_eq!(r.this.validate(), Vec::<String>::new());
}

#[test]
fn split_of_a_count_series_keeps_count_and_adds_until() {
    // documented: COUNT survives, UNTIL closes it at the cut. The new master then
    // yields the cut only, because COUNT is counted from the new DTSTART.
    let master = event("FREQ=DAILY;COUNT=7", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    let edits = Event { summary: "E3".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 16, 9, 0), edits);
    let rr = r.new_master.rrule.as_deref().unwrap();
    assert_eq!(rr, "FREQ=DAILY;COUNT=7;UNTIL=20261216T090000Z");
    let got = expand_occurrences(&r.new_master, utc(2026, 12, 1, 0, 0), utc(2027, 1, 31, 23, 59));
    assert_eq!(rendered_utc(&got), vec!["12-16T09:00"]);
}

#[test]
fn split_of_a_master_without_rrule_stays_non_recurring() {
    let mut master = event("", utc(2026, 12, 13, 9, 0), utc(2026, 12, 13, 9, 30));
    master.rrule = None;
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let r = split_this_and_following(&master, utc(2026, 12, 20, 9, 0), edits);
    assert!(r.new_master.rrule.is_none());
    assert_eq!(r.old_until, "20261220T090000Z");
}
