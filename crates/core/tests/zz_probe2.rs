use chrono::{DateTime, NaiveDate, NaiveDateTime, TimeZone, Utc};
use rrule::{RRule, RRuleSet, Tz, Unvalidated};

const LIMIT: u16 = 1000;

fn n(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
    NaiveDate::from_ymd_opt(y, mo, d).unwrap().and_hms_opt(h, mi, 0).unwrap()
}

/// Candidate implementation: bound generation with after/before.
fn fixed(rule: &str, first_start: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime) -> Vec<NaiveDateTime> {
    let Ok(rr) = rule.trim().parse::<RRule<Unvalidated>>() else {
        return vec![first_start];
    };
    let dt_start = Tz::UTC.from_utc_datetime(&first_start);
    let Ok(validated) = rr.validate(dt_start) else {
        return vec![first_start];
    };
    let set = RRuleSet::new(dt_start)
        .rrule(validated)
        .after(Tz::UTC.from_utc_datetime(&from))
        .before(Tz::UTC.from_utc_datetime(&to));
    let result = set.all(LIMIT);
    let mut out: Vec<NaiveDateTime> = result.dates.iter().map(|d| d.naive_utc()).collect();
    if out.is_empty() && first_start >= from && first_start <= to {
        out.push(first_start);
    }
    out.sort();
    out
}

fn cmp(label: &str, rule: &str, d0: NaiveDateTime, from: NaiveDateTime, to: NaiveDateTime) {
    let a = gcalendar_core::recurrence::occurrence_starts(rule, d0, from, to);
    let b = fixed(rule, d0, from, to);
    let fmt = |v: &[NaiveDateTime]| v.iter().map(|d| d.format("%y-%m-%dT%H:%M").to_string()).collect::<Vec<_>>().join(",");
    let verdict = if a == b { "SAME" } else { "CHANGED" };
    println!("DIFF {label}: old(n={}) [{}] | new(n={}) [{}] {verdict}", a.len(), fmt(&a), b.len(), fmt(&b));
}

#[test]
fn probe_fixed() {
    let w = |a: NaiveDateTime, b: NaiveDateTime| (a, b);
    let (f1, t1) = w(n(2026, 12, 13, 0, 0), n(2026, 12, 28, 0, 0));
    cmp("core test weekly SU", "FREQ=WEEKLY;BYDAY=SU", n(2026, 12, 13, 9, 0), f1, t1);
    cmp("core test daily COUNT5", "FREQ=DAILY;COUNT=5", n(2026, 12, 15, 8, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("core test exdate", "FREQ=WEEKLY;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("daily 2024 -> Dec2026 window", "FREQ=DAILY", n(2024, 1, 1, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("daily 2020 -> Dec2026 window", "FREQ=DAILY", n(2020, 1, 1, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("weekly 2024 -> Dec2026", "FREQ=WEEKLY;BYDAY=SU", n(2024, 1, 7, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("monthly 2020 -> Dec2026", "FREQ=MONTHLY;BYMONTHDAY=15", n(2020, 1, 15, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("count 1005 late window", "FREQ=DAILY;COUNT=1005", n(2024, 1, 1, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("window before dtstart", "FREQ=DAILY", n(2026, 12, 15, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 14, 23, 59));
    cmp("window == dtstart", "FREQ=WEEKLY;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 9, 0), n(2026, 12, 13, 9, 0));
    cmp("window mid-day of anchor", "FREQ=WEEKLY;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 10, 0), n(2026, 12, 20, 0, 0));
    cmp("MIN..MAX window", "FREQ=DAILY;COUNT=3", n(2026, 12, 15, 9, 0), DateTime::<Utc>::MIN_UTC.naive_utc(), DateTime::<Utc>::MAX_UTC.naive_utc());
    cmp("MIN..MAX daily unclosed", "FREQ=DAILY", n(2026, 12, 15, 9, 0), DateTime::<Utc>::MIN_UTC.naive_utc(), DateTime::<Utc>::MAX_UTC.naive_utc());
    cmp("MIN..MAX yearly", "FREQ=YEARLY", n(2026, 12, 15, 9, 0), DateTime::<Utc>::MIN_UTC.naive_utc(), DateTime::<Utc>::MAX_UTC.naive_utc());
    cmp("until date-only invalid", "FREQ=DAILY;UNTIL=20261220", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("until inclusive", "FREQ=DAILY;UNTIL=20261220T090000Z", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("interval 2 SU", "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2027, 2, 28, 23, 59));
    cmp("monthly 31st", "FREQ=MONTHLY;BYMONTHDAY=31", n(2026, 1, 31, 10, 0), n(2026, 1, 1, 0, 0), n(2027, 1, 31, 23, 59));
    cmp("yearly leap feb29", "FREQ=YEARLY", n(2024, 2, 29, 8, 0), n(2024, 1, 1, 0, 0), n(2033, 12, 31, 23, 59));
    cmp("from>to", "FREQ=DAILY", n(2026, 12, 15, 9, 0), n(2026, 12, 20, 0, 0), n(2026, 12, 10, 0, 0));
    cmp("invalid", "NOT-A-RULE", n(2026, 12, 15, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("empty", "", n(2026, 12, 15, 9, 0), n(2026, 12, 1, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("count until both", "FREQ=DAILY;COUNT=7;UNTIL=20261217T090000Z", n(2026, 12, 13, 9, 0), n(2026, 1, 1, 0, 0), n(2027, 12, 31, 23, 59));
    cmp("count0", "FREQ=DAILY;COUNT=0", n(2026, 12, 15, 9, 0), n(2026, 12, 15, 0, 0), n(2027, 1, 1, 0, 0));
    cmp("BYDAY multi", "FREQ=WEEKLY;BYDAY=MO,WE,FR", n(2026, 12, 13, 9, 0), n(2026, 12, 13, 0, 0), n(2026, 12, 31, 23, 59));
    cmp("monthly last friday", "FREQ=MONTHLY;BYDAY=-1FR", n(2026, 1, 30, 9, 0), n(2026, 1, 1, 0, 0), n(2026, 6, 30, 23, 59));
    cmp("yearly BYMONTH 2,8", "FREQ=YEARLY;BYMONTH=2,8;BYMONTHDAY=15", n(2026, 2, 15, 9, 0), n(2026, 1, 1, 0, 0), n(2028, 12, 31, 23, 59));
    cmp("daily interval 31", "FREQ=DAILY;INTERVAL=31", n(2026, 12, 31, 9, 0), n(2026, 12, 1, 0, 0), n(2027, 3, 31, 23, 59));
}
