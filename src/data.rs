//! Demo dataset (spec §“Instant Demo Mode”): realistic sample calendars, events
//! and tasks so the app is usable with no network and no sign-in.
//!
//! All timestamps are UTC and the sample calendars declare `UTC`, so the
//! time-grid position and the printed time always agree on a fresh install.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};

use gcalendar_core::models::{
    Account, AccountStatus, Attendee, Calendar, Conference, Event, EventStatus, Provenance,
    Reminder, ReminderMethod, ReminderUnit, Task, TaskList, TaskStatus, Visibility,
};

pub const WORK: &str = "acct-work";
pub const PERSONAL: &str = "acct-personal";

pub fn demo_accounts() -> Vec<Account> {
    let now = Utc::now();
    vec![
        Account {
            id: WORK.into(),
            provider: "google".into(),
            account_email: "work@gcalendar.local".into(),
            display_name: Some("Work".into()),
            is_primary: true,
            status: AccountStatus::Connected,
            created_at: now,
            updated_at: now,
            revoked_at: None,
        },
        Account {
            id: PERSONAL.into(),
            provider: "google".into(),
            account_email: "personal@gcalendar.local".into(),
            display_name: Some("Personal".into()),
            is_primary: false,
            status: AccountStatus::Connected,
            created_at: now,
            updated_at: now,
            revoked_at: None,
        },
    ]
}

fn cal(id: &str, account: &str, summary: &str, _color: u8, selected: bool) -> Calendar {
    Calendar {
        id: id.into(),
        account_id: account.into(),
        external_id: Some(format!("g-{id}")),
        summary: summary.into(),
        description: None,
        time_zone: Some("UTC".into()),
        color_id: None,
        is_primary: id == "cal-primary",
        is_selected: selected,
        provenance: Provenance::Google,
        sync_token: Some(format!("token-{id}")),
        etag: Some(format!("etag-{id}")),
        deleted_at: None,
    }
}

pub fn demo_calendars() -> Vec<Calendar> {
    vec![
        cal("cal-primary", WORK, "Work", 7, true),
        cal("cal-event", WORK, "Meetings", 9, true),
        cal("cal-personal", WORK, "Personal", 5, true),
        cal("cal-holiday", WORK, "Holidays", 11, true),
        cal("cal-fitness", PERSONAL, "Fitness", 6, true),
        Calendar {
            id: "cal-local".into(),
            account_id: WORK.into(),
            external_id: None,
            summary: "Local".into(),
            description: None,
            time_zone: Some("UTC".into()),
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: Provenance::Local,
            sync_token: None,
            etag: None,
            deleted_at: None,
        },
    ]
}

#[allow(clippy::too_many_arguments)]
fn ev(
    id: &str,
    account: &str,
    calendar: &str,
    day: NaiveDate,
    h0: u32,
    m0: u32,
    h1: u32,
    m1: u32,
    summary: &str,
    color: u8,
) -> Event {
    let start = Utc.from_utc_datetime(&day.and_hms_opt(h0, m0, 0).unwrap());
    let end = Utc.from_utc_datetime(&day.and_hms_opt(h1, m1, 0).unwrap());
    Event {
        id: id.into(),
        account_id: account.into(),
        calendar_id: calendar.into(),
        external_id: Some(format!("g-{id}")),
        source_key: None,
        summary: summary.into(),
        description: None,
        location: None,
        start,
        end,
        all_day: false,
        start_timezone: Some("UTC".into()),
        end_timezone: Some("UTC".into()),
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
        conferences: vec![],
        status: EventStatus::Confirmed,
        visibility: Visibility::Default,
        color_id: Some(color),
        etag: None,
        deleted_at: None,
    }
}

/// Events for the week containing `today` (7 columns) plus the next weeks so
/// the agenda (21-day) scope is populated too.
pub fn demo_events() -> Vec<Event> {
    let today = Utc::now().date_naive();
    let mut out = Vec::new();

    let mut standup = ev("ev-standup", WORK, "cal-primary", today, 9, 0, 9, 15, "Standup", 7);
    standup.rrule = Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".into());
    standup.attendees = vec![Attendee {
        email: "ana@gcalendar.local".into(),
        display_name: Some("Ana".into()),
        response_status: Some("accepted".into()),
        optional: false,
    }];
    out.push(standup);

    let mut lecture = ev("ev-lecture", WORK, "cal-primary", today, 10, 0, 11, 30, "Algorithms lecture", 9);
    lecture.location = Some("Building 3, Room 204".into());
    lecture.conferences = vec![Conference {
        name: "Google Meet".into(),
        entry_point: "https://meet.google.com/abc-defg-hij".into(),
    }];
    out.push(lecture);

    out.push(ev("ev-lunch", WORK, "cal-personal", today, 12, 0, 12, 30, "Lunch with team", 5));
    out.push(ev("ev-gym", PERSONAL, "cal-fitness", today, 17, 30, 18, 30, "Gym session", 6));

    // A pair of overlapping cards — the stacked/cascading layout case (FR-1).
    out.push(ev("ev-review", WORK, "cal-event", today, 14, 0, 15, 0, "Project review", 8));
    out.push(ev("ev-sync", WORK, "cal-event", today, 14, 30, 15, 30, "Design sync", 3));
    out.push(ev("ev-planning", WORK, "cal-event", today, 14, 15, 14, 45, "Sprint planning", 2));

    if let Some(tomorrow) = today.checked_add_days(chrono::Days::new(1)) {
        out.push(ev("ev-lab", WORK, "cal-primary", tomorrow, 8, 0, 10, 0, "Lab session", 7));
        let mut holiday = ev("ev-holiday", WORK, "cal-holiday", tomorrow, 0, 0, 0, 0, "Public holiday", 11);
        holiday.all_day = true;
        holiday.end = holiday.start + chrono::Duration::days(1);
        out.push(holiday);
        let mut allday = ev("ev-deadline", WORK, "cal-personal", tomorrow, 0, 0, 0, 0, "Assignment due", 4);
        allday.all_day = true;
        allday.end = allday.start + chrono::Duration::days(1);
        out.push(allday);
    }
    if let Some(d3) = today.checked_add_days(chrono::Days::new(2)) {
        out.push(ev("ev-quiz", WORK, "cal-primary", d3, 9, 30, 10, 30, "Quiz", 7));
        out.push(ev("ev-run", PERSONAL, "cal-fitness", d3, 6, 0, 7, 0, "Morning run", 6));
    }
    if let Some(d6) = today.checked_add_days(chrono::Days::new(6)) {
        out.push(ev("ev-meet", WORK, "cal-event", d6, 19, 0, 20, 0, "Community meetup", 10));
    }
    if let Some(d10) = today.checked_add_days(chrono::Days::new(10)) {
        out.push(ev("ev-mid", WORK, "cal-primary", d10, 9, 0, 12, 0, "Midterm exam", 2));
    }
    out
}

pub fn demo_task_lists() -> Vec<TaskList> {
    vec![
        TaskList {
            id: "tl-default".into(),
            account_id: WORK.into(),
            external_id: Some("g-tl-1".into()),
            title: "Tasks".into(),
            etag: None,
            deleted_at: None,
        },
        TaskList {
            id: "tl-fitness".into(),
            account_id: PERSONAL.into(),
            external_id: Some("g-tl-2".into()),
            title: "Personal & fitness".into(),
            etag: None,
            deleted_at: None,
        },
    ]
}

fn task(id: &str, account: &str, list: &str, title: &str, due: Option<NaiveDate>, done: bool) -> Task {
    Task {
        id: id.into(),
        account_id: account.into(),
        task_list_id: list.into(),
        external_id: Some(format!("g-{id}")),
        title: title.into(),
        notes: None,
        status: if done { TaskStatus::Completed } else { TaskStatus::NeedsAction },
        due: due.map(|d| Utc.from_utc_datetime(&d.and_hms_opt(23, 59, 0).unwrap())),
        parent_task_id: None,
        position: None,
        etag: None,
        deleted_at: None,
    }
}

pub fn demo_tasks() -> Vec<Task> {
    let today = Utc::now().date_naive();
    let yday_plus = |n: u64| today.checked_add_days(chrono::Days::new(n));
    vec![
        task("t-1", WORK, "tl-default", "Read chapter 3", Some(today), false),
        task("t-2", WORK, "tl-default", "Submit lab report", yday_plus(1), false),
        task("t-3", WORK, "tl-default", "Prepare slides", yday_plus(2), false),
        task("t-4", PERSONAL, "tl-fitness", "Run 3 km", Some(today), false),
        task("t-5", PERSONAL, "tl-fitness", "Groceries", Some(today), true),
    ]
}

/// `fired` / `snoozed` reminder bookkeeping is plain data (FR-8 dedupe).
#[allow(dead_code)]
pub fn reminder_key_for(e: &Event, instance: &DateTime<Utc>, idx: usize) -> String {
    gcalendar_core::reminder_key(&e.account_id, &e.calendar_id, &e.id, *instance, idx)
}
