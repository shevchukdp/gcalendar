use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::mpsc::UnboundedSender;

use crate::db::Db;
use crate::obsidian::ObsidianHandle;
use crate::models::{
    AppSettings, MigrationPromptDto, OAuthConnectionState, OAuthStatusDto, SyncStateKind,
    SyncStatusDto, TaskbarHostMode, TaskbarHostStatus, ToastFocusPayload, WindowKind,
};

#[derive(Debug, Clone)]
pub enum SyncSignal {
    PushNow,
    PullNow { reason: String },
    SyncCalendar(String),
    Disconnect,
    ProxyChanged,
}

#[derive(Debug, Clone)]
pub enum DesktopSignal {
    RefreshTaskbarAndReminders,
    SettingsChanged(AppSettings),
    OpenWindow {
        kind: WindowKind,
        focus: Option<ToastFocusPayload>,
    },
    TriggerTestToast,
    TaskbarEnabledChanged(bool),
}

pub struct AppState {
    pub db: Db,
    pub sync_tx: UnboundedSender<SyncSignal>,
    pub desktop_tx: UnboundedSender<DesktopSignal>,
    pub sync_status: RwLock<SyncStatusDto>,
    pub oauth_status: RwLock<OAuthStatusDto>,
    pub taskbar_status: RwLock<TaskbarHostStatus>,
    pub pending_focus: Mutex<Option<ToastFocusPayload>>,
    pub pending_migration: Mutex<Option<MigrationPromptDto>>,
    pub tray_quit_requested: std::sync::atomic::AtomicBool,
    pub local_tz: Arc<String>,
    pub obsidian: ObsidianHandle,
}

impl AppState {
    pub fn new(
        db: Db,
        sync_tx: UnboundedSender<SyncSignal>,
        desktop_tx: UnboundedSender<DesktopSignal>,
        local_tz: String,
        obsidian: ObsidianHandle,
    ) -> Self {
        Self {
            db,
            sync_tx,
            desktop_tx,
            sync_status: RwLock::new(SyncStatusDto {
                state: SyncStateKind::Idle,
                last_synced_at: None,
                pending_queue_count: 0,
                open_conflicts_count: 0,
                last_error: None,
            }),
            oauth_status: RwLock::new(OAuthStatusDto {
                state: OAuthConnectionState::Disconnected,
                account_email: None,
                account_name: None,
                has_client_credentials: false,
                client_id_preview: None,
                last_error: None,
            }),
            taskbar_status: RwLock::new(TaskbarHostStatus {
                mode: TaskbarHostMode::Disabled,
                width: 0.0,
                height: 0.0,
                dpi: 96,
                reason: None,
            }),
            pending_focus: Mutex::new(None),
            pending_migration: Mutex::new(None),
            tray_quit_requested: std::sync::atomic::AtomicBool::new(false),
            local_tz: Arc::new(local_tz),
            obsidian,
        }
    }
}
