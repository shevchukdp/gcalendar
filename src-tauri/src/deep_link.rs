//! `gcal://` deep-link handling (Theme A1, gcalendar 0.2).
//!
//! Three entry points funnel into the same [`route`] decision:
//!
//! 1. **first instance** — Windows launches the exe with a `gcal://` URL
//!    (protocol activation, i.e. a toast button click with the app not
//!    running): `main` scans the launch args in its `.setup`,
//! 2. **second instance** — `tauri-plugin-single-instance` forwards the
//!    launch argument to its callback (a toast click while the app runs),
//! 3. the protocol handler itself is our own exe ([`register_protocol`]),
//!    so a toast click is always case (1) or (2) — there is no third path.
//!
//! # Routing (pinned)
//!
//! * `event` (toast action **open**) → D15 notification focus: show the
//!   keep-alive tray popover (`pill-popover`) and emit `popover-shown` +
//!   `popover-focus{event_id, instance_start}` (the occurrence start rides
//!   along as `&start=<rfc3339>` in the URL when the toast carried it).
//!   The popover hero spotlights the event with the "From Notification"
//!   badge and Snooze action.
//! * `join` / `location` → focus the main window
//!   (`get_window("main").set_focus()`) and emit the `"gcal-deep-link"`
//!   window event with a JSON payload (`action` + `event_id`, plus the
//!   action-specific extras) so the frontend mirror can navigate. Deep
//!   navigation in the eframe shell (opening the event page when it is not
//!   open yet) is a **0.2 follow-on**: the mirror logs and keeps the
//!   window open.
//! * `snooze` → persist `snooze:<event_id>` in the settings table with an
//!   RFC3339 timestamp (`now + minutes`) — a **0.2 consumer hook**: the
//!   reminder scheduler, which owns the per-occurrence dedupe key,
//!   re-keys these settings rows onto `Db::set_snooze(dedupe_key, until)`
//!   (see [`persist_snooze`]).
//!
//! # Protocol registration
//!
//! Tauri v2's `app.fileAssociations` covers file extensions / MIME types —
//! the `FileAssociation` struct in `tauri-utils 2.11` has
//! `ext`/`content_types`/`mime_type`/`role`/`rank`/`exported_type` but no
//! `protocol` field (checked against the registry source) — so the scheme
//! is registered via the Windows registry: `HKEY_CLASSES_ROOT\gcal` with a
//! `URL Protocol` marker, and `shell\open\command` → `"<exe>" "%1"`.
//! Non-admin users: HKCR writes are transparently redirected to
//! `HKCU\Software\Classes`. A missing/failed registry is a **no-op**
//! (logged; startup continues — the toast buttons simply won't activate
//! until the handler exists).

use std::path::Path;

use gcalendar_db::Db;
use gcalendar_native::toast::{parse_protocol_url, ProtocolCmd, ToastPlatform};
use serde_json::{Value, json};
use tauri::{Emitter, Manager, Runtime};

use crate::commands::AppState;

/// Recognise a `gcal://` launch argument, stripping the quote wrapping
/// Windows sometimes adds around the argument. Only the scheme is matched
/// case-insensitively; the rest is passed through unchanged.
pub fn gcal_url_arg(arg: &str) -> Option<String> {
    let t = arg.trim().trim_matches('"');
    let scheme = t.split("://").next()?;
    scheme.eq_ignore_ascii_case("gcal").then(|| t.to_string())
}

/// Lower-case the scheme of a `gcal://` URL (Windows may launch the
/// handler with any case); everything after `://` is preserved.
pub fn normalize_url(url: &str) -> String {
    let t = url.trim();
    match t.split_once("://") {
        Some((scheme, rest)) => format!("{}://{rest}", scheme.to_ascii_lowercase()),
        None => t.to_string(),
    }
}

/// The `event=<id>` query parameter of a `gcal://` URL. The pure parser in
/// `gcalendar_native::toast` keeps the command shape but not the id — the
/// deep-link payload needs it, so it is extracted here from the raw URL.
pub fn event_id_from_url(url: &str) -> Option<String> {
    let url = normalize_url(url);
    let rest = url.strip_prefix("gcal://")?;
    let query = rest.split_once('?')?.1;
    query
        .split('&')
        .find_map(|part| {
            part.strip_prefix("event=")
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        })
}

/// The `start=<rfc3339>` query parameter of a `gcal://event` URL (D15: the
/// occurrence start of the focused event, appended by the toast builder so
/// the popover can fetch an out-of-window event around it).
pub fn instance_start_from_url(url: &str) -> Option<String> {
    let url = normalize_url(url);
    let rest = url.strip_prefix("gcal://")?;
    let query = rest.split_once('?')?.1;
    query
        .split('&')
        .find_map(|part| {
            part.strip_prefix("start=")
                .filter(|v| !v.is_empty())
                .map(str::to_string)
        })
}

/// JSON payload emitted on the `"gcal-deep-link"` window event: the action
/// the user clicked, the event id from the URL (the pure parser drops it),
/// plus the action-specific extras (join platform / snooze minutes).
pub fn deep_link_payload(cmd: &ProtocolCmd, url: &str) -> Value {
    let event_id = event_id_from_url(url).unwrap_or_default();
    match cmd {
        ProtocolCmd::Join { platform } => json!({
            "action": "join",
            "platform": platform_label(platform),
            "event_id": event_id,
        }),
        ProtocolCmd::Location => json!({ "action": "location", "event_id": event_id }),
        ProtocolCmd::Event => json!({ "action": "event", "event_id": event_id }),
        ProtocolCmd::Snooze { minutes } => json!({
            "action": "snooze",
            "minutes": minutes,
            "event_id": event_id,
        }),
    }
}

/// Canonical platform labels (same closed set `build_protocol_url` emits).
pub fn platform_label(p: &ToastPlatform) -> String {
    match p {
        ToastPlatform::Meet => "meet".into(),
        ToastPlatform::Teams => "teams".into(),
        ToastPlatform::Zoom => "zoom".into(),
        ToastPlatform::Webex => "webex".into(),
        ToastPlatform::Slack => "slack".into(),
        ToastPlatform::Other(s) => s.clone(),
    }
}

/// The pure routing decision — testable without a Tauri runtime.
#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    /// Focus the main window and emit `"gcal-deep-link"` with this payload.
    FocusAndEmit(Value),
    /// D15: show the popover focused on this event occurrence.
    OpenPopover {
        event_id: String,
        instance_start: Option<String>,
    },
    /// Persist a snooze for the event (settings row, see [`persist_snooze`]).
    Snooze { event_id: String, minutes: u32 },
}

/// Map a parsed command onto its routing decision.
///
/// `event` (toast action open) targets the popover with notification focus;
/// `snooze` never navigates — it re-arms the reminder. Event ids and the
/// occurrence start (`start=`) come from the URL (the parser keeps only the
/// command shape).
pub fn route_decision(cmd: &ProtocolCmd, url: &str) -> Route {
    match cmd {
        ProtocolCmd::Event => Route::OpenPopover {
            event_id: event_id_from_url(url).unwrap_or_default(),
            instance_start: instance_start_from_url(url),
        },
        ProtocolCmd::Snooze { minutes } => Route::Snooze {
            event_id: event_id_from_url(url).unwrap_or_default(),
            minutes: *minutes,
        },
        _ => Route::FocusAndEmit(deep_link_payload(cmd, url)),
    }
}

/// Persist a snooze in the settings table: `snooze:<event_id>` = RFC3339
/// timestamp of `now + minutes`.
///
/// **0.2 consumer hook.** `Db::set_snooze` (the `snoozed_reminders` table)
/// is keyed by the reminder dedupe key
/// (`{account}|{calendar}|{event}|{instance}|{reminder-index}`) which the
/// deep link does not carry — only `event_id` + `mins` — so the row lands
/// in the settings table and the 0.2 reminder scheduler re-keys it onto
/// the fired-reminder dedupe key.
pub fn persist_snooze(db: &Db, event_id: &str, minutes: u32) -> Result<(), String> {
    let until = chrono::Utc::now() + chrono::Duration::minutes(i64::from(minutes));
    db.set_setting(&format!("snooze:{event_id}"), &until.to_rfc3339())
        .map_err(|e| format!("snooze:{event_id}: {e}"))
}

/// Parse a `gcal://` URL and route it on the live app (see the module
/// docs). Never propagates: a failure is logged, the shell keeps running
/// (a deep link must not take it down).
pub fn route<R: Runtime>(app: &tauri::AppHandle<R>, url: &str) {
    let url = normalize_url(url);
    let cmd = match parse_protocol_url(&url) {
        Ok(cmd) => cmd,
        // Unknown scheme / host / bad minutes: keep the window alive (a
        // deep-nav fallback for unknown hosts is a 0.2 follow-on).
        Err(e) => {
            eprintln!("gcalendar: unhandled gcal:// url: {url} ({e:?})");
            return;
        }
    };
    match route_decision(&cmd, &url) {
        Route::FocusAndEmit(payload) => {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.show();
                let _ = w.set_focus();
            }
            // 0.2 follow-on: deep navigation in the eframe shell — when the
            // event is not open yet, the frontend mirror (listening for
            // "gcal-deep-link") logs and keeps the window open.
            let _ = app.emit("gcal-deep-link", &payload);
            eprintln!(
                "gcalendar: deep link {url} → main window (payload {payload})"
            );
        }
        Route::OpenPopover {
            event_id,
            instance_start,
        } => {
            if event_id.is_empty() {
                eprintln!(
                    "gcalendar: gcal://event without event=<id> ({url}); opening unfocused popover"
                );
            }
            match crate::commands::open_popover_with_focus(app, event_id, instance_start) {
                Ok(()) => eprintln!("gcalendar: deep link {url} → popover focus"),
                Err(e) => eprintln!("gcalendar: popover focus failed for {url}: {e}"),
            }
        }
        Route::Snooze { event_id, minutes } => {
            if event_id.is_empty() {
                eprintln!(
                    "gcalendar: gcal://snooze without event=<id> ({url}); not persisted"
                );
                return;
            }
            let st = app.state::<std::sync::Mutex<AppState>>();
            match st.lock() {
                Ok(g) => {
                    if let Err(e) = persist_snooze(&g.db, &event_id, minutes) {
                        eprintln!("gcalendar: snooze persist failed: {e}");
                    }
                }
                Err(_) => eprintln!("gcalendar: state lock poisoned; snooze not persisted"),
            }
            eprintln!(
                "gcalendar: snoozed {event_id} by {minutes}m (settings snooze:{event_id}; 0.2 consumer hook)"
            );
        }
    }
}

// ── Protocol registration (registry shape + Windows IO) ─────────────────────

/// One `(key path, value name, value)` triple of the `gcal` handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// `HKEY_CLASSES_ROOT\...` (writes are redirected to
    /// `HKCU\Software\Classes` for non-admin users).
    pub key_path: &'static str,
    pub value_name: &'static str,
    pub value: String,
}

/// The registry shape of the `gcal://` handler (pure — testable without
/// IO). The command value quotes the exe (paths may contain spaces) and
/// passes the URL through as `"%1"`.
pub fn protocol_registry_entries(exe: &str) -> Vec<RegistryEntry> {
    let exe = exe.trim().trim_matches('"');
    vec![
        RegistryEntry {
            key_path: r"HKEY_CLASSES_ROOT\gcal",
            value_name: "(Default)",
            value: "URL:gcalendar protocol".into(),
        },
        RegistryEntry {
            key_path: r"HKEY_CLASSES_ROOT\gcal",
            value_name: "URL Protocol",
            // Marker value: present, empty.
            value: String::new(),
        },
        RegistryEntry {
            key_path: r"HKEY_CLASSES_ROOT\gcal\shell\open\command",
            value_name: "(Default)",
            value: format!("\"{exe}\" \"%1\""),
        },
    ]
}

/// Write one entry (Windows only; on other targets [`register_protocol`]
/// is a no-op, so this function is never referenced).
#[cfg(target_os = "windows")]
pub fn write_registry_entry(entry: &RegistryEntry) -> Result<(), String> {
    use windows::{
        Win32::System::Registry::{
            HKEY, HKEY_CLASSES_ROOT, KEY_WRITE, REG_SZ, RegCloseKey, RegOpenKeyExW, RegSetValueExW,
        },
    };
    use windows::core::HSTRING;

    let sub_key = entry
        .key_path
        .strip_prefix(r"HKEY_CLASSES_ROOT\")
        .unwrap_or(entry.key_path);
    let mut hkey = HKEY::default();
    // `HSTRING` is the PCWSTR carrier (`&str` has no `Param<PCWSTR>` impl in
    // windows 0.62).
    let sub_key_h = HSTRING::from(sub_key);
    let name_h = HSTRING::from(entry.value_name);
    let opened =
        unsafe { RegOpenKeyExW(HKEY_CLASSES_ROOT, &sub_key_h, None, KEY_WRITE, &mut hkey) };
    if opened.0 != 0 {
        return Err(format!("open {}: {opened:?}", entry.key_path));
    }
    // REG_SZ = NUL-terminated UTF-16; the byte slice must outlive the call.
    let wide: Vec<u16> = entry.value.encode_utf16().chain(std::iter::once(0u16)).collect();
    let bytes =
        unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
    let set = unsafe { RegSetValueExW(hkey, &name_h, None, REG_SZ, Some(bytes)) };
    let _ = unsafe { RegCloseKey(hkey) };
    if set.0 != 0 {
        return Err(format!(
            "set {}\\{}: {set:?}",
            entry.key_path, entry.value_name
        ));
    }
    Ok(())
}

/// Register the `gcal://` scheme (see the module docs).
///
/// Cross-platform contract: on Windows the entries are written via the
/// registry (any failure — missing registry, access denied — is returned
/// so the caller can log it and treat registration as a no-op); on other
/// targets it is a clean no-op (the bundle owns the association at install
/// time — 0.2).
pub fn register_protocol(exe_path: &Path) -> Result<(), String> {
    let exe = exe_path
        .to_str()
        .map(str::to_string)
        .ok_or_else(|| "exe path is not UTF-8".to_string())?;

    #[cfg(target_os = "windows")]
    {
        for entry in protocol_registry_entries(&exe) {
            write_registry_entry(&entry)?;
        }
        return Ok(());
    }

    #[cfg(not(target_os = "windows"))]
    {
        // No registry on Linux/macOS: the bundle-time association is the
        // 0.2 story. Keep the entry builder on the compile path so the
        // shape stays tested everywhere.
        let _ = protocol_registry_entries(&exe);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gcalendar_native::toast::{ProtocolError, ToastPlatform};

    fn parse_ok(url: &str) -> ProtocolCmd {
        parse_protocol_url(url).unwrap()
    }

    /// Required gate: the parse + routing table (join / open / snooze /
    /// unknown-url).
    #[test]
    fn routing_table_join_event_snooze_unknown() {
        // join → navigate + emit the payload (platform + event id)
        let url = "gcal://join?platform=zoom&event=e1";
        let r = route_decision(&parse_ok(url), url);
        assert_eq!(
            r,
            Route::FocusAndEmit(json!({
                "action": "join", "platform": "zoom", "event_id": "e1"
            }))
        );

        // location (open) → navigate + emit
        let url = "gcal://location?event=e9";
        assert_eq!(
            route_decision(&parse_ok(url), url),
            Route::FocusAndEmit(json!({ "action": "location", "event_id": "e9" }))
        );

        // event (toast open) → D15 notification focus on the popover, with
        // the occurrence start when the URL carries one
        let url = "gcal://event?event=e7";
        assert_eq!(
            route_decision(&parse_ok(url), url),
            Route::OpenPopover {
                event_id: "e7".into(),
                instance_start: None,
            }
        );
        let timed = "gcal://event?event=e7&start=2026-12-15T10:00:00Z";
        assert_eq!(
            route_decision(&parse_ok(timed), timed),
            Route::OpenPopover {
                event_id: "e7".into(),
                instance_start: Some("2026-12-15T10:00:00Z".into()),
            }
        );

        // snooze → settings row, never a navigation
        let url = "gcal://snooze?event=e3&mins=5";
        assert_eq!(
            route_decision(&parse_ok(url), url),
            Route::Snooze {
                event_id: "e3".into(),
                minutes: 5
            }
        );

        // unknown-url: the parser rejects unknown hosts/schemes — the
        // route funnel just logs and keeps the window alive.
        assert_eq!(
            parse_protocol_url("gcal://nope?event=e1").unwrap_err(),
            ProtocolError::UnknownHost("nope".into())
        );
        assert_eq!(
            parse_protocol_url("http://example.com").unwrap_err(),
            ProtocolError::UnknownScheme
        );
    }

    #[test]
    fn gcal_url_arg_strips_quotes_and_checks_the_scheme() {
        assert_eq!(
            gcal_url_arg("gcal://join?platform=meet&event=e1").as_deref(),
            Some("gcal://join?platform=meet&event=e1")
        );
        // Windows may wrap the argument in quotes
        assert_eq!(
            gcal_url_arg(r#""gcal://event?event=e1""#).as_deref(),
            Some("gcal://event?event=e1")
        );
        // the scheme match is case-insensitive, the rest is untouched
        assert_eq!(
            gcal_url_arg("Gcal://event?event=e1").as_deref(),
            Some("Gcal://event?event=e1")
        );
        assert_eq!(gcal_url_arg("--verbose"), None);
        assert_eq!(gcal_url_arg("http://x"), None);
    }

    #[test]
    fn normalize_url_lowercases_the_scheme_only() {
        assert_eq!(normalize_url("Gcal://event?event=e1"), "gcal://event?event=e1");
        // the host part stays as-is (the parser is strict about hosts)
        assert_eq!(
            normalize_url("gcal://Snooze?event=e1&mins=5"),
            "gcal://Snooze?event=e1&mins=5"
        );
    }

    #[test]
    fn instance_start_is_extracted_from_the_event_url() {
        assert_eq!(
            instance_start_from_url("gcal://event?event=e7&start=2026-12-15T10:00:00Z").as_deref(),
            Some("2026-12-15T10:00:00Z")
        );
        // first param, no trailing params
        assert_eq!(
            instance_start_from_url("gcal://event?start=2026-12-15T10:00:00Z&event=e7").as_deref(),
            Some("2026-12-15T10:00:00Z")
        );
        assert_eq!(instance_start_from_url("gcal://event?event=e7").as_deref(), None);
        assert_eq!(instance_start_from_url("gcal://event?event=e7&start=").as_deref(), None);
        // scheme is normalised before parsing
        assert_eq!(
            instance_start_from_url("Gcal://event?event=e7&start=2026-12-15T10:00:00Z").as_deref(),
            Some("2026-12-15T10:00:00Z")
        );
    }

    #[test]
    fn event_id_is_extracted_from_the_query() {
        assert_eq!(
            event_id_from_url("gcal://snooze?event=e3&mins=5").as_deref(),
            Some("e3")
        );
        assert_eq!(
            event_id_from_url("gcal://event?event=e7").as_deref(),
            Some("e7")
        );
        // the `None` action's bare form still carries the id
        assert_eq!(event_id_from_url("gcal://?event=e0").as_deref(), Some("e0"));
        assert_eq!(event_id_from_url("gcal://snooze?mins=5"), None);
    }

    /// Required gate: the config/registry no-op path (cross-platform).
    /// Non-Windows: clean no-op `Ok(())`, nothing touched. Windows:
    /// best-effort — a missing registry (CI) is the documented no-op; the
    /// side effects are never asserted.
    #[test]
    fn register_protocol_noop_path() {
        let r = register_protocol(Path::new(r"C:\g\gcalendar.exe"));
        #[cfg(not(target_os = "windows"))]
        assert!(r.is_ok(), "non-Windows registration must be a clean no-op");
        #[cfg(target_os = "windows")]
        let _ = r; // best-effort; logged, never fatal
    }

    #[test]
    fn protocol_registry_entries_shape() {
        let entries = protocol_registry_entries(r"C:\Program Files\G\gcalendar.exe");
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].key_path, r"HKEY_CLASSES_ROOT\gcal");
        assert_eq!(entries[0].value_name, "(Default)");
        assert_eq!(entries[0].value, "URL:gcalendar protocol");
        assert_eq!(entries[1].key_path, r"HKEY_CLASSES_ROOT\gcal");
        assert_eq!(entries[1].value_name, "URL Protocol");
        assert_eq!(entries[1].value, "");
        assert_eq!(
            entries[2].key_path,
            r"HKEY_CLASSES_ROOT\gcal\shell\open\command"
        );
        // quoted exe (the path may contain spaces) + "%1" pass-through
        assert_eq!(
            entries[2].value,
            r#""C:\Program Files\G\gcalendar.exe" "%1""#
        );
    }

    /// Snooze persistence: settings row `snooze:<event_id>` at now+mins.
    #[test]
    fn persist_snooze_writes_the_settings_row() {
        let db = Db::open_in_memory().unwrap();
        persist_snooze(&db, "e1", 5).unwrap();
        let row = db.setting("snooze:e1").unwrap().unwrap();
        let until = chrono::DateTime::parse_from_rfc3339(&row).unwrap();
        let drift_secs = until.timestamp() - chrono::Utc::now().timestamp();
        assert!(
            (5i64 * 60).abs_diff(drift_secs) <= 2,
            "snooze row must land at now+5m, got {row}"
        );
        // a second snooze of the same event replaces the row (INSERT OR
        // REPLACE semantics of the settings table)
        persist_snooze(&db, "e1", 30).unwrap();
        let row2 = db.setting("snooze:e1").unwrap().unwrap();
        let until2 = chrono::DateTime::parse_from_rfc3339(&row2).unwrap();
        assert!(until2.timestamp() > until.timestamp(), "later snooze must push the row forward");
    }

    /// The payload extras are stable labels (the mirror keys on `action`).
    #[test]
    fn deep_link_payload_platform_labels() {
        let p = deep_link_payload(
            &ProtocolCmd::Join {
                platform: ToastPlatform::Other("jitsi".into()),
            },
            "gcal://join?platform=jitsi&event=e4",
        );
        assert_eq!(p["platform"], "jitsi");
        assert_eq!(p["event_id"], "e4");
        assert_eq!(deep_link_payload(&ProtocolCmd::Event, "gcal://event?event=e5")["action"], "event");
    }
}
