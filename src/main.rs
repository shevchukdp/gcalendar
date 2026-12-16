//! gcalendar — an alternative Google Calendar / Google Tasks desktop client.
//!
//! Rebuild of the reference client's core features with eframe/egui:
//! day / week / month / agenda views, GM3 "Operate" surface, event editor with
//! RRULE + reminders, Tasks sidebar, Quick Add (3 modes), command palette,
//! multi-account scope, offline outbox and LWW conflicts.
//!
//! Every number used by the behaviour is listed in `app/MECHANICS.md`
//! (and `app/mechanics.json`).

use chrono::{DateTime, NaiveDate, Timelike, TimeZone, Utc};
use eframe::egui::{self, Color32, FontId, Rect, Sense, Stroke, TextFormat, Vec2};

use gcalendar_core::models::{
    Account, AccountStatus, Attendee, Calendar, Conference, Event, EventStatus,
    Reminder, ReminderMethod, ReminderUnit, Task, TaskList, TaskStatus, Visibility,
};
use gcalendar_core::policy::ConflictRecord;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionMode {
    Full,
    Minimal,
    Off,
}

/// Posted back by the background sync thread when one cycle finishes.
struct SyncOutcome {
    /// Text for the status line; empty means "rebuild the default status".
    summary: String,
    /// Whether the store changed so the UI should reload its snapshot.
    pulled: bool,
}

pub struct GCalendarApp {
    clock: SystemClock,
    /// Offline-first store; `None` when even the file could not be opened.
    db: Option<gcalendar_db::Db>,
    locale: String,
    dark: bool,
    view: ViewMode,
    anchor: NaiveDate,
    sidebar_open: bool,
    tasks_open: bool,

    accounts: Vec<Account>,
    selected_account: Option<String>,
    calendars: Vec<Calendar>,
    events: Vec<Event>,
    task_lists: Vec<TaskList>,
    tasks: Vec<Task>,
    conflicts: Vec<ConflictRecord>,

    selected: Option<String>,
    palette_open: bool,
    palette_query: String,
    quickadd_open: bool,
    quickadd_mode: QuickAddMode,
    quickadd_text: String,
    quickadd_account: Option<String>,
    editor_open: bool,
    status_line: String,

    /// 15 or 30 — the drag/resize snap grid (FR-4).
    snap_minutes: i64,
    /// Agenda scope in days (21-day scope).
    agenda_days: i64,
    animation: MotionMode,

    /// §5.4 settings: display zone, default Quick Add target, taskbar flag,
    /// sync policy. Day columns and all-day rows follow `display_tz`.
    display_tz: Option<String>,
    default_account_id: Option<String>,
    taskbar_enabled: bool,
    sync_policy: String,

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
    /// When the reminder scheduler last ran.
    last_reminder_tick: std::time::Instant,

    /// OAuth loopback flow (§5.5): the browser redirect is received on a
    /// background thread and posted here; `None` = idle.
    login_rx: Option<std::sync::mpsc::Receiver<String>>,
    login_in_flight: bool,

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
        let dark = cc.egui_ctx.system_theme() == Some(egui::Theme::Dark);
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
        let sync_policy = db
            .as_ref()
            .and_then(|d| d.setting("sync_policy").ok().flatten())
            .unwrap_or_else(|| "incremental".into());
        let initial_anchor = gcalendar_core::policy::local_date(display_tz.as_deref(), &now);
        let mut app = GCalendarApp {
            clock: SystemClock,
            db,
            locale,
            dark,
            view: view_override.unwrap_or(ViewMode::Week),
            anchor: initial_anchor,
            sidebar_open: true,
            tasks_open: true,
            accounts: accounts.clone(),
            selected_account: None,
            calendars,
            events,
            task_lists,
            tasks,
            conflicts,
            selected: None,
            palette_open: false,
            palette_query: String::new(),
            quickadd_open: false,
            quickadd_mode: QuickAddMode::TimeRange,
            quickadd_text: String::new(),
            quickadd_account: default_account_id.clone(),
            editor_open: false,
            status_line: String::new(),
            snap_minutes: 15,
            agenda_days: 21,
            animation: MotionMode::Full,
            display_tz,
            default_account_id,
            taskbar_enabled,
            sync_policy,
            frame: 0,
            screenshot,
            data_dir,
            storage_prompt,
            storage_pending: DataLocation::UserAppData,
            snooze_counts: std::collections::HashMap::new(),
            notifications: Vec::new(),
            last_reminder_tick: std::time::Instant::now(),
            login_rx: None,
            login_in_flight: false,
            sync_rx: None,
            sync_in_flight: false,
            has_tokens: false,
            last_poll: std::time::Instant::now(),
            last_sync_start: None,
        };
        ui::install(&cc.egui_ctx, app.dark);
        if let Some(d) = app.db.as_ref() {
            // Crash recovery: ops left `in_flight` by a previous run are handed
            // back to the queue so they are retried instead of stranded.
            let _ = d.recover_in_flight();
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

    fn shift(&mut self, dir: i64) {
        let n = dir.unsigned_abs();
        let fwd = dir >= 0;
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
                        };
                    }
                };
                let rt = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                    Ok(r) => r,
                    Err(e) => {
                        return SyncOutcome {
                            summary: tr("sync.runtime_error", &[&e.to_string()]),
                            pulled: false,
                        };
                    }
                };
                let client = gcalendar_google::client::HttpGoogle::new();
                let accounts = db.list_accounts().unwrap_or_default();
                let mut done = 0usize;
                let mut oks: Vec<String> = vec![];
                let mut errs: Vec<String> = vec![];
                for a in &accounts {
                    let Some(mut tokens) = load_tokens(&a.id) else { continue };
                    let engine = gcalendar_sync::SyncEngine::new(&db, &client);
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
                            oks.push(tr("sync.done", &[&a.account_email, &when]));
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
                SyncOutcome { summary, pulled: done > 0 || !errs.is_empty() }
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
        if outcome.pulled {
            self.reload_from_db();
        }
        if outcome.summary.is_empty() {
            self.status_line = self.build_status_line();
        } else {
            self.status_line = outcome.summary;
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

    /// OAuth sign-in (spec §5.5): PKCE + S256, loopback redirect. The browser
    /// wait happens on a background thread so the window never blocks; the
    /// result is posted through `login_rx` and applied in `update`.
    pub fn start_login(&mut self) {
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
        if cid == "GCAL_CLIENT_ID" {
            self.status_line = tf("login.needs_creds", &[]);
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
                Some((code, st)) if st == state => {
                    match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                        Ok(rt) => {
                            let http = reqwest::Client::builder()
                                .use_rustls_tls()
                                .build()
                                .unwrap_or_default();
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
                                        save_tokens(&id, &tokens);
                                        tf("login.ok", &[&email])
                                    }
                                    None => tf("login.store_busy", &[&email]),
                                }
                            }
                        }
                        Err(e) => tf("sync.runtime_error", &[&e.to_string()]),
                    }
                }
                Some((_, st)) => tf("login.csrf", &[&state, &st]),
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
                }
                self.status_line = msg;
            }
            _ => {}
        }
    }

    /// Re-read the snapshot from the store (after an account action).
    pub fn reload_from_db(&mut self) {
        let (accounts, calendars, events, task_lists, tasks, conflicts) = match self.db.as_ref() {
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
        if accounts_changed && self.screenshot.is_none() {
            self.refresh_has_tokens();
        }
        self.status_line = self.build_status_line();
    }

    /// Human-readable current data folder (sidebar / status line).
    pub fn data_dir_label(&self) -> String {
        self.data_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "—".to_string())
    }

    /// Opens the "where should data live?" chooser (first run, or on demand).
    pub fn open_storage_prompt(&mut self) {
        self.storage_prompt = true;
    }

    /// Applies the highlighted location: checks the folder is writable, copies
    /// an existing store over when moving, remembers the choice in the
    /// bootstrap pointer and reloads the snapshot from the new store.
    pub fn confirm_storage_choice(&mut self) {
        let loc = self.storage_pending;
        let Some(dir) = loc.dir() else {
            let warn = gcalendar_i18n::tr(&self.locale, "storage.warning").unwrap_or_default();
            self.status_line =
                gcalendar_i18n::fmt_msg(&warn, &[&format!("{}: {}", loc.key(), loc.key())]);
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
        self.selected = None;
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
        if let Ok(Some(v)) = db.setting("sync_policy") {
            if !v.is_empty() {
                self.sync_policy = v;
            }
        }
        self.anchor = gcalendar_core::policy::local_date(self.display_tz.as_deref(), &self.clock.now());
    }

    /// Persists a locally added event and queues its `insert` op, so Quick Add
    /// works offline and is flushed on the next sync (spec §5.6 outbox).
    pub fn persist_event(&mut self, e: &Event) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_event(e).is_err() {
            return;
        }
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
        let payload = serde_json::json!({
            "calendarId": e.calendar_id,
            "summary": e.summary,
            "start": start,
            "end": end,
            "status": "confirmed",
        });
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

    /// Persists an edited event and queues its `update` op, so detail-panel
    /// edits survive a restart and reach Google on the next sync (FR-4/§5.6).
    pub fn persist_event_update(&mut self, e: &Event) {
        let Some(db) = self.db.as_ref() else { return };
        if db.upsert_event(e).is_err() {
            return;
        }
        let payload = serde_json::json!({
            "calendarId": e.calendar_id,
            "summary": e.summary,
            "start": Self::google_time(e, true),
            "end": Self::google_time(e, false),
            "status": "confirmed",
            "colorId": e.color_id.map(|c| c.to_string()),
        });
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

    /// Persists calendar visibility (a local preference; no Google op).
    pub fn persist_calendar_selection(&mut self) {
        let Some(db) = self.db.as_ref() else { return };
        for c in self.calendars.iter() {
            let _ = db.upsert_calendar(c);
        }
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
        self.status_line = self.build_status_line();
    }

    /// Reminder scheduler tick (FR-8/FR-9): expand occurrences inside the
    /// horizon, build the schedule, skip keys already fired or snoozed, and
    /// surface the due ones. Called from `update` at most every
    /// `REMINDER_TICK_SECS`; the dedupe table makes repeats impossible even
    /// across restarts.
    fn tick_reminders(&mut self) {
        if self.screenshot.is_some() {
            return; // captures stay deterministic
        }
        if self.last_reminder_tick.elapsed().as_secs() < REMINDER_TICK_SECS {
            return;
        }
        self.last_reminder_tick = std::time::Instant::now();
        let now = self.clock.now();
        // Slightly-overdue occurrences fire once (the dedupe key guards it).
        let from = now - chrono::Duration::minutes(2);
        let to = now + chrono::Duration::minutes(REMINDER_HORIZON_MIN);
        let accounts: Vec<String> = self.accounts.iter().map(|a| a.id.clone()).collect();
        let mut due: Vec<ReminderNotification> = Vec::new();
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
            let _ = &accounts;
            let starts = gcalendar_core::recurrence::expand_occurrences(&ev, from, to);
            if starts.is_empty() {
                continue;
            }
            let plan = gcalendar_native::schedule_for_window(&ev, &starts, from, to);
            for s in plan {
                if s.fire_at > now {
                    continue;
                }
                if let Some(db) = self.db.as_ref() {
                    if db.is_reminder_fired(&s.dedupe_key).unwrap_or(false) {
                        continue;
                    }
                    if let Ok(Some(until)) = db.snooze_until(&s.dedupe_key) {
                        if until > now {
                            continue; // snoozed: fires again when it elapses
                        }
                        let _ = db.clear_snooze(&s.dedupe_key);
                    }
                }
                if self.notifications.iter().any(|n| n.dedupe_key == s.dedupe_key) {
                    continue;
                }
                due.push(ReminderNotification {
                    event_id: ev.id.clone(),
                    dedupe_key: s.dedupe_key.clone(),
                    title: ev.summary.clone(),
                    when: ev.start,
                    all_day: ev.all_day,
                    join_url: ev.conferences.first().map(|c| c.entry_point.clone()),
                    join_label: ev.conferences.first().map(|c| c.name.clone()),
                    popup: s.method_popup,
                });
            }
        }
        if due.is_empty() {
            return;
        }
        // mark fired first: a crash before drawing must not re-fire
        if let Some(db) = self.db.as_ref() {
            for n in &due {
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
            let _ = db.set_snooze(
                &n.dedupe_key,
                self.clock.now() + chrono::Duration::minutes(minutes),
            );
        }
        self.notifications.remove(index.min(self.notifications.len().saturating_sub(1)));
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let k = |key: egui::Key| ctx.input(|i| i.key_pressed(key));
        let plain = |key: egui::Key| {
            ctx.input(|i| {
                i.key_pressed(key) && !i.modifiers.ctrl && !i.modifiers.alt
            })
        };
        // Escape always dismisses transient surfaces, even while typing.
        if k(egui::Key::Escape) {
            self.palette_open = false;
            self.quickadd_open = false;
            self.editor_open = false;
            self.selected = None;
            return;
        }
        // Single-letter shortcuts must never fire while a text field has focus.
        if ctx.wants_keyboard_input() {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::K) && i.modifiers.ctrl) {
            self.palette_open = !self.palette_open;
        } else if ctx.input(|i| {
            i.key_pressed(egui::Key::N) && i.modifiers.ctrl && i.modifiers.alt
        }) {
            self.quickadd_open = !self.quickadd_open;
        } else if plain(egui::Key::T) {
            self.anchor = gcalendar_core::policy::local_date(
                self.display_tz.as_deref(),
                &self.clock.now(),
            );
        } else if plain(egui::Key::D) {
            self.view = ViewMode::Day;
        } else if plain(egui::Key::W) {
            self.view = ViewMode::Week;
        } else if plain(egui::Key::M) {
            self.view = ViewMode::Month;
        } else if plain(egui::Key::A) {
            self.view = ViewMode::Agenda;
        } else if plain(egui::Key::S) {
            self.sidebar_open = !self.sidebar_open;
        } else if plain(egui::Key::R) {
            // `R` is documented as "Sync now" (gcalendar_native::default_shortcuts).
            self.start_sync();
        } else if plain(egui::Key::C) {
            self.quickadd_open = true;
        } else if k(egui::Key::F5) {
            self.start_sync();
        }
    }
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
            let id = format!("acc-{}", now.timestamp_nanos_opt().unwrap_or_default());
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

fn save_tokens(account_id: &str, t: &gcalendar_google::auth::OAuthTokens) {
    if let Some(e) = token_entry(account_id)
        && let Ok(raw) = serde_json::to_string(t)
    {
        let _ = e.set_password(&raw);
    }
}

/// Drops the stored credentials for an account (account removal, FR-18).
fn delete_tokens(account_id: &str) {
    if let Some(e) = token_entry(account_id) {
        let _ = e.delete_credential();
    }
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

fn client_creds() -> (String, String) {
    (
        std::env::var("GOOGLE_CLIENT_ID").unwrap_or_else(|_| "GCAL_CLIENT_ID".into()),
        std::env::var("GOOGLE_CLIENT_SECRET").unwrap_or_else(|_| "GCAL_CLIENT_SECRET".into()),
    )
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

fn save_png(ctx: &egui::Context, app: &mut GCalendarApp, path: &str) {
    let size = ctx.screen_rect().size();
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
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.frame += 1;
        self.poll_login();
        self.poll_sync();
        self.tick_reminders();
        self.handle_shortcuts(ctx);
        self.maybe_auto_sync(ctx);
        ui::draw(ctx, self);

        if let Some(path) = self.screenshot.clone() {
            if self.frame >= SCREENSHOT_FRAMES {
                save_png(ctx, self, &path);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                ctx.request_repaint();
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
