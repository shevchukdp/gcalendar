use chrono::{NaiveDate, NaiveDateTime};

fn parse_naive(s: &str) -> Option<NaiveDateTime> {
    let s = s.trim().trim_end_matches('Z');
    NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%S")
        .or_else(|_| {
            NaiveDate::parse_from_str(s, "%Y%m%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap())
        })
        .ok()
}

#[test]
fn probe_parse_naive() {
    for s in [
        "20261220T090000Z",
        "20261220T090000",
        "20261220",
        "2026-12-20T09:00:00Z",
        "2026-12-20T09:00:00",
        "2026-12-20T09:00:00+02:00",
        " 20261220T090000z ",
        "2026-12-22T09:00:00Z",
        "2026-12-16T07:00:00Z",
        "",
        "garbage",
    ] {
        println!("PARSE {s:?} -> {:?}", parse_naive(s));
    }
}
