//! Windows-only toast display layer (Theme A1, gcalendar 0.2).
//!
//! The pure models (`ToastSpec`, toast XML, `gcal://` URL build/parse) live
//! in `gcalendar_native::toast`; this module renders them:
//!
//! * builds the XML with [`build_toast_xml`] — the action buttons already
//!   carry their `gcal://` `arguments`,
//! * loads the XML into a WinRT `XmlDocument`,
//! * creates the toast with the Win11 factory
//!   `ToastNotification::CreateToastNotification(content)` (the pre-`new()`
//!   setter style is gone in the Win11 projection — content comes in as the
//!   document),
//! * shows it through a Win32 `ToastNotifier` from the default-user manager
//!   (no UWP package / app id required).
//!
//! # How a button click routes back to the shell
//!
//! Every toast `<action>` is emitted with `activation="protocol"` and a
//! `gcal://` URL in `arguments` (done by `build_toast_xml`). When the user
//! clicks a button, Windows activates the `gcal` protocol handler — our own
//! exe, registered under `HKEY_CLASSES_ROOT\gcal` (see
//! [`crate::deep_link::register_protocol`]) — passing the URL as the first
//! launch argument:
//!
//! * **first instance** (app not running): `main` scans the launch args in
//!   its `.setup` and hands the URL to [`crate::deep_link::route`],
//! * **second instance** (app running): `tauri-plugin-single-instance`
//!   forwards the argument to its callback, which routes it the same way.
//!
//! Routing is pinned in `crate::deep_link`: `join`/`location`/`event` →
//! focus the main window + emit the `"gcal-deep-link"` window event for the
//! frontend mirror; `snooze` → persist `snooze:<event_id>` in the settings
//! table (0.2 consumer hook).
//!
//! On non-Windows targets the whole module is a no-op: [`show_toast`]
//! returns `Ok(())` so the command layer and its tests stay
//! cross-platform.

use gcalendar_core::providers::MeetingProvider;
use gcalendar_native::toast::{build_toast_xml, ToastAction, ToastSpec};

/// Display a toast for `spec`.
///
/// `tag` is the caller's locale tag (en/ru/uk/de): the button labels come
/// from the `join.toast.*` i18n matrix (B4), localized via the tag.
///
/// Best-effort contract: the caller logs the error and continues - the
/// reminder plan (returned by `native_show_toast`) is the command's
/// contract, the toast is a courtesy surface.
///
/// * **Windows**: WinRT `Windows.UI.Notifications` via the `windows` crate.
/// * **Non-Windows**: clean no-op `Ok(())` - the frontend mirror owns the
///   display there (0.2).
pub fn show_toast(spec: &ToastSpec, tag: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        show_toast_win(spec, tag)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (spec, tag); // the plan still crosses IPC; display is the mirror's job
        Ok(())
    }
}

/// Neutral (non-i18n) toast texts: the title is the event summary, the body
/// the local-time range. The frontend mirror owns full i18n templating
/// (0.2); the native path must not reach into the i18n catalog.
fn toast_texts(spec: &ToastSpec) -> (String, String) {
    let title = spec.event_summary.clone();
    let start = spec.event_start.with_timezone(&chrono::Local);
    let end = spec.event_end.with_timezone(&chrono::Local);
    let same_day = start.date_naive() == end.date_naive();
    let body = if same_day {
        format!("{} - {}", start.format("%H:%M"), end.format("%H:%M"))
    } else {
        format!("{} - {}", start.format("%b %d %H:%M"), end.format("%b %d %H:%M"))
    };
    (title, body)
}

/// Button labels. A secondary **Snooze** button is only offered when the
/// primary action is `Join`/`GoToEvent` — the exact rule `build_toast_xml`
/// applies when it honours `snooze_label` (a `GoToLocation` primary never
/// gets a snooze twin).
fn action_labels(spec: &ToastSpec) -> (&'static str, Option<&'static str>) {
    match &spec.action {
        ToastAction::Join(_) => ("Join", Some("Snooze")),
        ToastAction::GoToLocation => ("Go to location", None),
        ToastAction::GoToEvent => ("Open event", Some("Snooze")),
        ToastAction::Snooze(_) => ("Snooze", None),
        ToastAction::None => ("OK", None),
    }
}

/// The Windows path: XML → `XmlDocument` → toast → `ToastNotifier::Show`.
///
/// Runs on the main thread (Tauri commands are synchronous) — the blocking
/// WinRT statics (`GetDefault`) are implemented by the `windows` crate via
/// a background join, so no message pump is required.
#[cfg(target_os = "windows")]
fn show_toast_win(spec: &ToastSpec, tag: &str) -> Result<(), String> {
    use windows::{
        Data::Xml::Dom::XmlDocument,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
    };
    use windows::core::HSTRING;

    let (title, body) = toast_texts(spec);
    let (_, snooze_label) = action_labels(spec);
    // `MeetingProvider::Other`: the spec carries no conference URI (the
    // platform classifier is a 0.2 follow-on), so the button labels are the
    // neutral "Join meeting" / "Open event" set, localized via `tag`.
    let xml = build_toast_xml(spec, &title, &body, &MeetingProvider::Other, tag, snooze_label);

    let doc = XmlDocument::new().map_err(|e| format!("XmlDocument: {e:?}"))?;
    doc.LoadXml(&HSTRING::from(xml.as_str()))
        .map_err(|e| format!("toast XML rejected: {e:?}"))?;
    // Win11 factory: build the toast straight from the document — the
    // `gcal://` button arguments ride along in the DOM.
    let toast = ToastNotification::CreateToastNotification(&doc)
        .map_err(|e| format!("CreateToastNotification: {e:?}"))?;
    // Default-user manager + Win32 notifier (no app id): the classic Win32
    // toast path, no UWP package needed.
    let manager =
        ToastNotificationManager::GetDefault().map_err(|e| format!("GetDefault: {e:?}"))?;
    let notifier =
        manager.CreateToastNotifier().map_err(|e| format!("CreateToastNotifier: {e:?}"))?;
    notifier
        .Show(&toast)
        .map_err(|e| format!("Show: {e:?}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use gcalendar_native::toast::{parse_protocol_url, ReminderState, ToastPlatform};

    fn dt(h: u32, mi: u32) -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    fn spec(action: ToastAction) -> ToastSpec {
        ToastSpec {
            event_summary: "Team sync".into(),
            event_start: dt(10, 0),
            event_end: dt(11, 0),
            state: ReminderState::Lead,
            action,
            event_id: "e1".into(),
        }
    }

    /// Required gate: the cross-platform no-op. Off-Windows the function
    /// must be a clean `Ok(())`; on Windows it exercises the real WinRT
    /// path (best-effort — a headless CI without a desktop session may
    /// error, the function must never panic).
    #[test]
    fn show_toast_noop_path() {
        let s = spec(ToastAction::Join(ToastPlatform::Zoom));
        let r = show_toast(&s, "en");
        #[cfg(not(target_os = "windows"))]
        assert!(r.is_ok(), "non-Windows must be a clean no-op: {r:?}");
        #[cfg(target_os = "windows")]
        let _ = r; // best-effort; never panics
    }

    #[test]
    fn toast_texts_same_day_uses_time_only() {
        let (title, body) = toast_texts(&spec(ToastAction::GoToEvent));
        assert_eq!(title, "Team sync");
        // same-day range → "HH:MM - HH:MM" (zone-local, so no exact value)
        let parts: Vec<&str> = body.split(" - ").collect();
        assert_eq!(parts.len(), 2, "body should be a time range: {body}");
        assert!(parts[0].contains(':') && parts[1].contains(':'), "{body}");
        // a same-day body carries no date part (no month name / day)
        assert!(!parts[0].contains(' ') && !parts[1].contains(' '), "{body}");
    }

    #[test]
    fn action_labels_follow_the_snooze_rule() {
        assert_eq!(
            action_labels(&spec(ToastAction::Join(ToastPlatform::Meet))),
            ("Join", Some("Snooze"))
        );
        assert_eq!(
            action_labels(&spec(ToastAction::GoToEvent)),
            ("Open event", Some("Snooze"))
        );
        assert_eq!(
            action_labels(&spec(ToastAction::GoToLocation)),
            ("Go to location", None)
        );
        assert_eq!(action_labels(&spec(ToastAction::Snooze(5))), ("Snooze", None));
        assert_eq!(action_labels(&spec(ToastAction::None)), ("OK", None));
    }

    /// The XML the Windows path feeds to WinRT carries the `gcal://`
    /// button arguments, and those arguments round-trip through the pure
    /// parser (the protocol contract that click routing depends on).
    #[test]
    fn windows_path_xml_carries_the_gcal_urls() {
        let s = spec(ToastAction::GoToEvent);
        let xml = build_toast_xml(&s, "T", "B", &MeetingProvider::Other, "en", Some("Snooze"));
        for url in ["gcal://event?event=e1", "gcal://snooze?event=e1&mins=1"] {
            assert!(parse_protocol_url(url).is_ok(), "{url}");
            assert!(xml.contains(url), "missing {url} in:\n{xml}");
        }
        assert!(xml.contains(r#"activation="protocol""#));
    }
}
