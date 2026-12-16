//! SCRATCH exploration round 2 (temporary).
use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use gcalendar_core::policy::day_bounds;
use gcalendar_core::recurrence::occurrence_starts;

fn n(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d)
        .unwrap()
        .and_hms_opt(h, mi, 0)
        .unwrap()
}

fn show(label: &str, rule: &str, d0: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime) {
    let v = occurrence_starts(rule, d0, from, to);
    let s: Vec<String> = v.iter().map(|d| d.format("%Y-%m-%dT%H:%M").to_string()).collect();
    println!("E2 {label}: rule={rule} -> n={} {s:?}", v.len());
}

#[test]
fn explore2() {
    let wide_from = n(2026, 1, 1, 0, 0);
    let wide_to = n(2027, 12, 31, 23, 59);

    show("COUNT7 + UNTIL earlier", "FREQ=DAILY;COUNT=7;UNTIL=20261217T090000Z", n(2026, 12, 13, 9, 0), wide_from, wide_to);
    show("UNTIL date-only", "FREQ=DAILY;UNTIL=20261220", n(2026, 12, 15, 9, 0), wide_from, wide_to);
    show("UNTIL with T000000Z", "FREQ=DAILY;UNTIL=20261220T000000Z", n(2026, 12, 15, 9, 0), wide_from, wide_to);
    show("UNTIL before dtstart", "FREQ=DAILY;UNTIL=20261210T090000Z", n(2026, 12, 15, 9, 0), wide_from, wide_to);
    show("UNTIL lowercase", "FREQ=DAILY;until=20261218T090000Z", n(2026, 12, 15, 9, 0), wide_from, wide_to);
    show("INTERVAL=0", "FREQ=DAILY;INTERVAL=0", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 25, 0, 0));
    show("INTERVAL=1 COUNT=-1", "FREQ=DAILY;COUNT=-1", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 25, 0, 0));
    show("RRULE: prefix", "RRULE:FREQ=DAILY;COUNT=3", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2027, 1, 1, 0, 0));
    show("DTSTART in rule string", "DTSTART:20261215T090000Z\nRRULE:FREQ=DAILY;COUNT=2", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2027, 1, 1, 0, 0));

    // weekly BYDAY quirks
    show("BYDAY order WE,MO dtstart Sun", "FREQ=WEEKLY;BYDAY=WE,MO", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2026, 12, 31, 23, 59));
    show("BYDAY=MO dtstart Sun only-that-day window", "FREQ=WEEKLY;BYDAY=MO", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2026, 12, 13, 23, 59));
    show("BYDAY=SU window starts mid-window-day", "FREQ=WEEKLY;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 10, 0), n(2026, 12, 20, 0, 0));
    show("weekly INTERVAL=2 BYDAY=MO,WE dtstart Sun", "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2027, 2, 28, 23, 59));
    show("weekly WKST=MO BYDAY=SU", "FREQ=WEEKLY;WKST=MO;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2027, 2, 28, 23, 59));

    // monthly / yearly byday
    show("monthly BYDAY=-1FR (last Friday)", "FREQ=MONTHLY;BYDAY=-1FR", n(2026, 1, 30, 9, 0), n(2026, 1, 1, 0, 0), n(2026, 6, 30, 23, 59));
    show("monthly BYDAY=1MO,3WE", "FREQ=MONTHLY;BYDAY=1MO,3WE", n(2026, 1, 5, 9, 0), n(2026, 1, 1, 0, 0), n(2026, 4, 30, 23, 59));
    show("monthly BYMONTHDAY=30 across Feb", "FREQ=MONTHLY;BYMONTHDAY=30", n(2026, 1, 30, 9, 0), n(2026, 1, 1, 0, 0), n(2027, 1, 31, 23, 59));
    show("monthly BYMONTHDAY=31 leap Feb 2028", "FREQ=MONTHLY;BYMONTHDAY=31", n(2028, 1, 31, 9, 0), n(2028, 1, 1, 0, 0), n(2028, 12, 31, 23, 59));
    show("yearly BYMONTH=2;BYMONTHDAY=29", "FREQ=YEARLY;BYMONTH=2;BYMONTHDAY=29", n(2024, 2, 29, 9, 0), n(2024, 1, 1, 0, 0), n(2037, 12, 31, 23, 59));
    show("yearly BYMONTH=2,8 BYMONTHDAY=15", "FREQ=YEARLY;BYMONTH=2,8;BYMONTHDAY=15", n(2026, 2, 15, 9, 0), n(2026, 1, 1, 0, 0), n(2028, 12, 31, 23, 59));
    show("yearly BYMONTHDAY=-1 (Dec 31)", "FREQ=YEARLY;BYMONTHDAY=-1", n(2026, 12, 31, 9, 0), n(2026, 1, 1, 0, 0), n(2030, 12, 31, 23, 59));
    show("daily count 1005 window late", "FREQ=DAILY;COUNT=1005", n(2024, 1, 1, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("daily count 1000 window late", "FREQ=DAILY;COUNT=1000", n(2024, 1, 1, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("daily dtstart 2024 window 2026 (unclosed)", "FREQ=DAILY", n(2024, 1, 1, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("weekly dtstart 2024 window 2026 (unclosed)", "FREQ=WEEKLY;BYDAY=SU", n(2024, 1, 7, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("monthly dtstart 2020 window 2026", "FREQ=MONTHLY;BYMONTHDAY=15", n(2020, 1, 15, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    show("yearly dtstart 1990 window 2026", "FREQ=YEARLY", n(1990, 12, 15, 9, 0), n(2026, 1, 1, 0, 0), n(2030, 12, 31, 23, 59));
    show("from>to window", "FREQ=DAILY", n(2026, 12, 15, 9, 0), n(2026, 12, 20, 0, 0), n(2026, 12, 10, 0, 0));
    show("interval 31 daily crosses month+year", "FREQ=DAILY;INTERVAL=31", n(2026, 12, 31, 9, 0), n(2026, 12, 1, 0, 0), n(2027, 3, 31, 23, 59));

    // tz: skipped calendar day
    println!("E2 apia 2011-12-30 {:?}", day_bounds(Some("Pacific/Apia"), NaiveDate::from_ymd_opt(2011, 12, 30).unwrap()));
    println!("E2 apia 2011-12-31 {:?}", day_bounds(Some("Pacific/Apia"), NaiveDate::from_ymd_opt(2011, 12, 31).unwrap()));
    println!("E2 berlin 2026-03-29 start/dur {:?}", {
        let (a, b) = day_bounds(Some("Europe/Berlin"), NaiveDate::from_ymd_opt(2026, 3, 29).unwrap());
        (a, b, (b - a).num_minutes())
    });
    println!("E2 berlin 2026-10-25 start/dur {:?}", {
        let (a, b) = day_bounds(Some("Europe/Berlin"), NaiveDate::from_ymd_opt(2026, 10, 25).unwrap());
        (a, b, (b - a).num_minutes())
    });
    println!("E2 tz offsets {:?} {:?}",
        day_bounds(Some("Europe/Dublin"), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()),
        day_bounds(Some("America/Sao_Paulo"), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()));
    println!("E2 tz numeric {:?}", day_bounds(Some("+02:00"), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()));
    println!("E2 tz 'Etc/UTC' {:?}", day_bounds(Some("Etc/UTC"), NaiveDate::from_ymd_opt(2026, 12, 15).unwrap()));
    println!("E2 tz 'Europe/Kyiv' summer {:?}", day_bounds(Some("Europe/Kyiv"), NaiveDate::from_ymd_opt(2026, 7, 1).unwrap()));

    // rfc3339 parsing behaviour of core's parse_naive (via expand)
    let dt: DateTime<Utc> = Utc.with_ymd_and_hms(2026, 12, 13, 9, 0, 0).unwrap();
    println!("E2 rfc3339 parse ok: {:?}", DateTime::parse_from_rfc3339("2026-12-20T09:00:00Z").map(|d| d.naive_utc()));
    println!("E2 basic parse via rfc3339: {:?}", DateTime::parse_from_rfc3339("20261220T090000Z"));
    let _ = dt;
}
