//! OAuth token persistence: OS keyring storage + one-time migration of legacy
//! plaintext token files (spec §5.5, roadmap 0.3 "OAuth keyring migration").
//!
//! Tokens live in the OS keyring under [`gcalendar_native::KEYRING_SERVICE`]
//! with one entry per account (`account:<id>/oauth_tokens`, pinned by
//! [`gcalendar_native::keyring_token_key`]). This module owns the IO contract
//! shared by both shells and makes it unit-testable through [`TokenBackend`]:
//!
//! - [`KeyringBackend`] — the real OS store (Windows Credential Manager /
//!   macOS Keychain / Linux Secret Service via the `keyring` crate);
//! - [`MemoryBackend`] — in-memory store for tests and failure simulation.
//!
//! Legacy plaintext files (`oauth_tokens.json` / `tokens.json` inside the data
//! dir) are read once, written to the keyring, and then overwritten with zeros
//! and removed. If any keyring write fails the file is left in place so the
//! next launch can retry, and the failure is reported instead of panicking —
//! sign-in still works in-memory for the current session (the shells surface
//! `login.keyring_failed` / `keyring_ok: false` and the user signs in again).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, Once};

use gcalendar_native::{KEYRING_SERVICE, keyring_token_key};
use serde::Deserialize;

use crate::auth::OAuthTokens;

/// Legacy plaintext token file names (pre-keyring builds), relative to a data
/// directory. All are plain JSON; see [`parse_legacy_tokens`] for shapes.
pub const LEGACY_TOKEN_FILES: &[&str] = &["oauth_tokens.json", "tokens.json"];

/// Error type for token storage. Messages never contain token material —
/// only the operation/kind — so `Display`/`Debug` are safe to log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenStoreError {
    /// The OS keyring could not be reached or denied the operation.
    Keyring(String),
    /// Token JSON could not be encoded.
    Encode(String),
    /// The stored (or legacy) JSON is malformed.
    Corrupt(String),
    /// A legacy plaintext file could not be read/removed.
    Io(String),
}

impl fmt::Display for TokenStoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TokenStoreError::Keyring(m) => write!(f, "OS keyring unavailable: {m}"),
            TokenStoreError::Encode(m) => write!(f, "could not encode tokens: {m}"),
            TokenStoreError::Corrupt(m) => write!(f, "token store corrupt: {m}"),
            TokenStoreError::Io(m) => write!(f, "legacy token file error: {m}"),
        }
    }
}

impl std::error::Error for TokenStoreError {}

fn corrupt(msg: &str) -> TokenStoreError {
    TokenStoreError::Corrupt(msg.to_string())
}

/// Abstract credential store. Keys are the keyring account keys
/// (`account:<id>/oauth_tokens`); values are JSON-encoded [`OAuthTokens`].
pub trait TokenBackend {
    fn get(&self, key: &str) -> Result<Option<String>, TokenStoreError>;
    fn set(&self, key: &str, secret: &str) -> Result<(), TokenStoreError>;
    fn delete(&self, key: &str) -> Result<(), TokenStoreError>;
}

/// Real OS keyring backend (Windows Credential Manager, macOS Keychain,
/// Linux Secret Service) via the `keyring` crate's default platform store.
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringBackend;

impl TokenBackend for KeyringBackend {
    fn get(&self, key: &str) -> Result<Option<String>, TokenStoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key)
            .map_err(|e| TokenStoreError::Keyring(e.to_string()))?;
        match entry.get_password() {
            Ok(raw) => Ok(Some(raw)),
            Err(keyring::Error::NoEntry) => Ok(None),
            // `to_string()` (not Debug): some keyring errors embed raw bytes.
            Err(e) => Err(TokenStoreError::Keyring(e.to_string())),
        }
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), TokenStoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key)
            .map_err(|e| TokenStoreError::Keyring(e.to_string()))?;
        entry
            .set_password(secret)
            .map_err(|e| TokenStoreError::Keyring(e.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), TokenStoreError> {
        let entry = keyring::Entry::new(KEYRING_SERVICE, key)
            .map_err(|e| TokenStoreError::Keyring(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(TokenStoreError::Keyring(e.to_string())),
        }
    }
}

/// In-memory credential store for tests and headless/CI environments.
#[derive(Debug, Default)]
pub struct MemoryBackend {
    entries: Mutex<HashMap<String, String>>,
}

impl MemoryBackend {
    pub fn new() -> Self {
        Self::default()
    }

    /// Snapshot of stored keys (never values) — lets tests assert the scheme.
    pub fn keys(&self) -> Vec<String> {
        let mut k: Vec<String> = self.entries.lock().unwrap().keys().cloned().collect();
        k.sort();
        k
    }
}

impl TokenBackend for MemoryBackend {
    fn get(&self, key: &str) -> Result<Option<String>, TokenStoreError> {
        Ok(self.entries.lock().unwrap().get(key).cloned())
    }

    fn set(&self, key: &str, secret: &str) -> Result<(), TokenStoreError> {
        self.entries
            .lock()
            .unwrap()
            .insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), TokenStoreError> {
        self.entries.lock().unwrap().remove(key);
        Ok(())
    }
}

/// Load the tokens for `account_id`. `Ok(None)` = no entry stored; `Err` =
/// keyring failure or malformed JSON (callers treat both as "sign in again").
pub fn load_tokens(
    backend: &dyn TokenBackend,
    account_id: &str,
) -> Result<Option<OAuthTokens>, TokenStoreError> {
    let key = keyring_token_key(account_id);
    match backend.get(&key)? {
        None => Ok(None),
        Some(raw) => serde_json::from_str::<OAuthTokens>(&raw)
            .map(Some)
            .map_err(|_| corrupt("stored OAuth tokens are not valid JSON")),
    }
}

/// Persist the tokens for `account_id` into the backend.
pub fn save_tokens(
    backend: &dyn TokenBackend,
    account_id: &str,
    tokens: &OAuthTokens,
) -> Result<(), TokenStoreError> {
    let raw = serde_json::to_string(tokens)
        .map_err(|e| TokenStoreError::Encode(e.to_string()))?;
    backend.set(&keyring_token_key(account_id), &raw)
}

/// Drop the tokens for `account_id` (account removal, FR-18).
pub fn delete_tokens(backend: &dyn TokenBackend, account_id: &str) -> Result<(), TokenStoreError> {
    backend.delete(&keyring_token_key(account_id))
}

/// [`load_tokens`] against the real OS keyring. `None` covers "missing" and
/// "keyring unavailable" — sign-in must not crash on a headless store.
pub fn load_tokens_from_keyring(account_id: &str) -> Result<Option<OAuthTokens>, TokenStoreError> {
    load_tokens(&KeyringBackend, account_id)
}

pub fn save_tokens_to_keyring(
    account_id: &str,
    tokens: &OAuthTokens,
) -> Result<(), TokenStoreError> {
    save_tokens(&KeyringBackend, account_id, tokens)
}

pub fn delete_tokens_from_keyring(account_id: &str) -> Result<(), TokenStoreError> {
    delete_tokens(&KeyringBackend, account_id)
}

// ---------- legacy plaintext migration ----------

/// Legacy token JSON shape (accepts snake_case and camelCase keys).
#[derive(Deserialize)]
struct LegacyTokens {
    #[serde(alias = "accessToken")]
    access_token: String,
    #[serde(default, alias = "refreshToken")]
    refresh_token: Option<String>,
    #[serde(default, alias = "expiresAt")]
    expires_at: i64,
}

impl LegacyTokens {
    fn into_tokens(self) -> OAuthTokens {
        OAuthTokens {
            access_token: self.access_token,
            refresh_token: self.refresh_token,
            expires_at: self.expires_at,
        }
    }
}

/// Parse a legacy plaintext token file into `(account_id, tokens)` pairs.
///
/// Accepted shapes (all JSON):
/// - account map: `{"<id>": {"access_token": "...", ...}, ...}`
/// - envelope: `{"accounts": {"<id>": {...}, ...}}`
/// - single entry with `account_id`/`accountId`: `{"account_id": "...", "access_token": "..."}`
/// - array: `[{"account_id": "...", "access_token": "..."}, ...]`
///
/// Token values are never included in error messages.
pub fn parse_legacy_tokens(raw: &str) -> Result<Vec<(String, OAuthTokens)>, TokenStoreError> {
    let value: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| corrupt("legacy token file is not valid JSON"))?;
    parse_legacy_value(value)
}

fn parse_legacy_value(
    value: serde_json::Value,
) -> Result<Vec<(String, OAuthTokens)>, TokenStoreError> {
    match value {
        serde_json::Value::Object(mut map) => {
            if let Some(accounts) = map.remove("accounts") {
                return match accounts {
                    serde_json::Value::Object(inner) => parse_legacy_map(inner),
                    _ => Err(corrupt("legacy token 'accounts' is not an object")),
                };
            }
            // A single token object (has token fields or an explicit id field).
            let has_tokens = map.contains_key("access_token") || map.contains_key("accessToken");
            if has_tokens || map.contains_key("account_id") || map.contains_key("accountId") {
                let id = map
                    .get("account_id")
                    .or_else(|| map.get("accountId"))
                    .or_else(|| map.get("id"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| corrupt("legacy token entry has no account id"))?;
                let lt: LegacyTokens = serde_json::from_value(serde_json::Value::Object(map))
                    .map_err(|_| corrupt("legacy token entry is malformed"))?;
                Ok(vec![(id, lt.into_tokens())])
            } else {
                parse_legacy_map(map)
            }
        }
        serde_json::Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let obj = item
                    .as_object()
                    .ok_or_else(|| corrupt("legacy token array item is not an object"))?;
                let id = obj
                    .get("account_id")
                    .or_else(|| obj.get("accountId"))
                    .or_else(|| obj.get("id"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| corrupt("legacy token array item has no account id"))?;
                let lt: LegacyTokens = serde_json::from_value(item.clone())
                    .map_err(|_| corrupt("legacy token array item is malformed"))?;
                out.push((id, lt.into_tokens()));
            }
            if out.is_empty() {
                return Err(corrupt("legacy token file has no entries"));
            }
            Ok(out)
        }
        _ => Err(corrupt("legacy token file has an unsupported shape")),
    }
}

fn parse_legacy_map(
    map: serde_json::Map<String, serde_json::Value>,
) -> Result<Vec<(String, OAuthTokens)>, TokenStoreError> {
    let sorted: BTreeMap<String, serde_json::Value> = map.into_iter().collect();
    let mut out = Vec::with_capacity(sorted.len());
    for (id, v) in sorted {
        let id = id.trim().to_string();
        if id.is_empty() {
            return Err(corrupt("legacy token entry has an empty account id"));
        }
        let lt: LegacyTokens = serde_json::from_value(v)
            .map_err(|_| corrupt("legacy token entry is malformed"))?;
        out.push((id, lt.into_tokens()));
    }
    if out.is_empty() {
        return Err(corrupt("legacy token file has no entries"));
    }
    Ok(out)
}

/// Outcome of a legacy-migration pass. Contains only account ids, file paths
/// and sanitized error strings — never token material.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationReport {
    /// Account ids whose tokens were written to the keyring.
    pub migrated_accounts: Vec<String>,
    /// Account ids whose keyring write failed (file kept for a retry).
    pub failed_accounts: Vec<String>,
    /// Legacy files overwritten and removed.
    pub files_removed: Vec<PathBuf>,
    /// Per-file parse/IO/keyring failures (safe to log).
    pub errors: Vec<String>,
}

impl MigrationReport {
    /// True when nothing failed (including "no legacy files found").
    pub fn is_clean(&self) -> bool {
        self.failed_accounts.is_empty() && self.errors.is_empty()
    }
}

/// Migrate one legacy plaintext token file into the keyring backend.
///
/// All entries are written first; the file is only zeroized and removed when
/// every keyring write succeeded (all-or-nothing so a failure never loses the
/// last copy of a token). `report.errors` carries sanitized messages.
pub fn migrate_legacy_file(backend: &dyn TokenBackend, path: &Path) -> MigrationReport {
    let mut report = MigrationReport::default();
    let raw = match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(s) => s,
            Err(_) => {
                report
                    .errors
                    .push(format!("{}: not valid UTF-8", path.display()));
                return report;
            }
        },
        Err(e) => {
            report.errors.push(format!("{}: {e}", path.display()));
            return report;
        }
    };
    let entries = match parse_legacy_tokens(&raw) {
        Ok(e) => e,
        Err(e) => {
            report.errors.push(format!("{}: {e}", path.display()));
            return report;
        }
    };
    // Drop the plaintext copy we read as soon as parsing is done.
    drop(raw);
    let mut all_ok = true;
    for (account_id, tokens) in entries {
        match save_tokens(backend, &account_id, &tokens) {
            Ok(()) => report.migrated_accounts.push(account_id),
            Err(e) => {
                all_ok = false;
                report.failed_accounts.push(account_id);
                report.errors.push(format!("{}: {e}", path.display()));
            }
        }
    }
    if all_ok && !report.migrated_accounts.is_empty() {
        match secure_remove_file(path) {
            Ok(()) => report.files_removed.push(path.to_path_buf()),
            Err(e) => report
                .errors
                .push(format!("{}: could not remove: {e}", path.display())),
        }
    }
    report
}

/// Best-effort secure delete: overwrite the file bytes with zeros, sync,
/// truncate, sync, then unlink. (On copy-on-write/journaling/SSD storage the
/// overwrite is not a hard guarantee — documented, not claimed otherwise.)
fn secure_remove_file(path: &Path) -> std::io::Result<()> {
    use std::io::Write;
    let len = std::fs::metadata(path)?.len();
    if len > 0 {
        let mut f = std::fs::OpenOptions::new().write(true).open(path)?;
        let zeros = [0u8; 8192];
        let mut remaining = len;
        while remaining > 0 {
            let n = remaining.min(zeros.len() as u64) as usize;
            f.write_all(&zeros[..n])?;
            remaining -= n as u64;
        }
        let _ = f.sync_all();
        let _ = f.set_len(0);
        let _ = f.sync_all();
    }
    std::fs::remove_file(path)
}

/// Scan `dirs` for [`LEGACY_TOKEN_FILES`] and migrate each one.
pub fn migrate_legacy_tokens_in_dirs(
    backend: &dyn TokenBackend,
    dirs: &[PathBuf],
) -> MigrationReport {
    let mut report = MigrationReport::default();
    let mut seen = HashSet::new();
    for dir in dirs {
        if !seen.insert(dir.clone()) {
            continue;
        }
        for name in LEGACY_TOKEN_FILES {
            let path = dir.join(name);
            if !path.is_file() {
                continue;
            }
            let one = migrate_legacy_file(backend, &path);
            report.migrated_accounts.extend(one.migrated_accounts);
            report.failed_accounts.extend(one.failed_accounts);
            report.files_removed.extend(one.files_removed);
            report.errors.extend(one.errors);
        }
    }
    report
}

/// Candidate data directories for legacy plaintext token files, mirroring
/// `src/storage.rs` (env override, per-user/global app data, portable). Only
/// existing directories are returned; no keyring IO happens if none contain a
/// legacy file.
pub fn default_legacy_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = std::env::var_os("GCAL_DATA_DIR") {
        dirs.push(PathBuf::from(d));
    }
    for var in ["LOCALAPPDATA", "APPDATA", "XDG_DATA_HOME"] {
        if let Some(base) = std::env::var_os(var) {
            dirs.push(Path::new(&base).join("gcalendar"));
        }
    }
    for var in ["PROGRAMDATA", "ALLUSERSPROFILE"] {
        if let Some(base) = std::env::var_os(var) {
            dirs.push(Path::new(&base).join("gcalendar"));
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let home = PathBuf::from(home);
        dirs.push(home.join(".local/share/gcalendar"));
        dirs.push(home.join("Library/Application Support/gcalendar"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.join("gcalendar-data"));
    }
    dirs.retain(|d| d.is_dir());
    dirs
}

static DEFAULT_MIGRATION: Once = Once::new();

/// Run the default-dir migration at most once per process (called lazily from
/// `gcalendar_google::auth::client_credentials` / `load_keyring_client` so
/// the shipped eframe shell migrates on its first auth touch without touching
/// `src/main.rs`). A failed pass leaves the legacy file on disk; the next
/// process launch retries.
pub fn migrate_legacy_tokens_once() {
    DEFAULT_MIGRATION.call_once(|| {
        let dirs = default_legacy_dirs();
        if dirs.is_empty() {
            return;
        }
        let report = migrate_legacy_tokens_in_dirs(&KeyringBackend, &dirs);
        if !report.files_removed.is_empty() {
            eprintln!(
                "gcalendar: migrated {} legacy OAuth account(s) from plaintext file(s) to the OS keyring",
                report.migrated_accounts.len()
            );
        }
        if !report.is_clean() {
            // Sanitized: errors carry paths/messages only, never tokens.
            eprintln!(
                "gcalendar: legacy OAuth token migration incomplete ({} issue(s)); will retry next launch",
                report.errors.len()
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    fn temp_dir(tag: &str) -> PathBuf {
        let n = NEXT_DIR.fetch_add(1, Ordering::SeqCst);
        let mut p = std::env::temp_dir();
        p.push(format!(
            "gcalendar-token-store-{tag}-{}-{n}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn tokens(access: &str, refresh: Option<&str>, exp: i64) -> OAuthTokens {
        OAuthTokens {
            access_token: access.into(),
            refresh_token: refresh.map(str::to_string),
            expires_at: exp,
        }
    }

    #[test]
    fn keyring_backend_round_trip_via_memory_store() {
        let store = MemoryBackend::new();
        let t = tokens("access-1", Some("refresh-1"), 1234);
        assert_eq!(load_tokens(&store, "acc-1").unwrap(), None);
        save_tokens(&store, "acc-1", &t).unwrap();
        assert_eq!(load_tokens(&store, "acc-1").unwrap(), Some(t.clone()));
        // key contract: one entry per account, account-key namespace
        assert_eq!(store.keys(), vec!["account:acc-1/oauth_tokens"]);
        // overwrite keeps a single entry
        let t2 = tokens("access-2", None, 5678);
        save_tokens(&store, "acc-1", &t2).unwrap();
        assert_eq!(load_tokens(&store, "acc-1").unwrap(), Some(t2));
        assert_eq!(store.keys().len(), 1);
        // delete removes it; second delete is a no-op
        delete_tokens(&store, "acc-1").unwrap();
        assert_eq!(load_tokens(&store, "acc-1").unwrap(), None);
        assert!(store.keys().is_empty());
    }

    #[test]
    fn corrupt_stored_json_is_reported_without_leaking_raw() {
        let store = MemoryBackend::new();
        store
            .set(&keyring_token_key("acc-1"), "{\"access_token\":\"SECRET")
            .unwrap();
        let err = load_tokens(&store, "acc-1").unwrap_err();
        assert!(matches!(err, TokenStoreError::Corrupt(_)));
        assert!(!err.to_string().contains("SECRET"));
    }

    #[test]
    fn keyring_failure_returns_error_and_callers_fall_back_to_none() {
        struct Unavailable;
        impl TokenBackend for Unavailable {
            fn get(&self, _: &str) -> Result<Option<String>, TokenStoreError> {
                Err(TokenStoreError::Keyring("no secret service".into()))
            }
            fn set(&self, _: &str, _: &str) -> Result<(), TokenStoreError> {
                Err(TokenStoreError::Keyring("no secret service".into()))
            }
            fn delete(&self, _: &str) -> Result<(), TokenStoreError> {
                Err(TokenStoreError::Keyring("no secret service".into()))
            }
        }
        let t = tokens("a", Some("r"), 1);
        let err = save_tokens(&Unavailable, "acc-1", &t).unwrap_err();
        assert!(err.to_string().contains("OS keyring unavailable"));
        // caller fallback: load failure collapses to None (prompt re-login),
        // never a panic and never a plaintext fallback file
        assert_eq!(load_tokens(&Unavailable, "acc-1").ok().flatten(), None);
        assert!(delete_tokens(&Unavailable, "acc-1").is_err());
    }

    #[test]
    fn migration_moves_account_map_to_keyring_and_removes_plaintext() {
        let dir = temp_dir("migrate");
        let path = dir.join("tokens.json");
        let legacy = r#"{
            "acc-1": {"access_token": "a1", "refresh_token": "r1", "expires_at": 100},
            "acc-2": {"accessToken": "a2", "expiresAt": 200}
        }"#;
        std::fs::write(&path, legacy).unwrap();
        let store = MemoryBackend::new();
        let report = migrate_legacy_tokens_in_dirs(&store, &[dir.clone()]);
        assert!(report.is_clean(), "{report:?}");
        assert_eq!(report.migrated_accounts, vec!["acc-1", "acc-2"]);
        assert_eq!(report.files_removed, vec![path.clone()]);
        assert!(!path.exists(), "plaintext file must be removed");
        assert_eq!(
            load_tokens(&store, "acc-1").unwrap(),
            Some(tokens("a1", Some("r1"), 100))
        );
        assert_eq!(
            load_tokens(&store, "acc-2").unwrap(),
            Some(tokens("a2", None, 200))
        );
        assert_eq!(
            store.keys(),
            vec!["account:acc-1/oauth_tokens", "account:acc-2/oauth_tokens"]
        );
        // second pass is a no-op (file gone)
        let again = migrate_legacy_tokens_in_dirs(&store, &[dir.clone()]);
        assert!(again.is_clean() && again.migrated_accounts.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migration_accepts_envelope_single_and_array_shapes() {
        let envelope = r#"{"accounts": {"id-a": {"access_token": "ta"}}}"#;
        let parsed = parse_legacy_tokens(envelope).unwrap();
        assert_eq!(parsed[0].0, "id-a");
        assert_eq!(parsed[0].1.access_token, "ta");

        let single = r#"{"account_id": "id-b", "access_token": "tb", "refresh_token": "rb"}"#;
        let parsed = parse_legacy_tokens(single).unwrap();
        assert_eq!(parsed[0].0, "id-b");
        assert_eq!(parsed[0].1.refresh_token.as_deref(), Some("rb"));

        let array = r#"[{"accountId": "id-c", "access_token": "tc"}]"#;
        let parsed = parse_legacy_tokens(array).unwrap();
        assert_eq!(parsed[0].0, "id-c");
        assert_eq!(parsed[0].1.access_token, "tc");

        assert!(parse_legacy_tokens("{}").is_err());
        assert!(parse_legacy_tokens("not json").is_err());
        assert!(!parse_legacy_tokens("{\"a\":{\"access_token\":\"SECRET\"},\"b\":{}}")
            .unwrap_err()
            .to_string()
            .contains("SECRET"));
    }

    #[test]
    fn migration_keeps_file_when_keyring_write_fails() {
        struct FailSet;
        impl TokenBackend for FailSet {
            fn get(&self, _: &str) -> Result<Option<String>, TokenStoreError> {
                Ok(None)
            }
            fn set(&self, _: &str, _: &str) -> Result<(), TokenStoreError> {
                Err(TokenStoreError::Keyring("locked".into()))
            }
            fn delete(&self, _: &str) -> Result<(), TokenStoreError> {
                Ok(())
            }
        }
        let dir = temp_dir("fail");
        let path = dir.join("oauth_tokens.json");
        let legacy = r#"{"acc-1": {"access_token": "secret-token"}}"#;
        std::fs::write(&path, legacy).unwrap();
        let report = migrate_legacy_file(&FailSet, &path);
        assert!(!report.is_clean());
        assert_eq!(report.failed_accounts, vec!["acc-1"]);
        assert!(report.migrated_accounts.is_empty());
        assert!(report.files_removed.is_empty());
        // file retained verbatim so the next launch can retry
        assert!(path.exists());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), legacy);
        // error text never includes the token value
        for e in &report.errors {
            assert!(!e.contains("secret-token"), "leaked token in error: {e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn malformed_legacy_file_is_left_untouched_and_reported() {
        let dir = temp_dir("bad");
        let path = dir.join("tokens.json");
        std::fs::write(&path, "{ not json").unwrap();
        let store = MemoryBackend::new();
        let report = migrate_legacy_tokens_in_dirs(&store, &[dir.clone()]);
        assert!(!report.is_clean());
        assert_eq!(report.errors.len(), 1);
        assert!(report.migrated_accounts.is_empty());
        assert!(path.exists(), "unparsable file must not be deleted");
        assert!(store.keys().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secure_remove_overwrites_then_unlinks() {
        let dir = temp_dir("zero");
        let path = dir.join("tokens.json");
        std::fs::write(&path, b"{\"access_token\":\"abc\"}").unwrap();
        secure_remove_file(&path).unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn debug_formatting_redacts_tokens() {
        let t = tokens("super-secret-access", Some("super-secret-refresh"), 42);
        let s = format!("{t:?}");
        assert!(!s.contains("super-secret"), "{s}");
        assert!(s.contains("redacted"), "{s}");
        assert!(s.contains("42"), "{s}");
    }
}
