//! SCRATCH exploration (temporary): prints actual expander behaviour.
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use gcalendar_core::models::*;
use gcalendar_core::policy::{day_bounds, local_date, local_naive};
use gcalendar_core::recurrence::{expand_occurrences, occurrence_starts, split_this_and_following};

fn n(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
}

fn u(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

fn ev(rrule: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Event {
    Event {
        id: "e".into(),
        account_id: "a".into(),
        calendar_id: "c".into(),
        external_id: Some("g".into()),
        source_key: Some("sk".into()),
        summary: "S".into(),
        description: None,
        location: Some("Berlin, Hauptbahnhof".into()),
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
        etag: Some("etag".into()),
        deleted_at: None,
    }
}

fn show(label: &str, rule: &str, d0: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime) {
    let v = occurrence_starts(rule, d0, from, to);
    let s: Vec<String> = v.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect();
    println!("EXPLORE {label}: rule={rule} d0={} window={}..{} -> n={} {s:?}",
        d0.format("%Y-%m-%dT%H:%M"), from.format("%Y-%m-%d"), to.format("%Y-%m-%d"), v.len());
}

#[test]
fn explore() {
    // --- weekly BYDAY
    show("weekly multi BYDAY", "FREQ=WEEKLY;BYDAY=MO,WE,FR", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2026, 12, 31, 23, 59));
    show("weekly interval 2 SU", "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2027, 2, 28, 23, 59));
    show("weekly interval 3 no BYDAY (dtstart Sun)", "FREQ=WEEKLY;INTERVAL=3", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2027, 5, 1, 0, 0));
    show("weekly interval 2 across month", "FREQ=WEEKLY;INTERVAL=2;BYDAY=TU", n(2026, 12, 22, 7, 30), n(2026, 12, 1, 0, 0), n(2027, 3, 31, 23, 59));

    // --- monthly
    show("monthly BYMONTHDAY=31 from Jan 31", "FREQ=MONTHLY;BYMONTHDAY=31", n(2026, 1, 31, 10, 0), n(2026, 1, 1, 0, 0), n(2027, 1, 31, 23, 59));
    show("monthly INTERVAL=2 BYMONTHDAY=31", "FREQ=MONTHLY;INTERVAL=2;BYMONTHDAY=31", n(2026, 1, 31, 10, 0), n(2026, 1, 1, 0, 0), n(2027, 6, 30, 23, 59));
    show("monthly BYMONTHDAY=-1 (last day)", "FREQ=MONTHLY;BYMONTHDAY=-1", n(2026, 1, 31, 10, 0), n(2026, 1, 1, 0, 0), n(2026, 6, 30, 23, 59));
    show("monthly BYMONTHDAY=15 INTERVAL=5", "FREQ=MONTHLY;INTERVAL=5;BYMONTHDAY=15", n(2026, 12, 15, 6, 0), n(2026, 12, 1, 0, 0), n(2028, 1, 1, 0, 0));
    show("monthly INTERVAL=13 crosses year", "FREQ=MONTHLY;INTERVAL=13", n(2026, 12, 31, 0, 0), n(2026, 12, 1, 0, 0), n(2029, 1, 1, 0, 0));

    // --- daily
    show("daily plain", "FREQ=DAILY", n(2026, 12, 15, 8, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 20, 23, 59));
    show("daily INTERVAL=3 crosses year", "FREQ=DAILY;INTERVAL=3", n(2026, 12, 30, 8, 0), n(2026, 12, 1, 0, 0), n(2027, 1, 20, 23, 59));

    // --- yearly
    show("yearly plain", "FREQ=YEARLY", n(2026, 12, 15, 8, 0), n(2026, 1, 1, 0, 0), n(2032, 12, 31, 23, 59));
    show("yearly Feb29 leap", "FREQ=YEARLY", n(2024, 2, 29, 8, 0), n(2024, 1, 1, 0, 0), n(2033, 12, 31, 23, 59));
    show("yearly BYMONTH=12;BYMONTHDAY=25", "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=25", n(2026, 12, 25, 12, 0), n(2026, 1, 1, 0, 0), n(2030, 12, 31, 23, 59));
    show("yearly INTERVAL=2", "FREQ=YEARLY;INTERVAL=2", n(2026, 12, 15, 8, 0), n(2026, 1, 1, 0, 0), n(2035, 12, 31, 23, 59));

    // --- COUNT / UNTIL
    show("COUNT=5 window shifted", "FREQ=DAILY;COUNT=5", n(2026, 12, 15, 8, 0), n(2026, 12, 18, 0, 0), n(2026, 12, 31, 23, 59));
    show("COUNT=5 window before start", "FREQ=DAILY;COUNT=5", n(2026, 12, 15, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 10, 23, 59));
    show("UNTIL inclusive same time", "FREQ=DAILY;UNTIL=20261220T090000Z", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 31, 23, 59));
    show("UNTIL just before occurrence time", "FREQ=DAILY;UNTIL=20261220T085959Z", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 31, 23, 59));
    show("UNTIL date-only", "FREQ=DAILY;UNTIL=20261220", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 31, 23, 59));
    show("UNTIL mid-day of last day", "FREQ=WEEKLY;BYDAY=MO,WE,FR;UNTIL=20261216T120000Z", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2026, 12, 31, 23, 59));
    show("COUNT=1", "FREQ=DAILY;COUNT=1", n(2026, 12, 15, 8, 0), n(2026, 12, 15, 0, 0), n(2027, 1, 1, 0, 0));
    show("COUNT=0", "FREQ=DAILY;COUNT=0", n(2026, 12, 15, 8, 0), n(2026, 12, 15, 0, 0), n(2027, 1, 1, 0, 0));

    // --- OCCURRENCE_LIMIT
    show("daily beyond 1000 occurrences", "FREQ=DAILY", n(2020, 1, 1, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("daily within 1000 occurrences", "FREQ=DAILY", n(2024, 1, 1, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("window entirely before dtstart", "FREQ=DAILY", n(2026, 12, 15, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 14, 23, 59));
    show("window starts exactly at dtstart", "FREQ=WEEKLY;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 9, 0), n(2026, 12, 13, 9, 0));
    show("invalid rule", "NOT-A-RULE", n(2026, 12, 15, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("empty rule", "", n(2026, 12, 15, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("FREQ only invalid", "FREQ=WEEKLY;BYDAY=XX", n(2026, 12, 15, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("lowercase rrule", "freq=daily;count=3", n(2026, 12, 15, 8, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));

    // --- expand_occurrences with EXDATE/RDATE
    let e1 = Event {
        exdates: vec!["20261220T090000Z".into(), "20261227T090000Z".into()],
        rdates: vec!["20261222T090000Z".into(), "20261222T090000Z".into(), "20261231T235900Z".into(), "20270110T090000Z".into(), "20261220T090000Z".into()],
        ..ev("FREQ=WEEKLY;BYDAY=SU", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 9, 30))
    };
    let s = expand_occurrences(&e1, u(2026, 12, 13, 0, 0), u(2026, 12, 31, 23, 59));
    println!("EXPLORE exdate/rdate: {:?}", s.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>());

    let e2 = Event { exdates: vec!["20261220".into()], ..ev("FREQ=WEEKLY;BYDAY=SU", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 9, 30)) };
    let s2 = expand_occurrences(&e2, u(2026, 12, 13, 0, 0), u(2026, 12, 31, 23, 59));
    println!("EXPLORE exdate date-only: {:?}", s2.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>());

    let e3 = Event { rdates: vec!["20261213T090000Z".into()], ..ev("FREQ=WEEKLY;BYDAY=SU", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 9, 30)) };
    let s3 = expand_occurrences(&e3, u(2026, 12, 13, 0, 0), u(2026, 12, 31, 23, 59));
    println!("EXPLORE rdate duplicating existing: {:?}", s3.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>());

    // all-day, tz-bearing event
    let e4 = Event {
        all_day: true,
        start_timezone: Some("Europe/Berlin".into()),
        end_timezone: Some("Europe/Berlin".into()),
        ..ev("FREQ=DAILY;COUNT=3", u(2026, 12, 13, 0, 0), u(2026, 12, 15, 0, 0))
    };
    let s4 = expand_occurrences(&e4, u(2026, 12, 12, 0, 0), u(2026, 12, 20, 0, 0));
    println!("EXPLORE all_day tz: {:?}", s4);

    // --- split
    let master = ev("FREQ=WEEKLY;BYDAY=SU", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 9, 30));
    let cut = u(2026, 12, 20, 9, 0);
    let edits = Event { summary: "Edited".into(), ..master.clone() };
    let r = split_this_and_following(&master, cut, edits);
    println!("EXPLORE split old_until={}", r.old_until);
    println!("EXPLORE split this id={} rrule={:?} start={} end={} ext={:?} etag={:?} src={:?} rec={:?} orig={:?}",
        r.this.id, r.this.rrule, r.this.start, r.this.end, r.this.external_id, r.this.etag, r.this.source_key, r.this.recurring_event_id, r.this.original_start_time);
    println!("EXPLORE split next id={} rrule={:?} start={} end={} ext={:?} etag={:?} rec={:?} orig={:?}",
        r.new_master.id, r.new_master.rrule, r.new_master.start, r.new_master.end, r.new_master.external_id, r.new_master.etag, r.new_master.recurring_event_id, r.new_master.original_start_time);
    let nm_starts = expand_occurrences(&r.new_master, u(2026, 12, 1, 0, 0), u(2027, 12, 31, 23, 59));
    println!("EXPLORE split next expansion: {:?}", nm_starts.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>());

    // split with an existing UNTIL in the master rule
    let m2 = ev("FREQ=WEEKLY;BYDAY=SU;UNTIL=20261231T090000Z", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 9, 30));
    let r2 = split_this_and_following(&m2, cut, Event { summary: "E2".into(), ..m2.clone() });
    println!("EXPLORE split existing UNTIL next rrule={:?}", r2.new_master.rrule);

    // split a COUNT series
    let m3 = ev("FREQ=DAILY;COUNT=7", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 9, 30));
    let r3 = split_this_and_following(&m3, cut, Event { summary: "E3".into(), ..m3.clone() });
    println!("EXPLORE split COUNT next rrule={:?}", r3.new_master.rrule);
    let nm3 = expand_occurrences(&r3.new_master, u(2026, 12, 1, 0, 0), u(2027, 1, 31, 23, 59));
    println!("EXPLORE split COUNT next expansion: {:?}", nm3.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>());

    // split with an explicit new rrule in edits
    let r4 = split_this_and_following(&master, cut, Event { rrule: Some("FREQ=MONTHLY;BYMONTHDAY=1".into()), ..master.clone() });
    println!("EXPLORE split explicit rrule next={:?}", r4.new_master.rrule);

    // split with zero/negative duration master
    let m5 = ev("FREQ=DAILY", u(2026, 12, 13, 9, 0), u(2026, 12, 13, 8, 0));
    let r5 = split_this_and_following(&m5, cut, Event { rrule: None, ..m5.clone() });
    println!("EXPLORE split negative duration: this.end={} next.rrule={:?}", r5.this.end, r5.new_master.rrule);

    // --- policy / tz
    for tz in ["UTC", "Europe/Berlin", "America/New_York", "Asia/Tokyo", "Europe/Kyiv", "Mars/Nicosia", ""] {
        let at = u(2026, 12, 15, 23, 30);
        println!("EXPLORE tz {tz}: local_naive={} local_date={}", local_naive(Some(tz), &at), local_date(Some(tz), &at));
        let d = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        println!("  day_bounds({tz}) = {:?}", day_bounds(Some(tz), d));
    }
    println!("EXPLORE bounds Berlin 3/29 {:?}", day_bounds(Some("Europe/Berlin"), NaiveDate::from_ymd_opt(2026, 3, 29).unwrap()));
    println!("EXPLORE bounds Berlin 10/25 {:?}", day_bounds(Some("Europe/Berlin"), NaiveDate::from_ymd_opt(2026, 10, 25).unwrap()));
    println!("EXPLORE bounds NY 3/8 {:?}", day_bounds(Some("America/New_York"), NaiveDate::from_ymd_opt(2026, 3, 8).unwrap()));
    println!("EXPLORE bounds NY 11/1 {:?}", day_bounds(Some("America/New_York"), NaiveDate::from_ymd_opt(2026, 11, 1).unwrap()));
    println!("EXPLORE bounds Tokyo {:?}", day_bounds(Some("Asia/Tokyo"), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()));
    println!("EXPLORE bounds UTC {:?}", day_bounds(None, NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()));
    let nonexistent = u(2026, 3, 29, 1, 0);
    println!("EXPLORE local_naive gap Berlin {:?}", local_naive(Some("Europe/Berlin"), &nonexistent));

    // --- validate
    let mut v = ev("FREQ=DAILY", u(2026, 12, 15, 9, 0), u(2026, 12, 17, 9, 0));
    v.all_day = true;
    println!("EXPLORE validate multi-day all_day: {:?}", v.validate());
    v.summary = "   ".into();
    println!("EXPLORE validate whitespace summary: {:?}", v.validate());
    let mk = |a: i64| Reminder { method: ReminderMethod::Popup, amount: a, unit: ReminderUnit::Minute };
    let mut v2 = ev("FREQ=DAILY", u(2026, 12, 15, 9, 0), u(2026, 12, 15, 10, 0));
    v2.reminders = vec![mk(40320)];
    println!("EXPLORE validate reminder 40320: {:?}", v2.validate());
    v2.reminders = vec![mk(40321)];
    println!("EXPLORE validate reminder 40321: {:?}", v2.validate());
    v2.reminders = vec![mk(-1)];
    println!("EXPLORE validate reminder -1: {:?}", v2.validate());
    v2.reminders = (0..5).map(|i| mk(i)).collect();
    println!("EXPLORE validate 5 reminders: {:?}", v2.validate());
    v2.reminders = (0..6).map(|i| mk(i)).collect();
    println!("EXPLORE validate 6 reminders: {:?}", v2.validate());
    v2.reminders = vec![];
    v2.color_id = Some(0);
    println!("EXPLORE validate color 0: {:?}", v2.validate());
    v2.color_id = Some(12);
    println!("EXPLORE validate color 12: {:?}", v2.validate());
    v2.color_id = None;
    v2.start = u(2026, 12, 15, 10, 0);
    v2.end = u(2026, 12, 15, 10, 0);
    println!("EXPLORE validate zero-length: {:?}", v2.validate());
    v2.end = u(2026, 12, 15, 9, 59);
    println!("EXPLORE validate end<start: {:?}", v2.validate());

    // maps_url
    let mut v3 = ev("FREQ=DAILY", u(2026, 12, 15, 9, 0), u(2026, 12, 15, 10, 0));
    v3.location = Some("Tokyo 東京 スカイツリー".into());
    println!("EXPLORE maps_url utf8: {}", v3.maps_url().unwrap());
    v3.location = Some("  ".into());
    println!("EXPLORE maps_url blank: {:?}", v3.maps_url());
    v3.location = None;
    println!("EXPLORE maps_url none: {:?}", v3.maps_url());
    v3.location = Some("Hauptbahnhof & Südsteg".into());
    println!("EXPLORE maps_url amp: {}", v3.maps_url().unwrap());
}
