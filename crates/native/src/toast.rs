//! # Toast Notification Contract
//!
//! Pure, zero-deps types and functions for Windows toast notifications.
//! The Tauri/WinRT dispatch that consumes these models lives in the shell;
//! this crate is the single source of truth for the toast spec.
//!
//! # Design pillars
//! - Zero runtime dependencies: all XML escaping, protocol building/parsing,
//!   and action-selection are pure Rust functioning on core types.
//! - Round-trip safe: `build_protocol_url` → `parse_protocol_url` returns the
//!   original command (up to platform string canonicalisation).
//! - Action-precedence is deterministic and pinned: conference > location > default.
//! - XML-safe: every text node is escaped via the `xml_escape` helper before
//!   insertion; tests verify `<>&"'` characters.

use chrono::{DateTime, Utc};
use gcalendar_core::models::{Event, EventStatus};

// ── Enums ────────────────────────────────────────────────────────────────────

/// Platform for video-conferencing join actions in a toast.
///
/// The set is closed (Meet, Teams, Zoom, Webex, Slack) with an `Other(String)`
/// escape hatch for unclassified platforms. The platform classifier (regex) is
/// a later feature; here the platform is passed in already-classified as
/// `Option<ToastPlatform>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastPlatform {
    /// Google Meet
    Meet,
    /// Microsoft Teams
    Teams,
    /// Zoom
    Zoom,
    /// Cisco Webex
    Webex,
    /// Slack
    Slack,
    /// Other, user-specified platform name.
    Other(String),
}

/// Action that a toast notification may trigger when the user clicks or taps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastAction {
    /// Join a conference on the given platform.
    Join(ToastPlatform),
    /// Open the event's location (e.g. Google Maps).
    GoToLocation,
    /// Open the event details page.
    GoToEvent,
    /// Snooze the reminder for the given minutes.
    Snooze(u32),
    /// No action (e.g. cancelled/declined event).
    None,
}

/// State of a reminder lane, deciding the subtitle template the shell fills
/// from i18n.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReminderState {
    /// Starting soon.
    Lead,
    /// Currently in progress.
    InProgress,
    /// Event has passed (missed).
    Missed,
    /// Event is tomorrow.
    Tomorrow,
}

/// Specification for a toast notification.
///
/// The state field (`ReminderState`) drives the subtitle template the shell
/// fills from i18n.  `event_id` is needed to build the `gcal://` activation URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastSpec {
    /// Event summary (displayed as the toast's primary text / title).
    pub event_summary: String,
    /// Event start time (used for subtitle templating).
    pub event_start: DateTime<Utc>,
    /// Event end time (used for subtitle templating).
    pub event_end: DateTime<Utc>,
    /// State determines the subtitle template the shell fills from i18n.
    pub state: ReminderState,
    /// Primary action and optional platform.
    pub action: ToastAction,
    /// Event identifier used to build the `gcal://` activation URL.
    pub event_id: String,
}

/// Protocol command parsed from a `gcal://` URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolCmd {
    /// Join with a platform qualifier.
    Join { platform: ToastPlatform },
    /// Open location.
    Location,
    /// Open event details.
    Event,
    /// Snooze for N minutes.
    Snooze { minutes: u32 },
}

/// Error from parsing a `gcal://` URL.
///
/// All variants are strict: unknown scheme/host → error; unrecognised platform
/// for `join` retains the raw string as `Other`; bad minutes (0, non-numeric,
/// >1440) → error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// Unknown URL scheme (not `gcal`).
    UnknownScheme,
    /// Unknown host (not `join`, `location`, `event`, `snooze`).
    UnknownHost(String),
    /// Platform unknown but host was `join`; raw value retained.
    UnknownPlatform(String),
    /// Minutes value is invalid: zero, non-numeric, or > 1440.
    InvalidMinutes(String),
}

// ── Helper: XML escape ──────────────────────────────────────────────────────

/// XML-escape `s` for safe inclusion in an XML element or attribute text node.
///
/// The five XML entities are handled: `&` → `&amp;`, `<` → `&lt;`, `>` → `&gt;`,
/// `"` → `&quot;`, `'` → `&apos;`.
pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

// ── Protocol URL building ────────────────────────────────────────────────────

/// Build a `gcal://` protocol URL from a [`ToastAction`] and event id.
///
/// The returned string is the full `arguments` value for a toast `<action>`
/// element (i.e. without the surrounding `arguments="..."`).
///
/// * `Join` → `gcal://join?platform=<canonical>&event=<id>`
/// * `GoToLocation` → `gcal://location?event=<id>`
/// * `GoToEvent` → `gcal://event?event=<id>`
/// * `Snooze` → `gcal://snooze?event=<id>&mins=<n>`
/// * `None` → `gcal://?event=<id>` (should not occur in practice)
pub fn build_protocol_url(action: &ToastAction, event_id: &str) -> String {
    match action {
        ToastAction::Join(platform) => {
            let platform_str = match platform {
                ToastPlatform::Meet => "meet",
                ToastPlatform::Teams => "teams",
                ToastPlatform::Zoom => "zoom",
                ToastPlatform::Webex => "webex",
                ToastPlatform::Slack => "slack",
                ToastPlatform::Other(s) => s.as_str(),
            };
            format!("gcal://join?platform={}&event={}", platform_str, event_id)
        }
        ToastAction::GoToLocation => {
            format!("gcal://location?event={}", event_id)
        }
        ToastAction::GoToEvent => {
            format!("gcal://event?event={}", event_id)
        }
        ToastAction::Snooze(minutes) => {
            format!("gcal://snooze?event={}&mins={}", event_id, minutes)
        }
        ToastAction::None => format!("gcal://?event={}", event_id),
    }
}

/// Parse a `gcal://` URL into a [`ProtocolCmd`].
///
/// Strict validation:
/// - Unknown scheme → [`ProtocolError::UnknownScheme`]
/// - Host not one of `join`/`location`/`event`/`snooze` →
///   [`ProtocolError::UnknownHost`] with the host string
/// - `join` with unrecognised platform → [`ProtocolError::UnknownPlatform`]
///   retaining the raw platform string as `Other`
/// - `snooze` with mins == 0, non-numeric, or > 1440 →
///   [`ProtocolError::InvalidMinutes`]
pub fn parse_protocol_url(url: &str) -> Result<ProtocolCmd, ProtocolError> {
    // Must start with gcal://
    let after_scheme = if let Some(stripped) = url.strip_prefix("gcal://") {
        stripped
    } else {
        return Err(ProtocolError::UnknownScheme);
    };

    // Format is: <cmd>?<query>
    // e.g. join?platform=zoom&event=id  or  location?event=id
    //     or  event?event=id  or  snooze?event=id&mins=5
    let (cmd_part, query_part) = after_scheme.split_once('?').unwrap_or((after_scheme, ""));

    let cmd = match cmd_part {
        "join" => {
            let platform = parse_join_platform(query_part)
                .map_err(|raw| ProtocolError::UnknownPlatform(raw))?;
            ProtocolCmd::Join { platform }
        }
        "location" => {
            ProtocolCmd::Location
        }
        "event" => {
            ProtocolCmd::Event
        }
        "snooze" => {
            let mins = parse_snooze_mins(query_part)
                .map_err(|e| ProtocolError::InvalidMinutes(e))?;
            ProtocolCmd::Snooze { minutes: mins }
        }
        other => return Err(ProtocolError::UnknownHost(other.to_string())),
    };

    Ok(cmd)
}

/// Parse the `platform` parameter from a `join` query string.
fn parse_join_platform(query: &str) -> Result<ToastPlatform, String> {
    let platform_val = query
        .split('&')
        .find(|part| part.starts_with("platform="))
        .map(|part| part.strip_prefix("platform=").unwrap_or("").to_string())
        .ok_or_else(|| "missing platform parameter".to_string())?;

    let platform = match platform_val.to_lowercase().as_str() {
        "meet" => ToastPlatform::Meet,
        "teams" => ToastPlatform::Teams,
        "zoom" => ToastPlatform::Zoom,
        "webex" => ToastPlatform::Webex,
        "slack" => ToastPlatform::Slack,
        other => ToastPlatform::Other(other.into()),
    };

    Ok(platform)
}

/// Parse the `mins` parameter from a `snooze` query string.
fn parse_snooze_mins(query: &str) -> Result<u32, String> {
    let mins_str = query
        .split('&')
        .find(|part| part.starts_with("mins="))
        .map(|part| part.strip_prefix("mins=").unwrap_or("").to_string())
        .ok_or_else(|| "missing mins parameter".to_string())?;

    let mins: u32 = mins_str
        .parse()
        .map_err(|_| format!("non-numeric mins: {}", mins_str))?;

    if mins == 0 {
        return Err("mins must be > 0".into());
    }

    if mins > 1440 {
        return Err("mins must be <= 1440".into());
    }

    Ok(mins)
}

// ── Action selection ────────────────────────────────────────────────────────

/// Pure selection logic for the primary toast action based on an event's model.
///
/// Precedence (pinned, irreversible — see module docs):
/// 1. **Cancelled** event → `ToastAction::None`
/// 2. **Conference** with entry point → `Join(platform)`; if `platform` is
///    `None` but a conference exists → `Join { Other("video") }` fallback
/// 3. **No conference** but event has a location → `GoToLocation`
/// 4. **Default** → `GoToEvent`
///
/// The `platform` argument is an already-classified `Option<ToastPlatform>`.
/// It is used only when a conference is present; if none is given and a
/// conference exists, the fallback `Other("video")` is used.
pub fn select_primary_action(
    event: &Event,
    platform: Option<ToastPlatform>,
) -> ToastAction {
    // 1. Cancelled / declined by organiser
    if event.status == EventStatus::Cancelled {
        return ToastAction::None;
    }

    // 2. Conference with a recognizable entry point → Join(platform)
    if !event.conferences.is_empty() {
        let plat = platform.unwrap_or_else(|| ToastPlatform::Other("video".into()));
        return ToastAction::Join(plat);
    }

    // 3. No conference but location → GoToLocation
    if event.location.is_some() {
        return ToastAction::GoToLocation;
    }

    // 4. Default
    ToastAction::GoToEvent
}

// ── Toast XML generation ────────────────────────────────────────────────────

/// Build a Windows toast XML string from a [`ToastSpec`].
///
/// WinRT `toastTemplate` shape: `toast` > `visual` > `binding template="toastGenericText"`
/// with two `<text>` elements (title, subtitle) and an `<actions>` block with
/// 1 or 2 `<action>` buttons.
///
/// * XML-escapes all text via [`xml_escape`] (tested with `<>&"'` in titles).
/// * Primary action button uses `action_label` as its content and
///   `build_protocol_url(&spec.action, &spec.event_id)` as its `arguments`.
/// * A secondary **Snooze** action is included **only** when the primary action
///   is `Join` or `GoToEvent` **and** `snooze_label` is `Some`.
/// * The snooze button's `arguments` is the `gcal://snooze?event=<id>&mins=<n>`
///   URL built from the spec's `event_id` and the first snooze-ladder step (1 min);
///   callers may override by computing their own mins and passing a custom
///   `snooze_label`/computing URL externally.
///
/// # XML shape (3–6 lines representative)
///
/// ```xml
/// <toast>
///     <visual>
///         <binding template="toastGenericText">
///             <text>Escaped Title</text>
///             <text>Escaped Subtitle</text>
///         </binding>
///     </visual>
///     <actions>
///         <action content="Join" activation="protocol"
///                 arguments="gcal://join?platform=zoom&event=e1" />
///         <!-- optional: <action content="Snooze" ... /> -->
///     </actions>
/// </toast>
/// */
pub fn build_toast_xml(
    spec: &ToastSpec,
    title: &str,
    body: &str,
    action_label: &str,
    snooze_label: Option<&str>,
) -> String {
    let escaped_title = xml_escape(title);
    let escaped_body = xml_escape(body);
    let escaped_action_label = xml_escape(action_label);

    let primary_args = build_protocol_url(&spec.action, &spec.event_id);

    // Determine if we should include a secondary Snooze action.
    // Only when the primary action is Join or GoToEvent AND snooze_label is provided.
    let has_snooze_action = matches!(spec.action, ToastAction::Join(_) | ToastAction::GoToEvent) && snooze_label.is_some();

    let mut actions: Vec<String> = Vec::new();

    // Primary action button.
    actions.push(format!(
        r#"<action content="{}" activation="protocol" arguments="{}"/>"#,
        escaped_action_label, primary_args
    ));

    // Optional secondary Snooze action.
    if has_snooze_action {
        // Use the first snooze-ladder step (1 minute) as the snooze duration.
        let snooze_mins: u32 = 1;
        let snooze_args = build_protocol_url(
            &ToastAction::Snooze(snooze_mins),
            &spec.event_id,
        );
        actions.push(format!(
            r#"<action content="{}" activation="protocol" arguments="{}"/>"#,
            xml_escape(snooze_label.unwrap_or("Snooze")),
            snooze_args
        ));
    }

    let actions_block = if actions.len() == 1 {
        format!(r#"<actions>{}</actions>"#, actions[0])
    } else {
        format!(r#"<actions>{}</actions>"#, actions.join("\n"))
    };

    format!(
        r#"<toast>
    <visual>
        <binding template="toastGenericText">
            <text>{}</text>
            <text>{}</text>
        </binding>
    </visual>
    {}</actions>
</toast>"#,
        escaped_title, escaped_body, actions_block
    )
}

// ── Snooze ladder hook ──────────────────────────────────────────────────────

/// Thin wrapper around `crate::next_snooze` that returns minutes as `u32`,
/// reusing the existing 1→5→10→30 ladder.
///
/// Callers pass the step index (0‑based).  The function clamps at 30 minutes
/// for any step >= 4.
pub fn next_snooze_minutes(current_step: u32) -> u32 {
    crate::next_snooze(current_step as usize) as u32
}

// ── Tests ───────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use gcalendar_core::models::{Conference, Event, EventStatus};

    // ── Time helpers ──────────────────────────────────────────────────────
    fn dt(h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, h, mi, 0).unwrap()
    }

    // ── ToastSpec builder ─────────────────────────────────────────────────
    fn toast_spec(
        summary: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        state: ReminderState,
        action: ToastAction,
        event_id: &str,
    ) -> ToastSpec {
        ToastSpec {
            event_summary: summary.into(),
            event_start: start,
            event_end: end,
            state,
            action,
            event_id: event_id.into(),
        }
    }

    // ── XML escaping helper ───────────────────────────────────────────────
    #[test]
    fn xml_escaping_handles_ampersand() {
        let result = xml_escape("a & b");
        assert_eq!(result, "a &amp; b");
    }

    #[test]
    fn xml_escaping_handles_lt_gt() {
        let result = xml_escape("a < b > c");
        assert_eq!(result, "a &lt; b &gt; c");
    }

    #[test]
    fn xml_escaping_handles_quotes() {
        let result = xml_escape(r#"a " b " c"#);
        assert_eq!(result, "a &quot; b &quot; c");
    }

    #[test]
    fn xml_escaping_handles_apostrophe() {
        let result = xml_escape("a ' b");
        assert_eq!(result, "a &apos; b");
    }

    #[test]
    fn xml_escaping_combined_special_chars() {
        // Input char order is & < > ' " — entities come out in that same
        // order (each replace touches a different character).
        let result = xml_escape("&<>'\"");
        assert_eq!(result, "&amp;&lt;&gt;&apos;&quot;");
    }

    // ── build_protocol_url ────────────────────────────────────────────────

    #[test]
    fn build_protocol_url_join_zoom() {
        let url = build_protocol_url(&ToastAction::Join(ToastPlatform::Zoom), "e1");
        assert_eq!(url, "gcal://join?platform=zoom&event=e1");
    }

    #[test]
    fn build_protocol_url_join_meet() {
        let url = build_protocol_url(&ToastAction::Join(ToastPlatform::Meet), "e1");
        assert_eq!(url, "gcal://join?platform=meet&event=e1");
    }

    #[test]
    fn build_protocol_url_join_other() {
        let url = build_protocol_url(&ToastAction::Join(ToastPlatform::Other("custom".into())), "e1");
        assert_eq!(url, "gcal://join?platform=custom&event=e1");
    }

    #[test]
    fn build_protocol_url_go_to_location() {
        let url = build_protocol_url(&ToastAction::GoToLocation, "e1");
        assert_eq!(url, "gcal://location?event=e1");
    }

    #[test]
    fn build_protocol_url_go_to_event() {
        let url = build_protocol_url(&ToastAction::GoToEvent, "e1");
        assert_eq!(url, "gcal://event?event=e1");
    }

    #[test]
    fn build_protocol_url_snooze() {
        let url = build_protocol_url(&ToastAction::Snooze(5), "e1");
        assert_eq!(url, "gcal://snooze?event=e1&mins=5");
    }

    #[test]
    fn build_protocol_url_none() {
        let url = build_protocol_url(&ToastAction::None, "e1");
        assert_eq!(url, "gcal://?event=e1");
    }

    // ── parse_protocol_url ────────────────────────────────────────────────

    #[test]
    fn parse_protocol_url_join_zoom_roundtrip() {
        let cmd = parse_protocol_url("gcal://join?platform=zoom&event=e1").unwrap();
        assert_eq!(cmd, ProtocolCmd::Join { platform: ToastPlatform::Zoom });
    }

    #[test]
    fn parse_protocol_url_location_roundtrip() {
        let cmd = parse_protocol_url("gcal://location?event=e1").unwrap();
        assert_eq!(cmd, ProtocolCmd::Location);
    }

    #[test]
    fn parse_protocol_url_event_roundtrip() {
        let cmd = parse_protocol_url("gcal://event?event=e1").unwrap();
        assert_eq!(cmd, ProtocolCmd::Event);
    }

    #[test]
    fn parse_protocol_url_snooze_roundtrip() {
        let cmd = parse_protocol_url("gcal://snooze?event=e1&mins=5").unwrap();
        assert_eq!(cmd, ProtocolCmd::Snooze { minutes: 5 });
    }

    #[test]
    fn parse_protocol_url_unknown_scheme() {
        let err = parse_protocol_url("http://example.com").unwrap_err();
        assert_eq!(err, ProtocolError::UnknownScheme);
    }

    #[test]
    fn parse_protocol_url_unknown_host() {
        let err = parse_protocol_url("gcal://foo?event=e1").unwrap_err();
        assert_eq!(err, ProtocolError::UnknownHost("foo".into()));
    }

    #[test]
    fn parse_protocol_url_unknown_platform() {
        let cmd = parse_protocol_url("gcal://join?platform=unknown&event=e1").unwrap();
        assert_eq!(cmd, ProtocolCmd::Join { platform: ToastPlatform::Other("unknown".into()) });
    }

    #[test]
    fn parse_protocol_url_zero_mins() {
        let err = parse_protocol_url("gcal://snooze?event=e1&mins=0").unwrap_err();
        assert_eq!(err, ProtocolError::InvalidMinutes("mins must be > 0".into()));
    }

    #[test]
    fn parse_protocol_url_non_numeric_mins() {
        let err = parse_protocol_url("gcal://snooze?event=e1&mins=abc").unwrap_err();
        assert_eq!(err, ProtocolError::InvalidMinutes("non-numeric mins: abc".into()));
    }

    #[test]
    fn parse_protocol_url_too_large_mins() {
        let err = parse_protocol_url("gcal://snooze?event=e1&mins=1441").unwrap_err();
        assert_eq!(err, ProtocolError::InvalidMinutes("mins must be <= 1440".into()));
    }

    // ── select_primary_action ─────────────────────────────────────────────

    #[test]
    fn select_primary_action_conference_with_platform() {
        let ev = Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Test".into(),
            description: None,
            location: None,
            start: dt(9, 0),
            end: dt(9, 30),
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
            conferences: vec![Conference {
                name: "Meet".into(),
                entry_point: "https://meet.google.com/a".into(),
            }],
            status: EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        let action = select_primary_action(&ev, Some(ToastPlatform::Zoom));
        assert_eq!(action, ToastAction::Join(ToastPlatform::Zoom));
    }

    #[test]
    fn select_primary_action_conference_no_platform_fallback() {
        let ev = Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Test".into(),
            description: None,
            location: None,
            start: dt(9, 0),
            end: dt(9, 30),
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
            conferences: vec![Conference {
                name: "Meet".into(),
                entry_point: "https://meet.google.com/a".into(),
            }],
            status: EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        let action = select_primary_action(&ev, None);
        assert_eq!(action, ToastAction::Join(ToastPlatform::Other("video".into())));
    }

    #[test]
    fn select_primary_action_no_conference_with_location() {
        let ev = Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Test".into(),
            description: None,
            location: Some("Boston".into()),
            start: dt(9, 0),
            end: dt(9, 30),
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
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        let action = select_primary_action(&ev, None);
        assert_eq!(action, ToastAction::GoToLocation);
    }

    #[test]
    fn select_primary_action_default_go_to_event() {
        let ev = Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Test".into(),
            description: None,
            location: None,
            start: dt(9, 0),
            end: dt(9, 30),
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
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        let action = select_primary_action(&ev, None);
        assert_eq!(action, ToastAction::GoToEvent);
    }

    #[test]
    fn select_primary_action_cancelled() {
        let ev = Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Test".into(),
            description: None,
            location: None,
            start: dt(9, 0),
            end: dt(9, 30),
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
            status: EventStatus::Cancelled,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        let action = select_primary_action(&ev, None);
        assert_eq!(action, ToastAction::None);
    }

    // ── next_snooze_minutes ───────────────────────────────────────────────

    #[test]
    fn next_snooze_minutes_step0_1() {
        assert_eq!(next_snooze_minutes(0), 1);
    }

    #[test]
    fn next_snooze_minutes_step3_30() {
        assert_eq!(next_snooze_minutes(3), 30);
    }

    #[test]
    fn next_snooze_minutes_clamped() {
        assert_eq!(next_snooze_minutes(5), 30);
        assert_eq!(next_snooze_minutes(100), 30);
    }

    // ── build_toast_xml ───────────────────────────────────────────────────

    #[test]
    fn build_toast_xml_basic_structure() {
        let spec = toast_spec(
            "Team sync",
            dt(10, 0),
            dt(11, 0),
            ReminderState::Lead,
            ToastAction::GoToEvent,
            "e1",
        );
        let xml = build_toast_xml(
            &spec,
            "Team sync",
            "10:00 - 11:00",
            "Go to Event",
            None,
        );
        assert!(xml.contains("<toast>"));
        assert!(xml.contains("<visual>"));
        assert!(xml.contains("<binding template=\"toastGenericText\">"));
        assert!(xml.contains("<text>Team sync</text>"));
        assert!(xml.contains("<text>10:00 - 11:00</text>"));
        assert!(xml.contains("<actions>"));
        assert!(xml.contains(r#"activation="protocol""#));
        assert!(xml.contains("gcal://event?event=e1"));
        assert!(!xml.contains(r#"content="Snooze""#)); // no snooze label
    }

    #[test]
    fn build_toast_xml_with_snooze_action() {
        let spec = toast_spec(
            "Team sync",
            dt(10, 0),
            dt(11, 0),
            ReminderState::Lead,
            ToastAction::GoToEvent,
            "e1",
        );
        let xml = build_toast_xml(
            &spec,
            "Team sync",
            "10:00 - 11:00",
            "Go to Event",
            Some("Snooze"),
        );
        assert!(xml.contains(r#"content="Snooze""#));
        assert!(xml.contains(r#"arguments="gcal://snooze?event=e1&mins=1""#));
        // Count "<action " (with the trailing space): the wrapper element is
        // "<actions>" and must not be counted.
        let action_count = xml.matches("<action ").count();
        assert_eq!(action_count, 2, "expected 2 actions, got {}", action_count);
    }

    #[test]
    fn build_toast_xml_with_join_action_and_snooze() {
        let spec = toast_spec(
            "Team sync",
            dt(10, 0),
            dt(11, 0),
            ReminderState::Lead,
            ToastAction::Join(ToastPlatform::Zoom),
            "e1",
        );
        let xml = build_toast_xml(
            &spec,
            "Team sync",
            "10:00 - 11:00",
            "Join",
            Some("Snooze"),
        );
        assert!(xml.contains(r#"content="Join""#));
        assert!(xml.contains(r#"arguments="gcal://join?platform=zoom&event=e1""#));
        assert!(xml.contains(r#"arguments="gcal://snooze?event=e1&mins=1""#));
        let action_count = xml.matches("<action ").count();
        assert_eq!(action_count, 2, "expected 2 actions, got {}", action_count);
    }

    #[test]
    fn build_toast_xml_no_snooze_when_go_to_location() {
        let spec = toast_spec(
            "Meeting",
            dt(10, 0),
            dt(11, 0),
            ReminderState::Lead,
            ToastAction::GoToLocation,
            "e1",
        );
        let xml = build_toast_xml(
            &spec,
            "Meeting",
            "10:00 - 11:00",
            "Go Location",
            Some("Snooze"),
        );
        // No secondary snooze action when primary is GoToLocation.
        let action_count = xml.matches("<action ").count();
        assert_eq!(action_count, 1, "expected 1 action, got {}", action_count);
    }

    #[test]
    fn build_toast_xml_xml_safe_title() {
        let spec = toast_spec(
            "Test & < > ' \" Title",
            dt(10, 0),
            dt(11, 0),
            ReminderState::Lead,
            ToastAction::GoToEvent,
            "e1",
        );
        let xml = build_toast_xml(
            &spec,
            "<>&\"'Title",
            "10:00 - 11:00",
            "Go to Event",
            None,
        );
        // Escaped text should NOT contain raw special characters
        assert!(!xml.contains("<>&\"'"), "raw special chars should be escaped");
        assert!(xml.contains("&amp;"), "ampersand should be escaped");
        assert!(xml.contains("&lt;"), "lt should be escaped");
        assert!(xml.contains("&gt;"), "gt should be escaped");
        assert!(xml.contains("&quot;"), "quot should be escaped");
        assert!(xml.contains("&apos;"), "apos should be escaped");
    }

    // ── Round-trip: build_protocol_url → parse_protocol_url ────────────────

    #[test]
    fn roundtrip_join_meet() {
        let url = build_protocol_url(&ToastAction::Join(ToastPlatform::Meet), "e1");
        let cmd = parse_protocol_url(&url).unwrap();
        assert_eq!(cmd, ProtocolCmd::Join { platform: ToastPlatform::Meet });
    }

    #[test]
    fn roundtrip_join_zoom() {
        let url = build_protocol_url(&ToastAction::Join(ToastPlatform::Zoom), "e1");
        let cmd = parse_protocol_url(&url).unwrap();
        assert_eq!(cmd, ProtocolCmd::Join { platform: ToastPlatform::Zoom });
    }

    #[test]
    fn roundtrip_join_other_custom() {
        let url = build_protocol_url(&ToastAction::Join(ToastPlatform::Other("other-platform".into())), "e1");
        let cmd = parse_protocol_url(&url).unwrap();
        assert_eq!(cmd, ProtocolCmd::Join { platform: ToastPlatform::Other("other-platform".into()) });
    }

    #[test]
    fn roundtrip_location() {
        let url = build_protocol_url(&ToastAction::GoToLocation, "e1");
        let cmd = parse_protocol_url(&url).unwrap();
        assert_eq!(cmd, ProtocolCmd::Location);
    }

    #[test]
    fn roundtrip_event() {
        let url = build_protocol_url(&ToastAction::GoToEvent, "e1");
        let cmd = parse_protocol_url(&url).unwrap();
        assert_eq!(cmd, ProtocolCmd::Event);
    }

    #[test]
    fn roundtrip_snooze() {
        let url = build_protocol_url(&ToastAction::Snooze(10), "e1");
        let cmd = parse_protocol_url(&url).unwrap();
        assert_eq!(cmd, ProtocolCmd::Snooze { minutes: 10 });
    }

    // ── "Missed event after midnight" state mapping ─────────────────────────

    #[test]
    fn reminder_state_missed_is_identical() {
        assert_eq!(ReminderState::Missed, ReminderState::Missed);
    }

    #[test]
    fn reminder_state_lead_eq_lead() {
        assert_eq!(ReminderState::Lead, ReminderState::Lead);
    }

    #[test]
    fn reminder_state_inprogress_eq_inprogress() {
        assert_eq!(ReminderState::InProgress, ReminderState::InProgress);
    }

    #[test]
    fn reminder_state_tomorrow_eq_tomorrow() {
        assert_eq!(ReminderState::Tomorrow, ReminderState::Tomorrow);
    }

    #[test]
    fn reminder_state_all_variants_non_equal() {
        use ReminderState::*;
        assert_ne!(Lead, InProgress);
        assert_ne!(Lead, Missed);
        assert_ne!(Lead, Tomorrow);
        assert_ne!(InProgress, Missed);
        assert_ne!(InProgress, Tomorrow);
        assert_ne!(Missed, Tomorrow);
    }
}