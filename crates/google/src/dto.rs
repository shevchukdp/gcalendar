//! Wire DTOs (Google Calendar v3 / Tasks v1) and pure mapping to core models
//! — contract-test surface (spec §5.2 / §7.4).

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

use gcalendar_core::models::{
    Attendee, Calendar, Conference, Event, EventStatus, Provenance, Reminder, ReminderMethod,
    ReminderUnit, Task, TaskList, TaskStatus, Visibility,
};

// ---------- Calendar v3 ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GDateTime {
    #[serde(default)]
    pub date: Option<String>,      // all-day: 2026-12-15
    #[serde(default)]
    pub date_time: Option<String>, // 2026-12-15T09:00:00+02:00
    #[serde(default)]
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GReminders {
    #[serde(default)]
    pub use_default: Option<bool>,
    #[serde(default)]
    pub overrides: Vec<GOverride>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GOverride {
    pub method: String, // popup | email
    pub minutes: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GEntryPoint {
    // Write side (0.12.0): the outbox builders reuse these DTOs for the
    // `conferenceData` block, so absent parts stay absent (no null noise);
    // the read side is unchanged (`default`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry_point_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uri: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GConference {
    #[serde(default)]
    pub entry_points: Vec<GEntryPoint>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GAttendee {
    pub email: String,
    // Write side (0.12.0): the outbox builders serialize GAttendee for the
    // `attendees`/`organizer` blocks — absent parts stay absent (no null
    // noise); the read side is unchanged (`default`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub optional: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GSeries {
    #[serde(default)]
    pub event_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GEvent {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub start: Option<GDateTime>,
    #[serde(default)]
    pub end: Option<GDateTime>,
    #[serde(default)]
    pub recurrence: Vec<String>,
    #[serde(default)]
    pub ex_date: Vec<String>,
    #[serde(default)]
    pub r_date: Vec<String>,
    #[serde(default)]
    pub recurring_event_id: Option<String>,
    #[serde(default)]
    pub series: Option<GSeries>,
    #[serde(default)]
    pub original_start_time: Option<String>,
    #[serde(default)]
    pub reminders: Option<GReminders>,
    #[serde(default)]
    pub attendees: Vec<GAttendee>,
    #[serde(default)]
    pub organizer: Option<GAttendee>,
    #[serde(default)]
    pub color_id: Option<String>,
    #[serde(default)]
    pub visibility: Option<String>,
    #[serde(default)]
    pub conference_data: Option<GConference>,
}

/// Google Calendar v3 `sendUpdates` query parameter on the event
/// update/delete endpoints (B9). The engine decides per op whether the
/// parameter is sent at all (`None` = omitted → Google's own default);
/// when sent, this is the value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendUpdates {
    /// `sendUpdates=all` — notifications to every guest.
    All,
    /// `sendUpdates=externalOnly` — notifications to non-Google-Calendar
    /// guests only.
    ExternalOnly,
    /// `sendUpdates=none` — no notifications.
    None,
}

impl SendUpdates {
    /// The wire value carried on the query string and in the outbox op
    /// payload's `sendUpdates` field (B9).
    pub fn wire(self) -> &'static str {
        match self {
            SendUpdates::All => "all",
            SendUpdates::ExternalOnly => "externalOnly",
            SendUpdates::None => "none",
        }
    }

    /// Parse a wire value (op payload / query string). Unknown values are
    /// rejected (`None`) so a malformed stored choice falls back to the
    /// engine's default rule instead of being sent verbatim.
    pub fn from_wire(s: &str) -> Option<Self> {
        match s {
            "all" => Some(SendUpdates::All),
            "externalOnly" => Some(SendUpdates::ExternalOnly),
            "none" => Some(SendUpdates::None),
            _ => None,
        }
    }
}

// ---------- create-request conference data ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GEventCreateConference {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create_request: Option<GCreateRequest>,
    #[serde(default)]
    pub conference_data_version: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GCreateRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conference_solution: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GCalendarItem {
    pub id: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub time_zone: Option<String>,
    #[serde(default)]
    pub primary: Option<bool>,
    #[serde(default)]
    pub selected: Option<bool>,
    #[serde(default)]
    pub etag: Option<String>,
    /// Per-calendar default reminders for timed events (B8). Read side maps a
    /// missing field to empty; the write side skips empty so an unchanged
    /// calendar patch stays minimal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub default_reminders: Vec<GOverride>,
    /// Same, for all-day events (B8).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub all_day_default_reminders: Vec<GOverride>,
    /// calendarList `accessRole` (`owner`|`writer`|`reader`|`freeBusyReader`),
    /// stored per calendar row (B9). The sync engine's guest-safe `sendUpdates`
    /// gate reads the stored column — non-owner calendars never email guests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub access_role: Option<String>,
}

// ---------- Tasks v1 ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GTaskList {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GTask {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub status: Option<String>, // needsAction | completed
    #[serde(default)]
    pub due: Option<String>,
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub position: Option<String>,
    #[serde(default)]
    pub etag: Option<String>,
}

// ---------- mapping ----------

fn parse_gdt(g: &GDateTime) -> (DateTime<Utc>, bool) {
    if let Some(d) = g.date.as_deref() {
        let day = NaiveDate::parse_from_str(d, "%Y-%m-%d").unwrap_or_default();
        let start = day.and_hms_opt(0, 0, 0).unwrap();
        return (Utc.from_utc_datetime(&start), true);
    }
    if let Some(dt) = g.date_time.as_deref() {
        if let Ok(p) = DateTime::parse_from_rfc3339(dt) {
            return (p.with_timezone(&Utc), false);
        }
        // tolerate "2026-12-15T09:00:00+0200"
        if let Ok(p) = DateTime::parse_from_str(dt, "%Y-%m-%dT%H:%M:%S%z") {
            return (p.with_timezone(&Utc), false);
        }
        if let Ok(n) = chrono::NaiveDateTime::parse_from_str(dt, "%Y-%m-%dT%H:%M:%S") {
            return (Utc.from_utc_datetime(&n), false);
        }
    }
    (Utc::now(), false)
}

/// Map a wire event to the V2 core model. `local_id` is the stable local
/// row id; Google `id` becomes `external_id`.
pub fn map_event(g: &GEvent, account_id: &str, calendar_id: &str, local_id: &str) -> Event {
    let (start, all_day) = g
        .start
        .as_ref()
        .map(parse_gdt)
        .unwrap_or_else(|| (Utc::now(), false));
    let (end, _) = g
        .end
        .as_ref()
        .map(parse_gdt)
        .unwrap_or((start + chrono::Duration::minutes(30), all_day));
    // Google all-day: end date is exclusive → end == start for display.
    let end = if all_day && end < start { start } else { end };
    // Full-fidelity recurrence (0.50.9 Cluster N): Google returns RRULE,
    // EXDATE and RDATE as lines in the `recurrence` array. Preserve a RRULE
    // line as-is (the core layer tolerates the optional prefix) and fall back
    // to EXDATE/RDATE lines whenever the separate exDate/rDate arrays are absent.
    let mut parsed_rrule: Option<String> = None;
    let mut line_exdates: Vec<String> = Vec::new();
    let mut line_rdates: Vec<String> = Vec::new();
    for line in &g.recurrence {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let upper = trimmed.to_ascii_uppercase();
        if upper.starts_with("RRULE:") {
            parsed_rrule = Some(trimmed.to_string());
        } else if upper.starts_with("EXDATE") {
            if let Some((_, rhs)) = trimmed.split_once(':') {
                line_exdates.extend(
                    rhs.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                );
            }
        } else if upper.starts_with("RDATE") {
            if let Some((_, rhs)) = trimmed.split_once(':') {
                line_rdates.extend(
                    rhs.split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string),
                );
            }
        }
    }
    let rrule = parsed_rrule.or_else(|| g.recurrence.first().cloned().map(|s| s.trim().to_string()));
    let exdates = if !g.ex_date.is_empty() {
        g.ex_date.clone()
    } else {
        line_exdates
    };
    let rdates = if !g.r_date.is_empty() {
        g.r_date.clone()
    } else {
        line_rdates
    };
    Event {
        id: local_id.to_string(),
        account_id: account_id.to_string(),
        calendar_id: calendar_id.to_string(),
        external_id: g.id.clone(),
        source_key: g
            .series
            .as_ref()
            .and_then(|s| s.event_id.clone())
            .or_else(|| g.recurring_event_id.clone()),
        summary: g.summary.clone().unwrap_or_default(),
        description: g.description.clone(),
        location: g.location.clone(),
        start,
        end,
        all_day,
        start_timezone: g.start.as_ref().and_then(|s| s.time_zone.clone()),
        end_timezone: g.end.as_ref().and_then(|s| s.time_zone.clone()),
        rrule,
        exdates,
        rdates,
        recurring_event_id: g.recurring_event_id.clone(),
        original_start_time: g.original_start_time.clone(),
        reminders: g
            .reminders
            .as_ref()
            .map(|r| {
                r.overrides
                    .iter()
                    .map(|o| Reminder {
                        method: if o.method.eq_ignore_ascii_case("email") {
                            ReminderMethod::Email
                        } else {
                            ReminderMethod::Popup
                        },
                        amount: o.minutes,
                        unit: ReminderUnit::Minute,
                    })
                    .collect()
            })
            .unwrap_or_default(),
        attendees: g
            .attendees
            .iter()
            .map(|a| Attendee {
                email: a.email.clone(),
                display_name: a.display_name.clone(),
                response_status: a.response_status.clone(),
                optional: a.optional.unwrap_or(false),
            })
            .collect(),
        organizer: g.organizer.as_ref().map(|o| o.email.clone()),
        conferences: g
            .conference_data
            .as_ref()
            .map(|c| {
                c.entry_points
                    .iter()
                    .filter_map(|e| {
                        e.uri.clone().map(|uri| Conference {
                            name: e
                                .label
                                .clone()
                                .or_else(|| e.entry_point_type.clone())
                                .unwrap_or_else(|| "Conference".into()),
                            entry_point: uri,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        status: match g.status.as_deref() {
            Some("tentative") => EventStatus::Tentative,
            Some("cancelled") => EventStatus::Cancelled,
            _ => EventStatus::Confirmed,
        },
        visibility: match g.visibility.as_deref() {
            Some("public") => Visibility::Public,
            Some("private") => Visibility::Private,
            _ => Visibility::Default,
        },
        color_id: g.color_id.as_deref().and_then(|c| c.parse().ok()),
        etag: g.etag.clone(),
        deleted_at: None,
    }
}

impl GEvent {
    /// Google's `reminders.useDefault` flag: when `Some(true)` and the mapped
    /// `Event::reminders` is empty, the event inherits the owning calendar's
    /// default reminders at *display* time (UI follow-up; B8 pins the mapping).
    /// Absent on the wire → `None` ("unknown", not "false").
    pub fn use_default_reminders(&self) -> Option<bool> {
        self.reminders.as_ref().and_then(|r| r.use_default)
    }
}

/// Google wire overrides (`{method, minutes}`) → core reminders. Missing or
/// unknown methods degrade to `Popup`; the wire carries minutes only, so the
/// unit is always `Minute` (B8, per-calendar defaults + event overrides).
pub fn reminders_from_wire(overrides: &[GOverride]) -> Vec<Reminder> {
    overrides
        .iter()
        .map(|o| Reminder {
            method: if o.method.eq_ignore_ascii_case("email") {
                ReminderMethod::Email
            } else {
                ReminderMethod::Popup
            },
            amount: o.minutes,
            unit: ReminderUnit::Minute,
        })
        .collect()
}

/// Core reminders → Google wire overrides. `minutes_before` folds the unit
/// into minutes (a 1-day reminder becomes `minutes: 1440`), matching what
/// Google accepts on `defaultReminders` / event overrides.
pub fn reminders_to_wire(reminders: &[Reminder]) -> Vec<GOverride> {
    reminders
        .iter()
        .map(|r| GOverride {
            method: match r.method {
                ReminderMethod::Email => "email".to_string(),
                ReminderMethod::Popup => "popup".to_string(),
            },
            minutes: r.minutes_before(),
        })
        .collect()
}

pub fn map_calendar(g: &GCalendarItem, account_id: &str, local_id: &str) -> Calendar {
    Calendar {
        id: local_id.to_string(),
        account_id: account_id.to_string(),
        external_id: Some(g.id.clone()),
        summary: g.summary.clone().unwrap_or_default(),
        // D33: calendarList carries neither description nor a consumed color
        // field on the read side, and the sync engine never writes calendar
        // fields back — both stay None on the Google pull path.
        description: None,
        time_zone: g.time_zone.clone(),
        color_id: None,
        is_primary: g.primary.unwrap_or(false),
        is_selected: g.selected.unwrap_or(true),
        provenance: Provenance::Google,
        sync_token: None,
        etag: g.etag.clone(),
        deleted_at: None,
    }
}

pub fn map_task_list(g: &GTaskList, account_id: &str, local_id: &str) -> TaskList {
    TaskList {
        id: local_id.to_string(),
        account_id: account_id.to_string(),
        external_id: Some(g.id.clone()),
        title: g.title.clone().unwrap_or_default(),
        etag: g.etag.clone(),
        deleted_at: None,
    }
}

pub fn map_task(g: &GTask, account_id: &str, task_list_id: &str, local_id: &str) -> Task {
    Task {
        id: local_id.to_string(),
        account_id: account_id.to_string(),
        task_list_id: task_list_id.to_string(),
        external_id: Some(g.id.clone()),
        title: g.title.clone().unwrap_or_default(),
        notes: g.notes.clone(),
        status: if g.status.as_deref() == Some("completed") {
            TaskStatus::Completed
        } else {
            TaskStatus::NeedsAction
        },
        due: g.due.as_deref().and_then(|s| {
            DateTime::parse_from_rfc3339(s)
                .ok()
                .map(|d| d.with_timezone(&Utc))
        }),
        parent_task_id: g.parent.clone(),
        position: g.position.clone(),
        etag: g.etag.clone(),
        deleted_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Datelike;

    const EVENT_JSON: &str = r#"
    {
      "kind": "calendar#event",
      "etag": "\"3\"",
      "id": "1a2b3c",
      "summary": "Standup",
      "description": "daily",
      "location": "Kyiv",
      "status": "confirmed",
      "start": {"dateTime": "2026-12-15T09:00:00+02:00", "timeZone": "Europe/Kyiv"},
      "end": {"dateTime": "2026-12-15T09:15:00+02:00", "timeZone": "Europe/Kyiv"},
      "recurringEventId": "m4st3r",
      "series": {"eventId": "m4st3r"},
      "attendees": [{"email": "a@b.c", "displayName": "A", "responseStatus": "accepted", "optional": true}],
      "organizer": {"email": "org@b.c"},
      "colorId": "7",
      "visibility": "public",
      "reminders": {"useDefault": false, "overrides": [{"method": "popup", "minutes": 10}, {"method": "email", "minutes": 1440}]},
      "conferenceData": {"entryPoints": [{"entryPointType": "more", "uri": "https://meet.google.com/x", "label": "Meet"}]}
    }"#;

    fn ev() -> GEvent {
        serde_json::from_str(EVENT_JSON).unwrap()
    }

    #[test]
    fn event_maps_all_fields() {
        let e = map_event(&ev(), "a1", "c1", "loc1");
        assert_eq!(e.external_id.as_deref(), Some("1a2b3c"));
        assert_eq!(e.summary, "Standup");
        assert_eq!(e.start.timestamp(), 1_797_318_000); // 2026-12-15T07:00Z
        assert!(!e.all_day);
        assert_eq!(e.reminders.len(), 2);
        assert_eq!(e.reminders[1].method, gcalendar_core::models::ReminderMethod::Email);
        assert_eq!(e.attendees[0].optional, true);
        assert_eq!(e.conferences[0].entry_point, "https://meet.google.com/x");
        assert_eq!(e.color_id, Some(7));
        assert_eq!(e.visibility, Visibility::Public);
        assert_eq!(e.source_key.as_deref(), Some("m4st3r"));
        assert_eq!(e.recurring_event_id.as_deref(), Some("m4st3r"));
    }

    #[test]
    fn all_day_date_only() {
        let g: GEvent = serde_json::from_str(
            r#"{"id":"x","summary":"AD","start":{"date":"2026-12-15"},"end":{"date":"2026-12-16"}}"#,
        )
        .unwrap();
        let e = map_event(&g, "a1", "c1", "l");
        assert!(e.all_day);
        assert_eq!(e.start.day(), 15);
    }

    #[test]
    fn task_and_list_map() {
        let tl: GTaskList =
            serde_json::from_str(r#"{"id":"tl1","title":"Work","etag":"e1"}"#).unwrap();
        let tl = map_task_list(&tl, "a1", "ltl");
        assert_eq!(tl.external_id.as_deref(), Some("tl1"));
        let t: GTask = serde_json::from_str(
            r#"{"id":"t1","title":"T","status":"completed","due":"2026-12-15T10:00:00Z","parent":"p1","position":"00001"}"#,
        )
        .unwrap();
        let t = map_task(&t, "a1", "ltl", "lt");
        assert_eq!(t.status, TaskStatus::Completed);
        assert_eq!(t.parent_task_id.as_deref(), Some("p1"));
        assert!(t.due.is_some());
    }

    #[test]
    fn calendar_item_map() {
        let c: GCalendarItem =
            serde_json::from_str(r#"{"id":"primary","summary":"P","primary":true,"timeZone":"Europe/Kyiv"}"#)
                .unwrap();
        let c = map_calendar(&c, "a1", "lc");
        assert!(c.is_primary);
        assert!(c.is_selected); // default true when absent
        assert_eq!(c.provenance, Provenance::Google);
    }

    // ---- B8: per-calendar default reminders + event useDefault ----

    #[test]
    fn calendar_item_defaults_missing_map_to_empty() {
        // Read side: a calendarList entry without the fields maps to empty vecs.
        let c: GCalendarItem = serde_json::from_str(r#"{"id":"c1","summary":"P"}"#).unwrap();
        assert!(c.default_reminders.is_empty());
        assert!(c.all_day_default_reminders.is_empty());
    }

    #[test]
    fn calendar_item_default_reminders_roundtrip() {
        let c: GCalendarItem = serde_json::from_str(
            r#"{"id":"c1","defaultReminders":[{"method":"popup","minutes":10},{"method":"email","minutes":1440}],
                "allDayDefaultReminders":[{"method":"popup","minutes":60}]}"#,
        )
        .unwrap();
        assert_eq!(c.default_reminders.len(), 2);
        assert_eq!(c.default_reminders[0].method, "popup");
        assert_eq!(c.default_reminders[1].minutes, 1440);
        assert_eq!(c.all_day_default_reminders.len(), 1);
        assert_eq!(c.all_day_default_reminders[0].minutes, 60);

        // Wire round-trip preserves both fields.
        let raw = serde_json::to_string(&c).unwrap();
        let back: GCalendarItem = serde_json::from_str(&raw).unwrap();
        assert_eq!(back, c);

        // Mapped reminders keep the event-override semantics (minutes → Minute).
        let d = reminders_from_wire(&c.default_reminders);
        assert_eq!(d[0].method, ReminderMethod::Popup);
        assert_eq!(d[1].method, ReminderMethod::Email);
        assert!(d.iter().all(|r| r.unit == ReminderUnit::Minute));
    }

    #[test]
    fn calendar_item_defaults_skip_serializing_when_empty() {
        // Write side: an unchanged calendar patch stays minimal — no empty
        // `defaultReminders` arrays are emitted.
        let c = GCalendarItem { id: "c1".into(), ..Default::default() };
        let raw = serde_json::to_string(&c).unwrap();
        assert!(!raw.contains("defaultReminders"), "{raw}");
        assert!(!raw.contains("allDayDefaultReminders"), "{raw}");
    }

    #[test]
    fn reminders_wire_roundtrip_folds_units_to_minutes() {
        let r = vec![
            Reminder { method: ReminderMethod::Popup, amount: 10, unit: ReminderUnit::Minute },
            Reminder { method: ReminderMethod::Email, amount: 1, unit: ReminderUnit::Day },
        ];
        let wire = reminders_to_wire(&r);
        assert_eq!(wire[0].minutes, 10);
        assert_eq!(wire[1].minutes, 1440);
        let back = reminders_from_wire(&wire);
        assert_eq!(back[0], r[0]);
        // the wire is minutes-only: the day unit folds into minutes
        assert_eq!(back[1].amount, 1440);
        assert_eq!(back[1].unit, ReminderUnit::Minute);
        assert_eq!(back[1].method, r[1].method);
    }

    /// D35: the write direction — a `GEvent` carrying per-event reminders
    /// serializes back to the Google wire shape (`useDefault` + `overrides`),
    /// so the DTO carries reminders both ways: the read path maps overrides →
    /// `Event.reminders`, and the reminders-only outbox save (task D35) writes
    /// `reminders_to_wire` output back through this shape.
    #[test]
    fn gevent_reminders_serialize_carry_use_default_and_overrides() {
        let e = GEvent {
            id: Some("e1".into()),
            reminders: Some(GReminders {
                use_default: Some(false),
                overrides: reminders_to_wire(&[
                    Reminder { method: ReminderMethod::Popup, amount: 10, unit: ReminderUnit::Minute },
                    Reminder { method: ReminderMethod::Email, amount: 1, unit: ReminderUnit::Day },
                ]),
            }),
            ..Default::default()
        };
        let raw = serde_json::to_string(&e).unwrap();
        assert!(raw.contains("\"useDefault\":false"), "{raw}");
        assert!(raw.contains("\"overrides\""), "{raw}");
        // and it parses back losslessly (the Google response shape)
        let back: GEvent = serde_json::from_str(&raw).unwrap();
        let rt = back.reminders.as_ref().unwrap();
        assert_eq!(rt.use_default, Some(false));
        assert_eq!(rt.overrides.len(), 2);
        assert_eq!(rt.overrides[0].method, "popup");
        assert_eq!(rt.overrides[0].minutes, 10);
        assert_eq!(rt.overrides[1].method, "email");
        assert_eq!(rt.overrides[1].minutes, 1440);
    }

    // ---- B9: sendUpdates wire enum + calendarList accessRole ----

    #[test]
    fn send_updates_wire_roundtrip() {
        for (v, wire) in [
            (SendUpdates::All, "all"),
            (SendUpdates::ExternalOnly, "externalOnly"),
            (SendUpdates::None, "none"),
        ] {
            assert_eq!(v.wire(), wire);
            assert_eq!(SendUpdates::from_wire(wire), Some(v));
        }
        // unknown / malformed stored choices are rejected, never forwarded
        assert_eq!(SendUpdates::from_wire("ALL"), None);
        assert_eq!(SendUpdates::from_wire("everybody"), None);
        assert_eq!(SendUpdates::from_wire(""), None);
    }

    #[test]
    fn calendar_item_access_role_present_and_absent() {
        let with: GCalendarItem =
            serde_json::from_str(r#"{"id":"c1","accessRole":"reader"}"#).unwrap();
        assert_eq!(with.access_role.as_deref(), Some("reader"));
        // absent on the wire → None (the field is not serialized back either)
        let bare = GCalendarItem { id: "c1".into(), ..Default::default() };
        let raw = serde_json::to_string(&bare).unwrap();
        assert!(!raw.contains("accessRole"), "{raw}");
    }

    #[test]
    fn event_use_default_reminders_true_false_absent() {
        let yes: GEvent = serde_json::from_str(
            r#"{"id":"e1","reminders":{"useDefault":true}}"#,
        )
        .unwrap();
        assert_eq!(yes.use_default_reminders(), Some(true));
        let no: GEvent = serde_json::from_str(
            r#"{"id":"e1","reminders":{"useDefault":false,"overrides":[{"method":"popup","minutes":5}]}}"#,
        )
        .unwrap();
        assert_eq!(no.use_default_reminders(), Some(false));
        // absent flag → None ("unknown"), and no reminders object at all → None
        let bare: GEvent = serde_json::from_str(r#"{"id":"e1"}"#).unwrap();
        assert_eq!(bare.use_default_reminders(), None);
        let no_flag: GEvent = serde_json::from_str(
            r#"{"id":"e1","reminders":{"overrides":[{"method":"popup","minutes":5}]}}"#,
        )
        .unwrap();
        assert_eq!(no_flag.use_default_reminders(), None);
    }
}
