//! Target V2 domain model: every Google-scoped entity carries `account_id`
//! (spec §5.4), stable local UUIDs plus external identity keys.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub type AccountId = String;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: AccountId,
    pub provider: String,
    pub account_email: String,
    pub display_name: Option<String>,
    pub is_primary: bool,
    pub status: AccountStatus,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountStatus {
    Connected,
    Reauth,
    Error,
    Offline,
    Revoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provenance {
    Demo,
    Local,
    Google,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Calendar {
    pub id: String,
    pub account_id: AccountId,
    pub external_id: Option<String>,
    pub summary: String,
    /// D33 (calendar form modal): owner-editable description, mirroring
    /// [`Event::description`]. Local-only: the sync engine never writes
    /// calendar fields back to Google (see the D33 report).
    pub description: Option<String>,
    pub time_zone: Option<String>,
    /// D33: 11-color palette slot 1..=11 (same range and validation as
    /// [`Event::color_id`]), or None for no explicit calendar color.
    pub color_id: Option<u8>,
    pub is_primary: bool,
    pub is_selected: bool,
    pub provenance: Provenance,
    pub sync_token: Option<String>,
    pub etag: Option<String>,
    pub deleted_at: Option<DateTime<Utc>>,
}

/// 0.11.0: valid `color_id`s are the 11 Google palette slots (1..=11) plus
/// user-defined custom colours (>= 12, allocated by
/// `palette::effective_palette`). `0` is never valid.
pub fn is_valid_color_id(cid: u8) -> bool {
    cid >= 1
}

impl Calendar {
    /// Validate basic invariants; returns human-readable errors (mirrors
    /// [`Event::validate`]).
    pub fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        if self.summary.trim().is_empty() {
            errs.push("summary is required".into());
        }
        if let Some(cid) = self.color_id
            && !is_valid_color_id(cid)
        {
            errs.push("color_id must be within the 11-color Google palette".into());
        }
        errs
    }
}

/// D33: the next free `cal-local-{n}` id for a new local calendar, given
/// the already-taken ids. Scans n from 1 upward — NOT from the count of
/// taken ids (with `[c1, cal-local-1]` present the free slot is 2, not
/// `len + 1` = 3) — and returns the first `cal-local-{n}` absent from
/// `taken`. Shared by the IPC `calendar_save` and the egui form modal so
/// both paths allocate identically.
pub fn next_local_calendar_id(taken: &[String]) -> String {
    let mut n = 1u32;
    loop {
        let candidate = format!("cal-local-{n}");
        if !taken.iter().any(|id| id == &candidate) {
            return candidate;
        }
        n += 1;
    }
}

/// 0.16.0: the next free `local-dup-{n}` id for a duplicated event, given
/// the already-taken ids. Mirrors [`next_local_calendar_id`] (scan n from
/// 1 upward — NOT from the count of taken ids — and return the first
/// `local-dup-{n}` absent from `taken`). The fixed `local-dup` id from the
/// 0.10.0 review nit would collide on a second duplicate in the same
/// session; the monotonic `{n}` suffix keeps the `local-dup` prefix stable
/// (the shape pinned by the payload tests) while making every duplicate
/// unique within the app instance and across restarts (taken ids include
/// the persisted rows).
pub fn next_local_dup_id(taken: &[String]) -> String {
    let mut n = 1u32;
    loop {
        let candidate = format!("local-dup-{n}");
        if !taken.iter().any(|id| id == &candidate) {
            return candidate;
        }
        n += 1;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReminderMethod {
    Popup,
    Email,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReminderUnit {
    Minute,
    Hour,
    Day,
    Week,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub method: ReminderMethod,
    pub amount: i64,
    pub unit: ReminderUnit,
}

impl Reminder {
    /// Total minutes before the event; used by the epoch scheduler.
    pub fn minutes_before(&self) -> i64 {
        let m = match self.unit {
            ReminderUnit::Minute => 1,
            ReminderUnit::Hour => 60,
            ReminderUnit::Day => 60 * 24,
            ReminderUnit::Week => 60 * 24 * 7,
        };
        self.amount.max(0) * m
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attendee {
    pub email: String,
    pub display_name: Option<String>,
    pub response_status: Option<String>,
    pub optional: bool,
}

/// Conference entry (Meet / Zoom / WebEx / other), spec FR-6.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conference {
    pub name: String,
    pub entry_point: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EventStatus {
    Confirmed,
    Tentative,
    Cancelled,
}

/// Free/busy availability for events (Google Calendar API compatibility).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Availability {
    Busy,
    Free,
}

impl Default for Availability {
    fn default() -> Self {
        Availability::Busy
    }
}

/// Attendee response status (Google Calendar API compatibility).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AttendeeStatus {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
}

impl Default for AttendeeStatus {
    fn default() -> Self {
        AttendeeStatus::NeedsAction
    }
}

impl std::fmt::Display for AttendeeStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AttendeeStatus::NeedsAction => write!(f, "needsAction"),
            AttendeeStatus::Accepted => write!(f, "accepted"),
            AttendeeStatus::Declined => write!(f, "declined"),
            AttendeeStatus::Tentative => write!(f, "tentative"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Visibility {
    Default,
    Public,
    Private,
    Confidential,
}

impl Default for Visibility {
    fn default() -> Self {
        Visibility::Default
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub account_id: AccountId,
    pub calendar_id: String,
    pub external_id: Option<String>,
    pub source_key: Option<String>,
    pub summary: String,
    pub description: Option<String>,
    /// Free-form location; a Google Maps link is derived via [`Event::maps_url`].
    pub location: Option<String>,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    pub all_day: bool,
    /// IANA names, kept per event for correct all-day semantics (FR-2).
    pub start_timezone: Option<String>,
    pub end_timezone: Option<String>,
    pub rrule: Option<String>,
    pub exdates: Vec<String>,
    pub rdates: Vec<String>,
    pub recurring_event_id: Option<String>,
    pub original_start_time: Option<String>,
    pub reminders: Vec<Reminder>,
    pub attendees: Vec<Attendee>,
    pub organizer: Option<String>,
    pub conferences: Vec<Conference>,
    pub status: EventStatus,
    pub visibility: Visibility,
    /// Google palette slot 1..=11, or None for calendar default.
    pub color_id: Option<u8>,
    pub etag: Option<String>,
    pub deleted_at: Option<DateTime<Utc>>,
}

impl Event {
    /// Google Maps search URL for the location, per its API conventions.
    pub fn maps_url(&self) -> Option<String> {
        let loc = self.location.as_deref().filter(|s| !s.trim().is_empty())?;
        Some(format!(
            "https://www.google.com/maps/search/?api=1&query={}",
            percent_encode(loc)
        ))
    }

    pub fn is_recurring(&self) -> bool {
        self.rrule.as_deref().is_some_and(|s| !s.trim().is_empty())
    }

    /// 0.13.0: the canonical core-`Reminder` JSON array (the same shape the
    /// `event_templates.reminders_json` column stores) for this event's
    /// custom reminders; `None` when the event carries none (calendar
    /// defaults). Hand-rolled over `serde_json::to_string`, which only
    /// exercises the derived impl from a test/dev dependency here.
    pub fn reminders_json(&self) -> Option<String> {
        if self.reminders.is_empty() {
            return None;
        }
        let items: Vec<String> = self
            .reminders
            .iter()
            .map(|r| {
                let method = match r.method {
                    ReminderMethod::Popup => "popup",
                    ReminderMethod::Email => "email",
                };
                let unit = match r.unit {
                    ReminderUnit::Minute => "minute",
                    ReminderUnit::Hour => "hour",
                    ReminderUnit::Day => "day",
                    ReminderUnit::Week => "week",
                };
                format!(
                    "{{\"method\":\"{method}\",\"amount\":{},\"unit\":\"{unit}\"}}",
                    r.amount
                )
            })
            .collect();
        Some(format!("[{}]", items.join(",")))
    }

    /// Validate basic invariants; returns human-readable errors.
    pub fn validate(&self) -> Vec<String> {
        let mut errs = Vec::new();
        if self.summary.trim().is_empty() {
            errs.push("summary is required".into());
        }
        if self.end < self.start {
            errs.push("end must not be before start".into());
        }
        if self.reminders.len() > 5 {
            errs.push("at most 5 reminders per event".into());
        }
        for r in &self.reminders {
            if r.amount < 0 || r.amount > 4 * 7 * 24 * 60 {
                errs.push("reminder amount must be 0..=40320 minutes".into());
                break;
            }
        }
        if let Some(cid) = self.color_id
            && !is_valid_color_id(cid)
        {
            errs.push("color_id must be within the 11-color Google palette".into());
        }
        errs
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskList {
    pub id: String,
    pub account_id: AccountId,
    pub external_id: Option<String>,
    pub title: String,
    pub etag: Option<String>,
    pub deleted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskStatus {
    NeedsAction,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Task {
    pub id: String,
    pub account_id: AccountId,
    pub task_list_id: String,
    pub external_id: Option<String>,
    pub title: String,
    pub notes: Option<String>,
    pub status: TaskStatus,
    pub due: Option<DateTime<Utc>>,
    pub parent_task_id: Option<String>,
    pub position: Option<String>,
    pub etag: Option<String>,
    pub deleted_at: Option<DateTime<Utc>>,
}

/// Minimal percent-encoding for query values (RFC 3986 subset).
fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' || c == '~' {
            out.push(c);
        } else if c == ' ' {
            out.push('+');
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

/// Cross-calendar transfer plans (spec FR: easy move/copy between calendars,
/// including across accounts). Pure, no I/O; `gcalendar-db` executes them
/// inside one transaction.
pub mod transfer {
    use super::Event;

    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Plan {
        /// Copy: new local row in the target calendar, original untouched.
        Copied(Event),
        /// Move: same data, new calendar id; Google push uses
        /// `move` (calendarId/source, destination) when both are Google.
        Moved(Event),
    }

    pub fn copy_plan(src: &Event, target_calendar_id: &str, new_id: String) -> Plan {
        let mut e = src.clone();
        e.id = new_id;
        e.calendar_id = target_calendar_id.to_string();
        // A copy is a fresh local entity until it receives its own Google id.
        e.external_id = None;
        e.source_key = None;
        e.etag = None;
        e.deleted_at = None;
        Plan::Copied(e)
    }

    pub fn move_plan(src: &Event, target_calendar_id: &str) -> Plan {
        let mut e = src.clone();
        e.calendar_id = target_calendar_id.to_string();
        Plan::Moved(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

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
            location: Some("Киев, Хрещатик 1".into()),
            start: dt(2026, 12, 15, 9, 0),
            end: dt(2026, 12, 15, 9, 15),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![Reminder {
                method: ReminderMethod::Popup,
                amount: 10,
                unit: ReminderUnit::Minute,
            }],
            attendees: vec![],
            organizer: None,
            conferences: vec![Conference {
                name: "Meet".into(),
                entry_point: "https://meet.google.com/abc-defg".into(),
            }],
            status: EventStatus::Confirmed,
            visibility: Visibility::Default,
            color_id: Some(7),
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn validate_ok() {
        assert!(event().validate().is_empty());
    }

    #[test]
    fn validate_rejects_bad_end_and_too_many_reminders() {
        let mut e = event();
        e.end = dt(2026, 12, 15, 8, 0);
        assert!(e.validate().iter().any(|s| s.contains("end")));
        let mut e2 = event();
        e2.reminders = (0..6)
            .map(|i| Reminder {
                method: ReminderMethod::Popup,
                amount: i,
                unit: ReminderUnit::Minute,
            })
            .collect();
        assert!(e2.validate().iter().any(|s| s.contains("5 reminders")));
    }

    #[test]
    fn maps_url_encodes_location() {
        let u = event().maps_url().unwrap();
        assert!(u.starts_with("https://www.google.com/maps/search/?api=1&query="));
        assert!(u.contains("+")); // space encoded
    }

    #[test]
    fn reminder_minutes_by_unit() {
        let mk = |a, u| Reminder { method: ReminderMethod::Popup, amount: a, unit: u };
        assert_eq!(mk(10, ReminderUnit::Minute).minutes_before(), 10);
        assert_eq!(mk(2, ReminderUnit::Hour).minutes_before(), 120);
        assert_eq!(mk(1, ReminderUnit::Day).minutes_before(), 1440);
        assert_eq!(mk(4, ReminderUnit::Week).minutes_before(), 40320);
    }

    #[test]
    fn copy_plan_resets_external_identity() {
        match transfer::copy_plan(&event(), "c2", "e2".into()) {
            transfer::Plan::Copied(e) => {
                assert_eq!(e.calendar_id, "c2");
                assert_eq!(e.id, "e2");
                assert!(e.external_id.is_none());
                assert!(e.etag.is_none());
            }
            _ => panic!("expected copy"),
        }
        // original untouched
        let orig = event();
        assert_eq!(orig.calendar_id, "c1");
    }

    #[test]
    fn move_plan_keeps_external_identity() {
        match transfer::move_plan(&event(), "c9") {
            transfer::Plan::Moved(e) => {
                assert_eq!(e.calendar_id, "c9");
                assert_eq!(e.external_id.as_deref(), Some("google-ev-1"));
            }
            _ => panic!("expected move"),
        }
    }

    // ---- D33: Calendar model (description + color_id + validate) ----------

    fn calendar() -> Calendar {
        Calendar {
            id: "cal-local-1".into(),
            account_id: "a1".into(),
            external_id: None,
            summary: "Team".into(),
            description: Some("Weekly sync notes".into()),
            time_zone: Some("Europe/Kyiv".into()),
            color_id: Some(7),
            is_primary: false,
            is_selected: true,
            provenance: Provenance::Local,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn calendar_validate_ok() {
        assert!(calendar().validate().is_empty());
        // No explicit color is valid.
        let mut c = calendar();
        c.color_id = None;
        assert!(c.validate().is_empty());
    }

    #[test]
    fn calendar_validate_rejects_blank_summary_and_out_of_range_color() {
        // Mirrors Event::validate's rules (D33): summary required, color_id
        // within the 11-color palette.
        let mut c = calendar();
        c.summary = "   ".into();
        assert_eq!(c.validate(), vec!["summary is required".to_string()]);

        let mut c = calendar();
        c.color_id = Some(0);
        assert_eq!(
            c.validate(),
            vec!["color_id must be within the 11-color Google palette".to_string()]
        );
        // 0.11.0: custom palette ids (12+) are valid too.
        let mut c = calendar();
        c.color_id = Some(12);
        assert!(c.validate().is_empty());
        // The full valid range passes (Google slots + custom ids).
        for n in (1..=11u8).chain(12u8..=20) {
            let mut c = calendar();
            c.color_id = Some(n);
            assert!(c.validate().is_empty(), "slot {n}");
        }
    }

    #[test]
    fn next_local_calendar_id_scans_from_one_not_from_the_count() {
        // Nothing taken: the first slot.
        assert_eq!(next_local_calendar_id(&[]), "cal-local-1");
        // The review blocker: [c1, cal-local-1] has len 2, so the old
        // `len + 1` start would allocate cal-local-3 — the free slot is 2.
        let taken = vec!["c1".to_string(), "cal-local-1".to_string()];
        assert_eq!(next_local_calendar_id(&taken), "cal-local-2");
        // A contiguous run: 1..=3 taken → 4.
        let taken = vec![
            "cal-local-1".to_string(),
            "cal-local-2".to_string(),
            "cal-local-3".to_string(),
        ];
        assert_eq!(next_local_calendar_id(&taken), "cal-local-4");
        // A sparse set: 1 and 3 taken → 2 is free (count-based starts miss it).
        let taken = vec!["cal-local-1".to_string(), "cal-local-3".to_string()];
        assert_eq!(next_local_calendar_id(&taken), "cal-local-2");
        // Only the primary-style ids taken: still starts at 1.
        let taken = vec!["primary".to_string()];
        assert_eq!(next_local_calendar_id(&taken), "cal-local-1");
    }

    #[test]
    fn next_local_dup_id_scans_from_one_not_from_the_count() {
        // 0.16.0: the 0.10.0 duplicate path mints `local-dup-{n}` ids —
        // same scan-from-1 contract as the calendar id.
        assert_eq!(next_local_dup_id(&[]), "local-dup-1");
        // A contiguous run: 1..=2 taken → 3 (two duplicates in one app
        // instance see two different ids).
        let taken = vec!["local-dup-1".to_string(), "local-dup-2".to_string()];
        assert_eq!(next_local_dup_id(&taken), "local-dup-3");
        // A sparse set: 1 and 3 taken → 2 is free (count-based starts miss it).
        let taken = vec!["local-dup-1".to_string(), "local-dup-3".to_string()];
        assert_eq!(next_local_dup_id(&taken), "local-dup-2");
        // Unrelated ids (ICS-import rows, Google ids) don't skip slots.
        let taken = vec!["local-ics-123-0".to_string(), "g-abc".to_string()];
        assert_eq!(next_local_dup_id(&taken), "local-dup-1");
    }
}
