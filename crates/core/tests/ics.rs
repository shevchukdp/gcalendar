//! iCal (RFC 5545) export/import edge coverage for `gcalendar_core::ics`:
//! master-form passthrough, all-day VALUE=DATE, 75-octet line folding,
//! VALARM mapping, folding/unfolding on import, TZID preservation,
//! unknown-property tolerance and per-event (never whole-file) rejection.

use chrono::{DateTime, TimeZone, Utc};
use gcalendar_core::ics::{export_ics, export_ics_expanded, parse_ics};
use gcalendar_core::models::{
    Event, EventStatus, Provenance, Reminder, ReminderMethod, ReminderUnit, Visibility,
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
        source_key: None,
        summary: "Standup".into(),
        description: None,
        location: Some("Kyiv, Khreshchatyk 1".into()),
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
        etag: None,
        deleted_at: None,
    }
}

// ---------------------------------------------------------------- export

#[test]
fn export_master_form_passthroughs_rrule_exdate_rdate() {
    let mut e = event();
    e.rrule = Some("FREQ=WEEKLY;BYDAY=SU".into());
    e.exdates = vec!["20261221T090000".into()];
    e.rdates = vec!["20261228T090000".into()];
    let ics = export_ics(&[e], None);

    assert!(ics.starts_with("BEGIN:VCALENDAR\n"));
    assert!(ics.ends_with("END:VCALENDAR\n"));
    assert!(ics.contains("VERSION:2.0"));
    assert!(ics.contains("PRODID:-//gcalendar//gcalendar 0.1.0//EN"));
    assert!(ics.contains("CALSCALE:GREGORIAN"));
    // one VEVENT per exported occurrence, master form: exactly one here
    assert_eq!(ics.matches("BEGIN:VEVENT").count(), 1);
    assert_eq!(ics.matches("END:VEVENT").count(), 1);

    assert!(ics.contains("UID:google-ev-1"));
    let stamp_line = ics
        .lines()
        .find(|line| line.starts_with("DTSTAMP:"))
        .expect("DTSTAMP line");
    let stamp = stamp_line
        .strip_prefix("DTSTAMP:")
        .unwrap()
        .strip_suffix('Z')
        .expect("DTSTAMP must end in Z");
    assert_eq!(stamp.len(), 15);
    assert!(stamp[..8].chars().all(|c| c.is_ascii_digit()));
    assert_eq!(stamp.as_bytes()[8], b'T');
    assert!(stamp[9..].chars().all(|c| c.is_ascii_digit()));
    assert!(ics.contains("DTSTART:20261215T090000"));
    assert!(ics.contains("DTEND:20261215T093000"));
    assert!(ics.contains("SUMMARY:Standup"));
    // commas are escaped per RFC 5545 §3.3.11
    assert!(ics.contains("LOCATION:Kyiv\\, Khreshchatyk 1"));
    assert!(ics.contains("SEQUENCE:0"));
    // RRULE / EXDATE / RDATE are passed through verbatim for the master form
    assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=SU"));
    assert!(ics.contains("EXDATE:20261221T090000"));
    assert!(ics.contains("RDATE:20261228T090000"));
    // the master form is NOT expanded to single events
    assert!(!ics.contains("DTSTART:20261222"));
}

#[test]
fn export_all_day_uses_value_date() {
    let mut e = event();
    e.all_day = true;
    e.start = dt(2026, 12, 15, 0, 0);
    e.end = dt(2026, 12, 16, 0, 0);
    let ics = export_ics(&[e], None);
    assert!(ics.contains("DTSTART;VALUE=DATE:20261215"));
    assert!(ics.contains("DTEND;VALUE=DATE:20261216"));
    assert!(!ics.contains("TZID"), "all-day dates carry no TZID");
}

#[test]
fn export_zoned_event_carries_tzid_on_dtimes() {
    let mut e = event();
    e.start_timezone = Some("Europe/Kyiv".into());
    e.end_timezone = Some("Europe/Kyiv".into());
    let ics = export_ics(&[e], None);
    assert!(ics.contains("DTSTART;TZID=Europe/Kyiv:20261215T090000"));
    assert!(ics.contains("DTEND;TZID=Europe/Kyiv:20261215T093000"));
}

#[test]
fn export_uid_prefers_external_id_then_local_id() {
    let e = event();
    assert!(export_ics(&[e.clone()], None).contains("UID:google-ev-1"));
    let mut local = e;
    local.external_id = None;
    assert!(export_ics(&[local], None).contains("UID:e1"));
}

#[test]
fn export_description_folded_at_73_octets_unfolds_back() {
    let mut e = event();
    // 200 characters → must fold (SUMMARY/DESCRIPTION lines > 75 octets)
    e.description = Some("x".repeat(200));
    let ics = export_ics(&[e], None);
    let lines: Vec<&str> = ics.lines().collect();
    let desc_idx = lines.iter().position(|l| l.starts_with("DESCRIPTION:")).unwrap();
    // the description spans more than one physical line
    let mut physical = 1usize;
    for l in lines.iter().skip(desc_idx + 1) {
        if l.starts_with(' ') || l.starts_with('\t') {
            physical += 1;
        } else {
            break;
        }
    }
    assert!(physical >= 3, "a 200-char description must fold at least twice");
    // every physical line stays within 75 octets
    for l in &lines[..desc_idx + physical] {
        assert!(l.len() <= 75, "line too long ({} octets): {l:?}", l.len());
    }
    // and unfolding recovers the exact value
    let unfolded: String = lines[desc_idx..desc_idx + physical]
        .iter()
        .map(|l| l.trim_start().to_string())
        .collect();
    let value = unfolded.strip_prefix("DESCRIPTION:").unwrap();
    assert_eq!(value, "x".repeat(200));
}

#[test]
fn export_folding_never_splits_multibyte_characters() {
    let mut e = event();
    // 40 × 'ю' (2 octets each) = 80 octets of value: must fold without
    // breaking a UTF-8 sequence across a line break.
    e.description = Some("ю".repeat(40));
    let ics = export_ics(&[e], None);
    let lines: Vec<&str> = ics.lines().collect();
    let start = lines.iter().position(|l| l.starts_with("DESCRIPTION:")).unwrap();
    // collect the folded block
    let mut block = vec![lines[start]];
    let mut i = start + 1;
    while i < lines.len() && (lines[i].starts_with(' ') || lines[i].starts_with('\t')) {
        block.push(lines[i]);
        i += 1;
    }
    assert!(block.len() >= 2, "80 octets must fold");
    for (n, l) in block.iter().enumerate() {
        assert!(
            l.len() <= 75,
            "line {n} too long ({} octets)",
            l.len()
        );
        // a continuation line must not begin in the middle of a UTF-8
        // sequence: the leading space is one octet, so the next byte must be
        // the first byte of some character, never a 10xxxxxx continuation.
        if n > 0 {
            let bytes = l.as_bytes();
            assert!(
                bytes.len() >= 2 && (bytes[1] & 0xC0) != 0x80,
                "line {n} splits a UTF-8 sequence"
            );
        }
    }
    // unfolding restores the value exactly
    let unfolded: String = block
        .iter()
        .map(|l| l.trim_start().to_string())
        .collect();
    assert_eq!(unfolded, format!("DESCRIPTION:{}", "ю".repeat(40)));
}

#[test]
fn export_valarm_display_and_email_mapping() {
    let mut e = event();
    e.reminders = vec![
        Reminder {
            method: ReminderMethod::Popup,
            amount: 10,
            unit: ReminderUnit::Minute,
        },
        Reminder {
            method: ReminderMethod::Popup,
            amount: 1,
            unit: ReminderUnit::Day,
        },
        Reminder {
            method: ReminderMethod::Email,
            amount: 2,
            unit: ReminderUnit::Hour,
        },
        Reminder {
            method: ReminderMethod::Email,
            amount: 3,
            unit: ReminderUnit::Week,
        },
    ];
    let ics = export_ics(std::slice::from_ref(&e), None);
    assert!(ics.contains("BEGIN:VALARM"));
    assert!(ics.contains("ACTION:DISPLAY"));
    // popup reminders always emit a DISPLAY alarm
    assert!(ics.contains("TRIGGER:-PT10M"));
    assert!(ics.contains("TRIGGER:-PT1D"));
    // no organizer email → email VALARMs are skipped (the model carries no
    // recipient for email alarms), so no EMAIL alarm in this document
    assert!(!ics.contains("ACTION:EMAIL"));
    assert!(!ics.contains("TRIGGER:-PT2H"));

    // with an organizer the email alarms appear as ACTION=EMAIL
    let mut e2 = e;
    e2.organizer = Some("boss@example.com".into());
    let ics2 = export_ics(&[e2], None);
    assert!(ics2.contains("ACTION:EMAIL"));
    assert!(ics2.contains("TRIGGER:-PT2H"));
    assert!(ics2.contains("TRIGGER:-PT3W"));
}

#[test]
fn export_expanded_materializes_single_vevents_in_window() {
    let mut e = event();
    e.rrule = Some("FREQ=DAILY;COUNT=5".into());
    let from = dt(2026, 12, 15, 0, 0);
    let to = dt(2026, 12, 17, 23, 59);
    let ics = export_ics_expanded(&[e], from, to);
    // occurrences on the 15th, 16th and 17th → three single VEVENTs
    assert_eq!(ics.matches("BEGIN:VEVENT").count(), 3);
    assert!(!ics.contains("RRULE"), "expanded form carries no RRULE");
    assert!(ics.contains("DTSTART:20261215T090000"));
    assert!(ics.contains("DTSTART:20261216T090000"));
    assert!(ics.contains("DTSTART:20261217T090000"));
}

#[test]
fn export_is_deterministic_apart_from_dtstamp() {
    let e = event();
    let a = export_ics(&[e.clone()], None);
    let b = export_ics(&[e], None);
    let strip = |s: &str| {
        s.lines()
            .filter(|l| !l.starts_with("DTSTAMP:"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(strip(&a), strip(&b));
}

// ---------------------------------------------------------------- import

const MASTER_ICS: &str = "\
BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//gcalendar//gcalendar 0.1.0//EN
CALSCALE:GREGORIAN
BEGIN:VEVENT
UID:m-1
DTSTAMP:20261201T000000Z
DTSTART;TZID=Europe/Kyiv:20261215T090000
DTEND;TZID=Europe/Kyiv:20261215T093000
SUMMARY:Weekly standup
DESCRIPTION:Agenda\\, priorities
LOCATION:Building 3
RRULE:FREQ=WEEKLY;BYDAY=SU
EXDATE:20261221T090000
RDATE:20261228T090000
SEQUENCE:0
BEGIN:VALARM
ACTION:DISPLAY
DESCRIPTION:Reminder
TRIGGER:-PT10M
END:VALARM
END:VEVENT
END:VCALENDAR
";

#[test]
fn import_master_form_round_trips_recurrence() {
    let imp = parse_ics(MASTER_ICS);
    assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
    let e = &imp.events[0].event;
    assert_eq!(e.summary, "Weekly standup");
    assert_eq!(e.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
    assert_eq!(e.exdates, vec!["20261221T090000"]);
    assert_eq!(e.rdates, vec!["20261228T090000"]);
    assert_eq!(e.external_id.as_deref(), Some("m-1"));
    assert_eq!(e.location.as_deref(), Some("Building 3"));
    // the escaped comma is unescaped on import
    assert_eq!(e.description.as_deref(), Some("Agenda, priorities"));
    assert_eq!(e.reminders.len(), 1);
    assert_eq!(e.reminders[0].method, ReminderMethod::Popup);
    assert_eq!(e.reminders[0].amount, 10);
    assert_eq!(e.reminders[0].unit, ReminderUnit::Minute);
}

#[test]
fn import_tzid_preserved_in_event_timezone_fields() {
    // TZID-qualified datetimes are stored with the IANA zone name in the
    // event's start/end timezone fields — the app resolves chrono-tz at
    // display time, matching how Google events are stored.
    let imp = parse_ics(MASTER_ICS);
    let e = &imp.events[0].event;
    assert_eq!(e.start_timezone.as_deref(), Some("Europe/Kyiv"));
    assert_eq!(e.end_timezone.as_deref(), Some("Europe/Kyiv"));
    // the stored instant is the UTC instant of that wall clock (Kyiv UTC+2)
    assert_eq!(e.start, dt(2026, 12, 15, 7, 0));
    assert_eq!(e.end, dt(2026, 12, 15, 7, 30));
    assert!(!e.all_day);
}

#[test]
fn import_z_suffix_dates_are_utc() {
    let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T093000Z
SUMMARY:UTC one
END:VEVENT
";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1);
    let e = &imp.events[0].event;
    assert_eq!(e.start, dt(2026, 12, 15, 9, 0));
    assert_eq!(e.end, dt(2026, 12, 15, 9, 30));
    assert_eq!(e.start_timezone, None);
    assert_eq!(e.end_timezone, None);
}

#[test]
fn import_unfolds_folded_lines() {
    // a value longer than 75 octets, folded by the exporter, must unfold back
    // to the original text.
    let long = "y".repeat(120);
    // fold manually the way the exporter does: first line 75 octets,
    // continuations 74 (leading space + 73).
    let label_value = format!("DESCRIPTION:{long}");
    let bytes = label_value.as_bytes();
    assert!(bytes.len() > 75);
    let mut physical = String::new();
    let first = bytes.len().min(75);
    physical.push_str(std::str::from_utf8(&bytes[..first]).unwrap());
    let mut i = first;
    while i < bytes.len() {
        physical.push_str("\n ");
        let take = (bytes.len() - i).min(74);
        physical.push_str(std::str::from_utf8(&bytes[i..i + take]).unwrap());
        i += take;
    }
    let ics = format!(
        "BEGIN:VEVENT\r\nDTSTART:20261215T090000Z\r\nDTEND:20261215T093000Z\r\nSUMMARY:F\r\n{physical}\r\nEND:VEVENT\r\n"
    );
    let imp = parse_ics(&ics);
    assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
    assert_eq!(imp.events[0].event.description.as_deref(), Some(long.as_str()));
}

#[test]
fn import_crlf_line_endings() {
    let ics = "BEGIN:VEVENT\r\nDTSTART:20261215T090000Z\r\nDTEND:20261215T093000Z\r\nSUMMARY:CRLF\r\nEND:VEVENT\r\n";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1);
    assert_eq!(imp.events[0].event.summary, "CRLF");
}

#[test]
fn import_unknown_property_is_warning_not_failure() {
    let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T093000Z
SUMMARY:Fine
X-CUSTOM-THING:whatever
X-ANOTHER:42
END:VEVENT
";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1, "unknown props must not reject the event");
    assert_eq!(imp.events[0].event.summary, "Fine");
    assert!(
        imp.warnings
            .iter()
            .filter(|w| w.to_ascii_uppercase().contains("X-CUSTOM-THING"))
            .count()
            >= 1,
        "expected a warning for X-CUSTOM-THING: {:?}",
        imp.warnings
    );
}

#[test]
fn import_missing_summary_skips_event_with_warning() {
    let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T093000Z
LOCATION:No name
END:VEVENT
BEGIN:VEVENT
DTSTART:20261215T100000Z
DTEND:20261215T103000Z
SUMMARY:Named
END:VEVENT
";
    let imp = parse_ics(ics);
    // the first event is skipped, the second survives — the file did not fail
    assert_eq!(imp.events.len(), 1);
    assert_eq!(imp.events[0].event.summary, "Named");
    assert!(
        imp.warnings.iter().any(|w| w.to_ascii_lowercase().contains("summary")),
        "expected a missing-SUMMARY warning: {:?}",
        imp.warnings
    );
}

#[test]
fn import_unparseable_dtstart_skips_event_not_file() {
    let ics = "\
BEGIN:VEVENT
DTSTART:not-a-date
SUMMARY:Broken time
END:VEVENT
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T093000Z
SUMMARY:Good time
END:VEVENT
";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1);
    assert_eq!(imp.events[0].event.summary, "Good time");
    assert!(
        !imp.warnings.is_empty(),
        "expected at least one warning about the broken DTSTART"
    );
}

#[test]
fn import_all_day_date_only_values() {
    let ics = "\
BEGIN:VEVENT
DTSTART;VALUE=DATE:20261225
DTEND;VALUE=DATE:20261226
SUMMARY:Holiday
END:VEVENT
";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1);
    let e = &imp.events[0].event;
    assert!(e.all_day);
    assert_eq!(e.start, dt(2026, 12, 25, 0, 0));
    assert_eq!(e.end, dt(2026, 12, 26, 0, 0));
    assert_eq!(e.start_timezone, None);
}

#[test]
fn import_valarm_unit_mapping() {
    let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T100000Z
SUMMARY:Alarms
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER:-PT30M
END:VALARM
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER:-PT2H
END:VALARM
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER:-P1D
END:VALARM
BEGIN:VALARM
ACTION:EMAIL
TRIGGER:-P1W
END:VALARM
END:VEVENT
";
    let imp = parse_ics(ics);
    let e = &imp.events[0].event;
    assert_eq!(e.reminders.len(), 4);
    let got: Vec<(ReminderMethod, i64, ReminderUnit)> = e
        .reminders
        .iter()
        .map(|r| (r.method, r.amount, r.unit))
        .collect();
    assert!(got.contains(&(ReminderMethod::Popup, 30, ReminderUnit::Minute)));
    assert!(got.contains(&(ReminderMethod::Popup, 2, ReminderUnit::Hour)));
    assert!(got.contains(&(ReminderMethod::Popup, 1, ReminderUnit::Day)));
    assert!(got.contains(&(ReminderMethod::Email, 1, ReminderUnit::Week)));
}

#[test]
fn import_undefined_tzid_warns_but_keeps_the_zone() {
    let ics = "\
BEGIN:VEVENT
DTSTART;TZID=Asia/Tokyo:20261215T090000
DTEND;TZID=Asia/Tokyo:20261215T100000
SUMMARY:Tokyo
END:VEVENT
";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1);
    assert!(
        imp.warnings
            .iter()
            .any(|w| w.contains("Asia/Tokyo")),
        "expected a reference-without-VTIMEZONE warning: {:?}",
        imp.warnings
    );
    // the zone name is still stored for display-time resolution
    assert_eq!(
        imp.events[0].event.start_timezone.as_deref(),
        Some("Asia/Tokyo")
    );
}

#[test]
fn import_vtimezone_blocks_are_skipped_and_defined_tzids_satisfy_the_check() {
    let ics = "\
BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:Europe/Berlin
BEGIN:STANDARD
DTSTART:19701025T030000
TZOFFSETFROM:+0200
TZOFFSETTO:+0100
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
DTSTART;TZID=Europe/Berlin:20261215T090000
DTEND;TZID=Europe/Berlin:20261215T100000
SUMMARY:Berlin
END:VEVENT
END:VCALENDAR
";
    let imp = parse_ics(ics);
    assert_eq!(imp.events.len(), 1);
    assert_eq!(imp.events[0].event.summary, "Berlin");
    // Berlin is defined in the file's VTIMEZONE → no "not defined" warning
    assert!(
        !imp
            .warnings
            .iter()
            .any(|w| w.contains("not defined in file")),
        "warnings: {:?}",
        imp.warnings
    );
    // and the VTIMEZONE body did not leak an event
    assert_eq!(imp.events.len(), 1);
}

#[test]
fn import_drafts_are_local_rows_with_placeholder_identity() {
    // db-agnostic assertion: a parsed draft carries no account/calendar and a
    // generated placeholder id — i.e. the caller merges it as a new Local
    // provenance row, never as a Google-sourced one.
    let imp = parse_ics(MASTER_ICS);
    assert_eq!(imp.events.len(), 1);
    let e = &imp.events[0].event;
    assert!(!e.id.is_empty(), "draft must carry a placeholder local id");
    assert_eq!(e.account_id, "", "draft account is filled in by the caller");
    assert_eq!(e.calendar_id, "", "draft calendar is filled in by the caller");
    assert!(e.etag.is_none());
    assert!(e.source_key.is_none());
    assert!(e.recurring_event_id.is_none());
    assert!(e.deleted_at.is_none());
    assert_eq!(e.status, EventStatus::Confirmed);
    assert_eq!(e.visibility, Visibility::Default);
    // and the model's Provenance::Local is what the merge path assigns —
    // the draft itself is provenance-neutral but must not pre-fill Google.
    let _ = Provenance::Local; // referenced to document the target provenance
}

#[test]
fn round_trip_export_then_import_keeps_recurrence_and_identity() {
    let mut e = event();
    e.rrule = Some("FREQ=WEEKLY;BYDAY=SU".into());
    e.exdates = vec!["20261221T090000".into()];
    e.rdates = vec!["20261228T090000".into()];
    e.description = Some("Agenda; with, specials".to_string());
    e.reminders = vec![Reminder {
        method: ReminderMethod::Popup,
        amount: 10,
        unit: ReminderUnit::Minute,
    }];
    let ics = export_ics(std::slice::from_ref(&e), None);
    let imp = parse_ics(&ics);
    assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
    let back = &imp.events[0].event;
    assert_eq!(back.summary, "Standup");
    assert_eq!(back.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
    assert_eq!(back.exdates, vec!["20261221T090000"]);
    assert_eq!(back.rdates, vec!["20261228T090000"]);
    // the deterministic UID round-trips as the draft's external id
    assert_eq!(back.external_id.as_deref(), Some("google-ev-1"));
    assert_eq!(back.start, e.start);
    assert_eq!(back.end, e.end);
    assert_eq!(back.description.as_deref(), Some("Agenda; with, specials"));
    assert_eq!(back.reminders.len(), 1);
    assert_eq!(back.reminders[0].unit, ReminderUnit::Minute);
}

#[test]
fn round_trip_all_day_and_tzid() {
    let mut e = event();
    e.all_day = true;
    e.start = dt(2026, 12, 15, 0, 0);
    e.end = dt(2026, 12, 16, 0, 0);
    let ics = export_ics(&[e.clone()], None);
    let imp = parse_ics(&ics);
    assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
    assert!(imp.events[0].event.all_day);
    assert_eq!(imp.events[0].event.start, e.start);
    assert_eq!(imp.events[0].event.end, e.end);

    let mut z = event();
    z.start_timezone = Some("Europe/Kyiv".into());
    z.end_timezone = Some("Europe/Kyiv".into());
    let ics2 = export_ics(&[z], None);
    let imp2 = parse_ics(&ics2);
    assert_eq!(imp2.events.len(), 1, "warnings: {:?}", imp2.warnings);
    assert_eq!(
        imp2.events[0].event.start_timezone.as_deref(),
        Some("Europe/Kyiv")
    );
    assert_eq!(
        imp2.events[0].event.end_timezone.as_deref(),
        Some("Europe/Kyiv")
    );
}

// ---- 0.11.0: custom colours resolve through the effective palette --------

#[test]
fn export_ics_with_palette_writes_color_for_preset_and_custom_ids() {
    use gcalendar_core::ics::{export_ics_expanded_with_palette, export_ics_with_palette};
    use gcalendar_core::palette::effective_palette;
    let custom = vec!["#0a84ff".to_string()];
    let palette = effective_palette("default", &custom);
    let mut ev = event();
    ev.color_id = Some(12); // first custom id
    let ics = export_ics_with_palette(&[ev.clone()], None, &palette);
    assert!(ics.contains("COLOR:#0A84FF\n"), "{ics}");
    // No palette (the legacy entry points) means no COLOR line.
    let plain = export_ics(&[ev.clone()], None);
    assert!(!plain.contains("COLOR:"), "{plain}");
    // Preset slot resolves to its hex too.
    let mut slot = event();
    slot.color_id = Some(1);
    let ics2 = export_ics_with_palette(&[slot.clone()], None, &palette);
    assert!(ics2.contains("COLOR:#D50000\n"), "{ics2}");
    // Expanded range export carries the same line.
    let from = ev.start - chrono::Duration::hours(1);
    let to = ev.start + chrono::Duration::hours(2);
    let exp = export_ics_expanded_with_palette(&[ev], from, to, &palette);
    assert!(exp.contains("COLOR:#0A84FF\n"), "{exp}");
}
