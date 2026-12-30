//! DTO serde contract tests for Google Calendar v3 / Tasks v1 wire shapes
//! and their mapping into the core domain model.

use chrono::{Datelike, TimeZone, Timelike, Utc};
use gcalendar_core::models::{
    EventStatus, Provenance, ReminderMethod, ReminderUnit, TaskStatus, Visibility,
};
use gcalendar_google::dto::{GCalendarItem, GEvent, GReminders, GTask, GTaskList};
use gcalendar_google::{map_calendar, map_event, map_task, map_task_list};

fn ev(json: &str) -> GEvent {
    serde_json::from_str(json).expect("valid GEvent JSON")
}

// ---------- GEvent wire round-trip ----------

#[test]
fn timed_event_wire_fields_round_trip_camel_case() {
    let json = r#"{
        "id": "ev1",
        "etag": "\"etag-1\"",
        "summary": "Standup",
        "description": "daily",
        "location": "Kyiv",
        "status": "confirmed",
        "start": {"dateTime": "2026-12-15T09:00:00+02:00", "timeZone": "Europe/Kyiv"},
        "end": {"dateTime": "2026-12-15T09:15:00+02:00", "timeZone": "Europe/Kyiv"},
        "recurrence": ["RRULE:FREQ=DAILY;COUNT=5"],
        "exDate": ["2026-12-16T07:00:00Z"],
        "rDate": ["2026-12-20T07:00:00Z"],
        "recurringEventId": "master-1",
        "series": {"eventId": "master-1"},
        "originalStartTime": "2026-12-15T07:00:00Z",
        "reminders": {
            "useDefault": false,
            "overrides": [
                {"method": "popup", "minutes": 10},
                {"method": "email", "minutes": 1440}
            ]
        },
        "attendees": [
            {"email": "a@b.c", "displayName": "A", "responseStatus": "accepted", "optional": true}
        ],
        "organizer": {"email": "org@b.c", "displayName": "Org"},
        "colorId": "7",
        "visibility": "public",
        "conferenceData": {
            "entryPoints": [
                {"entryPointType": "video", "uri": "https://meet.google.com/x", "label": "Meet"}
            ]
        }
    }"#;

    let g: GEvent = serde_json::from_str(json).unwrap();
    let v = serde_json::to_value(&g).unwrap();

    // camelCase wire names on re-serialization.
    assert_eq!(v["recurringEventId"], "master-1");
    assert_eq!(v["originalStartTime"], "2026-12-15T07:00:00Z");
    assert_eq!(v["reminders"]["useDefault"], false);
    assert_eq!(v["reminders"]["overrides"][0]["method"], "popup");
    assert_eq!(v["reminders"]["overrides"][1]["minutes"], 1440);
    assert_eq!(v["attendees"][0]["displayName"], "A");
    assert_eq!(v["attendees"][0]["responseStatus"], "accepted");
    assert_eq!(v["conferenceData"]["entryPoints"][0]["entryPointType"], "video");
    assert_eq!(v["start"]["timeZone"], "Europe/Kyiv");
    assert_eq!(v["colorId"], "7");

    // A full serde round-trip preserves the typed structure.
    let g2: GEvent = serde_json::from_value(v).unwrap();
    assert_eq!(g2.id.as_deref(), Some("ev1"));
    assert_eq!(g2.recurrence, vec!["RRULE:FREQ=DAILY;COUNT=5"]);
    assert_eq!(g2.ex_date, vec!["2026-12-16T07:00:00Z"]);
    assert_eq!(g2.r_date, vec!["2026-12-20T07:00:00Z"]);
    assert_eq!(g2.reminders.as_ref().unwrap().overrides.len(), 2);
    assert_eq!(g2.series.as_ref().unwrap().event_id.as_deref(), Some("master-1"));
}

#[test]
fn minimal_event_defaults_missing_fields() {
    let g = ev(r#"{"id":"bare"}"#);
    assert_eq!(g.id.as_deref(), Some("bare"));
    assert!(g.summary.is_none());
    assert!(g.start.is_none());
    assert!(g.end.is_none());
    assert!(g.recurrence.is_empty());
    assert!(g.ex_date.is_empty());
    assert!(g.r_date.is_empty());
    assert!(g.attendees.is_empty());
    assert!(g.organizer.is_none());
    assert!(g.reminders.is_none());
    assert!(g.conference_data.is_none());
}

#[test]
fn all_day_event_uses_date_fields_not_datetime() {
    let g = ev(r#"{
        "id": "ad",
        "summary": "Holiday",
        "start": {"date": "2026-12-15"},
        "end": {"date": "2026-12-16"}
    }"#);
    let start = g.start.as_ref().unwrap();
    assert_eq!(start.date.as_deref(), Some("2026-12-15"));
    assert!(start.date_time.is_none());

    let e = map_event(&g, "a1", "c1", "l1");
    assert!(e.all_day);
    assert_eq!(e.start, Utc.with_ymd_and_hms(2026, 12, 15, 0, 0, 0).unwrap());
    assert_eq!(e.end, Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap());
    assert!(e.start_timezone.is_none());
    assert_eq!(e.id, "l1");
    assert_eq!(e.external_id.as_deref(), Some("ad"));
    assert_eq!(e.calendar_id, "c1");
    assert_eq!(e.account_id, "a1");
}

#[test]
fn multi_day_all_day_event_maps_exclusive_end() {
    let g = ev(r#"{
        "id": "trip",
        "summary": "Trip",
        "start": {"date": "2026-12-15"},
        "end": {"date": "2026-12-18"}
    }"#);
    let e = map_event(&g, "a1", "c1", "l1");
    assert!(e.all_day);
    assert_eq!(e.start.day(), 15);
    assert_eq!(e.end.day(), 18);
    assert_eq!((e.end - e.start).num_days(), 3);
}

#[test]
fn all_day_event_with_timezone_keeps_timezone() {
    let g = ev(r#"{
        "id": "ad-tz",
        "summary": "TZ all day",
        "start": {"date": "2026-12-15", "timeZone": "Europe/Kyiv"},
        "end": {"date": "2026-12-16", "timeZone": "Europe/Kyiv"}
    }"#);
    let e = map_event(&g, "a1", "c1", "l1");
    assert!(e.all_day);
    assert_eq!(e.start_timezone.as_deref(), Some("Europe/Kyiv"));
    assert_eq!(e.end_timezone.as_deref(), Some("Europe/Kyiv"));
}

#[test]
fn timed_event_without_tz_converts_offset_to_utc() {
    let g = ev(r#"{
        "id": "z",
        "summary": "Z",
        "start": {"dateTime": "2026-12-15T09:00:00+02:00"},
        "end": {"dateTime": "2026-12-15T09:30:00+02:00"}
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert!(!e.all_day);
    assert_eq!(e.start, Utc.with_ymd_and_hms(2026, 12, 15, 7, 0, 0).unwrap());
    assert_eq!(e.end, Utc.with_ymd_and_hms(2026, 12, 15, 7, 30, 0).unwrap());
    assert!(e.start_timezone.is_none());
}

#[test]
fn timed_event_with_timezone_field_and_iana_zone() {
    let g = ev(r#"{
        "id": "tz",
        "summary": "TZ",
        "start": {"dateTime": "2026-12-15T09:00:00+02:00", "timeZone": "Europe/Kyiv"},
        "end": {"dateTime": "2026-12-15T09:15:00+02:00", "timeZone": "Europe/Kyiv"}
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.start_timezone.as_deref(), Some("Europe/Kyiv"));
    assert_eq!(e.end_timezone.as_deref(), Some("Europe/Kyiv"));
    assert_eq!(e.start, Utc.with_ymd_and_hms(2026, 12, 15, 7, 0, 0).unwrap());
}

#[test]
fn date_time_tolerates_compact_offset_and_naive_forms() {
    let compact = ev(r#"{
        "id": "c", "start": {"dateTime": "2026-12-15T09:00:00+0200"}, "end": {"dateTime": "2026-12-15T10:00:00+0200"}
    }"#);
    let e = map_event(&compact, "a", "c", "l");
    assert_eq!(e.start, Utc.with_ymd_and_hms(2026, 12, 15, 7, 0, 0).unwrap());

    let naive = ev(r#"{
        "id": "n", "start": {"dateTime": "2026-12-15T09:00:00"}, "end": {"dateTime": "2026-12-15T10:00:00"}
    }"#);
    let e = map_event(&naive, "a", "c", "l");
    assert_eq!(e.start, Utc.with_ymd_and_hms(2026, 12, 15, 9, 0, 0).unwrap());
    assert!(!e.all_day);
}

#[test]
fn missing_end_defaults_to_start_plus_30_minutes() {
    let g = ev(r#"{"id":"x","start":{"dateTime":"2026-12-15T09:00:00Z"}}"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!((e.end - e.start).num_minutes(), 30);
}

#[test]
fn recurrence_rrule_exdate_rdate_and_series_mapping() {
    let g = ev(r#"{
        "id": "inst-2",
        "summary": "Recurring",
        "start": {"dateTime": "2026-12-15T09:00:00Z"},
        "end": {"dateTime": "2026-12-15T09:30:00Z"},
        "recurrence": ["RRULE:FREQ=WEEKLY;BYDAY=MO,WE", "EXDATE;TZID=Europe/Kyiv:20261216T090000"],
        "exDate": ["2026-12-16T09:00:00Z", "2026-12-23T09:00:00Z"],
        "rDate": ["2026-12-20T09:00:00+02:00"],
        "recurringEventId": "master",
        "originalStartTime": "2026-12-15T09:00:00Z"
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.rrule.as_deref(), Some("RRULE:FREQ=WEEKLY;BYDAY=MO,WE"));
    assert_eq!(e.exdates.len(), 2);
    assert_eq!(e.rdates, vec!["2026-12-20T09:00:00+02:00"]);
    assert_eq!(e.recurring_event_id.as_deref(), Some("master"));
    assert_eq!(e.source_key.as_deref(), Some("master"));
    assert_eq!(e.original_start_time.as_deref(), Some("2026-12-15T09:00:00Z"));
    assert!(e.is_recurring());
}

#[test]
fn series_event_id_takes_precedence_over_recurring_event_id() {
    let g = ev(r#"{
        "id": "x",
        "recurringEventId": "legacy-master",
        "series": {"eventId": "series-master"},
        "start": {"date": "2026-12-15"}
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.source_key.as_deref(), Some("series-master"));
    assert_eq!(e.recurring_event_id.as_deref(), Some("legacy-master"));
}

#[test]
fn event_without_recurrence_has_no_rrule() {
    let g = ev(r#"{"id":"x","start":{"date":"2026-12-15"}}"#);
    let e = map_event(&g, "a", "c", "l");
    assert!(e.rrule.is_none());
    assert!(e.exdates.is_empty());
    assert!(e.rdates.is_empty());
    assert!(e.source_key.is_none());
    assert!(!e.is_recurring());
}

#[test]
fn attendees_and_organizer_map() {
    let g = ev(r#"{
        "id": "m",
        "start": {"date": "2026-12-15"},
        "attendees": [
            {"email": "a@b.c", "displayName": "Alice", "responseStatus": "accepted", "optional": false},
            {"email": "b@b.c", "responseStatus": "needsAction"},
            {"email": "c@b.c", "optional": true}
        ],
        "organizer": {"email": "org@b.c", "displayName": "Org"}
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.attendees.len(), 3);
    assert_eq!(e.attendees[0].email, "a@b.c");
    assert_eq!(e.attendees[0].display_name.as_deref(), Some("Alice"));
    assert_eq!(e.attendees[0].response_status.as_deref(), Some("accepted"));
    assert!(!e.attendees[0].optional);
    assert_eq!(e.attendees[1].response_status.as_deref(), Some("needsAction"));
    assert!(!e.attendees[1].optional, "absent optional defaults to false");
    assert!(e.attendees[2].optional);
    assert_eq!(e.organizer.as_deref(), Some("org@b.c"));
}

#[test]
fn conference_data_video_entry_point_maps() {
    let g = ev(r#"{
        "id": "conf",
        "start": {"date": "2026-12-15"},
        "conferenceData": {
            "entryPoints": [
                {"entryPointType": "video", "uri": "https://meet.google.com/abc-defg-hij", "label": "meet.google.com/abc-defg-hij"},
                {"entryPointType": "phone", "uri": "tel:+1-555-0100", "label": "+1 555"},
                {"entryPointType": "video", "uri": "https://zoom.us/j/123", "label": null},
                {"entryPointType": "more", "uri": "https://meet.google.com/abc-defg-hij"}
            ]
        }
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.conferences.len(), 4);
    assert_eq!(e.conferences[0].entry_point, "https://meet.google.com/abc-defg-hij");
    assert_eq!(e.conferences[0].name, "meet.google.com/abc-defg-hij");
    // label falls back to entryPointType when absent
    assert_eq!(e.conferences[2].name, "video");
    assert_eq!(e.conferences[3].name, "more");
}

#[test]
fn conference_entry_without_uri_is_skipped() {
    let g = ev(r#"{
        "id": "conf",
        "start": {"date": "2026-12-15"},
        "conferenceData": {"entryPoints": [{"entryPointType": "video", "label": "No URI"}]}
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert!(e.conferences.is_empty());
}

#[test]
fn missing_label_and_type_defaults_to_conference_name() {
    let g = ev(r#"{
        "id": "conf",
        "start": {"date": "2026-12-15"},
        "conferenceData": {"entryPoints": [{"uri": "https://example.test/x"}]}
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.conferences.len(), 1);
    assert_eq!(e.conferences[0].name, "Conference");
}

#[test]
fn reminders_use_default_and_overrides_map() {
    let g = ev(r#"{
        "id": "r",
        "start": {"date": "2026-12-15"},
        "reminders": {
            "useDefault": false,
            "overrides": [
                {"method": "popup", "minutes": 5},
                {"method": "email", "minutes": 60},
                {"method": "EMAIL", "minutes": 1440},
                {"method": "something-else", "minutes": 0}
            ]
        }
    }"#);
    let rem: &GReminders = g.reminders.as_ref().unwrap();
    assert_eq!(rem.use_default, Some(false));
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.reminders.len(), 4);
    assert_eq!(e.reminders[0].method, ReminderMethod::Popup);
    assert_eq!(e.reminders[0].amount, 5);
    assert_eq!(e.reminders[0].unit, ReminderUnit::Minute);
    assert_eq!(e.reminders[1].method, ReminderMethod::Email);
    assert_eq!(e.reminders[1].amount, 60);
    assert_eq!(e.reminders[2].method, ReminderMethod::Email, "method match is case-insensitive");
    assert_eq!(e.reminders[3].method, ReminderMethod::Popup, "unknown method falls back to popup");
    assert_eq!(e.reminders[3].minutes_before(), 0);
}

#[test]
fn reminders_use_default_true_with_no_overrides_yields_empty_list() {
    let g = ev(r#"{"id":"r","start":{"date":"2026-12-15"},"reminders":{"useDefault":true}}"#);
    let e = map_event(&g, "a", "c", "l");
    // The wire flag is parsed by DTO but not carried into core Event.
    assert_eq!(g.reminders.as_ref().unwrap().use_default, Some(true));
    assert!(e.reminders.is_empty());
}

#[test]
fn event_without_reminders_has_empty_overrides() {
    let g = ev(r#"{"id":"r","start":{"date":"2026-12-15"}}"#);
    assert!(map_event(&g, "a", "c", "l").reminders.is_empty());
}

#[test]
fn status_visibility_color_mapping() {
    let cases = [
        ("confirmed", EventStatus::Confirmed),
        ("tentative", EventStatus::Tentative),
        ("cancelled", EventStatus::Cancelled),
        ("unknown", EventStatus::Confirmed),
    ];
    for (wire, expected) in cases {
        let g = ev(&format!(r#"{{"id":"s","status":"{wire}","start":{{"date":"2026-12-15"}}}}"#));
        assert_eq!(map_event(&g, "a", "c", "l").status, expected, "status {wire}");
    }
    let missing = ev(r#"{"id":"s","start":{"date":"2026-12-15"}}"#);
    assert_eq!(map_event(&missing, "a", "c", "l").status, EventStatus::Confirmed);

    let vis = [
        ("public", Visibility::Public),
        ("private", Visibility::Private),
        ("default", Visibility::Default),
        ("weird", Visibility::Default),
    ];
    for (wire, expected) in vis {
        let g = ev(&format!(r#"{{"id":"v","visibility":"{wire}","start":{{"date":"2026-12-15"}}}}"#));
        assert_eq!(map_event(&g, "a", "c", "l").visibility, expected, "visibility {wire}");
    }
    let missing = ev(r#"{"id":"v","start":{"date":"2026-12-15"}}"#);
    assert_eq!(map_event(&missing, "a", "c", "l").visibility, Visibility::Default);

    for (wire, expected) in [("1", Some(1)), ("11", Some(11)), ("300", None), ("-1", None), ("abc", None), ("", None)] {
        let g = ev(&format!(r#"{{"id":"c","colorId":"{wire}","start":{{"date":"2026-12-15"}}}}"#));
        assert_eq!(map_event(&g, "a", "c", "l").color_id, expected, "colorId {wire}");
    }
}

#[test]
fn color_id_outside_palette_is_parsed_without_range_check() {
    // Documented gap: `map_event` parses any `u8`. Since 0.11.0,
    // `Event::validate` accepts any id >= 1 (the 11 palette slots plus the
    // custom-colour slots allocated from 12), so only "0" is flagged.
    for wire in ["12", "255"] {
        let g = ev(&format!(r#"{{"id":"c","colorId":"{wire}","start":{{"date":"2026-12-15"}}}}"#));
        let e = map_event(&g, "a", "c", "l");
        assert_eq!(e.color_id, wire.parse::<u8>().ok());
        assert!(
            !e.validate().iter().any(|m| m.contains("color_id")),
            "custom-range colorId {wire} is valid since 0.11.0"
        );
    }
    let g = ev(r#"{"id":"c","colorId":"0","start":{"date":"2026-12-15"}}"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.color_id, Some(0));
    assert!(
        e.validate().iter().any(|m| m.contains("color_id")),
        "colorId 0 must be rejected by validate()"
    );
}

#[test]
fn etag_and_fields_copied_verbatim() {
    let g = ev(r#"{
        "id": "e1", "etag": "\"33\"", "summary": "S", "description": "D", "location": "L",
        "start": {"date": "2026-12-15"}
    }"#);
    let e = map_event(&g, "a", "c", "local-id");
    assert_eq!(e.etag.as_deref(), Some("\"33\""));
    assert_eq!(e.summary, "S");
    assert_eq!(e.description.as_deref(), Some("D"));
    assert_eq!(e.location.as_deref(), Some("L"));
    assert_eq!(e.id, "local-id");
    assert!(e.deleted_at.is_none());
    assert!(e.validate().is_empty());
}

#[test]
fn invalid_or_missing_dates_do_not_panic() {
    // Missing start/end fall back to current time (non-deterministic value,
    // but must remain internally consistent).
    let bare = ev(r#"{"id":"bare"}"#);
    let e = map_event(&bare, "a", "c", "l");
    assert!(e.end >= e.start);
    assert!(!e.all_day);

    // Unparseable start date falls back to epoch day 0 (NaiveDate::default).
    let bad_date = ev(r#"{"id":"bad","start":{"date":"not-a-date"},"end":{"date":"2026-12-16"}}"#);
    let e = map_event(&bad_date, "a", "c", "l");
    assert!(e.all_day);
    assert_eq!(e.start, Utc.with_ymd_and_hms(1970, 1, 1, 0, 0, 0).unwrap());

    // Unparseable dateTime falls back to now; just assert ordering holds.
    let bad_dt = ev(r#"{"id":"bad","start":{"dateTime":"garbage"},"end":{"dateTime":"garbage"}}"#);
    let e = map_event(&bad_dt, "a", "c", "l");
    assert!(e.end >= e.start);
    assert!(!e.all_day);
}

// ---------- create-request conference data ----------

/// Test that `GEventCreateConference` round-trips with `create_request` present.
#[test]
fn create_request_conference_data_round_trip_with_meet() {
    let json = r#"{
        "create_request": {
            "conference_solution": "HS_meet_conference",
            "status": "initialized",
            "signature": ""
        },
        "conference_data_version": 1
    }"#;

    let conf: gcalendar_google::dto::GEventCreateConference = serde_json::from_str(json).unwrap();
    assert!(conf.create_request.is_some());
    let cr = conf.create_request.as_ref().unwrap();
    assert_eq!(cr.conference_solution.as_deref(), Some("HS_meet_conference"));
    assert_eq!(cr.status.as_deref(), Some("initialized"));
    assert_eq!(cr.signature.as_deref(), Some(""));

    let v = serde_json::to_value(&conf).unwrap();
    assert!(v.get("create_request").is_some());
    assert_eq!(
        v["create_request"]["conference_solution"],
        "HS_meet_conference"
    );
    assert_eq!(v["create_request"]["status"], "initialized");
    assert_eq!(v["create_request"]["signature"], "");
    assert_eq!(v["conference_data_version"], 1);

    let conf2: gcalendar_google::dto::GEventCreateConference = serde_json::from_value(v).unwrap();
    let solution = conf2.create_request.as_ref().and_then(|r| r.conference_solution.as_deref());
    assert_eq!(solution, Some("HS_meet_conference"));
}

/// Test that `GEventCreateConference` round-trips without `create_request` (absent).
#[test]
fn create_request_conference_data_round_trip_without_meet() {
    let json = r#"{
        "conference_data_version": 1
    }"#;

    let conf: gcalendar_google::dto::GEventCreateConference = serde_json::from_str(json).unwrap();
    assert!(conf.create_request.is_none());
    assert_eq!(conf.conference_data_version, Some(1));

    let v = serde_json::to_value(&conf).unwrap();
    assert!(v.get("create_request").is_none(), "create_request must be absent when None");
    assert_eq!(v["conference_data_version"], 1);

    let conf2: gcalendar_google::dto::GEventCreateConference = serde_json::from_value(v).unwrap();
    // GCreateRequest does not implement PartialEq, compare inner fields
    assert_eq!(
        conf2.create_request.map(|r| (r.conference_solution, r.status, r.signature)),
        conf.create_request.map(|r| (r.conference_solution, r.status, r.signature))
    );
    assert_eq!(conf2.conference_data_version, Some(1));
}

/// Test that `GCreateRequest` round-trips individual fields.
#[test]
fn create_request_individual_fields_round_trip() {
    let json = r#"{
        "conference_solution": "HS_meet_conference",
        "status": "initialized",
        "signature": "some-signature"
    }"#;

    let cr: gcalendar_google::dto::GCreateRequest = serde_json::from_str(json).unwrap();
    assert_eq!(cr.conference_solution.as_deref(), Some("HS_meet_conference"));
    assert_eq!(cr.status.as_deref(), Some("initialized"));
    assert_eq!(cr.signature.as_deref(), Some("some-signature"));

    let v = serde_json::to_value(&cr).unwrap();
    assert_eq!(
        v["conference_solution"],
        "HS_meet_conference"
    );
    assert_eq!(v["status"], "initialized");
    assert_eq!(v["signature"], "some-signature");

    let cr2: gcalendar_google::dto::GCreateRequest = serde_json::from_value(v).unwrap();
    // GCreateRequest does not implement PartialEq, compare fields individually
    assert_eq!(cr2.conference_solution, cr.conference_solution);
    assert_eq!(cr2.status, cr.status);
    assert_eq!(cr2.signature, cr.signature);
}

// ---------- Calendar list item ----------

#[test]
fn calendar_item_full_and_optional_fields() {
    let json = r#"{
        "id": "primary",
        "summary": "Primary",
        "timeZone": "Europe/Kyiv",
        "primary": true,
        "selected": false,
        "etag": "\"c1\""
    }"#;
    let g: GCalendarItem = serde_json::from_str(json).unwrap();
    let v = serde_json::to_value(&g).unwrap();
    assert_eq!(v["timeZone"], "Europe/Kyiv");
    assert_eq!(v["primary"], true);

    let c = map_calendar(&g, "acct", "local-cal");
    assert_eq!(c.id, "local-cal");
    assert_eq!(c.account_id, "acct");
    assert_eq!(c.external_id.as_deref(), Some("primary"));
    assert_eq!(c.summary, "Primary");
    assert_eq!(c.time_zone.as_deref(), Some("Europe/Kyiv"));
    assert!(c.is_primary);
    assert!(!c.is_selected);
    assert_eq!(c.provenance, Provenance::Google);
    assert_eq!(c.etag.as_deref(), Some("\"c1\""));
    assert!(c.sync_token.is_none());
    assert!(c.deleted_at.is_none());
}

#[test]
fn calendar_item_defaults() {
    let g: GCalendarItem = serde_json::from_str(r#"{"id":"c2"}"#).unwrap();
    let c = map_calendar(&g, "acct", "local");
    assert!(!c.is_primary);
    assert!(c.is_selected, "selected defaults to true when absent");
    assert_eq!(c.summary, "");
    assert!(c.time_zone.is_none());
}

// ---------- Tasks v1 ----------

#[test]
fn task_list_wire_round_trip() {
    let g: GTaskList =
        serde_json::from_str(r#"{"kind":"tasks#taskList","id":"tl1","title":"Work","etag":"e1"}"#).unwrap();
    let v = serde_json::to_value(&g).unwrap();
    assert_eq!(v["id"], "tl1");
    assert_eq!(v["title"], "Work");
    assert_eq!(v["etag"], "e1");

    let tl = map_task_list(&g, "acct", "local-tl");
    assert_eq!(tl.id, "local-tl");
    assert_eq!(tl.account_id, "acct");
    assert_eq!(tl.external_id.as_deref(), Some("tl1"));
    assert_eq!(tl.title, "Work");
    assert_eq!(tl.etag.as_deref(), Some("e1"));
    assert!(tl.deleted_at.is_none());
}

#[test]
fn task_list_defaults_missing_title_and_etag() {
    let g: GTaskList = serde_json::from_str(r#"{"id":"tl2"}"#).unwrap();
    let tl = map_task_list(&g, "acct", "local");
    assert_eq!(tl.title, "");
    assert!(tl.etag.is_none());
}

#[test]
fn task_wire_fields_round_trip_needs_action() {
    let json = r#"{
        "kind": "tasks#task",
        "id": "t1",
        "title": "Buy milk",
        "notes": "2%",
        "status": "needsAction",
        "due": "2026-12-15T10:00:00.000Z",
        "parent": "p1",
        "position": "00000000000000000001",
        "etag": "te1"
    }"#;
    let g: GTask = serde_json::from_str(json).unwrap();
    let v = serde_json::to_value(&g).unwrap();
    assert_eq!(v["status"], "needsAction");
    assert_eq!(v["due"], "2026-12-15T10:00:00.000Z");
    assert_eq!(v["position"], "00000000000000000001");
    assert_eq!(v["parent"], "p1");

    let t = map_task(&g, "acct", "local-tl", "local-t1");
    assert_eq!(t.id, "local-t1");
    assert_eq!(t.account_id, "acct");
    assert_eq!(t.task_list_id, "local-tl");
    assert_eq!(t.external_id.as_deref(), Some("t1"));
    assert_eq!(t.title, "Buy milk");
    assert_eq!(t.notes.as_deref(), Some("2%"));
    assert_eq!(t.status, TaskStatus::NeedsAction);
    assert_eq!(t.due, Some(Utc.with_ymd_and_hms(2026, 12, 15, 10, 0, 0).unwrap()));
    assert_eq!(t.parent_task_id.as_deref(), Some("p1"));
    assert_eq!(t.position.as_deref(), Some("00000000000000000001"));
    assert_eq!(t.etag.as_deref(), Some("te1"));
    assert!(t.deleted_at.is_none());
}

#[test]
fn task_wire_fields_round_trip_completed_with_offset_due() {
    let g: GTask = serde_json::from_str(
        r#"{"id":"t2","title":"Done","status":"completed","due":"2026-12-15T12:00:00+02:00"}"#,
    )
    .unwrap();
    let t = map_task(&g, "acct", "tl", "local");
    assert_eq!(t.status, TaskStatus::Completed);
    assert_eq!(t.due, Some(Utc.with_ymd_and_hms(2026, 12, 15, 10, 0, 0).unwrap()));
    assert_eq!(t.due.unwrap().hour(), 10);
}

#[test]
fn task_defaults_and_invalid_due() {
    let g: GTask = serde_json::from_str(r#"{"id":"t3","due":"not-a-date"}"#).unwrap();
    let t = map_task(&g, "acct", "tl", "local");
    assert_eq!(t.title, "");
    assert_eq!(t.status, TaskStatus::NeedsAction, "missing status maps to NeedsAction");
    assert!(t.due.is_none(), "unparseable due is dropped, not a panic");
    assert!(t.parent_task_id.is_none());
    assert!(t.position.is_none());
    assert!(t.notes.is_none());
}

#[test]
fn task_unknown_status_maps_to_needs_action() {
    let g: GTask =
        serde_json::from_str(r#"{"id":"t4","title":"x","status":"somethingNew"}"#).unwrap();
    assert_eq!(map_task(&g, "a", "l", "id").status, TaskStatus::NeedsAction);
}

#[test]
fn recurrence_lines_preserve_exdate_and_rdate_when_arrays_absent() {
    let g = ev(r#"{
        "id": "inst-3",
        "summary": "Recurring lines",
        "start": {"dateTime": "2026-12-15T09:00:00Z"},
        "end": {"dateTime": "2026-12-15T09:30:00Z"},
        "recurrence": [
            "RRULE:FREQ=WEEKLY;BYDAY=MO",
            "EXDATE;TZID=Europe/Kyiv:20261216T090000,20261223T090000",
            "RDATE;VALUE=DATE:20261225,20261226"
        ]
    }"#);
    let e = map_event(&g, "a", "c", "l");
    assert_eq!(e.rrule.as_deref(), Some("RRULE:FREQ=WEEKLY;BYDAY=MO"));
    assert_eq!(
        e.exdates,
        vec!["20261216T090000", "20261223T090000"],
        "EXDATE lines are preserved when exDate array is absent"
    );
    assert_eq!(
        e.rdates,
        vec!["20261225", "20261226"],
        "RDATE lines are preserved when rDate array is absent"
    );
    assert!(e.is_recurring());
}
