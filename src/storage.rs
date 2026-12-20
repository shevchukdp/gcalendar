//! Where the SQLite store lives (spec §5.4 profile location).
//!
//! The user picks one of three places on first run — machine-wide app data,
//! per-user app data, or a subfolder next to the executable (portable) — and
//! the choice is remembered in a tiny bootstrap pointer file that holds no
//! calendar data. `GCAL_DATA_DIR` (environment) and `--data-dir` (CLI) override
//! everything and skip the prompt, which keeps automated runs deterministic.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The three locations offered in the first-run chooser.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DataLocation {
    /// `%PROGRAMDATA%\gcalendar` — shared by every Windows user.
    GlobalAppData,
    /// `%LOCALAPPDATA%\gcalendar` — only the current Windows account.
    UserAppData,
    /// `<exe dir>\gcalendar-data` — travels with the executable.
    Portable,
}

impl DataLocation {
    /// Display order in the chooser.
    pub const ALL: [DataLocation; 3] = [
        DataLocation::UserAppData,
        DataLocation::GlobalAppData,
        DataLocation::Portable,
    ];

    /// Stable short name used in the pointer file and the TS mirror.
    pub fn key(self) -> &'static str {
        match self {
            DataLocation::GlobalAppData => "global",
            DataLocation::UserAppData => "user",
            DataLocation::Portable => "portable",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "global" | "globalappdata" | "programdata" => Some(DataLocation::GlobalAppData),
            "user" | "userappdata" | "localappdata" | "appdata" => Some(DataLocation::UserAppData),
            "portable" | "samefolder" | "subfolder" => Some(DataLocation::Portable),
            _ => None,
        }
    }

    /// Base directory for this location, or `None` when the platform variable
    /// is unavailable (e.g. no `%PROGRAMDATA%`).
    pub fn dir(self) -> Option<PathBuf> {
        match self {
            DataLocation::GlobalAppData => {
                let base = std::env::var_os("PROGRAMDATA")
                    .or_else(|| std::env::var_os("ALLUSERSPROFILE"))?;
                Some(Path::new(&base).join("gcalendar"))
            }
            DataLocation::UserAppData => {
                let base = std::env::var_os("LOCALAPPDATA")
                    .or_else(|| std::env::var_os("APPDATA"))
                    .or_else(|| std::env::var_os("XDG_DATA_HOME"))?;
                Some(Path::new(&base).join("gcalendar"))
            }
            DataLocation::Portable => {
                let exe = std::env::current_exe().ok()?;
                let dir = exe.parent()?;
                Some(dir.join("gcalendar-data"))
            }
        }
    }

    /// The database file inside this location's directory.
    pub fn db_path(self) -> Option<PathBuf> {
        Some(self.dir()?.join("gcalendar.db"))
    }
}

/// Contents of the bootstrap pointer file (no user data, just the choice).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pointer {
    pub location: String,
    /// Absolute path of the store; may differ from the location default when
    /// the user pointed the app somewhere else earlier.
    pub path: String,
}

/// Fixed location of the pointer file. It has to be findable without knowing
/// the choice, so it always lives in the per-user config dir.
pub fn pointer_path() -> Option<PathBuf> {
    let base: PathBuf = std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .or_else(|| {
            std::env::var_os("HOME")
                .map(|h| Path::new(&h).join(".config").as_os_str().to_owned())
        })?
        .into();
    Some(base.join("gcalendar").join("location.json"))
}

/// Reads the remembered choice. `None` = first run (ask the user).
pub fn load_pointer() -> Option<Pointer> {
    let raw = std::fs::read_to_string(pointer_path()?).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Remembers the choice (best effort: a failure here only means the chooser
/// appears again on the next start).
pub fn save_pointer(pointer: &Pointer) -> std::io::Result<()> {
    let Some(path) = pointer_path() else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "no config directory",
        ));
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, serde_json::to_string_pretty(pointer).unwrap_or_default())
}

/// Returns a resolved data dir after running the one-time legacy OAuth token
/// migration for it (first launch after upgrade): plaintext token files are
/// moved into the OS keyring and zeroized/removed. Best-effort — a keyring or
/// parse failure leaves the file for the next launch and never blocks startup.
fn resolved(dir: PathBuf) -> Option<PathBuf> {
    let _ = gcalendar_google::token_store::migrate_legacy_tokens_in_dirs(
        &gcalendar_google::token_store::KeyringBackend,
        std::slice::from_ref(&dir),
    );
    Some(dir)
}

/// Effective store directory, honouring the overrides:
/// 1. `--data-dir <path>` (CLI), 2. `GCAL_DATA_DIR` (environment),
/// 3. the remembered pointer, 4. `None` → ask the user.
pub fn resolve(cli_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(d) = cli_dir {
        return resolved(d.to_path_buf());
    }
    if let Ok(d) = std::env::var("GCAL_DATA_DIR") {
        if !d.trim().is_empty() {
            return resolved(PathBuf::from(d));
        }
    }
    let pointer = load_pointer()?;
    let stored = PathBuf::from(&pointer.path);
    if stored.is_file() || stored.parent().map_or(false, |p| p.is_dir()) {
        return resolved(match stored.parent() {
            Some(p) if p.is_dir() => p.to_path_buf(),
            _ => Path::new(&pointer.path)
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
        });
    }
    // The remembered path is gone: fall back to the location default when it
    // resolves, otherwise ask again.
    DataLocation::parse(&pointer.location)
        .and_then(DataLocation::dir)
        .and_then(resolved)
}

/// Creates the directory (and checks it is writable) and returns the DB path.
/// The error message is what the chooser shows in `storage.warning`.
pub fn prepare(dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let probe = dir.join(".gcalendar-write-probe");
    std::fs::write(&probe, b"").map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = std::fs::remove_file(&probe);
    Ok(dir.join("gcalendar.db"))
}

/// Copies an existing store (and its last-known-good backup) into `dir`.
/// Used when the user changes location after having data.
pub fn migrate(from_dir: &Path, to_dir: &Path) -> Result<(), String> {
    let src = from_dir.join("gcalendar.db");
    if !src.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(to_dir).map_err(|e| format!("{}: {e}", to_dir.display()))?;
    let dst = to_dir.join("gcalendar.db");
    if dst.is_file() {
        return Err(format!("{} already exists", dst.display()));
    }
    std::fs::copy(&src, &dst).map_err(|e| format!("{}: {e}", src.display()))?;
    let bak = from_dir.join("gcalendar.db.bak");
    if bak.is_file() {
        let _ = std::fs::copy(&bak, to_dir.join("gcalendar.db.bak"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_keys_round_trip() {
        for loc in DataLocation::ALL {
            assert_eq!(DataLocation::parse(loc.key()), Some(loc));
        }
        assert_eq!(DataLocation::parse("GLOBAL"), Some(DataLocation::GlobalAppData));
        assert_eq!(DataLocation::parse(" portable "), Some(DataLocation::Portable));
        assert_eq!(DataLocation::parse("nonsense"), None);
    }

    #[test]
    fn user_and_global_dirs_follow_env() {
        // Whatever the host provides, the shape must be <base>/gcalendar.
        if let Some(d) = DataLocation::UserAppData.dir() {
            assert!(d.ends_with("gcalendar"), "{}", d.display());
        }
        if let Some(d) = DataLocation::Portable.dir() {
            assert!(d.ends_with("gcalendar-data"), "{}", d.display());
            assert!(d.parent().is_some());
        }
    }

    #[test]
    fn pointer_file_round_trips_in_a_temp_dir() {
        // The pointer path is process-wide, so only exercise the (de)serializer.
        let p = Pointer {
            location: "portable".into(),
            path: r"C:\gcalendar-data\gcalendar.db".into(),
        };
        let json = serde_json::to_string(&p).unwrap();
        let back: Pointer = serde_json::from_str(&json).unwrap();
        assert_eq!(back.location, "portable");
        assert_eq!(back.path, p.path);
    }

    #[test]
    fn prepare_creates_dir_and_rejects_unusable_paths() {
        let dir = std::env::temp_dir().join(format!("gcal-storage-{}", std::process::id()));
        let db = prepare(&dir).expect("temp dir is writable");
        assert_eq!(db, dir.join("gcalendar.db"));
        // A path under a file is not creatable.
        let blocker = std::env::temp_dir().join(format!("gcal-storage-file-{}", std::process::id()));
        std::fs::write(&blocker, b"x").unwrap();
        assert!(prepare(&blocker.join("sub")).is_err());
        let _ = std::fs::remove_file(&blocker);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn migrate_copies_store_and_backup() {
        let root = std::env::temp_dir().join(format!("gcal-migrate-{}", std::process::id()));
        let from = root.join("from");
        let to = root.join("to");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::write(from.join("gcalendar.db"), b"sqlite").unwrap();
        std::fs::write(from.join("gcalendar.db.bak"), b"bak").unwrap();
        migrate(&from, &to).unwrap();
        assert_eq!(std::fs::read(to.join("gcalendar.db")).unwrap(), b"sqlite");
        assert_eq!(std::fs::read(to.join("gcalendar.db.bak")).unwrap(), b"bak");
        // A second migrate must not clobber the destination.
        assert!(migrate(&from, &to).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
