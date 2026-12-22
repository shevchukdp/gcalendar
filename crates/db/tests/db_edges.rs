//! Edge-case tests for `gcalendar_db::Db` that the contract suite
//! (`db_contract.rs`) deliberately does not cover:
//!
//! * on-disk V1→V2 migration (columns / triggers / indexes, idempotent reopen)
//! * FTS5 unicode (Cyrillic), diacritic folding, empty / whitespace queries,
//!   result limits and index removal on hard delete
//! * outbox duplicate idempotency keys, split-series tx_group step ordering,
//!   `mark_op` error clearing and missing-seq no-ops
//! * sub-second conflict expiry boundaries and LWW update identity
//! * snooze orphan cleanup on account removal (prefix-safe) and fired dedupe
//! * per-account `last_sync:<account>` settings isolation
//! * file-store backup carrying conflicts / reminders / schema
//! * soft-delete identity preservation and un-delete
//! * multi-handle file access and `PRAGMA foreign_keys` enforcement

use chrono::{DateTime, Duration, TimeZone, Utc};
use gcalendar_core::models::{
    Account, AccountStatus, Calendar, Event, EventStatus, Provenance, Task, TaskList, TaskStatus,
    Visibility,
};
use gcalendar_core::policy::{ConflictRecord, reminder_key};
use gcalendar_db::{Db, CURRENT_SCHEMA_VERSION};

// ---------- helpers ----------

fn dt(h: u32, mi: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
}

fn account(id: &str) -> Account {
    Account {
        id: id.into(),
        provider: "google".into(),
        account_email: format!("{id}@example.com"),
        display_name: Some(format!("User {id}")),
        is_primary: false,
        status: AccountStatus::Connected,
        created_at: dt(9, 0),
        updated_at: dt(9, 0),
        revoked_at: None,
    }
}

fn calendar(id: &str, acc: &str) -> Calendar {
    Calendar {
        id: id.into(),
        account_id: acc.into(),
        external_id: Some(format!("ext-{id}")),
        summary: "Primary".into(),
        description: None,
        time_zone: None,
        color_id: None,
        is_primary: false,
        is_selected: true,
        provenance: Provenance::Google,
        sync_token: None,
        etag: None,
        deleted_at: None,
    }
}

fn event(id: &str, acc: &str, cal: &str, summary: &str) -> Event {
    Event {
        id: id.into(),
        account_id: acc.into(),
        calendar_id: cal.into(),
        external_id: Some(format!("g-{id}")),
        source_key: None,
        summary: summary.into(),
        description: None,
        location: None,
        start: dt(9, 0),
        end: dt(10, 0),
        all_day: false,
        start_timezone: None,
        end_timezone: None,
        rrule: None,
        exdates: vec![],
        rdates: vec![],
        recurring_event_id: None,
        original_start_time: None,
        reminders: vec![],
        attendees: vec![],
        organizer: None,
        conferences: vec![],
        status: EventStatus::Confirmed,
        visibility: Visibility::Default,
        color_id: None,
        etag: None,
        deleted_at: None,
    }
}

fn task_list(id: &str, acc: &str, title: &str) -> TaskList {
    TaskList {
        id: id.into(),
        account_id: acc.into(),
        external_id: Some(format!("ext-{id}")),
        title: title.into(),
        etag: None,
        deleted_at: None,
    }
}

fn task(id: &str, acc: &str, list: &str, title: &str) -> Task {
    Task {
        id: id.into(),
        account_id: acc.into(),
        task_list_id: list.into(),
        external_id: Some(format!("ext-{id}")),
        title: title.into(),
        notes: None,
        status: TaskStatus::NeedsAction,
        due: None,
        parent_task_id: None,
        position: None,
        etag: None,
        deleted_at: None,
    }
}

fn seeded() -> Db {
    let db = Db::open_in_memory().unwrap();
    db.upsert_account(&account("a1")).unwrap();
    db.upsert_calendar(&calendar("c1", "a1")).unwrap();
    db
}

/// Fresh, unique temp directory for a file-backed test (removed up front so a
/// previous crashed run cannot interfere).
fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("gcal-edges-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn table_columns(db: &Db, table: &str) -> Vec<String> {
    let mut st = db.conn().prepare(&format!("PRAGMA table_info({table})")).unwrap();
    let rows = st.query_map([], |r| r.get::<_, String>(1)).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

fn master_names(db: &Db, ty: &str) -> Vec<String> {
    let mut st = db
        .conn()
        .prepare("SELECT name FROM sqlite_master WHERE type=?1")
        .unwrap();
    let rows = st.query_map(rusqlite::params![ty], |r| r.get::<_, String>(0)).unwrap();
    rows.map(|r| r.unwrap()).collect()
}

/// A real account-agnostic V1 database shape (pre-multi-account), written with
/// raw SQL so the crate's own migration path is exercised end to end.
const V1_SCHEMA: &str = r#"
CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
INSERT INTO settings(key,value) VALUES('_schema_version','1');
CREATE TABLE calendars(id TEXT PRIMARY KEY, summary TEXT, time_zone TEXT, is_primary INTEGER, is_selected INTEGER, provenance TEXT, sync_token TEXT, etag TEXT, deleted_at TEXT);
INSERT INTO calendars(id,summary,provenance) VALUES('c1','Primary','google');
CREATE TABLE events(id TEXT PRIMARY KEY, calendar_id TEXT, summary TEXT, start TEXT, end TEXT, all_day INTEGER, rrule TEXT, exdate_json TEXT, recurring_event_id TEXT, original_start_time TEXT, reminders_overrides_json TEXT, attendees_json TEXT, deleted_at TEXT);
INSERT INTO events(id,calendar_id,summary,start,end) VALUES('e1','c1','Standup','2026-12-15T09:00:00Z','2026-12-15T09:15:00Z');
INSERT INTO events(id,calendar_id,summary,start,end) VALUES('e2','c1','Retro','2026-12-15T14:00:00Z','2026-12-15T15:00:00Z');
CREATE TABLE fired_reminders(dedupe_key TEXT PRIMARY KEY, fired_at TEXT);
CREATE TABLE snoozed_reminders(dedupe_key TEXT PRIMARY KEY, until TEXT);
CREATE TABLE task_lists(id TEXT PRIMARY KEY, title TEXT, etag TEXT, deleted_at TEXT);
INSERT INTO task_lists(id,title) VALUES('tl1','Work');
CREATE TABLE tasks(id TEXT PRIMARY KEY, task_list_id TEXT, title TEXT, status TEXT, due TEXT, parent_task_id TEXT, position TEXT, etag TEXT, deleted_at TEXT);
INSERT INTO tasks(id,task_list_id,title) VALUES('t1','tl1','Ship');
CREATE TABLE sync_queue(seq INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT, entity_id TEXT, action TEXT, idempotency_key TEXT, payload_json TEXT, tx_group TEXT, step_index INTEGER, state TEXT, error TEXT, created_at TEXT);
INSERT INTO sync_queue(entity,entity_id,action,idempotency_key,state,created_at) VALUES('event','e1','update','k1','pending','2026-12-15T09:00:00Z');
CREATE TABLE sync_conflicts(id TEXT PRIMARY KEY, entity TEXT, reason TEXT, local_json TEXT, remote_json TEXT, created_at TEXT, expires_at TEXT);
"#;

// ---------- migration ----------

#[test]
fn v1_to_v2_migration_on_disk_backfills_columns_triggers_and_indexes() {
    let dir = temp_dir("migrate-v1");
    let path = dir.join("store.sqlite");
    let path_s = path.to_string_lossy().to_string();

    // Build a real on-disk V1 database, then let the crate migrate it.
    {
        let conn = rusqlite::Connection::open(&path_s).unwrap();
        conn.execute_batch(V1_SCHEMA).unwrap();
    }
    let db = Db::open(&path_s).unwrap();

    // version bumped to current
    let want = CURRENT_SCHEMA_VERSION.to_string();
    assert_eq!(
        db.setting("_schema_version").unwrap().as_deref(),
        Some(want.as_str())
    );

    // accounts backfilled: synthetic local + one folded google account
    let ids: Vec<String> = db.list_accounts().unwrap().into_iter().map(|a| a.id).collect();
    assert!(ids.contains(&"local".to_string()), "local account missing: {ids:?}");
    assert!(ids.contains(&"google-1".to_string()), "google account missing: {ids:?}");

    // V2 columns added to the narrow V1 tables
    let ev_cols = table_columns(&db, "events");
    for c in [
        "account_id", "external_id", "source_key", "description", "location", "status",
        "visibility", "etag", "updated_at",
    ] {
        assert!(ev_cols.contains(&c.to_string()), "events missing column {c}");
    }
    assert!(table_columns(&db, "calendars").contains(&"account_id".to_string()));
    assert!(table_columns(&db, "tasks").contains(&"notes".to_string()));
    assert!(table_columns(&db, "task_lists").contains(&"is_default".to_string()));
    assert!(table_columns(&db, "sync_queue").contains(&"retry_count".to_string()));
    assert!(table_columns(&db, "fired_reminders").contains(&"account_id".to_string()));
    assert!(table_columns(&db, "sync_conflicts").contains(&"account_id".to_string()));

    // FTS5 sync triggers present
    let triggers = master_names(&db, "trigger");
    for t in ["events_ai", "events_ad", "events_au", "tasks_ai", "tasks_ad", "tasks_au", "cal_ai", "cal_ad", "cal_au"] {
        assert!(triggers.contains(&t.to_string()), "missing trigger {t}");
    }

    // unique + performance indexes present (migration parity with create_v2)
    let indexes = master_names(&db, "index");
    for ix in [
        "ux_calendars_account_external",
        "ux_events_account_external",
        "ux_tasks_account_external",
        "ux_task_lists_account_external",
        "ix_events_cal",
        "ix_tasks_list",
        "ix_queue_pending",
        "ix_queue_group",
        "ix_queue_entity",
    ] {
        assert!(indexes.contains(&ix.to_string()), "missing index {ix}");
    }

    // data preserved and google provenance folded into google-1
    let evs = db.list_events(None, dt(0, 0), dt(23, 59)).unwrap();
    assert_eq!(evs.len(), 2, "event count must survive migration");
    assert!(evs.iter().all(|e| e.account_id == "google-1"));

    drop(db);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reopening_existing_store_is_noop_and_idempotent() {
    // Fresh V2 store: write, close, reopen -> migration must be a no-op.
    let dir = temp_dir("reopen-v2");
    let path = dir.join("store.sqlite");
    let path_s = path.to_string_lossy().to_string();
    {
        let db = Db::open(&path_s).unwrap();
        db.upsert_account(&account("a1")).unwrap();
        db.upsert_calendar(&calendar("c1", "a1")).unwrap();
    }
    let db = Db::open(&path_s).unwrap();
    assert_eq!(db.setting("_schema_version").unwrap().as_deref(), Some(CURRENT_SCHEMA_VERSION.to_string().as_str()));
    assert_eq!(db.list_accounts().unwrap().len(), 1);
    assert!(master_names(&db, "trigger").contains(&"events_ai".to_string()));
    assert!(table_columns(&db, "events").contains(&"account_id".to_string()));
    drop(db);
    let _ = std::fs::remove_dir_all(&dir);

    // A migrated V1 store reopened again stays a no-op (ALTERs are not re-run,
    // which would otherwise fail on already-present columns).
    let dir1 = temp_dir("reopen-v1");
    let v1 = dir1.join("store.sqlite");
    let v1_s = v1.to_string_lossy().to_string();
    {
        let conn = rusqlite::Connection::open(&v1_s).unwrap();
        conn.execute_batch(V1_SCHEMA).unwrap();
    }
    {
        let db = Db::open(&v1_s).unwrap();
        assert_eq!(db.setting("_schema_version").unwrap().as_deref(), Some(CURRENT_SCHEMA_VERSION.to_string().as_str()));
    }
    let db2 = Db::open(&v1_s).unwrap(); // second open of the migrated store
    assert_eq!(db2.setting("_schema_version").unwrap().as_deref(), Some(CURRENT_SCHEMA_VERSION.to_string().as_str()));
    assert_eq!(db2.list_events(None, dt(0, 0), dt(23, 59)).unwrap().len(), 2);
    drop(db2);
    let _ = std::fs::remove_dir_all(&dir1);
}

// ---------- FTS ----------

#[test]
fn fts_matches_cyrillic_and_folds_diacritics() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "Встреча в Киеве")).unwrap();
    db.upsert_event(&event("e2", "a1", "c1", "Café planning")).unwrap();

    let cyr: Vec<String> = db
        .search_events("Встреча", 10)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(cyr, vec!["e1"]);

    // unicode61 remove_diacritics 2 folds é -> e
    let cafe: Vec<String> = db
        .search_events("cafe", 10)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(cafe, vec!["e2"]);

    // task title/notes are indexed too
    db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
    let mut t = task("t1", "a1", "tl1", "Отчёт");
    t.notes = Some("квартальные итоги".into());
    db.upsert_task(&t).unwrap();
    let found = db.search_tasks("квартальные", 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "t1");
}

#[test]
fn fts_empty_whitespace_and_no_match_return_empty() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "Hello world")).unwrap();

    // Empty / whitespace queries must not surface a raw FTS5 syntax error.
    assert!(db.search_events("", 10).unwrap().is_empty());
    assert!(db.search_tasks("", 10).unwrap().is_empty());
    assert!(db.search_events("   ", 10).unwrap().is_empty());
    assert!(db.search_tasks("\t\n", 10).unwrap().is_empty());

    // A well-formed query with no matches is empty, not an error.
    assert!(db.search_events("zzznothere", 10).unwrap().is_empty());
    assert!(db.search_tasks("zzznothere", 10).unwrap().is_empty());

    // sanity: a real token still matches
    assert_eq!(db.search_events("hello", 10).unwrap().len(), 1);
}

#[test]
fn fts_search_respects_limit_and_hard_delete_drops_index() {
    let db = seeded();
    for i in 0..5 {
        db.upsert_event(&event(&format!("e{i}"), "a1", "c1", &format!("team sync {i}")))
            .unwrap();
    }
    // limit caps the number of rows returned
    assert_eq!(db.search_events("sync", 2).unwrap().len(), 2);
    assert_eq!(db.search_events("sync", 10).unwrap().len(), 5);

    // hard DELETE removes the row from the FTS index via the trigger
    db.conn().execute("DELETE FROM events WHERE id='e0'", []).unwrap();
    let ids: Vec<String> = db
        .search_events("sync", 10)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(ids.len(), 4);
    assert!(!ids.contains(&"e0".to_string()));

    // the underlying external-content FTS table no longer holds the row
    let fts_rows: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM events_fts", [], |r| r.get(0))
        .unwrap();
    assert_eq!(fts_rows, 4);
}

// ---------- outbox ----------

#[test]
fn outbox_duplicate_idempotency_key_is_not_deduped() {
    let db = seeded();
    // idempotency_key has no UNIQUE constraint: re-enqueueing the same key
    // queues a second row rather than silently dropping or replacing.
    let s1 = db.enqueue("a1", "event", "e1", "update", "same-key", None, None, 0).unwrap();
    let s2 = db.enqueue("a1", "event", "e1", "update", "same-key", None, None, 0).unwrap();
    assert_ne!(s1, s2);
    assert_eq!(db.pending_ops("a1").unwrap().len(), 2);
    let n: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM sync_queue WHERE idempotency_key='same-key'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 2);
}

#[test]
fn outbox_split_series_group_orders_steps_and_completes_together() {
    let db = seeded();
    // A 3-step transaction group (e.g. a recurring-series split).
    let s0 = db.enqueue("a1", "event", "e1", "create", "g-a", None, Some("series-1"), 0).unwrap();
    let s1 = db.enqueue("a1", "event", "e2", "create", "g-b", None, Some("series-1"), 1).unwrap();
    let s2 = db.enqueue("a1", "event", "e3", "create", "g-c", None, Some("series-1"), 2).unwrap();
    // an unrelated op outside the group
    let alone = db.enqueue("a1", "task", "t1", "update", "g-d", None, None, 0).unwrap();

    let pending = db.pending_ops("a1").unwrap();
    assert_eq!(pending.len(), 4);
    // ordered by seq; step_index is carried through the tuple
    let seqs: Vec<i64> = pending.iter().map(|p| p.0).collect();
    assert_eq!(seqs, vec![s0, s1, s2, alone]);
    let group_steps: Vec<i64> = pending
        .iter()
        .filter(|p| p.5.as_deref() == Some("series-1"))
        .map(|p| p.6)
        .collect();
    assert_eq!(group_steps, vec![0, 1, 2]);

    // The group only leaves the queue as a whole once every step is done.
    let removed = db.complete_group("series-1").unwrap();
    assert_eq!(removed, 3);
    let remaining: Vec<i64> = db.pending_ops("a1").unwrap().into_iter().map(|p| p.0).collect();
    assert_eq!(remaining, vec![alone]);
}

#[test]
fn outbox_mark_op_clears_error_and_missing_seq_is_noop() {
    let db = seeded();
    let seq = db.enqueue("a1", "event", "e1", "update", "k1", None, None, 0).unwrap();
    db.mark_op(seq, "failed", Some("transient")).unwrap();
    assert_eq!(
        db.op_retry_state(seq).unwrap().unwrap().2.as_deref(),
        Some("transient")
    );
    // retrying with a None error clears the stored message
    db.mark_op(seq, "pending", None).unwrap();
    assert_eq!(db.op_retry_state(seq).unwrap().unwrap().2, None);
    // marking an op that no longer exists is a silent no-op
    db.mark_op(seq + 9999, "failed", Some("x")).unwrap();
    assert!(db.op_retry_state(seq + 9999).unwrap().is_none());
}

// ---------- conflicts ----------

#[test]
fn conflict_expiry_boundaries_and_lww_update_preserve_identity() {
    let db = seeded();
    let now = dt(12, 0);
    let mk = |id: &str, expires: DateTime<Utc>| ConflictRecord {
        id: id.into(),
        account_id: "a1".into(),
        entity: format!("event:{id}"),
        reason: "diverged".into(),
        local_json: "{}".into(),
        remote_json: "{}".into(),
        created_at: now - Duration::days(1),
        expires_at: expires,
    };
    // just inside (1s after now), just outside (1s before now), and exact
    db.put_conflict(&mk("inside", now + Duration::seconds(1))).unwrap();
    db.put_conflict(&mk("outside", now - Duration::seconds(1))).unwrap();
    db.put_conflict(&mk("exact", now)).unwrap();

    // prune keeps expires_at > now; removes <= now (inclusive boundary)
    assert_eq!(db.prune_conflicts(now).unwrap(), 2);
    let remaining: Vec<String> = db
        .list_conflicts(None)
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(remaining, vec!["inside"]);

    // LWW re-put updates content but preserves the row identity
    let mut upd = mk("inside", now + Duration::days(5));
    upd.reason = "re-resolved".into();
    upd.local_json = r#"{"v":2}"#.into();
    db.put_conflict(&upd).unwrap();
    let stored = db
        .list_conflicts(Some("a1"))
        .unwrap()
        .into_iter()
        .find(|c| c.id == "inside")
        .unwrap();
    assert_eq!(stored.reason, "re-resolved");
    assert_eq!(stored.local_json, r#"{"v":2}"#);
    assert_eq!(stored.expires_at, now + Duration::days(5));
    // created_at is untouched by the conflict update
    assert_eq!(stored.created_at, now - Duration::days(1));
}

// ---------- reminders / snooze ----------

#[test]
fn remove_account_purges_unfired_snooze_without_touching_prefix_siblings() {
    let db = Db::open_in_memory().unwrap();
    // a1 and a11 exercise the `|`-terminated prefix match (no a1/a11 collision)
    for id in ["a1", "a11", "a2"] {
        db.upsert_account(&account(id)).unwrap();
    }
    let key = |acc: &str| reminder_key(acc, "c1", "e1", dt(9, 0), 0);

    // snoozes that were never fired (no fired_reminders row links them)
    db.set_snooze(&key("a1"), dt(10, 0)).unwrap();
    db.set_snooze(&key("a11"), dt(10, 0)).unwrap();
    db.set_snooze(&key("a2"), dt(10, 0)).unwrap();
    // a2 also has a fired reminder
    db.mark_reminder_fired(&key("a2")).unwrap();

    db.remove_account("a1").unwrap();

    // a1's unfired snooze is purged even though it was never fired
    assert_eq!(db.snooze_until(&key("a1")).unwrap(), None);
    // a11 (prefix sibling) and a2 snoozes survive
    assert_eq!(db.snooze_until(&key("a11")).unwrap(), Some(dt(10, 0)));
    assert_eq!(db.snooze_until(&key("a2")).unwrap(), Some(dt(10, 0)));
    // a2's fired reminder is intact; a1 has none
    assert!(db.is_reminder_fired(&key("a2")).unwrap());
    assert!(!db.is_reminder_fired(&key("a1")).unwrap());
}

#[test]
fn fired_reminders_dedupe_and_per_account_ownership() {
    let db = seeded();
    let k1 = reminder_key("a1", "c1", "e1", dt(9, 0), 0);
    // marking the same key twice is idempotent (single row)
    db.mark_reminder_fired(&k1).unwrap();
    db.mark_reminder_fired(&k1).unwrap();
    assert!(db.is_reminder_fired(&k1).unwrap());
    let n: i64 = db
        .conn()
        .query_row(
            "SELECT count(*) FROM fired_reminders WHERE dedupe_key=?1",
            rusqlite::params![k1],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(n, 1);
    // the owning account is derived from the key prefix
    let acc: Option<String> = db
        .conn()
        .query_row(
            "SELECT account_id FROM fired_reminders WHERE dedupe_key=?1",
            rusqlite::params![k1],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(acc.as_deref(), Some("a1"));
    // a different reminder index is a distinct key
    let k2 = reminder_key("a1", "c1", "e1", dt(9, 0), 1);
    assert_ne!(k1, k2);
    db.mark_reminder_fired(&k2).unwrap();
    assert!(db.is_reminder_fired(&k2).unwrap());
}

// ---------- settings ----------

#[test]
fn settings_last_sync_is_isolated_per_account() {
    let db = seeded();
    db.upsert_account(&account("a2")).unwrap();
    db.set_setting("last_sync:a1", "2026-12-15T09:00:00Z").unwrap();
    db.set_setting("last_sync:a2", "2026-12-15T10:00:00Z").unwrap();
    assert_eq!(
        db.setting("last_sync:a1").unwrap().as_deref(),
        Some("2026-12-15T09:00:00Z")
    );
    assert_eq!(
        db.setting("last_sync:a2").unwrap().as_deref(),
        Some("2026-12-15T10:00:00Z")
    );
    // overwriting one account's cursor leaves the other untouched
    db.set_setting("last_sync:a1", "2026-12-15T11:00:00Z").unwrap();
    assert_eq!(
        db.setting("last_sync:a1").unwrap().as_deref(),
        Some("2026-12-15T11:00:00Z")
    );
    assert_eq!(
        db.setting("last_sync:a2").unwrap().as_deref(),
        Some("2026-12-15T10:00:00Z")
    );
    // unrelated keys are independent
    assert_eq!(db.setting("last_sync:a3").unwrap(), None);
}

// ---------- backup ----------

#[test]
fn backup_file_store_roundtrips_conflicts_reminders_and_schema() {
    let dir = temp_dir("backup-edges");
    let src = dir.join("store.sqlite");
    let dst = dir.join("copy.json");
    let src_s = src.to_string_lossy().to_string();
    let dst_s = dst.to_string_lossy().to_string();

    {
        let db = Db::open(&src_s).unwrap();
        db.upsert_account(&account("a1")).unwrap();
        db.upsert_calendar(&calendar("c1", "a1")).unwrap();
        db.upsert_event(&event("e1", "a1", "c1", "Board review")).unwrap();
        db.upsert_task_list(&task_list("tl1", "a1", "Work")).unwrap();
        db.upsert_task(&task("t1", "a1", "tl1", "Draft")).unwrap();
        db.enqueue("a1", "event", "e1", "create", "k1", Some("{}"), None, 0).unwrap();
        db.put_conflict(&ConflictRecord {
            id: "cf1".into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "diverged".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: dt(8, 0),
            expires_at: dt(8, 0) + Duration::days(30),
        })
        .unwrap();
        let rk = reminder_key("a1", "c1", "e1", dt(9, 0), 0);
        db.mark_reminder_fired(&rk).unwrap();
        db.set_snooze(&rk, dt(10, 0)).unwrap();
        db.set_setting("last_sync:a1", "tok").unwrap();
        db.backup_to(&dst_s).unwrap();
    }

    // 0.5.3: the backup is a versioned JSON snapshot — restore it into a
    // fresh in-memory store and verify every carried fact survived.
    let raw = std::fs::read_to_string(&dst_s).unwrap();
    let doc: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(doc["version"], CURRENT_SCHEMA_VERSION);
    let mut copy = Db::open_in_memory().unwrap();
    let rs = copy.restore_from(&dst_s).unwrap();
    assert_eq!(rs.version, CURRENT_SCHEMA_VERSION);
    assert_eq!(rs.skipped_unknown_tables, 0);
    assert_eq!(rs.tables["events"], 1);
    assert_eq!(copy.setting("_schema_version").unwrap().as_deref(), Some(CURRENT_SCHEMA_VERSION.to_string().as_str()));
    assert_eq!(copy.list_accounts().unwrap().len(), 1);
    assert_eq!(copy.list_events(None, dt(0, 0), dt(23, 59)).unwrap().len(), 1);
    assert_eq!(copy.list_conflicts(Some("a1")).unwrap().len(), 1);
    assert_eq!(copy.pending_ops("a1").unwrap().len(), 1);
    let rk = reminder_key("a1", "c1", "e1", dt(9, 0), 0);
    assert!(copy.is_reminder_fired(&rk).unwrap());
    assert_eq!(copy.snooze_until(&rk).unwrap(), Some(dt(10, 0)));
    assert_eq!(copy.setting("last_sync:a1").unwrap().as_deref(), Some("tok"));
    assert_eq!(copy.search_events("Board", 10).unwrap().len(), 1);
    drop(copy);

    let _ = std::fs::remove_dir_all(&dir);
}

// ---------- deletion ----------

#[test]
fn soft_delete_hides_row_preserves_identity_and_undeletes() {
    let db = seeded();
    db.upsert_event(&event("e1", "a1", "c1", "Keep or drop")).unwrap();

    // soft delete
    let mut soft = event("e1", "a1", "c1", "Keep or drop");
    soft.deleted_at = Some(dt(12, 0));
    db.upsert_event(&soft).unwrap();

    // hidden from list + search, but the row identity is preserved
    assert!(db.list_events(None, dt(0, 0), dt(23, 59)).unwrap().is_empty());
    assert!(db.search_events("Keep", 10).unwrap().is_empty());
    let rows: i64 = db
        .conn()
        .query_row("SELECT count(*) FROM events WHERE id='e1'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 1, "soft delete must keep the row");

    // export_json only includes non-deleted events
    let v: serde_json::Value = serde_json::from_str(&db.export_json().unwrap()).unwrap();
    assert_eq!(v["events"].as_array().unwrap().len(), 0);

    // un-deleting restores the same identity
    db.upsert_event(&event("e1", "a1", "c1", "Keep or drop")).unwrap();
    assert_eq!(db.list_events(None, dt(0, 0), dt(23, 59)).unwrap().len(), 1);
}

// ---------- concurrency / robustness ----------

#[test]
fn two_handles_on_one_file_share_committed_data() {
    let dir = temp_dir("two-handles");
    let path = dir.join("store.sqlite");
    let p = path.to_string_lossy().to_string();
    let db1 = Db::open(&p).unwrap();
    db1.upsert_account(&account("a1")).unwrap();
    // a second independent handle sees the committed row
    let db2 = Db::open(&p).unwrap();
    assert_eq!(db2.list_accounts().unwrap().len(), 1);
    // and the first handle is unaffected
    assert_eq!(db1.list_accounts().unwrap().len(), 1);
    drop(db1);
    drop(db2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn foreign_keys_reject_children_of_missing_accounts() {
    let db = Db::open_in_memory().unwrap();
    // calendars/events/task_lists/sync_queue all reference accounts(id)
    assert!(db.upsert_calendar(&calendar("c1", "ghost")).is_err());
    assert!(db.upsert_event(&event("e1", "ghost", "c1", "x")).is_err());
    assert!(db.upsert_task_list(&task_list("tl1", "ghost", "Work")).is_err());
    assert!(db.enqueue("ghost", "event", "e1", "create", "k", None, None, 0).is_err());
    // with a real account, the same inserts succeed
    db.upsert_account(&account("a1")).unwrap();
    assert!(db.upsert_calendar(&calendar("c1", "a1")).is_ok());
    assert!(db.upsert_event(&event("e1", "a1", "c1", "x")).is_ok());
}

#[test]
fn account_upsert_advances_updated_at_and_preserves_created_at() {
    let db = Db::open_in_memory().unwrap();
    let a = account("a1");
    db.upsert_account(&a).unwrap();
    let first = db.list_accounts().unwrap().remove(0);
    assert_eq!(first.created_at, dt(9, 0));
    assert_eq!(first.updated_at, dt(9, 0));

    let mut b = account("a1");
    b.updated_at = dt(18, 30);
    b.account_email = "new@example.com".into();
    db.upsert_account(&b).unwrap();
    let rows = db.list_accounts().unwrap();
    assert_eq!(rows.len(), 1, "update in place keeps a single row");
    assert_eq!(rows[0].created_at, dt(9, 0), "created_at is preserved");
    assert_eq!(rows[0].updated_at, dt(18, 30), "updated_at advances");
    assert_eq!(rows[0].account_email, "new@example.com");
}