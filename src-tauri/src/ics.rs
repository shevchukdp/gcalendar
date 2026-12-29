//! ICS (.ics) import/export overlay for Tempora's event store.
//!
//! Parsing/export policy lives in `gcalendar_core::ics`; this module adapts
//! Tempora's `EventRecord` / `EventInstance` rows to the core `Event` shape
//! and applies Tempora's persistence + Google outbox semantics.

use std::collections::HashMap;
use std::path::Path;

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::json;

use gcalendar_core::ics::{dedup_by_uid, export_ics_expanded_with_palette, parse_ics_in};
use gcalendar_core::models::{
    Attendee as CoreAttendee, Conference as CoreConference, Event as CoreEvent,
    EventStatus as CoreEventStatus, Reminder as CoreReminder,
    ReminderMethod as CoreReminderMethod, ReminderUnit as CoreReminderUnit,
    Visibility as CoreVisibility,
};

use crate::db::{Db, NewSyncQueueOp, SyncQueueAction, SyncQueueEntity};
use crate::models::{
    AccessRole, Attendee, CalendarRecord, EventInstance, EventRecord, EventStatus,
    IcsImportResultDto, Provenance, ReminderMethod, ReminderRule, RsvpStatus,
};
use crate::recurrence::expander::canonical_start_key;
use crate::recurrence::{expand_events, validate_reminders};

fn parse_event_datetime(raw: &str, all_day: bool) -> Option<DateTime<Utc>> {
    let trimmed = raw.trim();
    if all_day || trimmed.len() == 10 {
        let ymd = trimmed.get(..10).unwrap_or(trimmed);
        if let Ok(date) = chrono::NaiveDate::parse_from_str(ymd, "%Y-%m-%d") {
            return Some(date.and_hms_opt(0, 0, 0)?.and_utc());
        }
    }
    DateTime::parse_from_rfc3339(trimmed)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(trimmed, "%Y-%m-%d")
                .ok()
                .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc())
        })
}

fn core_status_to_tempora(status: CoreEventStatus) -> EventStatus {
    match status {
        CoreEventStatus::Confirmed => EventStatus::Confirmed,
        CoreEventStatus::Tentative => EventStatus::Tentative,
        CoreEventStatus::Cancelled => EventStatus::Cancelled,
    }
}

fn tempora_status_to_core(status: EventStatus) -> CoreEventStatus {
    match status {
        EventStatus::Confirmed => CoreEventStatus::Confirmed,
        EventStatus::Tentative => CoreEventStatus::Tentative,
        EventStatus::Cancelled => CoreEventStatus::Cancelled,
    }
}

fn visibility_to_tempora(v: CoreVisibility) -> String {
    match v {
        CoreVisibility::Default => "default".to_string(),
        CoreVisibility::Public => "public".to_string(),
        CoreVisibility::Private | CoreVisibility::Confidential => "private".to_string(),
    }
}

fn visibility_to_core(v: &str) -> CoreVisibility {
    match v.trim() {
        "public" => CoreVisibility::Public,
        "private" => CoreVisibility::Private,
        _ => CoreVisibility::Default,
    }
}

fn reminder_method_to_core(m: ReminderMethod) -> CoreReminderMethod {
    match m {
        ReminderMethod::Popup => CoreReminderMethod::Popup,
        ReminderMethod::Email => CoreReminderMethod::Email,
    }
}

fn reminder_method_from_core(m: CoreReminderMethod) -> ReminderMethod {
    match m {
        CoreReminderMethod::Popup => ReminderMethod::Popup,
        CoreReminderMethod::Email => ReminderMethod::Email,
    }
}

fn draft_to_event_record(
    draft: &gcalendar_core::ics::IcsEventDraft,
    cal: &CalendarRecord,
    id: String,
    now: DateTime<Utc>,
) -> Option<EventRecord> {
    let e = &draft.event;
    if e.summary.trim().is_empty() || e.end < e.start {
        return None;
    }
    if e.color_id == Some(0) {
        return None;
    }
    let mut overrides = Vec::with_capacity(e.reminders.len());
    for r in &e.reminders {
        let factor = match r.unit {
            CoreReminderUnit::Minute => 1,
            CoreReminderUnit::Hour => 60,
            CoreReminderUnit::Day => 60 * 24,
            CoreReminderUnit::Week => 60 * 24 * 7,
        };
        let minutes_i = r.amount.max(0).saturating_mul(factor);
        if minutes_i > 40_320 {
            return None;
        }
        overrides.push(ReminderRule {
            method: reminder_method_from_core(r.method),
            minutes: minutes_i as u32,
        });
    }
    let overrides = validate_reminders(&overrides).ok()?;

    let attendees: Vec<Attendee> = e
        .attendees
        .iter()
        .map(|a| Attendee {
            email: a.email.clone(),
            display_name: a.display_name.clone(),
            response_status: a
                .response_status
                .as_deref()
                .map(RsvpStatus::from_db)
                .unwrap_or(RsvpStatus::NeedsAction),
            organizer: false,
            is_self: false,
            optional: a.optional,
        })
        .collect();

    let start_raw = e.start.to_rfc3339_opts(SecondsFormat::Secs, true);
    let end_raw = e.end.to_rfc3339_opts(SecondsFormat::Secs, true);
    let start_at = canonical_start_key(&start_raw, e.all_day);
    let end_at = canonical_start_key(&end_raw, e.all_day);

    let start_tz = e
        .start_timezone
        .clone()
        .filter(|z| !z.trim().is_empty())
        .unwrap_or_else(|| "UTC".to_string());
    let end_tz = e
        .end_timezone
        .clone()
        .filter(|z| !z.trim().is_empty())
        .unwrap_or_else(|| start_tz.clone());

    let rrule = e
        .rrule
        .as_deref()
        .map(|r| r.trim().strip_prefix("RRULE:").unwrap_or(r.trim()).to_string())
        .filter(|r| !r.is_empty());

    let provenance = if cal.provenance == Provenance::Google {
        Provenance::Google
    } else {
        Provenance::Local
    };

    Some(EventRecord {
        id,
        calendar_id: cal.id.clone(),
        ical_uid: e.external_id.clone(),
        summary: e.summary.clone(),
        description: e.description.clone().unwrap_or_default(),
        location: e.location.clone().unwrap_or_default(),
        start_at,
        end_at,
        start_tz,
        end_tz,
        is_all_day: e.all_day,
        color_id: e.color_id.map(|c| c.to_string()),
        status: core_status_to_tempora(e.status),
        visibility: visibility_to_tempora(e.visibility),
        transparency: "opaque".to_string(),
        rrule,
        exdate: e.exdates.clone(),
        rdate: e.rdates.clone(),
        recurring_event_id: None,
        original_start_time: None,
        use_default_reminders: false,
        reminders_overrides: overrides,
        organizer_email: e.organizer.clone(),
        organizer_display_name: None,
        is_organizer: true,
        guests_can_modify: false,
        self_rsvp: RsvpStatus::Accepted,
        attendees,
        conference_url: None,
        conference_data_json: None,
        pending_meet: false,
        pending_send_updates: None,
        provenance,
        etag: None,
        updated_at: now.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        deleted_at: None,
    })
}

fn select_import_calendar(db: &Db) -> Result<CalendarRecord, crate::models::AppError> {
    let calendars = db.list_calendars()?;
    if calendars.is_empty() {
        return Err(crate::models::AppError::validation(
            "No target calendar for import",
        ));
    }
    let is_writable = |c: &CalendarRecord| {
        !matches!(c.access_role, AccessRole::Reader | AccessRole::FreeBusyReader)
    };
    calendars
        .iter()
        .find(|c| c.is_primary && is_writable(c))
        .or_else(|| calendars.iter().find(|c| is_writable(c)))
        .cloned()
        .ok_or_else(|| {
            crate::models::AppError::forbidden("Cannot import events into a read-only calendar")
        })
}

fn existing_core_events(db: &Db) -> Result<Vec<CoreEvent>, crate::models::AppError> {
    let from = Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
    let (masters, exceptions) = db.list_events_for_expansion(from, to, None)?;
    Ok(masters
        .into_iter()
        .chain(exceptions)
        .filter_map(|ev| {
            let start = parse_event_datetime(&ev.start_at, ev.is_all_day)?;
            let end = parse_event_datetime(&ev.end_at, ev.is_all_day)?;
            Some(CoreEvent {
                id: ev.id.clone(),
                account_id: String::new(),
                calendar_id: ev.calendar_id.clone(),
                external_id: ev.ical_uid.clone(),
                source_key: None,
                summary: ev.summary.clone(),
                description: None,
                location: None,
                start,
                end,
                all_day: ev.is_all_day,
                start_timezone: None,
                end_timezone: None,
                rrule: None,
                exdates: Vec::new(),
                rdates: Vec::new(),
                recurring_event_id: None,
                original_start_time: None,
                reminders: Vec::new(),
                attendees: Vec::new(),
                organizer: None,
                conferences: Vec::new(),
                status: CoreEventStatus::Confirmed,
                visibility: CoreVisibility::Default,
                color_id: None,
                etag: None,
                deleted_at: None,
            })
        })
        .collect())
}

/// Parse one `.ics` document, dedup by UID against stored rows, validate every
/// draft with Tempora's reminder rules, persist surviving rows, and queue a
/// Google Create op for Google-backed target calendars. Returns localized-ready
/// counts; warnings + UID duplicates count as skipped, validation rejects as
/// failed.
pub fn import_ics_content_to_db(
    db: &Db,
    content: &str,
    now: DateTime<Utc>,
) -> Result<IcsImportResultDto, crate::models::AppError> {
    let cal = select_import_calendar(db)?;
    let imp = parse_ics_in(content, "local", &cal.id)
        .map_err(|e| crate::models::AppError::validation(e.to_string()))?;
    let existing = existing_core_events(db)?;
    let drafts = dedup_by_uid(imp.events.iter(), &existing);
    let duplicate_skips = imp.events.len() - drafts.len();
    let stamp = now.timestamp_millis();
    let mut imported = 0usize;
    let mut failed = 0usize;
    let mut ops: Vec<NewSyncQueueOp> = Vec::new();

    for (i, draft) in drafts.iter().enumerate() {
        let id = format!("local_ics_{stamp}_{i}");
        let Some(ev) = draft_to_event_record(draft, &cal, id, now) else {
            failed += 1;
            continue;
        };
        db.upsert_event(&ev)?;
        imported += 1;
        if cal.provenance == Provenance::Google {
            let entity_id = ev.id.clone();
            let payload = json!({
                "calendarId": cal.id.clone(),
                "event": ev,
                "createMeet": false,
                "sendUpdates": null,
            });
            ops.push(NewSyncQueueOp {
                txn_group_id: uuid::Uuid::new_v4().to_string(),
                step_index: 0,
                entity_type: SyncQueueEntity::Event,
                entity_id,
                action: SyncQueueAction::Create,
                payload_json: payload.to_string(),
            });
        }
    }
    if !ops.is_empty() {
        db.enqueue_sync_ops(&ops)?;
    }

    Ok(IcsImportResultDto {
        imported,
        skipped: duplicate_skips + imp.warnings.len(),
        failed,
    })
}

/// Read the file at `path` and import its content. The trimmed string is used
/// directly as a filesystem path by the typed-path modal (and dropped files).
pub fn import_ics_file_to_db(
    db: &Db,
    path: &str,
    now: DateTime<Utc>,
) -> Result<IcsImportResultDto, crate::models::AppError> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Err(crate::models::AppError::validation(
            "Enter a path to an .ics file",
        ));
    }
    let content = std::fs::read_to_string(trimmed)
        .map_err(|e| crate::models::AppError::validation(format!("{e}")))?;
    import_ics_content_to_db(db, &content, now)
}

fn instance_to_core_event(ev: &EventInstance) -> Option<CoreEvent> {
    let start = parse_event_datetime(&ev.start_at, ev.is_all_day)?;
    let end = parse_event_datetime(&ev.end_at, ev.is_all_day)?;
    let attendees = ev
        .attendees
        .iter()
        .map(|a| CoreAttendee {
            email: a.email.clone(),
            display_name: a.display_name.clone(),
            response_status: Some(a.response_status.as_str().to_string()),
            optional: a.optional,
        })
        .collect();
    let organizers = ev.organizer_email.clone();
    let conferences = ev
        .meeting_url
        .as_deref()
        .filter(|u| !u.trim().is_empty())
        .map(|url| vec![CoreConference {
            name: "Meeting".to_string(),
            entry_point: url.to_string(),
        }])
        .unwrap_or_default();
    let reminders = ev
        .effective_reminders
        .iter()
        .map(|r| CoreReminder {
            method: reminder_method_to_core(r.method),
            amount: r.minutes as i64,
            unit: CoreReminderUnit::Minute,
        })
        .collect();
    Some(CoreEvent {
        id: ev.event_id.clone(),
        account_id: String::new(),
        calendar_id: ev.calendar_id.clone(),
        external_id: None,
        source_key: None,
        summary: ev.summary.clone(),
        description: if ev.description.trim().is_empty() {
            None
        } else {
            Some(ev.description.clone())
        },
        location: if ev.location.trim().is_empty() {
            None
        } else {
            Some(ev.location.clone())
        },
        start,
        end,
        all_day: ev.is_all_day,
        start_timezone: if ev.start_tz.trim().is_empty() {
            None
        } else {
            Some(ev.start_tz.clone())
        },
        end_timezone: if ev.end_tz.trim().is_empty() {
            None
        } else {
            Some(ev.end_tz.clone())
        },
        rrule: None,
        exdates: Vec::new(),
        rdates: Vec::new(),
        recurring_event_id: None,
        original_start_time: None,
        reminders,
        attendees,
        organizer: organizers,
        conferences,
        status: tempora_status_to_core(ev.status),
        visibility: visibility_to_core(&ev.visibility),
        color_id: ev
            .color_id
            .as_deref()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .filter(|c| *c >= 1),
        etag: None,
        deleted_at: None,
    })
}

/// Materialize every occurrence of the selected calendars inside `[from, to]`
/// as expanded VEVENTs (current-range export), resolve colours through the
/// effective event palette, and write `gcalendar-YYYY-MM-DD.ics` into `dir`
/// (or beside the DB, falling back to the temp dir when no DB path exists).
/// Returns `(document, written_path)`.
pub fn export_ics_range(
    db: &Db,
    local_tz: &str,
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    dir: Option<&str>,
) -> Result<(String, String), crate::models::AppError> {
    let calendars = db.list_calendars()?;
    let selected_ids: Vec<String> = calendars
        .iter()
        .filter(|c| c.is_selected)
        .map(|c| c.id.clone())
        .collect();
    let cal_map: HashMap<String, CalendarRecord> =
        calendars.iter().map(|c| (c.id.clone(), c.clone())).collect();
    let (masters, exceptions) = db.list_events_for_expansion(from, to, Some(&selected_ids))?;
    let tz: Tz = local_tz.parse().unwrap_or(chrono_tz::UTC);
    let instances = expand_events(&masters, &exceptions, &cal_map, from, to, tz);

    let mut core_events = Vec::with_capacity(instances.len());
    let mut palette: Vec<(u8, String)> = Vec::new();
    for inst in &instances {
        let Some(core) = instance_to_core_event(inst) else {
            continue;
        };
        if let Some(cid) = core.color_id
            && !palette.iter().any(|(id, _)| *id == cid)
        {
            palette.push((cid, inst.effective_color_hex.clone()));
        }
        core_events.push(core);
    }
    let doc = export_ics_expanded_with_palette(&core_events, from, to, &palette);

    let target_dir = match dir.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let p = Path::new(d);
            if !p.is_dir() {
                return Err(crate::models::AppError::validation(format!(
                    "not a directory: {d}"
                )));
            }
            p.to_path_buf()
        }
        None => db
            .database_path()
            .and_then(|p| p.parent())
            .map(|p| p.to_path_buf())
            .unwrap_or_else(std::env::temp_dir),
    };
    let file = target_dir.join(format!("gcalendar-{}.ics", from.format("%Y-%m-%d")));
    std::fs::write(&file, &doc)
        .map_err(|e| crate::models::AppError::internal(format!("write .ics failed: {e}")))?;
    Ok((doc, file.to_string_lossy().to_string()))
}

/// Parse a range timestamp from the UI (RFC3339 preferred; a bare `YYYY-MM-DD`
/// bound maps to UTC midnight for `from` / 23:59:59 for `to`).
pub fn parse_range_bound(raw: &str, is_end: bool) -> Result<DateTime<Utc>, crate::models::AppError> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Ok(dt.with_timezone(&Utc));
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(raw.get(..10).unwrap_or(raw), "%Y-%m-%d") {
        let naive = if is_end {
            date.and_hms_opt(23, 59, 59)
        } else {
            date.and_hms_opt(0, 0, 0)
        }
        .ok_or_else(|| crate::models::AppError::validation("Invalid date bound"))?;
        return Ok(naive.and_utc());
    }
    Err(crate::models::AppError::validation(format!(
        "Invalid range timestamp: {raw}"
    )))
}
