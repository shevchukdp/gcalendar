use rusqlite::{params, Connection, TransactionBehavior};

use crate::models::AppError;

pub const CURRENT_SCHEMA_VERSION: i32 = 6;

const MIGRATION_V1_SQL: &str = r#"
-- 1. Calendars (sub-calendars with independent Google default reminders + local all-day defaults)
CREATE TABLE IF NOT EXISTS calendars (
    id                              TEXT PRIMARY KEY,
    summary                         TEXT NOT NULL,
    description                     TEXT NOT NULL DEFAULT '',
    time_zone                       TEXT NOT NULL DEFAULT 'UTC',
    color_id                        TEXT,
    background_color                TEXT NOT NULL DEFAULT '#1A73E8',
    foreground_color                TEXT NOT NULL DEFAULT '#FFFFFF',
    access_role                     TEXT NOT NULL DEFAULT 'owner'
                                    CHECK(access_role IN ('owner','writer','reader','freeBusyReader')),
    is_primary                      INTEGER NOT NULL DEFAULT 0,
    is_selected                     INTEGER NOT NULL DEFAULT 1,
    default_reminders_json          TEXT NOT NULL DEFAULT '[]',
    all_day_default_reminders_json  TEXT NOT NULL DEFAULT '[]',
    sync_token                      TEXT,
    etag                            TEXT,
    provenance                      TEXT NOT NULL DEFAULT 'local'
                                    CHECK(provenance IN ('demo','local','google')),
    updated_at                      TEXT NOT NULL,
    deleted_at                      TEXT
);

CREATE INDEX IF NOT EXISTS idx_calendars_provenance ON calendars(provenance);
CREATE INDEX IF NOT EXISTS idx_calendars_selected ON calendars(is_selected) WHERE deleted_at IS NULL;

-- 2. Events (single events, recurring masters, and exception overrides)
CREATE TABLE IF NOT EXISTS events (
    id                        TEXT PRIMARY KEY,
    calendar_id               TEXT NOT NULL REFERENCES calendars(id) ON DELETE CASCADE,
    ical_uid                  TEXT,
    summary                   TEXT NOT NULL DEFAULT '',
    description               TEXT NOT NULL DEFAULT '',
    location                  TEXT NOT NULL DEFAULT '',
    start_at                  TEXT NOT NULL,
    end_at                    TEXT NOT NULL,
    start_tz                  TEXT NOT NULL DEFAULT 'UTC',
    end_tz                    TEXT NOT NULL DEFAULT 'UTC',
    is_all_day                INTEGER NOT NULL DEFAULT 0,
    color_id                  TEXT,
    status                    TEXT NOT NULL DEFAULT 'confirmed'
                              CHECK(status IN ('confirmed','tentative','cancelled')),
    visibility                TEXT NOT NULL DEFAULT 'default',
    transparency              TEXT NOT NULL DEFAULT 'opaque',
    rrule                     TEXT,
    exdate_json               TEXT NOT NULL DEFAULT '[]',
    rdate_json                TEXT NOT NULL DEFAULT '[]',
    recurring_event_id        TEXT,
    original_start_time       TEXT,
    use_default_reminders     INTEGER NOT NULL DEFAULT 1,
    reminders_overrides_json  TEXT NOT NULL DEFAULT '[]',
    organizer_email           TEXT,
    organizer_display_name    TEXT,
    is_organizer              INTEGER NOT NULL DEFAULT 1,
    guests_can_modify         INTEGER NOT NULL DEFAULT 0,
    self_rsvp                 TEXT NOT NULL DEFAULT 'accepted'
                              CHECK(self_rsvp IN ('needsAction','accepted','tentative','declined')),
    attendees_json            TEXT NOT NULL DEFAULT '[]',
    conference_url            TEXT,
    conference_data_json      TEXT,
    pending_meet              INTEGER NOT NULL DEFAULT 0,
    pending_send_updates      TEXT CHECK(pending_send_updates IS NULL OR pending_send_updates IN ('all','externalOnly','none')),
    provenance                TEXT NOT NULL DEFAULT 'local'
                              CHECK(provenance IN ('demo','local','google')),
    etag                      TEXT,
    updated_at                TEXT NOT NULL,
    deleted_at                TEXT
);

CREATE INDEX IF NOT EXISTS idx_events_calendar_start
    ON events(calendar_id, start_at) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_events_recurring_master
    ON events(recurring_event_id, original_start_time) WHERE recurring_event_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_events_rrule_active
    ON events(calendar_id) WHERE rrule IS NOT NULL AND deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_events_provenance
    ON events(provenance);

-- 3. Fired Reminders (multi-offset deduplication across restarts & OS sleep)
CREATE TABLE IF NOT EXISTS fired_reminders (
    event_id          TEXT NOT NULL,
    instance_start    TEXT NOT NULL,
    reminder_minutes  INTEGER NOT NULL,
    fired_at          TEXT NOT NULL,
    PRIMARY KEY (event_id, instance_start, reminder_minutes)
);

-- 4. Snoozed Reminders (supports repeatable snoozes independent of base reminder rules)
CREATE TABLE IF NOT EXISTS snoozed_reminders (
    id              TEXT PRIMARY KEY,
    event_id        TEXT NOT NULL,
    instance_start  TEXT NOT NULL,
    fire_at         TEXT NOT NULL,
    fired           INTEGER NOT NULL DEFAULT 0,
    created_at      TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_snoozed_pending
    ON snoozed_reminders(fired, fire_at) WHERE fired = 0;

-- 5. Google Task Lists
CREATE TABLE IF NOT EXISTS task_lists (
    id          TEXT PRIMARY KEY,
    title       TEXT NOT NULL,
    is_default  INTEGER NOT NULL DEFAULT 0,
    etag        TEXT,
    provenance  TEXT NOT NULL DEFAULT 'local'
                CHECK(provenance IN ('demo','local','google')),
    updated_at  TEXT NOT NULL,
    deleted_at  TEXT
);

-- 6. Google Tasks
CREATE TABLE IF NOT EXISTS tasks (
    id              TEXT PRIMARY KEY,
    task_list_id    TEXT NOT NULL REFERENCES task_lists(id) ON DELETE CASCADE,
    title           TEXT NOT NULL,
    notes           TEXT NOT NULL DEFAULT '',
    due_date        TEXT,
    status          TEXT NOT NULL DEFAULT 'needsAction'
                    CHECK(status IN ('needsAction','completed')),
    completed_at    TEXT,
    position        TEXT NOT NULL DEFAULT '',
    parent_task_id  TEXT,
    etag            TEXT,
    provenance      TEXT NOT NULL DEFAULT 'local'
                    CHECK(provenance IN ('demo','local','google')),
    updated_at      TEXT NOT NULL,
    deleted_at      TEXT
);

CREATE INDEX IF NOT EXISTS idx_tasks_list_status
    ON tasks(task_list_id, status) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS idx_tasks_due
    ON tasks(due_date) WHERE due_date IS NOT NULL AND deleted_at IS NULL;

-- 7. Transactional Offline Sync Queue (supports chained split-series via txn_group_id + step_index)
CREATE TABLE IF NOT EXISTS sync_queue (
    id            TEXT PRIMARY KEY,
    txn_group_id  TEXT NOT NULL,
    step_index    INTEGER NOT NULL DEFAULT 0,
    entity_type   TEXT NOT NULL CHECK(entity_type IN ('calendar','event','task_list','task')),
    entity_id     TEXT NOT NULL,
    action        TEXT NOT NULL CHECK(action IN ('create','update','patch','delete','rsvp','reparent_exception')),
    payload_json  TEXT NOT NULL,
    status        TEXT NOT NULL DEFAULT 'pending'
                  CHECK(status IN ('pending','in_flight','failed','blocked')),
    retry_count   INTEGER NOT NULL DEFAULT 0,
    retry_after   TEXT,
    last_error    TEXT,
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sync_queue_exec
    ON sync_queue(status, created_at, txn_group_id, step_index);
CREATE INDEX IF NOT EXISTS idx_sync_queue_group
    ON sync_queue(txn_group_id, step_index);
CREATE INDEX IF NOT EXISTS idx_sync_queue_entity
    ON sync_queue(entity_type, entity_id);

-- 8. LWW Sync Conflicts (30-day retention + 1-click restore)
CREATE TABLE IF NOT EXISTS sync_conflicts (
    id                    TEXT PRIMARY KEY,
    entity_type           TEXT NOT NULL CHECK(entity_type IN ('calendar','event','task')),
    entity_id             TEXT NOT NULL,
    summary               TEXT NOT NULL,
    local_snapshot_json   TEXT NOT NULL,
    remote_snapshot_json  TEXT NOT NULL,
    reason                TEXT NOT NULL,
    status                TEXT NOT NULL DEFAULT 'open'
                          CHECK(status IN ('open','restored','dismissed')),
    created_at            TEXT NOT NULL,
    expires_at            TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_sync_conflicts_open
    ON sync_conflicts(status, created_at DESC);

-- 9. Key-Value JSON Settings
CREATE TABLE IF NOT EXISTS settings (
    key         TEXT PRIMARY KEY,
    value_json  TEXT NOT NULL,
    updated_at  TEXT NOT NULL
);

-- 10. FTS5 Full-Text Search Virtual Tables & Sync Triggers
CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5(
    summary,
    description,
    location,
    content='events',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS events_ai AFTER INSERT ON events BEGIN
    INSERT INTO events_fts(rowid, summary, description, location)
    VALUES (new.rowid, new.summary, new.description, new.location);
END;

CREATE TRIGGER IF NOT EXISTS events_ad AFTER DELETE ON events BEGIN
    INSERT INTO events_fts(events_fts, rowid, summary, description, location)
    VALUES ('delete', old.rowid, old.summary, old.description, old.location);
END;

CREATE TRIGGER IF NOT EXISTS events_au AFTER UPDATE ON events BEGIN
    INSERT INTO events_fts(events_fts, rowid, summary, description, location)
    VALUES ('delete', old.rowid, old.summary, old.description, old.location);
    INSERT INTO events_fts(rowid, summary, description, location)
    VALUES (new.rowid, new.summary, new.description, new.location);
END;

CREATE VIRTUAL TABLE IF NOT EXISTS tasks_fts USING fts5(
    title,
    notes,
    content='tasks',
    content_rowid='rowid',
    tokenize='unicode61 remove_diacritics 2'
);

CREATE TRIGGER IF NOT EXISTS tasks_ai AFTER INSERT ON tasks BEGIN
    INSERT INTO tasks_fts(rowid, title, notes)
    VALUES (new.rowid, new.title, new.notes);
END;

CREATE TRIGGER IF NOT EXISTS tasks_ad AFTER DELETE ON tasks BEGIN
    INSERT INTO tasks_fts(tasks_fts, rowid, title, notes)
    VALUES ('delete', old.rowid, old.title, old.notes);
END;

CREATE TRIGGER IF NOT EXISTS tasks_au AFTER UPDATE ON tasks BEGIN
    INSERT INTO tasks_fts(tasks_fts, rowid, title, notes)
    VALUES ('delete', old.rowid, old.title, old.notes);
    INSERT INTO tasks_fts(rowid, title, notes)
    VALUES (new.rowid, new.title, new.notes);
END;
"#;

/// V2: durable per-target pull-failure records for the Settings Sync issues section.
const MIGRATION_V2_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS sync_issues (
    scope       TEXT NOT NULL,
    target_id   TEXT NOT NULL,
    message     TEXT NOT NULL,
    first_seen  TEXT NOT NULL,
    last_seen   TEXT NOT NULL,
    PRIMARY KEY (scope, target_id)
);
"#;

/// V3: persisted saved searches (query + filter snapshot) for the search palette.
const MIGRATION_V3_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS saved_searches (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    query       TEXT NOT NULL,
    filter_json TEXT NOT NULL DEFAULT '{}',
    created_at  TEXT NOT NULL
);
"#;

/// V4: persisted Quick Add event templates (saved form snapshots for reuse/undo).
const MIGRATION_V4_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS event_templates (
    id               TEXT PRIMARY KEY,
    name             TEXT NOT NULL,
    title            TEXT NOT NULL DEFAULT '',
    description      TEXT NOT NULL DEFAULT '',
    location         TEXT NOT NULL DEFAULT '',
    duration_minutes INTEGER NOT NULL DEFAULT 30,
    color_id         TEXT,
    calendar_id      TEXT,
    recurrence       TEXT,
    reminders_json   TEXT,
    created_at       TEXT NOT NULL
);
"#;

/// V5: persisted sync-log lines for the log window (recent timestamped sync
/// diagnostics, capped by the repository append path).
const MIGRATION_V5_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS sync_log_lines (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    logged_at  TEXT NOT NULL,
    line       TEXT NOT NULL
);
"#;

/// V6: multi-account foundation. Accounts table plus an `account_id` on every
/// account-scoped table. The legacy backfill is provenance-aware: rows with
/// `google` provenance are attached to the seeded `google-1` account, while
/// demo/local rows stay on the seeded `local` account.
const MIGRATION_V6_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS accounts (
    id            TEXT PRIMARY KEY,
    provider      TEXT NOT NULL DEFAULT 'google',
    account_email TEXT NOT NULL,
    display_name  TEXT,
    is_primary    INTEGER NOT NULL DEFAULT 0,
    status        TEXT NOT NULL DEFAULT 'connected'
                  CHECK(status IN ('connected','reauth','error','offline','revoked')),
    created_at    TEXT NOT NULL,
    updated_at    TEXT NOT NULL,
    revoked_at    TEXT
);
"#;

const ACCOUNT_SCOPED_TABLES: [&str; 8] = [
    "calendars",
    "events",
    "task_lists",
    "tasks",
    "sync_queue",
    "sync_conflicts",
    "fired_reminders",
    "sync_issues",
];

/// Idempotent `account_id` column add for databases that already have a
/// partial V6 shape (`user_version < 6` but the column already present).
fn ensure_account_id_column(conn: &Connection, table: &str) -> Result<(), AppError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(1))?;
    for name in rows {
        if name? == "account_id" {
            return Ok(());
        }
    }
    conn.execute(
        &format!("ALTER TABLE {table} ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local'"),
        [],
    )?;
    Ok(())
}

/// Seed the default accounts and provenance-aware legacy ownership. Safe to
/// call on both fresh/legacy schema migration and restore of an account-less
/// backup: existing accounts are preserved and existing rows keep their data.
pub(crate) fn seed_and_backfill_accounts(conn: &Connection) -> Result<(), AppError> {
    conn.execute(
        "INSERT OR IGNORE INTO accounts(
            id, provider, account_email, display_name, is_primary, status,
            created_at, updated_at, revoked_at
         ) VALUES ('local', 'local', 'local', NULL, 0, 'connected',
                   '1970-01-01T00:00:00Z', '1970-01-01T00:00:00Z', NULL)",
        [],
    )?;

    let mut has_google = false;
    for table in ["calendars", "events", "task_lists", "tasks"] {
        let count: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE provenance = 'google'"),
            [],
            |row| row.get(0),
        )?;
        if count > 0 {
            has_google = true;
            break;
        }
    }

    if has_google {
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        conn.execute(
            "INSERT OR IGNORE INTO accounts(
                id, provider, account_email, display_name, is_primary, status,
                created_at, updated_at, revoked_at
             ) VALUES ('google-1', 'google', 'google', NULL, 1, 'connected',
                       ?1, ?1, NULL)",
            params![now],
        )?;
        conn.execute(
            "UPDATE calendars SET account_id = 'google-1'
             WHERE provenance = 'google'
                AND (account_id IS NULL OR account_id = '' OR account_id = 'local')",
            [],
        )?;
        conn.execute(
            "UPDATE events SET account_id = 'google-1'
             WHERE (provenance = 'google'
                    OR calendar_id IN (SELECT id FROM calendars WHERE provenance = 'google'))
                AND (account_id IS NULL OR account_id = '' OR account_id = 'local')",
            [],
        )?;
        conn.execute(
            "UPDATE task_lists SET account_id = 'google-1'
             WHERE provenance = 'google'
                AND (account_id IS NULL OR account_id = '' OR account_id = 'local')",
            [],
        )?;
        conn.execute(
            "UPDATE tasks SET account_id = 'google-1'
             WHERE (provenance = 'google'
                    OR task_list_id IN (SELECT id FROM task_lists WHERE provenance = 'google'))
                AND (account_id IS NULL OR account_id = '' OR account_id = 'local')",
            [],
        )?;
    }

    conn.execute(
        "UPDATE sync_queue SET account_id = COALESCE(
            CASE entity_type
                WHEN 'calendar' THEN (SELECT account_id FROM calendars WHERE id = sync_queue.entity_id)
                WHEN 'event' THEN (SELECT account_id FROM events WHERE id = sync_queue.entity_id)
                WHEN 'task' THEN (SELECT account_id FROM tasks WHERE id = sync_queue.entity_id)
                WHEN 'task_list' THEN (SELECT account_id FROM task_lists WHERE id = sync_queue.entity_id)
                ELSE NULL
            END, 'local')
         WHERE account_id IS NULL OR account_id = '' OR account_id = 'local'",
        [],
    )?;
    conn.execute(
        "UPDATE sync_conflicts SET account_id = COALESCE(
            CASE entity_type
                WHEN 'calendar' THEN (SELECT account_id FROM calendars WHERE id = sync_conflicts.entity_id)
                WHEN 'task' THEN (SELECT account_id FROM tasks WHERE id = sync_conflicts.entity_id)
                ELSE (SELECT account_id FROM events WHERE id = sync_conflicts.entity_id)
            END, 'local')
         WHERE account_id IS NULL OR account_id = '' OR account_id = 'local'",
        [],
    )?;
    conn.execute(
        "UPDATE fired_reminders SET account_id = COALESCE(
            (SELECT account_id FROM events WHERE id = fired_reminders.event_id), 'local')
         WHERE account_id IS NULL OR account_id = '' OR account_id = 'local'",
        [],
    )?;
    let issue_fallback = if has_google { "google-1" } else { "local" };
    conn.execute(
        "UPDATE sync_issues SET account_id = COALESCE(
            CASE scope
                WHEN 'calendar' THEN (SELECT account_id FROM calendars WHERE id = sync_issues.target_id)
                WHEN 'task_list' THEN (SELECT account_id FROM task_lists WHERE id = sync_issues.target_id)
                ELSE NULL
            END, ?1)
         WHERE account_id IS NULL OR account_id = '' OR account_id = 'local'",
        params![issue_fallback],
    )?;

    Ok(())
}

pub fn configure_connection(conn: &Connection) -> Result<(), AppError> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

pub fn run_migrations(conn: &mut Connection) -> Result<(), AppError> {
    configure_connection(conn)?;
    let user_version: i32 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if user_version > CURRENT_SCHEMA_VERSION {
        return Err(AppError::db(format!(
            "unknown schema version {user_version}"
        )));
    }
    if user_version < CURRENT_SCHEMA_VERSION {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(MIGRATION_V1_SQL)?;
        tx.execute_batch(MIGRATION_V2_SQL)?;
        tx.execute_batch(MIGRATION_V3_SQL)?;
        tx.execute_batch(MIGRATION_V4_SQL)?;
        tx.execute_batch(MIGRATION_V5_SQL)?;
        tx.execute_batch(MIGRATION_V6_SQL)?;
        for table in ACCOUNT_SCOPED_TABLES {
            ensure_account_id_column(&tx, table)?;
        }
        seed_and_backfill_accounts(&tx)?;
        tx.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)?;
        tx.commit()?;
    }
    Ok(())
}
