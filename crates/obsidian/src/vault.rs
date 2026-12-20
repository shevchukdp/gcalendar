//! Vault guard, read-only scan and the in-memory snapshot (ROADMAP-0.3
//! Phase 1). Everything here is **read-only**: gcalendar never writes to the
//! vault, and the snapshot is display-only (no edit/delete/sync path exists).
//!
//! - [`validate_vault`] — the acceptance-criterion guard: the path must exist,
//!   be a directory and contain a `.obsidian/` subdirectory.
//! - [`scan_vault`] — walks the vault (or just the configured note folder),
//!   parses every `YYYY-MM-DD.md` daily note with [`crate::parser::parse_note`]
//!   and collects events + tasks + today's daily note.
//! - [`events_in_window`] / [`open_tasks_in_window`] — pure scope filters the
//!   agenda merge uses (the task rule mirrors the Google agenda: due inside
//!   the window **or** overdue).

use std::path::{Path, PathBuf};

use chrono::{NaiveDate, NaiveTime};

use crate::parser::{parse_note, strip_front_matter_for_body};

/// Why a path was rejected by the vault guard (ROADMAP acceptance criterion:
/// "path exists + `.obsidian/` present" — inline error, connector stays off).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultGuardError {
    /// The path does not exist.
    PathMissing,
    /// The path exists but is not a directory.
    NotADirectory,
    /// The directory has no `.obsidian/` subdirectory — not a vault.
    NotAVault,
}

/// The vault-shape guard: exists + directory + `.obsidian/` inside.
pub fn validate_vault(path: &Path) -> Result<(), VaultGuardError> {
    if !path.exists() {
        return Err(VaultGuardError::PathMissing);
    }
    if !path.is_dir() {
        return Err(VaultGuardError::NotADirectory);
    }
    if !path.join(".obsidian").is_dir() {
        return Err(VaultGuardError::NotAVault);
    }
    Ok(())
}

/// A daily-note event stamped with its note's calendar date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultEvent {
    /// The daily note's date (from the `YYYY-MM-DD.md` filename).
    pub date: NaiveDate,
    /// Event title (never empty).
    pub title: String,
    /// `HH:MM` start parsed from the heading/list item, when present.
    pub start: Option<NaiveTime>,
    /// Vault-relative source path (display provenance only).
    pub source: String,
}

/// A daily-note checklist task (read-only; `done` incl. the `✅` marker).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultTask {
    /// Task text with Obsidian-Tasks emoji dates stripped.
    pub title: String,
    /// Checked (`- [x]`) or `✅`-marked.
    pub done: bool,
    /// Obsidian-Tasks `📅` due date, when present.
    pub due: Option<NaiveDate>,
    /// Vault-relative source path.
    pub source: String,
}

/// Today's daily note, parsed + raw body (frontmatter stripped) for the
/// read-only panel.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyNote {
    /// The note's date.
    pub date: NaiveDate,
    /// Vault-relative source path.
    pub source: String,
    /// Parsed structure (events/tasks/links/frontmatter).
    pub doc: crate::parser::NoteDoc,
    /// Raw body with the YAML frontmatter block removed.
    pub body: String,
}

/// One read-only scan of the vault. Display-only — nothing here is written
/// back, and no sync path exists (Phase 1).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VaultSnapshot {
    /// Events from every daily note scanned, sorted by (date, time, title).
    pub events: Vec<VaultEvent>,
    /// Tasks from every daily note scanned, sorted by (due, title).
    pub tasks: Vec<VaultTask>,
    /// Today's note (`YYYY-MM-DD.md` in the note folder, else the vault
    /// root), when it exists.
    pub daily_note: Option<DailyNote>,
    /// How many daily notes were parsed (status line / debug).
    pub daily_notes_scanned: usize,
}

/// Defensive cap: at most this many daily notes are parsed per scan.
pub const MAX_DAILY_NOTES: usize = 500;

/// Scan the vault read-only. `note_folder` (vault-relative, e.g. "Daily")
/// restricts daily-note discovery to that subfolder; `None` scans the whole
/// vault. `today` selects the daily note for the panel. Returns the guard
/// error when the path is not a usable vault.
pub fn scan_vault(
    vault: &Path,
    note_folder: Option<&str>,
    today: NaiveDate,
) -> Result<VaultSnapshot, VaultGuardError> {
    validate_vault(vault)?;
    let folder = normalized_note_folder(note_folder);
    let root: PathBuf = match &folder {
        Some(f) => vault.join(f),
        None => vault.to_path_buf(),
    };

    let mut events: Vec<VaultEvent> = Vec::new();
    let mut tasks: Vec<VaultTask> = Vec::new();
    let mut scanned = 0usize;
    let mut today_path: Option<PathBuf> = None;

    if root.is_dir() {
        for entry in walkdir::WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| !is_hidden(e))
        {
            let Ok(entry) = entry else { continue };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            if !is_markdown(path) {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(date) = NaiveDate::parse_from_str(stem, "%Y-%m-%d") else {
                continue;
            };
            if scanned >= MAX_DAILY_NOTES {
                break;
            }
            let Ok(content) = std::fs::read_to_string(path) else {
                continue;
            };
            scanned += 1;
            let source = relative_source(vault, path);
            let doc = parse_note(&content);
            for ev in doc.events {
                events.push(VaultEvent {
                    date,
                    title: ev.title,
                    start: ev.start,
                    source: source.clone(),
                });
            }
            for tk in doc.tasks {
                tasks.push(VaultTask {
                    title: tk.title,
                    done: tk.done,
                    due: tk.due,
                    source: source.clone(),
                });
            }
            if date == today {
                today_path = Some(path.to_path_buf());
            }
        }
    }

    // Fallback: with a note folder configured, today's note may still sit in
    // the vault root (Obsidian's default daily-note location).
    if today_path.is_none() && folder.is_some() {
        let candidate = vault.join(format!("{}.md", today.format("%Y-%m-%d")));
        if candidate.is_file() {
            today_path = Some(candidate);
        }
    }

    let daily_note = today_path.and_then(|path| {
        let content = std::fs::read_to_string(&path).ok()?;
        Some(DailyNote {
            date: today,
            source: relative_source(vault, &path),
            doc: parse_note(&content),
            body: strip_front_matter_for_body(&content).to_string(),
        })
    });

    events.sort_by(|a, b| {
        (a.date, a.start.unwrap_or(NaiveTime::MIN), &a.title).cmp(&(
            b.date,
            b.start.unwrap_or(NaiveTime::MIN),
            &b.title,
        ))
    });
    tasks.sort_by(|a, b| (a.due.is_none(), a.due, &a.title).cmp(&(b.due.is_none(), b.due, &b.title)));

    Ok(VaultSnapshot {
        events,
        tasks,
        daily_note,
        daily_notes_scanned: scanned,
    })
}

/// Pure scope filter for the agenda merge: vault events whose note date falls
/// inside `[from, to]` (inclusive, calendar dates).
pub fn events_in_window<'a>(
    events: &'a [VaultEvent],
    from: NaiveDate,
    to: NaiveDate,
) -> Vec<&'a VaultEvent> {
    events
        .iter()
        .filter(|e| e.date >= from && e.date <= to)
        .collect()
}

/// Pure scope filter for the agenda merge: **open** vault tasks whose due date
/// is inside `[from, to]` or already overdue (`due < today`) — the same rule
/// the Google tasks list applies. Tasks without a due date stay out of the
/// timeline (they have no date to place).
pub fn open_tasks_in_window<'a>(
    tasks: &'a [VaultTask],
    from: NaiveDate,
    to: NaiveDate,
    today: NaiveDate,
) -> Vec<&'a VaultTask> {
    tasks
        .iter()
        .filter(|t| !t.done)
        .filter(|t| {
            t.due
                .map_or(false, |d| (d >= from && d <= to) || d < today)
        })
        .collect()
}

/// Trim + normalize the optional note folder; empty/whitespace → `None`.
/// Leading/trailing slashes and `..` components are stripped so a mistyped
/// folder cannot escape the vault.
fn normalized_note_folder(folder: Option<&str>) -> Option<PathBuf> {
    let raw = folder?.trim();
    if raw.is_empty() {
        return None;
    }
    let parts = Path::new(raw)
        .components()
        .filter(|c| !matches!(c, std::path::Component::ParentDir))
        .collect::<Vec<_>>();
    if parts.is_empty() {
        return None;
    }
    let mut out = PathBuf::new();
    for part in parts {
        out.push(part.as_os_str());
    }
    Some(out)
}

/// Hidden entries (`.obsidian`, `.trash`, `.git`, …) are never descended into.
fn is_hidden(entry: &walkdir::DirEntry) -> bool {
    entry
        .file_name()
        .to_string_lossy()
        .starts_with('.')
}

fn is_markdown(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("md"))
        .unwrap_or(false)
}

/// Vault-relative path for display provenance (falls back to the full path
/// when the entry is somehow outside the vault root). Separators are
/// normalised to `/` so the string is stable across platforms (Windows walkdir
/// yields `\`, which would otherwise leak into the UI badge and break parity
/// with the vault-relative `note_folder` setting that users type with `/`).
fn relative_source(vault: &Path, path: &Path) -> String {
    path.strip_prefix(vault)
        .unwrap_or(path)
        .to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A unique temp dir for the guard/scan tests (no tempfile dep — the
    /// crate stays on the four allowed dependencies).
    fn temp_vault_dir(name: &str) -> PathBuf {
        let mut dir = std::env::temp_dir();
        dir.push(format!(
            "gcal-obsidian-test-{}-{}-{}",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_vault(dir: &Path) {
        std::fs::create_dir_all(dir.join(".obsidian")).unwrap();
    }

    #[test]
    fn guard_rejects_missing_path() {
        let dir = temp_vault_dir("missing");
        let missing = dir.join("nope");
        assert_eq!(validate_vault(&missing), Err(VaultGuardError::PathMissing));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn guard_rejects_file() {
        let dir = temp_vault_dir("file");
        let file = dir.join("plain.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(
            validate_vault(&file),
            Err(VaultGuardError::NotADirectory)
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn guard_rejects_dir_without_obsidian() {
        let dir = temp_vault_dir("plain");
        assert_eq!(validate_vault(&dir), Err(VaultGuardError::NotAVault));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn guard_accepts_real_vault_shape() {
        let dir = temp_vault_dir("vault");
        make_vault(&dir);
        assert_eq!(validate_vault(&dir), Ok(()));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scan_extracts_events_tasks_and_daily_note() {
        let dir = temp_vault_dir("scan");
        make_vault(&dir);
        std::fs::create_dir_all(dir.join("Daily")).unwrap();
        std::fs::write(
            dir.join("Daily/2026-12-20.md"),
            "---\ntags: work\n---\n## 14:00 Standup\n- [ ] ship it 📅 2026-12-21\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("Daily/2026-12-21.md"),
            "## 09:00 Planning\n- [x] old task\n",
        )
        .unwrap();
        // a non-daily note must be ignored
        std::fs::write(dir.join("Daily/ideas.md"), "## 10:00 not an event\n").unwrap();

        let today = NaiveDate::parse_from_str("2026-12-20", "%Y-%m-%d").unwrap();
        let snap = scan_vault(&dir, Some("Daily"), today).unwrap();
        assert_eq!(snap.daily_notes_scanned, 2);
        assert_eq!(snap.events.len(), 2);
        assert_eq!(snap.events[0].title, "Standup");
        assert_eq!(snap.events[0].date, today);
        assert_eq!(snap.events[0].start, Some(NaiveTime::from_hms_opt(14, 0, 0).unwrap()));
        assert_eq!(snap.events[0].source, "Daily/2026-12-20.md");
        assert_eq!(snap.events[1].title, "Planning");
        assert_eq!(snap.tasks.len(), 2);
        assert!(!snap.tasks[0].done);
        assert_eq!(snap.tasks[0].due, Some(NaiveDate::parse_from_str("2026-12-21", "%Y-%m-%d").unwrap()));
        assert!(snap.tasks[1].done);
        let note = snap.daily_note.as_ref().unwrap();
        assert_eq!(note.date, today);
        assert!(note.body.contains("14:00 Standup"));
        assert!(!note.body.starts_with("---"), "frontmatter stripped from body");
        assert_eq!(note.doc.front_matter.get("tags").map(String::as_str), Some("work"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scan_without_folder_finds_root_and_nested_daily_notes() {
        let dir = temp_vault_dir("scan-root");
        make_vault(&dir);
        std::fs::write(dir.join("2026-12-20.md"), "## 08:00 Root note\n").unwrap();
        std::fs::create_dir_all(dir.join("Journal")).unwrap();
        std::fs::write(dir.join("Journal/2026-12-19.md"), "- [ ] nested task\n").unwrap();

        let today = NaiveDate::parse_from_str("2026-12-20", "%Y-%m-%d").unwrap();
        let snap = scan_vault(&dir, None, today).unwrap();
        assert_eq!(snap.daily_notes_scanned, 2);
        assert_eq!(snap.events.len(), 1);
        assert_eq!(snap.events[0].source, "2026-12-20.md");
        assert_eq!(snap.tasks.len(), 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scan_daily_note_falls_back_to_vault_root() {
        let dir = temp_vault_dir("scan-fallback");
        make_vault(&dir);
        std::fs::create_dir_all(dir.join("Daily")).unwrap();
        // today's note lives in the root while the folder setting points elsewhere
        std::fs::write(dir.join("2026-12-20.md"), "## 07:00 From root\n").unwrap();

        let today = NaiveDate::parse_from_str("2026-12-20", "%Y-%m-%d").unwrap();
        let snap = scan_vault(&dir, Some("Daily"), today).unwrap();
        assert!(snap.daily_note.is_some());
        assert_eq!(snap.daily_note.unwrap().source, "2026-12-20.md");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scan_on_invalid_path_returns_guard_error() {
        let dir = temp_vault_dir("invalid");
        let today = NaiveDate::parse_from_str("2026-12-20", "%Y-%m-%d").unwrap();
        assert_eq!(
            scan_vault(&dir, None, today),
            Err(VaultGuardError::NotAVault)
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn note_folder_cannot_escape_the_vault() {
        let dir = temp_vault_dir("escape");
        make_vault(&dir);
        let today = NaiveDate::parse_from_str("2026-12-20", "%Y-%m-%d").unwrap();
        // ".." components are filtered → the scan falls back to the vault root
        let snap = scan_vault(&dir, Some("../elsewhere"), today).unwrap();
        assert_eq!(snap.daily_notes_scanned, 0);
        assert!(snap.events.is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn window_filters_mirror_the_agenda_rules() {
        let d = |s: &str| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        let events = vec![
            VaultEvent { date: d("2026-12-19"), title: "before".into(), start: None, source: "a.md".into() },
            VaultEvent { date: d("2026-12-20"), title: "inside".into(), start: None, source: "a.md".into() },
            VaultEvent { date: d("2026-12-25"), title: "after".into(), start: None, source: "a.md".into() },
        ];
        let in_window = events_in_window(&events, d("2026-12-20"), d("2026-12-24"));
        assert_eq!(in_window.len(), 1);
        assert_eq!(in_window[0].title, "inside");

        let tasks = vec![
            VaultTask { title: "open-due".into(), done: false, due: Some(d("2026-12-21")), source: "a.md".into() },
            VaultTask { title: "open-overdue".into(), done: false, due: Some(d("2026-12-01")), source: "a.md".into() },
            VaultTask { title: "done".into(), done: true, due: Some(d("2026-12-21")), source: "a.md".into() },
            VaultTask { title: "no-due".into(), done: false, due: None, source: "a.md".into() },
        ];
        let open = open_tasks_in_window(&tasks, d("2026-12-20"), d("2026-12-24"), d("2026-12-20"));
        let titles: Vec<&str> = open.iter().map(|t| t.title.as_str()).collect();
        assert_eq!(titles, vec!["open-due", "open-overdue"]);
    }
}
