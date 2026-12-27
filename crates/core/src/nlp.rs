//! Natural-language quick-add parser (en / ru / uk / de) — pure, no I/O.
//!
//! Todoist-style multilingual date parsing with a Fantastical-style parse
//! receipt: [`parse_quick_add`] turns one line of free text into a structured
//! [`NlpParse`]. The Quick Add dialog renders it as a receipt line and
//! prefills `[start, end)` from it (wiring: `quickadd_nlp` /
//! `quickadd_receipt` in the app crate's `main.rs`; the dialog itself lives in
//! `ui.rs` and reuses the existing `quickadd_prefill` mechanism — no parallel
//! prefill system, the commit path stays the existing create + outbox).
//!
//! # Pinned behaviour (the tests below are the contract)
//!
//! - **Locale dictionaries are first-class, not en-translations.** Day words,
//!   time-of-day words and recurrence phrases resolve **only in their own
//!   locale**: "завтра" is a day in `ru`/`uk` but plain title text in `en`;
//!   "heute" only in `de`; "сьогодні" only in `uk`. Structural syntax is
//!   universal: numeric clocks (`9`, `9:30`, `9:30pm`, `14:00`, `1430` HHMM),
//!   ranges (`14:00-15:30`, `14:00 – 15:30`, ru/uk `с 14:00 до 15:30`,
//!   en `from 2 to 3`, de `von 14:00 bis 15:30`), `#tag` / `@location`
//!   tokens, and letter duration units (`45m`, `2h`). Word duration units
//!   follow the locale dictionary (`45 минут` ru, `45 хвилин` uk,
//!   `45 Min.` / `2 Std.` de) — `45 минут` in an `en` locale is title text.
//! - **All-day**: a day word with no time token → `all_day = true` and
//!   `[start, end)` = [`crate::policy::day_bounds`] of that local day
//!   (zone-aware; unknown zones fall back to UTC and add [`WARN_TZ_FALLBACK`]).
//! - **Default duration**: only a start parses → `end = start +
//!   [DEFAULT_EVENT_MINUTES]` (60, pinned). An explicit duration wins.
//! - **Confidence** (pinned): `High` = explicit range, all-day day word, or
//!   explicit clock + explicit duration; `Medium` = anything temporal that
//!   still needs an inference (clock with default duration, day/duration
//!   without a wall clock); `Low` = nothing temporal parsed — the whole input
//!   is the title and `start`/`end` stay `None` (the dialog keeps its existing
//!   default now → now + snap; the parser deliberately does not invent a
//!   rounded "now" — the existing quick-add default does not round either).
//! - **Recurrence is a HINT** ([`RecurrenceHint`]: frequency + optional byday
//!   + optional count). [`RecurrenceHint::to_rrule`] renders the raw RRULE
//!   prefix the editor prefill uses today; the full RRULE builder is a
//!   separate feature.
//! - Time-only input anchors on *today in the zone* even when the clock has
//!   already passed (predictable, never surprising).
//! - Weekday names resolve to the **next** occurrence including today;
//!   `будни`/`будні` (workdays) resolve to the next Mon–Fri **strictly after**
//!   today.
//! - Warning strings are stable `nlp.warn.*` i18n ids the receipt resolves
//!   through `gcalendar_i18n` (see [`WARN_RANGE_SWAPPED`] etc.).
//! - Locale tags are normalised like the i18n crate: `ru-UA` → `ru`, anything
//!   unknown → `en`.

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};

use crate::policy::day_bounds;

/// Default event duration (minutes) when only a start parses. Pinned.
pub const DEFAULT_EVENT_MINUTES: i64 = 60;

/// Stable warning codes — `nlp.warn.*` message ids in the i18n catalogs.
pub const WARN_RANGE_SWAPPED: &str = "nlp.warn.range_swapped";
/// More than one `#tag`/`@location` token seen; the first one wins.
pub const WARN_MULTI_TAG: &str = "nlp.warn.multi_tag";
/// The `tz` argument was not a valid zone; UTC was used instead.
pub const WARN_TZ_FALLBACK: &str = "nlp.warn.tz_fallback";

/// How much of the input the parser actually understood.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Confidence {
    /// Nothing temporal parsed — treat the input as a bare title.
    Low,
    /// Something temporal parsed, but a piece was inferred (default duration).
    Medium,
    /// Explicit range, all-day day word, or clock + explicit duration.
    High,
}

/// Recurrence frequency of a [`RecurrenceHint`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecurFreq {
    Daily,
    Weekly,
}

/// A recurrence **hint** — what the editor pre-fills, not a full RRULE build.
///
/// - `freq`: daily vs weekly.
/// - `byday`: ISO weekday (1 = Monday … 7 = Sunday) for weekly hints.
/// - `count`: "for N times" → `COUNT=N`; `None` = open-ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecurrenceHint {
    pub freq: RecurFreq,
    pub byday: Option<u32>,
    pub count: Option<u32>,
}

impl RecurrenceHint {
    /// Raw RRULE prefix the Quick Add prefill writes into `Event.rrule` today
    /// (the detail pane shows it monospaced). Deterministic and minimal:
    /// `FREQ=DAILY`, `FREQ=WEEKLY`, `FREQ=WEEKLY;BYDAY=FR`, optional
    /// `;COUNT=n`. The full RRULE builder (intervals, until dates, …) is a
    /// separate feature.
    pub fn to_rrule(&self) -> String {
        let mut s = match (self.freq, self.byday) {
            (RecurFreq::Daily, _) => "FREQ=DAILY".to_string(),
            (RecurFreq::Weekly, Some(d)) => format!("FREQ=WEEKLY;BYDAY={}", rrule_day(d)),
            (RecurFreq::Weekly, None) => "FREQ=WEEKLY".to_string(),
        };
        if let Some(n) = self.count.filter(|n| *n > 0) {
            s.push_str(";COUNT=");
            s.push_str(&n.to_string());
        }
        s
    }
}

fn rrule_day(iso: u32) -> &'static str {
    const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
    DAYS.get(iso.saturating_sub(1) as usize).copied().unwrap_or("MO")
}

/// The parse result. Field shapes are pinned by the doc comments + tests.
#[derive(Debug, Clone, PartialEq)]
pub struct NlpParse {
    /// Remaining words after every parsed token was stripped, original case,
    /// single-spaced. Empty when the whole input was consumed by tokens.
    pub title: String,
    /// Event start in UTC. `None` when nothing temporal (or only a duration /
    /// a day with no wall clock) parsed — the dialog keeps its default.
    pub start: Option<DateTime<Utc>>,
    /// Event end in UTC; `start + duration` (explicit) or `start + 60 min`.
    pub end: Option<DateTime<Utc>>,
    /// Day-word-only input: the event covers the whole local day
    /// ([`day_bounds`]).
    pub all_day: bool,
    /// Parsed duration in minutes (`45m`, `/1:30`, `2 часа`, …), independent
    /// of whether a start could be anchored.
    pub duration_minutes: Option<i64>,
    /// Frequency/byday/count hint — see [`RecurrenceHint`].
    pub recurrence_hint: Option<RecurrenceHint>,
    /// First `#word` token (stripped from the title).
    pub calendar_hint: Option<String>,
    /// First `@word` token (stripped from the title).
    pub location: Option<String>,
    /// See [`Confidence`].
    pub confidence: Confidence,
    /// Stable `nlp.warn.*` ids — resolved to text by the receipt line.
    pub warnings: Vec<String>,
}

// ------------------------------------------------------------------ parsing

/// Parse one line of quick-add text.
///
/// - `locale`: `en` / `ru` / `uk` / `de` (tags like `ru-UA` are normalised;
///   unknown → `en`).
/// - `now`: the reference instant — "today"/"сегодня"/"heute" and time-only
///   input anchor on its **local date in `tz`**.
/// - `tz`: the account/display zone (e.g. `Europe/Kyiv`). Empty → UTC
///   silently; non-empty but invalid → UTC + [`WARN_TZ_FALLBACK`].
pub fn parse_quick_add(
    input: &str,
    locale: &str,
    now: DateTime<Utc>,
    tz: &str,
) -> NlpParse {
    let locale = norm_locale(locale);
    let mut warnings: Vec<String> = Vec::new();

    // ---- zone (account/display zone; unknown → UTC + warning) ----
    let tz_trim = tz.trim();
    let zone: chrono_tz::Tz = match tz_trim.parse::<chrono_tz::Tz>() {
        Ok(z) => z,
        Err(_) => {
            if !tz_trim.is_empty() {
                warnings.push(WARN_TZ_FALLBACK.to_string());
            }
            chrono_tz::UTC
        }
    };
    let today = now.with_timezone(&zone).date_naive();
    let day_tz: Option<&str> = if tz_trim.is_empty() { None } else { Some(tz) };

    let words: Vec<&str> = input.split_whitespace().collect();
    let n = words.len();
    let lower: Vec<String> = words.iter().map(|w| norm(w)).collect();
    let mut used = vec![false; n];
    // Indices consumed by the temporal passes — the glue-preposition cleanup
    // strips function words ("в", "von", …) sitting next to them.
    let mut temporal: Vec<usize> = Vec::new();

    // ---- #tag / @location (first token wins; extra tokens warn) ----
    let mut calendar_hint: Option<String> = None;
    let mut location: Option<String> = None;
    let mut tags = 0usize;
    for (i, w) in words.iter().enumerate() {
        if let Some(t) = w.strip_prefix('#') {
            if t.is_empty() {
                continue;
            }
            tags += 1;
            if calendar_hint.is_none() {
                calendar_hint = Some(t.to_string());
                used[i] = true;
            }
        } else if let Some(t) = w.strip_prefix('@') {
            if t.is_empty() {
                continue;
            }
            tags += 1;
            if location.is_none() {
                location = Some(t.to_string());
                used[i] = true;
            }
        }
    }
    if tags > 1 {
        warnings.push(WARN_MULTI_TAG.to_string());
    }

    // ---- recurrence hints (before day words: "every monday" is not a bare
    // weekday, "каждый день" must not leak "день" anywhere) ----
    let mut rec: Option<RecurrenceHint> = None;
    'rec: for i in 0..n {
        if used[i] {
            continue;
        }
        for (phrase, freq, byday) in recurrence_phrases(locale) {
            let plen = phrase.len();
            if i + plen > n || !(0..plen).all(|k| lower[i + k] == phrase[k]) {
                continue;
            }
            for k in i..i + plen {
                used[k] = true;
            }
            // optional count: "for 5", "5 раз", "5 разів", "5 Mal"
            let mut j = i + plen;
            if j < n && !used[j] && lower[j] == "for" {
                used[j] = true;
                j += 1;
            }
            if j < n
                && !used[j]
                && !lower[j].is_empty()
                && lower[j].chars().all(|c| c.is_ascii_digit())
                && let Ok(cnt) = lower[j].parse::<u32>()
            {
                used[j] = true;
                j += 1;
                if j < n && !used[j] && count_units(locale).contains(&lower[j].as_str()) {
                    used[j] = true;
                }
                rec = Some(RecurrenceHint { freq: *freq, byday: *byday, count: Some(cnt) });
                continue 'rec;
            }
            rec = Some(RecurrenceHint { freq: *freq, byday: *byday, count: None });
            continue 'rec;
        }
    }

    // ---- day words (first one wins; phrases may span several words) ----
    let mut day: Option<NaiveDate> = None;
    for i in 0..n {
        if used[i] || day.is_some() {
            continue;
        }
        // 0.32.0 (P31): a bare absolute date ("25 dec" / "dec 25") wins at
        // this position before the day-word table (the ref's parseDateJump
        // shapes).
        if let Some((d, consumed)) = bare_date_at(&words[..], &lower[..], i, n, locale, today) {
            day = Some(d);
            for k in i..i + consumed {
                used[k] = true;
                temporal.push(k);
            }
            break;
        }
        for (phrase, dw) in day_words(locale) {
            let pw: Vec<&str> = phrase.split_whitespace().collect();
            let plen = pw.len();
            if i + plen > n || lower[i..i + plen].join(" ") != *phrase {
                continue;
            }
            day = Some(match *dw {
                DayWord::Today => today,
                DayWord::Tomorrow => add_days(today, 1),
                DayWord::AfterTomorrow => add_days(today, 2),
                DayWord::Yesterday => add_days(today, -1),
                DayWord::Weekday(iso) => next_weekday(today, iso),
                // "next <weekday>": the occurrence strictly after today (if
                // today is that weekday, the one a week later).
                DayWord::NextWeekday(iso) => {
                    let d = next_weekday(today, iso);
                    if d == today {
                        add_days(d, 7)
                    } else {
                        d
                    }
                }
                DayWord::Workdays => next_workday(today),
            });
            for k in i..i + plen {
                used[k] = true;
                temporal.push(k);
            }
            break;
        }
    }

    // ---- explicit ranges (before bare clocks, so "14:00 - 15:30" is one
    // range and never two starts) ----
    let mut range: Option<((u32, u32), (u32, u32))> = None;
    for i in 0..n {
        if used[i] {
            continue;
        }
        // (a) one word: "14:00-15:30" / "9-10" / "1430–1500"
        if let Some(r) = parse_range_word(words[i]) {
            used[i] = true;
            temporal.push(i);
            range = Some(r);
            break;
        }
        // (b) three words: "14:00 - 15:30"
        if i + 2 < n && !used[i + 1] && is_dash_word(&lower[i + 1])
            && let (Some(a), Some(b)) = (parse_clock(words[i]), parse_clock(words[i + 2]))
        {
            for k in i..=i + 2 {
                used[k] = true;
                temporal.push(k);
            }
            range = Some((a, b));
            break;
        }
        // (c) four words: "с 14:00 до 15:30" / "from 9 to 10" / "von 14:00 bis 15:30"
        if i + 3 < n && !used[i + 1] && !used[i + 2] {
            let (pre, mid) = (lower[i].as_str(), lower[i + 2].as_str());
            let hit = ((pre == "с" || pre == "з") && mid == "до")
                || (pre == "from" && mid == "to")
                || (pre == "von" && mid == "bis");
            if hit
                && let (Some(a), Some(b)) = (parse_clock(words[i + 1]), parse_clock(words[i + 3]))
            {
                for k in i..=i + 3 {
                    used[k] = true;
                    temporal.push(k);
                }
                range = Some((a, b));
                break;
            }
        }
    }

    // ---- clocks: "9", "9:30", "9:30pm", "14:00", "1430" (+ two-word "9:30 pm") ----
    let mut time: Option<(u32, u32)> = None;
    for i in 0..n {
        if used[i] || time.is_some() {
            continue;
        }
        if let Some(mut t) = parse_clock(words[i]) {
            used[i] = true;
            temporal.push(i);
            if i + 1 < n && !used[i + 1] {
                match lower[i + 1].as_str() {
                    "pm" | "p.m" | "p.m." => {
                        t.0 = if t.0 < 12 { t.0 + 12 } else { t.0 };
                        used[i + 1] = true;
                    }
                    "am" | "a.m" | "a.m." => {
                        used[i + 1] = true;
                    }
                    _ => {}
                }
            }
            time = Some(t);
            break;
        }
    }

    // ---- time-of-day words (only when no explicit clock) ----
    if time.is_none() {
        for i in 0..n {
            if used[i] {
                continue;
            }
            if let Some((_, h, m)) = soft_times(locale).iter().find(|(w, _, _)| *w == lower[i]) {
                used[i] = true;
                temporal.push(i);
                time = Some((*h, *m));
                break;
            }
        }
    }

    // ---- durations: "45m", "/2h", "/1:30", "45 минут", "2 Std." ----
    let mut duration: Option<i64> = None;
    for i in 0..n {
        if used[i] {
            continue;
        }
        let mut span = 1usize;
        if let Some(d) = parse_duration_word(words[i], locale) {
            duration = Some(d);
        } else if i + 1 < n && !used[i + 1]
            && let Some(d) = pair_duration(words[i], words[i + 1], locale)
        {
            duration = Some(d);
            span = 2;
        }
        if duration.is_some() {
            for k in i..i + span {
                used[k] = true;
                temporal.push(k);
            }
            // "/45 минут": slash-number + spaced unit word
            if span == 1 && i + 1 < n && !used[i + 1] && is_unit_word(&lower[i + 1], locale) {
                used[i + 1] = true;
                temporal.push(i + 1);
            }
            break;
        }
    }

    // ---- strip function words glued *before* a parsed temporal token
    // ("в 9:30", "on monday", "von 14:00"). Only the pre-position is stripped:
    // "14:00 в офисе" keeps its "в" (it belongs to the title). ----
    const GLUE_PREPS: &[&str] =
        &["в", "на", "с", "at", "on", "in", "von", "ab", "um", "am", "om", "op"];
    for &i in &temporal {
        if i > 0 && !used[i - 1] && GLUE_PREPS.contains(&lower[i - 1].as_str()) {
            used[i - 1] = true;
        }
    }

    // ---- assemble ----
    let title: String = words
        .iter()
        .enumerate()
        .filter(|(i, _)| !used[*i])
        .map(|(_, w)| *w)
        .collect::<Vec<_>>()
        .join(" ");

    let all_day = day.is_some() && time.is_none() && range.is_none() && duration.is_none();
    let (start, end, confidence) = if all_day {
        let (s, e) = day_bounds(day_tz, day.unwrap());
        (Some(s), Some(e), Confidence::High)
    } else if let Some((t, re)) = range {
        // explicit range — always carries its own start clock
        let base = day.unwrap_or(today);
        let mut s = zoned(base, t.0, t.1, zone);
        let mut e = zoned(base, re.0, re.1, zone);
        if e <= s {
            std::mem::swap(&mut s, &mut e);
            warnings.push(WARN_RANGE_SWAPPED.to_string());
        }
        (Some(s), Some(e), Confidence::High)
    } else if let Some(t) = time {
        let base = day.unwrap_or(today);
        let s = zoned(base, t.0, t.1, zone);
        let dur = duration.unwrap_or(DEFAULT_EVENT_MINUTES);
        let e = s + Duration::minutes(dur);
        // explicit clock + explicit duration is fully pinned → High;
        // a defaulted duration is an inference → Medium.
        let conf = if duration.is_some() { Confidence::High } else { Confidence::Medium };
        (Some(s), Some(e), conf)
    } else if day.is_some() || duration.is_some() {
        // a day/duration with no wall clock: nothing to anchor — the dialog
        // keeps its default range; the receipt still shows what was found.
        (None, None, Confidence::Medium)
    } else {
        (None, None, Confidence::Low)
    };

    NlpParse {
        title,
        start,
        end,
        all_day,
        duration_minutes: duration,
        recurrence_hint: rec,
        calendar_hint,
        location,
        confidence,
        warnings,
    }
}

/// 0.32.0 (P31): a bare-date search query → the date to jump to.
///
/// Reuses the quick-add parser's date extraction (the ref's
/// `parseDateJump` rule): the whole query parses to a matched date with NO
/// event-creation intent — no leftover title words, no wall-clock time, no
/// duration, and no calendar/location/recurrence qualifiers — i.e. exactly
/// the all-day day-word / bare-date cases ("tomorrow", "next monday",
/// "25 dec", "сегодня", "montag"). Anything carrying an event shape is a
/// search, not a jump.
///
/// Returns the local date (in `tz`) the calendar should jump to.
pub fn parse_date_jump(
    query: &str,
    locale: &str,
    now: DateTime<Utc>,
    tz: &str,
) -> Option<NaiveDate> {
    let p = parse_quick_add(query, locale, now, tz);
    // A jump query has nothing left after the date: no title words, no
    // clock, no duration, no #calendar / @location / recurrence qualifier.
    if !p.title.trim().is_empty() || !p.all_day {
        return None;
    }
    if p.calendar_hint.is_some()
        || p.location.is_some()
        || p.recurrence_hint.is_some()
        || p.start.is_none()
    {
        return None;
    }
    // `start` is the local midnight (day_bounds) in `tz` — the jump target
    // is its local date.
    let tz_trim = tz.trim();
    let zone: chrono_tz::Tz = tz_trim.parse::<chrono_tz::Tz>().unwrap_or(chrono_tz::UTC);
    p.start.map(|s| s.with_timezone(&zone).date_naive())
}

// ------------------------------------------------------------------ helpers

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DayWord {
    Today,
    Tomorrow,
    AfterTomorrow,
    Yesterday,
    /// ISO weekday 1 = Monday … 7 = Sunday.
    Weekday(u32),
    /// 0.32.0 (P31): "next <weekday>" — the occurrence strictly AFTER today
    /// (if today is that weekday, the one a week later).
    NextWeekday(u32),
    /// будни / будні — the next Mon–Fri strictly after today.
    Workdays,
}

#[derive(Debug, Clone, Copy)]
enum Mer {
    Am,
    Pm,
}

/// Lowercase + normalise typographic apostrophes to `'` (uk "п'ятниця").
fn norm(w: &str) -> String {
    w.to_lowercase().replace(['’', '‘'], "'")
}

fn norm_locale(locale: &str) -> &'static str {
    let base = locale.split('-').next().unwrap_or(locale);
    if base == "ru" {
        "ru"
    } else if base == "uk" {
        "uk"
    } else if base == "de" {
        "de"
    } else {
        "en"
    }
}

/// Clock → `(hour, minute)`. Accepts `9`, `9:30`, `9:30pm`, `12:30am`,
/// `14:00`, `1430` (HHMM). Rejects out-of-range values (they stay title text).
fn parse_clock(w: &str) -> Option<(u32, u32)> {
    let w = w.trim();
    if w.is_empty() {
        return None;
    }
    let (core, mer): (&str, Option<Mer>) = if w.is_ascii() {
        let lower = w.to_lowercase();
        [
            ("p.m.", Some(Mer::Pm)),
            ("a.m.", Some(Mer::Am)),
            ("p.m", Some(Mer::Pm)),
            ("a.m", Some(Mer::Am)),
            ("pm", Some(Mer::Pm)),
            ("am", Some(Mer::Am)),
        ]
        .into_iter()
        .find_map(|(s, m)| lower.ends_with(s).then(|| (&w[..w.len() - s.len()], m)))
        .unwrap_or((w, None))
    } else {
        (w, None)
    };
    let (h, m) = clock_core(core)?;
    let h = match mer {
        Some(Mer::Am) => h % 12,
        Some(Mer::Pm) => if h < 12 { h + 12 } else { h },
        None => h,
    };
    Some((h, m))
}

fn clock_core(s: &str) -> Option<(u32, u32)> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((h_s, m_s)) = s.split_once(':') {
        if h_s.is_empty() || m_s.len() != 2 {
            return None;
        }
        if !(h_s.chars().all(|c| c.is_ascii_digit()) && m_s.chars().all(|c| c.is_ascii_digit())) {
            return None;
        }
        let h: u32 = h_s.parse().ok()?;
        let m: u32 = m_s.parse().ok()?;
        (h < 24 && m < 60).then_some((h, m))
    } else if s.chars().all(|c| c.is_ascii_digit()) {
        match s.len() {
            1 | 2 => {
                let h: u32 = s.parse().ok()?;
                (h < 24).then_some((h, 0))
            }
            4 => {
                let h: u32 = s[..2].parse().ok()?;
                let m: u32 = s[2..].parse().ok()?;
                (h < 24 && m < 60).then_some((h, m))
            }
            _ => None,
        }
    } else {
        None
    }
}

/// One-word range: "14:00-15:30", "9-10", "1430–1500" (ASCII + en/em/minus
/// dashes). Both sides must be clocks.
fn parse_range_word(w: &str) -> Option<((u32, u32), (u32, u32))> {
    for sep in ['-', '–', '—', '−'] {
        if let Some((a, b)) = w.split_once(sep) {
            let ta = parse_clock(a)?;
            let tb = parse_clock(b)?;
            return Some((ta, tb));
        }
    }
    None
}

fn is_dash_word(w: &str) -> bool {
    matches!(w, "-" | "--" | "–" | "—" | "−")
}

/// Universal letter duration units — valid in every locale.
const UNIVERSAL_UNITS: &[(&str, i64)] = &[
    ("m", 1),
    ("min", 1),
    ("mins", 1),
    ("h", 60),
    ("hr", 60),
    ("hrs", 60),
];

/// Word duration units per locale (multiplier: minutes).
fn word_units(locale: &str) -> &'static [(&'static str, i64)] {
    match locale {
        "ru" => &[
            ("м", 1),
            ("мин", 1),
            ("минуту", 1),
            ("минуты", 1),
            ("минут", 1),
            ("ч", 60),
            ("час", 60),
            ("часа", 60),
            ("часов", 60),
        ],
        "uk" => &[
            ("хв", 1),
            ("хвилину", 1),
            ("хвилини", 1),
            ("хвилин", 1),
            ("год", 60),
            ("годину", 60),
            ("години", 60),
            ("годин", 60),
        ],
        "de" => &[
            ("std", 60),
            ("stunde", 60),
            ("stunden", 60),
            ("minute", 1),
            ("minuten", 1),
        ],
        _ => &[("minute", 1), ("minutes", 1), ("hour", 60), ("hours", 60)],
    }
}

fn unit_mult(unit: &str, locale: &str) -> Option<i64> {
    UNIVERSAL_UNITS
        .iter()
        .find(|(u, _)| *u == unit)
        .or_else(|| word_units(locale).iter().find(|(u, _)| *u == unit))
        .map(|(_, m)| *m)
}

fn is_unit_word(w: &str, locale: &str) -> bool {
    let w = w.trim().trim_matches('.').to_lowercase();
    unit_mult(&w, locale).is_some()
}

/// One-word duration: `45m`, `/2h`, `/45` (slash = minutes), `/1:30` (the
/// slash-prefixed H:MM duration form → 90). A bare `45` is **not** a duration
/// (it may be a clock); a bare `1:30` is a clock, not a duration.
fn parse_duration_word(w: &str, locale: &str) -> Option<i64> {
    let (slash, rest) = match w.strip_prefix('/') {
        Some(r) => (true, r),
        None => (false, w),
    };
    if rest.is_empty() {
        return None;
    }
    let cut = rest
        .find(|c: char| !(c.is_ascii_digit() || c == ':'))
        .unwrap_or(rest.len());
    let (num_s, unit_s) = rest.split_at(cut);
    let unit = unit_s.trim_matches('.').to_lowercase();
    let base_min = if num_s.contains(':') {
        // H:MM duration form — slash-prefixed only ("/1:30" → 90)
        if !slash {
            return None;
        }
        let (h, m) = clock_core(num_s)?;
        h as i64 * 60 + m as i64
    } else if !num_s.is_empty() && num_s.chars().all(|c| c.is_ascii_digit()) {
        num_s.parse::<i64>().ok()?
    } else {
        return None;
    };
    if unit.is_empty() {
        // bare number: only "/" marks a duration ("/45" → 45 minutes)
        return (slash && base_min >= 1).then_some(base_min);
    }
    let mult = unit_mult(&unit, locale)?;
    (base_min >= 1).then_some(base_min * mult)
}

/// Word-pair duration: "45 минут", "2 Std.", "45m"-style split over spaces.
fn pair_duration(a: &str, b: &str, locale: &str) -> Option<i64> {
    let a = a.strip_prefix('/').unwrap_or(a);
    if a.is_empty() || !a.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let unit = b.trim().trim_matches('.').to_lowercase();
    let mult = unit_mult(&unit, locale)?;
    let n: i64 = a.parse().ok()?;
    (n >= 1).then_some(n * mult)
}

fn add_days(d: NaiveDate, n: i64) -> NaiveDate {
    let days = chrono::Days::new(n.unsigned_abs());
    if n >= 0 {
        d.checked_add_days(days).unwrap_or(d)
    } else {
        d.checked_sub_days(days).unwrap_or(d)
    }
}

/// Next occurrence of an ISO weekday — **including today** when today matches.
fn next_weekday(today: NaiveDate, iso: u32) -> NaiveDate {
    let target = iso.clamp(1, 7);
    let mut d = today;
    let mut c = today.weekday().num_days_from_monday() as u32 + 1;
    for _ in 0..7 {
        if c == target {
            return d;
        }
        d = add_days(d, 1);
        c = if c == 7 { 1 } else { c + 1 };
    }
    today
}

/// будни / будні: the next Mon–Fri **strictly after** today.
fn next_workday(today: NaiveDate) -> NaiveDate {
    let mut d = add_days(today, 1);
    while d.weekday().num_days_from_monday() >= 5 {
        d = add_days(d, 1);
    }
    d
}

/// 0.32.0 (P31): month names (lowercase) per locale — full names plus
/// 3-letter abbreviations, for the bare-date jump forms ("25 dec").
fn month_names(locale: &str) -> &'static [(&'static str, u32)] {
    match norm_locale(locale) {
        "ru" => &[
            ("январь", 1), ("февраль", 2), ("март", 3), ("апрель", 4),
            ("май", 5), ("июнь", 6), ("июль", 7), ("август", 8),
            ("сентябрь", 9), ("октябрь", 10), ("ноябрь", 11), ("декабрь", 12),
            ("янв", 1), ("фев", 2), ("мар", 3), ("апр", 4), ("июн", 6),
            ("июл", 7), ("авг", 8), ("сен", 9), ("окт", 10), ("ноя", 11), ("дек", 12),
        ],
        "uk" => &[
            ("січень", 1), ("лютий", 2), ("березень", 3), ("квітень", 4),
            ("травень", 5), ("червень", 6), ("липень", 7), ("серпень", 8),
            ("вересень", 9), ("жовтень", 10), ("листопад", 11), ("грудень", 12),
            ("січ", 1), ("лют", 2), ("бер", 3), ("кві", 4), ("трав", 5), ("черв", 6),
            ("лип", 7), ("серп", 8), ("вер", 9), ("жовт", 10), ("листоп", 11), ("гру", 12),
        ],
        "de" => &[
            ("januar", 1), ("februar", 2), ("märz", 3), ("april", 4), ("mai", 5),
            ("juni", 6), ("juli", 7), ("august", 8), ("september", 9), ("oktober", 10),
            ("november", 11), ("dezember", 12),
            ("jan", 1), ("feb", 2), ("mär", 3), ("apr", 4), ("jun", 6), ("jul", 7),
            ("aug", 8), ("sep", 9), ("okt", 10), ("nov", 11), ("dez", 12),
        ],
        _ => &[
            ("january", 1), ("february", 2), ("march", 3), ("april", 4), ("may", 5),
            ("june", 6), ("july", 7), ("august", 8), ("september", 9), ("october", 10),
            ("november", 11), ("december", 12),
            ("jan", 1), ("feb", 2), ("mar", 3), ("apr", 4), ("jun", 6), ("jul", 7),
            ("aug", 8), ("sep", 9), ("sept", 9), ("oct", 10), ("nov", 11), ("dec", 12),
        ],
    }
}

/// 0.32.0 (P31): a bare absolute date at `i` — "D MONTH" or "MONTH D"
/// (day number 1–31 + a month name, either order). Returns the date and
/// the number of tokens consumed (always 2).
fn bare_date_at(
    words: &[&str],
    lower: &[String],
    i: usize,
    n: usize,
    locale: &str,
    today: NaiveDate,
) -> Option<(NaiveDate, usize)> {
    if i + 1 >= n {
        return None;
    }
    let day_num = |s: &str| s.parse::<u32>().ok().filter(|d| (1..=31).contains(d));
    let month = |s: &str| month_names(locale).iter().find(|(w, _)| *w == s).map(|(_, m)| *m);
    // shape A: "25 dec" (day number, then month name)
    if let Some(d) = day_num(words[i]) {
        if let Some(m) = month(&lower[i + 1]) {
            return bare_date_of(d, m, today).map(|x| (x, 2));
        }
    }
    // shape B: "dec 25" (month name, then day number)
    if let Some(m) = month(&lower[i]) {
        if let Some(d) = day_num(words[i + 1]) {
            return bare_date_of(d, m, today).map(|x| (x, 2));
        }
    }
    None
}

/// The bare-date year: the current year; when that date already passed in
/// it, the next year ("25 dec" typed on Dec 27 means next year's Dec 25).
/// `None` for impossible dates (Feb 30).
fn bare_date_of(d: u32, m: u32, today: NaiveDate) -> Option<NaiveDate> {
    let year = today.year();
    let cand = NaiveDate::from_ymd_opt(year, m, d)?;
    if cand < today {
        NaiveDate::from_ymd_opt(year + 1, m, d)
    } else {
        Some(cand)
    }
}

/// Wall-clock `(h, m)` on `day` in `zone` → UTC instant. Localizes like
/// [`day_bounds`]: DST folds/skips keep the wall clock 1:1 instead of
/// shifting; unknown zones already fell back to UTC upstream.
fn zoned(day: NaiveDate, h: u32, m: u32, zone: chrono_tz::Tz) -> DateTime<Utc> {
    let naive = day
        .and_hms_opt(h, m, 0)
        .unwrap_or_else(|| day.and_hms_opt(12, 0, 0).unwrap());
    naive
        .and_local_timezone(zone)
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
}

// ------------------------------------------------------------- dictionaries

/// Day words per locale — **first-class dictionaries, not en-translations**:
/// a word resolves only in its own locale (pinned by the locale-awareness
/// tests). Multi-word phrases come first (longest-match discipline).
fn day_words(locale: &str) -> &'static [(&'static str, DayWord)] {
    match locale {
        "ru" => &[
            ("сегодня", DayWord::Today),
            ("завтра", DayWord::Tomorrow),
            ("послезавтра", DayWord::AfterTomorrow),
            ("вчера", DayWord::Yesterday),
            ("будни", DayWord::Workdays),
            ("понедельник", DayWord::Weekday(1)),
            ("вторник", DayWord::Weekday(2)),
            ("среда", DayWord::Weekday(3)),
            ("среду", DayWord::Weekday(3)),
            ("четверг", DayWord::Weekday(4)),
            ("пятница", DayWord::Weekday(5)),
            ("пятницу", DayWord::Weekday(5)),
            ("суббота", DayWord::Weekday(6)),
            ("субботу", DayWord::Weekday(6)),
            ("воскресенье", DayWord::Weekday(7)),
            // 0.32.0 (P31): the "next <weekday>" jump forms.
            ("следующий понедельник", DayWord::NextWeekday(1)),
            ("следующий вторник", DayWord::NextWeekday(2)),
            ("следующая среда", DayWord::NextWeekday(3)),
            ("следующий четверг", DayWord::NextWeekday(4)),
            ("следующая пятница", DayWord::NextWeekday(5)),
            ("следующая суббота", DayWord::NextWeekday(6)),
            ("следующее воскресенье", DayWord::NextWeekday(7)),
        ],
        "uk" => &[
            ("сьогодні", DayWord::Today),
            ("завтра", DayWord::Tomorrow),
            ("післязавтра", DayWord::AfterTomorrow),
            ("вчора", DayWord::Yesterday),
            ("будні", DayWord::Workdays),
            ("понеділок", DayWord::Weekday(1)),
            ("вівторок", DayWord::Weekday(2)),
            ("середа", DayWord::Weekday(3)),
            ("середу", DayWord::Weekday(3)),
            ("четвер", DayWord::Weekday(4)),
            ("п'ятниця", DayWord::Weekday(5)),
            ("п'ятницю", DayWord::Weekday(5)),
            ("субота", DayWord::Weekday(6)),
            ("суботу", DayWord::Weekday(6)),
            ("неділя", DayWord::Weekday(7)),
            ("неділю", DayWord::Weekday(7)),
            // 0.32.0 (P31): the "next <weekday>" jump forms.
            ("наступний понеділок", DayWord::NextWeekday(1)),
            ("наступний вівторок", DayWord::NextWeekday(2)),
            ("наступна середа", DayWord::NextWeekday(3)),
            ("наступний четвер", DayWord::NextWeekday(4)),
            ("наступна п'ятниця", DayWord::NextWeekday(5)),
            ("наступна субота", DayWord::NextWeekday(6)),
            ("наступна неділя", DayWord::NextWeekday(7)),
        ],
        "de" => &[
            ("heute", DayWord::Today),
            ("morgen", DayWord::Tomorrow),
            ("übermorgen", DayWord::AfterTomorrow),
            ("gestern", DayWord::Yesterday),
            ("montag", DayWord::Weekday(1)),
            ("dienstag", DayWord::Weekday(2)),
            ("mittwoch", DayWord::Weekday(3)),
            ("donnerstag", DayWord::Weekday(4)),
            ("freitag", DayWord::Weekday(5)),
            ("samstag", DayWord::Weekday(6)),
            ("sonntag", DayWord::Weekday(7)),
            ("montags", DayWord::Weekday(1)),
            ("dienstags", DayWord::Weekday(2)),
            ("mittwochs", DayWord::Weekday(3)),
            ("donnerstags", DayWord::Weekday(4)),
            ("freitags", DayWord::Weekday(5)),
            ("samstags", DayWord::Weekday(6)),
            ("sonntags", DayWord::Weekday(7)),
            // 0.32.0 (P31): the "next <weekday>" jump forms.
            ("nächster montag", DayWord::NextWeekday(1)),
            ("nächster dienstag", DayWord::NextWeekday(2)),
            ("nächster mittwoch", DayWord::NextWeekday(3)),
            ("nächster donnerstag", DayWord::NextWeekday(4)),
            ("nächster freitag", DayWord::NextWeekday(5)),
            ("nächster samstag", DayWord::NextWeekday(6)),
            ("nächster sonntag", DayWord::NextWeekday(7)),
        ],
        _ => &[
            ("the day after tomorrow", DayWord::AfterTomorrow),
            ("day after tomorrow", DayWord::AfterTomorrow),
            ("today", DayWord::Today),
            ("tomorrow", DayWord::Tomorrow),
            ("yesterday", DayWord::Yesterday),
            ("monday", DayWord::Weekday(1)),
            ("tuesday", DayWord::Weekday(2)),
            ("wednesday", DayWord::Weekday(3)),
            ("thursday", DayWord::Weekday(4)),
            ("friday", DayWord::Weekday(5)),
            ("saturday", DayWord::Weekday(6)),
            ("sunday", DayWord::Weekday(7)),
            // 0.32.0 (P31): the "next <weekday>" jump forms.
            ("next monday", DayWord::NextWeekday(1)),
            ("next tuesday", DayWord::NextWeekday(2)),
            ("next wednesday", DayWord::NextWeekday(3)),
            ("next thursday", DayWord::NextWeekday(4)),
            ("next friday", DayWord::NextWeekday(5)),
            ("next saturday", DayWord::NextWeekday(6)),
            ("next sunday", DayWord::NextWeekday(7)),
            ("mon", DayWord::Weekday(1)),
            ("tue", DayWord::Weekday(2)),
            ("wed", DayWord::Weekday(3)),
            ("thu", DayWord::Weekday(4)),
            ("fri", DayWord::Weekday(5)),
            ("sat", DayWord::Weekday(6)),
            ("sun", DayWord::Weekday(7)),
        ],
    }
}

/// Time-of-day words per locale → fixed wall clock (pinned):
/// morning family 09:00, noon 12:00, afternoon 15:00, evening 18:00,
/// night 22:00, midnight 00:00.
fn soft_times(locale: &str) -> &'static [(&'static str, u32, u32)] {
    match locale {
        "ru" => &[
            ("полдень", 12, 0),
            ("полночь", 0, 0),
            ("утро", 9, 0),
            ("утром", 9, 0),
            ("вечер", 18, 0),
            ("вечером", 18, 0),
            ("ночь", 22, 0),
            ("ночью", 22, 0),
        ],
        "uk" => &[
            ("полдень", 12, 0),
            ("полудень", 12, 0),
            ("північ", 0, 0),
            ("полночь", 0, 0),
            ("ранок", 9, 0),
            ("ранком", 9, 0),
            ("вечір", 18, 0),
            ("вечором", 18, 0),
            ("ніч", 22, 0),
            ("ночі", 22, 0),
        ],
        "de" => &[
            ("mittag", 12, 0),
            ("mitternacht", 0, 0),
            ("vormittag", 9, 0),
            ("nachmittag", 15, 0),
            ("abend", 18, 0),
            ("nacht", 22, 0),
        ],
        _ => &[
            ("noon", 12, 0),
            ("midnight", 0, 0),
            ("morning", 9, 0),
            ("afternoon", 15, 0),
            ("evening", 18, 0),
            ("night", 22, 0),
        ],
    }
}

/// Recurrence phrases per locale → (frequency, optional byday). First-class
/// dictionaries: "каждый день" resolves in `ru` only, "jeden Tag" in `de`
/// only, etc. (pinned by the locale-awareness tests).
fn recurrence_phrases(
    locale: &str,
) -> &'static [(&'static [&'static str], RecurFreq, Option<u32>)] {
    match locale {
        "ru" => &[
            (&["каждый", "день"], RecurFreq::Daily, None),
            (&["ежедневно"], RecurFreq::Daily, None),
            (&["каждый", "понедельник"], RecurFreq::Weekly, Some(1)),
            (&["каждый", "вторник"], RecurFreq::Weekly, Some(2)),
            (&["каждый", "среду"], RecurFreq::Weekly, Some(3)),
            (&["каждый", "четверг"], RecurFreq::Weekly, Some(4)),
            (&["каждый", "пятницу"], RecurFreq::Weekly, Some(5)),
            (&["каждый", "субботу"], RecurFreq::Weekly, Some(6)),
            (&["каждый", "воскресенье"], RecurFreq::Weekly, Some(7)),
            (&["еженедельно"], RecurFreq::Weekly, None),
            (&["каждую", "неделю"], RecurFreq::Weekly, None),
        ],
        "uk" => &[
            (&["кожен", "день"], RecurFreq::Daily, None),
            (&["кожний", "день"], RecurFreq::Daily, None),
            (&["щодня"], RecurFreq::Daily, None),
            (&["кожен", "понеділок"], RecurFreq::Weekly, Some(1)),
            (&["кожен", "вівторок"], RecurFreq::Weekly, Some(2)),
            (&["кожен", "середу"], RecurFreq::Weekly, Some(3)),
            (&["кожен", "четвер"], RecurFreq::Weekly, Some(4)),
            (&["кожен", "п'ятницю"], RecurFreq::Weekly, Some(5)),
            (&["кожен", "суботу"], RecurFreq::Weekly, Some(6)),
            (&["кожен", "неділю"], RecurFreq::Weekly, Some(7)),
            (&["щотижня"], RecurFreq::Weekly, None),
            (&["кожен", "тиждень"], RecurFreq::Weekly, None),
            (&["кожний", "тиждень"], RecurFreq::Weekly, None),
        ],
        "de" => &[
            (&["jeden", "tag"], RecurFreq::Daily, None),
            (&["täglich"], RecurFreq::Daily, None),
            (&["jeden", "montag"], RecurFreq::Weekly, Some(1)),
            (&["jeden", "dienstag"], RecurFreq::Weekly, Some(2)),
            (&["jeden", "mittwoch"], RecurFreq::Weekly, Some(3)),
            (&["jeden", "donnerstag"], RecurFreq::Weekly, Some(4)),
            (&["jeden", "freitag"], RecurFreq::Weekly, Some(5)),
            (&["jeden", "samstag"], RecurFreq::Weekly, Some(6)),
            (&["jeden", "sonntag"], RecurFreq::Weekly, Some(7)),
            (&["wöchentlich"], RecurFreq::Weekly, None),
            (&["montags"], RecurFreq::Weekly, Some(1)),
            (&["dienstags"], RecurFreq::Weekly, Some(2)),
            (&["mittwochs"], RecurFreq::Weekly, Some(3)),
            (&["donnerstags"], RecurFreq::Weekly, Some(4)),
            (&["freitags"], RecurFreq::Weekly, Some(5)),
            (&["samstags"], RecurFreq::Weekly, Some(6)),
            (&["sonntags"], RecurFreq::Weekly, Some(7)),
        ],
        _ => &[
            (&["every", "day"], RecurFreq::Daily, None),
            (&["each", "day"], RecurFreq::Daily, None),
            (&["daily"], RecurFreq::Daily, None),
            (&["every", "week"], RecurFreq::Weekly, None),
            (&["each", "week"], RecurFreq::Weekly, None),
            (&["weekly"], RecurFreq::Weekly, None),
            (&["every", "monday"], RecurFreq::Weekly, Some(1)),
            (&["every", "tuesday"], RecurFreq::Weekly, Some(2)),
            (&["every", "wednesday"], RecurFreq::Weekly, Some(3)),
            (&["every", "thursday"], RecurFreq::Weekly, Some(4)),
            (&["every", "friday"], RecurFreq::Weekly, Some(5)),
            (&["every", "saturday"], RecurFreq::Weekly, Some(6)),
            (&["every", "sunday"], RecurFreq::Weekly, Some(7)),
            (&["each", "monday"], RecurFreq::Weekly, Some(1)),
            (&["each", "tuesday"], RecurFreq::Weekly, Some(2)),
            (&["each", "wednesday"], RecurFreq::Weekly, Some(3)),
            (&["each", "thursday"], RecurFreq::Weekly, Some(4)),
            (&["each", "friday"], RecurFreq::Weekly, Some(5)),
            (&["each", "saturday"], RecurFreq::Weekly, Some(6)),
            (&["each", "sunday"], RecurFreq::Weekly, Some(7)),
        ],
    }
}

/// Count-suffix unit words ("5 раз", "5 разів", "5 Mal", "5 times").
fn count_units(locale: &str) -> &'static [&'static str] {
    match locale {
        "ru" => &["раз", "раза", "разов"],
        "uk" => &["раз", "раза", "разів"],
        "de" => &["mal", "male", "mals"],
        _ => &["time", "times"],
    }
}

// ------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone};

    /// Wed 2026-12-16 07:00Z = 09:00 in Kyiv (UTC+2 in winter).
    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 16, 7, 0, 0).unwrap()
    }

    const TZ: &str = "Europe/Kyiv";

    fn ru(input: &str) -> NlpParse {
        parse_quick_add(input, "ru", now(), TZ)
    }
    fn en(input: &str) -> NlpParse {
        parse_quick_add(input, "en", now(), TZ)
    }
    fn uk(input: &str) -> NlpParse {
        parse_quick_add(input, "uk", now(), TZ)
    }
    fn de(input: &str) -> NlpParse {
        parse_quick_add(input, "de", now(), TZ)
    }

    fn utc(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    /// Kyiv wall clock → UTC (UTC+2 in winter; hours before 02:00 roll back
    /// into the previous UTC day).
    fn kyiv(h: u32, mi: u32, d: u32) -> DateTime<Utc> {
        if h < 2 {
            utc(2026, 12, d - 1, h + 22, mi)
        } else {
            utc(2026, 12, d, h - 2, mi)
        }
    }

    fn date(y: i32, mo: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, mo, d).unwrap()
    }

    // ---------------------------------------------------- en day words

    #[test]
    fn en_today_is_all_day() {
        let p = en("today");
        assert_eq!(p.confidence, Confidence::High);
        assert!(p.all_day);
        assert_eq!(p.title, "");
        // local 2026-12-16 00:00 Kyiv = 2026-12-15T22:00Z; day_bounds end =
        // local 23:59:59 = 2026-12-16T21:59:59Z
        assert_eq!(p.start, Some(kyiv(0, 0, 16)));
        assert_eq!(p.end, Some(Utc.with_ymd_and_hms(2026, 12, 16, 21, 59, 59).unwrap()));
    }

    #[test]
    fn en_tomorrow_is_all_day() {
        let p = en("tomorrow");
        assert!(p.all_day);
        assert_eq!(p.start, Some(kyiv(0, 0, 17)));
        assert_eq!(p.confidence, Confidence::High);
    }

    #[test]
    fn en_day_after_tomorrow_with_and_without_the() {
        let want = kyiv(0, 0, 18);
        assert_eq!(en("the day after tomorrow").start, Some(want));
        assert_eq!(en("day after tomorrow").start, Some(want));
        assert!(en("the day after tomorrow").all_day);
    }

    #[test]
    fn en_yesterday() {
        let p = en("yesterday");
        assert_eq!(p.start, Some(kyiv(0, 0, 15)));
        assert!(p.all_day);
    }

    #[test]
    fn en_weekday_resolves_to_next_occurrence_including_today() {
        // now is Wednesday 2026-12-16
        assert_eq!(en("wednesday").start, Some(kyiv(0, 0, 16))); // today
        assert_eq!(en("monday").start, Some(utc(2026, 12, 20, 22, 0))); // next Mon = Dec 21
        assert_eq!(en("friday").start, Some(kyiv(0, 0, 18))); // Fri Dec 18
    }

    #[test]
    fn en_weekday_abbreviations() {
        assert_eq!(en("fri").start, Some(kyiv(0, 0, 18)));
        assert_eq!(en("sat").start, Some(kyiv(0, 0, 19)));
    }

    #[test]
    fn en_tomorrow_morning_is_timed_at_nine() {
        let p = en("tomorrow morning");
        assert!(!p.all_day);
        assert_eq!(p.start, Some(kyiv(9, 0, 17)));
        assert_eq!(p.end, Some(kyiv(10, 0, 17))); // default 60 min
        assert_eq!(p.confidence, Confidence::Medium);
        assert_eq!(p.title, "");
    }

    #[test]
    fn en_noon_and_midnight() {
        assert_eq!(en("noon").start, Some(kyiv(12, 0, 16)));
        assert_eq!(en("midnight").start, Some(kyiv(0, 0, 16)));
        assert_eq!(en("evening").start, Some(kyiv(18, 0, 16)));
    }

    // ---------------------------------------------------- ru day words

    #[test]
    fn ru_zавтра_is_all_day() {
        let p = ru("завтра");
        assert!(p.all_day);
        assert_eq!(p.start, Some(kyiv(0, 0, 17)));
        assert_eq!(p.confidence, Confidence::High);
        assert_eq!(p.title, "");
    }

    #[test]
    fn ru_sегодня_послезавтра_вчера() {
        assert_eq!(ru("сегодня").start, Some(kyiv(0, 0, 16)));
        assert_eq!(ru("послезавтра").start, Some(kyiv(0, 0, 18)));
        assert_eq!(ru("вчера").start, Some(kyiv(0, 0, 15)));
    }

    #[test]
    fn ru_budni_is_the_next_workday_strictly_after_today() {
        // now is Wednesday → Thursday 2026-12-17 local midnight
        let p = ru("будни");
        assert!(p.all_day);
        assert_eq!(p.start, Some(kyiv(0, 0, 17)));
    }

    #[test]
    fn ru_weekday_names() {
        assert_eq!(ru("понедельник").start, Some(utc(2026, 12, 20, 22, 0))); // Mon Dec 21
        assert_eq!(ru("четверг").start, Some(kyiv(0, 0, 17))); // Thu Dec 17
        assert_eq!(ru("воскресенье").start, Some(kyiv(0, 0, 20))); // Sun Dec 20
    }

    #[test]
    fn ru_weekday_accusative_with_time() {
        // "среду" = Wednesday (accusative) — today is Wednesday
        let p = ru("среду 10:00");
        assert!(!p.all_day);
        assert_eq!(p.start, Some(kyiv(10, 0, 16)));
        assert_eq!(p.end, Some(kyiv(11, 0, 16)));
        assert_eq!(p.title, "");
    }

    #[test]
    fn ru_prep_glue_is_stripped() {
        let p = ru("встреча в понедельник 14:00 в офисе");
        assert_eq!(p.start, Some(utc(2026, 12, 21, 12, 0))); // Mon Dec 21 14:00 Kyiv
        // the "в" glued before the day word is stripped; "в офисе" stays title
        assert_eq!(p.title, "встреча в офисе");
    }

    // ---------------------------------------------------- uk day words

    #[test]
    fn uk_day_words() {
        assert!(uk("сьогодні").all_day);
        assert_eq!(uk("сьогодні").start, Some(kyiv(0, 0, 16)));
        assert_eq!(uk("завтра").start, Some(kyiv(0, 0, 17)));
        assert_eq!(uk("післязавтра").start, Some(kyiv(0, 0, 18)));
        assert_eq!(uk("вчора").start, Some(kyiv(0, 0, 15)));
    }

    #[test]
    fn uk_budni_and_weekday() {
        assert_eq!(uk("будні").start, Some(kyiv(0, 0, 17))); // Thu
        assert_eq!(uk("понеділок").start, Some(utc(2026, 12, 20, 22, 0))); // Mon Dec 21
        assert_eq!(uk("неділя").start, Some(kyiv(0, 0, 20))); // Sun Dec 20
    }

    #[test]
    fn uk_apostrophe_variant_matches() {
        // typographic apostrophe "п’ятниця" normalises to "п'ятниця"
        let p = uk("п’ятницю 11:00");
        assert_eq!(p.start, Some(kyiv(11, 0, 18))); // Fri Dec 18 11:00
        assert_eq!(p.title, "");
    }

    // ---------------------------------------------------- de day words

    #[test]
    fn de_day_words() {
        assert_eq!(de("heute").start, Some(kyiv(0, 0, 16)));
        assert_eq!(de("morgen").start, Some(kyiv(0, 0, 17)));
        assert_eq!(de("übermorgen").start, Some(kyiv(0, 0, 18)));
        assert_eq!(de("gestern").start, Some(kyiv(0, 0, 15)));
    }

    #[test]
    fn de_weekdays_and_case_insensitivity() {
        assert_eq!(de("Freitag").start, Some(kyiv(0, 0, 18)));
        assert_eq!(de("ÜBERMORGEN").start, Some(kyiv(0, 0, 18)));
        assert_eq!(de("heute").start, de("HEUTE").start);
    }

    // ---------------------------------------------------- times (universal)

    #[test]
    fn clock_bare_hour_hh_mm_hhmm_pm() {
        assert_eq!(en("9 call").start, Some(kyiv(9, 0, 16)));
        assert_eq!(en("9:30 standup").start, Some(kyiv(9, 30, 16)));
        assert_eq!(en("9:30pm gym").start, Some(kyiv(21, 30, 16)));
        assert_eq!(en("14:00 lunch").start, Some(kyiv(14, 0, 16)));
        assert_eq!(en("1430 review").start, Some(kyiv(14, 30, 16)));
    }

    #[test]
    fn clock_invalid_stays_title() {
        let p = en("25:00 x");
        assert_eq!(p.confidence, Confidence::Low);
        assert_eq!(p.title, "25:00 x");
        assert_eq!(p.start, None);
    }

    #[test]
    fn clock_meridiem_edges() {
        // 12:30am → 00:30 same local day; 12pm stays 12:00
        assert_eq!(en("12:30am").start, Some(kyiv(0, 30, 16)));
        assert_eq!(en("12pm").start, Some(kyiv(12, 0, 16)));
        // two-word meridiem
        assert_eq!(en("9:30 pm").start, Some(kyiv(21, 30, 16)));
    }

    #[test]
    fn clock_uppercase_suffix() {
        assert_eq!(en("9:30PM gym").start, Some(kyiv(21, 30, 16)));
    }

    #[test]
    fn soft_times_ru() {
        assert_eq!(ru("полдень").start, Some(kyiv(12, 0, 16)));
        assert_eq!(ru("полночь").start, Some(kyiv(0, 0, 16)));
        assert_eq!(ru("завтра утром").start, Some(kyiv(9, 0, 17)));
        assert_eq!(ru("завтра вечером").end, Some(kyiv(19, 0, 17))); // 18:00 + 60
    }

    #[test]
    fn soft_times_uk() {
        assert_eq!(uk("північ").start, Some(kyiv(0, 0, 16)));
        assert_eq!(uk("завтра ранком").start, Some(kyiv(9, 0, 17)));
        assert_eq!(uk("полудень").start, Some(kyiv(12, 0, 16)));
    }

    #[test]
    fn soft_times_de_word_boundary_discipline() {
        // "Mittag" matches as a whole word; "Mittagessen" does not
        assert_eq!(de("yoga Mittag").start, Some(kyiv(12, 0, 16)));
        let p = de("Mittagessen");
        assert_eq!(p.confidence, Confidence::Low);
        assert_eq!(p.title, "Mittagessen");
        assert_eq!(de("morgen vormittag").start, Some(kyiv(9, 0, 17)));
    }

    #[test]
    fn time_only_anchors_today_even_in_the_past() {
        // now = 07:00Z; 06:00 Kyiv already passed — still today (pinned)
        let p = en("6:00 early call");
        assert_eq!(p.start, Some(kyiv(6, 0, 16)));
        assert_eq!(p.title, "early call");
    }

    // ---------------------------------------------------- ranges

    #[test]
    fn range_one_word() {
        let p = en("14:00-15:30 call");
        assert_eq!(p.start, Some(kyiv(14, 0, 16)));
        assert_eq!(p.end, Some(kyiv(15, 30, 16)));
        assert_eq!(p.confidence, Confidence::High);
        assert_eq!(p.title, "call");
    }

    #[test]
    fn range_bare_hours_and_en_dash() {
        assert_eq!(en("9-10 sync").start, Some(kyiv(9, 0, 16)));
        assert_eq!(en("9-10 sync").end, Some(kyiv(10, 0, 16)));
        assert_eq!(en("14:00–15:30 call").end, Some(kyiv(15, 30, 16)));
    }

    #[test]
    fn range_spaced_dash_word() {
        let p = en("14:00 - 15:30 call");
        assert_eq!(p.start, Some(kyiv(14, 0, 16)));
        assert_eq!(p.end, Some(kyiv(15, 30, 16)));
        assert_eq!(p.title, "call");
    }

    #[test]
    fn range_ru_s_do() {
        let p = ru("созвон с 14:00 до 15:30");
        assert_eq!(p.start, Some(kyiv(14, 0, 16)));
        assert_eq!(p.end, Some(kyiv(15, 30, 16)));
        assert_eq!(p.title, "созвон");
        assert_eq!(p.confidence, Confidence::High);
    }

    #[test]
    fn range_de_von_bis_and_en_from_to() {
        let p = de("Termin von 14:00 bis 15:30");
        assert_eq!(p.start, Some(kyiv(14, 0, 16)));
        assert_eq!(p.end, Some(kyiv(15, 30, 16)));
        assert_eq!(p.title, "Termin");
        let p2 = en("review from 9 to 10");
        assert_eq!(p2.start, Some(kyiv(9, 0, 16)));
        assert_eq!(p2.end, Some(kyiv(10, 0, 16)));
        assert_eq!(p2.title, "review");
    }

    #[test]
    fn range_swapped_is_fixed_with_a_warning() {
        let p = en("15:30-14:00 call");
        assert_eq!(p.start, Some(kyiv(14, 0, 16)));
        assert_eq!(p.end, Some(kyiv(15, 30, 16)));
        assert!(p.warnings.contains(&WARN_RANGE_SWAPPED.to_string()));
    }

    #[test]
    fn range_with_day_word() {
        let p = ru("завтра 14:00-15:30 врач");
        assert_eq!(p.start, Some(kyiv(14, 0, 17)));
        assert_eq!(p.end, Some(kyiv(15, 30, 17)));
        assert_eq!(p.title, "врач");
        assert_eq!(p.confidence, Confidence::High);
    }

    // ---------------------------------------------------- durations

    #[test]
    fn duration_start_plus_duration() {
        let p = en("gym 9:00 45m");
        assert_eq!(p.start, Some(kyiv(9, 0, 16)));
        assert_eq!(p.end, Some(kyiv(9, 45, 16)));
        assert_eq!(p.duration_minutes, Some(45));
        assert_eq!(p.confidence, Confidence::High); // clock + explicit duration
        assert_eq!(p.title, "gym");
    }

    #[test]
    fn duration_2h() {
        let p = en("gym 9:00 2h");
        assert_eq!(p.end, Some(kyiv(11, 0, 16)));
        assert_eq!(p.duration_minutes, Some(120));
    }

    #[test]
    fn duration_slash_minutes_and_hm_form() {
        let p = ru("стендап 9:30 /45");
        assert_eq!(p.end, Some(kyiv(10, 15, 16)));
        assert_eq!(p.duration_minutes, Some(45));
        let p2 = ru("стендап 9:30 /1:30"); // slash-prefixed H:MM → 90 min
        assert_eq!(p2.end, Some(kyiv(11, 0, 16)));
        assert_eq!(p2.duration_minutes, Some(90));
    }

    #[test]
    fn duration_ru_word_units() {
        let p = ru("стендап 9:30 45 минут");
        assert_eq!(p.end, Some(kyiv(10, 15, 16)));
        assert_eq!(p.duration_minutes, Some(45));
        let p2 = ru("врач 10:00 2 часа");
        assert_eq!(p2.end, Some(kyiv(12, 0, 16)));
        assert_eq!(p2.duration_minutes, Some(120));
    }

    #[test]
    fn duration_uk_word_units() {
        let p = uk("dinner 18:00 45 хвилин");
        assert_eq!(p.end, Some(kyiv(18, 45, 16)));
        let p2 = uk("зустріч 10:00 2 годин");
        assert_eq!(p2.end, Some(kyiv(12, 0, 16)));
    }

    #[test]
    fn duration_de_word_units() {
        let p = de("Call 9:00 45 Min.");
        assert_eq!(p.end, Some(kyiv(9, 45, 16)));
        assert_eq!(p.duration_minutes, Some(45));
        let p2 = de("Call 9:00 2 Std.");
        assert_eq!(p2.end, Some(kyiv(11, 0, 16)));
        assert_eq!(p2.duration_minutes, Some(120));
    }

    #[test]
    fn duration_letter_units_are_universal() {
        // "45m"/"2h" parse in every locale
        assert_eq!(ru("gym 9:00 45m").duration_minutes, Some(45));
        assert_eq!(uk("gym 9:00 45m").duration_minutes, Some(45));
        assert_eq!(de("gym 9:00 2h").duration_minutes, Some(120));
    }

    #[test]
    fn duration_word_units_are_locale_strict() {
        // "45 минут" is ru — in en it is plain title text
        let p = en("стендап 9:30 45 минут");
        assert_eq!(p.duration_minutes, None);
        assert_eq!(p.start, Some(kyiv(9, 30, 16))); // the clock still parses
        assert!(p.title.contains("45 минут"));
    }

    #[test]
    fn duration_default_is_60_minutes() {
        let p = en("lunch 12:00");
        assert_eq!(p.end, Some(p.start.unwrap() + chrono::Duration::minutes(DEFAULT_EVENT_MINUTES)));
        assert_eq!(DEFAULT_EVENT_MINUTES, 60);
    }

    #[test]
    fn duration_without_clock_has_no_start() {
        let p = en("call 45m");
        assert_eq!(p.start, None);
        assert_eq!(p.end, None);
        assert_eq!(p.duration_minutes, Some(45));
        assert_eq!(p.confidence, Confidence::Medium);
        assert_eq!(p.title, "call");
    }

    // ---------------------------------------------------- recurrence hints

    #[test]
    fn rec_en_every_day_daily() {
        let p = en("standup every day");
        assert_eq!(p.recurrence_hint, Some(RecurrenceHint { freq: RecurFreq::Daily, byday: None, count: None }));
        assert_eq!(p.title, "standup");
        assert_eq!(p.confidence, Confidence::Low); // recurrence alone is not temporal
        assert_eq!(en("standup daily").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
    }

    #[test]
    fn rec_en_every_monday() {
        let p = en("standup every monday");
        assert_eq!(
            p.recurrence_hint,
            Some(RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(1), count: None })
        );
        assert_eq!(p.title, "standup");
    }

    #[test]
    fn rec_en_count() {
        let p = en("standup every day for 5 times");
        assert_eq!(p.recurrence_hint.and_then(|h| h.count), Some(5));
        assert_eq!(p.title, "standup");
    }

    #[test]
    fn rec_ru() {
        assert_eq!(ru("стендап каждый день").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        assert_eq!(
            ru("стендап каждый понедельник").recurrence_hint,
            Some(RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(1), count: None })
        );
        assert_eq!(ru("стендап ежедневно").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        let p = ru("стендап каждый день 5 раз");
        assert_eq!(p.recurrence_hint.and_then(|h| h.count), Some(5));
        assert_eq!(p.title, "стендап");
    }

    #[test]
    fn rec_uk() {
        assert_eq!(uk("стендап щодня").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        assert_eq!(uk("стендап кожний день").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        assert_eq!(
            uk("стендап кожен понеділок").recurrence_hint,
            Some(RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(1), count: None })
        );
        assert_eq!(uk("стендап щодня 5 разів").recurrence_hint.and_then(|h| h.count), Some(5));
    }

    #[test]
    fn rec_de() {
        assert_eq!(de("Standup jeden Tag").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        assert_eq!(
            de("Standup jeden Freitag").recurrence_hint,
            Some(RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(5), count: None })
        );
        assert_eq!(de("Standup täglich").recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        // adverbial form "montags" = every Monday
        assert_eq!(
            de("Standup montags").recurrence_hint,
            Some(RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(1), count: None })
        );
        assert_eq!(de("Standup jeden Tag 5 Mal").recurrence_hint.and_then(|h| h.count), Some(5));
    }

    #[test]
    fn rec_to_rrule_is_a_minimal_raw_string() {
        let daily = RecurrenceHint { freq: RecurFreq::Daily, byday: None, count: None };
        assert_eq!(daily.to_rrule(), "FREQ=DAILY");
        let weekly = RecurrenceHint { freq: RecurFreq::Weekly, byday: None, count: None };
        assert_eq!(weekly.to_rrule(), "FREQ=WEEKLY");
        let fri = RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(5), count: None };
        assert_eq!(fri.to_rrule(), "FREQ=WEEKLY;BYDAY=FR");
        let counted = RecurrenceHint { freq: RecurFreq::Daily, byday: None, count: Some(3) };
        assert_eq!(counted.to_rrule(), "FREQ=DAILY;COUNT=3");
    }

    #[test]
    fn rec_with_clock_is_medium_and_timed() {
        let p = ru("стендап каждый день 9:30");
        assert_eq!(p.recurrence_hint.map(|h| h.freq), Some(RecurFreq::Daily));
        assert_eq!(p.start, Some(kyiv(9, 30, 16)));
        assert_eq!(p.end, Some(kyiv(10, 30, 16)));
        assert_eq!(p.confidence, Confidence::Medium);
        assert_eq!(p.title, "стендап");
    }

    // ---------------------------------------------------- tags & location

    #[test]
    fn tag_calendar_hint() {
        let p = ru("стендап #work");
        assert_eq!(p.calendar_hint.as_deref(), Some("work"));
        assert_eq!(p.title, "стендап");
        assert_eq!(p.confidence, Confidence::Low); // a tag alone is not temporal
    }

    #[test]
    fn tag_cyrillic_and_location() {
        let p = ru("созвон #команда");
        assert_eq!(p.calendar_hint.as_deref(), Some("команда"));
        let p2 = en("lunch @cafe");
        assert_eq!(p2.location.as_deref(), Some("cafe"));
        assert_eq!(p2.title, "lunch");
        let p3 = ru("ужин @ресторан");
        assert_eq!(p3.location.as_deref(), Some("ресторан"));
    }

    #[test]
    fn tag_extra_tokens_warn_and_first_wins() {
        let p = en("a #work #home");
        assert_eq!(p.calendar_hint.as_deref(), Some("work"));
        assert!(p.warnings.contains(&WARN_MULTI_TAG.to_string()));
    }

    #[test]
    fn tag_and_location_combined() {
        let p = en("standup tomorrow 9:30 #work @zoom");
        assert_eq!(p.calendar_hint.as_deref(), Some("work"));
        assert_eq!(p.location.as_deref(), Some("zoom"));
        assert_eq!(p.start, Some(kyiv(9, 30, 17)));
        assert_eq!(p.title, "standup");
    }

    // ---------------------------------------------------- combined sentences

    #[test]
    fn combined_ru_flagship() {
        let p = ru("стендап завтра 9:30 #work /45 минут");
        assert_eq!(p.title, "стендап");
        assert_eq!(p.start, Some(kyiv(9, 30, 17))); // tomorrow 09:30 Kyiv
        assert_eq!(p.end, Some(kyiv(10, 15, 17))); // + 45 min
        assert_eq!(p.calendar_hint.as_deref(), Some("work"));
        assert_eq!(p.duration_minutes, Some(45));
        assert!(!p.all_day);
        assert_eq!(p.confidence, Confidence::High);
    }

    #[test]
    fn combined_de_flagship() {
        let p = de("team meeting übermorgen 10:00 jeden Freitag");
        assert_eq!(p.title, "team meeting");
        assert_eq!(p.start, Some(kyiv(10, 0, 18))); // day after tomorrow 10:00
        assert_eq!(p.end, Some(kyiv(11, 0, 18))); // default 60 min
        assert_eq!(p.recurrence_hint, Some(RecurrenceHint { freq: RecurFreq::Weekly, byday: Some(5), count: None }));
        assert_eq!(p.confidence, Confidence::Medium);
    }

    #[test]
    fn combined_en_flagship() {
        let p = en("lunch tomorrow 12:30 with Anna @cafe #work");
        assert_eq!(p.title, "lunch with Anna");
        assert_eq!(p.start, Some(kyiv(12, 30, 17)));
        assert_eq!(p.end, Some(kyiv(13, 30, 17)));
        assert_eq!(p.location.as_deref(), Some("cafe"));
        assert_eq!(p.calendar_hint.as_deref(), Some("work"));
        assert_eq!(p.confidence, Confidence::Medium);
    }

    #[test]
    fn combined_all_day_keeps_title() {
        let p = ru("завтра врач");
        assert!(p.all_day);
        assert_eq!(p.title, "врач");
        assert_eq!(p.start, Some(kyiv(0, 0, 17)));
        assert_eq!(p.confidence, Confidence::High);
    }

    #[test]
    fn combined_multiword_title_case_preserved() {
        let p = en("Buy Milk And Eggs tomorrow 9:00");
        assert_eq!(p.title, "Buy Milk And Eggs");
        assert_eq!(p.start, Some(kyiv(9, 0, 17)));
    }

    // ---------------------------------------------------- garbage & empty

    #[test]
    fn empty_input_is_low_and_empty() {
        let p = ru("");
        assert_eq!(p.confidence, Confidence::Low);
        assert_eq!(p.title, "");
        assert_eq!(p.start, None);
        assert_eq!(p.end, None);
        assert!(!p.all_day);
        assert!(p.warnings.is_empty());
    }

    #[test]
    fn garbage_is_low_with_whole_input_as_title() {
        let p = ru("asdf qwer");
        assert_eq!(p.confidence, Confidence::Low);
        assert_eq!(p.title, "asdf qwer");
        assert_eq!(p.start, None);
        assert_eq!(p.end, None);
    }

    #[test]
    fn punctuation_only_is_low() {
        let p = en("!!! ???");
        assert_eq!(p.confidence, Confidence::Low);
        assert_eq!(p.title, "!!! ???");
    }

    #[test]
    fn whitespace_is_collapsed() {
        let p = en("  buy   milk  ");
        assert_eq!(p.title, "buy milk");
        assert_eq!(p.confidence, Confidence::Low);
    }

    // ---------------------------------------------------- locale awareness
    // (the defensible part: ru/uk/de dictionaries are first-class — pinned
    //  both ways: their words resolve in their locale AND not in another)

    #[test]
    fn locale_aware_ru_words_resolve_in_ru_and_nowhere_else() {
        // resolves in ru …
        let p = ru("завтра");
        assert!(p.all_day);
        assert_eq!(p.start, Some(kyiv(0, 0, 17)));
        // … and stays plain title text in en …
        let p2 = en("завтра");
        assert_eq!(p2.confidence, Confidence::Low);
        assert_eq!(p2.title, "завтра");
        assert_eq!(p2.start, None);
        // … and in uk "завтра" also resolves (shared Cyrillic day word)
        assert!(uk("завтра").all_day);
    }

    #[test]
    fn locale_aware_heute_is_de_only() {
        assert!(de("heute").all_day);
        assert_eq!(en("heute").confidence, Confidence::Low);
        assert_eq!(en("heute").title, "heute");
        assert_eq!(ru("heute").confidence, Confidence::Low);
    }

    #[test]
    fn locale_aware_sogodni_is_uk_only() {
        assert!(uk("сьогодні").all_day);
        // ru uses "сегодня", not "сьогодні"
        assert_eq!(ru("сьогодні").confidence, Confidence::Low);
        assert_eq!(ru("сьогодні").title, "сьогодні");
        assert_eq!(en("сьогодні").confidence, Confidence::Low);
    }

    #[test]
    fn locale_aware_en_words_do_not_leak_into_ru() {
        // strict separation: "tomorrow" is an en day word
        let p = ru("tomorrow");
        assert_eq!(p.confidence, Confidence::Low);
        assert_eq!(p.title, "tomorrow");
        assert_eq!(de("tomorrow").confidence, Confidence::Low);
    }

    #[test]
    fn locale_aware_recurrence_is_locale_strict() {
        // "every day" resolves in en only
        assert!(en("standup every day").recurrence_hint.is_some());
        assert!(ru("standup every day").recurrence_hint.is_none());
        // "каждый день" resolves in ru only
        assert!(ru("стендап каждый день").recurrence_hint.is_some());
        assert!(en("стендап каждый день").recurrence_hint.is_none());
        assert!(uk("стендап каждый день").recurrence_hint.is_none());
        // "jeden Tag" resolves in de only
        assert!(de("Standup jeden Tag").recurrence_hint.is_some());
        assert!(en("Standup jeden Tag").recurrence_hint.is_none());
    }

    #[test]
    fn locale_tag_is_normalised_like_i18n() {
        let p = parse_quick_add("завтра", "ru-UA", now(), TZ);
        assert!(p.all_day);
        let p2 = parse_quick_add("завтра", "xx", now(), TZ);
        assert_eq!(p2.confidence, Confidence::Low); // unknown → en dictionary
    }

    // ---------------------------------------------------- time zones

    #[test]
    fn tz_local_date_can_differ_from_utc_date() {
        // 2026-12-14T23:30Z is already Monday 2026-12-15 in Kyiv
        let n = utc(2026, 12, 14, 23, 30);
        let p = parse_quick_add("сегодня", "ru", n, TZ);
        // local Dec 15 00:00 Kyiv = Dec 14 22:00Z — the UTC date lags
        assert_eq!(p.start, Some(utc(2026, 12, 14, 22, 0)));
        assert_eq!(p.start.unwrap().date_naive(), date(2026, 12, 14));
        let p2 = parse_quick_add("завтра", "ru", n, TZ);
        assert_eq!(p2.start, Some(utc(2026, 12, 15, 22, 0))); // local Dec 16
    }

    #[test]
    fn tz_unknown_falls_back_to_utc_with_a_warning() {
        let p = parse_quick_add("завтра", "ru", now(), "Mars/Nicosia");
        assert!(p.warnings.contains(&WARN_TZ_FALLBACK.to_string()));
        // UTC midnight of Dec 17
        assert_eq!(p.start, Some(utc(2026, 12, 17, 0, 0)));
    }

    #[test]
    fn tz_empty_is_utc_silently() {
        let p = parse_quick_add("завтра", "ru", now(), "");
        assert!(!p.warnings.contains(&WARN_TZ_FALLBACK.to_string()));
        assert_eq!(p.start, Some(utc(2026, 12, 17, 0, 0)));
    }

    #[test]
    fn tz_summer_dst_wall_clock_is_preserved() {
        // Kyiv is UTC+3 in summer: Jun 16 00:00 local = Jun 15 21:00Z
        let n = utc(2026, 6, 15, 10, 0);
        let p = parse_quick_add("завтра", "ru", n, TZ);
        assert_eq!(p.start, Some(utc(2026, 6, 15, 21, 0)));
        let p2 = parse_quick_add("завтра 9:00", "ru", n, TZ);
        assert_eq!(p2.start, Some(utc(2026, 6, 16, 6, 0))); // 09:00 Kyiv summer
    }

    #[test]
    fn tz_wall_clock_math_in_kyiv() {
        // 09:00 Kyiv (UTC+2) = 07:00Z
        let p = en("9:00");
        assert_eq!(p.start, Some(utc(2026, 12, 16, 7, 0)));
    }

    // ---------------------------------------------------- confidence rules

    #[test]
    fn confidence_high_cases() {
        assert_eq!(en("14:00-15:00 x").confidence, Confidence::High); // range
        assert_eq!(en("tomorrow").confidence, Confidence::High); // all-day
        assert_eq!(en("x 9:00 30m").confidence, Confidence::High); // clock + duration
    }

    #[test]
    fn confidence_medium_cases() {
        assert_eq!(en("x 9:00").confidence, Confidence::Medium); // default duration
        assert_eq!(en("call 45m").confidence, Confidence::Medium); // duration only
        assert_eq!(ru("завтра 45 минут").confidence, Confidence::Medium); // day + duration, no clock
        assert_eq!(ru("завтра 45 минут").start, None); // … and nothing to anchor
    }

    #[test]
    fn confidence_low_cases() {
        assert_eq!(en("").confidence, Confidence::Low);
        assert_eq!(en("#work").confidence, Confidence::Low);
        assert_eq!(ru("стендап каждый день").confidence, Confidence::Low);
    }

    // ---------------------------------------------------- day-resolution edges

    #[test]
    fn weekday_today_includes_today_workdays_does_not() {
        // now = Wed 2026-12-16
        assert_eq!(en("wednesday").start, Some(kyiv(0, 0, 16))); // today
        // будни skips weekend: Wed → Thu (strictly after today)
        assert_eq!(ru("будни").start, Some(kyiv(0, 0, 17)));
        // a Friday "будни" would land on Monday — pin via a Friday now
        let fri = utc(2026, 12, 18, 7, 0); // Fri 09:00 Kyiv
        let p = parse_quick_add("будни", "ru", fri, TZ);
        assert_eq!(p.start, Some(kyiv(0, 0, 19) + chrono::Duration::days(2))); // Mon Dec 21
    }

    #[test]
    fn first_day_word_wins() {
        let p = ru("завтра послезавтра");
        assert_eq!(p.start, Some(kyiv(0, 0, 17)));
        assert_eq!(p.title, "послезавтра"); // second day word stays title text
    }

    // ------------------------------------------------ P31: date-jump

    /// now = Wed 2026-12-16 09:00 Kyiv → tomorrow = Dec 17.
    #[test]
    fn date_jump_relative_day_words() {
        assert_eq!(
            parse_date_jump("tomorrow", "en", now(), TZ),
            Some(date(2026, 12, 17))
        );
        assert_eq!(
            parse_date_jump("завтра", "ru", now(), TZ),
            Some(date(2026, 12, 17))
        );
        // next Monday after Wed Dec 16 = Dec 21
        assert_eq!(
            parse_date_jump("next monday", "en", now(), TZ),
            Some(date(2026, 12, 21))
        );
        assert_eq!(
            parse_date_jump("montag", "de", now(), TZ),
            Some(date(2026, 12, 21))
        );
    }

    #[test]
    fn date_jump_absolute_date() {
        // bare absolute date with no year → the next occurrence
        assert_eq!(
            parse_date_jump("25 dec", "en", now(), TZ),
            Some(date(2026, 12, 25))
        );
        // shape B: "dec 25"
        assert_eq!(
            parse_date_jump("dec 25", "en", now(), TZ),
            Some(date(2026, 12, 25))
        );
        // a past date rolls to the next year (Dec 27 → next year's Dec 25)
        let late = Utc.with_ymd_and_hms(2026, 12, 29, 7, 0, 0).unwrap();
        assert_eq!(
            parse_date_jump("25 dec", "en", late, TZ),
            Some(date(2027, 12, 25))
        );
        // other locales (ru bare date)
        assert_eq!(
            parse_date_jump("25 дек", "ru", now(), TZ),
            Some(date(2026, 12, 25))
        );
    }

    #[test]
    fn date_jump_next_weekday_is_strictly_after() {
        // now = Wed Dec 16 → "next monday" = Mon Dec 21 (today is not a
        // Monday, so it matches the plain weekday)
        assert_eq!(
            parse_date_jump("next monday", "en", now(), TZ),
            Some(date(2026, 12, 21))
        );
        // now = Mon Dec 21 → "next monday" is strictly after = Dec 28
        let mon = Utc.with_ymd_and_hms(2026, 12, 21, 7, 0, 0).unwrap();
        assert_eq!(
            parse_date_jump("next monday", "en", mon, TZ),
            Some(date(2026, 12, 28))
        );
    }

    #[test]
    fn date_jump_negative_cases_are_not_jumps() {
        // event shape: leftover title words
        assert_eq!(parse_date_jump("tomorrow standup", "en", now(), TZ), None);
        // event shape: a wall-clock time makes it an event
        assert_eq!(parse_date_jump("tomorrow 9:30", "en", now(), TZ), None);
        // event shape: duration
        assert_eq!(parse_date_jump("today 2h", "en", now(), TZ), None);
        // qualifier: #calendar-scoped search, not a jump
        assert_eq!(parse_date_jump("#work tomorrow", "en", now(), TZ), None);
        // no date at all
        assert_eq!(parse_date_jump("standup", "en", now(), TZ), None);
        assert_eq!(parse_date_jump("", "en", now(), TZ), None);
    }
}
