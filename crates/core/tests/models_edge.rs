//! Edge-case coverage for `Event::validate`, reminder arithmetic, the derived
//! Maps URL and the copy/move transfer plans (`gcalendar_core::models`).

use chrono::{DateTime, TimeZone, Utc};
use gcalendar_core::models::transfer::{Plan, copy_plan, move_plan};
use gcalendar_core::models::{
    Account, AccountStatus, Attendee, Calendar, Conference, Event, EventStatus, Provenance,
    Reminder, ReminderMethod, ReminderUnit, Task, TaskList, TaskStatus, Visibility,
};

fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

fn event() -> Event {
    Event {
        id: "e1".into(),
        account_id: "a1".into(),
        calendar_id: "c1".into(),
        external_id: Some("google-ev-1".into()),
        source_key: Some("src-1".into()),
        summary: "Standup".into(),
        description: None,
        location: None,
        start: dt(2026, 12, 15, 9, 0),
        end: dt(2026, 12, 15, 9, 30),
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
        etag: Some("etag-1".into()),
        deleted_at: None,
    }
}

fn rem(amount: i64, unit: ReminderUnit) -> Reminder {
    Reminder {
        method: ReminderMethod::Popup,
        amount,
        unit,
    }
}

// ---------------------------------------------------------------- validate

#[test]
fn a_clean_event_has_no_errors() {
    assert_eq!(event().validate(), Vec::<String>::new());
}

#[test]
fn end_before_start_is_rejected_and_equal_is_allowed() {
    let mut ev = event();
    ev.end = dt(2026, 12, 15, 8, 59);
    assert_eq!(ev.validate(), vec!["end must not be before start"]);

    // A zero-length event is valid.
    let mut zero = event();
    zero.end = zero.start;
    assert_eq!(zero.validate(), Vec::<String>::new());

    // An event ending after midnight is fine as long as end >= start.
    let mut overnight = event();
    overnight.start = dt(2026, 12, 15, 23, 0);
    overnight.end = dt(2026, 12, 16, 1, 0);
    assert_eq!(overnight.validate(), Vec::<String>::new());

    // Off by one second is still rejected.
    let mut edge = event();
    edge.start = dt(2026, 12, 15, 9, 0);
    edge.end = Utc.with_ymd_and_hms(2026, 12, 15, 8, 59, 59).unwrap();
    assert_eq!(edge.validate(), vec!["end must not be before start"]);
}

#[test]
fn empty_and_whitespace_summary_are_rejected() {
    for summary in ["", " ", "\t", "\n", "   \t \n "] {
        let mut ev = event();
        ev.summary = summary.into();
        assert_eq!(ev.validate(), vec!["summary is required"], "{summary:?}");
    }
    // A single character counts as a summary.
    let mut tiny = event();
    tiny.summary = "x".into();
    assert_eq!(tiny.validate(), Vec::<String>::new());
    // Non-ASCII text is a summary.
    let mut unicode = event();
    unicode.summary = "Зустріч".into();
    assert_eq!(unicode.validate(), Vec::<String>::new());
}

#[test]
fn reminders_allow_exactly_five_but_not_six() {
    let mut ev = event();
    ev.reminders = (0..5).map(|i| rem(i as i64 + 1, ReminderUnit::Minute)).collect();
    assert_eq!(ev.validate(), Vec::<String>::new());

    let mut six = event();
    six.reminders = (0..6).map(|i| rem(i as i64 + 1, ReminderUnit::Minute)).collect();
    assert_eq!(six.validate(), vec!["at most 5 reminders per event"]);
}

#[test]
fn reminder_amount_bounds_are_inclusive_0_to_40320() {
    // 4 weeks in minutes.
    let mut ok = event();
    ok.reminders = vec![rem(0, ReminderUnit::Minute), rem(40320, ReminderUnit::Minute)];
    assert_eq!(ok.validate(), Vec::<String>::new());

    let mut over = event();
    over.reminders = vec![rem(40321, ReminderUnit::Minute)];
    assert_eq!(over.validate(), vec!["reminder amount must be 0..=40320 minutes"]);

    let mut negative = event();
    negative.reminders = vec![rem(-1, ReminderUnit::Minute)];
    assert_eq!(negative.validate(), vec!["reminder amount must be 0..=40320 minutes"]);

    // documented: the bound is checked on `amount`, not on the minutes the unit
    // scales it to, so `amount=40320` expressed in weeks passes validation even
    // though it means 4 weeks x 7 days.
    let mut scaled = event();
    scaled.reminders = vec![rem(40320, ReminderUnit::Week)];
    assert_eq!(scaled.validate(), Vec::<String>::new());
    assert_eq!(scaled.reminders[0].minutes_before(), 40320 * 60 * 24 * 7);
}

#[test]
fn only_the_first_bad_reminder_is_reported() {
    // documented: the loop breaks on the first offending reminder, so a row with
    // two invalid amounts yields exactly one message.
    let mut ev = event();
    ev.reminders = vec![rem(-1, ReminderUnit::Minute), rem(-2, ReminderUnit::Hour)];
    assert_eq!(ev.validate(), vec!["reminder amount must be 0..=40320 minutes"]);
}

#[test]
fn validation_collects_every_problem_at_once() {
    let mut ev = event();
    ev.summary = " ".into();
    ev.end = dt(2026, 12, 15, 8, 0);
    ev.reminders = vec![rem(-5, ReminderUnit::Minute)];
    ev.color_id = Some(0);
    let errs = ev.validate();
    assert_eq!(errs.len(), 4, "{errs:?}");
    assert!(errs.contains(&"summary is required".to_string()));
    assert!(errs.contains(&"end must not be before start".to_string()));
    assert!(errs.contains(&"reminder amount must be 0..=40320 minutes".to_string()));
    assert!(errs.contains(&"color_id must be within the 11-color Google palette".to_string()));
}

#[test]
fn color_id_accepts_the_palette_and_rejects_the_edges() {
    for id in 1u8..=11 {
        let mut ev = event();
        ev.color_id = Some(id);
        assert_eq!(ev.validate(), Vec::<String>::new(), "color {id}");
    }
    // 0.11.0: custom palette ids (12+) are valid; only 0 is rejected.
    for id in [12u8, 13, 255] {
        let mut ev = event();
        ev.color_id = Some(id);
        assert_eq!(ev.validate(), Vec::<String>::new(), "color {id}");
    }
    let mut zero = event();
    zero.color_id = Some(0);
    assert_eq!(
        zero.validate(),
        vec!["color_id must be within the 11-color Google palette"]
    );
    // None means "calendar default" and is valid.
    let mut none = event();
    none.color_id = None;
    assert_eq!(none.validate(), Vec::<String>::new());
}

#[test]
fn all_day_events_may_span_several_days_and_are_not_extra_validated() {
    // documented: `all_day` carries no invariant of its own — a multi-day all-day
    // row is accepted, and an all-day row whose end precedes its start is still
    // rejected by the shared end>=start rule.
    let mut multi = event();
    multi.all_day = true;
    multi.start = dt(2026, 12, 13, 0, 0);
    multi.end = dt(2026, 12, 20, 0, 0);
    assert_eq!(multi.validate(), Vec::<String>::new());

    let mut bad = multi.clone();
    bad.end = dt(2026, 12, 12, 0, 0);
    assert_eq!(bad.validate(), vec!["end must not be before start"]);

    // An all-day event with a timed (non-midnight) start is also accepted: the
    // zone fields, not validation, carry the all-day semantics.
    let mut timed_all_day = event();
    timed_all_day.all_day = true;
    timed_all_day.start_timezone = Some("Europe/Berlin".into());
    assert_eq!(timed_all_day.validate(), Vec::<String>::new());
}

#[test]
fn other_fields_never_break_validation() {
    let mut ev = event();
    ev.status = EventStatus::Cancelled;
    ev.visibility = Visibility::Private;
    ev.deleted_at = Some(dt(2026, 12, 15, 12, 0));
    ev.attendees = vec![Attendee {
        email: "a@b.c".into(),
        display_name: None,
        response_status: Some("needsAction".into()),
        optional: true,
    }];
    ev.conferences = vec![Conference {
        name: "Meet".into(),
        entry_point: "https://meet.google.com/abc-defg".into(),
    }];
    ev.rrule = Some("FREQ=NONSENSE".into());
    ev.exdates = vec!["garbage".into()];
    // An unparseable RRULE/EXDATE is an expansion concern, not a validation one.
    assert_eq!(ev.validate(), Vec::<String>::new());
}

#[test]
fn is_recurring_ignores_blank_rrule_strings() {
    let mut ev = event();
    ev.rrule = None;
    assert!(!ev.is_recurring());
    ev.rrule = Some("".into());
    assert!(!ev.is_recurring());
    ev.rrule = Some("   ".into());
    assert!(!ev.is_recurring(), "a blank rule is not a recurrence");
    ev.rrule = Some("FREQ=DAILY".into());
    assert!(ev.is_recurring());
}

// ---------------------------------------------------------------- reminders

#[test]
fn reminder_minutes_before_scales_by_the_unit() {
    assert_eq!(rem(10, ReminderUnit::Minute).minutes_before(), 10);
    assert_eq!(rem(2, ReminderUnit::Hour).minutes_before(), 120);
    assert_eq!(rem(1, ReminderUnit::Day).minutes_before(), 1440);
    assert_eq!(rem(1, ReminderUnit::Week).minutes_before(), 10080);
    assert_eq!(rem(0, ReminderUnit::Week).minutes_before(), 0);
}

#[test]
fn reminder_minutes_before_clamps_a_negative_amount_to_zero() {
    // documented: the scheduler clamps, so an invalid negative amount can never
    // schedule a reminder *after* the event.
    assert_eq!(rem(-1, ReminderUnit::Minute).minutes_before(), 0);
    assert_eq!(rem(-1000, ReminderUnit::Day).minutes_before(), 0);
}

#[test]
fn reminder_method_and_unit_serde_roundtrip_with_lowercase_names() {
    let r = rem(15, ReminderUnit::Hour);
    let json = serde_json::to_string(&r).unwrap();
    assert_eq!(json, r#"{"method":"popup","amount":15,"unit":"hour"}"#);
    let back: Reminder = serde_json::from_str(&json).unwrap();
    assert_eq!(back, r);
}

// ---------------------------------------------------------------- maps url

#[test]
fn maps_url_is_none_for_a_missing_or_blank_location() {
    let mut ev = event();
    ev.location = None;
    assert_eq!(ev.maps_url(), None);
    for blank in ["", " ", "\t\n"] {
        ev.location = Some(blank.into());
        assert_eq!(ev.maps_url(), None, "{blank:?}");
    }
}

#[test]
fn maps_url_uses_plus_for_spaces_and_percent_encodes_other_bytes() {
    let mut ev = event();
    ev.location = Some("Berlin Hauptbahnhof".into());
    assert_eq!(
        ev.maps_url().unwrap(),
        "https://www.google.com/maps/search/?api=1&query=Berlin+Hauptbahnhof"
    );

    // Unreserved RFC 3986 characters stay as they are.
    ev.location = Some("A-B_C.D~E".into());
    assert_eq!(
        ev.maps_url().unwrap(),
        "https://www.google.com/maps/search/?api=1&query=A-B_C.D~E"
    );

    // Reserved characters would break the query string, so they are escaped.
    ev.location = Some("Kiev & Co".into());
    assert_eq!(
        ev.maps_url().unwrap(),
        "https://www.google.com/maps/search/?api=1&query=Kiev+%26+Co"
    );

    // Non-ASCII becomes UTF-8 percent escapes.
    ev.location = Some("Киев, Хрещатик 1".into());
    let url = ev.maps_url().unwrap();
    assert!(url.starts_with("https://www.google.com/maps/search/?api=1&query="));
    assert!(url.contains('%'), "{url}");
    assert!(!url.contains(','), "{url}");
    assert!(!url.chars().any(|c| c as u32 > 127), "{url}");

    // An embedded ampersand cannot inject a second query parameter.
    ev.location = Some("x&api=2".into());
    let url = ev.maps_url().unwrap();
    assert_eq!(url.matches("api=1").count(), 1, "{url}");
    assert_eq!(url.matches('&').count(), 1, "{url}: {url}");
}

// ---------------------------------------------------------------- transfer

#[test]
fn copy_plan_replaces_identity_and_keeps_the_source_untouched() {
    let src = event();
    let Plan::Copied(copy) = copy_plan(&src, "c2", "e-new".into()) else {
        panic!("copy_plan must return Plan::Copied");
    };
    assert_eq!(copy.id, "e-new");
    assert_eq!(copy.calendar_id, "c2");
    assert_eq!(copy.account_id, src.account_id, "a copy stays in its account");
    assert!(copy.external_id.is_none());
    assert!(copy.source_key.is_none());
    assert!(copy.etag.is_none());
    assert!(copy.deleted_at.is_none());
    // everything else is carried over
    assert_eq!(copy.summary, src.summary);
    assert_eq!(copy.start, src.start);
    assert_eq!(copy.end, src.end);
    assert_eq!(copy.rrule, src.rrule);
    assert_eq!(copy.reminders, src.reminders);

    // the source is not mutated
    assert_eq!(src.id, "e1");
    assert_eq!(src.calendar_id, "c1");
    assert_eq!(src.external_id.as_deref(), Some("google-ev-1"));
    assert_eq!(src.etag.as_deref(), Some("etag-1"));
}

#[test]
fn copy_plan_into_the_same_calendar_still_makes_a_distinct_row() {
    let src = event();
    let Plan::Copied(copy) = copy_plan(&src, "c1", "e2".into()) else {
        panic!("expected Copied");
    };
    assert_ne!(copy.id, src.id);
    assert_eq!(copy.calendar_id, src.calendar_id);
    // different local id and cleared Google identity -> not the same entity
    assert!(!gcalendar_core::policy::same_identity(&copy, &src));
}

#[test]
fn move_plan_keeps_the_google_identity_and_changes_only_the_calendar() {
    let src = event();
    let Plan::Moved(moved) = move_plan(&src, "c2") else {
        panic!("move_plan must return Plan::Moved");
    };
    assert_eq!(moved.id, src.id);
    assert_eq!(moved.calendar_id, "c2");
    assert_eq!(moved.external_id, src.external_id);
    assert_eq!(moved.etag, src.etag);
    assert_eq!(moved.source_key, src.source_key);
    // the source row keeps its old calendar
    assert_eq!(src.calendar_id, "c1");
}

#[test]
fn copy_and_move_of_an_unsynced_event_are_plain_local_rows() {
    let mut src = event();
    src.external_id = None;
    src.source_key = None;
    src.etag = None;

    let Plan::Copied(copy) = copy_plan(&src, "c2", "e-copy".into()) else {
        panic!("expected Copied");
    };
    let Plan::Moved(moved) = move_plan(&src, "c2") else {
        panic!("expected Moved");
    };
    // The plans differ only in the id: a copy takes the supplied fresh id, a
    // move keeps the source id, so normalise the id before comparing payloads.
    let mut norm = copy.clone();
    norm.id = moved.id.clone();
    assert_eq!(norm, moved, "without a Google identity both are the same data");
    assert_eq!(copy.id, "e-copy", "the copy takes the new id");
    assert_eq!(moved.id, src.id, "the move keeps the source id");
    assert_ne!(copy.id, moved.id);
}

#[test]
fn plans_survive_a_hard_deleted_source_row() {
    let mut src = event();
    src.deleted_at = Some(dt(2026, 12, 1, 0, 0));
    let Plan::Copied(copy) = copy_plan(&src, "c2", "e-copy".into()) else {
        panic!("expected Copied");
    };
    // a copy is a live row even when the source is trashed
    assert!(copy.deleted_at.is_none());
    // documented: move_plan clones, so the tombstone travels with the row.
    let Plan::Moved(moved) = move_plan(&src, "c2") else {
        panic!("expected Moved");
    };
    assert_eq!(moved.deleted_at, src.deleted_at);
}

// ---------------------------------------------------------------- enums / serde

#[test]
fn enum_variants_serialize_as_google_style_lowercase_names() {
    assert_eq!(
        serde_json::to_string(&EventStatus::Tentative).unwrap(),
        "\"tentative\""
    );
    assert_eq!(
        serde_json::to_string(&Visibility::Private).unwrap(),
        "\"private\""
    );
    assert_eq!(
        serde_json::to_string(&TaskStatus::NeedsAction).unwrap(),
        "\"needsaction\""
    );
    assert_eq!(
        serde_json::to_string(&AccountStatus::Reauth).unwrap(),
        "\"reauth\""
    );
    assert_eq!(
        serde_json::to_string(&Provenance::Local).unwrap(),
        "\"local\""
    );
    let back: EventStatus = serde_json::from_str("\"cancelled\"").unwrap();
    assert_eq!(back, EventStatus::Cancelled);
    let back: TaskStatus = serde_json::from_str("\"completed\"").unwrap();
    assert_eq!(back, TaskStatus::Completed);
}

#[test]
fn a_full_event_survives_a_json_roundtrip() {
    let mut ev = event();
    ev.location = Some("Kyiv".into());
    ev.rrule = Some("FREQ=WEEKLY;BYDAY=MO".into());
    ev.exdates = vec!["20261221T090000Z".into()];
    ev.start_timezone = Some("Europe/Kyiv".into());
    ev.original_start_time = Some("20261214T090000Z".into());
    let json = serde_json::to_string(&ev).unwrap();
    let back: Event = serde_json::from_str(&json).unwrap();
    assert_eq!(back, ev);
}

#[test]
fn task_and_list_models_roundtrip() {
    let list = TaskList {
        id: "l1".into(),
        account_id: "a1".into(),
        external_id: Some("gt-1".into()),
        title: "Inbox".into(),
        etag: None,
        deleted_at: None,
    };
    let task = Task {
        id: "t1".into(),
        account_id: "a1".into(),
        task_list_id: "l1".into(),
        external_id: Some("gt-t1".into()),
        title: "Ship".into(),
        notes: Some("notes".into()),
        status: TaskStatus::Completed,
        due: Some(dt(2026, 12, 20, 17, 0)),
        parent_task_id: None,
        position: Some("0h|abc".into()),
        etag: Some("e".into()),
        deleted_at: None,
    };
    assert_eq!(
        serde_json::from_str::<TaskList>(&serde_json::to_string(&list).unwrap()).unwrap(),
        list
    );
    assert_eq!(
        serde_json::from_str::<Task>(&serde_json::to_string(&task).unwrap()).unwrap(),
        task
    );
}

#[test]
fn account_and_calendar_models_roundtrip() {
    let account = Account {
        id: "a1".into(),
        provider: "google".into(),
        account_email: "user@example.com".into(),
        display_name: Some("User".into()),
        is_primary: true,
        status: AccountStatus::Connected,
        created_at: dt(2026, 12, 15, 9, 0),
        updated_at: dt(2026, 12, 15, 10, 0),
        revoked_at: None,
    };
    assert_eq!(
        serde_json::from_str::<Account>(&serde_json::to_string(&account).unwrap()).unwrap(),
        account
    );
    let calendar = Calendar {
        id: "c1".into(),
        account_id: "a1".into(),
        external_id: Some("primary".into()),
        summary: "My Calendar".into(),
        description: Some("D33 description".into()),
        time_zone: Some("Europe/Berlin".into()),
        color_id: Some(7),
        is_primary: true,
        is_selected: true,
        provenance: Provenance::Google,
        sync_token: Some("token-1".into()),
        etag: Some("etag-1".into()),
        deleted_at: None,
    };
    assert_eq!(
        serde_json::from_str::<Calendar>(&serde_json::to_string(&calendar).unwrap()).unwrap(),
        calendar
    );
}
