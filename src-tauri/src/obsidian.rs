use std::path::Path;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter};

use crate::models::AppSettings;
use gcalendar_obsidian::{
    clean_inline_links, scan_vault, validate_vault, DailyNote, VaultGuardError, VaultSnapshot,
    VaultWatcher,
};

pub const VAULT_DEBOUNCE_MS: u128 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObsidianLineKind {
    Heading,
    Task,
    Bullet,
    Quote,
    Plain,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianDailyNoteLineDto {
    pub kind: ObsidianLineKind,
    pub text: String,
    pub level: Option<u8>,
    pub done: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianDailyNoteDto {
    pub date: String,
    pub source: String,
    pub lines: Vec<ObsidianDailyNoteLineDto>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianEventDto {
    pub date: String,
    pub title: String,
    pub start: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianTaskDto {
    pub title: String,
    pub done: bool,
    pub due: Option<String>,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianSnapshotDto {
    pub events: Vec<ObsidianEventDto>,
    pub tasks: Vec<ObsidianTaskDto>,
    pub daily_note: Option<ObsidianDailyNoteDto>,
    pub daily_notes_scanned: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObsidianStatusDto {
    pub enabled: bool,
    pub vault_error: Option<String>,
    pub snapshot: Option<ObsidianSnapshotDto>,
}

#[derive(Debug, Clone)]
pub enum ObsidianSignal {
    Reload {
        enabled: bool,
        vault_path: String,
        note_folder: String,
    },
}

#[derive(Default)]
struct ObsidianShared {
    snapshot: Option<VaultSnapshot>,
    vault_error: Option<&'static str>,
}

#[derive(Clone)]
pub struct ObsidianHandle {
    shared: Arc<RwLock<ObsidianShared>>,
    tx: Sender<ObsidianSignal>,
}

impl ObsidianHandle {
    pub fn new() -> (Self, Receiver<ObsidianSignal>) {
        let (tx, rx) = mpsc::channel();
        (
            Self {
                shared: Arc::new(RwLock::new(ObsidianShared::default())),
                tx,
            },
            rx,
        )
    }

    fn set_data(&self, snapshot: Option<VaultSnapshot>, error: Option<&'static str>) {
        let mut guard = self
            .shared
            .write()
            .unwrap_or_else(|e| e.into_inner());
        guard.snapshot = snapshot;
        guard.vault_error = error;
    }

    pub fn status(&self, enabled: bool) -> ObsidianStatusDto {
        let guard = self
            .shared
            .read()
            .unwrap_or_else(|e| e.into_inner());
        ObsidianStatusDto {
            enabled,
            vault_error: guard.vault_error.map(str::to_string),
            snapshot: guard.snapshot.as_ref().map(snapshot_to_dto),
        }
    }

    pub fn send_reload(&self, enabled: bool, vault_path: String, note_folder: String) {
        let _ = self.tx.send(ObsidianSignal::Reload {
            enabled,
            vault_path,
            note_folder,
        });
    }
}

fn guard_error_key(err: VaultGuardError) -> &'static str {
    match err {
        VaultGuardError::PathMissing => "obsidian.err_not_found",
        VaultGuardError::NotADirectory => "obsidian.err_not_dir",
        VaultGuardError::NotAVault => "obsidian.err_not_vault",
    }
}

fn classify_note_line(line: &str) -> ObsidianDailyNoteLineDto {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(char::is_whitespace) && !rest.trim().is_empty() {
            return ObsidianDailyNoteLineDto {
                kind: ObsidianLineKind::Heading,
                text: clean_inline_links(rest.trim()),
                level: Some(hashes as u8),
                done: None,
            };
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        let rest = rest.trim_start();
        if let Some(stripped) = rest.strip_prefix('[')
            && let Some(close) = stripped.find(']')
        {
            let mark = stripped[..close].trim();
            let after = stripped[close + 1..].trim_start();
            if !after.is_empty() {
                if mark.is_empty() {
                    return ObsidianDailyNoteLineDto {
                        kind: ObsidianLineKind::Task,
                        text: clean_inline_links(after),
                        level: None,
                        done: Some(false),
                    };
                }
                if mark.eq_ignore_ascii_case("x") {
                    return ObsidianDailyNoteLineDto {
                        kind: ObsidianLineKind::Task,
                        text: clean_inline_links(after),
                        level: None,
                        done: Some(true),
                    };
                }
            }
        }
        return ObsidianDailyNoteLineDto {
            kind: ObsidianLineKind::Bullet,
            text: clean_inline_links(rest),
            level: None,
            done: None,
        };
    }
    if trimmed.starts_with('>') {
        let rest = trimmed.trim_start_matches('>').trim_start();
        return ObsidianDailyNoteLineDto {
            kind: ObsidianLineKind::Quote,
            text: clean_inline_links(rest),
            level: None,
            done: None,
        };
    }
    ObsidianDailyNoteLineDto {
        kind: ObsidianLineKind::Plain,
        text: clean_inline_links(line),
        level: None,
        done: None,
    }
}

fn daily_note_to_dto(note: &DailyNote) -> ObsidianDailyNoteDto {
    let lines = note
        .body
        .lines()
        .map(|line| line.trim_end())
        .filter(|line| !line.trim().is_empty())
        .map(classify_note_line)
        .collect();
    ObsidianDailyNoteDto {
        date: note.date.format("%Y-%m-%d").to_string(),
        source: note.source.clone(),
        lines,
    }
}

fn snapshot_to_dto(snapshot: &VaultSnapshot) -> ObsidianSnapshotDto {
    ObsidianSnapshotDto {
        events: snapshot
            .events
            .iter()
            .map(|ev| ObsidianEventDto {
                date: ev.date.format("%Y-%m-%d").to_string(),
                title: ev.title.clone(),
                start: ev.start.map(|s| s.format("%H:%M").to_string()),
                source: ev.source.clone(),
            })
            .collect(),
        tasks: snapshot
            .tasks
            .iter()
            .map(|tk| ObsidianTaskDto {
                title: tk.title.clone(),
                done: tk.done,
                due: tk.due.map(|d| d.format("%Y-%m-%d").to_string()),
                source: tk.source.clone(),
            })
            .collect(),
        daily_note: snapshot.daily_note.as_ref().map(daily_note_to_dto),
        daily_notes_scanned: snapshot.daily_notes_scanned,
    }
}

fn rescan_and_store(
    handle: &ObsidianHandle,
    enabled: bool,
    vault_path: &str,
    note_folder: &str,
    today: chrono::NaiveDate,
) -> ObsidianStatusDto {
    if !enabled {
        handle.set_data(None, None);
        return handle.status(false);
    }
    let folder = {
        let trimmed = note_folder.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    };
    match scan_vault(Path::new(vault_path.trim()), folder, today) {
        Ok(snapshot) => {
            handle.set_data(Some(snapshot), None);
        }
        Err(err) => {
            handle.set_data(None, Some(guard_error_key(err)));
        }
    }
    handle.status(true)
}

/// Validation gate + scan used by boot and by Settings updates. Invalid vault
/// paths revert `obsidian_enabled` to false and keep the guard error inline.
pub fn apply_settings(
    settings: &mut AppSettings,
    handle: &ObsidianHandle,
    now: DateTime<Utc>,
    tz: Tz,
) -> ObsidianStatusDto {
    let vault_path = settings.obsidian_vault_path.trim().to_string();
    if !settings.obsidian_enabled {
        handle.set_data(None, None);
        return handle.status(false);
    }
    if vault_path.is_empty() {
        settings.obsidian_enabled = false;
        handle.set_data(None, Some("obsidian.err_no_path"));
        return handle.status(false);
    }
    match validate_vault(Path::new(&vault_path)) {
        Ok(()) => {
            let today = now.with_timezone(&tz).date_naive();
            rescan_and_store(
                handle,
                true,
                &vault_path,
                &settings.obsidian_note_folder,
                today,
            )
        }
        Err(err) => {
            settings.obsidian_enabled = false;
            handle.set_data(None, Some(guard_error_key(err)));
            handle.status(false)
        }
    }
}

/// Manual Rescan pill / obsidian_rescan command: reads the vault again using
/// the persisted settings; scan errors stay inline without flipping the flag.
pub fn rescan_command(
    settings: &AppSettings,
    handle: &ObsidianHandle,
    now: DateTime<Utc>,
    tz: Tz,
) -> ObsidianStatusDto {
    let today = now.with_timezone(&tz).date_naive();
    rescan_and_store(
        handle,
        settings.obsidian_enabled,
        &settings.obsidian_vault_path,
        &settings.obsidian_note_folder,
        today,
    )
}

struct WorkerConfig {
    enabled: bool,
    vault_path: String,
    note_folder: String,
}

pub fn spawn_obsidian_worker(
    app: AppHandle,
    handle: ObsidianHandle,
    rx: Receiver<ObsidianSignal>,
    local_tz: String,
) {
    std::thread::spawn(move || {
        let tz: Tz = local_tz.parse().unwrap_or(chrono_tz::UTC);
        let mut config = WorkerConfig {
            enabled: false,
            vault_path: String::new(),
            note_folder: String::new(),
        };
        let mut watcher: Option<VaultWatcher> = None;
        let mut dirty_at: Option<Instant> = None;

        loop {
            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(ObsidianSignal::Reload {
                    enabled,
                    vault_path,
                    note_folder,
                }) => {
                    config = WorkerConfig {
                        enabled,
                        vault_path: vault_path.trim().to_string(),
                        note_folder: note_folder.trim().to_string(),
                    };
                    watcher = None;
                    dirty_at = None;
                    if config.enabled && !config.vault_path.is_empty() {
                        let vault = Path::new(&config.vault_path);
                        let watch_root = if config.note_folder.is_empty() {
                            vault.to_path_buf()
                        } else {
                            vault.join(&config.note_folder)
                        };
                        watcher = VaultWatcher::start(std::slice::from_ref(&watch_root)).ok();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(w) = watcher.as_ref()
                        && w.drain()
                    {
                        dirty_at = Some(Instant::now());
                    }
                    if let Some(at) = dirty_at
                        && at.elapsed().as_millis() >= VAULT_DEBOUNCE_MS
                    {
                        dirty_at = None;
                        let today = Utc::now().with_timezone(&tz).date_naive();
                        let dto = rescan_and_store(
                            &handle,
                            config.enabled,
                            &config.vault_path,
                            &config.note_folder,
                            today,
                        );
                        let _ = app.emit("gcal://obsidian-changed", &dto);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use std::path::PathBuf;

    fn temp_vault_dir(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "gcal-tauri-obsidian-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn guard_error_keys_match_the_obsidian_catalog() {
        assert_eq!(guard_error_key(VaultGuardError::PathMissing), "obsidian.err_not_found");
        assert_eq!(guard_error_key(VaultGuardError::NotADirectory), "obsidian.err_not_dir");
        assert_eq!(guard_error_key(VaultGuardError::NotAVault), "obsidian.err_not_vault");
    }

    #[test]
    fn apply_settings_reverts_enabled_on_empty_or_invalid_vault_path() {
        let (handle, _rx) = ObsidianHandle::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 20, 10, 0, 0).unwrap();
        let mut settings = AppSettings::default();
        settings.obsidian_enabled = true;
        let status = apply_settings(&mut settings, &handle, now, chrono_tz::UTC);
        assert!(!settings.obsidian_enabled);
        assert!(!status.enabled);
        assert_eq!(status.vault_error.as_deref(), Some("obsidian.err_no_path"));
        assert!(status.snapshot.is_none());

        settings.obsidian_enabled = true;
        settings.obsidian_vault_path = "/definitely/missing/vault".to_string();
        let status = apply_settings(&mut settings, &handle, now, chrono_tz::UTC);
        assert!(!settings.obsidian_enabled);
        assert_eq!(status.vault_error.as_deref(), Some("obsidian.err_not_found"));
    }

    #[test]
    fn valid_vault_scan_exposes_events_tasks_and_classified_daily_note() {
        let dir = temp_vault_dir("scan");
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
        std::fs::create_dir_all(dir.join("Daily")).unwrap();
        std::fs::write(
            dir.join("Daily/2026-12-20.md"),
            "---\ntags: work\n---\n## 14:00 Standup\n- [ ] ship it 📅 2026-12-21\n- [x] done [[Wiki|Alias]]\n> quote [[Target]]\n- bullet\nplain line\n",
        )
        .unwrap();

        let (handle, _rx) = ObsidianHandle::new();
        let now = Utc.with_ymd_and_hms(2026, 12, 20, 10, 0, 0).unwrap();
        let mut settings = AppSettings::default();
        settings.obsidian_enabled = true;
        settings.obsidian_vault_path = dir.to_string_lossy().to_string();
        settings.obsidian_note_folder = "Daily".to_string();
        let status = apply_settings(&mut settings, &handle, now, chrono_tz::UTC);
        assert!(settings.obsidian_enabled);
        assert!(status.enabled);
        assert!(status.vault_error.is_none());
        let snap = status.snapshot.expect("snapshot");
        assert_eq!(snap.daily_notes_scanned, 1);
        assert_eq!(snap.events.len(), 1);
        assert_eq!(snap.events[0].title, "Standup");
        assert_eq!(snap.events[0].date, "2026-12-20");
        assert_eq!(snap.events[0].start.as_deref(), Some("14:00"));
        assert_eq!(snap.tasks.len(), 2);
        assert!(!snap.tasks[0].done);
        assert_eq!(snap.tasks[0].due.as_deref(), Some("2026-12-21"));
        assert!(snap.tasks[1].done);

        let note = snap.daily_note.expect("daily note");
        assert_eq!(note.date, "2026-12-20");
        assert_eq!(note.source, "Daily/2026-12-20.md");
        let kinds: Vec<ObsidianLineKind> = note.lines.iter().map(|l| l.kind).collect();
        assert_eq!(
            kinds,
            vec![
                ObsidianLineKind::Heading,
                ObsidianLineKind::Task,
                ObsidianLineKind::Task,
                ObsidianLineKind::Quote,
                ObsidianLineKind::Bullet,
                ObsidianLineKind::Plain,
            ]
        );
        assert_eq!(note.lines[0].level, Some(2));
        assert!(note.lines[0].text.contains("Standup"));
        assert_eq!(note.lines[1].done, Some(false));
        assert_eq!(note.lines[2].done, Some(true));
        assert_eq!(note.lines[4].text, "bullet");
        assert_eq!(note.lines[5].text, "plain line");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
