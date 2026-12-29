use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use chrono::{DateTime, Datelike, Duration, LocalResult, NaiveDate, NaiveTime, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use tauri::{AppHandle, Manager};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::desktop::autostart::sync_autostart;
use crate::desktop::next_event::compute_taskbar_model;
use crate::desktop::shortcuts::sync_global_shortcut;
use crate::desktop::taskbar_widget::{
    WidgetSharedState, notify_widget_redraw, recreate_taskbar_if_docked, set_taskbar_enabled,
    update_widget_model,
};
use crate::desktop::toast_winrt::dispatch_toast_xml;
use crate::desktop::toast_xml::{
    build_event_toast_xml, build_event_toast_xml_for_record, build_tasks_digest_toast_xml,
};
use crate::desktop::tray::{rebuild_tray_menu, update_tray_tooltip};
use crate::desktop::windows::{request_open_window, update_popover_theme_bg};
use crate::i18n::{strings_for, NativeStrings};
use crate::models::{
    AnimationMode, AppError, AppSettings, CalendarRecord, EventInstance, EventRecord, EventStatus,
    Language, MeetingProvider, RsvpStatus, TimeFormat,
};
use crate::recurrence::{expand_events, is_trigger_due_at_epoch, resolve_popup_triggers};
use crate::state::{AppState, DesktopSignal, SyncSignal};

const TICK_INTERVAL_SECS: u64 = 15;
const OS_WAKE_DRIFT_SECS: i64 = 45;
const NORMAL_FIRE_LOOKBACK_SECS: i64 = 90;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReminderCandidate {
    pub event_id: String,
    pub instance_start: String,
    pub summary: String,
    pub subtitle: String,
    pub meeting_url: Option<String>,
    pub meeting_provider: Option<MeetingProvider>,
    pub location: String,
    pub fire_at: DateTime<Utc>,
    pub reminder_minutes: u32,
    pub all_offsets_to_mark_fired: Vec<u32>,
}

fn local_midnight_today_utc(now: DateTime<Utc>, local_tz: Tz) -> DateTime<Utc> {
    let today_naive = now.with_timezone(&local_tz).date_naive();
    let midnight = today_naive
        .and_hms_opt(0, 0, 0)
        .expect("valid midnight 00:00:00");
    match local_tz.from_local_datetime(&midnight) {
        LocalResult::Single(dt) => dt.with_timezone(&Utc),
        LocalResult::Ambiguous(early, _) => early.with_timezone(&Utc),
        LocalResult::None => midnight.and_utc(),
    }
}

/// Pure reminder selection seam covering normal background ticks and startup/OS-wake catch-up.
///
/// On catch-up (`is_catchup == true`), any unfired reminder today (`fire_at >= today_local_start_utc`)
/// inside `[catchup_start, now + 10s]` is collected even if the event already ended earlier today,
/// while deduplicating multiple missed offsets per `(event_id, instance_start)` into 1 toast
/// (the latest trigger) and returning all missed offsets so they are marked fired together.
pub fn select_due_reminders<F>(
    now: DateTime<Utc>,
    local_tz: Tz,
    is_catchup: bool,
    instances: &[EventInstance],
    event_records: &HashMap<String, EventRecord>,
    calendars: &HashMap<String, CalendarRecord>,
    settings: &AppSettings,
    mut is_fired: F,
) -> Vec<DueReminderCandidate>
where
    F: FnMut(&str, &str, u32) -> bool,
{
    let today_local_date = now.with_timezone(&local_tz).date_naive();
    let today_local_start_utc = local_midnight_today_utc(now, local_tz);
    let window_start = if is_catchup {
        today_local_start_utc
    } else {
        now - Duration::seconds(NORMAL_FIRE_LOOKBACK_SECS)
    };
    let window_end = now + Duration::seconds(10);

    let mut seen_instances: HashSet<(String, String)> = HashSet::new();
    let mut due = Vec::new();

    for inst in instances {
        if inst.status == EventStatus::Cancelled || inst.self_rsvp == RsvpStatus::Declined {
            continue;
        }
        if !is_catchup && !instance_has_not_ended(inst, now, local_tz) {
            continue;
        }
        if !seen_instances.insert((inst.event_id.clone(), inst.start_at.clone())) {
            continue;
        }

        let Some(ev_record) = event_records.get(&inst.event_id) else {
            continue;
        };
        let resolved_ev: Cow<'_, EventRecord> = if ev_record.is_all_day == inst.is_all_day {
            Cow::Borrowed(ev_record)
        } else {
            let mut cloned = ev_record.clone();
            cloned.is_all_day = inst.is_all_day;
            Cow::Owned(cloned)
        };
        let cal = calendars.get(&inst.calendar_id);
        let triggers = resolve_popup_triggers(resolved_ev.as_ref(), cal, &inst.start_at, local_tz);

        let due_triggers: Vec<_> = triggers
            .into_iter()
            .filter(|trig| {
                is_trigger_due_at_epoch(
                    trig.fire_at,
                    window_start,
                    window_end,
                    local_tz,
                    is_catchup,
                    today_local_date,
                ) && !is_fired(&inst.event_id, &inst.start_at, trig.reminder_minutes)
            })
            .collect();

        let Some(latest) = due_triggers.last() else {
            continue;
        };

        let title = if inst.summary.trim().is_empty() {
            match settings.language {
                Language::Id => "(Tanpa judul)".to_string(),
                Language::En => "(Untitled)".to_string(),
                Language::Ru => "(Без названия)".to_string(),
                Language::Uk => "(Без назви)".to_string(),
                Language::De => "(Ohne Titel)".to_string(),
            }
        } else {
            inst.summary.trim().to_string()
        };
        let subtitle = format_event_subtitle(
            inst,
            latest.reminder_minutes,
            now,
            is_catchup,
            local_tz,
            settings,
        );
        let all_offsets_to_mark_fired = due_triggers.iter().map(|t| t.reminder_minutes).collect();

        due.push(DueReminderCandidate {
            event_id: inst.event_id.clone(),
            instance_start: inst.start_at.clone(),
            summary: title,
            subtitle,
            meeting_url: inst.meeting_url.clone(),
            meeting_provider: inst.meeting_provider,
            location: inst.location.clone(),
            fire_at: latest.fire_at,
            reminder_minutes: latest.reminder_minutes,
            all_offsets_to_mark_fired,
        });
    }

    due
}

pub fn spawn_desktop_loop(
    app: AppHandle,
    mut rx: UnboundedReceiver<DesktopSignal>,
    shared: Arc<WidgetSharedState>,
) {
    tauri::async_runtime::spawn(async move {
        let mut last_utc = Utc::now();
        let mut last_instant = Instant::now();
        let mut last_lang = *shared.lang.read().unwrap_or_else(|e| e.into_inner());
        let mut last_placement = *shared.placement.read().unwrap_or_else(|e| e.into_inner());
        let mut last_animation_mode = *shared
            .animation_mode
            .read()
            .unwrap_or_else(|e| e.into_inner());
        let mut last_shortcut = shared
            .quick_add_shortcut
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone();

        // Initial startup tick runs in catch-up mode so earlier reminders today fire once.
        let _ = run_tick(&app, &shared, true);

        loop {
            let sleep = tokio::time::sleep(StdDuration::from_secs(TICK_INTERVAL_SECS));
            tokio::pin!(sleep);

            tokio::select! {
                _ = &mut sleep => {}
                _ = shared.wake_notify.notified() => {}
                maybe_sig = rx.recv() => {
                    let Some(sig) = maybe_sig else {
                        break;
                    };
                    handle_desktop_signal(
                        &app,
                        &shared,
                        sig,
                        &mut last_lang,
                        &mut last_placement,
                        &mut last_animation_mode,
                        &mut last_shortcut,
                    );
                    while let Ok(next_sig) = rx.try_recv() {
                        handle_desktop_signal(
                            &app,
                            &shared,
                            next_sig,
                            &mut last_lang,
                            &mut last_placement,
                            &mut last_animation_mode,
                            &mut last_shortcut,
                        );
                    }
                }
            }

            let now_utc = Utc::now();
            let wall_elapsed = (now_utc - last_utc).num_seconds();
            let mono_elapsed = last_instant.elapsed().as_secs() as i64;
            let drift = wall_elapsed - mono_elapsed;
            last_utc = now_utc;
            last_instant = Instant::now();

            let is_os_wake = drift > OS_WAKE_DRIFT_SECS;
            if is_os_wake {
                if let Some(state) = app.try_state::<AppState>() {
                    let _ = state.sync_tx.send(SyncSignal::PullNow {
                        reason: "os_wake".to_string(),
                    });
                }
            }

            let _ = run_tick(&app, &shared, is_os_wake);
        }
    });
}

fn handle_desktop_signal(
    app: &AppHandle,
    shared: &Arc<WidgetSharedState>,
    sig: DesktopSignal,
    last_lang: &mut Language,
    last_placement: &mut crate::models::TaskbarPlacement,
    last_animation_mode: &mut AnimationMode,
    last_shortcut: &mut String,
) {
    match sig {
        DesktopSignal::RefreshTaskbarAndReminders => {
            shared.wake_notify.notify_one();
        }
        DesktopSignal::SettingsChanged(settings) => {
            if let Ok(mut g) = shared.theme_mode.write() {
                *g = settings.theme;
            }
            if let Ok(mut g) = shared.lang.write() {
                *g = settings.language;
            }
            if let Ok(mut g) = shared.placement.write() {
                *g = settings.taskbar_placement;
            }
            if let Ok(mut g) = shared.animation_mode.write() {
                *g = settings.animation_mode;
            }
            if let Ok(mut g) = shared.quick_add_shortcut.write() {
                *g = settings.quick_add_shortcut.clone();
            }

            let lang_changed = *last_lang != settings.language;
            let shortcut_changed = *last_shortcut != settings.quick_add_shortcut;
            let anim_off_changed =
                (*last_animation_mode == AnimationMode::Off) != (settings.animation_mode == AnimationMode::Off);
            if lang_changed {
                *last_lang = settings.language;
            }
            if shortcut_changed {
                *last_shortcut = settings.quick_add_shortcut.clone();
                sync_global_shortcut(app, &settings.quick_add_shortcut);
            }
            *last_animation_mode = settings.animation_mode;

            if lang_changed || shortcut_changed {
                rebuild_tray_menu(app, settings.language, &settings.quick_add_shortcut);
            }
            if *last_placement != settings.taskbar_placement || anim_off_changed {
                *last_placement = settings.taskbar_placement;
                recreate_taskbar_if_docked(app);
            }
            sync_autostart(app, settings.autostart);
            update_popover_theme_bg(app);
            notify_widget_redraw(shared);
        }
        DesktopSignal::OpenWindow { kind, focus } => {
            request_open_window(app, kind, focus);
        }
        DesktopSignal::TriggerTestToast => {
            let lang = *last_lang;
            let _ = send_test_toast(app, lang);
        }
        DesktopSignal::TaskbarEnabledChanged(enabled) => {
            set_taskbar_enabled(app, shared, enabled);
        }
    }
}

pub fn send_test_toast(app: &AppHandle, lang: Language) -> Result<(), AppError> {
    let now = Utc::now();
    let settings = app
        .try_state::<AppState>()
        .and_then(|s| s.db.get_settings().ok())
        .unwrap_or_default();

    let (default_title, default_subtitle) = match lang {
        Language::Id => (
            "Tes Notifikasi gcalendar",
            "Pengingat desktop aktif & tombol aksi berfungsi",
        ),
        Language::En => (
            "gcalendar Test Notification",
            "Desktop reminders are active & action buttons work",
        ),
        Language::Ru => (
            "Тестовое уведомление gcalendar",
            "Напоминания рабочего стола активны и кнопки действий работают",
        ),
        Language::Uk => (
            "Тестове сповіщення gcalendar",
            "Сповіщення робочого столу активні та кнопки дій працюють",
        ),
        Language::De => (
            "gcalendar-Testbenachrichtigung",
            "Desktop-Erinnerungen sind aktiv und Aktionsbuttons funktionieren",
        ),
    };

    let mut target_id = "demo_evt_meet_sync".to_string();
    let mut target_start = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut title = default_title.to_string();
    let mut subtitle = default_subtitle.to_string();
    let mut meeting_url: Option<String> = None;
    let mut meeting_provider: Option<MeetingProvider> = None;
    let mut location = String::new();

    if let Some(state) = app.try_state::<AppState>() {
        let local_tz: Tz = state.local_tz.parse().unwrap_or(chrono_tz::UTC);
        if let Ok(calendars) = state.db.list_calendars() {
            let cal_map: HashMap<String, CalendarRecord> =
                calendars.iter().map(|c| (c.id.clone(), c.clone())).collect();
            let selected_ids: Vec<String> = calendars
                .iter()
                .filter(|c| c.is_selected)
                .map(|c| c.id.clone())
                .collect();
            let range_start = now - Duration::hours(1);
            let range_end = now + Duration::days(7);
            if let Ok((masters, exceptions)) =
                state
                    .db
                    .list_events_for_expansion(range_start, range_end, Some(&selected_ids))
            {
                let instances = expand_events(
                    &masters,
                    &exceptions,
                    &cal_map,
                    range_start,
                    range_end,
                    local_tz,
                );
                let active: Vec<&EventInstance> = instances
                    .iter()
                    .filter(|i| {
                        i.status != EventStatus::Cancelled && i.self_rsvp != RsvpStatus::Declined
                    })
                    .collect();
                if let Some(chosen) = active
                    .iter()
                    .copied()
                    .find(|i| i.meeting_url.is_some())
                    .or_else(|| active.first().copied())
                {
                    target_id = chosen.event_id.clone();
                    target_start = chosen.start_at.clone();
                    if !chosen.summary.trim().is_empty() {
                        title = format!("{default_title}: {}", chosen.summary.trim());
                    }
                    subtitle = format_event_subtitle(chosen, 10, now, false, local_tz, &settings);
                    meeting_url = chosen.meeting_url.clone();
                    meeting_provider = chosen.meeting_provider;
                    location = chosen.location.clone();
                } else if let Ok(Some(demo)) = state.db.get_event("demo_evt_meet_sync") {
                    target_id = demo.id;
                    target_start = demo.start_at;
                    let (url, prov) = crate::recurrence::extract_meeting_url(
                        demo.conference_url.as_deref(),
                        demo.conference_data_json.as_deref(),
                        &demo.location,
                        &demo.description,
                    );
                    meeting_url = url;
                    meeting_provider = prov;
                    location = demo.location;
                }
            }
        }
    }

    let xml = build_event_toast_xml(
        &target_id,
        &target_start,
        &title,
        &subtitle,
        meeting_url.as_deref(),
        meeting_provider,
        &location,
        settings.snooze_minutes,
        lang,
    );
    dispatch_toast_xml(&xml, Some("gcal_test_toast"), Some("reminders"))
}

fn format_local_hhmm(dt: DateTime<Utc>, local_tz: Tz, time_format: TimeFormat) -> String {
    let local = dt.with_timezone(&local_tz);
    let h = local.hour();
    let m = local.minute();
    match time_format {
        TimeFormat::H24 => format!("{h:02}:{m:02}"),
        TimeFormat::H12 => {
            let period = if h >= 12 { "PM" } else { "AM" };
            let h12 = if h.is_multiple_of(12) { 12 } else { h % 12 };
            format!("{h12}:{m:02} {period}")
        }
    }
}

fn format_lead_duration(mins: u32, s: &NativeStrings, lang: Language) -> String {
    if mins == 0 {
        return s.toast_now.to_string();
    }
    if mins < 60 {
        return s.toast_in_minutes_fmt.replace("{n}", &mins.to_string());
    }
    if mins >= 10_080 && mins.is_multiple_of(10_080) {
        let weeks = mins / 10_080;
        return match lang {
            Language::Id => format!("{weeks} minggu lagi"),
            Language::En => {
                if weeks == 1 {
                    "In 1 week".to_string()
                } else {
                    format!("In {weeks} weeks")
                }
            }
            Language::Ru => format!("через {weeks} нед."),
            Language::Uk => format!("через {weeks} тиж."),
            Language::De => {
                if weeks == 1 {
                    "In 1 Woche".to_string()
                } else {
                    format!("In {weeks} Wochen")
                }
            }
        };
    }
    if mins >= 1_440 {
        let days = mins / 1_440;
        let rem_hours = (mins % 1_440) / 60;
        return match lang {
            Language::Id => {
                if rem_hours == 0 {
                    format!("{days} hari lagi")
                } else {
                    format!("{days} hari {rem_hours} jam lagi")
                }
            }
            Language::En => {
                if rem_hours == 0 {
                    if days == 1 {
                        "In 1 day".to_string()
                    } else {
                        format!("In {days} days")
                    }
                } else {
                    format!("In {days}d {rem_hours}h")
                }
            }
            Language::Ru => {
                if rem_hours == 0 {
                    format!("через {days} дн.")
                } else {
                    format!("через {days} дн. {rem_hours} ч.")
                }
            }
            Language::Uk => {
                if rem_hours == 0 {
                    format!("через {days} дн.")
                } else {
                    format!("через {days} дн. {rem_hours} год.")
                }
            }
            Language::De => {
                if rem_hours == 0 {
                    if days == 1 {
                        "In 1 Tag".to_string()
                    } else {
                        format!("In {days} Tage")
                    }
                } else if days == 1 {
                    format!("In 1 Tag {rem_hours} Stunden")
                } else {
                    format!("In {days} Tage {rem_hours} Stunden")
                }
            }
        };
    }
    let hours = mins / 60;
    let rem_mins = mins % 60;
    match lang {
        Language::Id => {
            if rem_mins == 0 {
                format!("{hours} jam lagi")
            } else {
                format!("{hours} jam {rem_mins} menit lagi")
            }
        }
        Language::En => {
            if rem_mins == 0 {
                if hours == 1 {
                    "In 1 hour".to_string()
                } else {
                    format!("In {hours} hours")
                }
            } else {
                format!("In {hours}h {rem_mins}m")
            }
        }
        Language::Ru => {
            if rem_mins == 0 {
                format!("через {hours} ч.")
            } else {
                format!("через {hours} ч. {rem_mins} мин.")
            }
        }
        Language::Uk => {
            if rem_mins == 0 {
                format!("через {hours} год.")
            } else {
                format!("через {hours} год. {rem_mins} хв.")
            }
        }
        Language::De => {
            if rem_mins == 0 {
                if hours == 1 {
                    "In 1 Stunde".to_string()
                } else {
                    format!("In {hours} Stunden")
                }
            } else {
                format!("In {hours} Std. {rem_mins} Min.")
            }
        }
    }
}

fn format_date_prefix(date: NaiveDate, today_local: NaiveDate, lang: Language) -> String {
    if date == today_local + Duration::days(1) {
        return strings_for(lang).taskbar_tomorrow_prefix.to_string();
    }
    const MONTHS_ID: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
    ];
    const MONTHS_EN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    const MONTHS_RU: [&str; 12] = [
        "января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября",
        "октября", "ноября", "декабря",
    ];
    const MONTHS_UK: [&str; 12] = [
        "січня", "лютого", "березня", "квітня", "травня", "червня", "липня", "серпня", "вересня",
        "жовтня", "листопада", "грудня",
    ];
    const MONTHS_DE: [&str; 12] = [
        "Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September",
        "Oktober", "November", "Dezember",
    ];
    let idx = date.month0() as usize;
    let base = match lang {
        Language::Id => format!("{} {}", date.day(), MONTHS_ID[idx]),
        Language::En => format!("{} {}", MONTHS_EN[idx], date.day()),
        Language::Ru => format!("{} {}", date.day(), MONTHS_RU[idx]),
        Language::Uk => format!("{} {}", date.day(), MONTHS_UK[idx]),
        Language::De => format!("{} {}", date.day(), MONTHS_DE[idx]),
    };
    if date.year() != today_local.year() {
        format!("{base} {}", date.year())
    } else {
        base
    }
}

pub fn format_event_subtitle(
    inst: &EventInstance,
    reminder_minutes: u32,
    now: DateTime<Utc>,
    is_catchup: bool,
    local_tz: Tz,
    settings: &AppSettings,
) -> String {
    let s = strings_for(settings.language);
    let today_local = now.with_timezone(&local_tz).date_naive();

    if inst.is_all_day {
        let mut parts = vec![format_lead_duration(reminder_minutes, s, settings.language)];
        if let Some(ymd) = inst.start_at.get(..10) {
            if let Ok(sd) = NaiveDate::parse_from_str(ymd, "%Y-%m-%d") {
                if sd != today_local {
                    parts.push(format_date_prefix(sd, today_local, settings.language));
                }
            }
        }
        if !inst.location.trim().is_empty() {
            parts.push(inst.location.trim().to_string());
        }
        parts.join(" · ")
    } else if let (Ok(st), Ok(en)) = (
        DateTime::parse_from_rfc3339(&inst.start_at),
        DateTime::parse_from_rfc3339(&inst.end_at),
    ) {
        let st_utc = st.with_timezone(&Utc);
        let en_utc = en.with_timezone(&Utc);
        let prefix = if en_utc <= now {
            s.toast_missed.to_string()
        } else if st_utc <= now {
            s.toast_in_progress.to_string()
        } else if is_catchup {
            let mins = (((st_utc - now).num_seconds().max(0) + 59) / 60).min(i64::from(u32::MAX)) as u32;
            format_lead_duration(mins, s, settings.language)
        } else {
            format_lead_duration(reminder_minutes, s, settings.language)
        };
        let range = format!(
            "{} - {}",
            format_local_hhmm(st_utc, local_tz, settings.time_format),
            format_local_hhmm(en_utc, local_tz, settings.time_format),
        );
        let st_local_date = st_utc.with_timezone(&local_tz).date_naive();
        let when = if st_local_date != today_local {
            format!(
                "{}, {range}",
                format_date_prefix(st_local_date, today_local, settings.language)
            )
        } else {
            range
        };
        if inst.location.trim().is_empty() {
            format!("{prefix} · {when}")
        } else {
            format!("{prefix} · {when} · {}", inst.location.trim())
        }
    } else {
        format_lead_duration(reminder_minutes, s, settings.language)
    }
}

pub fn format_snooze_subtitle(
    ev: &EventRecord,
    instance_start: &str,
    now: DateTime<Utc>,
    local_tz: Tz,
    settings: &AppSettings,
) -> String {
    let s = strings_for(settings.language);
    let today_local = now.with_timezone(&local_tz).date_naive();
    let mut parts: Vec<String> = Vec::new();

    if ev.is_all_day {
        if let Some(ymd) = instance_start.get(..10).or_else(|| ev.start_at.get(..10)) {
            if let Ok(d) = NaiveDate::parse_from_str(ymd, "%Y-%m-%d") {
                if d != today_local {
                    parts.push(format_date_prefix(d, today_local, settings.language));
                }
            }
        }
        parts.push(s.toast_all_day.to_string());
    } else if let Ok(st) = DateTime::parse_from_rfc3339(instance_start)
        .or_else(|_| DateTime::parse_from_rfc3339(&ev.start_at))
    {
        let st_utc = st.with_timezone(&Utc);
        let en_utc = if let (Ok(ev_s), Ok(ev_e)) = (
            DateTime::parse_from_rfc3339(&ev.start_at),
            DateTime::parse_from_rfc3339(&ev.end_at),
        ) {
            st_utc + (ev_e.with_timezone(&Utc) - ev_s.with_timezone(&Utc)).max(Duration::zero())
        } else {
            st_utc
        };
        let range = if en_utc > st_utc {
            format!(
                "{} - {}",
                format_local_hhmm(st_utc, local_tz, settings.time_format),
                format_local_hhmm(en_utc, local_tz, settings.time_format),
            )
        } else {
            format_local_hhmm(st_utc, local_tz, settings.time_format)
        };
        let st_date = st_utc.with_timezone(&local_tz).date_naive();
        if st_date != today_local {
            parts.push(format!(
                "{}, {range}",
                format_date_prefix(st_date, today_local, settings.language)
            ));
        } else {
            parts.push(range);
        }
    } else {
        parts.push(s.toast_now.to_string());
    }

    if !ev.location.trim().is_empty() {
        parts.push(ev.location.trim().to_string());
    }
    parts.join(" · ")
}

pub fn is_daily_digest_due(
    now: DateTime<Utc>,
    local_tz: Tz,
    target_hhmm: &str,
    last_digest_ymd: Option<&str>,
) -> Option<String> {
    let local_now = now.with_timezone(&local_tz);
    let local_date = local_now.date_naive();
    let today_ymd = local_date.format("%Y-%m-%d").to_string();
    if last_digest_ymd == Some(today_ymd.as_str()) {
        return None;
    }
    let target_time = NaiveTime::parse_from_str(target_hhmm.trim(), "%H:%M")
        .unwrap_or_else(|_| NaiveTime::from_hms_opt(8, 0, 0).expect("valid 08:00"));
    let target_naive = local_date.and_time(target_time);
    let target_fire_at = match local_tz.from_local_datetime(&target_naive) {
        LocalResult::Single(dt) => dt.with_timezone(&Utc),
        LocalResult::Ambiguous(early, _) => early.with_timezone(&Utc),
        LocalResult::None => {
            let shifted = target_naive + Duration::hours(1);
            match local_tz.from_local_datetime(&shifted) {
                LocalResult::Single(dt) => dt.with_timezone(&Utc),
                LocalResult::Ambiguous(early, _) => early.with_timezone(&Utc),
                LocalResult::None => target_naive.and_utc(),
            }
        }
    };
    if now.timestamp() >= target_fire_at.timestamp() {
        Some(today_ymd)
    } else {
        None
    }
}

fn instance_has_not_ended(inst: &EventInstance, now: DateTime<Utc>, local_tz: Tz) -> bool {
    if inst.is_all_day {
        if let Some(end_ymd) = inst.end_at.get(..10) {
            if let Ok(end_date) = chrono::NaiveDate::parse_from_str(end_ymd, "%Y-%m-%d") {
                return now.with_timezone(&local_tz).date_naive() < end_date;
            }
        }
        return true;
    }
    DateTime::parse_from_rfc3339(&inst.end_at)
        .map(|dt| dt.with_timezone(&Utc) > now)
        .unwrap_or(true)
}

fn run_tick(
    app: &AppHandle,
    shared: &Arc<WidgetSharedState>,
    is_catchup: bool,
) -> Result<(), AppError> {
    let Some(state) = app.try_state::<AppState>() else {
        return Ok(());
    };
    let now = Utc::now();
    let settings = state.db.get_settings()?;
    let local_tz: Tz = state.local_tz.parse().unwrap_or(chrono_tz::UTC);
    let calendars = state.db.list_calendars()?;
    let cal_map: HashMap<String, CalendarRecord> =
        calendars.iter().map(|c| (c.id.clone(), c.clone())).collect();
    let selected_ids: Vec<String> = calendars
        .iter()
        .filter(|c| c.is_selected)
        .map(|c| c.id.clone())
        .collect();

    let range_start = now - Duration::hours(24);
    // Cover Google Calendar's max 4-week (40,320m) reminder offset plus 1 day TZ margin.
    let range_end = now + Duration::days(29);
    let (masters, exceptions) =
        state
            .db
            .list_events_for_expansion(range_start, range_end, Some(&selected_ids))?;
    let instances = expand_events(
        &masters,
        &exceptions,
        &cal_map,
        range_start,
        range_end,
        local_tz,
    );

    // 1. Update Taskbar Widget / Floating Pill & Tray Tooltip
    let model = compute_taskbar_model(
        now,
        local_tz,
        &instances,
        settings.language,
        settings.time_format,
    );
    update_tray_tooltip(app, &model.tooltip);
    update_widget_model(shared, model);

    // 2. Evaluate Event Popup Reminders (normal or startup/OS-wake catch-up with anti-spam)
    let now_iso = now.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    let mut event_cache = HashMap::new();
    for ev in masters.into_iter().chain(exceptions.into_iter()) {
        event_cache.insert(ev.id.clone(), ev);
    }

    let candidates = select_due_reminders(
        now,
        local_tz,
        is_catchup,
        &instances,
        &event_cache,
        &cal_map,
        &settings,
        |eid, start, mins| {
            state
                .db
                .is_reminder_fired(eid, start, mins)
                .unwrap_or(false)
        },
    );

    for cand in candidates {
        let xml = build_event_toast_xml(
            &cand.event_id,
            &cand.instance_start,
            &cand.summary,
            &cand.subtitle,
            cand.meeting_url.as_deref(),
            cand.meeting_provider,
            &cand.location,
            settings.snooze_minutes,
            settings.language,
        );
        let tag = format!("{}_{}_{}", cand.event_id, cand.instance_start, cand.reminder_minutes);
        if dispatch_toast_xml(&xml, Some(&tag), Some("reminders")).is_ok() {
            for offset in cand.all_offsets_to_mark_fired {
                let _ = state.db.mark_reminder_fired(
                    &cand.event_id,
                    &cand.instance_start,
                    offset,
                    &now_iso,
                );
            }
        }
    }

    // 3. Evaluate Due Snoozed Reminders
    let due_snoozes = state.db.list_due_snoozed_reminders(&now_iso)?;
    for snooze in due_snoozes {
        if let Some(ev) = state.db.get_event(&snooze.event_id)? {
            if ev.status != EventStatus::Cancelled && ev.self_rsvp != RsvpStatus::Declined {
                let title = if ev.summary.trim().is_empty() {
                    "gcalendar"
                } else {
                    ev.summary.trim()
                };
                let subtitle =
                    format_snooze_subtitle(&ev, &snooze.instance_start, now, local_tz, &settings);
                let xml = build_event_toast_xml_for_record(
                    &ev,
                    &snooze.instance_start,
                    title,
                    &subtitle,
                    settings.snooze_minutes,
                    settings.language,
                );
                let _ = dispatch_toast_xml(&xml, Some(&snooze.id), Some("reminders"));
            }
        }
        let _ = state.db.mark_snoozed_fired(&snooze.id);
    }

    // 4. Daily Google Tasks Digest (once per local YYYY-MM-DD, recorded only if dispatched)
    if settings.daily_tasks_reminder_enabled {
        let last_date = state
            .db
            .get_setting_raw("last_task_digest_date")?
            .map(|raw| serde_json::from_str::<String>(&raw).unwrap_or(raw));
        if let Some(today_ymd) = is_daily_digest_due(
            now,
            local_tz,
            &settings.daily_tasks_reminder_time,
            last_date.as_deref(),
        ) {
            let due_tasks = state.db.list_tasks_due_on_or_before(&today_ymd)?;
            if !due_tasks.is_empty() {
                let xml = build_tasks_digest_toast_xml(due_tasks.len(), settings.language);
                if dispatch_toast_xml(&xml, Some(&format!("tasks_{today_ymd}")), Some("tasks"))
                    .is_ok()
                {
                    let encoded = serde_json::to_string(&today_ymd)?;
                    let _ = state.db.set_setting_raw("last_task_digest_date", &encoded);
                }
            }
        }
    }

    Ok(())
}
