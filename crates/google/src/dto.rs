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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GOverride {
    pub method: String, // popup | email
    pub minutes: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GEntryPoint {
    #[serde(default)]
    pub entry_point_type: Option<String>,
    #[serde(default)]
    pub uri: Option<String>,
    #[serde(default)]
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
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub response_status: Option<String>,
    #[serde(default)]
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
        rrule: g.recurrence.first().cloned(),
        exdates: g.ex_date.clone(),
        rdates: g.r_date.clone(),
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

pub fn map_calendar(g: &GCalendarItem, account_id: &str, local_id: &str) -> Calendar {
    Calendar {
        id: local_id.to_string(),
        account_id: account_id.to_string(),
        external_id: Some(g.id.clone()),
        summary: g.summary.clone().unwrap_or_default(),
        time_zone: g.time_zone.clone(),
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
}
