//! Quick-Add NLP recurrence phrases (0.4.3).
//!
//! Pure, side-effect-free parser: a recurrence phrase in en/ru/uk (+ basic
//! de) is turned into an app-native RRULE string plus an optional wall-clock
//! time anchor. The canonical RRULE output shape matches
//! [`crate::recurrence::rrule_from_builder`] byte-for-byte so the parsed
//! rule round-trips through [`crate::recurrence::parse_rrule`] unchanged.
//!
//! Supported phrase families:
//! - daily / weekly / monthly / yearly with optional interval
//!   ("every day", "every 2 weeks", "каждые 2 недели", "кожен місяць")
//! - weekdays ("every workday", "по будням", "щодня, крім вихідних")
//! - weekdays list ("every monday and friday", "по понедельникам")
//! - "next <weekday>" ("next Friday", "в пятницу", "у п'ятницю")
//! - time-of-day words ("every morning at 9", "по утрам", "10-11")
//! - "on the Nth weekday" monthly ("every second monday",
//!   "каждый второй понедельник")
//!
//! Unparseable input returns `None` — never panics, never guesses. No I/O,
//! no new dependencies: chrono + plain string matching only.

use chrono::{DateTime, Utc};

/// Parsed recurrence phrase: a canonical RRULE (without any time component)
/// plus an optional wall-clock anchor ("HH:MM" or "HH:MM-HH:MM").
///
/// The anchor is deliberately NOT part of the RRULE string: non-standard
/// tokens make [`crate::recurrence::parse_rrule`] mark the rule as
/// unsupported and the recurrence editor locks to Custom. Callers apply
/// the anchor to the event start/end separately.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurrencePhrase {
    /// Canonical RRULE, e.g. `FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,FR`.
    pub rrule: String,
    /// Optional wall-clock anchor: `"09:00"` or `"09:00-11:00"`.
    pub at: Option<String>,
}

/// One built-in preset for the recurrence picker (pure data).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecurrencePresetDef {
    /// Canonical RRULE of the preset.
    pub rule: &'static str,
    /// i18n key of the preset label (must exist in all four locales).
    pub label_key: &'static str,
    /// `Some((position, iso-weekday))` for "Nth weekday of the month"
    /// presets; `None` for plain rules.
    pub nth: Option<(i64, u32)>,
}

/// Built-in presets for the recurrence picker (0.4.3 expansion):
/// every day / every week / every 2 weeks / monthly on day 1 / yearly /
/// workdays / monthly on the Nth weekday. `nth = None` presets render a
/// plain RRULE; `Some((pos, iso))` presets are applied by the editor as
/// `preset_monthly_nth(pos, iso)`.
pub const PRESETS: &[RecurrencePresetDef] = &[
    RecurrencePresetDef {
        rule: "FREQ=DAILY",
        label_key: "rec.preset.daily",
        nth: None,
    },
    RecurrencePresetDef {
        rule: "FREQ=WEEKLY",
        label_key: "rec.preset.weekly",
        nth: None,
    },
    RecurrencePresetDef {
        rule: "FREQ=WEEKLY;INTERVAL=2",
        label_key: "rec.preset.every_2_weeks",
        nth: None,
    },
    RecurrencePresetDef {
        rule: "FREQ=MONTHLY;BYMONTHDAY=1",
        label_key: "rec.preset.monthly_day_1",
        nth: None,
    },
    RecurrencePresetDef {
        rule: "FREQ=YEARLY",
        label_key: "rec.preset.yearly",
        nth: None,
    },
    RecurrencePresetDef {
        rule: "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
        label_key: "rec.preset.weekdays",
        nth: None,
    },
    RecurrencePresetDef {
        rule: "FREQ=MONTHLY;BYDAY=1MO",
        label_key: "rec.preset.monthly_nth",
        nth: Some((1, 1)),
    },
];

// ---------------------------------------------------------------------------
// locale / word normalisation
// ---------------------------------------------------------------------------

/// Normalise a BCP-47-ish tag to one of the supported short codes
/// (same convention as [`crate::nlp`]: `ru-UA` → `ru`, unknown → `en`).
pub fn norm_locale(locale: &str) -> String {
    let tag = locale.trim().to_lowercase();
    let base = tag.split(['-', '_']).next().unwrap_or("en").to_string();
    match base.as_str() {
        "en" | "ru" | "uk" | "de" => base,
        _ => "en".to_string(),
    }
}

/// Lowercase, unify apostrophes, strip surrounding punctuation.
fn words_of(phrase: &str) -> Vec<String> {
    phrase
        .split_whitespace()
        .map(|w| {
            w.to_lowercase()
                .replace(['’', '‘'], "'")
                .trim_matches(|c: char| ",;!?.()[]{}".contains(c))
                .to_string()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

/// Parse `HH` / `H` / `HH:MM` / `H:MM` into `(hours, minutes)`. Also accepts
/// the compact 12-hour forms `9am` / `9:30pm` / `9 am` (0.4.3 review).
fn parse_clock(word: &str) -> Option<(u32, u32)> {
    let lower = word.to_lowercase();
    let (clock, is_pm) = if let Some(s) = lower.strip_suffix("am") {
        (s, false)
    } else if let Some(s) = lower.strip_suffix("pm") {
        (s, true)
    } else {
        (lower.as_str(), false)
    };
    if clock.is_empty() {
        return None;
    }
    let (h_s, m_s) = clock.split_once(':').unwrap_or((clock, "0"));
    let h: u32 = h_s.parse().ok()?;
    let m: u32 = m_s.parse().ok()?;
    if m >= 60 {
        return None;
    }
    // 12-hour suffix given explicitly: accept 1..=12 and map 12am → 0,
    // 12pm → 12, 1pm → 13 … (bare numbers stay 24-hour clock).
    let h = if lower.ends_with("am") || lower.ends_with("pm") {
        if !(1..=12).contains(&h) {
            return None;
        }
        if is_pm {
            if h == 12 { 12 } else { h + 12 }
        } else if h == 12 {
            0
        } else {
            h
        }
    } else {
        h
    };
    if h < 24 {
        Some((h, m))
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// per-locale dictionaries
// ---------------------------------------------------------------------------

/// Plural / inflected unit words per freq index (0=day, 1=week, 2=month,
/// 3=year) — includes adverbial forms ("щодня", "daily", "täglich"). The
/// caller consumes the whole run of unit words.
fn unit_words(locale: &str) -> &'static [&'static [&'static str]] {
    match locale {
        "ru" => &[
            &["день", "дня", "дней", "ежедневно", "дневно"],
            &["неделю", "недели", "недель"],
            &["месяц", "месяца", "месяцев", "ежемесячно"],
            &["год", "года", "лет", "году", "ежегодно"],
        ],
        "uk" => &[
            &["день", "дня", "днів", "щодня", "денно"],
            &["тиждень", "тижня", "тижнів", "тижні", "щотижня"],
            &["місяць", "місяця", "місяців", "щомісяця"],
            &["рік", "роки", "років", "щороку"],
        ],
        "de" => &[
            &["tag", "tags", "täglich", "taeglich"],
            &["woche", "wochen", "wöchentlich"],
            &["monat", "monate", "monatlich"],
            &["jahr", "jahre", "jährlich", "jaehrlich"],
        ],
        _ => &[
            &["day", "days", "daily"],
            &["week", "weeks", "weekly"],
            &["month", "months", "monthly"],
            &["year", "years", "yearly", "annually", "annual"],
        ],
    }
}

/// Ordinal / interval head keywords ("every", "each", "каждые", ...).
fn is_interval_head(w: &str, locale: &str) -> bool {
    match locale {
        "ru" => matches!(w, "каждый" | "каждую" | "каждое" | "каждые" | "через"),
        "uk" => matches!(w, "кожен" | "кожна" | "кожне" | "кожні" | "через"),
        "de" => matches!(w, "alle" | "jede" | "jeden" | "jedes" | "jeder" | "je"),
        _ => matches!(w, "every" | "each"),
    }
}

/// Glue prepositions allowed before unit words / weekdays ("in the morning",
/// "в пятницу", "у п'ятницю").
fn is_glue(w: &str) -> bool {
    matches!(w, "the" | "в" | "у" | "на" | "ан" | "den" | "op" | "an" | "om")
}

/// Weekday dictionary: (locale word(s), ISO weekday 1=Mon … 7=Sun).
/// Accepts all the inflected forms actually seen in phrases.
fn weekday_words(locale: &str) -> &'static [(&'static str, u32)] {
    match locale {
        "ru" => &[
            ("понедельник", 1),
            ("понедельника", 1),
            ("понедельникам", 1),
            ("пн", 1),
            ("вторник", 2),
            ("вторника", 2),
            ("вторникам", 2),
            ("вт", 2),
            ("среда", 3),
            ("среду", 3),
            ("среде", 3),
            ("средам", 3),
            ("ср", 3),
            ("четверг", 4),
            ("четверга", 4),
            ("четвергам", 4),
            ("чт", 4),
            ("пятница", 5),
            ("пятницу", 5),
            ("пятнице", 5),
            ("пятницам", 5),
            ("пт", 5),
            ("суббота", 6),
            ("субботу", 6),
            ("субботе", 6),
            ("субботам", 6),
            ("сб", 6),
            ("воскресенье", 7),
            ("воскресенья", 7),
            ("воскресеньям", 7),
            ("вс", 7),
            ("будни", 0),
            ("будний", 0),
        ],
        "uk" => &[
            ("понеділок", 1),
            ("понеділка", 1),
            ("понеділкам", 1),
            ("понеділки", 1),
            ("пн", 1),
            ("вівторок", 2),
            ("вівторка", 2),
            ("вівторкам", 2),
            ("вівторки", 2),
            ("вт", 2),
            ("середа", 3),
            ("середу", 3),
            ("середи", 3),
            ("середам", 3),
            ("ср", 3),
            ("четвер", 4),
            ("четверга", 4),
            ("четвергам", 4),
            ("четверги", 4),
            ("чт", 4),
            ("п'ятниця", 5),
            ("п'ятницю", 5),
            ("п'ятниці", 5),
            ("п'ятницям", 5),
            ("пт", 5),
            ("субота", 6),
            ("суботу", 6),
            ("суботи", 6),
            ("суботам", 6),
            ("сб", 6),
            ("неділя", 7),
            ("неділю", 7),
            ("неділі", 7),
            ("неділям", 7),
            ("нд", 7),
            ("будні", 0),
        ],
        "de" => &[
            ("montag", 1),
            ("montags", 1),
            ("dienstag", 2),
            ("dienstags", 2),
            ("mittwoch", 3),
            ("mittwochs", 3),
            ("donnerstag", 4),
            ("donnerstags", 4),
            ("freitag", 5),
            ("freitags", 5),
            ("samstag", 6),
            ("samstags", 6),
            ("sonntag", 7),
            ("sonntags", 7),
        ],
        _ => &[
            ("monday", 1),
            ("mondays", 1),
            ("mon", 1),
            ("tuesday", 2),
            ("tuesdays", 2),
            ("tue", 2),
            ("tues", 2),
            ("wednesday", 3),
            ("wednesdays", 3),
            ("wed", 3),
            ("thursday", 4),
            ("thursdays", 4),
            ("thu", 4),
            ("thurs", 4),
            ("friday", 5),
            ("fridays", 5),
            ("fri", 5),
            ("saturday", 6),
            ("saturdays", 6),
            ("sat", 6),
            ("sunday", 7),
            ("sundays", 7),
            ("sun", 7),
            ("weekday", 0),
            ("weekdays", 0),
            ("workday", 0),
            ("workdays", 0),
        ],
    }
}

/// Time-of-day words: (word, hour, minute). ISO weekday code 0 is reserved
/// for the workdays pseudo-day and never reaches an RRULE.
fn time_of_day_words(locale: &str) -> &'static [(&'static str, u32, u32)] {
    match locale {
        "ru" => &[
            ("утро", 9, 0),
            ("утрам", 9, 0),
            ("утра", 9, 0),
            ("день", 13, 0),
            ("днем", 13, 0),
            ("вечер", 19, 0),
            ("вечерам", 19, 0),
            ("вечера", 19, 0),
            ("ночь", 22, 0),
            ("ночам", 22, 0),
            ("ночи", 22, 0),
        ],
        "uk" => &[
            ("ранок", 9, 0),
            ("ранкам", 9, 0),
            ("ранку", 9, 0),
            ("ранково", 9, 0),
            ("день", 13, 0),
            ("днем", 13, 0),
            ("вечір", 19, 0),
            ("вечорам", 19, 0),
            ("вечора", 19, 0),
            ("ніч", 22, 0),
            ("нічам", 22, 0),
            ("ночі", 22, 0),
        ],
        "de" => &[
            ("morgens", 9, 0),
            ("vormittags", 10, 0),
            ("nachmittags", 15, 0),
            ("abends", 19, 0),
            ("nachts", 22, 0),
        ],
        _ => &[
            ("morning", 9, 0),
            ("mornings", 9, 0),
            ("noon", 12, 0),
            ("afternoon", 15, 0),
            ("evening", 19, 0),
            ("evenings", 19, 0),
            ("night", 22, 0),
            ("nights", 22, 0),
        ],
    }
}

/// Ordinal words → 1-based position ("first"=1 … "fourth"=4, "last"=-1).
fn ordinal_word(w: &str, locale: &str) -> Option<i64> {
    match locale {
        "ru" => match w {
            "первый" | "первое" | "первую" | "перший" | "перша" | "перше" => Some(1),
            "второй" | "второе" | "другой" | "друге" | "другий" | "друга" => Some(2),
            "третий" | "третие" | "третя" | "третє" | "третій" | "третя_варіант" => Some(3),
            "четвертый" | "четвёртый" | "четвертое" | "четверта" | "четверте" => Some(4),
            "последний" | "останній" | "остання" | "останнє" => Some(-1),
            _ => None,
        },
        "uk" => match w {
            "перший" | "перша" | "перше" | "першу" => Some(1),
            "другий" | "друга" | "друге" | "другу" => Some(2),
            "третій" | "третя" | "третє" => Some(3),
            "четвертий" | "четверта" | "четверте" => Some(4),
            "останній" | "остання" | "останнє" => Some(-1),
            _ => None,
        },
        "de" => match w {
            "erste" | "ersten" | "erstes" => Some(1),
            "zweite" | "zweiten" | "zweites" => Some(2),
            "dritte" | "dritten" | "drittes" => Some(3),
            "vierte" | "vierten" | "viertes" => Some(4),
            "letzte" | "letzten" | "letztes" => Some(-1),
            _ => None,
        },
        _ => match w {
            "first" => Some(1),
            "second" => Some(2),
            "third" => Some(3),
            "fourth" => Some(4),
            "last" => Some(-1),
            _ => None,
        },
    }
}

/// "and"-style conjunctions joining weekdays — per locale, so a Russian
/// "и" never joins English day tokens and vice versa.
fn is_and(w: &str, locale: &str) -> bool {
    match locale {
        "ru" => matches!(w, "и" | "да"),
        "uk" => matches!(w, "і" | "й" | "та"),
        "de" => w == "und",
        _ => w == "and",
    }
}

/// Is `w` a word the parser can consume anywhere in a phrase? Used by the
/// strict full-consumption check: any leftover word that is not a known
/// phrase token makes the whole phrase unparseable.
fn is_known_word(w: &str, locale: &str) -> bool {
    if is_interval_head(w, locale)
        || is_glue(w)
        || is_and(w, locale)
        || ordinal_word(w, locale).is_some()
        || weekday_words(locale).iter().any(|(d, _)| *d == w)
        || time_of_day_words(locale).iter().any(|(d, _, _)| *d == w)
        || unit_words(locale).iter().any(|units| units.contains(&w))
        || is_interval_number(w)
    {
        return true;
    }
    // glued weekday adverbs ("щопонеділка", "понедельникам", "montags")
    if is_glued_weekday(w, locale) {
        let base = if locale == "uk" {
            w.strip_prefix("що").unwrap_or(w)
        } else {
            w
        };
        if weekday_words(locale).iter().any(|(wd, _)| *wd == base)
            || weekday_words(locale).iter().any(|(wd, _)| *wd == w)
        {
            return true;
        }
    }
    match locale {
        "ru" => matches!(
            w,
            "по" | "до" | "с" | "во"
                | "будням" | "будним" | "будние" | "дни" | "днем" | "утра" | "вечера"
        ),
        "uk" => matches!(
            w,
            "по"
                | "до"
                | "що"
                | "робочим"
                | "дням"
                | "робочі"
                | "дні"
                | "будням"
                | "з"
                | "ранку"
                | "вечора"
        ),
        "de" => matches!(w, "bis" | "werktags" | "an" | "werktagen" | "um"),
        _ => matches!(
            w,
            "from" | "to" | "on" | "by" | "in" | "next" | "st" | "nd" | "rd" | "th"
        )
        || parse_clock(w).is_some()
        || day_of_month(w, locale).is_some(),
    }
}

/// Strict full-consumption check (0.4.3 review): every word of the body
/// (the phrase with its time-anchor tail removed) must be a known phrase
/// token. A trailing unknown or unconsumed day ("every monday garbage",
/// "every monday tuesday" when a token was dropped) rejects the phrase
/// instead of silently truncating it.
fn body_fully_known(body: &[String], locale: &str) -> bool {
    body.iter().all(|w| is_known_word(w, locale))
}

/// Parse a day-of-month ordinal: `"1"`/`"21"`/`"31"` (1..=31, optionally
/// with a `1st`/`2nd`/`3rd`/`4th` suffix) or the ordinal words "first" (1)
/// / "last" (-1, meaning the last day of the month). Used by
/// "every month on the 1st" / "on the last day" (0.4.3 review).
fn day_of_month(w: &str, locale: &str) -> Option<i64> {
    // "1st" / "2nd" / "3rd" / "4th" … or a plain day number 1..=31 (only
    // accepted right after "on [the]" / "day", see the month tail).
    if let Some(numeric) = w
        .strip_suffix("st")
        .or_else(|| w.strip_suffix("nd"))
        .or_else(|| w.strip_suffix("rd"))
        .or_else(|| w.strip_suffix("th"))
        .filter(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
    {
        let n: i64 = numeric.parse().ok()?;
        return (1..=31).contains(&n).then_some(n);
    }
    if !w.is_empty() && w.chars().all(|c| c.is_ascii_digit()) {
        let n: i64 = w.parse().ok()?;
        return (1..=31).contains(&n).then_some(n);
    }
    if let Some(pos) = ordinal_word(w, locale) {
        if pos == -1 {
            return Some(-1); // "last" → last day of the month
        }
        if matches!(pos, 1..=4) {
            // "first" is 1; second/third/fourth as day-of-month ordinals
            return Some(pos);
        }
    }
    None
}

/// A positive interval number ("2", "3"). Accepted on its own only right
/// after an interval head, by the parser's interval step.
fn is_interval_number(w: &str) -> bool {
    matches!(w.parse::<u32>(), Ok(n) if (1..=52).contains(&n))
}

/// Entry point used by callers outside the crate when they only have the
/// string phrase; mirrors `parse_recurrence_phrase` (kept for symmetry).

/// Weekday list collection (0.4.3 review): after the first weekday, skip
/// conjunctions and collect every following weekday token — comma lists
/// arrive as separate words because `words_of` strips punctuation.
fn collect_weekdays(rest: &[String], locale: &str) -> (Vec<u32>, usize) {
    let mut days: Vec<u32> = Vec::new();
    let mut k = 0usize;
    while k < rest.len() {
        let word = rest[k].as_str();
        if let Some((_, iso)) = weekday_words(locale).iter().find(|(wd, _)| *wd == word) {
            days.push(*iso);
            k += 1;
            continue;
        }
        if is_and(word, locale) {
            // "and"/"и" only continues the list when another day follows
            if k + 1 < rest.len()
                && weekday_words(locale)
                    .iter()
                    .any(|(wd, _)| *wd == rest[k + 1].as_str())
            {
                k += 1; // consume the conjunction, the day is taken next loop
                continue;
            }
        }
        break;
    }
    (days, k)
}

/// Time-anchor prepositions: words that may introduce a trailing clock time.
fn time_preps(locale: &str) -> &'static [&'static str] {
    match locale {
        "ru" | "uk" => &["в", "о", "во", "с", "з"],
        "de" => &["um", "ab"],
        _ => &["at", "from", "on"],
    }
}

/// Workdays phrase detection (whole word list, after the head keyword).
fn is_workdays(w: &[String], locale: &str) -> bool {
    let eq = |want: &[&str]| {
        w.len() == want.len()
            && w
                .iter()
                .map(String::as_str)
                .eq(want.iter().copied())
    };
    match locale {
        "ru" => {
            eq(&["по", "будням"])
                || eq(&["будни"])
                || eq(&["будние", "дни"])
                || eq(&["по", "будним", "дням"])
        }
        "uk" => {
            eq(&["по", "будням"])
                || eq(&["будні"])
                || eq(&["по", "робочим", "дням"])
                || eq(&["робочі", "дні"])
        }
        "de" => eq(&["an", "werktagen"]) || eq(&["werktags"]) || eq(&["werktags", "an"]),
        _ => {
            eq(&["workday"])
                || eq(&["workdays"])
                || eq(&["weekday"])
                || eq(&["weekdays"])
        }
    }
}

/// Is the word a glued weekday adverb ("щопонеділка", "по понедельникам",
/// "montags") rather than a unit / freq word?
fn is_glued_weekday(w: &str, locale: &str) -> bool {
    match locale {
        "ru" => {
            w.ends_with("никам")
                || matches!(
                    w,
                    "будням"
                        | "утрам"
                        | "утра"
                        | "вечерам"
                        | "вечера"
                        | "ночам"
                        | "ночи"
                )
        }
        "uk" => {
            w.starts_with("що")
                || matches!(
                    w,
                    "будням" | "ранкам" | "ранку" | "вечорам" | "вечора" | "ночам" | "ночі"
                )
        }
        "de" => w.ends_with("s"),
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// parsing
// ---------------------------------------------------------------------------

/// Parse a recurrence phrase. `locale` is normalised internally
/// (`ru-UA` → `ru`); unknown locales fall back to English. `now` is unused
/// for now (kept for a future "next Friday" → absolute-date anchor) but is
/// part of the stable public API.
///
/// Returns `None` for empty, whitespace-only, or unparseable input.
pub fn parse_recurrence_phrase(
    phrase: &str,
    locale: &str,
    _now: DateTime<Utc>,
) -> Option<RecurrencePhrase> {
    let locale = norm_locale(locale);
    let words = words_of(phrase);
    if words.is_empty() {
        return None;
    }
    parse_recurrence_words(&words, &locale)
}

/// The real parser: word list → recurrence (or `None`).
fn parse_recurrence_words(w: &[String], locale: &str) -> Option<RecurrencePhrase> {
    // 1. time anchor tail ("at 9", "в 10-11", "с 9 до 10")
    let (body, at) = split_time_anchor(w, locale)?;
    if body.is_empty() {
        return None; // a bare time is not a recurrence
    }

    // strict 0.4.3 review: the phrase body must be fully consumed by known
    // recurrence words — an unknown leftover word ("every weekday garbage",
    // "every monday tuesday" with a dropped token) rejects the whole phrase
    // instead of silently truncating the rule.
    if !body_fully_known(body, locale) {
        return None;
    }

    // 2. head scan: keyword / "next" / "by" / glue
    let mut i = 0usize;
    let head = body[0].as_str();
    let mut next_iso: Option<u32> = None;
    let mut fixed_at: Option<String> = None;
    // ru/uk adverbial heads ("по понедельникам", "щопонеділка"): consumed
    // lazily — only when a following word exists, so single-word adverbs
    // ("щодня", "щомісяця", "щопонеділка") reach the body branches intact.
    let lazy_head = head == "по" && (locale == "ru" || locale == "uk");
    if is_interval_head(head, locale) {
        i = 1;
    } else if lazy_head {
        // handled after the interval number (step 3)
    } else if head == "next" {
        let (iso, rest) = weekday_match(&body[1..], locale)?;
        // only a bare weekday (plus an already-split time anchor) is valid
        // after "next" — a leftover day list ("next friday monday") rejects.
        if rest != 1 && tail_time_of_day(&body[1 + rest..], locale).is_none() {
            return None;
        }
        if let Some((h, m)) = tail_time_of_day(&body[1 + rest..], locale) {
            fixed_at = Some(format!("{h:02}:{m:02}"));
        }
        next_iso = Some(iso);
    } else if (head == "by" || head == "in") && body.len() >= 2 {
        // "in the morning" — skip glue between the head and the time word
        let mut k = 1usize;
        while k < body.len() && is_glue(body[k].as_str()) {
            k += 1;
        }
        if k >= body.len() {
            return None;
        }
        let (h, m) = match time_of_day_words(locale)
            .iter()
            .find(|(word, _, _)| *word == body[k].as_str())
        {
            Some((_, h, m)) => (*h, *m),
            None => return None,
        };
        if k + 1 < body.len() && tail_time_of_day(&body[k + 1..], locale).is_some() {
            return None; // "by morning at 9 at 10" — contradictory
        }
        fixed_at = Some(format!("{h:02}:{m:02}"));
        i = k + 1;
    } else if head == "on" && body.len() >= 2 {
        // "on the 1st" / "on day 15" / "on the first day" — the day-of-month
        // tail is validated when the monthly branch (step 7) renders the rule.
        i = 1;
        if i < body.len() && is_glue(body[i].as_str()) {
            i += 1;
        }
        if i < body.len() && body[i] == "day" {
            i += 1;
        }
    } else if is_glue(head) && head != "the" {
        i = 1;
        if i < body.len() && is_glue(body[i].as_str()) {
            i += 1;
        }
    }
    if i >= body.len() {
        return None; // "every", "next", "in the" — nothing left
    }

    // 3. interval number ("2", "2-е")
    let interval: u32 = match body[i].parse::<u32>() {
        Ok(n @ 1..=52) => {
            i += 1;
            n
        }
        _ => 1,
    };
    if i >= body.len() {
        return None; // "every 2" — dangling
    }

    // 3a. workdays — checked against the full phrase (incl. the ru/uk head)
    // BEFORE the lazy head is consumed, so "по будням" / "по робочим дням"
    // match. Time anchor scans the whole phrase tail ("по будням в 19").
    if is_workdays(&body[i..], locale) {
        let anchor = tail_time_of_day(&body[i..], locale).map(|(h, m)| format!("{h:02}:{m:02}"));
        return Some(RecurrencePhrase {
            rrule: "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".to_string(),
            at: at.or(anchor),
        });
    }

    // 3b. lazily consume a ru/uk "по" preposition head ("по понеділкам") —
    // only for a genuine two-word head. Single-word "що…" adverbs
    // ("щодня", "щомісяця", "щопонеділка") are NOT consumed here: they reach
    // step 7 (freq unit) or step 8 (glued weekday, strips the "що" prefix).
    if lazy_head && i == 0 && body.len() >= 2 {
        i = 1;
    }

    // 4. optional second glue ("every in the morning" — unlikely but harmless)
    if is_glue(body[i].as_str()) {
        i += 1;
        if i < body.len() && is_glue(body[i].as_str()) {
            i += 1;
        }
    }
    if i >= body.len() {
        return None;
    }

    let rest = &body[i..];
    let unit = rest[0].as_str();

    // 5. explicit "next <weekday>" wins
    if let Some(iso) = next_iso {
        if tail_time_of_day(rest, locale).is_some() && rest.len() == 1 {
            // "next friday at 9" — the anchor was already split off
        }
        return Some(RecurrencePhrase {
            rrule: render_weekly(1, Some(vec![iso])),
            at: at.or(fixed_at),
        });
    }

    // 6. (workdays handled in step 3a — before the lazy head is consumed)

    // 7. freq word ("every day", "каждые 2 недели", "кожен місяць")
    // The frequency is located by scanning the per-freq unit lists; adverbial
    // forms ("щодня", "daily", "täglich") live there too.
    let freq_idx = unit_words(locale)
        .iter()
        .position(|units| units.contains(&unit));
    if let Some(freq_idx) = freq_idx {
        // how many words the freq branch consumes after the freq word itself
        let consumed = if freq_idx == 0 {
            1 // "день": also a time-of-day word — only the unit itself counts
        } else {
            consume_unit_words(rest, freq_idx, locale)
        };
        let tail = &rest[consumed..];
        let anchor = tail_time_of_day(tail, locale).map(|(h, m)| format!("{h:02}:{m:02}"));
        // everything after the unit must be a day-of-month (monthly only)
        // or a time-of-day word; anything else rejects the phrase.
        let mut bymonthday: Option<i64> = None;
        let month_day_tail = tail.first().map(|w| {
            matches!(w.as_str(), "on" | "the" | "day" | "of")
                || is_glue(w.as_str())
                || (locale == "ru" && matches!(w.as_str(), "число" | "числа"))
                || (locale == "uk" && matches!(w.as_str(), "число" | "числа"))
        }) == Some(true);
        if month_day_tail && freq_idx == 2 {
            // skip "on the" / "day of" / "on the <ordinal> day" glue
            let mut k = 0usize;
            while k < tail.len()
                && (matches!(tail[k].as_str(), "on" | "the" | "of")
                    || is_glue(tail[k].as_str())
                    || matches!(tail[k].as_str(), "число" | "числа"))
            {
                k += 1;
            }
            // "every month on the last day" / "on the first day": the loop
            // above stops on "last"/"first" (not glue), so "last day" is not
            // skipped — the ordinal itself is the value and "day" is the unit.
            // bare "on day 15": the "day" word right after the glue is
            // skipped before the numeric day value.
            if k < tail.len() && tail[k] == "day" {
                k += 1;
            }
            let day_val = if k < tail.len() {
                day_of_month(tail[k].as_str(), locale)
            } else {
                None
            };
            if let Some(day) = day_val {
                bymonthday = Some(day);
                // "on the last day" / "on the first day": the ordinal word
                // carries the value; the trailing unit "day" is consumed too.
                k += if k + 1 < tail.len()
                    && tail[k + 1] == "day"
                    && k + 2 == tail.len()
                {
                    2
                } else {
                    1
                };
            }
            if bymonthday.is_none() {
                return None; // "every month on foo" — not a day of month
            }
            let after = &tail[k..];
            if !after.is_empty() && tail_time_of_day(after, locale).is_none() {
                return None; // leftover words were not consumed by the rule
            }
        } else if freq_idx != 2 && month_day_tail && !tail.is_empty() {
            return None; // "every week on the 1st" — not a weekly concept
        } else if !tail.is_empty() && anchor.is_none() {
            // "every day foo" — the tail was not a time anchor or a day tail
            return None;
        }
        let rrule = match freq_idx {
            0 => render_daily(interval),
            1 => render_weekly(interval, None),
            2 => render_monthly(interval, bymonthday),
            _ => render_yearly(interval),
        };
        return Some(RecurrencePhrase {
            rrule,
            at: at.or(anchor),
        });
    }

    // 8. glued weekday adverbs ("понедельникам", "щопонеділка", "montags")
    // ru/uk heads ("по", "що…") are consumed in step 2; strip the "що"
    // prefix here so "щопонеділка" matches the "понеділка" dict entry.
    if is_glued_weekday(unit, locale) {
        let base = if locale == "uk" {
            unit.strip_prefix("що").unwrap_or(unit)
        } else {
            unit
        };
        if let Some((_, iso)) = weekday_words(locale).iter().find(|(wd, _)| *wd == base) {
            let after = &rest[1..];
            let anchor = tail_time_of_day(after, locale).map(|(h, m)| format!("{h:02}:{m:02}"));
            // a glued adverb may be followed only by a time anchor or another
            // weekday (joined by "and"/"и"/","); any other leftover rejects.
            let mut days = vec![*iso];
            if !after.is_empty() && tail_time_of_day(after, locale).is_none() {
                let (extra, consumed) = collect_weekdays(after, locale);
                if extra.is_empty() || consumed != after.len() {
                    return None;
                }
                days.extend(extra);
            }
            return Some(RecurrencePhrase {
                rrule: render_weekly(interval, Some(days)),
                at: at.or(anchor),
            });
        }
    }

    // 9. weekday (with optional "and"/"и"/","-joined list). A bare weekday
    // without a head ("Monday") is ambiguous → None; steps 2/5/8 guarantee a
    // head when this branch is valid.
    if i > 0 {
        if weekday_words(locale).iter().any(|(wd, _)| *wd == unit) {
            let (days, k) = collect_weekdays(rest, locale);
            if !days.is_empty() {
                let anchor = tail_time_of_day(&rest[k..], locale).map(|(h, m)| format!("{h:02}:{m:02}"));
                // everything after the collected list must be the time anchor
                // (already split off at step 1, so only a trailing time-of-day
                // word can remain); any leftover token rejects the phrase.
                if !&rest[k..].is_empty() && anchor.is_none() {
                    return None;
                }
                return Some(RecurrencePhrase {
                    rrule: render_weekly(interval, Some(days)),
                    at: at.or(anchor),
                });
            }
        }
    }

    // 10. "on the Nth weekday" ("every second monday")
    if i > 0 {
        if let Some(pos) = ordinal_word(unit, locale) {
            if rest.len() >= 2 {
                if let Some((_, iso)) = weekday_words(locale)
                    .iter()
                    .find(|(wd, _)| *wd == rest[1].as_str())
                {
                    let anchor =
                        tail_time_of_day(&rest[2..], locale).map(|(h, m)| format!("{h:02}:{m:02}"));
                    if !&rest[2..].is_empty() && anchor.is_none() {
                        return None; // leftover token after "every second monday"
                    }
                    let rrule = render_monthly_nth(interval, pos, *iso);
                    return Some(RecurrencePhrase { rrule, at: at.or(anchor) });
                }
            }
        }
    }

    // 11. bare time-of-day word ("every morning") — only with a consumed head
    if i > 0 && rest.len() == 1 {
        if let Some((h, m)) = time_of_day_words(locale)
            .iter()
            .find(|(word, _, _)| *word == unit)
            .map(|(_, h, m)| (*h, *m))
        {
            return Some(RecurrencePhrase {
                rrule: "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR".to_string(),
                at: at.or(Some(format!("{h:02}:{m:02}"))),
            });
        }
    }

    None
}

/// How many words the freq-word branch consumed after the freq word itself.
fn consume_unit_words(rest: &[String], freq_idx: usize, locale: &str) -> usize {
    let units = unit_words(locale)[freq_idx];
    let mut n = 1usize; // the freq word itself
    while n < rest.len() && units.contains(&rest[n].as_str()) {
        n += 1;
    }
    n
}

/// Match a weekday at the head of `words` → (iso, words consumed).
fn weekday_match(words: &[String], locale: &str) -> Option<(u32, usize)> {
    let first = words.first()?.as_str();
    for (wd, iso) in weekday_words(locale) {
        if *wd == first {
            let consumed = 1usize;
            // accept a trailing unit word ("next friday at 9" — "at" already split;
            // "на неделе" style is not supported on purpose)
            return Some((*iso, consumed));
        }
    }
    None
}

/// Extract a trailing time-of-day anchor from the tail of the word list.
fn tail_time_of_day(words: &[String], locale: &str) -> Option<(u32, u32)> {
    let mut j = words.len();
    // optional "at"/"в" prep right before the time word
    let prep = if j >= 2 {
        let p = time_preps(locale).contains(&words[j - 2].as_str());
        p
    } else {
        false
    };
    if prep {
        j -= 1;
    }
    if j == 0 {
        return None;
    }
    let (h, m) = time_of_day_words(locale)
        .iter()
        .find(|(word, _, _)| *word == words[j - 1].as_str())
        .map(|(_, h, m)| (*h, *m))?;
    Some((h, m))
}

/// Split off a trailing time anchor. Returns `(body, anchor)`; `None` when
/// the tail is malformed (an anchor-like tail existed but did not parse).
fn split_time_anchor<'a>(words: &'a [String], locale: &str) -> Option<(&'a [String], Option<String>)> {
    let n = words.len();
    let to_word = if locale == "de" { "bis" } else { "to" };
    let preps = time_preps(locale);

    // "at 10-11" window or "at 9" — also accepts the compact 12-hour forms
    // "at 9am" / "at 9:30pm" and the spaced "at 9 am" (0.4.3 review). The
    // prep can be the first word of the phrase ("в 10-11", "at 9").
    if n >= 2 {
        if let Some(i) = words.iter().rposition(|w| preps.contains(&w.as_str())) {
            let tail_words = if i + 2 == n && (words[n - 1] == "am" || words[n - 1] == "pm") {
                // spaced 12-hour form: "at 9 am" / "at 9:30 pm"
                Some(format!("{}{}", words[n - 2], words[n - 1]))
            } else if i + 1 == n - 1 {
                Some(words[n - 1].clone())
            } else {
                None
            };
            if let Some(tail) = tail_words {
                if let Some((a_s, b_s)) = tail.split_once('-') {
                    if let (Some((a, am)), Some((b, bm))) =
                        (parse_clock(a_s), parse_clock(b_s))
                    {
                        return Some((
                            &words[..i],
                            Some(format!("{a:02}:{am:02}-{b:02}:{bm:02}")),
                        ));
                    }
                    return None; // malformed window tail ("at 9-99")
                }
                if let Some((a, am)) = parse_clock(&tail) {
                    return Some((&words[..i], Some(format!("{a:02}:{am:02}"))));
                }
                if tail.chars().any(|c| c.is_ascii_digit()) {
                    return None; // malformed tail ("at 25", "at abc")
                }
            }
        }
    }

    // "from H to H" / "с H до H" / "ab H bis H"
    if n >= 4 {
        if let Some(from_i) = words.iter().rposition(|w| preps.contains(&w.as_str())) {
            if from_i + 4 == n
                && (words[n - 2] == to_word || words[n - 2] == "do" || words[n - 2] == "до")
            {
                if let (Some((a, am)), Some((b, bm))) =
                    (parse_clock(&words[from_i + 1]), parse_clock(&words[n - 1]))
                {
                    return Some((
                        &words[..from_i],
                        Some(format!("{a:02}:{am:02}-{b:02}:{bm:02}")),
                    ));
                }
            }
        }
    }
    // "at H-H" window or "at H" — also accepts the compact "at 9am" form
    // and the spaced "at 9 am" 12-hour form. The prep can be the first word
    // of the phrase ("в 10-11", "10-11" bare).
    if n >= 2 {
        if let Some(i) = words.iter().rposition(|w| preps.contains(&w.as_str())) {
            if i + 1 == n - 1 {
                let tail = words[n - 1].as_str();
                if let Some((a_s, b_s)) = tail.split_once('-') {
                    if let (Some((a, am)), Some((b, bm))) =
                        (parse_clock(a_s), parse_clock(b_s))
                    {
                        return Some((
                            &words[..i],
                            Some(format!("{a:02}:{am:02}-{b:02}:{bm:02}")),
                        ));
                    }
                    return None; // malformed window tail ("at 9-99")
                }
                if let Some((a, am)) = parse_clock(tail) {
                    return Some((&words[..i], Some(format!("{a:02}:{am:02}"))));
                }
                if tail.chars().any(|c| c.is_ascii_digit()) {
                    return None; // malformed tail ("at 25", "at abc")
                }
            }
        }
    }
    // spaced 12-hour form: "at 9 am" / "at 9:30 pm" (needs 2 tail words)
    if n >= 4 {
        if words[n - 1] == "am" || words[n - 1] == "pm" {
            let tail = words[n - 2].as_str();
            if let Some(i) = words.iter().rposition(|w| preps.contains(&w.as_str())) {
                if i + 2 == n - 1 {
                    let (h, m) = parse_clock(&format!("{tail}{}", words[n - 1]))?;
                    return Some((&words[..i], Some(format!("{h:02}:{m:02}"))));
                }
            }
        }
    }
    Some((words, None))
}

// ---------------------------------------------------------------------------
// rendering (byte-identical to rrule_from_builder's output shape)
// ---------------------------------------------------------------------------

/// `FREQ=DAILY` (+ INTERVAL when > 1).
fn render_daily(interval: u32) -> String {
    render_interval("DAILY", interval)
}

/// `FREQ=WEEKLY` (+ INTERVAL when > 1) (+ BYDAY list).
fn render_weekly(interval: u32, days: Option<Vec<u32>>) -> String {
    let mut s = render_interval("WEEKLY", interval);
    if let Some(days) = days {
        let mut iso: Vec<u32> = days;
        iso.sort_unstable();
        iso.dedup();
        if !iso.is_empty() {
            s.push_str(";BYDAY=");
            let mut first = true;
            for d in iso {
                if !first {
                    s.push(',');
                }
                first = false;
                s.push_str(byday_iso(d));
            }
        }
    }
    s
}

/// `FREQ=MONTHLY` (+ INTERVAL when > 1) (+ BYMONTHDAY when 1..=31).
fn render_monthly(interval: u32, bymonthday: Option<i64>) -> String {
    let mut s = render_interval("MONTHLY", interval);
    if let Some(d) = bymonthday {
        if d == -1 || (1..=31).contains(&d) {
            s.push_str(";BYMONTHDAY=");
            s.push_str(&d.to_string());
        }
    }
    s
}

/// `FREQ=YEARLY` (+ INTERVAL when > 1).
fn render_yearly(interval: u32) -> String {
    render_interval("YEARLY", interval)
}

/// `FREQ=MONTHLY;INTERVAL=<n>;BYDAY=<pos><DAY>` — the monthly-Nth form.
/// `pos` is printed verbatim (1 → "1MO", -1 → "-1FR"), exactly like
/// [`crate::recurrence::rrule_from_builder`].
fn render_monthly_nth(interval: u32, pos: i64, iso: u32) -> String {
    let mut s = render_interval("MONTHLY", interval);
    s.push_str(";BYDAY=");
    s.push_str(&pos.to_string());
    s.push_str(byday_iso(iso));
    s
}

/// `FREQ=<F>` + `;INTERVAL=<n>` when n > 1 (INTERVAL omitted at 1, exactly
/// like [`crate::recurrence::rrule_from_builder`]).
fn render_interval(freq: &str, interval: u32) -> String {
    let mut s = format!("FREQ={freq}");
    if interval > 1 {
        s.push_str(";INTERVAL=");
        s.push_str(&interval.to_string());
    }
    s
}

/// ISO weekday number → RRULE day token ("MO", "TU", ...).
fn byday_iso(iso: u32) -> &'static str {
    match iso {
        1 => "MO",
        2 => "TU",
        3 => "WE",
        4 => "TH",
        5 => "FR",
        6 => "SA",
        7 => "SU",
        _ => "MO",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        chrono::Utc.with_ymd_and_hms(2026, 12, 22, 12, 0, 0).unwrap()
    }

    fn rule(phrase: &str, locale: &str) -> Option<String> {
        parse_recurrence_phrase(phrase, locale, now()).map(|p| p.rrule)
    }

    fn anchor(phrase: &str, locale: &str) -> Option<String> {
        parse_recurrence_phrase(phrase, locale, now()).and_then(|p| p.at)
    }

    #[test]
    fn daily_en_ru_uk() {
        // en + ru + uk daily forms (the de dictionary is exercised by
        // `de_phrases_parse` below — the name stays `daily_en_ru_uk`).
        assert_eq!(rule("every day", "en").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("each day", "en").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("every day", "en-US").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("каждый день", "ru").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("каждый день", "ru-UA").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("кожен день", "uk").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("щодня", "uk").as_deref(), Some("FREQ=DAILY"));
    }

    #[test]
    fn de_phrases_parse() {
        // de is supported for consistency: daily/weekly/monthly/yearly.
        assert_eq!(rule("jeden Tag", "de").as_deref(), Some("FREQ=DAILY"));
        assert_eq!(rule("jede Woche", "de").as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(rule("jeden Monat", "de").as_deref(), Some("FREQ=MONTHLY"));
        assert_eq!(rule("jedes Jahr", "de").as_deref(), Some("FREQ=YEARLY"));
        // unknown / leftover words reject the phrase even in de
        assert_eq!(rule("jeden xyz Tag", "de"), None);
        assert_eq!(rule("jeden Tag bitte", "de"), None);
    }

    #[test]
    fn review_round1_full_consume_or_none() {
        // BLOCKING review round 1 (item 3): trailing day tokens must never be
        // silently dropped — every known day is collected, any leftover
        // unknown token rejects the whole phrase.
        assert_eq!(
            rule("every monday, wednesday and friday", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,WE,FR")
        );
        assert_eq!(rule("every weekday garbage", "en"), None);
        assert_eq!(
            rule("по вторникам и четвергам", "ru").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=TU,TH")
        );
        assert_eq!(rule("по вторникам и", "ru"), None);
        // cross-locale conjunction: ru "и" must not join English tokens and
        // en "and" must not join Russian tokens
        assert_eq!(rule("every monday и friday", "en"), None);
        assert_eq!(rule("по понедельникам and пятницам", "ru"), None);
        // comma lists across both conjunctions
        assert_eq!(
            rule("every monday, wednesday and friday at 9", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,WE,FR")
        );
        assert_eq!(
            anchor("every monday, wednesday and friday at 9", "en").as_deref(),
            Some("09:00")
        );
    }

    #[test]
    fn review_round1_ru_accusative_and_month_day() {
        // IMPORTANT review item 4: ru accusative subject forms
        assert_eq!(rule("каждую пятницу", "ru").as_deref(), Some("FREQ=WEEKLY;BYDAY=FR"));
        assert_eq!(rule("каждый понедельник", "ru").as_deref(), Some("FREQ=WEEKLY;BYDAY=MO"));
        assert_eq!(rule("каждое воскресенье", "ru").as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
        assert_eq!(rule("каждую пятницу в 9", "ru").as_deref(), Some("FREQ=WEEKLY;BYDAY=FR"));
        assert_eq!(anchor("каждую пятницу в 9", "ru").as_deref(), Some("09:00"));
        // "every month on the 1st" / "every month on day 15" / last day
        assert_eq!(
            rule("every month on the 1st", "en").as_deref(),
            Some("FREQ=MONTHLY;BYMONTHDAY=1")
        );
        assert_eq!(
            rule("every month on day 15", "en").as_deref(),
            Some("FREQ=MONTHLY;BYMONTHDAY=15")
        );
        assert_eq!(
            rule("every month on the last day", "en").as_deref(),
            Some("FREQ=MONTHLY;BYMONTHDAY=-1")
        );
        assert_eq!(
            rule("every month on the 2nd", "en").as_deref(),
            Some("FREQ=MONTHLY;BYMONTHDAY=2")
        );
        // a day-of-month tail on a non-monthly freq rejects
        assert_eq!(rule("every week on the 1st", "en"), None);
        // compact / spaced 12-hour times
        assert_eq!(anchor("every day at 9am", "en").as_deref(), Some("09:00"));
        assert_eq!(anchor("every day at 9am", "en").as_deref(), Some("09:00"));
        assert_eq!(anchor("every day at 9 am", "en").as_deref(), Some("09:00"));
        assert_eq!(anchor("every day at 9:30pm", "en").as_deref(), Some("21:30"));
        assert_eq!(anchor("every day at 12pm", "en").as_deref(), Some("12:00"));
        assert_eq!(anchor("every day at 12am", "en").as_deref(), Some("00:00"));
        assert_eq!(anchor("every day at 9am", "en").as_deref(), Some("09:00"));
        assert_eq!(rule("every day at 13pm", "en"), None); // 12-hour range only
        assert_eq!(
            rule("every day at 9am", "en").as_deref(),
            Some("FREQ=DAILY")
        );
    }

    #[test]
    fn review_round1_expand_expected_dates() {
        use crate::recurrence::expand_occurrences;
        use chrono::TimeZone;

        fn event(rrule: &str) -> crate::models::Event {
            crate::models::Event {
                id: "review-1".into(),
                account_id: "a1".into(),
                calendar_id: "c1".into(),
                external_id: None,
                source_key: None,
                summary: "x".into(),
                description: None,
                location: None,
                start: Utc.with_ymd_and_hms(2026, 12, 21, 9, 0, 0).unwrap(),
                end: Utc.with_ymd_and_hms(2026, 12, 21, 10, 0, 0).unwrap(),
                all_day: false,
                start_timezone: None,
                end_timezone: None,
                rrule: Some(rrule.to_string()),
                exdates: vec![],
                rdates: vec![],
                recurring_event_id: None,
                original_start_time: None,
                reminders: vec![],
                attendees: vec![],
                organizer: None,
                conferences: vec![],
                status: crate::models::EventStatus::Confirmed,
                visibility: crate::models::Visibility::Default,
                color_id: None,
                etag: None,
                deleted_at: None,
            }
        }

        // every monday, wednesday and friday
        let parsed = parse_recurrence_phrase("every monday, wednesday and friday", "en", now()).unwrap();
        let ev = event(&parsed.rrule);
        let from = Utc.with_ymd_and_hms(2026, 12, 21, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2026, 12, 27, 23, 59, 59).unwrap();
        let got: Vec<_> = expand_occurrences(&ev, from, to)
            .into_iter()
            .map(|d| d.format("%Y-%m-%d").to_string())
            .collect();
        assert_eq!(got, vec!["2026-12-21", "2026-12-23", "2026-12-25"]);

        // every month on the 1st
        let parsed = parse_recurrence_phrase("every month on the 1st", "en", now()).unwrap();
        let mut ev = event(&parsed.rrule);
        ev.start = Utc.with_ymd_and_hms(2026, 12, 1, 9, 0, 0).unwrap();
        ev.end = Utc.with_ymd_and_hms(2026, 12, 1, 10, 0, 0).unwrap();
        let from = Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap();
        let to = Utc.with_ymd_and_hms(2027, 3, 31, 23, 59, 59).unwrap();
        let got: Vec<_> = expand_occurrences(&ev, from, to)
            .into_iter()
            .map(|d| d.format("%Y-%m-%d").to_string())
            .collect();
        assert_eq!(got, vec!["2026-12-01", "2027-01-01", "2027-02-01", "2027-03-01"]);
    }

    #[test]
    fn weekly_en_ru_uk() {
        assert_eq!(rule("every week", "en").as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(
            rule("каждую неделю", "ru").as_deref(),
            Some("FREQ=WEEKLY")
        );
        assert_eq!(rule("кожен тиждень", "uk").as_deref(), Some("FREQ=WEEKLY"));
    }

    #[test]
    fn interval_weeks() {
        assert_eq!(
            rule("every 2 weeks", "en").as_deref(),
            Some("FREQ=WEEKLY;INTERVAL=2")
        );
        assert_eq!(
            rule("every 3 weeks", "en").as_deref(),
            Some("FREQ=WEEKLY;INTERVAL=3")
        );
        assert_eq!(
            rule("каждые 2 недели", "ru").as_deref(),
            Some("FREQ=WEEKLY;INTERVAL=2")
        );
        assert_eq!(
            rule("кожні 2 тижні", "uk").as_deref(),
            Some("FREQ=WEEKLY;INTERVAL=2")
        );
        assert_eq!(rule("every 0 weeks", "en"), None);
        assert_eq!(rule("every 100 weeks", "en"), None);
    }

    #[test]
    fn monthly_yearly() {
        assert_eq!(rule("every month", "en").as_deref(), Some("FREQ=MONTHLY"));
        assert_eq!(rule("каждый месяц", "ru").as_deref(), Some("FREQ=MONTHLY"));
        assert_eq!(rule("щомісяця", "uk").as_deref(), Some("FREQ=MONTHLY"));
        assert_eq!(rule("every year", "en").as_deref(), Some("FREQ=YEARLY"));
        assert_eq!(rule("каждый год", "ru").as_deref(), Some("FREQ=YEARLY"));
        assert_eq!(rule("щороку", "uk").as_deref(), Some("FREQ=YEARLY"));
        assert_eq!(
            rule("every 2 years", "en").as_deref(),
            Some("FREQ=YEARLY;INTERVAL=2")
        );
    }

    #[test]
    fn interval_phrases_render_interval_only_when_greater_than_one() {
        // byte-identical to rrule_from_builder: INTERVAL omitted when = 1
        assert_eq!(render_interval("DAILY", 1), "FREQ=DAILY");
        assert_eq!(render_interval("WEEKLY", 2), "FREQ=WEEKLY;INTERVAL=2");
        assert_eq!(render_interval("MONTHLY", 3), "FREQ=MONTHLY;INTERVAL=3");
        assert_eq!(render_interval("YEARLY", 5), "FREQ=YEARLY;INTERVAL=5");
        // and the parsed forms agree
        assert_eq!(
            rule("every 2 weeks", "en").as_deref(),
            Some(render_interval("WEEKLY", 2).as_str())
        );
        assert_eq!(
            rule("каждые 2 недели", "ru").as_deref(),
            Some(render_interval("WEEKLY", 2).as_str())
        );
        assert_eq!(
            rule("кожні 2 тижні", "uk").as_deref(),
            Some(render_interval("WEEKLY", 2).as_str())
        );
    }

    #[test]
    fn workdays() {
        assert_eq!(
            rule("every workday", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(
            rule("weekdays", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(
            rule("по будням", "ru").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(
            rule("будни", "ru").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(
            rule("по будням", "uk").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(
            rule("werktags", "de").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
    }

    #[test]
    fn weekday_phrases() {
        assert_eq!(
            rule("every monday", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO")
        );
        assert_eq!(
            rule("every monday and friday", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,FR")
        );
        assert_eq!(
            rule("every friday and monday", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,FR")
        );
        assert_eq!(
            rule("next friday", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=FR")
        );
        assert_eq!(rule("в пятницу", "ru").as_deref(), Some("FREQ=WEEKLY;BYDAY=FR"));
        assert_eq!(
            rule("у п'ятницю", "uk").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=FR")
        );
        assert_eq!(
            rule("по понедельникам", "ru").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO")
        );
        assert_eq!(
            rule("щопонеділка", "uk").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO")
        );
        assert_eq!(
            rule("каждый вторник", "ru").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=TU")
        );
    }

    #[test]
    fn time_anchors_and_windows() {
        assert_eq!(
            rule("every morning at 9", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        assert_eq!(
            anchor("every morning at 9", "en").as_deref(),
            Some("09:00")
        );
        assert_eq!(
            anchor("every day at 9", "en").as_deref(),
            Some("09:00")
        );
        assert_eq!(
            anchor("every day at 10-11", "en").as_deref(),
            Some("10:00-11:00")
        );
        assert_eq!(anchor("каждый день в 10", "ru").as_deref(), Some("10:00"));
        assert_eq!(anchor("кожен день о 10", "uk").as_deref(), Some("10:00"));
        assert_eq!(anchor("every day from 9 to 10", "en").as_deref(), Some("09:00-10:00"));
        assert_eq!(anchor("каждый день с 9 до 10", "ru").as_deref(), Some("09:00-10:00"));
        assert_eq!(anchor("по будням в 19", "ru").as_deref(), Some("19:00"));
        // bare time-of-day word alone is not a recurrence
        assert_eq!(rule("morning", "en"), None);
        assert_eq!(rule("утро", "ru"), None);
        // "every morning" → workday week + fixed wall clock
        assert_eq!(
            anchor("every morning", "en").as_deref(),
            Some("09:00")
        );
        assert_eq!(
            rule("every morning", "en").as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        // malformed anchor tail → whole phrase unparseable
        assert_eq!(rule("every day at 99", "en"), None);
        assert_eq!(rule("every day at 9-99", "en"), None);
    }

    #[test]
    fn monthly_nth_weekday() {
        assert_eq!(
            rule("every second monday", "en").as_deref(),
            Some("FREQ=MONTHLY;BYDAY=2MO")
        );
        assert_eq!(
            rule("every last friday", "en").as_deref(),
            Some("FREQ=MONTHLY;BYDAY=-1FR")
        );
        assert_eq!(
            rule("каждый второй понедельник", "ru").as_deref(),
            Some("FREQ=MONTHLY;BYDAY=2MO")
        );
        assert_eq!(
            rule("кожен другий понеділок", "uk").as_deref(),
            Some("FREQ=MONTHLY;BYDAY=2MO")
        );
    }

    #[test]
    fn unparseable_returns_none() {
        for (phrase, loc) in [
            ("", "en"),
            ("   ", "ru"),
            ("банан", "ru"),
            ("hello there", "en"),
            ("eat cake every", "en"),
            ("every 2 bananas", "en"),
            ("Monday", "en"), // bare weekday without "next"/"every" is ambiguous → no
            ("щоб там не було", "uk"),
            ("every 2", "en"),
            ("next", "en"),
        ] {
            assert_eq!(rule(phrase, loc), None, "phrase={phrase:?} locale={loc}");
        }
    }

    #[test]
    fn cross_locale_leakage_is_refused() {
        // "ежедневно" is Russian — English locale must not parse it
        assert_eq!(rule("ежедневно", "en"), None);
        // "every day" is English — Russian locale must not parse it
        assert_eq!(rule("every day", "ru"), None);
        assert_eq!(rule("кожен день", "ru"), None);
    }

    #[test]
    fn output_parses_through_rrule_expander() {
        // every produced rule must round-trip through the app's own parser
        // without being flagged as unsupported (no unknown tokens).
        let phrases: &[(&str, &str)] = &[
            ("every day", "en"),
            ("every 2 weeks", "en"),
            ("every monday", "en"),
            ("every monday and friday", "en"),
            ("next friday", "en"),
            ("every workday", "en"),
            ("every second monday", "en"),
            ("каждый день", "ru"),
            ("каждые 2 недели", "ru"),
            ("по понедельникам", "ru"),
            ("в пятницу", "ru"),
            ("кожен день", "uk"),
            ("щопонеділка", "uk"),
            ("у п'ятницю", "uk"),
        ];
        for (phrase, loc) in phrases {
            let parsed = parse_recurrence_phrase(phrase, loc, now());
            assert!(parsed.is_some(), "phrase={phrase:?}");
            let parts = crate::recurrence::parse_rrule(&parsed.unwrap().rrule);
            assert!(
                !parts.has_unsupported(),
                "unsupported tokens for {phrase:?}: {:?}",
                parts.extras
            );
        }
        // and the shapes match the builder's output exactly
        let weekday_rule = crate::recurrence::rrule_from_builder(crate::recurrence::preset_weekdays());
        let daily_rule = crate::recurrence::rrule_from_builder(crate::recurrence::PRESET_DAILY);
        let yearly_rule = crate::recurrence::rrule_from_builder(crate::recurrence::PRESET_YEARLY);
        assert_eq!(
            rule("every workday", "en").as_deref(),
            Some(weekday_rule.as_str())
        );
        assert_eq!(rule("every day", "en").as_deref(), Some(daily_rule.as_str()));
        assert_eq!(rule("every year", "en").as_deref(), Some(yearly_rule.as_str()));
    }

    #[test]
    fn presets_are_valid_and_match_expander_output() {
        assert!(!PRESETS.is_empty());
        for def in PRESETS {
            let parts = crate::recurrence::parse_rrule(def.rule);
            assert!(
                !parts.has_unsupported(),
                "preset {:?} has unsupported tokens: {:?}",
                def.label_key,
                parts.extras
            );
            // gcalendar-core does not depend on gcalendar-i18n — the label-key
            // existence is enforced by the i18n crate's own parity tests.
        }
        // preset shapes must equal the builder output
        assert_eq!(
            PRESETS[0].rule,
            crate::recurrence::rrule_from_builder(crate::recurrence::PRESET_DAILY)
        );
        assert_eq!(
            PRESETS[5].rule,
            crate::recurrence::rrule_from_builder(crate::recurrence::preset_weekdays())
        );
        assert_eq!(
            PRESETS[4].rule,
            crate::recurrence::rrule_from_builder(crate::recurrence::PRESET_YEARLY)
        );
    }

    #[test]
    fn presets_roundtrip_through_canonical_phrase() {
        // 0.4.3 review round 1: every built-in preset's canonical phrase
        // (what the Quick-Add preset picker writes into the phrase field)
        // parses back to that preset's exact RRULE.
        let phrase_for = |def: &RecurrencePresetDef| -> &'static str {
            match def.label_key {
                "rec.preset.daily" => "every day",
                "rec.preset.weekly" => "every week",
                "rec.preset.every_2_weeks" => "every 2 weeks",
                "rec.preset.monthly_day_1" => "every month on the 1st",
                "rec.preset.yearly" => "every year",
                "rec.preset.weekdays" => "weekdays",
                "rec.preset.monthly_nth" => "every first monday",
                other => panic!("unmapped preset label {other}"),
            }
        };
        for def in PRESETS {
            let phrase = phrase_for(def);
            assert_eq!(
                rule(phrase, "en").as_deref(),
                Some(def.rule),
                "phrase={phrase:?} should round-trip to preset rule {:?}",
                def.rule
            );
        }
    }

    #[test]
    fn locale_normalisation() {
        assert_eq!(norm_locale("ru-UA"), "ru");
        assert_eq!(norm_locale("UK"), "uk");
        assert_eq!(norm_locale("xx"), "en");
        assert_eq!(norm_locale(""), "en");
        assert_eq!(norm_locale("de-AT"), "de");
    }
}