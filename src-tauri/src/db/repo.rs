use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use chrono::{DateTime, Duration, Utc};
use rusqlite::{params, Connection, OptionalExtension, Row, TransactionBehavior};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::db::migrations::{seed_and_backfill_accounts, CURRENT_SCHEMA_VERSION};
use crate::db::{sanitize_fts_query, Db};
use crate::models::{
    AccessRole, AccountRecord, AccountStatus, AppError, AppSettings, Attendee, BackupInspect, BackupSummary, CalendarRecord,
    ConflictEntityType, ConflictStatus, EditScope, EventRecord, EventStatus, EventTemplateDto,
    FtsSearchResult, MigrationResultDto, Provenance, ReminderRule, RestoreSummary, RsvpStatus,
    SavedSearchDto, SendUpdates, SnoozedReminderRecord, SyncConflictDto, SyncIssueDto,
    SyncIssueScope, SyncLogLineDto, TaskListRecord, TaskRecord, TaskStatus, UpdateTaskInput,
};
use crate::recurrence::{
    build_event_instance, plan_event_delete, plan_event_duplicate, plan_event_end_series,
    plan_event_make_one_off, plan_event_skip_occurrence, SplitPlan,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncQueueEntity {
    Calendar,
    Event,
    TaskList,
    Task,
}

impl SyncQueueEntity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::Event => "event",
            Self::TaskList => "task_list",
            Self::Task => "task",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "calendar" => Self::Calendar,
            "task_list" => Self::TaskList,
            "task" => Self::Task,
            _ => Self::Event,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncQueueAction {
    Create,
    Update,
    Patch,
    Delete,
    Rsvp,
    ReparentException,
}

impl SyncQueueAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Update => "update",
            Self::Patch => "patch",
            Self::Delete => "delete",
            Self::Rsvp => "rsvp",
            Self::ReparentException => "reparent_exception",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "create" => Self::Create,
            "update" => Self::Update,
            "patch" => Self::Patch,
            "delete" => Self::Delete,
            "rsvp" => Self::Rsvp,
            _ => Self::ReparentException,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncQueueStatus {
    Pending,
    InFlight,
    Failed,
    Blocked,
}

impl SyncQueueStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InFlight => "in_flight",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "in_flight" => Self::InFlight,
            "failed" => Self::Failed,
            "blocked" => Self::Blocked,
            _ => Self::Pending,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewSyncQueueOp {
    pub txn_group_id: String,
    pub step_index: i32,
    pub entity_type: SyncQueueEntity,
    pub entity_id: String,
    pub action: SyncQueueAction,
    pub payload_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncQueueOp {
    pub id: String,
    pub txn_group_id: String,
    pub step_index: i32,
    pub entity_type: SyncQueueEntity,
    pub entity_id: String,
    pub action: SyncQueueAction,
    pub payload_json: String,
    pub status: SyncQueueStatus,
    pub retry_count: u32,
    pub retry_after: Option<String>,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

fn now_utc_iso() -> String {
    Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn map_calendar_row(row: &Row<'_>) -> rusqlite::Result<CalendarRecord> {
    let default_json: String = row.get("default_reminders_json")?;
    let all_day_json: String = row.get("all_day_default_reminders_json")?;
    let sync_token: Option<String> = row.get("sync_token")?;
    let access_role_str: String = row.get("access_role")?;
    let provenance_str: String = row.get("provenance")?;

    let default_reminders: Vec<ReminderRule> = serde_json::from_str(&default_json).unwrap_or_default();
    let all_day_default_reminders: Vec<ReminderRule> =
        serde_json::from_str(&all_day_json).unwrap_or_default();

    Ok(CalendarRecord {
        id: row.get("id")?,
        summary: row.get("summary")?,
        description: row.get("description")?,
        time_zone: row.get("time_zone")?,
        color_id: row.get("color_id")?,
        background_color: row.get("background_color")?,
        foreground_color: row.get("foreground_color")?,
        access_role: AccessRole::from_db(&access_role_str),
        is_primary: row.get::<_, i64>("is_primary")? != 0,
        is_selected: row.get::<_, i64>("is_selected")? != 0,
        default_reminders,
        all_day_default_reminders,
        provenance: Provenance::from_db(&provenance_str),
        has_sync_token: sync_token.as_ref().is_some_and(|s| !s.is_empty()),
        updated_at: row.get("updated_at")?,
        sync_token,
        etag: row.get("etag")?,
        deleted_at: row.get("deleted_at")?,
    })
}

fn map_event_row(row: &Row<'_>) -> rusqlite::Result<EventRecord> {
    let status_str: String = row.get("status")?;
    let exdate_json: String = row.get("exdate_json")?;
    let rdate_json: String = row.get("rdate_json")?;
    let overrides_json: String = row.get("reminders_overrides_json")?;
    let self_rsvp_str: String = row.get("self_rsvp")?;
    let attendees_json: String = row.get("attendees_json")?;
    let pending_send_str: Option<String> = row.get("pending_send_updates")?;
    let provenance_str: String = row.get("provenance")?;

    Ok(EventRecord {
        id: row.get("id")?,
        calendar_id: row.get("calendar_id")?,
        ical_uid: row.get("ical_uid")?,
        summary: row.get("summary")?,
        description: row.get("description")?,
        location: row.get("location")?,
        start_at: row.get("start_at")?,
        end_at: row.get("end_at")?,
        start_tz: row.get("start_tz")?,
        end_tz: row.get("end_tz")?,
        is_all_day: row.get::<_, i64>("is_all_day")? != 0,
        color_id: row.get("color_id")?,
        status: EventStatus::from_db(&status_str),
        visibility: row.get("visibility")?,
        transparency: row.get("transparency")?,
        rrule: row.get("rrule")?,
        exdate: serde_json::from_str(&exdate_json).unwrap_or_default(),
        rdate: serde_json::from_str(&rdate_json).unwrap_or_default(),
        recurring_event_id: row.get("recurring_event_id")?,
        original_start_time: row.get("original_start_time")?,
        use_default_reminders: row.get::<_, i64>("use_default_reminders")? != 0,
        reminders_overrides: serde_json::from_str(&overrides_json).unwrap_or_default(),
        organizer_email: row.get("organizer_email")?,
        organizer_display_name: row.get("organizer_display_name")?,
        is_organizer: row.get::<_, i64>("is_organizer")? != 0,
        guests_can_modify: row.get::<_, i64>("guests_can_modify")? != 0,
        self_rsvp: RsvpStatus::from_db(&self_rsvp_str),
        attendees: serde_json::from_str::<Vec<Attendee>>(&attendees_json).unwrap_or_default(),
        conference_url: row.get("conference_url")?,
        conference_data_json: row.get("conference_data_json")?,
        pending_meet: row.get::<_, i64>("pending_meet")? != 0,
        pending_send_updates: pending_send_str.as_deref().and_then(SendUpdates::from_db),
        provenance: Provenance::from_db(&provenance_str),
        etag: row.get("etag")?,
        updated_at: row.get("updated_at")?,
        deleted_at: row.get("deleted_at")?,
    })
}

fn map_task_list_row(row: &Row<'_>) -> rusqlite::Result<TaskListRecord> {
    let provenance_str: String = row.get("provenance")?;
    Ok(TaskListRecord {
        id: row.get("id")?,
        title: row.get("title")?,
        is_default: row.get::<_, i64>("is_default")? != 0,
        provenance: Provenance::from_db(&provenance_str),
        updated_at: row.get("updated_at")?,
        etag: row.get("etag")?,
        deleted_at: row.get("deleted_at")?,
    })
}

fn map_task_row(row: &Row<'_>) -> rusqlite::Result<TaskRecord> {
    let status_str: String = row.get("status")?;
    let provenance_str: String = row.get("provenance")?;
    Ok(TaskRecord {
        id: row.get("id")?,
        task_list_id: row.get("task_list_id")?,
        title: row.get("title")?,
        notes: row.get("notes")?,
        due_date: row.get("due_date")?,
        status: TaskStatus::from_db(&status_str),
        completed_at: row.get("completed_at")?,
        position: row.get("position")?,
        parent_task_id: row.get("parent_task_id")?,
        provenance: Provenance::from_db(&provenance_str),
        updated_at: row.get("updated_at")?,
        etag: row.get("etag")?,
        deleted_at: row.get("deleted_at")?,
    })
}

fn map_account_row(row: &Row<'_>) -> rusqlite::Result<AccountRecord> {
    let status_str: String = row.get("status")?;
    Ok(AccountRecord {
        id: row.get("id")?,
        provider: row.get("provider")?,
        account_email: row.get("account_email")?,
        display_name: row.get("display_name")?,
        is_primary: row.get::<_, i64>("is_primary")? != 0,
        status: AccountStatus::from_db(&status_str),
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        revoked_at: row.get("revoked_at")?,
    })
}

fn map_sync_queue_row(row: &Row<'_>) -> rusqlite::Result<SyncQueueOp> {
    let entity_type: String = row.get("entity_type")?;
    let action: String = row.get("action")?;
    let status: String = row.get("status")?;
    Ok(SyncQueueOp {
        id: row.get("id")?,
        txn_group_id: row.get("txn_group_id")?,
        step_index: row.get("step_index")?,
        entity_type: SyncQueueEntity::from_db(&entity_type),
        entity_id: row.get("entity_id")?,
        action: SyncQueueAction::from_db(&action),
        payload_json: row.get("payload_json")?,
        status: SyncQueueStatus::from_db(&status),
        retry_count: row.get::<_, i64>("retry_count")?.max(0) as u32,
        retry_after: row.get("retry_after")?,
        last_error: row.get("last_error")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_conflict_row(row: &Row<'_>) -> rusqlite::Result<SyncConflictDto> {
    let entity_str: String = row.get("entity_type")?;
    let status_str: String = row.get("status")?;
    let entity_type = match entity_str.as_str() {
        "calendar" => ConflictEntityType::Calendar,
        "task" => ConflictEntityType::Task,
        _ => ConflictEntityType::Event,
    };
    let status = match status_str.as_str() {
        "restored" => ConflictStatus::Restored,
        "dismissed" => ConflictStatus::Dismissed,
        _ => ConflictStatus::Open,
    };
    Ok(SyncConflictDto {
        id: row.get("id")?,
        entity_type,
        entity_id: row.get("entity_id")?,
        summary: row.get("summary")?,
        local_snapshot_json: row.get("local_snapshot_json")?,
        remote_snapshot_json: row.get("remote_snapshot_json")?,
        reason: row.get("reason")?,
        status,
        created_at: row.get("created_at")?,
        expires_at: row.get("expires_at")?,
    })
}

fn replace_json_id(val: &mut serde_json::Value, old_id: &str, new_id: &str) -> bool {
    let mut changed = false;
    match val {
        serde_json::Value::String(s) => {
            if s == old_id {
                *s = new_id.to_string();
                changed = true;
            }
        }
        serde_json::Value::Array(arr) => {
            for item in arr {
                if replace_json_id(item, old_id, new_id) {
                    changed = true;
                }
            }
        }
        serde_json::Value::Object(map) => {
            for v in map.values_mut() {
                if replace_json_id(v, old_id, new_id) {
                    changed = true;
                }
            }
        }
        _ => {}
    }
    changed
}

fn resolve_id_in_map(map: &HashMap<String, String>, id: &str) -> String {
    let mut cur = id;
    for _ in 0..8 {
        let Some(next) = map.get(cur) else {
            break;
        };
        if next == cur {
            break;
        }
        cur = next.as_str();
    }
    cur.to_string()
}

fn resolve_remapped_id(lock: &Arc<Mutex<HashMap<String, String>>>, id: &str) -> String {
    let Ok(guard) = lock.lock() else {
        return id.to_string();
    };
    resolve_id_in_map(&guard, id)
}

// -------------------------------------------------------------------------
// 0.5.3 overlay: versioned JSON backup / restore over every gcalendar table
// -------------------------------------------------------------------------

/// The real (non-FTS) gcalendar tables a backup snapshot carries. The FTS
/// virtual tables (`events_fts` / `tasks_fts`) are derived indexes rebuilt on
/// restore and are never stored in the file.
const BACKUP_TABLES: &[&str] = &[
    "accounts",
    "calendars",
    "events",
    "fired_reminders",
    "snoozed_reminders",
    "task_lists",
    "tasks",
    "sync_queue",
    "sync_conflicts",
    "settings",
    "sync_issues",
    "saved_searches",
    "event_templates",
    "sync_log_lines",
];

/// FK-safe delete order for a restore: children before parents
/// (events -> calendars, tasks -> task_lists); the rest have no FKs.
const RESTORE_DELETE_ORDER: &[&str] = &[
    "events",
    "tasks",
    "sync_queue",
    "sync_conflicts",
    "sync_issues",
    "fired_reminders",
    "snoozed_reminders",
    "calendars",
    "task_lists",
    "settings",
    "saved_searches",
    "event_templates",
    "sync_log_lines",
    "accounts",
];

/// 0.24.0 overlay: persisted sync-log ring capacity (oldest lines dropped).
const SYNC_LOG_CAP: i64 = 200;

#[derive(Debug, Serialize, Deserialize)]
struct BackupDoc {
    version: Option<i32>,
    #[serde(default)]
    tables: BTreeMap<String, Vec<serde_json::Value>>,
}

/// JSON -> rusqlite binding: nulls stay null, bools bind as 0/1, numbers as
/// i64 when lossless else f64, strings as text (base64-decoded for BLOB
/// columns), nested values as their JSON text.
fn json_to_rusqlite(
    v: &serde_json::Value,
    blob: bool,
) -> Result<rusqlite::types::Value, AppError> {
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
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(s)
                    .map_err(|_| AppError::validation("backup.corrupt"))?;
                rusqlite::types::Value::Blob(bytes)
            } else {
                rusqlite::types::Value::Text(s.clone())
            }
        }
        J::Array(_) | J::Object(_) => rusqlite::types::Value::Text(v.to_string()),
    })
}

fn table_exists(conn: &Connection, name: &str) -> bool {
    conn.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
        params![name],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        > 0
}

fn column_names(conn: &Connection, table: &str) -> Result<Vec<String>, AppError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(AppError::from)
}

fn table_column_types(conn: &Connection, table: &str) -> Result<Vec<String>, AppError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(2))?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(AppError::from)
}

fn table_rows(conn: &Connection, table: &str) -> Result<Vec<serde_json::Value>, AppError> {
    let sql = format!("SELECT * FROM {table}");
    let mut stmt = conn.prepare(&sql)?;
    let n_cols = stmt.column_count();
    let cols: Vec<String> = (0..n_cols)
        .map(|i| stmt.column_name(i).map(str::to_string))
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mapped = stmt.query_map([], |row| {
        let mut obj = serde_json::Map::new();
        for (i, c) in cols.iter().enumerate() {
            let v = match row.get_ref(i)? {
                rusqlite::types::ValueRef::Null => serde_json::Value::Null,
                rusqlite::types::ValueRef::Integer(i) => serde_json::Value::Number(i.into()),
                rusqlite::types::ValueRef::Real(f) => serde_json::Value::Number(
                    serde_json::Number::from_f64(f)
                        .unwrap_or_else(|| serde_json::Number::from(0)),
                ),
                rusqlite::types::ValueRef::Text(b) => {
                    serde_json::Value::String(String::from_utf8_lossy(b).into_owned())
                }
                rusqlite::types::ValueRef::Blob(b) => serde_json::Value::String(
                    base64::engine::general_purpose::STANDARD.encode(b),
                ),
            };
            obj.insert(c.clone(), v);
        }
        Ok(serde_json::Value::Object(obj))
    })?;
    mapped
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(AppError::from)
}

fn rebuild_fts(conn: &Connection) -> Result<(), AppError> {
    conn.execute("INSERT INTO events_fts(events_fts) VALUES('rebuild')", [])?;
    conn.execute("INSERT INTO tasks_fts(tasks_fts) VALUES('rebuild')", [])?;
    Ok(())
}

fn restore_table(
    conn: &Connection,
    table: &str,
    cols: &[String],
    col_types: &[String],
    rows: &[serde_json::Value],
) -> Result<usize, AppError> {
    if cols.is_empty() {
        return Ok(0);
    }
    let mut inserted = 0usize;
    for row in rows {
        let Some(obj) = row.as_object() else {
            continue;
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

fn parse_backup_doc(raw: &str) -> Result<(i32, BackupDoc), AppError> {
    let doc: BackupDoc =
        serde_json::from_str(raw).map_err(|_| AppError::validation("backup.corrupt"))?;
    let version = doc
        .version
        .ok_or_else(|| AppError::validation("backup.corrupt"))?;
    if (version - CURRENT_SCHEMA_VERSION).abs() > 1 {
        return Err(AppError::validation("backup.version_mismatch"));
    }
    Ok((version, doc))
}

impl Db {
    fn lock_conn(&self) -> Result<std::sync::MutexGuard<'_, rusqlite::Connection>, AppError> {
        self.conn.lock().map_err(|_| AppError::db("DB mutex poisoned"))
    }

    pub fn resolve_calendar_id(&self, id: &str) -> String {
        resolve_remapped_id(&self.remapped_calendar_ids, id)
    }

    pub fn resolve_event_id(&self, id: &str) -> String {
        resolve_remapped_id(&self.remapped_event_ids, id)
    }

    pub fn resolve_task_id(&self, id: &str) -> String {
        resolve_remapped_id(&self.remapped_task_ids, id)
    }

    // -------------------------------------------------------------------------
    // Settings
    // -------------------------------------------------------------------------

    pub fn get_setting_raw(&self, key: &str) -> Result<Option<String>, AppError> {
        let conn = self.lock_conn()?;
        let val = conn
            .query_row(
                "SELECT value_json FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val)
    }

    pub fn set_setting_raw(&self, key: &str, value_json: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO settings (key, value_json, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, updated_at = excluded.updated_at",
            params![key, value_json, now_utc_iso()],
        )?;
        Ok(())
    }

    pub fn get_settings(&self) -> Result<AppSettings, AppError> {
        match self.get_setting_raw("app_settings")? {
            Some(raw) => Ok(serde_json::from_str(&raw)?),
            None => Ok(AppSettings::default()),
        }
    }

    pub fn save_settings(&self, settings: &AppSettings) -> Result<(), AppError> {
        let raw = serde_json::to_string(settings)?;
        self.set_setting_raw("app_settings", &raw)
    }

    // -------------------------------------------------------------------------
    // Accounts (schema V6 multi-account foundation)
    // -------------------------------------------------------------------------

    pub fn list_accounts(&self) -> Result<Vec<AccountRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM accounts ORDER BY is_primary DESC, created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map([], map_account_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn upsert_account(&self, account: &AccountRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO accounts(
                id, provider, account_email, display_name, is_primary, status,
                created_at, updated_at, revoked_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                provider = excluded.provider,
                account_email = excluded.account_email,
                display_name = excluded.display_name,
                is_primary = excluded.is_primary,
                status = excluded.status,
                updated_at = excluded.updated_at,
                revoked_at = excluded.revoked_at",
            params![
                account.id,
                account.provider,
                account.account_email,
                account.display_name,
                i64::from(account.is_primary),
                account.status.as_str(),
                account.created_at,
                account.updated_at,
                account.revoked_at,
            ],
        )?;
        Ok(())
    }

    /// Insert an account only when its id is not already present, leaving any
    /// existing row's metadata/status untouched.
    pub fn insert_account_if_missing(&self, account: &AccountRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR IGNORE INTO accounts(
                id, provider, account_email, display_name, is_primary, status,
                created_at, updated_at, revoked_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                account.id,
                account.provider,
                account.account_email,
                account.display_name,
                i64::from(account.is_primary),
                account.status.as_str(),
                account.created_at,
                account.updated_at,
                account.revoked_at,
            ],
        )?;
        Ok(())
    }

    /// Atomically remove an account and cascade every account-scoped row:
    /// reminders/snoozes, queue, conflicts, sync issues, tasks, task lists,
    /// events and calendars. Rows of other accounts stay untouched.
    pub fn remove_account(&self, account_id: &str) -> Result<(), AppError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM snoozed_reminders
             WHERE event_id IN (SELECT id FROM events WHERE account_id = ?1)",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM fired_reminders WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM sync_queue WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM sync_conflicts WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute(
            "DELETE FROM sync_issues WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute("DELETE FROM tasks WHERE account_id = ?1", params![account_id])?;
        tx.execute(
            "DELETE FROM task_lists WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute("DELETE FROM events WHERE account_id = ?1", params![account_id])?;
        tx.execute(
            "DELETE FROM calendars WHERE account_id = ?1",
            params![account_id],
        )?;
        tx.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
        tx.commit()?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 0.5.3 overlay: versioned JSON backup / restore
    // -------------------------------------------------------------------------

    /// Write every gcalendar real table as `{ version, tables }` JSON to `path`.
    /// The destination must not be the live store file itself.
    pub fn backup_to(&self, path: &str) -> Result<BackupSummary, AppError> {
        let path = path.trim();
        if path.is_empty() {
            return Err(AppError::validation("Backup path is required"));
        }
        if let Some(live) = self.path.as_deref() {
            if Path::new(live) == Path::new(path) {
                return Err(AppError::validation("backup destination is the live store"));
            }
        }
        let conn = self.lock_conn()?;
        let mut tables = BTreeMap::new();
        for t in BACKUP_TABLES {
            tables.insert((*t).to_string(), table_rows(&conn, t)?);
        }
        let summary = BackupSummary {
            version: CURRENT_SCHEMA_VERSION,
            tables: tables
                .iter()
                .map(|(t, rows)| (t.clone(), rows.len()))
                .collect(),
        };
        let doc = BackupDoc {
            version: Some(CURRENT_SCHEMA_VERSION),
            tables,
        };
        let raw = serde_json::to_string_pretty(&doc)?;
        std::fs::write(path, raw)
            .map_err(|e| AppError::db(format!("Failed to write backup: {e}")))?;
        Ok(summary)
    }

    /// Read-only inspection of a backup file: validates the version (<= 1
    /// schema step from current) and counts rows / unknown tables.
    pub fn inspect_backup(&self, path: &str) -> Result<BackupInspect, AppError> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| AppError::db(format!("Failed to read backup: {e}")))?;
        self.inspect_backup_str(&raw)
    }

    pub fn inspect_backup_str(&self, raw: &str) -> Result<BackupInspect, AppError> {
        let (version, doc) = parse_backup_doc(raw)?;
        let conn = self.lock_conn()?;
        let mut tables = BTreeMap::new();
        let mut unknown = 0usize;
        let mut row_total = 0usize;
        for (name, rows) in &doc.tables {
            row_total += rows.len();
            if !BACKUP_TABLES.contains(&name.as_str()) || !table_exists(&conn, name) {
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

    /// Replace every gcalendar real table with the backup file's rows, skipping
    /// unknown tables (counted), pinning the schema version to current and
    /// rebuilding the FTS indexes.
    pub fn restore_from(&self, path: &str) -> Result<RestoreSummary, AppError> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| AppError::db(format!("Failed to read backup: {e}")))?;
        self.restore_from_str(&raw)
    }

    pub fn restore_from_str(&self, raw: &str) -> Result<RestoreSummary, AppError> {
        let (version, doc) = parse_backup_doc(raw)?;
        let mut conn = self.lock_conn()?;
        let mut shape: BTreeMap<String, (Vec<String>, Vec<String>)> = BTreeMap::new();
        let mut existing: HashSet<String> = HashSet::new();
        for t in BACKUP_TABLES {
            if table_exists(&conn, t) {
                existing.insert((*t).to_string());
                shape.insert(
                    (*t).to_string(),
                    (column_names(&conn, t)?, table_column_types(&conn, t)?),
                );
            }
        }
        let mut tables = BTreeMap::new();
        let mut skipped_unknown = 0usize;
        {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            for t in RESTORE_DELETE_ORDER {
                if existing.contains(*t) {
                    tx.execute(&format!("DELETE FROM {t}"), [])?;
                }
            }
            for (name, rows) in &doc.tables {
                if !BACKUP_TABLES.contains(&name.as_str()) || !existing.contains(name.as_str()) {
                    skipped_unknown += 1;
                    continue;
                }
                let (cols, col_types) = &shape[name.as_str()];
                tables.insert(
                    name.clone(),
                    restore_table(&tx, name, cols, col_types, rows)?,
                );
            }
            let accounts_count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM accounts",
                [],
                |r| r.get(0),
            )?;
            if accounts_count == 0 {
                seed_and_backfill_accounts(&tx)?;
            }
            tx.pragma_update(None, "user_version", CURRENT_SCHEMA_VERSION)?;
            tx.commit()?;
        }
        rebuild_fts(&conn)?;
        Ok(RestoreSummary {
            version,
            tables,
            skipped_unknown_tables: skipped_unknown,
        })
    }

    // -------------------------------------------------------------------------
    // Calendars
    // -------------------------------------------------------------------------

    pub fn list_calendars(&self) -> Result<Vec<CalendarRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM calendars WHERE deleted_at IS NULL ORDER BY is_primary DESC, summary COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], map_calendar_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_calendar(&self, id: &str) -> Result<Option<CalendarRecord>, AppError> {
        let conn = self.lock_conn()?;
        let cal = conn
            .query_row(
                "SELECT * FROM calendars WHERE id = ?1 AND deleted_at IS NULL",
                params![id],
                map_calendar_row,
            )
            .optional()?;
        Ok(cal)
    }

    pub fn get_calendar_including_deleted(&self, id: &str) -> Result<Option<CalendarRecord>, AppError> {
        let conn = self.lock_conn()?;
        let cal = conn
            .query_row(
                "SELECT * FROM calendars WHERE id = ?1",
                params![id],
                map_calendar_row,
            )
            .optional()?;
        Ok(cal)
    }

    pub fn upsert_calendar(&self, cal: &CalendarRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        upsert_calendar_conn(&conn, cal)
    }

    pub fn merge_remote_calendar_etag(
        &self,
        calendar_id: &str,
        etag: Option<&str>,
    ) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE calendars SET etag = COALESCE(?2, etag), provenance = 'google' WHERE id = ?1",
            params![calendar_id, etag],
        )?;
        Ok(())
    }

    pub fn soft_delete_calendar(&self, calendar_id: &str, deleted_at: &str) -> Result<(), AppError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM fired_reminders WHERE event_id IN (SELECT id FROM events WHERE calendar_id = ?1)",
            params![calendar_id],
        )?;
        tx.execute(
            "DELETE FROM snoozed_reminders WHERE event_id IN (SELECT id FROM events WHERE calendar_id = ?1)",
            params![calendar_id],
        )?;
        tx.execute(
            "UPDATE events SET status = 'cancelled', deleted_at = ?2, updated_at = ?2 WHERE calendar_id = ?1 AND deleted_at IS NULL",
            params![calendar_id, deleted_at],
        )?;
        tx.execute(
            "UPDATE calendars SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![calendar_id, deleted_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn has_pending_events_for_calendar(&self, calendar_id: &str) -> Result<bool, AppError> {
        let conn = self.lock_conn()?;
        let linked_in_events: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sync_queue sq
                 JOIN events e ON e.id = sq.entity_id
                 WHERE sq.entity_type = 'event'
                   AND sq.status IN ('pending', 'in_flight', 'failed')
                   AND e.calendar_id = ?1
                 LIMIT 1",
                params![calendar_id],
                |r| r.get(0),
            )
            .optional()?;
        if linked_in_events.is_some() {
            return Ok(true);
        }

        let mut stmt = conn.prepare(
            "SELECT payload_json FROM sync_queue
             WHERE entity_type = 'event'
               AND status IN ('pending', 'in_flight', 'failed')",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        for row in rows {
            let raw = row?;
            if !raw.contains(calendar_id) {
                continue;
            }
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) {
                if payload_targets_calendar(&json, calendar_id, true) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn delete_calendar_atomically(&self, calendar_id: &str) -> Result<CalendarRecord, AppError> {
        let mut conn = self.lock_conn()?;
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&cal_remap_snapshot, calendar_id);

        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let cal = tx
            .query_row(
                "SELECT * FROM calendars WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_calendar_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Calendar not found"))?;

        if cal.is_primary {
            return Err(AppError::forbidden("Primary calendar cannot be deleted"));
        }

        let now = now_utc_iso();
        tx.execute(
            "DELETE FROM fired_reminders WHERE event_id IN (SELECT id FROM events WHERE calendar_id = ?1)",
            params![&resolved_id],
        )?;
        tx.execute(
            "DELETE FROM snoozed_reminders WHERE event_id IN (SELECT id FROM events WHERE calendar_id = ?1)",
            params![&resolved_id],
        )?;

        let mut txn_groups_to_delete: HashSet<String> = HashSet::new();
        {
            let mut stmt = tx.prepare(
                "SELECT sq.txn_group_id, sq.entity_id, sq.payload_json,
                        EXISTS(SELECT 1 FROM events e WHERE e.id = sq.entity_id AND e.calendar_id = ?1)
                 FROM sync_queue sq
                 WHERE sq.entity_type = 'event'",
            )?;
            let rows = stmt.query_map(params![&resolved_id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, bool>(3)?,
                ))
            })?;
            for row in rows {
                let (grp_id, _eid, payload_raw, in_cal) = row?;
                if in_cal {
                    txn_groups_to_delete.insert(grp_id);
                } else if payload_raw.contains(&resolved_id) {
                    if let Ok(json) = serde_json::from_str::<serde_json::Value>(&payload_raw) {
                        if payload_targets_calendar(&json, &resolved_id, false) {
                            txn_groups_to_delete.insert(grp_id);
                        }
                    }
                }
            }
        }
        for grp_id in txn_groups_to_delete {
            tx.execute(
                "DELETE FROM sync_queue WHERE txn_group_id = ?1",
                params![grp_id],
            )?;
        }

        tx.execute(
            "UPDATE events SET status = 'cancelled', deleted_at = ?2, updated_at = ?2
             WHERE calendar_id = ?1 AND deleted_at IS NULL",
            params![&resolved_id, &now],
        )?;
        tx.execute(
            "UPDATE calendars SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![&resolved_id, &now],
        )?;
        tx.execute(
            "DELETE FROM sync_queue WHERE entity_type = 'calendar' AND entity_id = ?1",
            params![&resolved_id],
        )?;

        if cal.provenance == Provenance::Google && !resolved_id.starts_with("local_cal_") {
            insert_sync_op_conn(
                &tx,
                &NewSyncQueueOp {
                    txn_group_id: Uuid::new_v4().to_string(),
                    step_index: 0,
                    entity_type: SyncQueueEntity::Calendar,
                    entity_id: resolved_id.clone(),
                    action: SyncQueueAction::Delete,
                    payload_json: serde_json::json!({
                        "accessRole": cal.access_role.as_str(),
                    })
                    .to_string(),
                },
                &now,
            )?;
        }

        tx.commit()?;
        Ok(cal)
    }

    pub fn set_calendar_sync_token(&self, calendar_id: &str, sync_token: Option<&str>) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE calendars SET sync_token = ?2, updated_at = ?3 WHERE id = ?1",
            params![calendar_id, sync_token, now_utc_iso()],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Events
    // -------------------------------------------------------------------------

    pub fn get_event(&self, id: &str) -> Result<Option<EventRecord>, AppError> {
        let conn = self.lock_conn()?;
        let ev = conn
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                params![id],
                map_event_row,
            )
            .optional()?;
        Ok(ev)
    }

    pub fn get_event_including_deleted(&self, id: &str) -> Result<Option<EventRecord>, AppError> {
        let conn = self.lock_conn()?;
        let ev = conn
            .query_row("SELECT * FROM events WHERE id = ?1", params![id], map_event_row)
            .optional()?;
        Ok(ev)
    }

    pub fn upsert_event(&self, ev: &EventRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        upsert_event_conn(&conn, ev)
    }

    /// Batch variant of `upsert_event`: writes all events in one IMMEDIATE
    /// transaction, reusing `upsert_event_conn` so INSERT ON CONFLICT/FTS
    /// trigger semantics stay identical. On any failure the whole batch is
    /// rolled back atomically. Returns true when at least one event was written.
    pub fn upsert_events_batch(&self, events: &[EventRecord]) -> Result<bool, AppError> {
        if events.is_empty() {
            return Ok(false);
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for ev in events {
            upsert_event_conn(&tx, ev)?;
        }
        tx.commit()?;
        Ok(true)
    }

    pub fn apply_split_plan(&self, plan: &SplitPlan) -> Result<(), AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Remap mutex poisoned"))?
            .clone();
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_utc_iso();
        apply_split_plan_in_tx(&tx, &remap_snapshot, &cal_remap_snapshot, plan, &now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_event_atomically(
        &self,
        event_id: &str,
        scope: EditScope,
        instance_start: Option<&str>,
        send_updates: Option<SendUpdates>,
    ) -> Result<SplitPlan, AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Event remap mutex poisoned"))?
            .clone();
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&remap_snapshot, event_id);

        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let target = tx
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_event_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Event not found"))?;

        if let Some(cal) = tx
            .query_row(
                "SELECT * FROM calendars WHERE id = ?1 AND deleted_at IS NULL",
                params![&target.calendar_id],
                map_calendar_row,
            )
            .optional()?
        {
            if matches!(
                cal.access_role,
                AccessRole::Reader | AccessRole::FreeBusyReader
            ) {
                return Err(AppError::forbidden(
                    "Cannot delete events on a read-only calendar",
                ));
            }
        }

        let maybe_master = match &target.recurring_event_id {
            Some(mid) => {
                let resolved_mid = resolve_id_in_map(&remap_snapshot, mid);
                tx.query_row(
                    "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                    params![resolved_mid],
                    map_event_row,
                )
                .optional()?
            }
            None => None,
        };
        let master_id = target
            .recurring_event_id
            .as_deref()
            .unwrap_or(&target.id);
        let all_exceptions = {
            let mut stmt = tx.prepare(
                "SELECT * FROM events
                 WHERE recurring_event_id = ?1 AND deleted_at IS NULL
                 ORDER BY original_start_time ASC",
            )?;
            let rows = stmt.query_map(params![master_id], map_event_row)?;
            let mut list = Vec::new();
            for row in rows {
                list.push(row?);
            }
            list
        };

        let now = now_utc_iso();
        let plan = plan_event_delete(
            &target,
            maybe_master.as_ref(),
            &all_exceptions,
            scope,
            instance_start,
            send_updates,
            &now,
        )?;
        apply_split_plan_in_tx(&tx, &remap_snapshot, &cal_remap_snapshot, &plan, &now)?;

        let effective_all = scope == EditScope::All
            || (target.rrule.is_none() && target.recurring_event_id.is_none());
        if effective_all {
            if plan.resulting_event_id.starts_with("local_") {
                tx.execute(
                    "DELETE FROM sync_queue
                     WHERE txn_group_id IN (
                         SELECT DISTINCT txn_group_id FROM sync_queue
                         WHERE entity_type = 'event' AND entity_id = ?1
                     )",
                    params![&plan.resulting_event_id],
                )?;
            }
            if target.id.starts_with("local_") && target.id != plan.resulting_event_id {
                tx.execute(
                    "DELETE FROM sync_queue
                     WHERE txn_group_id IN (
                         SELECT DISTINCT txn_group_id FROM sync_queue
                         WHERE entity_type = 'event' AND entity_id = ?1
                     )",
                    params![&target.id],
                )?;
            }
        }

        tx.commit()?;
        Ok(plan)
    }

    /// 0.10.0/0.16.0 overlay: duplicate an event atomically under the next
    /// free `local-dup-{n}` id, preserving reminders, RRULE/EXDATE/RDATE and
    /// conference data, and queue its Google create op when applicable.
    pub fn duplicate_event_atomically(
        &self,
        event_id: &str,
        title_suffix: &str,
    ) -> Result<SplitPlan, AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Event remap mutex poisoned"))?
            .clone();
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&remap_snapshot, event_id);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let target = tx
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_event_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Event not found"))?;
        check_event_calendar_writable_in_tx(
            &tx,
            &target.calendar_id,
            "Cannot create events on a read-only calendar",
        )?;

        let taken: Vec<String> = {
            let mut stmt = tx.prepare("SELECT id FROM events")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            let mut ids = Vec::new();
            for row in rows {
                ids.push(row?);
            }
            ids
        };
        let new_id = gcalendar_core::models::next_local_dup_id(&taken);
        let now = now_utc_iso();
        let plan = plan_event_duplicate(&target, &new_id, title_suffix, &now)?;
        apply_split_plan_in_tx(&tx, &remap_snapshot, &cal_remap_snapshot, &plan, &now)?;
        tx.commit()?;
        Ok(plan)
    }

    /// 0.16.0 overlay: turn a recurring series into a plain one-off atomically.
    pub fn make_one_off_event_atomically(
        &self,
        event_id: &str,
        send_updates: Option<SendUpdates>,
    ) -> Result<SplitPlan, AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Event remap mutex poisoned"))?
            .clone();
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&remap_snapshot, event_id);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let target = tx
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_event_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Event not found"))?;
        let maybe_master = match &target.recurring_event_id {
            Some(mid) => {
                let resolved_mid = resolve_id_in_map(&remap_snapshot, mid);
                tx.query_row(
                    "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                    params![resolved_mid],
                    map_event_row,
                )
                .optional()?
            }
            None => None,
        };
        let master_ref = maybe_master.as_ref().unwrap_or(&target);
        check_event_calendar_writable_in_tx(
            &tx,
            &master_ref.calendar_id,
            "Cannot modify events on a read-only calendar",
        )?;
        let master_id = target
            .recurring_event_id
            .as_deref()
            .map(|mid| resolve_id_in_map(&remap_snapshot, mid))
            .unwrap_or_else(|| target.id.clone());
        let all_exceptions = load_active_exceptions_in_tx(&tx, &master_id)?;

        let now = now_utc_iso();
        let plan = plan_event_make_one_off(
            &target,
            maybe_master.as_ref(),
            &all_exceptions,
            send_updates,
            &now,
        )?;
        apply_split_plan_in_tx(&tx, &remap_snapshot, &cal_remap_snapshot, &plan, &now)?;
        tx.commit()?;
        Ok(plan)
    }

    /// 0.9.0 overlay: skip a single occurrence atomically (EXDATE append).
    pub fn skip_event_occurrence_atomically(
        &self,
        event_id: &str,
        instance_start: &str,
        send_updates: Option<SendUpdates>,
    ) -> Result<SplitPlan, AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Event remap mutex poisoned"))?
            .clone();
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&remap_snapshot, event_id);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let target = tx
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_event_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Event not found"))?;
        let maybe_master = match &target.recurring_event_id {
            Some(mid) => {
                let resolved_mid = resolve_id_in_map(&remap_snapshot, mid);
                tx.query_row(
                    "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                    params![resolved_mid],
                    map_event_row,
                )
                .optional()?
            }
            None => None,
        };
        let master_ref = maybe_master.as_ref().unwrap_or(&target);
        check_event_calendar_writable_in_tx(
            &tx,
            &master_ref.calendar_id,
            "Cannot modify events on a read-only calendar",
        )?;

        let now = now_utc_iso();
        let plan = plan_event_skip_occurrence(
            &target,
            maybe_master.as_ref(),
            Some(instance_start),
            send_updates,
            &now,
        )?;
        apply_split_plan_in_tx(&tx, &remap_snapshot, &cal_remap_snapshot, &plan, &now)?;
        tx.commit()?;
        Ok(plan)
    }

    /// 0.9.0 overlay: end a recurring series from an occurrence atomically.
    pub fn end_series_event_atomically(
        &self,
        event_id: &str,
        instance_start: &str,
        send_updates: Option<SendUpdates>,
    ) -> Result<SplitPlan, AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Event remap mutex poisoned"))?
            .clone();
        let cal_remap_snapshot = self
            .remapped_calendar_ids
            .lock()
            .map_err(|_| AppError::db("Calendar remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&remap_snapshot, event_id);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let target = tx
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_event_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Event not found"))?;
        let maybe_master = match &target.recurring_event_id {
            Some(mid) => {
                let resolved_mid = resolve_id_in_map(&remap_snapshot, mid);
                tx.query_row(
                    "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NULL",
                    params![resolved_mid],
                    map_event_row,
                )
                .optional()?
            }
            None => None,
        };
        let master_ref = maybe_master.as_ref().unwrap_or(&target);
        check_event_calendar_writable_in_tx(
            &tx,
            &master_ref.calendar_id,
            "Cannot modify events on a read-only calendar",
        )?;
        let master_id = target
            .recurring_event_id
            .as_deref()
            .map(|mid| resolve_id_in_map(&remap_snapshot, mid))
            .unwrap_or_else(|| target.id.clone());
        let all_exceptions = load_active_exceptions_in_tx(&tx, &master_id)?;

        let now = now_utc_iso();
        let plan = plan_event_end_series(
            &target,
            maybe_master.as_ref(),
            &all_exceptions,
            Some(instance_start),
            send_updates,
            &now,
        )?;
        apply_split_plan_in_tx(&tx, &remap_snapshot, &cal_remap_snapshot, &plan, &now)?;
        tx.commit()?;
        Ok(plan)
    }

    /// Undo path for the delete/undo toast: clear the tombstone on the deleted
    /// event (and, for a series delete, on its tombstoned exceptions), cancel
    /// the queued Google `delete` ops so the next sync does not erase the
    /// restored rows remotely, and re-queue the restored rows' own `patch` op
    /// (the same outbox shape as undoing a one-off delete).
    pub fn restore_deleted_event(
        &self,
        event_id: &str,
        scope: EditScope,
    ) -> Result<Vec<EventRecord>, AppError> {
        let mut conn = self.lock_conn()?;
        let remap_snapshot = self
            .remapped_event_ids
            .lock()
            .map_err(|_| AppError::db("Event remap mutex poisoned"))?
            .clone();
        let resolved_id = resolve_id_in_map(&remap_snapshot, event_id);
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let target = tx
            .query_row(
                "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NOT NULL",
                params![&resolved_id],
                map_event_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Deleted event not found"))?;

        let mut restore_rows: Vec<EventRecord> = vec![target.clone()];
        if scope == EditScope::All {
            let master_id = target
                .recurring_event_id
                .clone()
                .unwrap_or_else(|| target.id.clone());
            if master_id != target.id {
                if let Some(master_tomb) = tx
                    .query_row(
                        "SELECT * FROM events WHERE id = ?1 AND deleted_at IS NOT NULL",
                        params![&master_id],
                        map_event_row,
                    )
                    .optional()?
                {
                    restore_rows.push(master_tomb);
                }
            }
            let mut stmt = tx.prepare(
                "SELECT * FROM events
                 WHERE recurring_event_id = ?1 AND deleted_at IS NOT NULL
                 ORDER BY original_start_time ASC",
            )?;
            let rows = stmt.query_map(params![&master_id], map_event_row)?;
            for row in rows {
                restore_rows.push(row?);
            }
        }

        let mut seen = HashSet::new();
        restore_rows.retain(|e| seen.insert(e.id.clone()));

        let now = now_utc_iso();
        let mut restored = Vec::with_capacity(restore_rows.len());
        for mut ev in restore_rows {
            ev.deleted_at = None;
            ev.status = EventStatus::Confirmed;
            ev.updated_at = now.clone();
            upsert_event_conn(&tx, &ev)?;

            // Drop the queued delete op(s) for this entity: otherwise the next
            // sync would delete the restored row from Google again.
            tx.execute(
                "DELETE FROM sync_queue
                 WHERE entity_type = 'event' AND entity_id = ?1 AND action = 'delete'",
                params![&ev.id],
            )?;

            if ev.provenance == Provenance::Google {
                let payload = serde_json::json!({
                    "calendarId": ev.calendar_id,
                    "event": ev,
                    "createMeet": ev.pending_meet,
                    "sendUpdates": ev.pending_send_updates.map(|s| s.as_str()),
                    "expectedEtag": ev.etag,
                })
                .to_string();
                insert_sync_op_conn(
                    &tx,
                    &NewSyncQueueOp {
                        txn_group_id: Uuid::new_v4().to_string(),
                        step_index: 0,
                        entity_type: SyncQueueEntity::Event,
                        entity_id: ev.id.clone(),
                        action: SyncQueueAction::Patch,
                        payload_json: payload,
                    },
                    &now,
                )?;
            }
            restored.push(ev);
        }
        tx.commit()?;
        Ok(restored)
    }

    pub fn merge_remote_event_metadata(&self, remote_ev: &EventRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE events
             SET etag = ?1,
                 ical_uid = COALESCE(ical_uid, ?2),
                 conference_url = COALESCE(conference_url, ?3),
                 conference_data_json = COALESCE(conference_data_json, ?4),
                 pending_meet = 0,
                 pending_send_updates = NULL
             WHERE id = ?5",
            params![
                remote_ev.etag,
                remote_ev.ical_uid,
                remote_ev.conference_url,
                remote_ev.conference_data_json,
                remote_ev.id,
            ],
        )?;
        Ok(())
    }

    pub fn merge_remote_task_metadata(&self, remote_task: &TaskRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE tasks
             SET etag = ?1,
                 position = CASE WHEN trim(position) = '' THEN ?2 ELSE position END,
                 parent_task_id = COALESCE(parent_task_id, ?3)
             WHERE id = ?4",
            params![
                remote_task.etag,
                remote_task.position,
                remote_task.parent_task_id,
                remote_task.id,
            ],
        )?;
        Ok(())
    }

    pub fn soft_delete_event(&self, event_id: &str, deleted_at: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE events SET status = 'cancelled', deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![event_id, deleted_at],
        )?;
        Ok(())
    }

    pub fn list_exceptions_for_master(&self, master_id: &str) -> Result<Vec<EventRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM events WHERE recurring_event_id = ?1 AND deleted_at IS NULL ORDER BY original_start_time ASC",
        )?;
        let rows = stmt.query_map(params![master_id], map_event_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_exception_by_original_start(
        &self,
        master_id: &str,
        original_start: &str,
    ) -> Result<Option<EventRecord>, AppError> {
        let conn = self.lock_conn()?;
        let ev = conn
            .query_row(
                "SELECT * FROM events WHERE recurring_event_id = ?1 AND original_start_time = ?2 LIMIT 1",
                params![master_id, original_start],
                map_event_row,
            )
            .optional()?;
        Ok(ev)
    }

    pub fn list_events_for_expansion(
        &self,
        range_start: DateTime<Utc>,
        range_end: DateTime<Utc>,
        calendar_ids: Option<&[String]>,
    ) -> Result<(Vec<EventRecord>, Vec<EventRecord>), AppError> {
        if let Some(ids) = calendar_ids {
            if ids.is_empty() {
                return Ok((Vec::new(), Vec::new()));
            }
        }

        // Pad by +-2 days so local-midnight all-day events and timezone boundary events are never clipped in SQL.
        let padded_start_dt = range_start - Duration::days(2);
        let padded_end_dt = range_end + Duration::days(2);
        let padded_start_rfc = padded_start_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let padded_end_rfc = padded_end_dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let padded_start_ymd = padded_start_dt.format("%Y-%m-%d").to_string();
        let padded_end_ymd = padded_end_dt.format("%Y-%m-%d").to_string();

        let conn = self.lock_conn()?;
        let (cal_clause, cal_params): (String, Vec<String>) = match calendar_ids {
            Some(ids) => {
                let placeholders: Vec<String> = ids
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("?{}", i + 5))
                    .collect();
                (
                    format!(" AND e.calendar_id IN ({})", placeholders.join(",")),
                    ids.to_vec(),
                )
            }
            None => (String::new(), Vec::new()),
        };

        let masters_sql = format!(
            "SELECT e.* FROM events e
             JOIN calendars c ON c.id = e.calendar_id
             WHERE c.deleted_at IS NULL
               AND e.deleted_at IS NULL
               AND e.recurring_event_id IS NULL
               AND (
                   (e.rrule IS NOT NULL AND (
                       (e.is_all_day = 0 AND e.start_at <= ?2) OR
                       (e.is_all_day = 1 AND e.start_at <= ?4)
                   ))
                   OR
                   (e.rrule IS NULL AND (
                       (e.is_all_day = 0 AND e.end_at >= ?1 AND e.start_at <= ?2) OR
                       (e.is_all_day = 1 AND e.end_at >= ?3 AND e.start_at <= ?4)
                   ))
               ){cal_clause}
             ORDER BY e.start_at ASC"
        );

        let exc_sql = format!(
            "SELECT e.* FROM events e
             JOIN calendars c ON c.id = e.calendar_id
             WHERE c.deleted_at IS NULL
               AND e.recurring_event_id IS NOT NULL
               AND (
                   (e.end_at >= ?3 AND e.start_at <= ?2)
                   OR (e.original_start_time IS NOT NULL AND e.original_start_time >= ?3 AND e.original_start_time <= ?2)
               ){cal_clause}
             ORDER BY e.start_at ASC"
        );

        let mut all_params: Vec<rusqlite::types::Value> = vec![
            padded_start_rfc.into(),
            padded_end_rfc.into(),
            padded_start_ymd.into(),
            padded_end_ymd.into(),
        ];
        for id in cal_params {
            all_params.push(id.into());
        }
        let param_refs: Vec<&dyn rusqlite::ToSql> = all_params.iter().map(|v| v as &dyn rusqlite::ToSql).collect();

        let mut masters = Vec::new();
        {
            let mut stmt = conn.prepare(&masters_sql)?;
            let rows = stmt.query_map(param_refs.as_slice(), map_event_row)?;
            for row in rows {
                masters.push(row?);
            }
        }

        let mut exceptions = Vec::new();
        {
            let mut stmt = conn.prepare(&exc_sql)?;
            // Without calendar filters exc_sql only binds ?2/?3 (max index 3),
            // so passing the unused ?4 parameter makes SQLite reject the query.
            let exc_param_count = if calendar_ids.is_some() {
                param_refs.len()
            } else {
                3
            };
            let rows = stmt.query_map(&param_refs[..exc_param_count], map_event_row)?;
            for row in rows {
                exceptions.push(row?);
            }
        }

        Ok((masters, exceptions))
    }

    // -------------------------------------------------------------------------
    // Reminders & Snoozes
    // -------------------------------------------------------------------------

    pub fn is_reminder_fired(
        &self,
        event_id: &str,
        instance_start: &str,
        reminder_minutes: u32,
    ) -> Result<bool, AppError> {
        let conn = self.lock_conn()?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM fired_reminders WHERE event_id = ?1 AND instance_start = ?2 AND reminder_minutes = ?3",
                params![event_id, instance_start, i64::from(reminder_minutes)],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn mark_reminder_fired(
        &self,
        event_id: &str,
        instance_start: &str,
        reminder_minutes: u32,
        fired_at: &str,
    ) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR IGNORE INTO fired_reminders (event_id, instance_start, reminder_minutes, fired_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![event_id, instance_start, i64::from(reminder_minutes), fired_at],
        )?;
        Ok(())
    }

    pub fn insert_snoozed_reminder(
        &self,
        event_id: &str,
        instance_start: &str,
        fire_at: &str,
    ) -> Result<String, AppError> {
        let conn = self.lock_conn()?;
        let id = format!("snooze_{}", Uuid::new_v4().simple());
        conn.execute(
            "INSERT INTO snoozed_reminders (id, event_id, instance_start, fire_at, fired, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![id, event_id, instance_start, fire_at, now_utc_iso()],
        )?;
        Ok(id)
    }

    pub fn list_due_snoozed_reminders(
        &self,
        now_utc: &str,
    ) -> Result<Vec<SnoozedReminderRecord>, AppError> {
        let now_dt = DateTime::parse_from_rfc3339(now_utc.trim())
            .map(|dt| dt.with_timezone(&Utc))
            .map_err(|_| AppError::validation("Invalid RFC 3339 timestamp for snooze check"))?;
        let now_ms = now_dt.timestamp_millis();

        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, event_id, instance_start, fire_at, fired, created_at
             FROM snoozed_reminders
             WHERE fired = 0",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SnoozedReminderRecord {
                id: row.get(0)?,
                event_id: row.get(1)?,
                instance_start: row.get(2)?,
                fire_at: row.get(3)?,
                fired: row.get::<_, i64>(4)? != 0,
                created_at: row.get(5)?,
            })
        })?;
        let mut due_with_ts: Vec<(i64, SnoozedReminderRecord)> = Vec::new();
        for row in rows {
            let rec = row?;
            if let Ok(fire_dt) = DateTime::parse_from_rfc3339(rec.fire_at.trim()) {
                let fire_ms = fire_dt.with_timezone(&Utc).timestamp_millis();
                if fire_ms <= now_ms {
                    due_with_ts.push((fire_ms, rec));
                }
            }
        }
        due_with_ts.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.created_at.cmp(&b.1.created_at)));
        Ok(due_with_ts.into_iter().map(|(_, rec)| rec).collect())
    }

    pub fn mark_snoozed_fired(&self, id: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE snoozed_reminders SET fired = 1 WHERE id = ?1",
            params![id],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Task Lists & Tasks
    // -------------------------------------------------------------------------

    pub fn list_task_lists(&self) -> Result<Vec<TaskListRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM task_lists WHERE deleted_at IS NULL ORDER BY is_default DESC, title COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], map_task_list_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn upsert_task_list(&self, tl: &TaskListRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO task_lists (id, title, is_default, etag, provenance, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                title = excluded.title,
                is_default = excluded.is_default,
                etag = excluded.etag,
                provenance = excluded.provenance,
                updated_at = excluded.updated_at,
                deleted_at = excluded.deleted_at",
            params![
                tl.id,
                tl.title,
                i64::from(tl.is_default),
                tl.etag,
                tl.provenance.as_str(),
                tl.updated_at,
                tl.deleted_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_tasks(
        &self,
        task_list_id: Option<&str>,
        include_completed: bool,
    ) -> Result<Vec<TaskRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut sql = String::from("SELECT * FROM tasks WHERE deleted_at IS NULL");
        let mut params_vec: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(tl) = task_list_id {
            params_vec.push(tl.to_string().into());
            sql.push_str(&format!(" AND task_list_id = ?{}", params_vec.len()));
        }
        if !include_completed {
            sql.push_str(" AND status = 'needsAction'");
        }
        sql.push_str(" ORDER BY CASE WHEN due_date IS NULL THEN 1 ELSE 0 END, due_date ASC, position ASC, updated_at DESC");

        let refs: Vec<&dyn rusqlite::ToSql> =
            params_vec.iter().map(|v| v as &dyn rusqlite::ToSql).collect();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(refs.as_slice(), map_task_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_task(&self, id: &str) -> Result<Option<TaskRecord>, AppError> {
        let conn = self.lock_conn()?;
        let t = conn
            .query_row(
                "SELECT * FROM tasks WHERE id = ?1 AND deleted_at IS NULL",
                params![id],
                map_task_row,
            )
            .optional()?;
        Ok(t)
    }

    pub fn get_task_including_deleted(&self, id: &str) -> Result<Option<TaskRecord>, AppError> {
        let conn = self.lock_conn()?;
        let t = conn
            .query_row("SELECT * FROM tasks WHERE id = ?1", params![id], map_task_row)
            .optional()?;
        Ok(t)
    }

    pub fn upsert_task(&self, task: &TaskRecord) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        upsert_task_conn(&conn, task)
    }

    /// Batch variant of `upsert_task`: writes all tasks in one IMMEDIATE
    /// transaction, reusing `upsert_task_conn` so INSERT ON CONFLICT/FTS
    /// trigger semantics stay identical. On any failure the whole batch is
    /// rolled back atomically. Returns true when at least one task was written.
    pub fn upsert_tasks_batch(&self, tasks: &[TaskRecord]) -> Result<bool, AppError> {
        if tasks.is_empty() {
            return Ok(false);
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for task in tasks {
            upsert_task_conn(&tx, task)?;
        }
        tx.commit()?;
        Ok(true)
    }

    fn with_resolved_task_tx<T, F>(&self, raw_task_id: &str, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&rusqlite::Transaction<'_>, &mut TaskRecord, &str) -> Result<T, AppError>,
    {
        let mut conn = self.lock_conn()?;
        let resolved_id = {
            let remap_guard = self
                .remapped_task_ids
                .lock()
                .map_err(|_| AppError::db("Task remap mutex poisoned"))?;
            resolve_id_in_map(&remap_guard, raw_task_id)
        };
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut task = tx
            .query_row(
                "SELECT * FROM tasks WHERE id = ?1 AND deleted_at IS NULL",
                params![&resolved_id],
                map_task_row,
            )
            .optional()?
            .ok_or_else(|| AppError::not_found("Task not found"))?;
        let now = now_utc_iso();
        let res = f(&tx, &mut task, &now)?;
        tx.commit()?;
        Ok(res)
    }

    pub fn toggle_task_atomically(
        &self,
        task_id: &str,
        completed: bool,
    ) -> Result<TaskRecord, AppError> {
        self.with_resolved_task_tx(task_id, |tx, task, now| {
            task.status = if completed {
                TaskStatus::Completed
            } else {
                TaskStatus::NeedsAction
            };
            task.completed_at = if completed {
                Some(now.to_string())
            } else {
                None
            };
            task.updated_at = now.to_string();
            upsert_task_conn(tx, task)?;
            if task.provenance == Provenance::Google {
                enqueue_task_patch_in_tx(tx, task, now)?;
            }
            Ok(task.clone())
        })
    }

    pub fn update_task_atomically(&self, input: &UpdateTaskInput) -> Result<TaskRecord, AppError> {
        self.with_resolved_task_tx(&input.task_id, |tx, task, now| {
            if let Some(title) = &input.title {
                let trimmed = title.trim().to_string();
                if trimmed.is_empty() {
                    return Err(AppError::validation("Task title cannot be empty"));
                }
                task.title = trimmed;
            }
            if let Some(notes) = &input.notes {
                task.notes = notes.clone();
            }
            if input.clear_due_date == Some(true) {
                task.due_date = None;
            } else if let Some(due) = &input.due_date {
                task.due_date = Some(due.clone());
            }
            if let Some(status) = input.status {
                task.status = status;
                task.completed_at = if status == TaskStatus::Completed {
                    Some(now.to_string())
                } else {
                    None
                };
            }
            task.updated_at = now.to_string();
            upsert_task_conn(tx, task)?;
            if task.provenance == Provenance::Google {
                enqueue_task_patch_in_tx(tx, task, now)?;
            }
            Ok(task.clone())
        })
    }

    pub fn delete_task_atomically(&self, task_id: &str) -> Result<TaskRecord, AppError> {
        self.with_resolved_task_tx(task_id, |tx, task, now| {
            tx.execute(
                "UPDATE tasks SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
                params![&task.id, now],
            )?;
            if task.provenance == Provenance::Google {
                if task.id.starts_with("local_") {
                    tx.execute(
                        "DELETE FROM sync_queue WHERE entity_type = 'task' AND entity_id = ?1",
                        params![&task.id],
                    )?;
                } else {
                    insert_sync_op_conn(
                        tx,
                        &NewSyncQueueOp {
                            txn_group_id: Uuid::new_v4().to_string(),
                            step_index: 0,
                            entity_type: SyncQueueEntity::Task,
                            entity_id: task.id.clone(),
                            action: SyncQueueAction::Delete,
                            payload_json: serde_json::json!({
                                "taskListId": task.task_list_id,
                            })
                            .to_string(),
                        },
                        now,
                    )?;
                }
            }
            Ok(task.clone())
        })
    }

    pub fn migrate_local_atomically(
        &self,
        target_cal_id: Option<&str>,
        target_tl_id: Option<&str>,
        calendars: &[CalendarRecord],
        events: &[EventRecord],
        tasks: &[TaskRecord],
        queue_ops: &[NewSyncQueueOp],
    ) -> Result<MigrationResultDto, AppError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_utc_iso();

        let promoted_cal_ids: HashSet<&str> = calendars.iter().map(|c| c.id.as_str()).collect();
        let needs_target_cal = events
            .iter()
            .any(|ev| !promoted_cal_ids.contains(ev.calendar_id.as_str()));
        if needs_target_cal && target_cal_id.is_none() {
            return Err(AppError::not_found(
                "No connected Google calendar found for migration",
            ));
        }
        if !tasks.is_empty() && target_tl_id.is_none() {
            return Err(AppError::not_found(
                "No connected Google task list found for migration",
            ));
        }

        // Upsert promoted `local_cal_*` sub-calendars before events (FK) and before deleting remaining `local` calendars.
        for cal in calendars {
            upsert_calendar_conn(&tx, cal)?;
        }
        for ev in events {
            upsert_event_conn(&tx, ev)?;
        }
        for task in tasks {
            upsert_task_conn(&tx, task)?;
        }
        for op in queue_ops {
            insert_sync_op_conn(&tx, op, &now)?;
        }

        tx.execute("DELETE FROM calendars WHERE provenance = 'local'", [])?;
        tx.execute("DELETE FROM task_lists WHERE provenance = 'local'", [])?;
        tx.commit()?;

        Ok(MigrationResultDto {
            migrated_events: events.len(),
            migrated_tasks: tasks.len(),
        })
    }

    pub fn soft_delete_task(&self, task_id: &str, deleted_at: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE tasks SET deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![task_id, deleted_at],
        )?;
        Ok(())
    }

    pub fn list_tasks_due_on_or_before(&self, date_ymd: &str) -> Result<Vec<TaskRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM tasks
             WHERE deleted_at IS NULL
               AND status = 'needsAction'
               AND due_date IS NOT NULL
               AND substr(due_date, 1, 10) <= ?1
             ORDER BY due_date ASC, position ASC",
        )?;
        let rows = stmt.query_map(params![date_ymd], map_task_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    // -------------------------------------------------------------------------
    // Sync Queue & Conflicts
    // -------------------------------------------------------------------------

    pub fn enqueue_sync_ops(&self, ops: &[NewSyncQueueOp]) -> Result<(), AppError> {
        if ops.is_empty() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_utc_iso();
        for op in ops {
            let id = format!("sq_{}", Uuid::new_v4().simple());
            tx.execute(
                "INSERT INTO sync_queue (
                    id, txn_group_id, step_index, entity_type, entity_id,
                    action, payload_json, status, retry_count, retry_after,
                    last_error, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', 0, NULL, NULL, ?8, ?8)",
                params![
                    id,
                    op.txn_group_id,
                    op.step_index,
                    op.entity_type.as_str(),
                    op.entity_id,
                    op.action.as_str(),
                    op.payload_json,
                    now,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_pending_sync_ops(&self) -> Result<Vec<SyncQueueOp>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM sync_queue
             WHERE status IN ('pending', 'failed', 'in_flight')
               AND txn_group_id NOT IN (
                   SELECT txn_group_id FROM sync_queue WHERE status = 'blocked'
               )
             ORDER BY (
                 SELECT MIN(sq2.rowid) FROM sync_queue sq2
                 WHERE sq2.txn_group_id = sync_queue.txn_group_id
             ) ASC, step_index ASC",
        )?;
        let rows = stmt.query_map([], map_sync_queue_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn count_pending_sync_ops(&self) -> Result<usize, AppError> {
        let conn = self.lock_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_queue WHERE status IN ('pending', 'in_flight', 'failed')",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn mark_sync_op_in_flight(&self, op_id: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE sync_queue SET status = 'in_flight', updated_at = ?2 WHERE id = ?1",
            params![op_id, now_utc_iso()],
        )?;
        Ok(())
    }

    pub fn mark_sync_op_pending(&self, op_id: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "UPDATE sync_queue SET status = 'pending', updated_at = ?2 WHERE id = ?1 AND status = 'in_flight'",
            params![op_id, now_utc_iso()],
        )?;
        Ok(())
    }

    pub fn delete_sync_op(&self, op_id: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM sync_queue WHERE id = ?1", params![op_id])?;
        Ok(())
    }

    pub fn mark_sync_op_retry(
        &self,
        op_id: &str,
        retry_count: u32,
        retry_after: &str,
        last_error: &str,
        blocked: bool,
    ) -> Result<(), AppError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_utc_iso();
        let status = if blocked { "blocked" } else { "failed" };
        tx.execute(
            "UPDATE sync_queue
             SET status = ?2, retry_count = ?3, retry_after = ?4, last_error = ?5, updated_at = ?6
             WHERE id = ?1",
            params![
                op_id,
                status,
                i64::from(retry_count),
                retry_after,
                last_error,
                now
            ],
        )?;
        if blocked {
            tx.execute(
                "UPDATE sync_queue
                 SET status = 'blocked', last_error = ?2, updated_at = ?3
                 WHERE txn_group_id = (SELECT txn_group_id FROM sync_queue WHERE id = ?1)
                   AND id != ?1
                   AND status != 'blocked'",
                params![op_id, last_error, now],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Pre-fetch the set of entity ids that currently have a pending/in_flight/failed
    /// queue entry, using one SELECT per 500-id chunk. Mirrors the per-row predicate
    /// used by `has_pending_queue_for_entity` (which is kept for the single-row API).
    pub fn pending_queue_entity_ids(
        &self,
        entity_type: SyncQueueEntity,
        entity_ids: &[&str],
    ) -> Result<HashSet<String>, AppError> {
        let conn = self.lock_conn()?;
        let mut out = HashSet::new();
        let type_str = entity_type.as_str();
        for chunk in entity_ids.chunks(500) {
            if chunk.is_empty() {
                continue;
            }
            let placeholders = chunk
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", i + 2))
                .collect::<Vec<_>>()
                .join(", ");
            let sql = format!(
                "SELECT DISTINCT entity_id FROM sync_queue
                 WHERE entity_type = ?1 AND status IN ('pending', 'in_flight', 'failed')
                   AND entity_id IN ({placeholders})"
            );
            let mut params_vec: Vec<&dyn rusqlite::ToSql> = Vec::with_capacity(chunk.len() + 1);
            params_vec.push(&type_str);
            for id in chunk {
                params_vec.push(id);
            }
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt.query_map(params_vec.as_slice(), |r| r.get::<_, String>(0))?;
            for row in rows {
                out.insert(row?);
            }
        }
        Ok(out)
    }

    pub fn has_pending_queue_for_entity(
        &self,
        entity_type: SyncQueueEntity,
        entity_id: &str,
    ) -> Result<bool, AppError> {
        let conn = self.lock_conn()?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sync_queue
                 WHERE entity_type = ?1 AND entity_id = ?2
                   AND status IN ('pending', 'in_flight', 'failed')
                 LIMIT 1",
                params![entity_type.as_str(), entity_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn has_pending_create_for_entity(
        &self,
        entity_type: SyncQueueEntity,
        entity_id: &str,
    ) -> Result<bool, AppError> {
        let conn = self.lock_conn()?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sync_queue
                 WHERE entity_type = ?1 AND entity_id = ?2 AND action = 'create'
                   AND status IN ('pending', 'failed', 'in_flight')
                 LIMIT 1",
                params![entity_type.as_str(), entity_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn has_other_pending_queue_for_entity(
        &self,
        entity_type: SyncQueueEntity,
        entity_id: &str,
        exclude_op_id: &str,
    ) -> Result<bool, AppError> {
        let conn = self.lock_conn()?;
        let exists: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM sync_queue
                 WHERE entity_type = ?1 AND entity_id = ?2 AND id != ?3 AND status != 'blocked'
                 LIMIT 1",
                params![entity_type.as_str(), entity_id, exclude_op_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(exists.is_some())
    }

    pub fn refresh_pending_patch_etags_for_entity(
        &self,
        entity_id: &str,
        old_etag: Option<&str>,
        new_etag: Option<&str>,
        source_calendar_id_if_moved: Option<&str>,
    ) -> Result<(), AppError> {
        if new_etag.is_none() && source_calendar_id_if_moved.is_none() {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rows: Vec<(String, String)> = {
            let mut stmt = tx.prepare(
                "SELECT id, payload_json FROM sync_queue
                 WHERE entity_type = 'event' AND entity_id = ?1
                   AND action IN ('patch', 'update')
                   AND status IN ('pending', 'failed')",
            )?;
            let mapped = stmt.query_map(params![entity_id], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let mut list = Vec::new();
            for row in mapped {
                list.push(row?);
            }
            list
        };
        for (qid, payload_raw) in rows {
            if let Ok(mut payload) = serde_json::from_str::<serde_json::Value>(&payload_raw) {
                let mut changed = false;
                if let Some(et) = new_etag {
                    let cur_exp = payload.get("expectedEtag").and_then(|v| v.as_str());
                    let matches_old = old_etag.is_some() && cur_exp == old_etag;
                    if (cur_exp.is_none() || matches_old) && cur_exp != Some(et) {
                        payload["expectedEtag"] = serde_json::json!(et);
                        changed = true;
                    }
                    if let Some(ev_obj) = payload.get_mut("event").and_then(|v| v.as_object_mut()) {
                        let ev_etag = ev_obj.get("etag").and_then(|v| v.as_str());
                        let ev_matches_old = old_etag.is_some() && ev_etag == old_etag;
                        if (ev_etag.is_none() || ev_matches_old) && ev_etag != Some(et) {
                            ev_obj.insert("etag".to_string(), serde_json::json!(et));
                            changed = true;
                        }
                    }
                }
                if let Some(src) = source_calendar_id_if_moved {
                    let cal_matches =
                        payload.get("calendarId").and_then(|v| v.as_str()) == Some(src);
                    let has_src = payload
                        .get("sourceCalendarId")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| !s.is_empty());
                    if !cal_matches && !has_src {
                        payload["sourceCalendarId"] = serde_json::json!(src);
                        changed = true;
                    }
                }
                if changed {
                    let updated = serde_json::to_string(&payload)?;
                    tx.execute(
                        "UPDATE sync_queue SET payload_json = ?2 WHERE id = ?1",
                        params![qid, updated],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_sync_ops_for_entity(
        &self,
        entity_type: SyncQueueEntity,
        entity_id: &str,
    ) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM sync_queue WHERE entity_type = ?1 AND entity_id = ?2",
            params![entity_type.as_str(), entity_id],
        )?;
        Ok(())
    }

    pub fn delete_sync_txn_groups_for_entity(
        &self,
        entity_type: SyncQueueEntity,
        entity_id: &str,
    ) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM sync_queue
             WHERE txn_group_id IN (
                 SELECT DISTINCT txn_group_id FROM sync_queue
                 WHERE entity_type = ?1 AND entity_id = ?2
             )",
            params![entity_type.as_str(), entity_id],
        )?;
        Ok(())
    }

    pub fn insert_conflict(
        &self,
        entity_type: ConflictEntityType,
        entity_id: &str,
        summary: &str,
        local_snapshot_json: &str,
        remote_snapshot_json: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<SyncConflictDto, AppError> {
        let conn = self.lock_conn()?;
        let id = format!("conflict_{}", Uuid::new_v4().simple());
        let created_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let expires_at = (now + Duration::days(30)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let entity_str = match entity_type {
            ConflictEntityType::Calendar => "calendar",
            ConflictEntityType::Event => "event",
            ConflictEntityType::Task => "task",
        };
        conn.execute(
            "INSERT INTO sync_conflicts (
                id, entity_type, entity_id, summary, local_snapshot_json,
                remote_snapshot_json, reason, status, created_at, expires_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'open', ?8, ?9)",
            params![
                id,
                entity_str,
                entity_id,
                summary,
                local_snapshot_json,
                remote_snapshot_json,
                reason,
                created_at,
                expires_at,
            ],
        )?;
        Ok(SyncConflictDto {
            id,
            entity_type,
            entity_id: entity_id.to_string(),
            summary: summary.to_string(),
            local_snapshot_json: local_snapshot_json.to_string(),
            remote_snapshot_json: remote_snapshot_json.to_string(),
            reason: reason.to_string(),
            status: ConflictStatus::Open,
            created_at,
            expires_at,
        })
    }

    pub fn list_conflicts(&self, include_resolved: bool) -> Result<Vec<SyncConflictDto>, AppError> {
        let conn = self.lock_conn()?;
        let sql = if include_resolved {
            "SELECT * FROM sync_conflicts ORDER BY created_at DESC"
        } else {
            "SELECT * FROM sync_conflicts WHERE status = 'open' ORDER BY created_at DESC"
        };
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], map_conflict_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_conflict(&self, conflict_id: &str) -> Result<Option<SyncConflictDto>, AppError> {
        let conn = self.lock_conn()?;
        let row = conn
            .query_row(
                "SELECT * FROM sync_conflicts WHERE id = ?1",
                params![conflict_id],
                map_conflict_row,
            )
            .optional()?;
        Ok(row)
    }

    pub fn update_conflict_status(
        &self,
        conflict_id: &str,
        status: ConflictStatus,
    ) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        let status_str = match status {
            ConflictStatus::Open => "open",
            ConflictStatus::Restored => "restored",
            ConflictStatus::Dismissed => "dismissed",
        };
        let affected = conn.execute(
            "UPDATE sync_conflicts SET status = ?2 WHERE id = ?1",
            params![conflict_id, status_str],
        )?;
        if affected == 0 {
            return Err(AppError::not_found("Conflict not found"));
        }
        Ok(())
    }

    pub fn count_open_conflicts(&self) -> Result<usize, AppError> {
        let conn = self.lock_conn()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM sync_conflicts WHERE status = 'open'",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as usize)
    }

    pub fn prune_expired_conflicts(&self, now_iso: &str) -> Result<usize, AppError> {
        let conn = self.lock_conn()?;
        let count = conn.execute(
            "DELETE FROM sync_conflicts WHERE expires_at < ?1",
            params![now_iso],
        )?;
        Ok(count)
    }

    // -------------------------------------------------------------------------
    // Durable sync issues (pull failures per target)
    // -------------------------------------------------------------------------

    pub fn record_sync_issue(
        &self,
        scope: SyncIssueScope,
        target_id: &str,
        message: &str,
        now: DateTime<Utc>,
    ) -> Result<(), AppError> {
        let now_s = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO sync_issues(scope, target_id, message, first_seen, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(scope, target_id) DO UPDATE SET
               message = excluded.message,
               last_seen = excluded.last_seen",
            params![scope.as_str(), target_id, message, now_s],
        )?;
        Ok(())
    }

    pub fn list_sync_issues(&self) -> Result<Vec<SyncIssueDto>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT scope, target_id, message, first_seen, last_seen
             FROM sync_issues
             ORDER BY last_seen DESC, scope, target_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(SyncIssueDto {
                scope: SyncIssueScope::from_db(&row.get::<_, String>(0)?),
                target_id: row.get(1)?,
                message: row.get(2)?,
                first_seen: row.get(3)?,
                last_seen: row.get(4)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn clear_sync_issue(
        &self,
        scope: SyncIssueScope,
        target_id: &str,
    ) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute(
            "DELETE FROM sync_issues WHERE scope=?1 AND target_id=?2",
            params![scope.as_str(), target_id],
        )?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // 0.24.0 overlay: persisted sync-log lines for the log window (capped ring)
    // -------------------------------------------------------------------------

    /// Append timestamped diagnostics to the persisted sync-log ring, keeping
    /// only the newest 200 lines (oldest dropped).
    pub fn append_sync_log_lines(
        &self,
        lines: &[String],
        now: DateTime<Utc>,
    ) -> Result<usize, AppError> {
        if lines.is_empty() {
            return Ok(0);
        }
        let logged_at = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        for line in lines {
            tx.execute(
                "INSERT INTO sync_log_lines(logged_at, line) VALUES (?1, ?2)",
                params![logged_at, line],
            )?;
        }
        let max_id: i64 = tx.query_row(
            "SELECT COALESCE(MAX(id), 0) FROM sync_log_lines",
            [],
            |r| r.get(0),
        )?;
        tx.execute(
            "DELETE FROM sync_log_lines WHERE id <= ?1",
            params![max_id - SYNC_LOG_CAP],
        )?;
        tx.commit()?;
        Ok(lines.len())
    }

    /// All persisted sync-log lines oldest first (max 200).
    pub fn list_sync_log_lines(&self) -> Result<Vec<SyncLogLineDto>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT logged_at, line FROM sync_log_lines ORDER BY id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SyncLogLineDto {
                logged_at: r.get(0)?,
                line: r.get(1)?,
            })
        })?;
        rows.collect::<std::result::Result<Vec<_>, _>>()
            .map_err(AppError::from)
    }

    /// Clear every persisted sync-log line.
    pub fn clear_sync_log_lines(&self) -> Result<usize, AppError> {
        let conn = self.lock_conn()?;
        let deleted = conn.execute("DELETE FROM sync_log_lines", [])?;
        Ok(deleted)
    }

    // -------------------------------------------------------------------------
    // Atomic ID Remapping
    // -------------------------------------------------------------------------

    /// Atomically remaps a calendar ID while preserving child `events` against `ON DELETE CASCADE`.
    pub fn remap_calendar_id(&self, old_id: &str, new_id: &str) -> Result<(), AppError> {
        if old_id == new_id {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let old_cal = tx
            .query_row(
                "SELECT * FROM calendars WHERE id = ?1",
                params![old_id],
                map_calendar_row,
            )
            .optional()?;
        let existing_new = tx
            .query_row(
                "SELECT * FROM calendars WHERE id = ?1",
                params![new_id],
                map_calendar_row,
            )
            .optional()?;

        if let Some(mut cal) = old_cal {
            cal.id = new_id.to_string();
            cal.provenance = Provenance::Google;
            if let Some(ex) = existing_new {
                if cal.sync_token.is_none() {
                    cal.sync_token = ex.sync_token;
                    cal.has_sync_token = cal.sync_token.as_ref().is_some_and(|s| !s.is_empty());
                }
                if cal.etag.is_none() {
                    cal.etag = ex.etag;
                }
            }
            // Insert/update new parent row BEFORE re-pointing events and deleting old row.
            upsert_calendar_conn(&tx, &cal)?;
        }

        tx.execute(
            "UPDATE events SET calendar_id = ?2 WHERE calendar_id = ?1",
            params![old_id, new_id],
        )?;
        // Safe: zero events reference old_id now, so ON DELETE CASCADE touches 0 rows.
        tx.execute("DELETE FROM calendars WHERE id = ?1", params![old_id])?;

        tx.execute(
            "UPDATE sync_queue SET entity_id = ?2 WHERE entity_type = 'calendar' AND entity_id = ?1",
            params![old_id, new_id],
        )?;
        rewrite_sync_queue_payloads_in_tx(&tx, old_id, new_id, None)?;
        tx.execute(
            "UPDATE sync_conflicts SET entity_id = ?2 WHERE entity_type = 'calendar' AND entity_id = ?1",
            params![old_id, new_id],
        )?;

        tx.commit()?;
        if let Ok(mut map) = self.remapped_calendar_ids.lock() {
            map.insert(old_id.to_string(), new_id.to_string());
        }
        Ok(())
    }

    pub fn remap_event_id(&self, old_id: &str, new_id: &str) -> Result<(), AppError> {
        if old_id == new_id {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("PRAGMA defer_foreign_keys = ON;")?;

        let both_exist: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE id = ?1) AND EXISTS(SELECT 1 FROM events WHERE id = ?2)",
            params![old_id, new_id],
            |r| r.get(0),
        )?;
        if both_exist {
            tx.execute("DELETE FROM events WHERE id = ?1", params![new_id])?;
        }

        tx.execute(
            "UPDATE events SET id = ?2 WHERE id = ?1",
            params![old_id, new_id],
        )?;
        tx.execute(
            "UPDATE events SET recurring_event_id = ?2 WHERE recurring_event_id = ?1",
            params![old_id, new_id],
        )?;
        tx.execute(
            "UPDATE OR IGNORE fired_reminders SET event_id = ?2 WHERE event_id = ?1",
            params![old_id, new_id],
        )?;
        tx.execute(
            "DELETE FROM fired_reminders WHERE event_id = ?1",
            params![old_id],
        )?;
        tx.execute(
            "UPDATE snoozed_reminders SET event_id = ?2 WHERE event_id = ?1",
            params![old_id, new_id],
        )?;
        tx.execute(
            "UPDATE sync_queue SET entity_id = ?2 WHERE entity_type = 'event' AND entity_id = ?1",
            params![old_id, new_id],
        )?;

        rewrite_sync_queue_payloads_in_tx(&tx, old_id, new_id, None)?;

        tx.execute(
            "UPDATE sync_conflicts SET entity_id = ?2 WHERE entity_type = 'event' AND entity_id = ?1",
            params![old_id, new_id],
        )?;

        tx.commit()?;
        if let Ok(mut map) = self.remapped_event_ids.lock() {
            map.insert(old_id.to_string(), new_id.to_string());
        }
        Ok(())
    }

    pub fn remap_task_id(&self, old_id: &str, new_id: &str) -> Result<(), AppError> {
        if old_id == new_id {
            return Ok(());
        }
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch("PRAGMA defer_foreign_keys = ON;")?;

        let both_exist: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM tasks WHERE id = ?1) AND EXISTS(SELECT 1 FROM tasks WHERE id = ?2)",
            params![old_id, new_id],
            |r| r.get(0),
        )?;
        if both_exist {
            tx.execute("DELETE FROM tasks WHERE id = ?1", params![new_id])?;
        }

        tx.execute(
            "UPDATE tasks SET id = ?2 WHERE id = ?1",
            params![old_id, new_id],
        )?;
        tx.execute(
            "UPDATE tasks SET parent_task_id = ?2 WHERE parent_task_id = ?1",
            params![old_id, new_id],
        )?;
        tx.execute(
            "UPDATE sync_queue SET entity_id = ?2 WHERE entity_type = 'task' AND entity_id = ?1",
            params![old_id, new_id],
        )?;

        rewrite_sync_queue_payloads_in_tx(&tx, old_id, new_id, Some("task"))?;

        tx.execute(
            "UPDATE sync_conflicts SET entity_id = ?2 WHERE entity_type = 'task' AND entity_id = ?1",
            params![old_id, new_id],
        )?;

        tx.commit()?;
        if let Ok(mut map) = self.remapped_task_ids.lock() {
            map.insert(old_id.to_string(), new_id.to_string());
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Demo & Local Provenance Helpers
    // -------------------------------------------------------------------------

    pub fn is_demo_mode(&self) -> Result<bool, AppError> {
        let conn = self.lock_conn()?;
        let has_google: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM calendars WHERE provenance = 'google' AND deleted_at IS NULL LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if has_google.is_some() {
            return Ok(false);
        }
        let has_demo: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM calendars WHERE provenance = 'demo' AND deleted_at IS NULL LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(has_demo.is_some())
    }

    pub fn delete_all_demo_data(&self) -> Result<(), AppError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_utc_iso();

        // Preserve any user-created `local` events/tasks that were added inside a Demo calendar/list
        // before deleting Demo containers (which would otherwise ON DELETE CASCADE them).
        let local_events_in_demo: i64 = tx.query_row(
            "SELECT COUNT(*) FROM events e
             JOIN calendars c ON c.id = e.calendar_id
             WHERE e.provenance = 'local' AND c.provenance = 'demo'",
            [],
            |r| r.get(0),
        )?;
        if local_events_in_demo > 0 {
            tx.execute(
                "INSERT OR IGNORE INTO calendars (
                    id, summary, description, time_zone, color_id, background_color, foreground_color,
                    access_role, is_primary, is_selected, default_reminders_json, all_day_default_reminders_json,
                    sync_token, etag, provenance, updated_at, deleted_at
                 ) VALUES (
                    'local_cal_migrating', 'Lokal', '', 'UTC', NULL, '#1A73E8', '#FFFFFF',
                    'owner', 0, 1, '[]', '[]', NULL, NULL, 'local', ?1, NULL
                 )",
                params![now],
            )?;
            tx.execute(
                "UPDATE events SET calendar_id = 'local_cal_migrating'
                 WHERE provenance = 'local'
                   AND calendar_id IN (SELECT id FROM calendars WHERE provenance = 'demo')",
                [],
            )?;
        }

        let local_tasks_in_demo: i64 = tx.query_row(
            "SELECT COUNT(*) FROM tasks t
             JOIN task_lists tl ON tl.id = t.task_list_id
             WHERE t.provenance = 'local' AND tl.provenance = 'demo'",
            [],
            |r| r.get(0),
        )?;
        if local_tasks_in_demo > 0 {
            tx.execute(
                "INSERT OR IGNORE INTO task_lists (id, title, is_default, etag, provenance, updated_at, deleted_at)
                 VALUES ('local_tl_migrating', 'Lokal', 0, NULL, 'local', ?1, NULL)",
                params![now],
            )?;
            tx.execute(
                "UPDATE tasks SET task_list_id = 'local_tl_migrating'
                 WHERE provenance = 'local'
                   AND task_list_id IN (SELECT id FROM task_lists WHERE provenance = 'demo')",
                [],
            )?;
        }

        tx.execute(
            "DELETE FROM fired_reminders WHERE event_id IN (SELECT id FROM events WHERE provenance = 'demo')",
            [],
        )?;
        tx.execute(
            "DELETE FROM snoozed_reminders WHERE event_id IN (SELECT id FROM events WHERE provenance = 'demo')",
            [],
        )?;
        tx.execute("DELETE FROM events WHERE provenance = 'demo'", [])?;
        tx.execute("DELETE FROM calendars WHERE provenance = 'demo'", [])?;
        tx.execute("DELETE FROM tasks WHERE provenance = 'demo'", [])?;
        tx.execute("DELETE FROM task_lists WHERE provenance = 'demo'", [])?;
        tx.execute(
            "INSERT INTO settings (key, value_json, updated_at)
             VALUES ('demo_wiped', 'true', ?1)
             ON CONFLICT(key) DO UPDATE SET value_json = 'true', updated_at = excluded.updated_at",
            params![now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn count_local_items(&self) -> Result<(usize, usize), AppError> {
        let conn = self.lock_conn()?;
        let events: i64 = conn.query_row(
            "SELECT COUNT(*) FROM events WHERE provenance = 'local' AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        let tasks: i64 = conn.query_row(
            "SELECT COUNT(*) FROM tasks WHERE provenance = 'local' AND deleted_at IS NULL",
            [],
            |r| r.get(0),
        )?;
        Ok((events.max(0) as usize, tasks.max(0) as usize))
    }

    pub fn list_local_subcalendars_for_migration(&self) -> Result<Vec<CalendarRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM calendars
             WHERE provenance = 'local'
               AND deleted_at IS NULL
               AND id LIKE 'local_cal_%'
               AND id != 'local_cal_migrating'
             ORDER BY summary COLLATE NOCASE ASC",
        )?;
        let rows = stmt.query_map([], map_calendar_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_local_events_for_migration(&self) -> Result<Vec<EventRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM events
             WHERE provenance = 'local' AND deleted_at IS NULL
             ORDER BY CASE WHEN recurring_event_id IS NULL THEN 0 ELSE 1 END, start_at ASC",
        )?;
        let rows = stmt.query_map([], map_event_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn list_local_tasks_for_migration(&self) -> Result<Vec<TaskRecord>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT * FROM tasks WHERE provenance = 'local' AND deleted_at IS NULL ORDER BY position ASC",
        )?;
        let rows = stmt.query_map([], map_task_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn discard_all_local_data(&self) -> Result<(usize, usize), AppError> {
        let mut conn = self.lock_conn()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM fired_reminders WHERE event_id IN (SELECT id FROM events WHERE provenance = 'local')",
            [],
        )?;
        tx.execute(
            "DELETE FROM snoozed_reminders WHERE event_id IN (SELECT id FROM events WHERE provenance = 'local')",
            [],
        )?;
        tx.execute(
            "DELETE FROM sync_queue WHERE entity_id IN (SELECT id FROM events WHERE provenance = 'local')
             OR entity_id IN (SELECT id FROM tasks WHERE provenance = 'local')",
            [],
        )?;
        let discarded_events = tx.execute(
            "DELETE FROM events WHERE provenance = 'local'",
            [],
        )?;
        let discarded_tasks = tx.execute(
            "DELETE FROM tasks WHERE provenance = 'local'",
            [],
        )?;
        tx.execute("DELETE FROM calendars WHERE provenance = 'local'", [])?;
        tx.execute("DELETE FROM task_lists WHERE provenance = 'local'", [])?;
        tx.commit()?;
        Ok((discarded_events, discarded_tasks))
    }

    // -------------------------------------------------------------------------
    // FTS5 Search
    // -------------------------------------------------------------------------

    pub fn search_fts(&self, query: &str, limit: usize) -> Result<FtsSearchResult, AppError> {
        let Some(sanitized) = sanitize_fts_query(query) else {
            return Ok(FtsSearchResult {
                events: Vec::new(),
                tasks: Vec::new(),
                calendars: Vec::new(),
            });
        };
        let lim = limit.clamp(1, 100) as i64;
        let calendar_rows = self.list_calendars()?;
        let calendars: HashMap<String, CalendarRecord> = calendar_rows
            .iter()
            .cloned()
            .map(|c| (c.id.clone(), c))
            .collect();

        let conn = self.lock_conn()?;
        let mut event_records = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT e.* FROM events e
                 JOIN events_fts f ON f.rowid = e.rowid
                 JOIN calendars c ON c.id = e.calendar_id
                 WHERE events_fts MATCH ?1
                   AND e.deleted_at IS NULL
                   AND e.status != 'cancelled'
                   AND c.deleted_at IS NULL
                 ORDER BY bm25(events_fts), e.start_at ASC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![&sanitized, lim], map_event_row)?;
            for row in rows {
                event_records.push(row?);
            }
        }

        let mut tasks = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT t.* FROM tasks t
                 JOIN tasks_fts f ON f.rowid = t.rowid
                 JOIN task_lists tl ON tl.id = t.task_list_id
                 WHERE tasks_fts MATCH ?1
                   AND t.deleted_at IS NULL
                   AND tl.deleted_at IS NULL
                 ORDER BY bm25(tasks_fts), t.updated_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt.query_map(params![&sanitized, lim], map_task_row)?;
            for row in rows {
                tasks.push(row?);
            }
        }

        let events = event_records
            .into_iter()
            .map(|ev| {
                let cal = calendars.get(&ev.calendar_id);
                let is_recurring = ev.rrule.is_some() || ev.recurring_event_id.is_some();
                let is_exception = ev.recurring_event_id.is_some();
                build_event_instance(&ev, cal, is_recurring, is_exception)
            })
            .collect();
        let calendars = calendar_search_hits(&calendar_rows, query, lim as usize);

        Ok(FtsSearchResult { events, tasks, calendars })
    }
}

fn calendar_search_hits(
    calendars: &[CalendarRecord],
    raw_query: &str,
    limit: usize,
) -> Vec<CalendarRecord> {
    let terms: Vec<String> = raw_query
        .split_whitespace()
        .filter_map(|part| {
            let cleaned: String = part
                .chars()
                .filter(|c| {
                    !matches!(
                        c,
                        '"' | '*' | '(' | ')' | ':' | '^' | '-' | '+' | '{' | '}' | '[' | ']' | '\\' | ',' | ';'
                    )
                })
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                Some(cleaned.to_lowercase())
            }
        })
        .collect();
    if terms.is_empty() {
        return Vec::new();
    }
    calendars
        .iter()
        .filter(|cal| {
            let hay = format!("{} {}", cal.summary, cal.description).to_lowercase();
            terms.iter().all(|term| hay.contains(term))
        })
        .take(limit)
        .cloned()
        .collect()
}

impl Db {
    pub fn list_saved_searches(&self) -> Result<Vec<SavedSearchDto>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, query, filter_json, created_at
             FROM saved_searches ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(SavedSearchDto {
                id: r.get(0)?,
                name: r.get(1)?,
                query: r.get(2)?,
                filter_json: r.get(3)?,
                created_at: r.get(4)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn add_saved_search(
        &self,
        name: &str,
        query: &str,
        filter_json: &str,
    ) -> Result<String, AppError> {
        let now = Utc::now();
        let id = format!("ss-{}", now.timestamp_millis());
        let created_at = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO saved_searches(id, name, query, filter_json, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, name, query, filter_json, created_at],
        )?;
        Ok(id)
    }

    pub fn delete_saved_search(&self, id: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM saved_searches WHERE id = ?1", params![id])?;
        Ok(())
    }

    // ---------- event templates ----------

    /// All event templates, oldest first (creation order).
    pub fn list_event_templates(&self) -> Result<Vec<EventTemplateDto>, AppError> {
        let conn = self.lock_conn()?;
        let mut stmt = conn.prepare(
            "SELECT id, name, title, description, location, duration_minutes,
                    color_id, calendar_id, recurrence, reminders_json, created_at
             FROM event_templates ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(EventTemplateDto {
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
                created_at: r.get(10)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Persist a new template (the store mints its `et-<ms>` id) and return
    /// that id so the caller can target the delete/undo toast.
    pub fn add_event_template(&self, t: &EventTemplateDto) -> Result<String, AppError> {
        let now = Utc::now();
        let id = format!("et-{}", now.timestamp_millis());
        let created_at = now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT INTO event_templates(id, name, title, description, location,
             duration_minutes, color_id, calendar_id, recurrence, reminders_json, created_at)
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
                created_at,
            ],
        )?;
        Ok(id)
    }

    /// Undo path for the template-delete toast: re-insert the snapshot under
    /// its *existing* id so the restored row is byte-identical to the removed
    /// one (`INSERT OR REPLACE`, preserving the captured `created_at` so
    /// list order does not change; a missing timestamp falls back to now).
    pub fn upsert_event_template(&self, t: &EventTemplateDto) -> Result<(), AppError> {
        if t.id.trim().is_empty() {
            return Err(AppError::validation("Template id is required"));
        }
        let created_at = if t.created_at.trim().is_empty() {
            Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        } else {
            t.created_at.clone()
        };
        let conn = self.lock_conn()?;
        conn.execute(
            "INSERT OR REPLACE INTO event_templates(id, name, title, description, location,
             duration_minutes, color_id, calendar_id, recurrence, reminders_json, created_at)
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
                created_at,
            ],
        )?;
        Ok(())
    }

    /// Delete a template by id (no-op when the id is unknown).
    pub fn delete_event_template(&self, id: &str) -> Result<(), AppError> {
        let conn = self.lock_conn()?;
        conn.execute("DELETE FROM event_templates WHERE id = ?1", params![id])?;
        Ok(())
    }
}

fn payload_targets_calendar(
    json: &serde_json::Value,
    calendar_id: &str,
    include_source: bool,
) -> bool {
    if json.get("calendarId").and_then(|v| v.as_str()) == Some(calendar_id) {
        return true;
    }
    if include_source && json.get("sourceCalendarId").and_then(|v| v.as_str()) == Some(calendar_id) {
        return true;
    }
    json.get("event")
        .and_then(|ev| ev.get("calendarId"))
        .and_then(|v| v.as_str())
        == Some(calendar_id)
}

fn rewrite_sync_queue_payloads_in_tx(
    tx: &rusqlite::Transaction<'_>,
    old_id: &str,
    new_id: &str,
    entity_type_filter: Option<&str>,
) -> Result<(), AppError> {
    let queue_rows: Vec<(String, String)> = {
        let sql = if entity_type_filter.is_some() {
            "SELECT id, payload_json FROM sync_queue WHERE entity_type = ?1"
        } else {
            "SELECT id, payload_json FROM sync_queue"
        };
        let mut stmt = tx.prepare(sql)?;
        let map_row = |r: &Row<'_>| Ok((r.get(0)?, r.get(1)?));
        let rows = if let Some(et) = entity_type_filter {
            stmt.query_map(params![et], map_row)?
        } else {
            stmt.query_map([], map_row)?
        };
        let mut list = Vec::new();
        for row in rows {
            list.push(row?);
        }
        list
    };
    for (qid, payload_raw) in queue_rows {
        if payload_raw.contains(old_id) {
            if let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&payload_raw) {
                if replace_json_id(&mut json, old_id, new_id) {
                    let updated = serde_json::to_string(&json)?;
                    tx.execute(
                        "UPDATE sync_queue SET payload_json = ?2 WHERE id = ?1",
                        params![qid, updated],
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn upsert_calendar_conn(conn: &rusqlite::Connection, cal: &CalendarRecord) -> Result<(), AppError> {
    let default_json = serde_json::to_string(&cal.default_reminders)?;
    let all_day_json = serde_json::to_string(&cal.all_day_default_reminders)?;
    conn.execute(
        "INSERT INTO calendars (
            id, summary, description, time_zone, color_id, background_color, foreground_color,
            access_role, is_primary, is_selected, default_reminders_json, all_day_default_reminders_json,
            sync_token, etag, provenance, updated_at, deleted_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
         ON CONFLICT(id) DO UPDATE SET
            summary = excluded.summary,
            description = excluded.description,
            time_zone = excluded.time_zone,
            color_id = excluded.color_id,
            background_color = excluded.background_color,
            foreground_color = excluded.foreground_color,
            access_role = excluded.access_role,
            is_primary = excluded.is_primary,
            is_selected = excluded.is_selected,
            default_reminders_json = excluded.default_reminders_json,
            all_day_default_reminders_json = excluded.all_day_default_reminders_json,
            sync_token = excluded.sync_token,
            etag = excluded.etag,
            provenance = excluded.provenance,
            updated_at = excluded.updated_at,
            deleted_at = excluded.deleted_at",
        params![
            cal.id,
            cal.summary,
            cal.description,
            cal.time_zone,
            cal.color_id,
            cal.background_color,
            cal.foreground_color,
            cal.access_role.as_str(),
            i64::from(cal.is_primary),
            i64::from(cal.is_selected),
            default_json,
            all_day_json,
            cal.sync_token,
            cal.etag,
            cal.provenance.as_str(),
            cal.updated_at,
            cal.deleted_at,
        ],
    )?;
    Ok(())
}

fn check_event_calendar_writable_in_tx(
    tx: &rusqlite::Transaction<'_>,
    calendar_id: &str,
    read_only_message: &str,
) -> Result<(), AppError> {
    if let Some(cal) = tx
        .query_row(
            "SELECT * FROM calendars WHERE id = ?1 AND deleted_at IS NULL",
            params![calendar_id],
            map_calendar_row,
        )
        .optional()?
    {
        if matches!(
            cal.access_role,
            AccessRole::Reader | AccessRole::FreeBusyReader
        ) {
            return Err(AppError::forbidden(read_only_message));
        }
    }
    Ok(())
}

fn load_active_exceptions_in_tx(
    tx: &rusqlite::Transaction<'_>,
    master_id: &str,
) -> Result<Vec<EventRecord>, AppError> {
    let mut stmt = tx.prepare(
        "SELECT * FROM events
         WHERE recurring_event_id = ?1 AND deleted_at IS NULL
         ORDER BY original_start_time ASC",
    )?;
    let rows = stmt.query_map(params![master_id], map_event_row)?;
    let mut exceptions = Vec::new();
    for row in rows {
        exceptions.push(row?);
    }
    Ok(exceptions)
}

fn apply_split_plan_in_tx(
    tx: &rusqlite::Transaction<'_>,
    remap_snapshot: &HashMap<String, String>,
    cal_remap_snapshot: &HashMap<String, String>,
    plan: &SplitPlan,
    now: &str,
) -> Result<(), AppError> {
    let mut adopted_etags: HashMap<String, String> = HashMap::new();

    for orig_ev in &plan.upsert_events {
        let mut ev = orig_ev.clone();
        let resolved_id = resolve_id_in_map(remap_snapshot, &ev.id);
        let was_remapped = resolved_id != ev.id;
        if was_remapped {
            ev.id = resolved_id;
        }
        ev.calendar_id = resolve_id_in_map(cal_remap_snapshot, &ev.calendar_id);
        if let Some(rec_id) = &ev.recurring_event_id {
            let resolved_rec = resolve_id_in_map(remap_snapshot, rec_id);
            if resolved_rec != *rec_id {
                ev.recurring_event_id = Some(resolved_rec);
            }
        }
        if was_remapped && ev.etag.is_none() {
            if let Some((db_etag, db_ical, db_conf_url, db_conf_json)) = tx
                .query_row(
                    "SELECT etag, ical_uid, conference_url, conference_data_json FROM events WHERE id = ?1",
                    params![&ev.id],
                    |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, Option<String>>(2)?,
                            r.get::<_, Option<String>>(3)?,
                        ))
                    },
                )
                .optional()?
            {
                if let Some(et) = db_etag {
                    adopted_etags.insert(ev.id.clone(), et.clone());
                    ev.etag = Some(et);
                }
                if ev.ical_uid.is_none() {
                    ev.ical_uid = db_ical;
                }
                if ev.conference_url.is_none() {
                    ev.conference_url = db_conf_url;
                }
                if ev.conference_data_json.is_none() {
                    ev.conference_data_json = db_conf_json;
                }
            }
        }
        upsert_event_conn(tx, &ev)?;
    }

    for id in &plan.soft_delete_event_ids {
        let resolved_id = resolve_id_in_map(remap_snapshot, id);
        tx.execute(
            "UPDATE events SET status = 'cancelled', deleted_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![resolved_id, now],
        )?;
    }

    for orig_op in &plan.queue_ops {
        let mut op = orig_op.clone();
        op.entity_id = resolve_id_in_map(remap_snapshot, &op.entity_id);
        if !remap_snapshot.is_empty()
            || !cal_remap_snapshot.is_empty()
            || adopted_etags.contains_key(&op.entity_id)
        {
            if let Ok(mut json) = serde_json::from_str::<serde_json::Value>(&op.payload_json) {
                let mut changed = false;
                let mut keys_checked: HashSet<String> = HashSet::new();
                for (old_k, _) in remap_snapshot.iter().chain(cal_remap_snapshot.iter()) {
                    if keys_checked.insert(old_k.clone()) && op.payload_json.contains(old_k.as_str()) {
                        let resolved_v = if cal_remap_snapshot.contains_key(old_k) {
                            resolve_id_in_map(cal_remap_snapshot, old_k)
                        } else {
                            resolve_id_in_map(remap_snapshot, old_k)
                        };
                        if replace_json_id(&mut json, old_k, &resolved_v) {
                            changed = true;
                        }
                    }
                }
                if matches!(op.action, SyncQueueAction::Patch | SyncQueueAction::Update) {
                    if let Some(et) = adopted_etags.get(&op.entity_id) {
                        if json.get("expectedEtag").and_then(|v| v.as_str()).is_none() {
                            json["expectedEtag"] = serde_json::json!(et);
                            changed = true;
                        }
                        if let Some(ev_obj) = json.get_mut("event").and_then(|v| v.as_object_mut()) {
                            if ev_obj.get("etag").and_then(|v| v.as_str()).is_none() {
                                ev_obj.insert("etag".to_string(), serde_json::json!(et));
                                changed = true;
                            }
                        }
                    }
                }
                if changed {
                    op.payload_json = serde_json::to_string(&json)?;
                }
            }
        }
        insert_sync_op_conn(tx, &op, now)?;
    }

    Ok(())
}

fn enqueue_task_patch_in_tx(
    tx: &rusqlite::Transaction<'_>,
    task: &TaskRecord,
    now: &str,
) -> Result<(), AppError> {
    insert_sync_op_conn(
        tx,
        &NewSyncQueueOp {
            txn_group_id: Uuid::new_v4().to_string(),
            step_index: 0,
            entity_type: SyncQueueEntity::Task,
            entity_id: task.id.clone(),
            action: SyncQueueAction::Patch,
            payload_json: serde_json::json!({
                "taskListId": task.task_list_id,
                "task": task,
            })
            .to_string(),
        },
        now,
    )
}

fn insert_sync_op_conn(
    conn: &rusqlite::Connection,
    op: &NewSyncQueueOp,
    now: &str,
) -> Result<(), AppError> {
    let id = format!("sq_{}", Uuid::new_v4().simple());
    conn.execute(
        "INSERT INTO sync_queue (
            id, txn_group_id, step_index, entity_type, entity_id,
            action, payload_json, status, retry_count, retry_after,
            last_error, created_at, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', 0, NULL, NULL, ?8, ?8)",
        params![
            id,
            op.txn_group_id,
            op.step_index,
            op.entity_type.as_str(),
            op.entity_id,
            op.action.as_str(),
            op.payload_json,
            now,
        ],
    )?;
    Ok(())
}

fn upsert_task_conn(conn: &rusqlite::Connection, task: &TaskRecord) -> Result<(), AppError> {
    conn.execute(
        "INSERT INTO tasks (
            id, task_list_id, title, notes, due_date, status, completed_at,
            position, parent_task_id, etag, provenance, updated_at, deleted_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
         ON CONFLICT(id) DO UPDATE SET
            task_list_id = excluded.task_list_id,
            title = excluded.title,
            notes = excluded.notes,
            due_date = excluded.due_date,
            status = excluded.status,
            completed_at = excluded.completed_at,
            position = excluded.position,
            parent_task_id = excluded.parent_task_id,
            etag = excluded.etag,
            provenance = excluded.provenance,
            updated_at = excluded.updated_at,
            deleted_at = excluded.deleted_at",
        params![
            task.id,
            task.task_list_id,
            task.title,
            task.notes,
            task.due_date,
            task.status.as_str(),
            task.completed_at,
            task.position,
            task.parent_task_id,
            task.etag,
            task.provenance.as_str(),
            task.updated_at,
            task.deleted_at,
        ],
    )?;
    Ok(())
}

fn upsert_event_conn(conn: &rusqlite::Connection, ev: &EventRecord) -> Result<(), AppError> {
    let exdate_json = serde_json::to_string(&ev.exdate)?;
    let rdate_json = serde_json::to_string(&ev.rdate)?;
    let overrides_json = serde_json::to_string(&ev.reminders_overrides)?;
    let attendees_json = serde_json::to_string(&ev.attendees)?;
    let pending_send_str = ev.pending_send_updates.map(|s| s.as_str().to_string());

    conn.execute(
        "INSERT INTO events (
            id, calendar_id, ical_uid, summary, description, location,
            start_at, end_at, start_tz, end_tz, is_all_day, color_id,
            status, visibility, transparency, rrule, exdate_json, rdate_json,
            recurring_event_id, original_start_time, use_default_reminders, reminders_overrides_json,
            organizer_email, organizer_display_name, is_organizer, guests_can_modify,
            self_rsvp, attendees_json, conference_url, conference_data_json,
            pending_meet, pending_send_updates, provenance, etag, updated_at, deleted_at
         ) VALUES (
            ?1, ?2, ?3, ?4, ?5, ?6,
            ?7, ?8, ?9, ?10, ?11, ?12,
            ?13, ?14, ?15, ?16, ?17, ?18,
            ?19, ?20, ?21, ?22,
            ?23, ?24, ?25, ?26,
            ?27, ?28, ?29, ?30,
            ?31, ?32, ?33, ?34, ?35, ?36
         )
         ON CONFLICT(id) DO UPDATE SET
            calendar_id = excluded.calendar_id,
            ical_uid = excluded.ical_uid,
            summary = excluded.summary,
            description = excluded.description,
            location = excluded.location,
            start_at = excluded.start_at,
            end_at = excluded.end_at,
            start_tz = excluded.start_tz,
            end_tz = excluded.end_tz,
            is_all_day = excluded.is_all_day,
            color_id = excluded.color_id,
            status = excluded.status,
            visibility = excluded.visibility,
            transparency = excluded.transparency,
            rrule = excluded.rrule,
            exdate_json = excluded.exdate_json,
            rdate_json = excluded.rdate_json,
            recurring_event_id = excluded.recurring_event_id,
            original_start_time = excluded.original_start_time,
            use_default_reminders = excluded.use_default_reminders,
            reminders_overrides_json = excluded.reminders_overrides_json,
            organizer_email = excluded.organizer_email,
            organizer_display_name = excluded.organizer_display_name,
            is_organizer = excluded.is_organizer,
            guests_can_modify = excluded.guests_can_modify,
            self_rsvp = excluded.self_rsvp,
            attendees_json = excluded.attendees_json,
            conference_url = excluded.conference_url,
            conference_data_json = excluded.conference_data_json,
            pending_meet = excluded.pending_meet,
            pending_send_updates = excluded.pending_send_updates,
            provenance = excluded.provenance,
            etag = excluded.etag,
            updated_at = excluded.updated_at,
            deleted_at = excluded.deleted_at",
        params![
            ev.id,
            ev.calendar_id,
            ev.ical_uid,
            ev.summary,
            ev.description,
            ev.location,
            ev.start_at,
            ev.end_at,
            ev.start_tz,
            ev.end_tz,
            i64::from(ev.is_all_day),
            ev.color_id,
            ev.status.as_str(),
            ev.visibility,
            ev.transparency,
            ev.rrule,
            exdate_json,
            rdate_json,
            ev.recurring_event_id,
            ev.original_start_time,
            i64::from(ev.use_default_reminders),
            overrides_json,
            ev.organizer_email,
            ev.organizer_display_name,
            i64::from(ev.is_organizer),
            i64::from(ev.guests_can_modify),
            ev.self_rsvp.as_str(),
            attendees_json,
            ev.conference_url,
            ev.conference_data_json,
            i64::from(ev.pending_meet),
            pending_send_str,
            ev.provenance.as_str(),
            ev.etag,
            ev.updated_at,
            ev.deleted_at,
        ],
    )?;
    Ok(())
}
