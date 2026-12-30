//! SQLite V2 storage: connection, migrations V1→V2, repositories,
//! transactions, outbox, FTS5 (spec §5.4).

use chrono::{DateTime, Utc};
use base64::Engine;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use gcalendar_core::models::{
    Account, AccountId, AccountStatus, Calendar, Event, EventStatus, Provenance, Reminder, Task,
    TaskList, TaskStatus, Visibility,
};
use gcalendar_core::templates::EventTemplate;

pub const CURRENT_SCHEMA_VERSION: i64 = 7;

/// 0.4.0 saved-searches table: named query + filter snapshot (the filter is
/// the JSON of a `gcalendar_core::search::SearchFilter`). Created on every
/// migration path so fresh and old stores end up identical.
const SAVED_SEARCHES_DDL: &str = "CREATE TABLE IF NOT EXISTS saved_searches (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  query TEXT NOT NULL,
  filter_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);";

/// 0.5.0 event reminders: the due-reminder scan needs a persisted per-key
/// state row covering BOTH "already shown" and the snooze `until` window, so
/// a restart never re-toasts an occurrence and a snooze survives restarts.
/// The V2 `fired_reminders` / `snoozed_reminders` tables stay untouched for
/// the native scheduler; the new table is the reminder-notification state
/// the in-app toast scan reads and writes. Created on every migration path so
/// fresh and old stores end up identical.
const REMINDER_NOTIFICATIONS_DDL: &str = "CREATE TABLE IF NOT EXISTS reminder_notifications (
  dedupe_key TEXT PRIMARY KEY,
  shown_at TEXT,
  snoozed_until TEXT
);";

/// 0.5.1 event-templates table: a saved Quick Add form snapshot (the
/// `gcalendar_core::templates::EventTemplate` row shape — title, description,
/// location, duration, optional calendar/colour/recurrence/reminders).
/// Created on every migration path so fresh and old stores end up identical
/// (the saved-searches pattern).
const EVENT_TEMPLATES_DDL: &str = "CREATE TABLE IF NOT EXISTS event_templates (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  description TEXT NOT NULL DEFAULT '',
  location TEXT NOT NULL DEFAULT '',
  duration_minutes INTEGER NOT NULL DEFAULT 30,
  color_id INTEGER,
  calendar_id TEXT,
  recurrence TEXT,
  reminders_json TEXT,
  created_at TEXT NOT NULL
);";

/// 0.19.0 sync-issues table: durable per-target pull-failure records (one
/// row per account+scope+target; `first_seen` survives re-recording). Created
/// on every migration path so fresh and old stores end up identical.
const SYNC_ISSUES_DDL: &str = "CREATE TABLE IF NOT EXISTS sync_issues (
  account_id TEXT NOT NULL REFERENCES accounts(id),
  scope TEXT NOT NULL,
  target_id TEXT NOT NULL,
  message TEXT NOT NULL,
  first_seen TEXT NOT NULL,
  last_seen TEXT NOT NULL,
  PRIMARY KEY (account_id, scope, target_id)
);";

/// Settings-kv key prefix for staged (locally edited, not yet pushed)
/// per-calendar default reminders, keyed by local calendar id. The value is
/// one JSON object `{"defaultReminders":[…], "allDayDefaultReminders":[…]}` of
/// canonical core-`Reminder` arrays. See
/// [`Db::stage_calendar_default_reminders`] / [`Db::staged_calendar_default_reminders`].
pub const STAGED_CALENDAR_DEFAULTS_PREFIX: &str = "cal_defaults_staged:";

/// FTS5 external-content sync triggers. Recreated (dropped first) for both a
/// fresh schema and the migrations so every store version ends up with FTS in
/// sync. Each trigger keeps its external-content table consistent on
/// INSERT/UPDATE/DELETE; the DELETE/UPDATE 'delete' form is what an
/// external-content FTS5 table requires to forget a row (spec §5.4).
/// D33: the calendar triggers index `calendars.description` too — every
/// migration path that runs this batch ensures that column first (the shared
/// batch is validated against the column at CREATE TRIGGER time).
const FTS_TRIGGERS_SQL: &str = r#"
DROP TRIGGER IF EXISTS events_ai;
DROP TRIGGER IF EXISTS events_ad;
DROP TRIGGER IF EXISTS events_au;
DROP TRIGGER IF EXISTS tasks_ai;
DROP TRIGGER IF EXISTS tasks_ad;
DROP TRIGGER IF EXISTS tasks_au;
DROP TRIGGER IF EXISTS cal_ai;
DROP TRIGGER IF EXISTS cal_ad;
DROP TRIGGER IF EXISTS cal_au;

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

CREATE TRIGGER cal_ai AFTER INSERT ON calendars BEGIN
  INSERT INTO calendars_fts(rowid, id, account_id, summary, description)
    VALUES (new.rowid, new.id, new.account_id, new.summary, new.description);
END;
CREATE TRIGGER cal_ad AFTER DELETE ON calendars BEGIN
  INSERT INTO calendars_fts(calendars_fts, rowid, id, account_id, summary, description)
    VALUES ('delete', old.rowid, old.id, old.account_id, old.summary, old.description);
END;
CREATE TRIGGER cal_au AFTER UPDATE ON calendars BEGIN
  INSERT INTO calendars_fts(calendars_fts, rowid, id, account_id, summary, description)
    VALUES ('delete', old.rowid, old.id, old.account_id, old.summary, old.description);
  INSERT INTO calendars_fts(rowid, id, account_id, summary, description)
    VALUES (new.rowid, new.id, new.account_id, new.summary, new.description);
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

/// 0.5.3: the real (non-FTS) tables a backup snapshot carries. The FTS
/// virtual tables (events_fts / tasks_fts / calendars_fts) are derived
/// indexes — excluded from the file and rebuilt by `rebuild_fts` on every
/// restore — and the FTS triggers stay installed by the migrations.
pub const BACKUP_TABLES: &[&str] = &[
    "settings",
    "accounts",
    "calendars",
    "events",
    "fired_reminders",
    "snoozed_reminders",
    "reminder_notifications",
    "task_lists",
    "tasks",
    "sync_queue",
    "sync_conflicts",
    "saved_searches",
    "event_templates",
    "sync_issues",
];

/// FK-safe delete order for a restore (children before parents: events /
/// tasks / queue / conflicts / reminders reference accounts; calendars and
/// task_lists reference accounts; settings + saved_searches +
/// event_templates + reminder_notifications have no FKs).
const RESTORE_DELETE_ORDER: &[&str] = &[
    "events",
    "tasks",
    "sync_queue",
    "sync_conflicts",
    "sync_issues",
    "fired_reminders",
    "snoozed_reminders",
    "reminder_notifications",
    "calendars",
    "task_lists",
    "accounts",
    "settings",
    "saved_searches",
    "event_templates",
];

/// 0.5.3: per-table row counts of a written backup (spec §5.6 backup).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupSummary {
    /// `CURRENT_SCHEMA_VERSION` of the store the backup was taken from.
    pub version: i64,
    /// Per-table row counts (BACKUP_TABLES membership; zero counts kept so
    /// the file layout is stable across stores).
    pub tables: std::collections::BTreeMap<String, usize>,
}

/// 0.5.3: what a restore actually wrote (spec §5.6 restore).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreSummary {
    /// The schema version the backup file carried (≤ 1 step from current).
    pub version: i64,
    /// Rows inserted per known table (0 when the file carried none).
    pub tables: std::collections::BTreeMap<String, usize>,
    /// Tables the file carried that the current schema does not know —
    /// skipped, counted (unknown-table tolerance, never an error).
    pub skipped_unknown_tables: usize,
}

/// 0.5.3: a read-only inspection of a backup file (the restore modal's
/// localized confirm line). No store mutation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInspect {
    /// The `version` field the file carries.
    pub version: i64,
    /// Per-table row counts as carried by the file.
    pub tables: std::collections::BTreeMap<String, usize>,
    /// Tables in the file the current schema does not know.
    pub unknown_tables: usize,
    /// Total rows across every table in the file.
    pub row_total: usize,
}

/// The on-disk shape (0.5.3): `{ "version": N, "tables": { name: [rows] } }`.
/// `version` is optional so a missing field is a "corrupt" error (not a
/// parse panic) and the reader validates it explicitly.
#[derive(Debug, Serialize, Deserialize)]
struct BackupDoc {
    version: Option<i64>,
    #[serde(default)]
    tables: std::collections::BTreeMap<String, Vec<serde_json::Value>>,
}

/// Total JSON → rusqlite binding: NULLs stay null, bools bind as 0/1
/// (SQLite integers), numbers as i64 when lossless else f64, strings as
/// text (base64-decoded for BLOB-declared columns), nested values as their
/// JSON text. No panics, no `unwrap`s on the data.
fn json_to_rusqlite(v: &serde_json::Value, blob: bool) -> Result<rusqlite::types::Value> {
    use serde_json::Value as J;
    Ok(match v {
        J::Null => rusqlite::types::Value::Null,
        J::Bool(b) => rusqlite::types::Value::Integer(i64::from(*b)),
        J::Number(n) => match n.as_i64() {
            Some(i) => rusqlite::types::Value::Integer(i),
            None => rusqlite::types::Value::Real(n.as_f64().unwrap_or(0.0)),
        },
        J::String(s) => {
            if blob {
                let bytes = base64::prelude::BASE64_STANDARD
                    .decode(s)
                    .map_err(|e| DbError::Other(format!("backup: base64: {e}")))?;
                rusqlite::types::Value::Blob(bytes)
            } else {
                rusqlite::types::Value::Text(s.clone())
            }
        }
        J::Array(_) | J::Object(_) => rusqlite::types::Value::Text(v.to_string()),
    })
}

/// One full-text hit, whatever entity it came from. This is the single
/// entry point the search box consumes: it spans events, tasks and calendars
/// so the palette searches all of them, not just event titles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchHit {
    Event(Event),
    Task(Task),
    Calendar(Calendar),
}

impl SearchHit {
    /// Owning account, so callers can scope to the selected account (FR-15).
    pub fn account_id(&self) -> &str {
        match self {
            SearchHit::Event(e) => &e.account_id,
            SearchHit::Task(t) => &t.account_id,
            SearchHit::Calendar(c) => &c.account_id,
        }
    }

    /// Primary display text: the event/task summary or the calendar summary.
    pub fn title(&self) -> &str {
        match self {
            SearchHit::Event(e) => &e.summary,
            SearchHit::Task(t) => &t.title,
            SearchHit::Calendar(c) => &c.summary,
        }
    }

    pub fn as_event(&self) -> Option<&Event> {
        match self {
            SearchHit::Event(e) => Some(e),
            _ => None,
        }
    }
    pub fn as_task(&self) -> Option<&Task> {
        match self {
            SearchHit::Task(t) => Some(t),
            _ => None,
        }
    }
    pub fn as_calendar(&self) -> Option<&Calendar> {
        match self {
            SearchHit::Calendar(c) => Some(c),
            _ => None,
        }
    }
}

/// 0.4.0: adapt a [`SearchHit`] to the core filter view
/// ([`gcalendar_core::search::HitView`], consumed by
/// `gcalendar_core::search::filter_hits`). A calendar hit reports its own id
/// as the owning calendar so a scoped search still surfaces the calendar
/// itself; tasks have no owning calendar or colour.
pub fn search_hit_view(h: &SearchHit) -> gcalendar_core::search::HitView {
    match h {
        SearchHit::Event(e) => gcalendar_core::search::HitView {
            calendar_id: Some(e.calendar_id.clone()),
            time: Some(e.start),
            color_id: e.color_id,
        },
        SearchHit::Task(t) => gcalendar_core::search::HitView {
            calendar_id: None,
            time: t.due,
            color_id: None,
        },
        SearchHit::Calendar(c) => gcalendar_core::search::HitView {
            calendar_id: Some(c.id.clone()),
            time: None,
            color_id: c.color_id,
        },
    }
}

/// A persisted named search: query + filter snapshot (0.4.0 advanced search).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSearch {
    pub id: String,
    pub name: String,
    pub query: String,
    /// A `gcalendar_core::search::SearchFilter` as JSON (`'{}'` = no
    /// filter). Kept raw so the db layer does not own the core type in the
    /// row shape.
    pub filter_json: String,
    /// RFC 3339 UTC; the list orders by it (creation order).
    pub created_at: String,
}

/// 0.19.0: one durable pull-failure record (a calendar, a task list, or the
/// tasks section as a whole). `first_seen`/`last_seen` are RFC 3339 UTC
/// strings — the same convention as [`SavedSearch::created_at`]. The row is
/// keyed by (account, scope, target): re-recording a still-failing target
/// refreshes `message`/`last_seen` and keeps `first_seen`.
#[derive(Debug)]
pub struct SyncIssue {
    pub account_id: String,
    pub scope: String,
    pub target_id: String,
    pub message: String,
    pub first_seen: String,
    pub last_seen: String,
}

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

    /// 0.5.3: portable JSON backup of every real table (spec §5.6 backup):
    /// `{ "version": CURRENT_SCHEMA_VERSION, "tables": { name: [row objects] } }`.
    /// File-backed and in-memory stores behave identically (replacing the
    /// VACUUM INTO sidecar — the versioned JSON snapshot is the backup for
    /// both). The FTS virtual tables are derived indexes, excluded from the
    /// file and rebuilt on restore. Used before migrations / account removal
    /// and by the settings-drawer "Export data…" action.
    pub fn backup_to(&self, path: &str) -> Result<BackupSummary> {
        // Never write the snapshot over the live store file itself.
        if let Some(p) = &self.path {
            if std::path::Path::new(p) == std::path::Path::new(path) {
                return Err(DbError::Other("backup destination is the live store".into()));
            }
        }
        let doc = self.backup_doc()?;
        let summary = BackupSummary {
            version: CURRENT_SCHEMA_VERSION,
            tables: doc
                .tables
                .iter()
                .map(|(t, rows)| (t.clone(), rows.len()))
                .collect(),
        };
        std::fs::write(path, serde_json::to_string_pretty(&doc)?)?;
        Ok(summary)
    }

    /// 0.5.3: the `{ version, tables }` document a backup file carries.
    /// Rows are `SELECT *` objects (column names as keys) so the reader
    /// needs no schema knowledge beyond column names.
    fn backup_doc(&self) -> Result<BackupDoc> {
        let mut tables = std::collections::BTreeMap::new();
        for t in BACKUP_TABLES {
            tables.insert((*t).to_string(), self.table_rows(t)?);
        }
        Ok(BackupDoc {
            version: Some(CURRENT_SCHEMA_VERSION),
            tables,
        })
    }

    /// One real table as JSON row objects. Total: NULLs stay null, TEXT via
    /// lossy UTF-8 (the schema is TEXT-only in practice), BLOBs as base64.
    fn table_rows(&self, table: &str) -> Result<Vec<serde_json::Value>> {
        let sql = format!("SELECT * FROM {table}");
        let mut stmt = self.conn.prepare(&sql)?;
        let n_cols = stmt.column_count();
        let mut cols: Vec<String> = Vec::with_capacity(n_cols);
        for i in 0..n_cols {
            cols.push(stmt.column_name(i)?.to_string());
        }
        let mapped = stmt.query_map([], |row| {
            let mut obj = serde_json::Map::new();
            for (i, c) in cols.iter().enumerate() {
                let v = match row.get_ref(i)? {
                    rusqlite::types::ValueRef::Null => serde_json::Value::Null,
                    rusqlite::types::ValueRef::Integer(i) => {
                        serde_json::Value::Number(i.into())
                    }
                    rusqlite::types::ValueRef::Real(f) => serde_json::Value::Number(
                        serde_json::Number::from_f64(f).unwrap_or(serde_json::Number::from(0)),
                    ),
                    rusqlite::types::ValueRef::Text(b) => {
                        serde_json::Value::String(String::from_utf8_lossy(b).into_owned())
                    }
                    rusqlite::types::ValueRef::Blob(b) => {
                        serde_json::Value::String(base64::prelude::BASE64_STANDARD.encode(b))
                    }
                };
                obj.insert(c.clone(), v);
            }
            Ok(serde_json::Value::Object(obj))
        })?;
        mapped.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// 0.5.3: read-only inspection of a backup file — the restore modal's
    /// confirm line. Parses + validates (version, ≤ 1 schema step) and
    /// counts rows / unknown tables without touching the store.
    pub fn inspect_backup(&self, path: &str) -> Result<BackupInspect> {
        let raw = std::fs::read_to_string(path)?;
        self.inspect_backup_str(&raw)
    }

    pub fn inspect_backup_str(&self, raw: &str) -> Result<BackupInspect> {
        let (version, doc) = self.parse_backup_doc(raw)?;
        let mut tables = std::collections::BTreeMap::new();
        let mut unknown = 0usize;
        let mut row_total = 0usize;
        for (name, rows) in &doc.tables {
            row_total += rows.len();
            if !BACKUP_TABLES.contains(&name.as_str()) || !self.has_table(name) {
                unknown += 1;
            }
            tables.insert(name.clone(), rows.len());
        }
        Ok(BackupInspect {
            version,
            tables,
            unknown_tables: unknown,
            row_total,
        })
    }

    /// 0.5.3: restore a backup file over the current store (spec §5.6):
    /// replace every real table's rows with the file's, skip unknown tables
    /// (counted), pin `_schema_version` to the current shape (re-open /
    /// migrate stays a no-op afterwards) and rebuild the FTS indexes.
    /// Total: a corrupt file (bad JSON / missing version) and a version
    /// more than one step away are errors carrying the localized message
    /// keys `backup.corrupt` / `backup.version_mismatch`.
    pub fn restore_from(&mut self, path: &str) -> Result<RestoreSummary> {
        let raw = std::fs::read_to_string(path)?;
        self.restore_from_str(&raw)
    }

    pub fn restore_from_str(&mut self, raw: &str) -> Result<RestoreSummary> {
        let (version, doc) = self.parse_backup_doc(raw)?;
        // The current shape (columns + declared types per table) and the
        // tables that actually exist are read before the connection is
        // exclusively borrowed by the transaction.
        let mut shape: std::collections::BTreeMap<&str, (Vec<String>, Vec<String>)> =
            std::collections::BTreeMap::new();
        let mut existing: Vec<&str> = Vec::new();
        for t in BACKUP_TABLES {
            if self.has_table(t) {
                existing.push(t);
                shape.insert(*t, (self.column_names(t)?, self.table_column_types(t)?));
            }
        }
        let mut tables = std::collections::BTreeMap::new();
        let mut skipped_unknown = 0usize;
        {
            let tx = self.conn.transaction()?;
            // FK-safe: children (events / tasks / queue / conflicts /
            // reminders) before their parents (calendars / task_lists /
            // accounts); settings + saved_searches have no FKs.
            for t in RESTORE_DELETE_ORDER {
                if existing.contains(t) {
                    tx.execute(&format!("DELETE FROM {t}"), [])?;
                }
            }
            for (name, rows) in &doc.tables {
                if !BACKUP_TABLES.contains(&name.as_str()) || !existing.contains(&name.as_str()) {
                    skipped_unknown += 1;
                    continue;
                }
                let (cols, col_types) = &shape[name.as_str()];
                tables.insert(
                    name.clone(),
                    Self::restore_table(&tx, name, cols, col_types, rows)?,
                );
            }
            // The file's settings rows carry their own `_schema_version`
            // (possibly the older one) — pin the restored store to the
            // current shape.
            tx.execute(
                "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', ?1)",
                params![CURRENT_SCHEMA_VERSION.to_string()],
            )?;
            tx.commit()?;
        }
        self.rebuild_fts()?;
        Ok(RestoreSummary {
            version,
            tables,
            skipped_unknown_tables: skipped_unknown,
        })
    }

    /// Shared parse + validation of a backup document (used by both the
    /// read-only inspect and the applying restore).
    fn parse_backup_doc(&self, raw: &str) -> Result<(i64, BackupDoc)> {
        let doc: BackupDoc = serde_json::from_str(raw)
            .map_err(|_| DbError::Other("backup.corrupt".into()))?;
        let version = doc
            .version
            .ok_or_else(|| DbError::Other("backup.corrupt".into()))?;
        // Tolerance: at most one schema step in either direction — a
        // v(current-1) file lands on the current shape (newer tables stay
        // empty), a v(current+1) file only carries columns this schema
        // knows. Further apart → the localized `backup.version_mismatch`.
        if (version - CURRENT_SCHEMA_VERSION).abs() > 1 {
            return Err(DbError::Other("backup.version_mismatch".into()));
        }
        Ok((version, doc))
    }

    /// Insert one known table's rows (columns intersected with the current
    /// schema, so a newer file only writes the columns this shape has).
    /// Total: a non-object row, or a row without a single common column,
    /// is skipped — never panicked. `name` is only ever a BACKUP_TABLES
    /// member here (checked by the caller), so it is a safe SQL identifier.
    fn restore_table(
        conn: &Connection,
        table: &str,
        cols: &[String],
        col_types: &[String],
        rows: &[serde_json::Value],
    ) -> Result<usize> {
        if cols.is_empty() {
            return Ok(0);
        }
        let mut inserted = 0usize;
        for row in rows {
            let obj = match row.as_object() {
                Some(o) => o,
                None => continue,
            };
            let common: Vec<&String> = cols
                .iter()
                .filter(|c| obj.contains_key(c.as_str()))
                .collect();
            if common.is_empty() {
                continue;
            }
            let col_sql = common
                .iter()
                .map(|c| c.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let ph = (0..common.len())
                .map(|i| format!("?{}", i + 1))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!("INSERT INTO {table} ({col_sql}) VALUES ({ph})");
            let mut bind: Vec<rusqlite::types::Value> = Vec::with_capacity(common.len());
            for c in &common {
                let col_idx = cols
                    .iter()
                    .position(|x| x.as_str() == c.as_str())
                    .unwrap_or(0);
                let blob = col_types
                    .get(col_idx)
                    .map(|t| t.to_ascii_uppercase().contains("BLOB"))
                    .unwrap_or(false);
                bind.push(json_to_rusqlite(&obj[c.as_str()], blob)?);
            }
            conn.execute(&sql, rusqlite::params_from_iter(bind.iter()))?;
            inserted += 1;
        }
        Ok(inserted)
    }

    /// A declared column type per `PRAGMA table_info` row ("" when the
    /// table is missing).
    fn table_column_types(&self, table: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(&format!("PRAGMA table_info({table})"))?;
        let rows = st.query_map([], |r| r.get::<_, String>(2))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(Into::into)
    }

    /// Whether the current schema knows the table (sqlite_master; virtual
    /// FTS tables count as "table" too, so the BACKUP_TABLES membership
    /// check in the caller is the real gate).
    fn has_table(&self, name: &str) -> bool {
        let n: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
                params![name],
                |r| r.get(0),
            )
            .unwrap_or(0);
        n > 0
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
            2 => self.migrate_v2_to_v3(),
            3 => self.migrate_v3_to_v4(),
            4 => self.migrate_v4_to_v5(),
            5 => self.migrate_v5_to_v6(),
            6 => self.migrate_v6_to_v7(),
            v if v == CURRENT_SCHEMA_VERSION => Ok(()),
            v => Err(DbError::Other(format!("unknown schema version {v}"))),
        }
    }

    /// Full schema (spec §5.4). V2 shape plus the calendars FTS table
    /// introduced at V3, the D33 `calendars.description` column (V4), the
    /// 0.4.0 `saved_searches` table (V5), the 0.5.1 `event_templates`
    /// table (V6) and the 0.19.0 `sync_issues` table (V7).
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
  description TEXT,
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

CREATE VIRTUAL TABLE IF NOT EXISTS calendars_fts USING fts5(
  id UNINDEXED, account_id UNINDEXED, summary, description, content='calendars',
  content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
);
"#,
        )?;
        self.conn.execute_batch(FTS_TRIGGERS_SQL)?;
        self.conn.execute_batch(SAVED_SEARCHES_DDL)?;
        self.conn.execute_batch(REMINDER_NOTIFICATIONS_DDL)?;
        self.conn.execute_batch(EVENT_TEMPLATES_DDL)?;
        self.conn.execute_batch(SYNC_ISSUES_DDL)?;
        self.rebuild_fts()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '7')",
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
DROP TABLE IF EXISTS calendars_fts;
CREATE VIRTUAL TABLE calendars_fts USING fts5(
  id UNINDEXED, account_id UNINDEXED, summary, description, content='calendars',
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
        // D33: `calendars.description` is part of the batch so the shared
        // FTS trigger SQL (which indexes it) validates below.
        for (t, c, d) in [
            ("calendars", "external_id", "TEXT"),
            ("calendars", "description", "TEXT"),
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
        // V1 lands straight at the current shape: the FTS batch above already
        // creates all three external-content tables and installs every trigger,
        // so no separate V2→V3/V3→V4/V4→V5/V5→V6 steps are needed on this
        // path.
        self.conn.execute_batch(SAVED_SEARCHES_DDL)?;
        self.conn.execute_batch(REMINDER_NOTIFICATIONS_DDL)?;
        self.conn.execute_batch(EVENT_TEMPLATES_DDL)?;
        self.conn.execute_batch(SYNC_ISSUES_DDL)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '7')",
            [],
        )?;
        Ok(())
    }

    /// V2→V3: add the `calendars_fts` external-content table and install the
    /// calendar triggers on stores that already exist at V2. Existing
    /// `events_fts` / `tasks_fts` tables are kept; every FTS index is
    /// rebuilt afterwards so the new table is populated and all tables are
    /// consistent with the current row set.
    /// D33: the shared trigger batch indexes `calendars.description`, so the
    /// column is ensured here too (idempotent `ADD COLUMN`) and the FTS table
    /// is created in its V4 shape; the V3→V4 step then finishes the version
    /// marker for stores that arrive here.
    fn migrate_v2_to_v3(&self) -> Result<()> {
        self.ensure_column("calendars", "description", "TEXT")?;
        // Only create calendars_fts if it does not already exist (idempotent).
        let has_cal_fts: i64 = self
            .conn
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='calendars_fts'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if has_cal_fts == 0 {
            self.conn.execute(
                "CREATE VIRTUAL TABLE calendars_fts USING fts5(
                    id UNINDEXED, account_id UNINDEXED, summary, description, content='calendars',
                    content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
                )",
                [],
            )?;
        }
        self.conn.execute_batch(FTS_TRIGGERS_SQL)?;
        self.conn.execute_batch(SAVED_SEARCHES_DDL)?;
        self.conn.execute_batch(EVENT_TEMPLATES_DDL)?;
        self.rebuild_fts()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '3')",
            [],
        )?;
        Ok(())
    }

    /// V3→V4 (D33 — calendar form modal): add the editable `description`
    /// column to `calendars` and widen `calendars_fts` to index it (the
    /// events/tasks FTS tables already index description/notes). FTS5 has no
    /// `ALTER … ADD COLUMN`, so the external-content table is dropped and
    /// recreated in its V4 shape, every trigger reinstalled by the shared
    /// batch, then the whole index is rebuilt. Idempotent: stores that
    /// arrived via the widened V1→V2/V2→V3 paths already have the shape and
    /// only need the version marker.
    fn migrate_v3_to_v4(&self) -> Result<()> {
        self.ensure_column("calendars", "description", "TEXT")?;
        self.conn.execute_batch(
            "DROP TABLE IF EXISTS calendars_fts;
             CREATE VIRTUAL TABLE calendars_fts USING fts5(
                 id UNINDEXED, account_id UNINDEXED, summary, description, content='calendars',
                 content_rowid='rowid', tokenize='unicode61 remove_diacritics 2'
             );",
        )?;
        self.conn.execute_batch(FTS_TRIGGERS_SQL)?;
        self.conn.execute_batch(SAVED_SEARCHES_DDL)?;
        self.conn.execute_batch(EVENT_TEMPLATES_DDL)?;
        self.rebuild_fts()?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '4')",
            [],
        )?;
        Ok(())
    }

    /// V4→V5 (0.4.0 advanced search): add the `saved_searches` table so
    /// named query + filter snapshots persist. Idempotent.
    fn migrate_v4_to_v5(&self) -> Result<()> {
        self.conn.execute_batch(SAVED_SEARCHES_DDL)?;
        self.conn.execute_batch(EVENT_TEMPLATES_DDL)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '5')",
            [],
        )?;
        Ok(())
    }

    /// V5→V6 (0.5.0 reminders + 0.5.1 event templates): add the
    /// `reminder_notifications` and `event_templates` tables so the
    /// due-reminder scan state and saved Quick Add form snapshots persist
    /// across restarts. Idempotent.
    fn migrate_v5_to_v6(&self) -> Result<()> {
        self.conn.execute_batch(REMINDER_NOTIFICATIONS_DDL)?;
        self.conn.execute_batch(EVENT_TEMPLATES_DDL)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '6')",
            [],
        )?;
        Ok(())
    }

    /// 0.19.0: the durable `sync_issues` table lands without touching any
    /// existing row — existing stores simply gain the (initially empty)
    /// table on their next open.
    fn migrate_v6_to_v7(&self) -> Result<()> {
        self.conn.execute_batch(SYNC_ISSUES_DDL)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES('_schema_version', '7')",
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
             INSERT INTO tasks_fts(tasks_fts) VALUES('rebuild');
             INSERT INTO calendars_fts(calendars_fts) VALUES('rebuild');",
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
        self.conn
            .execute("DELETE FROM sync_issues WHERE account_id=?1", params![id])?;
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
            "INSERT INTO calendars(id, account_id, external_id, summary, description, time_zone, color_id, is_primary, is_selected, provenance, sync_token, etag, deleted_at)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET account_id=?2, external_id=?3, summary=?4, description=?5, time_zone=?6, color_id=?7,
               is_primary=?8, is_selected=?9, provenance=?10, sync_token=?11, etag=?12, deleted_at=?13",
            params![
                c.id,
                c.account_id,
                c.external_id,
                c.summary,
                c.description,
                c.time_zone,
                // D33: the palette slot lives in the pre-existing TEXT
                // `color_id` column (the Google calendarList id space is
                // string-typed); the model reads it back as u8 1..=11.
                c.color_id.map(|n| n.to_string()),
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

    /// D33: store the swatch pair of a calendar. `background_color` is the
    /// chosen swatch hex; `foreground_color` the WCAG-derived text colour
    /// (0.35 luminance threshold —
    /// [`gcalendar_core::palette::calendar_foreground`]). No-op for a missing
    /// or soft-deleted row.
    pub fn set_calendar_colors(
        &self,
        calendar_id: &str,
        background_color: &str,
        foreground_color: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE calendars SET background_color=?2, foreground_color=?3
             WHERE id=?1 AND deleted_at IS NULL",
            params![calendar_id, background_color, foreground_color],
        )?;
        Ok(())
    }

    pub fn set_calendar_sync_token(&self, id: &str, token: Option<&str>) -> Result<()> {
        self.conn
            .execute("UPDATE calendars SET sync_token=?2 WHERE id=?1", params![id, token])?;
        Ok(())
    }

    // ---------- calendar access role (B9: guest-safe sendUpdates gate) ----------
    //
    // The `calendars.access_role` column exists in the V2 schema
    // ('owner'|'writer'|'reader'|'freeBusyReader', CHECK-constrained) but is
    // NOT part of the core `Calendar` model, so the sync engine reads it
    // through this accessor instead. No schema migration is needed.

    /// Stored `access_role` of a calendar (`None` when the row is missing,
    /// soft-deleted, or was never populated). The sync engine treats `None`
    /// as "not the owner" for the guest-safe default.
    pub fn calendar_access_role(&self, calendar_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT access_role FROM calendars WHERE id=?1 AND deleted_at IS NULL",
                params![calendar_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Store the calendarList `accessRole` pulled from Google (B9). Only the
    /// four CHECK-constrained values are written; anything else (or `None`)
    /// leaves the stored value untouched. No-op for a missing row.
    pub fn set_calendar_access_role(&self, calendar_id: &str, role: Option<&str>) -> Result<()> {
        let Some(role) = role else { return Ok(()) };
        if !matches!(role, "owner" | "writer" | "reader" | "freeBusyReader") {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE calendars SET access_role=?2 WHERE id=?1 AND deleted_at IS NULL",
            params![calendar_id, role],
        )?;
        Ok(())
    }

    // ---------- calendar default reminders (B8: per-calendar 2-way sync) ----------
    //
    // The two `calendars` columns hold the LAST-PULLED values (the pull path
    // writes them; they are what the push direction compares against). Local
    // edits staged by the calendar-reminders modal live in the settings kv
    // under [`STAGED_CALENDAR_DEFAULTS_PREFIX`] until the sync pushes them.
    // Both sides serialize the core `Reminder` model, so comparisons are typed
    // (`Vec<Reminder>` equality), never string-based.

    /// Store the last-pulled default reminders (timed + all-day) of a calendar
    /// into the existing `default_reminders_json` / `all_day_default_reminders_json`
    /// columns. Canonical core-`Reminder` JSON; a no-op for a missing or
    /// soft-deleted row.
    pub fn set_calendar_default_reminders(
        &self,
        calendar_id: &str,
        default_reminders: &[Reminder],
        all_day_default_reminders: &[Reminder],
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE calendars SET default_reminders_json=?2, all_day_default_reminders_json=?3
             WHERE id=?1 AND deleted_at IS NULL",
            params![
                calendar_id,
                json(&default_reminders)?,
                json(&all_day_default_reminders)?,
            ],
        )?;
        Ok(())
    }

    /// Last-pulled default reminders of a calendar (`None` when the row is
    /// missing or soft-deleted). Empty vecs when never pulled.
    pub fn calendar_default_reminders(
        &self,
        calendar_id: &str,
    ) -> Result<Option<(Vec<Reminder>, Vec<Reminder>)>> {
        let row: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT default_reminders_json, all_day_default_reminders_json
                 FROM calendars WHERE id=?1 AND deleted_at IS NULL",
                params![calendar_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(row.map(|(d, ad)| {
            let d = serde_json::from_str(&d).unwrap_or_default();
            let ad = serde_json::from_str(&ad).unwrap_or_default();
            (d, ad)
        }))
    }

    /// Stage a local edit of a calendar's default reminders (the UI
    /// calendar-reminders modal calls this so the edit reaches the sync push
    /// path). Idempotent: re-staging overwrites the previous marker. The
    /// marker is the sync cycle's trigger — see
    /// `SyncEngine::push_staged_calendar_default_reminders`.
    pub fn stage_calendar_default_reminders(
        &self,
        calendar_id: &str,
        default_reminders: &[Reminder],
        all_day_default_reminders: &[Reminder],
    ) -> Result<()> {
        let value = serde_json::json!({
            "defaultReminders": default_reminders,
            "allDayDefaultReminders": all_day_default_reminders,
        });
        self.set_setting(
            &format!("{STAGED_CALENDAR_DEFAULTS_PREFIX}{calendar_id}"),
            &value.to_string(),
        )
    }

    /// All staged (locally edited, not yet pushed) markers, ordered by
    /// calendar id: `(calendar_id, default_reminders, all_day_default_reminders)`.
    /// Corrupt entries are skipped, not cleared.
    pub fn staged_calendar_default_reminders(
        &self,
    ) -> Result<Vec<(String, Vec<Reminder>, Vec<Reminder>)>> {
        let mut st = self.conn.prepare(&format!(
            "SELECT key, value FROM settings WHERE key LIKE '{}%' ORDER BY key",
            STAGED_CALENDAR_DEFAULTS_PREFIX
        ))?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (key, value) = row?;
            let Some(id) = key.strip_prefix(STAGED_CALENDAR_DEFAULTS_PREFIX) else {
                continue;
            };
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&value) else {
                continue;
            };
            let parse = |field: &str| -> Option<Vec<Reminder>> {
                v.get(field)
                    .and_then(|x| serde_json::from_value::<Vec<Reminder>>(x.clone()).ok())
            };
            let (Some(d), Some(ad)) = (parse("defaultReminders"), parse("allDayDefaultReminders"))
            else {
                continue;
            };
            out.push((id.to_string(), d, ad));
        }
        Ok(out)
    }

    /// Drop the staged marker (after a successful push, or when the staged
    /// values equal the last-pulled ones — nothing to push).
    pub fn clear_staged_calendar_default_reminders(&self, calendar_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM settings WHERE key=?1",
            params![format!("{STAGED_CALENDAR_DEFAULTS_PREFIX}{calendar_id}")],
        )?;
        Ok(())
    }

    pub fn list_calendars(&self, account_ids: Option<&[AccountId]>) -> Result<Vec<Calendar>> {
        let mut sql = String::from(
            "SELECT id, account_id, external_id, summary, description, time_zone, color_id, is_primary, is_selected, provenance, sync_token, etag, deleted_at FROM calendars WHERE deleted_at IS NULL",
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

    /// D34: atomic calendar delete — every event row in the calendar, the
    /// calendar row itself, their outbox ops (event + calendar entities),
    /// the fired/snoozed reminder rows of the removed events and the staged
    /// default-reminders marker, then the FTS rebuild. Explicit cascade in
    /// the spirit of `remove_account` (spec §5.5): no orphan rows survive.
    /// A missing calendar is a no-op (`Ok(())`), so a double confirm or a
    /// racing pull never errors the dialog.
    pub fn remove_calendar(&self, calendar_id: &str) -> Result<()> {
        let account_id: Option<String> = self
            .conn
            .query_row(
                "SELECT account_id FROM calendars WHERE id=?1",
                params![calendar_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(account_id) = account_id else {
            return Ok(());
        };
        // Reminder dedupe keys open with `<account>|<calendar>|` (see
        // `gcalendar_core::reminder_key`); the anchored substr match never
        // touches another calendar's rows even when an id prefixes another.
        let key_prefix = format!("{account_id}|{calendar_id}");
        self.conn.execute(
            "DELETE FROM snoozed_reminders WHERE substr(dedupe_key, 1, length(?1) + 1) = ?1 || '|'",
            params![key_prefix],
        )?;
        self.conn.execute(
            "DELETE FROM fired_reminders WHERE substr(dedupe_key, 1, length(?1) + 1) = ?1 || '|'",
            params![key_prefix],
        )?;
        // staged (not yet pushed) default-reminders marker for this calendar
        self.conn.execute(
            "DELETE FROM settings WHERE key=?1",
            params![format!("{STAGED_CALENDAR_DEFAULTS_PREFIX}{calendar_id}")],
        )?;
        // outbox: ops for the calendar's events (rows still present here)
        // and for the calendar itself, so a deleted push op can never run.
        self.conn.execute(
            "DELETE FROM sync_queue WHERE entity='event' AND entity_id IN (SELECT id FROM events WHERE calendar_id=?1)",
            params![calendar_id],
        )?;
        self.conn.execute(
            "DELETE FROM sync_queue WHERE entity='calendar' AND entity_id=?1",
            params![calendar_id],
        )?;
        self.conn.execute(
            "DELETE FROM events WHERE calendar_id=?1",
            params![calendar_id],
        )?;
        self.conn.execute(
            "DELETE FROM calendars WHERE id=?1",
            params![calendar_id],
        )?;
        self.rebuild_fts()
    }

    /// D34 pending-events guard input: ids with at least one queued op
    /// (`entity='event'`, any live state — `pending`/`in_flight`/`failed`;
    /// `blocked` is dead) for one account, distinct. Same "queued = not
    /// blocked" convention as [`Db::has_pending_op`].
    pub fn pending_event_ids(&self, account_id: &str) -> Result<Vec<String>> {
        let mut st = self.conn.prepare(
            "SELECT DISTINCT entity_id FROM sync_queue
             WHERE account_id=?1 AND entity='event' AND state != 'blocked'",
        )?;
        let rows = st.query_map(params![account_id], |r| r.get(0))?;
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

    // ---------- unified full-text search (the search box path) ----------
    //
    // `search_all` is the single entry point the UI search box uses. It spans
    // all three external-content FTS5 tables (events `summary`/`description`/
    // `location`, tasks `title`/`notes`, calendars `summary`/`description`).
    //
    // How the user query reaches SQLite:
    //   1. FTS5 path — the query is passed verbatim as an FTS5 expression and
    //      matched against each table. This preserves FTS5 semantics (prefix
    //      `term*`, phrases `"a b"`, AND/OR/NOT, unicode61 case + diacritic
    //      folding).
    //   2. LIKE fallback — if the query is *not* a valid FTS5 expression
    //      (SQLite rejects it with "fts5: syntax error" at statement step, not
    //      at prepare), the whole query is re-run as a `LIKE` substring match:
    //      every whitespace-separated word must appear in at least one indexed
    //      column of a row, words ANDed together, ASCII case-insensitive.
    //      This is what keeps a stray `a AND` or bare `(` from erroring.
    //
    // Ranking (BM25 is FTS5's default `rank`; lower is a better match):
    //   * multi-token queries (2+ whitespace-separated words) are ordered by
    //     `rank` within each table, so a row repeating the term outranks one
    //     that mentions it once;
    //   * a single-token query is a simple match and is ordered by base-table
    //     `rowid` (stable insertion order), because a single term carries no
    //     meaningful BM25 discrimination.
    // The three per-table, already-ordered lists are then merged round-robin
    // so a top hit of each entity type surfaces before a second hit of any
    // single type, and the merged list is truncated to `limit`.

    /// Full-text search over events, tasks and calendars. See the module note
    /// above for the FTS5 / LIKE-fallback / ranking contract.
    ///
    /// `account` scopes results to a single account (FR-15: the palette must not
    /// leak another account's data); `None` searches every account.
    ///
    /// Empty or whitespace-only queries return an empty vec (they are not
    /// valid FTS5 expressions and there is nothing to `LIKE` on either).
    pub fn search_all(&self, query: &str, account: Option<&str>, limit: usize) -> Result<Vec<SearchHit>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(vec![]);
        }
        // 2+ whitespace-separated words → rank-ordered (BM25); a lone word is a
        // simple match ordered by insertion (rowid).
        let by_rank = trimmed.split_whitespace().count() >= 2;
        let raw = match self.search_all_fts(trimmed, limit, by_rank) {
            Ok(hits) => hits,
            // Not a valid FTS5 expression → fall back to LIKE so the search box
            // still returns something sane instead of surfacing a raw error.
            Err(rusqlite::Error::SqliteFailure(_, msg))
                if msg.as_deref().map_or(false, |m| m.contains("fts5: syntax error")) =>
            {
                self.search_all_like(trimmed, limit)?
            }
            Err(e) => return Err(e.into()),
        };
        Ok(apply_account_filter(raw, account))
    }

    /// The FTS5 path of [`search_all`]: one `MATCH` per indexed table, each
    /// joined back to its base table to drop soft-deleted rows. Propagates the
    /// raw rusqlite error so the caller can detect an FTS5 "syntax error" and
    /// fall back to [`Db::search_all_like`].
    fn search_all_fts(
        &self,
        query: &str,
        limit: usize,
        by_rank: bool,
    ) -> std::result::Result<Vec<SearchHit>, rusqlite::Error> {
        let lim = limit as i64;

        // Events: summary / description / location.
        let ev_order = if by_rank { "f.rank" } else { "e.rowid" };
        let ev_sql = format!(
            "SELECT e.id, e.account_id, e.calendar_id, e.external_id, e.source_key, e.summary, e.description, e.location, e.start, e.end, e.all_day, e.start_tz, e.end_tz, e.rrule, e.exdate_json, e.rdate_json, e.recurring_event_id, e.original_start_time, e.reminder_json, e.attendee_json, e.organizer, e.conference_json, e.status, e.visibility, e.color_id, e.etag, e.deleted_at
             FROM events_fts f JOIN events e ON e.rowid=f.rowid
             WHERE events_fts MATCH ?1 AND e.deleted_at IS NULL
             ORDER BY {ev_order} LIMIT ?2"
        );
        let mut ev_st = self.conn.prepare(&ev_sql)?;
        let ev_hits: Vec<SearchHit> = ev_st
            .query_map(params![query, lim], map_event)?
            .collect::<std::result::Result<Vec<Event>, _>>()?
            .into_iter()
            .map(SearchHit::Event)
            .collect();

        // Tasks: title / notes.
        let tk_order = if by_rank { "f.rank" } else { "t.rowid" };
        let tk_sql = format!(
            "SELECT t.id, t.account_id, t.task_list_id, t.external_id, t.title, t.notes, t.status, t.due, t.parent_task_id, t.position, t.etag, t.deleted_at
             FROM tasks_fts f JOIN tasks t ON t.rowid=f.rowid
             WHERE tasks_fts MATCH ?1 AND t.deleted_at IS NULL
             ORDER BY {tk_order} LIMIT ?2"
        );
        let mut tk_st = self.conn.prepare(&tk_sql)?;
        let tk_hits: Vec<SearchHit> = tk_st
            .query_map(params![query, lim], map_task)?
            .collect::<std::result::Result<Vec<Task>, _>>()?
            .into_iter()
            .map(SearchHit::Task)
            .collect();

        // Calendars: summary.
        let cal_order = if by_rank { "f.rank" } else { "c.rowid" };
        let cal_sql = format!(
            "SELECT c.id, c.account_id, c.external_id, c.summary, c.description, c.time_zone, c.color_id, c.is_primary, c.is_selected, c.provenance, c.sync_token, c.etag, c.deleted_at
             FROM calendars_fts f JOIN calendars c ON c.rowid=f.rowid
             WHERE calendars_fts MATCH ?1 AND c.deleted_at IS NULL
             ORDER BY {cal_order} LIMIT ?2"
        );
        let mut cal_st = self.conn.prepare(&cal_sql)?;
        let cal_hits: Vec<SearchHit> = cal_st
            .query_map(params![query, lim], map_calendar)?
            .collect::<std::result::Result<Vec<Calendar>, _>>()?
            .into_iter()
            .map(SearchHit::Calendar)
            .collect();

        Ok(interleave_round_robin(vec![ev_hits, tk_hits, cal_hits], limit))
    }

    /// The `LIKE` fallback of [`search_all`], used when the query is not valid
    /// FTS5 syntax. For each base table, every whitespace-separated word must
    /// appear (ASCII case-insensitive substring) in at least one of its indexed
    /// columns; words are ANDed together. Ordered by base `rowid`.
    fn search_all_like(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let words: Vec<String> = query
            .split_whitespace()
            .map(|w| format!("%{}%", escape_like(w)))
            .collect();
        if words.is_empty() {
            return Ok(vec![]);
        }

        let (ev_sql, ev_binds) = like_select(
            "e.id, e.account_id, e.calendar_id, e.external_id, e.source_key, e.summary, e.description, e.location, e.start, e.end, e.all_day, e.start_tz, e.end_tz, e.rrule, e.exdate_json, e.rdate_json, e.recurring_event_id, e.original_start_time, e.reminder_json, e.attendee_json, e.organizer, e.conference_json, e.status, e.visibility, e.color_id, e.etag, e.deleted_at",
            "e",
            "events",
            &["summary", "description", "location"],
            &words,
            limit as i64,
        );
        let ev_hits: Vec<SearchHit> = self
            .conn
            .prepare(&ev_sql)?
            .query_map(rusqlite::params_from_iter(ev_binds.iter()), map_event)?
            .collect::<std::result::Result<Vec<Event>, _>>()?
            .into_iter()
            .map(SearchHit::Event)
            .collect();

        let (tk_sql, tk_binds) = like_select(
            "t.id, t.account_id, t.task_list_id, t.external_id, t.title, t.notes, t.status, t.due, t.parent_task_id, t.position, t.etag, t.deleted_at",
            "t",
            "tasks",
            &["title", "notes"],
            &words,
            limit as i64,
        );
        let tk_hits: Vec<SearchHit> = self
            .conn
            .prepare(&tk_sql)?
            .query_map(rusqlite::params_from_iter(tk_binds.iter()), map_task)?
            .collect::<std::result::Result<Vec<Task>, _>>()?
            .into_iter()
            .map(SearchHit::Task)
            .collect();

        let (cal_sql, cal_binds) = like_select(
            "c.id, c.account_id, c.external_id, c.summary, c.description, c.time_zone, c.color_id, c.is_primary, c.is_selected, c.provenance, c.sync_token, c.etag, c.deleted_at",
            "c",
            "calendars",
            &["summary", "description"],
            &words,
            limit as i64,
        );
        let cal_hits: Vec<SearchHit> = self
            .conn
            .prepare(&cal_sql)?
            .query_map(rusqlite::params_from_iter(cal_binds.iter()), map_calendar)?
            .collect::<std::result::Result<Vec<Calendar>, _>>()?
            .into_iter()
            .map(SearchHit::Calendar)
            .collect();

        Ok(interleave_round_robin(vec![ev_hits, tk_hits, cal_hits], limit))
    }

    // ---------- saved searches (0.4.0) ----------

    /// All saved searches, oldest first (creation order).
    pub fn list_saved_searches(&self) -> Result<Vec<SavedSearch>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, query, filter_json, created_at
             FROM saved_searches ORDER BY created_at, id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(SavedSearch {
                id: r.get(0)?,
                name: r.get(1)?,
                query: r.get(2)?,
                filter_json: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Persist a named (query, filter) snapshot. The id is generated here
    /// (millisecond timestamp — the store has no UUID dependency; a user
    /// saving two searches in the same millisecond is out of scope) and
    /// returned so the caller can target the delete.
    pub fn add_saved_search(&self, name: &str, query: &str, filter_json: &str) -> Result<String> {
        let now = Utc::now();
        let id = format!("ss-{}", now.timestamp_millis());
        self.conn.execute(
            "INSERT INTO saved_searches(id, name, query, filter_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, name, query, filter_json, iso(&now)],
        )?;
        Ok(id)
    }

    /// Delete a saved search by id (no-op when the id is unknown — the
    /// palette's ✕ can race a list refresh).
    pub fn delete_saved_search(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM saved_searches WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---------- event templates (0.5.1) ----------

    /// All event templates, oldest first (creation order).
    pub fn list_event_templates(&self) -> Result<Vec<EventTemplate>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, title, description, location, duration_minutes, color_id, calendar_id, recurrence, reminders_json
             FROM event_templates ORDER BY created_at, id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(EventTemplate {
                id: r.get(0)?,
                name: r.get(1)?,
                title: r.get(2)?,
                description: r.get(3)?,
                location: r.get(4)?,
                duration_minutes: r.get(5)?,
                color_id: r.get(6)?,
                calendar_id: r.get(7)?,
                recurrence: r.get(8)?,
                reminders_json: r.get(9)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Persist a template (an empty `id` field — the store generates one,
    /// millisecond timestamp with an `et-` prefix, the same convention as
    /// the `saved_searches` ids) and return it so the caller can target the
    /// delete.
    pub fn add_event_template(&self, t: &EventTemplate) -> Result<String> {
        let now = Utc::now();
        let id = format!("et-{}", now.timestamp_millis());
        self.conn.execute(
            "INSERT INTO event_templates(id, name, title, description, location, duration_minutes, color_id, calendar_id, recurrence, reminders_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                t.name,
                t.title,
                t.description,
                t.location,
                t.duration_minutes,
                t.color_id,
                t.calendar_id,
                t.recurrence,
                t.reminders_json,
                iso(&now),
            ],
        )?;
        Ok(id)
    }

    /// 0.15.0: re-insert a template under its *existing* id (the undo path of
    /// the template-delete toast). Unlike [`Db::add_event_template`] — which
    /// mints a fresh millisecond id for brand-new rows — this keeps the
    /// deleted row's id so the restored template is byte-identical to the
    /// one that was removed (`INSERT OR REPLACE`, `created_at` re-stamped).
    pub fn upsert_event_template(&self, t: &EventTemplate) -> Result<()> {
        debug_assert!(!t.id.is_empty(), "upsert keeps the stored id");
        let now = Utc::now();
        self.conn.execute(
            "INSERT OR REPLACE INTO event_templates(id, name, title, description, location, duration_minutes, color_id, calendar_id, recurrence, reminders_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                t.id,
                t.name,
                t.title,
                t.description,
                t.location,
                t.duration_minutes,
                t.color_id,
                t.calendar_id,
                t.recurrence,
                t.reminders_json,
                iso(&now),
            ],
        )?;
        Ok(())
    }

    /// Delete a template by id (no-op when the id is unknown — mirrors
    /// [`Db::delete_saved_search`]).
    pub fn delete_event_template(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM event_templates WHERE id = ?1", params![id])?;
        Ok(())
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

    /// Total outbox rows still awaiting sync across all accounts: `pending`
    /// plus `failed` (retried by the backoff ladder). `in_flight`/`blocked`
    /// are excluded. Feeds the topbar sync-state chip (task D4); uses the
    /// `(state, seq)` index.
    pub fn pending_sync_count(&self) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM sync_queue WHERE state IN ('pending','failed')",
            [],
            |r| r.get(0),
        )?)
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

    // ---------- sync issues (0.19.0) ----------

    /// Record (or refresh) a pull failure for one target. Re-recording the
    /// same (account, scope, target) keeps `first_seen` and updates
    /// `message` + `last_seen` — the UI shows how long a target has been
    /// failing. Best-effort by contract: sync callers ignore the result.
    pub fn record_sync_issue(
        &self,
        account_id: &str,
        scope: &str,
        target_id: &str,
        message: &str,
        now: DateTime<Utc>,
    ) -> Result<()> {
        let now_s = now.to_rfc3339();
        self.conn.execute(
            "INSERT INTO sync_issues(account_id, scope, target_id, message, first_seen, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(account_id, scope, target_id) DO UPDATE SET
               message = excluded.message,
               last_seen = excluded.last_seen",
            params![account_id, scope, target_id, message, now_s],
        )?;
        Ok(())
    }

    /// All issue rows, newest failure first; `Some(account)` filters to one
    /// account. Drives the sidebar's per-account warning chip.
    pub fn list_sync_issues(&self, account_id: Option<&str>) -> Result<Vec<SyncIssue>> {
        let mut st = self.conn.prepare(
            "SELECT account_id, scope, target_id, message, first_seen, last_seen
             FROM sync_issues
             WHERE (?1 IS NULL OR account_id = ?1)
             ORDER BY last_seen DESC, account_id, scope, target_id",
        )?;
        let rows = st.query_map(params![account_id], |r| {
            Ok(SyncIssue {
                account_id: r.get(0)?,
                scope: r.get(1)?,
                target_id: r.get(2)?,
                message: r.get(3)?,
                first_seen: r.get(4)?,
                last_seen: r.get(5)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Drop one issue row — called when a previously failing target succeeds
    /// again (or is dropped as remotely gone).
    pub fn clear_sync_issue(&self, account_id: &str, scope: &str, target_id: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM sync_issues WHERE account_id=?1 AND scope=?2 AND target_id=?3",
            params![account_id, scope, target_id],
        )?;
        Ok(())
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

    /// Newest-first reader with a cap (0.4.1 conflicts panel): same rows as
    /// [`Db::list_conflicts`], ordered by `created_at` DESC and limited.
    pub fn list_conflicts_limit(&self, limit: usize) -> Result<Vec<gcalendar_core::policy::ConflictRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, account_id, entity, reason, local_json, remote_json, created_at, expires_at
             FROM sync_conflicts ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = st.query_map([limit as i64], |r| {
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

    /// Clear the legacy V2 fired flag for `dedupe_key` (used when a snoozed
    /// occurrence is held back so it can fire again once the snooze elapses).
    pub fn clear_reminder_fired(&self, dedupe_key: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM fired_reminders WHERE dedupe_key=?1",
            params![dedupe_key],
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

    // ---------- 0.5.0 reminder notification state ----------
    // `reminder_notifications` is the persisted state the in-app due-reminder
    // scan reads (already shown + snooze window) and writes. One row per
    // dedupe key; `shown_at` NULL = not yet shown, `snoozed_until` NULL = no
    // active snooze.

    /// Every persisted reminder-notification row, as `(dedupe_key, shown,
    /// snoozed_until)` — the input shape the pure `scan_due` scan expects.
    pub fn reminder_notification_state(
        &self,
    ) -> Result<Vec<(String, bool, Option<DateTime<Utc>>)>> {
        let mut st = self.conn.prepare(
            "SELECT dedupe_key, shown_at IS NOT NULL, snoozed_until              FROM reminder_notifications",
        )?;
        let rows = st.query_map([], |r| {
            let key: String = r.get(0)?;
            let shown: i64 = r.get(1)?;
            let until: Option<String> = r.get(2)?;
            Ok((key, shown != 0, until.map(|s| parse(&s))))
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Record a reminder occurrence as shown (restart-safe: the next scan
    /// skips it). Keeps any stored snooze `until` row untouched.
    pub fn mark_notification_shown(&self, dedupe_key: &str, at: DateTime<Utc>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reminder_notifications(dedupe_key, shown_at) VALUES(?1, ?2)              ON CONFLICT(dedupe_key) DO UPDATE SET shown_at=excluded.shown_at",
            params![dedupe_key, iso(&at)],
        )?;
        Ok(())
    }

    /// Snooze a reminder occurrence until `until`: the scan skips it while
    /// `until > now` and fires it again once the snooze elapses.
    pub fn snooze_notification(&self, dedupe_key: &str, until: DateTime<Utc>) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reminder_notifications(dedupe_key, snoozed_until) VALUES(?1, ?2)              ON CONFLICT(dedupe_key) DO UPDATE SET snoozed_until=excluded.snoozed_until",
            params![dedupe_key, iso(&until)],
        )?;
        Ok(())
    }

    /// Clear an elapsed snooze row for `dedupe_key` (the occurrence stays
    /// shown/not-shown as recorded; only `snoozed_until` is dropped).
    pub fn clear_notification_snooze(&self, dedupe_key: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE reminder_notifications SET snoozed_until=NULL WHERE dedupe_key=?1",
            params![dedupe_key],
        )?;
        Ok(())
    }

    /// Clear the `shown_at` flag for `dedupe_key` so an occurrence that was
    /// snoozed fires again once its snooze window elapses.
    pub fn clear_notification_shown(&self, dedupe_key: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE reminder_notifications SET shown_at=NULL WHERE dedupe_key=?1",
            params![dedupe_key],
        )?;
        Ok(())
    }
}

// ---------- search helpers ----------

/// Escape a substring for a `LIKE` predicate: `%`, `_` and the escape
/// character `\` must be quoted with a leading backslash so they match
/// literally. The SQL uses `ESCAPE '\'`.
fn escape_like(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if ch == '%' || ch == '_' || ch == '\\' {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Build one table's `LIKE` fallback `SELECT` plus its bound parameter list.
///
/// Every word (already wrapped as `%word%`) must appear in at least one of
/// `columns`; words are ANDed together, columns ORed. `ESCAPE '\'` makes
/// [`escape_like`] meaningful. Results are ordered by base `rowid` and capped
/// at `limit`.
fn like_select(
    columns: &str,
    alias: &str,
    table: &str,
    indexed: &[&str],
    words: &[String],
    limit: i64,
) -> (String, Vec<rusqlite::types::Value>) {
    let mut cond = String::new();
    let mut binds: Vec<rusqlite::types::Value> = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            cond.push_str(" AND ");
        }
        cond.push('(');
        for (j, col) in indexed.iter().enumerate() {
            if j > 0 {
                cond.push_str(" OR ");
            }
            cond.push_str(&format!(
                "lower({alias}.{col}) LIKE ?{} ESCAPE '\\'",
                binds.len() + 1
            ));
            // The column is lowercased, so the pattern must be too (ASCII
            // case-insensitive match). `%` and the `\` escape are ASCII and
            // survive `to_lowercase` unchanged.
            binds.push(rusqlite::types::Value::Text(w.to_lowercase()));
        }
        cond.push(')');
    }
    let sql = format!(
        "SELECT {columns} FROM {table} {alias}
         WHERE {alias}.deleted_at IS NULL AND {cond}
         ORDER BY {alias}.rowid LIMIT ?{}",
        binds.len() + 1
    );
    binds.push(rusqlite::types::Value::Integer(limit));
    (sql, binds)
}

/// Merge the per-table, already-ordered hit lists round-robin: the first event,
/// first task, first calendar, then the second of each that remains, and so on.
/// This keeps one hit of each entity type visible before a second hit of any
/// single type, and truncates to `limit`. Per-table order (rank/rowid) is
/// preserved by taking from the front of each list.
fn interleave_round_robin(lists: Vec<Vec<SearchHit>>, limit: usize) -> Vec<SearchHit> {
    if limit == 0 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(limit.min(lists.iter().map(Vec::len).sum::<usize>()));
    let mut idx = vec![0usize; lists.len()];
    while out.len() < limit {
        let mut appended = false;
        for (i, list) in lists.iter().enumerate() {
            if out.len() >= limit {
                break;
            }
            if idx[i] < list.len() {
                out.push(list[idx[i]].clone());
                idx[i] += 1;
                appended = true;
            }
        }
        if !appended {
            break;
        }
    }
    out
}

/// Keep only hits owned by `account`; `None` keeps everything. Applied after
/// the per-table FTS/LIKE queries (FR-15 account scoping).
fn apply_account_filter(hits: Vec<SearchHit>, account: Option<&str>) -> Vec<SearchHit> {
    match account {
        Some(a) => hits.into_iter().filter(|h| h.account_id() == a).collect(),
        None => hits,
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
        Visibility::Confidential => "confidential",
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
        description: r.get(4)?,
        time_zone: r.get(5)?,
        // D33: the palette slot is stored as TEXT (the column predates the
        // model field); unparsable or out-of-range values read back as None.
        color_id: r
            .get::<_, Option<String>>(6)?
            .as_deref()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .filter(|n| (1..=11).contains(n)),
        is_primary: r.get::<_, i64>(7)? != 0,
        is_selected: r.get::<_, i64>(8)? != 0,
        provenance: match r.get::<_, String>(9)?.as_str() {
            "demo" => Provenance::Demo,
            "local" => Provenance::Local,
            _ => Provenance::Google,
        },
        sync_token: r.get(10)?,
        etag: r.get(11)?,
        deleted_at: r.get::<_, Option<String>>(12)?.map(|s| parse(&s)),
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
            description: None,
            time_zone: Some("Europe/Kyiv".into()),
            color_id: None,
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
    fn duplicate_event_produces_an_independent_copy() {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        let src = Event {
            rrule: Some("FREQ=WEEKLY;BYDAY=MO".into()),
            ..ev("e1", "c1", "a1")
        };
        db.upsert_event(&src).unwrap();

        let copy = gcalendar_core::recurrence::duplicate_event(&src, "local-copy-1", "(copy)");
        db.upsert_event(&copy).unwrap();

        // both rows exist; the copy is shifted by one week (weekly rule),
        // the original is untouched
        let from = Utc.with_ymd_and_hms(2026, 12, 15, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 22, 23, 59, 0).unwrap();
        let both = db.list_events(Some(&["a1".to_string()]), from, to).unwrap();
        assert_eq!(both.len(), 2);
        let orig = both.iter().find(|e| e.id == "e1").unwrap();
        let dup = both.iter().find(|e| e.id == "local-copy-1").unwrap();
        assert_eq!(dup.summary, "Ee1 (copy)");
        assert!(dup.external_id.is_none());
        assert_eq!(dup.rrule, Some("FREQ=WEEKLY;BYDAY=MO".into()));
        assert_eq!(dup.start, src.start + chrono::Duration::days(7));
        assert_eq!(dup.end - dup.start, src.end - src.start);
        assert_eq!(dup.reminders.len(), 1);
        assert_eq!(dup.reminders[0].amount, 5);
        assert_eq!(orig.start, src.start);
        assert_eq!(orig.summary, "Ee1");
        assert_eq!(orig.external_id.as_deref(), Some("g-e1"));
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

        // 0.5.3: backup_to is the versioned JSON snapshot for BOTH store
        // kinds (file-backed and in-memory — one shape, no VACUUM sidecar).
        let dir = std::env::temp_dir();
        let json_dst = dir.join(format!("gcal-db-lib-backup-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&json_dst);
        let sum = db.backup_to(json_dst.to_string_lossy().as_ref()).unwrap();
        assert_eq!(sum.version, CURRENT_SCHEMA_VERSION);
        assert_eq!(sum.tables.len(), BACKUP_TABLES.len());
        assert_eq!(sum.tables["events"], 1);
        assert_eq!(sum.tables["tasks"], 1);
        assert_eq!(sum.tables["saved_searches"], 0);
        let doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&json_dst).unwrap()).unwrap();
        assert_eq!(doc["version"], CURRENT_SCHEMA_VERSION);
        assert_eq!(doc["tables"]["accounts"].as_array().unwrap().len(), 1);

        let mut fdb = Db::open_in_memory().unwrap();
        let rs = fdb.restore_from(json_dst.to_string_lossy().as_ref()).unwrap();
        assert_eq!(rs.version, CURRENT_SCHEMA_VERSION);
        assert_eq!(rs.tables["events"], 1);
        assert_eq!(fdb.list_accounts().unwrap().len(), 1);
        assert_eq!(
            fdb.list_events(None, dt(0, 0), dt(23, 59)).unwrap()[0].summary,
            "Ee1"
        );
        let _ = std::fs::remove_file(&json_dst);
    }

    // ---- 0.5.3: backup/restore round-trip + tolerance paths ----

    fn seeded_backup_db() -> Db {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        db.upsert_event(&ev("e1", "c1", "a1")).unwrap();
        db.upsert_task_list(&TaskList {
            id: "tl1".into(),
            account_id: "a1".into(),
            external_id: None,
            title: "Work".into(),
            etag: None,
            deleted_at: None,
        })
        .unwrap();
        db.put_conflict(&gcalendar_core::policy::ConflictRecord {
            id: "cf1".into(),
            account_id: "a1".into(),
            entity: "event:e1".into(),
            reason: "diverged".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: dt(8, 0),
            expires_at: dt(8, 0) + chrono::Duration::days(30),
        })
        .unwrap();
        db.set_setting("ui_locale", "de").unwrap();
        db
    }

    fn temp_backup_path(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("gcal-db-{tag}-{}.json", std::process::id()))
    }

    #[test]
    fn backup_restore_roundtrip_fresh_in_memory() {
        let src = seeded_backup_db();
        let file = temp_backup_path("roundtrip");
        let _ = std::fs::remove_file(&file);
        let sum = src.backup_to(file.to_string_lossy().as_ref()).unwrap();
        assert_eq!(sum.version, CURRENT_SCHEMA_VERSION);

        // A fresh in-memory store (all tables empty) restored from the file
        // ends up row-identical on the listed read APIs.
        let mut dst = Db::open_in_memory().unwrap();
        let rs = dst.restore_from(file.to_string_lossy().as_ref()).unwrap();
        assert_eq!(rs.version, CURRENT_SCHEMA_VERSION);
        assert_eq!(rs.skipped_unknown_tables, 0);
        assert_eq!(rs.tables["events"], 1);
        assert_eq!(rs.tables["settings"], 2); // ui_locale + _schema_version
        assert_eq!(dst.list_accounts().unwrap().len(), 1);
        assert_eq!(dst.list_calendars(None).unwrap().len(), 1);
        assert_eq!(
            dst.list_events(None, dt(0, 0), dt(23, 59)).unwrap()[0].summary,
            "Ee1"
        );
        assert_eq!(dst.list_task_lists(None).unwrap().len(), 1);
        assert_eq!(dst.list_conflicts(None).unwrap().len(), 1);
        assert_eq!(dst.setting("ui_locale").unwrap().as_deref(), Some("de"));
        // the schema marker was pinned to the CURRENT shape by the restore
        assert_eq!(
            dst.setting("_schema_version").unwrap().as_deref(),
            Some(CURRENT_SCHEMA_VERSION.to_string().as_str())
        );
        // FTS was rebuilt from the restored rows
        assert_eq!(dst.search_events("Ee1", 10).unwrap().len(), 1);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn restore_accepts_one_step_older_file() {
        let src = seeded_backup_db();
        let file = temp_backup_path("old-version");
        let _ = std::fs::remove_file(&file);
        src.backup_to(file.to_string_lossy().as_ref()).unwrap();
        // Age the document by one schema step: v(N-1) carried no
        // saved_searches table (the 0.4.0 V4→V5 addition), so drop it.
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        doc["version"] = serde_json::json!(CURRENT_SCHEMA_VERSION - 1);
        doc["tables"].as_object_mut().unwrap().remove("saved_searches");
        std::fs::write(&file, serde_json::to_string(&doc).unwrap()).unwrap();

        let mut dst = Db::open_in_memory().unwrap();
        let rs = dst.restore_from(file.to_string_lossy().as_ref()).unwrap();
        assert_eq!(rs.version, CURRENT_SCHEMA_VERSION - 1);
        assert_eq!(rs.skipped_unknown_tables, 0);
        // rows of every table that existed at v(N-1) landed
        assert_eq!(dst.list_accounts().unwrap().len(), 1);
        assert_eq!(dst.list_conflicts(None).unwrap().len(), 1);
        // and the store was re-pinned to the current shape
        assert_eq!(
            dst.setting("_schema_version").unwrap().as_deref(),
            Some(CURRENT_SCHEMA_VERSION.to_string().as_str())
        );
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn restore_rejects_version_two_steps_away() {
        let src = seeded_backup_db();
        let file = temp_backup_path("version-gap");
        let _ = std::fs::remove_file(&file);
        src.backup_to(file.to_string_lossy().as_ref()).unwrap();
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        doc["version"] = serde_json::json!(CURRENT_SCHEMA_VERSION - 2);
        std::fs::write(&file, serde_json::to_string(&doc).unwrap()).unwrap();

        let mut dst = Db::open_in_memory().unwrap();
        let err = dst.restore_from(file.to_string_lossy().as_ref()).unwrap_err();
        assert_eq!(err.to_string(), "backup.version_mismatch");
        // nothing was touched
        assert!(dst.list_accounts().unwrap().is_empty());
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn restore_skips_unknown_tables_with_a_count() {
        let src = seeded_backup_db();
        let file = temp_backup_path("unknown-tables");
        let _ = std::fs::remove_file(&file);
        src.backup_to(file.to_string_lossy().as_ref()).unwrap();
        let mut doc: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        // Keep the parent rows (accounts / calendars) so the FK-enforced
        // restore of `events` succeeds; add unknown tables alongside.
        let mut tables = doc["tables"].as_object().unwrap().clone();
        tables.insert("future_widget".into(), serde_json::json!([ { "id": "w1" } ]));
        tables.insert("events_fts".into(), serde_json::json!([ { "rowid": 1 } ]));
        doc["tables"] = serde_json::Value::Object(tables);
        std::fs::write(&file, serde_json::to_string(&doc).unwrap()).unwrap();

        let mut dst = Db::open_in_memory().unwrap();
        let rs = dst.restore_from(file.to_string_lossy().as_ref()).unwrap();
        // future_widget + events_fts are both unknown to this schema
        assert_eq!(rs.skipped_unknown_tables, 2);
        assert_eq!(rs.tables["events"], 1);
        assert_eq!(dst.list_events(None, dt(0, 0), dt(23, 59)).unwrap().len(), 1);
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn restore_rejects_corrupt_json() {
        let file = temp_backup_path("corrupt");
        std::fs::write(&file, b"{ not a backup").unwrap();
        let mut db = Db::open_in_memory().unwrap();
        assert_eq!(
            db.restore_from(file.to_string_lossy().as_ref())
                .unwrap_err()
                .to_string(),
            "backup.corrupt"
        );
        // a valid JSON document without the version field is corrupt too
        std::fs::write(&file, b"{ \"tables\": {} }").unwrap();
        assert_eq!(
            db.restore_from(file.to_string_lossy().as_ref())
                .unwrap_err()
                .to_string(),
            "backup.corrupt"
        );
        let _ = std::fs::remove_file(&file);
    }

    #[test]
    fn inspect_backup_counts_without_mutating() {
        let src = seeded_backup_db();
        let file = temp_backup_path("inspect");
        let _ = std::fs::remove_file(&file);
        src.backup_to(file.to_string_lossy().as_ref()).unwrap();

        let db = Db::open_in_memory().unwrap();
        let insp = db.inspect_backup(file.to_string_lossy().as_ref()).unwrap();
        assert_eq!(insp.version, CURRENT_SCHEMA_VERSION);
        assert_eq!(insp.unknown_tables, 0);
        assert!(insp.row_total >= 4); // account + calendar + event + settings rows
        // inspect is read-only: the store is still empty
        assert!(db.list_accounts().unwrap().is_empty());
        let _ = std::fs::remove_file(&file);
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
    fn remove_calendar_cascades_and_spares_neighbors() {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        let mut other = cal();
        other.id = "c2".into();
        other.external_id = Some("ext2".into());
        other.is_primary = false;
        db.upsert_calendar(&other).unwrap();
        db.upsert_event(&ev("e1", "c1", "a1")).unwrap();
        db.upsert_event(&ev("e2", "c2", "a1")).unwrap();
        // outbox: an op per event, a calendar op for c1, an unrelated task op
        db.enqueue("a1", "event", "e1", "insert", "k1", None, None, 0).unwrap();
        db.enqueue("a1", "event", "e2", "update", "k2", None, None, 0).unwrap();
        db.enqueue("a1", "calendar", "c1", "delete", "k3", None, None, 0).unwrap();
        db.enqueue("a1", "task", "t1", "update", "k4", None, None, 0).unwrap();
        // fired + snoozed rows under each calendar's reminder-key prefix
        let key1 = gcalendar_core::policy::reminder_key("a1", "c1", "e1", dt(9, 0), 0);
        let key2 = gcalendar_core::policy::reminder_key("a1", "c2", "e2", dt(9, 0), 0);
        db.mark_reminder_fired(&key1).unwrap();
        db.set_snooze(&key1, dt(23, 59)).unwrap();
        db.mark_reminder_fired(&key2).unwrap();
        let empty: Vec<Reminder> = vec![];
        db.stage_calendar_default_reminders("c1", &empty, &empty).unwrap();
        db.stage_calendar_default_reminders("c2", &empty, &empty).unwrap();

        db.remove_calendar("c1").unwrap();

        // the calendar and its events are gone; the neighbor stays
        let cals = db.list_calendars(None).unwrap();
        assert!(cals.iter().all(|c| c.id != "c1"));
        assert!(cals.iter().any(|c| c.id == "c2"));
        let events = db.list_events(None, dt(0, 0), dt(23, 59)).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "e2");
        // c1's queued ops (event + calendar) left with it; the others stay
        assert!(!db.has_pending_op("a1", "event", "e1").unwrap());
        assert!(!db.has_pending_op("a1", "calendar", "c1").unwrap());
        assert!(db.has_pending_op("a1", "event", "e2").unwrap());
        assert!(db.has_pending_op("a1", "task", "t1").unwrap());
        // reminder rows: the c1 prefix is purged, the c2 prefix is intact
        assert!(!db.is_reminder_fired(&key1).unwrap());
        assert!(db.snooze_until(&key1).unwrap().is_none());
        assert!(db.is_reminder_fired(&key2).unwrap());
        // staged default-reminders marker purged for c1 only
        let staged = db.staged_calendar_default_reminders().unwrap();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0].0, "c2");
        // the D34 guard input follows the surviving queue
        assert_eq!(db.pending_event_ids("a1").unwrap(), vec!["e2".to_string()]);
        // a missing calendar is a no-op, not an error
        db.remove_calendar("nope").unwrap();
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

    // ---- B9: calendars.access_role accessor (no schema change) ----

    #[test]
    fn calendar_access_role_roundtrip_and_guards() {
        let db = open();
        db.upsert_calendar(&cal()).unwrap();
        // fresh rows default to 'owner' (schema default, model has no field)
        assert_eq!(db.calendar_access_role("c1").unwrap().as_deref(), Some("owner"));
        // reader stored → guest-safe gate input
        db.set_calendar_access_role("c1", Some("reader")).unwrap();
        assert_eq!(db.calendar_access_role("c1").unwrap().as_deref(), Some("reader"));
        // only the four CHECK-constrained values are written; junk is ignored
        db.set_calendar_access_role("c1", Some("root")).unwrap();
        assert_eq!(db.calendar_access_role("c1").unwrap().as_deref(), Some("reader"));
        db.set_calendar_access_role("c1", None).unwrap();
        assert_eq!(db.calendar_access_role("c1").unwrap().as_deref(), Some("reader"));
        // missing row → None (no error)
        assert_eq!(db.calendar_access_role("ghost").unwrap(), None);
        db.set_calendar_access_role("ghost", Some("owner")).unwrap(); // no-op
        assert_eq!(db.calendar_access_role("ghost").unwrap(), None);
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
    fn conflict_list_limit_returns_newest_first() {
        let db = open();
        for (id, day) in [("k1", 1), ("k2", 5), ("k3", 3)] {
            let rec = gcalendar_core::policy::ConflictRecord {
                id: id.into(),
                account_id: "a1".into(),
                entity: format!("event:{id}"),
                reason: "both changed".into(),
                local_json: "{}".into(),
                remote_json: "{}".into(),
                created_at: dt(day, 0),
                expires_at: dt(day, 0) + chrono::Duration::days(30),
            };
            db.put_conflict(&rec).unwrap();
        }
        let all = db.list_conflicts(None).unwrap();
        assert_eq!(all.len(), 3);
        let top2 = db.list_conflicts_limit(2).unwrap();
        assert_eq!(top2.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["k2", "k3"]);
        assert_eq!(db.list_conflicts_limit(0).unwrap().len(), 0);
        assert_eq!(db.list_conflicts_limit(99).unwrap().len(), 3);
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
        // D33: V1 lands straight at the current shape (V7) — the FTS batch
        // above already creates the description-widened calendars_fts, and
        // the explicit batches add reminder_notifications + event_templates
        // + sync_issues.
        assert_eq!(db.schema_version().unwrap(), 7);
        let accs = db.list_accounts().unwrap();
        assert!(accs.iter().any(|a| a.id == "google-1"));
        let evs = db.list_events(None, dt(0, 0), dt(23, 59)).unwrap();
        assert_eq!(evs.len(), 1); // count preserved
        assert_eq!(evs[0].account_id, "google-1");
    }

    #[test]
    fn v3_to_v4_migration_adds_description_and_reindexes_fts() {
        // Build a V3-shaped DB by hand (no `calendars.description`,
        // summary-only calendars_fts), then migrate.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO settings(key,value) VALUES('_schema_version','3');
             CREATE TABLE accounts (id TEXT PRIMARY KEY, provider TEXT NOT NULL DEFAULT 'google', account_email TEXT NOT NULL, display_name TEXT, is_primary INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, revoked_at TEXT);
             INSERT INTO accounts(id, account_email, is_primary, status, created_at, updated_at) VALUES ('a1','u@example.com',1,'connected','2026-12-15T09:00:00Z','2026-12-15T09:00:00Z');
             CREATE TABLE calendars (id TEXT PRIMARY KEY, account_id TEXT NOT NULL REFERENCES accounts(id), external_id TEXT, summary TEXT NOT NULL, time_zone TEXT, color_id TEXT, background_color TEXT NOT NULL DEFAULT '#1A73E8', foreground_color TEXT NOT NULL DEFAULT '#FFFFFF', access_role TEXT NOT NULL DEFAULT 'owner' CHECK(access_role IN ('owner','writer','reader','freeBusyReader')), default_reminders_json TEXT NOT NULL DEFAULT '[]', all_day_default_reminders_json TEXT NOT NULL DEFAULT '[]', is_primary INTEGER NOT NULL DEFAULT 0, is_selected INTEGER NOT NULL DEFAULT 1, provenance TEXT NOT NULL DEFAULT 'google', sync_token TEXT, etag TEXT, deleted_at TEXT);
             INSERT INTO calendars(id, account_id, summary, provenance) VALUES ('c1','a1','Primary','google');
             CREATE TABLE events (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, calendar_id TEXT NOT NULL, external_id TEXT, source_key TEXT, summary TEXT NOT NULL, description TEXT, location TEXT, start TEXT NOT NULL, end TEXT NOT NULL, all_day INTEGER NOT NULL DEFAULT 0, start_tz TEXT, end_tz TEXT, rrule TEXT, exdate_json TEXT, rdate_json TEXT, recurring_event_id TEXT, original_start_time TEXT, reminder_json TEXT, attendee_json TEXT, organizer TEXT, conference_json TEXT, status TEXT NOT NULL DEFAULT 'confirmed', visibility TEXT NOT NULL DEFAULT 'default', color_id INTEGER, etag TEXT, updated_at TEXT, deleted_at TEXT);
             CREATE TABLE tasks (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, task_list_id TEXT NOT NULL, external_id TEXT, title TEXT NOT NULL, notes TEXT, status TEXT NOT NULL DEFAULT 'needsAction', due TEXT, parent_task_id TEXT, position TEXT, etag TEXT, deleted_at TEXT);
             CREATE VIRTUAL TABLE events_fts USING fts5(id UNINDEXED, account_id UNINDEXED, summary, description, location, content='events', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE tasks_fts USING fts5(id UNINDEXED, account_id UNINDEXED, title, notes, content='tasks', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE calendars_fts USING fts5(id UNINDEXED, account_id UNINDEXED, summary, content='calendars', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');",
        )
        .unwrap();
        let db = Db { conn, path: None };
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 4);
        // The widened shape works end to end: description + color round-trip
        // and the description is searchable through calendars_fts.
        let mut c = cal();
        c.description = Some("weekend plans".into());
        c.color_id = Some(7);
        db.upsert_calendar(&c).unwrap();
        let cals = db.list_calendars(None).unwrap();
        assert_eq!(cals.len(), 1);
        assert_eq!(cals[0].description.as_deref(), Some("weekend plans"));
        assert_eq!(cals[0].color_id, Some(7));
        let hits = db.search_all("weekend", None, 10).unwrap();
        assert!(
            hits.iter()
                .any(|h| h.as_calendar().is_some_and(|c| c.id == "c1")),
            "description term must match via the widened FTS: {hits:?}"
        );
        // A second migrate run advances V4→V5 (saved_searches); a third
        // advances V5→V6 (reminder_notifications + event_templates); a fourth
        // advances V6→V7 (sync_issues); a fifth is a no-op at the current
        // version.
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 5);
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 6);
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 7);
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 7);
    }

    #[test]
    fn v4_to_v5_migration_creates_saved_searches() {
        // Build a V4-shaped DB by hand (V3 shape + the widened description
        // column + the V4 marker), then migrate.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO settings(key,value) VALUES('_schema_version','4');
             CREATE TABLE accounts (id TEXT PRIMARY KEY, provider TEXT NOT NULL DEFAULT 'google', account_email TEXT NOT NULL, display_name TEXT, is_primary INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, revoked_at TEXT);
             CREATE TABLE calendars (id TEXT PRIMARY KEY, account_id TEXT NOT NULL REFERENCES accounts(id), external_id TEXT, summary TEXT NOT NULL, description TEXT, time_zone TEXT, color_id TEXT, background_color TEXT NOT NULL DEFAULT '#1A73E8', foreground_color TEXT NOT NULL DEFAULT '#FFFFFF', access_role TEXT NOT NULL DEFAULT 'owner' CHECK(access_role IN ('owner','writer','reader','freeBusyReader')), default_reminders_json TEXT NOT NULL DEFAULT '[]', all_day_default_reminders_json TEXT NOT NULL DEFAULT '[]', is_primary INTEGER NOT NULL DEFAULT 0, is_selected INTEGER NOT NULL DEFAULT 1, provenance TEXT NOT NULL DEFAULT 'google', sync_token TEXT, etag TEXT, deleted_at TEXT);
             CREATE TABLE events (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, calendar_id TEXT NOT NULL, external_id TEXT, source_key TEXT, summary TEXT NOT NULL, description TEXT, location TEXT, start TEXT NOT NULL, end TEXT NOT NULL, all_day INTEGER NOT NULL DEFAULT 0, start_tz TEXT, end_tz TEXT, rrule TEXT, exdate_json TEXT, rdate_json TEXT, recurring_event_id TEXT, original_start_time TEXT, reminder_json TEXT, attendee_json TEXT, organizer TEXT, conference_json TEXT, status TEXT NOT NULL DEFAULT 'confirmed', visibility TEXT NOT NULL DEFAULT 'default', color_id INTEGER, etag TEXT, updated_at TEXT, deleted_at TEXT);
             CREATE TABLE tasks (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, task_list_id TEXT NOT NULL, external_id TEXT, title TEXT NOT NULL, notes TEXT, status TEXT NOT NULL DEFAULT 'needsAction', due TEXT, parent_task_id TEXT, position TEXT, etag TEXT, deleted_at TEXT);
             CREATE VIRTUAL TABLE events_fts USING fts5(id UNINDEXED, account_id UNINDEXED, summary, description, location, content='events', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE tasks_fts USING fts5(id UNINDEXED, account_id UNINDEXED, title, notes, content='tasks', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE calendars_fts USING fts5(id UNINDEXED, account_id UNINDEXED, summary, description, content='calendars', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');",
        )
        .unwrap();
        let db = Db { conn, path: None };
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 5);
        // The new path works end to end on the migrated store.
        let id = db
            .add_saved_search("work", "standup", r#"{"calendar_ids":["c1"],"from":null,"to":null,"color_ids":[]}"#)
            .unwrap();
        assert_eq!(db.list_saved_searches().unwrap()[0].id, id);
        // A second run advances V5→V6 (reminder_notifications +
        // event_templates); a third advances V6→V7 (sync_issues); a further
        // run is a no-op at the current version.
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 6);
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 7);
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 7);
    }

    #[test]
    fn v5_to_v6_migration_creates_event_templates() {
        // Build a V5-shaped DB by hand (the V4 shape + the 0.4.0
        // saved_searches table + the V5 marker), then migrate one step to V6.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO settings(key,value) VALUES('_schema_version','5');
             CREATE TABLE accounts (id TEXT PRIMARY KEY, provider TEXT NOT NULL DEFAULT 'google', account_email TEXT NOT NULL, display_name TEXT, is_primary INTEGER NOT NULL DEFAULT 0, status TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL, revoked_at TEXT);
             CREATE TABLE calendars (id TEXT PRIMARY KEY, account_id TEXT NOT NULL REFERENCES accounts(id), external_id TEXT, summary TEXT NOT NULL, description TEXT, time_zone TEXT, color_id TEXT, background_color TEXT NOT NULL DEFAULT '#1A73E8', foreground_color TEXT NOT NULL DEFAULT '#FFFFFF', access_role TEXT NOT NULL DEFAULT 'owner' CHECK(access_role IN ('owner','writer','reader','freeBusyReader')), default_reminders_json TEXT NOT NULL DEFAULT '[]', all_day_default_reminders_json TEXT NOT NULL DEFAULT '[]', is_primary INTEGER NOT NULL DEFAULT 0, is_selected INTEGER NOT NULL DEFAULT 1, provenance TEXT NOT NULL DEFAULT 'google', sync_token TEXT, etag TEXT, deleted_at TEXT);
             CREATE TABLE events (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, calendar_id TEXT NOT NULL, external_id TEXT, source_key TEXT, summary TEXT NOT NULL, description TEXT, location TEXT, start TEXT NOT NULL, end TEXT NOT NULL, all_day INTEGER NOT NULL DEFAULT 0, start_tz TEXT, end_tz TEXT, rrule TEXT, exdate_json TEXT, rdate_json TEXT, recurring_event_id TEXT, original_start_time TEXT, reminder_json TEXT, attendee_json TEXT, organizer TEXT, conference_json TEXT, status TEXT NOT NULL DEFAULT 'confirmed', visibility TEXT NOT NULL DEFAULT 'default', color_id INTEGER, etag TEXT, updated_at TEXT, deleted_at TEXT);
             CREATE TABLE tasks (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, task_list_id TEXT NOT NULL, external_id TEXT, title TEXT NOT NULL, notes TEXT, status TEXT NOT NULL DEFAULT 'needsAction', due TEXT, parent_task_id TEXT, position TEXT, etag TEXT, deleted_at TEXT);
             CREATE VIRTUAL TABLE events_fts USING fts5(id UNINDEXED, account_id UNINDEXED, summary, description, location, content='events', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE tasks_fts USING fts5(id UNINDEXED, account_id UNINDEXED, title, notes, content='tasks', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE VIRTUAL TABLE calendars_fts USING fts5(id UNINDEXED, account_id UNINDEXED, summary, description, content='calendars', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
             CREATE TABLE saved_searches (id TEXT PRIMARY KEY, name TEXT NOT NULL, query TEXT NOT NULL, filter_json TEXT NOT NULL DEFAULT '{}', created_at TEXT NOT NULL);",        )
        .unwrap();
        let db = Db { conn, path: None };
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 6);
        // The new table works end to end on the migrated store.
        let id = db
            .add_event_template(&gcalendar_core::templates::EventTemplate {
                id: String::new(),
                name: "standup".into(),
                title: "Daily standup".into(),
                description: String::new(),
                location: String::new(),
                duration_minutes: 30,
                color_id: None,
                calendar_id: None,
                recurrence: None,
                reminders_json: None,
            })
            .unwrap();
        assert_eq!(db.list_event_templates().unwrap()[0].id, id);
    }

    #[test]
    fn event_templates_roundtrip() {
        let db = open();
        assert!(db.list_event_templates().unwrap().is_empty());
        let t1 = gcalendar_core::templates::EventTemplate {
            id: String::new(),
            name: "standup".into(),
            title: "Daily standup".into(),
            description: "Agenda + blockers".into(),
            location: "Room 4".into(),
            duration_minutes: 45,
            color_id: Some(7),
            calendar_id: Some("c1".into()),
            recurrence: Some("RRULE:FREQ=DAILY".into()),
            reminders_json: Some(r#"[{"method":"popup","amount":10,"unit":"minute"}]"#.into()),
        };
        let id1 = db.add_event_template(&t1).unwrap();
        // Ids are millisecond timestamps: a short pause keeps them distinct.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let t2 = gcalendar_core::templates::EventTemplate {
            id: String::new(),
            name: "focus".into(),
            title: "Deep focus".into(),
            description: String::new(),
            location: String::new(),
            duration_minutes: 120,
            color_id: None,
            calendar_id: None,
            recurrence: None,
            reminders_json: None,
        };
        let id2 = db.add_event_template(&t2).unwrap();
        let rows = db.list_event_templates().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, id1); // oldest first
        // Every stored field round-trips, options included.
        assert_eq!(rows[0].name, "standup");
        assert_eq!(rows[0].title, "Daily standup");
        assert_eq!(rows[0].description, "Agenda + blockers");
        assert_eq!(rows[0].location, "Room 4");
        assert_eq!(rows[0].duration_minutes, 45);
        assert_eq!(rows[0].color_id, Some(7));
        assert_eq!(rows[0].calendar_id.as_deref(), Some("c1"));
        assert_eq!(rows[0].recurrence.as_deref(), Some("RRULE:FREQ=DAILY"));
        assert_eq!(
            rows[0].reminders_json.as_deref(),
            Some(r#"[{"method":"popup","amount":10,"unit":"minute"}]"#)
        );
        // The sparse template stores back with every option left absent.
        assert!(rows[1].color_id.is_none());
        assert!(rows[1].calendar_id.is_none());
        assert!(rows[1].recurrence.is_none());
        assert!(rows[1].reminders_json.is_none());
        // The reminder payload is canonical core `Reminder` JSON.
        let reminders: Vec<gcalendar_core::models::Reminder> =
            serde_json::from_str(rows[0].reminders_json.as_deref().unwrap()).unwrap();
        assert_eq!(reminders.len(), 1);
        assert_eq!(reminders[0].amount, 10);
        db.delete_event_template(&id1).unwrap();
        let rows = db.list_event_templates().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, id2);
        // Deleting an unknown id is a no-op.
        db.delete_event_template("nope").unwrap();
        assert_eq!(db.list_event_templates().unwrap().len(), 1);
    }

    #[test]
    fn v5_to_v6_migration_creates_reminder_notifications() {
        // Build a V5-shaped DB by hand (settings + the V5 marker + a marker
        // table proving reminder_notifications was absent before the upgrade),
        // then migrate one step to V6.
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE settings(key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO settings(key,value) VALUES('_schema_version','5');
             CREATE TABLE reminder_notifications_absent_marker (x INTEGER);",
        )
        .unwrap();
        let db = Db { conn, path: None };
        db.migrate().unwrap();
        assert_eq!(db.schema_version().unwrap(), 6);
        let has: i64 = db
            .conn()
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name='reminder_notifications'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(has, 1);
        // Fresh store (create_v2) has the table at V6 too, and the state
        // round-trips: shown + snoozed survive a restart (reopen).
        let dir = std::env::temp_dir().join(format!("gcal-db-v6-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("store.sqlite");
        let path_s = path.to_string_lossy().to_string();
        {
            let db = Db::open(&path_s).unwrap();
            assert_eq!(db.schema_version().unwrap(), 7);
            db.mark_notification_shown("ev1|0|2026-12-15", dt(9, 0)).unwrap();
            db.snooze_notification("ev2|0|2026-12-15", dt(9, 5)).unwrap();
        }
        let db = Db::open(&path_s).unwrap();
        let state = db.reminder_notification_state().unwrap();
        assert_eq!(state.len(), 2);
        let shown = state.iter().find(|(k, _, _)| k == "ev1|0|2026-12-15").unwrap();
        assert!(shown.1);
        let snoozed = state.iter().find(|(k, _, _)| k == "ev2|0|2026-12-15").unwrap();
        assert!(!snoozed.1);
        assert_eq!(snoozed.2, Some(dt(9, 5)));
        // Snooze re-fires after the window elapses: clear the elapsed row.
        db.clear_notification_snooze("ev2|0|2026-12-15").unwrap();
        let state = db.reminder_notification_state().unwrap();
        let snoozed = state.iter().find(|(k, _, _)| k == "ev2|0|2026-12-15").unwrap();
        assert_eq!(snoozed.2, None);
        // Shown + snoozed on the same key keeps both fields.
        db.snooze_notification("ev1|0|2026-12-15", dt(10, 0)).unwrap();
        let state = db.reminder_notification_state().unwrap();
        let ev1 = state.iter().find(|(k, _, _)| k == "ev1|0|2026-12-15").unwrap();
        assert!(ev1.1);
        assert_eq!(ev1.2, Some(dt(10, 0)));
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);    }

    #[test]
    fn sync_issues_roundtrip() {
        let db = open(); // seeds account a1 (FK parent)
        let t0 = dt(10, 0);
        let t1 = dt(11, 30);
        db.record_sync_issue("a1", "calendar", "c-dead", "calendar dead@x: boom", t0)
            .unwrap();
        // re-record: first_seen kept, message + last_seen refreshed
        db.record_sync_issue("a1", "calendar", "c-dead", "calendar dead@x: still boom", t1)
            .unwrap();
        db.record_sync_issue("a1", "tasks", "tasks", "tasks: down", t1).unwrap();
        let issues = db.list_sync_issues(None).unwrap();
        assert_eq!(issues.len(), 2);
        let cal = issues.iter().find(|i| i.scope == "calendar").unwrap();
        assert_eq!(cal.first_seen, t0.to_rfc3339());
        assert_eq!(cal.last_seen, t1.to_rfc3339());
        assert_eq!(cal.message, "calendar dead@x: still boom");
        // account filter
        assert_eq!(db.list_sync_issues(Some("a1")).unwrap().len(), 2);
        assert!(db.list_sync_issues(Some("other")).unwrap().is_empty());
        // clear removes exactly one row
        db.clear_sync_issue("a1", "calendar", "c-dead").unwrap();
        assert_eq!(db.list_sync_issues(None).unwrap().len(), 1);
        // account removal cascades the issues away
        db.remove_account("a1").unwrap();
        assert!(db.list_sync_issues(None).unwrap().is_empty());
    }

    #[test]
    fn saved_searches_roundtrip() {
        let db = open();
        assert!(db.list_saved_searches().unwrap().is_empty());
        let id1 = db
            .add_saved_search(
                "work",
                "standup",
                r#"{"calendar_ids":["c1"],"from":null,"to":null,"color_ids":[1]}"#,
            )
            .unwrap();
        // Ids are millisecond timestamps: a short pause keeps them distinct.
        std::thread::sleep(std::time::Duration::from_millis(2));
        let id2 = db.add_saved_search("personal", "weekend", r#"{}"#).unwrap();
        let rows = db.list_saved_searches().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, id1); // oldest first
        assert_eq!(rows[0].name, "work");
        assert_eq!(rows[0].query, "standup");
        assert_eq!(
            rows[0].filter_json,
            r#"{"calendar_ids":["c1"],"from":null,"to":null,"color_ids":[1]}"#
        );
        assert_eq!(rows[1].id, id2);
        // The filter JSON round-trips through the core filter type.
        let f: gcalendar_core::search::SearchFilter =
            serde_json::from_str(&rows[0].filter_json).unwrap();
        assert_eq!(f.calendar_ids, vec!["c1".to_string()]);
        assert_eq!(f.color_ids, vec![1]);
        assert!(f.from.is_none() && f.to.is_none());
        db.delete_saved_search(&id1).unwrap();
        let rows = db.list_saved_searches().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, id2);
        // Deleting an unknown id is a no-op.
        db.delete_saved_search("nope").unwrap();
        assert_eq!(db.list_saved_searches().unwrap().len(), 1);
    }

    #[test]
    fn calendar_description_and_color_roundtrip() {
        let db = open();
        let mut c = cal();
        c.description = Some("Team sync notes".into());
        c.color_id = Some(7);
        db.upsert_calendar(&c).unwrap();
        let cals = db.list_calendars(None).unwrap();
        assert_eq!(cals.len(), 1);
        assert_eq!(cals[0].description.as_deref(), Some("Team sync notes"));
        assert_eq!(cals[0].color_id, Some(7));
        // Update path: description cleared, color changed.
        c.description = None;
        c.color_id = Some(11);
        db.upsert_calendar(&c).unwrap();
        let cals = db.list_calendars(None).unwrap();
        assert_eq!(cals[0].description, None);
        assert_eq!(cals[0].color_id, Some(11));
        // The D33 swatch-pair accessor writes the pre-existing bg/fg columns.
        db.set_calendar_colors("c1", "#D50000", "#FFFFFF").unwrap();
        let (bg, fg): (String, String) = db
            .conn()
            .query_row(
                "SELECT background_color, foreground_color FROM calendars WHERE id='c1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(bg, "#D50000");
        assert_eq!(fg, "#FFFFFF");
    }

    #[test]
    fn calendar_fts_indexes_description() {
        let db = open();
        let mut c = cal();
        c.description = Some("holidays and vacations".into());
        db.upsert_calendar(&c).unwrap();
        // FTS5 path: the description term matches the calendar.
        let hits = db.search_all("vacations", None, 10).unwrap();
        assert!(
            hits.iter()
                .any(|h| h.as_calendar().is_some_and(|c| c.id == "c1")),
            "{hits:?}"
        );
        // LIKE fallback path: an unclosed `(` is not a valid FTS5 expression,
        // so the whole query re-runs as a substring match — the literal word
        // `(maybe` must surface the calendar through its description.
        c.description = Some("plan (maybe) later".into());
        db.upsert_calendar(&c).unwrap();
        let hits = db.search_all("(maybe", None, 10).unwrap();
        assert!(
            hits.iter()
                .any(|h| h.as_calendar().is_some_and(|c| c.id == "c1")),
            "{hits:?}"
        );
        // An UPDATE re-indexes: the old term drops out (cal_au trigger).
        c.description = Some("groceries".into());
        db.upsert_calendar(&c).unwrap();
        assert!(
            db.search_all("vacations", None, 10)
                .unwrap()
                .iter()
                .all(|h| h.as_calendar().is_none_or(|c| c.id != "c1")),
            "stale description term must not survive the update trigger"
        );
    }
}

// ---------- demo → Google migration (wave-B B12) ----------

/// Result of a single demo-migration run (see [`Db::migrate_demo_rows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MigrationResult {
    /// Demo rows promoted: flipped calendars + enqueued event/task inserts.
    pub promoted: u64,
    /// Demo rows hard-deleted by a discard (events + tasks + task lists + calendars).
    pub discarded: u64,
}

impl Db {
    /// One-shot demo → Google migration (wave-B B12, backend half).
    ///
    /// Only *demo* rows are touched: rows belonging to a calendar with
    /// `provenance = 'demo'` (events via `calendar_id`, task lists via the
    /// demo calendars' `account_id`, tasks via `task_list_id`). User rows
    /// and cursors are never modified.
    ///
    /// * `promote = true` — in one transaction, flips every demo calendar to
    ///   `provenance = 'local'` and enqueues an outbox `insert` op for each
    ///   demo event/task (the `event`/`task` entities the sync engine
    ///   understands). Payloads follow the quick-add convention: the local
    ///   row's JSON plus an explicit `calendarId` / `taskListId` routing key,
    ///   all under `tx_group = "demo_migration"`. Google-side creation of the
    ///   promoted calendars/task lists is a documented follow-up: until it
    ///   lands the queued inserts retry on the backoff ladder (or are
    ///   terminated by a later discard).
    /// * `promote = false` — terminates the pending/failed queue rows that
    ///   reference demo ids, then hard-deletes in FK order:
    ///   events → tasks → task_lists → calendars.
    ///
    /// Idempotent: a second run classifies an empty demo set and is a no-op.
    pub fn migrate_demo_rows(&mut self, promote: bool) -> Result<MigrationResult> {
        use gcalendar_core::migration::{classify_demo_rows, migration_ops, MigrationOpKind};

        // Classify against the full live row set (all accounts).
        let calendars = self.list_calendars(None)?;
        let events = self.list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)?;
        let task_lists = self.list_task_lists(None)?;
        let mut tasks = Vec::new();
        for tl in &task_lists {
            tasks.extend(self.list_tasks(&tl.id)?);
        }

        let inventory = classify_demo_rows(&calendars, &events, &task_lists, &tasks);
        let ops = migration_ops(&inventory, promote);
        if ops.is_empty() {
            return Ok(MigrationResult::default());
        }

        let by_ev: std::collections::HashMap<&str, &Event> =
            events.iter().map(|e| (e.id.as_str(), e)).collect();
        let by_task: std::collections::HashMap<&str, &Task> =
            tasks.iter().map(|t| (t.id.as_str(), t)).collect();

        let tx = self.conn.transaction()?;
        let mut promoted: u64 = 0;
        let mut discarded: u64 = 0;
        let mut step: i64 = 0;
        for op in &ops {
            match op.kind {
                MigrationOpKind::Promote => match op.entity {
                    "calendar" => {
                        // Flip only: the Google-side calendar create is a
                        // follow-up, so no outbox op is enqueued for it.
                        tx.execute(
                            "UPDATE calendars SET provenance='local', deleted_at=NULL WHERE id=?1",
                            params![op.id],
                        )?;
                        promoted += 1;
                    }
                    "event" => {
                        let e = by_ev[op.id.as_str()];
                        let row = serde_json::to_value(e).map_err(DbError::Json)?;
                        let payload = migration_payload(&row, "calendarId", &e.calendar_id);
                        // Mirror of `Db::enqueue`, on the migration tx: the
                        // same sync_queue columns, `pending` state, now stamp.
                        tx.execute(
                            "INSERT INTO sync_queue(account_id, entity, entity_id, action, idempotency_key, payload_json, tx_group, step_index, state, created_at)
                             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'pending',?9)",
                            params![
                                e.account_id,
                                "event",
                                &e.id,
                                "insert",
                                format!("migrate_promote_{id}", id = e.id),
                                payload,
                                "demo_migration",
                                step,
                                iso(&Utc::now())
                            ],
                        )?;
                        step += 1;
                        promoted += 1;
                    }
                    "task" => {
                        let t = by_task[op.id.as_str()];
                        let row = serde_json::to_value(t).map_err(DbError::Json)?;
                        let payload = migration_payload(&row, "taskListId", &t.task_list_id);
                        tx.execute(
                            "INSERT INTO sync_queue(account_id, entity, entity_id, action, idempotency_key, payload_json, tx_group, step_index, state, created_at)
                             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,'pending',?9)",
                            params![
                                t.account_id,
                                "task",
                                &t.id,
                                "insert",
                                format!("migrate_promote_{id}", id = t.id),
                                payload,
                                "demo_migration",
                                step,
                                iso(&Utc::now())
                            ],
                        )?;
                        step += 1;
                        promoted += 1;
                    }
                    _ => {}
                },
                MigrationOpKind::Discard => {
                    let n = match op.entity {
                        "event" => tx.execute("DELETE FROM events WHERE id=?1", params![op.id])?,
                        "task" => tx.execute("DELETE FROM tasks WHERE id=?1", params![op.id])?,
                        "task_list" => tx.execute("DELETE FROM task_lists WHERE id=?1", params![op.id])?,
                        "calendar" => tx.execute("DELETE FROM calendars WHERE id=?1", params![op.id])?,
                        _ => 0,
                    };
                    // Terminate the pending/failed outbox ops that reference the row.
                    tx.execute(
                        "DELETE FROM sync_queue WHERE entity_id=?1 AND state IN ('pending','failed')",
                        params![op.id],
                    )?;
                    discarded += n as u64;
                }
            }
        }
        tx.commit()?;
        Ok(MigrationResult { promoted, discarded })
    }
}

/// Quick-add-convention payload: the local row's JSON plus the explicit
/// routing key (`calendarId` / `taskListId`); the sync engine strips the key
/// before calling Google.
fn migration_payload(row: &serde_json::Value, routing_key: &str, routing_value: &str) -> String {
    let mut v = row.clone();
    if let Some(o) = v.as_object_mut() {
        o.insert(routing_key.into(), serde_json::Value::String(routing_value.to_string()));
    }
    v.to_string()
}

#[cfg(test)]
mod migration_tests {
    use super::*;
    use chrono::TimeZone;

    fn dt(h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    fn account(id: &str) -> Account {
        Account {
            id: id.into(),
            provider: "google".into(),
            account_email: format!("{id}@example.com"),
            display_name: Some(id.into()),
            is_primary: false,
            status: AccountStatus::Connected,
            created_at: dt(8, 0),
            updated_at: dt(8, 0),
            revoked_at: None,
        }
    }

    fn demo_calendar(id: &str) -> Calendar {
        Calendar {
            id: id.into(),
            account_id: "demo1".into(),
            external_id: None,
            summary: format!("Demo {id}"),
            description: None,
            time_zone: Some("UTC".into()),
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: Provenance::Demo,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn user_calendar() -> Calendar {
        Calendar {
            id: "c1".into(),
            account_id: "a1".into(),
            external_id: Some("ext1".into()),
            summary: "Primary".into(),
            description: None,
            time_zone: Some("UTC".into()),
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn demo_event(id: &str, cal: &str) -> Event {
        Event {
            id: id.into(),
            account_id: "demo1".into(),
            calendar_id: cal.into(),
            external_id: Some(format!("g-{id}")),
            source_key: None,
            summary: format!("Demo event {id}"),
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

    fn demo_task_list(id: &str) -> TaskList {
        TaskList {
            id: id.into(),
            account_id: "demo1".into(),
            external_id: Some(format!("g-tl-{id}")),
            title: format!("Demo list {id}"),
            etag: None,
            deleted_at: None,
        }
    }

    fn demo_task(id: &str, list: &str) -> Task {
        Task {
            id: id.into(),
            account_id: "demo1".into(),
            task_list_id: list.into(),
            external_id: Some(format!("g-{id}")),
            title: format!("Demo task {id}"),
            notes: None,
            status: TaskStatus::NeedsAction,
            due: None,
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn demo_store() -> Db {
        let db = Db::open_in_memory().unwrap();
        db.upsert_account(&account("a1")).unwrap();
        db.upsert_account(&account("demo1")).unwrap();
        db.upsert_calendar(&user_calendar()).unwrap();
        db.upsert_calendar(&demo_calendar("dc1")).unwrap();
        db.upsert_event(&demo_event("de1", "dc1")).unwrap();
        db.upsert_event(&Event {
            id: "ue1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: Some("g-ue1".into()),
            summary: "User event".into(),
            ..demo_event("ue1", "c1")
        })
        .unwrap();
        db.upsert_task_list(&demo_task_list("dtl1")).unwrap();
        db.upsert_task(&demo_task("dt1", "dtl1")).unwrap();
        db
    }

    #[test]
    fn empty_demo_is_a_noop() {
        let mut db = Db::open_in_memory().unwrap();
        db.upsert_account(&account("a1")).unwrap();
        db.upsert_calendar(&user_calendar()).unwrap();
        assert_eq!(db.migrate_demo_rows(true).unwrap(), MigrationResult::default());
        assert_eq!(db.migrate_demo_rows(false).unwrap(), MigrationResult::default());
    }

    #[test]
    fn promote_flips_calendars_and_enqueues_event_task_inserts() {
        let mut db = demo_store();
        // A pre-existing pending op on a user row must survive untouched.
        db.enqueue("a1", "event", "ue1", "update", "k-user", Some("{}"), None, 0).unwrap();

        let r = db.migrate_demo_rows(true).unwrap();
        assert_eq!(r, MigrationResult { promoted: 3, discarded: 0 });

        // The demo calendar is flipped; the user calendar keeps its provenance.
        let cals = db.list_calendars(None).unwrap();
        assert_eq!(cals.iter().find(|c| c.id == "dc1").unwrap().provenance, Provenance::Local);
        assert_eq!(cals.iter().find(|c| c.id == "c1").unwrap().provenance, Provenance::Google);

        // Exactly two new ops: the demo event + task inserts, in step order.
        let demo_ops = db.pending_ops("demo1").unwrap();
        assert_eq!(demo_ops.len(), 2);
        let pairs: Vec<(String, String)> =
            demo_ops.iter().map(|o| (o.1.clone(), o.2.clone())).collect();
        assert_eq!(
            pairs,
            vec![
                ("event".into(), "de1".into()),
                ("task".into(), "dt1".into()),
            ]
        );
        // Both share the migration tx group; the event payload carries the
        // routing key (quick-add convention).
        assert!(demo_ops.iter().all(|o| o.5.as_deref() == Some("demo_migration")));
        let e_payload = db
            .pending_ops("demo1")
            .unwrap()
            .into_iter()
            .find(|o| o.2 == "de1")
            .map(|o| o.4.unwrap())
            .unwrap();
        let v: serde_json::Value = serde_json::from_str(&e_payload).unwrap();
        assert_eq!(v["calendarId"], "dc1");
        assert_eq!(v["summary"], "Demo event de1");
        // The user account's queue is untouched by the demo migration.
        assert_eq!(db.pending_ops("a1").unwrap().len(), 1);
        // Idempotent: nothing left to migrate.
        assert_eq!(db.migrate_demo_rows(true).unwrap(), MigrationResult::default());
    }

    #[test]
    fn discard_removes_demo_rows_in_fk_order_and_terminates_queue_rows() {
        let mut db = demo_store();
        // Pending ops that must be terminated with their rows.
        db.enqueue("demo1", "event", "de1", "insert", "k-de1", Some("{}"), Some("demo_migration"), 0).unwrap();
        db.enqueue("demo1", "task", "dt1", "insert", "k-dt1", Some("{}"), Some("demo_migration"), 1).unwrap();

        let r = db.migrate_demo_rows(false).unwrap();
        assert_eq!(r, MigrationResult { promoted: 0, discarded: 4 });

        // All four demo tables are empty of the demo rows.
        assert!(!db.list_calendars(None).unwrap().iter().any(|c| c.id == "dc1"));
        assert!(!db.list_events(Some(&["demo1".to_string()]), dt(0, 0), dt(23, 59)).unwrap().iter().any(|e| e.id == "de1"));
        assert!(db.list_task_lists(Some(&["demo1".to_string()])).unwrap().is_empty());
        assert!(db.list_tasks("dtl1").unwrap().is_empty());
        // Terminated the pending demo ops; the user op survives.
        assert!(db.pending_ops("demo1").unwrap().is_empty());
        assert_eq!(db.pending_ops("a1").unwrap().len(), 0); // a1 had no queue rows here
        // User calendar + event intact.
        assert!(db.list_calendars(None).unwrap().iter().any(|c| c.id == "c1"));
        assert!(db.list_events(Some(&["a1".to_string()]), dt(0, 0), dt(23, 59)).unwrap().iter().any(|e| e.id == "ue1"));
        // Idempotent: a second discard is a no-op.
        assert_eq!(db.migrate_demo_rows(false).unwrap(), MigrationResult::default());
    }

    #[test]
    fn discard_leaves_no_trace_of_demo_task_lists() {
        let mut db = demo_store();
        db.migrate_demo_rows(false).unwrap();
        assert!(db.list_task_lists(None).unwrap().is_empty());
    }
}
