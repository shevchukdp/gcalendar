use std::collections::HashMap;

use chrono::{TimeZone, Utc};
use gcalendar_lib::db::migrations::CURRENT_SCHEMA_VERSION;
use gcalendar_lib::db::{sanitize_fts_query, Db, NewSyncQueueOp, SyncQueueAction, SyncQueueEntity};
use gcalendar_lib::google::auth::{
    ensure_valid_access_token, generate_pkce_pair, load_client_credentials, load_oauth_status,
    resolve_client_credentials, save_client_credentials, save_oauth_tokens, AuthTokenOutcome,
    CredentialStore, GoogleClientCredentials, MemoryCredentialStore, StoredOAuthTokens,
    KEY_CLIENT_CREDS, LEGACY_CLIENT_CREDS_KEY,
};
use gcalendar_lib::google::calendar_api::{
    event_to_google_json, event_to_google_patch_json, parse_google_event_json, ApiError,
    CalendarApiClient,
};
use gcalendar_lib::google::migrate::{
    discard_local_data, handle_post_signin_demo_and_migration, migrate_local_to_google,
};
use gcalendar_lib::google::sync_worker::{
    apply_pulled_event_with_lww_check, apply_pulled_events_with_lww_check,
    apply_pulled_task_with_lww_check, apply_pulled_tasks_with_lww_check, dismiss_conflict,
    load_busy_ranges, restore_conflict, upsert_remote_calendars_preserving_prefs, SyncEndpoints,
    SyncEngine, PULL_CONCURRENCY,
};
use gcalendar_lib::ics::{export_ics_range, import_ics_content_to_db, import_ics_file_to_db};
use gcalendar_lib::models::{
    normalize_transparency, normalize_visibility, resolve_calendar_color, AccessRole, AccountDto,
    AccountRecord, AccountStatus, AppErrorCode, Attendee, AttendeeInput, CalendarRecord,
    ConflictEntityType, EditScope, EntityRemappedPayload, EventRecord, EventStatus, EventTemplateDto,
    Language, MeetingProvider, OAuthConnectionState, Provenance, ReminderMethod, ReminderRule,
    RsvpStatus, SendUpdates, SyncIssueScope, TaskListRecord, TaskRecord, TaskStatus,
    UpdateEventInput, UpdateTaskInput, GOOGLE_CALENDAR_COLORS,
};
use gcalendar_lib::recurrence::{
    build_event_instance, expand_events, extract_meeting_url, infer_platform_label,
    is_trigger_due_at_epoch, plan_event_delete, plan_event_rsvp, plan_event_update,
    resolve_effective_reminders, resolve_popup_triggers, validate_reminders,
};

fn sample_calendar(id: &str, summary: &str, default_reminders: Vec<ReminderRule>, all_day: Vec<ReminderRule>) -> CalendarRecord {
    CalendarRecord {
        id: id.to_string(),
        summary: summary.to_string(),
        description: String::new(),
        time_zone: "Asia/Jakarta".to_string(),
        color_id: Some("9".to_string()),
        background_color: "#3F51B5".to_string(),
        foreground_color: "#FFFFFF".to_string(),
        access_role: AccessRole::Owner,
        is_primary: id == "cal_primary",
        is_selected: true,
        default_reminders,
        all_day_default_reminders: all_day,
        provenance: Provenance::Local,
        has_sync_token: false,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        sync_token: None,
        etag: None,
        deleted_at: None,
    }
}

fn sample_event(id: &str, calendar_id: &str, summary: &str, start_at: &str, end_at: &str) -> EventRecord {
    EventRecord {
        id: id.to_string(),
        calendar_id: calendar_id.to_string(),
        ical_uid: None,
        summary: summary.to_string(),
        description: "Meeting link https://meet.google.com/abc-defg-hij".to_string(),
        location: "Ruang Rapat 3".to_string(),
        start_at: start_at.to_string(),
        end_at: end_at.to_string(),
        start_tz: "Asia/Jakarta".to_string(),
        end_tz: "Asia/Jakarta".to_string(),
        is_all_day: false,
        color_id: None,
        status: EventStatus::Confirmed,
        visibility: "default".to_string(),
        transparency: "opaque".to_string(),
        rrule: None,
        exdate: vec![],
        rdate: vec![],
        recurring_event_id: None,
        original_start_time: None,
        use_default_reminders: true,
        reminders_overrides: vec![],
        organizer_email: Some("me@example.com".to_string()),
        organizer_display_name: Some("Me".to_string()),
        is_organizer: true,
        guests_can_modify: false,
        self_rsvp: RsvpStatus::Accepted,
        attendees: vec![],
        conference_url: None,
        conference_data_json: None,
        pending_meet: false,
        pending_send_updates: None,
        provenance: Provenance::Local,
        etag: None,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        deleted_at: None,
    }
}

#[test]
fn db_migrations_create_all_tables_and_fts5() {
    let db = Db::open_in_memory().expect("open in-memory db");
    let conn = db.conn.lock().unwrap();

    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);

    let tables: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type IN ('table','view') ORDER BY name")
            .unwrap();
        stmt.query_map([], |row| row.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    };

    for expected in [
        "accounts",
        "calendars",
        "event_templates",
        "events",
        "events_fts",
        "fired_reminders",
        "saved_searches",
        "settings",
        "snoozed_reminders",
        "sync_conflicts",
        "sync_issues",
        "sync_log_lines",
        "sync_queue",
        "task_lists",
        "tasks",
        "tasks_fts",
    ] {
        assert!(tables.contains(&expected.to_string()), "missing table {expected}");
    }

    for table in [
        "calendars",
        "events",
        "task_lists",
        "tasks",
        "sync_queue",
        "sync_conflicts",
        "fired_reminders",
        "sync_issues",
    ] {
        let mut stmt = conn
            .prepare(&format!("PRAGMA table_info({table})"))
            .unwrap();
        let cols: Vec<String> = stmt
            .query_map([], |row| row.get::<_, String>(1))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(cols.contains(&"account_id".to_string()), "{table} missing account_id");
    }

    let (provider, email, status): (String, String, String) = conn
        .query_row(
            "SELECT provider, account_email, status FROM accounts WHERE id = 'local'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(provider, "local");
    assert_eq!(email, "local");
    assert_eq!(status, "connected");
}

#[test]
fn legacy_v5_schema_migrates_to_v6_accounts_with_provenance_backfill() {
    let dir = std::env::temp_dir().join(format!(
        "gcalendar-migration-v5-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("gcalendar.db");
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();

    {
        let db = Db::open(&file).unwrap();
        let mut g_cal = sample_calendar("gcal", "Google Cal", vec![], vec![]);
        g_cal.provenance = Provenance::Google;
        let mut l_cal = sample_calendar("localcal", "Demo Cal", vec![], vec![]);
        l_cal.provenance = Provenance::Demo;
        db.upsert_calendar(&g_cal).unwrap();
        db.upsert_calendar(&l_cal).unwrap();
        let mut g_ev = sample_event(
            "gev",
            "gcal",
            "Google Meeting",
            "2026-12-30T09:00:00Z",
            "2026-12-30T10:00:00Z",
        );
        g_ev.provenance = Provenance::Google;
        let mut l_ev = sample_event(
            "lev",
            "localcal",
            "Local Meeting",
            "2026-12-30T11:00:00Z",
            "2026-12-30T12:00:00Z",
        );
        l_ev.provenance = Provenance::Demo;
        db.upsert_event(&g_ev).unwrap();
        db.upsert_event(&l_ev).unwrap();
        db.upsert_task_list(&TaskListRecord {
            id: "gtl".into(),
            title: "Google Tasks".into(),
            is_default: true,
            provenance: Provenance::Google,
            updated_at: "2026-12-30T10:00:00Z".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.upsert_task_list(&TaskListRecord {
            id: "ltl".into(),
            title: "Local Tasks".into(),
            is_default: false,
            provenance: Provenance::Demo,
            updated_at: "2026-12-30T10:00:00Z".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.upsert_task(&TaskRecord {
            id: "gt".into(),
            task_list_id: "gtl".into(),
            title: "Google Task".into(),
            notes: String::new(),
            due_date: None,
            status: TaskStatus::NeedsAction,
            completed_at: None,
            position: "0001".into(),
            parent_task_id: None,
            provenance: Provenance::Google,
            updated_at: "2026-12-30T10:00:00Z".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.upsert_task(&TaskRecord {
            id: "lt".into(),
            task_list_id: "ltl".into(),
            title: "Local Task".into(),
            notes: String::new(),
            due_date: None,
            status: TaskStatus::NeedsAction,
            completed_at: None,
            position: "0002".into(),
            parent_task_id: None,
            provenance: Provenance::Demo,
            updated_at: "2026-12-30T10:00:00Z".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        for (grp, entity_type, entity_id) in [
            ("grp-g-cal", SyncQueueEntity::Calendar, "gcal"),
            ("grp-g-ev", SyncQueueEntity::Event, "gev"),
            ("grp-l-cal", SyncQueueEntity::Calendar, "localcal"),
            ("grp-l-ev", SyncQueueEntity::Event, "lev"),
        ] {
            db.enqueue_sync_ops(&[NewSyncQueueOp {
                txn_group_id: grp.into(),
                step_index: 0,
                entity_type,
                entity_id: entity_id.into(),
                action: SyncQueueAction::Create,
                payload_json: "{}".into(),
            }])
            .unwrap();
        }
        db.insert_conflict(
            ConflictEntityType::Event,
            "gev",
            "google conflict",
            "{}",
            "{}",
            "diverged",
            now,
        )
        .unwrap();
        db.insert_conflict(
            ConflictEntityType::Event,
            "lev",
            "local conflict",
            "{}",
            "{}",
            "diverged",
            now,
        )
        .unwrap();
        db.record_sync_issue(SyncIssueScope::Calendar, "gcal", "google issue", now)
            .unwrap();
        db.record_sync_issue(SyncIssueScope::Calendar, "localcal", "local issue", now)
            .unwrap();
        db.record_sync_issue(SyncIssueScope::Tasks, "tasks", "tasks issue", now)
            .unwrap();
        db.mark_reminder_fired("gev", "2026-12-30T09:00:00Z", 10, "2026-12-30T08:50:00Z")
            .unwrap();
        db.mark_reminder_fired("lev", "2026-12-30T11:00:00Z", 10, "2026-12-30T10:50:00Z")
            .unwrap();
        db.insert_snoozed_reminder(
            "gev",
            "2026-12-30T09:00:00Z",
            "2026-12-30T09:10:00Z",
        )
        .unwrap();

        {
            let conn = db.conn.lock().unwrap();
            conn.execute_batch("DROP TABLE accounts;").unwrap();
            for table in [
                "calendars",
                "events",
                "task_lists",
                "tasks",
                "sync_queue",
                "sync_conflicts",
                "fired_reminders",
                "sync_issues",
            ] {
                conn.execute(&format!("ALTER TABLE {table} DROP COLUMN account_id"), [])
                    .unwrap();
            }
            conn.execute_batch("PRAGMA user_version = 5;").unwrap();
        }
    }

    let db = Db::open(&file).unwrap();
    let version: i32 = db
        .conn
        .lock()
        .unwrap()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);

    let accounts = db.list_accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    let google = accounts.iter().find(|a| a.id == "google-1").expect("google account");
    assert_eq!(google.provider, "google");
    assert_eq!(google.account_email, "google");
    assert!(google.is_primary);
    assert_eq!(google.status, AccountStatus::Connected);
    let local = accounts.iter().find(|a| a.id == "local").expect("local account");
    assert_eq!(local.provider, "local");
    assert_eq!(local.account_email, "local");
    assert!(!local.is_primary);
    assert_eq!(local.status, AccountStatus::Connected);

    let account_of = |table: &str, key_col: &str, key_val: &str| -> String {
        let conn = db.conn.lock().unwrap();
        conn.query_row(
            &format!("SELECT account_id FROM {table} WHERE {key_col} = ?1"),
            rusqlite::params![key_val],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(account_of("calendars", "id", "gcal"), "google-1");
    assert_eq!(account_of("calendars", "id", "localcal"), "local");
    assert_eq!(account_of("events", "id", "gev"), "google-1");
    assert_eq!(account_of("events", "id", "lev"), "local");
    assert_eq!(account_of("task_lists", "id", "gtl"), "google-1");
    assert_eq!(account_of("task_lists", "id", "ltl"), "local");
    assert_eq!(account_of("tasks", "id", "gt"), "google-1");
    assert_eq!(account_of("tasks", "id", "lt"), "local");
    assert_eq!(account_of("sync_queue", "entity_id", "gcal"), "google-1");
    assert_eq!(account_of("sync_queue", "entity_id", "gev"), "google-1");
    assert_eq!(account_of("sync_queue", "entity_id", "localcal"), "local");
    assert_eq!(account_of("sync_queue", "entity_id", "lev"), "local");
    assert_eq!(account_of("sync_conflicts", "entity_id", "gev"), "google-1");
    assert_eq!(account_of("sync_conflicts", "entity_id", "lev"), "local");
    assert_eq!(account_of("fired_reminders", "event_id", "gev"), "google-1");
    assert_eq!(account_of("fired_reminders", "event_id", "lev"), "local");
    assert_eq!(account_of("sync_issues", "target_id", "gcal"), "google-1");
    assert_eq!(account_of("sync_issues", "target_id", "localcal"), "local");
    assert_eq!(account_of("sync_issues", "target_id", "tasks"), "google-1");

    // Data preserved across the migration.
    assert_eq!(db.list_calendars().unwrap().len(), 2);
    assert_eq!(db.list_task_lists().unwrap().len(), 2);
    assert_eq!(db.list_tasks(None, true).unwrap().len(), 2);
    assert_eq!(db.list_conflicts(false).unwrap().len(), 2);
    assert_eq!(db.list_sync_issues().unwrap().len(), 3);
    assert_eq!(db.list_pending_sync_ops().unwrap().len(), 4);
    assert_eq!(db.get_event("gev").unwrap().unwrap().summary, "Google Meeting");
    assert_eq!(db.get_event("lev").unwrap().unwrap().summary, "Local Meeting");
    assert!(!db.search_fts("Google Meeting", 10).unwrap().events.is_empty());

    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn partial_v6_schema_migration_is_idempotent_and_adds_missing_account_column() {
    let dir = std::env::temp_dir().join(format!(
        "gcalendar-migration-partial-v6-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("gcalendar.db");

    {
        let db = Db::open(&file).unwrap();
        db.upsert_calendar(&sample_calendar("cal1", "Primary", vec![], vec![]))
            .unwrap();
        let conn = db.conn.lock().unwrap();
        conn.execute_batch("DROP TABLE accounts;").unwrap();
        conn.execute("ALTER TABLE sync_issues DROP COLUMN account_id", [])
            .unwrap();
        conn.execute_batch("PRAGMA user_version = 5;").unwrap();
    }

    let db = Db::open(&file).unwrap();
    {
        let conn = db.conn.lock().unwrap();
        let version: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(version, CURRENT_SCHEMA_VERSION);
        for table in [
            "calendars",
            "events",
            "task_lists",
            "tasks",
            "sync_queue",
            "sync_conflicts",
            "fired_reminders",
            "sync_issues",
        ] {
            let mut stmt = conn
                .prepare(&format!("PRAGMA table_info({table})"))
                .unwrap();
            let cols: Vec<String> = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .map(|r| r.unwrap())
                .collect();
            assert!(cols.contains(&"account_id".to_string()), "{table} missing account_id");
        }
    }
    let accounts = db.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].id, "local");
    assert_eq!(db.list_calendars().unwrap().len(), 1);

    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn run_migrations_rejects_future_schema_version() {
    let dir = std::env::temp_dir().join(format!(
        "gcalendar-migration-future-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("gcalendar.db");

    {
        let db = Db::open(&file).unwrap();
        let conn = db.conn.lock().unwrap();
        conn.execute_batch("PRAGMA user_version = 999;").unwrap();
    }

    let err = match Db::open(&file) {
        Ok(_) => panic!("future schema version must be rejected"),
        Err(err) => err,
    };
    assert_eq!(err.code, AppErrorCode::Db);
    assert_eq!(err.message, "unknown schema version 999");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sync_issues_roundtrip_refreshes_seen_and_clears() {
    let db = Db::open_in_memory().unwrap();
    let t0 = Utc.with_ymd_and_hms(2026, 12, 29, 10, 0, 0).unwrap();
    let t1 = Utc.with_ymd_and_hms(2026, 12, 29, 11, 30, 0).unwrap();

    db.record_sync_issue(
        SyncIssueScope::Calendar,
        "c-dead",
        "calendar c-dead: boom",
        t0,
    )
    .unwrap();
    db.record_sync_issue(
        SyncIssueScope::Calendar,
        "c-dead",
        "calendar c-dead: still boom",
        t1,
    )
    .unwrap();
    db.record_sync_issue(SyncIssueScope::Tasks, "tasks", "tasks: down", t1)
        .unwrap();

    let issues = db.list_sync_issues().unwrap();
    assert_eq!(issues.len(), 2);
    let cal = issues
        .iter()
        .find(|i| i.scope == SyncIssueScope::Calendar && i.target_id == "c-dead")
        .unwrap();
    assert_eq!(cal.first_seen, "2026-12-29T10:00:00Z");
    assert_eq!(cal.last_seen, "2026-12-29T11:30:00Z");
    assert_eq!(cal.message, "calendar c-dead: still boom");

    db.clear_sync_issue(SyncIssueScope::Calendar, "c-dead").unwrap();
    assert_eq!(db.list_sync_issues().unwrap().len(), 1);
    db.clear_sync_issue(SyncIssueScope::Tasks, "tasks").unwrap();
    assert!(db.list_sync_issues().unwrap().is_empty());
}

#[test]
fn saved_searches_roundtrip_and_delete_noops_unknown_id() {
    let db = Db::open_in_memory().unwrap();
    assert!(db.list_saved_searches().unwrap().is_empty());
    let id = db
        .add_saved_search(
            "standup",
            "standup",
            r#"{"calendar_ids":["c1"],"from":null,"to":null,"color_ids":[2]}"#,
        )
        .unwrap();
    let rows = db.list_saved_searches().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].name, "standup");
    assert_eq!(rows[0].query, "standup");
    assert_eq!(
        rows[0].filter_json,
        r#"{"calendar_ids":["c1"],"from":null,"to":null,"color_ids":[2]}"#
    );
    assert!(!rows[0].created_at.is_empty());

    db.delete_saved_search(&id).unwrap();
    assert!(db.list_saved_searches().unwrap().is_empty());
    db.delete_saved_search("unknown-id").unwrap();
}

#[test]
fn event_templates_roundtrip_and_undo_reinserts_exact_snapshot() {
    let db = Db::open_in_memory().unwrap();
    assert!(db.list_event_templates().unwrap().is_empty());

    let template = EventTemplateDto {
        id: String::new(),
        name: "standup".into(),
        title: "Daily standup".into(),
        description: "Agenda + blockers".into(),
        location: "Room 4".into(),
        duration_minutes: 45,
        color_id: Some("9".into()),
        calendar_id: Some("cal_1".into()),
        recurrence: Some("RRULE:FREQ=DAILY".into()),
        reminders_json: Some(r#"[{"method":"popup","minutes":10}]"#.into()),
        created_at: String::new(),
    };
    let id = db.add_event_template(&template).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(2));
    let sparse = EventTemplateDto {
        id: String::new(),
        name: "focus".into(),
        title: "Deep focus".into(),
        description: String::new(),
        location: String::new(),
        duration_minutes: 0,
        color_id: None,
        calendar_id: None,
        recurrence: None,
        reminders_json: None,
        created_at: String::new(),
    };
    let sparse_id = db.add_event_template(&sparse).unwrap();

    let rows = db.list_event_templates().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, id);
    assert_eq!(rows[0].name, "standup");
    assert_eq!(rows[0].title, "Daily standup");
    assert_eq!(rows[0].description, "Agenda + blockers");
    assert_eq!(rows[0].location, "Room 4");
    assert_eq!(rows[0].duration_minutes, 45);
    assert_eq!(rows[0].color_id.as_deref(), Some("9"));
    assert_eq!(rows[0].calendar_id.as_deref(), Some("cal_1"));
    assert_eq!(rows[0].recurrence.as_deref(), Some("RRULE:FREQ=DAILY"));
    assert_eq!(
        rows[0].reminders_json.as_deref(),
        Some(r#"[{"method":"popup","minutes":10}]"#)
    );
    assert_eq!(rows[1].id, sparse_id);
    assert!(rows[1].color_id.is_none());
    assert!(rows[1].calendar_id.is_none());
    assert!(rows[1].recurrence.is_none());
    assert!(rows[1].reminders_json.is_none());

    // Undo toast path: delete then upsert restores the identical row/id.
    let captured = rows[0].clone();
    db.delete_event_template(&id).unwrap();
    assert_eq!(db.list_event_templates().unwrap().len(), 1);
    db.delete_event_template("unknown-id").unwrap();
    db.upsert_event_template(&captured).unwrap();
    let again = db
        .list_event_templates()
        .unwrap()
        .into_iter()
        .find(|t| t.id == id)
        .expect("restored template");
    assert_eq!(again.name, captured.name);
    assert_eq!(again.title, captured.title);
    assert_eq!(again.description, captured.description);
    assert_eq!(again.location, captured.location);
    assert_eq!(again.duration_minutes, captured.duration_minutes);
    assert_eq!(again.color_id, captured.color_id);
    assert_eq!(again.calendar_id, captured.calendar_id);
    assert_eq!(again.recurrence, captured.recurrence);
    assert_eq!(again.reminders_json, captured.reminders_json);
    assert_eq!(again.created_at, captured.created_at);

    let blank = EventTemplateDto { id: "  ".into(), ..captured.clone() };
    assert_eq!(
        db.upsert_event_template(&blank).unwrap_err().code,
        AppErrorCode::Validation
    );
}

fn temp_backup_file(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("gcalendar-backup-{tag}-{}.json", std::process::id()))
}

#[test]
fn backup_export_inspect_and_restore_roundtrip_all_gcalendar_tables() {
    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal1", "Primary", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();
    let ev = sample_event(
        "e1",
        "cal1",
        "Meeting",
        "2026-12-30T09:00:00Z",
        "2026-12-30T10:00:00Z",
    );
    db.upsert_event(&ev).unwrap();
    db.set_setting_raw("ui_locale", "\"ru\"").unwrap();
    db.add_saved_search("standup", "standup", "{}").unwrap();
    let template = EventTemplateDto {
        id: String::new(),
        name: "standup-template".into(),
        title: "Daily standup".into(),
        description: "Agenda".into(),
        location: "Room 4".into(),
        duration_minutes: 15,
        color_id: None,
        calendar_id: Some("cal1".into()),
        recurrence: None,
        reminders_json: None,
        created_at: String::new(),
    };
    db.add_event_template(&template).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();
    db.record_sync_issue(SyncIssueScope::Calendar, "cal1", "calendar cal1: boom", now)
        .unwrap();
    db.append_sync_log_lines(&["10:00:01 synced me@example.com".to_string()], now)
        .unwrap();

    let path = temp_backup_file("roundtrip");
    let path_s = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);
    let sum = db.backup_to(&path_s).unwrap();
    assert_eq!(sum.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(sum.tables.len(), 14);
    for (table, expected) in [
        ("accounts", 1),
        ("calendars", 1),
        ("events", 1),
        ("task_lists", 0),
        ("tasks", 0),
        ("sync_queue", 0),
        ("sync_conflicts", 0),
        ("settings", 1),
        ("sync_issues", 1),
        ("saved_searches", 1),
        ("event_templates", 1),
        ("sync_log_lines", 1),
        ("fired_reminders", 0),
        ("snoozed_reminders", 0),
    ] {
        assert_eq!(sum.tables.get(table), Some(&expected), "table {table}");
    }

    let doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(doc["version"], CURRENT_SCHEMA_VERSION);
    assert_eq!(doc["tables"]["events"].as_array().unwrap().len(), 1);
    assert_eq!(doc["tables"]["accounts"].as_array().unwrap()[0]["id"], "local");
    assert_eq!(doc["tables"]["event_templates"].as_array().unwrap()[0]["name"], "standup-template");
    assert_eq!(doc["tables"]["saved_searches"].as_array().unwrap().len(), 1);
    assert_eq!(doc["tables"]["settings"].as_array().unwrap().len(), 1);
    assert_eq!(doc["tables"]["sync_log_lines"].as_array().unwrap().len(), 1);
    assert!(doc["tables"].get("events_fts").is_none());
    assert!(doc["tables"].get("tasks_fts").is_none());

    let inspect = db.inspect_backup(&path_s).unwrap();
    assert_eq!(inspect.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(inspect.unknown_tables, 0);
    assert_eq!(inspect.row_total, sum.tables.values().sum::<usize>());

    // Restore replaces existing rows over all tables (tests FK delete order
    // and settings/template/saved-search/log-line preservation).
    let dst = Db::open_in_memory().unwrap();
    dst.upsert_calendar(&sample_calendar("old-cal", "Old", vec![], vec![]))
        .unwrap();
    dst.upsert_event(&sample_event(
        "old-e",
        "old-cal",
        "Old event",
        "2026-12-30T11:00:00Z",
        "2026-12-30T12:00:00Z",
    ))
    .unwrap();
    let rs = dst.restore_from(&path_s).unwrap();
    assert_eq!(rs.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(rs.skipped_unknown_tables, 0);
    assert_eq!(rs.tables["events"], 1);
    assert_eq!(rs.tables["saved_searches"], 1);
    assert_eq!(rs.tables["event_templates"], 1);
    assert_eq!(rs.tables["settings"], 1);
    assert_eq!(rs.tables["sync_log_lines"], 1);

    let cals = dst.list_calendars().unwrap();
    assert_eq!(cals.len(), 1);
    assert_eq!(cals[0].id, "cal1");
    assert!(dst.get_event("old-e").unwrap().is_none());
    let restored_ev = dst.get_event("e1").unwrap().unwrap();
    assert_eq!(restored_ev.summary, "Meeting");
    assert_eq!(dst.list_saved_searches().unwrap().len(), 1);
    assert_eq!(dst.list_event_templates().unwrap()[0].name, "standup-template");
    assert_eq!(dst.list_accounts().unwrap().len(), 1);
    assert_eq!(dst.list_accounts().unwrap()[0].id, "local");
    assert_eq!(dst.list_sync_issues().unwrap().len(), 1);
    let logs = dst.list_sync_log_lines().unwrap();
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].line, "10:00:01 synced me@example.com");
    assert_eq!(dst.get_setting_raw("ui_locale").unwrap().as_deref(), Some("\"ru\""));

    let conn = dst.conn.lock().unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
    let fts_hits: i64 = conn
        .query_row(
            "SELECT count(*) FROM events_fts WHERE events_fts MATCH 'Meeting'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(fts_hits, 1, "FTS rebuilt from restored rows");
    drop(conn);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn backup_restore_accepts_one_step_older_and_skips_unknown_tables() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_calendar(&sample_calendar("cal1", "Primary", vec![], vec![]))
        .unwrap();
    db.upsert_event(&sample_event(
        "e1",
        "cal1",
        "Meeting",
        "2026-12-30T09:00:00Z",
        "2026-12-30T10:00:00Z",
    ))
    .unwrap();
    db.set_setting_raw("ui_locale", "\"uk\"").unwrap();
    let path = temp_backup_file("older");
    let path_s = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);
    db.backup_to(&path_s).unwrap();

    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    doc["version"] = serde_json::json!(CURRENT_SCHEMA_VERSION - 1);
    // V4 had no sync_log_lines table; unknown future tables must be skipped.
    doc["tables"].as_object_mut().unwrap().remove("sync_log_lines");
    doc["tables"]
        .as_object_mut()
        .unwrap()
        .insert("future_widget".into(), serde_json::json!([{"id": "w1"}]));
    doc["tables"]
        .as_object_mut()
        .unwrap()
        .insert("events_fts".into(), serde_json::json!([{"rowid": 1}]));
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();

    let inspect = db.inspect_backup(&path_s).unwrap();
    assert_eq!(inspect.version, CURRENT_SCHEMA_VERSION - 1);
    assert_eq!(inspect.unknown_tables, 2);

    let dst = Db::open_in_memory().unwrap();
    let rs = dst.restore_from(&path_s).unwrap();
    assert_eq!(rs.version, CURRENT_SCHEMA_VERSION - 1);
    assert_eq!(rs.skipped_unknown_tables, 2);
    assert_eq!(rs.tables["events"], 1);
    assert!(dst.get_event("e1").unwrap().is_some());
    assert_eq!(dst.get_setting_raw("ui_locale").unwrap().as_deref(), Some("\"uk\""));
    assert!(dst.list_sync_log_lines().unwrap().is_empty());
    let conn = dst.conn.lock().unwrap();
    let version: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
    drop(conn);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn backup_restore_rejects_corrupt_and_version_mismatch_without_mutating() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_calendar(&sample_calendar("cal1", "Primary", vec![], vec![]))
        .unwrap();
    db.upsert_event(&sample_event(
        "e1",
        "cal1",
        "Meeting",
        "2026-12-30T09:00:00Z",
        "2026-12-30T10:00:00Z",
    ))
    .unwrap();

    let corrupt = temp_backup_file("corrupt");
    let corrupt_s = corrupt.to_string_lossy().to_string();
    std::fs::write(&corrupt, b"{ not a backup").unwrap();
    let err = db.restore_from(&corrupt_s).unwrap_err();
    assert_eq!(err.code, AppErrorCode::Validation);
    assert_eq!(err.message, "backup.corrupt");
    std::fs::write(&corrupt, b"{ \"tables\": {} }").unwrap();
    let err = db.restore_from(&corrupt_s).unwrap_err();
    assert_eq!(err.message, "backup.corrupt");
    assert_eq!(db.list_calendars().unwrap().len(), 1);
    assert!(db.get_event("e1").unwrap().is_some());
    let _ = std::fs::remove_file(&corrupt);

    let gap = temp_backup_file("version-gap");
    let gap_s = gap.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&gap);
    db.backup_to(&gap_s).unwrap();
    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&gap).unwrap()).unwrap();
    doc["version"] = serde_json::json!(CURRENT_SCHEMA_VERSION - 2);
    std::fs::write(&gap, serde_json::to_string(&doc).unwrap()).unwrap();
    let err = db.restore_from(&gap_s).unwrap_err();
    assert_eq!(err.code, AppErrorCode::Validation);
    assert_eq!(err.message, "backup.version_mismatch");
    assert_eq!(db.list_calendars().unwrap().len(), 1);
    assert!(db.get_event("e1").unwrap().is_some());
    let _ = std::fs::remove_file(&gap);
}

#[test]
fn backup_rejects_live_store_destination_and_empty_path() {
    let dir = std::env::temp_dir().join(format!(
        "gcalendar-backup-live-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let live = dir.join("gcalendar.db");
    let db = Db::open(&live).unwrap();
    let live_s = live.to_string_lossy().to_string();

    let err = db.backup_to(&live_s).unwrap_err();
    assert_eq!(err.code, AppErrorCode::Validation);
    assert_eq!(err.message, "backup destination is the live store");
    let err = db.backup_to("   ").unwrap_err();
    assert_eq!(err.code, AppErrorCode::Validation);
    assert_eq!(err.message, "Backup path is required");

    let dst = dir.join("snapshot.json");
    db.backup_to(&dst.to_string_lossy()).unwrap();
    assert!(dst.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sync_log_lines_ring_caps_at_200_drops_oldest_and_clears() {
    let db = Db::open_in_memory().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 10, 15, 0).unwrap();
    assert!(db.list_sync_log_lines().unwrap().is_empty());
    assert_eq!(db.append_sync_log_lines(&[], now).unwrap(), 0);
    assert!(db.list_sync_log_lines().unwrap().is_empty());

    let batch: Vec<String> = (0..250).map(|i| format!("line {i}")).collect();
    assert_eq!(db.append_sync_log_lines(&batch, now).unwrap(), 250);
    let rows = db.list_sync_log_lines().unwrap();
    assert_eq!(rows.len(), 200);
    assert_eq!(rows.first().unwrap().line, "line 50");
    assert_eq!(rows.last().unwrap().line, "line 249");
    assert_eq!(rows[0].logged_at, "2026-12-30T10:15:00Z");

    db.append_sync_log_lines(&["line 250".to_string()], now).unwrap();
    let rows = db.list_sync_log_lines().unwrap();
    assert_eq!(rows.len(), 200);
    assert_eq!(rows.first().unwrap().line, "line 51");
    assert_eq!(rows.last().unwrap().line, "line 250");

    assert_eq!(db.clear_sync_log_lines().unwrap(), 200);
    assert!(db.list_sync_log_lines().unwrap().is_empty());
}

#[test]
fn restore_deleted_event_cancels_delete_op_and_requeues_patch() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut series = sample_event(
        "g_series",
        "cal_google",
        "Weekly sync",
        "2026-12-10T02:00:00Z",
        "2026-12-10T03:00:00Z",
    );
    series.provenance = Provenance::Google;
    series.rrule = Some("RRULE:FREQ=WEEKLY;BYDAY=MO".into());
    db.upsert_event(&series).unwrap();

    let mut oneoff = sample_event(
        "g_oneoff",
        "cal_google",
        "One-off",
        "2026-12-11T02:00:00Z",
        "2026-12-11T03:00:00Z",
    );
    oneoff.provenance = Provenance::Google;
    db.upsert_event(&oneoff).unwrap();

    db.delete_event_atomically("g_series", EditScope::All, None, None)
        .unwrap();
    db.delete_event_atomically("g_oneoff", EditScope::All, None, None)
        .unwrap();
    assert!(db
        .list_pending_sync_ops()
        .unwrap()
        .iter()
        .any(|op| op.entity_id == "g_series" && op.action == SyncQueueAction::Delete));

    let restored_series = db
        .restore_deleted_event("g_series", EditScope::All)
        .unwrap();
    assert_eq!(restored_series.len(), 1);
    assert_eq!(restored_series[0].id, "g_series");
    assert!(restored_series[0].deleted_at.is_none());
    assert_eq!(restored_series[0].status, EventStatus::Confirmed);
    assert_eq!(
        restored_series[0].rrule.as_deref(),
        Some("RRULE:FREQ=WEEKLY;BYDAY=MO")
    );

    let restored_oneoff = db
        .restore_deleted_event("g_oneoff", EditScope::All)
        .unwrap();
    assert_eq!(restored_oneoff.len(), 1);
    assert!(restored_oneoff[0].deleted_at.is_none());

    let all_ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(all_ops.len(), 2, "delete ops cancelled, one patch per restored row");
    assert!(all_ops
        .iter()
        .all(|op| op.action == SyncQueueAction::Patch));
    let series_ops: Vec<_> = all_ops
        .iter()
        .filter(|op| op.entity_id == "g_series")
        .collect();
    let oneoff_ops: Vec<_> = all_ops
        .iter()
        .filter(|op| op.entity_id == "g_oneoff")
        .collect();
    assert_eq!(series_ops.len(), 1);
    assert_eq!(oneoff_ops.len(), 1);
    assert_eq!(series_ops[0].action, oneoff_ops[0].action);
    assert!(db.get_event("g_series").unwrap().unwrap().deleted_at.is_none());
    assert!(db.get_event("g_oneoff").unwrap().unwrap().deleted_at.is_none());

    assert_eq!(
        db.restore_deleted_event("g_never_deleted", EditScope::All)
            .unwrap_err()
            .code,
        AppErrorCode::NotFound
    );
}

#[test]
fn restore_series_delete_restores_tombstoned_exceptions_too() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut master = sample_event(
        "g_series",
        "cal_google",
        "Weekly sync",
        "2026-12-10T02:00:00Z",
        "2026-12-10T03:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.rrule = Some("RRULE:FREQ=WEEKLY".into());
    db.upsert_event(&master).unwrap();

    let mut exception = sample_event(
        "g_series_exc",
        "cal_google",
        "Weekly sync moved",
        "2026-12-17T04:00:00Z",
        "2026-12-17T05:00:00Z",
    );
    exception.provenance = Provenance::Google;
    exception.recurring_event_id = Some("g_series".into());
    exception.original_start_time = Some("2026-12-17T02:00:00Z".into());
    db.upsert_event(&exception).unwrap();

    let plan = db
        .delete_event_atomically("g_series", EditScope::All, None, None)
        .unwrap();
    assert_eq!(plan.soft_delete_event_ids.len(), 2);
    assert!(db.get_event("g_series").unwrap().is_none());
    assert!(db.get_event("g_series_exc").unwrap().is_none());

    let restored = db
        .restore_deleted_event("g_series", EditScope::All)
        .unwrap();
    let ids: Vec<&str> = restored.iter().map(|e| e.id.as_str()).collect();
    assert!(ids.contains(&"g_series"));
    assert!(ids.contains(&"g_series_exc"));
    assert_eq!(restored.len(), 2);
    assert!(db.get_event("g_series").unwrap().is_some());
    assert!(db.get_event("g_series_exc").unwrap().is_some());
    assert!(db
        .list_pending_sync_ops()
        .unwrap()
        .iter()
        .all(|op| op.action == SyncQueueAction::Patch));
}

#[test]
fn duplicate_event_atomically_mints_unique_ids_preserves_fields_and_queues_create() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut src = sample_event(
        "g_src",
        "cal_google",
        "Weekly sync",
        "2026-12-10T02:00:00Z",
        "2026-12-10T03:30:00Z",
    );
    src.provenance = Provenance::Google;
    src.start_tz = "UTC".into();
    src.end_tz = "UTC".into();
    src.rrule = Some("FREQ=WEEKLY;BYDAY=MO".into());
    src.exdate = vec!["20261217T020000Z".into()];
    src.rdate = vec!["20261224T020000Z".into()];
    src.use_default_reminders = false;
    src.reminders_overrides = vec![ReminderRule {
        method: ReminderMethod::Popup,
        minutes: 15,
    }];
    src.ical_uid = Some("uid-src".into());
    src.etag = Some("etag-src".into());
    src.conference_url = Some("https://meet.google.com/abc-defg-hij".into());
    src.attendees = vec![Attendee {
        email: "guest@example.com".into(),
        display_name: Some("Guest".into()),
        response_status: RsvpStatus::Accepted,
        organizer: false,
        is_self: false,
        optional: false,
    }];
    db.upsert_event(&src).unwrap();

    let first = db.duplicate_event_atomically("g_src", "(copy)").unwrap();
    assert_eq!(first.resulting_event_id, "local-dup-1");
    assert_eq!(first.queue_ops.len(), 1);
    assert_eq!(first.queue_ops[0].entity_id, "local-dup-1");
    assert_eq!(first.queue_ops[0].action, SyncQueueAction::Create);

    let dup = db.get_event("local-dup-1").unwrap().unwrap();
    assert_eq!(dup.summary, "Weekly sync (copy)");
    assert_eq!(dup.start_at, "2026-12-17T02:00:00Z");
    assert_eq!(dup.end_at, "2026-12-17T03:30:00Z");
    assert_eq!(dup.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
    assert_eq!(dup.exdate, vec!["20261217T020000Z".to_string()]);
    assert_eq!(dup.rdate, vec!["20261224T020000Z".to_string()]);
    assert!(!dup.use_default_reminders);
    assert_eq!(dup.reminders_overrides, src.reminders_overrides);
    assert_eq!(dup.attendees.len(), 1);
    assert_eq!(dup.attendees[0].email, "guest@example.com");
    assert_eq!(dup.conference_url.as_deref(), src.conference_url.as_deref());
    assert_eq!(dup.provenance, Provenance::Google);
    assert!(dup.ical_uid.is_none());
    assert!(dup.etag.is_none());
    assert!(dup.recurring_event_id.is_none());
    assert!(dup.original_start_time.is_none());
    assert!(dup.deleted_at.is_none());

    let payload: serde_json::Value =
        serde_json::from_str(&first.queue_ops[0].payload_json).unwrap();
    assert_eq!(payload["calendarId"], "cal_google");
    assert_eq!(payload["event"]["id"], "local-dup-1");
    assert_eq!(
        payload["event"]["exdate"],
        serde_json::json!(["20261217T020000Z"])
    );
    assert_eq!(
        payload["event"]["rdate"],
        serde_json::json!(["20261224T020000Z"])
    );
    assert_eq!(
        payload["event"]["remindersOverrides"],
        serde_json::json!([{"method": "popup", "minutes": 15}])
    );

    let original = db.get_event("g_src").unwrap().unwrap();
    assert_eq!(original.summary, "Weekly sync");
    assert_eq!(original.start_at, "2026-12-10T02:00:00Z");
    assert_eq!(original.ical_uid.as_deref(), Some("uid-src"));
    assert_eq!(original.etag.as_deref(), Some("etag-src"));

    let second = db.duplicate_event_atomically("g_src", "(copy)").unwrap();
    assert_eq!(second.resulting_event_id, "local-dup-2");
    let ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 2);
    assert!(ops.iter().all(|op| op.action == SyncQueueAction::Create));
    assert!(ops.iter().any(|op| op.entity_id == "local-dup-1"));
    assert!(ops.iter().any(|op| op.entity_id == "local-dup-2"));
}

#[test]
fn duplicate_event_all_day_shift_clamps_month_and_preserves_span() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_calendar(&sample_calendar("cal_local", "Local", vec![], vec![]))
        .unwrap();

    let mut all_day = sample_event(
        "g_ad",
        "cal_local",
        "All-day",
        "2026-01-01",
        "2026-01-03",
    );
    all_day.is_all_day = true;
    all_day.rrule = Some("FREQ=DAILY".into());
    db.upsert_event(&all_day).unwrap();

    let plan = db.duplicate_event_atomically("g_ad", "(copy)").unwrap();
    assert_eq!(plan.resulting_event_id, "local-dup-1");
    assert!(plan.queue_ops.is_empty());
    let dup = db.get_event("local-dup-1").unwrap().unwrap();
    assert_eq!(dup.start_at, "2026-01-02");
    assert_eq!(dup.end_at, "2026-01-04");
    assert!(dup.is_all_day);
    assert_eq!(dup.rrule.as_deref(), Some("FREQ=DAILY"));

    let mut monthly = sample_event(
        "g_month",
        "cal_local",
        "Monthly",
        "2027-01-31T09:00:00Z",
        "2027-01-31T10:00:00Z",
    );
    monthly.rrule = Some("FREQ=MONTHLY".into());
    db.upsert_event(&monthly).unwrap();
    let mplan = db.duplicate_event_atomically("g_month", "(copy)").unwrap();
    assert_eq!(mplan.resulting_event_id, "local-dup-2");
    let mdup = db.get_event("local-dup-2").unwrap().unwrap();
    assert_eq!(mdup.start_at, "2027-02-28T09:00:00Z");
    assert_eq!(mdup.end_at, "2027-02-28T10:00:00Z");

    let blank = sample_event(
        "g_blank",
        "cal_local",
        "   ",
        "2026-06-01T09:00:00Z",
        "2026-06-01T10:00:00Z",
    );
    db.upsert_event(&blank).unwrap();
    let bplan = db.duplicate_event_atomically("g_blank", "(copy)").unwrap();
    assert_eq!(bplan.resulting_event_id, "local-dup-3");
    let bdup = db.get_event("local-dup-3").unwrap().unwrap();
    assert_eq!(bdup.summary, "(copy)");
}

#[test]
fn make_one_off_event_clears_repeat_exdates_tombstones_exceptions_and_queues_patch() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut master = sample_event(
        "g_master",
        "cal_google",
        "Weekly sync",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=WEEKLY;BYDAY=SU;COUNT=4".into());
    master.exdate = vec!["20261220T090000Z".into()];
    master.rdate = vec!["20261221T090000Z".into()];
    master.use_default_reminders = false;
    master.reminders_overrides = vec![ReminderRule {
        method: ReminderMethod::Popup,
        minutes: 10,
    }];
    db.upsert_event(&master).unwrap();

    let mut old_exc = master.clone();
    old_exc.id = "g_exc_old".into();
    old_exc.rrule = None;
    old_exc.exdate.clear();
    old_exc.rdate.clear();
    old_exc.recurring_event_id = Some("g_master".into());
    old_exc.original_start_time = Some("2026-12-13T09:00:00Z".into());
    db.upsert_event(&old_exc).unwrap();

    let mut future_exc = master.clone();
    future_exc.id = "g_exc_future".into();
    future_exc.rrule = None;
    future_exc.exdate.clear();
    future_exc.rdate.clear();
    future_exc.start_at = "2026-12-27T09:00:00Z".into();
    future_exc.end_at = "2026-12-27T10:00:00Z".into();
    future_exc.recurring_event_id = Some("g_master".into());
    future_exc.original_start_time = Some("2026-12-27T09:00:00Z".into());
    db.upsert_event(&future_exc).unwrap();

    // Acting on an exception resolves to the master series.
    let plan = db
        .make_one_off_event_atomically("g_exc_future", Some(SendUpdates::None))
        .unwrap();
    assert_eq!(plan.resulting_event_id, "g_master");
    assert_eq!(plan.upsert_events.len(), 1);
    assert_eq!(plan.soft_delete_event_ids.len(), 2);

    let updated = db.get_event("g_master").unwrap().unwrap();
    assert_eq!(updated.summary, "Weekly sync");
    assert_eq!(updated.rrule, None);
    assert!(updated.exdate.is_empty());
    assert!(updated.rdate.is_empty());
    assert_eq!(updated.recurring_event_id, None);
    assert_eq!(updated.original_start_time, None);
    assert!(!updated.use_default_reminders);
    assert_eq!(updated.reminders_overrides, master.reminders_overrides);
    assert_eq!(updated.start_at, "2026-12-13T09:00:00Z");
    assert_eq!(updated.end_at, "2026-12-13T10:00:00Z");
    assert_eq!(updated.status, EventStatus::Confirmed);
    assert_eq!(updated.pending_send_updates, Some(SendUpdates::None));

    assert!(db.get_event("g_exc_old").unwrap().is_none());
    assert!(db.get_event("g_exc_future").unwrap().is_none());
    let old_tomb = db.get_event_including_deleted("g_exc_old").unwrap().unwrap();
    assert_eq!(old_tomb.status, EventStatus::Cancelled);
    assert!(old_tomb.deleted_at.is_some());

    let ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].entity_id, "g_master");
    assert_eq!(ops[0].action, SyncQueueAction::Patch);
    let payload: serde_json::Value = serde_json::from_str(&ops[0].payload_json).unwrap();
    assert!(payload["event"]["rrule"].is_null());
    assert_eq!(payload["event"]["exdate"], serde_json::json!([]));
    assert_eq!(payload["event"]["rdate"], serde_json::json!([]));
    assert!(payload["event"]["recurringEventId"].is_null());
    assert_eq!(payload["sendUpdates"], "none");
}

#[test]
fn skip_event_occurrence_appends_timed_exdate_idempotently_and_queues_patch() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();
    let mut cal_map = HashMap::new();
    cal_map.insert(cal.id.clone(), cal.clone());

    let mut master = sample_event(
        "g_skip",
        "cal_google",
        "Weekly sync",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=WEEKLY;BYDAY=SU".into());
    master.use_default_reminders = false;
    master.reminders_overrides = vec![ReminderRule {
        method: ReminderMethod::Popup,
        minutes: 15,
    }];
    db.upsert_event(&master).unwrap();

    let from = Utc.with_ymd_and_hms(2026, 12, 12, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2026, 12, 28, 0, 0, 0).unwrap();
    let before = expand_events(&[master.clone()], &[], &cal_map, from, to, chrono_tz::UTC);
    assert_eq!(before.len(), 3);

    let first = db
        .skip_event_occurrence_atomically("g_skip", "2026-12-20T09:00:00Z", None)
        .unwrap();
    assert_eq!(first.resulting_event_id, "g_skip");
    assert_eq!(first.upsert_events.len(), 1);
    assert_eq!(first.queue_ops.len(), 1);

    let updated = db.get_event("g_skip").unwrap().unwrap();
    assert_eq!(updated.exdate, vec!["20261220T090000Z".to_string()]);
    assert_eq!(updated.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
    assert!(!updated.use_default_reminders);
    assert_eq!(updated.reminders_overrides, master.reminders_overrides);

    let ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].entity_id, "g_skip");
    assert_eq!(ops[0].action, SyncQueueAction::Patch);
    let payload: serde_json::Value = serde_json::from_str(&ops[0].payload_json).unwrap();
    assert_eq!(
        payload["event"]["exdate"],
        serde_json::json!(["20261220T090000Z"])
    );
    assert_eq!(payload["event"]["rrule"], "FREQ=WEEKLY;BYDAY=SU");

    let after = expand_events(&[updated.clone()], &[], &cal_map, from, to, chrono_tz::UTC);
    let starts: Vec<&str> = after.iter().map(|i| i.start_at.as_str()).collect();
    assert_eq!(
        starts,
        vec!["2026-12-13T09:00:00Z", "2026-12-27T09:00:00Z"]
    );
    assert!(!starts.contains(&"2026-12-20T09:00:00Z"));

    // A duplicate skip is a no-op and must not queue another patch.
    let duplicate = db
        .skip_event_occurrence_atomically("g_skip", "2026-12-20T09:00:00Z", None)
        .unwrap();
    assert!(duplicate.upsert_events.is_empty());
    assert!(duplicate.queue_ops.is_empty());
    assert_eq!(db.list_pending_sync_ops().unwrap().len(), 1);

    // A differently spelled EXDATE spelling is recognised as the same instant.
    let mut spelled = master.clone();
    spelled.id = "g_spelled".into();
    spelled.exdate = vec!["2026-12-20T09:00:00Z".into()];
    db.upsert_event(&spelled).unwrap();
    let noop = db
        .skip_event_occurrence_atomically("g_spelled", "2026-12-20T09:00:00Z", Some(SendUpdates::All))
        .unwrap();
    assert!(noop.upsert_events.is_empty());
    assert!(noop.queue_ops.is_empty());
}

#[test]
fn skip_event_occurrence_all_day_writes_date_token_and_hides_only_that_date() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();
    let mut cal_map = HashMap::new();
    cal_map.insert(cal.id.clone(), cal.clone());

    let mut master = sample_event(
        "g_ad_skip",
        "cal_google",
        "Monthly all-day",
        "2026-01-15",
        "2026-01-16",
    );
    master.provenance = Provenance::Google;
    master.is_all_day = true;
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=MONTHLY;BYMONTHDAY=15".into());
    db.upsert_event(&master).unwrap();

    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2026, 4, 30, 0, 0, 0).unwrap();
    let before = expand_events(&[master.clone()], &[], &cal_map, from, to, chrono_tz::UTC);
    assert_eq!(before.len(), 4);

    let plan = db
        .skip_event_occurrence_atomically("g_ad_skip", "2026-03-15", None)
        .unwrap();
    assert_eq!(plan.upsert_events.len(), 1);
    assert_eq!(plan.queue_ops.len(), 1);
    let updated = db.get_event("g_ad_skip").unwrap().unwrap();
    assert_eq!(updated.exdate, vec!["20260315".to_string()]);
    assert_eq!(updated.rrule.as_deref(), Some("FREQ=MONTHLY;BYMONTHDAY=15"));
    let payload: serde_json::Value =
        serde_json::from_str(&plan.queue_ops[0].payload_json).unwrap();
    assert_eq!(payload["event"]["exdate"], serde_json::json!(["20260315"]));

    let after = expand_events(&[updated.clone()], &[], &cal_map, from, to, chrono_tz::UTC);
    let starts: Vec<&str> = after.iter().map(|i| i.start_at.as_str()).collect();
    assert_eq!(
        starts,
        vec!["2026-01-15", "2026-02-15", "2026-04-15"]
    );

    let duplicate = db
        .skip_event_occurrence_atomically("g_ad_skip", "2026-03-15", None)
        .unwrap();
    assert!(duplicate.upsert_events.is_empty());
    assert!(duplicate.queue_ops.is_empty());
}

#[test]
fn end_series_from_occurrence_truncates_rrule_filters_exdates_and_tombstones_future_exceptions() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();
    let mut cal_map = HashMap::new();
    cal_map.insert(cal.id.clone(), cal.clone());

    let mut master = sample_event(
        "g_end",
        "cal_google",
        "Bi-weekly sync",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=SU;UNTIL=20261231T000000Z".into());
    master.exdate = vec![
        "2026-12-19T09:00:00Z".into(),
        "2026-12-27T09:00:00Z".into(),
    ];
    master.rdate = vec![
        "2026-12-14T09:00:00Z".into(),
        "2027-01-10T09:00:00Z".into(),
    ];
    db.upsert_event(&master).unwrap();

    let mut old_exc = master.clone();
    old_exc.id = "g_end_exc_old".into();
    old_exc.rrule = None;
    old_exc.exdate.clear();
    old_exc.rdate.clear();
    old_exc.recurring_event_id = Some("g_end".into());
    old_exc.original_start_time = Some("2026-12-13T09:00:00Z".into());
    db.upsert_event(&old_exc).unwrap();

    let mut future_exc = old_exc.clone();
    future_exc.id = "g_end_exc_future".into();
    future_exc.start_at = "2026-12-27T09:00:00Z".into();
    future_exc.end_at = "2026-12-27T10:00:00Z".into();
    future_exc.original_start_time = Some("2026-12-27T09:00:00Z".into());
    db.upsert_event(&future_exc).unwrap();

    let plan = db
        .end_series_event_atomically("g_end", "2026-12-20T09:00:00Z", None)
        .unwrap();
    assert_eq!(plan.resulting_event_id, "g_end");
    assert_eq!(plan.upsert_events.len(), 1);
    assert_eq!(plan.soft_delete_event_ids, vec!["g_end_exc_future".to_string()]);

    let updated = db.get_event("g_end").unwrap().unwrap();
    assert_eq!(
        updated.rrule.as_deref(),
        Some("FREQ=WEEKLY;INTERVAL=2;BYDAY=SU;UNTIL=20261220T085959Z")
    );
    assert_eq!(updated.exdate, vec!["2026-12-19T09:00:00Z".to_string()]);
    assert_eq!(updated.rdate, vec!["2026-12-14T09:00:00Z".to_string()]);

    assert!(db.get_event("g_end_exc_old").unwrap().is_some());
    assert!(db.get_event("g_end_exc_future").unwrap().is_none());
    let tomb = db
        .get_event_including_deleted("g_end_exc_future")
        .unwrap()
        .unwrap();
    assert_eq!(tomb.status, EventStatus::Cancelled);
    assert!(tomb.deleted_at.is_some());

    let ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].entity_id, "g_end");
    assert_eq!(ops[0].action, SyncQueueAction::Patch);
    let payload: serde_json::Value = serde_json::from_str(&ops[0].payload_json).unwrap();
    assert_eq!(
        payload["event"]["rrule"],
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=SU;UNTIL=20261220T085959Z"
    );
    assert_eq!(
        payload["event"]["exdate"],
        serde_json::json!(["2026-12-19T09:00:00Z"])
    );
    assert_eq!(
        payload["event"]["rdate"],
        serde_json::json!(["2026-12-14T09:00:00Z"])
    );

    let from = Utc.with_ymd_and_hms(2026, 12, 12, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
    let after = expand_events(&[updated.clone()], &[], &cal_map, from, to, chrono_tz::UTC);
    let starts: Vec<&str> = after.iter().map(|i| i.start_at.as_str()).collect();
    assert!(starts.contains(&"2026-12-13T09:00:00Z"));
    assert!(starts.contains(&"2026-12-14T09:00:00Z"));
    assert!(starts.iter().all(|s| *s < "2026-12-20T09:00:00Z"));
}

#[test]
fn end_series_preserves_count_and_interval_tokens() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_calendar(&sample_calendar("cal_local", "Local", vec![], vec![]))
        .unwrap();
    let mut master = sample_event(
        "g_count",
        "cal_local",
        "Counted daily",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=DAILY;COUNT=5".into());
    db.upsert_event(&master).unwrap();

    let plan = db
        .end_series_event_atomically("g_count", "2026-12-14T09:00:00Z", None)
        .unwrap();
    let updated = db.get_event("g_count").unwrap().unwrap();
    assert_eq!(
        updated.rrule.as_deref(),
        Some("FREQ=DAILY;COUNT=5;UNTIL=20261214T085959Z")
    );
    assert!(plan.queue_ops.is_empty());
}

#[test]
fn end_series_all_day_writes_date_until_and_filters_date_exdates() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();
    let mut cal_map = HashMap::new();
    cal_map.insert(cal.id.clone(), cal.clone());

    let mut master = sample_event(
        "g_ad_end",
        "cal_google",
        "Monthly all-day",
        "2026-01-15",
        "2026-01-16",
    );
    master.provenance = Provenance::Google;
    master.is_all_day = true;
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=MONTHLY;BYMONTHDAY=15;UNTIL=20261215".into());
    master.exdate = vec!["2026-03-15".into(), "20260415".into()];
    master.rdate = vec!["20260220".into(), "20260520".into()];
    db.upsert_event(&master).unwrap();

    let plan = db
        .end_series_event_atomically("g_ad_end", "2026-04-15", None)
        .unwrap();
    let updated = db.get_event("g_ad_end").unwrap().unwrap();
    assert_eq!(
        updated.rrule.as_deref(),
        Some("FREQ=MONTHLY;BYMONTHDAY=15;UNTIL=20260414")
    );
    assert_eq!(updated.exdate, vec!["2026-03-15".to_string()]);
    assert_eq!(updated.rdate, vec!["20260220".to_string()]);
    let payload: serde_json::Value =
        serde_json::from_str(&plan.queue_ops[0].payload_json).unwrap();
    assert_eq!(payload["event"]["exdate"], serde_json::json!(["2026-03-15"]));
    assert_eq!(payload["event"]["rdate"], serde_json::json!(["20260220"]));

    let from = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2026, 12, 31, 0, 0, 0).unwrap();
    let after = expand_events(&[updated.clone()], &[], &cal_map, from, to, chrono_tz::UTC);
    let starts: Vec<&str> = after.iter().map(|i| i.start_at.as_str()).collect();
    assert_eq!(starts, vec!["2026-01-15", "2026-02-15", "2026-02-20"]);
    assert!(starts.iter().all(|s| *s < "2026-04-15"));
}

#[test]
fn event_ops_validate_occurrence_suffix_nonrecurring_permissions_and_readonly() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_main", "Main", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();
    let mut ro = sample_calendar("cal_ro", "Read-only", vec![], vec![]);
    ro.provenance = Provenance::Google;
    ro.access_role = AccessRole::Reader;
    db.upsert_calendar(&ro).unwrap();

    let mut master = sample_event(
        "g_master",
        "cal_main",
        "Series",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.start_tz = "UTC".into();
    master.end_tz = "UTC".into();
    master.rrule = Some("FREQ=DAILY;COUNT=3".into());
    db.upsert_event(&master).unwrap();

    let mut oneoff = sample_event(
        "g_oneoff",
        "cal_main",
        "One-off",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    oneoff.provenance = Provenance::Google;
    db.upsert_event(&oneoff).unwrap();

    let mut ro_ev = sample_event(
        "g_ro",
        "cal_ro",
        "Read only",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    ro_ev.provenance = Provenance::Google;
    ro_ev.start_tz = "UTC".into();
    ro_ev.rrule = Some("FREQ=DAILY".into());
    db.upsert_event(&ro_ev).unwrap();

    assert_eq!(
        db.duplicate_event_atomically("g_master", "  ").unwrap_err().code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.duplicate_event_atomically("missing", "(copy)").unwrap_err().code,
        AppErrorCode::NotFound
    );
    assert_eq!(
        db.duplicate_event_atomically("g_ro", "(copy)").unwrap_err().code,
        AppErrorCode::Forbidden
    );

    assert_eq!(
        db.make_one_off_event_atomically("g_oneoff", None).unwrap_err().code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.skip_event_occurrence_atomically("g_oneoff", "2026-12-13T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.end_series_event_atomically("g_oneoff", "2026-12-13T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );

    assert_eq!(
        db.skip_event_occurrence_atomically("g_master", "   ", None).unwrap_err().code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.skip_event_occurrence_atomically("g_master", "not-a-timestamp", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.skip_event_occurrence_atomically("g_master", "2026-12-12T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.end_series_event_atomically("g_master", "not-a-timestamp", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.end_series_event_atomically("g_master", "2026-12-12T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );

    assert_eq!(
        db.skip_event_occurrence_atomically("g_ro", "2026-12-14T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Forbidden
    );
    assert_eq!(
        db.end_series_event_atomically("g_ro", "2026-12-14T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Forbidden
    );
    assert_eq!(
        db.make_one_off_event_atomically("g_ro", None).unwrap_err().code,
        AppErrorCode::Forbidden
    );

    assert_eq!(
        db.skip_event_occurrence_atomically("missing", "2026-12-13T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::NotFound
    );
    assert_eq!(
        db.end_series_event_atomically("missing", "2026-12-13T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::NotFound
    );
    assert_eq!(
        db.make_one_off_event_atomically("missing", None).unwrap_err().code,
        AppErrorCode::NotFound
    );

    let mut guest = sample_event(
        "g_guest",
        "cal_main",
        "Invited",
        "2026-12-13T09:00:00Z",
        "2026-12-13T10:00:00Z",
    );
    guest.provenance = Provenance::Google;
    guest.start_tz = "UTC".into();
    guest.end_tz = "UTC".into();
    guest.rrule = Some("FREQ=DAILY".into());
    guest.is_organizer = false;
    guest.guests_can_modify = false;
    db.upsert_event(&guest).unwrap();
    assert_eq!(
        db.skip_event_occurrence_atomically("g_guest", "2026-12-14T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Forbidden
    );
    assert_eq!(
        db.end_series_event_atomically("g_guest", "2026-12-14T09:00:00Z", None)
            .unwrap_err()
            .code,
        AppErrorCode::Forbidden
    );
    assert_eq!(
        db.make_one_off_event_atomically("g_guest", None).unwrap_err().code,
        AppErrorCode::Forbidden
    );

    let mut ad = sample_event(
        "g_ad_invalid",
        "cal_main",
        "All day",
        "2026-01-15",
        "2026-01-16",
    );
    ad.provenance = Provenance::Google;
    ad.is_all_day = true;
    ad.start_tz = "UTC".into();
    ad.end_tz = "UTC".into();
    ad.rrule = Some("FREQ=MONTHLY;BYMONTHDAY=15".into());
    db.upsert_event(&ad).unwrap();
    assert_eq!(
        db.skip_event_occurrence_atomically("g_ad_invalid", "not-a-date", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.skip_event_occurrence_atomically("g_ad_invalid", "2025-01-15", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
    assert_eq!(
        db.end_series_event_atomically("g_ad_invalid", "not-a-date", None)
            .unwrap_err()
            .code,
        AppErrorCode::Validation
    );
}

#[test]
fn db_demo_seed_is_bilingual_with_expected_calendars_and_idempotent() {
    let db = Db::open_in_memory().expect("open db");
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 7, 0, 0).unwrap();

    assert!(db.ensure_demo_seed_if_empty(now).unwrap());
    assert!(!db.ensure_demo_seed_if_empty(now).unwrap());

    let accounts = db.list_accounts().unwrap();
    let local = accounts
        .iter()
        .find(|a| a.id == "local")
        .expect("fresh DB seeds local account");
    assert_eq!(local.provider, "local");
    assert_eq!(local.account_email, "local");
    assert_eq!(local.status, AccountStatus::Connected);
    assert_eq!(local.created_at, "1970-01-01T00:00:00Z");
    assert_eq!(local.updated_at, "1970-01-01T00:00:00Z");
    let conn = db.conn.lock().unwrap();
    let cal_accounts: Vec<String> = conn
        .prepare("SELECT DISTINCT account_id FROM calendars")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(cal_accounts, vec!["local".to_string()]);
    drop(conn);

    let calendars = db.list_calendars().unwrap();
    let by_summary: HashMap<String, CalendarRecord> =
        calendars.into_iter().map(|c| (c.summary.clone(), c)).collect();

    assert_eq!(
        by_summary["Kuliah"].default_reminders,
        vec![
            ReminderRule { method: ReminderMethod::Popup, minutes: 30 },
            ReminderRule { method: ReminderMethod::Popup, minutes: 10 },
        ]
    );
    assert_eq!(
        by_summary["Event"].default_reminders,
        vec![
            ReminderRule { method: ReminderMethod::Popup, minutes: 1440 },
            ReminderRule { method: ReminderMethod::Popup, minutes: 120 },
            ReminderRule { method: ReminderMethod::Popup, minutes: 15 },
        ]
    );
    assert_eq!(
        by_summary["Pribadi"].default_reminders,
        vec![ReminderRule { method: ReminderMethod::Popup, minutes: 15 }]
    );
    assert!(by_summary["Hari Libur"].default_reminders.is_empty());
    assert!(by_summary["Hari Libur"].all_day_default_reminders.is_empty());

    let fts = db.search_fts("Algoritma", 10).unwrap();
    assert!(!fts.events.is_empty() || !fts.tasks.is_empty());
}

#[test]
fn demo_seed_preserves_existing_local_account_metadata() {
    let db = Db::open_in_memory().expect("open db");
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 7, 0, 0).unwrap();

    let mut custom = AccountRecord {
        id: "local".to_string(),
        provider: "local".to_string(),
        account_email: "custom-local@example.com".to_string(),
        display_name: Some("Custom Local".to_string()),
        is_primary: false,
        status: AccountStatus::Offline,
        created_at: "1970-01-01T00:00:00Z".to_string(),
        updated_at: "2021-02-03T04:05:06Z".to_string(),
        revoked_at: None,
    };
    db.upsert_account(&custom).unwrap();
    custom.created_at = "1970-01-01T00:00:00Z".to_string();
    let before = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "local")
        .expect("local account");
    assert_eq!(before, custom);

    assert!(db.ensure_demo_seed_if_empty(now).unwrap());
    assert!(!db.ensure_demo_seed_if_empty(now).unwrap());
    let after = db
        .list_accounts()
        .unwrap()
        .into_iter()
        .find(|a| a.id == "local")
        .expect("local account after seed");
    assert_eq!(after, before, "existing local account preserved on seed");
    assert_eq!(after.account_email, "custom-local@example.com");
    assert_eq!(after.display_name.as_deref(), Some("Custom Local"));
    assert_eq!(after.status, AccountStatus::Offline);
    assert_eq!(after.created_at, "1970-01-01T00:00:00Z");
    assert_eq!(after.updated_at, "2021-02-03T04:05:06Z");
}

#[test]
fn db_sanitize_fts_query_strips_operators_and_search_fts_matches_events_and_tasks() {
    assert_eq!(sanitize_fts_query("  *** \"\" () :- ^ "), None);
    assert_eq!(
        sanitize_fts_query("foo* \"bar\": (baz) -qux"),
        Some("\"foo\"* \"bar\"* \"baz\"* \"qux\"*".to_string())
    );

    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal_primary", "Kerja", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();

    let ev = sample_event(
        "local_evt_1",
        "cal_primary",
        "Review Arsitektur Backend",
        "2026-12-02T09:00:00Z",
        "2026-12-02T10:00:00Z",
    );
    db.upsert_event(&ev).unwrap();

    let mut deleted_ev = sample_event(
        "local_evt_deleted",
        "cal_primary",
        "Arsitektur Lama Dihapus",
        "2026-12-02T11:00:00Z",
        "2026-12-02T12:00:00Z",
    );
    deleted_ev.deleted_at = Some("2026-12-02T08:00:00Z".to_string());
    db.upsert_event(&deleted_ev).unwrap();

    let tl = TaskListRecord {
        id: "tl_1".to_string(),
        title: "Tugas".to_string(),
        is_default: true,
        provenance: Provenance::Local,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    };
    db.upsert_task_list(&tl).unwrap();

    let task = TaskRecord {
        id: "local_task_1".to_string(),
        task_list_id: "tl_1".to_string(),
        title: "Finalisasi Arsitektur SQLite".to_string(),
        notes: "Cek indeks FTS5".to_string(),
        due_date: Some("2026-12-02".to_string()),
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "0001".to_string(),
        parent_task_id: None,
        provenance: Provenance::Local,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    };
    db.upsert_task(&task).unwrap();

    let res = db.search_fts("Arsitek* : (SQLite)", 10).unwrap();
    assert_eq!(res.events.len(), 0); // "SQLite" is only in task, not event
    assert_eq!(res.tasks.len(), 1);
    assert_eq!(res.tasks[0].id, "local_task_1");

    // Boolean keywords in user input are safely quoted so FTS5 never throws syntax error
    let safe_bool = db.search_fts("Arsitektur OR NOT", 10);
    assert!(safe_bool.is_ok());

    let res_arch = db.search_fts("Arsitektur", 10).unwrap();
    assert_eq!(res_arch.events.len(), 1);
    assert_eq!(res_arch.events[0].event_id, "local_evt_1");
    assert_eq!(res_arch.tasks.len(), 1);
    assert_eq!(res_arch.tasks[0].id, "local_task_1");
    let res_cal = db.search_fts("kerja", 10).unwrap();
    assert_eq!(res_cal.calendars.len(), 1);
    assert_eq!(res_cal.calendars[0].summary, "Kerja");

    // Empty/operator-only query returns empty result safely
    let empty_res = db.search_fts("\"***()\"", 10).unwrap();
    assert!(empty_res.events.is_empty());
    assert!(empty_res.tasks.is_empty());
}

#[test]
fn db_settings_and_reminder_dedup_and_snoozes_work() {
    let db = Db::open_in_memory().unwrap();
    let mut settings = db.get_settings().unwrap();
    assert_eq!(settings.snooze_minutes, 5);
    settings.snooze_minutes = 10;
    db.save_settings(&settings).unwrap();
    assert_eq!(db.get_settings().unwrap().snooze_minutes, 10);

    assert!(!db.is_reminder_fired("evt_1", "2026-12-02T09:00:00Z", 15).unwrap());
    db.mark_reminder_fired("evt_1", "2026-12-02T09:00:00Z", 15, "2026-12-02T08:45:00Z").unwrap();
    // Idempotent insert + dedup check per (event_id, instance_start, reminder_minutes)
    db.mark_reminder_fired("evt_1", "2026-12-02T09:00:00Z", 15, "2026-12-02T08:45:05Z").unwrap();
    assert!(db.is_reminder_fired("evt_1", "2026-12-02T09:00:00Z", 15).unwrap());
    assert!(!db.is_reminder_fired("evt_1", "2026-12-02T09:00:00Z", 30).unwrap());

    let s_id = db
        .insert_snoozed_reminder("evt_1", "2026-12-02T09:00:00Z", "2026-12-02T08:50:00Z")
        .unwrap();
    assert!(db.list_due_snoozed_reminders("2026-12-02T08:49:59Z").unwrap().is_empty());
    let due = db.list_due_snoozed_reminders("2026-12-02T08:50:00Z").unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].id, s_id);
    db.mark_snoozed_fired(&s_id).unwrap();
    assert!(db.list_due_snoozed_reminders("2026-12-02T08:55:00Z").unwrap().is_empty());
}

#[test]
fn db_atomic_remap_event_id_updates_all_referencing_tables() {
    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal_primary", "Kerja", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();

    let mut master = sample_event(
        "local_master_1",
        "cal_primary",
        "Standup Harian",
        "2026-12-02T02:00:00Z",
        "2026-12-02T02:30:00Z",
    );
    master.rrule = Some("FREQ=DAILY;COUNT=5".to_string());
    master.provenance = Provenance::Google;
    db.upsert_event(&master).unwrap();

    let mut exc = sample_event(
        "local_exc_1",
        "cal_primary",
        "Standup Khusus",
        "2026-12-03T03:00:00Z",
        "2026-12-03T03:30:00Z",
    );
    exc.recurring_event_id = Some("local_master_1".to_string());
    exc.original_start_time = Some("2026-12-03T02:00:00Z".to_string());
    exc.provenance = Provenance::Google;
    db.upsert_event(&exc).unwrap();

    db.mark_reminder_fired("local_master_1", "2026-12-02T02:00:00Z", 15, "2026-12-02T01:45:00Z").unwrap();
    db.insert_snoozed_reminder("local_master_1", "2026-12-02T02:00:00Z", "2026-12-02T01:50:00Z").unwrap();

    {
        let conn = db.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO sync_queue (id, txn_group_id, step_index, entity_type, entity_id, action, payload_json, status, created_at, updated_at)
             VALUES ('q1', 'grp1', 2, 'event', 'local_exc_1', 'reparent_exception', '{\"masterId\":\"local_master_1\",\"calendarId\":\"cal_primary\"}', 'pending', '2026-12-02T00:00:00Z', '2026-12-02T00:00:00Z')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO sync_conflicts (id, entity_type, entity_id, summary, local_snapshot_json, remote_snapshot_json, reason, status, created_at, expires_at)
             VALUES ('c1', 'event', 'local_master_1', 'Standup', '{}', '{}', 'etag', 'open', '2026-12-02T00:00:00Z', '2027-01-01T00:00:00Z')",
            [],
        ).unwrap();
    }

    db.remap_event_id("local_master_1", "google_evt_999").unwrap();

    assert!(db.get_event("local_master_1").unwrap().is_none());
    assert!(db.get_event("google_evt_999").unwrap().is_some());
    assert_eq!(
        db.get_event("local_exc_1").unwrap().unwrap().recurring_event_id.as_deref(),
        Some("google_evt_999")
    );
    assert!(db.is_reminder_fired("google_evt_999", "2026-12-02T02:00:00Z", 15).unwrap());

    let due = db.list_due_snoozed_reminders("2026-12-02T01:55:00Z").unwrap();
    assert_eq!(due[0].event_id, "google_evt_999");

    let conn = db.conn.lock().unwrap();
    let payload: String = conn
        .query_row("SELECT payload_json FROM sync_queue WHERE id = 'q1'", [], |r| r.get(0))
        .unwrap();
    assert!(payload.contains("\"google_evt_999\""));
    let conflict_eid: String = conn
        .query_row("SELECT entity_id FROM sync_conflicts WHERE id = 'c1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(conflict_eid, "google_evt_999");
}

#[test]
fn recurrence_reminders_exact_google_calendar_parity() {
    let cal_kuliah = sample_calendar(
        "cal_kuliah",
        "Kuliah",
        vec![
            ReminderRule { method: ReminderMethod::Popup, minutes: 30 },
            ReminderRule { method: ReminderMethod::Popup, minutes: 10 },
        ],
        vec![ReminderRule { method: ReminderMethod::Popup, minutes: 540 }],
    );
    let cal_event = sample_calendar(
        "cal_event",
        "Event",
        vec![
            ReminderRule { method: ReminderMethod::Popup, minutes: 1440 },
            ReminderRule { method: ReminderMethod::Popup, minutes: 120 },
            ReminderRule { method: ReminderMethod::Popup, minutes: 15 },
        ],
        vec![ReminderRule { method: ReminderMethod::Popup, minutes: 900 }],
    );

    // 1. Kuliah vs Event inheritance
    let ev_kuliah = sample_event("e1", "cal_kuliah", "Algoritma", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z");
    assert_eq!(resolve_effective_reminders(&ev_kuliah, Some(&cal_kuliah)), cal_kuliah.default_reminders);

    let ev_event = sample_event("e2", "cal_event", "Konferensi", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z");
    assert_eq!(resolve_effective_reminders(&ev_event, Some(&cal_event)), cal_event.default_reminders);

    // 2. use_default_reminders=false with empty overrides stays strictly silent (NO fallback!)
    let mut ev_silent = sample_event("e3", "cal_kuliah", "Hari Libur", "2026-12-02", "2026-12-03");
    ev_silent.is_all_day = true;
    ev_silent.use_default_reminders = false;
    ev_silent.reminders_overrides = vec![];
    assert!(resolve_effective_reminders(&ev_silent, Some(&cal_kuliah)).is_empty());
    assert!(resolve_popup_triggers(&ev_silent, Some(&cal_kuliah), "2026-12-02", chrono_tz::Asia::Jakarta).is_empty());

    // 3. Declined RSVP & Cancelled status silence all reminders
    let mut ev_declined = ev_event.clone();
    ev_declined.self_rsvp = RsvpStatus::Declined;
    assert!(resolve_effective_reminders(&ev_declined, Some(&cal_event)).is_empty());

    let mut ev_cancelled = ev_event.clone();
    ev_cancelled.status = EventStatus::Cancelled;
    assert!(resolve_effective_reminders(&ev_cancelled, Some(&cal_event)).is_empty());

    // 4. Popup vs Email filtering + All-day local midnight calculation (900m before 2026-12-02 00:00 Jakarta = 2026-12-01 09:00 Jakarta = 2026-12-01T02:00:00Z)
    let mut ev_mixed = ev_event.clone();
    ev_mixed.use_default_reminders = false;
    ev_mixed.reminders_overrides = vec![
        ReminderRule { method: ReminderMethod::Email, minutes: 1440 },
        ReminderRule { method: ReminderMethod::Popup, minutes: 30 },
        ReminderRule { method: ReminderMethod::Popup, minutes: 10 },
    ];
    let triggers = resolve_popup_triggers(&ev_mixed, Some(&cal_event), "2026-12-02T09:00:00Z", chrono_tz::Asia::Jakarta);
    assert_eq!(triggers.len(), 2);
    assert_eq!(triggers[0].reminder_minutes, 30);
    assert_eq!(triggers[0].fire_at, Utc.with_ymd_and_hms(2026, 12, 2, 8, 30, 0).unwrap());
    assert_eq!(triggers[1].reminder_minutes, 10);

    let mut ev_allday_default = sample_event("e4", "cal_event", "Festival", "2026-12-02", "2026-12-03");
    ev_allday_default.is_all_day = true;
    let allday_triggers = resolve_popup_triggers(&ev_allday_default, Some(&cal_event), "2026-12-02", chrono_tz::Asia::Jakarta);
    assert_eq!(allday_triggers.len(), 1);
    assert_eq!(allday_triggers[0].reminder_minutes, 900);
    assert_eq!(allday_triggers[0].fire_at, Utc.with_ymd_and_hms(2026, 12, 1, 2, 0, 0).unwrap());

    // 5. Validation limits (max 5 rules, max 40320 mins, deduplication)
    assert!(validate_reminders(&vec![
        ReminderRule { method: ReminderMethod::Popup, minutes: 5 },
        ReminderRule { method: ReminderMethod::Popup, minutes: 5 },
        ReminderRule { method: ReminderMethod::Email, minutes: 60 },
    ]).unwrap().len() == 2);

    assert!(validate_reminders(&vec![
        ReminderRule { method: ReminderMethod::Popup, minutes: 1 }; 6
    ]).is_err());

    assert!(validate_reminders(&vec![
        ReminderRule { method: ReminderMethod::Popup, minutes: 40_321 }
    ]).is_err());
}

#[test]
fn recurrence_meeting_url_extraction_priority_and_providers() {
    let (url, prov) = extract_meeting_url(
        None,
        Some(r#"{"entryPoints":[{"entryPointType":"video","uri":"https://meet.google.com/xyz-abcd-efg"}]}"#),
        "https://zoom.us/j/12345",
        "",
    );
    assert_eq!(url.as_deref(), Some("https://meet.google.com/xyz-abcd-efg"));
    assert_eq!(prov, Some(MeetingProvider::Meet));

    let (url2, prov2) = extract_meeting_url(
        None,
        None,
        "",
        "Join here (https://us02web.zoom.us/j/99887766?pwd=abc).",
    );
    assert_eq!(url2.as_deref(), Some("https://us02web.zoom.us/j/99887766?pwd=abc"));
    assert_eq!(prov2, Some(MeetingProvider::Zoom));

    let (url3, prov3) = extract_meeting_url(
        None,
        None,
        "https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc,",
        "",
    );
    assert_eq!(url3.as_deref(), Some("https://teams.microsoft.com/l/meetup-join/19%3ameeting_abc"));
    assert_eq!(prov3, Some(MeetingProvider::Teams));

    let (url4, prov4) = extract_meeting_url(None, None, "", "Voice chat https://discord.gg/abcXYZ");
    assert_eq!(url4.as_deref(), Some("https://discord.gg/abcXYZ"));
    assert_eq!(prov4, Some(MeetingProvider::Discord));
    assert_eq!(infer_platform_label(url4.as_deref().unwrap(), prov4.unwrap()), "Join Discord");

    let (url5, prov5) = extract_meeting_url(None, None, "https://meet.jit.si/KelasPagi", "");
    assert_eq!(prov5, Some(MeetingProvider::Jitsi));
    assert_eq!(infer_platform_label(url5.as_deref().unwrap(), prov5.unwrap()), "Join Jitsi");

    let (url6, prov6) = extract_meeting_url(Some("https://bbb.kampus.id/r/123"), None, "", "");
    assert_eq!(prov6, Some(MeetingProvider::Other));
    assert_eq!(infer_platform_label(url6.as_deref().unwrap(), prov6.unwrap()), "Join Kampus");
}

#[test]
fn recurrence_expander_handles_dst_exdate_rdate_and_rescheduled_exceptions() {
    let cal = sample_calendar("cal_ny", "NY", vec![ReminderRule { method: ReminderMethod::Popup, minutes: 10 }], vec![]);
    let mut calendars = HashMap::new();
    calendars.insert(cal.id.clone(), cal);

    // 2026-03-08 is US Spring Forward (02:00 EST -> 03:00 EDT).
    // 09:00 EST on Mar 7 = 14:00Z. 09:00 EDT on Mar 8 = 13:00Z.
    let mut master = sample_event(
        "m_dst",
        "cal_ny",
        "Daily Standup",
        "2026-03-07T14:00:00Z",
        "2026-03-07T14:30:00Z",
    );
    master.start_tz = "America/New_York".to_string();
    master.end_tz = "America/New_York".to_string();
    master.rrule = Some("FREQ=DAILY;COUNT=4".to_string());
    // Exclude Mar 8 occurrence, add extra RDATE on Mar 11 13:00Z
    master.exdate = vec!["2026-03-08T13:00:00Z".to_string()];
    master.rdate = vec!["2026-03-11T13:00:00Z".to_string()];

    // Cancelled exception on Mar 9
    let mut exc_cancel = sample_event(
        "exc_cancel",
        "cal_ny",
        "Daily Standup",
        "2026-03-09T13:00:00Z",
        "2026-03-09T13:30:00Z",
    );
    exc_cancel.recurring_event_id = Some("m_dst".to_string());
    exc_cancel.original_start_time = Some("2026-03-09T13:00:00Z".to_string());
    exc_cancel.status = EventStatus::Cancelled;

    // Exception from BEFORE window (Mar 6) rescheduled INTO window (Mar 10 15:00Z)
    let mut exc_moved_in = sample_event(
        "exc_moved",
        "cal_ny",
        "Rescheduled Standup",
        "2026-03-10T15:00:00Z",
        "2026-03-10T15:30:00Z",
    );
    exc_moved_in.recurring_event_id = Some("m_dst".to_string());
    exc_moved_in.original_start_time = Some("2026-03-06T14:00:00Z".to_string());

    let instances = expand_events(
        &[master],
        &[exc_cancel, exc_moved_in],
        &calendars,
        Utc.with_ymd_and_hms(2026, 3, 7, 0, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 3, 12, 0, 0, 0).unwrap(),
        chrono_tz::America::New_York,
    );

    let starts: Vec<(&str, &str)> = instances
        .iter()
        .map(|i| (i.start_at.as_str(), i.summary.as_str()))
        .collect();
    assert_eq!(
        starts,
        vec![
            ("2026-03-07T14:00:00Z", "Daily Standup"),
            ("2026-03-10T13:00:00Z", "Daily Standup"),
            ("2026-03-10T15:00:00Z", "Rescheduled Standup"),
            ("2026-03-11T13:00:00Z", "Daily Standup"),
        ]
    );
}

#[test]
fn recurrence_splitter_offline_this_and_following_creates_chained_queue_and_enforces_permissions() {
    let mut master = sample_event(
        "google_master_1",
        "cal_primary",
        "Weekly Sync",
        "2026-12-01T02:00:00Z",
        "2026-12-01T03:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.rrule = Some("FREQ=WEEKLY;COUNT=5".to_string());
    master.etag = Some("\"etag_m\"".to_string());

    let mut future_exc = sample_event(
        "google_exc_future",
        "cal_primary",
        "Weekly Sync (Special)",
        "2026-12-22T04:00:00Z",
        "2026-12-22T05:00:00Z",
    );
    future_exc.provenance = Provenance::Google;
    future_exc.recurring_event_id = Some("google_master_1".to_string());
    future_exc.original_start_time = Some("2026-12-22T02:00:00Z".to_string());

    // Split at occurrence #3 (2026-12-15T02:00:00Z)
    let update_input = UpdateEventInput {
        event_id: "google_master_1".to_string(),
        scope: EditScope::ThisAndFollowing,
        instance_start: Some("2026-12-15T02:00:00Z".to_string()),
        calendar_id: None,
        summary: Some("Weekly Sync v2".to_string()),
        description: None,
        location: None,
        start_at: Some("2026-12-15T03:00:00Z".to_string()),
        end_at: Some("2026-12-15T04:00:00Z".to_string()),
        start_tz: None,
        end_tz: None,
        is_all_day: None,
        color_id: None,
        clear_color_id: None,
        rrule: None,
        clear_rrule: None,
        use_default_reminders: None,
        reminders_overrides: None,
        attendees: None,
        create_meet: Some(true),
        send_updates: Some(SendUpdates::All),
        visibility: None,
        transparency: None,
    };

    let plan = plan_event_update(
        &master,
        None,
        &[future_exc],
        &update_input,
        "2026-12-10T00:00:00Z",
    )
    .unwrap();

    assert_eq!(plan.queue_ops.len(), 3);
    assert_eq!(plan.queue_ops[0].step_index, 0);
    assert_eq!(plan.queue_ops[0].action, SyncQueueAction::Patch);
    assert_eq!(plan.queue_ops[0].entity_id, "google_master_1");

    assert_eq!(plan.queue_ops[1].step_index, 1);
    assert_eq!(plan.queue_ops[1].action, SyncQueueAction::Create);
    assert!(plan.queue_ops[1].entity_id.starts_with("local_"));

    assert_eq!(plan.queue_ops[2].step_index, 2);
    assert_eq!(plan.queue_ops[2].action, SyncQueueAction::ReparentException);
    assert_eq!(plan.queue_ops[2].entity_id, "google_exc_future");
    assert_eq!(plan.queue_ops[0].txn_group_id, plan.queue_ops[1].txn_group_id);
    assert_eq!(plan.queue_ops[1].txn_group_id, plan.queue_ops[2].txn_group_id);

    // Check old master truncated to UNTIL=20261215T015959Z and new master got COUNT=3 (5 - 2 prior)
    let updated_old = plan.upsert_events.iter().find(|e| e.id == "google_master_1").unwrap();
    assert_eq!(updated_old.rrule.as_deref(), Some("FREQ=WEEKLY;UNTIL=20261215T015959Z"));

    let new_master = plan.upsert_events.iter().find(|e| e.id == plan.queue_ops[1].entity_id).unwrap();
    assert_eq!(new_master.rrule.as_deref(), Some("FREQ=WEEKLY;COUNT=3"));
    assert_eq!(new_master.summary, "Weekly Sync v2");
    assert!(new_master.pending_meet);

    let reparented = plan.upsert_events.iter().find(|e| e.id == "google_exc_future").unwrap();
    assert_eq!(reparented.recurring_event_id.as_deref(), Some(new_master.id.as_str()));
    assert_eq!(reparented.original_start_time.as_deref(), Some("2026-12-22T03:00:00Z"));

    // Permission guard: non-organizer & !guests_can_modify cannot alter schedule/summary, only RSVP/color/reminders
    let mut guest_ev = sample_event("guest_ev", "cal_primary", "Invited", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z");
    guest_ev.is_organizer = false;
    guest_ev.guests_can_modify = false;
    let blocked = plan_event_update(
        &guest_ev,
        None,
        &[],
        &UpdateEventInput {
            event_id: "guest_ev".to_string(),
            scope: EditScope::All,
            instance_start: None,
            calendar_id: None,
            summary: Some("Hacked".to_string()),
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-02T00:00:00Z",
    );
    assert!(blocked.is_err());

    let allowed_rsvp = plan_event_rsvp(
        &guest_ev,
        None,
        None,
        RsvpStatus::Tentative,
        EditScope::All,
        "2026-12-02T00:00:00Z",
    )
    .unwrap();
    assert_eq!(allowed_rsvp.upsert_events[0].self_rsvp, RsvpStatus::Tentative);

    let del_plan = plan_event_delete(
        &master,
        None,
        &[],
        EditScope::ThisAndFollowing,
        Some("2026-12-15T02:00:00Z"),
        None,
        "2026-12-10T00:00:00Z",
    )
    .unwrap();
    assert_eq!(del_plan.queue_ops.len(), 1);
    assert_eq!(del_plan.queue_ops[0].action, SyncQueueAction::Patch);
}

async fn spawn_mock_http_server<F, Fut>(handler: F) -> String
where
    F: Fn(String, String, String) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = (u16, String)> + Send,
{
    spawn_mock_http_server_with_headers(move |method, target, body, _headers| {
        handler(method, target, body)
    })
    .await
}

async fn spawn_mock_http_server_with_headers<F, Fut>(handler: F) -> String
where
    F: Fn(String, String, String, String) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = (u16, String)> + Send,
{
    spawn_mock_http_server_with_response_headers(move |method, target, body, headers| {
        let fut = handler(method, target, body, headers);
        async move {
            let (status, resp_body) = fut.await;
            (status, resp_body, String::new())
        }
    })
    .await
}

async fn spawn_mock_http_server_with_response_headers<F, Fut>(handler: F) -> String
where
    F: Fn(String, String, String, String) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = (u16, String, String)> + Send,
{
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let handler = std::sync::Arc::new(handler);

    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let handler = handler.clone();
            tokio::spawn(async move {
                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let mut header_end = None;
                let mut content_len = 0usize;

                loop {
                    let n = match socket.read(&mut tmp).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let hdr = String::from_utf8_lossy(&buf[..pos]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.eq_ignore_ascii_case("content-length") {
                                        content_len = v.trim().parse().unwrap_or(0);
                                    }
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if buf.len() >= end + content_len {
                            break;
                        }
                    }
                }

                let end = header_end.unwrap_or(buf.len());
                let hdr_str = String::from_utf8_lossy(&buf[..end]).to_string();
                let first_line = hdr_str.lines().next().unwrap_or("");
                let mut parts = first_line.split_whitespace();
                let method = parts.next().unwrap_or("GET").to_string();
                let target = parts.next().unwrap_or("/").to_string();
                let body = String::from_utf8_lossy(&buf[end..]).to_string();

                let (status, resp_body, extra_headers) =
                    handler(method, target, body, hdr_str).await;
                let reason = match status {
                    200 => "OK",
                    201 => "Created",
                    204 => "No Content",
                    400 => "Bad Request",
                    404 => "Not Found",
                    409 => "Conflict",
                    410 => "Gone",
                    412 => "Precondition Failed",
                    429 => "Too Many Requests",
                    500 => "Internal Server Error",
                    _ => "OK",
                };
                let resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = socket.write_all(resp.as_bytes()).await;
            });
        }
    });

    format!("http://127.0.0.1:{}", addr.port())
}

#[tokio::test]
async fn google_oauth_pkce_silent_refresh_and_invalid_grant_degradation() {
    let (verifier, challenge) = generate_pkce_pair();
    assert!(verifier.len() >= 43);
    assert!(!challenge.contains('='));

    let store = MemoryCredentialStore::default();
    save_client_credentials(&store, "1234567890-client.apps.googleusercontent.com", "secret-xyz").unwrap();

    let status = load_oauth_status(&store).unwrap();
    assert!(status.has_client_credentials);
    assert_eq!(status.state, OAuthConnectionState::Disconnected);

    let mode = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    let mode_c = mode.clone();
    let base = spawn_mock_http_server(move |_method, _target, body| {
        let mode_c = mode_c.clone();
        async move {
            assert!(body.contains("refresh_token"));
            if mode_c.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                (200, r#"{"access_token":"fresh_tok_1","expires_in":3600,"token_type":"Bearer"}"#.to_string())
            } else {
                (400, r#"{"error":"invalid_grant","error_description":"Token has been revoked."}"#.to_string())
            }
        }
    }).await;

    let expired_tokens = StoredOAuthTokens {
        access_token: "stale_tok".to_string(),
        refresh_token: Some("refresh_tok_abc".to_string()),
        expires_at: "2020-01-01T00:00:00Z".to_string(),
        account_email: Some("user@gmail.com".to_string()),
        account_name: Some("User".to_string()),
        expired: false,
    };
    save_oauth_tokens(&store, &expired_tokens).unwrap();

    let http = reqwest::Client::new();
    let res = ensure_valid_access_token(&http, &store, &format!("{base}/token")).await.unwrap();
    assert_eq!(res, AuthTokenOutcome::Valid("fresh_tok_1".to_string()));

    // Force expiry + invalid_grant
    let mut tok2 = expired_tokens.clone();
    tok2.access_token = "stale_again".to_string();
    save_oauth_tokens(&store, &tok2).unwrap();
    mode.store(1, std::sync::atomic::Ordering::SeqCst);

    let res2 = ensure_valid_access_token(&http, &store, &format!("{base}/token")).await.unwrap();
    assert!(matches!(res2, AuthTokenOutcome::InvalidGrant(_)));
    let st_after = load_oauth_status(&store).unwrap();
    assert_eq!(st_after.state, OAuthConnectionState::Expired);
}

#[tokio::test]
async fn google_sync_flushes_chained_split_series_and_remaps_ids_before_reparent() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google_1", "Kerja", vec![], vec![]);
    cal.provenance = Provenance::Google;
    cal.is_primary = true;
    db.upsert_calendar(&cal).unwrap();

    let mut master = sample_event("g_master_1", "cal_google_1", "Standup", "2026-12-01T02:00:00Z", "2026-12-01T02:30:00Z");
    master.provenance = Provenance::Google;
    master.rrule = Some("FREQ=WEEKLY;COUNT=5".to_string());
    db.upsert_event(&master).unwrap();

    let mut future_exc = sample_event("g_exc_future", "cal_google_1", "Standup Khusus", "2026-12-22T04:00:00Z", "2026-12-22T04:30:00Z");
    future_exc.provenance = Provenance::Google;
    future_exc.recurring_event_id = Some("g_master_1".to_string());
    future_exc.original_start_time = Some("2026-12-22T02:00:00Z".to_string());
    db.upsert_event(&future_exc).unwrap();

    let plan = plan_event_update(
        &master,
        None,
        &[future_exc],
        &UpdateEventInput {
            event_id: "g_master_1".to_string(),
            scope: EditScope::ThisAndFollowing,
            instance_start: Some("2026-12-15T02:00:00Z".to_string()),
            calendar_id: None,
            summary: Some("Standup Baru".to_string()),
            description: None,
            location: None,
            start_at: Some("2026-12-15T03:00:00Z".to_string()),
            end_at: Some("2026-12-15T03:30:00Z".to_string()),
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: Some(true),
            send_updates: Some(SendUpdates::All),
            visibility: None,
            transparency: None,
        },
        "2026-12-10T00:00:00Z",
    ).unwrap();
    db.apply_split_plan(&plan).unwrap();

    let recorded_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String, String)>::new()));
    let calls_c = recorded_calls.clone();

    let base = spawn_mock_http_server(move |method, target, body| {
        let calls_c = calls_c.clone();
        async move {
            calls_c.lock().unwrap().push((method.clone(), target.clone(), body.clone()));
            if method == "PATCH" && target.contains("/events/g_master_1") {
                (200, r#"{"id":"g_master_1","etag":"\"e1\"","summary":"Standup","status":"confirmed","start":{"dateTime":"2026-12-01T02:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-01T02:30:00Z","timeZone":"Asia/Jakarta"},"recurrence":["RRULE:FREQ=WEEKLY;UNTIL=20261215T015959Z"],"updated":"2026-12-10T00:01:00Z"}"#.to_string())
            } else if method == "POST" && target.contains("/calendars/cal_google_1/events") {
                assert!(target.contains("conferenceDataVersion=1"));
                assert!(target.contains("sendUpdates=all"));
                (200, r#"{"id":"google_new_master_777","etag":"\"e2\"","summary":"Standup Baru","status":"confirmed","start":{"dateTime":"2026-12-15T03:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-15T03:30:00Z","timeZone":"Asia/Jakarta"},"recurrence":["RRULE:FREQ=WEEKLY;COUNT=3"],"hangoutLink":"https://meet.google.com/new-meet-777","updated":"2026-12-10T00:01:01Z"}"#.to_string())
            } else if method == "PATCH" && target.contains("google_new_master_777_20261222T030000Z") {
                // Step 2 ReparentException patches the new master's instance ID after Step 1 remaps local_* -> google_new_master_777
                (200, r#"{"id":"google_exc_reparented","etag":"\"e3\"","summary":"Standup Khusus","status":"confirmed","recurringEventId":"google_new_master_777","originalStartTime":{"dateTime":"2026-12-22T03:00:00Z","timeZone":"Asia/Jakarta"},"start":{"dateTime":"2026-12-22T04:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-22T04:30:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-10T00:01:02Z"}"#.to_string())
            } else if target.contains("/calendarList") {
                (200, r##"{"items":[{"id":"cal_google_1","summary":"Kerja","timeZone":"Asia/Jakarta","accessRole":"owner","primary":true,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
            } else if target.contains("/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[],"nextSyncToken":"tok_sync_1"}"#.to_string())
            }
        }
    }).await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );

    engine.flush_queue("tok_ok", Utc::now()).await.unwrap();
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);

    let new_m = db.get_event("google_new_master_777").unwrap().expect("remapped master");
    assert_eq!(new_m.conference_url.as_deref(), Some("https://meet.google.com/new-meet-777"));
    assert!(!new_m.pending_meet);
    assert!(new_m.pending_send_updates.is_none());

    let calls = recorded_calls.lock().unwrap();
    assert!(calls.len() >= 3);
}

#[tokio::test]
async fn google_sync_selected_only_410_resync_and_lww_conflict_capture_restore() {
    let db = Db::open_in_memory().unwrap();
    let mut cal_sel = sample_calendar("cal_sel", "Selected", vec![], vec![]);
    cal_sel.provenance = Provenance::Google;
    cal_sel.is_selected = true;
    cal_sel.sync_token = Some("expired_sync_tok".to_string());
    db.upsert_calendar(&cal_sel).unwrap();

    let mut cal_unsel = sample_calendar("cal_unsel", "Unselected", vec![], vec![]);
    cal_unsel.provenance = Provenance::Google;
    cal_unsel.is_selected = false;
    db.upsert_calendar(&cal_unsel).unwrap();

    let mut ev_conflict = sample_event("g_ev_conflict", "cal_sel", "Local Title", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z");
    ev_conflict.provenance = Provenance::Google;
    ev_conflict.etag = Some("\"old_etag\"".to_string());
    db.upsert_event(&ev_conflict).unwrap();

    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_conf".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "g_ev_conflict".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "calendarId": "cal_sel",
            "event": ev_conflict,
            "expectedEtag": "\"old_etag\""
        }).to_string(),
    }]).unwrap();

    // Unrelated group that fails with 500 -> should be backed off without blocking other operations
    let mut ev_fail = sample_event("g_ev_fail", "cal_sel", "Fail Event", "2026-12-02T11:00:00Z", "2026-12-02T12:00:00Z");
    ev_fail.provenance = Provenance::Google;
    db.upsert_event(&ev_fail).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_fail".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "g_ev_fail".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({ "calendarId": "cal_sel", "event": ev_fail }).to_string(),
    }]).unwrap();

    let patch_attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let patch_attempts_c = patch_attempts.clone();
    let base = spawn_mock_http_server_with_headers(move |method, target, _body, hdrs| {
        let patch_attempts_c = patch_attempts_c.clone();
        async move {
            assert!(!target.contains("cal_unsel"), "unselected calendar must NOT be synced");
            if method == "PATCH" && target.contains("g_ev_conflict") {
                patch_attempts_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if hdrs.to_ascii_lowercase().contains("if-match:") {
                    (412, r#"{"error":{"code":412,"message":"Precondition Failed"}}"#.to_string())
                } else {
                    (200, r#"{"id":"g_ev_conflict","etag":"\"force_etag_2\"","summary":"Local Title","status":"confirmed","start":{"dateTime":"2026-12-02T09:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-02T10:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-02T08:05:00Z"}"#.to_string())
                }
            } else if method == "PATCH" && target.contains("g_ev_fail") {
                (500, r#"{"error":{"code":500}}"#.to_string())
            } else if method == "GET" && target.contains("syncToken=expired_sync_tok") {
                (410, r#"{"error":{"code":410,"message":"Sync token invalid"}}"#.to_string())
            } else if method == "GET" && target.contains("/calendars/cal_sel/events") {
                (200, r#"{"items":[],"nextSyncToken":"fresh_sync_tok_99"}"#.to_string())
            } else if target.contains("/calendarList") {
                (200, r##"{"items":[{"id":"cal_sel","summary":"Selected","timeZone":"Asia/Jakarta","accessRole":"owner","primary":true,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"cal_unsel","summary":"Unselected","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    }).await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );

    engine.flush_queue("tok_ok", Utc::now()).await.unwrap();
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();

    // 410 Gone triggered clean resync and saved fresh_sync_tok_99
    let updated_cal = db.get_calendar("cal_sel").unwrap().unwrap();
    assert_eq!(updated_cal.sync_token.as_deref(), Some("fresh_sync_tok_99"));
    assert!(!db.get_calendar("cal_unsel").unwrap().unwrap().is_selected);

    // 412 triggered silent force-push (without If-Match): local title won, etag updated, 0 conflicts!
    assert_eq!(patch_attempts.load(std::sync::atomic::Ordering::SeqCst), 2);
    let after_force = db.get_event("g_ev_conflict").unwrap().unwrap();
    assert_eq!(after_force.summary, "Local Title");
    assert_eq!(after_force.etag.as_deref(), Some("\"force_etag_2\""));
    assert!(db.list_conflicts(false).unwrap().is_empty());

    // Backoff recorded on grp_fail without blocking force-push
    assert_eq!(db.count_pending_sync_ops().unwrap(), 1);

    // Manual conflict capture + 1-click restore + dismiss still work when explicitly inserted
    let manual_c = db.insert_conflict(
        ConflictEntityType::Event,
        "g_ev_conflict",
        "Manual Conflict",
        &serde_json::to_string(&ev_conflict).unwrap(),
        "{}",
        "manual",
        Utc::now(),
    ).unwrap();
    restore_conflict(&db, &manual_c.id).unwrap();
    let restored = db.get_event("g_ev_conflict").unwrap().unwrap();
    assert_eq!(restored.summary, "Local Title");
    assert_eq!(restored.etag.as_deref(), Some("\"force_etag_2\""));
    assert_eq!(db.count_open_conflicts().unwrap(), 0);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 2);

    // Dismiss flow check
    let c2 = db.insert_conflict(
        ConflictEntityType::Event,
        "g_ev_conflict",
        "Test",
        "{}",
        "{}",
        "test",
        Utc::now(),
    ).unwrap();
    dismiss_conflict(&db, &c2.id).unwrap();
    assert_eq!(db.count_open_conflicts().unwrap(), 0);
}

#[test]
fn google_migrate_wipes_demo_prompts_local_and_migrates_atomically() {
    let db = Db::open_in_memory().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 8, 0, 0).unwrap();
    db.ensure_demo_seed_if_empty(now).unwrap();

    // User creates non-subcalendar local container, local master + local exception, and local task
    let local_cal = sample_calendar("local_default_cal", "Catatan Lokal", vec![], vec![]);
    db.upsert_calendar(&local_cal).unwrap();
    let mut local_master = sample_event("local_m_1", "local_default_cal", "Rutin Lokal", "2026-12-03T02:00:00Z", "2026-12-03T03:00:00Z");
    local_master.rrule = Some("FREQ=DAILY;COUNT=3".to_string());
    db.upsert_event(&local_master).unwrap();
    let mut local_exc = sample_event("local_e_1", "local_default_cal", "Rutin Khusus", "2026-12-04T04:00:00Z", "2026-12-04T05:00:00Z");
    local_exc.recurring_event_id = Some("local_m_1".to_string());
    local_exc.original_start_time = Some("2026-12-04T02:00:00Z".to_string());
    db.upsert_event(&local_exc).unwrap();

    let local_tl = TaskListRecord {
        id: "local_tl_1".to_string(),
        title: "List Lokal".to_string(),
        is_default: false,
        provenance: Provenance::Local,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    };
    db.upsert_task_list(&local_tl).unwrap();
    db.upsert_task(&TaskRecord {
        id: "local_t_1".to_string(),
        task_list_id: "local_tl_1".to_string(),
        title: "Tugas Lokal".to_string(),
        notes: String::new(),
        due_date: Some("2026-12-03".to_string()),
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "0001".to_string(),
        parent_task_id: None,
        provenance: Provenance::Local,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    }).unwrap();

    // Primary Google calendar & default Google task list synced on sign-in
    let mut g_cal = sample_calendar("primary_google", "user@gmail.com", vec![], vec![]);
    g_cal.provenance = Provenance::Google;
    g_cal.is_primary = true;
    db.upsert_calendar(&g_cal).unwrap();
    db.upsert_task_list(&TaskListRecord {
        id: "google_tl_default".to_string(),
        title: "My Tasks".to_string(),
        is_default: true,
        provenance: Provenance::Google,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    }).unwrap();

    let prompt = handle_post_signin_demo_and_migration(&db, "user@gmail.com", "My Tasks")
        .unwrap()
        .expect("should prompt local migration");
    assert_eq!(prompt.local_events_count, 2);
    assert_eq!(prompt.local_tasks_count, 1);

    // Demo calendars & events were wiped cleanly
    assert!(db.get_calendar("demo_cal_kuliah").unwrap().is_none());
    assert!(db.get_event("demo_evt_meet_sync").unwrap().is_none());

    let migrated = migrate_local_to_google(&db).unwrap();
    assert_eq!(migrated.migrated_events, 2);
    assert_eq!(migrated.migrated_tasks, 1);

    assert_eq!(db.get_event("local_m_1").unwrap().unwrap().calendar_id, "primary_google");
    assert_eq!(db.get_event("local_m_1").unwrap().unwrap().provenance, Provenance::Google);
    assert_eq!(db.get_task("local_t_1").unwrap().unwrap().task_list_id, "google_tl_default");

    let ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 3);
    // Master event queued BEFORE exception event in the same txn_group
    let master_pos = ops.iter().position(|o| o.entity_id == "local_m_1").unwrap();
    let exc_pos = ops.iter().position(|o| o.entity_id == "local_e_1").unwrap();
    assert!(master_pos < exc_pos);

    // Verify discard_local_data on a fresh local item
    let local_cal2 = sample_calendar("local_cal_2", "Temp", vec![], vec![]);
    db.upsert_calendar(&local_cal2).unwrap();
    db.upsert_event(&sample_event("local_tmp_ev", "local_cal_2", "Temp", "2026-12-03T02:00:00Z", "2026-12-03T03:00:00Z")).unwrap();
    let disc = discard_local_data(&db).unwrap();
    assert_eq!(disc.discarded_events, 1);
    assert!(db.get_event("local_tmp_ev").unwrap().is_none());
}

#[test]
fn google_demo_wipe_preserves_local_items_inside_demo_containers_and_remap_task_id() {
    let db = Db::open_in_memory().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 8, 0, 0).unwrap();
    db.ensure_demo_seed_if_empty(now).unwrap();

    // User created a local event inside demo_cal_kuliah and a local task inside demo_tl_default
    let local_ev = sample_event(
        "local_user_evt",
        "demo_cal_kuliah",
        "Acara Buatan User",
        "2026-12-03T05:00:00Z",
        "2026-12-03T06:00:00Z",
    );
    db.upsert_event(&local_ev).unwrap();
    db.upsert_task(&TaskRecord {
        id: "local_user_task".to_string(),
        task_list_id: "demo_tl_default".to_string(),
        title: "Tugas Buatan User".to_string(),
        notes: String::new(),
        due_date: Some("2026-12-03".to_string()),
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "0010".to_string(),
        parent_task_id: None,
        provenance: Provenance::Local,
        updated_at: "2026-12-02T08:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();

    let mut g_cal = sample_calendar("g_primary", "me@gmail.com", vec![], vec![]);
    g_cal.provenance = Provenance::Google;
    g_cal.is_primary = true;
    db.upsert_calendar(&g_cal).unwrap();
    db.upsert_task_list(&TaskListRecord {
        id: "g_tl".to_string(),
        title: "My Tasks".to_string(),
        is_default: true,
        provenance: Provenance::Google,
        updated_at: "2026-12-02T08:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();

    // Wiping demo MUST NOT cascade-delete local_user_evt or local_user_task
    let prompt = handle_post_signin_demo_and_migration(&db, "me@gmail.com", "My Tasks")
        .unwrap()
        .expect("local items preserved");
    assert_eq!(prompt.local_events_count, 1);
    assert_eq!(prompt.local_tasks_count, 1);
    assert!(db.get_event("local_user_evt").unwrap().is_some());
    assert!(db.get_task("local_user_task").unwrap().is_some());

    let mig = migrate_local_to_google(&db).unwrap();
    assert_eq!(mig.migrated_events, 1);
    assert_eq!(mig.migrated_tasks, 1);

    // Atomic remap_task_id updates tasks, queue, and conflicts
    db.remap_task_id("local_user_task", "google_task_888").unwrap();
    assert!(db.get_task("local_user_task").unwrap().is_none());
    assert_eq!(db.get_task("google_task_888").unwrap().unwrap().title, "Tugas Buatan User");
}

#[test]
fn recurrence_bounded_infinite_all_day_and_pull_lww_conflict_prune() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_1", "Kerja", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    // Infinite all-day daily event
    let mut allday_rec = sample_event("allday_inf", "cal_1", "Daily Note", "2026-12-01", "2026-12-02");
    allday_rec.is_all_day = true;
    allday_rec.rrule = Some("FREQ=DAILY".to_string());
    allday_rec.provenance = Provenance::Google;
    db.upsert_event(&allday_rec).unwrap();

    let mut cals = HashMap::new();
    cals.insert(cal.id.clone(), cal);
    // 2026-12-01 00:00 WIB .. 2026-12-05 00:00 WIB == 2026-11-30T17:00Z .. 2026-12-04T17:00Z
    let insts = expand_events(
        &[allday_rec.clone()],
        &[],
        &cals,
        Utc.with_ymd_and_hms(2026, 11, 30, 17, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 12, 4, 17, 0, 0).unwrap(),
        chrono_tz::Asia::Jakarta,
    );
    assert_eq!(insts.len(), 4);
    assert_eq!(insts[0].start_at, "2026-12-01");
    assert_eq!(insts[3].start_at, "2026-12-04");

    // Pull protection: while offline edit is queued, even newer remote change is skipped with 0 conflicts
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "g_pull_lww".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "allday_inf".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: "{}".to_string(),
    }])
    .unwrap();

    let mut remote_newer = allday_rec;
    remote_newer.summary = "Remote Updated Daily Note".to_string();
    remote_newer.updated_at = "2026-12-10T00:00:00Z".to_string();

    let now = Utc.with_ymd_and_hms(2026, 12, 10, 1, 0, 0).unwrap();
    let applied_while_queued =
        apply_pulled_event_with_lww_check(&db, remote_newer.clone(), now).unwrap();
    assert!(!applied_while_queued);
    assert_eq!(db.get_event("allday_inf").unwrap().unwrap().summary, "Daily Note");
    assert_eq!(db.count_open_conflicts().unwrap(), 0);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 1);

    // Once queue drains, remote update applies cleanly
    db.delete_sync_ops_for_entity(SyncQueueEntity::Event, "allday_inf").unwrap();
    let applied_after_drain = apply_pulled_event_with_lww_check(&db, remote_newer, now).unwrap();
    assert!(applied_after_drain);
    assert_eq!(
        db.get_event("allday_inf").unwrap().unwrap().summary,
        "Remote Updated Daily Note"
    );

    // Explicit conflict record expires after 31 days
    db.insert_conflict(
        ConflictEntityType::Event,
        "allday_inf",
        "Expired conflict",
        "{}",
        "{}",
        "test",
        now,
    )
    .unwrap();
    assert_eq!(db.count_open_conflicts().unwrap(), 1);
    let pruned = db
        .prune_expired_conflicts(&(now + chrono::Duration::days(31)).format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap();
    assert_eq!(pruned, 1);
    assert_eq!(db.count_open_conflicts().unwrap(), 0);
}

#[tokio::test]
async fn verifier_regression_blocked_txn_group_never_executes_subsequent_steps_and_empty_flush_returns_false() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_g", "Work", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut master = sample_event("g_m", "cal_g", "Series", "2026-12-01T02:00:00Z", "2026-12-01T03:00:00Z");
    master.provenance = Provenance::Google;
    master.rrule = Some("FREQ=DAILY;COUNT=5".to_string());
    db.upsert_event(&master).unwrap();

    let plan = plan_event_update(
        &master,
        None,
        &[],
        &UpdateEventInput {
            event_id: "g_m".to_string(),
            scope: EditScope::ThisAndFollowing,
            instance_start: Some("2026-12-03T02:00:00Z".to_string()),
            calendar_id: None,
            summary: Some("Split Series".to_string()),
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-02T00:00:00Z",
    )
    .unwrap();
    db.apply_split_plan(&plan).unwrap();

    let post_count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let post_c = post_count.clone();
    let base = spawn_mock_http_server(move |method, _target, _body| {
        let post_c = post_c.clone();
        async move {
            if method == "PATCH" {
                (400, r#"{"error":{"code":400,"message":"Bad Request"}}"#.to_string())
            } else {
                post_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                (200, r#"{"id":"should_never_happen"}"#.to_string())
            }
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );

    // Tick 1: Step 0 fails with 400 -> entire txn_group_id marked blocked, Step 1 does NOT execute.
    let changed1 = engine.flush_queue("tok", Utc::now()).await.unwrap();
    assert!(!changed1);
    assert_eq!(post_count.load(std::sync::atomic::Ordering::SeqCst), 0);
    // Tick 2: list_pending_sync_ops excludes blocked txn_group_id so Step 1 NEVER runs!
    assert!(db.list_pending_sync_ops().unwrap().is_empty());
    let changed2 = engine.flush_queue("tok", Utc::now()).await.unwrap();
    assert!(!changed2);
    assert_eq!(post_count.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[test]
fn verifier_regression_lww_preserves_newer_local_edits_parses_frac_secs_cleans_txn_group_and_checks_tasks() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_g", "Work", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut ev = sample_event("g_ev_lww", "cal_g", "Newer Local Edit", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z");
    ev.provenance = Provenance::Google;
    ev.updated_at = "2026-12-02T10:05:00Z".to_string();
    db.upsert_event(&ev).unwrap();

    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "grp_split_1".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "g_ev_lww".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: "{}".to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_split_1".to_string(),
            step_index: 1,
            entity_type: SyncQueueEntity::Event,
            entity_id: "local_orphan_step".to_string(),
            action: SyncQueueAction::Create,
            payload_json: "{}".to_string(),
        },
    ])
    .unwrap();

    // 1. Stale remote (10:00:00Z) MUST NOT overwrite queued local offline edit (10:05:00Z).
    let mut stale_remote = ev.clone();
    stale_remote.summary = "Stale Remote".to_string();
    stale_remote.updated_at = "2026-12-02T10:00:00Z".to_string();
    let applied = apply_pulled_event_with_lww_check(&db, stale_remote, Utc::now()).unwrap();
    assert!(!applied);
    assert_eq!(db.get_event("g_ev_lww").unwrap().unwrap().summary, "Newer Local Edit");
    assert_eq!(db.count_pending_sync_ops().unwrap(), 2);

    // 2. Even newer fractional-second remote (10:05:00.500Z > 10:05:00Z) MUST preserve queued local edit & whole txn_group!
    let mut frac_remote = ev.clone();
    frac_remote.summary = "Remote 500ms Newer".to_string();
    frac_remote.updated_at = "2026-12-02T10:05:00.500Z".to_string();
    let applied2 = apply_pulled_event_with_lww_check(&db, frac_remote.clone(), Utc::now()).unwrap();
    assert!(!applied2);
    assert_eq!(db.get_event("g_ev_lww").unwrap().unwrap().summary, "Newer Local Edit");
    assert_eq!(db.count_pending_sync_ops().unwrap(), 2);
    assert_eq!(db.count_open_conflicts().unwrap(), 0);

    // Once queue drains, subsequent pull applies remote update cleanly.
    db.delete_sync_txn_groups_for_entity(SyncQueueEntity::Event, "g_ev_lww").unwrap();
    let applied_after_drain = apply_pulled_event_with_lww_check(&db, frac_remote, Utc::now()).unwrap();
    assert!(applied_after_drain);
    assert_eq!(db.get_event("g_ev_lww").unwrap().unwrap().summary, "Remote 500ms Newer");

    // 3. Task pull protection preserves queued task edits regardless of remote timestamp!
    db.upsert_task_list(&TaskListRecord {
        id: "tl_g".to_string(),
        title: "Tasks".to_string(),
        is_default: true,
        provenance: Provenance::Google,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
    let local_task = TaskRecord {
        id: "g_task_1".to_string(),
        task_list_id: "tl_g".to_string(),
        title: "Local Task Edit".to_string(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "1".to_string(),
        parent_task_id: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-02T12:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    };
    db.upsert_task(&local_task).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_task".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Task,
        entity_id: "g_task_1".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: "{}".to_string(),
    }])
    .unwrap();

    let mut stale_task = local_task.clone();
    stale_task.title = "Stale Remote Task".to_string();
    stale_task.updated_at = "2026-12-02T11:59:59Z".to_string();
    assert!(!apply_pulled_task_with_lww_check(&db, stale_task, Utc::now()).unwrap());
    assert_eq!(db.get_task("g_task_1").unwrap().unwrap().title, "Local Task Edit");

    let mut newer_task = local_task;
    newer_task.title = "Remote Task Wins".to_string();
    newer_task.updated_at = "2026-12-02T12:00:00.250Z".to_string();
    assert!(!apply_pulled_task_with_lww_check(&db, newer_task.clone(), Utc::now()).unwrap());
    assert_eq!(db.get_task("g_task_1").unwrap().unwrap().title, "Local Task Edit");
    assert_eq!(db.count_pending_sync_ops().unwrap(), 1);
    assert_eq!(db.count_open_conflicts().unwrap(), 0);

    db.delete_sync_ops_for_entity(SyncQueueEntity::Task, "g_task_1").unwrap();
    assert!(apply_pulled_task_with_lww_check(&db, newer_task, Utc::now()).unwrap());
    assert_eq!(db.get_task("g_task_1").unwrap().unwrap().title, "Remote Task Wins");
}

#[test]
fn verifier_regression_google_api_organizer_reminders_patch_clear_attendees_and_single_end_shift() {
    // 1. High #4: organizer.self omitted => is_organizer == false
    let guest_json = serde_json::json!({
        "id": "g_inv_1",
        "summary": "Boss Meeting",
        "organizer": { "email": "boss@company.com", "displayName": "Boss" },
        "start": { "dateTime": "2026-12-02T09:00:00Z", "timeZone": "UTC" },
        "end": { "dateTime": "2026-12-02T10:00:00Z", "timeZone": "UTC" },
        "attendees": [
            { "email": "boss@company.com", "organizer": true, "responseStatus": "accepted" },
            { "email": "me@company.com", "self": true, "responseStatus": "tentative" }
        ]
    });
    let mut parsed_guest = parse_google_event_json(&guest_json, "cal_1", "UTC").unwrap();
    assert!(!parsed_guest.is_organizer);
    assert_eq!(parsed_guest.self_rsvp, RsvpStatus::Tentative);

    // Non-organizer cannot split recurring series with ThisAndFollowing even for colorId
    parsed_guest.rrule = Some("FREQ=WEEKLY".to_string());
    let split_blocked = plan_event_update(
        &parsed_guest,
        None,
        &[],
        &UpdateEventInput {
            event_id: "g_inv_1".to_string(),
            scope: EditScope::ThisAndFollowing,
            instance_start: Some("2026-12-09T09:00:00Z".to_string()),
            calendar_id: None,
            summary: None,
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: Some("3".to_string()),
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-02T00:00:00Z",
    );
    assert!(split_blocked.is_err());

    // 2. High #6 & Medium #16: useDefault=true omits overrides; PATCH sends null/[] for cleared color/rrule/attendees
    let mut org_ev = sample_event("local_unsynced", "cal_1", "Team", "2026-12-02T09:00:00Z", "2026-12-02T10:00:00Z");
    org_ev.provenance = Provenance::Google;
    org_ev.use_default_reminders = false;
    org_ev.reminders_overrides = vec![ReminderRule { method: ReminderMethod::Popup, minutes: 15 }];
    org_ev.color_id = Some("5".to_string());
    org_ev.rrule = Some("FREQ=WEEKLY".to_string());
    org_ev.attendees = vec![
        Attendee {
            email: "me@company.com".to_string(),
            display_name: Some("Me".to_string()),
            response_status: RsvpStatus::Accepted,
            organizer: true,
            is_self: true,
            optional: false,
        },
        Attendee {
            email: "Guest@Company.com".to_string(),
            display_name: Some("Guest".to_string()),
            response_status: RsvpStatus::Accepted,
            organizer: false,
            is_self: false,
            optional: false,
        },
    ];

    // High #7 + #8: editing local_* enqueues Patch (not 2nd Create), merges attendees case-insensitively, clears overrides when use_default=true
    let update_plan = plan_event_update(
        &org_ev,
        None,
        &[],
        &UpdateEventInput {
            event_id: "local_unsynced".to_string(),
            scope: EditScope::All,
            instance_start: None,
            calendar_id: None,
            summary: Some("Team Updated".to_string()),
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: Some(true),
            rrule: None,
            clear_rrule: Some(true),
            use_default_reminders: Some(true),
            reminders_overrides: None,
            attendees: Some(vec![
                AttendeeInput { email: "me@company.com".to_string(), display_name: None, optional: None },
                AttendeeInput { email: "guest@company.com".to_string(), display_name: None, optional: Some(true) },
            ]),
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-02T01:00:00Z",
    )
    .unwrap();
    assert_eq!(update_plan.queue_ops[0].action, SyncQueueAction::Patch);
    let updated_ev = &update_plan.upsert_events[0];
    assert!(updated_ev.reminders_overrides.is_empty());
    assert!(updated_ev.attendees[0].organizer && updated_ev.attendees[0].is_self);
    assert_eq!(updated_ev.attendees[1].response_status, RsvpStatus::Accepted);
    assert!(updated_ev.attendees[1].optional);

    let post_json = event_to_google_json(updated_ev, false);
    assert_eq!(post_json["reminders"]["useDefault"], true);
    assert!(post_json["reminders"].get("overrides").is_none());

    let mut cleared_ev = updated_ev.clone();
    cleared_ev.attendees.clear();
    let patch_json = event_to_google_patch_json(&cleared_ev, false);
    assert!(patch_json["colorId"].is_null());
    assert_eq!(patch_json["recurrence"], serde_json::json!([]));
    assert_eq!(patch_json["attendees"], serde_json::json!([]));

    // 3. High #9: Single RSVP and all-day Single update both shift exc.end_at properly
    let mut rec_timed = sample_event("g_rec_timed", "cal_1", "Standup", "2026-12-01T09:00:00Z", "2026-12-01T10:00:00Z");
    rec_timed.rrule = Some("FREQ=WEEKLY".to_string());
    let rsvp_plan = plan_event_rsvp(
        &rec_timed,
        None,
        Some("2026-12-15T09:00:00Z"),
        RsvpStatus::Declined,
        EditScope::Single,
        "2026-12-02T00:00:00Z",
    )
    .unwrap();
    assert_eq!(rsvp_plan.upsert_events[0].start_at, "2026-12-15T09:00:00Z");
    assert_eq!(rsvp_plan.upsert_events[0].end_at, "2026-12-15T10:00:00Z");

    let mut rec_allday = sample_event("g_rec_allday", "cal_1", "Sprint", "2026-12-01", "2026-12-03");
    rec_allday.is_all_day = true;
    rec_allday.rrule = Some("FREQ=WEEKLY".to_string());
    let ad_plan = plan_event_update(
        &rec_allday,
        None,
        &[],
        &UpdateEventInput {
            event_id: "g_rec_allday".to_string(),
            scope: EditScope::Single,
            instance_start: Some("2026-12-15".to_string()),
            calendar_id: None,
            summary: Some("Sprint 2".to_string()),
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-02T00:00:00Z",
    )
    .unwrap();
    assert_eq!(ad_plan.upsert_events[0].start_at, "2026-12-15");
    assert_eq!(ad_plan.upsert_events[0].end_at, "2026-12-17");
}

#[tokio::test]
async fn verifier_regression_8digit_exdate_demo_wiped_suppression_migrate_no_tasklist_and_401_auth_err() {
    let db = Db::open_in_memory().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 8, 0, 0).unwrap();
    db.ensure_demo_seed_if_empty(now).unwrap();

    // Medium #13: delete_all_demo_data writes valid demo_wiped=true so demo doesn't re-seed!
    db.delete_all_demo_data().unwrap();
    assert!(!db.ensure_demo_seed_if_empty(now).unwrap());

    // Medium #14: migrate_local_to_google works when local_tasks is empty and no Google task_list exists
    let local_cal = sample_calendar("local_c", "Lokal", vec![], vec![]);
    db.upsert_calendar(&local_cal).unwrap();
    db.upsert_event(&sample_event("local_e", "local_c", "Acara", "2026-12-03T02:00:00Z", "2026-12-03T03:00:00Z")).unwrap();
    let mut g_cal = sample_calendar("g_cal", "Google", vec![], vec![]);
    g_cal.provenance = Provenance::Google;
    g_cal.is_primary = true;
    db.upsert_calendar(&g_cal).unwrap();

    let mig = migrate_local_to_google(&db).unwrap();
    assert_eq!(mig.migrated_events, 1);
    assert_eq!(mig.migrated_tasks, 0);

    // Medium #16: 8-digit YYYYMMDD EXDATE on all-day event excludes that occurrence
    let mut ad = sample_event("ad_ex", "g_cal", "Daily", "2026-12-01", "2026-12-02");
    ad.is_all_day = true;
    ad.rrule = Some("FREQ=DAILY;COUNT=3".to_string());
    ad.exdate = vec!["20261202".to_string()];
    let mut cals = HashMap::new();
    cals.insert(g_cal.id.clone(), g_cal);
    let insts = expand_events(
        &[ad],
        &[],
        &cals,
        Utc.with_ymd_and_hms(2026, 11, 30, 17, 0, 0).unwrap(),
        Utc.with_ymd_and_hms(2026, 12, 4, 17, 0, 0).unwrap(),
        chrono_tz::Asia::Jakarta,
    );
    let dates: Vec<&str> = insts.iter().map(|i| i.start_at.as_str()).collect();
    assert_eq!(dates, vec!["2026-12-01", "2026-12-03"]);

    // Medium #15: pull_all surfaces 401 as AppErrorCode::Auth
    let base = spawn_mock_http_server(|_m, _t, _b| async {
        (401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string())
    })
    .await;
    let engine = SyncEngine::new(
        db,
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let err = engine.pull_all("revoked_tok", None, Utc::now()).await.unwrap_err();
    assert_eq!(err.code, AppErrorCode::Auth);
}

#[tokio::test]
async fn google_sync_records_sync_issues_and_clears_on_recovery() {
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::Arc;

    let db = Db::open_in_memory().unwrap();
    for (id, summary) in [("cal_ok", "Healthy"), ("cal_bad", "Broken")] {
        let mut cal = sample_calendar(id, summary, vec![], vec![]);
        cal.provenance = Provenance::Google;
        cal.is_selected = true;
        db.upsert_calendar(&cal).unwrap();
    }

    let mode = Arc::new(AtomicU8::new(0));
    let mode_c = mode.clone();
    let base = spawn_mock_http_server(move |method, target, _body| {
        let mode_c = mode_c.clone();
        async move {
            let m = mode_c.load(Ordering::SeqCst);
            if method == "GET" && target.contains("/calendarList") {
                (200, r##"{"items":[{"id":"cal_ok","summary":"Healthy","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"cal_bad","summary":"Broken","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
            } else if method == "GET" && target.contains("/cal/calendars/cal_bad/events") {
                if m == 0 {
                    (500, r#"{"error":{"code":500,"message":"calendar boom"}}"#.to_string())
                } else {
                    (200, r#"{"items":[],"nextSyncToken":"tok_bad"}"#.to_string())
                }
            } else if method == "GET" && target.contains("/cal/calendars/cal_ok/events") {
                (200, r#"{"items":[],"nextSyncToken":"tok_ok"}"#.to_string())
            } else if method == "GET" && target.contains("/tasks/users/@me/lists") {
                if m == 2 {
                    (500, r#"{"error":{"code":500,"message":"tasks down"}}"#.to_string())
                } else {
                    (200, r#"{"items":[{"id":"tl1","title":"Tasks"}]}"#.to_string())
                }
            } else if method == "GET" && target.contains("/tasks/lists/tl1/tasks") {
                if m == 0 {
                    (500, r#"{"error":{"code":500,"message":"list boom"}}"#.to_string())
                } else {
                    (200, r#"{"items":[]}"#.to_string())
                }
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );

    // mode 0: calendar + per-task-list failures leave durable per-target records
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    let issues = db.list_sync_issues().unwrap();
    assert_eq!(issues.len(), 2, "{issues:?}");
    assert!(issues.iter().any(|i| {
        i.scope == SyncIssueScope::Calendar
            && i.target_id == "cal_bad"
            && i.message.contains("calendar cal_bad:")
    }));
    assert!(issues.iter().any(|i| {
        i.scope == SyncIssueScope::TaskList
            && i.target_id == "tl1"
            && i.message.contains("tasks list tl1:")
    }));

    // mode 1: both targets recover -> records cleared
    mode.store(1, Ordering::SeqCst);
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    assert!(db.list_sync_issues().unwrap().is_empty());

    // mode 2: Tasks API list failure records scope-level Tasks issue
    mode.store(2, Ordering::SeqCst);
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    let issues = db.list_sync_issues().unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].scope, SyncIssueScope::Tasks);
    assert_eq!(issues[0].target_id, "tasks");
    assert!(issues[0].message.contains("tasks:"));

    // mode 3: Tasks list recovers -> scope-level record cleared
    mode.store(3, Ordering::SeqCst);
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    assert!(db.list_sync_issues().unwrap().is_empty());
}

#[tokio::test]
async fn google_sync_html_middlebox_body_names_proxy_hint_in_sync_issue() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_html", "HTML Broken", vec![], vec![]);
    cal.provenance = Provenance::Google;
    cal.is_selected = true;
    db.upsert_calendar(&cal).unwrap();

    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            (200, r##"{"items":[{"id":"cal_html","summary":"HTML Broken","timeZone":"UTC","accessRole":"owner","primary":true,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/cal/calendars/cal_html/events") {
            (502, "<html><head><title>502 Bad Gateway</title></head><body>proxy error</body></html>".to_string())
        } else if method == "GET" && target.contains("/tasks/users/@me/lists") {
            (200, r#"{"items":[]}"#.to_string())
        } else {
            (200, r#"{"items":[]}"#.to_string())
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );

    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    let issues = db.list_sync_issues().unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    let msg = &issues[0].message;
    assert!(msg.contains("proxy or middlebox"), "{msg}");
    assert!(msg.contains("Settings → Network proxy"), "{msg}");
    assert!(msg.contains("unparseable response"), "{msg}");
}

#[test]
fn batch2_visibility_and_transparency_round_trip() {
    assert_eq!(normalize_visibility(Some("public")), "public");
    assert_eq!(normalize_visibility(Some("private")), "private");
    assert_eq!(normalize_visibility(Some("bogus")), "default");
    assert_eq!(normalize_visibility(None), "default");

    assert_eq!(normalize_transparency(Some("transparent")), "transparent");
    assert_eq!(normalize_transparency(Some("opaque")), "opaque");
    assert_eq!(normalize_transparency(Some("bogus")), "opaque");
    assert_eq!(normalize_transparency(None), "opaque");

    let cal = sample_calendar("cal_v", "Work", vec![], vec![]);
    let mut ev = sample_event(
        "ev_vis",
        "cal_v",
        "Private Focus Block",
        "2026-12-03T09:00:00Z",
        "2026-12-03T10:00:00Z",
    );
    ev.visibility = "private".to_string();
    ev.transparency = "transparent".to_string();

    let inst = build_event_instance(&ev, Some(&cal), false, false);
    assert_eq!(inst.visibility, "private");
    assert_eq!(inst.transparency, "transparent");

    let post_json = event_to_google_json(&ev, false);
    assert_eq!(post_json["visibility"], "private");
    assert_eq!(post_json["transparency"], "transparent");

    let plan = plan_event_update(
        &ev,
        None,
        &[],
        &UpdateEventInput {
            event_id: "ev_vis".to_string(),
            scope: EditScope::All,
            instance_start: None,
            calendar_id: None,
            summary: None,
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: Some("public".to_string()),
            transparency: Some("opaque".to_string()),
        },
        "2026-12-03T00:00:00Z",
    )
    .unwrap();
    let updated = &plan.upsert_events[0];
    assert_eq!(updated.visibility, "public");
    assert_eq!(updated.transparency, "opaque");

    let patch_json = event_to_google_patch_json(updated, false);
    assert_eq!(patch_json["visibility"], "public");
    assert_eq!(patch_json["transparency"], "opaque");

    let parsed = parse_google_event_json(
        &serde_json::json!({
            "id": "g_vis_1",
            "summary": "Public Free",
            "start": { "dateTime": "2026-12-03T09:00:00Z", "timeZone": "UTC" },
            "end": { "dateTime": "2026-12-03T10:00:00Z", "timeZone": "UTC" },
            "visibility": "private",
            "transparency": "transparent"
        }),
        "cal_v",
        "UTC",
    )
    .unwrap();
    assert_eq!(parsed.visibility, "private");
    assert_eq!(parsed.transparency, "transparent");

    // Non-organizer cannot mutate visibility/transparency
    let mut guest_ev = ev;
    guest_ev.is_organizer = false;
    guest_ev.guests_can_modify = false;
    let blocked = plan_event_update(
        &guest_ev,
        None,
        &[],
        &UpdateEventInput {
            event_id: "ev_vis".to_string(),
            scope: EditScope::All,
            instance_start: None,
            calendar_id: None,
            summary: None,
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: Some("public".to_string()),
            transparency: None,
        },
        "2026-12-03T00:00:00Z",
    );
    assert!(blocked.is_err());
}


#[test]
fn app_settings_patch_clears_header_title_on_explicit_null_and_empty_but_preserves_on_omit() {
    use gcalendar_lib::models::{AppSettings, AppSettingsPatch};

    let mut settings = AppSettings::default();
    assert_eq!(settings.header_title, None);

    let patch_set: AppSettingsPatch =
        serde_json::from_str(r#"{"headerTitle":"  Tim Kerja Kami  "}"#).unwrap();
    settings.apply_patch(patch_set);
    assert_eq!(settings.header_title.as_deref(), Some("Tim Kerja Kami"));

    let patch_omit: AppSettingsPatch = serde_json::from_str(r#"{"snoozeMinutes":15}"#).unwrap();
    settings.apply_patch(patch_omit);
    assert_eq!(settings.header_title.as_deref(), Some("Tim Kerja Kami"));
    assert_eq!(settings.snooze_minutes, 15);

    let patch_null: AppSettingsPatch = serde_json::from_str(r#"{"headerTitle":null}"#).unwrap();
    settings.apply_patch(patch_null);
    assert_eq!(settings.header_title, None);

    let long_name = "A".repeat(40);
    let patch_long: AppSettingsPatch =
        serde_json::from_str(&format!(r#"{{"headerTitle":"{long_name}"}}"#)).unwrap();
    settings.apply_patch(patch_long);
    assert_eq!(settings.header_title.as_ref().map(|s| s.chars().count()), Some(32));

    let patch_empty: AppSettingsPatch = serde_json::from_str(r#"{"headerTitle":"   "}"#).unwrap();
    settings.apply_patch(patch_empty);
    assert_eq!(settings.header_title, None);
}

#[test]
fn app_settings_proxy_url_default_trims_roundtrips_and_legacy_json_defaults() {
    use gcalendar_lib::models::{AppSettings, AppSettingsPatch};

    let db = Db::open_in_memory().unwrap();
    let mut settings = db.get_settings().unwrap();
    assert_eq!(settings.proxy_url, "");

    let patch = AppSettingsPatch {
        proxy_url: Some("  http://127.0.0.1:3128  ".into()),
        ..Default::default()
    };
    settings.apply_patch(patch);
    assert_eq!(settings.proxy_url, "http://127.0.0.1:3128");
    db.save_settings(&settings).unwrap();
    assert_eq!(db.get_settings().unwrap().proxy_url, "http://127.0.0.1:3128");

    let patch_empty = AppSettingsPatch {
        proxy_url: Some("   ".into()),
        ..Default::default()
    };
    settings.apply_patch(patch_empty);
    assert_eq!(settings.proxy_url, "");

    let mut val = serde_json::to_value(&settings).unwrap();
    val.as_object_mut().unwrap().remove("proxyUrl");
    let legacy: AppSettings = serde_json::from_value(val).unwrap();
    assert_eq!(legacy.proxy_url, "");
}

#[test]
fn app_settings_log_window_default_patch_and_legacy_json_defaults() {
    use gcalendar_lib::models::{AppSettings, AppSettingsPatch};

    let db = Db::open_in_memory().unwrap();
    let mut settings = AppSettings::default();
    assert!(!settings.log_window);

    let json = serde_json::to_value(&settings).unwrap();
    assert_eq!(json["logWindow"], false);

    let patch: AppSettingsPatch =
        serde_json::from_str(r#"{"logWindow":true}"#).unwrap();
    settings.apply_patch(patch);
    assert!(settings.log_window);
    db.save_settings(&settings).unwrap();
    assert!(db.get_settings().unwrap().log_window);

    let mut legacy_val = serde_json::to_value(&settings).unwrap();
    legacy_val.as_object_mut().unwrap().remove("logWindow");
    let legacy: AppSettings = serde_json::from_value(legacy_val).unwrap();
    assert!(!legacy.log_window);
}

#[test]
fn tauri_auth_client_credentials_resolve_keyring_first_env_fallback_and_legacy_key() {
    let keyring = GoogleClientCredentials {
        client_id: "kr-id".into(),
        client_secret: "kr-secret".into(),
    };
    let got = resolve_client_credentials(
        Some(keyring),
        Some("env-id".into()),
        Some("env-secret".into()),
    )
    .unwrap();
    assert_eq!(got.client_id, "kr-id");
    assert_eq!(got.client_secret, "kr-secret");

    let env = resolve_client_credentials(None, Some(" env-id ".into()), Some("env-secret".into()))
        .unwrap();
    assert_eq!(env.client_id, "env-id");
    assert_eq!(env.client_secret, "env-secret");

    let blank_keyring = GoogleClientCredentials { client_id: "  ".into(), client_secret: "s".into() };
    let fallback = resolve_client_credentials(
        Some(blank_keyring),
        Some("env-id".into()),
        Some("env-secret".into()),
    )
    .unwrap();
    assert_eq!(fallback.client_id, "env-id");

    assert!(resolve_client_credentials(None, None, None).is_none());
    assert!(resolve_client_credentials(None, Some("GCAL_CLIENT_ID".into()), None).is_none());
    assert!(resolve_client_credentials(None, Some("  ".into()), None).is_none());
    let public_env = resolve_client_credentials(
        None,
        Some("real-id".into()),
        Some("GCAL_CLIENT_SECRET".into()),
    )
    .unwrap();
    assert_eq!(public_env.client_secret, "");

    let store = MemoryCredentialStore::default();
    save_client_credentials(&store, " public-id ", "").unwrap();
    let saved = load_client_credentials(&store).unwrap().unwrap();
    assert_eq!(saved.client_id, "public-id");
    assert_eq!(saved.client_secret, "");
    let raw = store.get_secret(KEY_CLIENT_CREDS).unwrap().unwrap();
    assert!(raw.contains("\"client_id\":\"public-id\""));
    assert!(raw.contains("\"client_secret\":\"\""));
    assert!(load_oauth_status(&store).unwrap().has_client_credentials);

    let legacy_store = MemoryCredentialStore::default();
    legacy_store
        .set_secret(
            LEGACY_CLIENT_CREDS_KEY,
            r#"{"clientId":"legacy-id","clientSecret":"legacy-sec"}"#,
        )
        .unwrap();
    let migrated = load_client_credentials(&legacy_store).unwrap().unwrap();
    assert_eq!(migrated.client_id, "legacy-id");
    assert_eq!(migrated.client_secret, "legacy-sec");
    let canonical_raw = legacy_store.get_secret(KEY_CLIENT_CREDS).unwrap().unwrap();
    assert!(canonical_raw.contains("\"client_id\":\"legacy-id\""));
}

#[tokio::test]
async fn batch4_concurrent_quick_add_create_and_edit_remap_drains_without_clobber() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_sync", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut initial_ev = sample_event(
        "local_qa_1",
        "cal_sync",
        "Quick Title",
        "2026-12-03T02:00:00Z",
        "2026-12-03T03:00:00Z",
    );
    initial_ev.provenance = Provenance::Google;
    initial_ev.etag = None;
    db.upsert_event(&initial_ev).unwrap();

    // Queue Create (simulating quick-add already sent/in-flight)
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_create".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_qa_1".to_string(),
        action: SyncQueueAction::Create,
        payload_json: serde_json::json!({
            "calendarId": "cal_sync",
            "event": initial_ev,
            "createMeet": false,
            "sendUpdates": null,
        })
        .to_string(),
    }])
    .unwrap();

    // Simulate concurrent user edit on stale local_qa_1 while Create is in flight
    let mut edited_ev = initial_ev.clone();
    edited_ev.summary = "Updated From Editor".to_string();
    edited_ev.location = "Room 302".to_string();
    edited_ev.updated_at = "2026-12-03T00:01:00Z".to_string();
    db.upsert_event(&edited_ev).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_edit".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_qa_1".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "calendarId": "cal_sync",
            "event": edited_ev,
            "createMeet": false,
            "sendUpdates": null,
            "expectedEtag": null,
        })
        .to_string(),
    }])
    .unwrap();

    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String, String)>::new()));
    let calls_c = calls.clone();

    let base = spawn_mock_http_server(move |method, target, body| {
        let calls_c = calls_c.clone();
        async move {
            calls_c
                .lock()
                .unwrap()
                .push((method.clone(), target.clone(), body.clone()));
            if method == "POST" && target.ends_with("/calendars/cal_sync/events") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_qa_1",
                        "etag": "\"etag_v1\"",
                        "summary": "Quick Title",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-03T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-03T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "conferenceData": {
                            "entryPoints": [{ "entryPointType": "video", "uri": "https://meet.google.com/qa-sync-ok" }]
                        },
                        "updated": "2026-12-03T00:00:30Z"
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.ends_with("/calendars/cal_sync/events/g_qa_1") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_qa_1",
                        "etag": "\"etag_v2\"",
                        "summary": "Updated From Editor",
                        "location": "Room 302",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-03T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-03T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "conferenceData": {
                            "entryPoints": [{ "entryPointType": "video", "uri": "https://meet.google.com/qa-sync-ok" }]
                        },
                        "updated": "2026-12-03T00:01:05Z"
                    })
                    .to_string(),
                );
            }
            (404, "unexpected".to_string())
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );

    let now = Utc.with_ymd_and_hms(2026, 12, 3, 0, 2, 0).unwrap();
    let outcome = engine.flush_queue_with_remaps("tok", now).await.unwrap();
    assert!(outcome.executed_any);
    assert_eq!(
        outcome.remaps,
        vec![EntityRemappedPayload {
            entity_type: "event".to_string(),
            old_id: "local_qa_1".to_string(),
            new_id: "g_qa_1".to_string(),
            calendar_id: Some("cal_sync".to_string()),
        }]
    );
    assert_eq!(db.resolve_event_id("local_qa_1"), "g_qa_1");
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);

    let final_ev = db.get_event("g_qa_1").unwrap().unwrap();
    assert_eq!(final_ev.summary, "Updated From Editor");
    assert_eq!(final_ev.location, "Room 302");
    assert_eq!(final_ev.etag.as_deref(), Some("\"etag_v2\""));
    assert_eq!(
        final_ev.conference_url.as_deref(),
        Some("https://meet.google.com/qa-sync-ok")
    );

    let recorded = calls.lock().unwrap();
    assert_eq!(recorded.len(), 2);
    assert_eq!(recorded[0].0, "POST");
    assert_eq!(recorded[1].0, "PATCH");
    assert!(recorded[1].1.ends_with("/calendars/cal_sync/events/g_qa_1"));
    assert!(recorded[1].2.contains("Updated From Editor"));
}

#[tokio::test]
async fn batch4_stale_id_split_plan_duplicate_remap_and_inflight_delete_and_orphan_patch() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_1", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    // 1. Duplicate-row safety during remap_event_id and transitive resolve_event_id/task_id
    let mut local_dup = sample_event(
        "local_dup_1",
        "cal_1",
        "Local Copy",
        "2026-12-03T04:00:00Z",
        "2026-12-03T05:00:00Z",
    );
    local_dup.provenance = Provenance::Google;
    let mut pulled_dup = local_dup.clone();
    pulled_dup.id = "g_dup_1".to_string();
    pulled_dup.etag = Some("\"e_dup\"".to_string());
    db.upsert_event(&local_dup).unwrap();
    db.upsert_event(&pulled_dup).unwrap();
    db.insert_snoozed_reminder("local_dup_1", "2026-12-03T04:00:00Z", "2026-12-03T03:55:00Z")
        .unwrap();

    db.remap_event_id("local_dup_1", "g_dup_1").unwrap();
    db.remap_event_id("g_dup_1", "g_dup_2").unwrap();
    assert_eq!(db.resolve_event_id("local_dup_1"), "g_dup_2");
    assert!(db.get_event("local_dup_1").unwrap().is_none());
    assert!(db.get_event("g_dup_2").unwrap().is_some());

    let tl = TaskListRecord {
        id: "tl_1".to_string(),
        title: "My Tasks".to_string(),
        is_default: true,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task_list(&tl).unwrap();
    let mut t1 = TaskRecord {
        id: "local_t_dup".to_string(),
        task_list_id: "tl_1".to_string(),
        title: "T1".to_string(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "001".to_string(),
        parent_task_id: None,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    let mut t2 = t1.clone();
    t2.id = "g_t_dup".to_string();
    db.upsert_task(&t1).unwrap();
    db.upsert_task(&t2).unwrap();
    db.remap_task_id("local_t_dup", "g_t_dup").unwrap();
    assert_eq!(db.resolve_task_id("local_t_dup"), "g_t_dup");
    assert!(db.get_task("g_t_dup").unwrap().is_some());

    // 2. apply_split_plan targeting stale local_ev_s AFTER remap adopts etag + rewrites payload
    let mut pre_remap = sample_event(
        "local_ev_s",
        "cal_1",
        "Before Remap",
        "2026-12-04T04:00:00Z",
        "2026-12-04T05:00:00Z",
    );
    pre_remap.provenance = Provenance::Google;
    pre_remap.etag = None;
    db.upsert_event(&pre_remap).unwrap();

    // Plan computed BEFORE remap
    let stale_plan = plan_event_update(
        &pre_remap,
        None,
        &[],
        &UpdateEventInput {
            event_id: "local_ev_s".to_string(),
            scope: EditScope::All,
            instance_start: None,
            calendar_id: None,
            summary: Some("Edited Concurrent".to_string()),
            description: None,
            location: None,
            start_at: None,
            end_at: None,
            start_tz: None,
            end_tz: None,
            is_all_day: None,
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-03T00:05:00Z",
    )
    .unwrap();

    // Meanwhile sync worker remaps + updates etag
    db.remap_event_id("local_ev_s", "g_ev_s").unwrap();
    let mut post_remap_ev = db.get_event("g_ev_s").unwrap().unwrap();
    post_remap_ev.etag = Some("\"adopted_etag\"".to_string());
    db.upsert_event(&post_remap_ev).unwrap();

    db.apply_split_plan(&stale_plan).unwrap();
    let final_split_ev = db.get_event("g_ev_s").unwrap().unwrap();
    assert_eq!(final_split_ev.summary, "Edited Concurrent");
    assert_eq!(final_split_ev.etag.as_deref(), Some("\"adopted_etag\""));
    let pending = db.list_pending_sync_ops().unwrap();
    let split_op = pending.iter().find(|o| o.entity_id == "g_ev_s").unwrap();
    let split_json: serde_json::Value = serde_json::from_str(&split_op.payload_json).unwrap();
    assert_eq!(split_json["expectedEtag"], "\"adopted_etag\"");
    assert_eq!(split_json["event"]["id"], "g_ev_s");
    db.delete_sync_op(&split_op.id).unwrap();

    // 3. Soft-deleted local_* while Create is queued + Patch without Create recovery
    let mut del_ev = sample_event(
        "local_del_1",
        "cal_1",
        "Deleted Quick",
        "2026-12-05T04:00:00Z",
        "2026-12-05T05:00:00Z",
    );
    del_ev.provenance = Provenance::Google;
    db.upsert_event(&del_ev).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_del_inflight".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_del_1".to_string(),
        action: SyncQueueAction::Create,
        payload_json: serde_json::json!({
            "calendarId": "cal_1",
            "event": del_ev,
            "createMeet": false,
            "sendUpdates": null,
        })
        .to_string(),
    }])
    .unwrap();
    db.soft_delete_event("local_del_1", "2026-12-03T01:00:00Z")
        .unwrap();

    let mut orphan_patch_ev = sample_event(
        "local_orphan_1",
        "cal_1",
        "Recovered Create",
        "2026-12-06T04:00:00Z",
        "2026-12-06T05:00:00Z",
    );
    orphan_patch_ev.provenance = Provenance::Google;
    db.upsert_event(&orphan_patch_ev).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_orphan_patch".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_orphan_1".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "calendarId": "cal_1",
            "event": orphan_patch_ev,
            "createMeet": false,
            "sendUpdates": null,
            "expectedEtag": null,
        })
        .to_string(),
    }])
    .unwrap();

    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
    let calls_c = calls.clone();
    let base = spawn_mock_http_server(move |method, target, body| {
        let calls_c = calls_c.clone();
        async move {
            calls_c.lock().unwrap().push((method.clone(), target.clone()));
            if method == "POST" && target.ends_with("/calendars/cal_1/events") {
                if body.contains("Deleted Quick") {
                    return (
                        200,
                        serde_json::json!({
                            "id": "g_del_1",
                            "etag": "\"ed1\"",
                            "summary": "Deleted Quick",
                            "status": "confirmed",
                            "start": { "dateTime": "2026-12-05T04:00:00Z", "timeZone": "Asia/Jakarta" },
                            "end": { "dateTime": "2026-12-05T05:00:00Z", "timeZone": "Asia/Jakarta" },
                            "updated": "2026-12-03T01:00:00Z"
                        })
                        .to_string(),
                    );
                }
                return (
                    200,
                    serde_json::json!({
                        "id": "g_orphan_1",
                        "etag": "\"eo1\"",
                        "summary": "Recovered Create",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-06T04:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-06T05:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T01:00:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "DELETE" && target.ends_with("/calendars/cal_1/events/g_del_1") {
                return (204, String::new());
            }
            (404, "unexpected".to_string())
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 2, 0, 0).unwrap();
    let outcome = engine.flush_queue_with_remaps("tok", now).await.unwrap();
    assert!(outcome.executed_any);
    assert!(db.get_event("g_del_1").unwrap().is_none());
    assert!(db.get_event("g_orphan_1").unwrap().is_some());

    let log = calls.lock().unwrap();
    assert!(log
        .iter()
        .any(|(m, t)| m == "DELETE" && t.ends_with("/calendars/cal_1/events/g_del_1")));
    assert!(!log.iter().any(|(m, _)| m == "PATCH"));
    t1.deleted_at = None;
    let _ = t1;
}

#[tokio::test]
async fn batch4_cross_calendar_move_allday_patch_nulls_and_deferred_patch_before_create() {
    let db = Db::open_in_memory().unwrap();
    let mut cal_a = sample_calendar("cal_a", "Cal A", vec![], vec![]);
    cal_a.provenance = Provenance::Google;
    let mut cal_b = sample_calendar("cal_b", "Cal B", vec![], vec![]);
    cal_b.provenance = Provenance::Google;
    db.upsert_calendar(&cal_a).unwrap();
    db.upsert_calendar(&cal_b).unwrap();

    // 1. Cross-calendar move + timed -> all-day PATCH nullification
    let mut ev_mv = sample_event(
        "g_mv_1",
        "cal_a",
        "Move & Make AllDay",
        "2026-12-08T02:00:00Z",
        "2026-12-08T03:00:00Z",
    );
    ev_mv.provenance = Provenance::Google;
    ev_mv.etag = Some("\"old_etag\"".to_string());
    db.upsert_event(&ev_mv).unwrap();

    let move_plan = plan_event_update(
        &ev_mv,
        None,
        &[],
        &UpdateEventInput {
            event_id: "g_mv_1".to_string(),
            scope: EditScope::All,
            instance_start: None,
            calendar_id: Some("cal_b".to_string()),
            summary: None,
            description: None,
            location: None,
            start_at: Some("2026-12-08T00:00:00Z".to_string()),
            end_at: Some("2026-12-09T00:00:00Z".to_string()),
            start_tz: None,
            end_tz: None,
            is_all_day: Some(true),
            color_id: None,
            clear_color_id: None,
            rrule: None,
            clear_rrule: None,
            use_default_reminders: None,
            reminders_overrides: None,
            attendees: None,
            create_meet: None,
            send_updates: None,
            visibility: None,
            transparency: None,
        },
        "2026-12-03T00:00:00Z",
    )
    .unwrap();

    let updated_mv = &move_plan.upsert_events[0];
    assert!(updated_mv.is_all_day);
    assert_eq!(updated_mv.start_at, "2026-12-08");
    assert_eq!(updated_mv.end_at, "2026-12-09");

    let patch_allday_json = event_to_google_patch_json(updated_mv, false);
    assert_eq!(patch_allday_json["start"]["date"], "2026-12-08");
    assert_eq!(patch_allday_json["start"]["dateTime"], serde_json::Value::Null);
    assert_eq!(patch_allday_json["start"]["timeZone"], serde_json::Value::Null);
    let create_allday_json = event_to_google_json(updated_mv, false);
    assert_eq!(create_allday_json["start"], serde_json::json!({ "date": "2026-12-08" }));

    let mut timed_ev = updated_mv.clone();
    timed_ev.is_all_day = false;
    timed_ev.start_at = "2026-12-08T02:00:00Z".to_string();
    timed_ev.end_at = "2026-12-08T03:00:00Z".to_string();
    let patch_timed_json = event_to_google_patch_json(&timed_ev, false);
    assert_eq!(patch_timed_json["start"]["date"], serde_json::Value::Null);
    assert_eq!(patch_timed_json["start"]["dateTime"], "2026-12-08T02:00:00Z");

    db.apply_split_plan(&move_plan).unwrap();

    // 2. Patch inserted BEFORE Create for same local_* -> must defer Patch until Create remaps!
    let mut ev_def = sample_event(
        "local_def_1",
        "cal_a",
        "Edited Before Create Order",
        "2026-12-09T02:00:00Z",
        "2026-12-09T03:00:00Z",
    );
    ev_def.provenance = Provenance::Google;
    db.upsert_event(&ev_def).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_patch_first".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_def_1".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "calendarId": "cal_a",
            "event": ev_def,
            "createMeet": false,
            "sendUpdates": null,
            "expectedEtag": null,
        })
        .to_string(),
    }])
    .unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_create_second".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_def_1".to_string(),
        action: SyncQueueAction::Create,
        payload_json: serde_json::json!({
            "calendarId": "cal_a",
            "event": ev_def,
            "createMeet": false,
            "sendUpdates": null,
        })
        .to_string(),
    }])
    .unwrap();

    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
    let calls_c = calls.clone();
    let base = spawn_mock_http_server(move |method, target, _body| {
        let calls_c = calls_c.clone();
        async move {
            calls_c.lock().unwrap().push((method.clone(), target.clone()));
            if method == "POST" && target.contains("/calendars/cal_a/events/g_mv_1/move") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_mv_1",
                        "etag": "\"moved_etag\"",
                        "summary": "Move & Make AllDay",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-08T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-08T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T00:01:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.ends_with("/calendars/cal_b/events/g_mv_1") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_mv_1",
                        "etag": "\"final_moved_etag\"",
                        "summary": "Move & Make AllDay",
                        "status": "confirmed",
                        "start": { "date": "2026-12-08" },
                        "end": { "date": "2026-12-09" },
                        "updated": "2026-12-03T00:02:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "POST" && target.ends_with("/calendars/cal_a/events") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_def_1",
                        "etag": "\"d1\"",
                        "summary": "Edited Before Create Order",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-09T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-09T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T00:01:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.ends_with("/calendars/cal_a/events/g_def_1") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_def_1",
                        "etag": "\"d2\"",
                        "summary": "Edited Before Create Order",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-09T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-09T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T00:02:00Z"
                    })
                    .to_string(),
                );
            }
            (404, "unexpected".to_string())
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );
    let now = Utc.with_ymd_and_hms(2026, 12, 3, 2, 0, 0).unwrap();
    let outcome = engine.flush_queue_with_remaps("tok", now).await.unwrap();
    assert!(outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);
    assert_eq!(db.get_event("g_mv_1").unwrap().unwrap().calendar_id, "cal_b");
    assert!(db.get_event("g_def_1").unwrap().is_some());

    let log = calls.lock().unwrap();
    let move_pos = log
        .iter()
        .position(|(m, t)| m == "POST" && t.contains("/events/g_mv_1/move?destination=cal_b"))
        .unwrap();
    let mv_patch_pos = log
        .iter()
        .position(|(m, t)| m == "PATCH" && t.ends_with("/calendars/cal_b/events/g_mv_1"))
        .unwrap();
    assert!(move_pos < mv_patch_pos);

    let def_create_pos = log
        .iter()
        .position(|(m, t)| m == "POST" && t.ends_with("/calendars/cal_a/events"))
        .unwrap();
    let def_patch_pos = log
        .iter()
        .position(|(m, t)| m == "PATCH" && t.ends_with("/calendars/cal_a/events/g_def_1"))
        .unwrap();
    assert!(def_create_pos < def_patch_pos);
    assert!(!log.iter().any(|(_, t)| t.contains("local_def_1")));
}

#[test]
fn batch4_full_timestamp_reminders_snooze_mixed_offsets_and_tasks_due_substr() {
    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar(
        "cal_r",
        "Work",
        vec![ReminderRule {
            method: ReminderMethod::Popup,
            minutes: 10,
        }],
        vec![ReminderRule {
            method: ReminderMethod::Popup,
            minutes: 540,
        }],
    );
    db.upsert_calendar(&cal).unwrap();

    // 1. Timed event rejects partial / date-only strings; all-day rejects trailing garbage
    let timed_ev = sample_event(
        "ev_ts",
        "cal_r",
        "Timed",
        "2026-12-03T10:00:00+07:00",
        "2026-12-03T11:00:00+07:00",
    );
    assert!(
        resolve_popup_triggers(&timed_ev, Some(&cal), "10:00:00", chrono_tz::Asia::Jakarta)
            .is_empty()
    );
    assert!(
        resolve_popup_triggers(&timed_ev, Some(&cal), "2026-12-03", chrono_tz::Asia::Jakarta)
            .is_empty()
    );
    assert_eq!(
        resolve_popup_triggers(
            &timed_ev,
            Some(&cal),
            "2026-12-03T10:00:00+07:00",
            chrono_tz::Asia::Jakarta
        )
        .len(),
        1
    );

    let mut allday_ev = timed_ev.clone();
    allday_ev.is_all_day = true;
    assert!(
        resolve_popup_triggers(&allday_ev, Some(&cal), "2026-12-03 extra", chrono_tz::Asia::Jakarta)
            .is_empty()
    );
    assert_eq!(
        resolve_popup_triggers(&allday_ev, Some(&cal), "2026-12-03", chrono_tz::Asia::Jakarta)
            .len(),
        1
    );

    // 2. is_trigger_due_at_epoch enforces full UTC epoch and local date on catch-up
    let w_start = Utc.with_ymd_and_hms(2026, 12, 3, 2, 58, 0).unwrap();
    let w_end = Utc.with_ymd_and_hms(2026, 12, 3, 3, 0, 10).unwrap();
    let today_jkt = chrono::NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
    let same_hhmm_next_day = Utc.with_ymd_and_hms(2026, 12, 4, 3, 0, 0).unwrap();
    assert!(!is_trigger_due_at_epoch(
        same_hhmm_next_day,
        w_start,
        w_end,
        chrono_tz::Asia::Jakarta,
        false,
        today_jkt
    ));
    assert!(!is_trigger_due_at_epoch(
        same_hhmm_next_day,
        w_start,
        w_end,
        chrono_tz::Asia::Jakarta,
        true,
        today_jkt
    ));

    // 3. Mixed timezone offsets in snoozed_reminders (lexical check would get BOTH backwards!)
    db.insert_snoozed_reminder("ev_ts", "2026-12-03T10:00:00Z", "2026-12-03T15:00:00+07:00")
        .unwrap(); // 08:00Z -> due at 09:00Z!
    db.insert_snoozed_reminder("ev_ts", "2026-12-03T10:00:00Z", "2026-12-03T02:00:00-08:00")
        .unwrap(); // 10:00Z -> NOT due at 09:00Z!
    let due_snoozes = db.list_due_snoozed_reminders("2026-12-03T09:00:00Z").unwrap();
    assert_eq!(due_snoozes.len(), 1);
    assert_eq!(due_snoozes[0].fire_at, "2026-12-03T15:00:00+07:00");

    // 4. list_tasks_due_on_or_before includes today's tasks with T00:00:00.000Z RFC 3339 suffix
    let tl = TaskListRecord {
        id: "tl_due".to_string(),
        title: "Tasks".to_string(),
        is_default: true,
        etag: None,
        provenance: Provenance::Local,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task_list(&tl).unwrap();
    let due_today = TaskRecord {
        id: "t_due_today".to_string(),
        task_list_id: "tl_due".to_string(),
        title: "Due Today RFC3339".to_string(),
        notes: String::new(),
        due_date: Some("2026-12-03T00:00:00.000Z".to_string()),
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "1".to_string(),
        parent_task_id: None,
        etag: None,
        provenance: Provenance::Local,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    let due_tomorrow = TaskRecord {
        id: "t_due_tmr".to_string(),
        title: "Due Tomorrow".to_string(),
        due_date: Some("2026-12-04T00:00:00.000Z".to_string()),
        ..due_today.clone()
    };
    db.upsert_task(&due_today).unwrap();
    db.upsert_task(&due_tomorrow).unwrap();
    let listed = db.list_tasks_due_on_or_before("2026-12-03").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "t_due_today");
}

#[tokio::test]
async fn batch4_atomic_delete_event_and_task_mutations_after_remap_and_sync_fallback() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_1", "Primary", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    // 1. delete_event_atomically on remapped local_* event enqueues remote Delete for g_*
    let mut ev_remapped = sample_event(
        "local_ev_del_remapped",
        "cal_1",
        "Quick Add Then Delete",
        "2026-12-10T02:00:00Z",
        "2026-12-10T03:00:00Z",
    );
    ev_remapped.provenance = Provenance::Google;
    db.upsert_event(&ev_remapped).unwrap();
    db.remap_event_id("local_ev_del_remapped", "g_ev_del_real")
        .unwrap();

    let del_plan = db
        .delete_event_atomically("local_ev_del_remapped", EditScope::All, None, None)
        .unwrap();
    assert_eq!(del_plan.resulting_event_id, "g_ev_del_real");
    assert_eq!(del_plan.queue_ops.len(), 1);
    assert_eq!(del_plan.queue_ops[0].action, SyncQueueAction::Delete);
    assert_eq!(del_plan.queue_ops[0].entity_id, "g_ev_del_real");
    let deleted_ev = db
        .get_event_including_deleted("g_ev_del_real")
        .unwrap()
        .unwrap();
    assert!(deleted_ev.deleted_at.is_some());

    // 2. delete_event_atomically BEFORE remap cleans up local_* Create queue cleanly without Delete
    let mut ev_local = sample_event(
        "local_ev_unpushed",
        "cal_1",
        "Never Synced",
        "2026-12-11T02:00:00Z",
        "2026-12-11T03:00:00Z",
    );
    ev_local.provenance = Provenance::Google;
    db.upsert_event(&ev_local).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_unpushed".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_ev_unpushed".to_string(),
        action: SyncQueueAction::Create,
        payload_json: serde_json::json!({ "calendarId": "cal_1", "event": ev_local }).to_string(),
    }])
    .unwrap();
    let local_del_plan = db
        .delete_event_atomically("local_ev_unpushed", EditScope::All, None, None)
        .unwrap();
    assert!(local_del_plan.queue_ops.is_empty());
    assert!(!db
        .has_pending_queue_for_entity(SyncQueueEntity::Event, "local_ev_unpushed")
        .unwrap());

    // 3. Atomic task mutations resolving remapped local_t* -> g_t* never re-insert local_t*
    let tl = TaskListRecord {
        id: "tl_1".to_string(),
        title: "Tasks".to_string(),
        is_default: true,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task_list(&tl).unwrap();
    let t_local = TaskRecord {
        id: "local_t_race".to_string(),
        task_list_id: "tl_1".to_string(),
        title: "Initial Task".to_string(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "001".to_string(),
        parent_task_id: None,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task(&t_local).unwrap();
    db.remap_task_id("local_t_race", "g_t_race").unwrap();

    let toggled = db.toggle_task_atomically("local_t_race", true).unwrap();
    assert_eq!(toggled.id, "g_t_race");
    assert_eq!(toggled.status, TaskStatus::Completed);
    assert!(db
        .get_task_including_deleted("local_t_race")
        .unwrap()
        .is_none());

    let updated = db
        .update_task_atomically(&UpdateTaskInput {
            task_id: "local_t_race".to_string(),
            title: Some("Renamed Task".to_string()),
            notes: Some("Updated notes".to_string()),
            due_date: Some("2026-12-12T00:00:00.000Z".to_string()),
            clear_due_date: None,
            status: None,
        })
        .unwrap();
    assert_eq!(updated.id, "g_t_race");
    assert_eq!(updated.title, "Renamed Task");
    assert!(db
        .get_task_including_deleted("local_t_race")
        .unwrap()
        .is_none());

    // Inject stale-entity_id Patch op (simulating in-memory op before remap resolution in SyncWorker)
    let mut stale_ev = sample_event(
        "local_ev_stale_patch",
        "cal_1",
        "Stale Patch Event",
        "2026-12-12T02:00:00Z",
        "2026-12-12T03:00:00Z",
    );
    stale_ev.provenance = Provenance::Google;
    db.upsert_event(&stale_ev).unwrap();
    db.remap_event_id("local_ev_stale_patch", "g_ev_stale_real")
        .unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_stale_ev_patch".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "local_ev_stale_patch".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "calendarId": "cal_1",
            "event": stale_ev,
            "expectedEtag": null,
        })
        .to_string(),
    }])
    .unwrap();

    let mut stale_t = t_local.clone();
    stale_t.id = "local_t_stale_patch".to_string();
    stale_t.title = "Stale Patch Task".to_string();
    db.upsert_task(&stale_t).unwrap();
    db.remap_task_id("local_t_stale_patch", "g_t_stale_real")
        .unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_stale_t_patch".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Task,
        entity_id: "local_t_stale_patch".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "taskListId": "tl_1",
            "task": stale_t,
        })
        .to_string(),
    }])
    .unwrap();

    let deleted_task = db.delete_task_atomically("local_t_race").unwrap();
    assert_eq!(deleted_task.id, "g_t_race");
    assert!(db.get_task("g_t_race").unwrap().is_none());
    assert!(db
        .get_task_including_deleted("local_t_race")
        .unwrap()
        .is_none());

    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
    let calls_c = calls.clone();
    let base = spawn_mock_http_server(move |method, target, _body| {
        let calls_c = calls_c.clone();
        async move {
            calls_c.lock().unwrap().push((method.clone(), target.clone()));
            if method == "DELETE" && target.ends_with("/calendars/cal_1/events/g_ev_del_real") {
                return (204, String::new());
            }
            if method == "PATCH" && target.ends_with("/calendars/cal_1/events/g_ev_stale_real") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_ev_stale_real",
                        "etag": "\"sp1\"",
                        "summary": "Stale Patch Event",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-12T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-12T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T01:00:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.contains("/lists/tl_1/tasks/g_t_") {
                let id = if target.ends_with("/g_t_race") {
                    "g_t_race"
                } else {
                    "g_t_stale_real"
                };
                return (
                    200,
                    serde_json::json!({
                        "id": id,
                        "title": "Renamed Task",
                        "status": "completed",
                        "etag": "\"tp1\"",
                        "updated": "2026-12-03T01:00:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "DELETE" && target.ends_with("/lists/tl_1/tasks/g_t_race") {
                return (204, String::new());
            }
            (404, "unexpected".to_string())
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );
    let outcome = engine
        .flush_queue_with_remaps("tok", Utc.with_ymd_and_hms(2026, 12, 3, 2, 0, 0).unwrap())
        .await
        .unwrap();
    assert!(outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);

    let log = calls.lock().unwrap();
    assert!(!log.iter().any(|(m, _)| m == "POST"));
    assert!(log
        .iter()
        .any(|(m, t)| m == "DELETE" && t.ends_with("/calendars/cal_1/events/g_ev_del_real")));
    assert!(log
        .iter()
        .any(|(m, t)| m == "PATCH" && t.ends_with("/calendars/cal_1/events/g_ev_stale_real")));
    assert!(log
        .iter()
        .any(|(m, t)| m == "PATCH" && t.ends_with("/lists/tl_1/tasks/g_t_stale_real")));
    assert!(log
        .iter()
        .any(|(m, t)| m == "DELETE" && t.ends_with("/lists/tl_1/tasks/g_t_race")));
}

#[test]
fn sync_priority_pull_protection_for_pending_calendar_and_idle_reconciliation() {
    let db = Db::open_in_memory().unwrap();
    let mut cal_primary = sample_calendar("cal_primary", "Primary", vec![], vec![]);
    cal_primary.provenance = Provenance::Google;
    cal_primary.is_primary = true;

    let mut cal_edited = sample_calendar("cal_edited", "Local Renamed Sub", vec![], vec![]);
    cal_edited.provenance = Provenance::Google;

    let mut cal_deleted_pending = sample_calendar("cal_del_pend", "Pending Delete", vec![], vec![]);
    cal_deleted_pending.provenance = Provenance::Google;
    cal_deleted_pending.deleted_at = Some("2026-12-03T00:00:00Z".to_string());

    let mut cal_remote_gone_busy = sample_calendar("cal_busy", "Busy Sub", vec![], vec![]);
    cal_remote_gone_busy.provenance = Provenance::Google;

    let mut cal_remote_gone_idle = sample_calendar("cal_idle_gone", "Idle Gone Sub", vec![], vec![]);
    cal_remote_gone_idle.provenance = Provenance::Google;

    let mut cal_local_unpushed = sample_calendar("local_cal_draft", "Draft Cal", vec![], vec![]);
    cal_local_unpushed.provenance = Provenance::Google;

    for c in [
        &cal_primary,
        &cal_edited,
        &cal_deleted_pending,
        &cal_remote_gone_busy,
        &cal_remote_gone_idle,
        &cal_local_unpushed,
    ] {
        db.upsert_calendar(c).unwrap();
    }

    let mut ev_in_del_cal = sample_event(
        "ev_in_del",
        "cal_del_pend",
        "Local Event",
        "2026-12-04T02:00:00Z",
        "2026-12-04T03:00:00Z",
    );
    ev_in_del_cal.provenance = Provenance::Google;
    db.upsert_event(&ev_in_del_cal).unwrap();

    let mut ev_in_busy = sample_event(
        "ev_busy",
        "cal_busy",
        "Busy Event",
        "2026-12-04T04:00:00Z",
        "2026-12-04T05:00:00Z",
    );
    ev_in_busy.provenance = Provenance::Google;
    db.upsert_event(&ev_in_busy).unwrap();

    let mut ev_in_idle = sample_event(
        "ev_idle",
        "cal_idle_gone",
        "Idle Event",
        "2026-12-04T06:00:00Z",
        "2026-12-04T07:00:00Z",
    );
    ev_in_idle.provenance = Provenance::Google;
    db.upsert_event(&ev_in_idle).unwrap();

    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "grp_cal_edit".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "cal_edited".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: r#"{"summary":"Local Renamed Sub"}"#.to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_cal_del".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "cal_del_pend".to_string(),
            action: SyncQueueAction::Delete,
            payload_json: r#"{"accessRole":"owner"}"#.to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_ev_busy".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "ev_busy".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({ "calendarId": "cal_busy" }).to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_blocked_only".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "ev_blocked".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: "{}".to_string(),
        },
    ])
    .unwrap();

    // Mark grp_blocked_only as 'blocked' and verify has_pending_queue_for_entity ignores blocked rows
    let blocked_id: String = {
        let conn = db.conn.lock().unwrap();
        conn.query_row(
            "SELECT id FROM sync_queue WHERE txn_group_id = 'grp_blocked_only'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    db.mark_sync_op_retry(&blocked_id, 5, "2026-12-03T00:00:00Z", "400", true)
        .unwrap();
    assert!(!db
        .has_pending_queue_for_entity(SyncQueueEntity::Event, "ev_blocked")
        .unwrap());
    assert!(db
        .has_pending_queue_for_entity(SyncQueueEntity::Calendar, "cal_edited")
        .unwrap());

    // Pull event targeting calendar with pending Calendar op -> skipped!
    let mut remote_ev_for_del_cal = ev_in_del_cal.clone();
    remote_ev_for_del_cal.summary = "Should Not Apply".to_string();
    assert!(!apply_pulled_event_with_lww_check(&db, remote_ev_for_del_cal, Utc::now()).unwrap());
    assert_eq!(db.get_event("ev_in_del").unwrap().unwrap().summary, "Local Event");

    // Reconcile remote calendar list containing stale cal_edited, cal_del_pend, and missing cal_busy & cal_idle_gone
    let mut remote_primary = cal_primary.clone();
    remote_primary.summary = "Primary From Google".to_string();
    let mut remote_edited = cal_edited.clone();
    remote_edited.summary = "Stale Remote Name".to_string();
    let mut remote_resurrect = cal_deleted_pending.clone();
    remote_resurrect.deleted_at = None;

    let changed = upsert_remote_calendars_preserving_prefs(
        &db,
        vec![remote_primary, remote_edited, remote_resurrect],
    )
    .unwrap();
    assert!(changed);

    // Primary updated; edited skipped; pending-deleted NOT resurrected; busy NOT deleted; local_cal_draft NOT deleted; idle_gone soft-deleted!
    assert_eq!(
        db.get_calendar("cal_primary").unwrap().unwrap().summary,
        "Primary From Google"
    );
    assert_eq!(
        db.get_calendar("cal_edited").unwrap().unwrap().summary,
        "Local Renamed Sub"
    );
    assert!(db.get_calendar("cal_del_pend").unwrap().is_none());
    assert!(db
        .get_calendar_including_deleted("cal_del_pend")
        .unwrap()
        .unwrap()
        .deleted_at
        .is_some());
    assert!(db.get_calendar("cal_busy").unwrap().is_some());
    assert!(db.get_calendar("local_cal_draft").unwrap().is_some());
    assert!(db.get_calendar("cal_idle_gone").unwrap().is_none());
    assert!(db.get_event("ev_idle").unwrap().is_none());
    assert_eq!(db.count_open_conflicts().unwrap(), 0);
}

#[tokio::test]
async fn sync_priority_409_412_force_push_for_event_calendar_and_task_with_zero_conflicts() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_409", "Sub Cal", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let tl = TaskListRecord {
        id: "tl_409".to_string(),
        title: "Tasks".to_string(),
        is_default: true,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task_list(&tl).unwrap();

    let mut ev = sample_event(
        "g_ev_412",
        "cal_409",
        "gcalendar Event",
        "2026-12-05T02:00:00Z",
        "2026-12-05T03:00:00Z",
    );
    ev.provenance = Provenance::Google;
    ev.etag = Some("\"stale_etag\"".to_string());
    db.upsert_event(&ev).unwrap();

    let task = TaskRecord {
        id: "g_task_409".to_string(),
        task_list_id: "tl_409".to_string(),
        title: "gcalendar Task".to_string(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "001".to_string(),
        parent_task_id: None,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task(&task).unwrap();

    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "grp_ev".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "g_ev_412".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "calendarId": "cal_409",
                "event": ev,
                "expectedEtag": "\"stale_etag\""
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_cal".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "cal_409".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "accessRole": "owner",
                "summary": "Sub Cal Updated"
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_task".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Task,
            entity_id: "g_task_409".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "taskListId": "tl_409",
                "task": task
            })
            .to_string(),
        },
    ])
    .unwrap();

    let cal_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let task_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let cal_hits_c = cal_hits.clone();
    let task_hits_c = task_hits.clone();

    let base = spawn_mock_http_server_with_headers(move |method, target, _body, hdrs| {
        let cal_hits_c = cal_hits_c.clone();
        let task_hits_c = task_hits_c.clone();
        async move {
            if method == "PATCH" && target.ends_with("/calendars/cal_409/events/g_ev_412") {
                if hdrs.to_ascii_lowercase().contains("if-match:") {
                    return (412, r#"{"error":{"code":412}}"#.to_string());
                }
                return (
                    200,
                    serde_json::json!({
                        "id": "g_ev_412",
                        "etag": "\"forced_ev\"",
                        "summary": "gcalendar Event",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-05T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-05T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T01:00:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.ends_with("/calendars/cal_409") {
                let n = cal_hits_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if n == 0 {
                    return (409, r#"{"error":{"code":409}}"#.to_string());
                }
                return (
                    200,
                    serde_json::json!({
                        "id": "cal_409",
                        "summary": "Sub Cal Updated",
                        "etag": "\"forced_cal\""
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.ends_with("/lists/tl_409/tasks/g_task_409") {
                let n = task_hits_c.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if n == 0 {
                    return (409, r#"{"error":{"code":409}}"#.to_string());
                }
                return (
                    200,
                    serde_json::json!({
                        "id": "g_task_409",
                        "title": "gcalendar Task",
                        "status": "needsAction",
                        "etag": "\"forced_task\"",
                        "updated": "2026-12-03T01:00:00Z"
                    })
                    .to_string(),
                );
            }
            (404, "unexpected".to_string())
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );

    let outcome = engine.flush_queue_with_remaps("tok", Utc::now()).await.unwrap();
    assert!(outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);
    assert_eq!(db.count_open_conflicts().unwrap(), 0);
    assert_eq!(
        db.get_event("g_ev_412").unwrap().unwrap().etag.as_deref(),
        Some("\"forced_ev\"")
    );
    assert_eq!(
        db.get_calendar("cal_409").unwrap().unwrap().etag.as_deref(),
        Some("\"forced_cal\"")
    );
    assert_eq!(
        db.get_task("g_task_409").unwrap().unwrap().etag.as_deref(),
        Some("\"forced_task\"")
    );
}

#[tokio::test]
async fn sync_priority_404_and_410_auto_recreate_and_idempotent_deletes() {
    let db = Db::open_in_memory().unwrap();
    let mut cal_primary = sample_calendar("cal_primary", "Primary", vec![], vec![]);
    cal_primary.provenance = Provenance::Google;
    cal_primary.is_primary = true;
    db.upsert_calendar(&cal_primary).unwrap();

    let mut cal_sub = sample_calendar("cal_sub_gone", "My Sub", vec![], vec![]);
    cal_sub.provenance = Provenance::Google;
    cal_sub.color_id = Some("16".to_string());
    cal_sub.background_color = "#4986E7".to_string();
    db.upsert_calendar(&cal_sub).unwrap();

    let tl = TaskListRecord {
        id: "tl_rec".to_string(),
        title: "Tasks".to_string(),
        is_default: true,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task_list(&tl).unwrap();

    let mut ev_404 = sample_event(
        "g_ev_gone",
        "cal_primary",
        "Edited Locally After Remote Delete",
        "2026-12-06T02:00:00Z",
        "2026-12-06T03:00:00Z",
    );
    ev_404.provenance = Provenance::Google;
    db.upsert_event(&ev_404).unwrap();

    let mut exc_410 = sample_event(
        "g_master_gone_20261207T020000Z",
        "cal_primary",
        "Standalone From Deleted Series",
        "2026-12-07T02:00:00Z",
        "2026-12-07T03:00:00Z",
    );
    exc_410.provenance = Provenance::Google;
    exc_410.recurring_event_id = Some("g_master_gone".to_string());
    exc_410.original_start_time = Some("2026-12-07T02:00:00Z".to_string());
    db.upsert_event(&exc_410).unwrap();

    let task_404 = TaskRecord {
        id: "g_task_gone".to_string(),
        task_list_id: "tl_rec".to_string(),
        title: "Recreate Task".to_string(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "1".to_string(),
        parent_task_id: None,
        etag: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-03T00:00:00Z".to_string(),
        deleted_at: None,
    };
    db.upsert_task(&task_404).unwrap();

    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "g1".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "g_ev_gone".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({ "calendarId": "cal_primary", "event": ev_404 }).to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "g2".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "g_master_gone_20261207T020000Z".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "calendarId": "cal_primary",
                "masterId": "g_master_gone",
                "originalStartTime": "2026-12-07T02:00:00Z",
                "event": exc_410
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "g3".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Task,
            entity_id: "g_task_gone".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({ "taskListId": "tl_rec", "task": task_404 }).to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "g4".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "cal_sub_gone".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "accessRole": "owner",
                "summary": "My Sub Renamed"
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "g5".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "g_ev_already_del".to_string(),
            action: SyncQueueAction::Delete,
            payload_json: serde_json::json!({ "calendarId": "cal_primary" }).to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "g6".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Task,
            entity_id: "g_t_already_del".to_string(),
            action: SyncQueueAction::Delete,
            payload_json: serde_json::json!({ "taskListId": "tl_rec" }).to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "g7".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "cal_already_del".to_string(),
            action: SyncQueueAction::Delete,
            payload_json: serde_json::json!({ "accessRole": "owner" }).to_string(),
        },
    ])
    .unwrap();

    let base = spawn_mock_http_server(move |method, target, body| async move {
        if method == "PATCH" && target.contains("g_ev_gone") {
            return (404, r#"{"error":{"code":404}}"#.to_string());
        }
        if method == "PATCH" && target.contains("g_master_gone") {
            return (410, r#"{"error":{"code":410}}"#.to_string());
        }
        if method == "GET" && target.contains("/events/g_master_gone/instances") {
            return (404, r#"{"error":{"code":404}}"#.to_string());
        }
        if method == "POST" && target.ends_with("/calendars/cal_primary/events") {
            let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
            if body.contains("Edited Locally After Remote Delete") {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_ev_recreated_1",
                        "etag": "\"rec1\"",
                        "summary": "Edited Locally After Remote Delete",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-06T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-06T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T02:00:00Z"
                    })
                    .to_string(),
                );
            }
            assert!(
                parsed.get("recurringEventId").is_none(),
                "auto-recreate must clear recurringEventId when master is gone"
            );
            return (
                200,
                serde_json::json!({
                    "id": "g_exc_recreated_2",
                    "etag": "\"rec2\"",
                    "summary": "Standalone From Deleted Series",
                    "status": "confirmed",
                    "start": { "dateTime": "2026-12-07T02:00:00Z", "timeZone": "Asia/Jakarta" },
                    "end": { "dateTime": "2026-12-07T03:00:00Z", "timeZone": "Asia/Jakarta" },
                    "updated": "2026-12-03T02:00:00Z"
                })
                .to_string(),
            );
        }
        if method == "PATCH" && target.ends_with("/lists/tl_rec/tasks/g_task_gone") {
            return (404, r#"{"error":{"code":404}}"#.to_string());
        }
        if method == "POST" && target.ends_with("/lists/tl_rec/tasks") {
            return (
                200,
                serde_json::json!({
                    "id": "g_task_recreated_3",
                    "title": "Recreate Task",
                    "status": "needsAction",
                    "etag": "\"rect3\"",
                    "updated": "2026-12-03T02:00:00Z"
                })
                .to_string(),
            );
        }
        if method == "PATCH" && target.ends_with("/calendars/cal_sub_gone") {
            return (410, r#"{"error":{"code":410}}"#.to_string());
        }
        if method == "POST" && target.ends_with("/calendars") {
            return (
                200,
                serde_json::json!({
                    "id": "g_cal_recreated_4",
                    "summary": "My Sub",
                    "timeZone": "Asia/Jakarta",
                    "etag": "\"recc4\""
                })
                .to_string(),
            );
        }
        if method == "PATCH" && target.ends_with("/users/me/calendarList/g_cal_recreated_4") {
            return (
                200,
                serde_json::json!({
                    "id": "g_cal_recreated_4",
                    "colorId": "16",
                    "etag": "\"recc4_list\""
                })
                .to_string(),
            );
        }
        if method == "DELETE" {
            return (410, String::new());
        }
        (400, format!("unexpected: {method} {target}"))
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );

    let outcome = engine.flush_queue_with_remaps("tok", Utc::now()).await.unwrap();
    assert!(outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);

    assert!(db.get_event("g_ev_recreated_1").unwrap().is_some());
    let recreated_exc = db.get_event("g_exc_recreated_2").unwrap().unwrap();
    assert!(recreated_exc.recurring_event_id.is_none());
    assert!(recreated_exc.original_start_time.is_none());
    assert!(db.get_task("g_task_recreated_3").unwrap().is_some());
    assert!(db.get_calendar("g_cal_recreated_4").unwrap().is_some());
    assert!(outcome.remaps.iter().any(|r| r.entity_type == "event" && r.new_id == "g_ev_recreated_1"));
    assert!(outcome.remaps.iter().any(|r| r.entity_type == "event" && r.new_id == "g_exc_recreated_2"));
    assert!(outcome.remaps.iter().any(|r| r.entity_type == "task" && r.new_id == "g_task_recreated_3"));
    assert!(outcome.remaps.iter().any(|r| r.entity_type == "calendar" && r.new_id == "g_cal_recreated_4"));
}

#[tokio::test]
async fn sub_calendars_offline_create_deferral_fk_safe_remap_patch_color_and_delete_unsubscribe() {
    // 1. Verify all 24 official Google Calendar palette colors resolve consistently
    assert_eq!(GOOGLE_CALENDAR_COLORS.len(), 24);
    assert_eq!(
        resolve_calendar_color(None, None, None),
        (Some("16".to_string()), "#4986E7".to_string(), "#FFFFFF".to_string())
    );
    assert_eq!(
        resolve_calendar_color(Some("1"), None, None),
        (Some("1".to_string()), "#AC725E".to_string(), "#FFFFFF".to_string())
    );
    assert_eq!(
        resolve_calendar_color(Some("11"), None, None),
        (Some("11".to_string()), "#FBE983".to_string(), "#1D1D1D".to_string())
    );
    assert_eq!(
        resolve_calendar_color(None, Some("#123456"), None),
        (None, "#123456".to_string(), "#FFFFFF".to_string())
    );

    let db = Db::open_in_memory().unwrap();
    let mut primary = sample_calendar("primary", "Primary", vec![], vec![]);
    primary.is_primary = true;
    primary.provenance = Provenance::Google;
    db.upsert_calendar(&primary).unwrap();

    // Primary calendar CANNOT be deleted
    let prim_err = db.delete_calendar_atomically("primary").unwrap_err();
    assert_eq!(prim_err.code, AppErrorCode::Forbidden);

    // 2. Create offline sub-calendar local_cal_1, enqueue Event::Create & Calendar::Patch BEFORE Calendar::Create
    let mut local_cal = sample_calendar("local_cal_1", "Kuliah", vec![], vec![]);
    local_cal.provenance = Provenance::Google;
    local_cal.color_id = Some("16".to_string());
    local_cal.background_color = "#4986E7".to_string();
    local_cal.foreground_color = "#FFFFFF".to_string();
    db.upsert_calendar(&local_cal).unwrap();

    let mut uas_ev = sample_event(
        "local_ev_uas",
        "local_cal_1",
        "UAS",
        "2026-12-15T02:00:00Z",
        "2026-12-15T04:00:00Z",
    );
    uas_ev.provenance = Provenance::Google;
    db.upsert_event(&uas_ev).unwrap();

    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "grp_uas_ev".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "local_ev_uas".to_string(),
            action: SyncQueueAction::Create,
            payload_json: serde_json::json!({
                "calendarId": "local_cal_1",
                "event": uas_ev
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_cal_patch_before_create".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "local_cal_1".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "accessRole": "owner",
                "colorId": null,
                "backgroundColor": "#2E7D32",
                "foregroundColor": "#FFFFFF"
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_cal_create".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "local_cal_1".to_string(),
            action: SyncQueueAction::Create,
            payload_json: serde_json::json!({ "calendar": local_cal }).to_string(),
        },
    ])
    .unwrap();

    // Also test non-owner calendarList summaryOverride + unsubscribe + owner delete + local_cal_* delete cancellation
    let mut shared_cal = sample_calendar("shared@group.calendar.google.com", "Shared", vec![], vec![]);
    shared_cal.access_role = AccessRole::Reader;
    shared_cal.provenance = Provenance::Google;
    db.upsert_calendar(&shared_cal).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_shared_rename".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Calendar,
        entity_id: "shared@group.calendar.google.com".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "accessRole": "reader",
            "summary": "Shared Override"
        })
        .to_string(),
    }])
    .unwrap();

    let mut unpushed_cal = sample_calendar("local_cal_temp", "Temp", vec![], vec![]);
    unpushed_cal.provenance = Provenance::Google;
    db.upsert_calendar(&unpushed_cal).unwrap();
    let mut temp_ev = sample_event(
        "local_ev_temp",
        "local_cal_temp",
        "Temp Event",
        "2026-12-16T02:00:00Z",
        "2026-12-16T03:00:00Z",
    );
    temp_ev.provenance = Provenance::Google;
    db.upsert_event(&temp_ev).unwrap();
    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "grp_temp_cal".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "local_cal_temp".to_string(),
            action: SyncQueueAction::Create,
            payload_json: serde_json::json!({ "calendar": unpushed_cal }).to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_temp_ev".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "local_ev_temp".to_string(),
            action: SyncQueueAction::Create,
            payload_json: serde_json::json!({ "calendarId": "local_cal_temp", "event": temp_ev })
                .to_string(),
        },
    ])
    .unwrap();
    db.delete_calendar_atomically("local_cal_temp").unwrap();
    assert!(!db
        .has_pending_queue_for_entity(SyncQueueEntity::Calendar, "local_cal_temp")
        .unwrap());
    assert!(!db
        .has_pending_queue_for_entity(SyncQueueEntity::Event, "local_ev_temp")
        .unwrap());

    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String, String)>::new()));
    let log_c = log.clone();
    let base = spawn_mock_http_server(move |method, target, body| {
        let log_c = log_c.clone();
        async move {
            log_c
                .lock()
                .unwrap()
                .push((method.clone(), target.clone(), body.clone()));
            if method == "POST" && target == "/calendars" {
                return (
                    200,
                    serde_json::json!({
                        "id": "abc@group.calendar.google.com",
                        "summary": "Kuliah",
                        "timeZone": "Asia/Jakarta",
                        "etag": "\"c_new\""
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.starts_with("/users/me/calendarList/abc") {
                return (
                    200,
                    serde_json::json!({
                        "id": "abc@group.calendar.google.com",
                        "etag": "\"cl_new\""
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.starts_with("/users/me/calendarList/shared") {
                return (
                    200,
                    serde_json::json!({
                        "id": "shared@group.calendar.google.com",
                        "summaryOverride": "Shared Override",
                        "etag": "\"sh_new\""
                    })
                    .to_string(),
                );
            }
            if method == "POST" && target.contains("/calendars/abc") && target.ends_with("/events")
            {
                return (
                    200,
                    serde_json::json!({
                        "id": "g_uas_1",
                        "etag": "\"uas_1\"",
                        "summary": "UAS",
                        "status": "confirmed",
                        "start": { "dateTime": "2026-12-15T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-15T04:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T02:00:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "DELETE" {
                return (204, String::new());
            }
            (404, format!("unexpected: {method} {target}"))
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );

    let outcome = engine.flush_queue_with_remaps("tok", Utc::now()).await.unwrap();
    assert!(outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);
    assert_eq!(
        db.resolve_calendar_id("local_cal_1"),
        "abc@group.calendar.google.com"
    );
    // FK-safe remap preserved child event and updated its calendar_id!
    let synced_uas = db.get_event("g_uas_1").unwrap().expect("UAS event must survive remap");
    assert_eq!(synced_uas.calendar_id, "abc@group.calendar.google.com");

    // Now test delete owner (via old un-remapped id local_cal_1!) and unsubscribe reader
    db.delete_calendar_atomically("local_cal_1").unwrap();
    db.delete_calendar_atomically("shared@group.calendar.google.com")
        .unwrap();
    let del_outcome = engine.flush_queue_with_remaps("tok", Utc::now()).await.unwrap();
    assert!(del_outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);

    let calls = log.lock().unwrap();
    assert!(!calls.iter().any(|(_, t, _)| t.contains("local_cal_")));
    assert!(calls.iter().any(|(m, t, b)| {
        m == "PATCH"
            && t.contains("colorRgbFormat=true")
            && b.contains("\"#2E7D32\"")
    }));
    assert!(calls.iter().any(|(m, t, b)| {
        m == "PATCH"
            && t.contains("/users/me/calendarList/shared")
            && b.contains("\"summaryOverride\":\"Shared Override\"")
    }));
    assert!(calls.iter().any(|(m, t, _)| {
        m == "DELETE" && t == "/calendars/abc%40group.calendar.google.com"
    }));
    assert!(calls.iter().any(|(m, t, _)| {
        m == "DELETE" && t == "/users/me/calendarList/shared%40group.calendar.google.com"
    }));
}

#[test]
fn google_migrate_promotes_local_subcalendars_empty_and_with_events() {
    // 1. Empty user-created `local_cal_*` sub-calendar: auto-promotes with no migration prompt.
    let db_empty = Db::open_in_memory().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 2, 8, 0, 0).unwrap();
    db_empty.ensure_demo_seed_if_empty(now).unwrap();

    let empty_subcal = sample_calendar("local_cal_empty_1", "Kerja Sampingan", vec![], vec![]);
    db_empty.upsert_calendar(&empty_subcal).unwrap();

    let prompt = handle_post_signin_demo_and_migration(&db_empty, "user@gmail.com", "My Tasks").unwrap();
    assert!(prompt.is_none(), "empty sub-calendar should auto-promote without a modal prompt");

    let promoted = db_empty.get_calendar("local_cal_empty_1").unwrap().expect("empty sub-calendar preserved");
    assert_eq!(promoted.provenance, Provenance::Google);
    let ops = db_empty.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].entity_type, SyncQueueEntity::Calendar);
    assert_eq!(ops[0].entity_id, "local_cal_empty_1");
    assert_eq!(ops[0].action, SyncQueueAction::Create);

    // 2. `local_cal_*` sub-calendar with child events + local event inside demo calendar (`local_cal_migrating`)
    let db = Db::open_in_memory().unwrap();
    db.ensure_demo_seed_if_empty(now).unwrap();

    let mut g_primary = sample_calendar("primary_google", "user@gmail.com", vec![], vec![]);
    g_primary.provenance = Provenance::Google;
    g_primary.is_primary = true;
    db.upsert_calendar(&g_primary).unwrap();

    let subcal = sample_calendar("local_cal_kuliah", "Kuliah", vec![], vec![]);
    db.upsert_calendar(&subcal).unwrap();
    let subcal_ev = sample_event(
        "local_evt_kuliah",
        "local_cal_kuliah",
        "Algoritma",
        "2026-12-03T02:00:00Z",
        "2026-12-03T03:00:00Z",
    );
    db.upsert_event(&subcal_ev).unwrap();

    // Local event inside a demo calendar gets moved to `local_cal_migrating` on demo wipe,
    // which must migrate to Primary and NOT be promoted as a Google sub-calendar.
    let demo_child_ev = sample_event(
        "local_evt_in_demo",
        "demo_cal_kuliah",
        "Catatan Demo",
        "2026-12-03T04:00:00Z",
        "2026-12-03T05:00:00Z",
    );
    db.upsert_event(&demo_child_ev).unwrap();

    let prompt2 = handle_post_signin_demo_and_migration(&db, "user@gmail.com", "My Tasks")
        .unwrap()
        .expect("local events should trigger migration prompt");
    assert_eq!(prompt2.local_events_count, 2);
    assert_eq!(prompt2.local_tasks_count, 0);

    let res = migrate_local_to_google(&db).unwrap();
    assert_eq!(res.migrated_events, 2);
    assert_eq!(res.migrated_tasks, 0);

    let migrated_subcal = db.get_calendar("local_cal_kuliah").unwrap().expect("sub-calendar survives migration");
    assert_eq!(migrated_subcal.provenance, Provenance::Google);
    assert!(db.get_calendar("local_cal_migrating").unwrap().is_none(), "synthetic migrating container must be deleted");

    let migrated_subcal_ev = db.get_event("local_evt_kuliah").unwrap().unwrap();
    assert_eq!(migrated_subcal_ev.calendar_id, "local_cal_kuliah");
    assert_eq!(migrated_subcal_ev.provenance, Provenance::Google);

    let migrated_demo_child = db.get_event("local_evt_in_demo").unwrap().unwrap();
    assert_eq!(migrated_demo_child.calendar_id, "primary_google");
    assert_eq!(migrated_demo_child.provenance, Provenance::Google);

    let mig_ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(mig_ops.len(), 3);
    assert!(mig_ops.iter().any(|o| o.entity_type == SyncQueueEntity::Calendar && o.entity_id == "local_cal_kuliah" && o.action == SyncQueueAction::Create));
    assert!(!mig_ops.iter().any(|o| o.entity_id == "local_cal_migrating"));
}

#[tokio::test]
async fn exception_ops_defer_while_local_master_has_pending_create_then_resolve_and_patch() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("primary", "Primary", vec![], vec![]);
    cal.is_primary = true;
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();

    let mut master = sample_event(
        "local_m1",
        "primary",
        "Weekly Sync",
        "2026-12-03T02:00:00Z",
        "2026-12-03T03:00:00Z",
    );
    master.provenance = Provenance::Google;
    master.rrule = Some("FREQ=WEEKLY".to_string());
    db.upsert_event(&master).unwrap();

    let mut exc_patch = sample_event(
        "local_exc_patch",
        "primary",
        "Weekly Sync Edited",
        "2026-12-10T03:00:00Z",
        "2026-12-10T04:00:00Z",
    );
    exc_patch.provenance = Provenance::Google;
    exc_patch.recurring_event_id = Some("local_m1".to_string());
    exc_patch.original_start_time = Some("2026-12-10T02:00:00Z".to_string());
    db.upsert_event(&exc_patch).unwrap();

    let mut exc_reparent = sample_event(
        "local_exc_reparent",
        "primary",
        "Weekly Sync Reparented",
        "2026-12-17T03:00:00Z",
        "2026-12-17T04:00:00Z",
    );
    exc_reparent.provenance = Provenance::Google;
    exc_reparent.recurring_event_id = Some("local_m1".to_string());
    exc_reparent.original_start_time = Some("2026-12-17T02:00:00Z".to_string());
    db.upsert_event(&exc_reparent).unwrap();

    let mut exc_rsvp = sample_event(
        "local_exc_rsvp",
        "primary",
        "Weekly Sync RSVP",
        "2026-12-24T02:00:00Z",
        "2026-12-24T03:00:00Z",
    );
    exc_rsvp.provenance = Provenance::Google;
    exc_rsvp.recurring_event_id = Some("local_m1".to_string());
    exc_rsvp.original_start_time = Some("2026-12-24T02:00:00Z".to_string());
    db.upsert_event(&exc_rsvp).unwrap();

    // Enqueue Patch, ReparentException, and Rsvp BEFORE local_m1's Create so they are attempted
    // while `local_m1` still has a pending Create.
    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "grp_patch".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: exc_patch.id.clone(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "calendarId": "primary",
                "masterId": "local_m1",
                "originalStartTime": "2026-12-10T02:00:00Z",
                "event": exc_patch,
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_reparent".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: exc_reparent.id.clone(),
            action: SyncQueueAction::ReparentException,
            payload_json: serde_json::json!({
                "calendarId": "primary",
                "masterId": "local_m1",
                "originalStartTime": "2026-12-17T02:00:00Z",
                "event": exc_reparent,
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_rsvp".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: exc_rsvp.id.clone(),
            action: SyncQueueAction::Rsvp,
            payload_json: serde_json::json!({
                "calendarId": "primary",
                "masterId": "local_m1",
                "originalStartTime": "2026-12-24T02:00:00Z",
                "attendees": [{ "email": "me@example.com", "responseStatus": "accepted" }],
            })
            .to_string(),
        },
        NewSyncQueueOp {
            txn_group_id: "grp_master".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "local_m1".to_string(),
            action: SyncQueueAction::Create,
            payload_json: serde_json::json!({
                "calendarId": "primary",
                "event": master,
            })
            .to_string(),
        },
    ])
    .unwrap();

    let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String, String)>::new()));
    let log_c = log.clone();
    let base = spawn_mock_http_server(move |method, target, body| {
        let log_c = log_c.clone();
        async move {
            log_c
                .lock()
                .unwrap()
                .push((method.clone(), target.clone(), body.clone()));
            if method == "POST" && target == "/calendars/primary/events" {
                let parsed: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
                // Must ONLY ever POST the recurring master, never a standalone recreation of an exception!
                assert!(parsed.get("recurrence").is_some(), "unexpected standalone POST: {body}");
                return (
                    200,
                    serde_json::json!({
                        "id": "g_m1",
                        "etag": "\"m1\"",
                        "summary": "Weekly Sync",
                        "status": "confirmed",
                        "recurrence": ["RRULE:FREQ=WEEKLY"],
                        "start": { "dateTime": "2026-12-03T02:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-03T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T00:00:00Z"
                    })
                    .to_string(),
                );
            }
            if method == "GET" && target.starts_with("/calendars/primary/events/g_m1/instances") {
                let inst_id = if target.contains("2026-12-10") {
                    "g_m1_20261210T020000Z"
                } else if target.contains("2026-12-17") {
                    "g_m1_20261217T020000Z"
                } else {
                    "g_m1_20261224T020000Z"
                };
                return (
                    200,
                    serde_json::json!({
                        "items": [{ "id": inst_id }]
                    })
                    .to_string(),
                );
            }
            if method == "PATCH" && target.starts_with("/calendars/primary/events/g_m1_") {
                let id = target
                    .trim_start_matches("/calendars/primary/events/")
                    .split('?')
                    .next()
                    .unwrap();
                return (
                    200,
                    serde_json::json!({
                        "id": id,
                        "etag": "\"exc_1\"",
                        "summary": "Weekly Sync Instance",
                        "status": "confirmed",
                        "recurringEventId": "g_m1",
                        "originalStartTime": { "dateTime": "2026-12-10T02:00:00Z" },
                        "start": { "dateTime": "2026-12-10T03:00:00Z", "timeZone": "Asia/Jakarta" },
                        "end": { "dateTime": "2026-12-10T04:00:00Z", "timeZone": "Asia/Jakarta" },
                        "updated": "2026-12-03T01:00:00Z"
                    })
                    .to_string(),
                );
            }
            (404, format!("unexpected: {method} {target}"))
        }
    })
    .await;

    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: base.clone(),
            tasks_base: base,
            token_endpoint: "http://127.0.0.1:0/token".to_string(),
        },
    );

    let outcome = engine.flush_queue_with_remaps("tok", Utc::now()).await.unwrap();
    assert!(outcome.executed_any);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0);
    assert_eq!(db.resolve_event_id("local_m1"), "g_m1");

    let calls = log.lock().unwrap();
    let post_count = calls.iter().filter(|(m, _, _)| m == "POST").count();
    assert_eq!(post_count, 1, "only the recurring master should be POSTed");
    assert!(!calls.iter().any(|(_, t, _)| t.contains("local_m1")));
    assert_eq!(
        calls
            .iter()
            .filter(|(m, t, _)| m == "PATCH" && t.contains("/events/g_m1_"))
            .count(),
        3
    );
}






// ---- 0.50.5 Cluster E+F: ICS import/export + free/busy display ----

const ICS_TWO_EVENTS: &str = "\
BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//gcalendar//gcalendar 0.1.0//EN
BEGIN:VEVENT
UID:t-ics-1
DTSTART:20261215T100000Z
DTEND:20261215T103000Z
SUMMARY:Imported timed
DESCRIPTION:with a, comma
END:VEVENT
BEGIN:VEVENT
UID:t-ics-2
DTSTART;VALUE=DATE:20261220
SUMMARY:Imported all-day
END:VEVENT
BEGIN:VEVENT
DTSTART:20261216T090000Z
END:VEVENT
END:VCALENDAR
";

#[test]
fn ics_import_stores_local_rows_with_uid_dedup_and_validation() {
    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal_ics", "ICS", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();

    let res = import_ics_content_to_db(&db, ICS_TWO_EVENTS, now).unwrap();
    assert_eq!(res.imported, 2, "SUMMARY-less VEVENT is a warning skip");
    assert_eq!(res.skipped, 1);
    assert_eq!(res.failed, 0);
    assert_eq!(db.count_pending_sync_ops().unwrap(), 0, "local target queues no Google op");

    let events = db
        .list_events_for_expansion(
            Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap(),
            None,
        )
        .unwrap()
        .0;
    let imported: Vec<_> = events
        .iter()
        .filter(|e| e.id.starts_with("local_ics_"))
        .collect();
    assert_eq!(imported.len(), 2);
    for e in &imported {
        assert_eq!(e.calendar_id, "cal_ics");
        assert_eq!(e.provenance, Provenance::Local);
        assert!(e.etag.is_none());
        assert!(!e.use_default_reminders);
    }
    let timed = imported.iter().find(|e| e.summary == "Imported timed").unwrap();
    assert_eq!(timed.start_at, "2026-12-15T10:00:00Z");
    assert_eq!(timed.end_at, "2026-12-15T10:30:00Z");
    assert_eq!(timed.description, "with a, comma");
    assert_eq!(timed.ical_uid.as_deref(), Some("t-ics-1"));
    assert!(!timed.is_all_day);
    let all_day = imported
        .iter()
        .find(|e| e.summary == "Imported all-day")
        .unwrap();
    assert!(all_day.is_all_day);
    assert_eq!(all_day.start_at, "2026-12-20");
    assert_eq!(all_day.end_at, "2026-12-21");
    assert_eq!(all_day.ical_uid.as_deref(), Some("t-ics-2"));

    // Re-importing the same file skips both UIDs plus the warning row.
    let again = import_ics_content_to_db(&db, ICS_TWO_EVENTS, now).unwrap();
    assert_eq!(again.imported, 0);
    assert_eq!(again.skipped, 3);
    assert_eq!(again.failed, 0);

    // Invalid range draft is counted as failed and not stored.
    let backwards = "\
BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//gcalendar//gcalendar 0.1.0//EN
BEGIN:VEVENT
UID:bad-1
DTSTART:20261215T100000Z
DTEND:20261215T090000Z
SUMMARY:Backwards
END:VEVENT
END:VCALENDAR
";
    let bad = import_ics_content_to_db(&db, backwards, now).unwrap();
    assert_eq!(bad.imported, 0);
    assert_eq!(bad.failed, 1);
}

#[test]
fn ics_import_queues_google_outbox_for_google_calendar() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_google", "Google ICS", vec![], vec![]);
    cal.provenance = Provenance::Google;
    db.upsert_calendar(&cal).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();
    let res = import_ics_content_to_db(&db, ICS_TWO_EVENTS, now).unwrap();
    assert_eq!(res.imported, 2);
    assert_eq!(res.skipped, 1);

    let ops = db.list_pending_sync_ops().unwrap();
    assert_eq!(ops.len(), 2);
    assert_eq!(ops[0].entity_type, SyncQueueEntity::Event);
    assert_eq!(ops[0].action, SyncQueueAction::Create);
    assert!(ops[0].entity_id.starts_with("local_ics_"));
    let events = db
        .list_events_for_expansion(
            Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap(),
            Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap(),
            None,
        )
        .unwrap()
        .0;
    let imported: Vec<_> = events
        .iter()
        .filter(|e| e.id.starts_with("local_ics_"))
        .collect();
    assert_eq!(imported.len(), 2);
    assert_eq!(imported[0].provenance, Provenance::Google);
}

#[test]
fn ics_import_file_and_errors_fail_cleanly() {
    let db_empty = Db::open_in_memory().unwrap();
    let p = std::env::temp_dir().join(format!("gcal-ics-{}.ics", uuid::Uuid::new_v4()));
    std::fs::write(&p, ICS_TWO_EVENTS).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 15, 12, 0, 0).unwrap();

    assert!(
        import_ics_file_to_db(&db_empty, &p.to_string_lossy(), now).is_err(),
        "no calendar → import fails cleanly"
    );
    assert!(
        import_ics_file_to_db(&db_empty, "   ", now).is_err(),
        "blank path is rejected"
    );

    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal_ics", "ICS", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();
    assert!(import_ics_file_to_db(&db, &p.to_string_lossy(), now).unwrap().imported == 2);
    assert!(
        import_ics_file_to_db(
            &db,
            &std::env::temp_dir()
                .join(format!("missing-ics-{}.ics", uuid::Uuid::new_v4()))
                .to_string_lossy(),
            now,
        )
        .is_err()
    );
    let bad = "\
BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
DTSTART:not-a-date
SUMMARY:Broken DTSTART
END:VEVENT
END:VCALENDAR
";
    assert!(import_ics_content_to_db(&db, bad, now).is_err());
    let _ = std::fs::remove_file(&p);
}

#[test]
fn ics_export_writes_expanded_range_with_palette_color() {
    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal_exp", "Export", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();
    let mut ev = sample_event(
        "e1",
        "cal_exp",
        "Export me",
        "2026-12-15T10:00:00Z",
        "2026-12-15T10:30:00Z",
    );
    ev.description = "Line one\nLine two".to_string();
    ev.location = "Kyiv".to_string();
    ev.color_id = Some("7".to_string());
    db.upsert_event(&ev).unwrap();

    let dir = std::env::temp_dir().join(format!("gcal-ics-export-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let from = Utc.with_ymd_and_hms(2026, 12, 15, 0, 0, 0).unwrap();
    let to = Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap();
    let (doc, path) = export_ics_range(&db, "UTC", from, to, Some(&dir.to_string_lossy())).unwrap();
    assert!(path.ends_with("gcalendar-2026-12-15.ics"), "{path}");
    assert!(doc.contains("BEGIN:VCALENDAR"));
    assert!(doc.contains("BEGIN:VEVENT"));
    assert!(doc.contains("UID:e1"));
    assert!(doc.contains("SUMMARY:Export me"));
    assert!(doc.contains("LOCATION:Kyiv"));
    assert!(doc.contains("COLOR:#039BE5"));
    assert!(!doc.contains("RRULE"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), doc);

    // Empty range still yields a valid empty calendar document.
    let after = Utc.with_ymd_and_hms(2026, 12, 20, 0, 0, 0).unwrap();
    let (empty_doc, _) = export_ics_range(&db, "UTC", after, after + chrono::Duration::days(1), Some(&dir.to_string_lossy())).unwrap();
    assert!(empty_doc.contains("BEGIN:VCALENDAR"));
    assert!(!empty_doc.contains("BEGIN:VEVENT"));

    assert!(
        export_ics_range(&db, "UTC", from, to, Some("/definitely/not/a/dir")).is_err()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn load_busy_ranges_reads_freebusy_reader_settings_only() {
    let db = Db::open_in_memory().unwrap();
    let mut cal_fb = sample_calendar("cal-fb", "FB", vec![], vec![]);
    cal_fb.access_role = AccessRole::FreeBusyReader;
    cal_fb.is_primary = false;
    cal_fb.is_selected = true;
    db.upsert_calendar(&cal_fb).unwrap();
    db.set_setting_raw(
        "busy:cal-fb",
        r#"[["2026-12-16T07:30:00+00:00","2026-12-16T09:00:00+00:00"],["bad","x"]]"#,
    )
    .unwrap();
    let out = load_busy_ranges(&db, &[cal_fb.clone()]);
    assert_eq!(out.len(), 1, "unparseable entry skipped");
    assert_eq!(out[0].0, "cal-fb");
    assert_eq!(
        out[0].1,
        Utc.with_ymd_and_hms(2026, 12, 16, 7, 30, 0).unwrap()
    );
    assert_eq!(
        out[0].2,
        Utc.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap()
    );

    // Owner calendar: its busy row is ignored by the role gate.
    let mut cal_owner = sample_calendar("cal-owner", "Own", vec![], vec![]);
    cal_owner.access_role = AccessRole::Owner;
    cal_owner.is_primary = true;
    db.upsert_calendar(&cal_owner).unwrap();
    db.set_setting_raw(
        "busy:cal-owner",
        r#"[["2026-12-16T07:30:00+00:00","2026-12-16T09:00:00+00:00"]]"#,
    )
    .unwrap();
    assert!(load_busy_ranges(&db, &[cal_owner]).is_empty());
}

#[tokio::test]
async fn free_busy_client_parses_ranges_skips_invalid_and_requests_window() {
    let from = Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap();
    let to = from + chrono::Duration::days(7);
    let body_log = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let body_log_c = body_log.clone();
    let base = spawn_mock_http_server(move |method, target, body| {
        let body_log_c = body_log_c.clone();
        async move {
            if method == "POST" && target.ends_with("/freeBusy") {
                body_log_c.lock().unwrap().push_str(&body);
                (
                    200,
                    r#"{"calendars":{"fb@group":{"busy":[{"start":"2026-12-16T07:30:00Z","end":"2026-12-16T09:00:00Z"},{"start":"bad","end":"2026-12-16T10:00:00Z"},{"start":"2026-12-16T11:00:00Z","end":"2026-12-16T12:00:00Z"}]}}}"#.to_string(),
                )
            } else {
                (404, "unexpected".to_string())
            }
        }
    })
    .await;
    let client = CalendarApiClient::new(reqwest::Client::new(), format!("{base}/cal"));
    let busy = client
        .free_busy("tok", "fb@group", from, to)
        .await
        .unwrap();
    assert_eq!(busy.len(), 2, "invalid item skipped");
    assert_eq!(busy[0].0, Utc.with_ymd_and_hms(2026, 12, 16, 7, 30, 0).unwrap());
    assert_eq!(busy[1].0, Utc.with_ymd_and_hms(2026, 12, 16, 11, 0, 0).unwrap());
    let body = body_log.lock().unwrap().clone();
    assert!(body.contains(&from.to_rfc3339()), "{body}");
    assert!(body.contains(&to.to_rfc3339()), "{body}");
    assert!(body.contains("\"items\":[{\"id\":\"fb@group\"}]"), "{body}");
}

#[tokio::test]
async fn free_busy_client_maps_auth_and_server_errors() {
    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "POST" && target.ends_with("/freeBusy") {
            (401, r#"{"error":{"message":"token expired"}}"#.to_string())
        } else {
            (404, "unexpected".to_string())
        }
    })
    .await;
    let client = CalendarApiClient::new(reqwest::Client::new(), format!("{base}/cal"));
    let from = Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap();
    let err = client
        .free_busy("tok", "fb@group", from, from + chrono::Duration::days(7))
        .await
        .unwrap_err();
    assert!(matches!(err, ApiError::Unauthorized(ref m) if m.contains("token expired")), "{err}");

    let base500 = spawn_mock_http_server(|method, target, _body| async move {
        if method == "POST" && target.ends_with("/freeBusy") {
            (500, r#"{"error":{"message":"backend boom"}}"#.to_string())
        } else {
            (404, "unexpected".to_string())
        }
    })
    .await;
    let client500 = CalendarApiClient::new(reqwest::Client::new(), format!("{base500}/cal"));
    let err500 = client500
        .free_busy("tok", "fb@group", from, from + chrono::Duration::days(7))
        .await
        .unwrap_err();
    assert!(matches!(err500, ApiError::Retryable { .. }), "{err500}");
}

#[tokio::test]
async fn pull_free_busy_reader_calendar_stores_busy_ranges() {
    let db = Db::open_in_memory().unwrap();
    let body_log = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let body_log_c = body_log.clone();
    let base = spawn_mock_http_server(move |method, target, body| {
        let body_log_c = body_log_c.clone();
        async move {
            if method == "GET" && target.contains("/calendarList") {
                (200, r#"{"items":[{"id":"fb@group","summary":"FB","timeZone":"UTC","accessRole":"freeBusyReader","primary":true}]}"#.to_string())
            } else if method == "GET" && target.contains("/events") {
                (200, r#"{"items":[],"nextSyncToken":"tok_ok"}"#.to_string())
            } else if method == "POST" && target.ends_with("/freeBusy") {
                body_log_c.lock().unwrap().push_str(&body);
                (200, r#"{"calendars":{"fb@group":{"busy":[{"start":"2026-12-16T07:30:00Z","end":"2026-12-16T09:00:00Z"}]}}}"#.to_string())
            } else if method == "GET" && target.contains("/users/@me/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let now = Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap();
    engine.pull_all("tok_ok", None, now).await.unwrap();
    let cals = db.list_calendars().unwrap();
    assert_eq!(cals[0].access_role, AccessRole::FreeBusyReader);
    let raw = db
        .get_setting_raw("busy:fb@group")
        .unwrap()
        .expect("busy row stored");
    let pairs: Vec<(String, String)> = serde_json::from_str(&raw).unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].0, Utc.with_ymd_and_hms(2026, 12, 16, 7, 30, 0).unwrap().to_rfc3339());
    assert_eq!(pairs[0].1, Utc.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap().to_rfc3339());
    let body = body_log.lock().unwrap().clone();
    assert!(body.contains(&now.to_rfc3339()), "{body}");
    assert!(body.contains(&(now + chrono::Duration::days(7)).to_rfc3339()), "{body}");
    assert!(db.list_sync_issues().unwrap().is_empty());
}

#[tokio::test]
async fn pull_owner_calendar_skips_free_busy() {
    let db = Db::open_in_memory().unwrap();
    let freebusy_called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let freebusy_called_c = freebusy_called.clone();
    let base = spawn_mock_http_server(move |method, target, _body| {
        let freebusy_called_c = freebusy_called_c.clone();
        async move {
            if method == "GET" && target.contains("/calendarList") {
                (200, r#"{"items":[{"id":"owner@group","summary":"Owner","timeZone":"UTC","accessRole":"owner","primary":true}]}"#.to_string())
            } else if method == "GET" && target.contains("/events") {
                (200, r#"{"items":[],"nextSyncToken":"tok_ok"}"#.to_string())
            } else if method == "POST" && target.ends_with("/freeBusy") {
                freebusy_called_c.store(true, std::sync::atomic::Ordering::SeqCst);
                (200, r#"{"calendars":{}}"#.to_string())
            } else if method == "GET" && target.contains("/users/@me/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine
        .pull_all(
            "tok_ok",
            None,
            Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap(),
        )
        .await
        .unwrap();
    assert!(!freebusy_called.load(std::sync::atomic::Ordering::SeqCst));
    assert!(db.get_setting_raw("busy:owner@group").unwrap().is_none());
}

#[tokio::test]
async fn pull_free_busy_error_is_isolated_and_recorded() {
    let db = Db::open_in_memory().unwrap();
    let mode = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
    let mode_c = mode.clone();
    let base = spawn_mock_http_server(move |method, target, _body| {
        let mode_c = mode_c.clone();
        async move {
            if method == "GET" && target.contains("/calendarList") {
                (200, r#"{"items":[{"id":"fb@group","summary":"FB","timeZone":"UTC","accessRole":"freeBusyReader","primary":true}]}"#.to_string())
            } else if method == "GET" && target.contains("/events") {
                (200, r#"{"items":[],"nextSyncToken":"tok_ok"}"#.to_string())
            } else if method == "POST" && target.ends_with("/freeBusy") {
                if mode_c.load(std::sync::atomic::Ordering::SeqCst) == 0 {
                    (500, r#"{"error":{"message":"freeBusy boom"}}"#.to_string())
                } else {
                    (200, r#"{"calendars":{"fb@group":{"busy":[{"start":"2026-12-16T07:30:00Z","end":"2026-12-16T09:00:00Z"}]}}}"#.to_string())
                }
            } else if method == "GET" && target.contains("/users/@me/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let now = Utc.with_ymd_and_hms(2026, 12, 16, 0, 0, 0).unwrap();
    let res = engine.pull_all("tok_ok", None, now).await;
    assert!(res.is_ok(), "freeBusy failure must not fail the whole pull: {res:?}");
    let issues = db.list_sync_issues().unwrap();
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].scope, SyncIssueScope::Calendar);
    assert_eq!(issues[0].target_id, "fb@group");
    assert!(issues[0].message.contains("freeBusy"), "{}", issues[0].message);

    // Recovery clears the recorded freeBusy issue and stores the ranges.
    mode.store(1, std::sync::atomic::Ordering::SeqCst);
    engine.pull_all("tok_ok", None, now).await.unwrap();
    assert!(db.list_sync_issues().unwrap().is_empty());
    assert!(db.get_setting_raw("busy:fb@group").unwrap().is_some());
}

#[tokio::test]
async fn pull_holiday_calendar_percent_encodes_hash_and_at_in_path() {
    let db = Db::open_in_memory().unwrap();
    let seen_paths = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen_c = seen_paths.clone();
    let base = spawn_mock_http_server(move |method, target, _body| {
        let seen_c = seen_c.clone();
        async move {
            seen_c.lock().unwrap().push(format!("{method} {target}"));
            if method == "GET" && target.contains("/calendarList") {
                (200, r##"{"items":[{"id":"uk.UA#holiday@group.v.calendar.google.com","summary":"Holidays","timeZone":"Asia/Jakarta","accessRole":"owner","primary":true,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
            } else if method == "GET"
                && target.starts_with("/cal/calendars/uk.UA%23holiday%40group.v.calendar.google.com/events")
            {
                assert!(!target.contains('#'), "raw hash leaked into URL: {target}");
                (200, r#"{"items":[{"id":"g_holiday","summary":"Holiday Event","status":"confirmed","start":{"dateTime":"2026-12-20T09:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-20T10:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-20T09:00:00Z"}],"nextSyncToken":"tok_holiday"}"#.to_string())
            } else if method == "GET" && target.contains("/users/@me/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (404, format!("unexpected: {method} {target}"))
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine
        .pull_all(
            "tok_ok",
            None,
            Utc.with_ymd_and_hms(2026, 12, 20, 0, 0, 0).unwrap(),
        )
        .await
        .unwrap();
    let ev = db.get_event("g_holiday").unwrap().expect("holiday event stored");
    assert_eq!(ev.summary, "Holiday Event");
    let paths = seen_paths.lock().unwrap().clone();
    assert!(
        paths.iter().any(|p| p.contains("/cal/calendars/uk.UA%23holiday%40group.v.calendar.google.com/events")),
        "{paths:?}"
    );
    assert!(!paths.iter().any(|p| p.contains('#')), "{paths:?}");
    assert!(db.list_sync_issues().unwrap().is_empty());
}

#[tokio::test]
async fn pull_dead_gone_calendar_is_dropped_while_healthy_calendar_keeps_syncing() {
    let db = Db::open_in_memory().unwrap();
    let mut dead_cal = sample_calendar(
        "dead@group.calendar.google.com",
        "Dead Shared",
        vec![],
        vec![],
    );
    dead_cal.provenance = Provenance::Google;
    dead_cal.is_selected = true;
    db.upsert_calendar(&dead_cal).unwrap();
    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            (200, r##"{"items":[{"id":"ok@group.calendar.google.com","summary":"Healthy","timeZone":"Asia/Jakarta","accessRole":"owner","primary":true,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"dead@group.calendar.google.com","summary":"Dead Shared","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/cal/calendars/dead%40group.calendar.google.com/events") {
            (404, r#"{"error":{"code":404,"message":"Not Found"}}"#.to_string())
        } else if method == "GET" && target.contains("/cal/calendars/ok%40group.calendar.google.com/events") {
            (200, r#"{"items":[{"id":"g_ok","summary":"Healthy Event","status":"confirmed","start":{"dateTime":"2026-12-20T09:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-20T10:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-20T09:00:00Z"}],"nextSyncToken":"tok_ok"}"#.to_string())
        } else if method == "GET" && target.contains("/users/@me/lists") {
            (200, r#"{"items":[]}"#.to_string())
        } else {
            (404, format!("unexpected: {method} {target}"))
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine
        .pull_all(
            "tok_ok",
            None,
            Utc.with_ymd_and_hms(2026, 12, 20, 0, 0, 0).unwrap(),
        )
        .await
        .unwrap();
    assert!(
        db.get_calendar("dead@group.calendar.google.com").unwrap().is_none(),
        "dead calendar row must be dropped from active calendars"
    );
    assert!(db.get_calendar("ok@group.calendar.google.com").unwrap().is_some());
    let ev = db.get_event("g_ok").unwrap().expect("healthy calendar event stored");
    assert_eq!(ev.summary, "Healthy Event");
    assert!(db.list_sync_issues().unwrap().is_empty());
}

#[tokio::test]
async fn flush_queue_honors_retry_after_header_for_429() {
    let db = Db::open_in_memory().unwrap();
    let cal = sample_calendar("cal_retry", "Retry Cal", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();
    let mut ev = sample_event(
        "g_ev_retry",
        "cal_retry",
        "Retry Event",
        "2026-12-20T09:00:00Z",
        "2026-12-20T10:00:00Z",
    );
    ev.provenance = Provenance::Google;
    db.upsert_event(&ev).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "grp_retry".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "g_ev_retry".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: serde_json::json!({
            "calendarId": "cal_retry",
            "event": ev,
            "expectedEtag": null
        })
        .to_string(),
    }])
    .unwrap();

    let base = spawn_mock_http_server_with_response_headers(|method, target, _body, _hdrs| async move {
        if method == "PATCH" && target.contains("/cal/calendars/cal_retry/events/g_ev_retry") {
            (
                429,
                r#"{"error":{"message":"Rate Limit Exceeded"}}"#.to_string(),
                "Retry-After: 7\r\n".to_string(),
            )
        } else {
            (404, format!("unexpected: {method} {target}"), String::new())
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let now = Utc::now();
    let outcome = engine.flush_queue_with_remaps("tok", now).await.unwrap();
    assert!(!outcome.executed_any);
    let (retry_count, retry_after, error): (i64, Option<String>, Option<String>) = db
        .conn
        .lock()
        .unwrap()
        .query_row(
            "SELECT retry_count, retry_after, last_error FROM sync_queue WHERE entity_id='g_ev_retry'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(retry_count, 1);
    let ra = retry_after.expect("retry_after recorded");
    let when = chrono::DateTime::parse_from_rfc3339(&ra).expect("rfc3339");
    let delta = when.timestamp() - Utc::now().timestamp();
    assert!((5..=8).contains(&delta), "Retry-After ~7s recorded, got {delta}s");
    let msg = error.unwrap();
    assert!(msg.contains("retry after 7s"), "{msg}");
}

fn account_row(id: &str, email: &str, primary: bool) -> AccountRecord {
    AccountRecord {
        id: id.to_string(),
        provider: "google".to_string(),
        account_email: email.to_string(),
        display_name: Some(id.to_string()),
        is_primary: primary,
        status: AccountStatus::Connected,
        created_at: "2026-01-01T00:00:00Z".to_string(),
        updated_at: "2026-01-01T00:00:00Z".to_string(),
        revoked_at: None,
    }
}

fn set_account_id(db: &Db, table: &str, key_col: &str, key_val: &str, account_id: &str) {
    let conn = db.conn.lock().unwrap();
    conn.execute(
        &format!("UPDATE {table} SET account_id = ?1 WHERE {key_col} = ?2"),
        rusqlite::params![account_id, key_val],
    )
    .unwrap();
}

fn rewrite_backup_account_id(
    tables: &mut serde_json::Map<String, serde_json::Value>,
    table: &str,
    id_key: &str,
    id_val: &str,
    account_id: Option<&str>,
) {
    let rows = tables
        .get_mut(table)
        .and_then(|v| v.as_array_mut())
        .unwrap_or_else(|| panic!("backup table {table} missing"));
    for row in rows {
        let obj = row.as_object_mut().expect("backup row object");
        if obj.get(id_key).and_then(|v| v.as_str()) == Some(id_val) {
            match account_id {
                Some(value) => {
                    obj.insert("account_id".to_string(), serde_json::json!(value));
                }
                None => {
                    obj.remove("account_id");
                }
            }
        }
    }
}

#[test]
fn accounts_upsert_list_update_and_camel_case_dto() {
    let db = Db::open_in_memory().unwrap();
    let seeded = db.list_accounts().unwrap();
    assert_eq!(seeded.len(), 1);
    assert_eq!(seeded[0].id, "local");

    let mut a1 = account_row("a1", "one@example.com", true);
    a1.revoked_at = Some("2026-01-03T10:00:00Z".to_string());
    db.upsert_account(&a1).unwrap();
    let rows = db.list_accounts().unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], a1, "primary account orders first");
    assert_eq!(rows[1].id, "local");

    let mut updated = account_row("a1", "changed@example.com", false);
    updated.display_name = None;
    updated.status = AccountStatus::Offline;
    updated.updated_at = "2026-02-01T12:00:00Z".to_string();
    updated.revoked_at = None;
    db.upsert_account(&updated).unwrap();
    let rows = db.list_accounts().unwrap();
    assert_eq!(rows.len(), 2);
    let row = rows.iter().find(|a| a.id == "a1").unwrap();
    assert_eq!(row, &updated);
    assert_eq!(row.created_at, a1.created_at, "created_at preserved on update");

    let value = serde_json::to_value(AccountDto::from(updated.clone())).unwrap();
    assert_eq!(value["accountEmail"], "changed@example.com");
    assert!(value["displayName"].is_null());
    assert_eq!(value["isPrimary"], false);
    assert_eq!(value["status"], "offline");
    assert!(value["revokedAt"].is_null());
    assert_eq!(value["createdAt"], "2026-01-01T00:00:00Z");

    for (raw, expected) in [
        ("connected", AccountStatus::Connected),
        ("reauth", AccountStatus::Reauth),
        ("error", AccountStatus::Error),
        ("offline", AccountStatus::Offline),
        ("revoked", AccountStatus::Revoked),
        ("unexpected", AccountStatus::Revoked),
    ] {
        assert_eq!(AccountStatus::from_db(raw), expected);
        assert_eq!(expected.as_str(), if raw == "unexpected" { "revoked" } else { raw });
    }
}

#[test]
fn remove_account_atomically_cascades_only_that_account() {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account_row("a1", "one@example.com", true)).unwrap();
    db.upsert_account(&account_row("a2", "two@example.com", false)).unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();

    db.upsert_calendar(&sample_calendar("c_a1", "A1 Cal", vec![], vec![]))
        .unwrap();
    db.upsert_calendar(&sample_calendar("c_a2", "A2 Cal", vec![], vec![]))
        .unwrap();
    db.upsert_event(&sample_event(
        "e_a1",
        "c_a1",
        "A1Meeting",
        "2026-12-30T09:00:00Z",
        "2026-12-30T10:00:00Z",
    ))
    .unwrap();
    db.upsert_event(&sample_event(
        "e_a2",
        "c_a2",
        "A2Meeting",
        "2026-12-30T11:00:00Z",
        "2026-12-30T12:00:00Z",
    ))
    .unwrap();
    for id in ["c_a1", "c_a2"] {
        set_account_id(&db, "calendars", "id", id, &id[2..]);
    }
    for id in ["e_a1", "e_a2"] {
        set_account_id(&db, "events", "id", id, &id[2..]);
    }
    db.upsert_task_list(&TaskListRecord {
        id: "tl_a1".into(),
        title: "A1 Tasks".into(),
        is_default: true,
        provenance: Provenance::Local,
        updated_at: "2026-12-30T10:00:00Z".into(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
    db.upsert_task_list(&TaskListRecord {
        id: "tl_a2".into(),
        title: "A2 Tasks".into(),
        is_default: false,
        provenance: Provenance::Local,
        updated_at: "2026-12-30T10:00:00Z".into(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
    for id in ["tl_a1", "tl_a2"] {
        set_account_id(&db, "task_lists", "id", id, &id[3..]);
    }
    for (task_id, list_id, acc) in [("t_a1", "tl_a1", "a1"), ("t_a2", "tl_a2", "a2")] {
        db.upsert_task(&TaskRecord {
            id: task_id.into(),
            task_list_id: list_id.into(),
            title: format!("Task {task_id}"),
            notes: String::new(),
            due_date: None,
            status: TaskStatus::NeedsAction,
            completed_at: None,
            position: "0001".into(),
            parent_task_id: None,
            provenance: Provenance::Local,
            updated_at: "2026-12-30T10:00:00Z".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        set_account_id(&db, "tasks", "id", task_id, acc);
    }
    for (event_id, acc) in [("e_a1", "a1"), ("e_a2", "a2")] {
        db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: format!("grp-{event_id}"),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: event_id.into(),
            action: SyncQueueAction::Create,
            payload_json: "{}".into(),
        }])
        .unwrap();
        set_account_id(&db, "sync_queue", "entity_id", event_id, acc);
        db.insert_conflict(
            ConflictEntityType::Event,
            event_id,
            "conflict",
            "{}",
            "{}",
            "diverged",
            now,
        )
        .unwrap();
        set_account_id(&db, "sync_conflicts", "entity_id", event_id, acc);
        db.record_sync_issue(SyncIssueScope::Calendar, &format!("c_{acc}"), "boom", now)
            .unwrap();
        set_account_id(&db, "sync_issues", "target_id", &format!("c_{acc}"), acc);
        db.mark_reminder_fired(event_id, "2026-12-30T09:00:00Z", 10, "2026-12-30T08:50:00Z")
            .unwrap();
        set_account_id(&db, "fired_reminders", "event_id", event_id, acc);
        db.insert_snoozed_reminder(
            event_id,
            "2026-12-30T09:00:00Z",
            "2026-12-30T09:10:00Z",
        )
        .unwrap();
    }

    db.remove_account("a1").unwrap();
    let ids: Vec<String> = db.list_accounts().unwrap().into_iter().map(|a| a.id).collect();
    assert!(ids.contains(&"local".to_string()));
    assert!(ids.contains(&"a2".to_string()));
    assert!(!ids.contains(&"a1".to_string()));

    let conn = db.conn.lock().unwrap();
    let count = |table: &str, account: &str| -> i64 {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE account_id = ?1"),
            rusqlite::params![account],
            |row| row.get(0),
        )
        .unwrap()
    };
    for table in [
        "calendars",
        "events",
        "task_lists",
        "tasks",
        "sync_queue",
        "sync_conflicts",
        "sync_issues",
        "fired_reminders",
    ] {
        assert_eq!(count(table, "a1"), 0, "{table} leaked a1 rows");
        assert_eq!(count(table, "a2"), 1, "{table} lost a2 rows");
        assert_eq!(count(table, "local"), 0, "{table} touched local rows");
    }
    let snooze_a1: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM snoozed_reminders WHERE event_id = 'e_a1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let snooze_a2: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM snoozed_reminders WHERE event_id = 'e_a2'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(snooze_a1, 0);
    assert_eq!(snooze_a2, 1);
    drop(conn);

    assert!(db.search_fts("A1Meeting", 10).unwrap().events.is_empty());
    assert_eq!(db.search_fts("A2Meeting", 10).unwrap().events.len(), 1);
    db.remove_account("unknown-account").unwrap();
    assert_eq!(db.list_accounts().unwrap().len(), 2);
}

#[test]
fn backup_restore_legacy_without_accounts_seeds_defaults_and_preserves_rows() {
    let db = Db::open_in_memory().unwrap();
    let mut g_cal = sample_calendar("cal1", "Primary", vec![], vec![]);
    g_cal.provenance = Provenance::Google;
    db.upsert_calendar(&g_cal).unwrap();
    let mut g_ev = sample_event(
        "e1",
        "cal1",
        "Meeting",
        "2026-12-30T09:00:00Z",
        "2026-12-30T10:00:00Z",
    );
    g_ev.provenance = Provenance::Google;
    db.upsert_event(&g_ev).unwrap();

    let path = temp_backup_file("legacy-accounts");
    let path_s = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);
    let sum = db.backup_to(&path_s).unwrap();
    assert_eq!(sum.tables.get("accounts"), Some(&1));

    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    doc["version"] = serde_json::json!(CURRENT_SCHEMA_VERSION - 1);
    let tables = doc["tables"].as_object_mut().unwrap();
    tables.remove("accounts");
    for rows in tables.values_mut() {
        if let Some(arr) = rows.as_array_mut() {
            for row in arr {
                if let Some(obj) = row.as_object_mut() {
                    obj.remove("account_id");
                }
            }
        }
    }
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();

    let dst = Db::open_in_memory().unwrap();
    let rs = dst.restore_from(&path_s).unwrap();
    assert_eq!(rs.version, CURRENT_SCHEMA_VERSION - 1);
    assert_eq!(rs.tables["events"], 1);
    assert_eq!(rs.tables.get("accounts"), None);

    let accounts = dst.list_accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    assert!(accounts.iter().any(|a| a.id == "local"));
    let google = accounts.iter().find(|a| a.id == "google-1").expect("google account seeded");
    assert_eq!(google.provider, "google");
    assert!(google.is_primary);
    assert_eq!(google.status, AccountStatus::Connected);

    let conn = dst.conn.lock().unwrap();
    let cal_acc: String = conn
        .query_row("SELECT account_id FROM calendars WHERE id = 'cal1'", [], |r| r.get(0))
        .unwrap();
    let ev_acc: String = conn
        .query_row("SELECT account_id FROM events WHERE id = 'e1'", [], |r| r.get(0))
        .unwrap();
    drop(conn);
    assert_eq!(cal_acc, "google-1");
    assert_eq!(ev_acc, "google-1");
    assert_eq!(dst.get_event("e1").unwrap().unwrap().summary, "Meeting");
    assert_eq!(dst.list_calendars().unwrap().len(), 1);
    assert!(!dst.search_fts("Meeting", 10).unwrap().events.is_empty());

    let _ = std::fs::remove_file(&path);
}

#[test]
fn backup_restore_account_less_partial_preserves_explicit_account_ids() {
    let db = Db::open_in_memory().unwrap();
    let now = Utc.with_ymd_and_hms(2026, 12, 30, 10, 0, 0).unwrap();

    let mut gcal_legacy = sample_calendar("gcal_legacy", "Google Legacy", vec![], vec![]);
    gcal_legacy.provenance = Provenance::Google;
    db.upsert_calendar(&gcal_legacy).unwrap();
    let mut gcal_explicit = sample_calendar("gcal_explicit", "Google Explicit", vec![], vec![]);
    gcal_explicit.provenance = Provenance::Google;
    db.upsert_calendar(&gcal_explicit).unwrap();
    db.upsert_calendar(&sample_calendar("lcal", "Local", vec![], vec![]))
        .unwrap();
    let mut lcal_explicit = sample_calendar("lcal_explicit", "Local Explicit", vec![], vec![]);
    lcal_explicit.provenance = Provenance::Demo;
    db.upsert_calendar(&lcal_explicit).unwrap();
    set_account_id(&db, "calendars", "id", "gcal_explicit", "a2");
    set_account_id(&db, "calendars", "id", "lcal_explicit", "a1");

    let mut gev_legacy = sample_event(
        "gev_legacy",
        "gcal_legacy",
        "Google Legacy",
        "2026-12-30T09:00:00Z",
        "2026-12-30T10:00:00Z",
    );
    gev_legacy.provenance = Provenance::Google;
    db.upsert_event(&gev_legacy).unwrap();
    let mut gev_parent = sample_event(
        "gev_parent",
        "gcal_legacy",
        "Google Parent Demo",
        "2026-12-30T10:00:00Z",
        "2026-12-30T11:00:00Z",
    );
    gev_parent.provenance = Provenance::Demo;
    db.upsert_event(&gev_parent).unwrap();
    let mut gev_explicit = sample_event(
        "gev_explicit",
        "gcal_legacy",
        "Google Explicit",
        "2026-12-30T11:00:00Z",
        "2026-12-30T12:00:00Z",
    );
    gev_explicit.provenance = Provenance::Google;
    db.upsert_event(&gev_explicit).unwrap();
    db.upsert_event(&sample_event(
        "lev",
        "lcal",
        "Local",
        "2026-12-30T12:00:00Z",
        "2026-12-30T13:00:00Z",
    ))
    .unwrap();
    let mut lev_explicit = sample_event(
        "lev_explicit",
        "lcal",
        "Local Explicit",
        "2026-12-30T13:00:00Z",
        "2026-12-30T14:00:00Z",
    );
    lev_explicit.provenance = Provenance::Demo;
    db.upsert_event(&lev_explicit).unwrap();
    set_account_id(&db, "events", "id", "gev_explicit", "a2");
    set_account_id(&db, "events", "id", "lev_explicit", "a1");

    db.upsert_task_list(&TaskListRecord {
        id: "gtl_legacy".into(),
        title: "Google Tasks Legacy".into(),
        is_default: true,
        provenance: Provenance::Google,
        updated_at: "2026-12-30T10:00:00Z".into(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
    db.upsert_task_list(&TaskListRecord {
        id: "gtl_explicit".into(),
        title: "Google Tasks Explicit".into(),
        is_default: false,
        provenance: Provenance::Google,
        updated_at: "2026-12-30T10:00:00Z".into(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
    db.upsert_task_list(&TaskListRecord {
        id: "ltl".into(),
        title: "Local Tasks".into(),
        is_default: false,
        provenance: Provenance::Demo,
        updated_at: "2026-12-30T10:00:00Z".into(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
    set_account_id(&db, "task_lists", "id", "gtl_explicit", "a2");

    let task_seed = |id: &str, list: &str, title: &str, provenance: Provenance| TaskRecord {
        id: id.into(),
        task_list_id: list.into(),
        title: title.into(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "0001".into(),
        parent_task_id: None,
        provenance,
        updated_at: "2026-12-30T10:00:00Z".into(),
        etag: None,
        deleted_at: None,
    };
    db.upsert_task(&task_seed("gt_legacy", "gtl_legacy", "Google Task Legacy", Provenance::Google))
        .unwrap();
    db.upsert_task(&task_seed("gt_parent", "gtl_legacy", "Google Parent Demo", Provenance::Demo))
        .unwrap();
    db.upsert_task(&task_seed("gt_explicit", "gtl_legacy", "Google Task Explicit", Provenance::Google))
        .unwrap();
    db.upsert_task(&task_seed("lt", "ltl", "Local Task", Provenance::Demo))
        .unwrap();
    db.upsert_task(&task_seed("lt_explicit", "ltl", "Local Task Explicit", Provenance::Demo))
        .unwrap();
    set_account_id(&db, "tasks", "id", "gt_explicit", "a2");
    set_account_id(&db, "tasks", "id", "lt_explicit", "a1");

    db.enqueue_sync_ops(&[
        NewSyncQueueOp {
            txn_group_id: "q-legacy".into(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "gcal_legacy".into(),
            action: SyncQueueAction::Create,
            payload_json: "{}".into(),
        },
        NewSyncQueueOp {
            txn_group_id: "q-explicit".into(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "gcal_explicit".into(),
            action: SyncQueueAction::Create,
            payload_json: "{}".into(),
        },
        NewSyncQueueOp {
            txn_group_id: "q-local".into(),
            step_index: 0,
            entity_type: SyncQueueEntity::Calendar,
            entity_id: "lcal".into(),
            action: SyncQueueAction::Create,
            payload_json: "{}".into(),
        },
        NewSyncQueueOp {
            txn_group_id: "q-local-explicit".into(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "lev_explicit".into(),
            action: SyncQueueAction::Create,
            payload_json: "{}".into(),
        },
    ])
    .unwrap();
    set_account_id(&db, "sync_queue", "entity_id", "gcal_explicit", "a2");
    set_account_id(&db, "sync_queue", "entity_id", "lev_explicit", "a1");

    db.insert_conflict(
        ConflictEntityType::Event,
        "gev_legacy",
        "legacy conflict",
        "{}",
        "{}",
        "diverged",
        now,
    )
    .unwrap();
    db.insert_conflict(
        ConflictEntityType::Event,
        "gev_explicit",
        "explicit conflict",
        "{}",
        "{}",
        "diverged",
        now,
    )
    .unwrap();
    db.insert_conflict(
        ConflictEntityType::Event,
        "lev",
        "local conflict",
        "{}",
        "{}",
        "diverged",
        now,
    )
    .unwrap();
    set_account_id(&db, "sync_conflicts", "entity_id", "gev_explicit", "a2");

    db.mark_reminder_fired("gev_legacy", "2026-12-30T09:00:00Z", 10, "2026-12-30T08:50:00Z")
        .unwrap();
    db.mark_reminder_fired("gev_explicit", "2026-12-30T11:00:00Z", 10, "2026-12-30T10:50:00Z")
        .unwrap();
    db.mark_reminder_fired("lev", "2026-12-30T12:00:00Z", 10, "2026-12-30T11:50:00Z")
        .unwrap();
    set_account_id(&db, "fired_reminders", "event_id", "gev_explicit", "a2");

    db.record_sync_issue(SyncIssueScope::Calendar, "gcal_legacy", "legacy cal issue", now)
        .unwrap();
    db.record_sync_issue(SyncIssueScope::Calendar, "gcal_explicit", "explicit cal issue", now)
        .unwrap();
    db.record_sync_issue(SyncIssueScope::Calendar, "lcal", "local cal issue", now)
        .unwrap();
    db.record_sync_issue(SyncIssueScope::TaskList, "gtl_legacy", "legacy tasks issue", now)
        .unwrap();
    db.record_sync_issue(SyncIssueScope::TaskList, "gtl_explicit", "explicit tasks issue", now)
        .unwrap();
    db.record_sync_issue(SyncIssueScope::Tasks, "tasks", "global tasks issue", now)
        .unwrap();
    set_account_id(&db, "sync_issues", "target_id", "gcal_explicit", "a2");
    set_account_id(&db, "sync_issues", "target_id", "gtl_explicit", "a2");

    let path = temp_backup_file("legacy-partial-explicit");
    let path_s = path.to_string_lossy().to_string();
    let _ = std::fs::remove_file(&path);
    db.backup_to(&path_s).unwrap();

    let mut doc: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    doc["version"] = serde_json::json!(CURRENT_SCHEMA_VERSION - 1);
    let tables = doc["tables"].as_object_mut().unwrap();
    tables.remove("accounts");

    rewrite_backup_account_id(tables, "calendars", "id", "gcal_legacy", Some(""));
    rewrite_backup_account_id(tables, "calendars", "id", "lcal", None);
    rewrite_backup_account_id(tables, "events", "id", "gev_legacy", None);
    rewrite_backup_account_id(tables, "events", "id", "gev_parent", Some(""));
    rewrite_backup_account_id(tables, "events", "id", "lev", None);
    rewrite_backup_account_id(tables, "task_lists", "id", "gtl_legacy", Some(""));
    rewrite_backup_account_id(tables, "task_lists", "id", "ltl", None);
    rewrite_backup_account_id(tables, "tasks", "id", "gt_legacy", None);
    rewrite_backup_account_id(tables, "tasks", "id", "gt_parent", Some(""));
    rewrite_backup_account_id(tables, "tasks", "id", "lt", None);
    rewrite_backup_account_id(tables, "sync_queue", "entity_id", "gcal_legacy", Some(""));
    rewrite_backup_account_id(tables, "sync_queue", "entity_id", "lcal", None);
    rewrite_backup_account_id(tables, "sync_conflicts", "entity_id", "gev_legacy", Some(""));
    rewrite_backup_account_id(tables, "sync_conflicts", "entity_id", "lev", None);
    rewrite_backup_account_id(tables, "fired_reminders", "event_id", "gev_legacy", Some(""));
    rewrite_backup_account_id(tables, "fired_reminders", "event_id", "lev", None);
    rewrite_backup_account_id(tables, "sync_issues", "target_id", "gcal_legacy", Some(""));
    rewrite_backup_account_id(tables, "sync_issues", "target_id", "lcal", None);
    rewrite_backup_account_id(tables, "sync_issues", "target_id", "gtl_legacy", None);
    rewrite_backup_account_id(tables, "sync_issues", "target_id", "tasks", Some(""));
    std::fs::write(&path, serde_json::to_string(&doc).unwrap()).unwrap();

    let dst = Db::open_in_memory().unwrap();
    let rs = dst.restore_from(&path_s).unwrap();
    assert_eq!(rs.version, CURRENT_SCHEMA_VERSION - 1);
    assert_eq!(rs.tables["calendars"], 4);
    assert_eq!(rs.tables["events"], 5);
    assert_eq!(rs.tables["task_lists"], 3);
    assert_eq!(rs.tables["tasks"], 5);

    let accounts = dst.list_accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    assert!(
        accounts.iter().all(|a| a.id == "local" || a.id == "google-1"),
        "must not invent account rows for explicit ids"
    );
    assert!(accounts.iter().any(|a| a.id == "local"));
    let google = accounts
        .iter()
        .find(|a| a.id == "google-1")
        .expect("google account seeded");
    assert_eq!(google.provider, "google");
    assert_eq!(google.account_email, "google");
    assert!(google.is_primary);
    assert_eq!(google.status, AccountStatus::Connected);

    let conn = dst.conn.lock().unwrap();
    let account_of = |table: &str, key_col: &str, key_val: &str| -> String {
        conn.query_row(
            &format!("SELECT account_id FROM {table} WHERE {key_col} = ?1"),
            rusqlite::params![key_val],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(account_of("calendars", "id", "gcal_legacy"), "google-1");
    assert_eq!(account_of("calendars", "id", "gcal_explicit"), "a2");
    assert_eq!(account_of("calendars", "id", "lcal"), "local");
    assert_eq!(account_of("calendars", "id", "lcal_explicit"), "a1");
    assert_eq!(account_of("events", "id", "gev_legacy"), "google-1");
    assert_eq!(account_of("events", "id", "gev_parent"), "google-1");
    assert_eq!(account_of("events", "id", "gev_explicit"), "a2");
    assert_eq!(account_of("events", "id", "lev"), "local");
    assert_eq!(account_of("events", "id", "lev_explicit"), "a1");
    assert_eq!(account_of("task_lists", "id", "gtl_legacy"), "google-1");
    assert_eq!(account_of("task_lists", "id", "gtl_explicit"), "a2");
    assert_eq!(account_of("task_lists", "id", "ltl"), "local");
    assert_eq!(account_of("tasks", "id", "gt_legacy"), "google-1");
    assert_eq!(account_of("tasks", "id", "gt_parent"), "google-1");
    assert_eq!(account_of("tasks", "id", "gt_explicit"), "a2");
    assert_eq!(account_of("tasks", "id", "lt"), "local");
    assert_eq!(account_of("tasks", "id", "lt_explicit"), "a1");
    assert_eq!(account_of("sync_queue", "entity_id", "gcal_legacy"), "google-1");
    assert_eq!(account_of("sync_queue", "entity_id", "gcal_explicit"), "a2");
    assert_eq!(account_of("sync_queue", "entity_id", "lcal"), "local");
    assert_eq!(account_of("sync_queue", "entity_id", "lev_explicit"), "a1");
    assert_eq!(account_of("sync_conflicts", "entity_id", "gev_legacy"), "google-1");
    assert_eq!(account_of("sync_conflicts", "entity_id", "gev_explicit"), "a2");
    assert_eq!(account_of("sync_conflicts", "entity_id", "lev"), "local");
    assert_eq!(account_of("fired_reminders", "event_id", "gev_legacy"), "google-1");
    assert_eq!(account_of("fired_reminders", "event_id", "gev_explicit"), "a2");
    assert_eq!(account_of("fired_reminders", "event_id", "lev"), "local");
    assert_eq!(account_of("sync_issues", "target_id", "gcal_legacy"), "google-1");
    assert_eq!(account_of("sync_issues", "target_id", "gcal_explicit"), "a2");
    assert_eq!(account_of("sync_issues", "target_id", "lcal"), "local");
    assert_eq!(account_of("sync_issues", "target_id", "gtl_legacy"), "google-1");
    assert_eq!(account_of("sync_issues", "target_id", "gtl_explicit"), "a2");
    assert_eq!(account_of("sync_issues", "target_id", "tasks"), "google-1");
    drop(conn);

    assert_eq!(dst.list_calendars().unwrap().len(), 4);
    assert_eq!(dst.list_task_lists().unwrap().len(), 3);
    assert_eq!(dst.list_tasks(None, true).unwrap().len(), 5);
    assert_eq!(dst.get_event("gev_explicit").unwrap().unwrap().summary, "Google Explicit");
    assert!(!dst.search_fts("Google Explicit", 10).unwrap().events.is_empty());

    let _ = std::fs::remove_file(&path);
}

#[test]
fn legacy_indonesian_language_value_loads_as_english() {
    let lang: Language = serde_json::from_str("\"id\"").unwrap();
    assert_eq!(lang, Language::En);
    assert_eq!(serde_json::to_string(&lang).unwrap(), "\"en\"");

    let patch: gcalendar_lib::models::AppSettingsPatch =
        serde_json::from_str(r#"{"language":"id"}"#).unwrap();
    let mut settings = gcalendar_lib::models::AppSettings::default();
    settings.apply_patch(patch);
    assert_eq!(settings.language, Language::En);
}

// ─────────────────────────────────────────────────────────────────────────────
// P1 28a — batch upsert (upsert_events_batch/upsert_tasks_batch + batch pull apply)
// ─────────────────────────────────────────────────────────────────────────────

fn sample_task_record(id: &str, task_list_id: &str, title: &str) -> TaskRecord {
    TaskRecord {
        id: id.to_string(),
        task_list_id: task_list_id.to_string(),
        title: title.to_string(),
        notes: String::new(),
        due_date: None,
        status: TaskStatus::NeedsAction,
        completed_at: None,
        position: "0001".to_string(),
        parent_task_id: None,
        provenance: Provenance::Google,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    }
}

fn setup_batch_fixture(db: &Db) {
    let cal = sample_calendar("cal_batch", "Batch Cal", vec![], vec![]);
    db.upsert_calendar(&cal).unwrap();
    db.upsert_task_list(&TaskListRecord {
        id: "tl_batch".to_string(),
        title: "Batch List".to_string(),
        is_default: true,
        provenance: Provenance::Google,
        updated_at: "2026-12-02T00:00:00Z".to_string(),
        etag: None,
        deleted_at: None,
    })
    .unwrap();
}

#[test]
fn batch_upsert_rolls_back_atomically_on_failure() {
    let db = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db);

    // Valid event + event referencing a missing calendar (FK violation) → whole batch rolls back.
    let ev_ok = sample_event("ev_ok", "cal_batch", "Event Keep", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    let ev_bad = sample_event("ev_bad", "cal_missing", "Event Boom", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    let res = db.upsert_events_batch(&[ev_ok, ev_bad]);
    assert!(res.is_err());
    assert!(db.get_event("ev_ok").unwrap().is_none());
    assert!(db.get_event("ev_bad").unwrap().is_none());

    // Valid task + task referencing a missing task list → whole batch rolls back.
    let task_ok = sample_task_record("task_ok", "tl_batch", "Task Keep");
    let task_bad = sample_task_record("task_bad", "tl_missing", "Task Boom");
    let res = db.upsert_tasks_batch(&[task_ok, task_bad]);
    assert!(res.is_err());
    assert!(db.get_task("task_ok").unwrap().is_none());
    assert!(db.get_task("task_bad").unwrap().is_none());

    // Batch with duplicate ids succeeds; last write wins.
    let mut dup_a = sample_event("ev_dup", "cal_batch", "Dup V1", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    dup_a.provenance = Provenance::Google;
    let mut dup_b = dup_a.clone();
    dup_b.summary = "Dup V2".to_string();
    let changed = db.upsert_events_batch(&[dup_a, dup_b]).unwrap();
    assert!(changed);
    assert_eq!(db.get_event("ev_dup").unwrap().unwrap().summary, "Dup V2");

    // Empty batch reports no change.
    assert!(!db.upsert_events_batch(&[]).unwrap());
    assert!(!db.upsert_tasks_batch(&[]).unwrap());
}

#[test]
fn apply_pulled_events_batch_skips_pending_event_and_calendar() {
    let db = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db);
    let mut cal_pending = sample_calendar("cal_pending", "Pending Cal", vec![], vec![]);
    cal_pending.provenance = Provenance::Google;
    db.upsert_calendar(&cal_pending).unwrap();

    // Local edit queued for event evt_p → remote pull must NOT overwrite it.
    let mut local_ev = sample_event("evt_p", "cal_batch", "Local Summary", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    local_ev.provenance = Provenance::Google;
    db.upsert_event(&local_ev).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "g_evt_p".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Event,
        entity_id: "evt_p".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: "{}".to_string(),
    }])
    .unwrap();
    // Pending queue entry on the calendar itself → its events are skipped too.
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "g_cal_p".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Calendar,
        entity_id: "cal_pending".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: "{}".to_string(),
    }])
    .unwrap();

    let mut remote_evt_p = sample_event("evt_p", "cal_batch", "Remote Summary", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    remote_evt_p.provenance = Provenance::Google;
    let mut remote_cal_ev = sample_event("evt_cal", "cal_pending", "Remote Cal Event", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    remote_cal_ev.provenance = Provenance::Google;
    let mut remote_free = sample_event("evt_free", "cal_batch", "Free Event", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    remote_free.provenance = Provenance::Google;

    let now = Utc.with_ymd_and_hms(2026, 12, 10, 1, 0, 0).unwrap();
    let changed = apply_pulled_events_with_lww_check(
        &db,
        vec![remote_evt_p, remote_cal_ev, remote_free],
        now,
    )
    .unwrap();
    assert!(changed);
    assert_eq!(db.get_event("evt_p").unwrap().unwrap().summary, "Local Summary");
    assert!(db.get_event("evt_cal").unwrap().is_none());
    assert_eq!(db.get_event("evt_free").unwrap().unwrap().summary, "Free Event");
}

#[test]
fn apply_pulled_tasks_batch_skips_pending_task() {
    let db = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db);

    let mut local_task = sample_task_record("task_p", "tl_batch", "Local Task");
    local_task.updated_at = "2026-12-02T00:00:00Z".to_string();
    db.upsert_task(&local_task).unwrap();
    db.enqueue_sync_ops(&[NewSyncQueueOp {
        txn_group_id: "g_task_p".to_string(),
        step_index: 0,
        entity_type: SyncQueueEntity::Task,
        entity_id: "task_p".to_string(),
        action: SyncQueueAction::Patch,
        payload_json: "{}".to_string(),
    }])
    .unwrap();

    let remote_pending = sample_task_record("task_p", "tl_batch", "Remote Task");
    let remote_free = sample_task_record("task_free", "tl_batch", "Free Task");
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 1, 0, 0).unwrap();
    let changed = apply_pulled_tasks_with_lww_check(&db, vec![remote_pending, remote_free], now).unwrap();
    assert!(changed);
    assert_eq!(db.get_task("task_p").unwrap().unwrap().title, "Local Task");
    assert_eq!(db.get_task("task_free").unwrap().unwrap().title, "Free Task");

    // Batch where every entity is pending reports no change.
    let untouched = apply_pulled_tasks_with_lww_check(
        &db,
        vec![sample_task_record("task_p", "tl_batch", "Remote Again")],
        now,
    )
    .unwrap();
    assert!(!untouched);
    assert_eq!(db.get_task("task_p").unwrap().unwrap().title, "Local Task");
}

#[test]
fn batch_upserted_rows_are_found_by_fts() {
    let db = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db);

    let mut ev = sample_event("ev_fts_batch", "cal_batch", "QuixoticZebra Planning", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    ev.description = "FtsBatchEventToken notes".to_string();
    ev.provenance = Provenance::Google;
    let task = sample_task_record("task_fts_batch", "tl_batch", "FtsBatchTaskToken write report");

    assert!(db.upsert_events_batch(&[ev]).unwrap());
    assert!(db.upsert_tasks_batch(&[task]).unwrap());

    let res = db.search_fts("FtsBatchEventToken", 10).unwrap();
    assert!(res.events.iter().any(|e| e.event_id == "ev_fts_batch"));
    let res = db.search_fts("FtsBatchTaskToken", 10).unwrap();
    assert!(res.tasks.iter().any(|t| t.id == "task_fts_batch"));
}

#[test]
fn batch_apply_matches_row_by_row_on_fixture_n100() {
    let db_rows = Db::open_in_memory().unwrap();
    let db_batch = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db_rows);
    setup_batch_fixture(&db_batch);
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 1, 0, 0).unwrap();

    let events: Vec<EventRecord> = (0..100)
        .map(|i| {
            let mut ev = sample_event(
                &format!("ev_parity_{i:03}"),
                "cal_batch",
                &format!("Parity Event {i:03}"),
                "2026-12-02T02:00:00Z",
                "2026-12-02T03:00:00Z",
            );
            ev.provenance = Provenance::Google;
            ev.updated_at = format!("2026-12-02T00:{:02}:00Z", i % 60);
            ev
        })
        .collect();
    let tasks: Vec<TaskRecord> = (0..100)
        .map(|i| sample_task_record(&format!("task_parity_{i:03}"), "tl_batch", &format!("Parity Task {i:03}")))
        .collect();

    let mut rows_changed = 0usize;
    for ev in events.iter().cloned() {
        if apply_pulled_event_with_lww_check(&db_rows, ev, now).unwrap() {
            rows_changed += 1;
        }
    }
    let batch_changed = apply_pulled_events_with_lww_check(&db_batch, events.clone(), now).unwrap();
    assert_eq!(rows_changed, 100);
    assert!(batch_changed);

    let mut tasks_changed = 0usize;
    for task in tasks.iter().cloned() {
        if apply_pulled_task_with_lww_check(&db_rows, task, now).unwrap() {
            tasks_changed += 1;
        }
    }
    let tasks_batch_changed = apply_pulled_tasks_with_lww_check(&db_batch, tasks.clone(), now).unwrap();
    assert_eq!(tasks_changed, 100);
    assert!(tasks_batch_changed);

    for ev in &events {
        let a = serde_json::to_value(db_rows.get_event(&ev.id).unwrap().unwrap()).unwrap();
        let b = serde_json::to_value(db_batch.get_event(&ev.id).unwrap().unwrap()).unwrap();
        assert_eq!(a, b, "event parity mismatch for {}", ev.id);
    }
    for task in &tasks {
        let a = serde_json::to_value(db_rows.get_task(&task.id).unwrap().unwrap()).unwrap();
        let b = serde_json::to_value(db_batch.get_task(&task.id).unwrap().unwrap()).unwrap();
        assert_eq!(a, b, "task parity mismatch for {}", task.id);
    }
}

#[test]
fn single_row_apply_functions_agree_with_batch_variants() {
    let now = Utc.with_ymd_and_hms(2026, 12, 10, 1, 0, 0).unwrap();

    // Pending-only page: both paths report no change and keep the local row.
    let db_single = Db::open_in_memory().unwrap();
    let db_batch = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db_single);
    setup_batch_fixture(&db_batch);
    for db in [&db_single, &db_batch] {
        let mut local_ev = sample_event("evt_agree", "cal_batch", "Local Agree", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
        local_ev.provenance = Provenance::Google;
        db.upsert_event(&local_ev).unwrap();
        db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: "g_agree".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Event,
            entity_id: "evt_agree".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: "{}".to_string(),
        }])
        .unwrap();
    }
    let mut remote = sample_event("evt_agree", "cal_batch", "Remote Agree", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    remote.provenance = Provenance::Google;
    assert!(!apply_pulled_event_with_lww_check(&db_single, remote.clone(), now).unwrap());
    assert!(!apply_pulled_events_with_lww_check(&db_batch, vec![remote], now).unwrap());
    assert_eq!(db_single.get_event("evt_agree").unwrap().unwrap().summary, "Local Agree");
    assert_eq!(db_batch.get_event("evt_agree").unwrap().unwrap().summary, "Local Agree");

    // Free page: both paths report a change and write the row.
    let db_single = Db::open_in_memory().unwrap();
    let db_batch = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db_single);
    setup_batch_fixture(&db_batch);
    let mut remote_free = sample_event("evt_agree_free", "cal_batch", "Free Agree", "2026-12-02T02:00:00Z", "2026-12-02T03:00:00Z");
    remote_free.provenance = Provenance::Google;
    assert!(apply_pulled_event_with_lww_check(&db_single, remote_free.clone(), now).unwrap());
    assert!(apply_pulled_events_with_lww_check(&db_batch, vec![remote_free], now).unwrap());
    assert_eq!(
        db_single.get_event("evt_agree_free").unwrap().unwrap().summary,
        db_batch.get_event("evt_agree_free").unwrap().unwrap().summary
    );

    // Tasks: same agreement for pending and free rows.
    let db_single = Db::open_in_memory().unwrap();
    let db_batch = Db::open_in_memory().unwrap();
    setup_batch_fixture(&db_single);
    setup_batch_fixture(&db_batch);
    for db in [&db_single, &db_batch] {
        db.upsert_task(&sample_task_record("task_agree", "tl_batch", "Local Agree")).unwrap();
        db.enqueue_sync_ops(&[NewSyncQueueOp {
            txn_group_id: "g_task_agree".to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Task,
            entity_id: "task_agree".to_string(),
            action: SyncQueueAction::Patch,
            payload_json: "{}".to_string(),
        }])
        .unwrap();
    }
    assert!(!apply_pulled_task_with_lww_check(&db_single, sample_task_record("task_agree", "tl_batch", "Remote Agree"), now).unwrap());
    assert!(!apply_pulled_tasks_with_lww_check(&db_batch, vec![sample_task_record("task_agree", "tl_batch", "Remote Agree")], now).unwrap());
    assert_eq!(db_single.get_task("task_agree").unwrap().unwrap().title, "Local Agree");
    assert_eq!(db_batch.get_task("task_agree").unwrap().unwrap().title, "Local Agree");
}

#[tokio::test]
async fn pull_all_500_on_one_calendar_isolates_failure_and_records_issue() {
    let db = Db::open_in_memory().unwrap();
    for (id, summary) in [("cal_bad_500", "Boom"), ("cal_ok", "Healthy")] {
        let mut cal = sample_calendar(id, summary, vec![], vec![]);
        cal.provenance = Provenance::Google;
        cal.is_selected = true;
        db.upsert_calendar(&cal).unwrap();
    }
    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            (200, r##"{"items":[{"id":"cal_bad_500","summary":"Boom","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"cal_ok","summary":"Healthy","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_bad_500/events") {
            (500, r#"{"error":{"code":500,"message":"calendar boom"}}"#.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_ok/events") {
            (200, r#"{"items":[{"id":"g_ok_event","summary":"OK Event","status":"confirmed","start":{"dateTime":"2026-12-02T09:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-02T10:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-02T09:00:00Z"}],"nextSyncToken":"tok_ok"}"#.to_string())
        } else if method == "GET" && target.contains("/users/@me/lists") {
            (200, r#"{"items":[]}"#.to_string())
        } else {
            (200, r#"{"items":[]}"#.to_string())
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    let ev = db
        .get_event("g_ok_event")
        .unwrap()
        .expect("healthy calendar event stored despite sibling 500");
    assert_eq!(ev.summary, "OK Event");
    let issues = db.list_sync_issues().unwrap();
    assert!(issues.iter().any(|i| {
        i.scope == SyncIssueScope::Calendar
            && i.target_id == "cal_bad_500"
            && i.message.contains("calendar cal_bad_500:")
    }), "{issues:?}");
    let ok_cal = db
        .list_calendars()
        .unwrap()
        .into_iter()
        .find(|c| c.id == "cal_ok")
        .expect("cal_ok present");
    assert_eq!(ok_cal.sync_token.as_deref(), Some("tok_ok"));
}

#[tokio::test]
async fn pull_all_auth_401_aborts_batch_without_partial_apply() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let tasks_hits = Arc::new(AtomicUsize::new(0));
    let tasks_hits_c = tasks_hits.clone();
    let db = Db::open_in_memory().unwrap();
    for id in ["cal_auth", "cal_ok"] {
        let mut cal = sample_calendar(id, id, vec![], vec![]);
        cal.provenance = Provenance::Google;
        cal.is_selected = true;
        db.upsert_calendar(&cal).unwrap();
    }
    let base = spawn_mock_http_server(move |method, target, _body| {
        let tasks_hits_c = tasks_hits_c.clone();
        async move {
            if method == "GET" && target.contains("/calendarList") {
                (200, r##"{"items":[{"id":"cal_auth","summary":"Auth","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"cal_ok","summary":"Healthy","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
            } else if method == "GET" && target.contains("/calendars/cal_auth/events") {
                (401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string())
            } else if method == "GET" && target.contains("/calendars/cal_ok/events") {
                (200, r#"{"items":[{"id":"g_must_not_apply","summary":"Nope","status":"confirmed","start":{"dateTime":"2026-12-02T09:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-02T10:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-02T09:00:00Z"}],"nextSyncToken":"tok_ok"}"#.to_string())
            } else if target.contains("/tasks") {
                tasks_hits_c.fetch_add(1, Ordering::SeqCst);
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let err = engine
        .pull_all("revoked_tok", None, Utc::now())
        .await
        .unwrap_err();
    assert_eq!(err.code, AppErrorCode::Auth);
    // Batch aborted: no per-calendar apply happened, and Tasks never ran.
    assert!(db.get_event("g_must_not_apply").unwrap().is_none());
    assert_eq!(tasks_hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn pull_all_auth_401_in_task_list_propagates_auth_error() {
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_tl_ok", "Healthy", vec![], vec![]);
    cal.provenance = Provenance::Google;
    cal.is_selected = true;
    db.upsert_calendar(&cal).unwrap();

    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            (200, r##"{"items":[{"id":"cal_tl_ok","summary":"Healthy","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_tl_ok/events") {
            (200, r#"{"items":[],"nextSyncToken":"tok_ok"}"#.to_string())
        } else if method == "GET" && target.contains("/users/@me/lists") {
            (200, r#"{"items":[{"id":"tl_auth","title":"Auth List"}]}"#.to_string())
        } else if method == "GET" && target.contains("/lists/tl_auth/tasks") {
            (401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string())
        } else {
            (200, r#"{"items":[]}"#.to_string())
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let err = engine
        .pull_all("revoked_tok", None, Utc::now())
        .await
        .unwrap_err();
    assert_eq!(err.code, AppErrorCode::Auth);
}

#[tokio::test]
async fn pull_all_completion_order_does_not_change_final_state() {
    let db = Db::open_in_memory().unwrap();
    for id in ["cal_slow", "cal_fast"] {
        let mut cal = sample_calendar(id, id, vec![], vec![]);
        cal.provenance = Provenance::Google;
        cal.is_selected = true;
        db.upsert_calendar(&cal).unwrap();
    }
    let base = spawn_mock_http_server(move |method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            (200, r##"{"items":[{"id":"cal_slow","summary":"Slow","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"cal_fast","summary":"Fast","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_slow/events") {
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
            (200, r#"{"items":[{"id":"g_slow_ev","summary":"Slow Event","status":"confirmed","start":{"dateTime":"2026-12-02T09:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-02T10:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-02T09:00:00Z"}],"nextSyncToken":"tok_slow"}"#.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_fast/events") {
            (200, r#"{"items":[{"id":"g_fast_ev","summary":"Fast Event","status":"confirmed","start":{"dateTime":"2026-12-02T11:00:00Z","timeZone":"Asia/Jakarta"},"end":{"dateTime":"2026-12-02T12:00:00Z","timeZone":"Asia/Jakarta"},"updated":"2026-12-02T09:00:00Z"}],"nextSyncToken":"tok_fast"}"#.to_string())
        } else if method == "GET" && target.contains("/users/@me/lists") {
            (200, r#"{"items":[]}"#.to_string())
        } else {
            (200, r#"{"items":[]}"#.to_string())
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    assert!(db.get_event("g_slow_ev").unwrap().is_some());
    assert!(db.get_event("g_fast_ev").unwrap().is_some());
    let cals = db.list_calendars().unwrap();
    let tok = |id: &str| {
        cals.iter()
            .find(|c| c.id == id)
            .and_then(|c| c.sync_token.clone())
    };
    assert_eq!(tok("cal_slow").as_deref(), Some("tok_slow"));
    assert_eq!(tok("cal_fast").as_deref(), Some("tok_fast"));
    assert!(db.list_sync_issues().unwrap().is_empty());
}

#[tokio::test]
async fn pull_all_bounds_concurrent_calendar_fetches() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let in_flight_c = in_flight.clone();
    let max_in_flight_c = max_in_flight.clone();

    let db = Db::open_in_memory().unwrap();
    let n = 6usize;
    for i in 0..n {
        let id = format!("conc_cal_{i}");
        let mut cal = sample_calendar(&id, &id, vec![], vec![]);
        cal.provenance = Provenance::Google;
        cal.is_selected = true;
        db.upsert_calendar(&cal).unwrap();
    }
    let items: String = (0..n)
        .map(|i| {
            format!(
                r##"{{"id":"conc_cal_{i}","summary":"Conc {i}","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]}}"##
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let calendar_list_body = format!(r##"{{"items":[{items}]}}"##);

    let base = spawn_mock_http_server(move |method, target, _body| {
        let in_flight_c = in_flight_c.clone();
        let max_in_flight_c = max_in_flight_c.clone();
        let calendar_list_body = calendar_list_body.clone();
        async move {
            if method == "GET" && target.contains("/calendarList") {
                (200, calendar_list_body)
            } else if method == "GET" && target.contains("/events") {
                let now = in_flight_c.fetch_add(1, Ordering::SeqCst) + 1;
                max_in_flight_c.fetch_max(now, Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(60)).await;
                in_flight_c.fetch_sub(1, Ordering::SeqCst);
                (200, r#"{"items":[],"nextSyncToken":"tok_conc"}"#.to_string())
            } else if method == "GET" && target.contains("/users/@me/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    let peak = max_in_flight.load(Ordering::SeqCst);
    assert!(
        peak <= PULL_CONCURRENCY,
        "mock observed {peak} concurrent events fetches, bound is {PULL_CONCURRENCY}"
    );
    assert!(peak >= 2, "expected actual parallelism against the mock, observed peak {peak}");
    let synced = db
        .list_calendars()
        .unwrap()
        .into_iter()
        .filter(|c| c.sync_token.as_deref() == Some("tok_conc"))
        .count();
    assert_eq!(synced, n, "all bounded fetches must complete and apply");
}

#[tokio::test]
async fn pull_all_auth_aborts_before_gone_applies() {
    let db = Db::open_in_memory().unwrap();
    for id in ["cal_auth_gone", "cal_gone"] {
        let mut cal = sample_calendar(id, id, vec![], vec![]);
        cal.provenance = Provenance::Google;
        cal.is_selected = true;
        db.upsert_calendar(&cal).unwrap();
    }
    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            (200, r##"{"items":[{"id":"cal_auth_gone","summary":"Auth","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]},{"id":"cal_gone","summary":"Gone","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#0B8043","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_auth_gone/events") {
            (401, r#"{"error":{"code":401,"message":"Invalid Credentials"}}"#.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_gone/events") {
            (410, r#"{"error":{"code":410,"message":"Sync token invalid"}}"#.to_string())
        } else if method == "GET" && target.contains("/users/@me/lists") {
            (200, r#"{"items":[]}"#.to_string())
        } else {
            (200, r#"{"items":[]}"#.to_string())
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    let err = engine
        .pull_all("revoked_tok", None, Utc::now())
        .await
        .unwrap_err();
    assert_eq!(err.code, AppErrorCode::Auth);
    // Deterministic: auth aborts the batch — the Gone calendar is NOT dropped.
    assert!(db.get_calendar("cal_gone").unwrap().is_some());
}

#[tokio::test]
async fn pull_all_cadence_skips_fresh_snapshot_but_keeps_event_sync() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let calendar_list_hits = Arc::new(AtomicUsize::new(0));
    let events_hits = Arc::new(AtomicUsize::new(0));
    let calendar_list_hits_c = calendar_list_hits.clone();
    let events_hits_c = events_hits.clone();

    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_meta", "Meta", vec![], vec![]);
    cal.provenance = Provenance::Google;
    cal.is_selected = true;
    cal.sync_token = Some("tok_local_meta".to_string());
    db.upsert_calendar(&cal).unwrap();

    let base = spawn_mock_http_server(move |method, target, _body| {
        let calendar_list_hits_c = calendar_list_hits_c.clone();
        let events_hits_c = events_hits_c.clone();
        async move {
            if method == "GET" && target.contains("/calendarList") {
                calendar_list_hits_c.fetch_add(1, Ordering::SeqCst);
                (200, r##"{"items":[{"id":"cal_meta","summary":"Meta","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#3F51B5","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
            } else if method == "GET" && target.contains("/calendars/cal_meta/events") {
                events_hits_c.fetch_add(1, Ordering::SeqCst);
                (200, r#"{"items":[],"nextSyncToken":"tok_meta_next"}"#.to_string())
            } else if method == "GET" && target.contains("/users/@me/lists") {
                (200, r#"{"items":[]}"#.to_string())
            } else {
                (200, r#"{"items":[]}"#.to_string())
            }
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );

    // Three regular interval polls within the TTL: metadata snapshot fetched zero times.
    for _ in 0..3 {
        engine
            .pull_all_with_metadata_cadence("tok_ok", None, Utc::now(), false)
            .await
            .unwrap();
    }
    assert_eq!(calendar_list_hits.load(Ordering::SeqCst), 0);
    assert_eq!(events_hits.load(Ordering::SeqCst), 3);

    // Forced / manual refresh pulls the snapshot exactly once more.
    engine
        .pull_all_with_metadata_cadence("tok_ok", None, Utc::now(), true)
        .await
        .unwrap();
    assert_eq!(calendar_list_hits.load(Ordering::SeqCst), 1);

    // The default entry point keeps historical semantics: refreshes every call.
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    engine.pull_all("tok_ok", None, Utc::now()).await.unwrap();
    assert_eq!(calendar_list_hits.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn pull_all_cadence_preserves_local_calendar_prefs() {
    let all_day = vec![ReminderRule {
        method: ReminderMethod::Popup,
        minutes: 45,
    }];
    let db = Db::open_in_memory().unwrap();
    let mut cal = sample_calendar("cal_keep", "Keep Me", vec![], all_day.clone());
    cal.provenance = Provenance::Google;
    cal.is_selected = true;
    cal.sync_token = Some("local_tok_keep".to_string());
    db.upsert_calendar(&cal).unwrap();

    let base = spawn_mock_http_server(|method, target, _body| async move {
        if method == "GET" && target.contains("/calendarList") {
            // Remote advertises the same calendar with different metadata; the
            // local selection, reminders and sync token must survive the refresh.
            (200, r##"{"items":[{"id":"cal_keep","summary":"Keep Me (renamed)","timeZone":"Asia/Jakarta","accessRole":"owner","primary":false,"backgroundColor":"#E8112D","foregroundColor":"#FFFFFF","defaultReminders":[]}]}"##.to_string())
        } else if method == "GET" && target.contains("/calendars/cal_keep/events") {
            (200, r#"{"items":[],"nextSyncToken":"tok_keep_next"}"#.to_string())
        } else if method == "GET" && target.contains("/users/@me/lists") {
            (200, r#"{"items":[]}"#.to_string())
        } else {
            (200, r#"{"items":[]}"#.to_string())
        }
    })
    .await;
    let engine = SyncEngine::new(
        db.clone(),
        reqwest::Client::new(),
        SyncEndpoints {
            calendar_base: format!("{base}/cal"),
            tasks_base: format!("{base}/tasks"),
            token_endpoint: format!("{base}/token"),
        },
    );
    engine
        .pull_all_with_metadata_cadence("tok_ok", None, Utc::now(), true)
        .await
        .unwrap();
    let cal = db
        .list_calendars()
        .unwrap()
        .into_iter()
        .find(|c| c.id == "cal_keep")
        .expect("local calendar preserved");
    assert!(cal.is_selected, "local selection must survive metadata refresh");
    assert_eq!(cal.all_day_default_reminders, all_day);
    // Sync token: local token is used for the pull, then advanced by the events sync.
    assert_eq!(cal.sync_token.as_deref(), Some("tok_keep_next"));
}
