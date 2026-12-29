use chrono::{DateTime, Duration, NaiveDate, Timelike, Utc};
use chrono_tz::Tz;

use crate::i18n::strings_for;
use crate::models::{
    EventInstance, EventStatus, Language, RsvpStatus, TaskbarRenderModel, TimeFormat,
};

const PREEMPT_WINDOW_SECS: i64 = 15 * 60;
const NEUTRAL_ACCENT_HEX: &str = "#1A73E8";

struct TimedEntry<'a> {
    inst: &'a EventInstance,
    start: DateTime<Utc>,
    end: DateTime<Utc>,
}

fn event_title(inst: &EventInstance, lang: Language) -> &str {
    let trimmed = inst.summary.trim();
    if trimmed.is_empty() {
        match lang {
            Language::Id => "(Tanpa judul)",
            Language::En => "(Untitled)",
            Language::Ru => "(Без названия)",
            Language::Uk => "(Без назви)",
            Language::De => "(Ohne Titel)",
        }
    } else {
        trimmed
    }
}

fn format_local_time(dt_utc: DateTime<Utc>, local_tz: Tz, time_format: TimeFormat) -> String {
    let local = dt_utc.with_timezone(&local_tz);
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

fn format_time_range(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    local_tz: Tz,
    time_format: TimeFormat,
) -> String {
    let s = format_local_time(start, local_tz, time_format);
    let e = format_local_time(end, local_tz, time_format);
    format!("{s} - {e}")
}

fn format_relative_wait(diff_secs: i64, lang: Language) -> String {
    let total_mins = (diff_secs / 60).max(1);
    let hours = total_mins / 60;
    let mins = total_mins % 60;
    match lang {
        Language::Id => {
            if hours > 0 && mins > 0 {
                format!("{hours}j {mins} mnt lagi")
            } else if hours > 0 {
                format!("{hours} jam lagi")
            } else {
                format!("{mins} mnt lagi")
            }
        }
        Language::En => {
            if hours > 0 && mins > 0 {
                format!("in {hours}h {mins}m")
            } else if hours > 0 {
                format!("in {hours}h")
            } else {
                format!("in {mins}m")
            }
        }
        Language::Ru => {
            if hours > 0 && mins > 0 {
                format!("через {hours} ч. {mins} мин.")
            } else if hours > 0 {
                format!("через {hours} ч.")
            } else {
                format!("через {mins} мин.")
            }
        }
        Language::Uk => {
            if hours > 0 && mins > 0 {
                format!("через {hours} год. {mins} хв.")
            } else if hours > 0 {
                format!("через {hours} год.")
            } else {
                format!("через {mins} хв.")
            }
        }
        Language::De => {
            if hours > 0 && mins > 0 {
                format!("in {hours} Std. {mins} Min.")
            } else if hours > 0 {
                format!("in {hours} Std.")
            } else {
                format!("in {mins} Min.")
            }
        }
    }
}

fn append_all_day_tooltip(tooltip: &mut String, all_day_today: &[&EventInstance], lang: Language) {
    if all_day_today.is_empty() {
        return;
    }
    let titles: Vec<&str> = all_day_today
        .iter()
        .map(|ev| event_title(ev, lang))
        .collect();
    let label = match lang {
        Language::Id => "Sepanjang hari",
        Language::En => "All day",
        Language::Ru => "Весь день",
        Language::Uk => "Весь день",
        Language::De => "Ganztägig",
    };
    if !tooltip.is_empty() {
        tooltip.push('\n');
    }
    tooltip.push_str(&format!("{label}: {}", titles.join(", ")));
}

fn find_overlapping_cluster<'a>(
    timed: &'a [TimedEntry<'a>],
    primary: &'a TimedEntry<'a>,
    now: DateTime<Utc>,
    local_tz: Tz,
) -> Vec<&'a TimedEntry<'a>> {
    let primary_date = primary.start.with_timezone(&local_tz).date_naive();
    let same_day_active: Vec<&TimedEntry<'a>> = timed
        .iter()
        .filter(|e| {
            e.end > now && e.start.with_timezone(&local_tz).date_naive() == primary_date
        })
        .collect();

    let mut in_cluster = vec![false; same_day_active.len()];
    let mut queue: Vec<&TimedEntry<'a>> = Vec::new();
    for (i, e) in same_day_active.iter().enumerate() {
        if std::ptr::eq(e.inst, primary.inst) {
            in_cluster[i] = true;
            queue.push(e);
        }
    }

    let mut head = 0;
    while head < queue.len() {
        let cur = queue[head];
        head += 1;
        for (i, cand) in same_day_active.iter().enumerate() {
            if !in_cluster[i] && cand.start < cur.end && cur.start < cand.end {
                in_cluster[i] = true;
                queue.push(cand);
            }
        }
    }

    let mut overlaps: Vec<&TimedEntry<'a>> = same_day_active
        .into_iter()
        .enumerate()
        .filter(|(i, e)| in_cluster[*i] && !std::ptr::eq(e.inst, primary.inst))
        .map(|(_, e)| e)
        .collect();
    overlaps.sort_by(|a, b| cmp_timed(a, b));
    overlaps
}

fn title_with_overlap_badge(inst: &EventInstance, overlap_count: usize, lang: Language) -> String {
    let title = event_title(inst, lang);
    if overlap_count == 0 {
        title.to_string()
    } else {
        format!("{title} (+{overlap_count})")
    }
}

fn build_event_tooltip(
    primary: &str,
    entry: &TimedEntry<'_>,
    overlaps: &[&TimedEntry<'_>],
    local_tz: Tz,
    time_format: TimeFormat,
    all_day_today: &[&EventInstance],
    lang: Language,
) -> String {
    let range = format_time_range(entry.start, entry.end, local_tz, time_format);
    let mut tooltip = format!("{primary}\n{range}");
    let loc = entry.inst.location.trim();
    if !loc.is_empty() {
        tooltip.push_str(&format!(" · {loc}"));
    }
    if !overlaps.is_empty() {
        let header = match lang {
            Language::Id => "Jadwal bersamaan:",
            Language::En => "Overlapping:",
            Language::Ru => "Перекрытия:",
            Language::Uk => "Перекривання:",
            Language::De => "Überlappungen:",
        };
        tooltip.push('\n');
        tooltip.push_str(header);
        for ov in overlaps {
            let ov_range = format_time_range(ov.start, ov.end, local_tz, time_format);
            let ov_title = event_title(ov.inst, lang);
            tooltip.push_str(&format!("\n• {ov_range} · {ov_title}"));
        }
    }
    append_all_day_tooltip(&mut tooltip, all_day_today, lang);
    tooltip
}

fn cmp_timed(a: &TimedEntry<'_>, b: &TimedEntry<'_>) -> std::cmp::Ordering {
    let dur_a = a.end - a.start;
    let dur_b = b.end - b.start;
    a.start
        .cmp(&b.start)
        .then_with(|| dur_a.cmp(&dur_b))
        .then_with(|| a.inst.summary.cmp(&b.inst.summary))
}

/// Computes the Windows 11 taskbar widget / floating pill display model from expanded event instances.
///
/// Priority order: `UpcomingSoon (<15m preempts Live) -> Live -> NextToday -> FirstTomorrow -> FreeToday`.
/// All-day events never overshadow timed events and appear in the tooltip only.
pub fn compute_taskbar_model(
    now: DateTime<Utc>,
    local_tz: Tz,
    instances: &[EventInstance],
    lang: Language,
    time_format: TimeFormat,
) -> TaskbarRenderModel {
    let s = strings_for(lang);
    let local_now = now.with_timezone(&local_tz);
    let today = local_now.date_naive();
    let tomorrow = today + Duration::days(1);

    let mut timed: Vec<TimedEntry<'_>> = Vec::new();
    let mut all_day_today: Vec<&EventInstance> = Vec::new();

    for inst in instances {
        if inst.status == EventStatus::Cancelled || inst.self_rsvp == RsvpStatus::Declined {
            continue;
        }
        if inst.is_all_day {
            let Some(start_str) = inst.start_at.get(..10) else {
                continue;
            };
            let Some(end_str) = inst.end_at.get(..10) else {
                continue;
            };
            if let (Ok(start_date), Ok(end_date)) = (
                NaiveDate::parse_from_str(start_str, "%Y-%m-%d"),
                NaiveDate::parse_from_str(end_str, "%Y-%m-%d"),
            ) {
                if start_date <= today && today < end_date {
                    all_day_today.push(inst);
                }
            }
            continue;
        }

        let (Ok(start_dt), Ok(end_dt)) = (
            DateTime::parse_from_rfc3339(&inst.start_at),
            DateTime::parse_from_rfc3339(&inst.end_at),
        ) else {
            continue;
        };
        let start = start_dt.with_timezone(&Utc);
        let end = end_dt.with_timezone(&Utc).max(start);
        timed.push(TimedEntry { inst, start, end });
    }

    // 1. UpcomingSoon: 0 < (start - now) < 15 minutes (preempts Live)
    if let Some(soon) = timed
        .iter()
        .filter(|e| {
            let diff = (e.start - now).num_seconds();
            diff > 0 && diff < PREEMPT_WINDOW_SECS
        })
        .min_by(|a, b| cmp_timed(a, b))
    {
        let diff_secs = (soon.start - now).num_seconds();
        let mins = (diff_secs / 60).max(1);
        let overlaps = find_overlapping_cluster(&timed, soon, now, local_tz);
        let title = title_with_overlap_badge(soon.inst, overlaps.len(), lang);
        let primary_text = match lang {
            Language::Id => format!("{title} · {mins} {}", s.taskbar_min_unit),
            Language::En => format!("{title} · {}{mins}{}", s.taskbar_in_prefix, s.taskbar_min_unit),
            Language::Ru => format!("{title} · через {mins} мин"),
            Language::Uk => format!("{title} · за {mins} хв"),
            Language::De => format!("{title} · in {mins} Min."),
        };
        let secondary_text = format_time_range(soon.start, soon.end, local_tz, time_format);
        let tooltip = build_event_tooltip(
            &primary_text,
            soon,
            &overlaps,
            local_tz,
            time_format,
            &all_day_today,
            lang,
        );
        return TaskbarRenderModel {
            primary_text,
            secondary_text,
            tooltip,
            accent_hex: soon.inst.effective_color_hex.clone(),
            is_live: false,
            is_urgent: true,
            target_event_id: Some(soon.inst.event_id.clone()),
            target_instance_start: Some(soon.inst.start_at.clone()),
        };
    }

    // 2. Live: start <= now < end
    if let Some(live) = timed
        .iter()
        .filter(|e| e.start <= now && now < e.end)
        .min_by(|a, b| cmp_timed(a, b))
    {
        let rem_secs = (live.end - now).num_seconds();
        let mins = (rem_secs / 60).max(1);
        let overlaps = find_overlapping_cluster(&timed, live, now, local_tz);
        let title = title_with_overlap_badge(live.inst, overlaps.len(), lang);
        let primary_text = match lang {
            Language::Id => format!(
                "{} {title} · {} {mins} {}",
                s.taskbar_live_prefix, s.taskbar_left_suffix, s.taskbar_min_unit
            ),
            Language::En => format!(
                "{} {title} · {mins}{} {}",
                s.taskbar_live_prefix, s.taskbar_min_unit, s.taskbar_left_suffix
            ),
            Language::Ru => format!(
                "{} {title} · {} {mins} {}",
                s.taskbar_live_prefix, s.taskbar_left_suffix, s.taskbar_min_unit
            ),
            Language::Uk => format!(
                "{} {title} · {} {mins} {}",
                s.taskbar_live_prefix, s.taskbar_left_suffix, s.taskbar_min_unit
            ),
            Language::De => format!(
                "{} {title} · {} {mins} {}",
                s.taskbar_live_prefix, s.taskbar_left_suffix, s.taskbar_min_unit
            ),
        };
        let secondary_text = format_time_range(live.start, live.end, local_tz, time_format);
        let tooltip = build_event_tooltip(
            &primary_text,
            live,
            &overlaps,
            local_tz,
            time_format,
            &all_day_today,
            lang,
        );
        return TaskbarRenderModel {
            primary_text,
            secondary_text,
            tooltip,
            accent_hex: live.inst.effective_color_hex.clone(),
            is_live: true,
            is_urgent: false,
            target_event_id: Some(live.inst.event_id.clone()),
            target_instance_start: Some(live.inst.start_at.clone()),
        };
    }

    // 3. NextToday: start > now && local_date(start) == today
    if let Some(next_today) = timed
        .iter()
        .filter(|e| e.start > now && e.start.with_timezone(&local_tz).date_naive() == today)
        .min_by(|a, b| cmp_timed(a, b))
    {
        let start_str = format_local_time(next_today.start, local_tz, time_format);
        let overlaps = find_overlapping_cluster(&timed, next_today, now, local_tz);
        let title = title_with_overlap_badge(next_today.inst, overlaps.len(), lang);
        let primary_text = format!("{start_str} · {title}");
        let secondary_text =
            format_relative_wait((next_today.start - now).num_seconds(), lang);
        let tooltip = build_event_tooltip(
            &primary_text,
            next_today,
            &overlaps,
            local_tz,
            time_format,
            &all_day_today,
            lang,
        );
        return TaskbarRenderModel {
            primary_text,
            secondary_text,
            tooltip,
            accent_hex: next_today.inst.effective_color_hex.clone(),
            is_live: false,
            is_urgent: false,
            target_event_id: Some(next_today.inst.event_id.clone()),
            target_instance_start: Some(next_today.inst.start_at.clone()),
        };
    }

    // 4. FirstTomorrow: local_date(start) == tomorrow
    if let Some(first_tomorrow) = timed
        .iter()
        .filter(|e| e.start.with_timezone(&local_tz).date_naive() == tomorrow)
        .min_by(|a, b| cmp_timed(a, b))
    {
        let start_str = format_local_time(first_tomorrow.start, local_tz, time_format);
        let overlaps = find_overlapping_cluster(&timed, first_tomorrow, now, local_tz);
        let title = title_with_overlap_badge(first_tomorrow.inst, overlaps.len(), lang);
        let primary_text = format!("{} {start_str} · {title}", s.taskbar_tomorrow_prefix);
        let secondary_text =
            format_time_range(first_tomorrow.start, first_tomorrow.end, local_tz, time_format);
        let tooltip = build_event_tooltip(
            &primary_text,
            first_tomorrow,
            &overlaps,
            local_tz,
            time_format,
            &all_day_today,
            lang,
        );
        return TaskbarRenderModel {
            primary_text,
            secondary_text,
            tooltip,
            accent_hex: first_tomorrow.inst.effective_color_hex.clone(),
            is_live: false,
            is_urgent: false,
            target_event_id: Some(first_tomorrow.inst.event_id.clone()),
            target_instance_start: Some(first_tomorrow.inst.start_at.clone()),
        };
    }

    // 5. FreeToday
    let primary_text = s.taskbar_free_today.to_string();
    let mut tooltip = primary_text.clone();
    append_all_day_tooltip(&mut tooltip, &all_day_today, lang);
    TaskbarRenderModel {
        primary_text,
        secondary_text: String::new(),
        tooltip,
        accent_hex: NEUTRAL_ACCENT_HEX.to_string(),
        is_live: false,
        is_urgent: false,
        target_event_id: None,
        target_instance_start: None,
    }
}
