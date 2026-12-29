use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use rrule::RRuleSet;

use crate::models::{AccessRole, CalendarRecord, EventInstance, EventRecord, EventStatus};
use crate::recurrence::meeting_url::extract_meeting_url;
use crate::recurrence::reminders::resolve_effective_reminders;

const MAX_OCCURRENCES_PER_WINDOW: u16 = 1000;

pub fn effective_color_hex(color_id: Option<&str>, calendar_bg: &str) -> String {
    match color_id {
        Some("1") => "#7986CB".to_string(),
        Some("2") => "#33B679".to_string(),
        Some("3") => "#8E24AA".to_string(),
        Some("4") => "#E67C73".to_string(),
        Some("5") => "#F6BF26".to_string(),
        Some("6") => "#F4511E".to_string(),
        Some("7") => "#039BE5".to_string(),
        Some("8") => "#616161".to_string(),
        Some("9") => "#3F51B5".to_string(),
        Some("10") => "#0B8043".to_string(),
        Some("11") => "#D50000".to_string(),
        Some(hex) if hex.starts_with('#') => hex.to_string(),
        _ => calendar_bg.to_string(),
    }
}

pub fn build_event_instance(
    ev: &EventRecord,
    cal: Option<&CalendarRecord>,
    is_recurring: bool,
    is_exception: bool,
) -> EventInstance {
    let effective_reminders = resolve_effective_reminders(ev, cal);
    let (meeting_url, meeting_provider) = extract_meeting_url(
        ev.conference_url.as_deref(),
        ev.conference_data_json.as_deref(),
        &ev.location,
        &ev.description,
    );
    let cal_bg = cal.map(|c| c.background_color.as_str()).unwrap_or("#1A73E8");
    let effective_color_hex = effective_color_hex(ev.color_id.as_deref(), cal_bg);
    let instance_key = format!("{}::{}", ev.id, ev.start_at);

    EventInstance {
        instance_key,
        event_id: ev.id.clone(),
        master_event_id: ev.recurring_event_id.clone(),
        calendar_id: ev.calendar_id.clone(),
        summary: ev.summary.clone(),
        description: ev.description.clone(),
        location: ev.location.clone(),
        start_at: ev.start_at.clone(),
        end_at: ev.end_at.clone(),
        start_tz: ev.start_tz.clone(),
        end_tz: ev.end_tz.clone(),
        is_all_day: ev.is_all_day,
        color_id: ev.color_id.clone(),
        effective_color_hex,
        status: ev.status,
        visibility: ev.visibility.clone(),
        transparency: ev.transparency.clone(),
        rrule: ev.rrule.clone(),
        is_recurring,
        is_exception,
        original_start_time: ev.original_start_time.clone(),
        use_default_reminders: ev.use_default_reminders,
        reminders_overrides: ev.reminders_overrides.clone(),
        effective_reminders,
        organizer_email: ev.organizer_email.clone(),
        organizer_display_name: ev.organizer_display_name.clone(),
        is_organizer: ev.is_organizer,
        guests_can_modify: ev.guests_can_modify,
        can_edit_schedule: (ev.is_organizer || ev.guests_can_modify)
            && cal.map_or(true, |c| {
                !matches!(c.access_role, AccessRole::Reader | AccessRole::FreeBusyReader)
            }),
        self_rsvp: ev.self_rsvp,
        attendees: ev.attendees.clone(),
        meeting_url,
        meeting_provider,
        pending_meet: ev.pending_meet,
        pending_send_updates: ev.pending_send_updates,
        provenance: ev.provenance,
        updated_at: ev.updated_at.clone(),
    }
}

pub(crate) fn parse_rfc3339_utc(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|dt| dt.with_timezone(&Utc))
}

fn local_midnight_utc(ymd: &str, tz: Tz) -> Option<DateTime<Utc>> {
    let date = NaiveDate::parse_from_str(ymd.get(..10)?, "%Y-%m-%d").ok()?;
    let midnight = date.and_time(NaiveTime::from_hms_opt(0, 0, 0)?);
    let utc = match tz.from_local_datetime(&midnight) {
        LocalResult::Single(dt) => dt.with_timezone(&Utc),
        LocalResult::Ambiguous(early, _) => early.with_timezone(&Utc),
        LocalResult::None => midnight.and_utc(),
    };
    Some(utc)
}

fn event_utc_bounds(ev: &EventRecord, local_tz: Tz) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    if ev.is_all_day {
        let start = local_midnight_utc(&ev.start_at, local_tz)?;
        let end = local_midnight_utc(&ev.end_at, local_tz)?;
        Some((start, end.max(start + Duration::hours(1))))
    } else {
        let start = parse_rfc3339_utc(&ev.start_at)?;
        let end = parse_rfc3339_utc(&ev.end_at)?;
        Some((start, end.max(start)))
    }
}

pub(crate) fn canonical_start_key(raw: &str, is_all_day: bool) -> String {
    if is_all_day {
        raw.get(..10).unwrap_or(raw).to_string()
    } else if let Some(dt) = parse_rfc3339_utc(raw) {
        dt.format("%Y-%m-%dT%H:%M:%SZ").to_string()
    } else {
        raw.to_string()
    }
}

fn parse_ex_or_rdate(raw: &str, default_tz: Tz) -> Option<DateTime<rrule::Tz>> {
    if let Some(dt) = parse_rfc3339_utc(raw) {
        return Some(dt.with_timezone(&rrule::Tz::from(default_tz)));
    }
    let clean = raw.trim();
    if clean.len() == 8 && clean.chars().all(|c| c.is_ascii_digit()) {
        let date = NaiveDate::parse_from_str(clean, "%Y%m%d").ok()?;
        let dt = date.and_hms_opt(0, 0, 0)?.and_utc();
        return Some(dt.with_timezone(&rrule::Tz::from(default_tz)));
    }
    if clean.len() == 10 {
        let date = NaiveDate::parse_from_str(clean, "%Y-%m-%d").ok()?;
        let dt = date.and_hms_opt(0, 0, 0)?.and_utc();
        return Some(dt.with_timezone(&rrule::Tz::from(default_tz)));
    }
    if clean.len() == 16 && clean.ends_with('Z') {
        let naive = NaiveDateTime::parse_from_str(&clean[..15], "%Y%m%dT%H%M%S").ok()?;
        return Some(naive.and_utc().with_timezone(&rrule::Tz::from(default_tz)));
    }
    if clean.len() == 15 {
        let naive = NaiveDateTime::parse_from_str(clean, "%Y%m%dT%H%M%S").ok()?;
        let tz_dt = match default_tz.from_local_datetime(&naive) {
            LocalResult::Single(d) => d,
            LocalResult::Ambiguous(d, _) => d,
            LocalResult::None => return None,
        };
        return Some(tz_dt.with_timezone(&rrule::Tz::from(default_tz)));
    }
    None
}

pub(crate) fn normalize_rrule_for_rrule_crate(raw_rrule: &str, tz: Tz) -> String {
    let stripped = raw_rrule.trim().strip_prefix("RRULE:").unwrap_or(raw_rrule.trim());
    let parts: Vec<String> = stripped
        .split(';')
        .filter(|p| !p.trim().is_empty())
        .map(|part| {
            let trimmed = part.trim();
            if let Some(until_val) = trimmed.strip_prefix("UNTIL=").or_else(|| trimmed.strip_prefix("until=")) {
                if until_val.len() == 8 && until_val.chars().all(|c| c.is_ascii_digit()) {
                    // Convert 8-digit DATE UNTIL to end-of-day UTC for rrule::RRuleSet compatibility.
                    return format!("UNTIL={until_val}T235959Z");
                }
                if until_val.len() == 15 && !until_val.ends_with('Z') {
                    if let Ok(naive) = NaiveDateTime::parse_from_str(until_val, "%Y%m%dT%H%M%S") {
                        let utc = match tz.from_local_datetime(&naive) {
                            LocalResult::Single(d) => d.with_timezone(&Utc),
                            LocalResult::Ambiguous(d, _) => d.with_timezone(&Utc),
                            LocalResult::None => naive.and_utc(),
                        };
                        return format!("UNTIL={}", utc.format("%Y%m%dT%H%M%SZ"));
                    }
                }
            }
            trimmed.to_string()
        })
        .collect();
    parts.join(";")
}

pub(crate) fn build_rrule_set(
    ev: &EventRecord,
    local_tz: Tz,
) -> Option<(RRuleSet, Tz, Duration, i64)> {
    let raw_rrule = ev.rrule.as_deref()?;
    let ev_tz: Tz = if ev.is_all_day {
        chrono_tz::UTC
    } else {
        ev.start_tz.parse().unwrap_or(local_tz)
    };
    let rrule_tz = rrule::Tz::from(ev_tz);

    if ev.is_all_day {
        let start_date = NaiveDate::parse_from_str(ev.start_at.get(..10)?, "%Y-%m-%d").ok()?;
        let end_date = NaiveDate::parse_from_str(ev.end_at.get(..10)?, "%Y-%m-%d").ok()?;
        let span_days = (end_date - start_date).num_days().max(1);
        let dt_start_str = start_date.format("%Y%m%dT000000Z").to_string();
        let norm = normalize_rrule_for_rrule_crate(raw_rrule, ev_tz);
        let block = format!("DTSTART:{dt_start_str}\nRRULE:{norm}");
        let mut set: RRuleSet = block.parse().ok()?;
        let exdates: Vec<DateTime<rrule::Tz>> = ev
            .exdate
            .iter()
            .filter_map(|s| parse_ex_or_rdate(s, ev_tz))
            .collect();
        let rdates: Vec<DateTime<rrule::Tz>> = ev
            .rdate
            .iter()
            .filter_map(|s| parse_ex_or_rdate(s, ev_tz))
            .collect();
        if !exdates.is_empty() {
            set = set.set_exdates(exdates);
        }
        if !rdates.is_empty() {
            set = set.set_rdates(rdates);
        }
        Some((set, ev_tz, Duration::days(span_days), span_days))
    } else {
        let ev_start_utc = parse_rfc3339_utc(&ev.start_at)?;
        let ev_end_utc = parse_rfc3339_utc(&ev.end_at)?;
        let master_duration = (ev_end_utc - ev_start_utc).max(Duration::minutes(1));
        let dt_local = ev_start_utc.with_timezone(&ev_tz);
        let dt_start_line = if ev_tz == chrono_tz::UTC {
            format!("DTSTART:{}", dt_local.format("%Y%m%dT%H%M%SZ"))
        } else {
            format!("DTSTART;TZID={}:{}", ev_tz.name(), dt_local.format("%Y%m%dT%H%M%S"))
        };
        let norm = normalize_rrule_for_rrule_crate(raw_rrule, ev_tz);
        let block = format!("{dt_start_line}\nRRULE:{norm}");
        let mut set: RRuleSet = block.parse().ok()?;
        let exdates: Vec<DateTime<rrule::Tz>> = ev
            .exdate
            .iter()
            .filter_map(|s| parse_ex_or_rdate(s, ev_tz))
            .collect();
        let rdates: Vec<DateTime<rrule::Tz>> = ev
            .rdate
            .iter()
            .filter_map(|s| parse_ex_or_rdate(s, ev_tz))
            .collect();
        if !exdates.is_empty() {
            set = set.set_exdates(exdates);
        }
        if !rdates.is_empty() {
            set = set.set_rdates(rdates);
        }
        let _ = rrule_tz;
        Some((set, ev_tz, master_duration, 0))
    }
}

pub fn expand_events(
    masters_and_singles: &[EventRecord],
    exceptions: &[EventRecord],
    calendars: &HashMap<String, CalendarRecord>,
    range_start: DateTime<Utc>,
    range_end: DateTime<Utc>,
    local_tz: Tz,
) -> Vec<EventInstance> {
    let mut exc_by_master: HashMap<(String, String), &EventRecord> = HashMap::new();
    for ex in exceptions {
        if let (Some(master_id), Some(orig_start)) =
            (ex.recurring_event_id.as_ref(), ex.original_start_time.as_ref())
        {
            let key = canonical_start_key(orig_start, ex.is_all_day);
            exc_by_master.insert((master_id.clone(), key), ex);
        }
    }

    let mut emitted_exception_ids: HashSet<String> = HashSet::new();
    let mut instances: Vec<EventInstance> = Vec::new();

    for ev in masters_and_singles {
        if ev.deleted_at.is_some() || ev.status == EventStatus::Cancelled {
            continue;
        }
        let cal = calendars.get(&ev.calendar_id);

        if ev.rrule.is_none() {
            if let Some((start_utc, end_utc)) = event_utc_bounds(ev, local_tz) {
                if end_utc > range_start && start_utc < range_end {
                    instances.push(build_event_instance(ev, cal, false, false));
                }
            }
            continue;
        }

        let Some((set, ev_tz, master_duration, span_days)) = build_rrule_set(ev, local_tz) else {
            continue;
        };

        let rrule_tz = rrule::Tz::from(ev_tz);
        let win_start = (range_start - master_duration - Duration::days(1)).with_timezone(&rrule_tz);
        let win_end = (range_end + Duration::days(1)).with_timezone(&rrule_tz);
        let result = set
            .after(win_start)
            .before(win_end)
            .all(MAX_OCCURRENCES_PER_WINDOW);

        for occ in result.dates {
            if ev.is_all_day {
                let occ_date = occ.date_naive();
                let key = occ_date.format("%Y-%m-%d").to_string();
                if let Some(ex) = exc_by_master.get(&(ev.id.clone(), key.clone())) {
                    emitted_exception_ids.insert(ex.id.clone());
                    if ex.deleted_at.is_none() && ex.status != EventStatus::Cancelled {
                        if let Some((ex_start, ex_end)) = event_utc_bounds(ex, local_tz) {
                            if ex_end > range_start && ex_start < range_end {
                                let ex_cal = calendars.get(&ex.calendar_id).or(cal);
                                instances.push(build_event_instance(ex, ex_cal, true, true));
                            }
                        }
                    }
                } else {
                    let occ_end_date = occ_date + Duration::days(span_days);
                    let end_ymd = occ_end_date.format("%Y-%m-%d").to_string();
                    if let (Some(s_utc), Some(e_utc)) = (
                        local_midnight_utc(&key, local_tz),
                        local_midnight_utc(&end_ymd, local_tz),
                    ) {
                        if e_utc > range_start && s_utc < range_end {
                            let mut inst_ev = ev.clone();
                            inst_ev.start_at = key.clone();
                            inst_ev.end_at = end_ymd;
                            inst_ev.original_start_time = Some(key);
                            instances.push(build_event_instance(&inst_ev, cal, true, false));
                        }
                    }
                }
            } else {
                let occ_utc = occ.with_timezone(&Utc);
                let key = occ_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string();

                if let Some(ex) = exc_by_master.get(&(ev.id.clone(), key.clone())) {
                    emitted_exception_ids.insert(ex.id.clone());
                    if ex.deleted_at.is_none() && ex.status != EventStatus::Cancelled {
                        if let Some((ex_start, ex_end)) = event_utc_bounds(ex, local_tz) {
                            if ex_end > range_start && ex_start < range_end {
                                let ex_cal = calendars.get(&ex.calendar_id).or(cal);
                                instances.push(build_event_instance(ex, ex_cal, true, true));
                            }
                        }
                    }
                } else {
                    let occ_end_utc = occ_utc + master_duration;
                    if occ_end_utc > range_start && occ_utc < range_end {
                        let mut inst_ev = ev.clone();
                        inst_ev.start_at = key.clone();
                        inst_ev.end_at = occ_end_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                        inst_ev.original_start_time = Some(key);
                        instances.push(build_event_instance(&inst_ev, cal, true, false));
                    }
                }
            }
        }
    }

    // Pass 2: Exceptions rescheduled INTO the window from an original_start_time outside it.
    for ex in exceptions {
        if emitted_exception_ids.contains(&ex.id)
            || ex.deleted_at.is_some()
            || ex.status == EventStatus::Cancelled
        {
            continue;
        }
        if let Some((ex_start, ex_end)) = event_utc_bounds(ex, local_tz) {
            if ex_end > range_start && ex_start < range_end {
                let cal = calendars.get(&ex.calendar_id);
                instances.push(build_event_instance(ex, cal, true, true));
            }
        }
    }

    instances.sort_by(|a, b| {
        let a_start = event_sort_utc(a, local_tz);
        let b_start = event_sort_utc(b, local_tz);
        a_start
            .cmp(&b_start)
            .then_with(|| (!a.is_all_day).cmp(&(!b.is_all_day)))
            .then_with(|| a.summary.cmp(&b.summary))
    });

    instances
}

fn event_sort_utc(inst: &EventInstance, local_tz: Tz) -> DateTime<Utc> {
    if inst.is_all_day {
        local_midnight_utc(&inst.start_at, local_tz).unwrap_or(DateTime::<Utc>::MAX_UTC)
    } else {
        parse_rfc3339_utc(&inst.start_at).unwrap_or(DateTime::<Utc>::MAX_UTC)
    }
}
