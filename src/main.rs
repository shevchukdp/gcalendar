#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! gcalendar — an alternative Google Calendar / Google Tasks desktop client.
//!
//! Rebuild of the reference client's core features with eframe/egui:
//! day / week / month / agenda views, GM3 "Operate" surface, event editor with
//! RRULE + reminders, Tasks sidebar, Quick Add (3 modes), command palette,
//! multi-account scope, offline outbox and LWW conflicts.
//!
//! Every number used by the behaviour is listed in `app/MECHANICS.md`
//! (and `app/mechanics.json`).

use chrono::{DateTime, Datelike, NaiveDate, Timelike, TimeZone, Utc};
use eframe::egui::{self, Color32, FontId, Pos2, Rect, Sense, Stroke, TextFormat, Vec2};

use gcalendar_core::models::{
    Account, AccountStatus, Attendee, Calendar, Conference, Event, EventStatus,
    Reminder, ReminderMethod, ReminderUnit, Task, TaskList, TaskStatus, Visibility,
};
use gcalendar_core::nlp::{NlpParse, RecurFreq};
use gcalendar_core::policy::ConflictRecord;
use gcalendar_core::search::{filter_hits, SearchFilter};
use gcalendar_core::{Clock, SystemClock};

mod data;
mod snap;
mod storage;
mod ui;

use storage::DataLocation;

use data::{demo_accounts, demo_calendars, demo_events, demo_task_lists, demo_tasks};

/// Frame count before the `--screenshot` capture is written.
const SCREENSHOT_FRAMES: u32 = 120;

/// How far ahead the reminder scheduler looks (minutes).
const REMINDER_HORIZON_MIN: i64 = 24 * 60;
/// Seconds between scheduler ticks (the poll cadence drives repaints anyway).
const REMINDER_TICK_SECS: u64 = 30;

/// Obsidian Phase 1: debounce window (ms) for vault FS-watch rescans — a
/// save storm (editor swap files, sync clients) collapses into one rescan
/// once the watcher goes quiet for this long.
const VAULT_DEBOUNCE_MS: u128 = 400;

/// 0.24.0: in-memory sync-log ring capacity — `sync_log_lines` keeps only
/// the newest this many timestamped lines (oldest are dropped).
const SYNC_LOG_CAP: usize = 200;

/// A reminder that is due now (FR-9): shown as an in-app notification with
/// open / join / snooze / dismiss actions.
#[derive(Debug, Clone)]
pub struct ReminderNotification {
    pub event_id: String,
    pub dedupe_key: String,
    pub title: String,
    pub when: DateTime<Utc>,
    pub all_day: bool,
    pub join_url: Option<String>,
    pub join_label: Option<String>,
    pub popup: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewMode {
    Day,
    Week,
    Month,
    Agenda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickAddMode {
    TimeRange,
    AllDay,
    Task,
}

/// D34: what [`GCalendarApp::delete_calendar`] did with a delete request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteCalendarOutcome {
    /// The calendar (and its event rows) is gone — `usize` events removed.
    Deleted(usize),
    /// Primary calendars are managed by Google — blocked upstream, nothing
    /// changed (src-analysis #89).
    PrimaryBlocked,
    /// Guard: `{n}` queued event ops must flush before the calendar can go.
    PendingEvents(usize),
    /// Unknown calendar id.
    NotFound,
    /// The store rejected the delete; in-memory state is untouched.
    Store(String),
}

/// D34 pure gate for the delete dialog's confirm action: primary calendars
/// are blocked upstream, calendars with queued event ops are blocked by the
/// pending guard, everything else passes with the number of event rows the
/// cascade will remove. `cal == None` is the unknown-id case.
fn plan_calendar_delete(
    cal: Option<&Calendar>,
    pending_events: usize,
    event_count: usize,
) -> DeleteCalendarOutcome {
    match cal {
        None => DeleteCalendarOutcome::NotFound,
        Some(c) if c.is_primary => DeleteCalendarOutcome::PrimaryBlocked,
        Some(_) if pending_events > 0 => DeleteCalendarOutcome::PendingEvents(pending_events),
        Some(_) => DeleteCalendarOutcome::Deleted(event_count),
    }
}

/// D34 pure join for the pending-events guard: how many *distinct* queued
/// event ids belong to `calendar_id` (`pending` is already filtered to
/// `entity='event'`, live states only — [`gcalendar_db::Db::pending_event_ids`]).
/// Tombstoned rows count too: until the calendar goes, their ops are still
/// push work this calendar owns.
fn pending_events_for_calendar(pending: &[String], events: &[Event], calendar_id: &str) -> usize {
    let mine: std::collections::HashSet<&str> = events
        .iter()
        .filter(|e| e.calendar_id == calendar_id)
        .map(|e| e.id.as_str())
        .collect();
    pending
        .iter()
        .filter(|id| mine.contains(id.as_str()))
        .map(String::as_str)
        .collect::<std::collections::HashSet<_>>()
        .len()
}

/// D35: the outbox op payload for a reminders-only event save (the detail
/// panel's Bell row editor). Minimal PATCH body — Google `events.update`
/// supports patch semantics, so only `reminders` changes remotely — carrying
/// the per-event overrides with `useDefault=false`, plus the B9 `sendUpdates`
/// control field set to `none`: reminder changes never notify attendees.
/// `calendarId` rides along for the flush's calendar resolution and is
/// stripped from the wire body by the outbox handler. Pure — unit-tested.
fn event_reminders_op_payload(e: &Event) -> serde_json::Value {
    serde_json::json!({
        "calendarId": e.calendar_id,
        "reminders": {
            "useDefault": false,
            "overrides": gcalendar_google::reminders_to_wire(&e.reminders),
        },
        "sendUpdates": "none",
    })
}

/// 0.9.0: the Google PATCH body for an event update. Recurrence is written as
/// RFC 5545 lines in Google's `recurrence` array (`RRULE:…` first, then
/// `EXDATE:…`, `RDATE:…`). The occurrence-exception actions (`skip_occurrence`
/// → EXDATE, `end_series_at` → UNTIL) edit the master row, so the `update`
/// op must carry the edited rule + exception lines or the remote series never
/// sees them. Non-recurring events omit `recurrence` entirely (PATCH
/// semantics: an absent field is not touched).
///
/// 0.12.0: full fidelity — the payload additionally carries the stored
/// attendees, organizer, conference data, visibility, and the event's own
/// `status` (not a hardcoded `"confirmed"`) via [`append_event_full_fidelity`],
/// so a locally edited event can no longer drift from its Google row.
fn event_update_op_payload(e: &Event) -> serde_json::Value {
    let mut payload = serde_json::json!({
        "calendarId": e.calendar_id,
        "summary": e.summary,
        "start": GCalendarApp::google_time(e, true),
        "end": GCalendarApp::google_time(e, false),
        "status": e.status,
        "colorId": e.color_id.map(|c| c.to_string()),
    });
    append_event_full_fidelity(&mut payload, e);
    payload
}

/// 0.12.0: the Google POST body for an event `insert` op (Quick Add and the
/// 0.10.0 duplicate path, both via `persist_event`). 0.9.0 shipped only
/// summary/start/end/status, so a recurring or guest-bearing event reached
/// Google without its `recurrence` lines or attendee list and the local row
/// and the remote event diverged. Now the same full-fidelity optional fields
/// ride along — omitted when empty/absent (no null noise, no `[]` fields).
fn event_insert_op_payload(e: &Event) -> serde_json::Value {
    let (start, end) = if e.all_day {
        (
            serde_json::json!({"date": e.start.format("%Y-%m-%d").to_string()}),
            serde_json::json!({"date": e.end.format("%Y-%m-%d").to_string()}),
        )
    } else {
        (
            serde_json::json!({"dateTime": e.start.to_rfc3339(), "timeZone": e.start_timezone}),
            serde_json::json!({"dateTime": e.end.to_rfc3339(), "timeZone": e.end_timezone}),
        )
    };
    let mut payload = serde_json::json!({
        "calendarId": e.calendar_id,
        "summary": e.summary,
        "start": start,
        "end": end,
        "status": e.status,
    });
    append_event_full_fidelity(&mut payload, e);
    payload
}

/// 0.12.0: the full-fidelity optional fields shared by the `update` and
/// `insert` op payloads. Every field is present only when the local row
/// actually has data, so both the PATCH and POST bodies stay minimal
/// (PATCH semantics: an absent field is not touched):
/// - `recurrence`: RFC 5545 lines — `RRULE:` first, then `EXDATE:`, `RDATE:`;
/// - `attendees`: the stored attendee list, serialized through the google
///   crate's `GAttendee` wire shape (absent parts skipped, no null noise);
/// - `organizer`: the stored organizer email (`GAttendee` with the email only);
/// - `conferenceData`: the stored conference entry points (`uri` + `label`);
/// - `visibility`: only when it deviates from Google's `default`.
fn append_event_full_fidelity(payload: &mut serde_json::Value, e: &Event) {
    let mut lines: Vec<String> = Vec::new();
    if let Some(rr) = e.rrule.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        lines.push(format!("RRULE:{rr}"));
    }
    if !e.exdates.is_empty() {
        lines.push(format!("EXDATE:{}", e.exdates.join(",")));
    }
    if !e.rdates.is_empty() {
        lines.push(format!("RDATE:{}", e.rdates.join(",")));
    }
    if !lines.is_empty() {
        payload["recurrence"] = serde_json::json!(lines);
    }
    if !e.attendees.is_empty() {
        // Wire shape = the google crate's `GAttendee` (the API model the
        // flush deserializes responses into): `optional` only when true.
        let attendees: Vec<gcalendar_google::dto::GAttendee> = e
            .attendees
            .iter()
            .map(|a| gcalendar_google::dto::GAttendee {
                email: a.email.clone(),
                display_name: a.display_name.clone(),
                response_status: a.response_status.clone(),
                optional: a.optional.then_some(true),
            })
            .collect();
        payload["attendees"] = serde_json::to_value(&attendees).expect("GAttendee serializes");
    }
    if let Some(org) = e.organizer.as_deref().filter(|s| !s.trim().is_empty()) {
        let organizer = gcalendar_google::dto::GAttendee {
            email: org.to_string(),
            display_name: None,
            response_status: None,
            optional: None,
        };
        payload["organizer"] = serde_json::to_value(&organizer).expect("GAttendee serializes");
    }
    if !e.conferences.is_empty() {
        // The local row keeps name + uri per conference; the entry point
        // type is not tracked locally, so it is left to Google (absent).
        let entries: Vec<gcalendar_google::dto::GEntryPoint> = e
            .conferences
            .iter()
            .map(|c| gcalendar_google::dto::GEntryPoint {
                entry_point_type: None,
                uri: Some(c.entry_point.clone()),
                label: Some(c.name.clone()),
            })
            .collect();
        let conference = gcalendar_google::dto::GConference {
            entry_points: entries,
        };
        payload["conferenceData"] =
            serde_json::to_value(&conference).expect("GConference serializes");
    }
    if e.visibility != gcalendar_core::models::Visibility::Default {
        payload["visibility"] = serde_json::to_value(e.visibility).expect("Visibility serializes");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionMode {
    Full,
    Minimal,
    Reduced,
    Off,
}

impl MotionMode {
    /// The value stored in the `animation_mode` settings row.
    pub const fn key(self) -> &'static str {
        match self {
            MotionMode::Full => "full",
            MotionMode::Minimal => "minimal",
            MotionMode::Reduced => "reduced",
            MotionMode::Off => "off",
        }
    }

    /// Resolve a stored settings row; anything else falls back to `Full`.
    pub fn from_stored(stored: &str) -> Self {
        match stored {
            "minimal" => MotionMode::Minimal,
            "reduced" => MotionMode::Reduced,
            "off" => MotionMode::Off,
            _ => MotionMode::Full,
        }
    }
}

/// 0.4.2 appearance: theme selection persisted in the `theme_mode` settings
/// row. `System` follows the OS light/dark preference (eframe
/// `ThemePreference::System`), resolved per frame via
/// [`resolve_theme`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// The value stored in the `theme_mode` settings row.
    pub const fn key(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }

    /// Resolve a stored settings row; anything else falls back to `System`.
    pub fn from_stored(stored: &str) -> Self {
        match stored {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        }
    }

    /// The egui theme preference for the native window.
    pub fn preference(self) -> egui::ThemePreference {
        match self {
            ThemeMode::System => egui::ThemePreference::System,
            ThemeMode::Light => egui::ThemePreference::Light,
            ThemeMode::Dark => egui::ThemePreference::Dark,
        }
    }
}

/// 0.4.2: resolve the effective dark flag from the theme mode and the OS
/// preference (`system_dark` = the OS is in dark mode). `System` follows the
/// OS; explicit Light/Dark win. Pure — unit-tested.
pub fn resolve_theme(mode: ThemeMode, system_dark: bool) -> bool {
    match mode {
        ThemeMode::System => system_dark,
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
    }
}

/// Agenda scope (design-copy N27): "21 days" (the existing 21-day window,
/// default) or "all" (±5 years around the anchor). The choice persists in
/// the `agenda_scope` settings row (the `shortcut:global`/`sync_policy`
/// pattern: read at startup in `GCalendarApp::new`, written on change in
/// `ui::set_agenda_scope`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgendaScope {
    /// anchor .. anchor + `agenda_days` − 1 (the 21-day window by default).
    TwentyOneDays,
    /// anchor − 5y .. anchor + 5y (the design copy pins ±5 years).
    All,
}

impl AgendaScope {
    /// The value stored in the `agenda_scope` settings row.
    pub const fn key(self) -> &'static str {
        match self {
            AgendaScope::TwentyOneDays => "21d",
            AgendaScope::All => "all",
        }
    }

    /// Resolve a stored settings row; anything that is not "21d"/"all"
    /// (missing, corrupted, legacy) falls back to the 21-day default. Not a
    /// `const fn`: matching a `&str` in a const context is unstable.
    pub fn from_stored(stored: &str) -> Self {
        match stored {
            "all" => AgendaScope::All,
            _ => AgendaScope::TwentyOneDays,
        }
    }
}

// P14: OS reduced-motion preference detection (per-platform probes; the
/// Windows probe uses the `windows` crate, the others are best-effort or
/// documented stubs — see each function).

/// P14: boot-time motion-tier resolution. The explicit user setting (the
/// `animation_mode` settings row) always wins; only when nothing is stored
/// can the OS reduced-motion preference demote the default `Full` tier to
/// `Reduced` (the reference design system's reduced-motion table). Pure.
fn resolve_motion_tier(stored: Option<&str>, os_reduced_motion: bool) -> MotionMode {
    if let Some(s) = stored {
        MotionMode::from_stored(s)
    } else if os_reduced_motion {
        MotionMode::Reduced
    } else {
        MotionMode::Full
    }
}

/// P14: platform dispatch for the OS reduced-motion probe (compile-time —
/// only the host platform's probe is compiled in).
fn detect_os_reduced_motion() -> bool {
    #[cfg(target_os = "windows")]
    {
        detect_windows_reduced_motion()
    }
    #[cfg(target_os = "macos")]
    {
        detect_macos_reduced_motion()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        detect_linux_reduced_motion()
    }
}

/// Detect OS reduced-motion preference on Windows via SystemParametersInfoW.
/// Returns true if the OS prefers reduced motion (client-area animation off).
#[cfg(target_os = "windows")]
fn detect_windows_reduced_motion() -> bool {
    use std::mem::MaybeUninit;
    use windows::Win32::UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };
    let mut enabled: MaybeUninit<i32> = MaybeUninit::uninit();
    // SAFETY: SystemParametersInfoW writes an i32 (Win32 BOOL) out-parameter
    // for SPI_GETCLIENTAREAANIMATION: non-zero = window animation enabled.
    // Reading succeeded; reduced motion = client-area animation disabled (0).
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(enabled.as_mut_ptr() as *mut core::ffi::c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if ok {
        let enabled_val = unsafe { enabled.assume_init() };
        enabled_val == 0
    } else {
        false
    }
}

/// P14: macOS reduced-motion detection. DEVIATION: the NSWorkspace
/// `accessibilityDisplayShouldReduceMotion` user default (and the ObjC
/// runtime) would require an `objc`/`core-graphics` dependency that the
/// cross-compile setup keeps out of the graph, so the macOS stub reports
/// "no preference" — the user's explicit tier always wins regardless.
#[cfg(target_os = "macos")]
fn detect_macos_reduced_motion() -> bool {
    false
}

/// P14: Linux reduced-motion detection. The XDG portal is not reachable
/// without a D-Bus round-trip at boot (and the GTK setting is per-user), so
/// the practical check is the desktop's own setting files under `$HOME` —
/// GNOME's `gtk-enable-animations` and the KDE motion-reduction knob. Any
/// read failure is a no-op (the user tier stays as-is).
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
fn detect_linux_reduced_motion() -> bool {
    let home = match std::env::var("HOME") {
        Ok(h) => h,
        Err(_) => return false,
    };
    if let Ok(gsettings) = std::fs::read_to_string(format!("{home}/.config/gtk-3.0/settings.ini")) {
        return gsettings.contains("gtk-enable-animations=0")
            || gsettings.contains("gtk-enable-animations=false");
    }
    if let Ok(kdeglobals) = std::fs::read_to_string(format!("{home}/.config/kdeglobals")) {
        return kdeglobals.contains("ReduceMotion=true")
            || kdeglobals.contains("AnimationDurationFactor=0");
    }
    false
}

/// In-progress drag-to-create gesture on the week/day time grid: a press on
/// an empty slot, the drag that stretches a ghost block, and the release that
/// hands the drawn `[start, end)` to Quick Add. Held on the app struct as
/// per-frame transient state (like the sync/login receivers) and reset when
/// the view changes so a stale drag can never leak into another view.
#[derive(Debug, Clone)]
pub struct GridDragState {
    /// View + anchor the drag started in; a mismatch means the view changed
    /// mid-drag and the drag is dropped.
    pub view: ViewMode,
    pub anchor: NaiveDate,
    /// Press position in screen coordinates — the anchor for the snapped start.
    pub press_pos: Pos2,
    /// Calendar day column the press landed on (display zone).
    pub day: NaiveDate,
    /// Press was in the all-day strip → all-day mode (ignores the clock math).
    pub all_day: bool,
    /// True once egui latched the press into a drag (moved past the click
    /// distance); a plain click stays `false` until release.
    pub dragging: bool,
    /// Latest pointer position (screen coordinates); drives the ghost block.
    pub cur_pos: Pos2,
}

/// In-progress drag-to-reschedule gesture on an existing week/day grid card
/// (task B11): a press on a painted card — body → move, bottom edge band →
/// resize — the drag that paints a translucent ghost at the snapped new range,
/// and the release that persists the new range through the existing
/// event-update path ([`GCalendarApp::persist_event_update`]). Held on the app
/// struct as per-frame transient state (like [`GridDragState`]) and dropped
/// when the view or anchor changes.
///
/// # Recurring events are refused
///
/// Moving a card of a recurring event is not supported yet: the editor edits
/// the master row (there is no instance-level edit — `split_this_and_following`
/// is core-only and the outbox payload carries no EXDATE/RDATE), so a card
/// move could only rewrite the whole series. The drag is instead cancelled at
/// latch time with the `grid.cannot_move_recurring` status toast; a plain
/// click still opens the editor unchanged.
#[derive(Debug, Clone)]
pub struct GridCardDragState {
    /// View + anchor the drag started in; a mismatch means the view changed
    /// mid-drag and the drag is dropped.
    pub view: ViewMode,
    pub anchor: NaiveDate,
    /// The master row being moved/resized (looked up by id on release — the
    /// row may have changed while the pointer was down).
    pub event_id: String,
    /// Which part of the card the press grabbed (`gcalendar_core::grid`).
    pub kind: gcalendar_core::grid::DragKind,
    /// Press position in screen coordinates — the anchor for the delta.
    pub press_pos: Pos2,
    /// Timed: the card's painted minute range at press (display-zone minutes
    /// from local midnight, window-clamped like the card geometry); the pure
    /// reschedule math works in this coordinate system. All-day: unused.
    pub orig_start_min: i64,
    pub orig_end_min: i64,
    /// All-day: the chip's calendar day (the column the press landed on);
    /// timed: the card's day column (display zone).
    pub day: NaiveDate,
    pub all_day: bool,
    /// True when the card belongs to a recurring event: the drag is refused
    /// (toast) instead of rescheduled; a plain click still opens the editor.
    pub recurring: bool,
    /// True once egui latched the press into a drag (moved past the click
    /// distance); a plain click stays `false` until release.
    pub dragging: bool,
    /// Latest pointer position (screen coordinates); drives the ghost.
    pub cur_pos: Pos2,
}

/// 0.28.0 (P17): the event hover-preview dwell state. The card the pointer
/// is resting on, when the hover started (`since`) and — once the dwell
/// threshold is crossed — when the preview became visible (`visible_since`,
/// the opacity enter resolves against it). `anchor_rect` is the painted
/// card rect the preview Area attaches to. Cleared when the pointer leaves
/// the anchor, a drag starts, or the view/anchor changes, so a stale hover
/// can never leak into another view.
#[derive(Debug, Clone)]
pub struct HoverPreview {
    pub event_id: String,
    pub anchor_rect: egui::Rect,
    pub since: std::time::Instant,
    pub visible_since: Option<std::time::Instant>,
}

/// Draft event data for the D9 anchored quick-create popover.
/// Mirrors the six collapsible sections and is live-synced to the grid preview.
#[derive(Debug, Clone, Default)]
struct QuickAddDraft {
    /// Title input (19px medium, autofocus).
    pub title: String,
    /// Section 0: Schedule — date/time inputs, all-day, RruleBuilder.
    pub schedule: QuickAddScheduleDraft,
    /// Section 1: Guests — email input + attendee chips, sendUpdates, offline warning.
    pub guests: QuickAddGuestsDraft,
    /// Section 2: Video Meet — toggle + offline chip.
    pub meet: QuickAddMeetDraft,
    /// Section 3: Location — text input.
    pub location: String,
    /// Section 4: Description — multi-line text.
    pub description: String,
    /// Section 5: Calendar settings — calendar dropdown, color, availability, visibility, reminders.
    pub calendar_settings: QuickAddCalendarSettingsDraft,
}

/// Schedule section draft (section 0).
#[derive(Debug, Clone, Default)]
struct QuickAddScheduleDraft {
    pub start: Option<DateTime<Utc>>,
    pub end: Option<DateTime<Utc>>,
    pub all_day: bool,
    pub timezone: String,
    pub rrule: Option<String>,
    /// Natural-language recurrence phrase (0.4.3): parsed on save into
    /// `rrule`; the phrase itself is never persisted.
    pub recurrence_phrase: String,
}

/// Guests section draft (section 1).
#[derive(Debug, Clone, Default)]
struct QuickAddGuestsDraft {
    pub attendees: Vec<QuickAddAttendee>,
    pub send_updates: QuickAddSendUpdates,
    pub offline_warning: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickAddSendUpdates {
    All,
    ExternalOnly,
    None,
}

impl Default for QuickAddSendUpdates {
    fn default() -> Self {
        QuickAddSendUpdates::All
    }
}

#[derive(Debug, Clone)]
pub struct QuickAddAttendee {
    pub email: String,
    pub name: Option<String>,
    pub status: gcalendar_core::models::AttendeeStatus,
}

/// Video Meet section draft (section 2).
#[derive(Debug, Clone, Default)]
struct QuickAddMeetDraft {
    pub enabled: bool,
    pub offline_warning: bool,
}

/// Calendar settings section draft (section 5).
#[derive(Debug, Clone, Default)]
struct QuickAddCalendarSettingsDraft {
    pub calendar_id: Option<String>,
    pub color_id: Option<u8>,
    pub availability: gcalendar_core::models::Availability,
    pub visibility: gcalendar_core::models::Visibility,
    pub reminders_use_default: bool,
    pub reminders_custom: Vec<gcalendar_core::models::Reminder>,
}

/// Drag state for the popover itself (grip bar drag).
#[derive(Debug, Clone)]
struct QuickAddPopoverDrag {
    pub start_pos: Pos2,
    pub popover_pos: Pos2,
}

/// Posted back by the background sync thread when one cycle finishes.
struct SyncOutcome {
    /// Text for the status line; empty means "rebuild the default status".
    summary: String,
    /// Whether the store changed so the UI should reload its snapshot.
    pulled: bool,
    /// 0.24.0: timestamped detailed lines for the log window (newest last);
    /// empty for the error outcomes. [`GCalendarApp::poll_sync`] appends
    /// them to the `sync_log_lines` ring on the main thread — the same
    /// channel the summary rides, no new global.
    log_lines: Vec<String>,
}

/// In-app OAuth client-credentials wizard (task B7): opened from the login
/// path when no client id is configured anywhere (keyring `oauth_client`
/// empty + env unset). Everything the window needs lives here so the keyring
/// is read once on open — never per frame.
struct OAuthWizard {
    /// Draft field values (client id / client secret).
    id_draft: String,
    secret_draft: String,
    /// Snapshot of the keyring `oauth_client` entry at open time (drives the
    /// masked preview; `None` = nothing stored).
    stored: Option<gcalendar_native::OAuthClientCreds>,
    /// True when the env-var fallback is configured (drives the
    /// "stored from environment" hint).
    from_env: bool,
    /// Dry-run test result channel (see `GCalendarApp::start_oauth_test`).
    test_rx: Option<std::sync::mpsc::Receiver<String>>,
    /// Last test outcome message (rendered inside the window).
    test_msg: Option<String>,
    /// Task D28: set once the loopback login this wizard started succeeds
    /// (see `GCalendarApp::poll_login`); drives the Connect pill's
    /// "connected" state. Reset only by reopening the wizard.
    connected: bool,
    /// 0.27.0: the on-screen rects of the two draft fields, captured every
    /// frame the wizard renders. The bundled Inter font (P12) changed the
    /// proportional metrics, so the headless test harness clicks these live
    /// rects instead of the 0.22.0-era hardcoded screen points.
    id_field_rect: Option<egui::Rect>,
    secret_field_rect: Option<egui::Rect>,
}

pub struct GCalendarApp {
    clock: Box<dyn gcalendar_core::Clock + Send>,
    /// Offline-first store; `None` when even the file could not be opened.
    db: Option<gcalendar_db::Db>,
    locale: String,
    dark: bool,
    view: ViewMode,
    anchor: NaiveDate,
    sidebar_open: bool,
    /// D11: the tasks right rail (264px) is shown. Persisted as the
    /// `tasks_rail_open` settings row (the `density`/`agenda_scope` pattern);
    /// the repointed ☑ topbar button and the rail's ✕ write it. Replaces the
    /// old left-sidebar `tasks_open` section, which migrated into `tasks_rail`.
    tasks_rail_open: bool,

    // ----- 0.26.0: panel-motion family (P4–P7, the shared `ui::PanelAnim`) -----
    /// P4: left sidebar slide/collapse state. `ui::draw` edge-detects the
    /// stored [`Self::sidebar_open`] flag against it every frame; the D32
    /// auto-collapse (viewport resize) stays a hard cut and never animates.
    sidebar_anim: ui::PanelAnim,
    /// P5: tasks-rail slide/collapse state — same plumbing as
    /// [`Self::sidebar_anim`], edge-detected against [`Self::tasks_rail_open`].
    rail_anim: ui::PanelAnim,
    /// P6: detail-panel slide-in state. Slide-in only (the close stays
    /// instant — the accepted egui-side deviation the settings drawer carries
    /// too); driven from `ui::draw`'s selection edge-detect.
    detail_anim: ui::PanelAnim,
    /// P7: view-stage transition state — one-shot enter pulses for the date
    /// slide (±22 px, direction from [`Self::nav_dir`]) and the view-switch
    /// fade. Never pulses on the first frame (settled initialiser).
    view_anim: ui::PanelAnim,
    /// P7: direction of the last date navigation (−1 previous period, +1 next,
    /// 0 = fade-only). Written by the prev/next/today handlers and
    /// [`GCalendarApp::switch_view`]; read by `ui::draw` to pick the slide
    /// direction. Pure UI state — never persisted.
    nav_dir: i8,

    accounts: Vec<Account>,
    selected_account: Option<String>,
    calendars: Vec<Calendar>,
    events: Vec<Event>,
    task_lists: Vec<TaskList>,
    tasks: Vec<Task>,
    conflicts: Vec<ConflictRecord>,
    /// 0.4.1: UI view of `conflicts` (newest-first, TTL-flagged), rebuilt by
    /// `refresh_conflict_summaries` after every load/resolve/sync tick.
    conflict_summaries: Vec<gcalendar_core::policy::ConflictSummary>,
    /// 0.19.0: durable pull-failure records (per calendar / task list),
    /// rebuilt by `reload_from_db` after every load/sync tick; drives the
    /// sidebar's per-account warning chip.
    sync_issues: Vec<gcalendar_db::SyncIssue>,

    selected: Option<String>,
    /// 0.9.0: the occurrence start the user opened for the selected event
    /// (grid / overflow / agenda / up-next clicks set it; master-level
    /// selection — palette, quick-add — clears it). The detail panel's
    /// occurrence-exception actions act on this instant, falling back to
    /// the master's base start when it is `None`.
    selected_occurrence: Option<DateTime<Utc>>,
    palette_open: bool,
    palette_query: String,
    /// Cached FTS results for the current `palette_query` + account scope, so
    /// the window doesn't re-query the store every frame while open.
    palette_hits: Option<(String, Option<String>, Vec<gcalendar_db::SearchHit>)>,
    /// 0.35.0 (P35): free/busy ranges of freeBusyReader calendars loaded from
    /// the settings kv rows `busy:<calendar_id>` (calendar_id, start, end).
    busy_ranges: Vec<(String, DateTime<Utc>, DateTime<Utc>)>,
    /// 0.28.0 (P16): the topbar search pill's painted rect, captured each
    /// frame in `header`. The anchored search dropdown (P16) attaches to it;
    /// `None` on the very first frame before the pill has laid out.
    search_pill_rect: Option<egui::Rect>,
    /// 0.28.0 (P16): the keyboard-highlighted row of the search dropdown
    /// (Up/Down move it, Enter activates, the scroll area tracks it).
    palette_highlight: usize,
    /// 0.28.0 (P16): when the dropdown last opened — the entry animation's
    /// clock (the 180 ms opacity/ramp resolves against this, tier-aware).
    palette_open_at: std::time::Instant,
    /// 0.28.0 (P17): the event hover-preview dwell state (see
    /// [`HoverPreview`]); `None` while no card/chip is hovered.
    hover_preview: Option<HoverPreview>,
    /// 0.4.0: the palette's post-filter (calendar scope / date window /
    /// colour). Not persisted — saved searches (query + filter snapshots)
    /// are the persistence path.
    search_filter: SearchFilter,
    /// 0.4.0: in-memory saved-search list; the store is the source of
    /// truth and [`GCalendarApp::reload_saved_searches`] refreshes it.
    saved_searches: Vec<gcalendar_db::SavedSearch>,
    /// 0.5.1: in-memory event-template list; the store is the source of
    /// truth and [`GCalendarApp::reload_event_templates`] refreshes it.
    event_templates: Vec<gcalendar_core::templates::EventTemplate>,
    /// 0.5.1: the name draft of the Quick Add "save as template" row.
    quickadd_template_name: String,
    quickadd_open: bool,
    quickadd_mode: QuickAddMode,
    quickadd_text: String,
    quickadd_account: Option<String>,
    /// Anchored popover state (D9): the popover is positioned relative to a
    /// grid slot (the drag prefill origin). `None` = centered fallback.
    quickadd_anchor: Option<egui::Pos2>,
    /// Per-section collapsed state for the six collapsible sections (D9).
    /// Order: 0=Schedule, 1=Guests, 2=Video Meet, 3=Location, 4=Description, 5=Calendar settings.
    quickadd_sections_open: [bool; 6],
    /// Draft event data while the popover is open (live sync to grid preview).
    quickadd_draft: Option<QuickAddDraft>,
    /// Drag state for the popover itself (grip bar drag).
    quickadd_popover_drag: Option<QuickAddPopoverDrag>,
    /// Handoff flag: "More options" was clicked → open full editor with draft state.
    quickadd_handoff_to_editor: bool,
    /// .ics import dialog: open flag + the path the user typed (this stack
    /// has no native file dialog — same pattern as the storage chooser).
    ics_import_open: bool,
    ics_import_path: String,
    /// Status of the last import attempt: true when the file was read and
    /// parsed, so the modal can clear the path only on success.
    ics_import_ok: bool,
    /// Grid drag-to-create prefill: the exact `[start, end)` range + all-day
    /// flag the user painted on the week/day time grid. `None` = the dialog
    /// keeps its default (now → now + snap). Consumed by `submit_quick_add`.
    quickadd_prefill: Option<(DateTime<Utc>, DateTime<Utc>, bool)>,
    /// In-progress drag-to-create press → drag → release on the time grid
    /// (week/day). Stamped with the view + anchor it started in; dropped when
    /// they change and never persists without the pointer.
    grid_drag: Option<GridDragState>,
    /// In-progress drag-to-reschedule / edge-resize on an existing time-grid
    /// card (task B11). Same transient-state pattern as `grid_drag`: stamped
    /// with the view + anchor, dropped on mismatch and never surviving a
    /// frame without the pointer.
    grid_card_drag: Option<GridCardDragState>,
    /// 0.36.0 (P36): sidebar calendar rows painted this frame (id, rect) —
    /// captured by draw_calendar_rows so a card drag can drop onto a
    /// calendar row (cross-calendar move).
    calendar_row_rects: Vec<(String, egui::Rect)>,
    editor_open: bool,
    status_line: String,

    /// 15 or 30 — the drag/resize snap grid (FR-4).
    snap_minutes: i64,
    /// Agenda scope in days (21-day scope).
    agenda_days: i64,
    animation: MotionMode,
    /// 0.4.2 appearance: theme selection (persisted `theme_mode` row).
    theme_mode: ThemeMode,
    /// 0.4.2: the OS dark preference last resolved into `dark`.
    last_system_dark: bool,

    /// §5.4 settings: display zone, default Quick Add target, taskbar flag,
    /// sync policy. Day columns and all-day rows follow `display_tz`.
    display_tz: Option<String>,
    default_account_id: Option<String>,
    taskbar_enabled: bool,
    sync_policy: String,
    /// 0.5.0: "Reminders" settings toggle (`reminders_enabled` settings row).
    /// Off silences the in-app reminder toasts; default on.
    reminders_enabled: bool,
    /// 0.23.0: the persisted HTTP proxy (`proxy_url` settings row; empty =
    /// direct connection). Mirrored into the process-wide client setting by
    /// [`GCalendarApp::load_settings`] and the drawer's live-commit handler,
    /// so every Google-bound client (sync, ACL, revoke, OAuth) routes
    /// through it. Validated (`http://` / `https://`) before it lands here.
    proxy_url: String,
    /// The drawer field's binding — a mirror of `proxy_url` the user edits;
    /// valid values commit to `proxy_url` + the store, invalid ones only
    /// show the inline error (the client keeps the last valid route).
    proxy_draft: String,
    /// Inline validation error key for the proxy field (`None` = valid).
    proxy_error: Option<&'static str>,

    /// 0.24.0: log-window mode (`log_window` settings row; default off).
    /// On shows the sync-log overlay panel (top-right of the main frame —
    /// eframe's multi-window feature is not enabled). The drawer toggle and
    /// the panel's close button both commit the row + this field.
    log_window: bool,
    /// In-memory sync log: timestamped per-tick summary lines, newest last,
    /// capped at [`SYNC_LOG_CAP`]. Filled by [`GCalendarApp::poll_sync`]
    /// from the sync thread's [`SyncOutcome::log_lines`]; not persisted.
    sync_log_lines: Vec<String>,
    /// True when `sync_log_lines` changed since the last render; `logic`
    /// requests a repaint and clears it (the panel reads the lines every
    /// frame — the flag is only the wake-up).
    sync_log_dirty: bool,

    frame: u32,
    screenshot: Option<String>,

    /// §5.4 profile: the directory the SQLite store lives in. `None` until the
    /// user has answered the first-run "where should data live?" chooser.
    data_dir: Option<std::path::PathBuf>,
    /// The chooser is open (first run, or the user pressed "Change…").
    storage_prompt: bool,
    /// Location currently highlighted in the chooser.
    storage_pending: DataLocation,
    /// Snooze presses per reminder dedupe key (drives the 1→5→10→30 ladder).
    snooze_counts: std::collections::HashMap<String, usize>,
    /// Reminder notifications waiting to be shown (FR-9), newest last.
    notifications: Vec<ReminderNotification>,
    /// Task D24 undo toast: single slot, 5.5 s lifetime, holds the revert
    /// callback that restores the pre-change event state.
    undo_toast: Option<ui::UndoToast>,
    /// When the reminder scheduler last ran.
    last_reminder_tick: std::time::Instant,

    /// OAuth loopback flow (§5.5): the browser redirect is received on a
    /// background thread and posted here; `None` = idle.
    login_rx: Option<std::sync::mpsc::Receiver<String>>,
    login_in_flight: bool,
    /// The client-credentials wizard (task B7); `None` = closed. Opened by
    /// the login path when no client id is configured (keyring + env).
    oauth_wizard: Option<OAuthWizard>,

    /// Sync (§5.6) runs on a background thread and posts its outcome here;
    /// `None` = idle. The window never blocks on the network.
    sync_rx: Option<std::sync::mpsc::Receiver<SyncOutcome>>,
    sync_in_flight: bool,
    /// At least one account has OAuth tokens in the keyring. Refreshed on
    /// startup and on every snapshot reload, never per frame.
    has_tokens: bool,
    /// When the periodic poll last ran (auto-sync is due every
    /// `POLL_INTERVAL_SECS`).
    last_poll: std::time::Instant,
    /// When any sync last started (manual or automatic), for the 15 s throttle.
    last_sync_start: Option<std::time::Instant>,

    /// One-shot scroll request for the week/day grid (task D6/N29: full 24 h
    /// grid + scroll-to-now): set when the view or the anchor day changes (or
    /// at boot), consumed by the next `time_grid` frame, which applies
    /// `scroll_target_px` once as a `vertical_scroll_offset`.
    grid_scroll_pending: bool,
    /// The view/anchor seen by the last `logic` pass — the change detector
    /// that feeds `grid_scroll_pending` from every change path (palette,
    /// keys, header buttons, mini-month). `None` = not seen yet, so the very
    /// first pass always requests the initial scroll.
    seen_view: Option<ViewMode>,
    seen_anchor: Option<NaiveDate>,

    /// 0.31.0 (P27): the two-finger horizontal-swipe tracker (the pure state
    /// machine in `gcalendar_core::swipe`), fed from the grid's horizontal
    /// wheel deltas by the `time_grid` wiring; a commit steps the period
    /// through `shift(±1)`.
    swipe: gcalendar_core::swipe::SwipeTracker,

    /// Topbar (task D4): user-edited app title, persisted as the db setting
    /// `header_title`; empty means fall back to the i18n `app.title`.
    header_title: String,
    /// True while the inline title editor is open (click title → TextEdit).
    header_title_editing: bool,
    /// Draft buffer for the inline title editor (commit on Enter/blur,
    /// Esc reverts and discards).
    header_title_draft: String,
    /// Topbar (task D4): compact density toggle, persisted as db setting
    /// `density` = "compact" | "comfortable". Wired into the time grid
    /// (0.25.0 P1): `ui::hour_px` resolves 60 px comfortable / 44 px compact.
    density_compact: bool,
    /// Month view overflow popover state (task D17): the date whose "+N more"
    /// popover is currently open. `None` = no popover open. Clicking another
    /// cell's "+N more" switches the popover; clicking the day number, the X,
    /// outside, or changing the view closes it.
    month_overflow: Option<NaiveDate>,
    // ---- task D5: sidebar state (appended at the very end of the struct;
    // other parallel slices append here too — resolve merges by placement) ----
    /// Sidebar (task D5): the first day of the month the mini-month grid
    /// shows. `None` = follow today (the default); the ‹ › buttons step it
    /// and a day click snaps it to the clicked day's month (Tempora
    /// LeftSidebar.svelte:41-44, 91-97). Read/written only by `ui::sidebar`.
    mini_month_first: Option<NaiveDate>,
    /// Sidebar (task D5): the calendar whose right-click / MoreVertical
    /// context menu is open — `(calendar id, menu anchor in screen space)`.
    /// `None` = closed. The menu itself is an `egui::Area` anchored at the
    /// stored point, the same pattern as `month_overflow` (D17). Read/written
    /// only by `ui::sidebar`.
    cal_menu: Option<(String, Pos2)>,
    /// 0.31.0 (P28): the event-card context menu (Edit / Delete) — the same
    /// `egui::Area` pattern as `cal_menu`: `(event id, menu anchor in screen
    /// space)`, `None` = closed. Set by a secondary click on a grid card or
    /// an all-day chip; cleared by outside click / Esc / a committed action.
    /// Read/written only by `ui`.
    event_menu: Option<(String, Pos2)>,

    /// N27 agenda scope (21-day window / All ±5y). Read from the
    /// `agenda_scope` settings row at startup; written on change by
    /// `ui::set_agenda_scope`.
    agenda_scope: AgendaScope,

    // ----- task D8: settings drawer (460 px right slide-over) -----
    /// The settings drawer is open. Pure UI state — nothing persists; the
    /// drawer's own controls write the settings table directly (live-apply,
    /// no Save). Opened by the palette's Settings action (the header gear is
    /// owned by another slice); closed by the X, a scrim click, or the Esc
    /// cascade (`main.rs` owns that wiring).
    settings_open: bool,
    /// When the drawer's slide-in animation started (gm3-drawer-right,
    /// 240 ms — `Tokens::drawer_ms`). `None` = no animation running; the
    /// drawer renders at full width. Reset by every open.
    settings_anim_at: Option<std::time::Instant>,
    /// When the drawer's "Test toast" button last fired — drives the 2.5 s
    /// "sent" check-mark (Tempora SettingsDrawer.svelte:60-67). `None` =
    /// never fired / the mark has expired.
    test_toast_at: Option<std::time::Instant>,

    // ----- Obsidian Phase 1: read-only vault connector (appended at the
    // very end of the struct; other parallel slices append here too) -----
    /// Vault integration on. Persisted as the `obsidian_enabled` settings
    /// row; the settings drawer's checkbox writes it through
    /// [`GCalendarApp::apply_obsidian`], which re-validates the vault shape.
    obsidian_enabled: bool,
    /// Vault directory (must contain `.obsidian/`). `obsidian_vault_path` row.
    obsidian_vault_path: String,
    /// Optional vault-relative subfolder holding the daily notes (e.g.
    /// "Daily"). `obsidian_note_folder` row; empty = scan the whole vault.
    obsidian_note_folder: String,
    /// Parsed vault cache — display-only, never written back. `None` =
    /// disabled, invalid or not yet scanned. Refreshed by
    /// [`GCalendarApp::rescan_vault`] (watcher tick / Rescan button / boot).
    vault: Option<gcalendar_obsidian::VaultSnapshot>,
    /// Inline vault-guard error (i18n key) shown in the settings drawer.
    /// Set by [`GCalendarApp::apply_obsidian`] when the enable/save gate
    /// rejects the path (ROADMAP acceptance criterion).
    vault_error: Option<&'static str>,
    /// FS watcher + change channel; `None` = not watching (disabled, invalid
    /// path, or the watcher could not start — the Rescan button still works).
    vault_watcher: Option<gcalendar_obsidian::VaultWatcher>,
    /// Debounce stamp: when the watcher last signalled a change. The rescan
    /// runs once [`VAULT_DEBOUNCE_MS`] of quiet pass (`poll_vault`).
    vault_dirty_at: Option<std::time::Instant>,
}

/// 0.26.0 (P7): travel direction for a date jump — −1 when moving back in
/// time (the reference's gm3-slide-prev), +1 forward, 0 when the anchor does
/// not move (no motion). Pure — unit-tested without an egui context.
fn nav_dir_between(from: NaiveDate, to: NaiveDate) -> i8 {
    if to < from {
        -1
    } else if to > from {
        1
    } else {
        0
    }
}

impl GCalendarApp {
    /// `view_override` / `locale_override` come from the CLI (`--view`, `--locale`)
    /// and are mainly used to capture documentation screenshots of every view.
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        screenshot: Option<String>,
        view_override: Option<ViewMode>,
        locale_override: Option<String>,
        data_dir_cli: Option<std::path::PathBuf>,
    ) -> Self {
        let now = SystemClock.now();
        // "System" theme: follow the Windows light/dark preference (spec §5.3).
        let system_dark = cc.egui_ctx.system_theme() == Some(egui::Theme::Dark);
        // Where the store lives: `--data-dir` > `GCAL_DATA_DIR` > the remembered
        // pointer > ask the user (first run). Screenshot mode always uses an
        // in-memory demo store so captures never touch real data.
        let data_dir = storage::resolve(data_dir_cli.as_deref());
        let mut storage_prompt = false;
        let demo = || {
            (
                demo_accounts(),
                demo_calendars(),
                demo_events(),
                demo_task_lists(),
                demo_tasks(),
                demo_conflicts(&now),
            )
        };
        let (db, accounts, calendars, events, task_lists, tasks, conflicts) =
            if screenshot.is_some() {
                let mem = gcalendar_db::Db::open_in_memory().ok().map(|d| {
                    seed(&d);
                    d
                });
                let (a, c, e, tl, t, cf) = demo();
                (mem, a, c, e, tl, t, cf)
            } else if let Some(dir) = data_dir.as_ref() {
                match load_persisted(dir) {
                    Some(p) => p,
                    None => {
                        // First run in this location: seed the demo snapshot.
                        let fresh = open_fresh(dir).map(|d| {
                            seed(&d);
                            d
                        });
                        let (a, c, e, tl, t, cf) = demo();
                        (fresh, a, c, e, tl, t, cf)
                    }
                }
            } else {
                // No location chosen yet: nothing is written until the chooser
                // answers, so the app runs on the in-memory demo snapshot.
                storage_prompt = true;
                let (a, c, e, tl, t, cf) = demo();
                (None, a, c, e, tl, t, cf)
            };
        let locale = locale_override.unwrap_or_else(|| {
            db.as_ref()
                .and_then(|d| d.setting("ui_locale").ok().flatten())
                .unwrap_or_else(|| "en".into())
        });
        // §5.4 settings, materialised below so the store is self-describing.
        let display_tz = db
            .as_ref()
            .and_then(|d| d.setting("display_timezone").ok().flatten())
            .or_else(|| calendars.iter().find_map(|c| c.time_zone.clone()));
        let default_account_id = db
            .as_ref()
            .and_then(|d| d.setting("default_account_id").ok().flatten())
            .or_else(|| accounts.iter().find(|a| a.is_primary).map(|a| a.id.clone()));
        let taskbar_enabled = db
            .as_ref()
            .and_then(|d| d.setting("taskbar_enabled").ok().flatten())
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        // 0.5.0: reminder toasts are on unless explicitly turned off.
        let reminders_enabled = db
            .as_ref()
            .and_then(|d| d.setting("reminders_enabled").ok().flatten())
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        let sync_policy = db
            .as_ref()
            .and_then(|d| d.setting("sync_policy").ok().flatten())
            .unwrap_or_else(|| "incremental".into());
        // 0.4.2 appearance: theme mode + animation tier (the `sync_policy`
        // settings-row pattern; missing/corrupted rows fall back to defaults).
        let theme_mode = db
            .as_ref()
            .and_then(|d| d.setting("theme_mode").ok().flatten())
            .map(|v| ThemeMode::from_stored(&v))
            .unwrap_or(ThemeMode::System);
        let dark = resolve_theme(theme_mode, system_dark);
        let stored_animation = db
            .as_ref()
            .and_then(|d| d.setting("animation_mode").ok().flatten());
        // P14: the explicit user tier (stored setting) always wins; only the
        // default (no stored value) can be demoted to the OS reduced-motion
        // tier. Windows: SystemParametersInfo(SPI_GETCLIENTAREAANIMATION)
        // via the windows crate; macOS: stub (see `detect_macos_reduced_motion`);
        // Linux: the desktop's own setting files (GTK/KDE, see
        // `detect_linux_reduced_motion`).
        let animation = resolve_motion_tier(
            stored_animation.as_deref(),
            detect_os_reduced_motion(),
        );
        if animation == MotionMode::Reduced {
            log::info!("P14: OS reduced-motion preference detected, using the Reduced tier");
        }
        // Topbar (task D4): editable title + density preference.
        let header_title = db
            .as_ref()
            .and_then(|d| d.setting("header_title").ok().flatten())
            .unwrap_or_default();
        let density_compact = db
            .as_ref()
            .and_then(|d| d.setting("density").ok().flatten())
            .map(|v| v == "compact")
            .unwrap_or(false);
        // N27: agenda scope. Anything other than "21d"/"all" (missing,
        // corrupted, legacy) falls back to the 21-day default.
        let agenda_scope = db
            .as_ref()
            .and_then(|d| d.setting("agenda_scope").ok().flatten())
            .map(|s| AgendaScope::from_stored(&s))
            .unwrap_or(AgendaScope::TwentyOneDays);
        // D11: the tasks right rail. Anything other than an explicit off value
        // (missing, corrupted) defaults to open — the D11 collapse rule keeps
        // the central panel ≥ 240px even at the 900×560 minimum (the detail
        // panel yields), so an open rail is safe on every supported window.
        let tasks_rail_open = db
            .as_ref()
            .and_then(|d| d.setting("tasks_rail_open").ok().flatten())
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        // Obsidian Phase 1: read-only vault connector settings (the
        // `density`/`agenda_scope` settings-row pattern). The connector is
        // off by default; `apply_obsidian` below re-validates + scans when
        // it was left on.
        let obsidian_enabled = db
            .as_ref()
            .and_then(|d| d.setting("obsidian_enabled").ok().flatten())
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        let obsidian_vault_path = db
            .as_ref()
            .and_then(|d| d.setting("obsidian_vault_path").ok().flatten())
            .unwrap_or_default();
        let obsidian_note_folder = db
            .as_ref()
            .and_then(|d| d.setting("obsidian_note_folder").ok().flatten())
            .unwrap_or_default();
        // 0.23.0: the network proxy (`proxy_url` settings row; the same
        // inline-row pattern as every setting above — the boot path, NOT
        // `load_settings`, which only runs on the storage-confirmation
        // path). Empty/missing = direct connection. Recorded process-wide
        // here so every Google-bound client built after boot (sync, ACL,
        // revoke, OAuth) routes through it; the settings drawer's
        // live-commit gate keeps the row valid, and `http_client` degrades
        // an unparseable value to a direct connection with a log line.
        let proxy_url = db
            .as_ref()
            .and_then(|d| d.setting("proxy_url").ok().flatten())
            .unwrap_or_default();
        if !proxy_url.trim().is_empty() {
            gcalendar_google::client::set_http_proxy(Some(proxy_url.clone()));
        }
        // 0.24.0: log-window mode (`log_window` settings row; default off) —
        // the same inline-row pattern as every setting above.
        let log_window = db
            .as_ref()
            .and_then(|d| d.setting("log_window").ok().flatten())
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);
        // 0.19.0: durable sync-failure records for the sidebar chip.
        let sync_issues = db
            .as_ref()
            .map(|d| d.list_sync_issues(None).unwrap_or_default())
            .unwrap_or_default();
        let initial_anchor = gcalendar_core::policy::local_date(display_tz.as_deref(), &now);
        // 0.4.1: derive the conflicts-panel view before the app takes ownership.
        let conflict_summaries = gcalendar_core::policy::summarize_conflicts(
            &conflicts,
            now,
            parse_conflict_label,
        );
        let mut app = GCalendarApp {
            clock: Box::new(SystemClock),
            db,
            locale,
            dark,
            view: view_override.unwrap_or(ViewMode::Week),
            anchor: initial_anchor,
            sidebar_open: true,
            tasks_rail_open,
            // 0.26.0: the panel-motion family starts settled — no animation on
            // the first frame (the P7 rule); each surface initialises at its
            // current open state.
            sidebar_anim: ui::PanelAnim::settled(true),
            rail_anim: ui::PanelAnim::settled(tasks_rail_open),
            detail_anim: ui::PanelAnim::settled(false),
            view_anim: ui::PanelAnim::settled(true),
            nav_dir: 0,
            accounts: accounts.clone(),
            selected_account: None,
            calendars,
            events,
            task_lists,
            tasks,
            conflicts,
            conflict_summaries,
            sync_issues,
            selected: None,
            selected_occurrence: None,
            palette_open: false,
            palette_query: String::new(),
            palette_hits: None,
            busy_ranges: Vec::new(),
            search_pill_rect: None,
            palette_highlight: 0,
            palette_open_at: std::time::Instant::now(),
            hover_preview: None,
            search_filter: SearchFilter::default(),
            saved_searches: vec![],
            event_templates: vec![],
            quickadd_template_name: String::new(),
            quickadd_open: false,
            quickadd_mode: QuickAddMode::TimeRange,
            quickadd_text: String::new(),
            quickadd_account: default_account_id.clone(),
            quickadd_anchor: None,
            quickadd_sections_open: [false; 6],
            quickadd_draft: None,
            quickadd_popover_drag: None,
            quickadd_handoff_to_editor: false,
            ics_import_open: false,
            ics_import_path: String::new(),
            ics_import_ok: false,
            quickadd_prefill: None,
            grid_drag: None,
            grid_card_drag: None,
            calendar_row_rects: Vec::new(),
            editor_open: false,
            status_line: String::new(),
            snap_minutes: 15,
            agenda_days: 21,
            animation,
            theme_mode,
            last_system_dark: system_dark,
            display_tz,
            default_account_id,
            taskbar_enabled,
            sync_policy,
            reminders_enabled,
            // 0.23.0: loaded from the `proxy_url` row at boot (above); the
            // drawer's live-commit gate and `load_settings` keep both in
            // sync afterwards.
            proxy_url: proxy_url.clone(),
            proxy_draft: proxy_url,
            proxy_error: None,
            // 0.24.0: loaded from the `log_window` row at boot (above).
            log_window,
            sync_log_lines: Vec::new(),
            sync_log_dirty: false,
            frame: 0,
            screenshot,
            data_dir,
            storage_prompt,
            storage_pending: DataLocation::UserAppData,
            snooze_counts: std::collections::HashMap::new(),
            notifications: Vec::new(),
            undo_toast: None,
            last_reminder_tick: std::time::Instant::now(),
            login_rx: None,
            login_in_flight: false,
            oauth_wizard: None,
            sync_rx: None,
            sync_in_flight: false,
            has_tokens: false,
            last_poll: std::time::Instant::now(),
            last_sync_start: None,
            // task D6/N29: `None` mirrors → the first `logic` pass detects the
            // initial view/anchor as a change and requests the scroll-to-now.
            grid_scroll_pending: false,
            seen_view: None,
            seen_anchor: None,
            swipe: gcalendar_core::swipe::SwipeTracker::new(),
            header_title,
            header_title_editing: false,
            header_title_draft: String::new(),
            density_compact,
            // task D17: month view overflow popover state
            month_overflow: None,
            // task D5: sidebar state (mini-month month + calendar context menu)
            mini_month_first: None,
            cal_menu: None,
            event_menu: None,
            agenda_scope,
            // task D8: settings drawer state (pure UI; see the field docs)
            settings_open: false,
            settings_anim_at: None,
            test_toast_at: None,
            // Obsidian Phase 1: read-only vault connector (see the field docs)
            obsidian_enabled,
            obsidian_vault_path,
            obsidian_note_folder,
            vault: None,
            vault_error: None,
            vault_watcher: None,
            vault_dirty_at: None,
        };
        cc.egui_ctx.set_theme(app.theme_mode.preference());
        ui::install(&cc.egui_ctx, app.dark);
        if let Some(d) = app.db.as_ref() {
            // Crash recovery: ops left `in_flight` by a previous run are handed
            // back to the queue so they are retried instead of stranded.
            let _ = d.recover_in_flight();
        }
        // Obsidian Phase 1: a remembered-on connector re-validates its vault
        // shape here (a moved/removed vault surfaces the inline error in the
        // settings drawer instead of failing silently) and starts the watch.
        if app.obsidian_enabled {
            app.apply_obsidian();
        }
        if let Some(d) = app.db.as_ref() {
            // keep the §5.4 keys present so the store is self-describing
            let want = [
                (
                    "display_timezone",
                    app.display_tz.clone().unwrap_or_else(|| "UTC".to_string()),
                ),
                (
                    "default_account_id",
                    app.default_account_id.clone().unwrap_or_default(),
                ),
                (
                    "taskbar_enabled",
                    if app.taskbar_enabled { "1" } else { "0" }.to_string(),
                ),
                ("sync_policy", app.sync_policy.clone()),
                ("theme_mode", app.theme_mode.key().to_string()),
                ("animation_mode", app.animation.key().to_string()),
                // N27: the agenda scope row is self-describing too.
                ("agenda_scope", app.agenda_scope.key().to_string()),
                // Obsidian Phase 1: the vault connector rows too (empty path/
                // folder are simply not seeded — same rule as the others).
                (
                    "obsidian_enabled",
                    if app.obsidian_enabled { "1" } else { "0" }.to_string(),
                ),
                ("obsidian_vault_path", app.obsidian_vault_path.clone()),
                ("obsidian_note_folder", app.obsidian_note_folder.clone()),
            ];
            for (k, v) in want {
                if d.setting(k).ok().flatten().is_none() && !v.is_empty() {
                    let _ = d.set_setting(k, &v);
                }
            }
        }
        app.selected_account =
            app.accounts.iter().find(|a| a.is_primary).map(|a| a.id.clone());
        if app.screenshot.is_none() {
            app.refresh_has_tokens();
        }
        app.status_line = app.build_status_line();
        if app.storage_prompt {
            // First-run chooser opens at startup: reset its fade start here.
            ui::reset_modal_anim_start(&cc.egui_ctx, ui::storage_chooser_area_id());
        }
        app
    }

    /// Re-checks the keyring once per account to know whether the periodic
    /// poll has anything to do (kept off the per-frame path).
    fn refresh_has_tokens(&mut self) {
        self.has_tokens = self.accounts.iter().any(|a| load_tokens(&a.id).is_some());
    }

    fn build_status_line(&self) -> String {
        let pending = self
            .events
            .iter()
            .filter(|e| e.deleted_at.is_none() && e.external_id.is_none())
            .count();
        let conflicts = self.conflicts.iter().filter(|c| c.expires_at > self.clock.now()).count();
        let tpl = gcalendar_i18n::tr(&self.locale, "status.line").unwrap_or_default();
        let taskbar = gcalendar_i18n::tr(
            &self.locale,
            if self.taskbar_enabled { "status.taskbar.on" } else { "status.taskbar.off" },
        )
        .unwrap_or_default();
        let policy_key = match self.sync_policy.trim().to_ascii_lowercase().as_str() {
            "manual" | "off" | "disabled" | "none" => "policy.manual",
            "incremental" => "policy.incremental",
            _ => "",
        };
        let policy = if policy_key.is_empty() {
            self.sync_policy.clone()
        } else {
            gcalendar_i18n::tr(&self.locale, policy_key).unwrap_or_else(|| self.sync_policy.clone())
        };
        gcalendar_i18n::fmt_msg(
            &tpl,
            &[
                &gcalendar_i18n::tr(&self.locale, "app.title").unwrap_or_default(),
                &gcalendar_sync::POLL_INTERVAL_SECS.to_string(),
                &gcalendar_sync::PULL_THROTTLE_SECS.to_string(),
                &format!("{:?}", &gcalendar_sync::BACKOFF[..]),
                &pending.to_string(),
                &conflicts.to_string(),
                &gcalendar_core::policy::CONFLICT_TTL_DAYS.to_string(),
                &self.snap_minutes.to_string(),
                &self.agenda_days.to_string(),
                self.display_tz.as_deref().unwrap_or("UTC"),
                &taskbar,
                &policy,
                &ui::GOOGLE_PALETTE.len().to_string(),
            ],
        )
    }

    fn scoped_account_ids(&self) -> Option<Vec<String>> {
        self.selected_account.clone().map(|a| vec![a])
    }

    /// Occurrences inside `[from, to]` for the current account/calendar scope.
    pub fn occurrences(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Vec<(Event, DateTime<Utc>)> {
        let scope = self.scoped_account_ids();
        let mut out = Vec::new();
        for ev in &self.events {
            if ev.deleted_at.is_some() {
                continue;
            }
            if let Some(ids) = &scope
                && !ids.contains(&ev.account_id)
            {
                continue;
            }
            if !self.calendars.iter().any(|c| c.id == ev.calendar_id && c.is_selected) {
                continue;
            }
            for st in gcalendar_core::expand_occurrences(ev, from, to) {
                out.push((ev.clone(), st));
            }
        }
        out.sort_by(|a, b| (a.1, &a.0.id).cmp(&(b.1, &b.0.id)));
        out
    }

    /// Wall-clock time in the display zone, honouring the 12/24 h preference.
    pub fn hm(&self, d: &DateTime<Utc>) -> String {
        let n = gcalendar_core::policy::local_naive(self.display_tz.as_deref(), d);
        let (h, m) = (n.hour(), n.minute());
        if gcalendar_i18n::prefers_24h(&self.locale) {
            format!("{h:02}:{m:02}")
        } else {
            let mer = if h >= 12 { "PM" } else { "AM" };
            let h12 = if h % 12 == 0 { 12 } else { h % 12 };
            format!("{h12}:{m:02} {mer}")
        }
    }

    fn snap(&self, v: i64) -> i64 {
        gcalendar_core::snap_minutes(v, self.snap_minutes)
    }

    // ---------------------------------------------------- NL quick-add (nlp)

    /// Live natural-language parse of the Quick Add text
    /// (`gcalendar_core::nlp`). Parsed on every render of the dialog **and
    /// again on submit** (pure string work — no state to keep in sync
    /// between frames; the receipt line and the submit prefill always agree).
    /// All-day mode is skipped: the mode itself already means "all day".
    /// `None` for empty text and for AllDay mode.
    pub fn quickadd_nlp(&self) -> Option<NlpParse> {
        if self.quickadd_mode == QuickAddMode::AllDay {
            return None;
        }
        let text = self.quickadd_text.trim();
        if text.is_empty() {
            return None;
        }
        Some(gcalendar_core::nlp::parse_quick_add(
            text,
            &self.locale,
            self.clock.now(),
            self.display_tz.as_deref().unwrap_or(""),
        ))
    }

    /// Compact parse-receipt line for the dialog (all via the `nlp.*` i18n
    /// keys): time range or all-day + date, recurrence hint, calendar hint,
    /// location hint, then any parser warnings (`nlp.warn.*` ids).
    pub fn quickadd_receipt(&self, p: &NlpParse) -> String {
        let tr = |k: &str| gcalendar_i18n::tr(&self.locale, k).unwrap_or_else(|| k.to_string());
        let mut parts: Vec<String> = Vec::new();
        let today =
            gcalendar_core::policy::local_date(self.display_tz.as_deref(), &self.clock.now());
        if p.all_day {
            let mut seg = tr("nlp.receipt.all_day");
            if let Some(s) = p.start {
                let day =
                    gcalendar_i18n::format_datetime(&self.locale, &s, gcalendar_i18n::DateFormat::Short);
                seg = format!("{seg} · {day}");
            }
            parts.push(seg);
        } else if let (Some(s), Some(e)) = (p.start, p.end) {
            let when = gcalendar_i18n::fmt_msg(
                &tr("nlp.receipt.when"),
                &[&self.hm(&s), &self.hm(&e)],
            );
            // Show the date only when the event is not on today (display zone).
            let day = gcalendar_core::policy::local_date(self.display_tz.as_deref(), &s);
            if day != today {
                let d =
                    gcalendar_i18n::format_datetime(&self.locale, &s, gcalendar_i18n::DateFormat::Short);
                parts.push(format!("{d} · {when}"));
            } else {
                parts.push(when);
            }
        }
        if let Some(h) = p.recurrence_hint {
            let phrase = match (h.freq, h.byday) {
                (RecurFreq::Daily, _) => tr("nlp.recur.daily"),
                (RecurFreq::Weekly, Some(d)) => {
                    let name = gcalendar_i18n::weekday_name(
                        &self.locale,
                        &iso_weekday_date(self.clock.now(), d),
                    );
                    gcalendar_i18n::fmt_msg(&tr("nlp.recur.weekly_on"), &[name])
                }
                (RecurFreq::Weekly, None) => tr("nlp.recur.weekly"),
            };
            let phrase = match h.count {
                Some(n) => format!(
                    "{phrase} {}",
                    gcalendar_i18n::fmt_msg(&tr("nlp.recur.count"), &[&n.to_string()])
                ),
                None => phrase,
            };
            parts.push(gcalendar_i18n::fmt_msg(&tr("nlp.receipt.repeats"), &[&phrase]));
        }
        if let Some(c) = &p.calendar_hint {
            parts.push(gcalendar_i18n::fmt_msg(&tr("nlp.receipt.calendar"), &[c]));
        }
        if let Some(l) = &p.location {
            parts.push(gcalendar_i18n::fmt_msg(&tr("nlp.receipt.location"), &[l]));
        }
        for w in &p.warnings {
            parts.push(tr(w)); // parser warnings are `nlp.warn.*` ids
        }
        parts.join(" · ")
    }

    pub fn shift(&mut self, dir: i64) {
        let n = dir.unsigned_abs();
        let fwd = dir >= 0;
        // 0.26.0 (P7): remember the pre-shift anchor so a shift that cannot
        // move it (the date-overflow fallback below) never pulses.
        let from = self.anchor;
        self.anchor = match self.view {
            ViewMode::Day | ViewMode::Agenda => {
                let d = chrono::Days::new(n);
                if fwd {
                    self.anchor.checked_add_days(d).unwrap_or(self.anchor)
                } else {
                    self.anchor.checked_sub_days(d).unwrap_or(self.anchor)
                }
            }
            ViewMode::Week => {
                let d = chrono::Days::new((7 * n).max(1));
                if fwd {
                    self.anchor.checked_add_days(d).unwrap_or(self.anchor)
                } else {
                    self.anchor.checked_sub_days(d).unwrap_or(self.anchor)
                }
            }
            ViewMode::Month => {
                let m = chrono::Months::new(n.max(1) as u32);
                if fwd {
                    self.anchor.checked_add_months(m).unwrap_or(self.anchor)
                } else {
                    self.anchor.checked_sub_months(m).unwrap_or(self.anchor)
                }
            }
        };
        // 0.26.0 (P7): date navigation slides the view stage ±22 px in the
        // travel direction (the reference design system's gm3-slide-next/prev).
        // The shared motion helper owns the timing; the Minimal/Off tiers gate
        // it (fade-soft / instant).
        if self.anchor != from {
            self.nav_dir = dir.signum() as i8;
            self.view_anim.pulse();
        }
    }

    /// 0.26.0 (P7): move the anchor to `to`, sliding the view stage in the
    /// travel direction (the reference's gm3-slide-next/prev, chosen per
    /// direction). Shared by the `T` key, the topbar Today pill and the
    /// agenda's Today-jump; a jump that lands on the current anchor never
    /// pulses — nothing moves, so nothing animates.
    fn jump_anchor(&mut self, to: NaiveDate) {
        if to == self.anchor {
            return;
        }
        self.nav_dir = nav_dir_between(self.anchor, to);
        self.view_anim.pulse();
        self.anchor = to;
    }

    /// 0.26.0 (P7): switch the calendar view with the reference's stage fade
    /// (opacity 0.72→1 over `view_ms`). A no-op when the view is already
    /// active — a repeat switch must never animate. The palette's own view
    /// switch stays instant (instant-surface rule) and does not route here.
    fn switch_view(&mut self, v: ViewMode) {
        if self.view == v {
            return;
        }
        self.view = v;
        // Fade-only: nav_dir 0 selects the fade path in `view_stage_motion`.
        self.nav_dir = 0;
        self.view_anim.pulse();
    }

    /// One offline-first cycle per account: flush the durable outbox, then
    /// pull with the stored cursor (spec §5.5 / §5.6).
    ///
    /// The network work happens on a background thread that re-opens its own
    /// handle to the store, so the window never blocks; the result is posted
    /// through `sync_rx` and applied by `poll_sync` from `update`.
    /// Explicit triggers (button / F5) bypass the pull throttle.
    pub fn start_sync(&mut self) {
        self.begin_sync(false);
    }

    /// Periodic poll entry: respects the 15 s pull throttle (spec §5.6).
    fn start_sync_auto(&mut self) -> bool {
        self.begin_sync(true)
    }

    fn begin_sync(&mut self, respect_throttle: bool) -> bool {
        if self.sync_in_flight {
            return false;
        }
        if respect_throttle
            && let Some(t) = self.last_sync_start
            && t.elapsed() < std::time::Duration::from_secs(gcalendar_sync::PULL_THROTTLE_SECS)
        {
            return false;
        }
        let Some(db_path) = self.db.as_ref().and_then(|d| d.path().map(str::to_string)) else {
            self.status_line = login_text(&self.locale, "login.no_db");
            return false;
        };
        let (cid, secret) = client_creds();
        let (tx, rx) = std::sync::mpsc::channel::<SyncOutcome>();
        self.sync_in_flight = true;
        self.last_sync_start = Some(std::time::Instant::now());
        self.last_poll = std::time::Instant::now();
        self.status_line = gcalendar_i18n::tr(&self.locale, "sync.syncing")
            .unwrap_or_else(|| "Syncing…".to_string());
        self.sync_rx = Some(rx);
        let summary_locale = self.locale.clone();
        std::thread::spawn(move || {
            let outcome = (|| -> SyncOutcome {
                let tr = |key: &str, args: &[&str]| -> String {
                    let tpl = gcalendar_i18n::tr(&summary_locale, key).unwrap_or_default();
                    gcalendar_i18n::fmt_msg(&tpl, args)
                };
                let db = match gcalendar_db::Db::open(&db_path) {
                    Ok(d) => d,
                    Err(e) => {
                        return SyncOutcome {
                            summary: tr("sync.db_error", &[&e.to_string()]),
                            pulled: false,
                            log_lines: Vec::new(),
                        };
                    }
                };
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(r) => r,
                    Err(e) => {
                        return SyncOutcome {
                            summary: tr("sync.runtime_error", &[&e.to_string()]),
                            pulled: false,
                            log_lines: Vec::new(),
                        };
                    }
                };
                let client = gcalendar_google::client::HttpGoogle::new();
                let accounts = db.list_accounts().unwrap_or_default();
                let mut done = 0usize;
                let mut oks: Vec<String> = vec![];
                let mut errs: Vec<String> = vec![];
                let engine = gcalendar_sync::SyncEngine::new(&db, &client);
                // Tick-start maintenance (spec §5.6): sweep conflict rows past
                // their 30-day retention once per cycle, before any account is
                // flushed or pulled. This is the production caller of
                // `Db::prune_conflicts` (which previously had no production
                // caller). Best-effort: a sweep failure must not abort the cycle.
                if let Err(e) = engine.prune_expired_conflicts(Utc::now()) {
                    eprintln!("gcalendar: conflict prune skipped this tick: {e}");
                }
                for a in &accounts {
                    let Some(mut tokens) = load_tokens(&a.id) else { continue };
                    // Proactive refresh (spec §5.5): if the token is expired
                    // (or inside the 30 s margin) refresh it *before* any API
                    // call, reusing the same grant the 401 path uses. Best-effort
                    // and per-account: a transient grant failure keeps the old
                    // token and lets the sync run (the reactive 401 path recovers).
                    // A *dead* grant (invalid_grant) is not swallowed — it marks
                    // this account Reauth and stops its work this pass, exactly
                    // like the 401 path.
                    match rt.block_on(engine.maybe_refresh(&a.id, &mut tokens, &cid, &secret)) {
                        Ok(_) => {}
                        Err(e) => {
                            errs.push(format!("{}: {e}", a.account_email));
                            continue;
                        }
                    }
                    let _ = rt.block_on(engine.flush_outbox(&a.id, &mut tokens, &cid, &secret));
                    match rt.block_on(engine.pull_account(&a.id, &mut tokens, &cid, &secret)) {
                        Ok(st) => {
                            save_tokens(&a.id, &tokens);
                            done += 1;
                            let when = st
                                .last_sync
                                .map(|d| {
                                    gcalendar_i18n::format_datetime(
                                        &summary_locale,
                                        &d,
                                        gcalendar_i18n::DateFormat::Short,
                                    )
                                })
                                .unwrap_or_default();
                            match st.last_error.as_deref() {
                                // 0.17.0: isolated per-calendar failures ride
                                // out as a warning line, not a bare success
                                Some(detail) => {
                                    oks.push(tr("sync.partial", &[&a.account_email, detail]));
                                }
                                None => oks.push(tr("sync.done", &[&a.account_email, &when])),
                            }
                        }
                        Err(e) => errs.push(format!("{}: {e}", a.account_email)),
                    }
                }
                let mut summary = oks.join(" · ");
                if !errs.is_empty() {
                    let failed = tr("sync.failed", &[&errs.join("; ")]);
                    summary = if summary.is_empty() {
                        failed
                    } else {
                        format!("{summary} · {failed}")
                    };
                }
                // keep a last-known-good copy next to the store (spec §5.6)
                if let Some(p) = db.path() {
                    let _ = db.backup_to(&format!("{p}.bak"));
                }
                // 0.24.0: log-window lines — the same per-account done/partial
                // texts that build `summary`, each prefixed with a short UTC
                // time, plus the failed-summary line when any account errored.
                // They ride the existing outcome channel to `poll_sync`, which
                // appends them to the ring on the main thread (no new global).
                let ts = Utc::now().format("%H:%M:%S").to_string();
                let mut log_lines: Vec<String> =
                    Vec::with_capacity(oks.len() + usize::from(!errs.is_empty()));
                for line in &oks {
                    log_lines.push(format!("{ts} {line}"));
                }
                if !errs.is_empty() {
                    let failed = tr("sync.failed", &[&errs.join("; ")]);
                    log_lines.push(format!("{ts} {failed}"));
                }
                SyncOutcome {
                    summary,
                    pulled: done > 0 || !errs.is_empty(),
                    log_lines,
                }
            })();
            let _ = tx.send(outcome);
        });
        true
    }

    /// Applies the background sync result, if the thread has posted one yet.
    fn poll_sync(&mut self) {
        let outcome = match self.sync_rx.as_ref().map(|rx| rx.try_recv()) {
            Some(Ok(o)) => o,
            Some(Err(std::sync::mpsc::TryRecvError::Empty)) => return,
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                self.sync_rx = None;
                self.sync_in_flight = false;
                self.status_line = self.build_status_line();
                return;
            }
            None => return,
        };
        self.sync_rx = None;
        self.sync_in_flight = false;
        // 0.24.0: the log window's ring buffer — the thread already built the
        // detailed lines; append them here (main thread).
        self.push_sync_log_lines(outcome.log_lines);
        if outcome.pulled {
            self.reload_from_db();
        }
        if outcome.summary.is_empty() {
            self.status_line = self.build_status_line();
        } else {
            self.status_line = outcome.summary;
        }
    }

    /// 0.24.0: append timestamped sync-log lines from the sync thread,
    /// keeping only the newest [`SYNC_LOG_CAP`] (the oldest are dropped).
    /// No-op on an empty batch (no dirty flag, no trim).
    fn push_sync_log_lines(&mut self, lines: Vec<String>) {
        if lines.is_empty() {
            return;
        }
        self.sync_log_lines.extend(lines);
        if self.sync_log_lines.len() > SYNC_LOG_CAP {
            let excess = self.sync_log_lines.len() - SYNC_LOG_CAP;
            self.sync_log_lines.drain(..excess);
        }
        self.sync_log_dirty = true;
    }

    // -------------------------------------------------- Obsidian Phase 1

    /// Persist + apply the vault settings.
    ///
    /// Validation gate (ROADMAP acceptance criterion): the path must exist and
    /// look like a vault (`.obsidian/` present) before the connector turns on
    /// — otherwise an inline error is shown and nothing is watched or parsed.
    /// The raw fields are persisted first (the drawer live-applies every other
    /// setting the same way), so an in-progress edit survives a failed gate;
    /// the *enabled* flag is re-persisted corrected when the gate rejects.
    /// Read-only contract: this never writes to the vault.
    pub fn apply_obsidian(&mut self) {
        if let Some(d) = self.db.as_ref() {
            let _ = d.set_setting(
                "obsidian_enabled",
                if self.obsidian_enabled { "1" } else { "0" },
            );
            let _ = d.set_setting("obsidian_vault_path", &self.obsidian_vault_path);
            let _ = d.set_setting("obsidian_note_folder", &self.obsidian_note_folder);
        }
        if !self.obsidian_enabled {
            self.vault_watcher = None;
            self.vault = None;
            self.vault_error = None;
            self.vault_dirty_at = None;
            return;
        }
        let path = std::path::Path::new(self.obsidian_vault_path.trim());
        if self.obsidian_vault_path.trim().is_empty() {
            self.disable_vault_with_error("obsidian.err_no_path");
            return;
        }
        match gcalendar_obsidian::validate_vault(path) {
            Ok(()) => {}
            Err(err) => {
                let key = match err {
                    gcalendar_obsidian::VaultGuardError::PathMissing => "obsidian.err_not_found",
                    gcalendar_obsidian::VaultGuardError::NotADirectory => "obsidian.err_not_dir",
                    gcalendar_obsidian::VaultGuardError::NotAVault => "obsidian.err_not_vault",
                };
                self.disable_vault_with_error(key);
                return;
            }
        }
        self.vault_error = None;
        // Watch root: the note folder when set, else the vault root (that is
        // where the daily notes live in both configurations).
        let vault_path = path.to_path_buf();
        let note_folder = self.obsidian_note_folder.trim();
        let watch_root = if note_folder.is_empty() {
            vault_path.clone()
        } else {
            vault_path.join(note_folder)
        };
        // Best-effort watch: when it cannot start (permissions, watch limits)
        // the connector still works via the boot scan + the Rescan button.
        self.vault_watcher =
            gcalendar_obsidian::VaultWatcher::start(std::slice::from_ref(&watch_root)).ok();
        self.rescan_vault();
    }

    /// Tear the connector down with an inline error (the enable gate rejected
    /// the path — the checkbox stays off until the path is fixed again).
    fn disable_vault_with_error(&mut self, key: &'static str) {
        self.obsidian_enabled = false;
        if let Some(d) = self.db.as_ref() {
            let _ = d.set_setting("obsidian_enabled", "0");
        }
        self.vault_error = Some(key);
        self.vault_watcher = None;
        self.vault = None;
        self.vault_dirty_at = None;
    }

    /// Re-read the vault from disk into [`GCalendarApp::vault`] (display-only;
    /// never writes to the vault). Called at boot, on apply, on Rescan and on
    /// watcher ticks.
    pub fn rescan_vault(&mut self) {
        if !self.obsidian_enabled {
            return;
        }
        let path = std::path::Path::new(self.obsidian_vault_path.trim());
        let note_folder = self.obsidian_note_folder.trim();
        let folder = if note_folder.is_empty() {
            None
        } else {
            Some(note_folder)
        };
        let today =
            gcalendar_core::policy::local_date(self.display_tz.as_deref(), &self.clock.now());
        match gcalendar_obsidian::scan_vault(path, folder, today) {
            Ok(snapshot) => {
                self.vault = Some(snapshot);
                self.vault_error = None;
            }
            Err(err) => {
                self.vault = None;
                self.vault_error = Some(match err {
                    gcalendar_obsidian::VaultGuardError::PathMissing => "obsidian.err_not_found",
                    gcalendar_obsidian::VaultGuardError::NotADirectory => "obsidian.err_not_dir",
                    gcalendar_obsidian::VaultGuardError::NotAVault => "obsidian.err_not_vault",
                });
            }
        }
    }

    /// Obsidian Phase 1: drain the FS watcher (debounced) and rescan once the
    /// vault goes quiet for [`VAULT_DEBOUNCE_MS`]. While a watch is up the UI
    /// wakes once per second so note changes surface without user input (the
    /// agenda view otherwise never repaints on its own).
    fn poll_vault(&mut self, ctx: &egui::Context) {
        if self.vault_watcher.is_none() {
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        let mut dirty = false;
        if let Some(watcher) = self.vault_watcher.as_ref() {
            dirty = watcher.drain();
        }
        if dirty {
            self.vault_dirty_at = Some(std::time::Instant::now());
        }
        if let Some(at) = self.vault_dirty_at
            && at.elapsed().as_millis() >= VAULT_DEBOUNCE_MS
        {
            self.vault_dirty_at = None;
            self.rescan_vault();
            ctx.request_repaint();
        }
    }

    /// Periodic poll (spec §5.6): every `POLL_INTERVAL_SECS`, skipped in
    /// screenshot mode, when no account has tokens, or when the sync policy
    /// is manual-only.
    fn auto_sync_enabled(&self) -> bool {
        let p = self.sync_policy.trim().to_ascii_lowercase();
        !matches!(p.as_str(), "manual" | "off" | "disabled" | "none")
    }

    fn maybe_auto_sync(&mut self, ctx: &egui::Context) {
        if self.screenshot.is_some() {
            return;
        }
        if self.sync_in_flight {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
            return;
        }
        if !self.has_tokens || !self.auto_sync_enabled() {
            return;
        }
        if self.db.as_ref().and_then(|d| d.path()).is_none() {
            return;
        }
        let interval = std::time::Duration::from_secs(gcalendar_sync::POLL_INTERVAL_SECS);
        let throttle = std::time::Duration::from_secs(gcalendar_sync::PULL_THROTTLE_SECS);
        let elapsed = self.last_poll.elapsed();
        if elapsed >= interval {
            if self.start_sync_auto() {
                ctx.request_repaint_after(std::time::Duration::from_millis(250));
            } else {
                // throttled: wake up once the 15 s window since the last start has passed
                let wait = self
                    .last_sync_start
                    .map(|t| throttle.saturating_sub(t.elapsed()))
                    .unwrap_or_default()
                    .max(std::time::Duration::from_millis(250));
                ctx.request_repaint_after(wait);
            }
        } else {
            ctx.request_repaint_after(interval - elapsed);
        }
    }

    /// Task D6/N29 (full 24 h grid + now-line): two jobs, both scoped to the
    /// week/day views.
    ///
    /// 1. **Scroll-to-now on view open**: the view or the anchor day changing
    ///    (any path — palette, keys, header chevrons, mini-month) sets
    ///    `grid_scroll_pending`, consumed once by the next `time_grid` frame
    ///    (which turns it into the `now − 2 h` scroll offset). Mirroring
    ///    `view`/`anchor` here keeps every change path covered; the `None`
    ///    initial mirrors make the very first pass request the boot scroll.
    ///    0.30.0 (P25): a pure Day↔Week switch (anchor unchanged) skips the
    ///    jump so the grid keeps its scroll offset.
    /// 2. **Now-line repaint cadence**: the existing refreshes are far too
    ///    coarse for a clock line (sync poll 180 s, reminder tick 30 s), so
    ///    while a week/day view is on screen the UI wakes once per second —
    ///    the only consumer is the now-line/label. Month and agenda views
    ///    never repaint for it. Screenshot mode skips the repaint wake-up
    ///    (its capture loop already repaints every frame); the scroll-to-now
    ///    itself applies in every mode, captures included — the now-line is
    ///    clock-driven there anyway.
    fn track_grid_scroll(&mut self, ctx: &egui::Context) {
        if self.seen_view != Some(self.view) || self.seen_anchor != Some(self.anchor) {
            // 0.30.0 (P25): read the OLD values first — a pure Day↔Week
            // switch (anchor unchanged, both sides day/week views) keeps the
            // grid's scroll offset; only boot (seen_* is None) and an
            // anchor/date change jump to the now-line.
            let pure_view_switch = self.seen_view.is_some()
                && matches!(
                    self.seen_view,
                    Some(ViewMode::Day) | Some(ViewMode::Week)
                )
                && self.seen_anchor == Some(self.anchor);
            self.seen_view = Some(self.view);
            self.seen_anchor = Some(self.anchor);
            if matches!(self.view, ViewMode::Week | ViewMode::Day) {
                self.grid_scroll_pending = !pure_view_switch;
            }
            // Close month overflow popover on view or anchor change (task D17)
            self.month_overflow = None;
        }
        if self.screenshot.is_none() && matches!(self.view, ViewMode::Week | ViewMode::Day) {
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
    }

    /// OAuth sign-in (spec §5.5): PKCE + S256, loopback redirect. The browser
    /// wait happens on a background thread so the window never blocks; the
    /// result is posted through `login_rx` and applied in `update`.
    pub fn start_login(&mut self, ctx: &egui::Context) {
        if self.login_in_flight {
            return;
        }
        let Some(db) = self.db.as_ref() else {
            self.status_line = login_text(&self.locale, "login.no_db");
            return;
        };
        let locale = self.locale.clone();
        // Localized, formatted sign-in message (catalog template + args).
        let tf = move |key: &str, args: &[&str]| -> String {
            let tpl = gcalendar_i18n::tr(&locale, key)
                .unwrap_or_else(|| login_text(&locale, key));
            gcalendar_i18n::fmt_msg(&tpl, args)
        };
        let (cid, secret) = client_creds();
        if cid == gcalendar_google::auth::CLIENT_ID_PLACEHOLDER {
            self.status_line = tf("login.needs_creds", &[]);
            // task B7: nothing configured anywhere — open the in-app
            // credentials wizard right next to the login path.
            self.open_oauth_wizard(ctx);
            return;
        }
        // Ephemeral loopback port (RFC 8252 §7.3): bind 0, hand the number to
        // the authorize URL, wait for the redirect on the background thread.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .ok()
            .and_then(|l| l.local_addr().ok())
            .and_then(|a| Some(a.port()));
        let Some(port) = port else {
            self.status_line = tf("login.no_port", &[]);
            return;
        };
        let pkce = gcalendar_google::auth::Pkce::new();
        let state = gcalendar_google::auth::make_state();
        let url = gcalendar_google::auth::build_authorize_url(&cid, port, &pkce, &state);
        open_browser(&url);

        self.login_in_flight = true;
        self.status_line = tf("login.waiting", &[]);
        let db_path = db.path().map(|p| p.to_string());
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            let msg = match gcalendar_google::auth::wait_loopback(port, 5 * 60_000) {
                // The consent screen bounced us back with a rejection.
                // `access_denied` is the one the user actually sees when the
                // OAuth client is in Testing status and the signed-in account
                // is not a registered test user — give the fix steps.
                Some(r) if r.error.as_deref() == Some("access_denied") => {
                    tf("login.access_denied", &[])
                }
                Some(r) if r.error.is_some() => {
                    tf("login.oauth_error", &[r.error.as_deref().unwrap_or("unknown")])
                }
                Some(r) if r.code.is_some() && r.state.as_deref() == Some(state.as_str()) => {
                    let code = r.code.clone().unwrap();
                    match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                        Ok(rt) => {
                            // 0.23.0: the shared client builder — rustls +
                            // the process-wide proxy setting, so sign-in
                            // routes through the configured proxy too.
                            let http = gcalendar_google::client::http_client();
                            let (email, name, tokens) =
                                match rt.block_on(
                                    gcalendar_google::auth::exchange_code(
                                        &http, &cid, &secret, &code, &pkce.verifier, port,
                                    ),
                                ) {
                                Ok(tok) => {
                                    let (email, name) = rt
                                        .block_on(
                                            gcalendar_google::auth::fetch_userinfo(
                                                &http, &tok.access_token,
                                            ),
                                        )
                                        .unwrap_or_default();
                                    (email, name, tok)
                                }
                                Err(e) => {
                                    let msg = tf("login.exchange_failed", &[&e.to_string()]);
                                    tx.send(msg).ok();
                                    return;
                                }
                            };
                            if email.is_empty() {
                                tf("login.userinfo_failed", &[&format!("{name:?}")])
                            } else {
                                match login_upsert_account(
                                    db_path.as_deref(),
                                    &email,
                                    name,
                                    &tokens,
                                ) {
                                    Some(id) => {
                                        if save_tokens(&id, &tokens) {
                                            tf("login.ok", &[&email])
                                        } else {
                                            // Row created but the keyring write failed:
                                            // the tokens are lost, so this must not read
                                            // as plain success. The dedicated catalog
                                            // message tells the user to sign in again.
                                            tf("login.keyring_failed", &[&email])
                                        }
                                    }
                                    None => tf("login.store_busy", &[&email]),
                                }
                            }
                        }
                        Err(e) => tf("sync.runtime_error", &[&e.to_string()]),
                    }
                }
                Some(r) => tf(
                    "login.csrf",
                    &[&state, &r.state.clone().unwrap_or_default()],
                ),
                None => tf("login.timeout", &[]),
            };
            let _ = tx.send(msg);
        });
        self.login_rx = Some(rx);
    }

    /// Applies the OAuth thread's result, if it has posted one yet.
    fn poll_login(&mut self) {
        let Some(rx) = &self.login_rx else { return };
        match rx.try_recv() {
            Ok(msg) => {
                self.login_rx = None;
                self.login_in_flight = false;
                let ok_tpl = login_text(&self.locale, "login.ok");
                let ok_prefix = ok_tpl.split("{}").next().unwrap_or("").trim();
                if !ok_prefix.is_empty() && msg.starts_with(ok_prefix) {
                    let email = msg[ok_prefix.len()..].trim().to_string();
                    let id = self
                        .accounts
                        .iter()
                        .find(|a| a.account_email == email)
                        .map(|a| a.id.clone());
                    self.reload_from_db();
                    self.refresh_has_tokens();
                    self.selected_account = id;
                    // task D28: if the wizard that started this login is still
                    // open, flip its Connect pill to the "connected" state.
                    if let Some(wiz) = self.oauth_wizard.as_mut() {
                        wiz.connected = true;
                    }
                }
                self.status_line = msg;
            }
            _ => {}
        }
    }

    /// Opens the client-credentials wizard (task B7) with a fresh snapshot:
    /// the keyring is read once here (never per frame), the draft starts
    /// empty, and the env flag drives the "stored from environment" hint.
    fn open_oauth_wizard(&mut self, ctx: &egui::Context) {
        if self.oauth_wizard.is_some() {
            return;
        }
        ui::reset_modal_anim_start(ctx, oauth_wizard_area_id());
        self.oauth_wizard = Some(OAuthWizard {
            id_draft: String::new(),
            secret_draft: String::new(),
            stored: gcalendar_google::auth::load_keyring_client(),
            from_env: gcalendar_google::auth::env_client().is_some(),
            test_rx: None,
            test_msg: None,
            connected: false,
            id_field_rect: None,
            secret_field_rect: None,
        });
    }

    /// Dry-runs the client credentials against the token endpoint with a
    /// dummy code (task B7): Google must answer `invalid_grant` — which
    /// proves the *client* is accepted (an unknown client answers
    /// `invalid_client`/`unauthorized_client` instead). Runs off the UI
    /// thread; the result is posted back and applied by `poll_oauth_test`.
    /// Tests what sign-in would actually use: the typed draft when an id is
    /// present, else the resolved keyring → env credentials.
    fn start_oauth_test(&mut self) {
        let Some(wiz) = self.oauth_wizard.as_mut() else { return };
        if wiz.test_rx.is_some() {
            return; // one dry run at a time
        }
        let locale = self.locale.clone();
        let draft = wiz.id_draft.trim().to_string();
        let creds = if draft.is_empty() {
            gcalendar_google::auth::client_credentials()
        } else {
            Some(gcalendar_native::OAuthClientCreds {
                client_id: draft,
                client_secret: wiz.secret_draft.trim().to_string(),
            })
        };
        let Some(creds) = creds else {
            let tpl = gcalendar_i18n::tr(&locale, "oauth.missing").unwrap_or_default();
            wiz.test_msg = Some(tpl);
            return;
        };
        let (tx, rx) = std::sync::mpsc::channel::<String>();
        wiz.test_rx = Some(rx);
        std::thread::spawn(move || {
            let tr = |key: &str, args: &[&str]| -> String {
                let tpl = gcalendar_i18n::tr(&locale, key).unwrap_or_default();
                gcalendar_i18n::fmt_msg(&tpl, args)
            };
            let msg = (|| -> String {
                let Ok(rt) =
                    tokio::runtime::Builder::new_current_thread().enable_all().build()
                else {
                    return tr("oauth.test_failed", &[]);
                };
                // 0.23.0: shared client builder — the credentials dry-run
                // honours the process-wide proxy setting like real traffic.
                let http = gcalendar_google::client::http_client();
                let result = rt.block_on(async {
                    let resp = http
                        .post(gcalendar_google::client::TOKEN_URL)
                        .form(&[
                            ("grant_type", "authorization_code"),
                            ("code", "gcalendar-dry-run"),
                            ("client_id", creds.client_id.as_str()),
                            ("client_secret", creds.client_secret.as_str()),
                        ])
                        .send()
                        .await
                        .map_err(|e| e.to_string());
                    match resp {
                        Ok(resp) => {
                            let status = resp.status().as_u16();
                            let body =
                                resp.json::<serde_json::Value>().await.unwrap_or_default();
                            Ok::<(u16, serde_json::Value), String>((status, body))
                        }
                        Err(e) => Err(e),
                    }
                });
                match result {
                    Err(e) => tr("oauth.test_failed", &[&e]),
                    Ok((status, body)) => {
                        let err = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
                        if err == "invalid_grant" {
                            tr("oauth.test_ok", &[])
                        } else if err.is_empty() {
                            tr("oauth.test_failed", &[&format!("HTTP {status}")])
                        } else {
                            tr("oauth.test_failed", &[err])
                        }
                    }
                }
            })();
            let _ = tx.send(msg);
        });
    }

    /// Applies the dry-run test result, if the thread has posted one yet.
    fn poll_oauth_test(&mut self) {
        let mut done: Option<String> = None;
        if let Some(wiz) = self.oauth_wizard.as_mut()
            && let Some(rx) = wiz.test_rx.as_ref()
        {
            match rx.try_recv() {
                Ok(msg) => {
                    done = Some(msg);
                    wiz.test_rx = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => wiz.test_rx = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            if let Some(msg) = &done {
                wiz.test_msg = Some(msg.clone());
            }
        }
        if let Some(msg) = done {
            self.status_line = msg;
        }
    }

    /// Re-read the snapshot from the store (after an account action).
    pub fn reload_from_db(&mut self) {
        let (accounts, calendars, events, task_lists, tasks, conflicts, sync_issues) =
            match self.db.as_ref() {
            Some(db) => {
                let task_lists = db.list_task_lists(None).unwrap_or_default();
                let tasks = task_lists
                    .iter()
                    .flat_map(|tl| db.list_tasks(&tl.id).unwrap_or_default())
                    .collect();
                (
                    db.list_accounts().unwrap_or_default(),
                    db.list_calendars(None).unwrap_or_default(),
                    db.list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
                        .unwrap_or_default(),
                task_lists,
                    tasks,
                    db.list_conflicts(None).unwrap_or_default(),
                    db.list_sync_issues(None).unwrap_or_default(),
                )
            }
            None => return,
        };
        let accounts_changed = accounts.len() != self.accounts.len()
            || accounts.iter().zip(self.accounts.iter()).any(|(a, b)| a.id != b.id);
        self.accounts = accounts;
        self.calendars = calendars;
        self.events = events;
        self.task_lists = task_lists;
        self.tasks = tasks;
        self.conflicts = conflicts;
        self.sync_issues = sync_issues;
        // 0.35.0 (P35): reload the sync-stored free/busy ranges (settings kv
        // rows `busy:<calendar_id>` for freeBusyReader calendars).
        self.busy_ranges = match self.db.as_ref() {
            Some(db) => Self::load_busy_ranges(db, &self.calendars),
            None => Vec::new(),
        };
        // The palette's cached FTS results may now be stale.
        self.palette_hits = None;
        // 0.4.1: keep the conflicts-panel view in step with the fresh rows.
        self.refresh_conflict_summaries();
        if accounts_changed && self.screenshot.is_none() {
            self.refresh_has_tokens();
        }
        self.status_line = self.build_status_line();
    }

    /// 0.35.0 (P35): read the free/busy ranges stored by the sync engine —
    /// the settings kv rows `busy:<calendar_id>` (JSON `[["ISO","ISO"], …]`)
    /// for calendars with the freeBusyReader access role. Unparseable rows
    /// are skipped silently; non-freeBusyReader calendars are ignored.
    fn load_busy_ranges(
        db: &gcalendar_db::Db,
        calendars: &[Calendar],
    ) -> Vec<(String, DateTime<Utc>, DateTime<Utc>)> {
        let mut out = Vec::new();
        for cal in calendars {
            let is_fb = db
                .calendar_access_role(&cal.id)
                .ok()
                .flatten()
                .as_deref()
                == Some("freeBusyReader");
            if !is_fb {
                continue;
            }
            let Ok(Some(v)) = db.setting(&format!("busy:{}", cal.id)) else {
                continue;
            };
            let Ok(pairs) = serde_json::from_str::<Vec<(String, String)>>(&v) else {
                continue;
            };
            for (s, e) in pairs {
                let s = chrono::DateTime::parse_from_rfc3339(&s)
                    .map(|d| d.with_timezone(&Utc))
                    .ok();
                let e = chrono::DateTime::parse_from_rfc3339(&e)
                    .map(|d| d.with_timezone(&Utc))
                    .ok();
                if let (Some(s), Some(e)) = (s, e) {
                    out.push((cal.id.clone(), s, e));
                }
            }
        }
        out
    }

    /// The palette's FTS hits for the current query + account scope, cached so
    /// the window doesn't re-run the query every frame while it is open.
    /// `None` scope means "all accounts" (matches `selected_account == None`).
    /// 0.4.0: the FTS results are post-filtered through the active
    /// [`SearchFilter`] (pure core half; the db hit-view adapter carries
    /// calendar/time/colour into it). The FTS cache stays keyed on
    /// (query, account) — the filter is applied on top, so chip clicks never
    /// re-query the store.
    fn palette_hits_current(&mut self) -> Vec<gcalendar_db::SearchHit> {
        let scope = self.selected_account.clone();
        let q = self.palette_query.clone();
        if let Some((cq, cs, chits)) = self.palette_hits.as_ref() {
            if cq == &q && cs == &scope {
                return filter_hits(chits, &self.search_filter, gcalendar_db::search_hit_view);
            }
        }
        let hits = self
            .db
            .as_ref()
            .map(|db| db.search_all(&q, scope.as_deref(), 20).unwrap_or_default())
            .unwrap_or_default();
        self.palette_hits = Some((q, scope, hits.clone()));
        filter_hits(&hits, &self.search_filter, gcalendar_db::search_hit_view)
    }

    /// 0.4.0: refresh the in-memory saved-search list from the store
    /// (best-effort — without a store the in-memory rows are kept; the
    /// palette's Save/Delete handlers re-run this after each mutation).
    pub fn reload_saved_searches(&mut self) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        self.saved_searches = db.list_saved_searches().unwrap_or_default();
    }

    /// 0.28.0 (P16): open the search dropdown, stamping the entry-animation
    /// clock (`palette_open_at`) on the closed→open transition. The reload
    /// keeps the saved-search list in sync with the store.
    pub fn open_palette(&mut self) {
        if !self.palette_open {
            self.palette_open_at = std::time::Instant::now();
        }
        self.palette_open = true;
        self.reload_saved_searches();
    }

    /// 0.4.0: persist the current (query, filter) as a saved search named
    /// after the query, then refresh the list. No store = no-op.
    pub fn save_current_search(&mut self) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        let filter_json = serde_json::to_string(&self.search_filter).unwrap_or_default();
        if db
            .add_saved_search(
                &self.palette_query.trim(),
                &self.palette_query,
                &filter_json,
            )
            .is_ok()
        {
            self.reload_saved_searches();
        }
    }

    /// 0.4.0: drop a saved search by id and refresh the list.
    pub fn remove_saved_search(&mut self, id: &str) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        if db.delete_saved_search(id).is_ok() {
            self.reload_saved_searches();
        }
    }

    /// 0.4.0: reload a saved search's (query, filter) into the palette.
    /// Malformed filter JSON falls back to the empty (pass-through) filter.
    pub fn apply_saved_search(&mut self, row: &gcalendar_db::SavedSearch) {
        self.palette_query = row.query.clone();
        self.search_filter = serde_json::from_str(&row.filter_json).unwrap_or_default();
        self.palette_hits = None;
    }

    /// 0.5.1: refresh the in-memory event-template list from the store
    /// (best-effort — mirrors [`GCalendarApp::reload_saved_searches`]; the
    /// Quick Add popover reloads on every open).
    pub fn reload_event_templates(&mut self) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        self.event_templates = db.list_event_templates().unwrap_or_default();
    }

    /// 0.5.1: snapshot the current Quick Add form as a named template:
    /// title/description/location, the `[start, end)` duration in minutes
    /// (30-min default when the draft has no range yet), the calendar
    /// settings' colour/calendar id, the recurrence rule and the custom
    /// reminders (calendar defaults are stored as `None`). Persists through
    /// the store and refreshes the list; a blank name is refused.
    pub fn save_current_event_template(&mut self, name: &str) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        let Some(draft) = self.quickadd_draft.as_ref() else {
            return;
        };
        if name.trim().is_empty() {
            return;
        }
        let duration = match (draft.schedule.start, draft.schedule.end) {
            (Some(s), Some(e)) => (e - s).num_minutes().max(0),
            _ => 30,
        };
        let reminders_json = if draft.calendar_settings.reminders_use_default {
            None
        } else {
            serde_json::to_string(&draft.calendar_settings.reminders_custom).ok()
        };
        let t = gcalendar_core::templates::EventTemplate {
            id: String::new(),
            name: name.trim().to_string(),
            title: draft.title.clone(),
            description: draft.description.clone(),
            location: draft.location.clone(),
            duration_minutes: duration,
            color_id: draft.calendar_settings.color_id,
            calendar_id: draft.calendar_settings.calendar_id.clone(),
            recurrence: draft.schedule.rrule.clone(),
            reminders_json,
        };
        if db.add_event_template(&t).is_ok() {
            self.reload_event_templates();
            self.quickadd_template_name.clear();
        }
    }

    /// 0.13.0: save an existing event as a reusable template (the detail
    /// panel's "Save as template" action). The pure snapshot lives in
    /// [`gcalendar_core::templates::template_from_event`]: title,
    /// description, location, the event's own duration, colour, calendar id,
    /// recurrence rule and its custom reminders (`None` = calendar defaults).
    /// Persists through the store, refreshes the list and reports through
    /// `status_line`; a blank name is refused (no row, status unchanged).
    pub fn save_event_as_template(&mut self, ev: &Event, name: &str) -> bool {
        let Some(t) = gcalendar_core::templates::template_from_event(ev, name) else {
            return false;
        };
        let Some(db) = self.db.as_ref() else {
            return false;
        };
        if db.add_event_template(&t).is_err() {
            return false;
        }
        self.reload_event_templates();
        let tpl = gcalendar_i18n::tr(&self.locale, "templates.saved").unwrap_or_default();
        // templates.saved carries no {} placeholder in any locale, so the
        // name is always appended via the join (0.18.0 housekeeping: the
        // old `line == tpl` comparison was ceremony around that fact).
        self.status_line = gcalendar_i18n::fmt_msg("{} — {}", &[&tpl, &t.name]);
        true
    }

    /// 0.5.1: drop a template by id and refresh the list (no-op without a
    /// store or for an unknown id).
    pub fn remove_event_template(&mut self, id: &str) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        if db.delete_event_template(id).is_ok() {
            self.reload_event_templates();
        }
    }

    /// 0.15.0: put a deleted template back under its own id (the undo
    /// revert of the template-delete toast) and refresh the list so the
    /// Quick Add Templates row shows it again. No-op without a store or on
    /// a failed upsert.
    pub fn restore_event_template(&mut self, t: &gcalendar_core::templates::EventTemplate) {
        let Some(db) = self.db.as_ref() else {
            return;
        };
        if db.upsert_event_template(t).is_ok() {
            self.reload_event_templates();
        }
    }

    /// 0.5.1: prefill the open Quick Add draft from a saved template. The
    /// pure half is [`gcalendar_core::templates::apply_template`]; the
    /// start anchors on the draft's current start (the grid prefill, or
    /// now) and the stored duration recomputes the end. Malformed
    /// reminder JSON falls back to the calendar defaults.
    pub fn apply_event_template(&mut self, row: &gcalendar_core::templates::EventTemplate) {
        let Some(draft) = self.quickadd_draft.as_mut() else {
            return;
        };
        let start = draft.schedule.start.unwrap_or_else(Utc::now);
        let p = gcalendar_core::templates::apply_template(row, start);
        draft.title = p.title;
        draft.description = p.description;
        draft.location = p.location;
        draft.schedule.start = Some(p.start);
        draft.schedule.end = Some(p.end);
        draft.schedule.rrule = p.recurrence;
        draft.calendar_settings.color_id = p.color_id;
        draft.calendar_settings.calendar_id = p.calendar_id;
        draft.calendar_settings.reminders_use_default = p.reminders_json.is_none();
        draft.calendar_settings.reminders_custom = p
            .reminders_json
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
    }

    /// Human-readable current data folder (sidebar / status line).
    pub fn data_dir_label(&self) -> String {
        self.data_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "—".to_string())
    }

    /// Opens the "where should data live?" chooser (first run, or on demand).
    pub fn open_storage_prompt(&mut self, ctx: &egui::Context) {
        self.storage_prompt = true;
        ui::reset_modal_anim_start(ctx, ui::storage_chooser_area_id());
    }

    /// Applies the highlighted location: checks the folder is writable, copies
    /// an existing store over when moving, remembers the choice in the
    /// bootstrap pointer and reloads the snapshot from the new store.
    pub fn confirm_storage_choice(&mut self) {
        let loc = self.storage_pending;
        let Some(dir) = loc.dir() else {
            let warn = gcalendar_i18n::tr(&self.locale, "storage.warning").unwrap_or_default();
            let location_key = match loc {
                DataLocation::GlobalAppData => "storage.option.global",
                DataLocation::UserAppData => "storage.option.user",
                DataLocation::Portable => "storage.option.portable",
            };
            let location = gcalendar_i18n::tr(&self.locale, location_key).unwrap_or_default();
            let current = gcalendar_i18n::tr(&self.locale, "storage.current").unwrap_or_default();
            let label = gcalendar_i18n::fmt_msg(&current, &[&location]);
            self.status_line = gcalendar_i18n::fmt_msg(&warn, &[&label]);
            return;
        };
        if let Err(e) = storage::prepare(&dir) {
            let warn = gcalendar_i18n::tr(&self.locale, "storage.warning").unwrap_or_default();
            self.status_line = gcalendar_i18n::fmt_msg(&warn, &[&e]);
            return;
        }
        let moving = self.data_dir.as_ref().map_or(false, |old| old != dir.as_path());
        if moving {
            if let Err(e) = storage::migrate(self.data_dir.as_ref().unwrap(), dir.as_path()) {
                let tpl =
                    gcalendar_i18n::tr(&self.locale, "storage.move_failed").unwrap_or_default();
                self.status_line = gcalendar_i18n::fmt_msg(&tpl, &[&e]);
                return;
            }
        }
        let pointer = storage::Pointer {
            location: loc.key().to_string(),
            path: loc
                .db_path()
                .unwrap_or_else(|| dir.join("gcalendar.db"))
                .display()
                .to_string(),
        };
        if storage::save_pointer(&pointer).is_err() {
            // Not fatal: the next start simply asks again.
        }
        let now = SystemClock.now();
        let demo = || {
            (
                demo_accounts(),
                demo_calendars(),
                demo_events(),
                demo_task_lists(),
                demo_tasks(),
                demo_conflicts(&now),
            )
        };
        let (db, accounts, calendars, events, task_lists, tasks, conflicts) =
            match load_persisted(dir.as_path()) {
                Some(p) => p,
                None => {
                    let fresh = open_fresh(dir.as_path()).map(|d| {
                        seed(&d);
                        d
                    });
                    let (a, c, e, tl, t, cf) = demo();
                    (fresh, a, c, e, tl, t, cf)
                }
            };
        self.data_dir = Some(dir);
        self.db = db;
        self.accounts = accounts;
        self.calendars = calendars;
        self.events = events;
        self.task_lists = task_lists;
        self.tasks = tasks;
        self.conflicts = conflicts;
        self.refresh_conflict_summaries();
        self.sync_issues = self
            .db
            .as_ref()
            .map(|d| d.list_sync_issues(None).unwrap_or_default())
            .unwrap_or_default();
        self.selected = None;
        self.selected_occurrence = None;
        self.selected_account =
            self.accounts.iter().find(|a| a.is_primary).map(|a| a.id.clone());
        self.load_settings();
        self.storage_prompt = false;
        self.refresh_has_tokens();
        if moving {
            let tpl = gcalendar_i18n::tr(&self.locale, "storage.moved").unwrap_or_default();
            self.status_line = gcalendar_i18n::fmt_msg(&tpl, &[&self.data_dir_label()]);
        } else {
            self.status_line = self.build_status_line();
        }
    }

    /// Re-reads the §5.4 settings keys from the current store.
    fn load_settings(&mut self) {
        let Some(db) = self.db.as_ref() else { return };
        if let Ok(Some(v)) = db.setting("ui_locale") {
            self.locale = gcalendar_i18n::resolve_locale(Some(&v));
        }
        if let Ok(Some(v)) = db.setting("display_timezone") {
            if !v.is_empty() {
                self.display_tz = Some(v);
            }
        }
        if let Ok(Some(v)) = db.setting("default_account_id") {
            if !v.is_empty() {
                self.default_account_id = Some(v);
            }
        }
        if let Ok(Some(v)) = db.setting("taskbar_enabled") {
            self.taskbar_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Ok(Some(v)) = db.setting("reminders_enabled") {
            self.reminders_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Ok(Some(v)) = db.setting("sync_policy") {
            if !v.is_empty() {
                self.sync_policy = v;
            }
        }
        // 0.23.0: the network proxy row follows the store. The drawer field
        // binds to `proxy_draft` (a mirror), so loading resets both; the
        // value is also recorded process-wide so every Google-bound client
        // (HttpGoogle + the bare OAuth clients) picks the route up. Empty =
        // direct connection. A missing row or a read error ALSO resets —
        // `confirm_storage_choice` may have just switched to a fresh store,
        // and a stale route must not survive that switch. The row is only
        // ever written with a validated value (the drawer's live-commit
        // gate), but an unparseable value degrades safely: the client build
        // logs and talks direct.
        let proxy = db.setting("proxy_url").ok().flatten().unwrap_or_default();
        self.proxy_url = proxy.clone();
        self.proxy_draft = proxy.clone();
        gcalendar_google::client::set_http_proxy(if proxy.trim().is_empty() {
            None
        } else {
            Some(proxy)
        });
        // 0.24.0: the log-window row follows the store (the boolean-toggle
        // pattern of `taskbar_enabled` / `reminders_enabled`: a missing row
        // keeps the current value).
        if let Ok(Some(v)) = db.setting("log_window") {
            self.log_window = v == "1" || v.eq_ignore_ascii_case("true");
        }
        // Obsidian Phase 1: the vault connector rows follow the store.
        if let Ok(Some(v)) = db.setting("obsidian_enabled") {
            self.obsidian_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Ok(Some(v)) = db.setting("obsidian_vault_path") {
            self.obsidian_vault_path = v;
        }
        if let Ok(Some(v)) = db.setting("obsidian_note_folder") {
            self.obsidian_note_folder = v;
        }
        if self.obsidian_enabled {
            self.apply_obsidian();
        }
        self.anchor = gcalendar_core::policy::local_date(self.display_tz.as_deref(), &self.clock.now());
    }

    /// Persists a locally added event and queues its `insert` op, so Quick Add
    /// works offline and is flushed on the next sync (spec §5.6 outbox).
    /// 0.12.0: the payload is built by [`event_insert_op_payload`] — full
    /// fidelity (recurrence lines, attendees, organizer, conference data),
    /// so the 0.10.0 duplicate path reaches Google without drift.
    pub fn persist_event(&mut self, e: &Event) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_event(e).is_err() {
            return;
        }
        // The outbox is a Google-only queue: local accounts (e.g. an .ics
        // import into a local calendar) must never queue a Google insert.
        let is_google = self
            .accounts
            .iter()
            .find(|a| a.id == e.account_id)
            .is_none_or(|a| a.provider.eq_ignore_ascii_case("google"));
        if !is_google {
            return;
        }
        let payload = event_insert_op_payload(e);
        let key = format!("op-{}", e.id);
        let _ = db.enqueue(
            &e.account_id,
            "event",
            &e.id,
            "insert",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
    }

    /// "Export current range (.ics)" (header menu): materialises every
    /// occurrence in the visible window as a single VEVENT each — the range
    /// form of the export (a master-form export would re-import the whole
    /// series). Masters are deduplicated by id before expansion so each
    /// occurrence is written exactly once. The file lands next to the store
    /// when there is one, else in the system temp dir; the path is shown in
    /// the status line.
    pub fn export_ics_range(&mut self) {
        let (from, to) = ui::range(self);
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let events: Vec<Event> = self
            .occurrences(from, to)
            .into_iter()
            .filter(|(ev, _)| seen.insert(ev.id.clone()))
            .map(|(ev, _)| ev)
            .collect();
        // 0.11.0: resolve colours against the effective palette (preset
        // slots + user-defined custom colours) so exported files carry the
        // same colour the grid shows.
        let palette = ui::effective_event_palette(self);
        let doc = gcalendar_core::export_ics_expanded_with_palette(&events, from, to, &palette);
        let dir = self.data_dir.clone().unwrap_or_else(std::env::temp_dir);
        let file = dir.join(format!("gcalendar-{}.ics", from.format("%Y-%m-%d")));
        self.status_line = match std::fs::write(&file, doc) {
            Ok(()) => format!(
                "{} · {}",
                gcalendar_i18n::tr(&self.locale, "ics.export_range").unwrap_or_default(),
                file.to_string_lossy()
            ),
            Err(e) => gcalendar_i18n::fmt_msg(
                &gcalendar_i18n::tr(&self.locale, "ics.import_failed").unwrap_or_default(),
                &[&e.to_string()],
            ),
        };
    }

    /// Target account for an item created outside a specific account form
    /// (Quick Add, .ics import): selected account → default → demo work.
    pub fn import_target_account(&self) -> String {
        self.selected_account
            .clone()
            .or_else(|| self.default_account_id.clone())
            .unwrap_or_else(|| data::WORK.to_string())
    }

    /// Target calendar for the import account: the account's first calendar,
    /// else `cal-local`.
    pub fn import_target_calendar(&self, account_id: &str) -> String {
        self.calendars
            .iter()
            .find(|c| c.account_id == account_id)
            .map(|c| c.id.clone())
            .unwrap_or_else(|| "cal-local".to_string())
    }

    /// "Import .ics…" (header menu): reads the typed path, parses it strictly
    /// ([`gcalendar_core::parse_ics_in`]), skips events whose UID already
    /// exists on the target account ([`gcalendar_core::dedup_by_uid`]), and
    /// merges the rest as new rows (Quick-Add pattern: `persist_event` +
    /// `events.push`). `persist_event` queues a Google outbox insert only
    /// when the account is a Google account. The outcome — imported, skipped
    /// (dedup + parse warnings), failed — lands in the status line; an empty
    /// or unreadable path is a localized error.
    pub fn submit_ics_import(&mut self) {
        let path = self.ics_import_path.trim().to_string();
        self.ics_import_open = false;
        if path.is_empty() {
            self.status_line = gcalendar_i18n::tr(&self.locale, "ics.path_required")
                .unwrap_or_else(|| "Enter a path to an .ics file".into());
            return;
        }
        self.import_ics_file(&path);
        if self.ics_import_ok {
            self.ics_import_path.clear();
        }
    }

    /// Import the .ics file at `path` (called from the modal; also the
    /// direct entry point for tests). Sets `status_line`; never panics.
    pub fn import_ics_file(&mut self, path: &str) {
        let path = path.trim();
        self.ics_import_ok = false;
        if path.is_empty() {
            self.status_line = gcalendar_i18n::tr(&self.locale, "ics.path_required")
                .unwrap_or_else(|| "Enter a path to an .ics file".into());
            return;
        }
        let content = match std::fs::read_to_string(path) {
            Ok(c) => c,
            Err(e) => {
                self.status_line = gcalendar_i18n::fmt_msg(
                    &gcalendar_i18n::tr(&self.locale, "ics.parse_error").unwrap_or_default(),
                    &[&e.to_string()],
                );
                return;
            }
        };
        self.import_ics_content(&content);
    }

    /// 0.34.0 (P34): the shared .ics text pipeline — parse_ics_in + UID dedup
    /// + validate + persist_event/events.push (the modal path and the
    /// dropped-file path both go through this). Returns (imported, skipped,
    /// failed); Err carries the parse error message (ics.parse_error arg).
    fn import_ics_body(&mut self, content: &str) -> Result<(usize, usize, usize), String> {
        let acc = self.import_target_account();
        let calendar = self.import_target_calendar(&acc);
        let imp = gcalendar_core::parse_ics_in(content, &acc, &calendar)
            .map_err(|err| err.to_string())?;
        // Existing UIDs on the target account: a re-import of the same file
        // must skip, not duplicate. The DB is the source of truth when
        // present; the in-memory list covers a DB-less app.
        let mut existing: Vec<Event> = self
            .events
            .iter()
            .filter(|e| e.account_id == acc && e.external_id.is_some())
            .cloned()
            .collect();
        if let Some(db) = self.db.as_ref() {
            let from = Utc.with_ymd_and_hms(2000, 1, 1, 0, 0, 0).unwrap();
            let to = Utc.with_ymd_and_hms(2100, 1, 1, 0, 0, 0).unwrap();
            if let Ok(rows) = db.list_events(Some(std::slice::from_ref(&acc)), from, to) {
                existing.extend(rows);
            }
        }
        let drafts = gcalendar_core::dedup_by_uid(&imp.events, &existing);
        let duplicate_skips = imp.events.len() - drafts.len();
        let stamp = Utc::now().timestamp_millis();
        let mut imported = 0usize;
        let mut failed = 0usize;
        for (i, draft) in drafts.iter().enumerate() {
            let mut e = draft.event.clone();
            // Fresh local identity so the row never collides by id.
            e.id = format!("local-ics-{stamp}-{i}");
            e.account_id = acc.clone();
            e.calendar_id = calendar.clone();
            if !e.validate().is_empty() {
                failed += 1;
                continue;
            }
            self.persist_event(&e);
            self.events.push(e);
            imported += 1;
        }
        let skipped = duplicate_skips + imp.warnings.len();
        Ok((imported, skipped, failed))
    }

    /// 0.34.0 (P34): the import-context entry (modal Enter / button, file
    /// path, dropped .ics): formats the aggregate summary or the parse error
    /// into status_line.
    pub fn import_ics_content(&mut self, content: &str) {
        self.ics_import_ok = false;
        match self.import_ics_body(content) {
            Ok((imported, skipped, failed)) => {
                self.status_line = self.ics_import_summary(imported, skipped, failed);
                self.ics_import_ok = true;
            }
            Err(err) => {
                self.status_line = gcalendar_i18n::fmt_msg(
                    &gcalendar_i18n::tr(&self.locale, "ics.parse_error").unwrap_or_default(),
                    &[&err],
                );
            }
        }
    }

    /// 0.34.0 (P34): dropped .ics files import — the SAME pipeline as the
    /// modal (parse_ics_in -> dedup_by_uid -> validate -> persist_event +
    /// events.push). Only names ending with `.ics` (ASCII case-insensitive)
    /// are imported; other dropped files are ignored (documented deviation:
    /// silent, no extra i18n key). Totals aggregate across all dropped .ics
    /// files into ONE status line; a parse error counts as one failed.
    pub fn handle_dropped_ics_files(
        &mut self,
        files: Vec<(String, Vec<u8>)>,
    ) -> (usize, usize, usize) {
        let mut imported = 0usize;
        let mut skipped = 0usize;
        let mut failed = 0usize;
        let mut parse_err: Option<String> = None;
        let mut any_ics = false;
        for (name, bytes) in files {
            if !name.to_lowercase().ends_with(".ics") {
                continue;
            }
            any_ics = true;
            let content = String::from_utf8_lossy(&bytes);
            match self.import_ics_body(&content) {
                Ok((i, s, f)) => {
                    imported += i;
                    skipped += s;
                    failed += f;
                }
                Err(err) => {
                    failed += 1;
                    parse_err = Some(err);
                }
            }
        }
        if !any_ics {
            // nothing to report (no .ics named file among the dropped files)
            return (0, 0, 0);
        }
        self.ics_import_ok = imported > 0;
        if imported == 0 && skipped == 0 && failed == 0 {
            // parsed .ics files with zero events -> the modal's no-events
            // message (ics.parse_error + ics.no_events combo)
            self.status_line = self.ics_import_summary(0, 0, 0);
        } else if imported == 0 && skipped == 0 && failed > 0 {
            // only failures (parse errors)
            self.status_line = gcalendar_i18n::fmt_msg(
                &gcalendar_i18n::tr(&self.locale, "ics.parse_error").unwrap_or_default(),
                &[&parse_err.unwrap_or_default()],
            );
        } else {
            self.status_line = self.ics_import_summary(imported, skipped, failed);
        }
        (imported, skipped, failed)
    }

    /// 0.34.0 (P34): poll the frame's dropped files (egui-winit emits
    /// WindowEvent::DroppedFile -> raw.dropped_files; desktop only — this
    /// build has no wasm target). Only `.ics` names are considered; a read
    /// error surfaces as empty bytes -> parse error path.
    fn handle_dropped_ics(&mut self, ctx: &egui::Context) {
        let dropped: Vec<(String, Result<Vec<u8>, String>)> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter(|d| {
                    d.path()
                        .display()
                        .to_string()
                        .to_lowercase()
                        .ends_with(".ics")
                })
                .map(|d| (d.path().display().to_string(), d.bytes()))
                .collect()
        });
        if dropped.is_empty() {
            return;
        }
        let mut pairs: Vec<(String, Vec<u8>)> = Vec::new();
        let mut read_err: Option<String> = None;
        for (name, res) in dropped {
            match res {
                Ok(b) => pairs.push((name, b)),
                Err(e) => read_err = Some(e),
            }
        }
        let (imported, skipped, failed) = self.handle_dropped_ics_files(pairs);
        if imported + skipped + failed == 0
            && let Some(e) = read_err
        {
            self.status_line = gcalendar_i18n::fmt_msg(
                &gcalendar_i18n::tr(&self.locale, "ics.parse_error").unwrap_or_default(),
                &[&e],
            );
            self.ics_import_ok = false;
        }
        ctx.request_repaint();
    }

    /// Localized "imported / skipped / failed" summary for the status line.
    pub fn ics_import_summary(&self, imported: usize, skipped: usize, failed: usize) -> String {
        let part = |key: &str, n: usize| {
            if n == 0 {
                return String::new();
            }
            gcalendar_i18n::fmt_msg(
                &gcalendar_i18n::tr(&self.locale, key).unwrap_or_default(),
                &[&n.to_string()],
            )
        };
        let parts: Vec<String> = [
            part("ics.imported", imported),
            part("ics.skipped", skipped),
            part("ics.failed", failed),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect();
        if parts.is_empty() {
            return gcalendar_i18n::fmt_msg(
                &gcalendar_i18n::tr(&self.locale, "ics.parse_error").unwrap_or_default(),
                &[&gcalendar_i18n::tr(&self.locale, "ics.no_events").unwrap_or_default()],
            );
        }
        parts.join(" · ")
    }

    // -------------------------------------------------- 0.5.3 backup & restore

    /// Default backup path (settings-drawer "Export data…" prefill): next to
    /// the live store when there is one, else the system temp dir.
    pub fn default_backup_path(&self) -> String {
        let name = format!(
            "gcalendar-backup-{}.json",
            Utc::now().format("%Y%m%d-%H%M%S")
        );
        self.data_dir
            .as_ref()
            .map(|d| d.join(&name))
            .unwrap_or_else(|| std::env::temp_dir().join(&name))
            .display()
            .to_string()
    }

    /// A store failure as a localized status line: the store's own keys
    /// (`backup.corrupt` / `backup.version_mismatch`) are looked up in the
    /// catalog; anything else is shown verbatim.
    fn backup_error_message(&self, e: &gcalendar_db::DbError) -> String {
        let raw = e.to_string();
        gcalendar_i18n::tr(&self.locale, &raw).unwrap_or(raw)
    }

    /// "Export data…" (settings drawer): writes the versioned JSON snapshot
    /// to `path`. The path comes from the backup modal, already trimmed.
    pub fn run_backup_export(&mut self, path: &str) {
        let path = path.trim().to_string();
        if path.is_empty() {
            return;
        }
        let Some(db) = self.db.as_ref() else {
            return;
        };
        self.status_line = match db.backup_to(&path) {
            Ok(sum) => {
                let rows: usize = sum.tables.values().sum();
                gcalendar_i18n::fmt_msg(
                    &gcalendar_i18n::tr(&self.locale, "backup.export_ok").unwrap_or_default(),
                    &[&path, &rows.to_string()],
                )
            }
            Err(e) => self.backup_error_message(&e),
        };
    }

    /// Read-only inspection of a backup file for the restore confirm line
    /// (`None` when the file cannot be read right now — the modal still
    /// lets the user confirm and shows the store's error). A store error is
    /// reduced to its message key (`backup.corrupt` / `backup.version_mismatch`
    /// or the raw text).
    pub fn inspect_backup_file(
        &self,
        path: &str,
    ) -> Option<Result<gcalendar_db::BackupInspect, String>> {
        let db = self.db.as_ref()?;
        if !std::path::Path::new(path).is_file() {
            return None;
        }
        Some(db.inspect_backup(path).map_err(|e| e.to_string()))
    }

    /// "Restore data…" (settings drawer): replaces every real table with the
    /// snapshot's rows (version-checked, unknown tables skipped + counted),
    /// then reloads the in-memory snapshot from the store.
    pub fn run_backup_restore(&mut self, path: &str) {
        let path = path.trim().to_string();
        if path.is_empty() {
            return;
        }
        let Some(db) = self.db.as_mut() else {
            return;
        };
        let outcome = db.restore_from(&path);
        self.status_line = match outcome {
            Ok(sum) => {
                let rows: usize = sum.tables.values().sum();
                self.reload_from_db();
                gcalendar_i18n::fmt_msg(
                    &gcalendar_i18n::tr(&self.locale, "backup.restore_ok").unwrap_or_default(),
                    &[&rows.to_string(), &path],
                )
            }
            Err(e) => self.backup_error_message(&e),
        };
    }

    /// Persists an edited event and queues its `update` op, so detail-panel
    /// edits survive a restart and reach Google on the next sync (FR-4/§5.6).
    pub fn persist_event_update(&mut self, e: &Event) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_event(e).is_err() {
            return;
        }
        let payload = event_update_op_payload(e);
        let key = format!("op-{}-update", e.id);
        let _ = db.enqueue(
            &e.account_id,
            "event",
            &e.id,
            "update",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
    }

    /// 0.36.0 (P36): cross-calendar drag — reassign the event's calendar row
    /// locally then queue the Google `move` op in the sync engine's shape
    /// (entity_id = Google event id; payload calendarId = source calendar
    /// external id, destination = target external id — exactly what the
    /// ("event","move") exec arm reads). Local-only accounts, events without
    /// a Google id and targets without a Google id reassign locally without an
    /// op.
    pub fn persist_event_move_calendar(&mut self, prev_calendar_id: &str, ev: &Event) {
        // 0.36.0 (P36): cross-calendar drag — reassign the event's calendar
        // row locally then queue the Google `move` op in the sync engine's
        // shape (entity_id = Google event id; payload calendarId = source
        // calendar external id, destination = target external id — exactly
        // what the ("event","move") exec arm reads). Local-only accounts,
        // events without a Google id and targets without a Google id
        // reassign locally without an op.
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_event(ev).is_err() {
            return;
        }
        let is_google = self
            .accounts
            .iter()
            .find(|a| a.id == ev.account_id)
            .is_some_and(|a| a.provider.eq_ignore_ascii_case("google"));
        if !is_google {
            return;
        }
        let Some(event_ext) = ev.external_id.as_deref() else {
            return;
        };
        let src_ext = self
            .calendars
            .iter()
            .find(|c| c.id == prev_calendar_id)
            .and_then(|c| c.external_id.clone());
        let dst_ext = self
            .calendars
            .iter()
            .find(|c| c.id == ev.calendar_id)
            .and_then(|c| c.external_id.clone());
        let (Some(src_ext), Some(dst_ext)) = (src_ext, dst_ext) else {
            return;
        };
        let payload = serde_json::json!({
            "calendarId": src_ext,
            "destination": dst_ext,
        });
        let key = format!("op-{}-move", ev.id);
        let _ = db.enqueue(
            &ev.account_id,
            "event",
            event_ext,
            "move",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
    }

    /// Persists a reminders-only edit (task D35: the detail panel's Bell row
    /// editor) and queues its `update` op. The op payload is a minimal PATCH
    /// body carrying only the reminder overrides (Google `events.update`
    /// supports patch semantics, so no other field is touched remotely) plus
    /// the B9 `sendUpdates=none` control field: reminder changes never notify
    /// attendees. The local row keeps the full event; `db.upsert_event` stores
    /// `Event.reminders` in the existing `reminder_json` column.
    pub fn persist_event_reminders(&mut self, e: &Event) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_event(e).is_err() {
            return;
        }
        let payload = event_reminders_op_payload(e);
        let key = format!("op-{}-reminders", e.id);
        let _ = db.enqueue(
            &e.account_id,
            "event",
            &e.id,
            "update",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
    }

    /// Google `start`/`end` object for an event (`date` for all-day, else
    /// `dateTime` + `timeZone`).
    fn google_time(e: &Event, start: bool) -> serde_json::Value {
        if e.all_day {
            let d = if start { e.start } else { e.end };
            serde_json::json!({"date": d.format("%Y-%m-%d").to_string()})
        } else {
            let (dt, tz) = if start {
                (e.start, e.start_timezone.as_deref())
            } else {
                (e.end, e.end_timezone.as_deref())
            };
            serde_json::json!({"dateTime": dt.to_rfc3339(), "timeZone": tz})
        }
    }

    /// Persists a task status change and queues its `update` op.
    pub fn persist_task_update(&mut self, t: &Task) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_task(t).is_err() {
            return;
        }
        let payload = serde_json::json!({
            "taskListId": t.task_list_id,
            "title": t.title,
            "status": if t.status == TaskStatus::Completed { "completed" } else { "needsAction" },
            "due": t.due.map(|d| d.to_rfc3339()),
        });
        let key = format!("op-{}-update", t.id);
        let _ = db.enqueue(
            &t.account_id,
            "task",
            &t.id,
            "update",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
    }

    /// 0.37.0 (Tempora TasksSidebar delete parity): tombstone the local task row
    /// (`deleted_at` set through the existing upsert path, so the next reload
    /// filters it out) and queue the Google Tasks `delete` op for Google tasks
    /// that carry an external id and whose list has a Google external id. The
    /// op's entity_id is the Google task id and its payload carries the Google
    /// task-list id (`taskListId`) exactly as the sync engine's
    /// `("task","delete")` exec arm reads. Local-only tasks tombstone without
    /// an op. Returns false only when the store itself rejects the tombstone.
    pub fn persist_task_delete(&mut self, t: &Task) -> bool {
        let Some(db) = self.db.as_ref() else { return false };
        let mut tomb = t.clone();
        tomb.deleted_at = Some(Utc::now());
        if db.upsert_task(&tomb).is_err() {
            return false;
        }
        let is_google = self
            .accounts
            .iter()
            .find(|a| a.id == t.account_id)
            .is_some_and(|a| a.provider.eq_ignore_ascii_case("google"));
        if !is_google {
            return true;
        }
        let Some(task_ext) = t.external_id.as_deref() else {
            return true;
        };
        let Some(list_ext) = self
            .task_lists
            .iter()
            .find(|l| l.id == t.task_list_id)
            .and_then(|l| l.external_id.clone())
        else {
            return true;
        };
        let payload = serde_json::json!({ "taskListId": list_ext });
        let key = format!("op-{}-delete", t.id);
        let _ = db.enqueue(
            &t.account_id,
            "task",
            task_ext,
            "delete",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
        true
    }

    /// Persists calendar visibility (a local preference; no Google op).
    pub fn persist_calendar_selection(&mut self) {
        let Some(db) = self.db.as_ref() else { return };
        for c in self.calendars.iter() {
            let _ = db.upsert_calendar(c);
        }
    }

    /// D34 pending-events guard: how many *distinct* queued event ids belong
    /// to `calendar_id` (any live outbox state; same "queued = not blocked"
    /// convention as `Db::has_pending_op`). Pure join over the store's queue
    /// and the in-memory events — see [`pending_events_for_calendar`].
    pub fn pending_event_ops_for_calendar(&self, calendar_id: &str) -> usize {
        let Some(cal) = self.calendars.iter().find(|c| c.id == calendar_id) else {
            return 0;
        };
        let Some(db) = self.db.as_ref() else { return 0 };
        let Ok(queued) = db.pending_event_ids(&cal.account_id) else {
            return 0;
        };
        pending_events_for_calendar(&queued, &self.events, calendar_id)
    }

    /// D34: delete a non-primary calendar from the confirm dialog. The gate
    /// ([`plan_calendar_delete`]) runs first — primary calendars are blocked
    /// upstream (src-analysis #89: the row is managed by Google and never
    /// deleted here) and calendars with queued event ops are blocked by the
    /// pending guard — then the store cascade ([`gcalendar_db::Db::remove_calendar`])
    /// runs and the in-memory snapshot follows the store. Without a store
    /// (degraded start) the in-memory rows are the only truth, so the delete
    /// proceeds there alone.
    pub fn delete_calendar(&mut self, calendar_id: &str) -> DeleteCalendarOutcome {
        let pending = self.pending_event_ops_for_calendar(calendar_id);
        let event_count = self
            .events
            .iter()
            .filter(|e| e.calendar_id == calendar_id && e.deleted_at.is_none())
            .count();
        let outcome = plan_calendar_delete(
            self.calendars.iter().find(|c| c.id == calendar_id),
            pending,
            event_count,
        );
        if !matches!(outcome, DeleteCalendarOutcome::Deleted(_)) {
            return outcome;
        }
        if let Some(db) = self.db.as_ref() {
            if let Err(e) = db.remove_calendar(calendar_id) {
                return DeleteCalendarOutcome::Store(e.to_string());
            }
        }
        // follow the store: drop the calendar's rows from the snapshot
        let gone: std::collections::HashSet<String> = self
            .events
            .iter()
            .filter(|e| e.calendar_id == calendar_id)
            .map(|e| e.id.clone())
            .collect();
        self.events.retain(|e| e.calendar_id != calendar_id);
        self.notifications.retain(|n| !gone.contains(&n.event_id));
        if self.selected.as_deref().is_some_and(|id| gone.contains(id)) {
            self.selected = None;
            self.selected_occurrence = None;
        }
        self.calendars.retain(|c| c.id != calendar_id);
        self.palette_hits = None;
        self.status_line = self.build_status_line();
        DeleteCalendarOutcome::Deleted(event_count)
    }

    /// Records one snooze press for `(event, reminder)` and returns the ladder
    /// step just taken (1 → 5 → 10 → 30 minutes, clamped at the last step).
    /// The snooze is stored per dedupe key so it survives a restart.
    pub fn snooze_press(&mut self, ev: &Event, reminder_index: usize) -> i64 {
        let instance = ev.start;
        let key = gcalendar_core::reminder_key(
            &ev.account_id,
            &ev.calendar_id,
            &ev.id,
            instance,
            reminder_index,
        );
        let step = *self.snooze_counts.get(&key).unwrap_or(&0);
        let next = gcalendar_native::next_snooze(step);
        self.snooze_counts.insert(key.clone(), step + 1);
        if let Some(db) = self.db.as_ref() {
            let until = SystemClock.now() + chrono::Duration::minutes(next as i64);
            let _ = db.set_snooze(&key, until);
        }
        next
    }

    /// Persists a locally added task and queues its `insert` op.
    pub fn persist_task(&mut self, t: &Task) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_task(t).is_err() {
            return;
        }
        let payload = serde_json::json!({
            "taskListId": t.task_list_id,
            "title": t.title,
            "status": "needsAction",
            "due": t.due.map(|d| d.to_rfc3339()),
        });
        let key = format!("op-{}", t.id);
        let _ = db.enqueue(
            &t.account_id,
            "task",
            &t.id,
            "insert",
            &key,
            Some(&payload.to_string()),
            None,
            0,
        );
    }

    /// Delete the selected account: revoke the Google grant when a refresh
    /// token exists, drop the keyring entry, then remove the local rows
    /// (spec §5.5 / FR-18).
    pub fn remove_selected_account(&mut self) {
        let Some(id) = self.selected_account.clone() else { return };
        // 1. revoke the refresh token at Google (best effort, off the UI thread)
        if let Some(tokens) = load_tokens(&id) {
            if let Some(rt_token) = tokens.refresh_token.clone() {
                std::thread::spawn(move || {
                    let Ok(rt) =
                        tokio::runtime::Builder::new_current_thread().enable_all().build()
                    else {
                        return;
                    };
                    use gcalendar_google::client::GoogleApi;
                    let _ = rt.block_on(gcalendar_google::client::HttpGoogle::new().revoke(&rt_token));
                });
            }
        }
        // 2. drop the stored credentials
        delete_tokens(&id);
        // 3. local rows, cursors, reminders and outbox entries
        if let Some(db) = self.db.as_ref() {
            let _ = db.remove_account(&id);
        }
        if self.default_account_id.as_deref() == Some(id.as_str()) {
            self.default_account_id = None;
        }
        self.selected_account = None;
        self.notifications.retain(|n| {
            !self
                .events
                .iter()
                .any(|e| e.id == n.event_id && e.account_id == id)
        });
        self.reload_from_db();
        self.refresh_has_tokens();
    }

    /// Resolve a conflict record (FR-18): `restore` pushes the stored local
    /// payload back through the outbox, otherwise the record is only dropped.
    /// Either way the row leaves `sync_conflicts` so it cannot come back.
    pub fn resolve_conflict(&mut self, conflict_id: &str, restore: bool) {
        let Some(rec) = self.conflicts.iter().find(|c| c.id == conflict_id).cloned() else {
            return;
        };
        let entity_id = rec.entity.split_once(':').map(|(_, id)| id).unwrap_or("");
        if restore && !rec.local_json.trim().is_empty() && rec.local_json != "{}" {
            if let Some(db) = self.db.as_ref() {
                let _ = db.enqueue(
                    &rec.account_id,
                    "event",
                    entity_id,
                    "update",
                    &format!("op-restore-{}", rec.id),
                    Some(&rec.local_json),
                    None,
                    0,
                );
            }
        }
        if let Some(db) = self.db.as_ref() {
            let _ = db.delete_conflict(conflict_id);
        }
        self.conflicts.retain(|c| c.id != conflict_id);
        self.refresh_conflict_summaries();
        self.status_line = self.build_status_line();
    }

    /// "Keep remote" in bulk (0.4.1): drop every stored conflict row without
    /// pushing anything — the remote snapshot already won, so the next pull
    /// re-upserts it. Pure `Db::delete_conflict` loop over the stored rows.
    pub fn resolve_all_conflicts(&mut self) {
        if let Some(db) = self.db.as_ref() {
            for rec in self.conflicts.clone() {
                let _ = db.delete_conflict(&rec.id);
            }
        }
        self.conflicts.clear();
        self.refresh_conflict_summaries();
        self.status_line = self.build_status_line();
    }

    /// 0.4.1: rebuild the conflicts-panel view (`ConflictSummary`) from the
    /// currently loaded rows. Kept in sync by every path that mutates
    /// `self.conflicts` (reload, demo load, resolve, resolve-all).
    pub fn refresh_conflict_summaries(&mut self) {
        let now = self.clock.now();
        self.conflict_summaries = gcalendar_core::policy::summarize_conflicts(
            &self.conflicts,
            now,
            parse_conflict_label,
        );
    }

    /// Reminder scheduler tick (FR-8/FR-9): expand occurrences inside the
    /// horizon, build the schedule, skip keys already fired or snoozed, and
    /// surface the due ones. Called from `update` at most every
    /// `crate::REMINDER_TICK_SECS`; the dedupe table makes repeats impossible even
    /// across restarts.
    fn tick_reminders(&mut self) {
        if self.screenshot.is_some() {
            return; // captures stay deterministic
        }
        if !self.reminders_enabled {
            return; // 0.5.0 "Reminders" toggle is off: no toasts
        }
        if self.last_reminder_tick.elapsed().as_secs() < crate::REMINDER_TICK_SECS {
            return;
        }
        self.last_reminder_tick = std::time::Instant::now();
        let now = self.clock.now();
        // 0.5.0: the scan is the pure `gcalendar_core::reminder_due` function;
        // the shell feeds it the candidates due within the horizon plus the
        // persisted shown/snoozed state and turns the due rows into toasts.
        let from = now - chrono::Duration::minutes(gcalendar_core::reminder_due::OVERDUE_WINDOW_MINS);
        let to = now + chrono::Duration::minutes(REMINDER_HORIZON_MIN);
        let mut candidates: Vec<(gcalendar_core::reminder_due::DueReminder, ReminderNotification)> =
            Vec::new();
        for ev in self
            .events
            .iter()
            .filter(|e| e.deleted_at.is_none() && !e.reminders.is_empty())
            .filter(|e| {
                self.selected_account
                    .as_ref()
                    .map_or(true, |sel| &e.account_id == sel)
            })
            .cloned()
            .collect::<Vec<_>>()
        {
            let starts = gcalendar_core::recurrence::expand_occurrences(&ev, from, to);
            if starts.is_empty() {
                continue;
            }
            let plan = gcalendar_native::schedule_for_window(&ev, &starts, from, to);
            for s in plan {
                if s.fire_at > now {
                    continue;
                }
                candidates.push((
                    gcalendar_core::reminder_due::DueReminder {
                        dedupe_key: s.dedupe_key.clone(),
                        due_at: s.fire_at,
                    },
                    ReminderNotification {
                        event_id: ev.id.clone(),
                        dedupe_key: s.dedupe_key.clone(),
                        title: ev.summary.clone(),
                        when: ev.start,
                        all_day: ev.all_day,
                        join_url: ev.conferences.first().map(|c| c.entry_point.clone()),
                        join_label: ev.conferences.first().map(|c| c.name.clone()),
                        popup: s.method_popup,
                    },
                ));
            }
        }
        if candidates.is_empty() {
            return;
        }
        // Persisted "already shown" + snooze window: the V6 table first, with
        // the legacy V2 fired/snooze rows folded in for stores upgraded from
        // older builds.
        let mut state = gcalendar_core::reminder_due::ReminderState::default();
        if let Some(db) = self.db.as_ref() {
            if let Ok(rows) = db.reminder_notification_state() {
                for (key, shown, until) in rows {
                    if shown {
                        state.shown.push(key.clone());
                    }
                    if let Some(until) = until {
                        state.snoozed.push((key, until));
                    }
                }
            }
            for (row, _) in &candidates {
                if db.is_reminder_fired(&row.dedupe_key).unwrap_or(false)
                    && !state.shown.iter().any(|k| k == &row.dedupe_key)
                {
                    state.shown.push(row.dedupe_key.clone());
                }
                if let Ok(Some(until)) = db.snooze_until(&row.dedupe_key) {
                    if !state.snoozed.iter().any(|(k, _)| k == &row.dedupe_key) {
                        state.snoozed.push((row.dedupe_key.clone(), until));
                    }
                }
            }
        }
        let clock = gcalendar_core::reminder_due::FixedInstant(now);
        let rows: Vec<gcalendar_core::reminder_due::DueReminder> =
            candidates.iter().map(|(row, _)| row.clone()).collect();
        let scan = gcalendar_core::reminder_due::scan_due_default(&clock, rows, &state);
        let mut due: Vec<ReminderNotification> = Vec::new();
        for row in scan.due {
            // A snooze that just elapsed is cleared so the occurrence fires
            // again; `mark_notification_shown` on delivery keeps restarts
            // quiet.
            if let Some(db) = self.db.as_ref() {
                _ = db.clear_notification_snooze(&row.dedupe_key);
            }
            if self.notifications.iter().any(|n| n.dedupe_key == row.dedupe_key) {
                continue;
            }
            if let Some((_, n)) = candidates.iter().find(|(r, _)| r.dedupe_key == row.dedupe_key) {
                due.push(n.clone());
            }
        }
        if due.is_empty() {
            return;
        }
        // mark first: a crash before drawing must not re-fire
        if let Some(db) = self.db.as_ref() {
            for n in &due {
                let _ = db.mark_notification_shown(&n.dedupe_key, now);
                let _ = db.mark_reminder_fired(&n.dedupe_key);
            }
        }
        self.notifications.extend(due);
    }

    /// Dismiss a reminder notification (and stop its dedupe key from re-firing
    /// for the same occurrence).
    pub fn dismiss_notification(&mut self, index: usize) {
        if let Some(n) = self.notifications.get(index).cloned() {
            if let Some(db) = self.db.as_ref() {
                let _ = db.mark_notification_shown(&n.dedupe_key, self.clock.now());
                let _ = db.mark_reminder_fired(&n.dedupe_key);
            }
            self.notifications.remove(index.min(self.notifications.len().saturating_sub(1)));
        }
    }

    /// Snooze a reminder notification one ladder step (1 → 5 → 10 → 30 min).
    /// The reminder index is the last field of the dedupe key, so the ladder
    /// continues where the previous press left off.
    pub fn snooze_notification(&mut self, index: usize) {
        let Some(n) = self.notifications.get(index).cloned() else { return };
        let ri = n
            .dedupe_key
            .rsplit('|')
            .next()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        if let Some(ev) = self.events.iter().find(|e| e.id == n.event_id).cloned() {
            let _ = self.snooze_press(&ev, ri);
        }
        if let Some(db) = self.db.as_ref() {
            let minutes = gcalendar_native::next_snooze(
                self.snooze_counts
                    .get(&n.dedupe_key)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(1),
            ) as i64;
            let until = self.clock.now() + chrono::Duration::minutes(minutes);
            // Only the snooze window is persisted here: the occurrence counts
            // as shown again once the window elapses, so the scan does not
            // suppress it via `snoozed` or `shown`. Clear both rows until the
            // next delivery re-marks them.
            let _ = db.snooze_notification(&n.dedupe_key, until);
            let _ = db.clear_notification_shown(&n.dedupe_key);
            let _ = db.clear_reminder_fired(&n.dedupe_key);
            let _ = db.set_snooze(&n.dedupe_key, until);
        }
        self.notifications.remove(index.min(self.notifications.len().saturating_sub(1)));
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let k = |key: egui::Key| ctx.input(|i| i.key_pressed(key));
        // Escape: the cascade (task D21) — one press closes exactly ONE
        // overlay, the topmost open surface in `next_esc_target`'s priority
        // order, never two at once. Escape fires even while an editable has
        // focus (pre-existing behaviour: transient surfaces must always be
        // dismissable). With nothing open it is a no-op.
        if k(egui::Key::Escape) {
            let target = next_esc_target(&self.overlay_snapshot(ctx));
            if target != EscTarget::None {
                self.apply_esc_target(ctx, target);
                // Consume the press so no lower-priority layer sees the same
                // Esc: egui popups/menus close on `key_pressed(Escape)`
                // internally, and without this one press could close the
                // topmost overlay AND an egui menu behind it. When nothing
                // is open the key is NOT consumed — that is how the topbar
                // menus (the cascade's lowest slot) still close on Esc.
                let mods = ctx.input(|i| i.modifiers);
                ctx.input_mut(|i| {
                    i.consume_key(mods, egui::Key::Escape);
                });
            }
            return;
        }
        // Suppression gate (task D21): single-press keys and ←/→ never fire
        // while a widget has keyboard focus (the pre-existing
        // `egui_wants_keyboard_input` check) NOR while any overlay window or
        // grid gesture is open (the new "any overlay open" check — the exact
        // list lives in `any_overlay_open`). Combos (Ctrl+K, Ctrl+Alt+N, F5)
        // stay live while an overlay is open — pre-existing behaviour: they
        // were only ever gated by the text-focus check.
        let gate = if ctx.egui_wants_keyboard_input() {
            KeyGate::Typing
        } else if self.any_overlay_open(ctx) {
            KeyGate::Overlay
        } else {
            KeyGate::Idle
        };
        if gate == KeyGate::Typing {
            return;
        }
        let (mods, pressed) = ctx.input(|i| {
            let mut pressed = Vec::new();
            for event in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    ..
                } = event
                {
                    pressed.push(*key);
                }
            }
            (i.modifiers, pressed)
        });
        // One action per frame, in the historical priority order of the old
        // if-else chain (combos first, then the letters, then the new arrows,
        // F5 last) — the pure per-key mapping is `key_action`.
        for key in SHORTCUT_KEYS {
            if !pressed.contains(&key) {
                continue;
            }
            if let Some(action) = key_action(key, mods.ctrl, mods.alt, gate) {
                self.apply_key_action(action);
                break;
            }
        }
    }

    /// Snapshot of every overlay surface gcalendar can show, for
    /// [`next_esc_target`] and [`GCalendarApp::any_overlay_open`] (task D21).
    /// The migration + reminder-editor + calendar delete + calendar form +
    /// calendar share + template delete + recurring delete + make-recurring modals keep their
    /// state in egui's persisted data (ui.rs), so they are read back through    /// `ui::persisted_modals_open`.
    pub fn overlay_snapshot(&self, ctx: &egui::Context) -> OverlaySnapshot {
        let (
            migration_modal,
            reminder_editor_modal,
            calendar_delete_modal,
            calendar_form_modal,
            calendar_share_modal,
            template_delete_modal,
            recurring_delete_modal,
            make_recurring_modal,
            make_one_off_modal,
        ) = ui::persisted_modals_open(ctx);
        OverlaySnapshot {
            grid_card_drag: self.grid_card_drag.is_some(),
            grid_drag: self.grid_drag.is_some(),
            oauth_wizard: self.oauth_wizard.is_some(),
            migration_modal,
            reminder_editor_modal,
            calendar_delete_modal,
            template_delete_modal,
            recurring_delete_modal,
            calendar_form_modal,
            calendar_share_modal,
            ics_import_open: self.ics_import_open,
            conflicts_modal: ui::conflicts_modal_open(ctx),
            backup_modal: ui::backup_modal_open(ctx),
            make_recurring_modal,
            make_one_off_modal,
            palette_open: self.palette_open,
            quickadd_open: self.quickadd_open,
            storage_prompt: self.storage_prompt,
            // The detail panel is the "editor" in gcalendar terms: it opens
            // with `selected` + `editor_open` set together (card click,
            // agenda row, palette hit). `editor_open` stays in the check
            // because the task's gate list names it explicitly, even though
            // it can never be true without `selected`.
            detail_open: self.selected.is_some() || self.editor_open,
            // Month view overflow popover (task D17)
            month_overflow: self.month_overflow.is_some(),
        }
    }

    /// The task D21 suppression gate: true while ANY overlay window or
    /// in-progress grid gesture is open. Exact list (documented in the task
    /// report): `palette_open`, `quickadd_open`, `editor_open || selected`
    /// (the detail panel), `ics_import_open`, `storage_prompt`,
    /// `oauth_wizard`, the migration modal, the reminder-editor modal, the
    /// calendar delete dialog, the template delete dialog and the recurring
    /// series delete dialog (0.13.0), the calendar form modal and the
    /// Share-calendar modal (seven egui-persisted), the 0.4.1 conflicts modal
    /// (eighth egui-persisted), the 0.5.3 backup & restore modal (ninth    /// egui-persisted), `grid_drag`, `grid_card_drag`.
    ///
    /// Deliberately NOT included: reminder toasts — they are passive,
    /// non-modal cards with explicit dismiss/snooze buttons, and a stray
    /// keypress must not be able to dismiss a due reminder.
    fn any_overlay_open(&self, ctx: &egui::Context) -> bool {
        let (
            migration_modal,
            reminder_editor_modal,
            calendar_delete_modal,
            calendar_form_modal,
            calendar_share_modal,
            template_delete_modal,
            recurring_delete_modal,
            make_recurring_modal,
            make_one_off_modal,
        ) = ui::persisted_modals_open(ctx);
        self.palette_open
            || self.quickadd_open
            || self.editor_open
            || self.selected.is_some()
            || self.ics_import_open
            || ui::conflicts_modal_open(ctx)
            || ui::backup_modal_open(ctx)
            || self.storage_prompt
            || self.oauth_wizard.is_some()
            || self.grid_drag.is_some()
            || self.grid_card_drag.is_some()
            || migration_modal
            || reminder_editor_modal
            || calendar_delete_modal
            || template_delete_modal
            || recurring_delete_modal
            || calendar_form_modal
            || calendar_share_modal
            || make_recurring_modal
            || make_one_off_modal
            || self.month_overflow.is_some()
    }

    /// Close exactly the overlay the Esc cascade picked (task D21). Each arm
    /// mirrors the surface's own dismiss affordance (Cancel/Later/Close
    /// button or the window's X), so Esc never does something a button
    /// could not.
    fn apply_esc_target(&mut self, ctx: &egui::Context, target: EscTarget) {
        match target {
            // Escape cancels an in-progress drag-to-reschedule (pinned in
            // the time-grid interaction contract).
            EscTarget::GridCardDrag => self.grid_card_drag = None,
            // Escape cancels an in-progress drag-to-create (pinned in
            // the time-grid interaction contract).
            EscTarget::GridDrag => self.grid_drag = None,
            EscTarget::OauthWizard => self.oauth_wizard = None,
            EscTarget::MigrationModal => ui::close_migration_modal(ctx),
            EscTarget::ReminderEditor => ui::close_reminder_editor_modal(ctx),
            EscTarget::CalendarDelete => ui::close_calendar_delete_modal(ctx),
            EscTarget::TemplateDelete => ui::close_template_delete_modal(ctx),
            EscTarget::RecurringDelete => ui::close_recurring_delete_modal(ctx),
            EscTarget::CalendarForm => ui::close_calendar_form_modal(ctx),
            EscTarget::CalendarShare => ui::close_calendar_share_modal(ctx),
            EscTarget::IcsImport => self.ics_import_open = false,
            EscTarget::ConflictsModal => ui::close_conflicts_modal(ctx),
            EscTarget::BackupModal => ui::close_backup_modal(ctx),
            EscTarget::MakeRecurringModal => ui::close_make_recurring_modal(ctx),
            EscTarget::MakeOneOff => ui::close_make_one_off_modal(ctx),
            EscTarget::Palette => self.palette_open = false,
            EscTarget::QuickAdd => {
                self.quickadd_open = false;
                // A dismissed Quick Add must not keep a stale grid prefill
                // (pre-existing behaviour, kept).
                self.quickadd_prefill = None;
            }
            EscTarget::StoragePrompt => {
                // Mirrors the chooser's Cancel button: only dismissable while
                // no store location was ever chosen (the first-run flow); in
                // the "Change…" flow the choice must be confirmed.
                if self.data_dir.is_none() {
                    self.storage_prompt = false;
                    self.status_line = self.build_status_line();
                }
            }
            EscTarget::Detail => {
                self.selected = None;
                self.selected_occurrence = None;
                self.editor_open = false;
            }
            EscTarget::MonthOverflow => {
                self.month_overflow = None;
            }
            EscTarget::None => {}
        }
    }

    /// Apply one mapped key action (task D21: the pure half of the mapping
    /// is [`key_action`]; this is the effect half).
    fn apply_key_action(&mut self, action: KeyAction) {
        match action {
            KeyAction::Palette => {
                if self.palette_open {
                    self.palette_open = false;
                } else {
                    self.open_palette();
                }
            }
            KeyAction::QuickAddToggle => {
                self.quickadd_open = !self.quickadd_open;
                if !self.quickadd_open {
                    // closing the dialog drops a stale grid prefill with it
                    self.quickadd_prefill = None;
                }
            }
            // `R` / F5 are documented as "Sync now"
            // (gcalendar_native::default_shortcuts).
            KeyAction::Sync => self.start_sync(),
            KeyAction::Today => {
                // 0.26.0 (P7): the anchor jump slides the view stage in the
                // travel direction (see `jump_anchor`).
                let to = gcalendar_core::policy::local_date(
                    self.display_tz.as_deref(),
                    &self.clock.now(),
                );
                self.jump_anchor(to);
            }
            // 0.26.0 (P7): keyboard view switches fade the stage in
            // (`switch_view`); a repeat switch to the active view is a no-op.
            KeyAction::Day => self.switch_view(ViewMode::Day),
            KeyAction::Week => self.switch_view(ViewMode::Week),
            KeyAction::Month => self.switch_view(ViewMode::Month),
            KeyAction::Agenda => self.switch_view(ViewMode::Agenda),
            // `S` toggles the left sidebar — NOT settings (design copy D21).
            KeyAction::Sidebar => self.sidebar_open = !self.sidebar_open,
            KeyAction::Create => self.quickadd_open = true,
            KeyAction::PrevPeriod => self.shift(-1),
            KeyAction::NextPeriod => self.shift(1),
        }
    }
}

// ---------------------------------------------------------------- task D21
// Keyboard model completion. The Esc cascade and the key→action mapping are
// pure functions over plain snapshots, so the priority order and the mapping
// are unit-testable without an egui context (see `mod tests` below).

/// The overlay surfaces Esc can dismiss, in cascade priority order (topmost
/// first). Adapted from the design copy's Tempora cascade
/// (cal-menu → event-menu → delete-dialog → cal-form → pending-delete →
/// pending-reschedule → oauth → cal-reminders → editor → quick-create →
/// settings → detail → preview → topbar menus) to the overlays gcalendar
/// actually has:
///
/// | design-copy slot                         | gcalendar surface                          |
/// |------------------------------------------|--------------------------------------------|
/// | cal-menu / event-menu                    | — (no context menus; D20 will add cal-menu)|
/// | pending-reschedule                       | `grid_card_drag` (drag-to-reschedule)      |
/// | delete-dialog                            | calendar delete confirm dialog (task D34)  |
/// | oauth                                    | `oauth_wizard` (client-credentials wizard) |
/// | cal-reminders                            | reminder-editor modal (egui-persisted)     |
/// | editor / detail                          | the detail panel (`selected` + `editor_open`) — gcalendar edits events inline |
/// | quick-create                             | `quickadd_open`                            |
/// | settings                                 | first-run storage chooser (`storage_prompt`) |
/// | preview                                  | — (no preview surface)                     |
/// | topbar menus                             | egui closes its own popups/menus on Esc internally (lowest slot) |
///
/// gcalendar-only surfaces with no Tempora slot: the command palette
/// (`palette_open`, the Ctrl+K search window), the .ics import window, the
/// demo-migration modal, the Share-calendar modal (roadmap 0.3 Calendar
/// ACL / sharing) and the 0.14.0 “Make it repeat…” dialog — placed by
/// modality: blocking dialogs first, then transient search, then the
/// quick-create form, then the panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EscTarget {
    /// Cancel the in-progress drag-to-reschedule gesture (≈ pending-reschedule).
    GridCardDrag,
    /// Cancel the in-progress drag-to-create gesture.
    GridDrag,
    /// Close the OAuth client-credentials wizard (≈ oauth).
    OauthWizard,
    /// Dismiss the demo-data migration modal (gcalendar-only).
    MigrationModal,
    /// Close the calendar default-reminders editor modal (≈ cal-reminders).
    ReminderEditor,
    /// Close the calendar delete confirm dialog (≈ delete-dialog, task D34).
    CalendarDelete,
    /// Close the 0.13.0 template delete confirm dialog (≈ its Cancel pill).
    TemplateDelete,
    /// Close the 0.13.0 recurring-series delete confirm dialog (≈ its Cancel
    /// pill — the series stays untouched, nothing is tombstoned).
    RecurringDelete,
    /// Close the calendar form modal (create/edit, task D33; ≈ its Cancel
    /// pill — drafts are dropped, nothing is saved).
    CalendarForm,
    /// Close the Share-calendar modal (roadmap 0.3 Calendar ACL / sharing;
    /// ≈ its Cancel pill — the ACL list and invite drafts are dropped; no
    /// already-sent Google call is undone).
    CalendarShare,
    /// Close the .ics import window (gcalendar-only).
    IcsImport,
    /// Close the conflicts modal (0.4.1: dismiss without resolving; the
    /// ⚠ topbar chip reopens it).
    ConflictsModal,
    /// Close the 0.5.3 backup & restore modal (dismiss without writing or
    /// restoring — mirrors its Cancel pill).
    BackupModal,
    /// Close the 0.14.0 “Make it repeat…” dialog (dismiss without
    /// converting — mirrors its Cancel pill; nothing is persisted until
    /// Confirm).
    MakeRecurringModal,
    /// Close the 0.16.0 “Make it one-off” confirm dialog (dismiss without
    /// clearing the repeat — mirrors its Cancel pill; the series stays
    /// untouched until Confirm).
    MakeOneOff,
    /// Close the command palette / search window (Ctrl+K surface).
    Palette,
    /// Close Quick Add (≈ quick-create); also drops a stale grid prefill.
    QuickAdd,
    /// Dismiss the first-run storage chooser (≈ settings slot; only while no
    /// store location was ever chosen — mirrors its Cancel button).
    StoragePrompt,
    /// Close the event detail panel (≈ editor + detail, merged in gcalendar).
    Detail,
    /// Close the month view overflow popover (task D17).
    MonthOverflow,
    /// Nothing is open — Esc is a no-op. The topbar menus, if any, are
    /// closed by egui itself; they are the cascade's lowest slot.
    None,
}

/// One boolean per overlay surface — the input to [`next_esc_target`]. Built
/// by [`GCalendarApp::overlay_snapshot`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlaySnapshot {
    pub grid_card_drag: bool,
    pub grid_drag: bool,
    pub oauth_wizard: bool,
    pub migration_modal: bool,
    pub reminder_editor_modal: bool,
    pub calendar_delete_modal: bool,
    /// 0.13.0 template delete confirm dialog (egui-persisted).
    pub template_delete_modal: bool,
    /// 0.13.0 recurring-series delete confirm dialog (egui-persisted).
    pub recurring_delete_modal: bool,
    pub calendar_form_modal: bool,
    pub calendar_share_modal: bool,
    pub ics_import_open: bool,
    /// 0.4.1 conflicts modal (egui-persisted; closed by its ✕ / Esc).
    pub conflicts_modal: bool,
    /// 0.5.3 backup & restore path modal (egui-persisted; closed by its
    /// Cancel / ✕ / Esc).
    pub backup_modal: bool,
    /// 0.14.0 “Make it repeat…” dialog (egui-persisted; closed by its
    /// Cancel / ✕ / Esc — the conversion only happens on Confirm).
    pub make_recurring_modal: bool,
    /// 0.16.0 “Make it one-off” confirm dialog (egui-persisted; closed by
    /// its Cancel / ✕ / Esc — the series stays recurring until Confirm).
    pub make_one_off_modal: bool,
    pub palette_open: bool,
    pub quickadd_open: bool,
    pub storage_prompt: bool,
    pub detail_open: bool,
    pub month_overflow: bool,
}

/// The single overlay one Esc press closes: the first open surface in
/// [`EscTarget`]'s documented priority order. Pure — unit-tested below.
pub fn next_esc_target(s: &OverlaySnapshot) -> EscTarget {
    for (open, target) in [
        (s.grid_card_drag, EscTarget::GridCardDrag),
        (s.grid_drag, EscTarget::GridDrag),
        (s.calendar_delete_modal, EscTarget::CalendarDelete),
        (s.template_delete_modal, EscTarget::TemplateDelete),
        (s.recurring_delete_modal, EscTarget::RecurringDelete),
        (s.calendar_share_modal, EscTarget::CalendarShare),
        (s.calendar_form_modal, EscTarget::CalendarForm),
        (s.oauth_wizard, EscTarget::OauthWizard),
        (s.migration_modal, EscTarget::MigrationModal),
        (s.reminder_editor_modal, EscTarget::ReminderEditor),
        (s.conflicts_modal, EscTarget::ConflictsModal),
        (s.ics_import_open, EscTarget::IcsImport),
        (s.backup_modal, EscTarget::BackupModal),
        (s.make_recurring_modal, EscTarget::MakeRecurringModal),
        (s.make_one_off_modal, EscTarget::MakeOneOff),
        (s.palette_open, EscTarget::Palette),
        (s.quickadd_open, EscTarget::QuickAdd),
        (s.storage_prompt, EscTarget::StoragePrompt),
        (s.detail_open, EscTarget::Detail),
        (s.month_overflow, EscTarget::MonthOverflow),
    ] {
        if open {
            return target;
        }
    }
    EscTarget::None
}

/// What a single-frame key press means (task D21): the pure half of
/// `handle_shortcuts`, unit-testable without an egui context. Escape is
/// deliberately absent — the cascade owns it (before any gate). Enter/Space
/// are deliberately absent too: gcalendar's event cards (time-grid cards,
/// agenda rows) are painted rects with pointer-only click senses — there is
/// no keyboard focus model for them, and egui itself does not activate
/// widgets on Enter/Space — so "activate focused card" is a documented
/// no-op, not something to fake (task D21 deliverable 3: a real
/// implementation needs a focus-traversal state + a focus ring painted in
/// the view renderers, which are outside this task's file scope).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// Ctrl+K — toggle the command palette.
    Palette,
    /// Ctrl+Alt+N — toggle Quick Add.
    QuickAddToggle,
    /// F5 / R — sync now.
    Sync,
    /// T — jump to today.
    Today,
    /// D / W / M / A — switch view.
    Day,
    Week,
    Month,
    Agenda,
    /// S — toggle the left sidebar (NOT settings — design copy D21).
    Sidebar,
    /// C — open Quick Add (create).
    Create,
    /// ← / → — step the period back / forward.
    PrevPeriod,
    NextPeriod,
}

/// The suppression state of the frame (task D21 deliverable 5):
/// - [`KeyGate::Typing`]: a widget has keyboard focus
///   (`egui_wants_keyboard_input`) — nothing fires (pre-existing gate).
/// - [`KeyGate::Overlay`]: no widget is focused but an overlay window or
///   grid gesture is open — combos (Ctrl+K, Ctrl+Alt+N, F5) stay live, the
///   single-press keys and ←/→ are suppressed (the design copy's "single-
///   press keys suppressed while any modal/editable focused"). The exact
///   overlay list is [`GCalendarApp::any_overlay_open`].
/// - [`KeyGate::Idle`]: plain canvas — everything fires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyGate {
    Idle,
    Overlay,
    Typing,
}

/// The key→action mapping for one pressed key. `ctrl`/`alt` are the frame's
/// modifier state, `gate` the suppression state. Returns `None` for keys
/// that are not shortcuts, and for single-press keys while
/// `gate == KeyGate::Overlay` or `gate == KeyGate::Typing`. Combos keep the
/// pre-existing modifier semantics: Ctrl+K ignores alt (as before),
/// Ctrl+Alt+N needs both, single-press keys need neither (shift is allowed,
/// matching the old `plain` helper). Pure — unit-tested below.
pub fn key_action(key: egui::Key, ctrl: bool, alt: bool, gate: KeyGate) -> Option<KeyAction> {
    if gate == KeyGate::Typing {
        return None;
    }
    // Combos stay live while an overlay is open (pre-existing behaviour).
    if key == egui::Key::K && ctrl {
        return Some(KeyAction::Palette);
    }
    if key == egui::Key::N && ctrl && alt {
        return Some(KeyAction::QuickAddToggle);
    }
    if key == egui::Key::F5 {
        return Some(KeyAction::Sync);
    }
    // Single-press keys + ←/→: suppressed while any overlay is open.
    if gate == KeyGate::Overlay {
        return None;
    }
    if ctrl || alt {
        return None;
    }
    match key {
        egui::Key::T => Some(KeyAction::Today),
        egui::Key::D => Some(KeyAction::Day),
        egui::Key::W => Some(KeyAction::Week),
        egui::Key::M => Some(KeyAction::Month),
        egui::Key::A => Some(KeyAction::Agenda),
        egui::Key::S => Some(KeyAction::Sidebar),
        egui::Key::R => Some(KeyAction::Sync),
        egui::Key::C => Some(KeyAction::Create),
        egui::Key::ArrowLeft => Some(KeyAction::PrevPeriod),
        egui::Key::ArrowRight => Some(KeyAction::NextPeriod),
        _ => None,
    }
}

/// The keys `handle_shortcuts` maps, in the historical priority order of the
/// old if-else chain (combos first, then the letters, then the new arrows,
/// F5 last). Only one action fires per frame: the first pressed key in this
/// order that maps to an action wins.
const SHORTCUT_KEYS: [egui::Key; 13] = [
    egui::Key::K,
    egui::Key::N,
    egui::Key::T,
    egui::Key::D,
    egui::Key::W,
    egui::Key::M,
    egui::Key::A,
    egui::Key::S,
    egui::Key::R,
    egui::Key::C,
    egui::Key::ArrowLeft,
    egui::Key::ArrowRight,
    egui::Key::F5,
];

// ---------------------------------------------------------------- task D32
// Responsive sidebar auto-collapse (design copy): when the window is narrower
// than the 720 px floor, the left sidebar collapses visually while the
// stored show/hide state (`sidebar_open`, written by the `S` shortcut and
// the ☰ topbar button) is preserved — the collapse never writes back — so
// widening the window again restores the stored state. The pure helper below
// keeps the threshold unit-testable without an egui context (see `mod
// tests` below); `ui::draw` applies it per frame from the viewport width.

/// The responsive floor for the left sidebar (design copy D32): a viewport
/// strictly narrower than this auto-collapses the sidebar. (The eframe
/// window's 900 × 560 minimum and the Tauri shell's 720 `minWidth` keep
/// interactive resizes at/above the floor today; the gate stays live for
/// programmatic resizes and any future lowered minimum.)
pub const SIDEBAR_AUTO_COLLAPSE_FLOOR_PX: f32 = 720.0;

/// Whether a viewport width auto-collapses the left sidebar (task D32).
/// Pure — unit-tested below.
pub fn sidebar_auto_collapsed(viewport_width: f32) -> bool {
    viewport_width < SIDEBAR_AUTO_COLLAPSE_FLOOR_PX
}

/// Any date in the current ISO week with the given weekday (1 = Monday …
/// 7 = Sunday) — used to render a recurrence hint's weekday name through
/// the shared `weekday_name` catalog (single ID source, no drift).
fn iso_weekday_date(now: DateTime<Utc>, iso: u32) -> NaiveDate {
    let target = iso.clamp(1, 7);
    let mut d = now.date_naive();
    let mut c = d.weekday().num_days_from_monday() as u32 + 1;
    for _ in 0..7 {
        if c == target {
            return d;
        }
        d = d + chrono::Duration::days(1);
        c = if c == 7 { 1 } else { c + 1 };
    }
    d
}

/// Translates a sign-in status string, falling back to the English template.
fn login_text(locale: &str, key: &str) -> String {
    gcalendar_i18n::tr(locale, key).unwrap_or_else(|| {
        match key {
            "login.needs_creds" => "sign-in needs GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET in the environment",
            "login.waiting" => "waiting for Google sign-in…",
            "login.timeout" => "sign-in timed out or was cancelled",
            "login.csrf" => "state mismatch (expected {}, got {}) — possible CSRF, sign in again",
            "login.exchange_failed" => "token exchange failed: {}",
            "login.userinfo_failed" => "could not resolve the signed-in profile: {}",
            "login.store_busy" => "sign-in ok but the store is busy: {}",
            "login.ok" => "signed in {}",
            "login.no_db" => "no database",
            "login.no_port" => "no free loopback port",
            _ => "",
        }
        .to_string()
    })
}

type Persisted = (
    Option<gcalendar_db::Db>,
    Vec<Account>,
    Vec<Calendar>,
    Vec<Event>,
    Vec<TaskList>,
    Vec<Task>,
    Vec<ConflictRecord>,
);

/// Reads the on-disk snapshot from `dir` (spec §5.4). `None` → keep the demo
/// snapshot (first run in this location).
fn load_persisted(dir: &std::path::Path) -> Option<Persisted> {
    let path = dir.join("gcalendar.db");
    if !path.exists() {
        return None;
    }
    let db = gcalendar_db::Db::open(path.to_string_lossy().as_ref()).ok()?;
    let accounts = db.list_accounts().ok()?;
    if accounts.is_empty() {
        return None;
    }
    let calendars = db.list_calendars(None).ok()?;
    let events = db
        .list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
        .ok()?;
    let task_lists = db.list_task_lists(None).ok()?;
    let mut tasks = Vec::new();
    for tl in &task_lists {
        if let Ok(t) = db.list_tasks(&tl.id) {
            tasks.extend(t);
        }
    }
    let conflicts = db.list_conflicts(None).ok()?;
    Some((Some(db), accounts, calendars, events, task_lists, tasks, conflicts))
}

/// Opens (creating if needed) the store inside `dir`.
fn open_fresh(dir: &std::path::Path) -> Option<gcalendar_db::Db> {
    let path = storage::prepare(dir).ok()?;
    gcalendar_db::Db::open(path.to_string_lossy().as_ref()).ok()
}

/// First run only: write the demo snapshot into the store.
fn seed(db: &gcalendar_db::Db) {
    for a in demo_accounts() {
        let _ = db.upsert_account(&a);
    }
    for c in demo_calendars() {
        let _ = db.upsert_calendar(&c);
    }
    for e in demo_events() {
        let _ = db.upsert_event(&e);
    }
    for tl in demo_task_lists() {
        let _ = db.upsert_task_list(&tl);
    }
    for t in demo_tasks() {
        let _ = db.upsert_task(&t);
    }
}

/// Persist the signed-in account: refresh an existing row by email, or create
/// a new one (the first account becomes primary). Re-opens the store so the
/// OAuth thread never blocks the window; returns the account id.
fn login_upsert_account(
    db_path: Option<&str>,
    email: &str,
    name: Option<String>,
    tokens: &gcalendar_google::auth::OAuthTokens,
) -> Option<String> {
    let _ = tokens;
    let Some(p) = db_path else { return None };
    let db = gcalendar_db::Db::open(p).ok()?;
    let now = SystemClock.now();
    let existing = db
        .list_accounts()
        .ok()
        .unwrap_or_default()
        .into_iter()
        .find(|a| a.account_email == email);
    let account = match existing {
        Some(mut a) => {
            a.status = AccountStatus::Connected;
            a.display_name = name.clone().or(a.display_name);
            a.updated_at = now;
            a.revoked_at = None;
            a
        }
        None => {
            // unified mint shared with the Tauri shell (was inline here:
            // `acc-<epoch-nanos>`, the same shape the helper produces)
            let id = gcalendar_native::new_account_id();
            Account {
                id,
                provider: "google".into(),
                account_email: email.into(),
                display_name: name,
                is_primary: db.list_accounts().ok().unwrap_or_default().is_empty(),
                status: AccountStatus::Connected,
                created_at: now,
                updated_at: now,
                revoked_at: None,
            }
        }
    };
    if db.upsert_account(&account).is_ok() {
        Some(account.id)
    } else {
        None
    }
}

/// Open the default browser (per-OS launcher; best effort).
///
/// Windows: `rundll32 url.dll,FileProtocolHandler <url>` spawns the handler
/// directly — no cmd.exe in between. Going through `cmd /c start "" <url>`
/// would split the authorize URL at every unquoted `&` (dropping
/// `redirect_uri`/`scope`) and let cmd.exe expand `%xx` sequences.
fn open_browser(url: &str) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

/// Keyring namespace shared with the Tauri shell (spec §5.5). The native crate
/// owns the canonical constants; these mirror them for the direct keyring calls.
const KEYRING_SERVICE: &str = gcalendar_native::KEYRING_SERVICE;

fn token_entry(account_id: &str) -> Option<keyring::Entry> {
    keyring::Entry::new(KEYRING_SERVICE, &gcalendar_native::keyring_token_key(account_id)).ok()
}

fn load_tokens(account_id: &str) -> Option<gcalendar_google::auth::OAuthTokens> {
    let e = token_entry(account_id)?;
    serde_json::from_str(&e.get_password().ok()?).ok()
}

/// Writes the tokens to the OS keyring; `true` only when the write actually
/// landed. Callers that create the account row must not report plain success
/// on `false` — the row would exist with the tokens lost (the login flow warns
/// instead; the sync loop retries the write on the next pass).
fn save_tokens(account_id: &str, t: &gcalendar_google::auth::OAuthTokens) -> bool {
    if let Some(e) = token_entry(account_id)
        && let Ok(raw) = serde_json::to_string(t)
    {
        return e.set_password(&raw).is_ok();
    }
    false
}

/// Drops the stored credentials for an account (account removal, FR-18).
fn delete_tokens(account_id: &str) {
    if let Some(e) = token_entry(account_id) {
        let _ = e.delete_credential();
    }
}

/// Writes the install's OAuth client credentials to the OS keyring under
/// `oauth_client` (task B7) — same service + IO pattern as the per-account
/// tokens, JSON shape pinned by `gcalendar_native::OAuthClientCreds`. This
/// is the only writer; reads go through
/// `gcalendar_google::auth::load_keyring_client` (shared with the Tauri
/// shell's resolution path). `Err` carries the keyring error for the
/// wizard's status line.
fn write_oauth_client(c: &gcalendar_native::OAuthClientCreds) -> Result<(), String> {
    let entry = keyring::Entry::new(
        KEYRING_SERVICE,
        gcalendar_native::KEYRING_OAUTH_CLIENT_KEY,
    )
    .map_err(|e| e.to_string())?;
    let raw = serde_json::to_string(c).map_err(|e| e.to_string())?;
    entry.set_password(&raw).map_err(|e| e.to_string())
}

/// Opens a URL only when it is an `https:` link (conference join, maps).
/// Blocks `javascript:`, `data:`, `file:` and friends coming from remote data.
fn open_https(url: &str) -> bool {
    if url.trim().starts_with("https://") {
        open_browser(url);
        true
    } else {
        false
    }
}

/// The install's client credentials: keyring `oauth_client` first, then the
/// GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET environment variables — the
/// precedence lives in `gcalendar_google::auth::client_credentials` (pinned
/// by its unit tests). The placeholder tuple keeps the sync path's
/// "unconfigured" behaviour identical to before the wizard existed: sync
/// fails per account with the placeholder client instead of skipping.
fn client_creds() -> (String, String) {
    match gcalendar_google::auth::client_credentials() {
        Some(c) => (c.client_id, c.client_secret),
        None => (
            gcalendar_google::auth::CLIENT_ID_PLACEHOLDER.to_string(),
            gcalendar_google::auth::CLIENT_SECRET_PLACEHOLDER.to_string(),
        ),
    }
}

/// The Google Cloud Console API library the wizard's step-1 "Open" button
/// points at (task D28) — the same target the reference shell's wizard uses.
const OAUTH_CONSOLE_URL: &str = "https://console.cloud.google.com/apis/library";

/// Fixed inner width of the wizard window (task D28): the reference modal is
/// `max-w-lg` (32rem = 512 px); egui has no rem, so the pixel value is pinned.
const OAUTH_WIZARD_WIDTH: f32 = 512.0;

/// 0.22.0: the OAuth wizard modal's Area id — the ONE source for both the
/// `ModalSpec.id` and the open-path fade reset.
fn oauth_wizard_area_id() -> egui::Id {
    egui::Id::unique("oauth-wizard-window")
}

/// Step-completion predicate for the 3-step OAuth wizard (task D28).
///
/// - Steps 1 and 2 are Google-Console instructions with no in-app input, so
///   they count as complete as soon as the wizard is open.
/// - Step 3 ("Enter Client ID & Secret") is complete once a client id is
///   available: either in the draft fields or already stored (the keyring /
///   env fallback folded into `has_saved`). The secret stays optional for a
///   public desktop client (SECURITY.md) — an empty secret must not block the
///   step, mirroring the save path, which only requires the id.
///
/// `step` is 1-based; any other value is never complete.
fn oauth_step_complete(step: u8, client_id: &str, client_secret: &str, has_saved: bool) -> bool {
    let _ = client_secret; // optional for a public client (see above)
    match step {
        1 | 2 => true,
        3 => has_saved || !client_id.trim().is_empty(),
        _ => false,
    }
}

/// The first wizard step that is **not** yet complete (1..=3), or `0` when
/// every step is satisfied (task D28). Steps 1-2 are console instructions
/// (never the blocker), so this is 3 until a client id exists, then 0 — the
/// single source for "is the Connect pill enabled" and which step header is
/// still outstanding.
fn oauth_first_incomplete_step(client_id: &str, client_secret: &str, has_saved: bool) -> u8 {
    (1..=3u8)
        .find(|s| !oauth_step_complete(*s, client_id, client_secret, has_saved))
        .unwrap_or(0)
}

/// Saves the wizard's draft credentials to the OS keyring (task B7/D28).
/// Returns `true` on success and updates the wizard's stored snapshot; on a
/// missing id or a keyring error it sets the status line and returns `false`.
/// Shared by the Save button and the Connect pill so both persist identically.
fn save_oauth_draft(app: &mut GCalendarApp) -> bool {
    let tr = |key: &str| gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
    let id = app
        .oauth_wizard
        .as_ref()
        .map(|w| w.id_draft.trim().to_string())
        .unwrap_or_default();
    if id.is_empty() {
        app.status_line = tr("oauth.missing");
        return false;
    }
    let secret = app
        .oauth_wizard
        .as_ref()
        .map(|w| w.secret_draft.trim().to_string())
        .unwrap_or_default();
    let creds = gcalendar_native::OAuthClientCreds {
        client_id: id,
        client_secret: secret,
    };
    match write_oauth_client(&creds) {
        Ok(()) => {
            if let Some(w) = app.oauth_wizard.as_mut() {
                w.stored = Some(creds);
                w.test_msg = None;
            }
            app.status_line = tr("oauth.saved");
            true
        }
        Err(e) => {
            let tpl = tr("oauth.save_failed");
            app.status_line = gcalendar_i18n::fmt_msg(&tpl, &[&e]);
            false
        }
    }
}

/// One numbered step header (task D28): an accent circle with the step digit
/// followed by the localized title. Steps 1-2 carry no in-app input; step 3
/// introduces the client id / secret fields.
fn oauth_step_header(ui: &mut egui::Ui, n: u8, title: &str, t: &ui::Tokens) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        // numbered badge: accent-filled circle + digit in the panel colour
        // (the same on-colour the time-chip uses, so contrast holds in both
        // themes without a dedicated on-accent token).
        let d = 20.0;
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(d), egui::Sense::hover());
        let painter = ui.painter();
        painter.circle_filled(rect.center(), d / 2.0, t.accent);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            n.to_string(),
            egui::FontId::proportional(11.0),
            t.canvas,
        );
        ui.label(egui::RichText::new(title).strong().size(14.0).color(t.text));
    });
}

/// The in-app OAuth client-credentials wizard (task B7, 3-step layout task
/// D28): numbered step headers (1 Create Project & Enable APIs with an "Open
/// Google Cloud Console" border pill · 2 Create OAuth Client (Desktop) · 3
/// Enter Client ID & Secret), a saved-credentials notice when credentials are
/// already stored, the client id / masked secret fields, Save → OS keyring +
/// status line, a dry-run Test, and a primary Connect accent pill bound to the
/// loopback login (`login_in_flight` / `login_rx` / wizard `connected` state).
/// Drawn from `update` while `oauth_wizard` is `Some`; every value shown comes
/// from the snapshot taken at open time — the keyring is never touched per frame.
fn draw_oauth_wizard(ctx: &egui::Context, app: &mut GCalendarApp) {
    let locale = app.locale.clone();
    let tr = |key: &str| gcalendar_i18n::tr(&locale, key).unwrap_or_default();
    let t = ui::tokens(app.dark);
    // Read the login state before the window closure borrows `app`: the
    // Connect pill's connecting/connected states (task D28).
    let login_in_flight = app.login_in_flight;
    let mut save = false;
    let mut test = false;
    let mut connect = false;
    let spec = ui::ModalSpec {
        id: oauth_wizard_area_id(),
        title_key: "oauth.title",
        pos: [430.0, 150.0],
        min_width: OAUTH_WIZARD_WIDTH,
        max_width: Some(OAUTH_WIZARD_WIDTH),
        close_on_outside: false,
    };
    let result = ui::show_modal(ctx, &locale, &t, app.animation, spec, |ui| {
            let Some(wiz) = app.oauth_wizard.as_mut() else { return };
            // where credentials currently come from: a saved-credentials
            // notice (+ masked preview) when the keyring already holds them,
            // otherwise the env / missing hint (task D28)
            if let Some(stored) = wiz.stored.as_ref() {
                egui::Frame::NONE
                    .fill(t.accent_container)
                    .corner_radius(8.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(tr("oauth.saved_credentials_notice"))
                                    .color(t.on_accent_container)
                                    .size(12.0),
                            )
                            .wrap(),
                        );
                    });
                ui.add_space(4.0);
                // masked preview of what is stored (client id shown, secret as
                // dots + first/last 3 chars; empty secret → no second part)
                let secret_part = if stored.client_secret.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", mask_secret(&stored.client_secret))
                };
                ui.monospace(format!("{}{secret_part}", stored.client_id));
            } else {
                let hint =
                    if wiz.from_env { tr("oauth.from_env") } else { tr("oauth.missing") };
                ui.add(
                    egui::Label::new(egui::RichText::new(hint).color(t.muted).size(12.0))
                        .wrap(),
                );
            }
            ui.add_space(8.0);
            // step 1 — create project & enable APIs (+ console border pill)
            oauth_step_header(ui, 1, &tr("oauth.step1_title"), &t);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.add_space(28.0); // align under the step-1 title text
                let console = ui.add(
                    egui::Button::new(
                        egui::RichText::new(tr("oauth.open_console"))
                            .color(t.accent)
                            .size(12.0),
                    )
                    .fill(t.surface)
                    .stroke(egui::Stroke::new(1.0, t.border))
                    .corner_radius(999.0),
                );
                if console.clicked() {
                    open_https(OAUTH_CONSOLE_URL);
                }
            });
            ui.add_space(8.0);
            // step 2 — create the OAuth client (desktop app)
            oauth_step_header(ui, 2, &tr("oauth.step2_title"), &t);
            ui.add_space(8.0);
            // step 3 — enter client id & secret
            oauth_step_header(ui, 3, &tr("oauth.step3_title"), &t);
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tr("oauth.client_id")).color(t.text2).size(12.0));
            // 0.27.0: capture the field rect — the headless test harness
            // (wizard_paste/typed-text regression guards) clicks these live
            // rects, because the P12 bundled Inter font shifted the metrics
            // off the 0.22.0-era hardcoded screen points.
            let id_resp = ui.add(egui::TextEdit::singleline(&mut wiz.id_draft));
            wiz.id_field_rect = Some(id_resp.rect);
            ui.add_space(4.0);
            ui.label(egui::RichText::new(tr("oauth.client_secret")).color(t.text2).size(12.0));
            let secret_resp = ui.add(
                egui::TextEdit::singleline(&mut wiz.secret_draft).password(true),
            );
            wiz.secret_field_rect = Some(secret_resp.rect);
            if let Some(msg) = wiz.test_msg.as_ref() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(egui::RichText::new(msg.clone()).color(t.text2).size(12.0))
                        .wrap(),
                );
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(4.0);
            // footer: Save + Test (left) … Connect accent pill (right, D28).
            // The pill is enabled only when step 3 is complete and no login is
            // running; its label tracks the connecting / connected states.
            let has_saved = wiz.stored.is_some() || wiz.from_env;
            let connect_ready =
                oauth_first_incomplete_step(&wiz.id_draft, &wiz.secret_draft, has_saved) == 0;
            let connected = wiz.connected;
            let connect_label = if connected {
                tr("oauth.connected")
            } else if login_in_flight {
                tr("oauth.connecting")
            } else {
                tr("oauth.start_connect")
            };
            let connect_enabled = connect_ready && !login_in_flight && !connected;
            ui.horizontal(|ui| {
                if ui.button(tr("oauth.save")).clicked() {
                    save = true;
                }
                if ui.button(tr("oauth.test")).clicked() {
                    test = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let resp = ui.add_enabled(
                        connect_enabled,
                        egui::Button::new(
                            egui::RichText::new(connect_label).color(t.canvas).strong(),
                        )
                        .fill(t.accent)
                        .corner_radius(999.0),
                    );
                    if resp.clicked() {
                        connect = true;
                    }
                });
            });
        });
    if result.chrome_close_clicked {
        app.oauth_wizard = None;
    }
    if save {
        // Save → OS keyring + status line. The id is required; the secret may
        // stay empty (public client, SECURITY.md). Logic unchanged from task
        // B7, now shared with the Connect pill via `save_oauth_draft`.
        save_oauth_draft(app);
    }
    if test {
        app.start_oauth_test();
    }
    if connect {
        // Connect (task D28): persist a typed draft first (if any), then start
        // the loopback login. Stored / env credentials connect directly.
        let has_draft = app
            .oauth_wizard
            .as_ref()
            .map(|w| !w.id_draft.trim().is_empty())
            .unwrap_or(false);
        let has_creds = app
            .oauth_wizard
            .as_ref()
            .map(|w| w.stored.is_some() || w.from_env)
            .unwrap_or(false);
        if has_draft {
            if save_oauth_draft(app) {
                app.start_login(ctx);
            }
        } else if has_creds {
            app.start_login(ctx);
        } else {
            app.status_line =
                gcalendar_i18n::tr(&app.locale, "oauth.missing").unwrap_or_default();
        }
    }
}

/// Masked preview of a secret for the wizard (task B7): first/last 3 chars
/// around a fixed run of six dots; secrets shorter than 10 chars mask
/// entirely (a fixed-6-dot mask would expose them). Never reveals the
/// middle of a long secret.
fn mask_secret(s: &str) -> String {
    let n = s.chars().count();
    if n < 10 {
        return "••••••".to_string();
    }
    let head: String = s.chars().take(3).collect();
    let tail: String = s.chars().skip(n - 3).collect();
    format!("{head}••••••{tail}")
}

fn demo_conflicts(now: &DateTime<Utc>) -> Vec<ConflictRecord> {
    vec![ConflictRecord {
        id: "cf-1".into(),
        account_id: data::WORK.into(),
        entity: "event:ev-standup".into(),
        reason: "conflict.reason.both".into(),
        local_json: "{\"summary\":\"Standup (local)\"}".into(),
        remote_json: "{\"summary\":\"Standup (google)\"}".into(),
        created_at: *now,
        expires_at: *now + chrono::Duration::days(gcalendar_core::policy::CONFLICT_TTL_DAYS),
    }]
}

/// 0.4.1: label parser for [`gcalendar_core::policy::summarize_conflicts`] —
/// one-line "summary" from a conflict snapshot JSON plus its change time
/// (`startAt`/`start_at`, else `updatedAt`/`updated_at`, RFC 3339). `None`
/// for empty/garbage payloads (the summary then falls back to `created_at`).
fn parse_conflict_label(json: &str) -> Option<(String, DateTime<Utc>)> {
    let raw = json.trim();
    if raw.is_empty() || raw == "{}" {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    let label = v
        .get("summary")
        .or_else(|| v.get("title"))
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let time = v
        .get("startAt")
        .or_else(|| v.get("start_at"))
        .or_else(|| v.get("updatedAt"))
        .or_else(|| v.get("updated_at"))
        .and_then(|x| x.as_str())
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|d| d.with_timezone(&Utc));
    if label.is_empty() && time.is_none() {
        return None;
    }
    Some((label, time.unwrap_or_default()))
}

fn save_png(ctx: &egui::Context, app: &mut GCalendarApp, path: &str) {
    // 0.38: `Context::screen_rect` is gone; the viewport rect (the full area
    // egui was given, == the old screen rect for a plain window) replaces it.
    let size = ctx.viewport_rect().size();
    let w = size.x.max(1.0);
    let h = size.y.max(1.0);
    let rgba = snap::capture(app, [w, h]);
    if rgba.is_empty() {
        return;
    }
    let Some(bytes) = snap::encode_png(w as usize, h as usize, &rgba) else {
        return;
    };
    if let Some(parent) = std::path::Path::new(path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, bytes);
}

impl eframe::App for GCalendarApp {
    /// Per-frame bookkeeping: runs before every `ui` call, and — unlike the
    /// old 0.31 `update` — also while the window is hidden, so the sync poll
    /// and the reminder scheduler keep ticking in the background. No ui is
    /// shown here (egui 0.38 runs no pass for hidden windows).
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_login();
        self.poll_sync();
        // 0.24.0: new sync-log lines must repaint the log panel right away
        // (the panel reads `sync_log_lines` every frame; dirty is only the
        // wake-up for an otherwise idle UI).
        if self.sync_log_dirty {
            self.sync_log_dirty = false;
            ctx.request_repaint();
        }
        self.poll_oauth_test();
        self.poll_vault(ctx);
        self.tick_reminders();
        self.handle_shortcuts(ctx);
        self.maybe_auto_sync(ctx);
        // task D6/N29: after the shortcuts, so a key-driven view/anchor switch
        // is detected in the same pass and scrolls on this frame's `ui`.
        self.track_grid_scroll(ctx);
        // 0.34.0 (P34): dropped .ics files import (raw.dropped_files; desktop
        // only). Runs before ui() so the import lands in the same frame.
        self.handle_dropped_ics(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frame += 1;
        // 0.4.2: follow OS theme changes live while the mode is `System`.
        // Re-resolve per frame; an explicit Light/Dark choice wins.
        let system_dark = ui.ctx().system_theme() == Some(egui::Theme::Dark);
        if system_dark != self.last_system_dark || self.theme_mode != ThemeMode::System {
            self.last_system_dark = system_dark;
            let dark = resolve_theme(self.theme_mode, system_dark);
            if dark != self.dark {
                self.dark = dark;
                ui::install(ui.ctx(), dark);
            }
        }
        ui::draw(ui, self);
        // task B7: the credentials wizard floats above every view, drawn
        // from the login plumbing (ui.rs stays untouched for the other
        // agents working in parallel).
        if self.oauth_wizard.is_some() {
            draw_oauth_wizard(ui.ctx(), self);
        }

        if let Some(path) = self.screenshot.clone() {
            if self.frame >= SCREENSHOT_FRAMES {
                save_png(ui.ctx(), self, &path);
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ui.ctx().request_repaint();
            }
        }
    }
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut screenshot: Option<String> = None;
    let mut view: Option<ViewMode> = None;
    let mut locale: Option<String> = None;
    let mut data_dir: Option<std::path::PathBuf> = None;
    let mut i = 1;
    while i < args.len() {
        if args[i] == "--screenshot" {
            match args.get(i + 1) {
                Some(p) if !p.is_empty() => screenshot = Some(p.clone()),
                _ => {
                    eprintln!("gcalendar: --screenshot expects a .png path");
                    std::process::exit(2);
                }
            }
            i += 2;
        } else if args[i] == "--data-dir" {
            data_dir = args
                .get(i + 1)
                .map(|v| std::path::PathBuf::from(v));
            i += 2;
        } else if args[i] == "--view" {
            match args.get(i + 1).map(|v| v.as_str()) {
                Some("month") => view = Some(ViewMode::Month),
                Some("week") => view = Some(ViewMode::Week),
                Some("day") => view = Some(ViewMode::Day),
                Some("agenda") => view = Some(ViewMode::Agenda),
                other => {
                    eprintln!(
                        "gcalendar: --view expects month|week|day|agenda, got {:?}",
                        other.unwrap_or("")
                    );
                    std::process::exit(2);
                }
            }
            i += 2;
        } else if args[i] == "--locale" {
            locale = args.get(i + 1).cloned();
            i += 2;
        } else {
            i += 1;
        }
    }

    let mut builder = egui::ViewportBuilder::default()
        .with_inner_size([1180.0, 720.0])
        .with_min_inner_size([900.0, 560.0])
        .with_title("gcalendar");
    if screenshot.is_some() {
        // Do not steal focus; on Windows also sit behind other windows so the
        // check never blocks what the person is doing. The window keeps drawing.
        builder = builder.with_active(false).with_window_level(egui::WindowLevel::AlwaysOnBottom);
    }

    let native_options = eframe::NativeOptions {
        viewport: builder,
        ..Default::default()
    };

    eframe::run_native(
        "gcalendar",
        native_options,
        Box::new(move |cc| {
            Ok(Box::new(GCalendarApp::new(
                cc,
                screenshot.clone(),
                view,
                locale.clone(),
                data_dir.clone(),
            )))
        }),
    )
}

/// Kept so the domain types are all exercised by the compiler.
#[allow(dead_code)]
fn _domain_surface() {
    let _ = (
        Attendee { email: String::new(), display_name: None, response_status: None, optional: false },
        Conference { name: String::new(), entry_point: String::new() },
        EventStatus::Confirmed,
        Visibility::Default,
        TaskStatus::NeedsAction,
        AccountStatus::Connected,
        Reminder { method: ReminderMethod::Popup, amount: 0, unit: ReminderUnit::Minute },
        Account {
            id: String::new(),
            provider: "google".into(),
            account_email: String::new(),
            display_name: None,
            is_primary: true,
            status: AccountStatus::Connected,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            revoked_at: None,
        },
        TaskList {
            id: String::new(),
            account_id: String::new(),
            external_id: None,
            title: String::new(),
            etag: None,
            deleted_at: None,
        },
        Task {
            id: String::new(),
            account_id: String::new(),
            task_list_id: String::new(),
            external_id: None,
            title: String::new(),
            notes: None,
            status: TaskStatus::NeedsAction,
            due: None,
            parent_task_id: None,
            position: None,
            etag: None,
            deleted_at: None,
        },
        Color32::BLACK,
        FontId::default(),
        Rect::NOTHING,
        Sense::click(),
        Stroke::new(1.0_f32, Color32::BLACK),
        TextFormat::default(),
        Vec2::ZERO,
        gcalendar_core::lww_resolve(false, None, None, None),
        gcalendar_core::occurrence_starts("FREQ=DAILY", Utc::now().naive_utc(), Utc::now().naive_utc(), Utc::now().naive_utc()),
        Utc.from_utc_datetime(&NaiveDate::from_ymd_opt(2026, 12, 15).unwrap().and_hms_opt(9, 0, 0).unwrap()),
    );
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;
    use chrono::Utc;
    use eframe::egui;

    use super::{
        oauth_wizard_area_id, resolve_theme, DeleteCalendarOutcome, EscTarget, GCalendarApp,
        KeyAction, KeyGate, MotionMode, OAuthWizard, OverlaySnapshot, QuickAddMode, SearchFilter,
        SystemClock, SYNC_LOG_CAP, ThemeMode, ViewMode,
        data::{demo_accounts, demo_calendars, demo_events, demo_task_lists, demo_tasks},
        demo_conflicts, draw_oauth_wizard, event_insert_op_payload, event_reminders_op_payload,
        event_update_op_payload,
        key_action, mask_secret, nav_dir_between,
        next_esc_target, oauth_first_incomplete_step, oauth_step_complete,
        pending_events_for_calendar, plan_calendar_delete, resolve_motion_tier,
        sidebar_auto_collapsed, ui,
        SIDEBAR_AUTO_COLLAPSE_FLOOR_PX, REMINDER_TICK_SECS,
    };
    use crate::storage::DataLocation;
    use gcalendar_core::Clock as _; // brings `SystemClock::now` into scope
    use gcalendar_core::models::{Reminder, ReminderMethod, ReminderUnit};

    // ---- 0.4.2 appearance: theme resolution + animation scale ----

    #[test]
    fn resolve_theme_follows_system_only_in_system_mode() {
        assert!(resolve_theme(ThemeMode::System, true));
        assert!(!resolve_theme(ThemeMode::System, false));
        assert!(!resolve_theme(ThemeMode::Light, true));
        assert!(!resolve_theme(ThemeMode::Light, false));
        assert!(resolve_theme(ThemeMode::Dark, false));
        assert!(resolve_theme(ThemeMode::Dark, true));
        assert_eq!(ThemeMode::from_stored("dark"), ThemeMode::Dark);
        assert_eq!(ThemeMode::from_stored("light"), ThemeMode::Light);
        assert_eq!(ThemeMode::from_stored("system"), ThemeMode::System);
        assert_eq!(ThemeMode::from_stored("garbage"), ThemeMode::System);
        assert_eq!(ThemeMode::Dark.key(), "dark");
    }

    #[test]
    fn animation_tiers_map_from_stored() {
        assert_eq!(MotionMode::from_stored("off"), MotionMode::Off);
        assert_eq!(MotionMode::from_stored("minimal"), MotionMode::Minimal);
        assert_eq!(MotionMode::from_stored("nope"), MotionMode::Full);
        assert_eq!(MotionMode::Minimal.key(), "minimal");
    }

    // ---- task D34: the calendar delete gate ----

    fn d34_cal(is_primary: bool) -> gcalendar_core::models::Calendar {
        gcalendar_core::models::Calendar {
            id: "cal-x".into(),
            account_id: "acc".into(),
            external_id: Some("g-cal-x".into()),
            summary: "Team".into(),
            description: None,
            time_zone: Some("UTC".into()),
            color_id: None,
            is_primary,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn delete_gate_blocks_primary_upstream() {
        // The primary calendar never reaches the store cascade, whatever the
        // queue says (src-analysis #89).
        assert_eq!(
            plan_calendar_delete(Some(&d34_cal(true)), 0, 3),
            DeleteCalendarOutcome::PrimaryBlocked
        );
        assert_eq!(
            plan_calendar_delete(Some(&d34_cal(true)), 7, 3),
            DeleteCalendarOutcome::PrimaryBlocked
        );
    }

    #[test]
    fn delete_gate_blocks_while_events_are_queued() {
        assert_eq!(
            plan_calendar_delete(Some(&d34_cal(false)), 2, 5),
            DeleteCalendarOutcome::PendingEvents(2)
        );
        // exactly one queued op still blocks
        assert_eq!(
            plan_calendar_delete(Some(&d34_cal(false)), 1, 0),
            DeleteCalendarOutcome::PendingEvents(1)
        );
    }

    #[test]
    fn delete_gate_allows_quiet_non_primary_calendars() {
        assert_eq!(
            plan_calendar_delete(Some(&d34_cal(false)), 0, 4),
            DeleteCalendarOutcome::Deleted(4)
        );
        // zero events is a plain calendar-row delete
        assert_eq!(
            plan_calendar_delete(Some(&d34_cal(false)), 0, 0),
            DeleteCalendarOutcome::Deleted(0)
        );
    }

    #[test]
    fn delete_gate_unknown_calendar_is_not_found() {
        assert_eq!(
            plan_calendar_delete(None, 0, 0),
            DeleteCalendarOutcome::NotFound
        );
    }

    // ---- task D34: the pending-events guard join ----

    fn d34_ev(id: &str, calendar: &str) -> gcalendar_core::models::Event {
        gcalendar_core::models::Event {
            id: id.into(),
            account_id: "acc".into(),
            calendar_id: calendar.into(),
            external_id: None,
            source_key: None,
            summary: format!("event {id}"),
            description: None,
            location: None,
            start: Utc.with_ymd_and_hms(2026, 12, 19, 9, 0, 0).unwrap(),
            end: Utc.with_ymd_and_hms(2026, 12, 19, 10, 0, 0).unwrap(),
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
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn pending_guard_counts_only_this_calendars_queued_events() {
        let events = [d34_ev("e1", "cal-x"), d34_ev("e2", "cal-other")];
        let pending = vec![
            "e1".to_string(),
            "e2".to_string(),
            "gone".to_string(), // op for a row not in the snapshot
        ];
        assert_eq!(pending_events_for_calendar(&pending, &events, "cal-x"), 1);
        assert_eq!(
            pending_events_for_calendar(&pending, &events, "cal-other"),
            1
        );
        assert_eq!(pending_events_for_calendar(&pending, &events, "cal-none"), 0);
    }

    #[test]
    fn pending_guard_dedupes_and_covers_tombstoned_rows() {
        // two queued ops for the same event count as one guarded event
        let events = [d34_ev("e1", "cal-x")];
        let mut tombstoned = d34_ev("e3", "cal-x");
        tombstoned.deleted_at = Some(Utc.with_ymd_and_hms(2026, 12, 18, 9, 0, 0).unwrap());
        let events = [events[0].clone(), tombstoned];
        let pending = vec![
            "e1".to_string(),
            "e1".to_string(),
            "e3".to_string(),
        ];
        assert_eq!(pending_events_for_calendar(&pending, &events, "cal-x"), 2);
        // empty queue — never blocked
        assert_eq!(pending_events_for_calendar(&[], &events, "cal-x"), 0);
    }

    // ---- task D35: reminders-only saves ----

    /// The op payload carries the per-event overrides (`useDefault=false` +
    /// `overrides`) and the B9 `sendUpdates=none` control field, so a
    /// reminder-only save never notifies attendees.
    #[test]
    fn d35_reminders_op_payload_carries_overrides_and_send_updates_none() {
        let mut e = d34_ev("e1", "cal-x");
        e.reminders = vec![
            Reminder {
                method: ReminderMethod::Popup,
                amount: 10,
                unit: ReminderUnit::Minute,
            },
            Reminder {
                method: ReminderMethod::Email,
                amount: 1,
                unit: ReminderUnit::Day,
            },
        ];
        let payload = event_reminders_op_payload(&e);
        assert_eq!(payload["calendarId"], "cal-x");
        assert_eq!(payload["reminders"]["useDefault"], false);
        let overrides = payload["reminders"]["overrides"].as_array().unwrap();
        assert_eq!(overrides.len(), 2);
        assert_eq!(overrides[0]["method"], "popup");
        assert_eq!(overrides[0]["minutes"], 10);
        assert_eq!(overrides[1]["method"], "email");
        // units fold into minutes on the wire (1 day = 1440)
        assert_eq!(overrides[1]["minutes"], 1440);
        assert_eq!(payload["sendUpdates"], "none");
        // a minimal PATCH body: nothing but calendarId/reminders/sendUpdates
        assert_eq!(payload.as_object().unwrap().len(), 3);
    }

    /// An emptied editor ("no reminders") serializes to empty overrides —
    /// `useDefault=false` + `[]` is Google's "never remind" state.
    #[test]
    fn d35_reminders_op_payload_empty_overrides_when_no_reminders() {
        let e = d34_ev("e1", "cal-x");
        let payload = event_reminders_op_payload(&e);
        assert_eq!(payload["reminders"]["useDefault"], false);
        assert_eq!(payload["reminders"]["overrides"], serde_json::json!([]));
        assert_eq!(payload["sendUpdates"], "none");
    }

    /// The reminder edit survives the store round-trip: `upsert_event` writes
    /// `Event.reminders` (the `reminder_json` column) and `list_events` reads
    /// them back; the queued op carries the same overrides to the flush.
    #[test]
    fn d35_reminder_edit_persist_round_trip() {
        let db = gcalendar_db::Db::open_in_memory().unwrap();
        db.upsert_account(&gcalendar_core::models::Account {
            id: "acc".into(),
            provider: "google".into(),
            account_email: "u@e.c".into(),
            display_name: None,
            is_primary: true,
            status: gcalendar_core::models::AccountStatus::Connected,
            created_at: Utc.with_ymd_and_hms(2026, 12, 19, 9, 0, 0).unwrap(),
            updated_at: Utc.with_ymd_and_hms(2026, 12, 19, 9, 0, 0).unwrap(),
            revoked_at: None,
        })
        .unwrap();
        let mut e = d34_ev("e1", "cal-x");
        e.reminders = vec![Reminder {
            method: ReminderMethod::Email,
            amount: 30,
            unit: ReminderUnit::Minute,
        }];
        db.upsert_event(&e).unwrap();
        // the edit is durable …
        let evs = db
            .list_events(
                Some(&["acc".to_string()]),
                Utc.with_ymd_and_hms(2026, 12, 19, 0, 0, 0).unwrap(),
                Utc.with_ymd_and_hms(2026, 12, 19, 23, 59, 59).unwrap(),
            )
            .unwrap();
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].reminders.len(), 1);
        assert_eq!(evs[0].reminders[0].method, ReminderMethod::Email);
        assert_eq!(evs[0].reminders[0].amount, 30);
        // … and the queued op carries it (same shape the flush PATCHes).
        let payload = event_reminders_op_payload(&e);
        db.enqueue(
            "acc",
            "event",
            "e1",
            "update",
            "op-e1-reminders",
            Some(&payload.to_string()),
            None,
            0,
        )
        .unwrap();
        let ops = db.pending_ops("acc").unwrap();
        assert_eq!(ops.len(), 1);
        let queued: serde_json::Value =
            serde_json::from_str(ops[0].4.as_deref().unwrap()).unwrap();
        assert_eq!(queued["reminders"]["overrides"][0]["method"], "email");
        assert_eq!(queued["reminders"]["overrides"][0]["minutes"], 30);
        assert_eq!(queued["sendUpdates"], "none");
    }

    // ---- 0.9.0: the update op carries the edited recurrence lines ----

    #[test]
    fn event_update_op_payload_carries_recurrence_lines_and_omits_them_when_not_recurring() {
        // Non-recurring: no `recurrence` key at all (PATCH leaves it untouched).
        let plain = d34_ev("e1", "cal-x");
        let payload = event_update_op_payload(&plain);
        assert!(payload.get("recurrence").is_none());
        assert_eq!(payload["calendarId"], "cal-x");

        // Skip this occurrence: the edited master's rule + EXDATE ride along
        // as Google `recurrence` lines so the skip reaches the remote series.
        let mut e = d34_ev("e1", "cal-x");
        e.rrule = Some("FREQ=WEEKLY;BYDAY=SU".into());
        e.exdates = vec!["20261220T090000Z".into()];
        let payload = event_update_op_payload(&e);
        assert_eq!(
            payload["recurrence"],
            serde_json::json!(["RRULE:FREQ=WEEKLY;BYDAY=SU", "EXDATE:20261220T090000Z"]),
        );

        // End this and following: the UNTIL cut is in the RRULE line; rdates
        // (if any) are sent after EXDATE in RFC 5545 order.
        let mut cut = d34_ev("e2", "cal-x");
        cut.rrule = Some("FREQ=WEEKLY;BYDAY=SU;UNTIL=20261220T085959Z".into());
        cut.rdates = vec!["20261227T090000Z".into()];
        let payload = event_update_op_payload(&cut);
        assert_eq!(
            payload["recurrence"],
            serde_json::json!([
                "RRULE:FREQ=WEEKLY;BYDAY=SU;UNTIL=20261220T085959Z",
                "RDATE:20261227T090000Z",
            ]),
        );
    }

    // ---- 0.12.0: full-fidelity payloads (recurrence + attendees) ----

    /// A fully-dressed event: recurring, guest-bearing, organized, with a
    /// conference and a non-default visibility — the 0.10.0 duplicate of a
    /// synced Google event is exactly this shape.
    fn fully_dressed_event(id: &str) -> gcalendar_core::models::Event {
        let mut e = d34_ev(id, "cal-x");
        e.rrule = Some("FREQ=WEEKLY;BYDAY=MO".into());
        e.exdates = vec!["20270104T090000Z".into()];
        e.rdates = vec!["20270201T090000Z".into()];
        e.attendees = vec![
            gcalendar_core::models::Attendee {
                email: "guest@b.c".into(),
                display_name: Some("Guest B".into()),
                response_status: Some("accepted".into()),
                optional: false,
            },
            gcalendar_core::models::Attendee {
                email: "opt@b.c".into(),
                display_name: None,
                response_status: None,
                optional: true,
            },
        ];
        e.organizer = Some("org@b.c".into());
        e.conferences = vec![gcalendar_core::models::Conference {
            name: "Meet".into(),
            entry_point: "https://meet.google.com/abc-defg-hij".into(),
        }];
        e.status = gcalendar_core::models::EventStatus::Tentative;
        e.visibility = gcalendar_core::models::Visibility::Private;
        e
    }

    #[test]
    fn event_update_payload_recurring_with_attendees_carries_every_field() {
        let e = fully_dressed_event("e1");
        let payload = event_update_op_payload(&e);
        // recurrence: RFC 5545 lines, RRULE first, then EXDATE/RDATE
        assert_eq!(
            payload["recurrence"],
            serde_json::json!([
                "RRULE:FREQ=WEEKLY;BYDAY=MO",
                "EXDATE:20270104T090000Z",
                "RDATE:20270201T090000Z",
            ]),
        );
        // attendees: the GAttendee wire shape — absent parts skipped (no
        // null noise: the required guest has no `optional` key at all).
        assert_eq!(
            payload["attendees"],
            serde_json::json!([
                { "email": "guest@b.c", "displayName": "Guest B", "responseStatus": "accepted" },
                { "email": "opt@b.c", "optional": true },
            ]),
        );
        assert_eq!(payload["organizer"], serde_json::json!({ "email": "org@b.c" }));
        assert_eq!(
            payload["conferenceData"],
            serde_json::json!({
                "entryPoints": [{ "uri": "https://meet.google.com/abc-defg-hij", "label": "Meet" }],
            }),
        );
        assert_eq!(payload["visibility"], "private");
        // the event's own status, not a hardcoded "confirmed"
        assert_eq!(payload["status"], "tentative");
        assert_eq!(payload["calendarId"], "cal-x");
    }

    #[test]
    fn event_update_payload_plain_event_omits_the_full_fidelity_fields() {
        let payload = event_update_op_payload(&d34_ev("e1", "cal-x"));
        for key in ["recurrence", "attendees", "organizer", "conferenceData", "visibility"] {
            assert!(payload.get(key).is_none(), "{key} must be absent: {payload}");
        }
        // `status` is always present — a plain event is `confirmed`
        assert_eq!(payload["status"], "confirmed");
    }

    #[test]
    fn event_insert_payload_recurring_event_carries_the_recurrence_lines() {
        let mut e = d34_ev("e1", "cal-x");
        e.rrule = Some("FREQ=DAILY;COUNT=10".into());
        e.exdates = vec!["20261225T090000Z".into()];
        let payload = event_insert_op_payload(&e);
        assert_eq!(
            payload["recurrence"],
            serde_json::json!([
                "RRULE:FREQ=DAILY;COUNT=10",
                "EXDATE:20261225T090000Z",
            ]),
        );
        // the base insert fields still ride along (shape unchanged)
        assert_eq!(payload["calendarId"], "cal-x");
        assert_eq!(payload["summary"], "event e1");
        assert!(payload["start"]["dateTime"].is_string());
        assert_eq!(payload["status"], "confirmed");
        for key in ["attendees", "organizer", "conferenceData", "visibility"] {
            assert!(payload.get(key).is_none(), "{key} must be absent: {payload}");
        }
    }

    #[test]
    fn event_insert_payload_plain_event_omits_the_full_fidelity_fields() {
        let payload = event_insert_op_payload(&d34_ev("e1", "cal-x"));
        for key in ["recurrence", "attendees", "organizer", "conferenceData", "visibility"] {
            assert!(payload.get(key).is_none(), "{key} must be absent: {payload}");
        }
        assert_eq!(payload["status"], "confirmed");
    }

    /// 0.10.0 duplicate path: the copy goes through `persist_event` →
    /// [`event_insert_op_payload`] and must carry the source event's
    /// attendees/organizer/conferences or the Google insert diverges from
    /// the local row.
    #[test]
    fn event_insert_payload_duplicate_with_attendees_carries_them() {
        let source = fully_dressed_event("src");
        // the 0.10.0 copy: fresh id/external identity, shifted start, every
        // other field (recurrence, attendees, organizer, conferences, …)
        // copied — asserted via the insert payload shape.
        let mut copy = source.clone();
        copy.id = "local-dup".into();
        copy.external_id = None;
        copy.source_key = None;
        copy.etag = None;
        let payload = event_insert_op_payload(&copy);
        assert_eq!(
            payload["attendees"],
            serde_json::json!([
                { "email": "guest@b.c", "displayName": "Guest B", "responseStatus": "accepted" },
                { "email": "opt@b.c", "optional": true },
            ]),
        );
        assert_eq!(payload["organizer"], serde_json::json!({ "email": "org@b.c" }));
        assert_eq!(
            payload["conferenceData"]["entryPoints"][0]["uri"],
            "https://meet.google.com/abc-defg-hij"
        );
        assert_eq!(
            payload["recurrence"],
            serde_json::json!([
                "RRULE:FREQ=WEEKLY;BYDAY=MO",
                "EXDATE:20270104T090000Z",
                "RDATE:20270201T090000Z",
            ]),
        );
        assert_eq!(payload["visibility"], "private");
    }

    // ---- task D21: the Esc cascade priority ----

    #[test]
    fn esc_cascade_nothing_open_is_a_no_op() {
        assert_eq!(next_esc_target(&OverlaySnapshot::default()), EscTarget::None);
    }

    #[test]
    fn esc_cascade_each_overlay_maps_to_its_target() {
        // One field open at a time → the matching target, for every surface
        // in the cascade (the full overlay list the app can show).
        let fields: [(&str, fn(&mut OverlaySnapshot), EscTarget); 19] = [
            ("grid_card_drag", |s| s.grid_card_drag = true, EscTarget::GridCardDrag),
            ("grid_drag", |s| s.grid_drag = true, EscTarget::GridDrag),
            ("calendar_delete_modal", |s| s.calendar_delete_modal = true, EscTarget::CalendarDelete),
            ("template_delete_modal", |s| s.template_delete_modal = true, EscTarget::TemplateDelete),
            ("recurring_delete_modal", |s| s.recurring_delete_modal = true, EscTarget::RecurringDelete),
            ("calendar_form_modal", |s| s.calendar_form_modal = true, EscTarget::CalendarForm),
            ("calendar_share_modal", |s| s.calendar_share_modal = true, EscTarget::CalendarShare),
            ("oauth_wizard", |s| s.oauth_wizard = true, EscTarget::OauthWizard),
            ("migration_modal", |s| s.migration_modal = true, EscTarget::MigrationModal),
            ("reminder_editor_modal", |s| s.reminder_editor_modal = true, EscTarget::ReminderEditor),
            ("conflicts_modal", |s| s.conflicts_modal = true, EscTarget::ConflictsModal),
            ("backup_modal", |s| s.backup_modal = true, EscTarget::BackupModal),
            (
                "make_recurring_modal",
                |s| s.make_recurring_modal = true,
                EscTarget::MakeRecurringModal,
            ),
            (
                "make_one_off_modal",
                |s| s.make_one_off_modal = true,
                EscTarget::MakeOneOff,
            ),
            ("ics_import_open", |s| s.ics_import_open = true, EscTarget::IcsImport),
            ("palette_open", |s| s.palette_open = true, EscTarget::Palette),
            ("quickadd_open", |s| s.quickadd_open = true, EscTarget::QuickAdd),
            ("storage_prompt", |s| s.storage_prompt = true, EscTarget::StoragePrompt),
            ("detail_open", |s| s.detail_open = true, EscTarget::Detail),
        ];
        for (name, set, expected) in fields {
            let mut s = OverlaySnapshot::default();
            set(&mut s);
            assert_eq!(next_esc_target(&s), expected, "{name} open alone");
        }
    }

    #[test]
    fn esc_cascade_two_overlays_open_topmost_wins() {
        // The contract: one press closes exactly one overlay — the topmost.
        let mut s = OverlaySnapshot::default();
        s.detail_open = true;
        s.quickadd_open = true;
        assert_eq!(next_esc_target(&s), EscTarget::QuickAdd);
        s.palette_open = true;
        assert_eq!(next_esc_target(&s), EscTarget::Palette);
    }

    #[test]
    fn esc_cascade_peels_off_in_documented_order() {
        // Set the fields in reverse priority order (detail first, the card
        // drag last); after each addition the topmost open surface must win.
        // Pins the whole documented order in one test.
        let steps: [(fn(&mut OverlaySnapshot), EscTarget); 18] = [
            (|s| s.detail_open = true, EscTarget::Detail),
            (|s| s.storage_prompt = true, EscTarget::StoragePrompt),
            (|s| s.quickadd_open = true, EscTarget::QuickAdd),
            (|s| s.palette_open = true, EscTarget::Palette),
            (
                |s| s.make_one_off_modal = true,
                EscTarget::MakeOneOff,
            ),
            (
                |s| s.make_recurring_modal = true,
                EscTarget::MakeRecurringModal,
            ),
            (|s| s.backup_modal = true, EscTarget::BackupModal),
            (|s| s.ics_import_open = true, EscTarget::IcsImport),
            (|s| s.reminder_editor_modal = true, EscTarget::ReminderEditor),
            (|s| s.migration_modal = true, EscTarget::MigrationModal),
            (|s| s.oauth_wizard = true, EscTarget::OauthWizard),
            (|s| s.calendar_form_modal = true, EscTarget::CalendarForm),
            (|s| s.calendar_share_modal = true, EscTarget::CalendarShare),
            (|s| s.recurring_delete_modal = true, EscTarget::RecurringDelete),
            (|s| s.template_delete_modal = true, EscTarget::TemplateDelete),
            (|s| s.calendar_delete_modal = true, EscTarget::CalendarDelete),
            (|s| s.grid_drag = true, EscTarget::GridDrag),
            (|s| s.grid_card_drag = true, EscTarget::GridCardDrag),
        ];
        let mut s = OverlaySnapshot::default();
        for (set, expected) in steps {
            set(&mut s);
            assert_eq!(next_esc_target(&s), expected);
        }
    }

    // ---- task D21: the key → action mapping ----

    #[test]
    fn key_mapping_single_press_keys_when_idle() {
        // The design copy's letter set + the new ←/→ period step.
        let cases = [
            (egui::Key::T, KeyAction::Today),
            (egui::Key::D, KeyAction::Day),
            (egui::Key::W, KeyAction::Week),
            (egui::Key::M, KeyAction::Month),
            (egui::Key::A, KeyAction::Agenda),
            (egui::Key::S, KeyAction::Sidebar),
            (egui::Key::R, KeyAction::Sync),
            (egui::Key::C, KeyAction::Create),
            (egui::Key::ArrowLeft, KeyAction::PrevPeriod),
            (egui::Key::ArrowRight, KeyAction::NextPeriod),
        ];
        for (key, expected) in cases {
            assert_eq!(
                key_action(key, false, false, KeyGate::Idle),
                Some(expected),
                "{key:?} idle"
            );
        }
    }

    #[test]
    fn key_mapping_combos_ignore_the_overlay_gate() {
        // Ctrl+K / Ctrl+Alt+N / F5 stay live while an overlay is open
        // (pre-existing behaviour: they were only gated by text focus).
        for gate in [KeyGate::Idle, KeyGate::Overlay] {
            assert_eq!(
                key_action(egui::Key::K, true, false, gate),
                Some(KeyAction::Palette)
            );
            assert_eq!(
                key_action(egui::Key::N, true, true, gate),
                Some(KeyAction::QuickAddToggle)
            );
            assert_eq!(key_action(egui::Key::F5, false, false, gate), Some(KeyAction::Sync));
        }
        // … but nothing fires while typing (the pre-existing gate).
        assert_eq!(key_action(egui::Key::K, true, false, KeyGate::Typing), None);
        assert_eq!(key_action(egui::Key::N, true, true, KeyGate::Typing), None);
        assert_eq!(key_action(egui::Key::F5, false, false, KeyGate::Typing), None);
    }

    #[test]
    fn key_mapping_single_press_keys_are_suppressed_by_typing_and_overlays() {
        // The deliverable-5 gate: neither an editable focus (Typing) nor an
        // open overlay (Overlay) lets a single-press key or ←/→ through.
        let keys = [
            egui::Key::T,
            egui::Key::D,
            egui::Key::W,
            egui::Key::M,
            egui::Key::A,
            egui::Key::S,
            egui::Key::R,
            egui::Key::C,
            egui::Key::ArrowLeft,
            egui::Key::ArrowRight,
        ];
        for gate in [KeyGate::Typing, KeyGate::Overlay] {
            for &key in &keys {
                assert_eq!(key_action(key, false, false, gate), None, "{key:?} {gate:?}");
            }
        }
    }

    #[test]
    fn key_mapping_combos_need_their_modifiers_and_singles_reject_them() {
        // Ctrl+K without ctrl is not the palette; Ctrl+T / Alt+D are not the
        // view shortcuts (the old `plain` semantics: ctrl/alt excluded,
        // shift allowed — shift is not part of this signature).
        assert_eq!(key_action(egui::Key::K, false, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::N, true, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::N, false, true, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::T, true, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::D, false, true, KeyGate::Idle), None);
    }

    #[test]
    fn key_mapping_unknown_and_activation_keys_map_to_nothing() {
        // Escape belongs to the cascade (never reaches this mapping);
        // Enter/Space are the documented card-activation no-op (deliverable
        // 3 — gcalendar has no keyboard focus model for cards).
        assert_eq!(key_action(egui::Key::Escape, false, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::Enter, false, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::Space, false, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::J, false, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::Home, false, false, KeyGate::Idle), None);
        assert_eq!(key_action(egui::Key::End, false, false, KeyGate::Idle), None);
    }
    use super::AgendaScope;

    #[test]
    fn mask_secret_keeps_only_the_ends_of_long_secrets() {
        // a typical Google client secret: first/last 3 chars + six dots
        let masked = mask_secret("s3cr3t-value-abcdef12345");
        assert!(masked.starts_with("s3c"), "{masked}");
        assert!(masked.ends_with("345"), "{masked}");
        assert!(masked.contains("••••••"), "{masked}");
        // the middle never leaks
        assert!(!masked.contains("cr3"), "{masked}");
        assert!(!masked.contains("abcdef"), "{masked}");
    }

    #[test]
    fn mask_secret_masks_short_and_empty_entirely() {
        // short secrets would be exposed by a partial mask → all dots
        // (the empty case never reaches the wizard preview — it renders the
        // id alone for public clients — but the function stays uniform)
        assert_eq!(mask_secret(""), "••••••");
        assert_eq!(mask_secret("abc"), "••••••");
        assert_eq!(mask_secret("123456789"), "••••••");
        // unicode is counted by chars, not bytes: "привет-мир-123456" is
        // 17 chars → head "при", six dots, tail "456"
        assert_eq!(mask_secret("привет-мир-123456"), "при••••••456");
    }

    // task D28: the wizard's pure step helpers (no egui, no app)

    #[test]
    fn oauth_step_complete_gates_only_step_three_on_a_client_id() {
        // steps 1-2 are Google-Console instructions: always complete
        assert!(oauth_step_complete(1, "", "", false));
        assert!(oauth_step_complete(2, "", "", false));
        // step 3 needs a client id (draft or stored); whitespace-only ≠ present
        assert!(!oauth_step_complete(3, "", "", false));
        assert!(!oauth_step_complete(3, "   ", "", false));
        assert!(oauth_step_complete(3, "1234.apps.googleusercontent.com", "", false));
        // an empty secret must NOT block step 3 (public desktop client, and the
        // save path only requires the id)
        assert!(oauth_step_complete(3, "cid", "", false));
        assert!(oauth_step_complete(3, "cid", "secret", false));
        // stored credentials (keyring / env, folded into has_saved) complete it
        assert!(oauth_step_complete(3, "", "", true));
        // out-of-range steps are never complete
        assert!(!oauth_step_complete(0, "cid", "", true));
        assert!(!oauth_step_complete(4, "cid", "", true));
    }

    #[test]
    fn oauth_first_incomplete_step_is_zero_only_when_the_wizard_is_ready() {
        // nothing entered and nothing stored → step 3 outstanding
        assert_eq!(oauth_first_incomplete_step("", "", false), 3);
        // a secret alone never completes it (the id is the gate)
        assert_eq!(oauth_first_incomplete_step("", "secret", false), 3);
        // a typed client id completes the wizard → 0 (Connect pill enabled)
        assert_eq!(oauth_first_incomplete_step("cid", "", false), 0);
        // stored credentials complete it too
        assert_eq!(oauth_first_incomplete_step("", "", true), 0);
        // the two helpers agree: first-incomplete == 0 ⇔ step 3 complete
        for (id, secret, has) in [
            ("", "", false),
            ("  ", "s", false),
            ("cid", "", false),
            ("", "", true),
            ("cid", "secret", true),
        ] {
            assert_eq!(
                oauth_first_incomplete_step(id, secret, has) == 0,
                oauth_step_complete(3, id, secret, has),
                "helpers disagree for ({id:?}, {secret:?}, {has})",
            );
        }
    }

    // ---- 0.5.0: event reminders that actually notify ----

    // ---- 0.23.0 network proxy ----

    #[test]
    fn proxy_settings_load_from_store() {
        // The `proxy_url` row follows the settings-row pattern: missing/empty
        // → direct connection; a value loads into the app fields (the drawer
        // field binds to the `proxy_draft` mirror). Global-side effects are
        // covered by the google crate's round-trip test (separate process);
        // asserting them here would race sibling tests that write the global.
        let mut app = wizard_test_app();
        assert_eq!(app.proxy_url, "", "default must be a direct connection");
        let db = app.db.as_ref().unwrap();
        db.set_setting("proxy_url", "http://127.0.0.1:3128").unwrap();
        app.load_settings();
        assert_eq!(app.proxy_url, "http://127.0.0.1:3128");
        assert_eq!(
            app.proxy_draft, "http://127.0.0.1:3128",
            "the field mirror follows the row"
        );
        // Clearing the row restores the direct connection on reload.
        let db = app.db.as_ref().unwrap();
        db.set_setting("proxy_url", "").unwrap();
        app.load_settings();
        assert_eq!(app.proxy_url, "");
        assert_eq!(app.proxy_draft, "");

        // A store WITHOUT the row (the `confirm_storage_choice` switch to a
        // fresh store) resets the route too — a stale proxy must not
        // survive the switch.
        let db = app.db.as_ref().unwrap();
        db.set_setting("proxy_url", "http://127.0.0.1:3128").unwrap();
        app.load_settings();
        assert_eq!(app.proxy_url, "http://127.0.0.1:3128");
        app.db = gcalendar_db::Db::open_in_memory().ok();
        app.load_settings();
        assert_eq!(
            app.proxy_url, "",
            "a store without the row resets to the direct connection"
        );
        assert_eq!(app.proxy_draft, "");
    }

    // ---- 0.24.0 sync log window ----

    #[test]
    fn log_window_setting_loads_from_store() {
        // 0.24.0: the `log_window` row follows the boolean-toggle pattern
        // (default off; "1" on; "0" off).
        let mut app = wizard_test_app();
        assert!(!app.log_window, "default must be off");
        let db = app.db.as_ref().unwrap();
        db.set_setting("log_window", "1").unwrap();
        app.load_settings();
        assert!(app.log_window);
        let db = app.db.as_ref().unwrap();
        db.set_setting("log_window", "0").unwrap();
        app.load_settings();
        assert!(!app.log_window);
    }

    #[test]
    fn sync_log_ring_caps_at_200_dropping_oldest() {
        // 0.24.0: the ring keeps only the newest SYNC_LOG_CAP lines —
        // pushing 250 drops the oldest 50.
        let mut app = wizard_test_app();
        let batch: Vec<String> = (0..250).map(|i| format!("line {i}")).collect();
        app.push_sync_log_lines(batch);
        assert_eq!(app.sync_log_lines.len(), SYNC_LOG_CAP);
        assert_eq!(app.sync_log_lines.first().unwrap(), "line 50");
        assert_eq!(app.sync_log_lines.last().unwrap(), "line 249");
        assert!(app.sync_log_dirty, "a real push marks the ring dirty");
        // An empty batch is a no-op: no dirty flag, no trim.
        app.sync_log_dirty = false;
        app.push_sync_log_lines(Vec::new());
        assert!(!app.sync_log_dirty);
        assert_eq!(app.sync_log_lines.len(), SYNC_LOG_CAP);
    }

    #[test]
    fn proxy_commit_gates_invalid_and_persists_valid() {
        let mut app = wizard_test_app();
        assert_eq!(app.proxy_url, "");
        assert_eq!(app.proxy_error, None);

        // An invalid draft only records the inline error — the route, the
        // store and (per the google crate's contract) the client stay on the
        // last valid value. `socks5://` is rejected up front: the workspace
        // builds reqwest without the `socks` feature.
        assert!(!ui::proxy_commit(&mut app, "socks5://127.0.0.1:1080"));
        assert_eq!(app.proxy_error, Some("settings.proxy_invalid"));
        assert_eq!(
            app.proxy_url, "",
            "an invalid draft must not change the route"
        );
        assert_eq!(
            app.db.as_ref().unwrap().setting("proxy_url").unwrap(),
            None,
            "an invalid draft must not reach the store"
        );

        // A valid http URL commits: route + store. Surrounding whitespace is
        // trimmed on commit.
        assert!(ui::proxy_commit(&mut app, "  http://127.0.0.1:3128  "));
        assert_eq!(app.proxy_error, None);
        assert_eq!(app.proxy_url, "http://127.0.0.1:3128");
        assert_eq!(
            app.db.as_ref().unwrap().setting("proxy_url").unwrap().as_deref(),
            Some("http://127.0.0.1:3128")
        );

        // After a valid commit, an invalid draft keeps the committed route:
        // the error shows, but the route and the store stay on the last
        // valid value.
        assert!(!ui::proxy_commit(&mut app, "garbage"));
        assert_eq!(app.proxy_error, Some("settings.proxy_invalid"));
        assert_eq!(
            app.proxy_url, "http://127.0.0.1:3128",
            "an invalid draft must keep the last valid route"
        );

        // Clearing (empty draft) restores the direct route in the store.
        assert!(ui::proxy_commit(&mut app, ""));
        assert_eq!(app.proxy_url, "");
        assert_eq!(
            app.db.as_ref().unwrap().setting("proxy_url").unwrap().as_deref(),
            Some("")
        );
    }

    #[test]
    fn reminders_settings_toggle_defaults_on_and_loads_from_store() {
        // The "Reminders" setting follows the existing settings-row pattern:
        // missing row → on; "0" → off; "1" → on. `load_settings` mirrors the
        // persisted row into the live app field.
        let mut app = wizard_test_app();
        assert!(app.reminders_enabled, "default must be enabled");
        assert_eq!(app.db.as_ref().unwrap().setting("reminders_enabled").unwrap(), None);

        let db = app.db.as_ref().unwrap();
        db.set_setting("reminders_enabled", "0").unwrap();
        app.load_settings();
        assert!(!app.reminders_enabled, "persisted off must load off");

        let db = app.db.as_ref().unwrap();
        db.set_setting("reminders_enabled", "1").unwrap();
        app.load_settings();
        assert!(app.reminders_enabled, "persisted on must load on");
    }

    fn reminder_test_event(id: &str, start: chrono::DateTime<Utc>, offset_mins: i64) -> gcalendar_core::models::Event {
        gcalendar_core::models::Event {
            id: id.into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: format!("Event {id}"),
            description: None,
            location: None,
            start,
            end: start + chrono::Duration::hours(1),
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
                amount: offset_mins,
                unit: ReminderUnit::Minute,
            }],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn reminder_tick_emits_due_toast_once_and_respects_toggle() {
        let now = SystemClock.now();
        let mut app = wizard_test_app();
        app.events = vec![reminder_test_event("ev-due", now + chrono::Duration::minutes(10), 10)];
        app.selected_account = None;
        app.reminders_enabled = true;

        // Force the tick to run now (tests bypass the 30 s throttle).
        app.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        app.tick_reminders();
        assert_eq!(app.notifications.len(), 1, "exactly-due reminder must toast");
        assert_eq!(app.notifications[0].event_id, "ev-due");
        assert_eq!(app.notifications[0].title, "Event ev-due");

        // Restart equivalent: a fresh app on the same store must NOT re-toast.
        let key = app.notifications[0].dedupe_key.clone();
        assert!(
            app.db.as_ref().unwrap().reminder_notification_state().unwrap().iter().any(|(k, shown, _)| k == &key && *shown),
            "shown state must persist in the V6 table"
        );
        app.notifications.clear();
        app.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        app.tick_reminders();
        assert!(app.notifications.is_empty(), "already-shown reminder must not re-toast");

        // Toggle off: a due reminder produces no toast at all.
        let mut off = wizard_test_app();
        off.events = vec![reminder_test_event("ev-off", now + chrono::Duration::minutes(10), 10)];
        off.selected_account = None;
        off.reminders_enabled = false;
        off.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        off.tick_reminders();
        assert!(off.notifications.is_empty(), "toggle off must silence toasts");
    }

    /// A test app over a real on-disk store (temp file) so a second app =
    /// a restart: the state must round-trip through SQLite.
    fn reminder_file_app(dir: &std::path::Path) -> GCalendarApp {
        let path = dir.join("store.sqlite");
        let mut app = wizard_test_app();
        app.db = Some(gcalendar_db::Db::open(&path.to_string_lossy()).unwrap());
        app
    }

    #[test]
    fn reminder_snooze_persists_window_and_re_fires_after_it_elapses() {
        let dir = std::env::temp_dir().join(format!("gcal-rem-snooze-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let now = SystemClock.now();
        let mut app = reminder_file_app(&dir);
        app.events = vec![reminder_test_event("ev-snooze", now + chrono::Duration::minutes(10), 10)];
        app.selected_account = None;
        app.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        app.tick_reminders();
        assert_eq!(app.notifications.len(), 1);
        let key = app.notifications[0].dedupe_key.clone();

        // Snooze: the toast is removed and a snooze window persisted in the
        // V6 table; a tick during the window does not re-toast.
        app.snooze_notification(0);
        assert!(app.notifications.is_empty());
        let until = app
            .db
            .as_ref()
            .unwrap()
            .reminder_notification_state()
            .unwrap()
            .into_iter()
            .find(|(k, _, _)| k == &key)
            .and_then(|(_, _, until)| until)
            .expect("snooze window persisted");
        assert!(until > now, "snooze until must be in the future");

        app.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        app.tick_reminders();
        assert!(app.notifications.is_empty(), "snoozed reminder must stay quiet");

        // A fresh app on the same store file (restart) with the clock still
        // inside the snooze window: the window is persisted in the V6 table,
        // so it stays quiet across a restart too.
        let mut restarted = reminder_file_app(&dir);
        restarted.clock = Box::new(gcalendar_core::clock::FixedClock(now));
        restarted.events = app.events.clone();
        restarted.selected_account = None;
        restarted.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        restarted.tick_reminders();
        assert!(restarted.notifications.is_empty(), "snooze survives restart");

        // Once the clock moves past the snooze window (the ladder's first
        // rung is 1 minute; `now + 61 s` is past it and still inside the
        // 2-minute overdue window), the same occurrence fires again — it
        // was never marked shown, the snooze only held it.
        let after_snooze = now + chrono::Duration::seconds(61);
        assert!(until <= after_snooze, "snooze window must have elapsed");
        let mut after = reminder_file_app(&dir);
        after.events = app.events.clone();
        after.selected_account = None;
        after.clock = Box::new(gcalendar_core::clock::FixedClock(after_snooze));
        after.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        after.tick_reminders();
        assert_eq!(after.notifications.len(), 1, "elapsed snooze re-fires the reminder");
        assert_eq!(after.notifications[0].dedupe_key, key);

        // Dismiss marks it shown (and legacy fired), so it stays quiet.
        after.dismiss_notification(0);
        assert!(after.notifications.is_empty());
        after.last_reminder_tick = std::time::Instant::now() - std::time::Duration::from_secs(REMINDER_TICK_SECS + 1);
        after.tick_reminders();
        assert!(after.notifications.is_empty(), "dismissed reminder must not re-toast");
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ---- task D32: sidebar responsive auto-collapse ----

    #[test]
    fn sidebar_auto_collapsed_below_floor() {
        assert!(sidebar_auto_collapsed(719.9));
        assert!(sidebar_auto_collapsed(360.0));
        assert!(!sidebar_auto_collapsed(720.0));
        assert!(!sidebar_auto_collapsed(720.1));
        assert!(!sidebar_auto_collapsed(1200.0));
    }

    #[test]
    fn sidebar_auto_collapsed_floor_is_exclusive() {
        // The threshold is strictly less than 720.0
        assert!(!sidebar_auto_collapsed(SIDEBAR_AUTO_COLLAPSE_FLOOR_PX));
        assert!(sidebar_auto_collapsed(SIDEBAR_AUTO_COLLAPSE_FLOOR_PX - 0.1));
    }

    // ---- 0.26.0 (P7): view-transition motion state ----

    #[test]
    fn nav_dir_between_marks_the_travel_direction() {
        let d = |y, m, day| chrono::NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(nav_dir_between(d(2026, 12, 10), d(2026, 12, 1)), -1);
        assert_eq!(nav_dir_between(d(2026, 12, 1), d(2026, 12, 10)), 1);
        assert_eq!(nav_dir_between(d(2026, 12, 10), d(2026, 12, 10)), 0);
    }

    #[test]
    fn shift_pulses_the_view_stage_in_the_travel_direction() {
        let mut app = wizard_test_app();
        let before = app.anchor;
        app.shift(-1);
        assert!(app.anchor < before);
        assert_eq!(app.nav_dir, -1);
        assert!(!app.view_anim.is_settled(), "a real shift must slide");
        app.shift(1);
        assert_eq!(app.nav_dir, 1);
        assert!(!app.view_anim.is_settled());
    }

    #[test]
    fn jump_anchor_skips_the_pulse_when_nothing_moves() {
        let mut app = wizard_test_app();
        let here = app.anchor;
        // Landing on the current anchor: no motion, no pulse.
        app.jump_anchor(here);
        assert!(app.view_anim.is_settled());
        let yesterday = here - chrono::Duration::days(1);
        app.jump_anchor(yesterday);
        assert_eq!(app.anchor, yesterday);
        assert_eq!(app.nav_dir, -1);
        assert!(!app.view_anim.is_settled());
    }

    #[test]
    fn switch_view_fades_and_ignores_a_noop_switch() {
        let mut app = wizard_test_app();
        app.switch_view(ViewMode::Day);
        assert_eq!(app.view, ViewMode::Day);
        assert_eq!(app.nav_dir, 0, "a view switch fades — no slide direction");
        assert!(!app.view_anim.is_settled());
        // A switch to the already-active view never pulses.
        app.view_anim.settle(true);
        app.switch_view(ViewMode::Day);
        assert!(app.view_anim.is_settled(), "a noop switch must not animate");
    }

    #[test]
    fn agenda_scope_key_round_trips_through_from_stored() {
        // N27: each scope's stored key resolves back to itself.
        for s in [AgendaScope::TwentyOneDays, AgendaScope::All] {
            assert_eq!(AgendaScope::from_stored(s.key()), s, "{s:?}");
        }
        // the stored keys are exactly the two documented values
        assert_eq!(AgendaScope::TwentyOneDays.key(), "21d");
        assert_eq!(AgendaScope::All.key(), "all");
    }

    #[test]
    fn agenda_scope_from_stored_falls_back_to_21d() {
        // N27: missing / corrupted / legacy stored rows → the 21-day default.
        assert_eq!(AgendaScope::from_stored("21d"), AgendaScope::TwentyOneDays);
        assert_eq!(AgendaScope::from_stored("all"), AgendaScope::All);
        assert_eq!(AgendaScope::from_stored(""), AgendaScope::TwentyOneDays);
        assert_eq!(AgendaScope::from_stored("everything"), AgendaScope::TwentyOneDays);
        assert_eq!(AgendaScope::from_stored("ALL"), AgendaScope::TwentyOneDays);
        assert_eq!(AgendaScope::from_stored("21D"), AgendaScope::TwentyOneDays);
    }

    // ---- 0.5.2 ICS import: path read → parse → UID dedup → outbox ----

    fn ics_tmp_file(name: &str, body: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("gcal-ics-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        std::fs::write(&p, body).unwrap();
        p
    }

    const ICS_TWO: &str = "\
BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:ics-a
DTSTART:20261215T100000Z
DTEND:20261215T103000Z
SUMMARY:Imported timed
END:VEVENT
BEGIN:VEVENT
UID:ics-b
DTSTART;VALUE=DATE:20261220
SUMMARY:Imported all-day
END:VEVENT
END:VCALENDAR
";

    fn ics_app(provider: &str) -> GCalendarApp {
        let mut app = wizard_test_app();
        app.accounts[0].provider = provider.into();
        app.selected_account = Some(app.accounts[0].id.clone());
        // sync_queue.account_id references accounts(id): seed the chosen
        // account into the in-memory store so a Google insert can enqueue.
        let db = app.db.as_ref().unwrap();
        db.upsert_account(&app.accounts[0]).unwrap();
        app
    }

    #[test]
    fn import_ics_file_inserts_events_and_dedups_by_uid_on_reimport() {
        let mut app = ics_app("local");
        let p = ics_tmp_file("two.ics", ICS_TWO);
        let path = p.to_string_lossy().to_string();
        let before = app.events.len();
        app.import_ics_file(&path);
        assert_eq!(app.events.len(), before + 2, "status: {}", app.status_line);
        let imported: Vec<_> = app
            .events
            .iter()
            .filter(|e| e.id.starts_with("local-ics-"))
            .collect();
        assert_eq!(imported.len(), 2);
        assert!(imported.iter().all(|e| e.account_id == app.accounts[0].id));
        assert!(imported.iter().any(|e| e.external_id.as_deref() == Some("ics-a")));
        assert!(imported.iter().any(|e| e.all_day && e.external_id.as_deref() == Some("ics-b")));
        // non-Google account: local rows only, no Google outbox insert
        let db = app.db.as_ref().unwrap();
        assert!(db.pending_ops(&app.accounts[0].id).unwrap().is_empty());
        // status line reports imported 2
        assert!(app.status_line.contains("2"), "{}", app.status_line);

        // Re-import the same file: every UID already exists → nothing added
        app.import_ics_file(&path);
        assert_eq!(app.events.len(), before + 2, "re-import must dedup by UID");
        assert!(app.status_line.contains('2'), "skipped 2: {}", app.status_line);
        assert!(!app.status_line.contains("imported"), "{}", app.status_line);
    }

    #[test]
    fn import_ics_file_queues_google_outbox_for_google_account() {
        let mut app = ics_app("google");
        let p = ics_tmp_file("google.ics", ICS_TWO);
        app.import_ics_file(&p.to_string_lossy());
        let db = app.db.as_ref().unwrap();
        let ops = db.pending_ops(&app.accounts[0].id).unwrap();
        assert_eq!(ops.len(), 2, "one insert op per imported Google event");
        assert!(ops.iter().all(|o| o.1 == "event" && o.3 == "insert"));
    }

    #[test]
    fn import_ics_file_reports_localized_errors() {
        let mut app = wizard_test_app();
        app.locale = "uk".into();
        // empty path → localized path error, modal-visible status; no panic
        app.import_ics_file("   ");
        assert_eq!(
            app.status_line,
            gcalendar_i18n::tr("uk", "ics.path_required").unwrap()
        );
        // missing file → parse_error template filled with the OS error
        app.import_ics_file("/definitely/not/here.ics");
        let tpl = gcalendar_i18n::tr("uk", "ics.parse_error").unwrap();
        let prefix = tpl.split("{}").next().unwrap();
        assert!(app.status_line.starts_with(prefix), "{}", app.status_line);
        // unparseable DTSTART → IcsError → parse_error, nothing imported
        let p = ics_tmp_file(
            "bad.ics",
            "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:bad\nDTSTART:not-a-date\nSUMMARY:Broken\nEND:VEVENT\nEND:VCALENDAR\n",
        );
        let before = app.events.len();
        app.import_ics_file(&p.to_string_lossy());
        assert_eq!(app.events.len(), before);
        assert!(app.status_line.contains("DTSTART"), "{}", app.status_line);
    }

    #[test]
    fn submit_ics_import_clears_path_only_on_success() {
        let mut app = wizard_test_app();
        app.ics_import_open = true;
        app.ics_import_path = "  ".into();
        app.submit_ics_import();
        assert!(!app.ics_import_open, "modal closes after submit");
        assert!(!app.ics_import_ok);
        app.ics_import_path = "/definitely/not/here.ics".into();
        app.submit_ics_import();
        assert_eq!(app.ics_import_path, "/definitely/not/here.ics", "kept for retry on failure");
        let p = ics_tmp_file("ok.ics", ICS_TWO);
        app.ics_import_path = p.to_string_lossy().to_string();
        app.submit_ics_import();
        assert!(app.ics_import_ok, "status: {}", app.status_line);
        assert!(app.ics_import_path.is_empty(), "cleared on success");
    }

    // ---- 0.34.0 (P34): dropped .ics files import ----

    #[test]
    fn dropped_ics_files_import_through_the_same_pipeline() {
        let mut app = ics_app("local");
        let before = app.events.len();
        let (i, s, f) = app.handle_dropped_ics_files(vec![
            ("/tmp/data.ics".to_string(), ICS_TWO.as_bytes().to_vec()),
        ]);
        assert_eq!((i, s, f), (2, 0, 0));
        assert_eq!(app.events.len(), before + 2, "status: {}", app.status_line);
        assert!(app.ics_import_ok);
        assert!(app.status_line.contains('2'), "{}", app.status_line);
    }

    #[test]
    fn dropped_ics_files_ignore_non_ics_and_accept_case_variant() {
        let mut app = ics_app("local");
        let before = app.events.len();
        // non-ics only -> ignored, no-op
        let r = app.handle_dropped_ics_files(vec![("notes.txt".to_string(), b"hello".to_vec())]);
        assert_eq!(r, (0, 0, 0));
        assert_eq!(app.events.len(), before);
        // .ICS uppercase extension -> imported
        let r = app.handle_dropped_ics_files(vec![
            ("EVENT.ICS".to_string(), ICS_TWO.as_bytes().to_vec()),
        ]);
        assert_eq!(r, (2, 0, 0));
        assert_eq!(app.events.len(), before + 2);
    }

    #[test]
    fn dropped_ics_files_parse_error_is_counted_failed() {
        let mut app = wizard_test_app();
        app.locale = "uk".into();
        let bad = b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:bad\nDTSTART:not-a-date\nSUMMARY:Broken\nEND:VEVENT\nEND:VCALENDAR\n".to_vec();
        let (i, s, f) = app.handle_dropped_ics_files(vec![("/tmp/bad.ics".to_string(), bad)]);
        assert_eq!((i, s, f), (0, 0, 1));
        let tpl = gcalendar_i18n::tr("uk", "ics.parse_error").unwrap();
        let prefix = tpl.split("{}").next().unwrap();
        assert!(app.status_line.starts_with(prefix), "{}", app.status_line);
        assert!(!app.ics_import_ok);
    }

    #[test]
    fn dropped_ics_files_empty_list_is_noop() {
        let mut app = wizard_test_app();
        let before = app.events.len();
        let line = app.status_line.clone();
        assert_eq!(app.handle_dropped_ics_files(Vec::new()), (0, 0, 0));
        assert_eq!(app.events.len(), before);
        assert_eq!(app.status_line, line);
    }

    #[test]
    fn dropped_ics_files_aggregate_across_files() {
        let mut app = ics_app("local");
        let before = app.events.len();
        let (i, s, f) = app.handle_dropped_ics_files(vec![
            ("a.ics".to_string(), ICS_TWO.as_bytes().to_vec()),
            ("b.ics".to_string(), ICS_TWO.as_bytes().to_vec()),
        ]);
        assert_eq!((i, s, f), (2, 2, 0), "second file dedups both UIDs");
        assert_eq!(app.events.len(), before + 2);
    }

    #[test]
    fn dropped_ics_files_via_raw_input_dropped_files() {
        let mut app = ics_app("local");
        let before = app.events.len();
        let ctx = egui::Context::default();
        let mut raw = wizard_raw_input(wizard_screen_size());
        raw.dropped_files = vec![
            std::sync::Arc::new(TestDrop {
                path: std::path::PathBuf::from("/tmp/from-drop.ics"),
                bytes: ICS_TWO.as_bytes().to_vec(),
            }),
            std::sync::Arc::new(TestDrop {
                path: std::path::PathBuf::from("/tmp/ignore.txt"),
                bytes: b"hi".to_vec(),
            }),
        ];
        let mut out = ctx.run_pass(raw, |ctx| {
            app.handle_dropped_ics(ctx);
        });
        out.textures_delta.clear();
        assert_eq!(app.events.len(), before + 2, "status: {}", app.status_line);
    }

    #[derive(Debug)]
    struct TestDrop {
        path: std::path::PathBuf,
        bytes: Vec<u8>,
    }
    impl egui::DroppedFile for TestDrop {
        fn path(&self) -> &std::path::Path {
            &self.path
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            Ok(self.bytes.clone())
        }
    }

    // ---- credentials-wizard input (user report: "input form do not take
    // text"): headless egui passes over the REAL `draw_oauth_wizard`, with
    // synthetic pointer + text events, asserting the two step-3 fields take
    // keyboard input and the window does not flicker closed per frame. ----

    /// A `GCalendarApp` shell safe for headless wizard passes: in-memory
    /// demo store (no keyring / network / DB file touched by the wizard
    /// render path), wizard open with empty drafts, nothing else selected.
    fn wizard_test_app() -> GCalendarApp {
        let now = SystemClock.now();
        let db = gcalendar_db::Db::open_in_memory().ok();
        GCalendarApp {
            clock: Box::new(SystemClock),
            db,
            locale: "en".into(),
            dark: false,
            view: ViewMode::Week,
            anchor: gcalendar_core::policy::local_date(None, &now),
            sidebar_open: true,
            tasks_rail_open: true,
            sidebar_anim: ui::PanelAnim::settled(true),
            rail_anim: ui::PanelAnim::settled(true),
            detail_anim: ui::PanelAnim::settled(false),
            view_anim: ui::PanelAnim::settled(true),
            nav_dir: 0,
            accounts: demo_accounts(),
            selected_account: None,
            calendars: demo_calendars(),
            events: demo_events(),
            task_lists: demo_task_lists(),
            tasks: demo_tasks(),
            conflicts: demo_conflicts(&now),
            conflict_summaries: gcalendar_core::policy::summarize_conflicts(
                &demo_conflicts(&now),
                now,
                crate::parse_conflict_label,
            ),
            sync_issues: Vec::new(),
            selected: None,
            selected_occurrence: None,
            palette_open: false,
            palette_query: String::new(),
            palette_hits: None,
            busy_ranges: Vec::new(),
            search_pill_rect: None,
            palette_highlight: 0,
            palette_open_at: std::time::Instant::now(),
            hover_preview: None,
            search_filter: SearchFilter::default(),
            saved_searches: vec![],
            event_templates: vec![],
            quickadd_template_name: String::new(),
            quickadd_open: false,
            quickadd_mode: QuickAddMode::TimeRange,
            quickadd_text: String::new(),
            quickadd_account: None,
            quickadd_anchor: None,
            quickadd_sections_open: [false; 6],
            quickadd_draft: None,
            quickadd_popover_drag: None,
            quickadd_handoff_to_editor: false,
            ics_import_open: false,
            ics_import_path: String::new(),
            ics_import_ok: false,
            quickadd_prefill: None,
            grid_drag: None,
            grid_card_drag: None,
            calendar_row_rects: Vec::new(),
            editor_open: false,
            status_line: String::new(),
            snap_minutes: 15,
            agenda_days: 21,
            animation: MotionMode::Full,
            theme_mode: ThemeMode::System,
            last_system_dark: false,
            display_tz: None,
            default_account_id: None,
            taskbar_enabled: true,
            sync_policy: "incremental".into(),
            reminders_enabled: true,
            proxy_url: String::new(),
            proxy_draft: String::new(),
            proxy_error: None,
            log_window: false,
            sync_log_lines: Vec::new(),
            sync_log_dirty: false,
            frame: 0,
            screenshot: None,
            data_dir: None,
            storage_prompt: false,
            storage_pending: DataLocation::UserAppData,
            snooze_counts: std::collections::HashMap::new(),
            notifications: Vec::new(),
            undo_toast: None,
            last_reminder_tick: std::time::Instant::now(),
            login_rx: None,
            login_in_flight: false,
            oauth_wizard: Some(OAuthWizard {
                id_draft: String::new(),
                secret_draft: String::new(),
                stored: None,
                from_env: false,
                test_rx: None,
                test_msg: None,
                connected: false,
                id_field_rect: None,
                secret_field_rect: None,
            }),
            sync_rx: None,
            sync_in_flight: false,
            has_tokens: false,
            last_poll: std::time::Instant::now(),
            last_sync_start: None,
            grid_scroll_pending: false,
            seen_view: None,
            seen_anchor: None,
            swipe: gcalendar_core::swipe::SwipeTracker::new(),
            header_title: String::new(),
            header_title_editing: false,
            header_title_draft: String::new(),
            density_compact: false,
            month_overflow: None,
            mini_month_first: None,
            cal_menu: None,
            event_menu: None,
            agenda_scope: AgendaScope::from_stored("21d"),
            settings_open: false,
            settings_anim_at: None,
            test_toast_at: None,
            // Obsidian Phase 1 (merge reconciliation: this headless-wizard test
            // helper predates the vault fields; disabled + empty = no vault).
            obsidian_enabled: false,
            obsidian_vault_path: String::new(),
            obsidian_note_folder: String::new(),
            vault: None,
            vault_error: None,
            vault_watcher: None,
            vault_dirty_at: None,
        }
    }

    // ---- 0.3.0 feature screenshots (headless capture harness) ----

    /// Documentation screenshots for the 0.3.0 feature set. Each test seeds
    /// one feature state on the demo snapshot, rasterizes it through the
    /// software capture path ([`crate::snap::capture_with_setup`] — no
    /// window, no GL) and writes the PNG into `$GCAL_SHOTS_DIR`. Without
    /// that env var every test is a fast no-op pass, so `cargo test` never
    /// dirties the tree; regenerate the set with
    /// `scripts/screenshot.sh features docs/` (see docs/screenshots.md).
    mod feature_shots {
        use super::*;
        use crate::snap;
        use crate::ReminderNotification;
        use chrono::{NaiveDate, NaiveTime};

        /// Standard documentation frame size (docs/screenshots.md).
        const SHOT: [f32; 2] = [1180.0, 720.0];
        /// Tall frame for the settings drawer: at 2500 px every section —
        /// Obsidian included, the sixth of nine (0.23.0 added the network
        /// proxy section after Google) — fits without scrolling.
        const SETTINGS_SHOT: [f32; 2] = [1180.0, 2500.0];

        fn shots_dir() -> Option<std::path::PathBuf> {
            std::env::var_os("GCAL_SHOTS_DIR").map(std::path::PathBuf::from)
        }

        /// Capture `app` at `size` and write `<dir>/screenshot-<name>.png`.
        fn write_shot(
            name: &str,
            size: [f32; 2],
            app: &mut GCalendarApp,
            setup: &dyn Fn(&egui::Context),
        ) {
            let dir = shots_dir().expect("GCAL_SHOTS_DIR must be set to write shots");
            std::fs::create_dir_all(&dir).expect("create shots dir");
            let rgba = snap::capture_with_setup(app, size, setup);
            assert!(!rgba.is_empty(), "{name}: capture produced no pixels");
            let png =
                snap::encode_png(size[0] as usize, size[1] as usize, &rgba).expect("png encode");
            let path = dir.join(format!("screenshot-{name}.png"));
            std::fs::write(&path, png).unwrap_or_else(|e| panic!("write {path:?}: {e}"));
            eprintln!("shot written: {}", path.display());
        }

        /// One demo daily note stamped on `today`, plus the events/tasks the
        /// agenda merges from it: vault rows with the source badge, the
        /// read-only daily-note panel and the settings-drawer status.
        fn demo_vault(today: NaiveDate) -> gcalendar_obsidian::VaultSnapshot {
            let stamp = today.format("%Y-%m-%d").to_string();
            let source = format!("Daily/{stamp}.md");
            let body = "## Plan\n\
                        - 09:00 Standup with the team\n\
                        - [ ] Draft the release notes\n\
                        - [x] Ship 0.3.0\n\
                        > Focus: docs + screenshots\n";
            let tomorrow = today + chrono::Duration::days(1);
            gcalendar_obsidian::VaultSnapshot {
                events: vec![
                    gcalendar_obsidian::VaultEvent {
                        date: today,
                        title: "Deep work: release notes".into(),
                        start: NaiveTime::from_hms_opt(14, 0, 0),
                        source: source.clone(),
                    },
                    gcalendar_obsidian::VaultEvent {
                        date: tomorrow,
                        title: "Vault review".into(),
                        start: NaiveTime::from_hms_opt(16, 30, 0),
                        source: format!("Daily/{}.md", tomorrow.format("%Y-%m-%d")),
                    },
                ],
                tasks: vec![gcalendar_obsidian::VaultTask {
                    title: "Draft the release notes".into(),
                    done: false,
                    due: Some(today),
                    source: source.clone(),
                }],
                daily_note: Some(gcalendar_obsidian::DailyNote {
                    date: today,
                    source,
                    doc: gcalendar_obsidian::parse_note(body),
                    body: body.to_string(),
                }),
                daily_notes_scanned: 7,
            }
        }

        #[test]
        fn shot_obsidian_agenda() {
            if shots_dir().is_none() {
                return;
            }
            let mut app = wizard_test_app();
            app.view = ViewMode::Agenda;
            app.obsidian_enabled = true;
            app.obsidian_vault_path = "/home/demo/Vault".into();
            app.obsidian_note_folder = "Daily".into();
            app.vault = Some(demo_vault(app.anchor));
            write_shot("obsidian", SHOT, &mut app, &|_| {});
        }

        #[test]
        fn shot_obsidian_settings() {
            if shots_dir().is_none() {
                return;
            }
            let mut app = wizard_test_app();
            app.settings_open = true;
            app.obsidian_enabled = true;
            app.obsidian_vault_path = "/home/demo/Vault".into();
            app.obsidian_note_folder = "Daily".into();
            app.vault = Some(demo_vault(app.anchor));
            write_shot("obsidian-settings", SETTINGS_SHOT, &mut app, &|_| {});
        }

        #[test]
        fn shot_share_modal() {
            if shots_dir().is_none() {
                return;
            }
            let mut app = wizard_test_app();
            let cal = app
                .calendars
                .iter()
                .find(|c| c.id == "cal-event")
                .cloned()
                .expect("demo calendar cal-event");
            let email = app
                .accounts
                .iter()
                .find(|a| a.id == cal.account_id)
                .map(|a| a.account_email.clone())
                .unwrap_or_default();
            write_shot("share", SHOT, &mut app, &|ctx| {
                ui::open_share_modal_for_capture(ctx, &cal, &email);
            });
        }

        #[test]
        fn shot_event_detail_join() {
            if shots_dir().is_none() {
                return;
            }
            let mut app = wizard_test_app();
            // The tasks rail would make the detail panel yield at 1180 px
            // (detail_yields_to_tasks_rail); close it so the panel shows.
            app.tasks_rail_open = false;
            app.selected = Some("ev-lecture".into());
            write_shot("detail-join", SHOT, &mut app, &|_| {});
        }

        #[test]
        fn shot_reminder_toasts() {
            if shots_dir().is_none() {
                return;
            }
            let mut app = wizard_test_app();
            let now = Utc::now();
            app.notifications = vec![
                ReminderNotification {
                    event_id: "ev-lecture".into(),
                    dedupe_key: "ev-lecture:r0".into(),
                    title: "Algorithms lecture".into(),
                    when: now + chrono::Duration::minutes(5),
                    all_day: false,
                    join_url: Some("https://meet.google.com/abc-defg-hij".into()),
                    join_label: Some("Google Meet".into()),
                    popup: true,
                },
                ReminderNotification {
                    event_id: "ev-lunch".into(),
                    dedupe_key: "ev-lunch:r0".into(),
                    title: "Lunch with team".into(),
                    when: now + chrono::Duration::minutes(25),
                    all_day: false,
                    join_url: None,
                    join_label: None,
                    popup: true,
                },
            ];
            write_shot("reminder", SHOT, &mut app, &|_| {});
        }

        #[test]
        fn shot_log_window() {
            if shots_dir().is_none() {
                return;
            }
            let mut app = wizard_test_app();
            app.log_window = true;
            app.sync_log_lines = vec![
                "12:04:11 synced demo@localhost with warnings: tasks: status 404: unparseable response (1584 bytes): <!DOCTYPE html>".into(),
                "12:04:11 synced demo@localhost: 2 events (0 conflicts)".into(),
                "12:07:43 synced work@corp.example with warnings: calendars: status 403: access denied".into(),
            ];
            app.sync_issues = vec![gcalendar_db::SyncIssue {
                account_id: "demo@localhost".into(),
                scope: "tasks".into(),
                target_id: "task-list-1".into(),
                message: "status 404: unparseable response (1584 bytes)".into(),
                first_seen: "2026-12-26T09:12:00Z".into(),
                last_seen: "2026-12-26T12:04:11Z".into(),
            }];
            write_shot("logwindow", SHOT, &mut app, &|_| {});
        }
    }

    fn wizard_raw_input(screen: [f32; 2]) -> egui::RawInput {
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::Vec2::new(screen[0], screen[1]),
        ));
        raw.time = Some(0.0);
        raw
    }

    fn wizard_screen_size() -> [f32; 2] {
        [1180.0, 720.0]
    }

    /// One wizard frame: `ui::draw` (the main viewport) + the real
    /// `draw_oauth_wizard`, exactly as `eframe::App::ui` runs them.
    fn wizard_frame(app: &mut GCalendarApp, ctx: &egui::Context, raw: egui::RawInput) {
        let mut out = ctx.run_pass(raw, |ctx| {
            ctx.root_ui(|ui| {
                ui::draw(ui, app);
                if app.oauth_wizard.is_some() {
                    draw_oauth_wizard(ctx, app);
                }
            });
        });
        // Headless: there is no GPU to upload the (re)generated font images,
        // and epaint's `TexturesDelta` panics on drop if deltas are left
        // unapplied. Nothing visual depends on them in a test pass.
        out.textures_delta.clear();
    }

    /// The wizard panel's on-screen rect. Since 0.22.0 the wizard is a
    /// framework modal (no `Window` title bar), so the rect is looked up by
    /// its Area id. `None` when the modal is not shown — the tests use it so
    /// a geometry drift fails loudly instead of clicking into the void.
    fn wizard_window_rect(ctx: &egui::Context) -> Option<egui::Rect> {
        ctx.memory(|m| m.area_rect(oauth_wizard_area_id()))
    }

    /// Click points verified empirically against the modal panel laid out on
    /// a 1180×720 screen (0.22.0: the wizard is a framework modal now — panel
    /// rect `[430,150]–[960,494]`, fixed_pos [430,150], 512 px content, the
    /// frame adds ~9 px per side, chrome title row ~34 px). The Client ID
    /// TextEdit band spans y≈369–389, the Client secret band y≈417–437, so
    /// these points sit at the centre of each band. (An earlier revision of
    /// this harness clicked at y=570 — below the window entirely — which made
    /// the repro test fail for the wrong reason.)
    /// 0.27.0: the wizard draft-field click point. Since P12 bundles the Inter
    /// font (which shifts proportional metrics), the 0.22.0-era hardcoded
    /// points no longer line up with the laid-out fields; the wizard now
    /// captures its field rects each render (`OAuthWizard::id_field_rect` /
    /// `secret_field_rect`) and the harness clicks their centres. The legacy
    /// points stay as the fallback for frame 0 (before the first render).
    fn wizard_client_id_click(app: &GCalendarApp) -> egui::Pos2 {
        app.oauth_wizard
            .as_ref()
            .and_then(|w| w.id_field_rect)
            .map(|r| r.center())
            .unwrap_or(egui::pos2(695.0, 379.0))
    }
    fn wizard_client_secret_click(app: &GCalendarApp) -> egui::Pos2 {
        app.oauth_wizard
            .as_ref()
            .and_then(|w| w.secret_field_rect)
            .map(|r| r.center())
            .unwrap_or(egui::pos2(695.0, 427.0))
    }

    /// One frame with a full primary-button click at `at` (move + press +
    /// release), plus the app's `logic()` chain — the same order eframe runs
    /// it (`logic` before `ui` every frame).
    fn wizard_click_frame(app: &mut GCalendarApp, ctx: &egui::Context, at: egui::Pos2) {
        app.poll_login();
        app.poll_sync();
        app.poll_oauth_test();
        app.tick_reminders();
        app.handle_shortcuts(ctx);
        app.maybe_auto_sync(ctx);
        app.track_grid_scroll(ctx);
        let mut raw = wizard_raw_input(wizard_screen_size());
        raw.events.push(egui::Event::PointerMoved(at));
        raw.events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::default(),
        });
        raw.events.push(egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::default(),
        });
        wizard_frame(app, ctx, raw);
    }

    /// One frame per character of `text` (a real keyboard delivers one
    /// `Event::Text` per keystroke), again with the `logic()` chain first.
    fn wizard_type(app: &mut GCalendarApp, ctx: &egui::Context, text: &str) {
        for ch in text.chars() {
            app.poll_login();
            app.poll_sync();
            app.poll_oauth_test();
            app.tick_reminders();
            app.handle_shortcuts(ctx);
            app.maybe_auto_sync(ctx);
            app.track_grid_scroll(ctx);
            let mut raw = wizard_raw_input(wizard_screen_size());
            raw.events.push(egui::Event::Text(ch.to_string()));
            wizard_frame(app, ctx, raw);
        }
    }

    #[test]
    fn wizard_takes_typed_text_in_headless_passes() {
        // Regression guard for the user report "not able to put google api
        // credentials, input form do not take text" (0.2.0 Windows): a fresh
        // wizard window (fresh `Context` — no stale persisted state) must
        // accept a click + typing into BOTH step-3 fields, with the app's
        // full per-frame `logic()` chain running between frames, exactly as
        // eframe does.
        let ctx = egui::Context::default();
        ui::install(&ctx, false);
        let mut app = wizard_test_app();

        // Frame 1 is the window's sizing pass: egui deliberately keeps a
        // brand-new window non-interactive for exactly one frame
        // (egui-0.38 area.rs: `state.interactable = interactable &&
        // !sizing_pass`) to hide first-frame position/size jitters. The real
        // app's first user click always lands frames later, so the test
        // starts from frame 2.
        wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));

        // Geometry guard: the click points must be inside the window, or the
        // assertions below would test nothing.
        let rect = wizard_window_rect(&ctx).expect("wizard window not shown");
        assert!(
            rect.contains(wizard_client_id_click(&app)),
            "Client ID click point {:?} drifted outside the window {rect:?}",
            wizard_client_id_click(&app)
        );
        assert!(
            rect.contains(wizard_client_secret_click(&app)),
            "Client secret click point {:?} drifted outside the window {rect:?}",
            wizard_client_secret_click(&app)
        );

        let click = wizard_client_id_click(&app);
        wizard_click_frame(&mut app, &ctx, click);
        wizard_type(&mut app, &ctx, "abc");
        let id_draft = app
            .oauth_wizard
            .as_ref()
            .map(|w| w.id_draft.clone())
            .unwrap_or_default();
        assert_eq!(
            id_draft, "abc",
            "typed text did not land in the Client ID field (got {id_draft:?})"
        );

        let click = wizard_client_secret_click(&app);
        wizard_click_frame(&mut app, &ctx, click);
        wizard_type(&mut app, &ctx, "xyz");
        let secret_draft = app
            .oauth_wizard
            .as_ref()
            .map(|w| w.secret_draft.clone())
            .unwrap_or_default();
        assert_eq!(
            secret_draft, "xyz",
            "typed text did not land in the Client secret field (got {secret_draft:?})"
        );

        assert!(
            app.oauth_wizard.is_some(),
            "wizard must stay open across frames"
        );
    }

    #[test]
    fn wizard_window_stays_open_across_frames() {
        // `.open(&mut open)` is re-created every frame with `open = true`;
        // a regression that flipped it (or a close-button path firing per
        // frame) would destroy TextEdit focus every frame — the prime
        // "form does not take text" suspect class. Five idle frames must
        // leave the wizard open and unfocused.
        let ctx = egui::Context::default();
        ui::install(&ctx, false);
        let mut app = wizard_test_app();
        for _ in 0..5 {
            wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));
        }
        assert!(
            app.oauth_wizard.is_some(),
            "wizard closed itself with no input"
        );
        assert!(
            ctx.memory(|m| m.focused()).is_none(),
            "no phantom focus after idle frames"
        );
    }

    /// One frame carrying a single `Event::Paste` — the event egui-winit
    /// pushes when the platform paste shortcut fires (Ctrl+V on Windows:
    /// egui-winit-0.38.1 lib.rs:1148-1155 reads the OS clipboard and
    /// pushes `Event::Paste`; the same happens for Cmd+V on macOS).
    fn wizard_paste_frame(app: &mut GCalendarApp, ctx: &egui::Context, text: &str) {
        app.poll_login();
        app.poll_sync();
        app.poll_oauth_test();
        app.tick_reminders();
        app.handle_shortcuts(ctx);
        app.maybe_auto_sync(ctx);
        app.track_grid_scroll(ctx);
        let mut raw = wizard_raw_input(wizard_screen_size());
        raw.events.push(egui::Event::Paste(text.to_string()));
        wizard_frame(app, ctx, raw);
    }

    #[test]
    fn wizard_paste_inserts_into_focused_fields() {
        // Regression guard for the 0.2.0 Windows report "pasting does NOT
        // work" (Ctrl+V inserts nothing into the Client ID / Client secret
        // fields). The root cause was upstream of egui: the eframe
        // dependency was declared with `default-features = false` without
        // re-enabling eframe's `clipboard` feature, so egui-winit was built
        // without arboard — its Clipboard fell back to an empty in-process
        // buffer, Ctrl+V read "" and never pushed `Event::Paste` (see
        // `eframe_dependency_keeps_the_clipboard_feature` below, which
        // pins the actual root cause). This test guards the downstream
        // half of the path: a delivered `Event::Paste` MUST insert into
        // the focused wizard field — and nowhere else.
        let ctx = egui::Context::default();
        ui::install(&ctx, false);
        let mut app = wizard_test_app();

        // Frame 1 is the window's sizing pass (see the typing test above);
        // the paste lands frames later, like a real Ctrl+V.
        wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));
        let click = wizard_client_id_click(&app);
        wizard_click_frame(&mut app, &ctx, click);
        wizard_paste_frame(&mut app, &ctx, "paste-id");

        let id_draft = app
            .oauth_wizard
            .as_ref()
            .map(|w| w.id_draft.clone())
            .unwrap_or_default();
        assert_eq!(
            id_draft, "paste-id",
            "pasted text did not land in the Client ID field (got {id_draft:?})"
        );
        let secret_draft = app
            .oauth_wizard
            .as_ref()
            .map(|w| w.secret_draft.clone())
            .unwrap_or_default();
        assert!(
            secret_draft.is_empty(),
            "paste leaked into the unfocused Client secret field (got {secret_draft:?})"
        );

        // The secret field is `.password(true)` — paste must work there
        // too (password only masks display and blocks copy-out).
        let click = wizard_client_secret_click(&app);
        wizard_click_frame(&mut app, &ctx, click);
        wizard_paste_frame(&mut app, &ctx, "paste-secret");
        let secret_draft = app
            .oauth_wizard
            .as_ref()
            .map(|w| w.secret_draft.clone())
            .unwrap_or_default();
        assert_eq!(
            secret_draft, "paste-secret",
            "pasted text did not land in the Client secret field (got {secret_draft:?})"
        );
    }

    // ---- 0.22.0: app-backed modal open paths reset the fade start ----

    fn modal_anim_start_for(
        ctx: &egui::Context,
        area_id: egui::Id,
    ) -> Option<std::time::Instant> {
        ctx.data(|d| d.get_temp::<Option<std::time::Instant>>(area_id.with("modal_anim_start")))
            .flatten()
    }

    #[test]
    fn modal_open_paths_reset_fade_anim_start_app_sites() {
        let ctx = egui::Context::default();
        ui::install(&ctx, false);
        let mut app = wizard_test_app();

        app.open_storage_prompt(&ctx);
        assert!(
            modal_anim_start_for(&ctx, ui::storage_chooser_area_id()).is_some(),
            "storage chooser open path must reset the modal fade start instant"
        );

        ui::open_ics_import_window(&ctx, &mut app);
        assert!(app.ics_import_open);
        assert!(
            modal_anim_start_for(&ctx, ui::ics_import_area_id()).is_some(),
            "ics import open path must reset the modal fade start instant"
        );

        let ev = app.events.first().expect("demo event").clone();
        ui::open_make_recurring_modal(&ctx, &app, &ev);
        assert!(
            modal_anim_start_for(&ctx, ui::make_recurring_area_id()).is_some(),
            "make-recurring open path must reset the modal fade start instant"
        );

        ui::open_backup_modal(&ctx, &app, false);
        assert!(
            modal_anim_start_for(&ctx, ui::backup_area_id()).is_some(),
            "backup open path must reset the modal fade start instant"
        );

        let share_cal = app
            .calendars
            .iter()
            .find(|c| c.id == "cal-event")
            .cloned()
            .expect("demo calendar cal-event");
        ui::open_calendar_share_modal(&ctx, &mut app, &share_cal);
        assert!(
            modal_anim_start_for(&ctx, ui::calendar_share_area_id()).is_some(),
            "calendar share open path must reset the modal fade start instant"
        );

        app.oauth_wizard = None;
        app.open_oauth_wizard(&ctx);
        assert!(app.oauth_wizard.is_some());
        assert!(
            modal_anim_start_for(&ctx, oauth_wizard_area_id()).is_some(),
            "oauth wizard open path must reset the modal fade start instant"
        );
    }

    // ---- 0.22.0: ComboBox popup above a converted modal ----

    /// A ComboBox popup opened from a widget INSIDE a converted modal must
    /// render above the modal layer and stay interactable — the modal is an
    /// `Order::Foreground` Area and so is the popup; this proves the popup
    /// still hit-tests on top. Probe: scan the share modal's panel with
    /// clicks until a popup opens (that is the invite-role combo button —
    /// bottom-up, so the chrome ✕ at the top is the last thing touched),
    /// then click straight down into the option list. If the popup were
    /// BELOW the modal (z-order regression), those clicks would land on the
    /// modal instead and close the popup without changing the selection.
    #[test]
    fn combo_popup_opens_and_selects_above_converted_modal() {
        let ctx = egui::Context::default();
        ui::install(&ctx, false);
        let mut app = wizard_test_app();
        app.oauth_wizard = None;

        let share_cal = app
            .calendars
            .iter()
            .find(|c| c.id == "cal-event")
            .cloned()
            .expect("demo calendar cal-event");
        ui::open_calendar_share_modal(&ctx, &mut app, &share_cal);

        // Frame 1 is the modal area's sizing pass (non-interactive); frame 2
        // onward is live — same idiom as the conflicts backdrop test.
        wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));
        wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));

        let panel = ctx
            .memory(|m| m.area_rect(ui::calendar_share_area_id()))
            .expect("share modal panel not shown");
        // Precondition: the share modal is open and the invite-role draft
        // starts at the Reader default — the option click below proves the
        // change against it.
        assert_eq!(
            ui::calendar_share_invite_role(&ctx),
            Some(gcalendar_google::AclRole::Reader),
            "the share modal must be open with its Reader-default role draft"
        );

        // Find the role combo: walk the panel interior with clicks until a
        // popup opens. Bottom-up rows, left-to-right columns. The band
        // excludes the chrome row at the top (its ✕ would dismiss) and the
        // Share/Cancel pills at the bottom (Cancel would dismiss); the
        // invite row — the panel's last content row — sits inside the band.
        let mut combo_at = None;
        'rows: for yi in 0..14 {
            let y = panel.max.y - 50.0 - yi as f32 * 10.0;
            if y < panel.min.y + 40.0 {
                break;
            }
            let mut xi = 0;
            while xi < 24 {
                let x = panel.min.x + 16.0 + xi as f32 * 18.0;
                if x > panel.max.x - 12.0 {
                    break;
                }
                wizard_click_frame(&mut app, &ctx, egui::pos2(x, y));
                if egui::Popup::is_any_open(&ctx) {
                    combo_at = Some(egui::pos2(x, y));
                    break 'rows;
                }
                xi += 1;
            }
        }
        assert!(
            combo_at.is_some(),
            "no combo popup opened from inside the share modal"
        );

        // One idle frame: the popup area leaves its one-frame sizing pass,
        // so it becomes interactable and its rect settles.
        wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));

        // Z-order: the popup's layer must be the top Foreground layer — the
        // modal must not win. (Both are Order::Foreground; the popup area is
        // inserted after the modal, so it stacks above it.)
        let modal_layer =
            egui::LayerId::new(egui::Order::Foreground, ui::calendar_share_area_id());
        let popup_layer = ctx
            .memory(|m| m.areas().top_layer_id(egui::Order::Foreground))
            .expect("no Foreground layer while the combo popup is open");
        assert_ne!(
            popup_layer.id, modal_layer.id,
            "the modal layer must not be the top Foreground layer while its combo popup is open"
        );

        // Hit-test: where the popup overlaps the panel, the popup's layer —
        // not the modal's — must win.
        let popup_rect = ctx
            .memory(|m| m.area_rect(popup_layer.id))
            .expect("the popup layer has no rect");
        assert!(
            popup_rect.intersects(panel),
            "the popup ({popup_rect:?}) must overlap the panel ({panel:?}) for the z-order proof"
        );
        let at_center = ctx
            .memory(|m| {
                m.areas()
                    .layer_id_at(popup_rect.center(), &Default::default())
            })
            .expect("no layer at the popup center");
        assert_eq!(
            at_center.id, popup_layer.id,
            "the hit-test at the popup center must resolve to the popup layer, not {at_center:?}"
        );

        // Interactability: click the first option (GRANTABLE[0] =
        // FreeBusyReader, which differs from the default Reader draft) — a
        // popup hidden below the modal layer would eat this click instead.
        let opt = egui::pos2(
            popup_rect.center().x,
            popup_rect.min.y + popup_rect.height() * 0.15,
        );
        wizard_click_frame(&mut app, &ctx, opt);
        let after = ui::calendar_share_invite_role(&ctx);
        assert_eq!(
            after,
            Some(gcalendar_google::AclRole::FreeBusyReader),
            "clicking the first popup option above the modal layer must change the role draft"
        );
    }

    // ---- 0.21.0: conflicts modal backdrop click dismisses ----

    #[test]
    fn conflicts_modal_backdrop_click_dismisses_in_headless_pass() {
        let ctx = egui::Context::default();
        ui::install(&ctx, false);
        let mut app = wizard_test_app();
        app.oauth_wizard = None;
        // Open via the persisted flag; an absent fade instant resolves to p = 1.
        ctx.data_mut(|d| d.insert_persisted(egui::Id::unique("conflicts-modal"), true));
        // Frame 1 is the modal area's sizing pass (egui hides/non-interacts
        // the first frame); frame 2 onward is interactive.
        wizard_frame(&mut app, &ctx, wizard_raw_input(wizard_screen_size()));
        assert!(ui::conflicts_modal_open(&ctx), "conflicts modal must be open");
        // Click the scrim outside the panel rect (fixed pos [360, 200]); the
        // dismissible modal has close_on_outside: true.
        wizard_click_frame(&mut app, &ctx, egui::pos2(50.0, 50.0));
        assert!(
            !ui::conflicts_modal_open(&ctx),
            "backdrop click outside the conflicts modal must dismiss it"
        );
    }

    // ---- 0.13.0: save an existing event as a template ----

    fn save_template_test_event() -> gcalendar_core::models::Event {
        gcalendar_core::models::Event {
            id: "ev-save".into(),
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            external_id: None,
            source_key: None,
            summary: "Weekly sync".into(),
            description: Some("Agenda".into()),
            location: Some("Room 4".into()),
            start: "2026-12-22T09:00:00Z".parse().unwrap(),
            end: "2026-12-22T09:45:00Z".parse().unwrap(),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("RRULE:FREQ=WEEKLY".into()),
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: Default::default(),
            color_id: Some(3),
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn save_event_as_template_persists_and_refreshes() {
        let mut app = wizard_test_app();
        let ev = save_template_test_event();
        assert!(app.event_templates.is_empty());
        assert!(app.save_event_as_template(&ev, "  Weekly  "));
        assert_eq!(app.event_templates.len(), 1, "list refreshed from the store");
        let t = &app.event_templates[0];
        assert_eq!(t.name, "Weekly");
        assert_eq!(t.title, "Weekly sync");
        assert_eq!(t.description, "Agenda");
        assert_eq!(t.location, "Room 4");
        assert_eq!(t.duration_minutes, 45);
        assert_eq!(t.color_id, Some(3));
        assert_eq!(t.calendar_id.as_deref(), Some("cal"));
        assert_eq!(t.recurrence.as_deref(), Some("RRULE:FREQ=WEEKLY"));
        assert!(t.reminders_json.is_none());
        assert!(app.status_line.contains("Saved as template"), "{}", app.status_line);
        // The row really landed in the store.
        let db = app.db.as_ref().unwrap();
        assert_eq!(db.list_event_templates().unwrap().len(), 1);
    }

    #[test]
    fn save_event_as_template_refuses_blank_name() {
        let mut app = wizard_test_app();
        let ev = save_template_test_event();
        assert!(!app.save_event_as_template(&ev, "   "));
        assert!(app.event_templates.is_empty());
        assert!(app.db.as_ref().unwrap().list_event_templates().unwrap().is_empty());
        assert!(app.status_line.is_empty());
    }

    // ---- 0.15.0: undo-safe deletes (template + recurring-series toasts) ----

    fn undo_safe_test_template() -> gcalendar_core::templates::EventTemplate {
        gcalendar_core::templates::EventTemplate {
            id: String::new(),
            name: "standup".into(),
            title: "Daily standup".into(),
            description: "Agenda + blockers".into(),
            location: "Room 4".into(),
            duration_minutes: 45,
            color_id: Some(7),
            calendar_id: Some("cal".into()),
            recurrence: Some("RRULE:FREQ=DAILY".into()),
            reminders_json: Some(r#"[{"method":"popup","amount":10,"unit":"minute"}]"#.into()),
        }
    }

    fn undo_safe_test_event(
        id: &str,
        account: &str,
        calendar: &str,
        external: &str,
    ) -> gcalendar_core::models::Event {
        gcalendar_core::models::Event {
            id: id.into(),
            account_id: account.into(),
            calendar_id: calendar.into(),
            external_id: Some(external.into()),
            source_key: None,
            summary: format!("series {id}"),
            description: None,
            location: None,
            start: "2026-12-22T09:00:00Z".parse().unwrap(),
            end: "2026-12-22T10:00:00Z".parse().unwrap(),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("RRULE:FREQ=WEEKLY".into()),
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: Default::default(),
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn template_delete_undo_reinserts_the_exact_template() {
        let mut app = wizard_test_app();
        let id = app
            .db
            .as_ref()
            .unwrap()
            .add_event_template(&undo_safe_test_template())
            .unwrap();
        app.reload_event_templates();
        let row = app.event_templates.iter().find(|t| t.id == id).unwrap().clone();

        // The confirm branch's flow: snapshot the row, delete, then run the
        // toast's revert (restore_event_template = upsert under the same id
        // + list refresh).
        let restore = app.event_templates.iter().find(|t| t.id == id).cloned();
        app.remove_event_template(&id);
        assert!(
            app.event_templates.iter().all(|t| t.id != id),
            "deleted row gone from the list"
        );
        assert!(
            app.db.as_ref().unwrap().list_event_templates().unwrap().is_empty(),
            "deleted row gone from the store"
        );
        if let Some(tpl) = restore {
            app.restore_event_template(&tpl);
        }
        let again = app
            .event_templates
            .iter()
            .find(|t| t.id == id)
            .expect("restored row back in the list");
        assert_eq!(again, &row, "same id, every field intact");
        assert!(
            app.db.as_ref().unwrap().list_event_templates().unwrap().iter().any(|t| t.id == id),
            "restored row durable in the store"
        );
    }

    #[test]
    fn series_delete_undo_restores_rrule_and_outbox_matches_oneoff() {
        let mut app = wizard_test_app();
        let db = app.db.as_ref().unwrap();
        // The events table FKs its account: seed the demo accounts first.
        for a in &app.accounts {
            db.upsert_account(a).unwrap();
        }
        let series = undo_safe_test_event("e-ser", super::data::WORK, "cal-primary", "g-ser");
        let oneoff = undo_safe_test_event("e-one", super::data::PERSONAL, "cal-fitness", "g-one");
        db.upsert_event(&series).unwrap();
        db.upsert_event(&oneoff).unwrap();
        drop(db);
        app.events.push(series.clone());
        app.events.push(oneoff.clone());

        // The recurring-series confirm path (series toast key) …
        ui::delete_event_from_detail(&mut app, &series, "events.series_deleted_undo");
        ui::revert_deleted_event(&mut app, &series);
        // … and the one-off path (the unchanged D10 key).
        ui::delete_event_from_detail(&mut app, &oneoff, "detail.event_deleted");
        ui::revert_deleted_event(&mut app, &oneoff);

        // The series master is back with its rrule intact.
        let restored = app.events.iter().find(|e| e.id == "e-ser").unwrap();
        assert_eq!(restored.rrule.as_deref(), Some("RRULE:FREQ=WEEKLY"));
        assert_eq!(restored.external_id.as_deref(), Some("g-ser"));
        assert!(restored.deleted_at.is_none());

        // Outbox: the queued delete op was neutralised in both paths — each
        // account is left with exactly the restored row's own `update` op,
        // the identical state a one-off delete + undo leaves.
        let ser_ops = app.db.as_ref().unwrap().pending_ops(super::data::WORK).unwrap();
        assert_eq!(ser_ops.len(), 1, "delete op cancelled, only the update op remains");
        assert_eq!(ser_ops[0].1, "event");
        assert_eq!(ser_ops[0].2, "e-ser"); // local id — the restored row's own op
        assert_eq!(ser_ops[0].3, "update");
        let one_ops = app.db.as_ref().unwrap().pending_ops(super::data::PERSONAL).unwrap();
        assert_eq!(one_ops.len(), 1);
        assert_eq!(one_ops[0].1, "event");
        assert_eq!(one_ops[0].3, "update");
        // the two outbox states match in shape (no leftover delete op)
        assert_eq!(
            ser_ops.iter().map(|o| o.3.clone()).collect::<Vec<_>>(),
            one_ops.iter().map(|o| o.3.clone()).collect::<Vec<_>>()
        );
    }

    #[test]
    fn second_undo_toast_replaces_the_first() {
        let mut app = wizard_test_app();
        let db = app.db.as_ref().unwrap();
        for a in &app.accounts {
            db.upsert_account(a).unwrap();
        }
        let a = undo_safe_test_event("e-a", super::data::WORK, "cal-primary", "g-a");
        let b = undo_safe_test_event("e-b", super::data::WORK, "cal-event", "g-b");
        db.upsert_event(&a).unwrap();
        db.upsert_event(&b).unwrap();
        drop(db);
        app.events.push(a.clone());
        app.events.push(b.clone());
        let a = app.events.iter().find(|e| e.id == "e-a").cloned().unwrap();
        let b = app.events.iter().find(|e| e.id == "e-b").cloned().unwrap();

        ui::delete_event_from_detail(&mut app, &a, "detail.event_deleted");
        assert_eq!(app.undo_toast.as_ref().unwrap().message_key, "detail.event_deleted");
        // A second delete takes the same single slot (existing semantics):
        ui::delete_event_from_detail(&mut app, &b, "events.series_deleted_undo");
        let toast = app.undo_toast.take().expect("exactly one toast slot");
        assert_eq!(toast.message_key, "events.series_deleted_undo");
        // The first toast's revert was discarded with it: firing the second
        // restores only `e-b`.
        (toast.revert)(&mut app);
        assert!(app.events.iter().any(|e| e.id == "e-b"));
        assert!(!app.events.iter().any(|e| e.id == "e-a"));
        assert!(app.undo_toast.is_none(), "the slot is empty after the revert ran");
    }

    #[test]
    fn eframe_dependency_keeps_the_clipboard_feature() {
        // The paste root cause was a dependency-feature regression:
        // `default-features = false` on the eframe dependency silently
        // dropped eframe's `clipboard` feature (→ egui-winit/clipboard →
        // arboard), removing the OS clipboard from every shipped binary
        // while typing kept working. The headless paste test above cannot
        // see that (it injects `Event::Paste` directly, bypassing the
        // clipboard), so this test pins the feature on BOTH platform
        // blocks of the manifest. If a future dependency tune drops it
        // again, this fails here instead of in a user's hands.
        let manifest = include_str!("../Cargo.toml");
        let eframe_lines: Vec<&str> = manifest
            .lines()
            .filter(|l| l.trim_start().starts_with("eframe = {"))
            .collect();
        assert_eq!(
            eframe_lines.len(),
            2,
            "expected the non-Windows + Windows eframe dependency lines in Cargo.toml"
        );
        for line in eframe_lines {
            assert!(
                line.contains("\"clipboard\""),
                "eframe dependency dropped the `clipboard` feature — the OS \
                 clipboard (Ctrl+V / Ctrl+C) would silently vanish from the \
                 build: {line}"
            );
        }
    }

    // ---- P14 (0.27.0): boot-time motion-tier resolution ----
    #[test]
    fn resolve_motion_tier_explicit_user_setting_always_wins() {
        // A stored tier survives even when the OS prefers reduced motion.
        assert_eq!(
            resolve_motion_tier(Some("minimal"), true),
            MotionMode::Minimal
        );
        assert_eq!(
            resolve_motion_tier(Some("off"), true),
            MotionMode::Off
        );
        assert_eq!(
            resolve_motion_tier(Some("full"), true),
            MotionMode::Full
        );
        assert_eq!(
            resolve_motion_tier(Some("reduced"), false),
            MotionMode::Reduced
        );
    }

    #[test]
    fn resolve_motion_tier_only_demotes_the_default_when_os_prefers_reduced() {
        // No stored value + OS reduced-motion preference → Reduced.
        assert_eq!(
            resolve_motion_tier(None, true),
            MotionMode::Reduced
        );
        // No stored value + no OS preference → the Full default.
        assert_eq!(resolve_motion_tier(None, false), MotionMode::Full);
    }

    // ---- 0.35.0 (P35): free/busy range loader ----

    #[test]
    fn load_busy_ranges_reads_freebusy_reader_settings_only() {
        let db = gcalendar_db::Db::open_in_memory().unwrap();
        let acc = gcalendar_core::models::Account {
            id: "a1".into(),
            provider: "google".into(),
            account_email: "u@e.c".into(),
            display_name: None,
            is_primary: true,
            status: gcalendar_core::models::AccountStatus::Connected,
            created_at: Utc::now(),
            updated_at: Utc::now(),
            revoked_at: None,
        };
        db.upsert_account(&acc).unwrap();
        let cal = gcalendar_core::models::Calendar {
            id: "cal-fb".into(),
            account_id: "a1".into(),
            external_id: Some("fb@group".into()),
            summary: "FB".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: false,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        };
        db.upsert_calendar(&cal).unwrap();
        db.set_calendar_access_role("cal-fb", Some("freeBusyReader")).unwrap();
        db.set_setting(
            "busy:cal-fb",
            r#"[["2026-12-16T07:30:00+00:00","2026-12-16T09:00:00+00:00"],["bad","x"]]"#,
        )
        .unwrap();
        let out = GCalendarApp::load_busy_ranges(&db, &[cal.clone()]);
        assert_eq!(out.len(), 1, "unparseable row skipped");
        assert_eq!(out[0].0, "cal-fb");
        assert_eq!(out[0].1.to_rfc3339(), "2026-12-16T07:30:00+00:00");
        assert_eq!(out[0].2.to_rfc3339(), "2026-12-16T09:00:00+00:00");

        // owner calendar: its busy row is ignored (role gate)
        let cal2 = gcalendar_core::models::Calendar {
            id: "cal-owner".into(),
            account_id: "a1".into(),
            external_id: Some("own@group".into()),
            summary: "Own".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        };
        db.upsert_calendar(&cal2).unwrap();
        db.set_calendar_access_role("cal-owner", Some("owner")).unwrap();
        db.set_setting(
            "busy:cal-owner",
            r#"[["2026-12-16T07:30:00+00:00","2026-12-16T09:00:00+00:00"]]"#,
        )
        .unwrap();
        let out2 = GCalendarApp::load_busy_ranges(&db, &[cal2]);
        assert!(out2.is_empty());
    }
    fn move_cal() -> gcalendar_core::models::Calendar {
        gcalendar_core::models::Calendar {
            id: "cal-a".into(),
            account_id: "acc".into(),
            external_id: Some("ext-a".into()),
            summary: "Alpha".into(),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn persist_event_move_calendar_queues_google_move_op() {
        let mut app = ics_app("google");
        let account_id = app.accounts[0].id.clone();
        app.calendars = vec![
            gcalendar_core::models::Calendar { account_id: account_id.clone(), ..move_cal() },
            gcalendar_core::models::Calendar {
                id: "cal-b".into(),
                external_id: Some("ext-b".into()),
                summary: "Beta".into(),
                is_primary: false,
                account_id: account_id.clone(),
                ..move_cal()
            },
        ];
        app.events.clear();
        let mut ev = crate::data::demo_events()[0].clone();
        ev.account_id = account_id.clone();
        ev.calendar_id = "cal-a".into();
        ev.external_id = Some("g-ev".into());
        ev.deleted_at = None;
        app.events.push(ev.clone());
        {
            let db = app.db.as_ref().unwrap();
            for c in &app.calendars {
                db.upsert_calendar(c).unwrap();
            }
            db.upsert_event(&ev).unwrap();
        }
        let mut moved = ev.clone();
        moved.calendar_id = "cal-b".into();
        app.persist_event_move_calendar("cal-a", &moved);
        let db = app.db.as_ref().unwrap();
        // local row reassigned
        let rows = db
            .list_events(
                None,
                chrono::DateTime::<chrono::Utc>::MIN_UTC,
                chrono::DateTime::<chrono::Utc>::MAX_UTC,
            )
            .unwrap();
        let row = rows.iter().find(|e| e.id == ev.id).unwrap();
        assert_eq!(row.calendar_id, "cal-b");
        // exact Google move op shape read by ("event","move")
        let ops = db.pending_ops(&account_id).unwrap();
        let move_ops: Vec<_> = ops
            .iter()
            .filter(|o| o.1 == "event" && o.3 == "move")
            .collect();
        assert_eq!(move_ops.len(), 1);
        assert_eq!(move_ops[0].2, "g-ev");
        let payload: serde_json::Value =
            serde_json::from_str(move_ops[0].4.as_deref().unwrap()).unwrap();
        assert_eq!(payload["calendarId"], "ext-a");
        assert_eq!(payload["destination"], "ext-b");
    }

    #[test]
    fn persist_event_move_calendar_local_only_reassigns_without_op() {
        let mut app = ics_app("local");
        let account_id = app.accounts[0].id.clone();
        app.events.clear();
        let mut ev = crate::data::demo_events()[0].clone();
        ev.account_id = account_id.clone();
        ev.calendar_id = "cal-a".into();
        ev.external_id = None;
        ev.deleted_at = None;
        app.events.push(ev.clone());
        app.db.as_ref().unwrap().upsert_event(&ev).unwrap();
        let mut moved = ev.clone();
        moved.calendar_id = "cal-b".into();
        app.persist_event_move_calendar("cal-a", &moved);
        let db = app.db.as_ref().unwrap();
        let rows = db
            .list_events(
                None,
                chrono::DateTime::<chrono::Utc>::MIN_UTC,
                chrono::DateTime::<chrono::Utc>::MAX_UTC,
            )
            .unwrap();
        assert_eq!(rows.iter().find(|e| e.id == ev.id).unwrap().calendar_id, "cal-b");
        assert!(db.pending_ops(&account_id).unwrap().is_empty());
    }

    #[test]
    fn persist_task_delete_tombstones_and_queues_google_delete_op() {
        let mut app = ics_app("google");
        let account_id = app.accounts[0].id.clone();
        let tl = gcalendar_core::models::TaskList {
            id: "tl-a".into(),
            account_id: account_id.clone(),
            external_id: Some("glist".into()),
            title: "Work".into(),
            etag: None,
            deleted_at: None,
        };
        app.task_lists = vec![tl.clone()];
        app.tasks.clear();
        let mut task = crate::data::demo_tasks()[0].clone();
        task.account_id = account_id.clone();
        task.task_list_id = "tl-a".into();
        task.external_id = Some("gtask".into());
        task.deleted_at = None;
        app.tasks.push(task.clone());
        {
            let db = app.db.as_ref().unwrap();
            db.upsert_task_list(&tl).unwrap();
            db.upsert_task(&task).unwrap();
        }
        assert!(app.persist_task_delete(&task));
        let db = app.db.as_ref().unwrap();
        assert!(db.list_tasks("tl-a").unwrap().is_empty(), "tombstone filtered");
        let ops = db.pending_ops(&account_id).unwrap();
        let dels: Vec<_> = ops
            .iter()
            .filter(|o| o.1 == "task" && o.3 == "delete")
            .collect();
        assert_eq!(dels.len(), 1);
        assert_eq!(dels[0].2, "gtask");
        let payload: serde_json::Value =
            serde_json::from_str(dels[0].4.as_deref().unwrap()).unwrap();
        assert_eq!(payload["taskListId"], "glist");
    }

    #[test]
    fn persist_task_delete_local_only_tombstones_without_op() {
        let mut app = ics_app("local");
        let account_id = app.accounts[0].id.clone();
        app.tasks.clear();
        let mut task = crate::data::demo_tasks()[0].clone();
        task.account_id = account_id.clone();
        task.external_id = Some("gtask".into());
        task.deleted_at = None;
        app.tasks.push(task.clone());
        {
            let db = app.db.as_ref().unwrap();
            db.upsert_task(&task).unwrap();
        }
        assert!(app.persist_task_delete(&task));
        let db = app.db.as_ref().unwrap();
        assert!(db.list_tasks(&task.task_list_id).unwrap().is_empty());
        assert!(db.pending_ops(&account_id).unwrap().is_empty());
    }

}
