pub mod migrations;
pub mod repo;
pub mod seed;

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use rusqlite::Connection;

use crate::models::AppError;

pub use repo::{NewSyncQueueOp, SyncQueueAction, SyncQueueEntity, SyncQueueOp, SyncQueueStatus};

#[derive(Clone)]
pub struct Db {
    pub conn: Arc<Mutex<Connection>>,
    pub(crate) remapped_calendar_ids: Arc<Mutex<HashMap<String, String>>>,
    pub(crate) remapped_event_ids: Arc<Mutex<HashMap<String, String>>>,
    pub(crate) remapped_task_ids: Arc<Mutex<HashMap<String, String>>>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, AppError> {
        let mut conn = Connection::open(path)?;
        migrations::run_migrations(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            remapped_calendar_ids: Arc::new(Mutex::new(HashMap::new())),
            remapped_event_ids: Arc::new(Mutex::new(HashMap::new())),
            remapped_task_ids: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn open_in_memory() -> Result<Self, AppError> {
        let mut conn = Connection::open_in_memory()?;
        migrations::run_migrations(&mut conn)?;
        Ok(Self {
            conn: Arc::new(Mutex::new(conn)),
            remapped_calendar_ids: Arc::new(Mutex::new(HashMap::new())),
            remapped_event_ids: Arc::new(Mutex::new(HashMap::new())),
            remapped_task_ids: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn ensure_demo_seed_if_empty(&self, now: chrono::DateTime<chrono::Utc>) -> Result<bool, AppError> {
        seed::ensure_demo_seed_if_empty(self, now)
    }
}

pub fn sanitize_fts_query(raw: &str) -> Option<String> {
    let tokens: Vec<String> = raw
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
                Some(format!("\"{cleaned}\"*"))
            }
        })
        .collect();

    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}
