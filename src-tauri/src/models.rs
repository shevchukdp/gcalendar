use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppErrorCode {
    Validation,
    NotFound,
    Forbidden,
    Conflict,
    Auth,
    Network,
    Db,
    Desktop,
    Internal,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppError {
    pub code: AppErrorCode,
    pub message: String,
    pub retryable: bool,
}

impl AppError {
    pub fn validation(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Validation, message: msg.into(), retryable: false }
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::NotFound, message: msg.into(), retryable: false }
    }
    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Forbidden, message: msg.into(), retryable: false }
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Conflict, message: msg.into(), retryable: true }
    }
    pub fn auth(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Auth, message: msg.into(), retryable: false }
    }
    pub fn network(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Network, message: msg.into(), retryable: true }
    }
    pub fn db(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Db, message: msg.into(), retryable: false }
    }
    pub fn desktop(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Desktop, message: msg.into(), retryable: false }
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        Self { code: AppErrorCode::Internal, message: msg.into(), retryable: false }
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{:?}] {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        Self::db(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        Self::internal(format!("JSON error: {e}"))
    }
}

impl From<tauri::Error> for AppError {
    fn from(e: tauri::Error) -> Self {
        Self::desktop(e.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Demo,
    Local,
    Google,
}

impl Provenance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Demo => "demo",
            Self::Local => "local",
            Self::Google => "google",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "demo" => Self::Demo,
            "google" => Self::Google,
            _ => Self::Local,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccountStatus {
    Connected,
    Reauth,
    Error,
    Offline,
    Revoked,
}

impl AccountStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connected => "connected",
            Self::Reauth => "reauth",
            Self::Error => "error",
            Self::Offline => "offline",
            Self::Revoked => "revoked",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "connected" => Self::Connected,
            "reauth" => Self::Reauth,
            "error" => Self::Error,
            "offline" => Self::Offline,
            _ => Self::Revoked,
        }
    }
}

/// Persisted account row (schema V6 `accounts` table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountRecord {
    pub id: String,
    pub provider: String,
    pub account_email: String,
    pub display_name: Option<String>,
    pub is_primary: bool,
    pub status: AccountStatus,
    pub created_at: String,
    pub updated_at: String,
    pub revoked_at: Option<String>,
}

/// IPC-facing account projection returned by the Tauri account commands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    pub id: String,
    pub provider: String,
    pub account_email: String,
    pub display_name: Option<String>,
    pub is_primary: bool,
    pub status: AccountStatus,
    pub created_at: String,
    pub updated_at: String,
    pub revoked_at: Option<String>,
}

impl From<AccountRecord> for AccountDto {
    fn from(a: AccountRecord) -> Self {
        Self {
            id: a.id,
            provider: a.provider,
            account_email: a.account_email,
            display_name: a.display_name,
            is_primary: a.is_primary,
            status: a.status,
            created_at: a.created_at,
            updated_at: a.updated_at,
            revoked_at: a.revoked_at,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddAccountInput {
    pub email: String,
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub is_primary: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AccessRole {
    Owner,
    Writer,
    Reader,
    FreeBusyReader,
}

impl AccessRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Writer => "writer",
            Self::Reader => "reader",
            Self::FreeBusyReader => "freeBusyReader",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "owner" => Self::Owner,
            "writer" => Self::Writer,
            "reader" => Self::Reader,
            _ => Self::FreeBusyReader,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventStatus {
    Confirmed,
    Tentative,
    Cancelled,
}

impl EventStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Tentative => "tentative",
            Self::Cancelled => "cancelled",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "tentative" => Self::Tentative,
            "cancelled" => Self::Cancelled,
            _ => Self::Confirmed,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RsvpStatus {
    NeedsAction,
    Accepted,
    Tentative,
    Declined,
}

impl RsvpStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeedsAction => "needsAction",
            Self::Accepted => "accepted",
            Self::Tentative => "tentative",
            Self::Declined => "declined",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "needsAction" => Self::NeedsAction,
            "tentative" => Self::Tentative,
            "declined" => Self::Declined,
            _ => Self::Accepted,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderMethod {
    Popup,
    Email,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderUnit {
    Minutes,
    Hours,
    Days,
    Weeks,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderRule {
    pub method: ReminderMethod,
    pub minutes: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditScope {
    Single,
    ThisAndFollowing,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SendUpdates {
    All,
    ExternalOnly,
    None,
}

impl SendUpdates {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::ExternalOnly => "externalOnly",
            Self::None => "none",
        }
    }

    pub fn from_db(s: &str) -> Option<Self> {
        match s {
            "all" => Some(Self::All),
            "externalOnly" => Some(Self::ExternalOnly),
            "none" => Some(Self::None),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowKind {
    Main,
    Popover,
    Quickadd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    #[serde(alias = "id")]
    En,
    Ru,
    Uk,
    De,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DensityMode {
    Comfortable,
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnimationMode {
    Full,
    Minimal,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarView {
    Day,
    Week,
    Month,
    Agenda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarPlacement {
    Auto,
    LeftEdge,
    BeforeNotificationArea,
    BeforeStartButton,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetingProvider {
    Meet,
    Zoom,
    Teams,
    Discord,
    Webex,
    Jitsi,
    Slack,
    Whereby,
    Gather,
    Skype,
    Goto,
    Chime,
    Other,
}

impl MeetingProvider {
    pub fn platform_name(self) -> &'static str {
        match self {
            Self::Meet => "Meet",
            Self::Zoom => "Zoom",
            Self::Teams => "Teams",
            Self::Discord => "Discord",
            Self::Webex => "Webex",
            Self::Jitsi => "Jitsi",
            Self::Slack => "Slack",
            Self::Whereby => "Whereby",
            Self::Gather => "Gather",
            Self::Skype => "Skype",
            Self::Goto => "GoTo",
            Self::Chime => "Chime",
            Self::Other => "Meeting",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimeFormat {
    #[serde(rename = "24h")]
    H24,
    #[serde(rename = "12h")]
    H12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskStatus {
    NeedsAction,
    Completed,
}

impl TaskStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NeedsAction => "needsAction",
            Self::Completed => "completed",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "completed" => Self::Completed,
            _ => Self::NeedsAction,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attendee {
    pub email: String,
    pub display_name: Option<String>,
    pub response_status: RsvpStatus,
    pub organizer: bool,
    pub is_self: bool,
    pub optional: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarRecord {
    pub id: String,
    pub summary: String,
    pub description: String,
    pub time_zone: string_alias::Str,
    pub color_id: Option<String>,
    pub background_color: String,
    pub foreground_color: String,
    pub access_role: AccessRole,
    pub is_primary: bool,
    pub is_selected: bool,
    pub default_reminders: Vec<ReminderRule>,
    pub all_day_default_reminders: Vec<ReminderRule>,
    pub provenance: Provenance,
    pub has_sync_token: bool,
    pub updated_at: String,
    #[serde(default, skip_serializing)]
    pub sync_token: Option<String>,
    #[serde(default, skip_serializing)]
    pub etag: Option<String>,
    #[serde(default, skip_serializing)]
    pub deleted_at: Option<String>,
}

mod string_alias {
    pub type Str = String;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRecord {
    pub id: String,
    pub calendar_id: String,
    pub ical_uid: Option<String>,
    pub summary: String,
    pub description: String,
    pub location: String,
    pub start_at: String,
    pub end_at: String,
    pub start_tz: String,
    pub end_tz: String,
    pub is_all_day: bool,
    pub color_id: Option<String>,
    pub status: EventStatus,
    pub visibility: String,
    pub transparency: String,
    pub rrule: Option<String>,
    pub exdate: Vec<String>,
    pub rdate: Vec<String>,
    pub recurring_event_id: Option<String>,
    pub original_start_time: Option<String>,
    pub use_default_reminders: bool,
    pub reminders_overrides: Vec<ReminderRule>,
    pub organizer_email: Option<String>,
    pub organizer_display_name: Option<String>,
    pub is_organizer: bool,
    pub guests_can_modify: bool,
    pub self_rsvp: RsvpStatus,
    pub attendees: Vec<Attendee>,
    pub conference_url: Option<String>,
    pub conference_data_json: Option<String>,
    pub pending_meet: bool,
    pub pending_send_updates: Option<SendUpdates>,
    pub provenance: Provenance,
    pub etag: Option<String>,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

pub fn normalize_visibility(v: Option<&str>) -> String {
    match v {
        Some("public") => "public".to_string(),
        Some("private") => "private".to_string(),
        _ => "default".to_string(),
    }
}

pub fn normalize_transparency(v: Option<&str>) -> String {
    match v {
        Some("transparent") => "transparent".to_string(),
        _ => "opaque".to_string(),
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventInstance {
    pub instance_key: String,
    pub event_id: String,
    pub master_event_id: Option<String>,
    pub calendar_id: String,
    pub summary: String,
    pub description: String,
    pub location: String,
    pub start_at: String,
    pub end_at: String,
    pub start_tz: String,
    pub end_tz: String,
    pub is_all_day: bool,
    pub color_id: Option<String>,
    pub effective_color_hex: String,
    pub status: EventStatus,
    pub visibility: String,
    pub transparency: String,
    pub rrule: Option<String>,
    pub is_recurring: bool,
    pub is_exception: bool,
    pub original_start_time: Option<String>,
    pub use_default_reminders: bool,
    pub reminders_overrides: Vec<ReminderRule>,
    pub effective_reminders: Vec<ReminderRule>,
    pub organizer_email: Option<String>,
    pub organizer_display_name: Option<String>,
    pub is_organizer: bool,
    pub guests_can_modify: bool,
    pub can_edit_schedule: bool,
    pub self_rsvp: RsvpStatus,
    pub attendees: Vec<Attendee>,
    pub meeting_url: Option<String>,
    pub meeting_provider: Option<MeetingProvider>,
    pub pending_meet: bool,
    pub pending_send_updates: Option<SendUpdates>,
    pub provenance: Provenance,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskListRecord {
    pub id: String,
    pub title: String,
    pub is_default: bool,
    pub provenance: Provenance,
    pub updated_at: String,
    #[serde(default, skip_serializing)]
    pub etag: Option<String>,
    #[serde(default, skip_serializing)]
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRecord {
    pub id: String,
    pub task_list_id: String,
    pub title: String,
    pub notes: String,
    pub due_date: Option<String>,
    pub status: TaskStatus,
    pub completed_at: Option<String>,
    pub position: String,
    pub parent_task_id: Option<String>,
    pub provenance: Provenance,
    pub updated_at: String,
    #[serde(default, skip_serializing)]
    pub etag: Option<String>,
    #[serde(default, skip_serializing)]
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SnoozedReminderRecord {
    pub id: String,
    pub event_id: String,
    pub instance_start: String,
    pub fire_at: String,
    pub fired: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default)]
    pub header_title: Option<String>,
    #[serde(default)]
    pub proxy_url: String,
    #[serde(default)]
    pub obsidian_enabled: bool,
    #[serde(default)]
    pub obsidian_vault_path: String,
    #[serde(default)]
    pub obsidian_note_folder: String,
    pub language: Language,
    pub theme: ThemeMode,
    pub density: DensityMode,
    pub animation_mode: AnimationMode,
    pub default_view: CalendarView,
    pub week_starts_on: u8,
    pub time_format: TimeFormat,
    pub quick_add_shortcut: String,
    pub autostart: bool,
    pub snooze_minutes: u32,
    pub daily_tasks_reminder_enabled: bool,
    pub daily_tasks_reminder_time: String,
    pub taskbar_widget_enabled: bool,
    pub taskbar_placement: TaskbarPlacement,
    pub show_tasks_in_all_day: bool,
    pub left_sidebar_open: bool,
    pub right_sidebar_open: bool,
    /// 0.24.0 overlay: floating sync log window mode (default off).
    #[serde(default)]
    pub log_window: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            header_title: None,
            proxy_url: String::new(),
            obsidian_enabled: false,
            obsidian_vault_path: String::new(),
            obsidian_note_folder: String::new(),
            language: Language::En,
            theme: ThemeMode::System,
            density: DensityMode::Comfortable,
            animation_mode: AnimationMode::Full,
            default_view: CalendarView::Week,
            week_starts_on: 1,
            time_format: TimeFormat::H24,
            quick_add_shortcut: "Ctrl+Alt+N".to_string(),
            autostart: true,
            snooze_minutes: 5,
            daily_tasks_reminder_enabled: true,
            daily_tasks_reminder_time: "08:00".to_string(),
            taskbar_widget_enabled: true,
            taskbar_placement: TaskbarPlacement::Auto,
            show_tasks_in_all_day: true,
            left_sidebar_open: true,
            right_sidebar_open: false,
            log_window: false,
        }
    }
}

fn deserialize_double_option<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    serde::Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettingsPatch {
    #[serde(default, deserialize_with = "deserialize_double_option")]
    pub header_title: Option<Option<String>>,
    pub proxy_url: Option<String>,
    pub obsidian_enabled: Option<bool>,
    pub obsidian_vault_path: Option<String>,
    pub obsidian_note_folder: Option<String>,
    pub language: Option<Language>,
    pub theme: Option<ThemeMode>,
    pub density: Option<DensityMode>,
    pub animation_mode: Option<AnimationMode>,
    pub default_view: Option<CalendarView>,
    pub week_starts_on: Option<u8>,
    pub time_format: Option<TimeFormat>,
    pub quick_add_shortcut: Option<String>,
    pub autostart: Option<bool>,
    pub snooze_minutes: Option<u32>,
    pub daily_tasks_reminder_enabled: Option<bool>,
    pub daily_tasks_reminder_time: Option<String>,
    pub taskbar_widget_enabled: Option<bool>,
    pub taskbar_placement: Option<TaskbarPlacement>,
    pub show_tasks_in_all_day: Option<bool>,
    pub left_sidebar_open: Option<bool>,
    pub right_sidebar_open: Option<bool>,
    pub log_window: Option<bool>,
}

impl AppSettings {
    pub fn apply_patch(&mut self, p: AppSettingsPatch) {
        if let Some(maybe_title) = p.header_title {
            self.header_title = match maybe_title {
                Some(v) => {
                    let trimmed = v.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.chars().take(32).collect())
                    }
                }
                None => None,
            };
        }
        if let Some(v) = p.proxy_url {
            self.proxy_url = v.trim().to_string();
        }
        if let Some(v) = p.obsidian_enabled {
            self.obsidian_enabled = v;
        }
        if let Some(v) = p.obsidian_vault_path {
            self.obsidian_vault_path = v.trim().to_string();
        }
        if let Some(v) = p.obsidian_note_folder {
            self.obsidian_note_folder = v.trim().to_string();
        }
        if let Some(v) = p.language { self.language = v; }
        if let Some(v) = p.theme { self.theme = v; }
        if let Some(v) = p.density { self.density = v; }
        if let Some(v) = p.animation_mode { self.animation_mode = v; }
        if let Some(v) = p.default_view { self.default_view = v; }
        if let Some(v) = p.week_starts_on { self.week_starts_on = v; }
        if let Some(v) = p.time_format { self.time_format = v; }
        if let Some(v) = p.quick_add_shortcut { self.quick_add_shortcut = v; }
        if let Some(v) = p.autostart { self.autostart = v; }
        if let Some(v) = p.snooze_minutes { self.snooze_minutes = v.clamp(1, 120); }
        if let Some(v) = p.daily_tasks_reminder_enabled { self.daily_tasks_reminder_enabled = v; }
        if let Some(v) = p.daily_tasks_reminder_time { self.daily_tasks_reminder_time = v; }
        if let Some(v) = p.taskbar_widget_enabled { self.taskbar_widget_enabled = v; }
        if let Some(v) = p.taskbar_placement { self.taskbar_placement = v; }
        if let Some(v) = p.show_tasks_in_all_day { self.show_tasks_in_all_day = v; }
        if let Some(v) = p.left_sidebar_open { self.left_sidebar_open = v; }
        if let Some(v) = p.right_sidebar_open { self.right_sidebar_open = v; }
        if let Some(v) = p.log_window { self.log_window = v; }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OAuthConnectionState {
    Disconnected,
    Connecting,
    Connected,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStatusDto {
    pub state: OAuthConnectionState,
    pub account_email: Option<String>,
    pub account_name: Option<String>,
    pub has_client_credentials: bool,
    pub client_id_preview: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncStateKind {
    Idle,
    Syncing,
    Offline,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusDto {
    pub state: SyncStateKind,
    pub last_synced_at: Option<String>,
    pub pending_queue_count: usize,
    pub open_conflicts_count: usize,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictEntityType {
    Calendar,
    Event,
    Task,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictStatus {
    Open,
    Restored,
    Dismissed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncConflictDto {
    pub id: String,
    pub entity_type: ConflictEntityType,
    pub entity_id: String,
    pub summary: String,
    pub local_snapshot_json: String,
    pub remote_snapshot_json: String,
    pub reason: String,
    pub status: ConflictStatus,
    pub created_at: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncIssueScope {
    Calendar,
    TaskList,
    Tasks,
}

impl SyncIssueScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::TaskList => "task_list",
            Self::Tasks => "tasks",
        }
    }

    pub fn from_db(s: &str) -> Self {
        match s {
            "calendar" => Self::Calendar,
            "task_list" => Self::TaskList,
            _ => Self::Tasks,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncIssueDto {
    pub scope: SyncIssueScope,
    pub target_id: String,
    pub message: String,
    pub first_seen: String,
    pub last_seen: String,
}

/// 0.5.3 overlay: per-table row counts of a written backup snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupSummary {
    /// Schema version of the store the backup was taken from.
    pub version: i32,
    /// Per-table row counts (every gcalendar real table, zero counts kept).
    pub tables: std::collections::BTreeMap<String, usize>,
}

/// 0.5.3 overlay: what a restore actually wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreSummary {
    /// Schema version the backup file carried (<= 1 step from current).
    pub version: i32,
    /// Rows inserted per known table (0 when the file carried none).
    pub tables: std::collections::BTreeMap<String, usize>,
    /// Tables the file carried that the current schema does not know.
    pub skipped_unknown_tables: usize,
}

/// 0.5.3 overlay: read-only inspection of a backup file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInspect {
    /// The `version` field the file carries.
    pub version: i32,
    /// Per-table row counts as carried by the file.
    pub tables: std::collections::BTreeMap<String, usize>,
    /// Tables in the file the current schema does not know.
    pub unknown_tables: usize,
    /// Total rows across every table in the file.
    pub row_total: usize,
}

/// 0.24.0 overlay: one persisted sync-log line for the log window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncLogLineDto {
    pub logged_at: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BusyRangeDto {
    pub calendar_id: String,
    pub start: String,
    pub end: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IcsImportResultDto {
    pub imported: usize,
    pub skipped: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationPromptDto {
    pub local_events_count: usize,
    pub local_tasks_count: usize,
    pub target_calendar_name: String,
    pub target_task_list_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationResultDto {
    pub migrated_events: usize,
    pub migrated_tasks: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscardResultDto {
    pub discarded_events: usize,
    pub discarded_tasks: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToastActionKind {
    Open,
    Join,
    Snooze,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToastFocusPayload {
    pub event_id: String,
    pub instance_start: String,
    pub action: ToastActionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskbarHostMode {
    Docked,
    FloatingFallback,
    Disabled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskbarHostStatus {
    pub mode: TaskbarHostMode,
    pub width: f64,
    pub height: f64,
    pub dpi: u32,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BootstrapStateDto {
    pub settings: AppSettings,
    pub calendars: Vec<CalendarRecord>,
    pub task_lists: Vec<TaskListRecord>,
    pub oauth: OAuthStatusDto,
    pub sync: SyncStatusDto,
    pub taskbar_host: TaskbarHostStatus,
    pub pending_migration: Option<MigrationPromptDto>,
    pub pending_focus: Option<ToastFocusPayload>,
    pub is_demo_mode: bool,
    pub local_time_zone: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FtsSearchResult {
    pub events: Vec<EventInstance>,
    pub tasks: Vec<TaskRecord>,
    pub calendars: Vec<CalendarRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedSearchDto {
    pub id: String,
    pub name: String,
    pub query: String,
    pub filter_json: String,
    pub created_at: String,
}

/// Saved Quick Add form snapshot (persisted in the `event_templates` table).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventTemplateDto {
    pub id: String,
    pub name: String,
    pub title: String,
    pub description: String,
    pub location: String,
    pub duration_minutes: i64,
    pub color_id: Option<String>,
    pub calendar_id: Option<String>,
    pub recurrence: Option<String>,
    pub reminders_json: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DataChangedPayload {
    pub scopes: Vec<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttendeeInput {
    pub email: String,
    pub display_name: Option<String>,
    pub optional: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateEventInput {
    pub calendar_id: String,
    pub summary: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: String,
    pub end_at: String,
    pub start_tz: String,
    pub end_tz: String,
    pub is_all_day: bool,
    pub color_id: Option<String>,
    pub rrule: Option<String>,
    pub use_default_reminders: bool,
    pub reminders_overrides: Option<Vec<ReminderRule>>,
    pub attendees: Option<Vec<AttendeeInput>>,
    pub create_meet: Option<bool>,
    pub send_updates: Option<SendUpdates>,
    pub visibility: Option<String>,
    pub transparency: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateEventInput {
    pub event_id: String,
    pub scope: EditScope,
    pub instance_start: Option<String>,
    pub calendar_id: Option<String>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start_at: Option<String>,
    pub end_at: Option<String>,
    pub start_tz: Option<String>,
    pub end_tz: Option<String>,
    pub is_all_day: Option<bool>,
    pub color_id: Option<String>,
    pub clear_color_id: Option<bool>,
    pub rrule: Option<String>,
    pub clear_rrule: Option<bool>,
    pub use_default_reminders: Option<bool>,
    pub reminders_overrides: Option<Vec<ReminderRule>>,
    pub attendees: Option<Vec<AttendeeInput>>,
    pub create_meet: Option<bool>,
    pub send_updates: Option<SendUpdates>,
    pub visibility: Option<String>,
    pub transparency: Option<String>,
}

pub const GOOGLE_CALENDAR_COLORS: [(&str, &str, &str); 24] = [
    ("1", "#AC725E", "#FFFFFF"),
    ("2", "#D06B64", "#FFFFFF"),
    ("3", "#F83A22", "#FFFFFF"),
    ("4", "#FA573C", "#FFFFFF"),
    ("5", "#FF7537", "#FFFFFF"),
    ("6", "#FFAD46", "#1D1D1D"),
    ("7", "#42D692", "#1D1D1D"),
    ("8", "#16A765", "#FFFFFF"),
    ("9", "#7BD148", "#1D1D1D"),
    ("10", "#B3DC6C", "#1D1D1D"),
    ("11", "#FBE983", "#1D1D1D"),
    ("12", "#FAD165", "#1D1D1D"),
    ("13", "#92E1C0", "#1D1D1D"),
    ("14", "#9FE1E7", "#1D1D1D"),
    ("15", "#9FC6E7", "#1D1D1D"),
    ("16", "#4986E7", "#FFFFFF"),
    ("17", "#9A9CFF", "#1D1D1D"),
    ("18", "#B99AFF", "#1D1D1D"),
    ("19", "#C2C2C2", "#1D1D1D"),
    ("20", "#CABDBF", "#1D1D1D"),
    ("21", "#CCA6AC", "#1D1D1D"),
    ("22", "#F691B2", "#1D1D1D"),
    ("23", "#CD74E6", "#FFFFFF"),
    ("24", "#A47AE2", "#FFFFFF"),
];

pub fn get_google_calendar_color(color_id: &str) -> Option<(&'static str, &'static str)> {
    GOOGLE_CALENDAR_COLORS
        .iter()
        .find(|(id, _, _)| *id == color_id)
        .map(|(_, bg, fg)| (*bg, *fg))
}

pub fn auto_contrast_foreground(hex: &str) -> &'static str {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&clean[0..2], 16),
            u8::from_str_radix(&clean[2..4], 16),
            u8::from_str_radix(&clean[4..6], 16),
        ) {
            let lin = |c: u8| {
                let s = f64::from(c) / 255.0;
                if s <= 0.03928 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            let lum = 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
            return if lum > 0.35 { "#1D1D1D" } else { "#FFFFFF" };
        }
    }
    "#FFFFFF"
}

/// Resolves Google `calendarList` colorId ("1".."24") and background/foreground hex pair.
pub fn resolve_calendar_color(
    color_id: Option<&str>,
    background_color: Option<&str>,
    foreground_color: Option<&str>,
) -> (Option<String>, String, String) {
    let clean_bg = background_color
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let clean_fg = foreground_color
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if let Some(cid) = color_id.map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((canon_bg, canon_fg)) = get_google_calendar_color(cid) {
            let bg = clean_bg.unwrap_or_else(|| canon_bg.to_string());
            let fg = clean_fg.unwrap_or_else(|| canon_fg.to_string());
            return (Some(cid.to_string()), bg, fg);
        }
    }

    if let Some(bg) = clean_bg {
        let fg = clean_fg.unwrap_or_else(|| auto_contrast_foreground(&bg).to_string());
        return (None, bg, fg);
    }

    (
        Some("16".to_string()),
        "#4986E7".to_string(),
        clean_fg.unwrap_or_else(|| "#FFFFFF".to_string()),
    )
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateCalendarInput {
    pub summary: String,
    pub description: Option<String>,
    pub color_id: Option<String>,
    pub background_color: Option<String>,
    pub foreground_color: Option<String>,
    pub time_zone: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCalendarInput {
    pub calendar_id: String,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub color_id: Option<String>,
    pub background_color: Option<String>,
    pub foreground_color: Option<String>,
    pub is_selected: Option<bool>,
    pub default_reminders: Option<Vec<ReminderRule>>,
    pub all_day_default_reminders: Option<Vec<ReminderRule>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateTaskInput {
    pub task_list_id: String,
    pub title: String,
    pub notes: Option<String>,
    pub due_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateTaskInput {
    pub task_id: String,
    pub title: Option<String>,
    pub notes: Option<String>,
    pub due_date: Option<String>,
    pub clear_due_date: Option<bool>,
    pub status: Option<TaskStatus>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskbarRenderModel {
    pub primary_text: String,
    pub secondary_text: String,
    pub tooltip: String,
    pub accent_hex: String,
    pub is_live: bool,
    pub is_urgent: bool,
    pub target_event_id: Option<String>,
    pub target_instance_start: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PopoverShownPayload {
    pub animate: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToastDeepLinkAction {
    Open { event_id: String, instance_start: String },
    Join { event_id: String, instance_start: String },
    OpenLocation { event_id: String, instance_start: String },
    Snooze { event_id: String, instance_start: String, minutes: Option<u32> },
    OpenTasks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntityRemappedPayload {
    pub entity_type: String,
    pub old_id: String,
    pub new_id: String,
    pub calendar_id: Option<String>,
}
