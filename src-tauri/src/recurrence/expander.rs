use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{Mutex, OnceLock};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, Duration, LocalResult, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use chrono_tz::Tz;
use rrule::RRuleSet;

use crate::models::{
    AccessRole, CalendarRecord, EventInstance, EventRecord, EventStatus, MeetingProvider,
    ReminderRule,
};
use crate::recurrence::meeting_url::extract_meeting_url;
use crate::recurrence::reminders::resolve_effective_reminders;

const MAX_OCCURRENCES_PER_WINDOW: u16 = 1000;
const RRULE_SET_CACHE_CAP: usize = 128;

/// Bounded in-memory cache of parsed `RRuleSet`s. Parsing an RRULE block is the
/// hot path for every recurring master on every query window, so we memoize the
/// build result keyed on every field that influences it.
struct RRuleSetCacheEntry {
    value: (RRuleSet, Tz, Duration, i64),
    last_used: u64,
}

struct RRuleSetCache {
    map: HashMap<String, RRuleSetCacheEntry>,
    tick: u64,
}

impl RRuleSetCache {
    fn new() -> Self {
        Self {
            map: HashMap::with_capacity(RRULE_SET_CACHE_CAP),
            tick: 0,
        }
    }

    fn get(&mut self, key: &str) -> Option<(RRuleSet, Tz, Duration, i64)> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let entry = self.map.get_mut(key)?;
        entry.last_used = tick;
        Some(entry.value.clone())
    }

    fn insert(&mut self, key: String, value: (RRuleSet, Tz, Duration, i64)) {
        self.tick = self.tick.wrapping_add(1);
        if self.map.len() >= RRULE_SET_CACHE_CAP && !self.map.contains_key(&key) {
            if let Some(oldest_key) = self
                .map
                .iter()
                .min_by_key(|(_, entry)| entry.last_used)
                .map(|(k, _)| k.clone())
            {
                self.map.remove(&oldest_key);
            }
        }
        self.map.insert(
            key,
            RRuleSetCacheEntry {
                value,
                last_used: self.tick,
            },
        );
    }
}

static RRULE_SET_CACHE: OnceLock<Mutex<RRuleSetCache>> = OnceLock::new();

fn rrule_set_cache() -> &'static Mutex<RRuleSetCache> {
    RRULE_SET_CACHE.get_or_init(|| Mutex::new(RRuleSetCache::new()))
}

fn rrule_set_cache_lock() -> std::sync::MutexGuard<'static, RRuleSetCache> {
    // Recover from poisoning: a panicking caller must not wedge the cache for
    // everyone else. The cache holds no invariants beyond its own map, so the
    // inner value is safe to reuse.
    rrule_set_cache().lock().unwrap_or_else(|e| e.into_inner())
}

/// Key covers every input that influences the `RRuleSet` build result:
/// identity, rrule string, bounds, tz/all-day interpretation, exdate/rdate
/// contents, local tz fallback, and updated_at/etag so same-id edits that keep
/// the same values in other fields still miss (defensive: values changed =>
/// fresh parse).
fn rrule_set_cache_key(ev: &EventRecord, local_tz: Tz) -> String {
    fn push_field(buf: &mut String, field: &str) {
        let _ = write!(buf, "{}:{}|", field.len(), field);
    }
    let mut key = String::with_capacity(256);
    push_field(&mut key, local_tz.name());
    push_field(&mut key, &ev.id);
    push_field(&mut key, ev.rrule.as_deref().unwrap_or(""));
    push_field(&mut key, &ev.start_at);
    push_field(&mut key, &ev.end_at);
    push_field(&mut key, &ev.start_tz);
    push_field(&mut key, if ev.is_all_day { "1" } else { "0" });
    push_field(&mut key, &ev.exdate.len().to_string());
    for d in &ev.exdate {
        push_field(&mut key, d);
    }
    push_field(&mut key, &ev.rdate.len().to_string());
    for d in &ev.rdate {
        push_field(&mut key, d);
    }
    push_field(&mut key, &ev.updated_at);
    push_field(&mut key, ev.etag.as_deref().unwrap_or(""));
    key
}

#[cfg(test)]
static RRULE_SET_PARSE_COUNT: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
pub(crate) fn rrule_set_cache_clear() {
    rrule_set_cache_lock().map.clear();
    RRULE_SET_PARSE_COUNT.store(0, Ordering::SeqCst);
}

#[cfg(test)]
pub(crate) fn rrule_set_cache_len() -> usize {
    rrule_set_cache_lock().map.len()
}

#[cfg(test)]
pub(crate) fn rrule_set_parse_count() -> u64 {
    RRULE_SET_PARSE_COUNT.load(Ordering::SeqCst)
}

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

/// Overrides for the start/end/original-start fields when materializing a
/// recurring occurrence from its master record. Lets us skip cloning the
/// whole `EventRecord` (attendees, reminders, conference payloads, ...) just
/// to patch three fields.
/// Per-master, per-`expand_events`-call precomputed invariant fields.
/// Everything here depends only on the master record and its calendar, not on
/// the occurrence start/end, so we compute it once per master instead of once
/// per occurrence. Not a global/static cache: calendar defaults, reminders and
/// conference payloads can change between requests and exceptions differ.
struct MasterBuildContext {
    effective_reminders: Vec<ReminderRule>,
    meeting_url: Option<String>,
    meeting_provider: Option<MeetingProvider>,
    effective_color_hex: String,
    can_edit_schedule: bool,
    /// Precomputed `"{id}::"` prefix for `instance_key` so each occurrence only
    /// pays for `start_at` plus one `push_str` of a cached prefix.
    key_prefix: String,
}

impl MasterBuildContext {
    fn compute(ev: &EventRecord, cal: Option<&CalendarRecord>) -> Self {
        let effective_reminders = resolve_effective_reminders(ev, cal);
        let (meeting_url, meeting_provider) = extract_meeting_url(
            ev.conference_url.as_deref(),
            ev.conference_data_json.as_deref(),
            &ev.location,
            &ev.description,
        );
        let cal_bg = cal.map(|c| c.background_color.as_str()).unwrap_or("#1A73E8");
        let effective_color_hex = effective_color_hex(ev.color_id.as_deref(), cal_bg);
        let can_edit_schedule = (ev.is_organizer || ev.guests_can_modify)
            && cal.map_or(true, |c| {
                !matches!(c.access_role, AccessRole::Reader | AccessRole::FreeBusyReader)
            });
        Self {
            effective_reminders,
            meeting_url,
            meeting_provider,
            effective_color_hex,
            can_edit_schedule,
            key_prefix: build_key_prefix(&ev.id),
        }
    }
}

/// `"{id}::"` prefix for `instance_key`, precomputed once per master.
#[inline]
fn build_key_prefix(id: &str) -> String {
    let mut prefix = String::with_capacity(id.len() + 2);
    prefix.push_str(id);
    prefix.push_str("::");
    prefix
}

/// Build `instance_key` as `"{id}::{start_at}"` without `format!` machinery.
/// Byte-for-byte identical to `format!("{}::{}", id, start_at)`.
#[inline]
fn build_instance_key(prefix: &str, start_at: &str) -> String {
    let mut key = String::with_capacity(prefix.len() + start_at.len());
    key.push_str(prefix);
    key.push_str(start_at);
    key
}

struct InstanceOverrides<'a> {
    start_at: &'a str,
    end_at: &'a str,
    original_start_time: &'a str,
}

pub fn build_event_instance(
    ev: &EventRecord,
    cal: Option<&CalendarRecord>,
    is_recurring: bool,
    is_exception: bool,
) -> EventInstance {
    build_event_instance_inner(ev, cal, is_recurring, is_exception, None, None)
}

fn build_event_instance_inner(
    ev: &EventRecord,
    cal: Option<&CalendarRecord>,
    is_recurring: bool,
    is_exception: bool,
    overrides: Option<&InstanceOverrides<'_>>,
    ctx: Option<&MasterBuildContext>,
) -> EventInstance {
    let start_at = overrides.map(|o| o.start_at).unwrap_or(ev.start_at.as_str());
    let end_at = overrides.map(|o| o.end_at).unwrap_or(ev.end_at.as_str());
    let original_start_time: Option<String> = match overrides {
        Some(o) => Some(o.original_start_time.to_string()),
        None => ev.original_start_time.clone(),
    };
    // When a precomputed per-master context is supplied we reuse it verbatim;
    // otherwise compute exactly what the public entry point used to compute.
    let owned_ctx;
    let context = match ctx {
        Some(c) => c,
        None => {
            owned_ctx = MasterBuildContext::compute(ev, cal);
            &owned_ctx
        }
    };
    let effective_reminders = context.effective_reminders.clone();
    let meeting_url = context.meeting_url.clone();
    let meeting_provider = context.meeting_provider;
    let effective_color_hex = context.effective_color_hex.clone();
    let can_edit_schedule = context.can_edit_schedule;
    let instance_key = build_instance_key(&context.key_prefix, start_at);

    EventInstance {
        instance_key,
        event_id: ev.id.clone(),
        master_event_id: ev.recurring_event_id.clone(),
        calendar_id: ev.calendar_id.clone(),
        summary: ev.summary.clone(),
        description: ev.description.clone(),
        location: ev.location.clone(),
        start_at: start_at.to_string(),
        end_at: end_at.to_string(),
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
        original_start_time,
        use_default_reminders: ev.use_default_reminders,
        reminders_overrides: ev.reminders_overrides.clone(),
        effective_reminders,
        organizer_email: ev.organizer_email.clone(),
        organizer_display_name: ev.organizer_display_name.clone(),
        is_organizer: ev.is_organizer,
        guests_can_modify: ev.guests_can_modify,
        can_edit_schedule,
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
    let key = rrule_set_cache_key(ev, local_tz);
    if let Some(hit) = rrule_set_cache_lock().get(&key) {
        return Some(hit);
    }
    let parsed = parse_rrule_set(ev, local_tz);
    #[cfg(test)]
    RRULE_SET_PARSE_COUNT.fetch_add(1, Ordering::SeqCst);
    if let Some(value) = &parsed {
        rrule_set_cache_lock().insert(key, value.clone());
    }
    parsed
}

fn parse_rrule_set(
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
    // Nested map: outer keyed by master id (borrowed), inner by canonical
    // start key. Lookups from the occurrence loop borrow `&str` directly
    // instead of allocating a fresh `(String, String)` tuple per occurrence.
    let mut exc_by_master: HashMap<&str, HashMap<String, &EventRecord>> = HashMap::new();
    for ex in exceptions {
        if let (Some(master_id), Some(orig_start)) =
            (ex.recurring_event_id.as_deref(), ex.original_start_time.as_ref())
        {
            let key = canonical_start_key(orig_start, ex.is_all_day);
            exc_by_master
                .entry(master_id)
                .or_default()
                .insert(key, ex);
        }
    }

    let mut emitted_exception_ids: HashSet<&str> = HashSet::new();
    let mut instances: Vec<(DateTime<Utc>, EventInstance)> = Vec::new();

    for ev in masters_and_singles {
        if ev.deleted_at.is_some() || ev.status == EventStatus::Cancelled {
            continue;
        }
        let cal = calendars.get(&ev.calendar_id);

        if ev.rrule.is_none() {
            if let Some((start_utc, end_utc)) = event_utc_bounds(ev, local_tz) {
                if end_utc > range_start && start_utc < range_end {
                    push_sort_keyed(&mut instances, build_event_instance(ev, cal, false, false), start_utc, local_tz);
                }
            }
            continue;
        }

        let Some((set, ev_tz, master_duration, span_days)) = build_rrule_set(ev, local_tz) else {
            continue;
        };
        // Invariant work for this master, computed once per expand_events call.
        let master_ctx = MasterBuildContext::compute(ev, cal);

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
                if let Some(ex) = exc_by_master
                    .get(ev.id.as_str())
                    .and_then(|m| m.get(key.as_str()))
                {
                    emitted_exception_ids.insert(ex.id.as_str());
                    if ex.deleted_at.is_none() && ex.status != EventStatus::Cancelled {
                        if let Some((ex_start, ex_end)) = event_utc_bounds(ex, local_tz) {
                            if ex_end > range_start && ex_start < range_end {
                                let ex_cal = calendars.get(&ex.calendar_id).or(cal);
                                push_sort_keyed(&mut instances, build_event_instance(ex, ex_cal, true, true), ex_start, local_tz);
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
                            push_sort_keyed(&mut instances, build_event_instance_inner(
                                ev,
                                cal,
                                true,
                                false,
                                Some(&InstanceOverrides {
                                    start_at: &key,
                                    end_at: &end_ymd,
                                    original_start_time: &key,
                                }),
                                Some(&master_ctx),
                            ), s_utc, local_tz);
                        }
                    }
                }
            } else {
                let occ_utc = occ.with_timezone(&Utc);
                let key = occ_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string();

                if let Some(ex) = exc_by_master
                    .get(ev.id.as_str())
                    .and_then(|m| m.get(key.as_str()))
                {
                    emitted_exception_ids.insert(ex.id.as_str());
                    if ex.deleted_at.is_none() && ex.status != EventStatus::Cancelled {
                        if let Some((ex_start, ex_end)) = event_utc_bounds(ex, local_tz) {
                            if ex_end > range_start && ex_start < range_end {
                                let ex_cal = calendars.get(&ex.calendar_id).or(cal);
                                push_sort_keyed(&mut instances, build_event_instance(ex, ex_cal, true, true), ex_start, local_tz);
                            }
                        }
                    }
                } else {
                    let occ_end_utc = occ_utc + master_duration;
                    if occ_end_utc > range_start && occ_utc < range_end {
                        let end_at = occ_end_utc.format("%Y-%m-%dT%H:%M:%SZ").to_string();
                        // Instance start_at is the whole-second `key`, so the
                        // sort key must be the whole-second truncation of occ_utc
                        // to match `event_sort_utc` exactly (RFC3339 nanos would
                        // otherwise survive here but not in the stored string).
                        let sort_key = DateTime::from_timestamp(occ_utc.timestamp(), 0)
                            .unwrap_or(DateTime::<Utc>::MAX_UTC);
                        push_sort_keyed(&mut instances, build_event_instance_inner(
                            ev,
                            cal,
                            true,
                            false,
                            Some(&InstanceOverrides {
                                start_at: &key,
                                end_at: &end_at,
                                original_start_time: &key,
                            }),
                            Some(&master_ctx),
                        ), sort_key, local_tz);
                    }
                }
            }
        }
    }

    // Pass 2: Exceptions rescheduled INTO the window from an original_start_time outside it.
    for ex in exceptions {
        if emitted_exception_ids.contains(ex.id.as_str())
            || ex.deleted_at.is_some()
            || ex.status == EventStatus::Cancelled
        {
            continue;
        }
        if let Some((ex_start, ex_end)) = event_utc_bounds(ex, local_tz) {
            if ex_end > range_start && ex_start < range_end {
                let cal = calendars.get(&ex.calendar_id);
                push_sort_keyed(&mut instances, build_event_instance(ex, cal, true, true), ex_start, local_tz);
            }
        }
    }

    instances.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| (!a.1.is_all_day).cmp(&(!b.1.is_all_day)))
            .then_with(|| a.1.summary.cmp(&b.1.summary))
    });

    instances.into_iter().map(|(_, inst)| inst).collect()
}

/// Push an instance with its precomputed primary sort key. The key MUST equal
/// `event_sort_utc(&instance, local_tz)` — every call site reuses an already
/// parsed timestamp that is identical to what `event_sort_utc` would recompute.
fn push_sort_keyed(
    instances: &mut Vec<(DateTime<Utc>, EventInstance)>,
    inst: EventInstance,
    key: DateTime<Utc>,
    local_tz: Tz,
) {
    debug_assert_eq!(key, event_sort_utc(&inst, local_tz));
    let _ = local_tz; // silence unused-variable lint in release builds
    instances.push((key, inst));
}

// Used by the push-time debug assertion and by tests; in release builds the
// assertion compiles out, so gate the helper to avoid dead-code warnings.
#[cfg(any(test, debug_assertions))]
fn event_sort_utc(inst: &EventInstance, local_tz: Tz) -> DateTime<Utc> {
    if inst.is_all_day {
        local_midnight_utc(&inst.start_at, local_tz).unwrap_or(DateTime::<Utc>::MAX_UTC)
    } else {
        parse_rfc3339_utc(&inst.start_at).unwrap_or(DateTime::<Utc>::MAX_UTC)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{Provenance, RsvpStatus};

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn fixture_event() -> EventRecord {
        EventRecord {
            id: "evt-cache-1".to_string(),
            calendar_id: "cal-1".to_string(),
            ical_uid: Some("uid-cache-1@gcalendar.local".to_string()),
            summary: "Cache fixture".to_string(),
            description: String::new(),
            location: String::new(),
            start_at: "2026-01-05T09:00:00Z".to_string(),
            end_at: "2026-01-05T10:00:00Z".to_string(),
            start_tz: "UTC".to_string(),
            end_tz: "UTC".to_string(),
            is_all_day: false,
            color_id: None,
            status: EventStatus::Confirmed,
            visibility: "default".to_string(),
            transparency: "opaque".to_string(),
            rrule: Some("FREQ=WEEKLY;COUNT=4".to_string()),
            exdate: vec![],
            rdate: vec![],
            recurring_event_id: None,
            original_start_time: None,
            use_default_reminders: true,
            reminders_overrides: vec![],
            organizer_email: None,
            organizer_display_name: None,
            is_organizer: true,
            guests_can_modify: false,
            self_rsvp: RsvpStatus::Accepted,
            attendees: vec![],
            conference_url: None,
            conference_data_json: None,
            pending_meet: false,
            pending_send_updates: None,
            provenance: Provenance::Local,
            etag: Some("etag-v1".to_string()),
            updated_at: "2026-01-01T00:00:00Z".to_string(),
            deleted_at: None,
        }
    }

    fn all_day_fixture() -> EventRecord {
        let mut ev = fixture_event();
        ev.id = "evt-cache-allday".to_string();
        ev.start_at = "2026-01-05".to_string();
        ev.end_at = "2026-01-06".to_string();
        ev.is_all_day = true;
        ev.rrule = Some("FREQ=DAILY;COUNT=5".to_string());
        ev
    }

    fn window() -> (DateTime<Utc>, DateTime<Utc>) {
        (
            DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().with_timezone(&Utc),
            DateTime::parse_from_rfc3339("2026-03-01T00:00:00Z").unwrap().with_timezone(&Utc),
        )
    }

    fn instance_fingerprint(v: &[EventInstance]) -> Vec<(String, String, String, bool)> {
        v.iter()
            .map(|i| {
                (
                    i.instance_key.clone(),
                    i.start_at.clone(),
                    i.end_at.clone(),
                    i.is_recurring,
                )
            })
            .collect()
    }

    #[test]
    fn expand_is_identical_before_and_after_cache_warmup() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let ev = fixture_event();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let masters = vec![ev.clone()];
        let first = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        let second = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(instance_fingerprint(&first), instance_fingerprint(&second));
        assert!(!first.is_empty());
        // First call misses, second call is served from cache.
        assert_eq!(rrule_set_parse_count(), 1);
    }

    #[test]
    fn edit_rrule_gets_fresh_result() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let ev = fixture_event();
        let a = expand_events(&vec![ev.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let mut edited = ev.clone();
        edited.rrule = Some("FREQ=WEEKLY;COUNT=2".to_string());
        edited.updated_at = "2026-01-02T00:00:00Z".to_string();
        let b = expand_events(&vec![edited], &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(a.len(), 4);
        assert_eq!(b.len(), 2);
        assert_eq!(rrule_set_parse_count(), 2);
    }

    #[test]
    fn edit_exdate_gets_fresh_result_no_stale() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let ev = fixture_event();
        let before = expand_events(&vec![ev.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let mut edited = ev.clone();
        edited.exdate = vec!["2026-01-12T09:00:00Z".to_string()];
        edited.updated_at = "2026-01-02T00:00:00Z".to_string();
        let after = expand_events(&vec![edited], &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(before.len(), 4);
        assert_eq!(after.len(), 3);
        assert!(!after.iter().any(|i| i.start_at == "2026-01-12T09:00:00Z"));
    }

    #[test]
    fn edit_rdate_gets_fresh_result() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let ev = fixture_event();
        let before = expand_events(&vec![ev.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let mut edited = ev.clone();
        edited.rdate = vec!["2026-02-10T09:00:00Z".to_string()];
        edited.updated_at = "2026-01-02T00:00:00Z".to_string();
        let after = expand_events(&vec![edited], &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(after.len(), before.len() + 1);
        assert!(after.iter().any(|i| i.start_at == "2026-02-10T09:00:00Z"));
    }

    #[test]
    fn edit_start_tz_gets_fresh_result() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let ev = fixture_event();
        let tz_a: Tz = "Europe/Kyiv".parse().unwrap();
        let a = build_rrule_set(&ev, tz_a).expect("kyiv set");
        let mut edited = ev.clone();
        edited.start_tz = "America/New_York".to_string();
        edited.end_tz = "America/New_York".to_string();
        edited.updated_at = "2026-01-02T00:00:00Z".to_string();
        let b = build_rrule_set(&edited, tz_a).expect("new york set");
        assert_ne!(a.1, b.1);
        assert_eq!(rrule_set_parse_count(), 2);
    }

    #[test]
    fn local_tz_fallback_is_part_of_key() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let mut ev = fixture_event();
        ev.start_tz = "Not/AZone".to_string(); // forces local_tz fallback
        let kyiv: Tz = "Europe/Kyiv".parse().unwrap();
        let utc = chrono_tz::UTC;
        let a = build_rrule_set(&ev, kyiv).expect("kyiv fallback");
        let b = build_rrule_set(&ev, utc).expect("utc fallback");
        assert_eq!(a.1, kyiv);
        assert_eq!(b.1, utc);
        assert_eq!(rrule_set_parse_count(), 2);
    }

    #[test]
    fn same_id_updated_at_only_change_misses_cache() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let ev = fixture_event();
        let _ = build_rrule_set(&ev, chrono_tz::UTC);
        let mut edited = ev.clone();
        edited.updated_at = "2026-01-03T00:00:00Z".to_string();
        let _ = build_rrule_set(&edited, chrono_tz::UTC);
        assert_eq!(rrule_set_parse_count(), 2);
        assert_eq!(rrule_set_cache_len(), 2);
    }

    #[test]
    fn same_id_etag_only_change_misses_cache() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let ev = fixture_event();
        let _ = build_rrule_set(&ev, chrono_tz::UTC);
        let mut edited = ev.clone();
        edited.etag = Some("etag-v2".to_string());
        let _ = build_rrule_set(&edited, chrono_tz::UTC);
        assert_eq!(rrule_set_parse_count(), 2);
    }

    #[test]
    fn lru_cache_is_bounded_and_evicts_oldest() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        // Fill to capacity with distinct events.
        for i in 0..RRULE_SET_CACHE_CAP {
            let mut ev = fixture_event();
            ev.id = format!("lru-{i}");
            ev.updated_at = format!("2026-01-01T00:00:{i:02}Z");
            let _ = build_rrule_set(&ev, chrono_tz::UTC);
        }
        assert_eq!(rrule_set_cache_len(), RRULE_SET_CACHE_CAP);
        // Refresh entry 0 so entry 1 becomes the LRU victim.
        let mut ev0 = fixture_event();
        ev0.id = "lru-0".to_string();
        ev0.updated_at = "2026-01-01T00:00:00Z".to_string();
        let before = rrule_set_parse_count();
        let _ = build_rrule_set(&ev0, chrono_tz::UTC);
        assert_eq!(rrule_set_parse_count(), before, "entry 0 should be a cache hit");
        // Insert one more distinct event; entry 1 should be evicted.
        let mut ev_new = fixture_event();
        ev_new.id = "lru-new".to_string();
        ev_new.updated_at = "2026-01-02T00:00:00Z".to_string();
        let _ = build_rrule_set(&ev_new, chrono_tz::UTC);
        assert_eq!(rrule_set_cache_len(), RRULE_SET_CACHE_CAP);
        // Entry 0 still cached (hit), entry 1 evicted (miss -> parse).
        let before = rrule_set_parse_count();
        let _ = build_rrule_set(&ev0, chrono_tz::UTC);
        assert_eq!(rrule_set_parse_count(), before);
        let mut ev1 = fixture_event();
        ev1.id = "lru-1".to_string();
        ev1.updated_at = "2026-01-01T00:00:01Z".to_string();
        let _ = build_rrule_set(&ev1, chrono_tz::UTC);
        assert_eq!(rrule_set_parse_count(), before + 1);
    }

    #[test]
    fn invalid_rrule_returns_none_and_is_not_cached() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let mut ev = fixture_event();
        ev.rrule = Some("FREQ=NOT_A_FREQ;COUNT=3".to_string());
        assert!(build_rrule_set(&ev, chrono_tz::UTC).is_none());
        assert_eq!(rrule_set_cache_len(), 0);
        // And again — still None, still not cached.
        assert!(build_rrule_set(&ev, chrono_tz::UTC).is_none());
        assert_eq!(rrule_set_cache_len(), 0);
    }

    fn full_fingerprint(v: &[EventInstance]) -> Vec<String> {
        // Full structural comparison via derived Debug — catches field drift
        // that the 4-tuple fingerprint would miss.
        let mut d: Vec<String> = v.iter().map(|i| format!("{:?}", i)).collect();
        d.sort();
        d
    }

    fn old_path_occurrence_instance(
        master: &EventRecord,
        cal: Option<&CalendarRecord>,
        key: &str,
        end_at: String,
    ) -> EventInstance {
        // Replicates the pre-optimization path: clone master, patch fields,
        // then build via the public entry point.
        let mut inst_ev = master.clone();
        inst_ev.start_at = key.to_string();
        inst_ev.end_at = end_at;
        inst_ev.original_start_time = Some(key.to_string());
        build_event_instance(&inst_ev, cal, true, false)
    }

    fn timed_exception(master: &EventRecord) -> EventRecord {
        let mut ex = fixture_event();
        ex.id = "exc-timed-1".to_string();
        ex.rrule = None;
        ex.recurring_event_id = Some(master.id.clone());
        // Original occurrence: 2026-01-12T09:00:00Z (2nd weekly occurrence),
        // moved to a different day/time.
        ex.original_start_time = Some("2026-01-12T09:00:00Z".to_string());
        ex.start_at = "2026-01-13T15:00:00Z".to_string();
        ex.end_at = "2026-01-13T16:00:00Z".to_string();
        ex.summary = "Moved occurrence".to_string();
        ex
    }

    fn pass2_exception(master: &EventRecord) -> EventRecord {
        let mut ex = fixture_event();
        ex.id = "exc-pass2-1".to_string();
        ex.rrule = None;
        ex.recurring_event_id = Some(master.id.clone());
        // Original occurrence lives OUTSIDE the query window; the exception
        // itself was rescheduled INTO it. Must be emitted via pass 2.
        ex.original_start_time = Some("2025-12-01T09:00:00Z".to_string());
        ex.start_at = "2026-02-10T10:00:00Z".to_string();
        ex.end_at = "2026-02-10T11:00:00Z".to_string();
        ex.summary = "Rescheduled in".to_string();
        ex
    }

    fn all_day_exception(master: &EventRecord) -> EventRecord {
        let mut ex = all_day_fixture();
        ex.id = "exc-allday-1".to_string();
        ex.rrule = None;
        ex.recurring_event_id = Some(master.id.clone());
        ex.original_start_time = Some("2026-01-07".to_string());
        ex.start_at = "2026-01-08".to_string();
        ex.end_at = "2026-01-09".to_string();
        ex.summary = "All-day moved".to_string();
        ex
    }

    #[test]
    fn timed_instances_match_old_clone_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = fixture_event();
        let masters = vec![master.clone()];
        let got = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);

        // Expected: each occurrence materialized via the old clone+patch path.
        let master_duration = Duration::hours(1);
        let mut expected = Vec::new();
        for occ_str in [
            "2026-01-05T09:00:00Z",
            "2026-01-12T09:00:00Z",
            "2026-01-19T09:00:00Z",
            "2026-01-26T09:00:00Z",
        ] {
            let occ = DateTime::parse_from_rfc3339(occ_str).unwrap().with_timezone(&Utc);
            let end = (occ + master_duration).format("%Y-%m-%dT%H:%M:%SZ").to_string();
            expected.push(old_path_occurrence_instance(&master, None, occ_str, end));
        }
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
    }

    #[test]
    fn timed_exception_and_pass2_match_expected() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = fixture_event();
        let exc = timed_exception(&master);
        let pass2 = pass2_exception(&master);
        let exceptions = vec![exc.clone(), pass2.clone()];
        let got = expand_events(&vec![master.clone()], &exceptions, &calendars, rs, re, chrono_tz::UTC);

        let master_duration = Duration::hours(1);
        let mut expected = Vec::new();
        for occ_str in [
            "2026-01-05T09:00:00Z",
            "2026-01-19T09:00:00Z",
            "2026-01-26T09:00:00Z",
        ] {
            let occ = DateTime::parse_from_rfc3339(occ_str).unwrap().with_timezone(&Utc);
            let end = (occ + master_duration).format("%Y-%m-%dT%H:%M:%SZ").to_string();
            expected.push(old_path_occurrence_instance(&master, None, occ_str, end));
        }
        expected.push(build_event_instance(&exc, None, true, true));
        expected.push(build_event_instance(&pass2, None, true, true));
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        // The exception occurrence must NOT also appear via the master path.
        assert!(!got.iter().any(|i| i.start_at == "2026-01-12T09:00:00Z"));
        assert_eq!(got.len(), 5);
    }

    #[test]
    fn all_day_instances_match_old_clone_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = all_day_fixture();
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);

        // span_days = 1 for this fixture.
        let days = [
            "2026-01-05", "2026-01-06", "2026-01-07", "2026-01-08", "2026-01-09",
        ];
        let mut expected = Vec::new();
        for d in days {
            let start = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
            let end = (start + Duration::days(1)).format("%Y-%m-%d").to_string();
            expected.push(old_path_occurrence_instance(&master, None, d, end));
        }
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
    }

    #[test]
    fn all_day_exception_matches_expected() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = all_day_fixture();
        let exc = all_day_exception(&master);
        let exceptions = vec![exc.clone()];
        let got = expand_events(&vec![master.clone()], &exceptions, &calendars, rs, re, chrono_tz::UTC);

        let days = [
            "2026-01-05", "2026-01-06", "2026-01-08", "2026-01-09",
        ];
        let mut expected = Vec::new();
        for d in days {
            let start = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
            let end = (start + Duration::days(1)).format("%Y-%m-%d").to_string();
            expected.push(old_path_occurrence_instance(&master, None, d, end));
        }
        expected.push(build_event_instance(&exc, None, true, true));
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        assert_eq!(got.len(), 5);
        // Exception's original occurrence must not appear via master path.
        assert!(!got.iter().any(|i| i.start_at == "2026-01-07" && i.event_id == master.id));
    }

    #[test]
    fn expansion_with_exceptions_is_stable_across_cache_warmup() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = fixture_event();
        let exc = timed_exception(&master);
        let pass2 = pass2_exception(&master);
        let exceptions = vec![exc, pass2];
        let masters = vec![master];
        let first = expand_events(&masters, &exceptions, &calendars, rs, re, chrono_tz::UTC);
        let second = expand_events(&masters, &exceptions, &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(full_fingerprint(&first), full_fingerprint(&second));
        assert_eq!(rrule_set_parse_count(), 1, "second call must be cache-served");
    }

    #[test]
    fn all_day_expansion_stable_across_cache_warmup() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = all_day_fixture();
        let exc = all_day_exception(&master);
        let exceptions = vec![exc];
        let masters = vec![master];
        let first = expand_events(&masters, &exceptions, &calendars, rs, re, "Europe/Kyiv".parse().unwrap());
        let second = expand_events(&masters, &exceptions, &calendars, rs, re, "Europe/Kyiv".parse().unwrap());
        assert_eq!(full_fingerprint(&first), full_fingerprint(&second));
        assert_eq!(rrule_set_parse_count(), 1);
    }

    #[test]
    fn exception_replacing_occurrence_keeps_is_exception_flag_and_key() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = fixture_event();
        let exc = timed_exception(&master);
        let got = expand_events(&vec![master], &vec![exc], &calendars, rs, re, chrono_tz::UTC);
        let moved = got.iter().find(|i| i.start_at == "2026-01-13T15:00:00Z").expect("moved instance");
        assert!(moved.is_exception);
        assert!(moved.is_recurring);
        assert_eq!(moved.master_event_id.as_deref(), Some("evt-cache-1"));
        assert_eq!(moved.original_start_time.as_deref(), Some("2026-01-12T09:00:00Z"));
        // Master-path occurrences carry is_exception=false and original_start_time=set.
        let plain = got.iter().find(|i| i.start_at == "2026-01-05T09:00:00Z").expect("plain instance");
        assert!(!plain.is_exception);
        assert_eq!(plain.original_start_time.as_deref(), Some("2026-01-05T09:00:00Z"));
        assert_eq!(plain.instance_key, "evt-cache-1::2026-01-05T09:00:00Z");
    }

    #[test]
    fn all_day_fixture_expands_and_caches() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let ev = all_day_fixture();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let a = expand_events(&vec![ev.clone()], &[], &calendars, rs, re, "Europe/Kyiv".parse().unwrap());
        let b = expand_events(&vec![ev], &[], &calendars, rs, re, "Europe/Kyiv".parse().unwrap());
        assert_eq!(instance_fingerprint(&a), instance_fingerprint(&b));
        assert_eq!(a.len(), 5);
        assert_eq!(rrule_set_parse_count(), 1);
    }

    #[test]
    fn all_day_exdate_edit_gets_fresh_result() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let ev = all_day_fixture();
        let before = expand_events(&vec![ev.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let mut edited = ev.clone();
        edited.exdate = vec!["2026-01-07".to_string()];
        edited.updated_at = "2026-01-02T00:00:00Z".to_string();
        let after = expand_events(&vec![edited], &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(before.len(), 5);
        assert_eq!(after.len(), 4);
        assert!(!after.iter().any(|i| i.start_at == "2026-01-07"));
    }

    use crate::models::{Attendee, ReminderMethod};

    fn calendar_fixture() -> CalendarRecord {
        CalendarRecord {
            id: "cal-1".to_string(),
            summary: "Fixture calendar".to_string(),
            description: String::new(),
            time_zone: "UTC".to_string(),
            color_id: None,
            background_color: "#123456".to_string(),
            foreground_color: "#FFFFFF".to_string(),
            access_role: AccessRole::Writer,
            is_primary: true,
            is_selected: true,
            default_reminders: vec![ReminderRule {
                method: ReminderMethod::Popup,
                minutes: 10,
            }],
            all_day_default_reminders: vec![ReminderRule {
                method: ReminderMethod::Email,
                minutes: 1440,
            }],
            provenance: Provenance::Local,
            has_sync_token: false,
            updated_at: "2026-01-01T00:00:00Z".to_string(),
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn calendar_map_with_role(role: AccessRole) -> HashMap<String, CalendarRecord> {
        let mut cal = calendar_fixture();
        cal.access_role = role;
        let mut m = HashMap::new();
        m.insert(cal.id.clone(), cal);
        m
    }

    fn calendar_map() -> HashMap<String, CalendarRecord> {
        calendar_map_with_role(AccessRole::Writer)
    }

    fn rich_master_fixture() -> EventRecord {
        let mut ev = fixture_event();
        ev.id = "evt-rich-1".to_string();
        ev.summary = "Rich fixture".to_string();
        ev.description = "standup notes with no links".to_string();
        ev.location = "Room 42".to_string();
        ev.color_id = Some("7".to_string());
        ev.use_default_reminders = true;
        ev.guests_can_modify = true;
        ev.attendees = vec![Attendee {
            email: "ann@example.com".to_string(),
            display_name: Some("Ann".to_string()),
            response_status: RsvpStatus::Accepted,
            organizer: false,
            is_self: false,
            optional: false,
        }];
        ev.conference_data_json = Some(
            r#"{"entryPoints":[{"entryPointType":"video","uri":"https://meet.google.com/abc-defg-hij"}]}"#
                .to_string(),
        );
        ev
    }

    fn rich_all_day_fixture() -> EventRecord {
        let mut ev = rich_master_fixture();
        ev.id = "evt-rich-allday".to_string();
        ev.start_at = "2026-01-05".to_string();
        ev.end_at = "2026-01-06".to_string();
        ev.is_all_day = true;
        ev.rrule = Some("FREQ=DAILY;COUNT=5".to_string());
        ev
    }

    fn rich_timed_exception(master: &EventRecord) -> EventRecord {
        let mut ex = rich_master_fixture();
        ex.id = "exc-rich-1".to_string();
        ex.rrule = None;
        ex.recurring_event_id = Some(master.id.clone());
        ex.original_start_time = Some("2026-01-12T09:00:00Z".to_string());
        ex.start_at = "2026-01-13T15:00:00Z".to_string();
        ex.end_at = "2026-01-13T16:00:00Z".to_string();
        ex.use_default_reminders = false;
        ex.reminders_overrides = vec![];
        // Exception builds its own meeting context: master's must not leak in.
        ex.conference_data_json = None;
        ex.conference_url = Some("https://meet.google.com/xyz-abcd-123".to_string());
        ex.attendees = vec![];
        ex.summary = "Rich moved".to_string();
        ex
    }

    fn rich_pass2_exception(master: &EventRecord) -> EventRecord {
        let mut ex = rich_timed_exception(master);
        ex.id = "exc-rich-pass2".to_string();
        ex.original_start_time = Some("2025-12-01T09:00:00Z".to_string());
        ex.start_at = "2026-02-10T10:00:00Z".to_string();
        ex.end_at = "2026-02-10T11:00:00Z".to_string();
        ex.summary = "Rich rescheduled in".to_string();
        ex
    }

    fn expected_timed_occurrences(
        master: &EventRecord,
        cal: Option<&CalendarRecord>,
        occ_strs: &[&str],
    ) -> Vec<EventInstance> {
        let master_duration = Duration::hours(1);
        let mut expected = Vec::new();
        for occ_str in occ_strs {
            let occ = DateTime::parse_from_rfc3339(occ_str).unwrap().with_timezone(&Utc);
            let end = (occ + master_duration).format("%Y-%m-%dT%H:%M:%SZ").to_string();
            expected.push(old_path_occurrence_instance(master, cal, occ_str, end));
        }
        expected
    }

    const TIMED_OCCS: [&str; 4] = [
        "2026-01-05T09:00:00Z",
        "2026-01-12T09:00:00Z",
        "2026-01-19T09:00:00Z",
        "2026-01-26T09:00:00Z",
    ];

    #[test]
    fn rich_timed_with_calendar_matches_old_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let master = rich_master_fixture();
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);

        let expected = expected_timed_occurrences(&master, calendars.get("cal-1"), &TIMED_OCCS);
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));

        // Spot-check the hoisted invariant fields themselves.
        let plain = got
            .iter()
            .find(|i| i.start_at == "2026-01-05T09:00:00Z")
            .expect("plain instance");
        assert_eq!(
            plain.effective_reminders,
            vec![ReminderRule {
                method: ReminderMethod::Popup,
                minutes: 10,
            }]
        );
        assert_eq!(
            plain.meeting_url.as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
        assert_eq!(plain.meeting_provider, Some(MeetingProvider::Meet));
        assert_eq!(plain.effective_color_hex, "#039BE5"); // color_id "7"
        assert!(plain.can_edit_schedule);
        assert_eq!(plain.attendees.len(), 1);
        // Every occurrence reuses the same hoisted values.
        for inst in &got {
            assert_eq!(inst.effective_reminders, plain.effective_reminders);
            assert_eq!(inst.meeting_url, plain.meeting_url);
            assert_eq!(inst.effective_color_hex, plain.effective_color_hex);
            assert_eq!(inst.can_edit_schedule, plain.can_edit_schedule);
        }
    }

    #[test]
    fn rich_all_day_with_calendar_matches_old_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let master = rich_all_day_fixture();
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);

        let days = [
            "2026-01-05", "2026-01-06", "2026-01-07", "2026-01-08", "2026-01-09",
        ];
        let mut expected = Vec::new();
        for d in days {
            let start = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
            let end = (start + Duration::days(1)).format("%Y-%m-%d").to_string();
            expected.push(old_path_occurrence_instance(
                &master,
                calendars.get("cal-1"),
                d,
                end,
            ));
        }
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        // All-day default reminders come from the calendar's all-day list.
        let first = got.iter().find(|i| i.start_at == "2026-01-05").unwrap();
        assert_eq!(
            first.effective_reminders,
            vec![ReminderRule {
                method: ReminderMethod::Email,
                minutes: 1440,
            }]
        );
    }

    #[test]
    fn rich_missing_calendar_matches_old_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new(); // no calendar entry for cal-1
        let (rs, re) = window();
        let master = rich_master_fixture();
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);

        let expected = expected_timed_occurrences(&master, None, &TIMED_OCCS);
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        let plain = got.iter().find(|i| i.start_at == "2026-01-05T09:00:00Z").unwrap();
        // use_default_reminders=true but no calendar => silent, matching public API semantics.
        assert!(plain.effective_reminders.is_empty());
        // Missing calendar falls back to the default badge color and editable.
        assert_eq!(plain.effective_color_hex, "#039BE5"); // color_id "7" still wins
        assert!(plain.can_edit_schedule);
    }

    #[test]
    fn rich_missing_calendar_no_color_id_falls_back_to_default_hex() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let mut master = rich_master_fixture();
        master.color_id = None;
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let expected = expected_timed_occurrences(&master, None, &TIMED_OCCS);
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        for inst in &got {
            assert_eq!(inst.effective_color_hex, "#1A73E8");
        }
    }

    #[test]
    fn reader_and_freebusy_calendar_disable_can_edit_schedule_parity() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for role in [AccessRole::Reader, AccessRole::FreeBusyReader] {
            rrule_set_cache_clear();
            let calendars = calendar_map_with_role(role);
            let (rs, re) = window();
            let master = rich_master_fixture();
            let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
            let expected = expected_timed_occurrences(&master, calendars.get("cal-1"), &TIMED_OCCS);
            assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
            for inst in &got {
                assert!(!inst.can_edit_schedule, "role {role:?} must disable editing");
            }
        }
    }

    #[test]
    fn reminders_defaults_off_empty_and_non_empty_overrides_parity() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for overrides in [
            vec![],
            vec![ReminderRule {
                method: ReminderMethod::Popup,
                minutes: 42,
            }],
        ] {
            rrule_set_cache_clear();
            let calendars = calendar_map();
            let (rs, re) = window();
            let mut master = rich_master_fixture();
            master.use_default_reminders = false;
            master.reminders_overrides = overrides.clone();
            let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
            let expected = expected_timed_occurrences(&master, calendars.get("cal-1"), &TIMED_OCCS);
            assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
            for inst in &got {
                assert_eq!(inst.effective_reminders, overrides);
            }
        }
    }

    #[test]
    fn color_id_hex_passthrough_parity() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let mut master = rich_master_fixture();
        master.color_id = Some("#FF8800".to_string());
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let expected = expected_timed_occurrences(&master, calendars.get("cal-1"), &TIMED_OCCS);
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        for inst in &got {
            assert_eq!(inst.effective_color_hex, "#FF8800");
        }
    }

    #[test]
    fn conference_url_precedence_over_conference_data_json_parity() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let mut master = rich_master_fixture();
        master.conference_url = Some("https://zoom.us/j/9876543210".to_string());
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let expected = expected_timed_occurrences(&master, calendars.get("cal-1"), &TIMED_OCCS);
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        for inst in &got {
            assert_eq!(inst.meeting_url.as_deref(), Some("https://zoom.us/j/9876543210"));
            assert_eq!(inst.meeting_provider, Some(MeetingProvider::Zoom));
        }
    }

    #[test]
    fn meeting_url_from_location_when_no_conference_fields_parity() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let mut master = rich_master_fixture();
        master.conference_data_json = None;
        master.location = "Meet at https://teams.microsoft.com/l/meetup-join/abc".to_string();
        master.description = String::new();
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let expected = expected_timed_occurrences(&master, calendars.get("cal-1"), &TIMED_OCCS);
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        for inst in &got {
            assert_eq!(
                inst.meeting_url.as_deref(),
                Some("https://teams.microsoft.com/l/meetup-join/abc")
            );
            assert_eq!(inst.meeting_provider, Some(MeetingProvider::Teams));
        }
    }

    #[test]
    fn exception_builds_own_context_not_master_hoisted_invariants() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let master = rich_master_fixture();
        let exc = rich_timed_exception(&master);
        let got = expand_events(
            &vec![master.clone()],
            &vec![exc.clone()],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );

        let mut expected = expected_timed_occurrences(
            &master,
            calendars.get("cal-1"),
            &[
                "2026-01-05T09:00:00Z",
                "2026-01-19T09:00:00Z",
                "2026-01-26T09:00:00Z",
            ],
        );
        expected.push(build_event_instance(&exc, calendars.get("cal-1"), true, true));
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));

        let moved = got
            .iter()
            .find(|i| i.start_at == "2026-01-13T15:00:00Z")
            .expect("moved instance");
        // Master would resolve calendar default reminders + Meet from conference_data_json;
        // the exception must NOT inherit either.
        assert!(moved.effective_reminders.is_empty());
        assert_eq!(
            moved.meeting_url.as_deref(),
            Some("https://meet.google.com/xyz-abcd-123")
        );
        assert!(moved.attendees.is_empty());
        // Master-path occurrences still carry the hoisted values.
        let plain = got.iter().find(|i| i.start_at == "2026-01-05T09:00:00Z").unwrap();
        assert_eq!(plain.effective_reminders.len(), 1);
        assert_eq!(
            plain.meeting_url.as_deref(),
            Some("https://meet.google.com/abc-defg-hij")
        );
    }

    #[test]
    fn rich_exception_and_pass2_match_old_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let master = rich_master_fixture();
        let exc = rich_timed_exception(&master);
        let pass2 = rich_pass2_exception(&master);
        let got = expand_events(
            &vec![master.clone()],
            &vec![exc.clone(), pass2.clone()],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );

        let mut expected = expected_timed_occurrences(
            &master,
            calendars.get("cal-1"),
            &[
                "2026-01-05T09:00:00Z",
                "2026-01-19T09:00:00Z",
                "2026-01-26T09:00:00Z",
            ],
        );
        expected.push(build_event_instance(&exc, calendars.get("cal-1"), true, true));
        expected.push(build_event_instance(&pass2, calendars.get("cal-1"), true, true));
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        assert_eq!(got.len(), 5);
        let pass2_inst = got
            .iter()
            .find(|i| i.start_at == "2026-02-10T10:00:00Z")
            .expect("pass2 instance");
        assert!(pass2_inst.is_exception);
        assert_eq!(
            pass2_inst.original_start_time.as_deref(),
            Some("2025-12-01T09:00:00Z")
        );
    }

    #[test]
    fn rich_all_day_exception_matches_old_path() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let master = rich_all_day_fixture();
        let mut exc = rich_all_day_fixture();
        exc.id = "exc-rich-allday".to_string();
        exc.rrule = None;
        exc.recurring_event_id = Some(master.id.clone());
        exc.original_start_time = Some("2026-01-07".to_string());
        exc.start_at = "2026-01-08".to_string();
        exc.end_at = "2026-01-09".to_string();
        exc.use_default_reminders = false;
        exc.reminders_overrides = vec![ReminderRule {
            method: ReminderMethod::Popup,
            minutes: 30,
        }];
        exc.conference_data_json = None;
        exc.summary = "Rich all-day moved".to_string();
        let got = expand_events(
            &vec![master.clone()],
            &vec![exc.clone()],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );

        let days = ["2026-01-05", "2026-01-06", "2026-01-08", "2026-01-09"];
        let mut expected = Vec::new();
        for d in days {
            let start = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
            let end = (start + Duration::days(1)).format("%Y-%m-%d").to_string();
            expected.push(old_path_occurrence_instance(
                &master,
                calendars.get("cal-1"),
                d,
                end,
            ));
        }
        expected.push(build_event_instance(&exc, calendars.get("cal-1"), true, true));
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        assert_eq!(got.len(), 5);
        // Exception carries its own override reminder, not the calendar all-day default.
        let moved = got.iter().find(|i| i.start_at == "2026-01-08" && i.is_exception).unwrap();
        assert_eq!(
            moved.effective_reminders,
            vec![ReminderRule {
                method: ReminderMethod::Popup,
                minutes: 30,
            }]
        );
    }

    #[test]
    fn rich_fixture_stable_across_cache_warmup() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = calendar_map();
        let (rs, re) = window();
        let master = rich_master_fixture();
        let exc = rich_timed_exception(&master);
        let masters = vec![master];
        let exceptions = vec![exc];
        let first = expand_events(&masters, &exceptions, &calendars, rs, re, chrono_tz::UTC);
        let second = expand_events(&masters, &exceptions, &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(full_fingerprint(&first), full_fingerprint(&second));
        assert_eq!(rrule_set_parse_count(), 1, "second call must be cache-served");
    }

    fn old_comparator_sort(v: &mut Vec<EventInstance>, tz: Tz) {
        // Reference implementation of the pre-decorate comparator.
        v.sort_by(|a, b| {
            event_sort_utc(a, tz)
                .cmp(&event_sort_utc(b, tz))
                .then_with(|| (!a.is_all_day).cmp(&(!b.is_all_day)))
                .then_with(|| a.summary.cmp(&b.summary))
        });
    }

    fn timed_single(id: &str, start: &str, end: &str, summary: &str) -> EventRecord {
        let mut ev = fixture_event();
        ev.id = id.to_string();
        ev.rrule = None;
        ev.start_at = start.to_string();
        ev.end_at = end.to_string();
        ev.summary = summary.to_string();
        ev
    }

    fn all_day_single(id: &str, start: &str, end: &str, summary: &str) -> EventRecord {
        let mut ev = all_day_fixture();
        ev.id = id.to_string();
        ev.rrule = None;
        ev.start_at = start.to_string();
        ev.end_at = end.to_string();
        ev.summary = summary.to_string();
        ev
    }

    fn assert_sorted_by_old_comparator(v: &[EventInstance], tz: Tz) {
        for pair in v.windows(2) {
            let ord = event_sort_utc(&pair[0], tz)
                .cmp(&event_sort_utc(&pair[1], tz))
                .then_with(|| (!pair[0].is_all_day).cmp(&(!pair[1].is_all_day)))
                .then_with(|| pair[0].summary.cmp(&pair[1].summary));
            assert!(ord != std::cmp::Ordering::Greater,
                "instances out of order: {:?} ({}) before {:?} ({})",
                pair[0].start_at, pair[0].summary, pair[1].start_at, pair[1].summary);
        }
    }

    #[test]
    fn ordering_matches_old_comparator_on_mixed_fixture() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = fixture_event();
        let all_day = all_day_fixture();
        let exc = timed_exception(&master);
        // Unsorted singles interleaved with masters in reverse order.
        let masters = vec![
            timed_single("single-late", "2026-02-20T09:00:00Z", "2026-02-20T10:00:00Z", "Late single"),
            all_day.clone(),
            timed_single("single-early", "2026-01-02T09:00:00Z", "2026-01-02T10:00:00Z", "Early single"),
            master.clone(),
        ];
        let exceptions = vec![exc];
        let got = expand_events(&masters, &exceptions, &calendars, rs, re, chrono_tz::UTC);

        assert_sorted_by_old_comparator(&got, chrono_tz::UTC);
        // A stable old-comparator re-sort of the output must be a fixed point:
        // equality proves the decorated-key order is consistent with the old one.
        let mut resort = got.clone();
        old_comparator_sort(&mut resort, chrono_tz::UTC);
        assert_eq!(instance_fingerprint(&got), instance_fingerprint(&resort));
        // Cache stays warm: a second identical call must not re-parse the RRULE.
        let parses = rrule_set_parse_count();
        let _ = expand_events(&masters, &exceptions, &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(rrule_set_parse_count(), parses);
    }

    #[test]
    fn tied_start_time_breaks_by_summary() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        // Insert Zeta first; Alpha must win the summary tiebreak.
        let masters = vec![
            timed_single("tie-zeta", "2026-01-15T09:00:00Z", "2026-01-15T10:00:00Z", "Zeta"),
            timed_single("tie-alpha", "2026-01-15T09:00:00Z", "2026-01-15T10:00:00Z", "Alpha"),
        ];
        let got = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        let summaries: Vec<&str> = got.iter().map(|i| i.summary.as_str()).collect();
        assert_eq!(summaries, vec!["Alpha", "Zeta"]);
    }

    #[test]
    fn all_day_sorts_before_timed_at_same_instant() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let masters = vec![
            timed_single("midnight-timed", "2026-01-05T00:00:00Z", "2026-01-05T01:00:00Z", "Timed"),
            all_day_single("allday", "2026-01-05", "2026-01-06", "AllDay"),
        ];
        let got = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(got[0].summary, "AllDay");
        assert_eq!(got[1].summary, "Timed");
    }

    #[test]
    fn exact_ties_preserve_insertion_order() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        // Same start, same is_all_day, same summary: stable sort keeps input order.
        let masters = vec![
            timed_single("tie-b", "2026-01-15T09:00:00Z", "2026-01-15T10:00:00Z", "Same"),
            timed_single("tie-a", "2026-01-15T09:00:00Z", "2026-01-15T10:00:00Z", "Same"),
        ];
        let got = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        let ids: Vec<&str> = got.iter().map(|i| i.event_id.as_str()).collect();
        assert_eq!(ids, vec!["tie-b", "tie-a"]);
    }

    #[test]
    fn fractional_second_single_orders_against_truncated_occurrence() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        // Recurring master occurs 2026-01-05T09:00:00Z (stored whole-second).
        // A fractional-second single at .100 must sort after it; one at
        // a second before must sort before.
        let masters = vec![
            timed_single("frac-before", "2026-01-05T08:59:59.900Z", "2026-01-05T09:30:00Z", "Before"),
            timed_single("frac-after", "2026-01-05T09:00:00.100Z", "2026-01-05T09:30:00Z", "After"),
            {
                let mut ev = fixture_event();
                ev.rrule = Some("FREQ=DAILY;COUNT=1".to_string());
                ev
            },
        ];
        let got = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        assert_sorted_by_old_comparator(&got, chrono_tz::UTC);
        let pos = |id: &str| got.iter().position(|i| i.event_id == id).unwrap();
        let occ_pos = got.iter().position(|i| i.is_recurring && i.master_event_id.is_none()).unwrap();
        assert!(pos("frac-before") < occ_pos);
        assert!(pos("frac-after") > occ_pos);
    }

    #[test]
    fn exception_reschedule_changes_sort_position() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let master = fixture_event();
        let mut exc = timed_exception(&master);
        // Move the 2nd occurrence far past the last master occurrence.
        exc.start_at = "2026-02-25T09:00:00Z".to_string();
        exc.end_at = "2026-02-25T10:00:00Z".to_string();
        let got = expand_events(&vec![master.clone()], &vec![exc], &calendars, rs, re, chrono_tz::UTC);
        assert_sorted_by_old_comparator(&got, chrono_tz::UTC);
        assert_eq!(got.last().unwrap().summary, "Moved occurrence");
        // And one moved before the first occurrence lands at the front.
        let mut early = timed_exception(&master);
        early.id = "exc-early".to_string();
        early.start_at = "2026-01-02T09:00:00Z".to_string();
        early.end_at = "2026-01-02T10:00:00Z".to_string();
        let got2 = expand_events(&vec![master.clone()], &vec![early], &calendars, rs, re, chrono_tz::UTC);
        assert_sorted_by_old_comparator(&got2, chrono_tz::UTC);
        assert_eq!(got2.first().unwrap().summary, "Moved occurrence");
    }

    #[test]
    fn large_window_sorted_fingerprint_parity() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();
        let mut masters: Vec<EventRecord> = Vec::new();
        // 3 recurring masters, staggered
        for (i, (id, start, end, summary)) in [
            ("bulk-a", "2026-01-05T09:00:00Z", "2026-01-05T10:00:00Z", "Bulk A"),
            ("bulk-b", "2026-01-06T10:00:00Z", "2026-01-06T11:00:00Z", "Bulk B"),
            ("bulk-c", "2026-01-07T11:00:00Z", "2026-01-07T12:00:00Z", "Bulk C"),
        ]
        .iter()
        .enumerate()
        {
            let mut ev = fixture_event();
            ev.id = id.to_string();
            ev.start_at = start.to_string();
            ev.end_at = end.to_string();
            ev.summary = summary.to_string();
            ev.rrule = Some("FREQ=DAILY;COUNT=40".to_string());
            ev.updated_at = format!("2026-01-0{i}T00:00:00Z");
            masters.push(ev);
        }
        // 60 timed singles spread across the window (unsorted insertion)
        for i in 0..60 {
            let month = if i % 2 == 0 { "01" } else { "02" };
            let day = 1 + (i * 137) % 27 + 1;
            let hour = 6 + (i * 7) % 14;
            masters.push(timed_single(
                &format!("bulk-single-{i}"),
                &format!("2026-{month}-{day:02}T{hour:02}:00:00Z"),
                &format!("2026-{month}-{day:02}T{hour:02}:30:00Z"),
                &format!("Single {i:02}"),
            ));
        }
        // 40 all-day singles
        for i in 0..40 {
            let d = 1 + (i * 11) % 28;
            masters.push(all_day_single(
                &format!("bulk-allday-{i}"),
                &format!("2026-01-{d:02}"),
                &format!("2026-01-{:02}", d + 1),
                &format!("AllDay {i:02}"),
            ));
        }
        // Unsorted masters_and_singles: reverse to stress insertion order.
        masters.reverse();
        let got = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);

        assert_sorted_by_old_comparator(&got, chrono_tz::UTC);
        let mut resort = got.clone();
        old_comparator_sort(&mut resort, chrono_tz::UTC);
        assert_eq!(instance_fingerprint(&got), instance_fingerprint(&resort));
        // Determinism across repeated calls + warm cache.
        let parses = rrule_set_parse_count();
        let got2 = expand_events(&masters, &[], &calendars, rs, re, chrono_tz::UTC);
        assert_eq!(instance_fingerprint(&got), instance_fingerprint(&got2));
        assert_eq!(rrule_set_parse_count(), parses, "large expansion must stay cache-warm");
    }

    #[test]
    fn instance_key_builder_matches_format_macro_byte_for_byte() {
        // Old path: format!("{}::{}", id, start_at). New path: cached prefix +
        // with_capacity builder. Must produce identical bytes in all cases,
        // including ids containing "::" and non-ASCII content.
        let cases = [
            ("evt-cache-1", "2026-01-05T09:00:00Z"),
            ("evt-cache-allday", "2026-01-05"),
            ("id::with::colons", "2026-02-10T10:00:00Z"),
            ("ünïcode-事件", "2026-03-01"),
            ("", "2026-01-05T09:00:00Z"),
            ("a", ""),
        ];
        for (id, start) in cases {
            let prefix = build_key_prefix(id);
            assert_eq!(prefix, format!("{}::", id));
            let new_key = build_instance_key(&prefix, start);
            let old_key = format!("{}::{}", id, start);
            assert_eq!(new_key.as_bytes(), old_key.as_bytes());
            assert_eq!(new_key, old_key);
        }
    }

    #[test]
    fn instance_keys_timed_allday_exception_override_exact_bytes() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();

        // Timed master, no exceptions: occurrence keys use the overridden
        // whole-second start, not the master's original start_at.
        let master = fixture_event();
        let got = expand_events(&vec![master.clone()], &[], &calendars, rs, re, chrono_tz::UTC);
        let keys: Vec<&str> = got.iter().map(|i| i.instance_key.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "evt-cache-1::2026-01-05T09:00:00Z",
                "evt-cache-1::2026-01-12T09:00:00Z",
                "evt-cache-1::2026-01-19T09:00:00Z",
                "evt-cache-1::2026-01-26T09:00:00Z",
            ]
        );

        // All-day master: date-only keys.
        let all_day = all_day_fixture();
        let got_ad = expand_events(&vec![all_day], &[], &calendars, rs, re, chrono_tz::UTC);
        let keys_ad: Vec<&str> = got_ad.iter().map(|i| i.instance_key.as_str()).collect();
        assert_eq!(
            keys_ad,
            vec![
                "evt-cache-allday::2026-01-05",
                "evt-cache-allday::2026-01-06",
                "evt-cache-allday::2026-01-07",
                "evt-cache-allday::2026-01-08",
                "evt-cache-allday::2026-01-09",
            ]
        );

        // Exceptions: exception instance keys use the exception's OWN id and
        // overridden start (not the master id / original occurrence).
        let exc = timed_exception(&master);
        let got_ex = expand_events(
            &vec![master.clone()],
            &vec![exc],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );
        let moved = got_ex
            .iter()
            .find(|i| i.start_at == "2026-01-13T15:00:00Z")
            .expect("moved instance");
        assert_eq!(moved.instance_key, "exc-timed-1::2026-01-13T15:00:00Z");
        // Master-path occurrence that survived keeps master id + occurrence start.
        let plain = got_ex
            .iter()
            .find(|i| i.start_at == "2026-01-05T09:00:00Z")
            .expect("plain instance");
        assert_eq!(plain.instance_key, "evt-cache-1::2026-01-05T09:00:00Z");
        // The overridden occurrence must be absent (replaced by exception).
        assert!(!got_ex
            .iter()
            .any(|i| i.instance_key == "evt-cache-1::2026-01-12T09:00:00Z"));

        // All-day exception: key uses exception id + its own date.
        let ad_master = all_day_fixture();
        let ad_exc = all_day_exception(&ad_master);
        let got_ad_ex = expand_events(
            &vec![ad_master],
            &vec![ad_exc],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );
        let moved_ad = got_ad_ex
            .iter()
            .find(|i| i.start_at == "2026-01-08" && i.event_id == "exc-allday-1")
            .expect("moved all-day instance");
        assert_eq!(moved_ad.instance_key, "exc-allday-1::2026-01-08");

        // Direct override path (occurrence materialization): key must track
        // the OVERRIDDEN start, never the master's original start_at.
        let mut master_rec = fixture_event();
        master_rec.start_at = "2026-01-05T09:00:00Z".to_string();
        let inst = build_event_instance_inner(
            &master_rec,
            None,
            true,
            false,
            Some(&InstanceOverrides {
                start_at: "2026-02-02T09:00:00Z",
                end_at: "2026-02-02T10:00:00Z",
                original_start_time: "2026-02-02T09:00:00Z",
            }),
            None,
        );
        assert_eq!(inst.instance_key, "evt-cache-1::2026-02-02T09:00:00Z");
        assert_eq!(inst.start_at, "2026-02-02T09:00:00Z");
    }

    #[test]
    fn instance_key_full_fingerprint_parity_fixtures() {
        let _guard = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        rrule_set_cache_clear();
        let calendars = HashMap::new();
        let (rs, re) = window();

        // Timed master + timed exception + pass2 exception: full Debug
        // fingerprint must match the independently-built expected set, and
        // keys must be exactly the format!-derived bytes.
        let master = fixture_event();
        let exc = timed_exception(&master);
        let pass2 = pass2_exception(&master);
        let got = expand_events(
            &vec![master.clone()],
            &vec![exc.clone(), pass2.clone()],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );
        let mut expected = Vec::new();
        for occ_str in [
            "2026-01-05T09:00:00Z",
            "2026-01-19T09:00:00Z",
            "2026-01-26T09:00:00Z",
        ] {
            let occ = DateTime::parse_from_rfc3339(occ_str).unwrap().with_timezone(&Utc);
            let end = (occ + Duration::hours(1)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
            expected.push(old_path_occurrence_instance(&master, None, occ_str, end));
        }
        expected.push(build_event_instance(&exc, None, true, true));
        expected.push(build_event_instance(&pass2, None, true, true));
        assert_eq!(full_fingerprint(&got), full_fingerprint(&expected));
        // Explicit byte check of every emitted key against format!.
        for inst in &got {
            let old_key = format!("{}::{}", inst.event_id, inst.start_at);
            assert_eq!(inst.instance_key.as_bytes(), old_key.as_bytes());
        }

        // All-day master + all-day exception.
        let ad_master = all_day_fixture();
        let ad_exc = all_day_exception(&ad_master);
        let got_ad = expand_events(
            &vec![ad_master.clone()],
            &vec![ad_exc.clone()],
            &calendars,
            rs,
            re,
            chrono_tz::UTC,
        );
        let mut expected_ad = Vec::new();
        for d in ["2026-01-05", "2026-01-06", "2026-01-08", "2026-01-09"] {
            let start = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap();
            let end = (start + Duration::days(1)).format("%Y-%m-%d").to_string();
            expected_ad.push(old_path_occurrence_instance(&ad_master, None, d, end));
        }
        expected_ad.push(build_event_instance(&ad_exc, None, true, true));
        assert_eq!(full_fingerprint(&got_ad), full_fingerprint(&expected_ad));
        for inst in &got_ad {
            let old_key = format!("{}::{}", inst.event_id, inst.start_at);
            assert_eq!(inst.instance_key.as_bytes(), old_key.as_bytes());
        }
    }
}
