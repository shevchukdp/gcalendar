//! Contract tests for `gcalendar_db::Db` (public API only).
//!
//! Covers: in-memory open, full-field roundtrips for every entity, update-in-
//! place upserts, `list_events` inclusive overlap window, account isolation,
//! outbox order/complete/retry state, conflict retention purge, settings,
//! backup (0.5.3 versioned JSON snapshot for both store kinds) and FTS5
//! trigger synchronization across insert/update/delete.

use chrono::{DateTime, Duration, TimeZone, Utc};
use gcalendar_core::models::{
    Account, AccountStatus, Attendee, Calendar, Conference, Event, EventStatus, Provenance, Reminder,
    ReminderMethod, ReminderUnit, Task, TaskList, TaskStatus, Visibility,
};
use gcalendar_core::policy::ConflictRecord;
use gcalendar_db::{Db, BACKUP_TABLES, CURRENT_SCHEMA_VERSION, DbError};

fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
}

fn day(h: u32, mi: u32) -> DateTime<Utc> {
    dt(2026, 12, 15, h, mi)
}

fn account(id: &str, email: &str, primary: bool) -> Account {
    Account {
        id: id.into(),
        provider: "google".into(),
        account_email: email.into(),
        display_name: Some(format!("User {id}")),
        is_primary: primary,
        status: AccountStatus::Connected,
        created_at: dt(2026, 1, 1, 8, 0),
        updated_at: dt(2026, 1, 2, 9, 30),
        revoked_at: None,
    }
}

fn calendar(id: &str, account_id: &str, external_id: Option<&str>, summary: &str) -> Calendar {
    Calendar {
        id: id.into(),
        account_id: account_id.into(),
        external_id: external_id.map(str::to_string),
        summary: summary.into(),
        description: None,
        time_zone: Some("Europe/Kyiv".into()),
        color_id: None,
        is_primary: false,
        is_selected: true,
        provenance: Provenance::Google,
        sync_token: Some("tok-1".into()),
        etag: Some("etag-1".into()),
        deleted_at: None,
    }
}

fn event(id: &str, account_id: &str, calendar_id: &str, start: DateTime<Utc>, end: DateTime<Utc>) -> Event {
    Event {
        id: id.into(),
        account_id: account_id.into(),
        calendar_id: calendar_id.into(),
        external_id: Some(format!("ext-{id}")),
        source_key: Some(format!("src-{id}")),
        summary: format!("Summary {id}"),
        description: Some("plain description".into()),
        location: Some("Kyiv".into()),
        start,
        end,
        all_day: false,
        start_timezone: Some("Europe/Kyiv".into()),
        end_timezone: Some("Europe/Kyiv".into()),
        rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
        exdates: vec!["2026-12-22T09:00:00Z".into()],
        rdates: vec!["2026-12-29T09:00:00Z".into()],
        recurring_event_id: Some("recur-1".into()),
        original_start_time: Some("20261215T090000Z".into()),
        reminders: vec![Reminder {
            method: ReminderMethod::Popup,
            amount: 10,
            unit: ReminderUnit::Minute,
        }],
        attendees: vec![Attendee {
            email: "guest@example.com".into(),
            display_name: Some("Guest".into()),
            response_status: Some("accepted".into()),
            optional: true,
        }],
        organizer: Some("owner@example.com".into()),
        conferences: vec![Conference {
            name: "Meet".into(),
            entry_point: "https://meet.google.com/abc-defg-hij".into(),
        }],
        status: EventStatus::Tentative,
        visibility: Visibility::Private,
        color_id: Some(7),
        etag: Some("ev-etag".into()),
        deleted_at: None,
    }
}

fn task_list(id: &str, account_id: &str, title: &str) -> TaskList {
    TaskList {
        id: id.into(),
        account_id: account_id.into(),
        external_id: Some(format!("ext-{id}")),
        title: title.into(),
        etag: Some("tl-etag".into()),
        deleted_at: None,
    }
}

fn task(id: &str, account_id: &str, list_id: &str, title: &str) -> Task {
    Task {
        id: id.into(),
        account_id: account_id.into(),
        task_list_id: list_id.into(),
        external_id: Some(format!("ext-{id}")),
        title: title.into(),
        notes: Some("task notes".into()),
        status: TaskStatus::Completed,
        due: Some(day(18, 0)),
        parent_task_id: Some("parent-1".into()),
        position: Some("0001".into()),
        etag: Some("task-etag".into()),
        deleted_at: None,
    }
}

fn seeded_db() -> Db {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account("a1", "one@example.com", true)).unwrap();
    db.upsert_calendar(&calendar("c1", "a1", Some("primary"), "Primary")).unwrap();
    db
}

// ---------- open / schema ----------

#[test]
fn open_in_memory_initializes_schema_at_current_version() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.path(), None);
    let version = db.setting("_schema_version").unwrap();
    assert_eq!(version.as_deref(), Some(CURRENT_SCHEMA_VERSION.to_string().as_str()));
    assert!(db.list_accounts().unwrap().is_empty());
    // foreign_keys pragma is enabled; journal_mode for :memory: may be "memory"
    let fk: i64 = db.conn().query_row("PRAGMA foreign_keys", [], |r| r.get(0)).unwrap();
    assert_eq!(fk, 1);
}

#[test]
fn unknown_schema_version_is_rejected() {
    // Build a v2 db, then bump the stored version and reopen from the same file.
    let dir = std::env::temp_dir().join(format!("gcal-db-contract-unknown-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("store.sqlite");
    let file_str = file.to_string_lossy().to_string();
    {
        let db = Db::open(&file_str).unwrap();
        db.set_setting("_schema_version", "999").unwrap();
    }
    let err = match Db::open(&file_str) {
        Err(e) => e,
        Ok(_) => panic!("unknown schema version must be rejected"),
    };
    assert!(matches!(err, DbError::Other(ref m) if m.contains("unknown schema version 999")));
    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- roundtrips + update-in-place ----------

#[test]
fn account_upsert_list_roundtrip_and_update_in_place() {
    let db = Db::open_in_memory().unwrap();
    let mut a = account("a1", "one@example.com", true);
    a.revoked_at = Some(dt(2026, 1, 3, 10, 0));
    a.status = AccountStatus::Reauth;
    db.upsert_account(&a).unwrap();
    let rows = db.list_accounts().unwrap();
    assert_eq!(rows, vec![a.clone()]);

    // update in place: same id twice -> single row, new values
    let mut updated = account("a1", "changed@example.com", false);
    updated.display_name = None;
    updated.status = AccountStatus::Offline;
    updated.updated_at = dt(2026, 2, 1, 12, 0);
    updated.revoked_at = None;
    db.upsert_account(&updated).unwrap();
    let rows = db.list_accounts().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0], updated);
    // created_at is preserved on update
    assert_eq!(rows[0].created_at, a.created_at);
}

#[test]
fn account_list_orders_primary_first() {
    let db = Db::open_in_memory().unwrap();
    let mut second = account("a2", "two@example.com", false);
    second.created_at = dt(2026, 1, 1, 7, 0); // earlier than a1
    db.upsert_account(&second).unwrap();
    db.upsert_account(&account("a1", "one@example.com", true)).unwrap();
    let ids: Vec<String> = db.list_accounts().unwrap().into_iter().map(|a| a.id).collect();
    assert_eq!(ids, vec!["a1", "a2"]);
}

#[test]
fn calendar_upsert_list_roundtrip_all_fields_and_update() {
    let db = seeded_db();
    let c = Calendar {
        id: "c-full".into(),
        account_id: "a1".into(),
        external_id: Some("ext-full".into()),
        summary: "Full".into(),
        description: Some("full description".into()),
        time_zone: Some("Etc/UTC".into()),
        color_id: Some(3),
        is_primary: true,
        is_selected: false,
        provenance: Provenance::Local,
        sync_token: Some("sync-abc".into()),
        etag: Some("cal-etag".into()),
        deleted_at: None,
    };
    db.upsert_calendar(&c).unwrap();
    let found = db
        .list_calendars(Some(&["a1".into()]))
        .unwrap()
        .into_iter()
        .find(|x| x.id == "c-full")
        .unwrap();
    assert_eq!(found, c);

    // update in place, including account_id / external_id / provenance
    let mut upd = c.clone();
    upd.account_id = "a2".into();
    upd.external_id = Some("ext-moved".into());
    upd.summary = "Renamed".into();
    upd.time_zone = None;
    upd.is_primary = false;
    upd.is_selected = true;
    upd.provenance = Provenance::Demo;
    upd.sync_token = None;
    upd.etag = None;
    db.upsert_account(&account("a2", "two@example.com", false)).unwrap();
    db.upsert_calendar(&upd).unwrap();
    let all = db.list_calendars(None).unwrap();
    assert_eq!(all.iter().filter(|x| x.id == "c-full").count(), 1);
    assert_eq!(all.iter().find(|x| x.id == "c-full").unwrap(), &upd);
    // no longer visible under a1
    assert!(db.list_calendars(Some(&["a1".into()])).unwrap().iter().all(|x| x.id != "c-full"));
}

#[test]
fn calendar_sync_token_update_and_soft_delete_hides_row() {
    let db = seeded_db();
    db.set_calendar_sync_token("c1", Some("ST-new")).unwrap();
    let c = db.list_calendars(None).unwrap().into_iter().find(|c| c.id == "c1").unwrap();
    assert_eq!(c.sync_token.as_deref(), Some("ST-new"));
    db.set_calendar_sync_token("c1", None).unwrap();
    let c = db.list_calendars(None).unwrap().into_iter().find(|c| c.id == "c1").unwrap();
    assert_eq!(c.sync_token, None);

    // soft delete via deleted_at hides the row from list_calendars
    let mut deleted = c;
    deleted.deleted_at = Some(day(12, 0));
    db.upsert_calendar(&deleted).unwrap();
    assert!(db.list_calendars(None).unwrap().is_empty());
}

// ---------- calendar default reminders (B8: per-calendar 2-way sync) ----------

fn rem(method: ReminderMethod, amount: i64) -> Reminder {
    Reminder { method, amount, unit: ReminderUnit::Minute }
}

/// The two existing `calendars` columns round-trip canonical core-`Reminder`
/// JSON through the typed accessors, and the raw JSON shape is pinned.
#[test]
fn calendar_default_reminders_columns_roundtrip() {
    let db = seeded_db();
    // never pulled → empty vecs, not an error
    assert_eq!(db.calendar_default_reminders("c1").unwrap(), Some((vec![], vec![])));
    assert_eq!(db.calendar_default_reminders("missing").unwrap(), None);

    let timed = vec![rem(ReminderMethod::Popup, 10), rem(ReminderMethod::Email, 1440)];
    let all_day = vec![rem(ReminderMethod::Popup, 60)];
    db.set_calendar_default_reminders("c1", &timed, &all_day).unwrap();
    assert_eq!(db.calendar_default_reminders("c1").unwrap(), Some((timed.clone(), all_day.clone())));

    // the stored shape is the same canonical core-Reminder JSON the events
    // `reminder_json` column uses
    let raw: (String, String) = db
        .conn()
        .query_row(
            "SELECT default_reminders_json, all_day_default_reminders_json FROM calendars WHERE id='c1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        raw.0,
        r#"[{"method":"popup","amount":10,"unit":"minute"},{"method":"email","amount":1440,"unit":"minute"}]"#
    );
    assert_eq!(raw.1, r#"[{"method":"popup","amount":60,"unit":"minute"}]"#);

    // a soft-deleted row reads as absent; the write is a no-op for it
    let mut deleted = db.list_calendars(None).unwrap().into_iter().next().unwrap();
    deleted.deleted_at = Some(day(12, 0));
    db.upsert_calendar(&deleted).unwrap();
    assert_eq!(db.calendar_default_reminders("c1").unwrap(), None);
    db.set_calendar_default_reminders("c1", &[], &[]).unwrap();
}

/// The staged-marker lifecycle (the UI modal's write path): stage → list →
/// overwrite → clear, keyed by local calendar id.
#[test]
fn staged_calendar_default_reminders_lifecycle() {
    let db = seeded_db();
    db.upsert_calendar(&calendar("c2", "a1", Some("ext-2"), "Second")).unwrap();
    assert!(db.staged_calendar_default_reminders().unwrap().is_empty());

    db.stage_calendar_default_reminders("c1", &[rem(ReminderMethod::Popup, 20)], &[]).unwrap();
    db.stage_calendar_default_reminders("c2", &[], &[rem(ReminderMethod::Popup, 90)]).unwrap();
    let staged = db.staged_calendar_default_reminders().unwrap();
    assert_eq!(staged.len(), 2);
    assert_eq!(staged[0].0, "c1");
    assert_eq!(staged[0].1, vec![rem(ReminderMethod::Popup, 20)]);
    assert_eq!(staged[0].2, vec![]);
    assert_eq!(staged[1].0, "c2");
    assert_eq!(staged[1].2, vec![rem(ReminderMethod::Popup, 90)]);

    // re-staging overwrites in place (still one entry for c1)
    db.stage_calendar_default_reminders("c1", &[rem(ReminderMethod::Email, 5)], &[rem(ReminderMethod::Popup, 30)])
        .unwrap();
    let staged = db.staged_calendar_default_reminders().unwrap();
    assert_eq!(staged.iter().filter(|(id, _, _)| id == "c1").count(), 1);
    assert_eq!(staged.iter().find(|(id, _, _)| id == "c1").unwrap().1, vec![rem(ReminderMethod::Email, 5)]);

    // clearing one marker leaves the other
    db.clear_staged_calendar_default_reminders("c1").unwrap();
    let staged = db.staged_calendar_default_reminders().unwrap();
    assert_eq!(staged.iter().map(|(id, _, _)| id.as_str()).collect::<Vec<_>>(), vec!["c2"]);
    // clearing again is idempotent
    db.clear_staged_calendar_default_reminders("c1").unwrap();
    assert_eq!(db.staged_calendar_default_reminders().unwrap().len(), 1);
}

#[test]
fn event_upsert_list_roundtrip_all_fields_and_update_in_place() {
    let db = seeded_db();
    let e = event("e1", "a1", "c1", day(9, 0), day(10, 0));
    db.upsert_event(&e).unwrap();
    let evs = db.list_events(Some(&["a1".into()]), day(0, 0), day(23, 59)).unwrap();
    assert_eq!(evs.len(), 1);
    // updated_at is stamped by the store (Utc::now) and not part of Event
    let got = &evs[0];
    assert_eq!(got.id, e.id);
    assert_eq!(got.account_id, e.account_id);
    assert_eq!(got.calendar_id, e.calendar_id);
    assert_eq!(got.external_id, e.external_id);
    assert_eq!(got.source_key, e.source_key);
    assert_eq!(got.summary, e.summary);
    assert_eq!(got.description, e.description);
    assert_eq!(got.location, e.location);
    assert_eq!(got.start, e.start);
    assert_eq!(got.end, e.end);
    assert_eq!(got.all_day, e.all_day);
    assert_eq!(got.start_timezone, e.start_timezone);
    assert_eq!(got.end_timezone, e.end_timezone);
    assert_eq!(got.rrule, e.rrule);
    assert_eq!(got.exdates, e.exdates);
    assert_eq!(got.rdates, e.rdates);
    assert_eq!(got.recurring_event_id, e.recurring_event_id);
    assert_eq!(got.original_start_time, e.original_start_time);
    assert_eq!(got.reminders, e.reminders);
    assert_eq!(got.attendees, e.attendees);
    assert_eq!(got.organizer, e.organizer);
    assert_eq!(got.conferences, e.conferences);
    assert_eq!(got.status, e.status);
    assert_eq!(got.visibility, e.visibility);
    assert_eq!(got.color_id, e.color_id);
    assert_eq!(got.etag, e.etag);
    assert_eq!(got.deleted_at, None);

    // update in place: same id twice -> single row, new values
    let mut upd = e.clone();
    upd.summary = "Renamed".into();
    upd.start = day(11, 0);
    upd.end = day(12, 30);
    upd.all_day = true;
    upd.status = EventStatus::Cancelled;
    upd.visibility = Visibility::Public;
    upd.color_id = Some(11);
    upd.reminders.clear();
    upd.attendees.clear();
    upd.conferences.clear();
    upd.description = None;
    upd.location = None;
    upd.exdates.clear();
    upd.rdates.clear();
    db.upsert_event(&upd).unwrap();
    let evs = db.list_events(None, day(0, 0), day(23, 59)).unwrap();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0], upd);

    // soft-deleted events are hidden from list and search
    let mut soft = upd.clone();
    soft.deleted_at = Some(day(12, 0));
    db.upsert_event(&soft).unwrap();
    assert!(db.list_events(None, day(0, 0), day(23, 59)).unwrap().is_empty());
    assert!(db.search_events("Renamed", 10).unwrap().is_empty());
}

#[test]
fn task_list_and_task_roundtrip_all_fields_and_update_in_place() {
    let db = seeded_db();
    let tl = task_list("tl1", "a1", "Work");
    db.upsert_task_list(&tl).unwrap();
    assert_eq!(db.list_task_lists(Some(&["a1".into()])).unwrap(), vec![tl.clone()]);

    let t = task("t1", "a1", "tl1", "Ship it");
    db.upsert_task(&t).unwrap();
    assert_eq!(db.list_tasks("tl1").unwrap(), vec![t.clone()]);

    // update both in place
    let mut tl2 = tl.clone();
    tl2.title = "Personal".into();
    tl2.etag = None;
    db.upsert_task_list(&tl2).unwrap();
    let lists = db.list_task_lists(None).unwrap();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0], tl2);

    let mut t2 = t.clone();
    t2.title = "Updated".into();
    t2.notes = None;
    t2.status = TaskStatus::NeedsAction;
    t2.due = None;
    t2.parent_task_id = None;
    t2.position = Some("0002".into());
    t2.etag = None;
    db.upsert_task(&t2).unwrap();
    let tasks = db.list_tasks("tl1").unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0], t2);

    // soft-deleted task list is hidden
    let mut tl3 = tl2.clone();
    tl3.deleted_at = Some(day(12, 0));
    db.upsert_task_list(&tl3).unwrap();
    assert!(db.list_task_lists(None).unwrap().is_empty());

    // soft-deleted task is hidden
    let mut t3 = t2.clone();
    t3.deleted_at = Some(day(12, 0));
    db.upsert_task(&t3).unwrap();
    assert!(db.list_tasks("tl1").unwrap().is_empty());
}

// ---------- list_events overlap semantics ----------

#[test]
fn list_events_overlap_is_inclusive_at_boundaries_and_excludes_outside() {
    let db = seeded_db();
    // event 09:00..10:00
    db.upsert_event(&event("e1", "a1", "c1", day(9, 0), day(10, 0))).unwrap();

    let ids = |from: DateTime<Utc>, to: DateTime<Utc>| -> Vec<String> {
        db.list_events(None, from, to).unwrap().into_iter().map(|e| e.id).collect()
    };

    // fully inside
    assert_eq!(ids(day(8, 0), day(11, 0)), vec!["e1"]);
    // start == to boundary included (window ends exactly at event start)
    assert_eq!(ids(day(7, 0), day(9, 0)), vec!["e1"]);
    // end == from boundary included (window starts exactly at event end)
    assert_eq!(ids(day(10, 0), day(12, 0)), vec!["e1"]);
    // window fully inside the event
    assert_eq!(ids(day(9, 30), day(9, 45)), vec!["e1"]);
    // exact match (start == from, end == to)
    assert_eq!(ids(day(9, 0), day(10, 0)), vec!["e1"]);
    // outside on both sides
    assert!(ids(day(0, 0), day(8, 59)).is_empty());
    assert!(ids(day(10, 1), day(23, 59)).is_empty());
    // zero-width window strictly between event bounds -> still overlaps
    assert_eq!(ids(day(9, 30), day(9, 30)), vec!["e1"]);
    // zero-width window at either boundary -> included (inclusive bounds)
    assert_eq!(ids(day(9, 0), day(9, 0)), vec!["e1"]);
    assert_eq!(ids(day(10, 0), day(10, 0)), vec!["e1"]);
    // zero-width window strictly outside -> excluded
    assert!(ids(day(8, 59), day(8, 59)).is_empty());

    // results are ordered by start
    db.upsert_event(&event("e2", "a1", "c1", day(7, 0), day(7, 30))).unwrap();
    db.upsert_event(&event("e3", "a1", "c1", day(11, 0), day(11, 30))).unwrap();
    assert_eq!(ids(day(0, 0), day(23, 59)), vec!["e2", "e1", "e3"]);
}

#[test]
fn list_events_supports_sentinel_full_range_bounds() {
    let db = seeded_db();
    // A far-past and a far-future event must both come back through the
    // chrono::MIN_UTC / MAX_UTC sentinel bounds used by export_json.
    db.upsert_event(&event("old", "a1", "c1", dt(1990, 1, 1, 0, 0), dt(1990, 1, 1, 1, 0))).unwrap();
    db.upsert_event(&event("future", "a1", "c1", dt(2099, 1, 1, 0, 0), dt(2099, 1, 1, 1, 0))).unwrap();
    let all = db
        .list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
        .unwrap();
    let ids: Vec<String> = all.into_iter().map(|e| e.id).collect();
    assert_eq!(ids, vec!["old", "future"]);
}

// ---------- account isolation ----------

#[test]
fn account_isolation_filters_every_list_api() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account("a1", "one@example.com", true)).unwrap();
    db.upsert_account(&account("a2", "two@example.com", false)).unwrap();
    db.upsert_calendar(&calendar("c1", "a1", Some("primary"), "Primary")).unwrap();
    db.upsert_calendar(&calendar("c2", "a2", Some("primary"), "Primary")).unwrap();
    db.upsert_event(&event("e1", "a1", "c1", day(9, 0), day(10, 0))).unwrap();
    db.upsert_event(&event("e2", "a2", "c2", day(9, 0), day(10, 0))).unwrap();
    db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
    db.upsert_task_list(&task_list("tl2", "a2", "Work")).unwrap();
    db.upsert_task(&task("t1", "a1", "tl1", "One")).unwrap();
    db.upsert_task(&task("t2", "a2", "tl2", "Two")).unwrap();

    let a1: Vec<String> = vec!["a1".into()];
    let a2: Vec<String> = vec!["a2".into()];
    let none: Vec<String> = vec![];

    let cal_ids = |scope: Option<&[String]>| -> Vec<String> {
        db.list_calendars(scope).unwrap().into_iter().map(|c| c.id).collect()
    };
    let ev_ids = |scope: Option<&[String]>| -> Vec<String> {
        db.list_events(scope, day(0, 0), day(23, 59))
            .unwrap()
            .into_iter()
            .map(|e| e.id)
            .collect()
    };
    let tl_ids = |scope: Option<&[String]>| -> Vec<String> {
        db.list_task_lists(scope).unwrap().into_iter().map(|t| t.id).collect()
    };

    assert_eq!(cal_ids(Some(&a1)), vec!["c1"]);
    assert_eq!(cal_ids(Some(&a2)), vec!["c2"]);
    assert_eq!(cal_ids(None), vec!["c1", "c2"]);
    assert!(cal_ids(Some(&none)).is_empty());
    assert!(cal_ids(Some(&["nope".into()])).is_empty());

    assert_eq!(ev_ids(Some(&a1)), vec!["e1"]);
    assert_eq!(ev_ids(Some(&a2)), vec!["e2"]);
    assert_eq!(ev_ids(None), vec!["e1", "e2"]);
    assert!(ev_ids(Some(&none)).is_empty());
    assert!(ev_ids(Some(&["nope".into()])).is_empty());

    assert_eq!(tl_ids(Some(&a1)), vec!["tl1"]);
    assert_eq!(tl_ids(Some(&a2)), vec!["tl2"]);
    assert_eq!(tl_ids(None), vec!["tl1", "tl2"]);
    assert!(tl_ids(Some(&none)).is_empty());

    // tasks are listed per task list and belong to exactly one account
    assert_eq!(db.list_tasks("tl1").unwrap()[0].account_id, "a1");
    assert_eq!(db.list_tasks("tl2").unwrap()[0].account_id, "a2");
}

#[test]
fn same_external_ids_are_unique_per_account_not_globally() {
    let db = seeded_db();
    db.upsert_account(&account("a2", "two@example.com", false)).unwrap();
    db.upsert_calendar(&calendar("c2", "a2", Some("primary"), "Primary")).unwrap();
    // same external_id in two accounts is allowed
    let mut e2 = event("e2", "a2", "c2", day(9, 0), day(10, 0));
    e2.external_id = Some("ext-e1".into());
    db.upsert_event(&event("e1", "a1", "c1", day(9, 0), day(10, 0))).unwrap();
    db.upsert_event(&e2).unwrap();
    // but the same external_id inside one account/calendar collides
    let mut dup = event("e3", "a1", "c1", day(9, 0), day(10, 0));
    dup.external_id = Some("ext-e1".into());
    assert!(db.upsert_event(&dup).is_err());
}

// ---------- outbox ----------

#[test]
fn outbox_enqueue_pending_order_and_complete() {
    let db = seeded_db();
    let s1 = db
        .enqueue("a1", "calendar", "c1", "create", "k-cal", None, Some("g1"), 0)
        .unwrap();
    let s2 = db
        .enqueue("a1", "event", "e1", "create", "k-e1", Some(r#"{"summary":"One"}"#), Some("g1"), 1)
        .unwrap();
    let s3 = db
        .enqueue("a1", "task", "t1", "update", "k-t1", None, None, 0)
        .unwrap();
    assert!(s1 < s2 && s2 < s3, "seq is monotonically increasing");

    let pending = db.pending_ops("a1").unwrap();
    assert_eq!(pending.len(), 3);
    // pending_ops is ordered by seq and carries (seq, entity, entity_id, action, payload, tx_group, step_index)
    assert_eq!(
        pending[0],
        (s1, "calendar".to_string(), "c1".to_string(), "create".to_string(), None, Some("g1".to_string()), 0)
    );
    assert_eq!(
        pending[1],
        (
            s2,
            "event".to_string(),
            "e1".to_string(),
            "create".to_string(),
            Some(r#"{"summary":"One"}"#.to_string()),
            Some("g1".to_string()),
            1
        )
    );
    assert_eq!(
        pending[2],
        (s3, "task".to_string(), "t1".to_string(), "update".to_string(), None, None, 0)
    );

    // separate account is isolated
    db.upsert_account(&account("a2", "two@example.com", false)).unwrap();
    assert!(db.pending_ops("a2").unwrap().is_empty());

    // complete_op removes the row entirely
    db.complete_op(s2).unwrap();
    let remaining: Vec<i64> = db.pending_ops("a1").unwrap().into_iter().map(|p| p.0).collect();
    assert_eq!(remaining, vec![s1, s3]);
    let count: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM sync_queue WHERE seq=?1", rusqlite::params![s2], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
    assert!(!db.has_pending_op("a1", "event", "e1").unwrap());
    // completing a missing seq is a no-op, not an error
    db.complete_op(s2).unwrap();
}

#[test]
fn outbox_state_transitions_and_has_pending_op() {
    let db = seeded_db();
    let seq = db
        .enqueue("a1", "event", "e1", "update", "k1", Some("{}"), None, 0)
        .unwrap();
    assert!(db.has_pending_op("a1", "event", "e1").unwrap());
    assert!(!db.has_pending_op("a1", "event", "other").unwrap());
    assert!(!db.has_pending_op("a2", "event", "e1").unwrap());

    // in_flight: not returned by pending_ops (which selects pending+failed)
    db.mark_op(seq, "in_flight", None).unwrap();
    assert!(db.pending_ops("a1").unwrap().is_empty());
    // ... but has_pending_op counts anything not blocked (queued ops = not blocked)
    assert!(db.has_pending_op("a1", "event", "e1").unwrap());

    // failed: back in pending_ops and retry_count bumped once
    db.mark_op(seq, "failed", Some("boom")).unwrap();
    assert_eq!(db.pending_ops("a1").unwrap().len(), 1);
    let (rc, ra, err) = db.op_retry_state(seq).unwrap().unwrap();
    assert_eq!(rc, 1);
    assert_eq!(ra, None);
    assert_eq!(err.as_deref(), Some("boom"));

    // failed again bumps retry_count again
    db.mark_op(seq, "failed", Some("boom 2")).unwrap();
    assert_eq!(db.op_retry_state(seq).unwrap().unwrap().0, 2);
    // non-failed transitions do not bump retry_count
    db.mark_op(seq, "pending", None).unwrap();
    assert_eq!(db.op_retry_state(seq).unwrap().unwrap().0, 2);

    // blocked: excluded from both pending_ops and has_pending_op
    db.mark_op(seq, "blocked", Some("auth")).unwrap();
    assert!(db.pending_ops("a1").unwrap().is_empty());
    assert!(!db.has_pending_op("a1", "event", "e1").unwrap());

    // invalid state is rejected by the CHECK constraint
    assert!(db.mark_op(seq, "bogus", None).is_err());
}

#[test]
fn outbox_retry_backoff_fields_persist() {
    let db = seeded_db();
    let seq = db
        .enqueue("a1", "event", "e1", "insert", "k1", None, None, 0)
        .unwrap();

    // first failure: retry_after recorded in the future
    let until1 = Utc::now() + Duration::seconds(10);
    assert_eq!(db.record_retry(seq, until1, Some("500")).unwrap(), 1);
    let (rc, ra, err) = db.op_retry_state(seq).unwrap().unwrap();
    assert_eq!(rc, 1);
    // timestamps are stored at second precision
    assert_eq!(ra.unwrap().timestamp(), until1.timestamp());
    assert_eq!(err.as_deref(), Some("500"));

    // second failure: retry_count increments and retry_after is overwritten
    let until2 = Utc::now() + Duration::seconds(30);
    assert_eq!(db.record_retry(seq, until2, Some("503")).unwrap(), 2);
    let (rc, ra, err) = db.op_retry_state(seq).unwrap().unwrap();
    assert_eq!(rc, 2);
    assert_eq!(ra.unwrap().timestamp(), until2.timestamp());
    assert_eq!(err.as_deref(), Some("503"));

    // a failed op is gated by its backoff: while `retry_after` is in the
    // future it is not offered again, and it comes back once the time passes
    // (spec §5.6 ladder — otherwise the delay would never be enforced).
    assert!(db.pending_ops("a1").unwrap().is_empty());
    db.conn()
        .execute(
            "UPDATE sync_queue SET retry_after=?2 WHERE seq=?1",
            rusqlite::params![seq, (Utc::now() - Duration::seconds(1)).to_rfc3339()],
        )
        .unwrap();
    let pending = db.pending_ops("a1").unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].0, seq);

    // state survives via raw SQL as well (persisted columns, not just API view)
    let (state, rc_col, ra_col, err_col): (String, i64, Option<String>, Option<String>) = db
        .conn()
        .query_row(
            "SELECT state, retry_count, retry_after, error FROM sync_queue WHERE seq=?1",
            rusqlite::params![seq],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(state, "failed");
    assert_eq!(rc_col, 2);
    assert!(ra_col.is_some());
    assert_eq!(err_col.as_deref(), Some("503"));

    // unknown seq -> None
    assert!(db.op_retry_state(seq + 999).unwrap().is_none());
}

#[test]
fn outbox_groups_block_atomically_and_complete_together() {
    let db = seeded_db();
    let s1 = db.enqueue("a1", "event", "e1", "create", "k1", None, Some("g1"), 0).unwrap();
    let s2 = db.enqueue("a1", "event", "e2", "create", "k2", None, Some("g1"), 1).unwrap();
    let s3 = db.enqueue("a1", "event", "e3", "create", "k3", None, Some("g2"), 0).unwrap();

    // fail_group blocks the whole group, leaves other groups untouched
    let blocked = db.fail_group("g1", "atomic failure").unwrap();
    assert_eq!(blocked, 2);
    let pending: Vec<i64> = db.pending_ops("a1").unwrap().into_iter().map(|p| p.0).collect();
    assert_eq!(pending, vec![s3]);
    assert!(!db.has_pending_op("a1", "event", "e1").unwrap());
    assert!(!db.has_pending_op("a1", "event", "e2").unwrap());
    assert!(db.has_pending_op("a1", "event", "e3").unwrap());

    // rows remain in the queue in the blocked state with the error
    let (state, err): (String, Option<String>) = db
        .conn()
        .query_row("SELECT state, error FROM sync_queue WHERE seq=?1", rusqlite::params![s1], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!(state, "blocked");
    assert_eq!(err.as_deref(), Some("atomic failure"));

    // complete_group deletes pending/in_flight/failed rows only (not blocked)
    let deleted_g1 = db.complete_group("g1").unwrap();
    assert_eq!(deleted_g1, 0);
    let deleted_g2 = db.complete_group("g2").unwrap();
    assert_eq!(deleted_g2, 1);
    assert!(db.pending_ops("a1").unwrap().is_empty());
    let _ = s2;
}

// ---------- conflicts ----------

fn conflict(id: &str, account_id: &str, created_at: DateTime<Utc>, ttl_days: i64) -> ConflictRecord {
    ConflictRecord {
        id: id.into(),
        account_id: account_id.into(),
        entity: format!("event:{id}"),
        reason: "both changed since last sync".into(),
        local_json: r#"{"summary":"local"}"#.into(),
        remote_json: r#"{"summary":"remote"}"#.into(),
        created_at,
        expires_at: created_at + Duration::days(ttl_days),
    }
}

#[test]
fn conflicts_put_list_scope_update_and_purge_after_30_days() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account("a1", "one@example.com", true)).unwrap();
    db.upsert_account(&account("a2", "two@example.com", false)).unwrap();

    let now = day(12, 0);
    let c1 = conflict("c1", "a1", now - Duration::days(1), 30);
    let c2 = conflict("c2", "a1", now - Duration::days(31), 30); // already expired
    let c3 = conflict("c3", "a2", now - Duration::days(29), 30); // expires in 1 day
    let c4 = conflict("c4", "a2", now - Duration::days(30), 30); // expires exactly now
    for c in [&c1, &c2, &c3, &c4] {
        db.put_conflict(c).unwrap();
    }

    assert_eq!(db.list_conflicts(Some("a1")).unwrap().len(), 2);
    assert_eq!(db.list_conflicts(Some("a2")).unwrap().len(), 2);
    assert_eq!(db.list_conflicts(None).unwrap().len(), 4);
    assert!(db.list_conflicts(Some("missing")).unwrap().is_empty());

    // put_conflict with existing id updates in place (no duplicate)
    let mut c1_upd = c1.clone();
    c1_upd.reason = "updated reason".into();
    c1_upd.local_json = r#"{"summary":"local v2"}"#.into();
    db.put_conflict(&c1_upd).unwrap();
    let listed = db.list_conflicts(Some("a1")).unwrap();
    assert_eq!(listed.len(), 2);
    let stored = listed.iter().find(|c| c.id == "c1").unwrap();
    assert_eq!(stored.reason, "updated reason");
    assert_eq!(stored.local_json, r#"{"summary":"local v2"}"#);

    // purge at `now`: c2 (past expiry) and c4 (expires_at == now, inclusive boundary)
    let pruned = db.prune_conflicts(now).unwrap();
    assert_eq!(pruned, 2);
    assert_eq!(db.list_conflicts(None).unwrap().len(), 2);
    let ids: Vec<String> = db.list_conflicts(None).unwrap().into_iter().map(|c| c.id).collect();
    assert!(ids.contains(&"c1".to_string()));
    assert!(ids.contains(&"c3".to_string()));

    // pruning again is a no-op; pruning 1 day later removes c3
    assert_eq!(db.prune_conflicts(now).unwrap(), 0);
    assert_eq!(db.prune_conflicts(now + Duration::days(1)).unwrap(), 1);
    let remaining: Vec<String> = db.list_conflicts(None).unwrap().into_iter().map(|c| c.id).collect();
    assert_eq!(remaining, vec!["c1".to_string()]);

    // explicit delete_conflict removes one row
    assert_eq!(db.delete_conflict("c1").unwrap(), 1);
    assert_eq!(db.delete_conflict("c1").unwrap(), 0);
    assert!(db.list_conflicts(None).unwrap().is_empty());
}

// ---------- settings ----------

#[test]
fn settings_set_get_overwrite_and_missing() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.setting("ui_locale").unwrap(), None);
    db.set_setting("ui_locale", "uk").unwrap();
    assert_eq!(db.setting("ui_locale").unwrap().as_deref(), Some("uk"));
    // overwrite in place (no duplicate rows)
    db.set_setting("ui_locale", "de").unwrap();
    assert_eq!(db.setting("ui_locale").unwrap().as_deref(), Some("de"));
    let n: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM settings WHERE key='ui_locale'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 1);
    // empty string is a value, not None
    db.set_setting("last_sync:a1", "").unwrap();
    assert_eq!(db.setting("last_sync:a1").unwrap().as_deref(), Some(""));
    // other keys untouched
    assert_eq!(db.setting("missing").unwrap(), None);
    assert_eq!(db.setting("_schema_version").unwrap().as_deref(), Some(CURRENT_SCHEMA_VERSION.to_string().as_str()));
}

// ---------- backup ----------

#[test]
fn backup_to_of_in_memory_store_is_valid_json_snapshot() {
    let db = seeded_db();
    db.upsert_event(&event("e1", "a1", "c1", day(9, 0), day(10, 0))).unwrap();
    db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
    db.upsert_task(&task("t1", "a1", "tl1", "Ship it")).unwrap();
    db.put_conflict(&conflict("k1", "a1", day(8, 0), 30)).unwrap();

    let dst = std::env::temp_dir().join(format!("gcal-db-contract-backup-{}.json", std::process::id()));
    let dst_str = dst.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&dst);
    let sum = db.backup_to(&dst_str).unwrap();
    // 0.5.3: every real table, versioned, with per-table row counts
    assert_eq!(sum.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(sum.tables.len(), BACKUP_TABLES.len());

    let raw = std::fs::read_to_string(&dst).unwrap();
    let v: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(v["version"], CURRENT_SCHEMA_VERSION);
    assert_eq!(v["tables"]["accounts"].as_array().unwrap().len(), 1);
    assert_eq!(v["tables"]["calendars"].as_array().unwrap().len(), 1);
    assert_eq!(v["tables"]["events"].as_array().unwrap().len(), 1);
    assert_eq!(v["tables"]["events"][0]["id"], "e1");
    assert_eq!(v["tables"]["task_lists"].as_array().unwrap().len(), 1);
    assert_eq!(v["tables"]["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(v["tables"]["tasks"][0]["title"], "Ship it");
    assert_eq!(v["tables"]["sync_conflicts"].as_array().unwrap().len(), 1);
    // FTS virtual tables are derived — never in the file
    assert!(v["tables"].get("events_fts").is_none());
    let _ = std::fs::remove_file(&dst);
}

#[test]
fn backup_covers_saved_searches_event_templates_and_reminder_notifications() {
    let db = seeded_db();
    db.add_saved_search("standup", "standup", "{}").unwrap();
    let template = gcalendar_core::templates::EventTemplate {
        id: String::new(),
        name: "standup-template".into(),
        title: "Daily standup".into(),
        description: String::new(),
        location: String::new(),
        duration_minutes: 15,
        color_id: None,
        calendar_id: None,
        recurrence: None,
        reminders_json: None,
    };
    db.add_event_template(&template).unwrap();
    db.mark_notification_shown("rk1", day(9, 0)).unwrap();

    let dst =
        std::env::temp_dir().join(format!("gcal-db-contract-backup-tables-{}.json", std::process::id()));
    let dst_str = dst.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&dst);
    let sum = db.backup_to(&dst_str).unwrap();
    assert_eq!(sum.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(sum.tables.len(), BACKUP_TABLES.len());
    assert_eq!(sum.tables["saved_searches"], 1);
    assert_eq!(sum.tables["event_templates"], 1);
    assert_eq!(sum.tables["reminder_notifications"], 1);
    assert_eq!(sum.tables["settings"], 1);

    let mut copy = Db::open_in_memory().unwrap();
    let rs = copy.restore_from(&dst_str).unwrap();
    assert_eq!(rs.skipped_unknown_tables, 0);
    assert_eq!(rs.tables["saved_searches"], 1);
    assert_eq!(rs.tables["event_templates"], 1);
    assert_eq!(rs.tables["reminder_notifications"], 1);
    assert_eq!(copy.list_saved_searches().unwrap().len(), 1);
    assert_eq!(copy.list_event_templates().unwrap()[0].name, "standup-template");
    assert_eq!(copy.reminder_notification_state().unwrap().len(), 1);
    let _ = std::fs::remove_file(&dst);
}

#[test]
fn backup_to_of_file_store_restores_into_a_fresh_store() {
    let dir = std::env::temp_dir().join(format!("gcal-db-contract-backup-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("store.sqlite");
    let dst = dir.join("backup.json");
    let src_str = src.to_string_lossy().to_string();
    let dst_str = dst.to_string_lossy().to_string();

    {
        let db = Db::open(&src_str).unwrap();
        assert_eq!(db.path(), Some(src_str.as_str()));
        db.upsert_account(&account("a1", "one@example.com", true)).unwrap();
        db.upsert_calendar(&calendar("c1", "a1", Some("primary"), "Primary")).unwrap();
        let mut e = event("e1", "a1", "c1", day(9, 0), day(10, 0));
        e.summary = "Backed up meeting".into();
        db.upsert_event(&e).unwrap();
        db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
        db.upsert_task(&task("t1", "a1", "tl1", "Ship it")).unwrap();
        db.enqueue("a1", "event", "e1", "create", "k1", Some("{}"), None, 0).unwrap();
        db.set_setting("ui_locale", "de").unwrap();

        // backup while the WAL may still hold rows (no explicit checkpoint)
        db.backup_to(&dst_str).unwrap();
        assert!(dst.exists());

        // second backup over the same destination succeeds (stale file replaced)
        db.backup_to(&dst_str).unwrap();

        // live store keeps working / is not the destination
        assert!(db.backup_to(&src_str).is_err());
        assert_eq!(db.list_accounts().unwrap().len(), 1);
    }

    // 0.5.3: the backup is a versioned JSON snapshot — restoring it into a
    // fresh in-memory store reproduces every row (including FTS coverage).
    let mut fresh = Db::open_in_memory().unwrap();
    let rs = fresh.restore_from(&dst_str).unwrap();
    assert_eq!(rs.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(rs.skipped_unknown_tables, 0);
    assert_eq!(rs.tables["events"], 1);
    assert_eq!(fresh.list_accounts().unwrap().len(), 1);
    assert_eq!(fresh.list_accounts().unwrap()[0].id, "a1");
    assert_eq!(fresh.list_calendars(None).unwrap().len(), 1);
    let evs = fresh.list_events(None, day(0, 0), day(23, 59)).unwrap();
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].summary, "Backed up meeting");
    assert_eq!(fresh.list_tasks("tl1").unwrap().len(), 1);
    assert_eq!(fresh.pending_ops("a1").unwrap().len(), 1);
    assert_eq!(fresh.setting("ui_locale").unwrap().as_deref(), Some("de"));
    // FTS rebuilt from the restored rows
    assert_eq!(fresh.search_events("Backed", 10).unwrap().len(), 1);

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- FTS5 trigger sync ----------

fn fts_event_ids(db: &Db, query: &str) -> Vec<String> {
    let mut st = db
        .conn()
        .prepare("SELECT id FROM events_fts WHERE events_fts MATCH ?1 ORDER BY id")
        .unwrap();
    let rows = st.query_map(rusqlite::params![query], |r| r.get::<_, String>(0)).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn fts_task_ids(db: &Db, query: &str) -> Vec<String> {
    let mut st = db
        .conn()
        .prepare("SELECT id FROM tasks_fts WHERE tasks_fts MATCH ?1 ORDER BY id")
        .unwrap();
    let rows = st.query_map(rusqlite::params![query], |r| r.get::<_, String>(0)).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

#[test]
fn events_fts_tracks_insert_update_delete_via_triggers() {
    let db = seeded_db();
    let mut e = event("e1", "a1", "c1", day(9, 0), day(10, 0));
    e.summary = "Quarterly planning".into();
    e.description = Some("budget review".into());
    e.location = Some("Kyiv office".into());
    db.upsert_event(&e).unwrap();

    // trigger indexed the row on INSERT
    assert_eq!(fts_event_ids(&db, "planning"), vec!["e1"]);
    assert_eq!(fts_event_ids(&db, "budget"), vec!["e1"]);
    assert_eq!(fts_event_ids(&db, "office"), vec!["e1"]);
    assert_eq!(db.search_events("planning", 10).unwrap().len(), 1);
    assert_eq!(db.search_events("budget", 10).unwrap()[0].id, "e1");

    // UPDATE: old tokens removed, new tokens indexed
    e.summary = "Retrospective".into();
    e.description = Some("action items".into());
    e.location = None;
    db.upsert_event(&e).unwrap();
    assert!(fts_event_ids(&db, "planning").is_empty());
    assert!(fts_event_ids(&db, "budget").is_empty());
    assert!(fts_event_ids(&db, "office").is_empty());
    assert_eq!(fts_event_ids(&db, "retrospective"), vec!["e1"]);
    assert_eq!(fts_event_ids(&db, "action"), vec!["e1"]);
    assert!(db.search_events("planning", 10).unwrap().is_empty());
    assert_eq!(db.search_events("retrospective", 10).unwrap().len(), 1);

    // a second event indexes independently
    let mut e2 = e.clone();
    e2.id = "e2".into();
    e2.external_id = Some("ext-e2".into());
    e2.summary = "Retrospective follow-up".into();
    db.upsert_event(&e2).unwrap();
    assert_eq!(fts_event_ids(&db, "retrospective"), vec!["e1", "e2"]);

    // soft delete only hides from search_events (FTS row stays; query filters deleted_at)
    let mut soft = e.clone();
    soft.deleted_at = Some(day(12, 0));
    db.upsert_event(&soft).unwrap();
    let found: Vec<String> = db.search_events("retrospective", 10).unwrap().into_iter().map(|x| x.id).collect();
    assert_eq!(found, vec!["e2"]);

    // hard DELETE fires events_ad and removes the FTS entry
    db.conn().execute("DELETE FROM events WHERE id='e1'", []).unwrap();
    assert_eq!(fts_event_ids(&db, "retrospective"), vec!["e2"]);
    db.conn().execute("DELETE FROM events WHERE id='e2'", []).unwrap();
    assert!(fts_event_ids(&db, "retrospective").is_empty());
}

#[test]
fn tasks_fts_tracks_insert_update_delete_via_triggers() {
    let db = seeded_db();
    db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
    let mut t = task("t1", "a1", "tl1", "Write release notes");
    t.notes = Some("include upgrade checklist".into());
    db.upsert_task(&t).unwrap();

    assert_eq!(fts_task_ids(&db, "release"), vec!["t1"]);
    assert_eq!(fts_task_ids(&db, "checklist"), vec!["t1"]);
    assert_eq!(db.search_tasks("checklist", 10).unwrap().len(), 1);
    assert_eq!(db.search_tasks("checklist", 10).unwrap()[0].id, "t1");

    // UPDATE replaces indexed tokens
    t.title = "Archive old releases".into();
    t.notes = Some("done".into());
    db.upsert_task(&t).unwrap();
    assert!(fts_task_ids(&db, "checklist").is_empty());
    assert_eq!(fts_task_ids(&db, "archive"), vec!["t1"]);
    assert!(db.search_tasks("checklist", 10).unwrap().is_empty());
    assert_eq!(db.search_tasks("archive", 10).unwrap().len(), 1);

    // soft delete is filtered out of search_tasks
    let mut soft = t.clone();
    soft.deleted_at = Some(day(12, 0));
    db.upsert_task(&soft).unwrap();
    assert!(db.search_tasks("archive", 10).unwrap().is_empty());
    // soft delete also leaves FTS in sync (row still there, filtered on read)
    assert_eq!(fts_task_ids(&db, "archive"), vec!["t1"]);
    db.upsert_task(&t).unwrap(); // un-delete

    // hard DELETE fires tasks_ad
    db.conn().execute("DELETE FROM tasks WHERE id='t1'", []).unwrap();
    assert!(fts_task_ids(&db, "archive").is_empty());
    assert_eq!(db.search_tasks("archive", 10).unwrap().len(), 0);
}

// ---------- remove_account cascade ----------

#[test]
fn remove_account_cascades_children_reminders_and_fts() {
    let db = seeded_db();
    db.upsert_event(&event("e1", "a1", "c1", day(9, 0), day(10, 0))).unwrap();
    db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
    db.upsert_task(&task("t1", "a1", "tl1", "Task one")).unwrap();
    db.enqueue("a1", "event", "e1", "create", "k1", None, None, 0).unwrap();
    db.put_conflict(&conflict("k1", "a1", day(8, 0), 30)).unwrap();
    let key = gcalendar_core::policy::reminder_key("a1", "c1", "e1", day(9, 0), 0);
    db.mark_reminder_fired(&key).unwrap();
    db.set_snooze(&key, day(10, 0)).unwrap();

    // another account's data is untouched
    db.upsert_account(&account("a2", "two@example.com", false)).unwrap();
    db.upsert_calendar(&calendar("c2", "a2", Some("primary"), "Primary")).unwrap();
    db.upsert_event(&event("e2", "a2", "c2", day(9, 0), day(10, 0))).unwrap();
    let key2 = gcalendar_core::policy::reminder_key("a2", "c2", "e2", day(9, 0), 0);
    db.mark_reminder_fired(&key2).unwrap();

    db.remove_account("a1").unwrap();

    let ids: Vec<String> = db.list_accounts().unwrap().into_iter().map(|a| a.id).collect();
    assert_eq!(ids, vec!["a2"]);
    assert!(db.list_calendars(Some(&["a1".into()])).unwrap().is_empty());
    assert!(db.list_events(Some(&["a1".into()]), day(0, 0), day(23, 59)).unwrap().is_empty());
    assert!(db.list_task_lists(Some(&["a1".into()])).unwrap().is_empty());
    assert!(db.list_tasks("tl1").unwrap().is_empty());
    assert!(db.pending_ops("a1").unwrap().is_empty());
    assert!(db.list_conflicts(Some("a1")).unwrap().is_empty());
    assert!(!db.is_reminder_fired(&key).unwrap());
    assert_eq!(db.snooze_until(&key).unwrap(), None);
    assert!(fts_event_ids(&db, "Summary").is_empty() || fts_event_ids(&db, "Summary") == vec!["e2"]);
    assert!(db.search_events("Summary e1", 10).unwrap().is_empty());
    assert!(db.search_tasks("Task one", 10).unwrap().is_empty());

    // a2 intact
    assert_eq!(db.list_events(Some(&["a2".into()]), day(0, 0), day(23, 59)).unwrap().len(), 1);
    assert!(db.is_reminder_fired(&key2).unwrap());
    assert_eq!(db.search_events("Summary e2", 10).unwrap().len(), 1);
}

// ---------- snooze helpers ----------

#[test]
fn snooze_set_clear_and_overwrite() {
    let db = seeded_db();
    let key = gcalendar_core::policy::reminder_key("a1", "c1", "e1", day(9, 0), 0);
    assert_eq!(db.snooze_until(&key).unwrap(), None);
    db.set_snooze(&key, day(10, 0)).unwrap();
    assert_eq!(db.snooze_until(&key).unwrap(), Some(day(10, 0)));
    db.set_snooze(&key, day(11, 30)).unwrap();
    assert_eq!(db.snooze_until(&key).unwrap(), Some(day(11, 30)));
    db.clear_snooze(&key).unwrap();
    assert_eq!(db.snooze_until(&key).unwrap(), None);
    db.clear_snooze(&key).unwrap(); // idempotent
}
