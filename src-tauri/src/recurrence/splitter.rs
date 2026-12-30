use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Utc};
use chrono_tz::Tz;
use serde_json::json;
use uuid::Uuid;

use crate::db::{NewSyncQueueOp, SyncQueueAction, SyncQueueEntity};
use crate::models::{
    normalize_transparency, normalize_visibility, AppError, Attendee, EditScope, EventRecord,
    EventStatus, Provenance, RsvpStatus, SendUpdates, UpdateEventInput,
};
use crate::recurrence::expander::{build_rrule_set, canonical_start_key, parse_rfc3339_utc};
use crate::recurrence::reminders::validate_reminders;

#[derive(Debug, Clone)]
pub struct SplitPlan {
    pub upsert_events: Vec<EventRecord>,
    pub soft_delete_event_ids: Vec<String>,
    pub queue_ops: Vec<NewSyncQueueOp>,
    pub resulting_event_id: String,
}

pub fn strip_rrule_prefix(raw: &str) -> String {
    raw.trim()
        .strip_prefix("RRULE:")
        .unwrap_or(raw.trim())
        .to_string()
}

pub fn truncate_rrule_until(rrule: &str, cutoff_until: &str) -> String {
    let cleaned = strip_rrule_prefix(rrule);
    let mut parts: Vec<String> = cleaned
        .split(';')
        .map(|s| s.trim())
        .filter(|s| {
            !s.is_empty()
                && !s.to_ascii_uppercase().starts_with("COUNT=")
                && !s.to_ascii_uppercase().starts_with("UNTIL=")
        })
        .map(|s| s.to_string())
        .collect();
    parts.push(format!("UNTIL={cutoff_until}"));
    parts.join(";")
}

pub fn google_instance_id(master_id: &str, original_start: &str, is_all_day: bool) -> String {
    if is_all_day {
        let compact = original_start.get(..10).unwrap_or(original_start).replace('-', "");
        format!("{master_id}_{compact}")
    } else if let Some(dt) = parse_rfc3339_utc(original_start) {
        format!("{master_id}_{}", dt.format("%Y%m%dT%H%M%SZ"))
    } else {
        format!("{master_id}_{original_start}")
    }
}

fn check_edit_permission(ev: &EventRecord, input: &UpdateEventInput) -> Result<(), AppError> {
    if ev.is_organizer || ev.guests_can_modify {
        return Ok(());
    }
    if input.scope == EditScope::ThisAndFollowing {
        return Err(AppError::forbidden(
            "Only organizer can split recurring series",
        ));
    }
    let touches_schedule = input.calendar_id.is_some()
        || input.summary.is_some()
        || input.description.is_some()
        || input.location.is_some()
        || input.start_at.is_some()
        || input.end_at.is_some()
        || input.start_tz.is_some()
        || input.end_tz.is_some()
        || input.is_all_day.is_some()
        || input.rrule.is_some()
        || input.clear_rrule == Some(true)
        || input.attendees.is_some()
        || input.create_meet == Some(true)
        || input.visibility.is_some()
        || input.transparency.is_some();
    if touches_schedule {
        return Err(AppError::forbidden(
            "Only organizer can modify schedule or details of this event",
        ));
    }
    Ok(())
}

fn apply_update_fields(ev: &mut EventRecord, input: &UpdateEventInput, now_iso: &str) -> Result<(), AppError> {
    if let Some(cal_id) = &input.calendar_id {
        ev.calendar_id = cal_id.clone();
    }
    if let Some(summary) = &input.summary {
        ev.summary = summary.clone();
    }
    if let Some(description) = &input.description {
        ev.description = description.clone();
    }
    if let Some(location) = &input.location {
        ev.location = location.clone();
    }
    if let Some(is_all_day) = input.is_all_day {
        ev.is_all_day = is_all_day;
    }
    if let Some(start_at) = &input.start_at {
        ev.start_at = canonical_start_key(start_at, ev.is_all_day);
    } else if input.is_all_day.is_some() {
        ev.start_at = canonical_start_key(&ev.start_at, ev.is_all_day);
    }
    if let Some(end_at) = &input.end_at {
        ev.end_at = canonical_start_key(end_at, ev.is_all_day);
    } else if input.is_all_day.is_some() {
        ev.end_at = canonical_start_key(&ev.end_at, ev.is_all_day);
    }
    if let Some(start_tz) = &input.start_tz {
        ev.start_tz = start_tz.clone();
    }
    if let Some(end_tz) = &input.end_tz {
        ev.end_tz = end_tz.clone();
    }
    if input.clear_color_id == Some(true) {
        ev.color_id = None;
    } else if let Some(cid) = &input.color_id {
        ev.color_id = Some(cid.clone());
    }
    if input.clear_rrule == Some(true) {
        ev.rrule = None;
    } else if let Some(r) = &input.rrule {
        let stripped = strip_rrule_prefix(r);
        ev.rrule = if stripped.is_empty() { None } else { Some(stripped) };
    }
    if let Some(use_def) = input.use_default_reminders {
        ev.use_default_reminders = use_def;
        if use_def && input.reminders_overrides.is_none() {
            ev.reminders_overrides.clear();
        }
    }
    if let Some(overrides) = &input.reminders_overrides {
        ev.reminders_overrides = validate_reminders(overrides)?;
    }
    if let Some(attendees) = &input.attendees {
        let prev = std::mem::take(&mut ev.attendees);
        ev.attendees = attendees
            .iter()
            .map(|a| {
                let existing = prev
                    .iter()
                    .find(|old| old.email.eq_ignore_ascii_case(&a.email));
                match existing {
                    Some(old) => Attendee {
                        email: old.email.clone(),
                        display_name: a.display_name.clone().or_else(|| old.display_name.clone()),
                        response_status: old.response_status,
                        organizer: old.organizer,
                        is_self: old.is_self,
                        optional: a.optional.unwrap_or(old.optional),
                    },
                    None => Attendee {
                        email: a.email.clone(),
                        display_name: a.display_name.clone(),
                        response_status: RsvpStatus::NeedsAction,
                        organizer: false,
                        is_self: false,
                        optional: a.optional.unwrap_or(false),
                    },
                }
            })
            .collect();
    }
    if input.create_meet == Some(true) && ev.conference_url.is_none() {
        ev.pending_meet = true;
    }
    if let Some(su) = input.send_updates {
        ev.pending_send_updates = Some(su);
    }
    if let Some(vis) = &input.visibility {
        ev.visibility = normalize_visibility(Some(vis));
    }
    if let Some(trans) = &input.transparency {
        ev.transparency = normalize_transparency(Some(trans));
    }
    ev.updated_at = now_iso.to_string();
    Ok(())
}

fn is_before_or_equal_start(split_start: &str, master_start: &str, is_all_day: bool) -> bool {
    if is_all_day {
        split_start.get(..10).unwrap_or(split_start)
            <= master_start.get(..10).unwrap_or(master_start)
    } else {
        match (parse_rfc3339_utc(split_start), parse_rfc3339_utc(master_start)) {
            (Some(s), Some(m)) => s <= m,
            _ => split_start <= master_start,
        }
    }
}

fn is_on_or_after(candidate: &str, boundary: &str, is_all_day: bool) -> bool {
    if is_all_day {
        candidate.get(..10).unwrap_or(candidate) >= boundary.get(..10).unwrap_or(boundary)
    } else {
        match (parse_rfc3339_utc(candidate), parse_rfc3339_utc(boundary)) {
            (Some(c), Some(b)) => c >= b,
            _ => candidate >= boundary,
        }
    }
}

fn shift_timestamp(raw: &str, delta: Duration, is_all_day: bool) -> String {
    if delta.num_seconds() == 0 {
        return raw.to_string();
    }
    if is_all_day {
        if let Ok(d) = NaiveDate::parse_from_str(raw.get(..10).unwrap_or(raw), "%Y-%m-%d") {
            return (d + Duration::days(delta.num_days())).format("%Y-%m-%d").to_string();
        }
        raw.to_string()
    } else if let Some(dt) = parse_rfc3339_utc(raw) {
        (dt + delta).format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        raw.to_string()
    }
}

fn compute_delta_start(old_split_start: &str, new_start_opt: Option<&str>, is_all_day: bool) -> Duration {
    let Some(new_start) = new_start_opt else {
        return Duration::zero();
    };
    if is_all_day {
        if let (Ok(old_d), Ok(new_d)) = (
            NaiveDate::parse_from_str(old_split_start.get(..10).unwrap_or(old_split_start), "%Y-%m-%d"),
            NaiveDate::parse_from_str(new_start.get(..10).unwrap_or(new_start), "%Y-%m-%d"),
        ) {
            return Duration::days((new_d - old_d).num_days());
        }
        Duration::zero()
    } else if let (Some(old_dt), Some(new_dt)) = (parse_rfc3339_utc(old_split_start), parse_rfc3339_utc(new_start)) {
        new_dt - old_dt
    } else {
        Duration::zero()
    }
}

fn compute_cutoff_until(split_start: &str, is_all_day: bool) -> Result<String, AppError> {
    if is_all_day {
        let d = NaiveDate::parse_from_str(split_start.get(..10).unwrap_or(split_start), "%Y-%m-%d")
            .map_err(|_| AppError::validation("Invalid all-day split start date"))?;
        Ok((d - Duration::days(1)).format("%Y%m%d").to_string())
    } else {
        let dt = parse_rfc3339_utc(split_start)
            .ok_or_else(|| AppError::validation("Invalid RFC 3339 split start timestamp"))?;
        Ok((dt - Duration::seconds(1)).format("%Y%m%dT%H%M%SZ").to_string())
    }
}

fn count_occurrences_before(master: &EventRecord, split_start: &str) -> u32 {
    let local_tz: Tz = master.start_tz.parse().unwrap_or(chrono_tz::UTC);
    let Some((set, ev_tz, _, _)) = build_rrule_set(master, local_tz) else {
        return 0;
    };
    let rrule_tz = rrule::Tz::from(ev_tz);
    let split_utc: DateTime<Utc> = if master.is_all_day {
        let Ok(d) = NaiveDate::parse_from_str(split_start.get(..10).unwrap_or(split_start), "%Y-%m-%d") else {
            return 0;
        };
        d.and_hms_opt(0, 0, 0).expect("valid midnight").and_utc()
    } else {
        let Some(dt) = parse_rfc3339_utc(split_start) else {
            return 0;
        };
        dt
    };
    let before_bound = split_utc.with_timezone(&rrule_tz);
    let res = set.before(before_bound).all(5000);
    res.dates
        .into_iter()
        .filter(|d| d.with_timezone(&Utc) < split_utc)
        .count() as u32
}

fn adjust_rrule_count_after_split(master: &EventRecord, split_start: &str) -> Option<String> {
    let raw = master.rrule.as_deref()?;
    let cleaned = strip_rrule_prefix(raw);
    let mut found_count: Option<u32> = None;
    for part in cleaned.split(';') {
        if let Some(val) = part
            .trim()
            .strip_prefix("COUNT=")
            .or_else(|| part.trim().strip_prefix("count="))
        {
            found_count = val.parse::<u32>().ok();
        }
    }
    let Some(orig_count) = found_count else {
        return Some(cleaned);
    };
    let prior = count_occurrences_before(master, split_start);
    let remaining = orig_count.saturating_sub(prior);
    if remaining <= 1 {
        return None;
    }
    let parts: Vec<String> = cleaned
        .split(';')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.to_ascii_uppercase().starts_with("COUNT=") {
                format!("COUNT={remaining}")
            } else {
                s.to_string()
            }
        })
        .collect();
    Some(parts.join(";"))
}

fn compute_shifted_occurrence_end(master: &EventRecord, orig_key: &str) -> String {
    if master.is_all_day {
        if let (Ok(ms), Ok(me), Ok(os)) = (
            NaiveDate::parse_from_str(master.start_at.get(..10).unwrap_or(&master.start_at), "%Y-%m-%d"),
            NaiveDate::parse_from_str(master.end_at.get(..10).unwrap_or(&master.end_at), "%Y-%m-%d"),
            NaiveDate::parse_from_str(orig_key.get(..10).unwrap_or(orig_key), "%Y-%m-%d"),
        ) {
            let span = (me - ms).num_days().max(1);
            return (os + Duration::days(span)).format("%Y-%m-%d").to_string();
        }
    } else if let (Some(ms), Some(me), Some(os)) = (
        parse_rfc3339_utc(&master.start_at),
        parse_rfc3339_utc(&master.end_at),
        parse_rfc3339_utc(orig_key),
    ) {
        let dur = (me - ms).max(Duration::minutes(0));
        return (os + dur).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    }
    master.end_at.clone()
}

fn event_to_sync_payload_with_source(ev: &EventRecord, source_calendar_id: Option<&str>) -> String {
    let mut payload = json!({
        "calendarId": ev.calendar_id,
        "event": ev,
        "createMeet": ev.pending_meet,
        "sendUpdates": ev.pending_send_updates.map(|s| s.as_str()),
        "expectedEtag": ev.etag,
    });
    if let Some(src) = source_calendar_id {
        payload["sourceCalendarId"] = json!(src);
    }
    payload.to_string()
}

fn event_to_sync_payload(ev: &EventRecord) -> String {
    event_to_sync_payload_with_source(ev, None)
}

fn ensure_schedule_edit_permission(master: &EventRecord) -> Result<(), AppError> {
    if master.is_organizer || master.guests_can_modify {
        Ok(())
    } else {
        Err(AppError::forbidden(
            "Only organizer can modify schedule or details of this event",
        ))
    }
}

fn resolve_series_master<'a>(
    target: &'a EventRecord,
    maybe_master: Option<&'a EventRecord>,
) -> Result<&'a EventRecord, AppError> {
    if target.recurring_event_id.is_some() {
        maybe_master.ok_or_else(|| AppError::not_found("Recurring master not found"))
    } else {
        Ok(target)
    }
}

fn parse_exdate_token(raw: &str, ev_tz: Tz) -> Option<DateTime<Utc>> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(t) {
        return Some(dt.with_timezone(&Utc));
    }
    if t.len() == 16 && t.ends_with('Z') {
        let naive = NaiveDateTime::parse_from_str(&t[..15], "%Y%m%dT%H%M%S").ok()?;
        return Some(naive.and_utc());
    }
    if t.len() == 15 {
        let naive = NaiveDateTime::parse_from_str(t, "%Y%m%dT%H%M%S").ok()?;
        let local = match ev_tz.from_local_datetime(&naive) {
            LocalResult::Single(d) => d,
            LocalResult::Ambiguous(early, _) => early,
            LocalResult::None => return None,
        };
        return Some(local.with_timezone(&Utc));
    }
    if t.len() == 8 && t.chars().all(|c| c.is_ascii_digit()) {
        let date = NaiveDate::parse_from_str(t, "%Y%m%d").ok()?;
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc());
    }
    if t.len() == 10 {
        let date = NaiveDate::parse_from_str(t, "%Y-%m-%d").ok()?;
        return Some(date.and_hms_opt(0, 0, 0)?.and_utc());
    }
    None
}

fn canonical_occurrence_start(
    instance_start: Option<&str>,
    target: &EventRecord,
    master: &EventRecord,
) -> Result<String, AppError> {
    let raw = match instance_start {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Err(AppError::validation("instanceStart is required"));
            }
            trimmed
        }
        None => target
            .original_start_time
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AppError::validation("instanceStart is required"))?,
    };
    if master.is_all_day {
        let date_raw = raw.get(..10).unwrap_or(raw);
        let date = NaiveDate::parse_from_str(date_raw, "%Y-%m-%d")
            .map_err(|_| AppError::validation("Invalid all-day occurrence date"))?;
        let master_start = NaiveDate::parse_from_str(
            master.start_at.get(..10).unwrap_or(&master.start_at),
            "%Y-%m-%d",
        )
        .map_err(|_| AppError::validation("Invalid all-day series start"))?;
        if date < master_start {
            return Err(AppError::validation("Occurrence is before series start"));
        }
        Ok(date.format("%Y-%m-%d").to_string())
    } else {
        let dt = parse_rfc3339_utc(raw)
            .ok_or_else(|| AppError::validation("Invalid RFC 3339 occurrence timestamp"))?;
        let master_start = parse_rfc3339_utc(&master.start_at)
            .ok_or_else(|| AppError::validation("Invalid series start timestamp"))?;
        if dt < master_start {
            return Err(AppError::validation("Occurrence is before series start"));
        }
        Ok(dt.format("%Y-%m-%dT%H:%M:%SZ").to_string())
    }
}

fn close_rrule_until_preserving_tokens(rrule: &str, cutoff_until: &str) -> String {
    let cleaned = strip_rrule_prefix(rrule);
    let mut parts: Vec<String> = cleaned
        .split(';')
        .map(|s| s.trim())
        .filter(|s| !s.is_empty() && !s.to_ascii_uppercase().starts_with("UNTIL="))
        .map(str::to_string)
        .collect();
    parts.push(format!("UNTIL={cutoff_until}"));
    parts.join(";")
}

fn token_is_before_cut(raw: &str, occ_key: &str, master: &EventRecord, ev_tz: Tz) -> bool {
    if master.is_all_day {
        match parse_exdate_token(raw, chrono_tz::UTC) {
            Some(dt) => dt.format("%Y-%m-%d").to_string().as_str() < occ_key,
            None => true,
        }
    } else {
        let Some(cut) = parse_rfc3339_utc(occ_key) else {
            return true;
        };
        match parse_exdate_token(raw, ev_tz) {
            Some(dt) => dt < cut,
            None => true,
        }
    }
}

fn duplicate_event_start_end(target: &EventRecord) -> Result<(String, String), AppError> {
    if target.is_all_day {
        let start_raw = target.start_at.get(..10).unwrap_or(&target.start_at);
        let end_raw = target.end_at.get(..10).unwrap_or(&target.end_at);
        let start_date = NaiveDate::parse_from_str(start_raw, "%Y-%m-%d")
            .map_err(|_| AppError::validation("Invalid all-day event start"))?;
        let end_date = NaiveDate::parse_from_str(end_raw, "%Y-%m-%d")
            .map_err(|_| AppError::validation("Invalid all-day event end"))?;
        let shifted = gcalendar_core::recurrence::duplicate_shift(
            start_date.and_hms_opt(0, 0, 0).expect("valid midnight").and_utc(),
            target.rrule.as_deref(),
        );
        let shifted_date = shifted.date_naive();
        let span_days = (end_date - start_date).num_days().max(0);
        let shifted_end = shifted_date + Duration::days(span_days);
        Ok((
            shifted_date.format("%Y-%m-%d").to_string(),
            shifted_end.format("%Y-%m-%d").to_string(),
        ))
    } else {
        let start = parse_rfc3339_utc(&target.start_at)
            .ok_or_else(|| AppError::validation("Invalid event start timestamp"))?;
        let end = parse_rfc3339_utc(&target.end_at)
            .ok_or_else(|| AppError::validation("Invalid event end timestamp"))?;
        let shifted = gcalendar_core::recurrence::duplicate_shift(start, target.rrule.as_deref());
        let duration = (end - start).max(Duration::zero());
        let shifted_end = shifted + duration;
        Ok((
            shifted.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
            shifted_end.format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        ))
    }
}

/// 0.10.0/0.16.0 overlay: duplicate an event under a fresh unique id. Copies
/// every field (reminders, attendees, RRULE/EXDATE/RDATE and conference data)
/// while resetting identity, shifts the start by one recurrence unit and
/// preserves the duration; Google-provenance copies queue a full-fidelity
/// `create` outbox op.
pub fn plan_event_duplicate(
    target: &EventRecord,
    new_id: &str,
    title_suffix: &str,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    let suffix = title_suffix.trim();
    if suffix.is_empty() {
        return Err(AppError::validation("titleSuffix is required"));
    }
    if new_id.trim().is_empty() {
        return Err(AppError::validation("Duplicate event id is required"));
    }
    if new_id == target.id {
        return Err(AppError::validation("Duplicate event id must be unique"));
    }
    let (start_at, end_at) = duplicate_event_start_end(target)?;
    let summary = if target.summary.trim().is_empty() {
        suffix.to_string()
    } else {
        format!("{} {}", target.summary, suffix)
    };
    let mut copy = target.clone();
    copy.id = new_id.to_string();
    copy.summary = summary;
    copy.start_at = start_at;
    copy.end_at = end_at;
    copy.ical_uid = None;
    copy.etag = None;
    copy.recurring_event_id = None;
    copy.original_start_time = None;
    copy.deleted_at = None;
    copy.updated_at = now_iso.to_string();

    let mut queue_ops = Vec::new();
    if copy.provenance == Provenance::Google {
        queue_ops.push(NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: copy.id.clone(),
            action: SyncQueueAction::Create,
            payload_json: event_to_sync_payload(&copy),
        });
    }
    Ok(SplitPlan {
        upsert_events: vec![copy],
        soft_delete_event_ids: Vec::new(),
        queue_ops,
        resulting_event_id: new_id.to_string(),
    })
}

/// 0.16.0 overlay: convert a series master (or any series occurrence) into a
/// plain one-off — clears RRULE, EXDATE/RDATE and series identity, keeps every
/// other field, tombstones linked exception rows and queues a full-fidelity
/// patch for Google-provenance masters.
pub fn plan_event_make_one_off(
    target: &EventRecord,
    maybe_master: Option<&EventRecord>,
    all_exceptions: &[EventRecord],
    send_updates: Option<SendUpdates>,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    let master = resolve_series_master(target, maybe_master)?;
    ensure_schedule_edit_permission(master)?;
    if master.rrule.is_none() {
        return Err(AppError::validation("Event is not recurring"));
    }
    let mut updated = master.clone();
    updated.rrule = None;
    updated.exdate.clear();
    updated.rdate.clear();
    updated.recurring_event_id = None;
    updated.original_start_time = None;
    if let Some(su) = send_updates {
        updated.pending_send_updates = Some(su);
    }
    updated.updated_at = now_iso.to_string();

    let soft_delete_event_ids = all_exceptions
        .iter()
        .filter(|ex| ex.deleted_at.is_none())
        .map(|ex| ex.id.clone())
        .collect::<Vec<_>>();
    let queue_ops = if updated.provenance == Provenance::Google {
        vec![NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: updated.id.clone(),
            action: SyncQueueAction::Patch,
            payload_json: event_to_sync_payload(&updated),
        }]
    } else {
        Vec::new()
    };
    let resulting_event_id = updated.id.clone();
    Ok(SplitPlan {
        upsert_events: vec![updated],
        soft_delete_event_ids,
        queue_ops,
        resulting_event_id,
    })
}

/// 0.9.0 overlay: skip a single occurrence by appending its EXDATE token
/// (DATE for all-day, UTC DATE-TIME for timed). Idempotent across accepted
/// EXDATE spellings; an already-excluded instant returns an empty plan.
pub fn plan_event_skip_occurrence(
    target: &EventRecord,
    maybe_master: Option<&EventRecord>,
    instance_start: Option<&str>,
    send_updates: Option<SendUpdates>,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    let master = resolve_series_master(target, maybe_master)?;
    ensure_schedule_edit_permission(master)?;
    if master.rrule.is_none() {
        return Err(AppError::validation("Event is not recurring"));
    }
    let occ_key = canonical_occurrence_start(instance_start, target, master)?;
    let ev_tz: Tz = if master.is_all_day {
        chrono_tz::UTC
    } else {
        master.start_tz.parse().unwrap_or(chrono_tz::UTC)
    };
    let occ_utc = parse_rfc3339_utc(&occ_key);
    let already_excluded = master.exdate.iter().any(|raw| {
        if master.is_all_day {
            parse_exdate_token(raw, chrono_tz::UTC)
                .map(|dt| dt.format("%Y-%m-%d").to_string() == occ_key)
                .unwrap_or(false)
        } else {
            occ_utc
                .and_then(|occ| parse_exdate_token(raw, ev_tz).map(|dt| dt == occ))
                .unwrap_or(false)
        }
    });
    if already_excluded {
        return Ok(SplitPlan {
            upsert_events: Vec::new(),
            soft_delete_event_ids: Vec::new(),
            queue_ops: Vec::new(),
            resulting_event_id: master.id.clone(),
        });
    }
    let token = if master.is_all_day {
        NaiveDate::parse_from_str(&occ_key, "%Y-%m-%d")
            .expect("validated all-day date")
            .format("%Y%m%d")
            .to_string()
    } else {
        parse_rfc3339_utc(&occ_key)
            .expect("validated RFC 3339 timestamp")
            .format("%Y%m%dT%H%M%SZ")
            .to_string()
    };
    let mut updated = master.clone();
    updated.exdate.push(token);
    if let Some(su) = send_updates {
        updated.pending_send_updates = Some(su);
    }
    updated.updated_at = now_iso.to_string();

    let queue_ops = if updated.provenance == Provenance::Google {
        vec![NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: updated.id.clone(),
            action: SyncQueueAction::Patch,
            payload_json: event_to_sync_payload(&updated),
        }]
    } else {
        Vec::new()
    };
    let resulting_event_id = updated.id.clone();
    Ok(SplitPlan {
        upsert_events: vec![updated],
        soft_delete_event_ids: Vec::new(),
        queue_ops,
        resulting_event_id,
    })
}

/// 0.9.0 overlay: close the series exclusively before `instance_start`
/// (timed UNTIL = cut - 1s, all-day DATE UNTIL = cut date - 1 day), preserve
/// other RRULE tokens, drop EXDATE/RDATE on or after the cut and tombstone
/// exceptions on or after the cut.
pub fn plan_event_end_series(
    target: &EventRecord,
    maybe_master: Option<&EventRecord>,
    all_exceptions: &[EventRecord],
    instance_start: Option<&str>,
    send_updates: Option<SendUpdates>,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    let master = resolve_series_master(target, maybe_master)?;
    ensure_schedule_edit_permission(master)?;
    let rrule_raw = master
        .rrule
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| AppError::validation("Event is not recurring"))?;
    let occ_key = canonical_occurrence_start(instance_start, target, master)?;
    let cutoff_until = compute_cutoff_until(&occ_key, master.is_all_day)?;
    let ev_tz: Tz = if master.is_all_day {
        chrono_tz::UTC
    } else {
        master.start_tz.parse().unwrap_or(chrono_tz::UTC)
    };

    let mut updated = master.clone();
    updated.rrule = Some(close_rrule_until_preserving_tokens(rrule_raw, &cutoff_until));
    updated.exdate = master
        .exdate
        .iter()
        .filter(|raw| token_is_before_cut(raw, &occ_key, master, ev_tz))
        .cloned()
        .collect();
    updated.rdate = master
        .rdate
        .iter()
        .filter(|raw| token_is_before_cut(raw, &occ_key, master, ev_tz))
        .cloned()
        .collect();
    if let Some(su) = send_updates {
        updated.pending_send_updates = Some(su);
    }
    updated.updated_at = now_iso.to_string();

    let mut soft_delete_event_ids = Vec::new();
    for ex in all_exceptions {
        if ex.deleted_at.is_none()
            && ex
                .original_start_time
                .as_deref()
                .is_some_and(|o| is_on_or_after(o, &occ_key, master.is_all_day))
        {
            soft_delete_event_ids.push(ex.id.clone());
        }
    }

    let queue_ops = if updated.provenance == Provenance::Google {
        vec![NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: updated.id.clone(),
            action: SyncQueueAction::Patch,
            payload_json: event_to_sync_payload(&updated),
        }]
    } else {
        Vec::new()
    };
    let resulting_event_id = updated.id.clone();
    Ok(SplitPlan {
        upsert_events: vec![updated],
        soft_delete_event_ids,
        queue_ops,
        resulting_event_id,
    })
}

pub fn plan_event_update(
    target: &EventRecord,
    maybe_master: Option<&EventRecord>,
    all_exceptions_of_master: &[EventRecord],
    input: &UpdateEventInput,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    check_edit_permission(target, input)?;

    // Determine effective master when editing All or ThisAndFollowing from an exception row.
    let effective_scope = if target.rrule.is_none() && target.recurring_event_id.is_none() {
        EditScope::All
    } else {
        input.scope
    };

    match effective_scope {
        EditScope::All => {
            let mut master = if target.recurring_event_id.is_some() {
                maybe_master.cloned().unwrap_or_else(|| target.clone())
            } else {
                target.clone()
            };
            let original_calendar_id = master.calendar_id.clone();
            check_edit_permission(&master, input)?;
            apply_update_fields(&mut master, input, now_iso)?;

            let mut queue_ops = Vec::new();
            if master.provenance == Provenance::Google {
                let source_cal = (master.calendar_id != original_calendar_id)
                    .then_some(original_calendar_id.as_str());
                let txn_group_id = Uuid::new_v4().to_string();
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id,
                    step_index: 0,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: master.id.clone(),
                    action: SyncQueueAction::Patch,
                    payload_json: event_to_sync_payload_with_source(&master, source_cal),
                });
            }

            let id = master.id.clone();
            Ok(SplitPlan {
                upsert_events: vec![master],
                soft_delete_event_ids: Vec::new(),
                queue_ops,
                resulting_event_id: id,
            })
        }

        EditScope::Single => {
            if target.recurring_event_id.is_some() {
                let mut exc = target.clone();
                apply_update_fields(&mut exc, input, now_iso)?;
                let mut queue_ops = Vec::new();
                if exc.provenance == Provenance::Google {
                    queue_ops.push(NewSyncQueueOp {
                        txn_group_id: Uuid::new_v4().to_string(),
                        step_index: 0,
                        entity_type: SyncQueueEntity::Event,
                        entity_id: exc.id.clone(),
                        action: SyncQueueAction::Patch,
                        payload_json: event_to_sync_payload(&exc),
                    });
                }
                let id = exc.id.clone();
                return Ok(SplitPlan {
                    upsert_events: vec![exc],
                    soft_delete_event_ids: Vec::new(),
                    queue_ops,
                    resulting_event_id: id,
                });
            }

            // Target is recurring master; instance_start must identify the virtual occurrence.
            let orig_start_raw = input
                .instance_start
                .as_deref()
                .ok_or_else(|| AppError::validation("instanceStart is required for single-occurrence edit"))?;
            let orig_key = canonical_start_key(orig_start_raw, target.is_all_day);

            if let Some(existing) = all_exceptions_of_master.iter().find(|e| {
                e.original_start_time
                    .as_deref()
                    .is_some_and(|o| canonical_start_key(o, target.is_all_day) == orig_key)
            }) {
                let mut exc = existing.clone();
                apply_update_fields(&mut exc, input, now_iso)?;
                let mut queue_ops = Vec::new();
                if exc.provenance == Provenance::Google {
                    queue_ops.push(NewSyncQueueOp {
                        txn_group_id: Uuid::new_v4().to_string(),
                        step_index: 0,
                        entity_type: SyncQueueEntity::Event,
                        entity_id: exc.id.clone(),
                        action: SyncQueueAction::Patch,
                        payload_json: event_to_sync_payload(&exc),
                    });
                }
                let id = exc.id.clone();
                return Ok(SplitPlan {
                    upsert_events: vec![exc],
                    soft_delete_event_ids: Vec::new(),
                    queue_ops,
                    resulting_event_id: id,
                });
            }

            let exc_id = if target.provenance == Provenance::Google && !target.id.starts_with("local_") {
                google_instance_id(&target.id, &orig_key, target.is_all_day)
            } else {
                format!("local_{}", Uuid::new_v4().simple())
            };

            let mut exc = target.clone();
            exc.id = exc_id.clone();
            exc.rrule = None;
            exc.exdate.clear();
            exc.rdate.clear();
            exc.recurring_event_id = Some(target.id.clone());
            exc.original_start_time = Some(orig_key.clone());

            // Default occurrence start/end from orig_key + master duration if input omitted them
            if input.start_at.is_none() {
                exc.start_at = orig_key.clone();
            }
            if input.end_at.is_none() {
                exc.end_at = compute_shifted_occurrence_end(target, &orig_key);
            }

            apply_update_fields(&mut exc, input, now_iso)?;

            let mut queue_ops = Vec::new();
            if exc.provenance == Provenance::Google {
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id: Uuid::new_v4().to_string(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: exc_id.clone(),
                    action: SyncQueueAction::Patch,
                    payload_json: json!({
                        "calendarId": exc.calendar_id,
                        "masterId": target.id,
                        "originalStartTime": orig_key,
                        "event": exc,
                        "createMeet": exc.pending_meet,
                        "sendUpdates": exc.pending_send_updates.map(|s| s.as_str()),
                    })
                    .to_string(),
                });
            }

            Ok(SplitPlan {
                upsert_events: vec![exc],
                soft_delete_event_ids: Vec::new(),
                queue_ops,
                resulting_event_id: exc_id,
            })
        }

        EditScope::ThisAndFollowing => {
            let master = if target.recurring_event_id.is_some() {
                maybe_master.ok_or_else(|| AppError::not_found("Recurring master not found"))?
            } else {
                target
            };
            check_edit_permission(master, input)?;

            let split_start_raw = input
                .instance_start
                .as_deref()
                .or(target.original_start_time.as_deref())
                .ok_or_else(|| {
                    AppError::validation("instanceStart is required for this_and_following edit")
                })?;
            let split_start = canonical_start_key(split_start_raw, master.is_all_day);

            // Degenerate case: splitting at or before first occurrence is equivalent to editing All.
            if is_before_or_equal_start(&split_start, &master.start_at, master.is_all_day) {
                let mut all_input = input.clone();
                all_input.scope = EditScope::All;
                return plan_event_update(master, None, all_exceptions_of_master, &all_input, now_iso);
            }

            let cutoff_until = compute_cutoff_until(&split_start, master.is_all_day)?;
            let mut old_master = master.clone();
            if let Some(r) = old_master.rrule.as_deref() {
                old_master.rrule = Some(truncate_rrule_until(r, &cutoff_until));
            }
            old_master.exdate = master
                .exdate
                .iter()
                .filter(|d| !is_on_or_after(d, &split_start, master.is_all_day))
                .cloned()
                .collect();
            old_master.rdate = master
                .rdate
                .iter()
                .filter(|d| !is_on_or_after(d, &split_start, master.is_all_day))
                .cloned()
                .collect();
            old_master.updated_at = now_iso.to_string();

            let new_master_id = format!("local_{}", Uuid::new_v4().simple());
            let mut new_master = master.clone();
            new_master.id = new_master_id.clone();
            new_master.ical_uid = None;
            new_master.etag = None;
            new_master.recurring_event_id = None;
            new_master.original_start_time = None;
            new_master.start_at = split_start.clone();
            if !master.is_all_day {
                if let (Some(ms), Some(me), Some(ss)) = (
                    parse_rfc3339_utc(&master.start_at),
                    parse_rfc3339_utc(&master.end_at),
                    parse_rfc3339_utc(&split_start),
                ) {
                    new_master.end_at = (ss + (me - ms)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
                }
            } else if let (Ok(ms), Ok(me), Ok(ss)) = (
                NaiveDate::parse_from_str(master.start_at.get(..10).unwrap_or(&master.start_at), "%Y-%m-%d"),
                NaiveDate::parse_from_str(master.end_at.get(..10).unwrap_or(&master.end_at), "%Y-%m-%d"),
                NaiveDate::parse_from_str(&split_start, "%Y-%m-%d"),
            ) {
                let span = (me - ms).num_days().max(1);
                new_master.end_at = (ss + Duration::days(span)).format("%Y-%m-%d").to_string();
            }

            new_master.exdate = master
                .exdate
                .iter()
                .filter(|d| is_on_or_after(d, &split_start, master.is_all_day))
                .cloned()
                .collect();
            new_master.rdate = master
                .rdate
                .iter()
                .filter(|d| is_on_or_after(d, &split_start, master.is_all_day))
                .cloned()
                .collect();
            new_master.rrule = adjust_rrule_count_after_split(master, &split_start);

            let delta_start =
                compute_delta_start(&split_start, input.start_at.as_deref(), master.is_all_day);
            apply_update_fields(&mut new_master, input, now_iso)?;

            let txn_group_id = Uuid::new_v4().to_string();
            let mut queue_ops = Vec::new();
            if master.provenance == Provenance::Google {
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id: txn_group_id.clone(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: old_master.id.clone(),
                    action: SyncQueueAction::Patch,
                    payload_json: json!({
                        "calendarId": old_master.calendar_id,
                        "rrule": old_master.rrule,
                        "exdate": old_master.exdate,
                        "rdate": old_master.rdate,
                        "expectedEtag": old_master.etag,
                    })
                    .to_string(),
                });
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id: txn_group_id.clone(),
                    step_index: 1,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: new_master_id.clone(),
                    action: SyncQueueAction::Create,
                    payload_json: event_to_sync_payload(&new_master),
                });
            }

            let mut upsert_events = vec![old_master, new_master];
            let mut reparent_step = 2i32;

            for ex in all_exceptions_of_master {
                if ex.deleted_at.is_some() {
                    continue;
                }
                let Some(orig) = ex.original_start_time.as_deref() else {
                    continue;
                };
                if !is_on_or_after(orig, &split_start, master.is_all_day) {
                    continue;
                }
                let mut updated_ex = ex.clone();
                updated_ex.recurring_event_id = Some(new_master_id.clone());
                let new_orig = shift_timestamp(orig, delta_start, master.is_all_day);
                updated_ex.original_start_time = Some(new_orig.clone());
                updated_ex.updated_at = now_iso.to_string();

                if master.provenance == Provenance::Google {
                    queue_ops.push(NewSyncQueueOp {
                        txn_group_id: txn_group_id.clone(),
                        step_index: reparent_step,
                        entity_type: SyncQueueEntity::Event,
                        entity_id: updated_ex.id.clone(),
                        action: SyncQueueAction::ReparentException,
                        payload_json: json!({
                            "calendarId": updated_ex.calendar_id,
                            "masterId": new_master_id,
                            "originalStartTime": new_orig,
                            "event": updated_ex,
                        })
                        .to_string(),
                    });
                    reparent_step += 1;
                }

                upsert_events.push(updated_ex);
            }

            Ok(SplitPlan {
                upsert_events,
                soft_delete_event_ids: Vec::new(),
                queue_ops,
                resulting_event_id: new_master_id,
            })
        }
    }
}

pub fn plan_event_delete(
    target: &EventRecord,
    maybe_master: Option<&EventRecord>,
    all_exceptions_of_master: &[EventRecord],
    scope: EditScope,
    instance_start: Option<&str>,
    send_updates: Option<SendUpdates>,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    if !target.is_organizer && !target.guests_can_modify {
        return Err(AppError::forbidden(
            "Only organizer can delete this event or series",
        ));
    }

    let effective_scope = if target.rrule.is_none() && target.recurring_event_id.is_none() {
        EditScope::All
    } else {
        scope
    };

    match effective_scope {
        EditScope::All => {
            let master = if target.recurring_event_id.is_some() {
                maybe_master.unwrap_or(target)
            } else {
                target
            };
            let mut soft_delete_ids = vec![master.id.clone()];
            for ex in all_exceptions_of_master {
                if ex.deleted_at.is_none() {
                    soft_delete_ids.push(ex.id.clone());
                }
            }
            let mut queue_ops = Vec::new();
            if master.provenance == Provenance::Google && !master.id.starts_with("local_") {
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id: Uuid::new_v4().to_string(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: master.id.clone(),
                    action: SyncQueueAction::Delete,
                    payload_json: json!({
                        "calendarId": master.calendar_id,
                        "sendUpdates": send_updates.map(|s| s.as_str()),
                        "expectedEtag": master.etag,
                    })
                    .to_string(),
                });
            }
            Ok(SplitPlan {
                upsert_events: Vec::new(),
                soft_delete_event_ids: soft_delete_ids,
                queue_ops,
                resulting_event_id: master.id.clone(),
            })
        }

        EditScope::Single => {
            if target.recurring_event_id.is_some() {
                let mut exc = target.clone();
                exc.status = EventStatus::Cancelled;
                exc.deleted_at = Some(now_iso.to_string());
                exc.updated_at = now_iso.to_string();
                let mut queue_ops = Vec::new();
                if exc.provenance == Provenance::Google && !exc.id.starts_with("local_") {
                    queue_ops.push(NewSyncQueueOp {
                        txn_group_id: Uuid::new_v4().to_string(),
                        step_index: 0,
                        entity_type: SyncQueueEntity::Event,
                        entity_id: exc.id.clone(),
                        action: SyncQueueAction::Delete,
                        payload_json: json!({
                            "calendarId": exc.calendar_id,
                            "masterId": exc.recurring_event_id,
                            "originalStartTime": exc.original_start_time,
                            "sendUpdates": send_updates.map(|s| s.as_str()),
                        })
                        .to_string(),
                    });
                }
                let id = exc.id.clone();
                return Ok(SplitPlan {
                    upsert_events: vec![exc],
                    soft_delete_event_ids: Vec::new(),
                    queue_ops,
                    resulting_event_id: id,
                });
            }

            let orig_raw = instance_start.ok_or_else(|| {
                AppError::validation("instanceStart is required for single-occurrence delete")
            })?;
            let orig_key = canonical_start_key(orig_raw, target.is_all_day);
            let exc_id = if target.provenance == Provenance::Google && !target.id.starts_with("local_") {
                google_instance_id(&target.id, &orig_key, target.is_all_day)
            } else {
                format!("local_{}", Uuid::new_v4().simple())
            };

            let mut exc = target.clone();
            exc.id = exc_id.clone();
            exc.rrule = None;
            exc.exdate.clear();
            exc.rdate.clear();
            exc.recurring_event_id = Some(target.id.clone());
            exc.original_start_time = Some(orig_key.clone());
            exc.start_at = orig_key.clone();
            exc.status = EventStatus::Cancelled;
            exc.deleted_at = Some(now_iso.to_string());
            exc.updated_at = now_iso.to_string();

            let mut queue_ops = Vec::new();
            if target.provenance == Provenance::Google && !target.id.starts_with("local_") {
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id: Uuid::new_v4().to_string(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: exc_id.clone(),
                    action: SyncQueueAction::Delete,
                    payload_json: json!({
                        "calendarId": target.calendar_id,
                        "masterId": target.id,
                        "originalStartTime": orig_key,
                        "sendUpdates": send_updates.map(|s| s.as_str()),
                    })
                    .to_string(),
                });
            }

            Ok(SplitPlan {
                upsert_events: vec![exc],
                soft_delete_event_ids: Vec::new(),
                queue_ops,
                resulting_event_id: exc_id,
            })
        }

        EditScope::ThisAndFollowing => {
            let master = if target.recurring_event_id.is_some() {
                maybe_master.ok_or_else(|| AppError::not_found("Recurring master not found"))?
            } else {
                target
            };
            let split_raw = instance_start
                .or(target.original_start_time.as_deref())
                .ok_or_else(|| {
                    AppError::validation("instanceStart is required for this_and_following delete")
                })?;
            let split_start = canonical_start_key(split_raw, master.is_all_day);

            if is_before_or_equal_start(&split_start, &master.start_at, master.is_all_day) {
                return plan_event_delete(
                    master,
                    None,
                    all_exceptions_of_master,
                    EditScope::All,
                    None,
                    send_updates,
                    now_iso,
                );
            }

            let cutoff_until = compute_cutoff_until(&split_start, master.is_all_day)?;
            let mut old_master = master.clone();
            if let Some(r) = old_master.rrule.as_deref() {
                old_master.rrule = Some(truncate_rrule_until(r, &cutoff_until));
            }
            old_master.exdate = master
                .exdate
                .iter()
                .filter(|d| !is_on_or_after(d, &split_start, master.is_all_day))
                .cloned()
                .collect();
            old_master.rdate = master
                .rdate
                .iter()
                .filter(|d| !is_on_or_after(d, &split_start, master.is_all_day))
                .cloned()
                .collect();
            old_master.updated_at = now_iso.to_string();

            let mut soft_delete_ids = Vec::new();
            for ex in all_exceptions_of_master {
                if ex.deleted_at.is_none()
                    && ex
                        .original_start_time
                        .as_deref()
                        .is_some_and(|o| is_on_or_after(o, &split_start, master.is_all_day))
                {
                    soft_delete_ids.push(ex.id.clone());
                }
            }

            let mut queue_ops = Vec::new();
            if master.provenance == Provenance::Google && !master.id.starts_with("local_") {
                queue_ops.push(NewSyncQueueOp {
                    txn_group_id: Uuid::new_v4().to_string(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Event,
                    entity_id: old_master.id.clone(),
                    action: SyncQueueAction::Patch,
                    payload_json: json!({
                        "calendarId": old_master.calendar_id,
                        "rrule": old_master.rrule,
                        "exdate": old_master.exdate,
                        "rdate": old_master.rdate,
                        "sendUpdates": send_updates.map(|s| s.as_str()),
                        "expectedEtag": old_master.etag,
                    })
                    .to_string(),
                });
            }

            let id = old_master.id.clone();
            Ok(SplitPlan {
                upsert_events: vec![old_master],
                soft_delete_event_ids: soft_delete_ids,
                queue_ops,
                resulting_event_id: id,
            })
        }
    }
}

pub fn plan_event_rsvp(
    target: &EventRecord,
    maybe_master: Option<&EventRecord>,
    instance_start: Option<&str>,
    response: RsvpStatus,
    scope: EditScope,
    now_iso: &str,
) -> Result<SplitPlan, AppError> {
    let mut base = if scope == EditScope::All && target.recurring_event_id.is_some() {
        maybe_master.cloned().unwrap_or_else(|| target.clone())
    } else if scope == EditScope::Single && target.rrule.is_some() && target.recurring_event_id.is_none() {
        let orig_raw = instance_start.ok_or_else(|| {
            AppError::validation("instanceStart is required for single-occurrence RSVP")
        })?;
        let orig_key = canonical_start_key(orig_raw, target.is_all_day);
        let exc_id = if target.provenance == Provenance::Google && !target.id.starts_with("local_") {
            google_instance_id(&target.id, &orig_key, target.is_all_day)
        } else {
            format!("local_{}", Uuid::new_v4().simple())
        };
        let mut exc = target.clone();
        exc.id = exc_id;
        exc.rrule = None;
        exc.exdate.clear();
        exc.rdate.clear();
        exc.recurring_event_id = Some(target.id.clone());
        exc.original_start_time = Some(orig_key.clone());
        exc.start_at = orig_key.clone();
        exc.end_at = compute_shifted_occurrence_end(target, &orig_key);
        exc
    } else {
        target.clone()
    };

    base.self_rsvp = response;
    for att in &mut base.attendees {
        if att.is_self {
            att.response_status = response;
        }
    }
    base.updated_at = now_iso.to_string();

    let mut queue_ops = Vec::new();
    if base.provenance == Provenance::Google {
        queue_ops.push(NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: base.id.clone(),
            action: SyncQueueAction::Rsvp,
            payload_json: json!({
                "calendarId": base.calendar_id,
                "masterId": base.recurring_event_id,
                "originalStartTime": base.original_start_time,
                "response": response.as_str(),
                "attendees": base.attendees,
            })
            .to_string(),
        });
    }

    let id = base.id.clone();
    Ok(SplitPlan {
        upsert_events: vec![base],
        soft_delete_event_ids: Vec::new(),
        queue_ops,
        resulting_event_id: id,
    })
}
