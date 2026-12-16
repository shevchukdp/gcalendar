//! SQLite V2 storage: connection, migrations V1→V2, repositories,
//! transactions, outbox, FTS5 (spec §5.4).

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use thiserror::Error;

use gcalendar_core::models::{
    Account, AccountId, AccountStatus, Calendar, Event, EventStatus, Provenance, Task, TaskList,
    TaskStatus, Visibility,
};

pub const CURRENT_SCHEMA_VERSION: i64 = 2;

/// FTS5 external-content sync triggers. Recreated (dropped first) for both a
/// fresh V2 schema and the V1→V2 migration so migrated stores keep FTS in sync.
const FTS_TRIGGERS_SQL: &str = r#"
DROP TRIGGER IF EXISTS events_ai;
DROP TRIGGER IF EXISTS events_ad;
DROP TRIGGER IF EXISTS events_au;
DROP TRIGGER IF EXISTS tasks_ai;
DROP TRIGGER IF EXISTS tasks_ad;
DROP TRIGGER IF EXISTS tasks_au;

CREATE TRIGGER events_ai AFTER INSERT ON events BEGIN
  INSERT INTO events_fts(rowid, id, account_id, summary, description, location)
    VALUES (new.rowid, new.id, new.account_id, new.summary, new.description, new.location);
END;
CREATE TRIGGER events_ad AFTER DELETE ON events BEGIN
  INSERT INTO events_fts(events_fts, rowid, id, account_id, summary, description, location)
    VALUES ('delete', old.rowid, old.id, old.account_id, old.summary, old.description, old.location);
END;
CREATE TRIGGER events_au AFTER UPDATE ON events BEGIN
  INSERT INTO events_fts(events_fts, rowid, id, account_id, summary, description, location)
    VALUES ('delete', old.rowid, old.id, old.account_id, old.summary, old.description, old.location);
  INSERT INTO events_fts(rowid, id, account_id, summary, description, location)
    VALUES (new.rowid, new.id, new.account_id, new.summary, new.description, new.location);
END;

CREATE TRIGGER tasks_ai AFTER INSERT ON tasks BEGIN
  INSERT INTO tasks_fts(rowid, id, account_id, title, notes)
    VALUES (new.rowid, new.id, new.account_id, new.title, new.notes);
END;
CREATE TRIGGER tasks_ad AFTER DELETE ON tasks BEGIN
  INSERT INTO tasks_fts(tasks_fts, rowid, id, account_id, title, notes)
    VALUES ('delete', old.rowid, old.id, old.account_id, old.title, old.notes);
END;
CREATE TRIGGER tasks_au AFTER UPDATE ON tasks BEGIN
  INSERT INTO tasks_fts(tasks_fts, rowid, id, account_id, title, notes)
    VALUES ('delete', old.rowid, old.id, old.account_id, old.title, old.notes);
  INSERT INTO tasks_fts(rowid, id, account_id, title, notes)
    VALUES (new.rowid, new.id, new.account_id, new.title, new.notes);
END;
"#;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

pub struct Db {
    conn: Connection,
    path: Option<String>,
}

impl Db {
    pub fn open(path: &str) -> Result<Self> {
        let conn = Connection::open(path)?;
        Self::init_with(conn, Some(path.to_string()))
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::init_with(conn, None)
    }

    fn init_with(conn: Connection, path: Option<String>) -> Result<Self> {
        // Reference PRAGMA block (binary blob at 0x14095b070):
        // journal_mode=WAL, foreign_keys=ON, synchronous=NORMAL, busy_timeout=5000
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "busy_timeout", "5000")?;
        let this = Db { conn, path };
        this.migrate()?;
        Ok(this)
    }

    /// File-backed path when the store is a file (spec §5.6 backups).
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    /// Checkpointed copy of the store; an in-memory store writes its JSON
    /// snapshot instead. Used before migrations and account removal.
    pub fn backup_to(&self, path: &str) -> Result<()> {
        let _ = self.conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        match &self.path {
            Some(p) => {
                if std::path::Path::new(p) == std::path::Path::new(path) {
                    return Err(DbError::Other("backup destination is the live store".into()));
                }
                // VACUUM INTO produces a consistent standalone SQLite file;
                // remove a stale destination first because VACUUM INTO refuses
                // to overwrite.
                let _ = std::fs::remove_file(path);
                self.conn
                    .execute("VACUUM INTO ?1", params![path])
                    .map_err(|e| DbError::Other(format!("backup from {p}: {e}")))?;
                Ok(())
            }
            None => {
                let json = self.export_json()?;
                std::fs::write(path, json)?;
                Ok(())
            }
        }
    }

    /// Portable JSON export of the whole snapshot (spec §5.6 export).
    pub fn export_json(&self) -> Result<String> {
        let task_lists = self.list_task_lists(None)?;
        let mut tasks = Vec::new();
        for tl in &task_lists {
            tasks.extend(self.list_tasks(&tl.id)?);
        }
        let value = serde_json::json!({
            "accounts": self.list_accounts()?,
            "calendars": self.list_calendars(None)?,
            "events": self.list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)?,
            "task_lists": task_lists,
            "tasks": tasks,
            "conflicts": self.list_conflicts(None)?,
        });
        serde_json::to_string_pretty(&value).map_err(|e| DbError::Other(e.to_string()))
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    fn schema_version(&self) -> Result<i64> {
        let exists: i64 = self.conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='settings'",
            [],
            |r| r.get(0),
        )?;
        if exists == 0 {
            return Ok(0);
        }
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key='_schema_version'",
                [],
                |r| r.get::<_, String>(0),
            )
            .ok();
        Ok(raw
            .and_then(|s| s.trim_matches('"').parse::<i64>().ok())
            .unwrap_or(0))
    }

    fn migrate(&self) -> Result<()> {
        match self.schema_version()? {
            0 => self.create_v2(),
            1 => self.migrate_v1_to_v2(),
            v if v == CURRENT_SCHEMA_VERSION => Ok(()),
            v => Err(DbError::Other(format!("unknown schema version {v}"))),
        }
    }

    /// Full V2 schema (spec §5.4).
    fn create_v2(&self) -> Result<()> {
        self.conn.execute_batch(
            r#"
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE IF NOT EXISTS accounts (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL DEFAULT 'google',
  account_email TEXT NOT NULL,
  display_name TEXT,
  is_primary INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  revoked_at TEXT
);

CREATE TABLE IF NOT EXISTS calendars (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  external_id TEXT,
  summary TEXT NOT NULL,
  time_zone TEXT,
  color_id TEXT,
  background_color TEXT NOT NULL DEFAULT '#1A73E8',
  foreground_color TEXT NOT NULL DEFAULT '#FFFFFF',
  access_role TEXT NOT NULL DEFAULT 'owner'
    CHECK(access_role IN ('owner','writer','reader','freeBusyReader')),
  default_reminders_json TEXT NOT NULL DEFAULT '[]',
  all_day_default_reminders_json TEXT NOT NULL DEFAULT '[]',
  is_primary INTEGER NOT NULL DEFAULT 0,
  is_selected INTEGER NOT NULL DEFAULT 1,
  provenance TEXT NOT NULL DEFAULT 'google',
  sync_token TEXT,
  etag TEXT,
  deleted_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS ux_calendars_account_external
  ON calendars(account_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS events (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  calendar_id TEXT NOT NULL,
  external_id TEXT,
  source_key TEXT,
  summary TEXT NOT NULL,
  description TEXT,
  location TEXT,
  start TEXT NOT NULL,
  end TEXT NOT NULL,
  all_day INTEGER NOT NULL DEFAULT 0,
  start_tz TEXT,
  end_tz TEXT,
  rrule TEXT,
  exdate_json TEXT,
  rdate_json TEXT,
  recurring_event_id TEXT,
  original_start_time TEXT,
  reminder_json TEXT,
  attendee_json TEXT,
  organizer TEXT,
  conference_json TEXT,
  status TEXT NOT NULL DEFAULT 'confirmed',
  visibility TEXT NOT NULL DEFAULT 'default',
  color_id INTEGER,
  etag TEXT,
  updated_at TEXT,
  deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS ix_events_cal ON events(account_id, calendar_id) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ux_events_account_external
  ON events(account_id, calendar_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS fired_reminders (
  dedupe_key TEXT PRIMARY KEY,
  account_id TEXT,
  fired_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS snoozed_reminders (
  dedupe_key TEXT PRIMARY KEY,
  until TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS task_lists (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  external_id TEXT,
  title TEXT NOT NULL,
  etag TEXT,
  deleted_at TEXT
);
CREATE UNIQUE INDEX IF NOT EXISTS ux_task_lists_account_external
  ON task_lists(account_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS tasks (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  task_list_id TEXT NOT NULL,
  external_id TEXT,
  title TEXT NOT NULL,
  notes TEXT,
  status TEXT NOT NULL DEFAULT 'needsAction',
  due TEXT,
  parent_task_id TEXT,
  position TEXT,
  etag TEXT,
  deleted_at TEXT
);
CREATE INDEX IF NOT EXISTS ix_tasks_list ON tasks(account_id, task_list_id) WHERE deleted_at IS NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ux_tasks_account_external
  ON tasks(account_id, task_list_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;

CREATE TABLE IF NOT EXISTS sync_queue (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  entity TEXT NOT NULL,
  entity_id TEXT NOT NULL,
  action TEXT NOT NULL,
  idempotency_key TEXT NOT NULL,
  payload_json TEXT,
  tx_group TEXT,
  step_index INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL DEFAULT 'pending'
    CHECK(state IN ('pending','in_flight','failed','blocked')),
  retry_count INTEGER NOT NULL DEFAULT 0,
  retry_after TEXT,
  error TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS ix_queue_pending ON sync_queue(state, seq);
CREATE INDEX IF NOT EXISTS ix_queue_group ON sync_queue(tx_group, step_index);
CREATE INDEX IF NOT EXISTS ix_queue_entity ON sync_queue(entity, entity_id);

CREATE TABLE IF NOT EXISTS sync_conflicts (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id),
  entity TEXT NOT NULL,
  reason TEXT NOT NULL,
  local_json TEXT NOT NULL,
  remote_json TEXT NOT NULL,
  created_at TEXT NOT NULL,
  expires_at TEXT NOT NULL
);

CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5(
  id UNINDEXED, account_id UNINDEXED, summary, description, location, content='events',
  content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);

CREATE VIRTUAL TABLE IF NOT EXISTS tasks_fts USING fts5(
  id UNINDEXED, account_id UNINDEXED, title, notes, content='tasks',
  content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
"#,
        )?;
        self.conn.execute_batch(FTS_TRIGGERS_SQL)?;
        self.rebuild_fts()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '2')",
            [],
        )?;
        Ok(())
    }

    /// V1 was account-agnostic: backfill exactly one Google account plus one
    /// synthetic `local` account; verify counts before switching reads
    /// (spec §5.4 migration note).
    fn migrate_v1_to_v2(&self) -> Result<()> {
        let backup_count: i64 = self
            .conn
            .query_row("SELECT count(*) FROM events WHERE deleted_at IS NULL", [], |r| r.get(0))
            .optional()?
            .unwrap_or(0);
        self.conn.execute_batch(
            r#"
CREATE TABLE IF NOT EXISTS accounts (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL DEFAULT 'google',
  account_email TEXT NOT NULL,
  display_name TEXT,
  is_primary INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  revoked_at TEXT
);
INSERT OR IGNORE INTO accounts(id, account_email, is_primary, status, created_at, updated_at)
  VALUES ('local', 'local', 0, 'connected', '1970-01-01T00:00:00Z', '1970-01-01T00:00:00Z');

ALTER TABLE calendars ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local';
ALTER TABLE calendars ADD COLUMN external_id TEXT;
ALTER TABLE events ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local';
ALTER TABLE events ADD COLUMN external_id TEXT;
ALTER TABLE events ADD COLUMN source_key TEXT;
ALTER TABLE task_lists ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local';
ALTER TABLE task_lists ADD COLUMN external_id TEXT;
ALTER TABLE tasks ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local';
ALTER TABLE tasks ADD COLUMN external_id TEXT;
ALTER TABLE sync_queue ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local';
ALTER TABLE sync_conflicts ADD COLUMN account_id TEXT NOT NULL DEFAULT 'local';
ALTER TABLE fired_reminders ADD COLUMN account_id TEXT;

CREATE UNIQUE INDEX IF NOT EXISTS ux_calendars_account_external
  ON calendars(account_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ux_events_account_external
  ON events(account_id, calendar_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ux_tasks_account_external
  ON tasks(account_id, task_list_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;
CREATE UNIQUE INDEX IF NOT EXISTS ux_task_lists_account_external
  ON task_lists(account_id, external_id) WHERE deleted_at IS NULL AND external_id IS NOT NULL;
CREATE INDEX IF NOT EXISTS ix_events_cal ON events(account_id, calendar_id) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS ix_tasks_list ON tasks(account_id, task_list_id) WHERE deleted_at IS NULL;
CREATE INDEX IF NOT EXISTS ix_queue_pending ON sync_queue(state, seq);
CREATE INDEX IF NOT EXISTS ix_queue_group ON sync_queue(tx_group, step_index);
CREATE INDEX IF NOT EXISTS ix_queue_entity ON sync_queue(entity, entity_id);
DROP TRIGGER IF EXISTS events_ai;
DROP TRIGGER IF EXISTS events_ad;
DROP TRIGGER IF EXISTS events_au;
DROP TRIGGER IF EXISTS tasks_ai;
DROP TRIGGER IF EXISTS tasks_ad;
DROP TRIGGER IF EXISTS tasks_au;
DROP TABLE IF EXISTS events_fts;
CREATE VIRTUAL TABLE events_fts USING fts5(
  id UNINDEXED, account_id UNINDEXED, summary, description, location, content='events',
  content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
DROP TABLE IF EXISTS tasks_fts;
CREATE VIRTUAL TABLE tasks_fts USING fts5(
  id UNINDEXED, account_id UNINDEXED, title, notes, content='tasks',
  content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
"#,
        )?;
        // If a Google provenance exists, fold it into one google account row.
        let has_google: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM calendars WHERE provenance='google'",
                [],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        if has_google > 0 {
            let now = iso(&Utc::now());
            self.conn.execute(
                "INSERT OR IGNORE INTO accounts(id, account_email, is_primary, status, created_at, updated_at)
                 VALUES ('google-1', 'google', 1, 'connected', ?1, ?1)",
                params![now],
            )?;
            self.conn.execute(
                "UPDATE calendars SET account_id='google-1' WHERE provenance='google'",
                [],
            )?;
            self.conn.execute(
                "UPDATE events SET account_id='google-1' WHERE calendar_id IN
                   (SELECT id FROM calendars WHERE provenance='google')",
                [],
            )?;
            self.conn.execute(
                "UPDATE task_lists SET account_id='google-1' WHERE account_id='local'",
                [],
            )?;
        }
        // V1 tables were narrower: add every V2 column the readers expect.
        for (t, c, d) in [
            ("calendars", "external_id", "TEXT"),
            ("events", "source_key", "TEXT"),
            ("events", "description", "TEXT"),
            ("events", "location", "TEXT"),
            ("events", "start_tz", "TEXT"),
            ("events", "end_tz", "TEXT"),
            ("events", "rdate_json", "TEXT"),
            ("events", "reminder_json", "TEXT"),
            ("events", "attendee_json", "TEXT"),
            ("events", "organizer", "TEXT"),
            ("events", "conference_json", "TEXT"),
            ("events", "status", "TEXT"),
            ("events", "visibility", "TEXT"),
            ("events", "color_id", "INTEGER"),
            ("events", "etag", "TEXT"),
            ("events", "updated_at", "TEXT"),
            ("task_lists", "external_id", "TEXT"),
            ("task_lists", "is_default", "INTEGER NOT NULL DEFAULT 0"),
            ("tasks", "notes", "TEXT"),
            ("sync_queue", "retry_count", "INTEGER NOT NULL DEFAULT 0"),
            ("sync_queue", "retry_after", "TEXT"),
        ] {
            self.ensure_column(t, c, d)?;
        }
        // carry V1 reminder/attendee payloads over into the V2 columns
        if self.has_column("events", "reminders_overrides_json")? {
            self.conn.execute(
                "UPDATE events SET reminder_json = COALESCE(reminder_json, reminders_overrides_json)",
                [],
            )?;
        }
        if self.has_column("events", "attendees_json")? {
            self.conn.execute(
                "UPDATE events SET attendee_json = COALESCE(attendee_json, attendees_json)",
                [],
            )?;
        }
        // Triggers reference every indexed column, so install them only after
        // the V1 tables have been widened to the V2 column set.
        self.conn.execute_batch(FTS_TRIGGERS_SQL)?;
        self.rebuild_fts()?;
        let after: i64 = self
            .conn
            .query_row("SELECT count(*) FROM events WHERE deleted_at IS NULL", [], |r| r.get(0))
            .optional()?
            .unwrap_or(0);
        if after != backup_count {
            return Err(DbError::Other(format!(
                "migration count mismatch: {backup_count} -> {after}"
            )));
        }
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '2')",
            [],
        )?;
        Ok(())
    }

    /// Column names of a table (empty when the table is missing).
    fn column_names(&self, table: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let rows = st.query_map([], |r| r.get::<_, String>(1))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    fn has_column(&self, table: &str, column: &str) -> Result<bool> {
        Ok(self.column_names(table)?.iter().any(|n| n == column))
    }

    /// Idempotent `ADD COLUMN` for narrow V1 tables.
    fn ensure_column(&self, table: &str, column: &str, decl: &str) -> Result<()> {
        if !self.has_column(table, column)? {
            self.conn.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {decl}"),
                [],
            )?;
        }
        Ok(())
    }

    fn rebuild_fts(&self) -> Result<()> {
        self.conn.execute_batch(
            "INSERT INTO events_fts(events_fts) VALUES('rebuild');
             INSERT INTO tasks_fts(tasks_fts) VALUES('rebuild');",
        )?;
        Ok(())
    }

    // ---------- accounts ----------

    pub fn upsert_account(&self, a: &Account) -> Result<()> {
        self.conn.execute(
            "INSERT INTO accounts(id, provider, account_email, display_name, is_primary, status, created_at, updated_at, revoked_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET provider=?2, account_email=?3, display_name=?4,
               is_primary=?5, status=?6, updated_at=?8, revoked_at=?9",
            params![
                a.id,
                a.provider,
                a.account_email,
                a.display_name,
                a.is_primary as i64,
                status_code(&a.status),
                iso(&a.created_at),
                iso(&a.updated_at),
                a.revoked_at.map(|d| iso(&d)),
            ],
        )?;
        Ok(())
    }

    pub fn list_accounts(&self) -> Result<Vec<Account>> {
        let mut st = self
            .conn
            .prepare("SELECT id, provider, account_email, display_name, is_primary, status, created_at, updated_at, revoked_at FROM accounts ORDER BY is_primary DESC, created_at")?;
        let rows = st.query_map([], |r| {
            let status = match r.get::<_, String>(5)?.as_str() {
                "connected" => AccountStatus::Connected,
                "reauth" => AccountStatus::Reauth,
                "error" => AccountStatus::Error,
                "offline" => AccountStatus::Offline,
                _ => AccountStatus::Revoked,
            };
            Ok(Account {
                id: r.get(0)?,
                provider: r.get(1)?,
                account_email: r.get(2)?,
                display_name: r.get(3)?,
                is_primary: r.get::<_, i64>(4)? != 0,
                status,
                created_at: parse(&r.get::<_, String>(6)?),
                updated_at: parse(&r.get::<_, String>(7)?),
                revoked_at: r.get::<_, Option<String>>(8)?.map(|s| parse(&s)),
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn remove_account(&self, id: &str) -> Result<()> {
        // Cascade explicitly (no orphan rows, spec §5.5).
        self.conn.execute("DELETE FROM events WHERE account_id=?1", params![id])?;
        self.conn.execute("DELETE FROM calendars WHERE account_id=?1", params![id])?;
        self.conn.execute("DELETE FROM tasks WHERE account_id=?1", params![id])?;
        self.conn
            .execute("DELETE FROM task_lists WHERE account_id=?1", params![id])?;
        self.conn
            .execute("DELETE FROM sync_queue WHERE account_id=?1", params![id])?;
        self.conn
            .execute("DELETE FROM sync_conflicts WHERE account_id=?1", params![id])?;
        self.conn.execute(
            "DELETE FROM snoozed_reminders WHERE dedupe_key IN (SELECT dedupe_key FROM fired_reminders WHERE account_id=?1)",
            params![id],
        )?;
        // snoozed_reminders has no account_id column; keys are `<account>|...`.
        // Purge orphans whose key belongs to this account even when the
        // reminder was never fired (no orphan rows, spec §5.5). The `|`
        // terminator keeps the prefix match exact (no `a1` vs `a11` collision).
        self.conn.execute(
            "DELETE FROM snoozed_reminders WHERE substr(dedupe_key, 1, length(?1) + 1) = ?1 || '|'",
            params![id],
        )?;
        self.conn
            .execute("DELETE FROM fired_reminders WHERE account_id=?1", params![id])?;
        self.conn.execute("DELETE FROM accounts WHERE id=?1", params![id])?;
        self.rebuild_fts()
    }

    // ---------- calendars ----------

    pub fn upsert_calendar(&self, c: &Calendar) -> Result<()> {
        self.conn.execute(
            "INSERT INTO calendars(id, account_id, external_id, summary, time_zone, is_primary, is_selected, provenance, sync_token, etag, deleted_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)
             ON CONFLICT(id) DO UPDATE SET account_id=?2, external_id=?3, summary=?4, time_zone=?5,
               is_primary=?6, is_selected=?7, provenance=?8, sync_token=?9, etag=?10, deleted_at=?11",
            params![
                c.id,
                c.account_id,
                c.external_id,
                c.summary,
                c.time_zone,
                c.is_primary as i64,
                c.is_selected as i64,
                provenance_code(&c.provenance),
                c.sync_token,
                c.etag,
                c.deleted_at.map(|d| iso(&d)),
            ],
        )?;
        Ok(())
    }

    pub fn set_calendar_sync_token(&self, id: &str, token: Option<&str>) -> Result<()> {
        self.conn
            .execute("UPDATE calendars SET sync_token=?2 WHERE id=?1", params![id, token])?;
        Ok(())
    }

    pub fn list_calendars(&self, account_ids: Option<&[AccountId]>) -> Result<Vec<Calendar>> {
        let mut sql = String::from(
            "SELECT id, account_id, external_id, summary, time_zone, is_primary, is_selected, provenance, sync_token, etag, deleted_at FROM calendars WHERE deleted_at IS NULL",
        );
        let owned: Vec<String>;
        let refs: Vec<&str> = if let Some(ids) = account_ids {
            if ids.is_empty() {
                return Ok(vec![]);
            }
            owned = ids.to_vec();
            sql.push_str(" AND account_id IN (");
            sql.push_str(&owned.iter().map(|_| "?").collect::<Vec<_>>().join(","));
            sql.push(')');
            owned.iter().map(String::as_str).collect()
        } else {
            vec![]
        };
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(refs.iter()), map_calendar)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    // ---------- events ----------

    pub fn upsert_event(&self, e: &Event) -> Result<()> {
        let tx_group: Option<String> = None; // reserved, see queue ops
        let _ = tx_group;
        self.conn.execute(
            "INSERT INTO events(id, account_id, calendar_id, external_id, source_key, summary, description, location, start, end, all_day, start_tz, end_tz, rrule, exdate_json, rdate_json, recurring_event_id, original_start_time, reminder_json, attendee_json, organizer, conference_json, status, visibility, color_id, etag, updated_at, deleted_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,?25,?26,?27,?28)
             ON CONFLICT(id) DO UPDATE SET account_id=?2, calendar_id=?3, external_id=?4, source_key=?5, summary=?6,
               description=?7, location=?8, start=?9, end=?10, all_day=?11, start_tz=?12, end_tz=?13,
               rrule=?14, exdate_json=?15, rdate_json=?16, recurring_event_id=?17,
               original_start_time=?18, reminder_json=?19, attendee_json=?20, organizer=?21,
               conference_json=?22, status=?23, visibility=?24, color_id=?25, etag=?26, updated_at=?27,
               deleted_at=?28",
            params![
                e.id,
                e.account_id,
                e.calendar_id,
                e.external_id,
                e.source_key,
                e.summary,
                e.description,
                e.location,
                iso(&e.start),
                iso(&e.end),
                e.all_day as i64,
                e.start_timezone,
                e.end_timezone,
                e.rrule,
                json(&e.exdates)?,
                json(&e.rdates)?,
                e.recurring_event_id,
                e.original_start_time,
                json(&e.reminders)?,
                json(&e.attendees)?,
                e.organizer,
                json(&e.conferences)?,
                status_ev(&e.status),
                vis(&e.visibility),
                e.color_id.map(i64::from),
                e.etag,
                iso(&Utc::now()),
                e.deleted_at.map(|d| iso(&d)),
            ],
        )?;
        Ok(())
    }

    pub fn list_events(
        &self,
        account_ids: Option<&[AccountId]>,
        from: DateTime<Utc>,
        to: DateTime<Utc>,
    ) -> Result<Vec<Event>> {
        let mut sql = String::from(
            "SELECT id, account_id, calendar_id, external_id, source_key, summary, description, location, start, end, all_day, start_tz, end_tz, rrule, exdate_json, rdate_json, recurring_event_id, original_start_time, reminder_json, attendee_json, organizer, conference_json, status, visibility, color_id, etag, deleted_at FROM events WHERE deleted_at IS NULL AND start<=? AND end>=?",
        );
        let mut args: Vec<String> = vec![bound(&to), bound(&from)];
        if let Some(ids) = account_ids {
            if ids.is_empty() {
                return Ok(vec![]);
            }
            sql.push_str(" AND account_id IN (");
            sql.push_str(&ids.iter().map(|_| "?").collect::<Vec<_>>().join(","));
            sql.push(')');
            args.extend(ids.iter().cloned());
        }
        sql.push_str(" ORDER BY start");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(args.iter()), map_event)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn search_events(&self, query: &str, limit: usize) -> Result<Vec<Event>> {
        // An empty/whitespace query is not a valid FTS5 expression and would
        // surface a raw "syntax error"; treat it as "match nothing" instead.
        if query.trim().is_empty() {
            return Ok(vec![]);
        }
        let mut st = self.conn.prepare(
            "SELECT e.id, e.account_id, e.calendar_id, e.external_id, e.source_key, e.summary, e.description, e.location, e.start, e.end, e.all_day, e.start_tz, e.end_tz, e.rrule, e.exdate_json, e.rdate_json, e.recurring_event_id, e.original_start_time, e.reminder_json, e.attendee_json, e.organizer, e.conference_json, e.status, e.visibility, e.color_id, e.etag, e.deleted_at
             FROM events_fts f JOIN events e ON e.rowid=f.rowid
             WHERE events_fts MATCH ?1 AND e.deleted_at IS NULL LIMIT ?2",
        )?;
        let rows = st.query_map(params![query, limit as i64], map_event)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Full-text search over non-deleted tasks (`title`/`notes`), newest first.
    pub fn search_tasks(&self, query: &str, limit: usize) -> Result<Vec<Task>> {
        // See search_events: an empty query is not a valid FTS5 expression.
        if query.trim().is_empty() {
            return Ok(vec![]);
        }
        let mut st = self.conn.prepare(
            "SELECT t.id, t.account_id, t.task_list_id, t.external_id, t.title, t.notes, t.status, t.due, t.parent_task_id, t.position, t.etag, t.deleted_at
             FROM tasks_fts f JOIN tasks t ON t.rowid=f.rowid
             WHERE tasks_fts MATCH ?1 AND t.deleted_at IS NULL LIMIT ?2",
        )?;
        let rows = st.query_map(params![query, limit as i64], map_task)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    // ---------- tasks ----------

    pub fn upsert_task_list(&self, tl: &TaskList) -> Result<()> {
        self.conn.execute(
            "INSERT INTO task_lists(id, account_id, external_id, title, etag, deleted_at) VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(id) DO UPDATE SET account_id=?2, external_id=?3, title=?4, etag=?5, deleted_at=?6",
            params![tl.id, tl.account_id, tl.external_id, tl.title, tl.etag, tl.deleted_at.map(|d| iso(&d))],
        )?;
        Ok(())
    }

    /// Non-deleted task lists, optionally scoped to accounts.
    pub fn list_task_lists(&self, account_ids: Option<&[AccountId]>) -> Result<Vec<TaskList>> {
        let mut sql = String::from(
            "SELECT id, account_id, external_id, title, etag, deleted_at FROM task_lists WHERE deleted_at IS NULL",
        );
        let mut args: Vec<String> = vec![];
        if let Some(ids) = account_ids {
            if ids.is_empty() {
                return Ok(vec![]);
            }
            sql.push_str(" AND account_id IN (");
            sql.push_str(&ids.iter().map(|_| "?").collect::<Vec<_>>().join(","));
            sql.push(')');
            args.extend(ids.iter().cloned());
        }
        sql.push_str(" ORDER BY title");
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok(TaskList {
                id: r.get(0)?,
                account_id: r.get(1)?,
                external_id: r.get::<_, Option<String>>(2)?,
                title: r.get(3)?,
                etag: r.get::<_, Option<String>>(4)?,
                deleted_at: r.get::<_, Option<String>>(5)?.map(|s| parse(&s)),
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn upsert_task(&self, t: &Task) -> Result<()> {
        self.conn.execute(
            "INSERT INTO tasks(id, account_id, task_list_id, external_id, title, notes, status, due, parent_task_id, position, etag, deleted_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)
             ON CONFLICT(id) DO UPDATE SET account_id=?2, task_list_id=?3, external_id=?4, title=?5, notes=?6,
               status=?7, due=?8, parent_task_id=?9, position=?10, etag=?11, deleted_at=?12",
            params![
                t.id,
                t.account_id,
                t.task_list_id,
                t.external_id,
                t.title,
                t.notes,
                if t.status == TaskStatus::Completed { "completed" } else { "needsAction" },
                t.due.map(|d| iso(&d)),
                t.parent_task_id,
                t.position,
                t.etag,
                t.deleted_at.map(|d| iso(&d)),
            ],
        )?;
        Ok(())
    }

    pub fn list_tasks(&self, task_list_id: &str) -> Result<Vec<Task>> {
        let mut st = self.conn.prepare(
            "SELECT id, account_id, task_list_id, external_id, title, notes, status, due, parent_task_id, position, etag, deleted_at
             FROM tasks WHERE task_list_id=?1 AND deleted_at IS NULL ORDER BY position",
        )?;
        let rows = st.query_map(params![task_list_id], map_task)?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    // ---------- outbox ----------

    /// Enqueue an op inside the caller's transaction (spec §5.6 outbox 1).
    pub fn enqueue(
        &self,
        account_id: &str,
        entity: &str,
        entity_id: &str,
        action: &str,
        idempotency_key: &str,
        payload_json: Option<&str>,
        tx_group: Option<&str>,
        step_index: i64,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO sync_queue(account_id, entity, entity_id, action, idempotency_key, payload_json, tx_group, step_index, state, created_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'pending',?9)",
            params![account_id, entity, entity_id, action, idempotency_key, payload_json, tx_group, step_index, iso(&Utc::now())],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Ops that may run now: `pending`, plus `failed` rows whose backoff
    /// (`retry_after`, set from `Retry-After` or the ladder) has elapsed.
    /// Without the time gate the 10/30/120/600/1800 ladder would never delay
    /// anything (spec §5.6).
    pub fn pending_ops(&self, account_id: &str) -> Result<Vec<(i64, String, String, String, Option<String>, Option<String>, i64)>> {
        // Reference merge query selects `status IN ('pending','failed')`.
        let mut st = self.conn.prepare(
            "SELECT seq, entity, entity_id, action, payload_json, tx_group, step_index
             FROM sync_queue
             WHERE account_id=?1
               AND (state='pending'
                    OR (state='failed' AND (retry_after IS NULL OR retry_after<=?2)))
             ORDER BY seq",
        )?;
        let rows = st.query_map(params![account_id, iso(&Utc::now())], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
            ))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Crash recovery: ops left `in_flight` by a previous run are no longer
    /// owned by anyone, so hand them back to the queue as `failed` (they will
    /// be retried once their backoff elapses). Returns the number recovered.
    pub fn recover_in_flight(&self) -> Result<u64> {
        let n = self.conn.execute(
            "UPDATE sync_queue SET state='failed', error='interrupted by restart' WHERE state='in_flight'",
            [],
        )?;
        Ok(n as u64)
    }

    pub fn has_pending_op(&self, account_id: &str, entity: &str, entity_id: &str) -> Result<bool> {
        // Reference: queued ops are those not blocked.
        let n: i64 = self.conn.query_row(
            "SELECT count(*) FROM sync_queue WHERE state != 'blocked' AND account_id=?1 AND entity=?2 AND entity_id=?3",
            params![account_id, entity, entity_id],
            |r| r.get(0),
        )?;
        Ok(n > 0)
    }

    pub fn mark_op(&self, seq: i64, state: &str, error: Option<&str>) -> Result<()> {
        self.conn.execute(
            "UPDATE sync_queue SET state=?2, error=?3,
               retry_count = retry_count + (CASE WHEN ?2='failed' THEN 1 ELSE 0 END)
             WHERE seq=?1",
            params![seq, state, error],
        )?;
        Ok(())
    }

    /// Executed op leaves the queue (the reference deletes finished rows).
    pub fn complete_op(&self, seq: i64) -> Result<()> {
        self.conn.execute("DELETE FROM sync_queue WHERE seq=?1", params![seq])?;
        Ok(())
    }

    /// Record a retry attempt on an op: bumps `retry_count` and stores the
    /// earliest time it may be retried again (`retry_after`), keeping the
    /// failed state. Returns the new retry_count.
    pub fn record_retry(&self, seq: i64, retry_after: DateTime<Utc>, error: Option<&str>) -> Result<i64> {
        self.conn.execute(
            "UPDATE sync_queue SET state='failed', retry_count=retry_count+1, retry_after=?2, error=?3 WHERE seq=?1",
            params![seq, iso(&retry_after), error],
        )?;
        let count: i64 = self.conn.query_row(
            "SELECT retry_count FROM sync_queue WHERE seq=?1",
            params![seq],
            |r| r.get(0),
        )?;
        Ok(count)
    }

    /// `(retry_count, retry_after, error)` for one outbox row, if present.
    pub fn op_retry_state(&self, seq: i64) -> Result<Option<(i64, Option<DateTime<Utc>>, Option<String>)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT retry_count, retry_after, error FROM sync_queue WHERE seq=?1",
                params![seq],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()?
            .map(|(c, ra, e)| (c, ra.map(|s| parse(&s)), e)))
    }

    /// Atomic transaction group: all steps of one group, or none applied.
    pub fn complete_group(&self, group: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM sync_queue WHERE tx_group=?1 AND state IN ('pending','in_flight','failed')",
            params![group],
        )?)
    }

    pub fn fail_group(&self, group: &str, error: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE sync_queue SET state='blocked', error=?2 WHERE tx_group=?1",
            params![group, error],
        )?)
    }

    // ---------- conflicts ----------

    pub fn put_conflict(&self, c: &gcalendar_core::policy::ConflictRecord) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sync_conflicts(id, account_id, entity, reason, local_json, remote_json, created_at, expires_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(id) DO UPDATE SET reason=?4, local_json=?5, remote_json=?6, expires_at=?8",
            params![c.id, c.account_id, c.entity, c.reason, c.local_json, c.remote_json, iso(&c.created_at), iso(&c.expires_at)],
        )?;
        Ok(())
    }

    pub fn list_conflicts(&self, account_id: Option<&str>) -> Result<Vec<gcalendar_core::policy::ConflictRecord>> {
        let (sql, args): (String, Vec<String>) = match account_id {
            Some(a) => (
                "SELECT id, account_id, entity, reason, local_json, remote_json, created_at, expires_at FROM sync_conflicts WHERE account_id=? ORDER BY created_at".into(),
                vec![a.to_string()],
            ),
            None => (
                "SELECT id, account_id, entity, reason, local_json, remote_json, created_at, expires_at FROM sync_conflicts ORDER BY created_at".into(),
                vec![],
            ),
        };
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(rusqlite::params_from_iter(args.iter()), |r| {
            Ok(gcalendar_core::policy::ConflictRecord {
                id: r.get(0)?,
                account_id: r.get(1)?,
                entity: r.get(2)?,
                reason: r.get(3)?,
                local_json: r.get(4)?,
                remote_json: r.get(5)?,
                created_at: parse(&r.get::<_, String>(6)?),
                expires_at: parse(&r.get::<_, String>(7)?),
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn delete_conflict(&self, id: &str) -> Result<usize> {
        Ok(self
            .conn
            .execute("DELETE FROM sync_conflicts WHERE id=?1", params![id])?)
    }

    /// Prune conflicts past their 30-day expiry (spec: 30-day retention).
    pub fn prune_conflicts(&self, now: DateTime<Utc>) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM sync_conflicts WHERE expires_at<=?1",
            params![iso(&now)],
        )?)
    }

    // ---------- settings / fired reminders ----------

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key=?1", params![key], |r| r.get(0))
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn
            .execute("INSERT OR REPLACE INTO settings(key,value) VALUES(?1,?2)", params![key, value])?;
        Ok(())
    }

    pub fn clear_snooze(&self, dedupe_key: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM snoozed_reminders WHERE dedupe_key=?1", params![dedupe_key])?;
        Ok(())
    }

    pub fn is_reminder_fired(&self, dedupe_key: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT count(*) FROM fired_reminders WHERE dedupe_key=?1",
                params![dedupe_key],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            > 0)
    }

    pub fn mark_reminder_fired(&self, dedupe_key: &str) -> Result<()> {
        // the dedupe key is `<account>|<calendar>|<event>|<ts>|<n>` (spec §5.4),
        // so the owning account is stored explicitly alongside it
        self.conn.execute(
            "INSERT OR REPLACE INTO fired_reminders(dedupe_key, account_id, fired_at) \
             VALUES(?1, substr(?1, 1, NULLIF(instr(?1,'|'),0) - 1), ?2)",
            params![dedupe_key, iso(&Utc::now())],
        )?;
        Ok(())
    }

    pub fn set_snooze(&self, dedupe_key: &str, until: DateTime<Utc>) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO snoozed_reminders(dedupe_key, until) VALUES(?1,?2)",
            params![dedupe_key, iso(&until)],
        )?;
        Ok(())
    }

    pub fn snooze_until(&self, dedupe_key: &str) -> Result<Option<DateTime<Utc>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT until FROM snoozed_reminders WHERE dedupe_key=?1",
                params![dedupe_key],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .map(|s| parse(&s)))
    }
}

// ---------- mapping helpers ----------

fn iso(d: &DateTime<Utc>) -> String {
    d.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Lexically sortable query bound: chrono prints the chrono sentinels with
/// signed 6-digit years, so clamp them to the plain 4-digit form.
fn bound(d: &DateTime<Utc>) -> String {
    if *d == DateTime::<Utc>::MIN_UTC {
        "0000-01-01T00:00:00Z".into()
    } else if *d == DateTime::<Utc>::MAX_UTC {
        "9999-12-31T23:59:59Z".into()
    } else {
        iso(d)
    }
}

fn parse(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .map(|d| d.with_timezone(&Utc))
        .or_else(|_| chrono::NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%SZ").map(|n| n.and_utc()))
        .unwrap_or_else(|_| Utc::now())
}

fn json<T: serde::Serialize>(v: &T) -> Result<String> {
    Ok(serde_json::to_string(v)?)
}

fn status_code(s: &AccountStatus) -> &'static str {
    match s {
        AccountStatus::Connected => "connected",
        AccountStatus::Reauth => "reauth",
        AccountStatus::Error => "error",
        AccountStatus::Offline => "offline",
        AccountStatus::Revoked => "revoked",
    }
}

fn provenance_code(p: &Provenance) -> &'static str {
    match p {
        Provenance::Demo => "demo",
        Provenance::Local => "local",
        Provenance::Google => "google",
    }
}

fn status_ev(s: &EventStatus) -> &'static str {
    match s {
        EventStatus::Confirmed => "confirmed",
        EventStatus::Tentative => "tentative",
        EventStatus::Cancelled => "cancelled",
    }
}

fn vis(v: &Visibility) -> &'static str {
    match v {
        Visibility::Default => "default",
        Visibility::Public => "public",
        Visibility::Private => "private",
    }
}

fn map_event(r: &rusqlite::Row) -> rusqlite::Result<Event> {
    let opt_str = |i: usize| r.get::<_, Option<String>>(i).ok().flatten();
    Ok(Event {
        id: r.get(0)?,
        account_id: r.get(1)?,
        calendar_id: r.get(2)?,
        external_id: opt_str(3),
        source_key: opt_str(4),
        summary: r.get(5)?,
        description: opt_str(6),
        location: opt_str(7),
        start: parse(&r.get::<_, String>(8)?),
        end: parse(&r.get::<_, String>(9)?),
        all_day: r.get::<_, Option<i64>>(10)?.unwrap_or(0) != 0,
        start_timezone: opt_str(11),
        end_timezone: opt_str(12),
        rrule: opt_str(13),
        exdates: serde_json::from_str(&opt_str(14).unwrap_or_else(|| "[]".into())).unwrap_or_default(),
        rdates: serde_json::from_str(&opt_str(15).unwrap_or_else(|| "[]".into())).unwrap_or_default(),
        recurring_event_id: opt_str(16),
        original_start_time: opt_str(17),
        reminders: serde_json::from_str(&opt_str(18).unwrap_or_else(|| "[]".into())).unwrap_or_default(),
        attendees: serde_json::from_str(&opt_str(19).unwrap_or_else(|| "[]".into())).unwrap_or_default(),
        organizer: opt_str(20),
        conferences: serde_json::from_str(&opt_str(21).unwrap_or_else(|| "[]".into())).unwrap_or_default(),
        status: match opt_str(22).as_deref() {
            Some("tentative") => EventStatus::Tentative,
            Some("cancelled") => EventStatus::Cancelled,
            _ => EventStatus::Confirmed,
        },
        visibility: match opt_str(23).as_deref() {
            Some("public") => Visibility::Public,
            Some("private") => Visibility::Private,
            _ => Visibility::Default,
        },
        color_id: r.get::<_, Option<i64>>(24)?.map(|v| v as u8),
        etag: opt_str(25),
        deleted_at: opt_str(26).map(|s| parse(&s)),
    })
}

fn map_calendar(r: &rusqlite::Row) -> rusqlite::Result<Calendar> {
    Ok(Calendar {
        id: r.get(0)?,
        account_id: r.get(1)?,
        external_id: r.get(2)?,
        summary: r.get(3)?,
        time_zone: r.get(4)?,
        is_primary: r.get::<_, i64>(5)? != 0,
        is_selected: r.get::<_, i64>(6)? != 0,
        provenance: match r.get::<_, String>(7)?.as_str() {
            "demo" => Provenance::Demo,
            "local" => Provenance::Local,
            _ => Provenance::Google,
        },
        sync_token: r.get(8)?,
        etag: r.get(9)?,
        deleted_at: r.get::<_, Option<String>>(10)?.map(|s| parse(&s)),
    })
}

fn map_task(r: &rusqlite::Row) -> rusqlite::Result<Task> {
    Ok(Task {
        id: r.get(0)?,
        account_id: r.get(1)?,
        task_list_id: r.get(2)?,
        external_id: r.get(3)?,
        title: r.get(4)?,
        notes: r.get(5)?,
        status: if r.get::<_, String>(6)? == "completed" { TaskStatus::Completed } else { TaskStatus::NeedsAction },
        due: r.get::<_, Option<String>>(7)?.map(|s| parse(&s)),
        parent_task_id: r.get(8)?,
        position: r.get(9)?,
        etag: r.get(10)?,
        deleted_at: r.get::<_, Option<String>>(11)?.map(|s| parse(&s)),
    })
}

// Re-export commonly used names for consumers.
pub use gcalendar_core::models::{AccountId as AccountIdAlias, Reminder as ReminderAlias};

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use gcalendar_core::models::*;

    fn dt(h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    fn account() -> Account {
        Account {
            id: "a1".into(),
            provider: "google".into(),
            account_email: "u@example.com".into(),
            display_name: Some("U".into()),
            is_primary: true,
            status: AccountStatus::Connected,
            created_at: dt(9, 0),
            updated_at: dt(9, 0),
            revoked_at: None,
        }
    }

    fn cal() -> Calendar {
        Calendar {
            id: "c1".into(),
            account_id: "a1".into(),
            external_id: Some("ext1".into()),
            summary: "Primary".into(),
            time_zone: Some("Europe/Kyiv".into()),
            is_primary: true,
            is_selected: true,
            provenance: Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn ev(id: &str, cal_id: &str, acc: &str) -> Event {
        Event {
            id: id.into(),
            account_id: acc.into(),
            calendar_id: cal_id.into(),
            external_id: Some(format!("g-{id}")),
            source_key: None,
            summary: format!("E{id}"),
            description: Some("desc".into()),
            location: Some("Kyiv".into()),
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
            reminders: vec![Reminder {
                method: ReminderMethod::Popup,
                amount: 5,
                unit: ReminderUnit::Minute,
            }],
            attendees: vec![Attendee {
                email: "x@y.z".into(),
                display_name: None,
                response_status: None,
                optional: false,
            }],
            organizer: None,
            conferences: vec![Conference {
                name: "Meet".into(),
                entry_point: "https://meet.google.com/a-bcd".into(),
            }],
            status: EventStatus::Confirmed,
            visibility: Visibility::Default,
            color_id: Some(1),
            etag: None,
            deleted_at: None,
        }
    }

    fn open() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.upsert_account(&account()).unwrap();
        db
    }

    #[test]
    fn v2_roundtrip_and_fts() {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        db.upsert_event(&ev("e1", "c1", "a1")).unwrap();
        let evs = db.list_events(Some(&["a1".to_string()]), dt(0, 0), dt(23, 59)).unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].reminders[0].amount, 5);
        assert_eq!(evs[0].conferences[0].entry_point, "https://meet.google.com/a-bcd");
        let found = db.search_events("desc", 10).unwrap();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn export_and_backup_snapshot() {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        db.upsert_event(&ev("e1", "c1", "a1")).unwrap();
        db.upsert_task_list(&TaskList {
            id: "tl1".into(),
            account_id: "a1".into(),
            external_id: Some("gtl".into()),
            title: "Work".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.upsert_task(&Task {
            id: "t1".into(),
            account_id: "a1".into(),
            task_list_id: "tl1".into(),
            external_id: Some("gt".into()),
            title: "Ship".into(),
            notes: None,
            status: TaskStatus::NeedsAction,
            due: Some(dt(9, 0)),
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        let json = db.export_json().unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["accounts"].as_array().unwrap().len(), 1);
        assert_eq!(v["events"].as_array().unwrap().len(), 1);
        assert_eq!(v["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(v["tasks"][0]["title"], "Ship");

        // in-memory store → JSON sidecar; file store → checkpointed copy
        let dir = std::env::temp_dir();
        let json_dst = dir.join("gcalendar-backup.json");
        db.backup_to(json_dst.to_string_lossy().as_ref()).unwrap();
        assert!(json_dst.exists());
        let _ = std::fs::remove_file(&json_dst);

        let db_file = dir.join("gcalendar-file-db.sqlite");
        let _ = std::fs::remove_file(&db_file);
        let fdb = Db::open(db_file.to_string_lossy().as_ref()).unwrap();
        assert_eq!(fdb.path(), Some(db_file.to_string_lossy().as_ref()));
        let cp = dir.join("gcalendar-file-db.copy.sqlite");
        fdb.backup_to(cp.to_string_lossy().as_ref()).unwrap();
        assert!(cp.exists());
        for f in [&db_file, &cp] {
            let _ = std::fs::remove_file(f);
            for suffix in ["-wal", "-shm"] {
                let _ = std::fs::remove_file(format!("{}{suffix}", f.display()));
            }
        }
    }

    #[test]
    fn same_external_id_different_accounts_stay_distinct() {
        let db = open();
        db.upsert_account(&Account { id: "a2".into(), ..account() }).unwrap();
        db.upsert_calendar(&cal()).unwrap();
        db.upsert_calendar(&Calendar { id: "c2".into(), account_id: "a2".into(), ..cal() }).unwrap();
        // same google external id in two accounts
        db.upsert_event(&ev("eA", "c1", "a1")).unwrap();
        db.upsert_event(&Event { id: "eB".into(), ..ev("eB", "c2", "a2") }).unwrap();
        let all = db.list_events(None, dt(0, 0), dt(23, 59)).unwrap();
        assert_eq!(all.len(), 2);
    }

    #[test]
    fn outbox_pending_and_group() {
        let db = open();
        let s1 = db.enqueue("a1", "event", "e1", "insert", "k1", None, Some("g1"), 0).unwrap();
        let s2 = db.enqueue("a1", "event", "e2", "insert", "k2", None, Some("g1"), 1).unwrap();
        let s3 = db.enqueue("a1", "task", "t1", "update", "k3", None, None, 0).unwrap();
        assert!(db.has_pending_op("a1", "event", "e1").unwrap());
        assert_eq!(db.pending_ops("a1").unwrap().len(), 3);
        // group completes together
        db.complete_group("g1").unwrap();
        assert!(!db.has_pending_op("a1", "event", "e1").unwrap());
        assert!(db.has_pending_op("a1", "task", "t1").unwrap());
        db.fail_group("g2", "boom").unwrap(); // no-op group
        db.complete_op(s3).unwrap(); // finished ops leave the queue
        assert!(db.pending_ops("a1").unwrap().is_empty());
        let _ = (s1, s2);
    }

    #[test]
    fn conflict_retention_prunes() {
        let db = open();
        let rec = gcalendar_core::policy::ConflictRecord {
            id: "k".into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "both changed".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: dt(9, 0),
            expires_at: dt(9, 0) + chrono::Duration::days(30),
        };
        db.put_conflict(&rec).unwrap();
        assert_eq!(db.list_conflicts(Some("a1")).unwrap().len(), 1);
        assert_eq!(db.prune_conflicts(dt(10, 0)).unwrap(), 0); // not expired yet
        assert_eq!(db.prune_conflicts(dt(9, 0) + chrono::Duration::days(31)).unwrap(), 1);
    }

    #[test]
    fn remove_account_cascades() {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        db.upsert_event(&ev("e1", "c1", "a1")).unwrap();
        db.enqueue("a1", "event", "e1", "insert", "k", None, None, 0).unwrap();
        db.remove_account("a1").unwrap();
        assert!(db.list_accounts().unwrap().is_empty());
        assert!(db.list_events(None, dt(0, 0), dt(23, 59)).unwrap().is_empty());
        assert!(db.pending_ops("a1").unwrap().is_empty());
    }

    #[test]
    fn reminder_dedupe_and_snooze() {
        let db = open();
        let key = gcalendar_core::policy::reminder_key("a1", "c1", "e1", dt(9, 0), 0);
        assert!(!db.is_reminder_fired(&key).unwrap());
        db.mark_reminder_fired(&key).unwrap();
        assert!(db.is_reminder_fired(&key).unwrap());
        let acc: Option<String> = db
            .conn()
            .query_row(
                "SELECT account_id FROM fired_reminders WHERE dedupe_key=?1",
                params![key],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(acc.as_deref(), Some("a1")); // explicit owner, no cross-account dedupe
        db.set_snooze(&key, dt(10, 0)).unwrap();
        assert_eq!(db.snooze_until(&key).unwrap(), Some(dt(10, 0)));
    }

    #[test]
    fn v1_migration_backfills_accounts_and_preserves_counts() {
        // Build a V1-shaped DB by hand (account-agnostic), then migrate.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO settings(key,value) VALUES('_schema_version','1');
             CREATE TABLE calendars(id TEXT PRIMARY KEY, summary TEXT, time_zone TEXT, is_primary INTEGER, is_selected INTEGER, provenance TEXT, sync_token TEXT, etag TEXT, deleted_at TEXT);
             INSERT INTO calendars(id,summary,provenance) VALUES('c1','Primary','google');
             CREATE TABLE events(id TEXT PRIMARY KEY, calendar_id TEXT, summary TEXT, start TEXT, end TEXT, all_day INTEGER, rrule TEXT, exdate_json TEXT, recurring_event_id TEXT, original_start_time TEXT, reminders_overrides_json TEXT, attendees_json TEXT, deleted_at TEXT);
             INSERT INTO events(id,calendar_id,summary,start,end) VALUES('e1','c1','A','2026-12-15T09:00:00Z','2026-12-15T10:00:00Z');
             CREATE TABLE fired_reminders(dedupe_key TEXT PRIMARY KEY, fired_at TEXT);
             CREATE TABLE snoozed_reminders(dedupe_key TEXT PRIMARY KEY, until TEXT);
             CREATE TABLE task_lists(id TEXT PRIMARY KEY, title TEXT, etag TEXT, deleted_at TEXT);
             CREATE TABLE tasks(id TEXT PRIMARY KEY, task_list_id TEXT, title TEXT, status TEXT, due TEXT, parent_task_id TEXT, position TEXT, etag TEXT, deleted_at TEXT);
             CREATE TABLE sync_queue(seq INTEGER PRIMARY KEY AUTOINCREMENT, entity TEXT, entity_id TEXT, action TEXT, idempotency_key TEXT, payload_json TEXT, tx_group TEXT, step_index INTEGER, state TEXT, error TEXT, created_at TEXT);
             CREATE TABLE sync_conflicts(id TEXT PRIMARY KEY, entity TEXT, reason TEXT, local_json TEXT, remote_json TEXT, created_at TEXT, expires_at TEXT);
             CREATE VIRTUAL TABLE events_fts USING fts5(event_id UNINDEXED, account_id UNINDEXED, summary, description, content='events', content_rowid='rowid');",
        )
        .unwrap();
        let db = Db { conn, path: None };
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 2);
        let accs = db.list_accounts().unwrap();
        assert!(accs.iter().any(|a| a.id == "google-1"));
        let evs = db.list_events(None, dt(0, 0), dt(23, 59)).unwrap();
        assert_eq!(evs.len(), 1); // count preserved
        assert_eq!(evs[0].account_id, "google-1");
    }
}
