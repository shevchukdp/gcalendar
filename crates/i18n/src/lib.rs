//! N-locale engine (spec §5.7): BCP-47 registry, one message ID per string,
//! fallback chain requested → supported → en → key, ICU-style plural/select,
//! locale-aware formatting, pseudo-locale. UI, tray, taskbar and toasts share
//! these catalogs (single source of IDs).

use std::collections::HashMap;

use chrono::{Datelike, DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Launch locales + extensibility (additive).
pub const LAUNCH_LOCALES: &[&str] = &["en", "ru", "uk"];
/// Registry may grow without touching lookups.
pub const SUPPORTED_LOCALES: &[&str] = &["en", "ru", "uk", "de"];

pub fn is_supported(tag: &str) -> bool {
    SUPPORTED_LOCALES.contains(&tag)
}

/// requested → supported prefix match → "en"
pub fn resolve_locale(requested: Option<&str>) -> String {
    if let Some(r) = requested {
        let r = r.split('-').next().unwrap_or(r);
        if SUPPORTED_LOCALES.contains(&r) {
            return r.to_string();
        }
    }
    "en".to_string()
}

/// 24h for ru/uk/de, 12h default for en (per locale convention).
pub fn prefers_24h(tag: &str) -> bool {
    matches!(tag, "ru" | "uk" | "de")
}

/// First day of week: Monday (ISO) for every launch locale.
pub fn first_weekday(_tag: &str) -> u32 {
    1
}

/// Plural categories per CLDR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PluralCategory {
    One,
    Few,
    Many,
    Other,
}

/// ICU plural rules for the launch locales (ru/uk: 1/2-4/5 forms).
pub fn plural(tag: &str, n: i64) -> PluralCategory {
    let n = n.unsigned_abs();
    match tag {
        "ru" | "uk" => {
            let n10 = n % 10;
            let n100 = n % 100;
            if n10 == 1 && n100 != 11 {
                PluralCategory::One
            } else if (2..=4).contains(&n10) && !(12..=14).contains(&n100) {
                PluralCategory::Few
            } else if n10 == 0 || (5..=9).contains(&n10) || (11..=14).contains(&n100) {
                PluralCategory::Many
            } else {
                PluralCategory::Other
            }
        }
        _ => {
            // en/de: one vs other
            if n == 1 {
                PluralCategory::One
            } else {
                PluralCategory::Other
            }
        }
    }
}

// ---------- message catalogs (single ID source) ----------

macro_rules! cat {
    ($($k:expr => $v:expr),* $(,)?) => {{
        let mut m: HashMap<&'static str, &'static str> = HashMap::new();
        $(m.insert($k, $v);)*
        m
    }};
}

fn en() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Month",
        "view.week" => "Week",
        "view.day" => "Day",
        "view.agenda" => "Agenda",
        "today" => "Today",
        "all_accounts" => "All accounts",
        "accounts" => "Accounts",
        "add_account" => "Add account",
        "remove_account" => "Remove account",
        "default_account" => "Default account",
        "sync_now" => "Sync now",
        "sync.pending" => "{} pending change(s)",
        "sync.offline" => "Offline — changes saved locally",
        "sync.error" => "Sync error",
        "sync.reauth" => "Account needs re-authorization",
        "quickadd" => "Quick Add",
        "quickadd.time" => "Event",
        "quickadd.all_day" => "All day",
        "search.jump_to" => "Jump to {0}",
        "palette.actions" => "Actions",
        "palette.action.new_event" => "New event",
        "palette.action.quick_add" => "Quick add",
        "palette.action.cycle_theme" => "Theme",
        "palette.action.toggle_density" => "Density",
        "palette.action.cycle_animation" => "Animation",
        "palette.action.cycle_language" => "Language",
        "palette.action.sync" => "Sync now",
        "palette.density.compact" => "Compact",
        "palette.density.comfortable" => "Comfortable",
        "quickadd.task" => "Task",
        // Quick-Add standalone window (task D16): 2-step create card
        "quickadd.title" => "Quick-Add",
        "quickadd.placeholder" => "Type event or task title, then press Enter...",
        "quickadd.hint_enter" => "Enter to save",
        "quickadd.hint_esc" => "Esc to close",
        "quickadd.hint_back" => "Esc to go back",
        "quickadd.submit" => "Create Event",
        "quickadd.submit_task" => "Create Task",
        "quickadd.step_next" => "Next",
        "quickadd.target_calendar" => "Target calendar",
        "quickadd.target_task_list" => "Task list",
        "quickadd.task_due_optional" => "Due date (optional)",
        "quickadd.task_notes" => "Task notes (optional)",
        "quickadd.clear_date" => "Clear date",
        "quickadd.location_placeholder" => "Location (optional)",
        "quickadd.availability" => "Availability",
        "quickadd.calendar" => "Calendar",
        "quickadd.calendar_settings" => "Calendar settings",
        "quickadd.color" => "Color",
        "quickadd.default_title" => "New event",
        "quickadd.default_task_title" => "New task",
        "quickadd.description" => "Description",
        "quickadd.guests" => "Guests",
        "quickadd.guests.add" => "Add guests",
        "quickadd.guests.count" => "{} guests",
        "quickadd.guests.pending_until_online" => "Pending until online",
        "quickadd.location" => "Location",
        "quickadd.meet" => "Video call",
        "quickadd.meet.offline" => "Offline",
        "quickadd.meet.video_call" => "Video call",
        "quickadd.more_options" => "More options",
        "quickadd.reminders" => "Reminders",
        "quickadd.reminders.custom" => "Custom reminders",
        "quickadd.reminders.use_default" => "Use calendar default",
        "quickadd.save" => "Save",
        "quickadd.schedule" => "Schedule",
        "quickadd.schedule.recurrence" => "Repeat",
        "quickadd.schedule.recurrence_hint" => "e.g. every 2 weeks, every Monday at 9",
        "quickadd.schedule.summary" => "Schedule",
        "quickadd.schedule.timezone" => "Time zone",
        // 0.5.1 event templates (Quick Add schedule row)
        "templates.title" => "Templates",
        "templates.save" => "Save as template",
        "templates.apply" => "Apply",
        "templates.empty" => "No templates yet",
        "templates.name_prompt" => "Template name",
        "templates.delete" => "Delete",
        // 0.13.0 safe deletes (template + recurring-series confirm) + save event as template
        "templates.delete_title" => "Delete template",
        "templates.delete_confirm" => "Delete template “{}”? This can’t be undone.",
        "templates.saved" => "Saved as template",
        "templates.save_event" => "Save event as template",
        "events.delete_series_title" => "Delete recurring series",
        "events.delete_series_confirm" => "Delete “{}”? The whole recurring series will be removed, not just this occurrence.",
        "events.delete_series_action" => "Delete series",
        // 0.15.0 undo toasts for the safe deletes (fixed wording — the toast
        // appends its own Undo button, mirroring `detail.event_deleted`)
        "templates.deleted_undo" => "Template deleted",
        "events.series_deleted_undo" => "Recurring series deleted",
        "quickadd.title_placeholder" => "Add a title",
        "quickadd.visibility" => "Visibility",
        "search" => "Search",
        "search.hint" => "Enter search terms",
        "search.empty" => "No events found",
        "search.no_results" => "No events matched your search",
        "events" => "Events",
        "tasks" => "Tasks",
        "up_next" => "Up next",
        "no_events" => "No events",
        "pill.up_next" => "Up next",
        "pill.ends_in" => "ends in {} min",
        "pill.no_events" => "No events",
        "popover.agenda" => "Agenda",
        "popover.type_to_add" => "Type to quick-add",
        "popover.open_app" => "Open app",
        "popover.quit" => "Quit",
        "popover.title" => "Up Next",
        "popover.next_event" => "Next Event",
        "popover.upcoming_list" => "Upcoming Schedule",
        "popover.scope_upcoming" => "Upcoming",
        "popover.scope_all" => "All",
        "popover.overlap_badge" => "{} active",
        "popover.today_jump" => "Today",
        "popover.tomorrow" => "Tomorrow",
        "popover.yesterday" => "Yesterday",
        "popover.go_to_event" => "Go to Event",
        "popover.go_to_place" => "Go to {}",
        "popover.join_platform" => "Join {}",
        "popover.all_empty" => "No events in selected calendars.",
        "popover.quick_add_placeholder" => "Type event or task title, then press Enter...",
        "popover.next_step" => "Next",
        "popover.snooze_btn" => "Snooze {}m",
        "popover.focused_badge" => "From Notification",
        "popover.no_upcoming" => "No upcoming events today or tomorrow.",
        "popover.starts_in" => "Starts in {}",
        "popover.ends_in" => "Ends in {}",
        "popover.untitled" => "(Untitled)",
        "popover.back" => "Back",
        "popover.save" => "Save",
        "popover.close" => "Close",
        "popover.clear_date" => "Clear date",
        "popover.target_calendar" => "Target calendar",
        "popover.task_list" => "Task list",
        "popover.task_due" => "Due date (optional)",
        "popover.task_notes" => "Task notes (optional)",
        "popover.location_placeholder" => "Location (optional)",
        "popover.save_failed" => "Could not save",
        "join" => "Join",
        "preview.remind" => "Remind",
        "snooze" => "Snooze",
        "location" => "Location",
        "open_map" => "Open in Google Maps",
        "conflict.title" => "Conflict detected",
        "conflict.restore" => "Restore local",
        "conflict.keep_remote" => "Keep remote",
        "conflict.dismiss" => "Dismiss",
        "conflict.restore_local" => "Restore local",
        "conflict.resolve_all" => "Resolve all (keep remote)",
        "conflict.empty" => "No open conflicts",
        "conflict.expires" => "expired",
        "settings" => "Settings",
        "quit" => "Quit",
        "minutes_short" => "min",
        "hours_short" => "h",
        "days_short" => "d",
        "weeks_short" => "wk",
        "panel.calendars" => "Calendar",
        "panel.shortcuts" => "Shortcuts",
        "panel.sync" => "Sync",
        "panel.operate" => "Operate",
        "panel.theme" => "Theme",
        "panel.sidebar" => "Sidebar",
        "nav.prev" => "Previous",
        "nav.next" => "Next",
        "rrule.scope" => "this / this & following / all",
        "reminder.email" => "email",
        "reminder.popup" => "popup",
        "editor.summary" => "summary",
        "quickadd.enter" => "Enter",
        "login.needs_creds" => "sign-in needs GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET in the environment",
        "login.waiting" => "waiting for Google sign-in…",
        "login.timeout" => "sign-in timed out or was cancelled",
        "login.csrf" => "state mismatch (expected {}, got {}) — possible CSRF, sign in again",
        "login.exchange_failed" => "token exchange failed: {}",
        "login.access_denied" => "Google rejected the sign-in (access_denied). 1) Testing consent screen: add the signed-in account as a Test user — Google Cloud Console → APIs & Services → OAuth consent screen → Authorized users. 2) Corporate/Workspace accounts: your organization admin may block unverified apps — allow the app there, or set the consent screen to Internal (Workspace) / complete Google verification (External). 3) Retry sign-in.",
        "login.oauth_error" => "Google rejected the sign-in request ({}). Check the OAuth client's redirect URIs (desktop app, http://localhost) in the Google Cloud Console, then sign in again.",
        "login.userinfo_failed" => "could not resolve the signed-in profile: {}",
        "login.store_busy" => "sign-in ok but the store is busy: {}",
        "login.keyring_failed" => "Signed in {}, but the tokens could not be saved to the OS keyring — sign in again to fix",
        "login.ok" => "signed in {}",
        "login.no_db" => "no database",
        "login.no_port" => "no free loopback port",
        // shortcuts panel (gcalendar_native::default_shortcuts ids)
        "shortcut.quick_add" => "Quick Add",
        "shortcut.search" => "Search",
        "shortcut.search_hint" => "Search (Ctrl+K)",
        "shortcut.create" => "Create event",
        "shortcut.view_day" => "Day view",
        "shortcut.view_week" => "Week view",
        "shortcut.view_month" => "Month view",
        "shortcut.view_agenda" => "Agenda view",
        "shortcut.today" => "Today",
        "shortcut.toggle_sidebar" => "Toggle sidebar",
        "shortcut.sync_now" => "Sync now",
        "shortcut.dismiss" => "Dismiss",
        "shortcut.popover_hotkey" => "Popover hotkey (global)",
        "shortcut.saved" => "Hotkey saved",
        // period / status strip
        "period.agenda" => "{} +{}d",
        "status.line" => "{} | poll {}s | throttle {}s | backoff {} | outbox {} | conflicts {} ({}d) | snap {}′ | agenda {}d | tz {} | taskbar {} | policy {} | colors {}",
        "status.taskbar.on" => "on",
        "status.taskbar.off" => "off",
        "status.snoozed" => "{} (+{} min)",
        "policy.incremental" => "incremental",
        "policy.manual" => "manual",
        // sync thread status
        "sync.syncing" => "Syncing…",
        "sync.done" => "synced {} ({})",
        "sync.failed" => "{} failed",
        "sync.partial" => "synced {} with warnings: {}",
        "sync.issues" => "Sync issues",
        "sync.db_error" => "sync store error: {}",
        "sync.runtime_error" => "sync runtime error: {}",
        "sync.revoked" => "Access revoked",
        // detail panel
        "detail.snap_motion" => "Snap {} min · motion {}",
        "motion.full" => "full",
        "motion.minimal" => "minimal",
        "motion.reduced" => "reduced",
        "motion.off" => "off",
        "conflict.reason.both" => "both sides changed since the last pull",
        // validation (en values must match core::models::Event::validate)
        "validation.summary" => "summary is required",
        "validation.end_before_start" => "end must not be before start",
        "validation.reminders_max" => "at most 5 reminders per event",
        "validation.reminder_amount" => "reminder amount must be 0..=40320 minutes",
        "validation.color" => "color_id must be within the 11-color Google palette",
        // command errors surfaced by the Tauri shell
        "err.no_port" => "no free loopback port",
        "err.userinfo_failed" => "could not resolve the signed-in profile",
        "err.id_required" => "id required",
        "err.no_conflict" => "no such conflict",
        "err.no_account" => "no such account",
        "err.not_directory" => "not a directory: {}",
        "err.event_not_found" => "event not found",
        "err.network" => "network error: {}",
        // palette rows
        "palette.tasks" => "open tasks",
        // 0.4.0 advanced search: filter chips + saved searches
        "search.filter.range7d" => "7d",
        "search.filter.range30d" => "30d",
        "search.filter.all" => "All",
        "search.filter.calendar" => "Calendar",
        "search.filter.calendar_all" => "All calendars",
        "search.filter.color" => "Color",
        "search.filter.color_all" => "All colors",
        "search.saved.title" => "Saved",
        "search.saved.save" => "Save",
        "search.saved.list" => "Saved searches",
        "search.saved.delete" => "Delete saved search",
        "search.saved.empty" => "No saved searches",
        "search.saved.need_query" => "Type a query to save",
        // drag-to-create on the week/day time grid
        "create.drag_hint" => "Drag on the grid to create an event",
        "create.created" => "Event created",
        // drag-to-reschedule + edge-resize on the week/day time grid (B11)
        "grid.moved" => "Event moved",
        "grid.resized" => "Event duration changed",
        "grid.cannot_move_recurring" => "Recurring events cannot be moved on the grid",
        "grid.moved_calendar" => "Event moved to calendar “{}”",
        // demo → Google migration (B12)
        "migration.open" => "Review demo data",
        "migration.title" => "Move your demo data to Google?",
        "migration.description" => "Choose whether to keep the demo data and queue it for Google sync, or permanently remove it.",
        "migration.counts" => "{} demo events · {} demo tasks",
        "migration.promote" => "Promote to Google",
        "migration.discard" => "Discard demo data",
        "migration.confirm_promote" => "Queue {} events and {} tasks for Google sync? Their calendars will become local calendars.",
        "migration.confirm_discard" => "Permanently delete {} demo events and {} demo tasks, including their task lists and calendars? This cannot be undone.",
        "migration.confirm" => "Confirm",
        "migration.cancel" => "Back",
        "migration.later" => "Not now",
        "migration.busy" => "Migrating demo data…",
        "migration.promoted" => "Promoted {} demo rows for Google sync.",
        "migration.discarded" => "Discarded {} demo rows.",
        "migration.noop" => "No demo rows needed migration.",
        "migration.failed" => "Demo migration failed: {}",
        "migration.close" => "Close",
        // first-run data-location chooser (src/storage.rs)
        "storage.title" => "Where should gcalendar keep your data?",
        "storage.option.global" => "App data (all users)",
        "storage.option.user" => "User app data",
        "storage.option.portable" => "Next to the app",
        "storage.desc.global" => "Shared by every Windows user: {}",
        "storage.desc.user" => "Only for your Windows account: {}",
        "storage.desc.portable" => "A subfolder beside gcalendar.exe — good for a USB stick: {}",
        "storage.confirm" => "Use this location",
        "storage.cancel" => "Cancel",
        "storage.current" => "Data folder: {}",
        "storage.change" => "Change…",
        "storage.moved" => "Data moved to {}",
        "storage.move_failed" => "Could not move the data folder: {}",
        "storage.note" => "Calendar data stays in that folder; sign-in tokens always stay in the OS keyring.",
        "storage.warning" => "The chosen folder is not writable: {}",
        // attendee response statuses (Google sends these verbatim)
        "response.accepted" => "accepted",
        "response.declined" => "declined",
        "response.tentative" => "tentative",
        "response.needs_action" => "no reply yet",
        // task due badges + snooze (agenda / Tasks sidebar)
        "task.due_today" => "Due today",
        "task.overdue" => "Overdue {} d",
        "task.snooze" => "Snooze",
        "task.snoozed" => "Snoozed to {}",
        // Google palette colour names (11) — accessible names for the swatches
        "color.1" => "Tomato",
        "color.2" => "Flamingo",
        "color.3" => "Tangerine",
        "color.4" => "Banana",
        "color.5" => "Sage",
        "color.6" => "Basil",
        "color.7" => "Peacock",
        "color.8" => "Blueberry",
        "color.9" => "Lavender",
        "color.10" => "Grape",
        "color.11" => "Graphite",
        // OAuth client-credentials wizard (task B7)
        "oauth.title" => "Google API credentials",
        "oauth.client_id" => "Client ID",
        "oauth.client_secret" => "Client secret",
        "oauth.save" => "Save",
        "oauth.saved" => "Client credentials stored in the OS keyring",
        "oauth.from_env" => "Using the GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET environment variables — nothing is stored in the keyring yet.",
        "oauth.preview" => "Stored credentials",
        "oauth.test" => "Test",
        "oauth.test_ok" => "Google accepted this client (the dummy code was rejected, as expected)",
        "oauth.test_failed" => "Google rejected these credentials: {}",
        "oauth.missing" => "No client credentials stored yet. Enter the OAuth client ID and secret from the Google Cloud Console (APIs & Services → Credentials); they stay in the OS keyring, never in the database.",
        "oauth.save_failed" => "Could not store the credentials in the OS keyring: {}",
        // OAuth wizard 3-step layout (task D28)
        "oauth.step1_title" => "Create Project & Enable APIs",
        "oauth.step2_title" => "Create OAuth Client (Desktop App)",
        "oauth.step3_title" => "Enter Client ID & Secret",
        "oauth.open_console" => "Open Google Cloud Console",
        "oauth.saved_credentials_notice" => "Client credentials are already stored in the OS keyring — you can connect directly or replace them.",
        "oauth.start_connect" => "Connect",
        "oauth.connecting" => "Waiting for Google approval in the browser…",
        "oauth.connected" => "Connected!",
        // iCal (.ics) export/import
        "ics.export" => "Export .ics",
        "ics.title" => "Import .ics",
        "ics.path_hint" => "Path to an .ics file",
        "ics.cancel" => "Cancel",
        "ics.path_required" => "Enter a path to an .ics file",
        "ics.parse_error" => "Not a valid .ics file: {}",
        "ics.no_events" => "no events in the file",
        "ics.imported" => "{} imported",
        "ics.skipped" => "{} skipped",
        "ics.failed" => "{} failed",
        "ics.export_range" => "Export current range (.ics)",
        "ics.import" => "Import .ics…",
        "ics.import_ok" => "Imported {} events",
        "ics.import_failed" => "Import failed: {}",
        "ics.warnings" => "{} lines skipped",
        // NL quick-add parser receipt (crates/core/src/nlp.rs)
        "nlp.receipt.when" => "{} – {}",
        "nlp.receipt.all_day" => "all day",
        "nlp.receipt.repeats" => "repeats {}",
        "nlp.receipt.calendar" => "calendar: {}",
        "nlp.receipt.location" => "location: {}",
        "nlp.recur.daily" => "daily",
        "nlp.recur.weekly" => "weekly",
        "nlp.recur.weekly_on" => "weekly on {}",
        "nlp.recur.count" => "× {}",
        "nlp.low_hint" => "no date or time found — the whole text becomes the title",
        "nlp.warn.range_swapped" => "end before start — swapped",
        "nlp.warn.multi_tag" => "only the first #tag is used",
        "nlp.warn.tz_fallback" => "unknown time zone — using UTC",
        // Recurrence builder + human description (task B6; fragments come
        // from gcalendar_core::recurrence::parse_rrule, the shell composes)
        "rec.label" => "Recurrence",
        "rec.freq.daily" => "daily",
        "rec.freq.weekly" => "weekly",
        "rec.freq.monthly" => "monthly",
        "rec.every_n_days" => "every {} days",
        "rec.every_n_weeks" => "every {} weeks",
        "rec.every_n_months" => "every {} months",
        "rec.byday.on" => " on {}",
        "rec.and" => "and",
        "rec.monthly_on_day" => "monthly on day {}",
        "rec.count_times" => " × {}",
        "rec.until_date" => " until {}",
        "rec.exceptions" => "{} exceptions",
        "rec.added_dates" => "{} added dates",
        "rec.unsupported" => "unsupported tokens: {}",
        "rec.preset.daily" => "every day",
        "rec.preset.weekly" => "every week",
        "rec.preset.every_2_weeks" => "every 2 weeks",
        "rec.preset.monthly" => "every month",
        "rec.preset.monthly_day_1" => "monthly on day 1",
        "rec.preset.weekdays" => "weekdays",
        "rec.custom" => "Custom",
        "rec.freq.day" => "day",
        "rec.freq.week" => "week",
        "rec.freq.month" => "month",
        "rec.interval" => "interval",
        "rec.day_of_month" => "day of month",
        "rec.end_after" => "end after",
        "rec.times" => "times",
        "rec.end_by" => "end by",
        "rec.date_hint" => "YYYY-MM-DD",
        "rec.show_raw" => "show raw",
        "rec.hide_raw" => "hide raw",
        "rec.raw_hint" => "raw RRULE string",
        "rec.clear" => "Clear",
        // RRULE builder D31 parity: preset dropdown (None / Monthly Nth /
        // Yearly), freq dropdown (+year), Ends (Never / On date / After N),
        // and the "monthly on the Nth <weekday>" description fragments.
        "rec.preset.none" => "None",
        "rec.preset.monthly_nth" => "monthly on the Nth weekday",
        "rec.preset.yearly" => "every year",
        "rec.freq.yearly" => "yearly",
        "rec.freq.year" => "year",
        "rec.every" => "Every",
        "rec.every_n_years" => "every {} years",
        "rec.monthly.by_nth" => "Nth weekday",
        "rec.monthly_on_nth" => "monthly on the {} {}",
        "rec.nth.1" => "1st",
        "rec.nth.2" => "2nd",
        "rec.nth.3" => "3rd",
        "rec.nth.4" => "4th",
        "rec.nth.last" => "last",
        "rec.ends" => "Ends",
        "rec.ends.never" => "Never",
        "rec.ends.on_date" => "On date",
        "rec.ends.after" => "After N occurrences",
        // 0.9.0: occurrence exceptions (detail panel actions)
        "rec.skip_this" => "Skip this occurrence",
        "rec.end_this_and_following" => "End recurring (this and following)",
        // 0.14.0: convert a one-off event into a recurring series
        "rec.make_recurring" => "Make it repeat…",
        "rec.make_recurring.title" => "Repeat this event",
        "rec.make_recurring.week_days" => "Week days",
        "rec.make_recurring.confirm" => "Make it repeat",
        "rec.make_recurring.cancel" => "Cancel",
        "rec.make_one_off" => "Make it one-off",
        "rec.make_one_off_title" => "Stop this series?",
        "rec.make_one_off_exdate_confirm" => "This series has skipped occurrences - clearing the repeat will drop them. Continue?",
        // Calendar reminders editor (C4)
        "reminder_editor.open" => "Reminders…",
        "reminder_editor.title" => "Calendar Default Reminders",
        "reminder_editor.timed" => "Timed reminders",
        "reminder_editor.all_day" => "All-day reminders",
        "reminder_editor.add" => "Add",
        "reminder_editor.remove" => "Remove",
        "reminder_editor.staged" => "Staged (pending sync)",
        "reminder_editor.saved" => "Saved",
        "reminder_editor.use_default" => "Use calendar default reminders",
        "reminder_editor.save" => "Save",
        "reminder_editor.cancel" => "Cancel",
        "reminder_editor.preview" => "Preview: ",
        "reminder_editor.minutes" => "Minutes before",
        "reminder_editor.method_popup" => "Popup",
        "reminder_editor.method_email" => "Email",
        // event detail conference actions (B5)
        "join.button" => "Join",
        "join.copy" => "Copy",
        "join.copied" => "Link copied",
        "join.more" => "…",
        // Toast action labels (task B4: gcalendar_native::toast::action_label).
        // The join keys are keyed by the stable machine tokens of
        // gcalendar_core::provider_for_action_hint ("meet", "teams", …,
        // "video" for Other) — the same tokens the toast protocol URLs use,
        // so the label set and the platform set cannot drift apart.
        "join.toast.meet" => "Join Meet",
        "join.toast.teams" => "Join Teams",
        "join.toast.zoom" => "Join Zoom",
        "join.toast.webex" => "Join Webex",
        "join.toast.slack" => "Join Slack",
        "join.toast.jitsi" => "Join Jitsi",
        "join.toast.whereby" => "Join Whereby",
        "join.toast.gotomeeting" => "Join GoTo",
        "join.toast.bluejeans" => "Join BlueJeans",
        "join.toast.discord" => "Join Discord",
        "join.toast.hangouts" => "Join Hangouts",
        "join.toast.loop" => "Join Loop",
        "join.toast.video" => "Join",
        "join.toast.snooze" => "Snooze",
        "join.toast.open" => "Open event",
        "join.toast.goto" => "Go to calendar",
        // sidebar Up-Next card + mini-month (N24/N25)
        "sidebar.upnext" => "Up next",
        "sidebar.join" => "Join",
        // topbar chrome (task D4)
        "topbar.edit_title" => "Click to edit title",
        "topbar.views" => "Switch view",
        "topbar.density" => "Toggle density",
        "topbar.tasks" => "Toggle tasks",
        "topbar.settings" => "Settings",
        "topbar.conflicts" => "Conflicts",
        // event-card badges (task D2)
        "card.live" => "Live",
        "card.soon" => "Soon",
        // Tray menu (D14)
        "tray.open" => "Open",
        "tray.quick_add" => "Quick-Add ({})",
        "tray.sync_now" => "Sync Now",
        "tray.quit" => "Quit",
        "tray.tooltip_countdown" => "Next: {} in {}",
        // common (task D17)
        "common.more_count" => "+{} more",
        // detail drawer upgrade (task D10): header actions, join CTA, read-only
        // hint, reminder inheritance notes, attendee RSVP chips, footer editor.
        "detail.view_full_details" => "View full details",
        "detail.copy_link" => "Copy link",
        "detail.copied" => "Copied",
        "detail.read_only_hint" => "Read-only calendar — you can't edit this event here.",
        "detail.using_calendar_default" => "Using calendar default",
        "detail.no_reminders" => "No reminders",
        "detail.rsvp_accepted" => "Accepted",
        "detail.rsvp_declined" => "Declined",
        "detail.rsvp_tentative" => "Tentative",
        "detail.rsvp_needs_action" => "Needs action",
        "detail.self_suffix" => "(you)",
        "detail.organizer" => "Organizer",
        "detail.edit" => "Edit",
        "detail.delete" => "Delete",
        "detail.close" => "Close",
        // 0.10.0 duplicate action (detail panel copy glyph + title suffix)
        "event.duplicate" => "Duplicate",
        "event.duplicate_suffix" => "(copy)",
        // calendar delete confirm dialog (task D34): plural-safe count line
        // picked by `gcalendar_i18n::plural` (one/few/many/other)
        "calendars.delete_title" => "Delete calendar",
        "calendars.delete_confirm" => "Delete “{}”? This can’t be undone.",
        "calendars.delete_events_count.one" => "{} event will be deleted",
        "calendars.delete_events_count.few" => "{} events will be deleted",
        "calendars.delete_events_count.many" => "{} events will be deleted",
        "calendars.delete_events_count.other" => "{} events will be deleted",
        "calendars.delete_pending" => "{} queued change(s) must sync before this calendar can be deleted.",
        "calendars.delete_primary_blocked" => "The primary calendar can’t be deleted.",
        "calendars.delete_action" => "Delete",
        "calendars.delete_cancel" => "Cancel",
        // D33 — calendar form modal (create/edit)
        "calendars.form_title" => "Calendar settings",
        "calendars.form_name" => "Name",
        "calendars.form_name_placeholder" => "Calendar name",
        "calendars.form_description" => "Description",
        "calendars.form_description_placeholder" => "What is this calendar for?",
        "calendars.form_color" => "Color",
        "calendars.form_timezone" => "Time zone",
        "calendars.form_save" => "Save",
        "calendars.form_cancel" => "Cancel",
        "calendars.form_created" => "Calendar created",
        "calendars.form_updated" => "Calendar updated",
        "calendars.form_name_required" => "Enter a calendar name",
        "calendars.form_local" => "Local",
        "calendars.form_google" => "Google",
        // Calendar ACL / sharing (roadmap 0.3) — the Share-calendar modal
        "calendar.share.menu" => "Share calendar…",
        "calendar.share.title" => "Share calendar",
        "calendar.share.local" => "Local calendars are not shareable.",
        "calendar.share.loading" => "Loading access list…",
        "calendar.share.people" => "People with access",
        "calendar.share.empty" => "No one else has access yet.",
        "calendar.share.you" => "(you)",
        "calendar.share.invite" => "Invite people",
        "calendar.share.email" => "Email address",
        "calendar.share.email_placeholder" => "name@example.com",
        "calendar.share.permission" => "Permission",
        "calendar.share.role.none" => "No access",
        "calendar.share.role.free_busy" => "See only free/busy",
        "calendar.share.role.reader" => "See all",
        "calendar.share.role.writer" => "Edit",
        "calendar.share.role.owner" => "Make owner",
        "calendar.share.add" => "Share",
        "calendar.share.revoke" => "Revoke",
        "calendar.share.invalid_email" => "Enter a valid email address",
        "calendar.share.granted" => "Sharing updated",
        "calendar.share.revoked" => "Access revoked",
        "calendar.share.auth" => "Your session expired — reconnect this account to manage sharing.",
        "calendar.share.no_token" => "This account is not signed in — sign in again to manage sharing.",
        "calendar.share.failed" => "Google could not update sharing: {}",
        "calendar.share.network" => "Network error — sharing not updated.",
        // sidebar rebuild (task D5): FAB + mini-month + Up Next + calendar rows.
        // The N24/N25 `sidebar.upnext` / `sidebar.join` keys above are reused
        // as the Up-Next heading and the Join button's action word.
        "sidebar.create" => "Create",
        "sidebar.starts_in" => "Starts in {}",
        "sidebar.ends_in" => "Ends in {}",
        "sidebar.no_upcoming" => "No upcoming events soon",
        "sidebar.my_calendars" => "My Calendars",
        "sidebar.add_calendar" => "Create sub-calendar",
        "sidebar.primary_badge" => "Primary",
        "sidebar.calendar_menu" => "Calendar options",
        // undo toast (task D24): event mutations + inverse-chip action.
        "detail.event_moved" => "Event moved",
        "detail.event_resized" => "Event resized",
        "detail.event_deleted" => "Event deleted",
        "common.undo" => "Undo",
        // N27 agenda scope / count / today-jump / empty card + N35 tasks empty
        "agenda.scope_21d" => "21 days",
        "agenda.scope_all" => "All (±5 years)",
        "agenda.count" => "{} events",
        "agenda.today_jump" => "Today",
        "agenda.empty_21d" => "No events in the next 21 days",
        "agenda.empty_all" => "No events in the next 5 years",
        "agenda.empty_hint" => "Add an event with Quick Add, or widen the scope.",
        "agenda.open_quick_add" => "Open Quick Add",
        "tasks.empty" => "No tasks",
        // D11 tasks right rail (264px): the ☑/✕ toggle, the footer "Add task"
        // button, and the collapsed Completed section (disclosure + heading).
        "tasks.rail_toggle" => "Toggle tasks rail",
        "tasks.rail_add" => "Add task",
        "tasks.rail_show_completed" => "Show completed",
        "tasks.rail_completed" => "Completed",
        "tasks.deleted_undo" => "Task deleted",
        "task.edit.hint" => "Edit",
        "task.edit.cancel" => "Cancel",
        "task.edit.save" => "Save",
        "task.edit.notes_ph" => "Notes",
        "task.edit.due_ph" => "Due: 2026-12-31 or 'tomorrow'",
        // D27 empty states: day/week grid centered message + popover
        // calendar dropdown empty line (the dd-empty fix). common.no_events
        // mirrors the top-level no_events for the namespaced grid message
        // (same pattern as pill.no_events next to no_events).
        "common.free_today" => "Free today",
        "common.no_events" => "No events",
        "popover.no_calendars" => "No calendars",
        // Settings drawer (task D8): the 460 px right drawer, live-apply, no
        // Save. One block, appended after the detail-drawer keys.
        "settings.section_google" => "Google Account",
        "settings.section_proxy" => "Network proxy",
        "settings.proxy_label" => "Proxy URL",
        "settings.proxy_hint" => "Route Google sync through an HTTP proxy (http:// or https://). Leave empty for a direct connection.",
        "settings.proxy_invalid" => "Invalid proxy URL. Use http:// or https:// (host:port).",
        "settings.connected_as" => "Connected as {}",
        "settings.last_synced" => "Last synced {}",
        "settings.reconnect" => "Reconnect",
        "settings.connect" => "Connect",
        "settings.disconnect" => "Disconnect",
        "settings.expired_session" => "Session expired",
        "settings.not_connected" => "Not connected",
        "settings.section_appearance" => "Appearance & Language",
        "settings.header_name" => "Header name",
        "settings.language" => "Language",
        "settings.theme" => "Theme",
        "settings.theme_system" => "System",
        "settings.theme_light" => "Light",
        "settings.theme_dark" => "Dark",
        "settings.theme.system" => "System",
        "settings.theme.light" => "Light",
        "settings.theme.dark" => "Dark",
        "settings.animation" => "Animation",
        "settings.animation_full" => "Full",
        "settings.animation_minimal" => "Minimal",
        "settings.animation_off" => "Off",
        "settings.animation.full" => "Full",
        "settings.animation.minimal" => "Minimal",
        "settings.animation.off" => "Off",
        "settings.presets" => "Color presets",
        "preset.Sunset" => "Sunset",
        "preset.Ocean" => "Ocean",
        "preset.Forest" => "Forest",
        "preset.Berry" => "Berry",
        "colors.custom" => "Custom color",
        "colors.add_custom" => "Add custom color",
        "settings.custom_colors" => "Custom colors",
        "settings.custom_colors_empty" => "No custom colors yet",
        "settings.section_calendar" => "Calendar",
        "settings.default_view" => "Default view",
        "settings.week_starts" => "Week starts on",
        "settings.week_start_monday" => "Monday",
        "settings.week_start_sunday" => "Sunday",
        "settings.week_start_saturday" => "Saturday",
        "settings.time_format" => "Time format",
        "settings.time_24h" => "24-hour",
        "settings.time_12h" => "12-hour",
        "settings.show_tasks_in_allday" => "Show tasks in the all-day strip",
        "settings.section_desktop" => "Windows Desktop & Notifications",
        "settings.autostart" => "Start with Windows",
        "settings.global_shortcut" => "Global shortcut",
        "settings.snooze_minutes" => "Snooze minutes",
        "settings.daily_task_reminder" => "Daily task reminder",
        "reminders.enabled" => "Event reminders",
        "reminders.snoozed" => "Snoozed until {time}",
        "reminders.title_toast" => "Reminder",
        "reminders.title_snoozed" => "Snoozed reminders",
        "reminders.title_dismissed" => "Reminder dismissed",
        "settings.daily_task_time" => "Reminder time",
        "settings.taskbar_widget" => "Taskbar widget",
        "settings.taskbar_placement" => "Placement",
        "settings.placement_auto" => "Auto",
        "settings.placement_left_edge" => "Left edge",
        "settings.placement_before_tray" => "Before notification area",
        "settings.placement_before_start" => "Before Start button",
        "settings.host_status" => "Host status",
        "settings.host_docked" => "Docked",
        "settings.host_floating" => "Floating",
        "settings.host_disabled" => "Disabled",
        "settings.log_window_label" => "Sync log window",
        "settings.log_window_hint" => "Show a floating panel with detailed sync lines and issues",
        "synclog.title" => "Sync log",
        "synclog.recent" => "Recent",
        "synclog.issues" => "Issues",
        "synclog.empty" => "No sync lines yet — run a sync to fill the log",
        "settings.test_toast" => "Test toast",
        "settings.test_toast_sent" => "Sent",
        "settings.section_conflicts" => "Sync Conflicts",
        "settings.no_conflicts" => "No open conflicts",
        "settings.section_sync_issues" => "Sync issues",
        "settings.no_sync_issues" => "No sync issues",
        "settings.sync_issue_clear" => "Clear issue",
        "settings.conflict_local" => "Local",
        "settings.conflict_remote" => "Remote",
        "settings.section_storage" => "Storage",
        // 0.5.3: backup & restore (settings-drawer section + path modal).
        "settings.section_backup" => "Backup & restore",
        "backup.export" => "Export data…",
        "backup.restore" => "Restore data…",
        "backup.title" => "Backup & restore",
        "backup.path_label" => "File path",
        "backup.export_hint" => "Writes every table as a versioned JSON snapshot.",
        "backup.restore_hint" => "Replaces all local data with the contents of the snapshot.",
        "backup.confirm" => "Export",
        "backup.confirm_restore" => "Restore",
        "backup.cancel" => "Cancel",
        "backup.export_ok" => "Backup written to {} ({} rows)",
        "backup.restore_ok" => "Restored {} rows from {}",
        "backup.inspect_line" => "Version {}, {} rows, {} unknown tables",
        "backup.corrupt" => "This file is not a valid gcalendar backup",
        "backup.version_mismatch" => "This backup comes from a different app version",
        // Obsidian Phase 1 (ROADMAP-0.3): read-only vault connector.
        "obsidian.section" => "Obsidian",
        "obsidian.enable" => "Enable Obsidian vault",
        "obsidian.vault_path" => "Vault path",
        "obsidian.note_folder" => "Note folder (optional)",
        "obsidian.rescan" => "Rescan",
        "obsidian.badge" => "vault",
        "obsidian.daily_note" => "Daily note",
        "obsidian.daily_note_missing" => "No daily note for today",
        "obsidian.no_daily_notes" => "No daily notes found in the vault",
        "obsidian.scan_ok" => "Vault connected",
        "obsidian.err_no_path" => "Enter a vault path first",
        "obsidian.err_not_found" => "Path does not exist",
        "obsidian.err_not_dir" => "Path is not a folder",
        "obsidian.err_not_vault" => "Not an Obsidian vault — no .obsidian folder",
        "obsidian.read_only" => "Read-only — gcalendar never writes to the vault",
    }
}

fn ru() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Месяц",
        "view.week" => "Неделя",
        "view.day" => "День",
        "view.agenda" => "Повестка",
        "today" => "Сегодня",
        "all_accounts" => "Все аккаунты",
        "accounts" => "Аккаунты",
        "add_account" => "Добавить аккаунт",
        "remove_account" => "Удалить аккаунт",
        "default_account" => "Аккаунт по умолчанию",
        "sync_now" => "Синхронизировать",
        "sync.pending" => "Ожидают отправки: {}",
        "sync.offline" => "Автономно — изменения сохранены локально",
        "sync.error" => "Ошибка синхронизации",
        "sync.reauth" => "Требуется повторная авторизация",
        "quickadd" => "Быстрое добавление",
        "quickadd.time" => "Событие",
        "quickadd.all_day" => "Весь день",
        "quickadd.task" => "Задача",        "search.jump_to" => "Перейти к {0}",
        "palette.actions" => "Действия",
        "palette.action.new_event" => "Новое событие",
        "palette.action.quick_add" => "Быстрое добавление",
        "palette.action.cycle_theme" => "Тема",
        "palette.action.toggle_density" => "Плотность",
        "palette.action.cycle_animation" => "Анимация",
        "palette.action.cycle_language" => "Язык",
        "palette.action.sync" => "Синхронизировать",
        "palette.density.compact" => "Компактная",
        "palette.density.comfortable" => "Обычная",

        // Quick-Add standalone window (task D16): 2-step create card
        "quickadd.title" => "Быстрое добавление",
        "quickadd.placeholder" => "Введите название события или задачи и нажмите Enter…",
        "quickadd.hint_enter" => "Enter — сохранить",
        "quickadd.hint_esc" => "Esc — закрыть",
        "quickadd.hint_back" => "Esc — вернуться назад",
        "quickadd.submit" => "Создать событие",
        "quickadd.submit_task" => "Создать задачу",
        "quickadd.step_next" => "Далее",
        "quickadd.target_calendar" => "Целевой календарь",
        "quickadd.target_task_list" => "Список задач",
        "quickadd.task_due_optional" => "Срок (необязательно)",
        "quickadd.task_notes" => "Заметки к задаче (необязательно)",
        "quickadd.clear_date" => "Очистить дату",
        "quickadd.location_placeholder" => "Место (необязательно)",
        "quickadd.availability" => "Доступность",
        "quickadd.calendar" => "Календарь",
        "quickadd.calendar_settings" => "Настройки календаря",
        "quickadd.color" => "Цвет",
        "quickadd.default_title" => "Новое событие",
        "quickadd.default_task_title" => "Новая задача",
        "quickadd.description" => "Описание",
        "quickadd.guests" => "Гости",
        "quickadd.guests.add" => "Добавить гостей",
        "quickadd.guests.count" => "{} гостей",
        "quickadd.guests.pending_until_online" => "Ожидает подключения",
        "quickadd.location" => "Место",
        "quickadd.meet" => "Видеозвонок",
        "quickadd.meet.offline" => "Не в сети",
        "quickadd.meet.video_call" => "Видеозвонок",
        "quickadd.more_options" => "Ещё",
        "quickadd.reminders" => "Напоминания",
        "quickadd.reminders.custom" => "Свои напоминания",
        "quickadd.reminders.use_default" => "Как в календаре",
        "quickadd.save" => "Сохранить",
        "quickadd.schedule" => "Расписание",
        "quickadd.schedule.recurrence" => "Повторение",
        "quickadd.schedule.recurrence_hint" => "например, каждые 2 недели, каждый понедельник в 9",
        "quickadd.schedule.summary" => "Расписание",
        "quickadd.schedule.timezone" => "Часовой пояс",
        // 0.5.1 event templates (Quick Add schedule row)
        "templates.title" => "Шаблоны",
        "templates.save" => "Сохранить как шаблон",
        "templates.apply" => "Применить",
        "templates.empty" => "Пока нет шаблонов",
        "templates.name_prompt" => "Название шаблона",
        "templates.delete" => "Удалить",
        // 0.13.0 безопасное удаление (шаблон и серия) + сохранение события как шаблона
        "templates.delete_title" => "Удалить шаблон",
        "templates.delete_confirm" => "Удалить шаблон «{}»? Это действие нельзя отменить.",
        "templates.saved" => "Сохранено как шаблон",
        "templates.save_event" => "Сохранить событие как шаблон",
        "events.delete_series_title" => "Удалить повторяющуюся серию",
        "events.delete_series_confirm" => "Удалить «{}»? Будет удалена вся повторяющаяся серия, а не только это событие.",
        "events.delete_series_action" => "Удалить серию",
        // 0.15.0 toast отмены безопасного удаления (шаблон и серия)
        "templates.deleted_undo" => "Шаблон удалён",
        "events.series_deleted_undo" => "Повторяющаяся серия удалена",
        "quickadd.title_placeholder" => "Добавить название",
        "quickadd.visibility" => "Видимость",
        "search" => "Поиск",
        "events" => "События",
        "search.hint" => "Введите поисковый запрос",
        "search.empty" => "События не найдены",
        "search.no_results" => "По запросу нет совпадений",
        "tasks" => "Задачи",
        "up_next" => "Далее",
        "no_events" => "Нет событий",
        "pill.up_next" => "Далее",
        "pill.ends_in" => "через {} мин",
        "pill.no_events" => "Нет событий",
        "popover.agenda" => "Повестка",
        "popover.type_to_add" => "Введите для быстрого добавления",
        "popover.open_app" => "Открыть приложение",
        "popover.quit" => "Выход",
        "popover.title" => "Далее",
        "popover.next_event" => "Следующее событие",
        "popover.upcoming_list" => "Ближайшее расписание",
        "popover.scope_upcoming" => "Предстоящие",
        "popover.scope_all" => "Все",
        "popover.overlap_badge" => "Активно: {}",
        "popover.today_jump" => "Сегодня",
        "popover.tomorrow" => "Завтра",
        "popover.yesterday" => "Вчера",
        "popover.go_to_event" => "Открыть событие",
        "popover.go_to_place" => "Перейти: {}",
        "popover.join_platform" => "Подключиться: {}",
        "popover.all_empty" => "Нет событий в выбранных календарях.",
        "popover.quick_add_placeholder" => "Введите название события или задачи и нажмите Enter…",
        "popover.next_step" => "Далее",
        "popover.snooze_btn" => "Отложить на {} мин",
        "popover.focused_badge" => "Из уведомления",
        "popover.no_upcoming" => "Нет событий сегодня или завтра.",
        "popover.starts_in" => "Через {}",
        "popover.ends_in" => "Осталось {}",
        "popover.untitled" => "(Без названия)",
        "popover.back" => "Назад",
        "popover.save" => "Сохранить",
        "popover.close" => "Закрыть",
        "popover.clear_date" => "Очистить дату",
        "popover.target_calendar" => "Целевой календарь",
        "popover.task_list" => "Список задач",
        "popover.task_due" => "Срок (необязательно)",
        "popover.task_notes" => "Заметки к задаче (необязательно)",
        "popover.location_placeholder" => "Место (необязательно)",
        "popover.save_failed" => "Не удалось сохранить",
        "join" => "Подключиться",
        "preview.remind" => "Напомнить",
        "snooze" => "Отложить",
        "location" => "Место",
        "open_map" => "Открыть в Google Maps",
        "conflict.title" => "Обнаружен конфликт",
        "conflict.restore" => "Восстановить локальное",
        "conflict.keep_remote" => "Оставить удалённую версию",
        "conflict.dismiss" => "Закрыть",
        "conflict.restore_local" => "Восстановить локальное",
        "conflict.resolve_all" => "Разрешить все (оставить удалённые)",
        "conflict.empty" => "Нет открытых конфликтов",
        "conflict.expires" => "истёк",
        "settings" => "Настройки",
        "quit" => "Выход",
        "minutes_short" => "мин",
        "hours_short" => "ч",
        "days_short" => "д",
        "weeks_short" => "нед",
        "panel.calendars" => "Календарь",
        "panel.shortcuts" => "Горячие клавиши",
        "panel.sync" => "Синхронизация",
        "panel.operate" => "Управление",
        "panel.theme" => "Тема",
        "panel.sidebar" => "Боковая панель",
        "nav.prev" => "Назад",
        "nav.next" => "Вперёд",
        "rrule.scope" => "это / это и следующие / все",
        "reminder.email" => "эл. почта",
        "reminder.popup" => "всплывающее",
        "editor.summary" => "название",
        "quickadd.enter" => "Ввод",
        "login.needs_creds" => "для входа нужны GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET в переменных окружения",
        "login.waiting" => "ожидание входа через Google…",
        "login.timeout" => "вход не выполнен или отменён",
        "login.csrf" => "несовпадение state (ожидалось {}, получено {}) — возможна CSRF-атака, войдите снова",
        "login.exchange_failed" => "не удалось обменять код на токен: {}",
        "login.access_denied" => "Google отклонил вход (access_denied). 1) Если экран согласия в статусе Testing, добавьте аккаунт, под которым вы вошли, как тестовый пользователь (Test user) — Google Cloud Console → APIs & Services → OAuth consent screen → Authorized users. 2) Для корпоративных/Workspace аккаунтов администратор организации может заблокировать непроверенные приложения — попросите администратора разрешить это приложение либо разработчик может переключить экран согласия на внутренний тип (Internal для пользователей Workspace) или пройти верификацию Google (External). 3) Затем повторите вход.",
        "login.oauth_error" => "Google отклонил запрос на вход ({}). Проверьте redirect URIs OAuth-клиента (desktop app, http://localhost) в Google Cloud Console, затем повторите вход.",
        "login.userinfo_failed" => "не удалось получить профиль вошедшего пользователя: {}",
        "login.store_busy" => "вход выполнен, но хранилище занято: {}",
        "login.keyring_failed" => "Вход выполнен ({}), но токены не удалось сохранить в хранилище ключевых секретов ОС — войдите ещё раз",
        "login.ok" => "выполнен вход: {}",
        "login.no_db" => "нет базы данных",
        "login.no_port" => "нет свободного локального порта",
        "shortcut.quick_add" => "Быстрое добавление",
        "shortcut.search" => "Поиск",
        "shortcut.search_hint" => "Поиск (Ctrl+K)",
        "shortcut.create" => "Создать событие",
        "shortcut.view_day" => "Дневной режим",
        "shortcut.view_week" => "Недельный режим",
        "shortcut.view_month" => "Месячный режим",
        "shortcut.view_agenda" => "Режим повестки",
        "shortcut.today" => "Сегодня",
        "shortcut.toggle_sidebar" => "Боковая панель",
        "shortcut.sync_now" => "Синхронизировать",
        "shortcut.dismiss" => "Закрыть",
        "shortcut.popover_hotkey" => "Горячая клавиша поповера (глобальная)",
        "shortcut.saved" => "Горячая клавиша сохранена",
        "period.agenda" => "{} +{} дн.",
        "status.line" => "{} | опрос {} с | троттлинг {} с | backoff {} | исходящие {} | конфликты {} ({} дн.) | snap {}′ | повестка {} дн. | часовой пояс {} | панель задач {} | политика {} | цвета {}",
        "status.taskbar.on" => "вкл",
        "status.taskbar.off" => "выкл",
        "status.snoozed" => "{} (+{} мин)",
        "policy.incremental" => "инкрементально",
        "policy.manual" => "вручную",
        "sync.syncing" => "Синхронизация…",
        "sync.done" => "синхронизировано {} ({})",
        "sync.failed" => "ошибки: {}",
        "sync.partial" => "синхронизировано {} с предупреждениями: {}",
        "sync.issues" => "Проблемы синхронизации",
        "sync.db_error" => "ошибка хранилища синхронизации: {}",
        "sync.runtime_error" => "ошибка среды выполнения синхронизации: {}",
        "sync.revoked" => "Доступ отозван",
        "detail.snap_motion" => "шаг {} мин · анимация {}",
        "motion.full" => "полная",
        "motion.minimal" => "минимальная",
        "motion.reduced" => "сокращённая",
        "motion.off" => "выкл",
        "conflict.reason.both" => "обе стороны изменялись после последней синхронизации",
        "validation.summary" => "название обязательно",
        "validation.end_before_start" => "конец не может быть раньше начала",
        "validation.reminders_max" => "не более 5 напоминаний на событие",
        "validation.reminder_amount" => "значение напоминания должно быть в диапазоне 0..=40320 минут",
        "validation.color" => "color_id должен входить в палитру Google из 11 цветов",
        // command errors surfaced by the Tauri shell
        "err.no_port" => "нет свободного локального порта",
        "err.userinfo_failed" => "не удалось получить профиль вошедшего пользователя",
        "err.id_required" => "требуется идентификатор",
        "err.no_conflict" => "конфликт не найден",
        "err.no_account" => "аккаунт не найден",
        "err.not_directory" => "не каталог: {}",
        "err.event_not_found" => "событие не найдено",
        "err.network" => "ошибка сети: {}",
        "palette.tasks" => "открытых задач",
        // 0.4.0 advanced search: filter chips + saved searches
        "search.filter.range7d" => "7 дн.",
        "search.filter.range30d" => "30 дн.",
        "search.filter.all" => "Все",
        "search.filter.calendar" => "Календарь",
        "search.filter.calendar_all" => "Все календари",
        "search.filter.color" => "Цвет",
        "search.filter.color_all" => "Все цвета",
        "search.saved.title" => "Сохранённые",
        "search.saved.save" => "Сохранить",
        "search.saved.list" => "Сохранённые поиски",
        "search.saved.delete" => "Удалить сохранённый поиск",
        "search.saved.empty" => "Нет сохранённых поисков",
        "search.saved.need_query" => "Введите запрос, чтобы сохранить",
        "create.drag_hint" => "Перетащите по сетке, чтобы создать событие",
        "create.created" => "Событие создано",
        // drag-to-reschedule + edge-resize on the week/day time grid (B11)
        "grid.moved" => "Событие перемещено",
        "grid.resized" => "Длительность события изменена",
        "grid.cannot_move_recurring" => "Повторяющиеся события нельзя перемещать в сетке",
        "grid.moved_calendar" => "Событие перемещено в календарь «{}»",
        // demo → Google migration (B12)
        "migration.open" => "Проверить демонстрационные данные",
        "migration.title" => "Перенести демонстрационные данные в Google?",
        "migration.description" => "Сохраните демонстрационные данные и поставьте их в очередь синхронизации с Google или удалите их безвозвратно.",
        "migration.counts" => "Демо-события: {} · демо-задачи: {}",
        "migration.promote" => "Перенести в Google",
        "migration.discard" => "Удалить демо-данные",
        "migration.confirm_promote" => "Поставить события ({}) и задачи ({}) в очередь синхронизации с Google? Их календари станут локальными.",
        "migration.confirm_discard" => "Безвозвратно удалить демо-события ({}) и демо-задачи ({}) вместе с их списками задач и календарями? Это действие нельзя отменить.",
        "migration.confirm" => "Подтвердить",
        "migration.cancel" => "Назад",
        "migration.later" => "Не сейчас",
        "migration.busy" => "Перенос демонстрационных данных…",
        "migration.promoted" => "Демонстрационных строк перенесено для синхронизации с Google: {}.",
        "migration.discarded" => "Демонстрационных строк удалено: {}.",
        "migration.noop" => "Демонстрационные данные не требуют переноса.",
        "migration.failed" => "Не удалось перенести демонстрационные данные: {}",
        "migration.close" => "Закрыть",
        "storage.title" => "Где gcalendar будет хранить данные?",
        "storage.option.global" => "Данные приложения (все пользователи)",
        "storage.option.user" => "Данные пользователя",
        "storage.option.portable" => "Рядом с приложением",
        "storage.desc.global" => "Общие для всех пользователей Windows: {}",
        "storage.desc.user" => "Только для вашей учётной записи Windows: {}",
        "storage.desc.portable" => "Подпапка рядом с gcalendar.exe — удобно для флешки: {}",
        "storage.confirm" => "Использовать это место",
        "storage.cancel" => "Отмена",
        "storage.current" => "Папка данных: {}",
        "storage.change" => "Изменить…",
        "storage.moved" => "Данные перенесены в {}",
        "storage.move_failed" => "Не удалось перенести папку данных: {}",
        "storage.note" => "Данные календаря остаются в этой папке; токены входа всегда остаются в системном хранилище ключей.",
        "storage.warning" => "Выбранная папка недоступна для записи: {}",
        "response.accepted" => "принято",
        "response.declined" => "отклонено",
        "response.tentative" => "возможно",
        "response.needs_action" => "нет ответа",
        // task due badges + snooze (agenda / Tasks sidebar)
        "task.due_today" => "Срок сегодня",
        "task.overdue" => "Просрочено на {} дн",
        "task.snooze" => "Отложить",
        "task.snoozed" => "Отложено на {}",
        "color.1" => "Помидор",
        "color.2" => "Фламинго",
        "color.3" => "Мандарин",
        "color.4" => "Банан",
        "color.5" => "Шалфей",
        "color.6" => "Базилик",
        "color.7" => "Павлин",
        "color.8" => "Черника",
        "color.9" => "Лаванда",
        "color.10" => "Виноград",
        "color.11" => "Графит",
        // OAuth client-credentials wizard (task B7)
        "oauth.title" => "Учётные данные Google API",
        "oauth.client_id" => "Идентификатор клиента",
        "oauth.client_secret" => "Секрет клиента",
        "oauth.save" => "Сохранить",
        "oauth.saved" => "Данные клиента сохранены в хранилище ключей ОС",
        "oauth.from_env" => "Используются переменные окружения GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET — в хранилище ключей пока ничего нет.",
        "oauth.preview" => "Сохранённые данные",
        "oauth.test" => "Проверить",
        "oauth.test_ok" => "Google принял этот клиент (фиктивный код отклонён, как и ожидалось)",
        "oauth.test_failed" => "Google отклонил эти данные: {}",
        "oauth.missing" => "Данные клиента ещё не сохранены. Введите идентификатор и секрет OAuth-клиента из консоли Google Cloud (API и сервисы → Учётные данные); они хранятся в хранилище ключей ОС, а не в базе данных.",
        "oauth.save_failed" => "Не удалось сохранить данные клиента в хранилище ключей: {}",
        // OAuth wizard 3-step layout (task D28)
        "oauth.step1_title" => "Создайте проект и включите API",
        "oauth.step2_title" => "Создайте OAuth-клиент (приложение для рабочего стола)",
        "oauth.step3_title" => "Введите идентификатор и секрет клиента",
        "oauth.open_console" => "Открыть консоль Google Cloud",
        "oauth.saved_credentials_notice" => "Данные клиента уже сохранены в хранилище ключей ОС — вы можете подключиться напрямую или заменить их.",
        "oauth.start_connect" => "Подключить",
        "oauth.connecting" => "Ожидание подтверждения Google в браузере…",
        "oauth.connected" => "Подключено!",
        // iCal (.ics) экспорт/импорт
        "ics.export" => "Экспорт .ics",
        "ics.title" => "Импорт .ics",
        "ics.path_hint" => "Путь к файлу .ics",
        "ics.cancel" => "Отмена",
        "ics.path_required" => "Укажите путь к файлу .ics",
        "ics.parse_error" => "Файл не является корректным .ics: {}",
        "ics.no_events" => "в файле нет событий",
        "ics.imported" => "импортировано: {}",
        "ics.skipped" => "пропущено: {}",
        "ics.failed" => "ошибок: {}",
        "ics.export_range" => "Экспорт текущего диапазона (.ics)",
        "ics.import" => "Импорт .ics…",
        "ics.import_ok" => "Импортировано {} событий",
        "ics.import_failed" => "Ошибка импорта: {}",
        "ics.warnings" => "Пропущено строк: {}",
        // NL quick-add parser receipt (crates/core/src/nlp.rs)
        "nlp.receipt.when" => "{} – {}",
        "nlp.receipt.all_day" => "весь день",
        "nlp.receipt.repeats" => "повторяется {}",
        "nlp.receipt.calendar" => "календарь: {}",
        "nlp.receipt.location" => "место: {}",
        "nlp.recur.daily" => "ежедневно",
        "nlp.recur.weekly" => "еженедельно",
        "nlp.recur.weekly_on" => "еженедельно, {}",
        "nlp.recur.count" => "× {}",
        "nlp.low_hint" => "дата и время не найдены — весь текст станет названием",
        "nlp.warn.range_swapped" => "конец раньше начала — поменяно местами",
        "nlp.warn.multi_tag" => "используется только первый #тег",
        "nlp.warn.tz_fallback" => "неизвестный часовой пояс — используется UTC",
        // Recurrence builder + human description (task B6)
        "rec.label" => "Повторение",
        "rec.freq.daily" => "ежедневно",
        "rec.freq.weekly" => "еженедельно",
        "rec.freq.monthly" => "ежемесячно",
        "rec.every_n_days" => "каждые {} дн.",
        "rec.every_n_weeks" => "каждые {} нед.",
        "rec.every_n_months" => "каждые {} мес.",
        "rec.byday.on" => ", по {}",
        "rec.and" => "и",
        "rec.monthly_on_day" => "ежемесячно {}-го числа",
        "rec.count_times" => " × {}",
        "rec.until_date" => " до {}",
        "rec.exceptions" => "отмен: {}",
        "rec.added_dates" => "добавлено: {}",
        "rec.unsupported" => "неподдерживаемые токены: {}",
        "rec.preset.daily" => "каждый день",
        "rec.preset.weekly" => "каждую неделю",
        "rec.preset.every_2_weeks" => "каждые 2 недели",
        "rec.preset.monthly" => "каждый месяц",
        "rec.preset.monthly_day_1" => "ежемесячно 1-го числа",
        "rec.preset.weekdays" => "будни",
        "rec.custom" => "Настроить",
        "rec.freq.day" => "день",
        "rec.freq.week" => "неделя",
        "rec.freq.month" => "месяц",
        "rec.interval" => "интервал",
        "rec.day_of_month" => "число месяца",
        "rec.end_after" => "завершить через",
        "rec.times" => "раз",
        "rec.end_by" => "по дату",
        "rec.date_hint" => "ГГГГ-ММ-ДД",
        "rec.show_raw" => "показать RRULE",
        "rec.hide_raw" => "скрыть RRULE",
        "rec.raw_hint" => "исходная строка RRULE",
        "rec.clear" => "Очистить",
        "rec.preset.none" => "Нет",
        "rec.preset.monthly_nth" => "ежемесячно в N-й день недели",
        "rec.preset.yearly" => "каждый год",
        "rec.freq.yearly" => "ежегодно",
        "rec.freq.year" => "год",
        "rec.every" => "Каждые",
        "rec.every_n_years" => "каждые {} г.",
        "rec.monthly.by_nth" => "N-й день недели",
        "rec.monthly_on_nth" => "ежемесячно: {} {}",
        "rec.nth.1" => "1-й",
        "rec.nth.2" => "2-й",
        "rec.nth.3" => "3-й",
        "rec.nth.4" => "4-й",
        "rec.nth.last" => "последний",
        "rec.ends" => "Окончание",
        "rec.ends.never" => "Никогда",
        "rec.ends.on_date" => "По дату",
        "rec.ends.after" => "После N повторов",
        // 0.9.0: исключение отдельного события серии (действия в панели деталей)
        "rec.skip_this" => "Пропустить это",
        "rec.end_this_and_following" => "Завершить серию (это и следующие)",
        // 0.14.0: convert a one-off event into a recurring series
        "rec.make_recurring" => "Сделать повторяющимся…",
        "rec.make_recurring.title" => "Повторение события",
        "rec.make_recurring.week_days" => "Дни недели",
        "rec.make_recurring.confirm" => "Сделать повторяющимся",
        "rec.make_recurring.cancel" => "Отмена",
        "rec.make_one_off" => "Сделать одноразовым",
        "rec.make_one_off_title" => "Остановить серию?",
        "rec.make_one_off_exdate_confirm" => "В этой серии есть пропущенные появления - при отключении повторения они будут удалены. Продолжить?",
        // Calendar reminders editor (C4)
        "reminder_editor.open" => "Напоминания…",
        "reminder_editor.title" => "Напоминания календаря по умолчанию",
        "reminder_editor.timed" => "Временные напоминания",
        "reminder_editor.all_day" => "Напоминания на весь день",
        "reminder_editor.add" => "Добавить",
        "reminder_editor.remove" => "Удалить",
        "reminder_editor.staged" => "В очереди на синхронизацию",
        "reminder_editor.saved" => "Сохранено",
        "reminder_editor.use_default" => "Использовать напоминания календаря по умолчанию",
        "reminder_editor.save" => "Сохранить",
        "reminder_editor.cancel" => "Отмена",
        "reminder_editor.preview" => "Предпросмотр: ",
        "reminder_editor.minutes" => "Минут до начала",
        "reminder_editor.method_popup" => "Всплывающее",
        "reminder_editor.method_email" => "Эл. почта",
        // event detail conference actions (B5)
        "join.button" => "Подключиться",
        "join.copy" => "Копировать",
        "join.copied" => "Ссылка скопирована",
        "join.more" => "…",
        // Toast action labels (task B4: gcalendar_native::toast::action_label)
        "join.toast.meet" => "В Meet",
        "join.toast.teams" => "В Teams",
        "join.toast.zoom" => "В Zoom",
        "join.toast.webex" => "В Webex",
        "join.toast.slack" => "В Slack",
        "join.toast.jitsi" => "В Jitsi",
        "join.toast.whereby" => "В Whereby",
        "join.toast.gotomeeting" => "В GoTo",
        "join.toast.bluejeans" => "В BlueJeans",
        "join.toast.discord" => "В Discord",
        "join.toast.hangouts" => "В Hangouts",
        "join.toast.loop" => "В Loop",
        "join.toast.video" => "Подключиться",
        "join.toast.snooze" => "Отложить",
        "join.toast.open" => "Открыть событие",
        "join.toast.goto" => "В календарь",
        // sidebar Up-Next card + mini-month (N24/N25)
        "sidebar.upnext" => "Далее",
        "sidebar.join" => "Подключиться",
        // topbar chrome (task D4)
        "topbar.edit_title" => "Нажмите, чтобы изменить заголовок",
        "topbar.views" => "Сменить вид",
        "topbar.density" => "Плотность",
        "topbar.tasks" => "Показать или скрыть задачи",
        "topbar.settings" => "Настройки",
        "topbar.conflicts" => "Конфликты",
        // event-card badges (task D2)
        "card.live" => "Идёт",
        "card.soon" => "Скоро",
        // Tray menu (D14)
        "tray.open" => "Открыть",
        "tray.quick_add" => "Быстрое добавление ({})",
        "tray.sync_now" => "Синхронизировать",
        "tray.quit" => "Выход",
        "tray.tooltip_countdown" => "Далее: {} через {}",
        // common (task D17)
        "common.more_count" => "+{} ещё",
        // detail drawer upgrade (task D10)
        "detail.view_full_details" => "Показать полные сведения",
        "detail.copy_link" => "Копировать ссылку",
        "detail.copied" => "Скопировано",
        "detail.read_only_hint" => "Календарь только для чтения — здесь нельзя изменить событие.",
        "detail.using_calendar_default" => "Используются значения календаря по умолчанию",
        "detail.no_reminders" => "Нет напоминаний",
        "detail.rsvp_accepted" => "Принято",
        "detail.rsvp_declined" => "Отклонено",
        "detail.rsvp_tentative" => "Возможно",
        "detail.rsvp_needs_action" => "Нужен ответ",
        "detail.self_suffix" => "(вы)",
        "detail.organizer" => "Организатор",
        "detail.edit" => "Изменить",
        "detail.delete" => "Удалить",
        "detail.close" => "Закрыть",
        // 0.10.0 duplicate action
        "event.duplicate" => "Дублировать",
        "event.duplicate_suffix" => "(копия)",
        // calendar delete confirm dialog (task D34)
        "calendars.delete_title" => "Удалить календарь",
        "calendars.delete_confirm" => "Удалить «{}»? Это действие нельзя отменить.",
        "calendars.delete_events_count.one" => "{} событие будет удалено",
        "calendars.delete_events_count.few" => "{} события будут удалены",
        "calendars.delete_events_count.many" => "{} событий будет удалено",
        "calendars.delete_events_count.other" => "{} события будут удалены",
        "calendars.delete_pending" => "{} изменений в очереди — синхронизируйте их перед удалением календаря.",
        "calendars.delete_primary_blocked" => "Основной календарь удалить нельзя.",
        "calendars.delete_action" => "Удалить",
        "calendars.delete_cancel" => "Отмена",
        // D33 — календарная форма (создание/редактирование)
        "calendars.form_title" => "Настройки календаря",
        "calendars.form_name" => "Название",
        "calendars.form_name_placeholder" => "Название календаря",
        "calendars.form_description" => "Описание",
        "calendars.form_description_placeholder" => "Для чего этот календарь?",
        "calendars.form_color" => "Цвет",
        "calendars.form_timezone" => "Часовой пояс",
        "calendars.form_save" => "Сохранить",
        "calendars.form_cancel" => "Отмена",
        "calendars.form_created" => "Календарь создан",
        "calendars.form_updated" => "Календарь обновлён",
        "calendars.form_name_required" => "Введите название календаря",
        "calendars.form_local" => "Локальный",
        "calendars.form_google" => "Google",
        // Calendar ACL / sharing (roadmap 0.3) — the Share-calendar modal
        "calendar.share.menu" => "Общий доступ к календарю…",
        "calendar.share.title" => "Общий доступ к календарю",
        "calendar.share.local" => "Локальные календари нельзя открыть для общего доступа.",
        "calendar.share.loading" => "Загрузка списка доступа…",
        "calendar.share.people" => "Доступ есть у этих людей",
        "calendar.share.empty" => "Пока никто, кроме вас, не имеет доступа.",
        "calendar.share.you" => "(вы)",
        "calendar.share.invite" => "Пригласить людей",
        "calendar.share.email" => "Электронная почта",
        "calendar.share.email_placeholder" => "name@example.com",
        "calendar.share.permission" => "Разрешение",
        "calendar.share.role.none" => "Без доступа",
        "calendar.share.role.free_busy" => "Только свободное/занятое время",
        "calendar.share.role.reader" => "Все события",
        "calendar.share.role.writer" => "Редактирование",
        "calendar.share.role.owner" => "Назначить владельцем",
        "calendar.share.add" => "Открыть доступ",
        "calendar.share.revoke" => "Отозвать доступ",
        "calendar.share.invalid_email" => "Введите корректный адрес электронной почты",
        "calendar.share.granted" => "Общий доступ обновлён",
        "calendar.share.revoked" => "Доступ отозван",
        "calendar.share.auth" => "Сессия истекла — подключите этот аккаунт заново, чтобы управлять общим доступом.",
        "calendar.share.no_token" => "Этот аккаунт не авторизован — войдите снова, чтобы управлять общим доступом.",
        "calendar.share.failed" => "Google не удалось обновить общий доступ: {}",
        "calendar.share.network" => "Ошибка сети — общий доступ не обновлён.",
        // sidebar rebuild (task D5)
        "sidebar.create" => "Создать",
        "sidebar.starts_in" => "Начнётся через {}",
        "sidebar.ends_in" => "Закончится через {}",
        "sidebar.no_upcoming" => "В ближайшее время событий нет",
        "sidebar.my_calendars" => "Мои календари",
        "sidebar.add_calendar" => "Создать подкалендарь",
        "sidebar.primary_badge" => "Основной",
        "sidebar.calendar_menu" => "Параметры календаря",
        "detail.event_moved" => "Событие перемещено",
        "detail.event_resized" => "Длительность события изменена",
        "detail.event_deleted" => "Событие удалено",
        "common.undo" => "Отменить",
        // N27 agenda scope / count / today-jump / empty card + N35 tasks empty
        "agenda.scope_21d" => "21 день",
        "agenda.scope_all" => "Всё (±5 лет)",
        "agenda.count" => "{} событий",
        "agenda.today_jump" => "Сегодня",
        "agenda.empty_21d" => "Нет событий в ближайшие 21 день",
        "agenda.empty_all" => "Нет событий в ближайшие 5 лет",
        "agenda.empty_hint" => "Добавьте событие через быстрое добавление или расширьте диапазон.",
        "agenda.open_quick_add" => "Открыть быстрое добавление",
        "tasks.empty" => "Нет задач",
        // D11 tasks right rail (264px): the ☑/✕ toggle, the footer "Add task"
        // button, and the collapsed Completed section (disclosure + heading).
        "tasks.rail_toggle" => "Показать или скрыть панель задач",
        "tasks.rail_add" => "Добавить задачу",
        "tasks.rail_show_completed" => "Показать выполненные",
        "tasks.rail_completed" => "Выполненные",
        "tasks.deleted_undo" => "Задача удалена",
        "task.edit.hint" => "Редактировать",
        "task.edit.cancel" => "Отмена",
        "task.edit.save" => "Сохранить",
        "task.edit.notes_ph" => "Заметки",
        "task.edit.due_ph" => "Срок: 2026-12-31 или «завтра»",
        // D27 empty states: day/week grid centered message + popover
        // calendar dropdown empty line (the dd-empty fix). common.no_events
        // mirrors the top-level no_events for the namespaced grid message
        // (same pattern as pill.no_events next to no_events).
        "common.free_today" => "Сегодня свободно",
        "common.no_events" => "Нет событий",
        "popover.no_calendars" => "Нет календарей",
        // Settings drawer (task D8)
        "settings.section_google" => "Аккаунт Google",
        "settings.section_proxy" => "Сетевой прокси",
        "settings.proxy_label" => "Адрес прокси",
        "settings.proxy_hint" => "Направляйте синхронизацию Google через HTTP-прокси (http:// или https://). Оставьте пустым для прямого подключения.",
        "settings.proxy_invalid" => "Неверный адрес прокси. Используйте http:// или https:// (host:port).",
        "settings.connected_as" => "Вы вошли как {}",
        "settings.last_synced" => "Последняя синхронизация: {}",
        "settings.reconnect" => "Переподключить",
        "settings.connect" => "Подключить",
        "settings.disconnect" => "Отключить",
        "settings.expired_session" => "Сессия истекла",
        "settings.not_connected" => "Не подключено",
        "settings.section_appearance" => "Внешний вид и язык",
        "settings.header_name" => "Название заголовка",
        "settings.language" => "Язык",
        "settings.theme" => "Тема",
        "settings.theme_system" => "Системная",
        "settings.theme_light" => "Светлая",
        "settings.theme_dark" => "Тёмная",
        "settings.theme.system" => "Системная",
        "settings.theme.light" => "Светлая",
        "settings.theme.dark" => "Тёмная",
        "settings.animation" => "Анимация",
        "settings.animation_full" => "Полная",
        "settings.animation_minimal" => "Минимальная",
        "settings.animation_off" => "Выкл",
        "settings.animation.full" => "Полная",
        "settings.animation.minimal" => "Минимальная",
        "settings.animation.off" => "Выкл",
        "settings.presets" => "Цветовые пресеты",
        "preset.Sunset" => "Закат",
        "preset.Ocean" => "Океан",
        "preset.Forest" => "Лес",
        "preset.Berry" => "Ягода",
        "colors.custom" => "Свой цвет",
        "colors.add_custom" => "Добавить свой цвет",
        "settings.custom_colors" => "Свои цвета",
        "settings.custom_colors_empty" => "Своих цветов пока нет",
        "settings.section_calendar" => "Календарь",
        "settings.default_view" => "Представление по умолчанию",
        "settings.week_starts" => "Неделя начинается с",
        "settings.week_start_monday" => "Понедельника",
        "settings.week_start_sunday" => "Воскресенья",
        "settings.week_start_saturday" => "Субботы",
        "settings.time_format" => "Формат времени",
        "settings.time_24h" => "24-часовой",
        "settings.time_12h" => "12-часовой",
        "settings.show_tasks_in_allday" => "Показывать задачи на полосе всего дня",
        "settings.section_desktop" => "Рабочий стол Windows и уведомления",
        "settings.autostart" => "Запускать вместе с Windows",
        "settings.global_shortcut" => "Глобальная горячая клавиша",
        "settings.snooze_minutes" => "Минут отложения",
        "settings.daily_task_reminder" => "Ежедневное напоминание о задачах",
        "reminders.enabled" => "Напоминания о событиях",
        "reminders.snoozed" => "Отложено до {time}",
        "reminders.title_toast" => "Напоминание",
        "reminders.title_snoozed" => "Отложенные напоминания",
        "reminders.title_dismissed" => "Напоминание скрыто",
        "settings.daily_task_time" => "Время напоминания",
        "settings.taskbar_widget" => "Виджет на панели задач",
        "settings.taskbar_placement" => "Расположение",
        "settings.placement_auto" => "Авто",
        "settings.placement_left_edge" => "У левого края",
        "settings.placement_before_tray" => "Перед областью уведомлений",
        "settings.placement_before_start" => "Перед кнопкой «Пуск»",
        "settings.host_status" => "Состояние хоста",
        "settings.host_docked" => "В доке",
        "settings.host_floating" => "Плавающий",
        "settings.host_disabled" => "Отключено",
        "settings.log_window_label" => "Окно журнала синхронизации",
        "settings.log_window_hint" => "Показывать плавающую панель с подробными строками синхронизации и проблемами",
        "synclog.title" => "Журнал синхронизации",
        "synclog.recent" => "Последние",
        "synclog.issues" => "Проблемы",
        "synclog.empty" => "Строк синхронизации пока нет — запустите синхронизацию",
        "settings.test_toast" => "Тестовое уведомление",
        "settings.test_toast_sent" => "Отправлено",
        "settings.section_conflicts" => "Конфликты синхронизации",
        "settings.no_conflicts" => "Нет открытых конфликтов",
        "settings.section_sync_issues" => "Проблемы синхронизации",
        "settings.no_sync_issues" => "Нет проблем синхронизации",
        "settings.sync_issue_clear" => "Очистить запись проблемы",
        "settings.conflict_local" => "Локально",
        "settings.conflict_remote" => "Удалённо",
        "settings.section_storage" => "Хранилище",
        // 0.5.3: backup & restore (settings-drawer section + path modal).
        "settings.section_backup" => "Резервное копирование",
        "backup.export" => "Экспорт данных…",
        "backup.restore" => "Восстановление данных…",
        "backup.title" => "Резервное копирование",
        "backup.path_label" => "Путь к файлу",
        "backup.export_hint" => "Сохраняет все таблицы в виде версионированного JSON-снимка.",
        "backup.restore_hint" => "Заменяет все локальные данные содержимым снимка.",
        "backup.confirm" => "Экспорт",
        "backup.confirm_restore" => "Восстановить",
        "backup.cancel" => "Отмена",
        "backup.export_ok" => "Резервная копия сохранена в {} (строк: {})",
        "backup.restore_ok" => "Восстановлено строк: {} из {}",
        "backup.inspect_line" => "Версия {}, строк: {}, неизвестных таблиц: {}",
        "backup.corrupt" => "Этот файл не является корректной резервной копией gcalendar",
        "backup.version_mismatch" => "Эта резервная копия создана другой версией приложения",
        // Obsidian Phase 1 (ROADMAP-0.3): read-only vault connector.
        "obsidian.section" => "Obsidian",
        "obsidian.enable" => "Включить хранилище Obsidian",
        "obsidian.vault_path" => "Путь к хранилищу",
        "obsidian.note_folder" => "Папка заметок (необязательно)",
        "obsidian.rescan" => "Пересканировать",
        "obsidian.badge" => "vault",
        "obsidian.daily_note" => "Ежедневная заметка",
        "obsidian.daily_note_missing" => "Нет ежедневной заметки на сегодня",
        "obsidian.no_daily_notes" => "В хранилище не найдено ежедневных заметок",
        "obsidian.scan_ok" => "Хранилище подключено",
        "obsidian.err_no_path" => "Сначала укажите путь к хранилищу",
        "obsidian.err_not_found" => "Путь не существует",
        "obsidian.err_not_dir" => "Путь — не папка",
        "obsidian.err_not_vault" => "Это не хранилище Obsidian — нет папки .obsidian",
        "obsidian.read_only" => "Только чтение — gcalendar никогда не записывает в хранилище",
    }
}

fn uk() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Місяць",
        "view.week" => "Тиждень",
        "view.day" => "День",
        "view.agenda" => "Порядок денний",
        "today" => "Сьогодні",
        "all_accounts" => "Усі акаунти",
        "accounts" => "Акаунти",
        "add_account" => "Додати акаунт",
        "remove_account" => "Видалити акаунт",
        "default_account" => "Акаунт за замовчуванням",
        "sync_now" => "Синхронізувати",
        "sync.pending" => "Очікують надсилання: {}",
        "sync.offline" => "Офлайн — зміни збережено локально",
        "sync.error" => "Помилка синхронізації",
        "sync.reauth" => "Потрібна повторна авторизація",
        "quickadd" => "Швидке додавання",
        "quickadd.time" => "Подія",
        "quickadd.all_day" => "Весь день",
        "quickadd.task" => "Завдання",        "search.jump_to" => "Перейти до {0}",
        "palette.actions" => "Дії",
        "palette.action.new_event" => "Нова подія",
        "palette.action.quick_add" => "Швидке додавання",
        "palette.action.cycle_theme" => "Тема",
        "palette.action.toggle_density" => "Щільність",
        "palette.action.cycle_animation" => "Анімація",
        "palette.action.cycle_language" => "Мова",
        "palette.action.sync" => "Синхронізувати",
        "palette.density.compact" => "Компактна",
        "palette.density.comfortable" => "Звичайна",

        // Quick-Add standalone window (task D16): 2-step create card
        "quickadd.title" => "Швидке додавання",
        "quickadd.placeholder" => "Введіть назву події або завдання й натисніть Enter…",
        "quickadd.hint_enter" => "Enter — зберегти",
        "quickadd.hint_esc" => "Esc — закрити",
        "quickadd.hint_back" => "Esc — повернутися назад",
        "quickadd.submit" => "Створити подію",
        "quickadd.submit_task" => "Створити завдання",
        "quickadd.step_next" => "Далі",
        "quickadd.target_calendar" => "Цільовий календар",
        "quickadd.target_task_list" => "Список завдань",
        "quickadd.task_due_optional" => "Срок (необов’язково)",
        "quickadd.task_notes" => "Нотатки до завдання (необов’язково)",
        "quickadd.clear_date" => "Очистити дату",
        "quickadd.location_placeholder" => "Місце (необов’язково)",
        "quickadd.availability" => "Доступність",
        "quickadd.calendar" => "Календар",
        "quickadd.calendar_settings" => "Налаштування календаря",
        "quickadd.color" => "Колір",
        "quickadd.default_title" => "Нова подія",
        "quickadd.default_task_title" => "Нове завдання",
        "quickadd.description" => "Опис",
        "quickadd.guests" => "Гості",
        "quickadd.guests.add" => "Додати гостей",
        "quickadd.guests.count" => "{} гостей",
        "quickadd.guests.pending_until_online" => "Очікує на з'єднання",
        "quickadd.location" => "Місце",
        "quickadd.meet" => "Відеодзвінок",
        "quickadd.meet.offline" => "Не в мережі",
        "quickadd.meet.video_call" => "Відеодзвінок",
        "quickadd.more_options" => "Більше",
        "quickadd.reminders" => "Нагадування",
        "quickadd.reminders.custom" => "Власні нагадування",
        "quickadd.reminders.use_default" => "Як у календарі",
        "quickadd.save" => "Зберегти",
        "quickadd.schedule" => "Розклад",
        "quickadd.schedule.recurrence" => "Повторення",
        "quickadd.schedule.recurrence_hint" => "напр. кожні 2 тижні, щопонеділка о 9",
        "quickadd.schedule.summary" => "Розклад",
        "quickadd.schedule.timezone" => "Часовий пояс",
        // 0.5.1 event templates (Quick Add schedule row)
        "templates.title" => "Шаблони",
        "templates.save" => "Зберегти як шаблон",
        "templates.apply" => "Застосувати",
        "templates.empty" => "Поки немає шаблонів",
        "templates.name_prompt" => "Назва шаблону",
        "templates.delete" => "Видалити",
        // 0.13.0 безпечне видалення (шаблон і серія) + збереження події як шаблону
        "templates.delete_title" => "Видалити шаблон",
        "templates.delete_confirm" => "Видалити шаблон «{}»? Цю дію не можна скасувати.",
        "templates.saved" => "Збережено як шаблон",
        "templates.save_event" => "Зберегти подію як шаблон",
        "events.delete_series_title" => "Видалити повторювану серію",
        "events.delete_series_confirm" => "Видалити «{}»? Буде видалено всю повторювану серію, а не лише цю подію.",
        "events.delete_series_action" => "Видалити серію",
        // 0.15.0 toast скасування безпечного видалення (шаблон і серія)
        "templates.deleted_undo" => "Шаблон видалено",
        "events.series_deleted_undo" => "Повторювану серію видалено",
        "quickadd.title_placeholder" => "Додати назву",
        "quickadd.visibility" => "Видимість",
        "search" => "Пошук",
        "events" => "Події",
        "search.hint" => "Введіть пошуковий запит",
        "search.empty" => "Події не знайдено",
        "search.no_results" => "За запитом немає збігів",
        "tasks" => "Завдання",
        "up_next" => "Далі",
        "no_events" => "Немає подій",
        "pill.up_next" => "Далі",
        "pill.ends_in" => "за {} хв",
        "pill.no_events" => "Немає подій",
        "popover.agenda" => "Порядок денний",
        "popover.type_to_add" => "Тип додавання",
        "popover.open_app" => "Відкрити додаток",
        "popover.quit" => "Вихід",
        "popover.title" => "Далі",
        "popover.next_event" => "Наступна подія",
        "popover.upcoming_list" => "Найближчий розклад",
        "popover.scope_upcoming" => "Найближчі",
        "popover.scope_all" => "Усі",
        "popover.overlap_badge" => "Активно: {}",
        "popover.today_jump" => "Сьогодні",
        "popover.tomorrow" => "Завтра",
        "popover.yesterday" => "Вчора",
        "popover.go_to_event" => "Відкрити подію",
        "popover.go_to_place" => "Перейти: {}",
        "popover.join_platform" => "Приєднатися: {}",
        "popover.all_empty" => "Немає подій у вибраних календарях.",
        "popover.quick_add_placeholder" => "Введіть назву події або завдання й натисніть Enter…",
        "popover.next_step" => "Далі",
        "popover.snooze_btn" => "Відкласти на {} хв",
        "popover.focused_badge" => "Із сповіщення",
        "popover.no_upcoming" => "Немає подій сьогодні чи завтра.",
        "popover.starts_in" => "Через {}",
        "popover.ends_in" => "Залишилось {}",
        "popover.untitled" => "(Без назви)",
        "popover.back" => "Назад",
        "popover.save" => "Зберегти",
        "popover.close" => "Закрити",
        "popover.clear_date" => "Очистити дату",
        "popover.target_calendar" => "Цільовий календар",
        "popover.task_list" => "Список завдань",
        "popover.task_due" => "Термін (необов’язково)",
        "popover.task_notes" => "Нотатки до завдання (необов’язково)",
        "popover.location_placeholder" => "Місце (необов’язково)",
        "popover.save_failed" => "Не вдалося зберегти",
        "join" => "Приєднатися",
        "preview.remind" => "Нагадати",
        "snooze" => "Відкласти",
        "location" => "Місце",
        "open_map" => "Відкрити в Google Maps",
        "conflict.title" => "Виявлено конфлікт",
        "conflict.restore" => "Відновити локальне",
        "conflict.keep_remote" => "Зберегти віддалену версію",
        "conflict.dismiss" => "Закрити",
        "conflict.restore_local" => "Відновити локальне",
        "conflict.resolve_all" => "Вирішити всі (залишити віддалені)",
        "conflict.empty" => "Немає відкритих конфліктів",
        "conflict.expires" => "закінчився",
        "settings" => "Налаштування",
        "quit" => "Вихід",
        "minutes_short" => "хв",
        "hours_short" => "год",
        "days_short" => "д",
        "weeks_short" => "тиж",
        "panel.calendars" => "Календар",
        "panel.shortcuts" => "Гарячі клавіші",
        "panel.sync" => "Синхронізація",
        "panel.operate" => "Керування",
        "panel.theme" => "Тема",
        "panel.sidebar" => "Бічна панель",
        "nav.prev" => "Назад",
        "nav.next" => "Вперед",
        "rrule.scope" => "це / це та наступні / усі",
        "reminder.email" => "ел. пошта",
        "reminder.popup" => "спливаюче",
        "editor.summary" => "назва",
        "quickadd.enter" => "Введення",
        "login.needs_creds" => "для входу потрібні GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET у змінних середовища",
        "login.waiting" => "очікування входу через Google…",
        "login.timeout" => "вхід не виконано або скасовано",
        "login.csrf" => "невідповідність state (очікувалося {}, отримано {}) — можлива CSRF-атака, увійдіть знову",
        "login.exchange_failed" => "не вдалося обміняти код на токен: {}",
        "login.access_denied" => "Google відхилив вхід (access_denied). 1) Якщо екран згоди у статусі Testing, додайте акаунт, з яким увійшли, як тестовий користувач (Test user) — Google Cloud Console → APIs & Services → OAuth consent screen → Authorized users. 2) Для корпоративних/Workspace акаунтів адміністратор організації може заблокувати неперевірені застосунки — попросіть адміністратора організації дозволити цей застосунок або розробник може переключити екран згоди на внутрішній тип (Internal для користувачів Workspace) чи пройти верифікацію Google (External). 3) Повторіть вхід.",
        "login.oauth_error" => "Google відхилив запит на вхід ({}). Перевірте redirect URIs OAuth-клієнта (desktop app, http://localhost) в Google Cloud Console, потім повторіть вхід.",
        "login.userinfo_failed" => "не вдалося отримати профіль користувача: {}",
        "login.store_busy" => "вхід виконано, але сховище зайняте: {}",
        "login.keyring_failed" => "Успішно увійшли ({}), але не вдалося зберегти токени у сховищі ключів ОС — увійдіть ще раз",
        "login.ok" => "виконано вхід: {}",
        "login.no_db" => "немає бази даних",
        "login.no_port" => "немає вільного локального порту",
        "shortcut.quick_add" => "Швидке додавання",
        "shortcut.search" => "Пошук",
        "shortcut.search_hint" => "Пошук (Ctrl+K)",
        "shortcut.create" => "Створити подію",
        "shortcut.view_day" => "Денний режим",
        "shortcut.view_week" => "Тижневий режим",
        "shortcut.view_month" => "Місячний режим",
        "shortcut.view_agenda" => "Режим порядку денного",
        "shortcut.today" => "Сьогодні",
        "shortcut.toggle_sidebar" => "Бічна панель",
        "shortcut.sync_now" => "Синхронізувати",
        "shortcut.dismiss" => "Закрити",
        "shortcut.popover_hotkey" => "Гаряча клавіша поповера (глобальна)",
        "shortcut.saved" => "Гарячу клавішу збережено",
        "period.agenda" => "{} +{} дн.",
        "status.line" => "{} | опитування {} с | тротлінг {} с | backoff {} | вихідні {} | конфлікти {} ({} дн.) | snap {}′ | порядок {} дн. | часовий пояс {} | панель завдань {} | політика {} | кольори {}",
        "status.taskbar.on" => "увімк",
        "status.taskbar.off" => "вимк",
        "status.snoozed" => "{} (+{} хв)",
        "policy.incremental" => "інкрементально",
        "policy.manual" => "вручну",
        "sync.syncing" => "Синхронізація…",
        "sync.done" => "синхронізовано {} ({})",
        "sync.failed" => "помилки: {}",
        "sync.partial" => "синхронізовано {} з попередженнями: {}",
        "sync.issues" => "Проблеми синхронізації",
        "sync.db_error" => "помилка сховища синхронізації: {}",
        "sync.runtime_error" => "помилка середовища виконання синхронізації: {}",
        "sync.revoked" => "Доступ відкликано",
        "detail.snap_motion" => "крок {} хв · анімація {}",
        "motion.full" => "повна",
        "motion.minimal" => "мінімальна",
        "motion.reduced" => "зменшена",
        "motion.off" => "вимк",
        "conflict.reason.both" => "обидві сторони змінювались після останньої синхронізації",
        "validation.summary" => "назва обов’язкова",
        "validation.end_before_start" => "кінець не може бути раніше початку",
        "validation.reminders_max" => "не більше 5 нагадувань на подію",
        "validation.reminder_amount" => "значення нагадування має бути в діапазоні 0..=40320 хвилин",
        "validation.color" => "color_id має належати до палітри Google з 11 кольорів",
        // command errors surfaced by the Tauri shell
        "err.no_port" => "немає вільного локального порту",
        "err.userinfo_failed" => "не вдалося отримати профіль користувача",
        "err.id_required" => "потрібен ідентифікатор",
        "err.no_conflict" => "конфлікт не знайдено",
        "err.no_account" => "акаунт не знайдено",
        "err.not_directory" => "не каталог: {}",
        "err.event_not_found" => "подію не знайдено",
        "err.network" => "помилка мережі: {}",
        "palette.tasks" => "відкритих завдань",
        // 0.4.0 advanced search: filter chips + saved searches
        "search.filter.range7d" => "7 дн.",
        "search.filter.range30d" => "30 дн.",
        "search.filter.all" => "Усі",
        "search.filter.calendar" => "Календар",
        "search.filter.calendar_all" => "Усі календарі",
        "search.filter.color" => "Колір",
        "search.filter.color_all" => "Усі кольори",
        "search.saved.title" => "Збережені",
        "search.saved.save" => "Зберегти",
        "search.saved.list" => "Збережені пошуки",
        "search.saved.delete" => "Видалити збережений пошук",
        "search.saved.empty" => "Немає збережених пошуків",
        "search.saved.need_query" => "Введіть запит, щоб зберегти",
        "create.drag_hint" => "Перетягніть по сітці, щоб створити подію",
        "create.created" => "Подію створено",
        // drag-to-reschedule + edge-resize on the week/day time grid (B11)
        "grid.moved" => "Подію переміщено",
        "grid.resized" => "Тривалість події змінено",
        "grid.cannot_move_recurring" => "Повторювані події не можна переміщувати в сітці",
        "grid.moved_calendar" => "Подію переміщено в календар «{}»",
        // demo → Google migration (B12)
        "migration.open" => "Переглянути демонстраційні дані",
        "migration.title" => "Перенести демонстраційні дані в Google?",
        "migration.description" => "Збережіть демонстраційні дані й додайте їх до черги синхронізації з Google або видаліть їх назавжди.",
        "migration.counts" => "Демо-події: {} · демо-завдання: {}",
        "migration.promote" => "Перенести в Google",
        "migration.discard" => "Видалити демо-дані",
        "migration.confirm_promote" => "Додати події ({}) і завдання ({}) до черги синхронізації з Google? Їхні календарі стануть локальними.",
        "migration.confirm_discard" => "Назавжди видалити демо-події ({}) і демо-завдання ({}) разом із їхніми списками завдань і календарями? Цю дію не можна скасувати.",
        "migration.confirm" => "Підтвердити",
        "migration.cancel" => "Назад",
        "migration.later" => "Не зараз",
        "migration.busy" => "Перенесення демонстраційних даних…",
        "migration.promoted" => "Демонстраційних рядків перенесено для синхронізації з Google: {}.",
        "migration.discarded" => "Демонстраційних рядків видалено: {}.",
        "migration.noop" => "Демонстраційні дані не потребують перенесення.",
        "migration.failed" => "Не вдалося перенести демонстраційні дані: {}",
        "migration.close" => "Закрити",
        "storage.title" => "Де gcalendar зберігатиме дані?",
        "storage.option.global" => "Дані програми (усі користувачі)",
        "storage.option.user" => "Дані користувача",
        "storage.option.portable" => "Поряд із застосунком",
        "storage.desc.global" => "Спільні для всіх користувачів Windows: {}",
        "storage.desc.user" => "Лише для вашого облікового запису Windows: {}",
        "storage.desc.portable" => "Тека поруч із gcalendar.exe — зручно для флешки: {}",
        "storage.confirm" => "Використовувати це місце",
        "storage.cancel" => "Скасувати",
        "storage.current" => "Тека даних: {}",
        "storage.change" => "Змінити…",
        "storage.moved" => "Дані перенесено до {}",
        "storage.move_failed" => "Не вдалося перенести теку даних: {}",
        "storage.note" => "Дані календаря залишаються в тій теці; токени входу завжди залишаються в системному сховищі ключів.",
        "storage.warning" => "Вибрану теку не вдалося відкрити для запису: {}",
        "response.accepted" => "прийнято",
        "response.declined" => "відхилено",
        "response.tentative" => "можливо",
        "response.needs_action" => "немає відповіді",
        // task due badges + snooze (agenda / Tasks sidebar)
        "task.due_today" => "Термін сьогодні",
        "task.overdue" => "Прострочено на {} дн",
        "task.snooze" => "Відкласти",
        "task.snoozed" => "Відкладено на {}",
        "color.1" => "Помідор",
        "color.2" => "Фламінго",
        "color.3" => "Мандарин",
        "color.4" => "Банан",
        "color.5" => "Шавлія",
        "color.6" => "Базилік",
        "color.7" => "Павич",
        "color.8" => "Чорниця",
        "color.9" => "Лаванда",
        "color.10" => "Виноград",
        "color.11" => "Графіт",
        // OAuth client-credentials wizard (task B7)
        "oauth.title" => "Облікові дані Google API",
        "oauth.client_id" => "Ідентифікатор клієнта",
        "oauth.client_secret" => "Секрет клієнта",
        "oauth.save" => "Зберегти",
        "oauth.saved" => "Дані клієнта збережено у сховищі ключів ОС",
        "oauth.from_env" => "Використовуються змінні середовища GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET — у сховищі ключів поки нічого немає.",
        "oauth.preview" => "Збережені дані",
        "oauth.test" => "Перевірити",
        "oauth.test_ok" => "Google прийняв цей клієнт (помилковий код відхилено, як і очікувалося)",
        "oauth.test_failed" => "Google відхилив ці дані: {}",
        "oauth.missing" => "Дані клієнта ще не збережено. Введіть ідентифікатор і секрет OAuth-клієнта з консолі Google Cloud (API та сервіси → Облікові дані); вони зберігаються у сховищі ключів ОС, а не в базі даних.",
        "oauth.save_failed" => "Не вдалося зберегти дані клієнта у сховищі ключів: {}",
        // OAuth wizard 3-step layout (task D28)
        "oauth.step1_title" => "Створіть проєкт і ввімкніть API",
        "oauth.step2_title" => "Створіть OAuth-клієнт (додаток для робочого столу)",
        "oauth.step3_title" => "Введіть ідентифікатор і секрет клієнта",
        "oauth.open_console" => "Відкрити консоль Google Cloud",
        "oauth.saved_credentials_notice" => "Дані клієнта вже збережено у сховищі ключів ОС — ви можете під'єднатися безпосередньо або замінити їх.",
        "oauth.start_connect" => "Під'єднати",
        "oauth.connecting" => "Очікування підтвердження Google в браузері…",
        "oauth.connected" => "Під'єднано!",
        // iCal (.ics) експорт/імпорт
        "ics.export" => "Експорт .ics",
        "ics.title" => "Імпорт .ics",
        "ics.path_hint" => "Шлях до файлу .ics",
        "ics.cancel" => "Скасувати",
        "ics.path_required" => "Укажіть шлях до файлу .ics",
        "ics.parse_error" => "Файл не є коректним .ics: {}",
        "ics.no_events" => "у файлі немає подій",
        "ics.imported" => "імпортовано: {}",
        "ics.skipped" => "пропущено: {}",
        "ics.failed" => "помилок: {}",
        "ics.export_range" => "Експорт поточного діапазону (.ics)",
        "ics.import" => "Імпорт .ics…",
        "ics.import_ok" => "Імпортовано {} подій",
        "ics.import_failed" => "Помилка імпорту: {}",
        "ics.warnings" => "Проігноровано рядків: {}",
        // NL quick-add parser receipt (crates/core/src/nlp.rs)
        "nlp.receipt.when" => "{} – {}",
        "nlp.receipt.all_day" => "цілий день",
        "nlp.receipt.repeats" => "повторюється {}",
        "nlp.receipt.calendar" => "календар: {}",
        "nlp.receipt.location" => "місце: {}",
        "nlp.recur.daily" => "щодня",
        "nlp.recur.weekly" => "щотижня",
        "nlp.recur.weekly_on" => "щотижня, {}",
        "nlp.recur.count" => "× {}",
        "nlp.low_hint" => "дату й час не знайдено — увесь текст стане назвою",
        "nlp.warn.range_swapped" => "кінець раніше початку — змінено місцями",
        "nlp.warn.multi_tag" => "використовується лише перший #тег",
        "nlp.warn.tz_fallback" => "невідома часова зона — використовується UTC",
        // Recurrence builder + human description (task B6)
        "rec.label" => "Повторення",
        "rec.freq.daily" => "щодня",
        "rec.freq.weekly" => "щотижня",
        "rec.freq.monthly" => "щомісяця",
        "rec.every_n_days" => "кожні {} дн.",
        "rec.every_n_weeks" => "кожні {} тиж.",
        "rec.every_n_months" => "кожні {} міс.",
        "rec.byday.on" => ", по {}",
        "rec.and" => "і",
        "rec.monthly_on_day" => "щомісяця {}-го числа",
        "rec.count_times" => " × {}",
        "rec.until_date" => " до {}",
        "rec.exceptions" => "скасовано: {}",
        "rec.added_dates" => "додано: {}",
        "rec.unsupported" => "непідтримувані токени: {}",
        "rec.preset.daily" => "щодня",
        "rec.preset.weekly" => "щотижня",
        "rec.preset.every_2_weeks" => "кожні 2 тижні",
        "rec.preset.monthly" => "щомісяця",
        "rec.preset.monthly_day_1" => "щомісяця 1-го числа",
        "rec.preset.weekdays" => "будні",
        "rec.custom" => "Налаштувати",
        "rec.freq.day" => "день",
        "rec.freq.week" => "тиждень",
        "rec.freq.month" => "місяць",
        "rec.interval" => "інтервал",
        "rec.day_of_month" => "число місяця",
        "rec.end_after" => "завершити після",
        "rec.times" => "разів",
        "rec.end_by" => "по дату",
        "rec.date_hint" => "РРРР-ММ-ДД",
        "rec.show_raw" => "показати RRULE",
        "rec.hide_raw" => "сховати RRULE",
        "rec.raw_hint" => "вихідний рядок RRULE",
        "rec.clear" => "Очистити",
        "rec.preset.none" => "Немає",
        "rec.preset.monthly_nth" => "щомісяця в N-й день тижня",
        "rec.preset.yearly" => "щороку",
        "rec.freq.yearly" => "щорічно",
        "rec.freq.year" => "рік",
        "rec.every" => "Кожні",
        "rec.every_n_years" => "кожні {} р.",
        "rec.monthly.by_nth" => "N-й день тижня",
        "rec.monthly_on_nth" => "щомісяця: {} {}",
        "rec.nth.1" => "1-й",
        "rec.nth.2" => "2-й",
        "rec.nth.3" => "3-й",
        "rec.nth.4" => "4-й",
        "rec.nth.last" => "останній",
        "rec.ends" => "Закінчення",
        "rec.ends.never" => "Ніколи",
        "rec.ends.on_date" => "За датою",
        "rec.ends.after" => "Після N повторів",
        // 0.9.0: виключення окремої події серії (дії в панелі деталей)
        "rec.skip_this" => "Пропустити це",
        "rec.end_this_and_following" => "Завершити серію (це та наступні)",
        // 0.14.0: convert a one-off event into a recurring series
        "rec.make_recurring" => "Зробити повторюваним…",
        "rec.make_recurring.title" => "Повторення події",
        "rec.make_recurring.week_days" => "Дні тижня",
        "rec.make_recurring.confirm" => "Зробити повторюваним",
        "rec.make_recurring.cancel" => "Скасувати",
        "rec.make_one_off" => "Зробити одноразовим",
        "rec.make_one_off_title" => "Зупинити серію?",
        "rec.make_one_off_exdate_confirm" => "В цій серії є пропущені появи - при вимкненні повторення їх буде видалено. Продовжити?",
        // Calendar reminders editor (C4)
        "reminder_editor.open" => "Нагадування…",
        "reminder_editor.title" => "Нагадування календаря за замовчуванням",
        "reminder_editor.timed" => "Часові нагадування",
        "reminder_editor.all_day" => "Нагадування на весь день",
        "reminder_editor.add" => "Додати",
        "reminder_editor.remove" => "Видалити",
        "reminder_editor.staged" => "У черзі на синхронізацію",
        "reminder_editor.saved" => "Збережено",
        "reminder_editor.use_default" => "Використовувати нагадування календаря за замовчуванням",
        "reminder_editor.save" => "Зберегти",
        "reminder_editor.cancel" => "Скасувати",
        "reminder_editor.preview" => "Попередній перегляд: ",
        "reminder_editor.minutes" => "Хвилин до початку",
        "reminder_editor.method_popup" => "Спливаюче",
        "reminder_editor.method_email" => "Ел. пошта",
        // event detail conference actions (B5)
        "join.button" => "Приєднатися",
        "join.copy" => "Копіювати",
        "join.copied" => "Посилання скопійовано",
        "join.more" => "…",
        // Toast action labels (task B4: gcalendar_native::toast::action_label)
        "join.toast.meet" => "У Meet",
        "join.toast.teams" => "У Teams",
        "join.toast.zoom" => "У Zoom",
        "join.toast.webex" => "У Webex",
        "join.toast.slack" => "У Slack",
        "join.toast.jitsi" => "У Jitsi",
        "join.toast.whereby" => "У Whereby",
        "join.toast.gotomeeting" => "У GoTo",
        "join.toast.bluejeans" => "У BlueJeans",
        "join.toast.discord" => "У Discord",
        "join.toast.hangouts" => "У Hangouts",
        "join.toast.loop" => "У Loop",
        "join.toast.video" => "Приєднатися",
        "join.toast.snooze" => "Відкласти",
        "join.toast.open" => "Відкрити подію",
        "join.toast.goto" => "До календаря",
        // sidebar Up-Next card + mini-month (N24/N25)
        "sidebar.upnext" => "Далі",
        "sidebar.join" => "Приєднатися",
        // topbar chrome (task D4)
        "topbar.edit_title" => "Натисніть, щоб змінити заголовок",
        "topbar.views" => "Змінити вигляд",
        "topbar.density" => "Щільність",
        "topbar.tasks" => "Показати або сховати завдання",
        "topbar.settings" => "Налаштування",
        "topbar.conflicts" => "Конфлікти",
        // event-card badges (task D2)
        "card.live" => "Триває",
        "card.soon" => "Скоро",
        // Tray menu (D14)
        "tray.open" => "Відкрити",
        "tray.quick_add" => "Швидке додавання ({})",
        "tray.sync_now" => "Синхронізувати",
        "tray.quit" => "Вихід",
        "tray.tooltip_countdown" => "Далі: {} через {}",
        // common (task D17)
        "common.more_count" => "+{} ще",
        // detail drawer upgrade (task D10)
        "detail.view_full_details" => "Переглянути повні відомості",
        "detail.copy_link" => "Копіювати посилання",
        "detail.copied" => "Скопійовано",
        "detail.read_only_hint" => "Календар лише для читання — тут не можна змінити подію.",
        "detail.using_calendar_default" => "Використовуються значення календаря за замовчуванням",
        "detail.no_reminders" => "Немає нагадувань",
        "detail.rsvp_accepted" => "Прийнято",
        "detail.rsvp_declined" => "Відхилено",
        "detail.rsvp_tentative" => "Можливо",
        "detail.rsvp_needs_action" => "Потрібна відповідь",
        "detail.self_suffix" => "(ви)",
        "detail.organizer" => "Організатор",
        "detail.edit" => "Змінити",
        "detail.delete" => "Видалити",
        "detail.close" => "Закрити",
        // 0.10.0 duplicate action
        "event.duplicate" => "Дублювати",
        "event.duplicate_suffix" => "(копія)",
        // calendar delete confirm dialog (task D34)
        "calendars.delete_title" => "Видалити календар",
        "calendars.delete_confirm" => "Видалити «{}»? Цю дію не можна скасувати.",
        "calendars.delete_events_count.one" => "{} подію буде видалено",
        "calendars.delete_events_count.few" => "{} події буде видалено",
        "calendars.delete_events_count.many" => "{} подій буде видалено",
        "calendars.delete_events_count.other" => "{} події буде видалено",
        "calendars.delete_pending" => "{} змін у черзі — синхронізуйте їх перед видаленням календаря.",
        "calendars.delete_primary_blocked" => "Основний календар видалити не можна.",
        "calendars.delete_action" => "Видалити",
        "calendars.delete_cancel" => "Скасувати",
        // D33 — форма календаря (створення/редагування)
        "calendars.form_title" => "Налаштування календаря",
        "calendars.form_name" => "Назва",
        "calendars.form_name_placeholder" => "Назва календаря",
        "calendars.form_description" => "Опис",
        "calendars.form_description_placeholder" => "Для чого цей календар?",
        "calendars.form_color" => "Колір",
        "calendars.form_timezone" => "Часовий пояс",
        "calendars.form_save" => "Зберегти",
        "calendars.form_cancel" => "Скасувати",
        "calendars.form_created" => "Календар створено",
        "calendars.form_updated" => "Календар оновлено",
        "calendars.form_name_required" => "Введіть назву календаря",
        "calendars.form_local" => "Локальний",
        "calendars.form_google" => "Google",
        // Calendar ACL / sharing (roadmap 0.3) — the Share-calendar modal
        "calendar.share.menu" => "Спільний доступ до календаря…",
        "calendar.share.title" => "Спільний доступ до календаря",
        "calendar.share.local" => "Локальні календарі не можна відкрити для спільного доступу.",
        "calendar.share.loading" => "Завантаження списку доступу…",
        "calendar.share.people" => "Доступ мають ці люди",
        "calendar.share.empty" => "Поки що ніхто, крім вас, не має доступу.",
        "calendar.share.you" => "(ви)",
        "calendar.share.invite" => "Запросити людей",
        "calendar.share.email" => "Електронна пошта",
        "calendar.share.email_placeholder" => "name@example.com",
        "calendar.share.permission" => "Дозвіл",
        "calendar.share.role.none" => "Без доступу",
        "calendar.share.role.free_busy" => "Лише вільні/зайняті проміжки",
        "calendar.share.role.reader" => "Усі події",
        "calendar.share.role.writer" => "Редагування",
        "calendar.share.role.owner" => "Призначити власником",
        "calendar.share.add" => "Надати доступ",
        "calendar.share.revoke" => "Скасувати доступ",
        "calendar.share.invalid_email" => "Введіть коректну адресу електронної пошти",
        "calendar.share.granted" => "Спільний доступ оновлено",
        "calendar.share.revoked" => "Доступ скасовано",
        "calendar.share.auth" => "Сеанс завершився — підключіть цей акаунт повторно, щоб керувати спільним доступом.",
        "calendar.share.no_token" => "Цей акаунт не авторизований — увійдіть повторно, щоб керувати спільним доступом.",
        "calendar.share.failed" => "Google не вдалося оновити спільний доступ: {}",
        "calendar.share.network" => "Помилка мережі — спільний доступ не оновлено.",
        // sidebar rebuild (task D5)
        "sidebar.create" => "Створити",
        "sidebar.starts_in" => "Почнеться через {}",
        "sidebar.ends_in" => "Закінчиться через {}",
        "sidebar.no_upcoming" => "Найближчим часом подій немає",
        "sidebar.my_calendars" => "Мої календарі",
        "sidebar.add_calendar" => "Створити підкалендар",
        "sidebar.primary_badge" => "Основний",
        "sidebar.calendar_menu" => "Параметри календаря",
        "detail.event_moved" => "Подію переміщено",
        "detail.event_resized" => "Тривалість події змінено",
        "detail.event_deleted" => "Подію видалено",
        "common.undo" => "Скасувати",
        // N27 agenda scope / count / today-jump / empty card + N35 tasks empty
        "agenda.scope_21d" => "21 день",
        "agenda.scope_all" => "Усі (±5 років)",
        "agenda.count" => "{} подій",
        "agenda.today_jump" => "Сьогодні",
        "agenda.empty_21d" => "Немає подій в наступні 21 день",
        "agenda.empty_all" => "Немає подій в наступні 5 років",
        "agenda.empty_hint" => "Додайте подію через швидке додавання або розширте діапазон.",
        "agenda.open_quick_add" => "Відкрити швидке додавання",
        "tasks.empty" => "Немає завдань",
        // D11 tasks right rail (264px): the ☑/✕ toggle, the footer "Add task"
        // button, and the collapsed Completed section (disclosure + heading).
        "tasks.rail_toggle" => "Показати або сховати панель завдань",
        "tasks.rail_add" => "Додати завдання",
        "tasks.rail_show_completed" => "Показати виконані",
        "tasks.rail_completed" => "Виконані",
        "tasks.deleted_undo" => "Завдання видалено",
        "task.edit.hint" => "Редагувати",
        "task.edit.cancel" => "Скасувати",
        "task.edit.save" => "Зберегти",
        "task.edit.notes_ph" => "Нотатки",
        "task.edit.due_ph" => "Термін: 2026-12-31 або «завтра»",
        // D27 empty states: day/week grid centered message + popover
        // calendar dropdown empty line (the dd-empty fix). common.no_events
        // mirrors the top-level no_events for the namespaced grid message
        // (same pattern as pill.no_events next to no_events).
        "common.free_today" => "Сьогодні вільно",
        "common.no_events" => "Немає подій",
        "popover.no_calendars" => "Немає календарів",
        // Settings drawer (task D8)
        "settings.section_google" => "Обліковий запис Google",
        "settings.section_proxy" => "Мережевий проксі",
        "settings.proxy_label" => "Адреса проксі",
        "settings.proxy_hint" => "Направляйте синхронізацію Google через HTTP-проксі (http:// або https://). Залиште порожнім для прямого підключення.",
        "settings.proxy_invalid" => "Невірна адреса проксі. Використовуйте http:// або https:// (host:port).",
        "settings.connected_as" => "Увійшло як {}",
        "settings.last_synced" => "Остання синхронізація: {}",
        "settings.reconnect" => "Під'єднатися знову",
        "settings.connect" => "Під'єднати",
        "settings.disconnect" => "Від'єднати",
        "settings.expired_session" => "Сесія закінчилася",
        "settings.not_connected" => "Не під'єднано",
        "settings.section_appearance" => "Вигляд і мова",
        "settings.header_name" => "Назва заголовка",
        "settings.language" => "Мова",
        "settings.theme" => "Тема",
        "settings.theme_system" => "Системна",
        "settings.theme_light" => "Світла",
        "settings.theme_dark" => "Темна",
        "settings.theme.system" => "Системна",
        "settings.theme.light" => "Світла",
        "settings.theme.dark" => "Темна",
        "settings.animation" => "Анімація",
        "settings.animation_full" => "Повна",
        "settings.animation_minimal" => "Мінімальна",
        "settings.animation_off" => "Вимк",
        "settings.animation.full" => "Повна",
        "settings.animation.minimal" => "Мінімальна",
        "settings.animation.off" => "Вимк",
        "settings.presets" => "Кольорові пресети",
        "preset.Sunset" => "Захід сонця",
        "preset.Ocean" => "Океан",
        "preset.Forest" => "Ліс",
        "preset.Berry" => "Ягода",
        "colors.custom" => "Власний колір",
        "colors.add_custom" => "Додати власний колір",
        "settings.custom_colors" => "Власні кольори",
        "settings.custom_colors_empty" => "Власних кольорів ще немає",
        "settings.section_calendar" => "Календар",
        "settings.default_view" => "Подання за замовчуванням",
        "settings.week_starts" => "Тиждень починається з",
        "settings.week_start_monday" => "Понеділка",
        "settings.week_start_sunday" => "Неділі",
        "settings.week_start_saturday" => "Суботи",
        "settings.time_format" => "Формат часу",
        "settings.time_24h" => "24-годинний",
        "settings.time_12h" => "12-годинний",
        "settings.show_tasks_in_allday" => "Показувати завдання на смузі цілого дня",
        "settings.section_desktop" => "Робочий стіл Windows і сповіщення",
        "settings.autostart" => "Запускати разом із Windows",
        "settings.global_shortcut" => "Глобальна гаряча клавіша",
        "settings.snooze_minutes" => "Хвилин відкладення",
        "settings.daily_task_reminder" => "Щоденне нагадування про завдання",
        "reminders.enabled" => "Нагадування про події",
        "reminders.snoozed" => "Відкладено до {time}",
        "reminders.title_toast" => "Нагадування",
        "reminders.title_snoozed" => "Відкладені нагадування",
        "reminders.title_dismissed" => "Нагадування приховано",
        "settings.daily_task_time" => "Час нагадування",
        "settings.taskbar_widget" => "Віджет на панелі завдань",
        "settings.taskbar_placement" => "Розташування",
        "settings.placement_auto" => "Авто",
        "settings.placement_left_edge" => "Приому лівому краю",
        "settings.placement_before_tray" => "Перед областю сповіщень",
        "settings.placement_before_start" => "Перед кнопкою «Пуск»",
        "settings.host_status" => "Стан хоста",
        "settings.host_docked" => "У доці",
        "settings.host_floating" => "Плаваючий",
        "settings.host_disabled" => "Вимкнено",
        "settings.log_window_label" => "Вікно журналу синхронізації",
        "settings.log_window_hint" => "Показувати плаваючу панель із детальними рядками синхронізації та проблемами",
        "synclog.title" => "Журнал синхронізації",
        "synclog.recent" => "Останні",
        "synclog.issues" => "Проблеми",
        "synclog.empty" => "Рядків синхронізації ще немає — запустіть синхронізацію",
        "settings.test_toast" => "Тестове сповіщення",
        "settings.test_toast_sent" => "Надіслано",
        "settings.section_conflicts" => "Конфлікти синхронізації",
        "settings.no_conflicts" => "Немає відкритих конфліктів",
        "settings.section_sync_issues" => "Проблеми синхронізації",
        "settings.no_sync_issues" => "Немає проблем синхронізації",
        "settings.sync_issue_clear" => "Очистити запис проблеми",
        "settings.conflict_local" => "Локально",
        "settings.conflict_remote" => "Віддалено",
        "settings.section_storage" => "Сховище",
        // 0.5.3: backup & restore (settings-drawer section + path modal).
        "settings.section_backup" => "Резервне копіювання",
        "backup.export" => "Експорт даних…",
        "backup.restore" => "Відновлення даних…",
        "backup.title" => "Резервне копіювання",
        "backup.path_label" => "Шлях до файлу",
        "backup.export_hint" => "Зберігає всі таблиці як версіонований JSON-знімок.",
        "backup.restore_hint" => "Замінює всі локальні дані вмістом знімка.",
        "backup.confirm" => "Експорт",
        "backup.confirm_restore" => "Відновити",
        "backup.cancel" => "Скасувати",
        "backup.export_ok" => "Резервну копію збережено в {} (рядків: {})",
        "backup.restore_ok" => "Відновлено рядків: {} з {}",
        "backup.inspect_line" => "Версія {}, рядків: {}, невідомих таблиць: {}",
        "backup.corrupt" => "Цей файл не є коректною резервною копією gcalendar",
        "backup.version_mismatch" => "Цю резервну копію створено іншою версією застосунку",
        // Obsidian Phase 1 (ROADMAP-0.3): read-only vault connector.
        "obsidian.section" => "Obsidian",
        "obsidian.enable" => "Увімкнути сховище Obsidian",
        "obsidian.vault_path" => "Шлях до сховища",
        "obsidian.note_folder" => "Папка нотаток (необов’язково)",
        "obsidian.rescan" => "Пересканувати",
        "obsidian.badge" => "vault",
        "obsidian.daily_note" => "Щоденна нотатка",
        "obsidian.daily_note_missing" => "Немає щоденної нотатки на сьогодні",
        "obsidian.no_daily_notes" => "У сховищі не знайдено щоденних нотаток",
        "obsidian.scan_ok" => "Сховище підключено",
        "obsidian.err_no_path" => "Спочатку вкажіть шлях до сховища",
        "obsidian.err_not_found" => "Шлях не існує",
        "obsidian.err_not_dir" => "Шлях — не тека",
        "obsidian.err_not_vault" => "Це не сховище Obsidian — немає теки .obsidian",
        "obsidian.read_only" => "Лише читання — gcalendar ніколи не записує до сховища",
    }
}

/// Native (tray/taskbar/toast) strings reuse the same IDs — no drift.
fn native_extra(tag: &str, key: &str) -> Option<&'static str> {
    if key != "native.placeholder" {
        return None;
    }
    match tag {
        "ru" => Some("Название события или задачи"),
        "uk" => Some("Назва події або завдання"),
        "de" => Some("Titel des Termins oder der Aufgabe"),
        _ => Some("Event or task title"),
    }
}

/// Locale month / weekday names for the long date form (§5.7). Also used by
/// the P10 agenda date badge (the 1st-of-month label, "1 Dec" / "1 января").
pub fn month_name(tag: &str, m: u32) -> &'static str {
    const EN_M: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const RU_M: [&str; 12] = ["января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря"];
    const UK_M: [&str; 12] = ["січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня", "жовтня", "листопада", "грудня"];
    const DE_M: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let i = (m.clamp(1, 12) - 1) as usize;
    match tag {
        "ru" => RU_M[i],
        "uk" => UK_M[i],
        "de" => DE_M[i],
        _ => EN_M[i],
    }
}

/// Month title for the month-view header: capitalized month name + year
/// (en "December 2026", ru "Декабрь 2026", uk "Грудень 2026", de
/// "Dezember 2026"). Uses a nominative/capitalized list — NOT the genitive
/// forms of `month_name()` used inside the long date form. Month is clamped
/// to 1..=12.
pub fn format_month(tag: &str, year: i32, month: u32) -> String {
    const EN_CAP: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const RU_CAP: [&str; 12] = ["Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август", "Сентябрь", "Октябрь", "Ноябрь", "Декабрь"];
    const UK_CAP: [&str; 12] = ["Січень", "Лютий", "Березень", "Квітень", "Травень", "Червень", "Липень", "Серпень", "Вересень", "Жовтень", "Листопад", "Грудень"];
    const DE_CAP: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let i = (month.clamp(1, 12) - 1) as usize;
    let name = match tag {
        "ru" => RU_CAP[i],
        "uk" => UK_CAP[i],
        "de" => DE_CAP[i],
        _ => EN_CAP[i],
    };
    format!("{name} {year}")
}

/// Nominative month names for compact period titles (P40): English keeps the
/// short forms ("Nov"), ru/uk/de return capitalized nominative full names
/// ("Ноябрь", "Грудень", "November") — NOT the genitive forms of
/// `month_name()`. Month is clamped to 1..=12.
pub fn month_short_name(tag: &str, m: u32) -> &'static str {
    const EN_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    const RU_NOM: [&str; 12] = ["Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август", "Сентябрь", "Октябрь", "Ноябрь", "Декабрь"];
    const UK_NOM: [&str; 12] = ["Січень", "Лютий", "Березень", "Квітень", "Травень", "Червень", "Липень", "Серпень", "Вересень", "Жовтень", "Листопад", "Грудень"];
    const DE_NOM: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let i = (m.clamp(1, 12) - 1) as usize;
    match tag {
        "ru" => RU_NOM[i],
        "uk" => UK_NOM[i],
        "de" => DE_NOM[i],
        _ => EN_SHORT[i],
    }
}

/// Full nominative month name for a single-day period title (P40).
fn month_title_name(tag: &str, m: u32) -> &'static str {
    const EN_FULL: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    const RU_FULL: [&str; 12] = ["Январь", "Февраль", "Март", "Апрель", "Май", "Июнь", "Июль", "Август", "Сентябрь", "Октябрь", "Ноябрь", "Декабрь"];
    const UK_FULL: [&str; 12] = ["Січень", "Лютий", "Березень", "Квітень", "Травень", "Червень", "Липень", "Серпень", "Вересень", "Жовтень", "Листопад", "Грудень"];
    const DE_FULL: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    let i = (m.clamp(1, 12) - 1) as usize;
    match tag {
        "ru" => RU_FULL[i],
        "uk" => UK_FULL[i],
        "de" => DE_FULL[i],
        _ => EN_FULL[i],
    }
}

/// Day period title (P40): "<day> <nominative month> <year>".
pub fn period_title_for_day(tag: &str, d: NaiveDate) -> String {
    format!("{} {} {}", d.day(), month_title_name(tag, u32::from(d.month())), d.year())
}

/// Week period title (P40): same month -> month title; same year -> "Nov – Dec 2026";
/// cross-year -> "Dec 2026 – Jan 2027".
pub fn period_title_for_week(tag: &str, first: NaiveDate, last: NaiveDate) -> String {
    let (fy, fm) = (first.year(), u32::from(first.month()));
    let (ly, lm) = (last.year(), u32::from(last.month()));
    if fy == ly {
        if fm == lm {
            format_month(tag, fy, fm)
        } else {
            format!("{} – {} {}", month_short_name(tag, fm), month_short_name(tag, lm), fy)
        }
    } else {
        format!("{} {} – {} {}", month_short_name(tag, fm), fy, month_short_name(tag, lm), ly)
    }
}

/// Short weekday names per locale, shared by the long date form (§5.7) and
/// the time-grid / month headers (single ID source, no drift).
pub fn weekday_name(tag: &str, d: &NaiveDate) -> &'static str {
    const EN_W: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const RU_W: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
    const UK_W: [&str; 7] = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"];
    const DE_W: [&str; 7] = ["Mo", "Di", "Mi", "Do", "Fr", "Sa", "So"];
    let i = (d.weekday().num_days_from_monday()) as usize;
    match tag {
        "ru" => RU_W[i],
        "uk" => UK_W[i],
        "de" => DE_W[i],
        _ => EN_W[i],
    }
}

/// Long form: weekday + day + month name + year, then the time in the
/// locale's conventional clock (24 h for ru/uk/de, 12 h for en).
fn long_form(tag: &str, d: &DateTime<Utc>) -> String {
    let day = d.format("%d").to_string().trim_start_matches('0').to_string();
    let y = d.format("%Y").to_string();
    let month = month_name(tag, u32::from(d.month()));
    let wd = weekday_name(tag, &d.date_naive());
    if prefers_24h(tag) {
        format!("{wd}, {day} {month} {y}, {}", d.format("%H:%M"))
    } else {
        let h12 = d.format("%I").to_string().trim_start_matches('0').to_string();
        format!("{wd}, {day} {month} {y}, {h12}:{} {}", d.format("%M"), d.format("%p"))
    }
}

/// `de` catalog: complete (100% of the en key set). The fallback chain in
/// `tr()` still applies, but every en key has a German translation here.
fn de_overlay() -> HashMap<&'static str, &'static str> {
    cat! {
        "app.title" => "gcalendar",
        "view.month" => "Monat",
        "view.week" => "Woche",
        "view.day" => "Tag",
        "view.agenda" => "Agenda",
        "today" => "Heute",
        "all_accounts" => "Alle Konten",
        "accounts" => "Konten",
        "add_account" => "Konto hinzufügen",
        "remove_account" => "Konto entfernen",
        "default_account" => "Standardkonto",
        "panel.calendars" => "Kalender",
        "events" => "Termine",
        "tasks" => "Aufgaben",
        "up_next" => "Als Nächstes",
        "no_events" => "Keine Termine",
        "pill.up_next" => "Als Nächstes",
        "pill.ends_in" => "in {} Min.",
        "pill.no_events" => "Keine Termine",
        "popover.agenda" => "Agenda",
        "popover.type_to_add" => "Quick hinzufügen",
        "popover.open_app" => "App öffnen",
        "popover.quit" => "Beenden",
        "popover.title" => "Als Nächstes",
        "popover.next_event" => "Nächster Termin",
        "popover.upcoming_list" => "Nächste Termine",
        "popover.scope_upcoming" => "Bevorstehend",
        "popover.scope_all" => "Alle",
        "popover.overlap_badge" => "{} aktiv",
        "popover.today_jump" => "Heute",
        "popover.tomorrow" => "Morgen",
        "popover.yesterday" => "Gestern",
        "popover.go_to_event" => "Termin öffnen",
        "popover.go_to_place" => "Zu {}",
        "popover.join_platform" => "{} beitreten",
        "popover.all_empty" => "Keine Termine in den ausgewählten Kalendern.",
        "popover.quick_add_placeholder" => "Termin- oder Aufgabentitel eingeben und Enter drücken…",
        "popover.next_step" => "Weiter",
        "popover.snooze_btn" => "{} Min. später",
        "popover.focused_badge" => "Aus Benachrichtigung",
        "popover.no_upcoming" => "Heute und morgen keine Termine.",
        "popover.starts_in" => "Beginnt in {}",
        "popover.ends_in" => "Endet in {}",
        "popover.untitled" => "(Ohne Titel)",
        "popover.back" => "Zurück",
        "popover.save" => "Speichern",
        "popover.close" => "Schließen",
        "popover.clear_date" => "Datum löschen",
        "popover.target_calendar" => "Zielkalender",
        "popover.task_list" => "Aufgabenliste",
        "popover.task_due" => "Fälligkeitsdatum (optional)",
        "popover.task_notes" => "Aufgabennotizen (optional)",
        "popover.location_placeholder" => "Ort (optional)",
        "popover.save_failed" => "Speichern fehlgeschlagen",
        "join" => "Beitreten",
        "preview.remind" => "Erinnern",
        "snooze" => "Schieben",
        "location" => "Ort",
        "open_map" => "In Google Maps öffnen",
        "conflict.title" => "Konflikt erkannt",
        "conflict.restore" => "Lokales wiederherstellen",
        "conflict.keep_remote" => "Remote-Version behalten",
        "conflict.dismiss" => "Verwerfen",
        "conflict.restore_local" => "Lokales wiederherstellen",
        "conflict.resolve_all" => "Alle lösen (Remote behalten)",
        "conflict.empty" => "Keine offenen Konflikte",
        "conflict.expires" => "abgelaufen",
        "settings" => "Einstellungen",
        "quit" => "Beenden",
        "minutes_short" => "Min.",
        "hours_short" => "Std.",
        "days_short" => "T.",
        "weeks_short" => "W.",
        "panel.shortcuts" => "Tastenkürzel",
        "panel.sync" => "Synchronisierung",
        "panel.operate" => "Bedienung",
        "panel.theme" => "Thema",
        "panel.sidebar" => "Seitenleiste",
        "nav.prev" => "Zurück",
        "sync_now" => "Jetzt synchronisieren",
        "sync.pending" => "{} ausstehende Änderung(en)",
        "sync.offline" => "Offline — Änderungen lokal gespeichert",
        "sync.error" => "Synchronisationsfehler",
        "sync.reauth" => "Konto muss neu autorisiert werden",
        "quickadd" => "Schnell hinzufügen",
        "quickadd.time" => "Termin",
        "quickadd.all_day" => "Ganztägig",
        "search.jump_to" => "Zu {0} springen",
        "palette.actions" => "Aktionen",
        "palette.action.new_event" => "Neues Ereignis",
        "palette.action.quick_add" => "Schnell hinzufügen",
        "palette.action.cycle_theme" => "Erscheinungsbild",
        "palette.action.toggle_density" => "Dichte",
        "palette.action.cycle_animation" => "Animation",
        "palette.action.cycle_language" => "Sprache",
        "palette.action.sync" => "Jetzt synchronisieren",
        "palette.density.compact" => "Kompakt",
        "palette.density.comfortable" => "Normal",
        "quickadd.task" => "Aufgabe",
        // Quick-Add standalone window (task D16): 2-step create card
        "quickadd.title" => "Schnell hinzufügen",
        "quickadd.placeholder" => "Termin- oder Aufgabentitel eingeben und Enter drücken…",
        "quickadd.hint_enter" => "Enter zum Speichern",
        "quickadd.hint_esc" => "Esc zum Schließen",
        "quickadd.hint_back" => "Esc zum Zurückgehen",
        "quickadd.submit" => "Termin erstellen",
        "quickadd.submit_task" => "Aufgabe erstellen",
        "quickadd.step_next" => "Weiter",
        "quickadd.target_calendar" => "Zielkalender",
        "quickadd.target_task_list" => "Aufgabenliste",
        "quickadd.task_due_optional" => "Fälligkeitsdatum (optional)",
        "quickadd.task_notes" => "Aufgabennotizen (optional)",
        "quickadd.clear_date" => "Datum löschen",
        "quickadd.location_placeholder" => "Ort (optional)",
        "quickadd.availability" => "Verfügbarkeit",
        "quickadd.calendar" => "Kalender",
        "quickadd.calendar_settings" => "Kalendereinstellungen",
        "quickadd.color" => "Farbe",
        "quickadd.default_title" => "Neuer Termin",
        "quickadd.default_task_title" => "Neue Aufgabe",
        "quickadd.description" => "Beschreibung",
        "quickadd.guests" => "Gäste",
        "quickadd.guests.add" => "Gäste hinzufügen",
        "quickadd.guests.count" => "{} Gäste",
        "quickadd.guests.pending_until_online" => "Wartet, bis online",
        "quickadd.location" => "Ort",
        "quickadd.meet" => "Videotelefonie",
        "quickadd.meet.offline" => "Offline",
        "quickadd.meet.video_call" => "Videotelefonie",
        "quickadd.more_options" => "Weitere Optionen",
        "quickadd.reminders" => "Erinnerungen",
        "quickadd.reminders.custom" => "Eigene Erinnerungen",
        "quickadd.reminders.use_default" => "Kalenderstandard verwenden",
        "quickadd.save" => "Speichern",
        "quickadd.schedule" => "Zeitplan",
        "quickadd.schedule.recurrence" => "Wiederholen",
        "quickadd.schedule.recurrence_hint" => "z. B. alle 2 Wochen, jeden Montag um 9",
        "quickadd.schedule.summary" => "Zeitplan",
        "quickadd.schedule.timezone" => "Zeitzone",
        // 0.5.1 event templates (Quick Add schedule row)
        "templates.title" => "Vorlagen",
        "templates.save" => "Als Vorlage speichern",
        "templates.apply" => "Anwenden",
        "templates.empty" => "Noch keine Vorlagen",
        "templates.name_prompt" => "Name der Vorlage",
        "templates.delete" => "Löschen",
        // 0.13.0 sicheres Löschen (Vorlage + Serie) + Termin als Vorlage speichern
        "templates.delete_title" => "Vorlage löschen",
        "templates.delete_confirm" => "Vorlage „{}“ löschen? Dies kann nicht rückgängig gemacht werden.",
        "templates.saved" => "Als Vorlage gespeichert",
        "templates.save_event" => "Termin als Vorlage speichern",
        "events.delete_series_title" => "Wiederkehrende Serie löschen",
        "events.delete_series_confirm" => "„{}“ löschen? Die gesamte wiederkehrende Serie wird entfernt, nicht nur dieser Termin.",
        "events.delete_series_action" => "Serie löschen",
        // 0.15.0 Undo-Toast für das sichere Löschen (Vorlage und Serie)
        "templates.deleted_undo" => "Vorlage gelöscht",
        "events.series_deleted_undo" => "Wiederkehrende Serie gelöscht",
        "quickadd.title_placeholder" => "Titel hinzufügen",
        "quickadd.visibility" => "Sichtbarkeit",
        "search" => "Suche",
        "nav.next" => "Weiter",
        "search.hint" => "Suchbegriffe eingeben",
        "search.empty" => "Keine Ereignisse gefunden",
        "search.no_results" => "Keine Treffer für Ihre Suche",
        "rrule.scope" => "dieser / dieser und folgende / alle",
        "reminder.email" => "E-Mail",
        "reminder.popup" => "Pop-up",
        "editor.summary" => "Titel",
        "quickadd.enter" => "Enter",
        "login.needs_creds" => "für die Anmeldung werden GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET in der Umgebung benötigt",
        "login.waiting" => "warte auf die Google-Anmeldung…",
        "login.timeout" => "Anmeldung abgelaufen oder abgebrochen",
        "login.csrf" => "state-Nichtübereinstimmung (erwartet {}, erhalten {}) — möglicher CSRF, bitte erneut anmelden",
        "login.exchange_failed" => "Tokenaustausch fehlgeschlagen: {}",
        "login.access_denied" => "Google hat die Anmeldung abgelehnt (access_denied). 1) Bei einem Zustimmungsbildschirm im Teststatus müssen Sie das angemeldete Konto als Testnutzer hinzufügen: Google Cloud Console → APIs und Dienste → OAuth-Zustimmungsbildschirm → autorisierte Nutzer (Testnutzer). 2) Bei Arbeitsplatz-Konten (Workspace bzw. Organisationsdomänen) kann der Administrator nicht geprüfte Anwendungen sperren — bitten Sie den Administrator, die Anwendung freizugeben, oder stellen Sie den Zustimmungsbildschirm auf „Internal“ um bzw. schließen Sie die Google-Verifizierung („External“) ab. 3) Melden Sie sich danach erneut an.",
        "login.oauth_error" => "Google hat die Anmeldeanfrage abgelehnt ({}). Prüfen Sie die Redirect-URIs des OAuth-Client (Desktop-App, http://localhost) in der Google Cloud Console und melden Sie sich erneut an.",
        "login.userinfo_failed" => "anmeldeprofil konnte nicht aufgelöst werden: {}",
        "login.store_busy" => "Anmeldung ok, aber Speicher ist beschäftigt: {}",
        "login.keyring_failed" => "Angemeldet als {}, aber die Tokens konnten nicht im OS-Schlüsselbund gespeichert werden — bitte erneut anmelden",
        "login.ok" => "angemeldet {}",
        "login.no_db" => "keine Datenbank",
        "login.no_port" => "kein freier Loopback-Port",
        "shortcut.quick_add" => "Schnell hinzufügen",
        "shortcut.search" => "Suchen",
        "shortcut.search_hint" => "Suchen (Ctrl+K)",
        "shortcut.create" => "Termin erstellen",
        "shortcut.view_day" => "Tagesansicht",
        "shortcut.view_week" => "Wochenansicht",
        "shortcut.view_month" => "Monatsansicht",
        "shortcut.view_agenda" => "Agenda-Ansicht",
        "shortcut.today" => "Heute",
        "shortcut.toggle_sidebar" => "Seitenleiste umschalten",
        "shortcut.sync_now" => "Jetzt synchronisieren",
        "shortcut.dismiss" => "Schließen",
        "shortcut.popover_hotkey" => "Popover-Tastenkürzel (global)",
        "shortcut.saved" => "Tastenkürzel gespeichert",
        "period.agenda" => "{} +{} T.",
        "status.line" => "{} | Abruf {} s | Drosselung {} s | Backoff {} | Outbox {} | Konflikte {} ({} T.) | Raster {}′ | Agenda {} T. | Zeitzone {} | Taskleiste {} | Richtlinie {} | Farben {}",
        "status.taskbar.on" => "ein",
        "status.taskbar.off" => "aus",
        "status.snoozed" => "{} (+{} Min.)",
        "policy.incremental" => "inkrementell",
        "policy.manual" => "manuell",
        "sync.syncing" => "Synchronisiere…",
        "sync.done" => "synchronisiert {} ({})",
        "sync.failed" => "Fehler: {}",
        "sync.partial" => "synchronisiert {} mit Warnungen: {}",
        "sync.issues" => "Sync-Probleme",
        "sync.db_error" => "Fehler im Synchronisierungsspeicher: {}",
        "sync.runtime_error" => "Laufzeitfehler der Synchronisierung: {}",
        "sync.revoked" => "Zugriff widerrufen",
        "detail.snap_motion" => "Raster {} Min. · Bewegung {}",
        "motion.full" => "voll",
        "motion.minimal" => "minimal",
        "motion.reduced" => "reduziert",
        "motion.off" => "aus",
        "conflict.reason.both" => "beide Seiten haben sich seit dem letzten Abruf geändert",
        "validation.summary" => "Titel ist erforderlich",
        "validation.end_before_start" => "Ende darf nicht vor Beginn liegen",
        "validation.reminders_max" => "höchstens 5 Erinnerungen pro Termin",
        "validation.reminder_amount" => "Erinnerungswert muss zwischen 0..=40320 Minuten liegen",
        "validation.color" => "color_id muss innerhalb der 11-Farben-Google-Palette liegen",
        // command errors surfaced by the Tauri shell
        "err.no_port" => "kein freier Loopback-Port",
        "err.userinfo_failed" => "Das angemeldete Profil konnte nicht aufgelöst werden",
        "err.id_required" => "ID ist erforderlich",
        "err.no_conflict" => "Konflikt nicht gefunden",
        "err.no_account" => "Konto nicht gefunden",
        "err.not_directory" => "Kein Verzeichnis: {}",
        "err.event_not_found" => "Termin nicht gefunden",
        "err.network" => "Netzwerkfehler: {}",
        "palette.tasks" => "offene Aufgaben",
        // 0.4.0 advanced search: filter chips + saved searches
        "search.filter.range7d" => "7 T.",
        "search.filter.range30d" => "30 T.",
        "search.filter.all" => "Alle",
        "search.filter.calendar" => "Kalender",
        "search.filter.calendar_all" => "Alle Kalender",
        "search.filter.color" => "Farbe",
        "search.filter.color_all" => "Alle Farben",
        "search.saved.title" => "Gespeichert",
        "search.saved.save" => "Speichern",
        "search.saved.list" => "Gespeicherte Suchen",
        "search.saved.delete" => "Gespeicherte Suche löschen",
        "search.saved.empty" => "Keine gespeicherten Suchen",
        "search.saved.need_query" => "Gib eine Suchanfrage ein, um sie zu speichern",
        "create.drag_hint" => "Ziehen im Raster, um einen Termin zu erstellen",
        "create.created" => "Termin erstellt",
        // drag-to-reschedule + edge-resize on the week/day time grid (B11)
        "grid.moved" => "Termin verschoben",
        "grid.resized" => "Dauer des Termins geändert",
        "grid.cannot_move_recurring" =>
            "Wiederkehrende Termine können im Raster nicht verschoben werden",
        "grid.moved_calendar" => "Termin verschoben nach Kalender „{}“",
        // demo → Google migration (B12)
        "migration.open" => "Demodaten prüfen",
        "migration.title" => "Demodaten zu Google verschieben?",
        "migration.description" => "Behalten Sie die Demodaten und reihen Sie sie für die Google-Synchronisierung ein, oder entfernen Sie sie endgültig.",
        "migration.counts" => "{} Demo-Termine · {} Demo-Aufgaben",
        "migration.promote" => "Für Google übernehmen",
        "migration.discard" => "Demodaten verwerfen",
        "migration.confirm_promote" => "{} Termine und {} Aufgaben für die Google-Synchronisierung einreihen? Ihre Kalender werden zu lokalen Kalendern.",
        "migration.confirm_discard" => "{} Demo-Termine und {} Demo-Aufgaben einschließlich ihrer Aufgabenlisten und Kalender endgültig löschen? Dies kann nicht rückgängig gemacht werden.",
        "migration.confirm" => "Bestätigen",
        "migration.cancel" => "Zurück",
        "migration.later" => "Nicht jetzt",
        "migration.busy" => "Demodaten werden migriert…",
        "migration.promoted" => "{} Demo-Datensätze für die Google-Synchronisierung übernommen.",
        "migration.discarded" => "{} Demo-Datensätze verworfen.",
        "migration.noop" => "Keine Demo-Datensätze zu migrieren.",
        "migration.failed" => "Demo-Migration fehlgeschlagen: {}",
        "migration.close" => "Schließen",
        "storage.title" => "Wo soll gcalendar Ihre Daten speichern?",
        "storage.option.global" => "Programm Daten (alle Benutzer)",
        "storage.option.user" => "Benutzer Daten",
        "storage.option.portable" => "Neben der App",
        "storage.desc.global" => "Für alle Windows-Benutzer: {}",
        "storage.desc.user" => "Nur für Ihr Windows-Konto: {}",
        "storage.desc.portable" => "Unterordner neben gcalendar.exe — praktisch für einen USB-Stick: {}",
        "storage.confirm" => "Diesen Ort verwenden",
        "storage.cancel" => "Abbrechen",
        "storage.current" => "Datenordner: {}",
        "storage.change" => "Ändern…",
        "storage.moved" => "Daten verschoben nach {}",
        "storage.move_failed" => "Datenordner konnte nicht verschoben werden: {}",
        "storage.note" => "Kalenderdaten bleiben in diesem Ordner; Anmelde-Tokens bleiben immer im Betriebssystem-Schlüsselbund.",
        "storage.warning" => "Der gewählte Ordner ist nicht beschreibbar: {}",
        "response.accepted" => "angenommen",
        "response.declined" => "abgelehnt",
        "response.tentative" => "vielleicht",
        "response.needs_action" => "noch keine Antwort",
        // task due badges + snooze (agenda / Tasks sidebar)
        "task.due_today" => "Heute fällig",
        "task.overdue" => "Überfällig seit {} T",
        "task.snooze" => "Schieben",
        "task.snoozed" => "Verschoben auf {}",
        // Google palette colour names (11) — accessible names for the swatches
        "color.1" => "Tomate",
        "color.2" => "Flamingo",
        "color.3" => "Mandarine",
        "color.4" => "Banane",
        "color.5" => "Salbei",
        "color.6" => "Basilikum",
        "color.7" => "Pfau",
        "color.8" => "Blaubeere",
        "color.9" => "Lavendel",
        "color.10" => "Traube",
        "color.11" => "Graphit",
        // OAuth client-credentials wizard (task B7)
        "oauth.title" => "Google-API-Zugangsdaten",
        "oauth.client_id" => "Client-ID",
        "oauth.client_secret" => "Client-Secret",
        "oauth.save" => "Speichern",
        "oauth.saved" => "Client-Zugangsdaten im Schlüsselbund gespeichert",
        "oauth.from_env" => "Es werden die Umgebungsvariablen GOOGLE_CLIENT_ID / GOOGLE_CLIENT_SECRET verwendet — im Schlüsselbund ist noch nichts gespeichert.",
        "oauth.preview" => "Gespeicherte Zugangsdaten",
        "oauth.test" => "Testen",
        "oauth.test_ok" => "Google hat diesen Client akzeptiert (der Platzhalter-Code wurde wie erwartet abgelehnt)",
        "oauth.test_failed" => "Google hat diese Zugangsdaten abgelehnt: {}",
        "oauth.missing" => "Noch keine Client-Zugangsdaten gespeichert. Geben Sie die OAuth-Client-ID und das Client-Secret aus der Google Cloud Console ein (APIs & Dienste → Anmeldedaten); sie bleiben im OS-Schlüsselbund, nie in der Datenbank.",
        "oauth.save_failed" => "Die Zugangsdaten konnten nicht im Schlüsselbund gespeichert werden: {}",
        // OAuth wizard 3-step layout (task D28)
        "oauth.step1_title" => "Projekt erstellen und APIs aktivieren",
        "oauth.step2_title" => "OAuth-Client erstellen (Desktop-App)",
        "oauth.step3_title" => "Client-ID und Secret eingeben",
        "oauth.open_console" => "Google Cloud Console öffnen",
        "oauth.saved_credentials_notice" => "Die Client-Zugangsdaten sind bereits im Schlüsselbund gespeichert — Sie können sich direkt verbinden oder sie ersetzen.",
        "oauth.start_connect" => "Verbinden",
        "oauth.connecting" => "Warten auf die Google-Bestätigung im Browser…",
        "oauth.connected" => "Verbunden!",
        // iCal (.ics) Export/Import
        "ics.export" => ".ics exportieren",
        "ics.title" => ".ics importieren",
        "ics.path_hint" => "Pfad zu einer .ics-Datei",
        "ics.cancel" => "Abbrechen",
        "ics.path_required" => "Bitte einen Pfad zu einer .ics-Datei angeben",
        "ics.parse_error" => "Keine gültige .ics-Datei: {}",
        "ics.no_events" => "keine Termine in der Datei",
        "ics.imported" => "{} importiert",
        "ics.skipped" => "{} übersprungen",
        "ics.failed" => "{} fehlgeschlagen",
        "ics.export_range" => "Aktuellen Zeitraum (.ics) exportieren",
        "ics.import" => ".ics importieren…",
        "ics.import_ok" => "{} Termine importiert",
        "ics.import_failed" => "Import fehlgeschlagen: {}",
        "ics.warnings" => "{} Zeilen übersprungen",
        // NL quick-add parser receipt (crates/core/src/nlp.rs)
        "nlp.receipt.when" => "{} – {}",
        "nlp.receipt.all_day" => "ganztägig",
        "nlp.receipt.repeats" => "wiederholt {}",
        "nlp.receipt.calendar" => "Kalender: {}",
        "nlp.receipt.location" => "Ort: {}",
        "nlp.recur.daily" => "täglich",
        "nlp.recur.weekly" => "wöchentlich",
        "nlp.recur.weekly_on" => "wöchentlich, {}",
        "nlp.recur.count" => "× {}",
        "nlp.low_hint" => "kein Datum und keine Zeit gefunden — der ganze Text wird der Titel",
        "nlp.warn.range_swapped" => "Ende vor Beginn — vertauscht",
        "nlp.warn.multi_tag" => "nur der erste #Tag wird verwendet",
        "nlp.warn.tz_fallback" => "unbekannte Zeitzone — UTC wird verwendet",
        // Recurrence builder + human description (task B6)
        "rec.label" => "Wiederholung",
        "rec.freq.daily" => "täglich",
        "rec.freq.weekly" => "wöchentlich",
        "rec.freq.monthly" => "monatlich",
        "rec.every_n_days" => "alle {} Tage",
        "rec.every_n_weeks" => "alle {} Wochen",
        "rec.every_n_months" => "alle {} Monate",
        "rec.byday.on" => ", {}",
        "rec.and" => "und",
        "rec.monthly_on_day" => "monatlich am {}.",
        "rec.count_times" => " × {}",
        "rec.until_date" => " bis {}",
        "rec.exceptions" => "{} Ausnahmen",
        "rec.added_dates" => "{} Zusatztermine",
        "rec.unsupported" => "Nicht unterstützte Token: {}",
        "rec.preset.daily" => "jeden Tag",
        "rec.preset.weekly" => "jede Woche",
        "rec.preset.every_2_weeks" => "alle 2 Wochen",
        "rec.preset.monthly" => "jeden Monat",
        "rec.preset.monthly_day_1" => "monatlich am 1. Tag",
        "rec.preset.weekdays" => "Wochentage",
        "rec.custom" => "Benutzerdefiniert",
        "rec.freq.day" => "Tag",
        "rec.freq.week" => "Woche",
        "rec.freq.month" => "Monat",
        "rec.interval" => "Intervall",
        "rec.day_of_month" => "Tag im Monat",
        "rec.end_after" => "Ende nach",
        "rec.times" => "Mal",
        "rec.end_by" => "Ende am",
        "rec.date_hint" => "JJJJ-MM-TT",
        "rec.show_raw" => "RRULE anzeigen",
        "rec.hide_raw" => "RRULE verbergen",
        "rec.raw_hint" => "Rohe RRULE-Zeichenkette",
        "rec.clear" => "Entfernen",
        "rec.preset.none" => "Keine",
        "rec.preset.monthly_nth" => "monatlich am N-ten Wochentag",
        "rec.preset.yearly" => "jedes Jahr",
        "rec.freq.yearly" => "jährlich",
        "rec.freq.year" => "Jahr",
        "rec.every" => "Alle",
        "rec.every_n_years" => "alle {} Jahre",
        "rec.monthly.by_nth" => "N-ter Wochentag",
        "rec.monthly_on_nth" => "monatlich am {} {}",
        "rec.nth.1" => "1.",
        "rec.nth.2" => "2.",
        "rec.nth.3" => "3.",
        "rec.nth.4" => "4.",
        "rec.nth.last" => "letzten",
        "rec.ends" => "Endet",
        "rec.ends.never" => "Nie",
        "rec.ends.on_date" => "Am Datum",
        "rec.ends.after" => "Nach N Wiederholungen",
        // 0.9.0: Einzeltermine einer Serie (Aktionen im Detail-Panel)
        "rec.skip_this" => "Diesen Termin überspringen",
        "rec.end_this_and_following" => "Wiederkehrend beenden (diesen und folgende)",
        // 0.14.0: convert a one-off event into a recurring series
        "rec.make_recurring" => "Wiederholbar machen…",
        "rec.make_recurring.title" => "Termin wiederholen",
        "rec.make_recurring.week_days" => "Wochentage",
        "rec.make_recurring.confirm" => "Wiederholbar machen",
        "rec.make_recurring.cancel" => "Abbrechen",
        "rec.make_one_off" => "Nur einmalig",
        "rec.make_one_off_title" => "Serie stoppen?",
        "rec.make_one_off_exdate_confirm" => "Bei dieser Serie wurden Wiederholungen übersprungen. Die Wiederholung aufzuheben entfernt sie. Fortfahren?",
        // Calendar reminders editor (C4)
        "reminder_editor.open" => "Erinnerungen…",
        "reminder_editor.title" => "Standard-Erinnerungen des Kalenders",
        "reminder_editor.timed" => "Zeitgesteuerte Erinnerungen",
        "reminder_editor.all_day" => "Ganztägige Erinnerungen",
        "reminder_editor.add" => "Hinzufügen",
        "reminder_editor.remove" => "Entfernen",
        "reminder_editor.staged" => "Vorgemerkt (wartet auf Sync)",
        "reminder_editor.saved" => "Gespeichert",
        "reminder_editor.use_default" => "Standard-Erinnerungen des Kalenders verwenden",
        "reminder_editor.save" => "Speichern",
        "reminder_editor.cancel" => "Abbrechen",
        "reminder_editor.preview" => "Vorschau: ",
        "reminder_editor.minutes" => "Minuten vor Beginn",
        "reminder_editor.method_popup" => "Pop-up",
        "reminder_editor.method_email" => "E-Mail",
        // event detail conference actions (B5)
        "join.button" => "Beitreten",
        "join.copy" => "Kopieren",
        "join.copied" => "Link kopiert",
        "join.more" => "…",
        // Toast action labels (task B4: gcalendar_native::toast::action_label).
        // The per-provider join values intentionally share one verb: the
        // provider is already visible in the toast title, and "X beitreten"
        // would exceed the ~14-char toast button budget for most providers.
        "join.toast.meet" => "Beitreten",
        "join.toast.teams" => "Beitreten",
        "join.toast.zoom" => "Beitreten",
        "join.toast.webex" => "Beitreten",
        "join.toast.slack" => "Beitreten",
        "join.toast.jitsi" => "Beitreten",
        "join.toast.whereby" => "Beitreten",
        "join.toast.gotomeeting" => "Beitreten",
        "join.toast.bluejeans" => "Beitreten",
        "join.toast.discord" => "Beitreten",
        "join.toast.hangouts" => "Beitreten",
        "join.toast.loop" => "Beitreten",
        "join.toast.video" => "Beitreten",
        "join.toast.snooze" => "Schieben",
        "join.toast.open" => "Termin öffnen",
        "join.toast.goto" => "Zum Kalender",
        // sidebar Up-Next card + mini-month (N24/N25)
        "sidebar.upnext" => "Als Nächstes",
        "sidebar.join" => "Beitreten",
        // topbar chrome (task D4)
        "topbar.edit_title" => "Zum Bearbeiten des Titels klicken",
        "topbar.views" => "Ansicht wechseln",
        "topbar.density" => "Dichteschema umschalten",
        "topbar.tasks" => "Aufgaben umschalten",
        "topbar.settings" => "Einstellungen",
        "topbar.conflicts" => "Konflikte",
        // event-card badges (task D2)
        "card.live" => "Jetzt",
        "card.soon" => "Gleich",
        // Tray menu (D14)
        "tray.open" => "Öffnen",
        "tray.quick_add" => "Schnell hinzufügen ({})",
        "tray.sync_now" => "Jetzt synchronisieren",
        "tray.quit" => "Beenden",
        "tray.tooltip_countdown" => "Nächstes: {} in {}",
        // common (task D17)
        "common.more_count" => "+{} weitere",
        // detail drawer upgrade (task D10)
        "detail.view_full_details" => "Volle Details anzeigen",
        "detail.copy_link" => "Link kopieren",
        "detail.copied" => "Kopiert",
        "detail.read_only_hint" => "Schreibgeschützter Kalender — dieser Termin kann hier nicht geändert werden.",
        "detail.using_calendar_default" => "Standardwerte des Kalenders werden verwendet",
        "detail.no_reminders" => "Keine Erinnerungen",
        "detail.rsvp_accepted" => "Angenommen",
        "detail.rsvp_declined" => "Abgelehnt",
        "detail.rsvp_tentative" => "Vielleicht",
        "detail.rsvp_needs_action" => "Antwort nötig",
        "detail.self_suffix" => "(du)",
        "detail.organizer" => "Organisator",
        "detail.edit" => "Bearbeiten",
        "detail.delete" => "Löschen",
        "detail.close" => "Schließen",
        // 0.10.0 duplicate action
        "event.duplicate" => "Duplizieren",
        "event.duplicate_suffix" => "(Kopie)",
        // calendar delete confirm dialog (task D34)
        "calendars.delete_title" => "Kalender löschen",
        "calendars.delete_confirm" => "„{}“ löschen? Dies kann nicht rückgängig gemacht werden.",
        "calendars.delete_events_count.one" => "{} Termin wird gelöscht",
        "calendars.delete_events_count.few" => "{} Termine werden gelöscht",
        "calendars.delete_events_count.many" => "{} Termine werden gelöscht",
        "calendars.delete_events_count.other" => "{} Termine werden gelöscht",
        "calendars.delete_pending" => "{} ausstehende Änderung(en) müssen synchronisiert werden, bevor dieser Kalender gelöscht werden kann.",
        "calendars.delete_primary_blocked" => "Der Hauptkalender kann nicht gelöscht werden.",
        "calendars.delete_action" => "Löschen",
        "calendars.delete_cancel" => "Abbrechen",
        // D33 — Kalender-Formular (Anlegen/Bearbeiten)
        "calendars.form_title" => "Kalendareinstellungen",
        "calendars.form_name" => "Name",
        "calendars.form_name_placeholder" => "Kalendername",
        "calendars.form_description" => "Beschreibung",
        "calendars.form_description_placeholder" => "Wofür ist dieser Kalender?",
        "calendars.form_color" => "Farbe",
        "calendars.form_timezone" => "Zeitzone",
        "calendars.form_save" => "Speichern",
        "calendars.form_cancel" => "Abbrechen",
        "calendars.form_created" => "Kalender erstellt",
        "calendars.form_updated" => "Kalender aktualisiert",
        "calendars.form_name_required" => "Kalendernamen eingeben",
        "calendars.form_local" => "Lokal",
        "calendars.form_google" => "Google",
        // Calendar ACL / sharing (roadmap 0.3) — the Share-calendar modal
        "calendar.share.menu" => "Kalender freigeben…",
        "calendar.share.title" => "Kalender freigeben",
        "calendar.share.local" => "Lokale Kalender können nicht freigegeben werden.",
        "calendar.share.loading" => "Zugriffsliste wird geladen…",
        "calendar.share.people" => "Personen mit Zugriff",
        "calendar.share.empty" => "Noch hat niemand außer Ihnen Zugriff.",
        "calendar.share.you" => "(Sie)",
        "calendar.share.invite" => "Personen einladen",
        "calendar.share.email" => "E-Mail-Adresse",
        "calendar.share.email_placeholder" => "name@example.com",
        "calendar.share.permission" => "Berechtigung",
        "calendar.share.role.none" => "Kein Zugriff",
        "calendar.share.role.free_busy" => "Nur Free/Busy anzeigen",
        "calendar.share.role.reader" => "Alle Termine anzeigen",
        "calendar.share.role.writer" => "Bearbeiten",
        "calendar.share.role.owner" => "Zum Owner machen",
        "calendar.share.add" => "Freigeben",
        "calendar.share.revoke" => "Zugriff entziehen",
        "calendar.share.invalid_email" => "Geben Sie eine gültige E-Mail-Adresse ein",
        "calendar.share.granted" => "Freigabe aktualisiert",
        "calendar.share.revoked" => "Zugriff entzogen",
        "calendar.share.auth" => "Ihre Sitzung ist abgelaufen — verbinden Sie dieses Konto neu, um die Freigabe zu verwalten.",
        "calendar.share.no_token" => "Dieses Konto ist nicht angemeldet — melden Sie sich erneut an, um die Freigabe zu verwalten.",
        "calendar.share.failed" => "Google konnte die Freigabe nicht aktualisieren: {}",
        "calendar.share.network" => "Netzwerkfehler — Freigabe nicht aktualisiert.",
        // sidebar rebuild (task D5)
        "sidebar.create" => "Erstellen",
        "sidebar.starts_in" => "Beginnt in {}",
        "sidebar.ends_in" => "Endet in {}",
        "sidebar.no_upcoming" => "Bald stehen keine Termine an",
        "sidebar.my_calendars" => "Meine Kalender",
        "sidebar.add_calendar" => "Unterkalender erstellen",
        "sidebar.primary_badge" => "Primär",
        "sidebar.calendar_menu" => "Kalenderoptionen",
        "detail.event_moved" => "Termin verschoben",
        "detail.event_resized" => "Dauer des Termins geändert",
        "detail.event_deleted" => "Termin gelöscht",
        "common.undo" => "Rückgängig",
        // N27 agenda scope / count / today-jump / empty card + N35 tasks empty
        "agenda.scope_21d" => "21 Tage",
        "agenda.scope_all" => "Alle (±5 Jahre)",
        "agenda.count" => "Termine: {}",
        "agenda.today_jump" => "Heute",
        "agenda.empty_21d" => "Keine Termine in den nächsten 21 Tagen",
        "agenda.empty_all" => "Keine Termine in den nächsten 5 Jahren",
        "agenda.empty_hint" => "Einen Termin per Quick Add anlegen oder den Bereich vergrößern.",
        "agenda.open_quick_add" => "Quick Add öffnen",
        "tasks.empty" => "Keine Aufgaben",
        // D11 tasks right rail (264px): the ☑/✕ toggle, the footer "Add task"
        // button, and the collapsed Completed section (disclosure + heading).
        "tasks.rail_toggle" => "Aufgabenleiste umschalten",
        "tasks.rail_add" => "Aufgabe hinzufügen",
        "tasks.rail_show_completed" => "Erledigte anzeigen",
        "tasks.rail_completed" => "Erledigt",
        "tasks.deleted_undo" => "Aufgabe gelöscht",
        "task.edit.hint" => "Bearbeiten",
        "task.edit.cancel" => "Abbrechen",
        "task.edit.save" => "Speichern",
        "task.edit.notes_ph" => "Notizen",
        "task.edit.due_ph" => "Fällig: 2026-12-31 oder »morgen«",
        // D27 empty states: day/week grid centered message + popover
        // calendar dropdown empty line (the dd-empty fix). common.no_events
        // mirrors the top-level no_events for the namespaced grid message
        // (same pattern as pill.no_events next to no_events).
        "common.free_today" => "Heute frei",
        "common.no_events" => "Keine Termine",
        "popover.no_calendars" => "Keine Kalender",
        // Settings drawer (task D8) — German values override the en spread,
        // keeping de at 100% coverage like the rest of the overlay.
        "settings.section_google" => "Google-Konto",
        "settings.section_proxy" => "Netzwerk-Proxy",
        "settings.proxy_label" => "Proxy-URL",
        "settings.proxy_hint" => "Richten Sie die Google-Synchronisierung über einen HTTP-Proxy (http:// oder https://) ein. Leer lassen für eine direkte Verbindung.",
        "settings.proxy_invalid" => "Ungültige Proxy-URL. Verwenden Sie http:// oder https:// (Host:Port).",
        "settings.connected_as" => "Verbunden als {}",
        "settings.last_synced" => "Zuletzt synchronisiert: {}",
        "settings.reconnect" => "Neu verbinden",
        "settings.connect" => "Verbinden",
        "settings.disconnect" => "Trennen",
        "settings.expired_session" => "Sitzung abgelaufen",
        "settings.not_connected" => "Nicht verbunden",
        "settings.section_appearance" => "Darstellung & Sprache",
        "settings.header_name" => "Titelname",
        "settings.language" => "Sprache",
        "settings.theme" => "Design",
        "settings.theme_system" => "System",
        "settings.theme_light" => "Hell",
        "settings.theme_dark" => "Dunkel",
        "settings.theme.system" => "System",
        "settings.theme.light" => "Hell",
        "settings.theme.dark" => "Dunkel",
        "settings.animation" => "Animation",
        "settings.animation_full" => "Voll",
        "settings.animation_minimal" => "Minimal",
        "settings.animation_off" => "Aus",
        "settings.animation.full" => "Voll",
        "settings.animation.minimal" => "Minimal",
        "settings.animation.off" => "Aus",
        "settings.presets" => "Farbpresets",
        "preset.Sunset" => "Sonnenuntergang",
        "preset.Ocean" => "Ozean",
        "preset.Forest" => "Wald",
        "preset.Berry" => "Beere",
        "colors.custom" => "Eigene Farbe",
        "colors.add_custom" => "Eigene Farbe hinzufügen",
        "settings.custom_colors" => "Eigene Farben",
        "settings.custom_colors_empty" => "Noch keine eigenen Farben",
        "settings.section_calendar" => "Kalender",
        "settings.default_view" => "Standardansicht",
        "settings.week_starts" => "Woche beginnt am",
        "settings.week_start_monday" => "Montag",
        "settings.week_start_sunday" => "Sonntag",
        "settings.week_start_saturday" => "Samstag",
        "settings.time_format" => "Zeitformat",
        "settings.time_24h" => "24-Stunden",
        "settings.time_12h" => "12-Stunden",
        "settings.show_tasks_in_allday" => "Aufgaben in der Ganztagsleiste anzeigen",
        "settings.section_desktop" => "Windows-Desktop & Benachrichtigungen",
        "settings.autostart" => "Mit Windows starten",
        "settings.global_shortcut" => "Globale Tastenkombination",
        "settings.snooze_minutes" => "Snooze-Minuten",
        "settings.daily_task_reminder" => "Tägliche Aufgabenerinnerung",
        "reminders.enabled" => "Ereigniserinnerungen",
        "reminders.snoozed" => "Schlummern bis {time}",
        "reminders.title_toast" => "Erinnerung",
        "reminders.title_snoozed" => "Zurückgestellte Erinnerungen",
        "reminders.title_dismissed" => "Erinnerung ausgeblendet",
        "settings.daily_task_time" => "Erinnerungszeit",
        "settings.taskbar_widget" => "Taskbar-Widget",
        "settings.taskbar_placement" => "Position",
        "settings.placement_auto" => "Auto",
        "settings.placement_left_edge" => "Am linken Rand",
        "settings.placement_before_tray" => "Vor dem Benachrichtigungsbereich",
        "settings.placement_before_start" => "Vor der Start-Schaltfläche",
        "settings.host_status" => "Host-Status",
        "settings.host_docked" => "Angedockt",
        "settings.host_floating" => "Schwebend",
        "settings.host_disabled" => "Deaktiviert",
        "settings.log_window_label" => "Sync-Log-Fenster",
        "settings.log_window_hint" => "Ein schwebendes Panel mit detaillierten Sync-Zeilen und Problemen anzeigen",
        "synclog.title" => "Sync-Log",
        "synclog.recent" => "Letzte",
        "synclog.issues" => "Probleme",
        "synclog.empty" => "Noch keine Sync-Zeilen — starte eine Sync, um das Log zu füllen",
        "settings.test_toast" => "Test-Benachrichtigung",
        "settings.test_toast_sent" => "Gesendet",
        "settings.section_conflicts" => "Sync-Konflikte",
        "settings.no_conflicts" => "Keine offenen Konflikte",
        "settings.section_sync_issues" => "Sync-Probleme",
        "settings.no_sync_issues" => "Keine Sync-Probleme",
        "settings.sync_issue_clear" => "Sync-Problem entfernen",
        "settings.conflict_local" => "Lokal",
        "settings.conflict_remote" => "Remote",
        "settings.section_storage" => "Speicher",
        // 0.5.3: backup & restore (settings-drawer section + path modal).
        "settings.section_backup" => "Sichern & Wiederherstellen",
        "backup.export" => "Daten exportieren…",
        "backup.restore" => "Daten wiederherstellen…",
        "backup.title" => "Sichern & Wiederherstellen",
        "backup.path_label" => "Dateipfad",
        "backup.export_hint" => "Schreibt alle Tabellen als versionierten JSON-Schnappschuss.",
        "backup.restore_hint" => "Ersetzt alle lokalen Daten durch den Inhalt des Schnappschusses.",
        "backup.confirm" => "Exportieren",
        "backup.confirm_restore" => "Wiederherstellen",
        "backup.cancel" => "Abbrechen",
        "backup.export_ok" => "Sicherung geschrieben nach {} ({} Zeilen)",
        "backup.restore_ok" => "{} Zeilen wiederhergestellt aus {}",
        "backup.inspect_line" => "Version {}, {} Zeilen, {} unbekannte Tabellen",
        "backup.corrupt" => "Diese Datei ist keine gültige gcalendar-Sicherung",
        "backup.version_mismatch" => "Diese Sicherung stammt aus einer anderen App-Version",
        // Obsidian Phase 1 (ROADMAP-0.3): read-only vault connector.
        "obsidian.section" => "Obsidian",
        "obsidian.enable" => "Obsidian-Tresor aktivieren",
        "obsidian.vault_path" => "Tresor-Pfad",
        "obsidian.note_folder" => "Notiz-Ordner (optional)",
        "obsidian.rescan" => "Erneut scannen",
        "obsidian.badge" => "vault",
        "obsidian.daily_note" => "Tagesnotiz",
        "obsidian.daily_note_missing" => "Keine Tagesnotiz für heute",
        "obsidian.no_daily_notes" => "Keine Tagesnotizen im Tresor gefunden",
        "obsidian.scan_ok" => "Tresor verbunden",
        "obsidian.err_no_path" => "Zuerst einen Tresor-Pfad angeben",
        "obsidian.err_not_found" => "Pfad existiert nicht",
        "obsidian.err_not_dir" => "Pfad ist kein Ordner",
        "obsidian.err_not_vault" => "Kein Obsidian-Tresor — der .obsidian-Ordner fehlt",
        "obsidian.read_only" => "Schreibgeschützt — gcalendar schreibt nie in den Tresor",
    }
}

/// Table for a supported locale: full launch catalogs, de as a partial overlay.
pub fn table(tag: &str) -> HashMap<&'static str, &'static str> {
    match tag {
        "ru" => ru(),
        "uk" => uk(),
        "de" => {
            let mut m = en();
            for (k, v) in de_overlay() {
                m.insert(k, v);
            }
            m
        }
        _ => en(),
    }
}

/// Lookup with fallback chain; `None` = caller shows the key itself.
pub fn tr(tag: &str, key: &str) -> Option<String> {
    let t = table(tag);
    if let Some(v) = t.get(key) {
        return Some((*v).to_string());
    }
    if tag != "en" {
        if let Some(v) = en().get(key) {
            return Some((*v).to_string());
        }
    }
    native_extra(tag, key).map(str::to_string)
}

/// Render a message, substituting positional `{}` placeholders in order.
pub fn fmt_msg(template: &str, args: &[&str]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    let mut i = 0;
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'}') {
                chars.next();
                out.push_str(args.get(i).copied().unwrap_or(""));
                i += 1;
            } else {
                out.push(c);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Pseudo-locale: expand + mark boundaries for layout tests (FR-23).
pub fn pseudo(tag: &str) -> String {
    let base = table(tag);
    let mut parts: Vec<String> = base
        .iter()
        .map(|(k, v)| format!("[{k}»{v}]"))
        .collect();
    parts.sort();
    parts.join(" ")
}

// ---------- locale-aware formatting ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DateFormat {
    Short,
    Long,
}

pub fn format_datetime(tag: &str, d: &DateTime<Utc>, fmt: DateFormat) -> String {
    let y = d.format("%Y").to_string();
    let mo = d.format("%m").to_string();
    let day = d.format("%d").to_string();
    let hm = d.format("%H:%M").to_string();
    match tag {
        "ru" | "uk" | "de" => match fmt {
            DateFormat::Short => format!("{day}.{mo}.{y} {hm}"),
            DateFormat::Long => long_form(tag, d),
        },
        _ => {
            // en: 12h, M/D/Y
            let h12 = d.format("%I").to_string();
            let min = d.format("%M").to_string();
            let mer = if d.format("%p").to_string() == "PM" { "PM" } else { "AM" };
            match fmt {
                DateFormat::Short => format!(
                    "{}/{}/{y} {h12}:{min} {mer}",
                    mo.trim_start_matches('0'),
                    day.trim_start_matches('0'),
                    y = y,
                    h12 = h12.trim_start_matches('0'),
                ),
                DateFormat::Long => long_form(tag, d),
            }
        }
    }
}

/// Date-only form for the recurrence description’s “until” fragment
/// (task B6): en “12 Dec 2026”, ru “12 декабря 2026” (genitive month, like
/// the long form), uk “12 грудня 2026”, de “12. Dezember 2026”. No leading
/// zero on the day, 4-digit year; unknown tags fall back to the en form.
pub fn format_date(tag: &str, d: &NaiveDate) -> String {
    let day = d.day();
    let month = month_name(tag, d.month());
    let year = d.year();
    match tag {
        "de" => format!("{day}. {month} {year}"),
        _ => format!("{day} {month} {year}"),
    }
}

/// Relative “in N min” with locale plural categories.
pub fn relative_minutes(tag: &str, n: i64) -> String {
    let unit = match (tag, plural(tag, n)) {
        ("ru", PluralCategory::One) => "минута",
        ("ru", PluralCategory::Few) => "минуты",
        ("ru", PluralCategory::Many) | ("ru", PluralCategory::Other) => "минут",
        ("uk", PluralCategory::One) => "хвилина",
        ("uk", PluralCategory::Few) => "хвилини",
        ("uk", PluralCategory::Many) | ("uk", PluralCategory::Other) => "хвилин",
        _ => "min",
    };
    format!("{n} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn registry_and_resolution() {
        assert_eq!(resolve_locale(Some("ru-UA")), "ru");
        assert_eq!(resolve_locale(Some("de")), "de");
        assert_eq!(resolve_locale(Some("xx")), "en"); // fallback
        assert_eq!(resolve_locale(None), "en");
        assert!(is_supported("uk"));
        assert!(!is_supported("zz"));
    }

    #[test]
    fn catalogs_have_identical_keys() {
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(e.len(), t.len(), "locale {tag} size mismatch");
            for k in e.keys() {
                assert!(t.contains_key(k), "{tag} missing {k}");
            }
            // the new panel/nav keys carry real translations in every launch locale
            let want = match *tag {
                "ru" => ("Календарь", "Горячие клавиши", "Синхронизация", "Управление", "Вперёд"),
                "uk" => ("Календар", "Гарячі клавіші", "Синхронізація", "Керування", "Вперед"),
                _ => ("Calendar", "Shortcuts", "Sync", "Operate", "Next"),
            };
            assert_eq!(t.get("panel.calendars").copied(), Some(want.0), "{tag} panel.calendars");
            assert_eq!(t.get("panel.shortcuts").copied(), Some(want.1), "{tag} panel.shortcuts");
            assert_eq!(t.get("panel.sync").copied(), Some(want.2), "{tag} panel.sync");
            assert_eq!(t.get("panel.operate").copied(), Some(want.3), "{tag} panel.operate");
            assert_eq!(t.get("nav.next").copied(), Some(want.4), "{tag} nav.next");
        }
        // de is complete (100% of the en key set) and carries its own values
        let de = table("de");
        assert_eq!(de.len(), e.len(), "de size mismatch");
        assert_eq!(
            e.keys().collect::<std::collections::BTreeSet<_>>(),
            de.keys().collect::<std::collections::BTreeSet<_>>(),
            "de key set differs from en"
        );
        assert_eq!(de.get("panel.calendars").copied(), Some("Kalender"));
        assert_eq!(de.get("panel.operate").copied(), Some("Bedienung"));
        assert_eq!(de.get("panel.shortcuts").copied(), Some("Tastenkürzel"));
        assert_eq!(de.get("nav.prev").copied(), Some("Zurück"));
        assert_eq!(de.get("rrule.scope").copied(), Some("dieser / dieser und folgende / alle"));
        assert_eq!(de.get("events").copied(), Some("Termine"));
        assert_eq!(de.get("sync_now").copied(), Some("Jetzt synchronisieren"));
    }

    #[test]
    fn tr_fallback_chain() {
        assert_eq!(tr("ru", "today").unwrap(), "Сегодня");
        assert_eq!(tr("uk", "today").unwrap(), "Сьогодні");
        // de lacks "view.agenda"? we inserted only some; must fall back to en
        assert_eq!(tr("de", "today").unwrap(), "Heute");
        assert_eq!(tr("de", "sync.now_missing_x").is_none(), true);
    }

    #[test]
    fn native_strings_and_long_form() {
        assert_eq!(
            tr("ru", "native.placeholder").unwrap(),
            "Название события или задачи"
        );
        assert_eq!(
            tr("de", "native.placeholder").unwrap(),
            "Titel des Termins oder der Aufgabe"
        );
        // unknown tags fall through to the English native strings
        assert_eq!(tr("xx", "native.placeholder").unwrap(), "Event or task title");
        assert!(tr("en", "nope.not_there").is_none());

        let d = chrono::DateTime::parse_from_rfc3339("2026-12-15T09:15:00Z")
            .unwrap()
            .with_timezone(&Utc);
        // long form: weekday + month name, clock follows the locale convention
        assert_eq!(format_datetime("ru", &d, DateFormat::Long), "вт, 15 декабря 2026, 09:15");
        assert_eq!(format_datetime("uk", &d, DateFormat::Long), "вт, 15 грудня 2026, 09:15");
        assert_eq!(format_datetime("en", &d, DateFormat::Long), "Tue, 15 Dec 2026, 9:15 AM");
        // long and short are distinct forms now
        assert_ne!(
            format_datetime("de", &d, DateFormat::Short),
            format_datetime("de", &d, DateFormat::Long)
        );
    }

    #[test]
    fn plural_rules_ru_uk() {
        // ru/uk classics: 1 / 2-4 / 5
        assert_eq!(plural("ru", 1), PluralCategory::One);
        assert_eq!(plural("ru", 2), PluralCategory::Few);
        assert_eq!(plural("ru", 4), PluralCategory::Few);
        assert_eq!(plural("ru", 5), PluralCategory::Many);
        assert_eq!(plural("ru", 11), PluralCategory::Many);
        assert_eq!(plural("ru", 21), PluralCategory::One);
        assert_eq!(plural("ru", 24), PluralCategory::Few);
        assert_eq!(plural("uk", 5), PluralCategory::Many);
        assert_eq!(plural("en", 1), PluralCategory::One);
        assert_eq!(plural("en", 2), PluralCategory::Other);
    }

    #[test]
    fn calendar_delete_keys_are_catalogued_and_plural_safe() {
        // Every key the D34 delete dialog renders resolves in all four
        // locales (never falls back to the raw key) and carries the `{}`
        // placeholder where the dialog formats a value.
        let plain = [
            "calendars.delete_title",
            "calendars.delete_confirm",
            "calendars.delete_pending",
            "calendars.delete_primary_blocked",
            "calendars.delete_action",
            "calendars.delete_cancel",
        ];
        let plural_keys = [
            "calendars.delete_events_count.one",
            "calendars.delete_events_count.few",
            "calendars.delete_events_count.many",
            "calendars.delete_events_count.other",
        ];
        for &tag in SUPPORTED_LOCALES {
            for key in plain.iter().chain(plural_keys.iter()) {
                let v = tr(tag, key).unwrap_or_else(|| panic!("{tag} missing {key}"));
                assert_ne!(v, *key, "{tag} {key} fell back to the key");
                if *key != "calendars.delete_title"
                    && *key != "calendars.delete_primary_blocked"
                    && *key != "calendars.delete_action"
                    && *key != "calendars.delete_cancel"
                {
                    assert!(v.contains("{}"), "{tag} {key} lost the placeholder: {v}");
                }
            }
            // the primary-blocked line is a real translation, not the en copy
            if tag != "en" {
                assert_ne!(
                    tr(tag, "calendars.delete_primary_blocked").unwrap(),
                    tr("en", "calendars.delete_primary_blocked").unwrap(),
                    "{tag} primary_blocked was not translated"
                );
            }
        }
        // ru/uk pick one/few/many by CLDR; en/de only one/other
        assert_eq!(
            fmt_msg(&tr("ru", "calendars.delete_events_count.one").unwrap(), &["1"]),
            "1 событие будет удалено"
        );
        assert_eq!(
            fmt_msg(&tr("ru", "calendars.delete_events_count.few").unwrap(), &["2"]),
            "2 события будут удалены"
        );
        assert_eq!(
            fmt_msg(&tr("ru", "calendars.delete_events_count.many").unwrap(), &["5"]),
            "5 событий будет удалено"
        );
        assert_eq!(
            fmt_msg(&tr("uk", "calendars.delete_events_count.one").unwrap(), &["21"]),
            "21 подію буде видалено"
        );
        assert_eq!(
            fmt_msg(&tr("en", "calendars.delete_events_count.one").unwrap(), &["1"]),
            "1 event will be deleted"
        );
        assert_eq!(
            fmt_msg(&tr("en", "calendars.delete_events_count.other").unwrap(), &["3"]),
            "3 events will be deleted"
        );
        assert_eq!(
            fmt_msg(&tr("de", "calendars.delete_events_count.other").unwrap(), &["3"]),
            "3 Termine werden gelöscht"
        );
        // the category selector agrees with the locale's plural function
        for (tag, n, key) in [
            ("ru", 1i64, "calendars.delete_events_count.one"),
            ("ru", 2, "calendars.delete_events_count.few"),
            ("ru", 5, "calendars.delete_events_count.many"),
            ("uk", 21, "calendars.delete_events_count.one"),
            ("en", 1, "calendars.delete_events_count.one"),
            ("en", 2, "calendars.delete_events_count.other"),
            ("de", 1, "calendars.delete_events_count.one"),
            ("de", 2, "calendars.delete_events_count.other"),
        ] {
            let cat = plural(tag, n);
            let expected_suffix = match cat {
                PluralCategory::One => "one",
                PluralCategory::Few => "few",
                PluralCategory::Many => "many",
                PluralCategory::Other => "other",
            };
            assert_eq!(key, format!("calendars.delete_events_count.{expected_suffix}"));
            assert!(tr(tag, key).is_some());
        }
    }

    #[test]
    fn formatting_follows_locale() {
        let d = Utc.with_ymd_and_hms(2026, 12, 15, 14, 5, 0).unwrap();
        assert_eq!(format_datetime("ru", &d, DateFormat::Short), "15.12.2026 14:05");
        assert_eq!(format_datetime("en", &d, DateFormat::Short), "12/15/2026 2:05 PM");
        assert_eq!(format_datetime("uk", &d, DateFormat::Short), "15.12.2026 14:05");
        assert!(prefers_24h("ru"));
        assert!(prefers_24h("de"));
        assert!(!prefers_24h("en"));
        // every registry locale starts the week on Monday
        for tag in SUPPORTED_LOCALES {
            assert_eq!(first_weekday(tag), 1, "{tag}");
        }
    }

    #[test]
    fn relative_forms() {
        assert_eq!(relative_minutes("ru", 1), "1 минута");
        assert_eq!(relative_minutes("ru", 2), "2 минуты");
        assert_eq!(relative_minutes("ru", 5), "5 минут");
        assert_eq!(relative_minutes("uk", 21), "21 хвилина");
        assert_eq!(relative_minutes("en", 3), "3 min");
    }

    #[test]
    fn message_placeholders() {
        assert_eq!(fmt_msg("Ожидают отправки: {}", &["3"]), "Ожидают отправки: 3");
        assert_eq!(fmt_msg("{} и {}", &["a", "b"]), "a и b");
        assert_eq!(fmt_msg("no args", &[]), "no args");
    }

    #[test]
    fn pseudo_expands_and_marks() {
        let p = pseudo("ru");
        assert!(p.contains("[today»Сегодня]"));
        assert!(p.len() > 100);
    }

    #[test]
    fn login_keys_exist_in_launch_locales() {
        let keys = [
            "login.needs_creds",
            "login.waiting",
            "login.timeout",
            "login.csrf",
            "login.exchange_failed",
            "login.access_denied",
            "login.oauth_error",
            "login.userinfo_failed",
            "login.store_busy",
            "login.keyring_failed",
            "login.ok",
            "login.no_db",
            "login.no_port",
        ];
        // identical key sets across en/ru/uk
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(e.keys().collect::<std::collections::BTreeSet<_>>(), t.keys().collect::<std::collections::BTreeSet<_>>(), "{tag} key set differs from en");
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
                assert_ne!(v, Some(k), "{tag} did not translate {k}");
            }
        }
        // ru/uk differ from en for every login string
        for k in keys {
            assert_ne!(tr("ru", k), tr("en", k), "ru {k}");
            assert_ne!(tr("uk", k), tr("en", k), "uk {k}");
            // de carries its own German translation for every login string
            assert_ne!(tr("de", k), tr("en", k), "de {k} should be translated");
        }
        // placeholders render through fmt_msg
        assert_eq!(
            fmt_msg(&tr("en", "login.csrf").unwrap(), &["a", "b"]),
            "state mismatch (expected a, got b) — possible CSRF, sign in again"
        );
        assert_eq!(fmt_msg(&tr("en", "login.ok").unwrap(), &["me@x"]), "signed in me@x");
        assert_eq!(
            fmt_msg(&tr("en", "login.exchange_failed").unwrap(), &["boom"]),
            "token exchange failed: boom"
        );
        assert_eq!(
            fmt_msg(
                &tr("en", "login.keyring_failed").unwrap(),
                &["me@x"]
            ),
            "Signed in me@x, but the tokens could not be saved to the OS keyring — sign in again to fix"
        );
    }

    #[test]
    fn launch_catalogs_have_identical_keys() {
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(
                e.keys().collect::<std::collections::BTreeSet<_>>(),
                t.keys().collect::<std::collections::BTreeSet<_>>(),
                "{tag} key set differs from en"
            );
        }
    }

    #[test]
    fn placeholder_counts_match_across_all_catalogs() {
        fn count(s: &str) -> usize {
            s.matches("{}").count()
        }
        let e = en();
        for (k, v) in e {
            let want = count(v);
            for tag in SUPPORTED_LOCALES {
                let t = table(tag);
                let got = count(t.get(k).copied().unwrap_or("<missing>"));
                assert_eq!(got, want, "{tag} placeholder count mismatch for {k}");
            }
        }
    }

    #[test]
    fn de_overlay_is_subset_and_falls_back_to_en() {
        let e = en();
        let overlay = de_overlay();
        let ov_keys: std::collections::BTreeSet<&str> = overlay.keys().copied().collect();
        let en_keys: std::collections::BTreeSet<&str> = e.keys().copied().collect();
        for k in &ov_keys {
            assert!(en_keys.contains(k), "de overlay key {k} missing in en");
        }
        // overlaid values are kept as-is
        let de = table("de");
        for (k, v) in &overlay {
            assert_eq!(de.get(k).copied(), Some(*v), "de overlay value mismatch for {k}");
        }
        // non-overlaid keys would fall back to en; with the complete catalog
        // every en key is overlaid, so de resolves the German value directly
        assert_eq!(tr("de", "view.agenda").unwrap(), "Agenda");
        assert_ne!(tr("de", "login.ok").unwrap(), tr("en", "login.ok").unwrap());
        assert_eq!(tr("de", "login.ok").unwrap(), "angemeldet {}");
    }

    #[test]
    fn de_is_complete_against_en() {
        let en = en();
        let de = table("de");
        let overlay = de_overlay();
        let en_keys: std::collections::BTreeSet<&str> = en.keys().copied().collect();
        let de_keys: std::collections::BTreeSet<&str> = de.keys().copied().collect();
        let overlay_keys: std::collections::BTreeSet<&str> = overlay.keys().copied().collect();
        // (a) every en key exists in de
        for k in &en_keys {
            assert!(de_keys.contains(k), "de missing en key {k}");
        }
        // de has no keys beyond en (single ID source)
        for k in &de_keys {
            assert!(en_keys.contains(k), "de key {k} missing in en");
        }
        assert_eq!(
            en_keys.len(),
            de_keys.len(),
            "key-set report: en {} vs de {} keys",
            en_keys.len(),
            de_keys.len()
        );
        // (b) no empty-string values in de
        for (k, v) in &de {
            assert!(!v.is_empty(), "de empty value for {k}");
        }
        // (c) de key-set vs en: identical, i.e. 100% coverage
        let missing: Vec<&str> = en_keys.difference(&de_keys).copied().collect();
        let extra: Vec<&str> = de_keys.difference(&en_keys).copied().collect();
        assert!(missing.is_empty() && extra.is_empty(), "de vs en drift: missing={missing:?} extra={extra:?}");
        // The merged table alone could hide an English fallback, so the German
        // overlay itself must carry every key as well.
        assert_eq!(
            overlay_keys, en_keys,
            "de overlay is not a complete catalog"
        );
    }

    #[test]
    fn no_indonesian_id_in_registry() {
        assert!(!LAUNCH_LOCALES.contains(&"id"));
        assert!(!SUPPORTED_LOCALES.contains(&"id"));
        assert!(!is_supported("id"));
        assert_eq!(resolve_locale(Some("id")), "en");
        assert_eq!(resolve_locale(Some("id-ID")), "en");
    }

    #[test]
    fn d24_undo_toast_keys_resolve_in_every_locale() {
        // design-copy D24: `detail.event_moved|resized|deleted` + `common.undo`,
        // present with real (non-key, non-empty) values in all four catalogs.
        for tag in SUPPORTED_LOCALES {
            for key in [
                "detail.event_moved",
                "detail.event_resized",
                "detail.event_deleted",
                "common.undo",
            ] {
                let v = tr(tag, key).unwrap_or_else(|| panic!("{tag} missing {key}"));
                assert!(!v.trim().is_empty(), "{tag} empty value for {key}");
                assert_ne!(v, key, "{tag} fell back to the raw key {key}");
            }
        }
        // de carries its own undo label, not the English one
        assert_eq!(tr("de", "common.undo").as_deref(), Some("Rückgängig"));
    }

    #[test]
    fn s15_safe_delete_undo_keys_resolve_in_every_locale() {
        // 0.15.0: the safe-delete undo toasts (`templates.deleted_undo`,
        // `events.series_deleted_undo`) exist with real, locale-specific,
        // non-empty values in all four catalogs — same rules as D24.
        for tag in SUPPORTED_LOCALES {
            for key in ["templates.deleted_undo", "events.series_deleted_undo"] {
                let v = tr(tag, key).unwrap_or_else(|| panic!("{tag} missing {key}"));
                assert!(!v.trim().is_empty(), "{tag} empty value for {key}");
                assert_ne!(v, key, "{tag} fell back to the raw key {key}");
            }
        }
        // ru/uk/de are real translations, not the English values
        for key in ["templates.deleted_undo", "events.series_deleted_undo"] {
            for tag in ["ru", "uk", "de"] {
                assert_ne!(tr(tag, key), tr("en", key), "{tag} did not translate {key}");
            }
        }
    }

    #[test]
    fn week_starts_monday_and_clock_format_follows_locale() {
        for tag in SUPPORTED_LOCALES {
            assert_eq!(first_weekday(tag), 1, "{tag} starts week on Monday");
        }
        assert!(!prefers_24h("en"));
        assert!(prefers_24h("ru"));
        assert!(prefers_24h("uk"));
        assert!(prefers_24h("de"));
    }

    #[test]
    fn weekday_names_nonempty_and_distinct_per_locale() {
        // 2026-12-14 is a Monday; 2026-12-20 is the following Sunday.
        let tags = ["en", "ru", "uk", "de"];
        let week: Vec<chrono::NaiveDate> = (0..7)
            .map(|i| chrono::NaiveDate::from_ymd_opt(2026, 12, 14).unwrap() + chrono::Duration::days(i))
            .collect();
        assert_eq!(week.len(), 7);
        for tag in tags {
            let names: Vec<String> = week.iter().map(|d| weekday_name(tag, d).to_string()).collect();
            assert!(names.iter().all(|n| !n.is_empty()), "{tag} empty weekday name");
            // distinct within the locale
            let unique: std::collections::BTreeSet<_> = names.iter().collect();
            assert_eq!(unique.len(), 7, "{tag} weekday names not distinct");
        }
        // concrete anchors: Monday -> Mon-like token, Sunday -> Sun-like token
        assert_eq!(weekday_name("en", &week[0]), "Mon");
        assert_eq!(weekday_name("en", &week[6]), "Sun");
        assert_eq!(weekday_name("ru", &week[0]), "пн");
        assert_eq!(weekday_name("uk", &week[0]), "пн");
        assert_eq!(weekday_name("de", &week[0]), "Mo");
        assert_eq!(weekday_name("de", &week[6]), "So");
        // different writing systems never collide
        assert_ne!(weekday_name("en", &week[0]), weekday_name("ru", &week[0]));
        assert_ne!(weekday_name("en", &week[0]), weekday_name("de", &week[0]));
    }

    #[test]
    fn relative_minutes_and_date_forms_do_not_panic_for_all_locales() {
        let d = Utc.with_ymd_and_hms(2026, 12, 15, 14, 5, 0).unwrap();
        for tag in SUPPORTED_LOCALES {
            let rel = relative_minutes(tag, 5);
            assert!(!rel.is_empty(), "{tag} relative_minutes");
            let short = format_datetime(tag, &d, DateFormat::Short);
            let long = format_datetime(tag, &d, DateFormat::Long);
            assert!(!short.is_empty(), "{tag} short date form");
            assert!(!long.is_empty(), "{tag} long date form");
            assert_ne!(short, long, "{tag} short and long forms must differ");
        }
        // zero, negative and very large values never panic
        for tag in SUPPORTED_LOCALES {
            for n in [0, 1, -1, -2, -21, 1_000_001] {
                assert!(!relative_minutes(tag, n).is_empty(), "{tag} relative_minutes({n})");
            }
        }
    }

    #[test]
    fn relative_minutes_negative_values_use_absolute_plural_rules() {
        // negatives are classified on the magnitude: -1 is one minutes, -2 few
        assert_eq!(relative_minutes("ru", -1), "-1 минута");
        assert_eq!(relative_minutes("ru", -2), "-2 минуты");
        assert_eq!(relative_minutes("ru", -5), "-5 минут");
        assert_eq!(relative_minutes("uk", -2), "-2 хвилини");
        assert_eq!(relative_minutes("en", -1), "-1 min");
        assert_eq!(relative_minutes("de", -1), "-1 min");
        assert_eq!(relative_minutes("ru", 0), "0 минут");
        assert_eq!(relative_minutes("en", 0), "0 min");
    }

    #[test]
    fn month_name_clamps_out_of_range_months() {
        // 1 and 12 are the boundaries; out-of-range months clamp
        assert_eq!(month_name("en", 1), "Jan");
        assert_eq!(month_name("en", 12), "Dec");
        assert_eq!(month_name("ru", 13), "декабря");
        assert_eq!(month_name("ru", 0), "января");
        assert_eq!(month_name("uk", 99), "грудня");
        assert_eq!(month_name("de", 0), "Januar");
    }

    #[test]
    fn new_status_sync_keys_exist_in_launch_locales() {
        let keys = [
            // shortcuts (gcalendar_native::default_shortcuts ids)
            "shortcut.quick_add",
            "shortcut.search",
            "shortcut.create",
            "shortcut.view_day",
            "shortcut.view_week",
            "shortcut.view_month",
            "shortcut.view_agenda",
            "shortcut.today",
            "shortcut.toggle_sidebar",
            "shortcut.sync_now",
            "shortcut.dismiss",
            // period / status strip
            "period.agenda",
            "status.line",
            "status.taskbar.on",
            "status.taskbar.off",
            "status.snoozed",
            "policy.incremental",
            "policy.manual",
            // sync thread
            "sync.syncing",
            "sync.done",
            "sync.failed",
            "sync.partial",
            "sync.issues",
            "sync.db_error",
            "sync.runtime_error",
            "sync.revoked",
            // detail panel
            "detail.snap_motion",
            "motion.full",
            "motion.minimal",
            "motion.reduced",
            "motion.off",
            "conflict.reason.both",
            // validation
            "validation.summary",
            "validation.end_before_start",
            "validation.reminders_max",
            "validation.reminder_amount",
            "validation.color",
        ];
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
            }
        }
        // authoritative en values + real ru/uk translations
        assert_eq!(tr("en", "shortcut.create").unwrap(), "Create event");
        assert_eq!(tr("ru", "shortcut.create").unwrap(), "Создать событие");
        assert_eq!(tr("uk", "shortcut.create").unwrap(), "Створити подію");
        assert_eq!(tr("en", "sync.revoked").unwrap(), "Access revoked");
        assert_eq!(tr("ru", "sync.revoked").unwrap(), "Доступ отозван");
        assert_eq!(tr("uk", "sync.revoked").unwrap(), "Доступ відкликано");
        assert_eq!(tr("en", "status.taskbar.on").unwrap(), "on");
        assert_eq!(tr("ru", "status.taskbar.off").unwrap(), "выкл");
        assert_eq!(tr("uk", "status.taskbar.on").unwrap(), "увімк");
        assert_eq!(tr("en", "policy.manual").unwrap(), "manual");
        assert_eq!(tr("ru", "policy.incremental").unwrap(), "инкрементально");
        assert_eq!(tr("uk", "policy.manual").unwrap(), "вручну");
        assert_eq!(tr("en", "motion.full").unwrap(), "full");
        assert_eq!(tr("ru", "motion.minimal").unwrap(), "минимальная");
        assert_eq!(tr("uk", "motion.off").unwrap(), "вимк");
        // validation en values must match the core validate() messages exactly
        assert_eq!(tr("en", "validation.summary").unwrap(), "summary is required");
        assert_eq!(
            tr("en", "validation.end_before_start").unwrap(),
            "end must not be before start"
        );
        assert_eq!(
            tr("en", "validation.reminders_max").unwrap(),
            "at most 5 reminders per event"
        );
        assert_eq!(
            tr("en", "validation.reminder_amount").unwrap(),
            "reminder amount must be 0..=40320 minutes"
        );
        assert_eq!(
            tr("en", "validation.color").unwrap(),
            "color_id must be within the 11-color Google palette"
        );
        assert_eq!(tr("ru", "validation.summary").unwrap(), "название обязательно");
        assert_eq!(tr("uk", "validation.summary").unwrap(), "назва обов’язкова");
    }

    #[test]
    fn shell_and_mirror_keys_exist_in_all_locales() {
        let keys = [
            "conflict.keep_remote",
        "conflict.restore_local",
        "conflict.resolve_all",
        "conflict.empty",
        "conflict.expires",
            "shortcut.search_hint",
            "login.keyring_failed",
            "err.no_port",
            "err.userinfo_failed",
            "err.id_required",
            "err.no_conflict",
            "err.no_account",
            "err.not_directory",
            "err.event_not_found",
            "err.network",
            // 0.5.2 ICS import: the TS mirror's NEW_KEYS list carries these too
            "ics.import",
            "ics.title",
            "ics.path_hint",
            "ics.cancel",
            "ics.path_required",
            "ics.parse_error",
            "ics.no_events",
            "ics.imported",
            "ics.skipped",
            "ics.failed",
        ];
        for tag in SUPPORTED_LOCALES {
            let t = table(tag);
            for key in keys {
                assert!(
                    t.get(key).is_some_and(|value| !value.is_empty()),
                    "{tag} missing {key}"
                );
            }
        }

        assert_eq!(tr("en", "conflict.keep_remote").unwrap(), "Keep remote");
        assert_eq!(tr("ru", "conflict.keep_remote").unwrap(), "Оставить удалённую версию");
        assert_eq!(tr("uk", "conflict.keep_remote").unwrap(), "Зберегти віддалену версію");
        assert_eq!(tr("de", "conflict.keep_remote").unwrap(), "Remote-Version behalten");
        assert_eq!(tr("en", "shortcut.search_hint").unwrap(), "Search (Ctrl+K)");
        assert_eq!(tr("de", "shortcut.search_hint").unwrap(), "Suchen (Ctrl+K)");
        assert_eq!(
            fmt_msg(&tr("ru", "err.not_directory").unwrap(), &["C:\\tmp"]),
            "не каталог: C:\\tmp"
        );
        assert_eq!(
            fmt_msg(&tr("de", "err.network").unwrap(), &["offline"]),
            "Netzwerkfehler: offline"
        );
    }

    #[test]
    fn status_line_has_thirteen_placeholders_in_every_locale() {
        for tag in SUPPORTED_LOCALES {
            let tpl = tr(tag, "status.line").unwrap();
            assert_eq!(tpl.matches("{}").count(), 13, "{tag} status.line arg count");
        }
        // end-to-end render in the documented argument order:
        // title, poll, throttle, backoff, outbox, conflicts, ttl_days, snap,
        // agenda_days, tz, taskbar, policy, colors
        let out = fmt_msg(
            &tr("en", "status.line").unwrap(),
            &[
                "gcalendar",
                "30",
                "90",
                "[30, 120, 300]",
                "2",
                "1",
                "14",
                "15",
                "7",
                "UTC",
                "on",
                "incremental",
                "11",
            ],
        );
        assert_eq!(
            out,
            "gcalendar | poll 30s | throttle 90s | backoff [30, 120, 300] | outbox 2 | conflicts 1 (14d) | snap 15′ | agenda 7d | tz UTC | taskbar on | policy incremental | colors 11"
        );
    }

    #[test]
    fn multi_arg_new_keys_render_with_positional_args() {
        assert_eq!(
            fmt_msg(&tr("en", "period.agenda").unwrap(), &["12/14/2026", "7"]),
            "12/14/2026 +7d"
        );
        assert_eq!(fmt_msg(&tr("ru", "period.agenda").unwrap(), &["14.12.2026", "7"]), "14.12.2026 +7 дн.");
        assert_eq!(fmt_msg(&tr("en", "status.snoozed").unwrap(), &["Snooze", "5"]), "Snooze (+5 min)");
        assert_eq!(fmt_msg(&tr("ru", "status.snoozed").unwrap(), &["Отложить", "10"]), "Отложить (+10 мин)");
        assert_eq!(
            fmt_msg(&tr("en", "sync.done").unwrap(), &["me@x", "15.12.2026 09:15"]),
            "synced me@x (15.12.2026 09:15)"
        );
        assert_eq!(fmt_msg(&tr("en", "sync.failed").unwrap(), &["a@x: boom; b@y: baz"]), "a@x: boom; b@y: baz failed");
        assert_eq!(
            fmt_msg(&tr("en", "sync.db_error").unwrap(), &["locked"]),
            "sync store error: locked"
        );
        assert_eq!(
            fmt_msg(&tr("en", "sync.runtime_error").unwrap(), &["rt broke"]),
            "sync runtime error: rt broke"
        );
        assert_eq!(
            fmt_msg(&tr("en", "detail.snap_motion").unwrap(), &["15", "full"]),
            "Snap 15 min · motion full"
        );
        assert_eq!(
            fmt_msg(&tr("uk", "detail.snap_motion").unwrap(), &["5", "вимк"]),
            "крок 5 хв · анімація вимк"
        );
    }

    #[test]
    fn format_month_titles_capitalized_per_locale() {
        // December anchors from the task spec
        assert_eq!(format_month("en", 2026, 12), "December 2026");
        assert_eq!(format_month("ru", 2026, 12), "Декабрь 2026");
        assert_eq!(format_month("uk", 2026, 12), "Грудень 2026");
        assert_eq!(format_month("de", 2026, 12), "Dezember 2026");
        // boundaries and a mid-year month
        assert_eq!(format_month("en", 2026, 1), "January 2026");
        assert_eq!(format_month("ru", 2026, 6), "Июнь 2026");
        assert_eq!(format_month("uk", 2026, 6), "Червень 2026");
        assert_eq!(format_month("de", 2026, 6), "Juni 2026");
        // nominative, never the genitive used by the long date form
        assert_ne!(format_month("ru", 2026, 12), "декабря 2026");
        // unknown tags fall back to the English capitalization
        assert_eq!(format_month("xx", 2026, 12), "December 2026");
    }

    #[test]
    fn format_month_clamps_out_of_range() {
        assert_eq!(format_month("en", 2026, 0), "January 2026");
        assert_eq!(format_month("en", 2026, 13), "December 2026");
        assert_eq!(format_month("ru", 2026, 99), "Декабрь 2026");
        assert_eq!(format_month("uk", 2026, 0), "Січень 2026");
        assert_eq!(format_month("de", 2026, u32::MAX), "Dezember 2026");
    }

    #[test]
    fn period_title_for_week_is_localized_and_nominative() {
        let same_month = (
            NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(),
            NaiveDate::from_ymd_opt(2026, 11, 29).unwrap(),
        );
        assert_eq!(period_title_for_week("en", same_month.0, same_month.1), "November 2026");
        assert_eq!(period_title_for_week("ru", same_month.0, same_month.1), "Ноябрь 2026");
        assert_eq!(period_title_for_week("uk", same_month.0, same_month.1), "Листопад 2026");
        assert_eq!(period_title_for_week("de", same_month.0, same_month.1), "November 2026");

        let across_months = (
            NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 6).unwrap(),
        );
        assert_eq!(period_title_for_week("en", across_months.0, across_months.1), "Nov – Dec 2026");
        assert_eq!(period_title_for_week("ru", across_months.0, across_months.1), "Ноябрь – Декабрь 2026");
        assert_eq!(period_title_for_week("uk", across_months.0, across_months.1), "Листопад – Грудень 2026");
        assert_eq!(period_title_for_week("de", across_months.0, across_months.1), "November – Dezember 2026");

        let across_years = (
            NaiveDate::from_ymd_opt(2026, 12, 28).unwrap(),
            NaiveDate::from_ymd_opt(2027, 1, 3).unwrap(),
        );
        assert_eq!(period_title_for_week("en", across_years.0, across_years.1), "Dec 2026 – Jan 2027");
        assert_eq!(period_title_for_week("ru", across_years.0, across_years.1), "Декабрь 2026 – Январь 2027");
        assert_eq!(period_title_for_week("uk", across_years.0, across_years.1), "Грудень 2026 – Січень 2027");
        assert_eq!(period_title_for_week("de", across_years.0, across_years.1), "Dezember 2026 – Januar 2027");

        // nominative, never the genitive used by the long date form
        assert_ne!(period_title_for_week("ru", across_years.0, across_years.1), "декабря 2026 – января 2027");
        assert_ne!(period_title_for_week("uk", across_years.0, across_years.1), "грудня 2026 – січня 2027");
        // unknown tags fall back to the English short forms
        assert_eq!(period_title_for_week("xx", across_months.0, across_months.1), "Nov – Dec 2026");
    }

    #[test]
    fn period_title_for_day_is_localized_and_nominative() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 5).unwrap();
        assert_eq!(period_title_for_day("en", d), "5 December 2026");
        assert_eq!(period_title_for_day("ru", d), "5 Декабрь 2026");
        assert_eq!(period_title_for_day("uk", d), "5 Грудень 2026");
        assert_eq!(period_title_for_day("de", d), "5 Dezember 2026");
        assert_ne!(period_title_for_day("ru", d), "5 декабря 2026");
        assert_eq!(period_title_for_day("xx", d), "5 December 2026");
    }

    #[test]
    fn month_short_name_is_nominative_and_clamped() {
        assert_eq!(month_short_name("en", 11), "Nov");
        assert_eq!(month_short_name("ru", 11), "Ноябрь");
        assert_eq!(month_short_name("uk", 12), "Грудень");
        assert_eq!(month_short_name("de", 1), "Januar");
        assert_eq!(month_short_name("en", 0), "Jan");
        assert_eq!(month_short_name("ru", 99), "Декабрь");
        assert_eq!(month_short_name("uk", 0), "Січень");
    }

    #[test]
    fn oauth_keys_exist_in_all_catalogs() {
        // task B7: the client-credentials wizard strings — same rules as the
        // login keys above (present + translated in every locale, de included)
        let keys = [
            "oauth.title",
            "oauth.client_id",
            "oauth.client_secret",
            "oauth.save",
            "oauth.saved",
            "oauth.from_env",
            "oauth.preview",
            "oauth.test",
            "oauth.test_ok",
            "oauth.test_failed",
            "oauth.missing",
            "oauth.save_failed",
        ];
        // identical key sets across en/ru/uk (the global parity tests also
        // cover de; repeated here so a future drift names the oauth keys)
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(
                e.keys().collect::<std::collections::BTreeSet<_>>(),
                t.keys().collect::<std::collections::BTreeSet<_>>(),
                "{tag} key set differs from en"
            );
        }
        // every key present and non-empty in all four locales
        for tag in SUPPORTED_LOCALES {
            let t = table(tag);
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
            }
        }
        // ru/uk/de carry their own translations (never the en value)
        for k in keys {
            for tag in ["ru", "uk", "de"] {
                assert_ne!(tr(tag, k), tr("en", k), "{tag} did not translate {k}");
            }
        }
        // the placeholder-bearing keys render through fmt_msg (one arg each)
        assert_eq!(
            fmt_msg(&tr("en", "oauth.test_failed").unwrap(), &["invalid_client"]),
            "Google rejected these credentials: invalid_client"
        );
        assert_eq!(
            fmt_msg(&tr("de", "oauth.save_failed").unwrap(), &["boom"]),
            "Die Zugangsdaten konnten nicht im Schlüsselbund gespeichert werden: boom"
        );
        // the wizard title in German (the value the task spec pins)
        assert_eq!(tr("de", "oauth.title").unwrap(), "Google-API-Zugangsdaten");
    }

    #[test]
    fn rec_keys_exist_in_all_catalogs() {
        // task B6: the recurrence-builder + human-description strings. The
        // fragments come from gcalendar_core::recurrence::parse_rrule and the
        // shell (src/ui.rs) composes them — same rules as the oauth keys.
        let keys = [
            "rec.label",
            "rec.freq.daily",
            "rec.freq.weekly",
            "rec.freq.monthly",
            "rec.every_n_days",
            "rec.every_n_weeks",
            "rec.every_n_months",
            "rec.byday.on",
            "rec.and",
            "rec.monthly_on_day",
            "rec.count_times",
            "rec.until_date",
            "rec.exceptions",
            "rec.added_dates",
            "rec.unsupported",
            "rec.preset.daily",
            "rec.preset.weekly",
            "rec.preset.every_2_weeks",
            "rec.preset.monthly",
            "rec.preset.monthly_day_1",
            "rec.preset.weekdays",
            "rec.custom",
            "rec.freq.day",
            "rec.freq.week",
            "rec.freq.month",
            "rec.interval",
            "rec.day_of_month",
            "rec.end_after",
            "rec.times",
            "rec.end_by",
            "rec.date_hint",
            "rec.show_raw",
            "rec.hide_raw",
            "rec.raw_hint",
            "rec.clear",
            // task D31: RRULE builder parity
            "rec.preset.none",
            "rec.preset.monthly_nth",
            "rec.preset.yearly",
            "rec.freq.yearly",
            "rec.freq.year",
            "rec.every",
            "rec.every_n_years",
            "rec.monthly.by_nth",
            "rec.monthly_on_nth",
            "rec.nth.1",
            "rec.nth.2",
            "rec.nth.3",
            "rec.nth.4",
            "rec.nth.last",
            "rec.ends",
            "rec.ends.never",
            "rec.ends.on_date",
            "rec.ends.after",
            // 0.9.0: occurrence exceptions (detail panel actions)
            "rec.skip_this",
            "rec.end_this_and_following",
            // 0.14.0: convert a one-off event into a recurring series
            "rec.make_recurring",
            "rec.make_recurring.title",
            "rec.make_recurring.week_days",
            "rec.make_recurring.confirm",
            "rec.make_recurring.cancel",
            "rec.make_one_off",
            "rec.make_one_off_title",
            "rec.make_one_off_exdate_confirm",
        ];
        // identical key sets across en/ru/uk (the global parity tests also
        // cover de; repeated here so a future drift names the rec keys)
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(
                e.keys().collect::<std::collections::BTreeSet<_>>(),
                t.keys().collect::<std::collections::BTreeSet<_>>(),
                "{tag} key set differs from en"
            );
        }
        // every key present and non-empty in all four locales
        for tag in SUPPORTED_LOCALES {
            let t = table(tag);
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
            }
        }
        // ru/uk/de carry their own translations (never the en value) — except
        // rec.count_times, the universal "× {n}" notation (mirrors
        // nlp.recur.count, identical in every catalog by design)
        for k in keys {
            for tag in ["ru", "uk", "de"] {
                if k == "rec.count_times" {
                    continue;
                }
                assert_ne!(tr(tag, k), tr("en", k), "{tag} did not translate {k}");
            }
        }
        // placeholder parity: template keys take exactly one argument, label
        // keys none (the global count test enforces the same)
        for k in [
            "rec.every_n_days",
            "rec.every_n_weeks",
            "rec.every_n_months",
            "rec.byday.on",
            "rec.monthly_on_day",
            "rec.count_times",
            "rec.until_date",
            "rec.exceptions",
            "rec.added_dates",
            "rec.unsupported",
            "rec.every_n_years",
        ] {
            for tag in SUPPORTED_LOCALES {
                let tpl = tr(tag, k).unwrap();
                assert_eq!(tpl.matches("{}").count(), 1, "{tag} {k} placeholder count");
            }
        }
        // the "monthly on the Nth <weekday>" template takes both the ordinal
        // and the weekday name (task D31)
        for tag in SUPPORTED_LOCALES {
            let tpl = tr(tag, "rec.monthly_on_nth").unwrap();
            assert_eq!(tpl.matches("{}").count(), 2, "{tag} rec.monthly_on_nth placeholder count");
        }
        // authoritative en values + real translations (the task-spec pins)
        assert_eq!(tr("en", "rec.freq.weekly").unwrap(), "weekly");
        assert_eq!(tr("ru", "rec.freq.weekly").unwrap(), "еженедельно");
        assert_eq!(tr("uk", "rec.freq.weekly").unwrap(), "щотижня");
        assert_eq!(tr("de", "rec.freq.weekly").unwrap(), "wöchentlich");
        assert_eq!(tr("de", "rec.monthly_on_day").unwrap(), "monatlich am {}.");
        assert_eq!(tr("ru", "rec.preset.weekdays").unwrap(), "будни");
        assert_eq!(tr("uk", "rec.preset.weekdays").unwrap(), "будні");
        assert_eq!(tr("en", "rec.ends.never").unwrap(), "Never");
        assert_eq!(tr("de", "rec.ends.on_date").unwrap(), "Am Datum");
        assert_eq!(
            fmt_msg(&tr("de", "rec.monthly_on_nth").unwrap(), &["2.", "Fr"]),
            "monatlich am 2. Fr"
        );
        assert_eq!(
            fmt_msg(&tr("ru", "rec.monthly_on_nth").unwrap(), &["2-й", "пт"]),
            "ежемесячно: 2-й пт"
        );
        // the description fragments render through fmt_msg
        assert_eq!(
            fmt_msg(&tr("en", "rec.until_date").unwrap(), &["12 Dec 2026"]),
            " until 12 Dec 2026"
        );
        assert_eq!(fmt_msg(&tr("de", "rec.exceptions").unwrap(), &["3"]), "3 Ausnahmen");
    }

    #[test]
    fn join_toast_keys_exist_in_all_catalogs() {
        // task B4: toast action labels (gcalendar_native::toast::action_label)
        let keys = [
            "join.toast.meet",
            "join.toast.teams",
            "join.toast.zoom",
            "join.toast.webex",
            "join.toast.slack",
            "join.toast.jitsi",
            "join.toast.whereby",
            "join.toast.gotomeeting",
            "join.toast.bluejeans",
            "join.toast.discord",
            "join.toast.hangouts",
            "join.toast.loop",
            "join.toast.video",
            "join.toast.snooze",
            "join.toast.open",
            "join.toast.goto",
        ];
        // identical key sets across en/ru/uk (the global parity tests also
        // cover de; repeated here so a future drift names the join.toast keys)
        let e = en();
        for tag in LAUNCH_LOCALES {
            let t = table(tag);
            assert_eq!(
                e.keys().collect::<std::collections::BTreeSet<_>>(),
                t.keys().collect::<std::collections::BTreeSet<_>>(),
                "{tag} key set differs from en"
            );
        }
        // every key present and non-empty in all four locales (de overlay too)
        for tag in SUPPORTED_LOCALES {
            let t = table(tag);
            for k in keys {
                let v = t.get(k).copied();
                assert!(v.is_some_and(|s| !s.is_empty()), "{tag} missing {k}");
            }
        }
        // pinned en values (task B4: toast buttons truncate ~15 chars, so the
        // en label set is pinned to <= 14 chars)
        for k in keys {
            assert!(tr("en", k).unwrap().chars().count() <= 14, "en {k} over the 14-char toast budget");
        }
        assert_eq!(tr("en", "join.toast.zoom").unwrap(), "Join Zoom");
        assert_eq!(tr("en", "join.toast.video").unwrap(), "Join");
        assert_eq!(tr("en", "join.toast.snooze").unwrap(), "Snooze");
        assert_eq!(tr("en", "join.toast.open").unwrap(), "Open event");
        assert_eq!(tr("en", "join.toast.goto").unwrap(), "Go to calendar");
        // ru/uk/de carry their own values (never the en value)
        for k in keys {
            for tag in ["ru", "uk", "de"] {
                assert_ne!(tr(tag, k), tr("en", k), "{tag} did not translate {k}");
            }
        }
    }

    #[test]
    fn format_date_is_date_only_per_locale() {
        // the task-spec anchor: “until 12 Dec 2026”
        let d = chrono::NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        assert_eq!(format_date("en", &d), "12 Dec 2026");
        assert_eq!(format_date("ru", &d), "12 декабря 2026");
        assert_eq!(format_date("uk", &d), "12 грудня 2026");
        assert_eq!(format_date("de", &d), "12. Dezember 2026");
        // unknown tags fall back to the en form; no time component anywhere
        assert_eq!(format_date("xx", &d), "12 Dec 2026");
        for tag in SUPPORTED_LOCALES {
            let s = format_date(tag, &d);
            assert!(!s.contains(':'), "{tag} format_date must not carry a time");
        }
        // single-digit day: no leading zero
        let d2 = chrono::NaiveDate::from_ymd_opt(2027, 1, 5).unwrap();
        assert_eq!(format_date("en", &d2), "5 Jan 2027");
        assert_eq!(format_date("de", &d2), "5. Januar 2027");
    }

    #[test]
    fn ics_import_keys_exist_in_every_locale() {
        // 0.5.2 ICS import: modal title/hint/cancel, status-line counters and
        // parse errors resolve in all four locales.
        let keys = [
            "ics.import",
            "ics.title",
            "ics.path_hint",
            "ics.cancel",
            "ics.path_required",
            "ics.parse_error",
            "ics.no_events",
            "ics.imported",
            "ics.skipped",
            "ics.failed",
        ];
        for tag in SUPPORTED_LOCALES {
            let t = table(tag);
            for key in keys {
                assert!(
                    t.get(key).is_some_and(|value| !value.is_empty()),
                    "{tag} missing {key}"
                );
            }
        }
        assert_eq!(tr("en", "ics.title").unwrap(), "Import .ics");
        assert_eq!(tr("ru", "ics.skipped").unwrap(), "пропущено: {}");
        assert_eq!(tr("uk", "ics.failed").unwrap(), "помилок: {}");
        assert_eq!(tr("de", "ics.path_hint").unwrap(), "Pfad zu einer .ics-Datei");
    }

    fn reminder_keys_are_catalogued_in_every_locale() {
        // 0.5.0: every `reminders.*` key the shell renders resolves in all
        // four locales — never the raw key, never empty, and translated
        // (non-en) for ru/uk/de.
        let keys = [
            "reminders.enabled",
            "reminders.snoozed",
            "reminders.title_toast",
            "reminders.title_snoozed",
            "reminders.title_dismissed",
        ];
        for tag in ["en", "ru", "uk", "de"] {
            for k in &keys {
                let v = tr(tag, k).unwrap_or_else(|| panic!("{tag} missing {k}"));
                assert!(!v.is_empty(), "{tag}: {k} is empty");
                assert_ne!(&v, k, "{tag}: {k} fell back to the key");
                if tag != "en" {
                    assert_ne!(v, tr("en", k).unwrap(), "{tag}: {k} untranslated");
                }
            }
        }
        assert_eq!(tr("en", "reminders.enabled").unwrap(), "Event reminders");
        assert_eq!(tr("ru", "reminders.enabled").unwrap(), "Напоминания о событиях");
        assert_eq!(tr("uk", "reminders.enabled").unwrap(), "Нагадування про події");
        assert_eq!(tr("de", "reminders.enabled").unwrap(), "Ereigniserinnerungen");
    }

    #[test]
    fn obsidian_keys_are_catalogued_in_every_locale() {
        // Obsidian Phase 1 (ROADMAP-0.3): every `obsidian.*` key the vault
        // connector renders resolves in all four locales — never the raw key,
        // never empty. `obsidian.badge` / `obsidian.section` are intentional
        // proper-noun keys ("vault" / "Obsidian") and stay identical everywhere.
        let keys = [
            "obsidian.section",
            "obsidian.enable",
            "obsidian.vault_path",
            "obsidian.note_folder",
            "obsidian.rescan",
            "obsidian.badge",
            "obsidian.daily_note",
            "obsidian.daily_note_missing",
            "obsidian.no_daily_notes",
            "obsidian.scan_ok",
            "obsidian.err_no_path",
            "obsidian.err_not_found",
            "obsidian.err_not_dir",
            "obsidian.err_not_vault",
            "obsidian.read_only",
        ];
        for tag in ["en", "ru", "uk", "de"] {
            for k in &keys {
                let v = tr(tag, k).unwrap_or_else(|| panic!("{tag} missing {k}"));
                assert!(!v.is_empty(), "{tag}: {k} is empty");
                assert_ne!(&v, k, "{tag}: {k} fell back to the key");
            }
        }
        // the proper-noun keys are identical across locales …
        assert_eq!(tr("ru", "obsidian.badge").unwrap(), "vault");
        assert_eq!(tr("uk", "obsidian.section").unwrap(), "Obsidian");
        // … while the real sentences carry their own translations
        for k in [
            "obsidian.enable",
            "obsidian.err_not_vault",
            "obsidian.read_only",
        ] {
            for tag in ["ru", "uk", "de"] {
                assert_ne!(
                    tr(tag, k),
                    tr("en", k),
                    "{tag} did not translate {k}"
                );
            }
        }
    }
    #[test]
    fn moved_calendar_key_exists_and_formats_in_all_locales() {
        for loc in ["en", "ru", "uk", "de"] {
            let tpl = tr(loc, "grid.moved_calendar").unwrap();
            assert!(tpl.contains("{}"), "{loc}: {tpl}");
            let line = fmt_msg(&tpl, &["Work"]);
            assert!(line.contains("Work"), "{loc}: {line}");
            assert!(!line.contains("{}"), "{loc}: unfilled placeholder: {line}");
        }
        for loc in ["ru", "uk", "de"] {
            assert_ne!(tr(loc, "grid.moved_calendar"), tr("en", "grid.moved_calendar"));
        }
    }

}
