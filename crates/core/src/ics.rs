//! iCal (RFC 5545) export and import for events — pure, no I/O.
//!
//! Two export forms:
//! - [`export_ics`] writes the *master form*: one VEVENT per event, with the
//!   master's DTSTART plus `RRULE` / `EXDATE` / `RDATE` lines passed through
//!   verbatim (recurring series are NOT expanded to single events).
//! - [`export_ics_expanded`] materialises single VEVENTs for every occurrence
//!   inside a window via [`super::recurrence::expand_occurrences`] — the
//!   "export the visible range" action.
//!
//! [`parse_ics`] reads the same subset back: CRLF and LF line breaks, folded
//! content lines (unfolding, §3.1), UTC (`Z`) and `TZID=`-qualified datetimes,
//! VEVENT properties with VALARM → reminder mapping, unknown properties
//! tolerated as warnings, and per-event rejection (missing SUMMARY or
//! unparseable DTSTART) that never fails the whole file. Import keeps the
//! wall-clock instants as stored (no conversion to UTC), mirroring how the
//! Google mapping (`gcalendar_google::dto::map_event`) stores events: a
//! `TZID`-qualified value is stored with its UTC instant plus the IANA zone in
//! `start_timezone` / `end_timezone`. VTIMEZONE blocks are skipped; a TZID
//! that is referenced but not defined locally records a warning, because
//! chrono-tz resolution happens at display time.

use chrono::{DateTime, Datelike, NaiveDate, NaiveDateTime, Timelike, TimeZone, Utc};

use crate::models::{Event, Reminder, ReminderMethod, ReminderUnit};

/// The product identifier emitted in `PRODID` (spec: version 0.1.0).
const PRODID: &str = "-//gcalendar//gcalendar 0.1.0//EN";

/// A VEVENT parsed from an .ics file: an app event with a placeholder local
/// id, ready to be merged as a new local row by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsEventDraft {
    /// Placeholder local id (`ics-<n>`); the caller assigns a stable id before
    /// persisting.
    pub event: Event,
}

/// Result of [`parse_ics`]: the parseable events plus per-event / per-file
/// warnings. Parsing never fails the whole file; it fails per event at most.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IcsImport {
    pub events: Vec<IcsEventDraft>,
    pub warnings: Vec<String>,
}

/// Hard failure of the strict parser ([`parse_ics_checked`]): the input is not
/// a usable calendar because a VEVENT's `DTSTART` is present but unparseable.
/// The tolerant [`parse_ics`] keeps the rest of the file instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IcsError {
    pub message: String,
}

impl std::fmt::Display for IcsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for IcsError {}

/// Strict entry point: same parse as [`parse_ics`], but becomes
/// `Err(IcsError)` when a VEVENT carries a `DTSTART` that cannot be parsed
/// (an absent `DTSTART` is still a per-event skip warning, not an error).
///
/// Returns the drafts, the warnings, and whether any VEVENT had an
/// unparseable `DTSTART`; on success the drafts get `account_id` and
/// `calendar_id` stamped.
pub fn parse_ics_in(
    content: &str,
    account_id: &str,
    calendar_id: &str,
) -> Result<IcsImport, IcsError> {
    let (mut imp, bad_dtstart) = parse_ics_inner(content);
    if bad_dtstart {
        return Err(IcsError {
            message: "unparseable or missing DTSTART inside a VEVENT".to_string(),
        });
    }
    for d in &mut imp.events {
        d.event.account_id = account_id.to_string();
        d.event.calendar_id = calendar_id.to_string();
    }
    Ok(imp)
}

/// Remove every draft whose `(account_id, external_id)` pair already exists
/// in `existing` (the stored rows for the target account): UID dedup for
/// re-importing the same file. Drafts without a UID are never deduplicated.
/// Returns the kept drafts in file order (first occurrence of a UID wins,
/// later duplicates in the same file are dropped too).
pub fn dedup_by_uid<'a>(
    drafts: impl IntoIterator<Item = &'a IcsEventDraft>,
    existing: &[Event],
) -> Vec<IcsEventDraft> {
    let mut seen: std::collections::HashSet<String> = existing
        .iter()
        .filter_map(|e| e.external_id.clone())
        .collect();
    let mut out = Vec::new();
    for d in drafts {
        match &d.event.external_id {
            Some(uid) if !uid.is_empty() => {
                if seen.insert(uid.clone()) {
                    out.push(d.clone());
                }
            }
            _ => out.push(d.clone()),
        }
    }
    out
}

// ----------------------------------------------------------------- folding

/// Fold a content line per RFC 5545 §3.1: content lines longer than 75 octets
/// (73 plus a possible CRLF) are split, continuation lines starting with a
/// single space. UTF-8 multibyte sequences are never split across lines.
fn fold_line(label: &str, value: &str) -> String {
    let bytes = format!("{label}:{value}").into_bytes();
    if bytes.len() <= 75 {
        return String::from_utf8(bytes).expect("ascii label + utf-8 value");
    }
    let mut out = String::new();
    let mut first = true;
    let mut i = 0;
    let limit = |first_line: bool| if first_line { 75usize } else { 74usize };
    while i < bytes.len() {
        let chunk_max = limit(first).min(bytes.len() - i);
        let mut end = i + chunk_max;
        // Do not cut inside a UTF-8 sequence: back up to the start of the
        // character that begins after the current boundary.
        while end < bytes.len() && end > i && (bytes[end] & 0xC0) == 0x80 {
            end -= 1;
        }
        if end == i {
            // A single character wider than the whole line: take one byte
            // anyway; content here is app text and a hard cut keeps the
            // folder total (unfolding is byte-exact).
            end = i + 1;
        }
        let chunk = &bytes[i..end];
        if first {
            out.push_str(&String::from_utf8_lossy(chunk));
            first = false;
        } else {
            out.push('\n');
            out.push(' ');
            out.push_str(&String::from_utf8_lossy(chunk));
        }
        i = end;
    }
    out
}

/// Split a content line into (name, parameters, value). The name runs to the
/// first `;` or `:`, whichever comes first; parameters are the `;K=V` list
/// between name and value; the value is everything after the first `:` after
/// the name (so `LOCATION:Room: 5` keeps the second colon in the value).
fn split_prop(line: &str) -> Option<(&str, &str, &str)> {
    let first_colon = line.find(':')?;
    match line.find(';') {
        Some(s) if s < first_colon => {
            let name = &line[..s];
            let (params, value) = line[s + 1..].split_once(':')?;
            Some((name, params, value))
        }
        _ => Some((&line[..first_colon], "", &line[first_colon + 1..])),
    }
}

/// Parse the `K1=V1;K2=V2` parameter list (keys upper-cased, values dequoted).
fn parse_params(params: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for head in params.split(';') {
        let head = head.trim();
        if head.is_empty() {
            continue;
        }
        let (k, v) = head.split_once('=').unwrap_or((head, ""));
        out.push((
            k.trim().to_ascii_uppercase(),
            v.trim().trim_matches('"').to_string(),
        ));
    }
    out
}

// ----------------------------------------------------------------- datetimes

/// A parsed ICS date/datetime: wall-clock instant in UTC plus the IANA zone
/// name when the value was `TZID=`-qualified. `date_only` marks `VALUE=DATE`
/// (all-day) forms.
#[derive(Debug, Clone, Default)]
struct IcsTime {
    naive: NaiveDateTime,
    tz: Option<String>,
    date_only: bool,
}

fn format_ics_time(naive: &NaiveDateTime, date_only: bool) -> String {
    if date_only {
        format_naive_date(&naive.date())
    } else {
        format_naive_dt(naive)
    }
}

fn format_naive_date(d: &NaiveDate) -> String {
    format!("{:04}{:02}{:02}", d.year(), d.month(), d.day())
}

fn format_naive_dt(n: &NaiveDateTime) -> String {
    let d = n.date();
    format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}",
        d.year(),
        d.month(),
        d.day(),
        n.hour(),
        n.minute(),
        n.second()
    )
}

/// Parse an ICS date/datetime value: `YYYYMMDD`, `YYYYMMDDTHHMMSS`, `Z`
/// suffix (UTC instant) or `TZID=` parameters (wall clock in that zone).
/// Returns `None` for unparseable values.
fn parse_ics_time(value: &str, params: &[(String, String)]) -> Option<IcsTime> {
    let value = value.trim();
    let tz = params
        .iter()
        .find(|(k, _)| k == "TZID")
        .map(|(_, v)| v.clone());
    let date_only = params.iter().any(|(k, v)| k == "VALUE" && v_is_date(v));
    if date_only || tz.is_none() && value.len() == 8 && value.bytes().all(|b| b.is_ascii_digit()) {
        if let Ok(d) = NaiveDate::parse_from_str(value.trim_end_matches(['Z', 'z']), "%Y%m%d") {
            return Some(IcsTime {
                naive: d.and_hms_opt(0, 0, 0)?,
                tz,
                date_only: true,
            });
        }
        return None;
    }
    let core = value.trim_end_matches(['Z', 'z']);
    if let Ok(n) = NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M%S") {
        return Some(IcsTime {
            naive: n,
            tz,
            date_only: false,
        });
    }
    if let Ok(n) = NaiveDateTime::parse_from_str(core, "%Y%m%dT%H%M") {
        return Some(IcsTime {
            naive: n,
            tz,
            date_only: false,
        });
    }
    None
}

fn v_is_date(v: &str) -> bool {
    v.eq_ignore_ascii_case("DATE")
}

/// First valid instant whose wall clock in `zone` is at or after `naive`
/// (the "shift forward to the first valid instant" rule for a spring-forward
/// gap). Scans candidate UTC instants around the naive value in minute steps
/// — a gap is at most a few hours, so the bound is generous but finite.
fn gap_normalize(naive: &NaiveDateTime, zone: chrono_tz::Tz) -> Option<DateTime<Utc>> {
    let guess = Utc.from_utc_datetime(naive);
    let mut best: Option<DateTime<Utc>> = None;
    for mins in -240i64..=240 {
        let cand = guess + chrono::Duration::minutes(mins);
        if cand.with_timezone(&zone).naive_local() >= *naive {
            best = Some(best.map_or(cand, |b| b.min(cand)));
        }
    }
    best
}

/// Instant in UTC for an ICS date/datetime: `Z`-suffixed values are UTC
/// instants as-is; `TZID=`-qualified values are converted through chrono-tz
/// (the same conversion `gcalendar_google::dto::parse_gdt` performs, so an
/// import stores what a Google pull would store); floating (no zone) values
/// are read as UTC — the wall clock is additionally kept in `start_timezone`
/// / `end_timezone` via the caller's `tz` field.
///
/// DST wall-clock rule (0.8.0, deterministic and lossless — never drops the
/// event):
/// - **Ambiguous** wall time (fall-back, the clock repeats an hour): resolve
///   to the FIRST occurrence — the pre-transition offset, i.e. the earlier
///   UTC instant (`LocalResult::Ambiguous(earliest, _)` → `earliest`).
/// - **Non-existent** wall time (spring-forward gap, the clock skips an
///   hour): shift forward to the first valid instant — the standard
///   "normalize" rule (RFC 5545 §3.3.5): the earliest UTC instant whose
///   wall clock in the zone is at or after the requested wall time (so a
///   03:30 in a 03:00→04:00 gap becomes 04:00, the post-transition offset).
/// chrono-tz returns `LocalResult::None` for these, which used to be dropped
/// by `.single()` in `build_draft`; every arm here returns `Some`.
fn ics_instant(t: &IcsTime) -> Option<DateTime<Utc>> {
    match &t.tz {
        Some(z) => match z.parse::<chrono_tz::Tz>() {
            Ok(zone) => match t.naive.and_local_timezone(zone) {
                chrono::LocalResult::Single(d) => Some(d.with_timezone(&Utc)),
                chrono::LocalResult::Ambiguous(first, _second) => {
                    Some(first.with_timezone(&Utc))
                }
                // Spring-forward gap: nothing maps to the wall time on
                // the nose, so pick the earliest instant whose local wall
                // clock reaches it (the first valid instant after the gap).
                chrono::LocalResult::None => Some(
                    gap_normalize(&t.naive, zone)
                        .unwrap_or_else(|| Utc.from_utc_datetime(&t.naive)),
                ),
            },
            Err(_) => Some(Utc.from_utc_datetime(&t.naive)),
        },
        None => Some(Utc.from_utc_datetime(&t.naive)),
    }
}

/// Normalise a stored RRULE / EXDATE / RDATE string for export: trim and,
/// for EXDATE, re-format the value part of each `;`-separated date.
fn export_exdate(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    // EXDATE values: `YYYYMMDD` or `YYYYMMDDTHHMMSS[Z]` (optionally several,
    // comma-separated). Normalise each to the ICS compact form; the stored
    // EXDATE strings in this app are already ICS-style (see recurrence.rs),
    // so a failed re-parse keeps the raw value.
    let normalise = |one: &str| -> String {
        let one = one.trim().trim_end_matches(['Z', 'z']);
        if let Ok(n) = NaiveDateTime::parse_from_str(one, "%Y%m%dT%H%M%S") {
            return format_naive_dt(&n);
        }
        if let Ok(d) = NaiveDate::parse_from_str(one, "%Y%m%d") {
            return format_naive_date(&d);
        }
        // tolerate RFC 3339 / ISO forms stored by other producers
        if let Ok(n) = chrono::DateTime::parse_from_rfc3339(one) {
            return format_naive_dt(&n.naive_utc());
        }
        one.trim().to_string()
    };
    Some(s.split(',').map(normalise).collect::<Vec<_>>().join(","))
}

fn export_rrule(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches(|c: char| c == 'R' || c == 'r');
    let s = s
        .strip_prefix("RULE")
        .or_else(|| s.strip_prefix("rule"))
        .unwrap_or(s)
        .trim_start_matches('=')
        .trim();
    if s.is_empty() {
        None
    } else {
        Some(s.to_string())
    }
}

// ----------------------------------------------------------------- export

/// One VEVENT block for the master form (export_ics) or a single occurrence
/// (export_ics_expanded).
fn vevent(
    ev: &Event,
    instance: Option<DateTime<Utc>>,
    with_rrule: bool,
    now: DateTime<Utc>,
    palette: &[(u8, String)],
) -> String {
    let start = instance.unwrap_or(ev.start);
    let end = if let Some(st) = instance {
        let dur = ev.end.signed_duration_since(ev.start);
        st + dur.max(chrono::TimeDelta::zero())
    } else {
        ev.end
    };
    let start_str = format_ics_time(&start.naive_utc(), ev.all_day);
    let end_str = format_ics_time(&end.naive_utc(), ev.all_day);

    let mut out = String::new();
    out.push_str("BEGIN:VEVENT\n");
    // UID: deterministic — the external id when the event has one, otherwise
    // the stable local id.
    out.push_str(&format!(
        "UID:{}\n",
        ev.external_id.as_deref().unwrap_or(&ev.id)
    ));
    // DTSTAMP in UTC (RFC 5545 prefers UTC for DTSTAMP).
    out.push_str(&format!("DTSTAMP:{}Z\n", format_naive_dt(&now.naive_utc())));
    if ev.all_day {
        out.push_str(&format!("DTSTART;VALUE=DATE:{start_str}\n"));
        out.push_str(&format!("DTEND;VALUE=DATE:{end_str}\n"));
    } else {
        let tz_attr = |tz: Option<&str>| match tz {
            Some(z) if !z.trim().is_empty() => format!(";TZID={z}"),
            _ => String::new(),
        };
        out.push_str(&format!("DTSTART{}:{start_str}\n", tz_attr(ev.start_timezone.as_deref())));
        out.push_str(&format!("DTEND{}:{end_str}\n", tz_attr(ev.end_timezone.as_deref())));
    }
    out.push_str(&fold_line("SUMMARY", &escape_text(&ev.summary)));
    out.push('\n');
    if let Some(d) = ev.description.as_deref().filter(|d| !d.trim().is_empty()) {
        out.push_str(&fold_line("DESCRIPTION", &escape_text(d)));
        out.push('\n');
    }
    if let Some(l) = ev.location.as_deref().filter(|l| !l.trim().is_empty()) {
        out.push_str(&fold_line("LOCATION", &escape_text(l)));
        out.push('\n');
    }
    // 0.11.0: effective-palette colour (preset slot or user-defined hex) as
    // the RFC 7986 `COLOR` property, so the exported file carries the colour
    // the grid shows. Unknown ids (no palette entry) are omitted.
    if let Some(cid) = ev.color_id
        && let Some((_, hex)) = palette.iter().find(|(id, _)| *id == cid)
    {
        out.push_str(&fold_line("COLOR", hex));
        out.push('\n');
    }
    if with_rrule {
        if let Some(rr) = ev.rrule.as_deref().and_then(export_rrule) {
            out.push_str(&format!("RRULE:{rr}\n"));
        }
        for ex in ev.exdates.iter().filter_map(|e| export_exdate(e)) {
            out.push_str(&format!("EXDATE:{ex}\n"));
        }
        for rd in ev.rdates.iter() {
            let rd = rd.trim();
            if !rd.is_empty() {
                out.push_str(&format!("RDATE:{rd}\n"));
            }
        }
    }
    out.push_str("SEQUENCE:0\n");
    for r in ev.reminders.iter() {
        let trigger = format!("-PT{}{}", r.amount.max(0), unit_suffix(r.unit));
        if r.method == ReminderMethod::Popup {
            out.push_str(&format!("BEGIN:VALARM\n"));
            out.push_str("ACTION:DISPLAY\n");
            out.push_str("DESCRIPTION:Reminder\n");
            out.push_str(&format!("TRIGGER:{trigger}\n"));
            out.push_str("END:VALARM\n");
        } else {
            // Email reminders need a recipient; the event's organizer email is
            // the only one the model carries. Without it the VALARM would be
            // unsenderable, so email reminders are skipped (documented).
            if let Some(organizer) = ev.organizer.as_deref().filter(|o| o.contains('@')) {
                out.push_str(&format!(
                    "BEGIN:VALARM\nACTION:EMAIL;ATTENDEE;CN=Reminder:{organizer}\nTRIGGER:{trigger}\nEND:VALARM\n"
                ));
            }
        }
    }
    out.push_str("END:VEVENT\n");
    out
}

fn unit_suffix(u: ReminderUnit) -> &'static str {
    match u {
        ReminderUnit::Minute => "M",
        ReminderUnit::Hour => "H",
        ReminderUnit::Day => "D",
        ReminderUnit::Week => "W",
    }
}

/// Escape a text value per RFC 5545 §3.3.11: backslash, semicolon, comma and
/// newline.
fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            _ => out.push(c),
        }    }
    out
}

/// Unescape a text value per RFC 5545 §3.3.11.
fn unescape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek() {
                Some('\\') => {
                    chars.next();
                    out.push('\\');
                }
                Some(';') => {
                    chars.next();
                    out.push(';');
                }
                Some(',') => {
                    chars.next();
                    out.push(',');
                }
                Some('n') | Some('N') => {
                    chars.next();
                    out.push('\n');
                }
                other => {
                    out.push('\\');
                    if let Some(o) = other {
                        out.push(*o);
                    }
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Export events in master form: one VEVENT per event, with the master's
/// DTSTART and verbatim RRULE / EXDATE / RDATE passthrough (recurring series
/// are NOT expanded). `time_zone` is accepted for API symmetry with the
/// expanded form; the per-event `start_timezone` / `end_timezone` carry the
/// zones as `TZID=` parameters.
pub fn export_ics(events: &[Event], _time_zone: Option<&str>) -> String {
    let now = Utc::now();
    let mut out = String::with_capacity(events.len() * 300);
    out.push_str("BEGIN:VCALENDAR\n");
    out.push_str("VERSION:2.0\n");
    out.push_str(&format!("PRODID:{PRODID}\n"));
    out.push_str("CALSCALE:GREGORIAN\n");
    for ev in events {
        out.push_str(&vevent(ev, None, true, now, &[]));
    }
    out.push_str("END:VCALENDAR\n");
    out
}

/// 0.11.0: like [`export_ics`], with colour lines resolved through the
/// effective event palette ([`crate::palette::effective_palette`]: preset
/// slots 1..=11 + user-defined custom colours 12+).
pub fn export_ics_with_palette(
    events: &[Event],
    _time_zone: Option<&str>,
    palette: &[(u8, String)],
) -> String {
    let now = Utc::now();
    let mut out = String::with_capacity(events.len() * 300);
    out.push_str("BEGIN:VCALENDAR\n");
    out.push_str("VERSION:2.0\n");
    out.push_str(&format!("PRODID:{PRODID}\n"));
    out.push_str("CALSCALE:GREGORIAN\n");
    for ev in events {
        out.push_str(&vevent(ev, None, true, now, palette));
    }
    out.push_str("END:VCALENDAR\n");
    out
}

/// Export the occurrences inside `[from, to]` as single VEVENTs (no RRULE):
/// "export this visible range".
pub fn export_ics_expanded(events: &[Event], from: DateTime<Utc>, to: DateTime<Utc>) -> String {
    export_ics_expanded_with_palette(events, from, to, &[])
}

/// 0.11.0: [`export_ics_expanded`] with colour lines resolved through the
/// effective event palette.
pub fn export_ics_expanded_with_palette(
    events: &[Event],
    from: DateTime<Utc>,
    to: DateTime<Utc>,
    palette: &[(u8, String)],
) -> String {
    let now = Utc::now();
    let mut out = String::with_capacity(events.len() * 300);
    out.push_str("BEGIN:VCALENDAR\n");
    out.push_str("VERSION:2.0\n");
    out.push_str(&format!("PRODID:{PRODID}\n"));
    out.push_str("CALSCALE:GREGORIAN\n");
    for ev in events {
        let starts = crate::recurrence::expand_occurrences(ev, from, to);
        for st in starts {
            out.push_str(&vevent(ev, Some(st), false, now, palette));
        }
    }
    out.push_str("END:VCALENDAR\n");
    out
}

// ----------------------------------------------------------------- import

/// Accumulator for one VEVENT while the document is being scanned.
#[derive(Default)]
struct EvAcc {
    summary: Option<String>,
    description: Option<String>,
    location: Option<String>,
    uid: Option<String>,
    dtstart: Option<IcsTime>,
    dtend: Option<IcsTime>,
    dtstart_bad: bool,
    status: Option<crate::models::EventStatus>,
    rrule: Option<String>,
    exdates: Vec<String>,
    rdates: Vec<String>,
    reminders: Vec<Reminder>,
    all_day: bool,
}

/// Parse an .ics document into import drafts (see module docs).
pub fn parse_ics(content: &str) -> IcsImport {
    parse_ics_inner(content).0
}

/// Shared scanner: returns the import plus whether any VEVENT had a present
/// but unparseable `DTSTART` (the strict entry point turns that into an error).
fn parse_ics_inner(content: &str) -> (IcsImport, bool) {
    // Normalise CRLF/CR to LF first.
    let content = content.replace("\r\n", "\n").replace('\r', "\n");
    // Unfold per §3.1: a line break followed by a space or tab continues the
    // previous content line.
    let mut lines: Vec<String> = Vec::new();
    for raw in content.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t')) && !lines.is_empty() {
            lines.last_mut().unwrap().push_str(raw.trim_start());
        } else {
            lines.push(raw.trim_end().to_string());
        }
    }

    let mut result = IcsImport::default();
    let mut bad_dtstart_any = false;
    let mut in_vevent = false;
    let mut in_valarm = false;
    let mut in_vtimezone = false;
    let mut defined_zones: Vec<String> = Vec::new();
    let mut referenced_zones: Vec<String> = Vec::new();

    let mut acc = EvAcc::default();
    let mut alarm_trigger: Option<String> = None;
    let mut alarm_action: Option<String> = None;

    let finish_alarm = |acc: &mut EvAcc, action: &Option<String>, trigger: &Option<String>| {
        if let (Some(action), Some(trigger)) = (action, trigger) {
            if let Some(r) = parse_alarm(action, trigger) {
                if acc.reminders.len() < 5 {
                    acc.reminders.push(r);
                }
            }
        }
    };

    let mut index = 0usize;
    for line in &lines {
        let line = line.trim_end();
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper == "BEGIN:VEVENT" {
            in_vevent = true;
            acc = EvAcc::default();
            continue;
        }
        if upper == "END:VEVENT" {
            in_vevent = false;
            bad_dtstart_any |= acc.dtstart_bad;
            match (&acc.summary, &acc.dtstart) {
                (Some(_), Some(_)) => {
                    if let Some(ev) = build_draft(&mut acc, &mut index) {
                        result.events.push(IcsEventDraft { event: ev });
                    }
                }
                (None, Some(_)) => {
                    result
                        .warnings
                        .push("skipped event without SUMMARY".to_string());
                }
                (Some(_), None) => {
                    result
                        .warnings
                        .push(format!(
                            "skipped event {sum:?} with unparseable or missing DTSTART",
                            sum = acc.summary
                        ));
                }
                (None, None) => {
                    result
                        .warnings
                        .push("skipped empty VEVENT".to_string());
                }
            }
            acc = EvAcc::default();
            continue;
        }
        if upper == "BEGIN:VALARM" {
            in_valarm = true;
            alarm_trigger = None;
            alarm_action = None;
            continue;
        }
        if upper == "END:VALARM" {
            in_valarm = false;
            if in_vevent {
                finish_alarm(&mut acc, &alarm_action, &alarm_trigger);
            }
            continue;
        }
        if upper == "BEGIN:VTIMEZONE" {
            in_vtimezone = true;
            continue;
        }
        if upper == "END:VTIMEZONE" {
            in_vtimezone = false;
            continue;
        }
        if in_vtimezone {
            if let Some((name, _rest)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("TZID") {
                    defined_zones.push(_rest.trim().trim_matches('"').to_string());
                }
            }
            continue; // skip VTIMEZONE body
        }
        if !in_vevent {
            continue; // VCALENDAR-level properties: not needed for import
        }
        let Some((name, params_str, value)) = split_prop(line) else {
            result.warnings.push(format!(
                "skipped malformed line: {}",
                line.chars().take(40).collect::<String>()
            ));
            continue;
        };
        let params = parse_params(params_str);
        let upper_name = name.to_ascii_uppercase();
        match upper_name.as_str() {
            "SUMMARY" => {
                let v = unescape_text(value).trim().to_string();
                if !v.is_empty() {
                    acc.summary = Some(v);
                }
            }
            // The event's own description only; a VALARM's DESCRIPTION is
            // the alarm display text, not the event's.
            "DESCRIPTION" => {
                if !in_valarm {
                    acc.description = Some(unescape_text(value));
                }
            }
            "LOCATION" => {
                let v = unescape_text(value).trim().to_string();
                if !v.is_empty() {
                    acc.location = Some(v);
                }
            }
            "UID" => acc.uid = Some(value.trim().to_string()),
            "DTSTART" | "DTEND" => {
                let Some(t) = parse_ics_time(value, &params) else {
                    result.warnings.push(format!(
                        "{upper_name}: unparseable value {value:?}"
                    ));
                    if upper_name == "DTSTART" {
                        acc.dtstart_bad = true;
                    }
                    continue;
                };
                if let Some(z) = &t.tz {
                    referenced_zones.push(z.clone());
                }
                if upper_name == "DTSTART" {
                    acc.all_day = t.date_only;
                    acc.dtstart = Some(t);
                } else {
                    acc.dtend = Some(t);
                }
            }
            "STATUS" => {
                let v = value.trim().to_ascii_uppercase();
                acc.status = match v.as_str() {
                    "TENTATIVE" => Some(crate::models::EventStatus::Tentative),
                    "CANCELLED" | "CANCELED" => Some(crate::models::EventStatus::Cancelled),
                    "CONFIRMED" => Some(crate::models::EventStatus::Confirmed),
                    _ => {
                        result.warnings.push(format!("STATUS: unknown value {value:?}"));
                        None
                    }
                };
            }
            "RRULE" => {
                let v = value.trim();
                if !v.is_empty() {
                    acc.rrule = Some(v.to_string());
                }
            }
            "EXDATE" => {
                for d in value.split(',') {
                    let d = d.trim();
                    if !d.is_empty() {
                        acc.exdates.push(d.to_string());
                    }
                }
            }
            "RDATE" => {
                for d in value.split(',') {
                    let d = d.trim();
                    if !d.is_empty() {
                        acc.rdates.push(d.to_string());
                    }
                }
            }
            "TRIGGER" => {
                if in_valarm {
                    alarm_trigger = Some(value.trim().to_string());
                }
            }
            "ACTION" => {
                if in_valarm {
                    alarm_action = Some(value.trim().to_ascii_uppercase());
                }
            }
            _ => {
                // Unknown property: tolerated, never a parse failure.
                result.warnings.push(format!(
                    "unknown property {upper_name} ignored"
                ));
            }
        }
    }

    // A TZID referenced but not defined in this file: the app resolves zones
    // at display time through chrono-tz, so this is a warning, not an error.
    for z in referenced_zones {
        if !defined_zones.iter().any(|d| d == &z) {
            result
                .warnings
                .push(format!("time zone {z} referenced but not defined in file"));
        }
    }

    (result, bad_dtstart_any)
}

/// Parse a VALARM into a Reminder: `ACTION` decides the method, the
/// `TRIGGER` duration maps onto amount + unit (PT10M → 10 Minute, PT1H →
/// 1 Hour, P1D → 1 Day, P1W → 1 Week). Mixed durations (PT1H30M) are
/// expressed in the largest unit that divides the total evenly (90 Minute).
fn parse_alarm(action: &str, trigger: &str) -> Option<Reminder> {
    let method = if action.eq_ignore_ascii_case("DISPLAY") {
        ReminderMethod::Popup
    } else if action.eq_ignore_ascii_case("EMAIL") {
        ReminderMethod::Email
    } else {
        return None;
    };
    // ICS TRIGGER sign: '-' = before the event (the norm), '+' = after. The
    // model's `amount` is a positive "before" magnitude (`Reminder::minutes_before`),
    // so '-' keeps the absolute value and an explicit '+' (after-event alarm)
    // is skipped as not representable.
    let mut s = trigger.trim();
    if s.starts_with('+') {
        return None;
    }
    if s.starts_with('-') {
        s = &s[1..];
    }
    if !s.starts_with(['P', 'p']) {
        return None;
    }
    s = &s[1..];
    if s.starts_with(['T', 't']) {
        s = &s[1..];
    }
    // ICS durations are digits-then-designator: PT10M is ten minutes, P1D
    // one day. Accumulate the total in minutes, then pick the largest unit
    // that divides it evenly (PT1H30M → 90 Minute, not a lossy 1 Hour).
    let mut minutes: i64 = 0;
    let mut rest = s;
    while !rest.is_empty() {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            // a stray designator without digits: skip it and keep scanning
            rest = &rest[1..];
            continue;
        }
        let n: i64 = match digits.parse() {
            Ok(n) => n,
            Err(_) => return None,
        };
        rest = &rest[digits.len()..];
        let Some(c) = rest.chars().next() else {
            return None; // digits with no designator: malformed duration
        };
        rest = &rest[1..];
        let per = match c.to_ascii_uppercase() {
            'W' => 10_080,
            'D' => 1_440,
            'H' => 60,
            'M' => 1,
            'S' => 0, // sub-minute resolution folds away
            _ => return None,
        };
        minutes += n * per;
    }
    if minutes == 0 {
        return None;
    }
    let (amount, unit) = if minutes % 10_080 == 0 {
        (minutes / 10_080, ReminderUnit::Week)
    } else if minutes % 1_440 == 0 {
        (minutes / 1_440, ReminderUnit::Day)
    } else if minutes % 60 == 0 {
        (minutes / 60, ReminderUnit::Hour)
    } else {
        (minutes, ReminderUnit::Minute)
    };
    Some(Reminder { method, amount, unit })
}

/// Assemble one parsed VEVENT into an app Event (or warn + skip it).
fn build_draft(acc: &mut EvAcc, index: &mut usize) -> Option<Event> {
    let summary = acc.summary.clone()?;
    let dtstart = acc.dtstart.clone()?;
    let start = ics_instant(&dtstart)?;

    // All-day semantics match the Google mapping (dto::map_event): a date-only
    // event spans [day 00:00, next day 00:00).
    let (end, all_day) = match acc.dtend.as_ref() {
        Some(e) => {
            let inst = ics_instant(e).unwrap_or(start);
            (inst, acc.all_day && e.date_only)
        }
        None => {
            let dur = if acc.all_day {
                chrono::Duration::days(1)
            } else {
                chrono::Duration::minutes(30)
            };
            (start + dur, acc.all_day)
        }
    };

    *index += 1;
    Some(Event {
        id: format!("ics-{index}"),
        account_id: String::new(),
        calendar_id: String::new(),
        external_id: acc.uid.clone(),
        source_key: None,
        summary,
        description: acc.description.clone(),
        location: acc.location.clone(),
        start,
        end,
        all_day,
        start_timezone: dtstart.tz.clone(),
        end_timezone: acc.dtend.as_ref().and_then(|e| e.tz.clone()),
        rrule: acc.rrule.clone(),
        exdates: std::mem::take(&mut acc.exdates),
        rdates: std::mem::take(&mut acc.rdates),
        recurring_event_id: None,
        original_start_time: None,
        reminders: std::mem::take(&mut acc.reminders),
        attendees: vec![],
        organizer: None,
        conferences: vec![],
        status: acc
            .status
            .unwrap_or(crate::models::EventStatus::Confirmed),
        visibility: crate::models::Visibility::Default,
        color_id: None,
        etag: None,
        deleted_at: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{EventStatus, Visibility};
    use chrono::TimeZone;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    fn base_event() -> Event {
        Event {
            id: "e1".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: Some("google-ev-1".into()),
            source_key: None,
            summary: "Standup".into(),
            description: None,
            location: Some("Kyiv, Khreshchatyk 1".into()),
            start: dt(2026, 12, 15, 9, 0),
            end: dt(2026, 12, 15, 9, 15),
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
            visibility: Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    // ---------- fold / text ----------

    #[test]
    fn fold_200_char_description_at_73_octets() {
        let desc: String = std::iter::repeat('x').take(200).collect();
        let out = fold_line("DESCRIPTION", &desc);
        let lines: Vec<&str> = out.split('\n').collect();
        assert!(lines.len() >= 3, "expected folding, got {lines:?}");
        assert!(lines[0].starts_with("DESCRIPTION:"));
        for (i, l) in lines.iter().enumerate() {
            assert!(
                l.len() <= 75,
                "line {i} is {} octets: {l:?}",
                l.len()
            );
            if i > 0 {
                assert!(l.starts_with(' '));
            }
        }
        // unfold round-trips exactly
        let unfolded: String = out
            .split('\n')
            .map(|l| l.trim_start().to_string())
            .collect();
        assert_eq!(unfolded, format!("DESCRIPTION:{desc}"));
    }

    #[test]
    fn fold_short_line_is_single_line() {
        assert_eq!(fold_line("SUMMARY", "Short"), "SUMMARY:Short");
    }

    #[test]
    fn fold_never_splits_utf8() {
        // 30 × 'ю' = 60 octets of value; plus the label it crosses 75 and
        // must wrap on character boundaries.
        let s: String = std::iter::repeat('ю').take(30).collect();
        let out = fold_line("DESCRIPTION", &s);
        for l in out.split('\n') {
            let bytes = l.trim_start().as_bytes();
            // a valid UTF-8 line: decode must succeed
            assert!(std::str::from_utf8(bytes).is_ok());
        }
        let unfolded: String = out.split('\n').map(|l| l.trim_start().to_string()).collect();
        assert_eq!(unfolded, format!("DESCRIPTION:{s}"));
    }

    #[test]
    fn text_escaping_round_trips() {
        let raw = "a;b, c\\d\ne";
        let esc = escape_text(raw);
        assert!(!esc.contains('\n'));
        assert_eq!(unescape_text(&esc), raw);
    }

    // ---------- export ----------

    #[test]
    fn export_master_form_rrule_exdate_rdate_passthrough() {
        let mut e = base_event();
        e.rrule = Some("FREQ=WEEKLY;BYDAY=SU".into());
        e.exdates = vec!["20261220T090000".into()];
        e.rdates = vec!["20261222T090000".into()];
        let ics = export_ics(&[e], None);
        assert!(ics.starts_with("BEGIN:VCALENDAR\n"));
        assert!(ics.ends_with("END:VCALENDAR\n"));
        assert!(ics.contains("VERSION:2.0"));
        assert!(ics.contains("PRODID:-//gcalendar//gcalendar 0.1.0//EN"));
        assert!(ics.contains("CALSCALE:GREGORIAN"));
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 1);
        assert_eq!(ics.matches("BEGIN:VALARM").count(), 0);
        assert!(ics.contains("UID:google-ev-1"), "UID must be the external id");
        assert!(ics.contains("DTSTART:20261215T090000"));
        assert!(ics.contains("DTEND:20261215T091500"));
        assert!(ics.contains("RRULE:FREQ=WEEKLY;BYDAY=SU"));
        assert!(ics.contains("EXDATE:20261220T090000"));
        assert!(ics.contains("RDATE:20261222T090000"));
        assert!(ics.contains("SEQUENCE:0"));
        assert!(ics.contains("DTSTAMP:"));
    }

    #[test]
    fn export_all_day_uses_value_date() {
        let mut e = base_event();
        e.all_day = true;
        e.start = dt(2026, 12, 15, 0, 0);
        e.end = dt(2026, 12, 16, 0, 0);
        e.location = None;
        let ics = export_ics(&[e], None);
        assert!(ics.contains("DTSTART;VALUE=DATE:20261215"));
        assert!(ics.contains("DTEND;VALUE=DATE:20261216"));
        assert!(!ics.contains("TZID"));
    }

    #[test]
    fn export_tzid_qualified_dtimes_for_zoned_event() {
        let mut e = base_event();
        e.start_timezone = Some("Europe/Kyiv".into());
        e.end_timezone = Some("Europe/Kyiv".into());
        let ics = export_ics(&[e], None);
        assert!(ics.contains("DTSTART;TZID=Europe/Kyiv:20261215T090000"));
        assert!(ics.contains("DTEND;TZID=Europe/Kyiv:20261215T091500"));
    }

    #[test]
    fn export_uid_falls_back_to_local_id() {
        let mut e = base_event();
        e.external_id = None;
        let ics = export_ics(&[e], None);
        assert!(ics.contains("UID:e1"));
    }

    #[test]
    fn export_valarm_display_and_email_mapping() {
        let mut e = base_event();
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
            Reminder {
                method: ReminderMethod::Popup,
                amount: 2,
                unit: ReminderUnit::Hour,
            },
        ];
        // no organizer: the email reminder must be skipped (comment in code)
        let ics = export_ics(std::slice::from_ref(&e), None);
        assert_eq!(ics.matches("BEGIN:VALARM").count(), 2);
        assert!(ics.contains("ACTION:DISPLAY"));
        assert!(ics.contains("TRIGGER:-PT10M"));
        assert!(ics.contains("TRIGGER:-PT2H"));
        assert!(!ics.contains("ACTION:EMAIL"));
        // with an organizer email the email VALARM appears
        let mut e2 = e.clone();
        e2.organizer = Some("boss@example.com".into());
        let ics2 = export_ics(&[e2], None);
        assert!(ics2.contains("ACTION:EMAIL"));
        assert!(ics2.contains("TRIGGER:-PT1D"));
    }

    #[test]
    fn export_expanded_materializes_single_vevents() {
        let mut e = base_event();
        e.rrule = Some("FREQ=DAILY;COUNT=3".into());
        e.start = dt(2026, 12, 15, 9, 0);
        e.end = dt(2026, 12, 15, 9, 30);
        let ics = export_ics_expanded(
            &[e],
            dt(2026, 12, 15, 0, 0),
            dt(2026, 12, 17, 23, 59),
        );
        assert_eq!(ics.matches("BEGIN:VEVENT").count(), 3);
        assert!(!ics.contains("RRULE"), "expanded form must not carry RRULE");
        for d in ["20261215", "20261216", "20261217"] {
            assert!(ics.contains(&format!("DTSTART:{d}T090000")), "missing {d}");
        }
        // one UID per occurrence is fine for import (they are separate rows)
        assert_eq!(ics.matches("UID:").count(), 3);
    }

    // ---------- import ----------

    const MASTER_ICS: &str = "\
BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//gcalendar//gcalendar 0.1.0//EN
CALSCALE:GREGORIAN
BEGIN:VEVENT
UID:m-1
DTSTAMP:20261201T000000Z
DTSTART;TZID=Europe/Kyiv:20261215T090000
DTEND;TZID=Europe/Kyiv:20261215T091500
SUMMARY:Weekly standup
DESCRIPTION:Agenda\\, priorities
LOCATION:Building 3
RRULE:FREQ=WEEKLY;BYDAY=SU
EXDATE:20261221T090000
RDATE:20261228T090000
SEQUENCE:0
BEGIN:VALARM
ACTION:DISPLAY
DESCRIPTION:Reminder
TRIGGER:-PT10M
END:VALARM
END:VEVENT
END:VCALENDAR
";

    #[test]
    fn import_master_form_round_trips_recurrence_and_zones() {
        let imp = parse_ics(MASTER_ICS);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        let e = &imp.events[0].event;
        assert_eq!(e.summary, "Weekly standup");
        assert_eq!(e.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
        assert_eq!(e.exdates, vec!["20261221T090000"]);
        assert_eq!(e.rdates, vec!["20261228T090000"]);
        // TZID preservation: the IANA name is stored, not converted away
        assert_eq!(e.start_timezone.as_deref(), Some("Europe/Kyiv"));
        assert_eq!(e.end_timezone.as_deref(), Some("Europe/Kyiv"));
        // ...and the UTC instant matches a Google-pull storage of the same
        // wall clock (Kyiv is UTC+2 in December)
        assert_eq!(e.start, dt(2026, 12, 15, 7, 0));
        assert_eq!(e.end, dt(2026, 12, 15, 7, 15));
        assert!(!e.all_day);
        assert_eq!(e.external_id.as_deref(), Some("m-1"));
        assert_eq!(e.location.as_deref(), Some("Building 3"));
        assert_eq!(
            e.description.as_deref(),
            Some("Agenda, priorities"), // unescaped
        );
        assert_eq!(e.reminders.len(), 1);
        assert_eq!(e.reminders[0].method, ReminderMethod::Popup);
        assert_eq!(e.reminders[0].amount, 10);
        assert_eq!(e.reminders[0].unit, ReminderUnit::Minute);
    }

    #[test]
    fn import_unfolds_folded_lines_and_handles_crlf() {
        let long = "A very long summary that is certainly longer than seventy-five octets in total";
        // fold it the way export does, then re-import the CRLF document
        let fl = fold_line("SUMMARY", long);
        let file = format!(
            "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nDTSTART:20261215T090000\r\nDTEND:20261215T100000\r\n{fl}\r\nEND:VEVENT\r\nEND:VCALENDAR"
        );
        let imp = parse_ics(&file);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        assert_eq!(imp.events[0].event.summary, long);
    }

    #[test]
    fn import_unknown_property_is_a_warning_not_a_failure() {
        let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000
DTEND:20261215T100000
SUMMARY:Fine
X-CUSTOM-THING:whatever
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        assert!(
            imp.warnings.iter().any(|w| w.contains("X-CUSTOM-THING")),
            "warnings: {:?}",
            imp.warnings
        );
    }

    #[test]
    fn import_missing_summary_skips_event_and_warns() {
        let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000
DTEND:20261215T100000
LOCATION:Nowhere
END:VEVENT
BEGIN:VEVENT
DTSTART:20261215T110000
DTEND:20261215T120000
SUMMARY:Kept
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        assert_eq!(imp.events[0].event.summary, "Kept");
        assert!(imp.warnings.iter().any(|w| w.to_lowercase().contains("summary")), "warnings: {:?}", imp.warnings);
    }

    #[test]
    fn import_bad_dtstart_skips_event_and_keeps_file() {
        let ics = "\
BEGIN:VEVENT
DTSTART:not-a-date
SUMMARY:Broken
END:VEVENT
BEGIN:VEVENT
DTSTART:20261215T090000
SUMMARY:Good
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        assert_eq!(imp.events[0].event.summary, "Good");
    }

    #[test]
    fn import_all_day_date_only_and_defaults() {
        let ics = "\
BEGIN:VEVENT
DTSTART;VALUE=DATE:20261225
SUMMARY:Holiday
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        let e = &imp.events[0].event;
        assert!(e.all_day);
        assert_eq!(e.start, dt(2026, 12, 25, 0, 0));
        // missing DTEND on an all-day event: the next midnight, as the
        // Google mapping does
        assert_eq!(e.end, dt(2026, 12, 26, 0, 0));
    }

    #[test]
    fn import_z_suffix_is_utc_instant() {
        let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T093000Z
SUMMARY:UTC event
END:VEVENT
";
        let imp = parse_ics(ics);
        let e = &imp.events[0].event;
        assert_eq!(e.start, dt(2026, 12, 15, 9, 0));
        assert_eq!(e.start_timezone, None);
        assert_eq!(e.end, dt(2026, 12, 15, 9, 30));
    }

    #[test]
    fn import_tzid_ambiguous_wall_time_resolves_to_first_occurrence() {
        // Europe/Kyiv falls back on 2026-10-25: 04:00 EEST (UTC+3) → 03:00
        // EET (UTC+2), so 03:30 occurs twice. The FIRST occurrence is the
        // pre-transition EEST instant = 2026-10-25T00:30Z.
        // (chrono-tz stops the repeated hour at 03:00, not 02:00.)
        let ics = "\
BEGIN:VEVENT
DTSTART;TZID=Europe/Kyiv:20261025T033000
DTEND;TZID=Europe/Kyiv:20261025T043000
SUMMARY:Ambiguous
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        let e = &imp.events[0].event;
        assert_eq!(e.start, dt(2026, 10, 25, 0, 30));
        // 04:30 is unambiguous post-transition EET = 02:30Z
        assert_eq!(e.end, dt(2026, 10, 25, 2, 30));
    }

    #[test]
    fn import_tzid_spring_forward_gap_shifts_forward() {
        // Europe/Kyiv springs forward on 2026-03-29: 03:00 EET (UTC+2) →
        // 04:00 EEST (UTC+3), so 03:30 does not exist. Normalize: shift
        // forward to the first valid instant, 04:00 EEST = 01:00Z.
        let ics = "\
BEGIN:VEVENT
DTSTART;TZID=Europe/Kyiv:20260329T033000
SUMMARY:Gap
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        let e = &imp.events[0].event;
        assert_eq!(e.start, dt(2026, 3, 29, 1, 0));
        // missing DTEND keeps the 30-minute default duration
        assert_eq!(e.end, dt(2026, 3, 29, 1, 30));
    }

    #[test]
    fn import_tzid_unambiguous_regression() {
        // America/New_York is UTC-5 in December: 09:00 wall = 14:00Z.
        let ics = "\
BEGIN:VEVENT
DTSTART;TZID=America/New_York:20261215T090000
DTEND;TZID=America/New_York:20261215T100000
SUMMARY:Plain
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        let e = &imp.events[0].event;
        assert_eq!(e.start, dt(2026, 12, 15, 14, 0));
        assert_eq!(e.end, dt(2026, 12, 15, 15, 0));
        assert_eq!(e.start_timezone.as_deref(), Some("America/New_York"));
    }

    #[test]
    fn import_valarm_email_and_unit_variants() {
        let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
DTEND:20261215T100000Z
SUMMARY:Alarms
BEGIN:VALARM
ACTION:EMAIL
TRIGGER:-PT1H
END:VALARM
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER:-P1D
END:VALARM
BEGIN:VALARM
ACTION:DISPLAY
TRIGGER:-PT2H
END:VALARM
END:VEVENT
";
        let imp = parse_ics(ics);
        let e = &imp.events[0].event;
        assert_eq!(e.reminders.len(), 3);
        assert_eq!(e.reminders[0].method, ReminderMethod::Email);
        assert_eq!(e.reminders[0].unit, ReminderUnit::Hour);
        assert_eq!(e.reminders[1].unit, ReminderUnit::Day);
        assert_eq!(e.reminders[1].amount, 1);
        assert_eq!(e.reminders[2].unit, ReminderUnit::Hour);
        assert_eq!(e.reminders[2].amount, 2);
    }

    #[test]
    fn import_warns_on_undefined_referenced_tzid() {
        let ics = "\
BEGIN:VEVENT
DTSTART;TZID=Asia/Tokyo:20261215T090000
SUMMARY:Tokyo
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        assert!(
            imp.warnings.iter().any(|w| w.contains("Asia/Tokyo")),
            "warnings: {:?}",
            imp.warnings
        );
        // the zone is still stored for display-time resolution
        assert_eq!(imp.events[0].event.start_timezone.as_deref(), Some("Asia/Tokyo"));
    }

    #[test]
    fn import_skips_vtimezone_but_uses_its_defined_tzids() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VTIMEZONE
TZID:Europe/Berlin
BEGIN:STANDARD
DTSTART:19701025T030000
TZOFFSETFROM:+0200
TZOFFSETTO:+0100
END:STANDARD
END:VTIMEZONE
BEGIN:VEVENT
DTSTART;TZID=Europe/Berlin:20261215T090000
DTEND;TZID=Europe/Berlin:100000
SUMMARY:Berlin
END:VEVENT
END:VCALENDAR
";
        // (the DTEND above is intentionally without the T to prove tolerant
        // parsing of a sloppy value: it must not crash, and the event must
        // still come back via its start)
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        // Europe/Berlin is defined in the file: no "referenced but not
        // defined" warning for it
        assert!(!imp
            .warnings
            .iter()
            .any(|w| w.contains("referenced but not defined")), "warnings: {:?}", imp.warnings);
    }

    #[test]
    fn round_trip_export_then_import_keeps_rrule_and_uid() {
        let mut e = base_event();
        e.rrule = Some("FREQ=WEEKLY;BYDAY=SU".into());
        e.exdates = vec!["20261221T090000".into()];
        e.rdates = vec!["20261228T090000".into()];
        e.description = Some("Round trip".to_string());
        let ics = export_ics(std::slice::from_ref(&e), None);
        let imp = parse_ics(&ics);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        let back = &imp.events[0].event;
        assert_eq!(back.summary, "Standup");
        assert_eq!(back.rrule.as_deref(), Some("FREQ=WEEKLY;BYDAY=SU"));
        assert_eq!(back.exdates, vec!["20261221T090000"]);
        assert_eq!(back.rdates, vec!["20261228T090000"]);
        assert_eq!(back.external_id.as_deref(), Some("google-ev-1"));
        assert_eq!(back.start, e.start);
        assert_eq!(back.end, e.end);
        assert!(!back.all_day);
    }

    #[test]
    fn import_drafts_carry_placeholder_identity_and_no_account() {
        // db-agnostic: a parsed draft is a new local row — placeholder id,
        // empty account/calendar, provenance decided by the caller (Local).
        let imp = parse_ics(MASTER_ICS);
        assert_eq!(imp.events.len(), 1);
        let e = &imp.events[0].event;
        assert!(e.id.starts_with("ics-"), "placeholder id: {}", e.id);
        assert!(e.account_id.is_empty());
        assert!(e.calendar_id.is_empty());
        assert!(e.etag.is_none());
        assert!(e.recurring_event_id.is_none());
        assert_eq!(e.status, EventStatus::Confirmed);
        assert_eq!(e.visibility, Visibility::Default);
    }

    #[test]
    fn parse_params_handles_quoted_tzid() {
        // quoted value: TZID="Europe/Kiev" — semicolons inside quotes would
        // break a naive split
        let ics = "\
BEGIN:VEVENT
DTSTART;TZID=\"Europe/Kiev\":20261215T090000
SUMMARY:Quoted
END:VEVENT
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1);
        assert_eq!(
            imp.events[0].event.start_timezone.as_deref(),
            Some("Europe/Kiev")
        );
    }

    #[test]
    fn import_status_property_maps_to_event_status() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:st-1
DTSTART:20261215T090000Z
SUMMARY:Maybe
STATUS:TENTATIVE
END:VEVENT
BEGIN:VEVENT
UID:st-2
DTSTART:20261216T090000Z
SUMMARY:Dropped
STATUS:CANCELLED
END:VEVENT
END:VCALENDAR
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 2);
        assert_eq!(imp.events[0].event.status, EventStatus::Tentative);
        assert_eq!(imp.events[1].event.status, EventStatus::Cancelled);
        // no "unknown property STATUS" warning: the property is understood
        assert!(
            !imp.warnings.iter().any(|w| w.contains("STATUS")),
            "warnings: {:?}",
            imp.warnings
        );
    }

    #[test]
    fn import_in_stamps_account_and_calendar() {
        let imp = parse_ics_in(MASTER_ICS, "acc-1", "cal-1").expect("valid ics");
        assert_eq!(imp.events.len(), 1);
        assert_eq!(imp.events[0].event.account_id, "acc-1");
        assert_eq!(imp.events[0].event.calendar_id, "cal-1");
        assert_eq!(imp.events[0].event.external_id.as_deref(), Some("m-1"));
    }

    #[test]
    fn import_in_rejects_unparseable_dtstart_with_error() {
        let ics = "\
BEGIN:VEVENT
DTSTART:not-a-date
SUMMARY:Broken
END:VEVENT
";
        let err = parse_ics_in(ics, "acc", "cal").unwrap_err();
        assert!(err.message.to_lowercase().contains("dtstart"), "{err}");
        // the tolerant parser still reports a warning and no events
        let imp = parse_ics(ics);
        assert!(imp.events.is_empty());
        assert!(!imp.warnings.is_empty());
    }

    #[test]
    fn import_in_accepts_missing_dtstart_as_skip_warning() {
        // absent DTSTART is a per-event skip warning, not a hard error
        let ics = "\
BEGIN:VEVENT
SUMMARY:No start
END:VEVENT
";
        let imp = parse_ics_in(ics, "acc", "cal").expect("no DTSTART is not IcsError");
        assert!(imp.events.is_empty());
        assert!(!imp.warnings.is_empty());
    }

    #[test]
    fn dedup_by_uid_skips_existing_and_in_file_duplicates() {
        let ics = "\
BEGIN:VCALENDAR
BEGIN:VEVENT
UID:u-1
DTSTART:20261215T090000Z
SUMMARY:First
END:VEVENT
BEGIN:VEVENT
UID:u-1
DTSTART:20261215T090000Z
SUMMARY:Duplicate in file
END:VEVENT
BEGIN:VEVENT
UID:u-2
DTSTART:20261216T090000Z
SUMMARY:Existing on account
END:VEVENT
BEGIN:VEVENT
DTSTART:20261217T090000Z
SUMMARY:No UID
END:VEVENT
END:VCALENDAR
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 4);
        let mut existing = base_event();
        existing.external_id = Some("u-2".into());
        let kept = dedup_by_uid(&imp.events, &[existing]);
        let summaries: Vec<&str> = kept.iter().map(|d| d.event.summary.as_str()).collect();
        assert_eq!(summaries, vec!["First", "No UID"]);
    }

    #[test]
    fn dedup_by_uid_keeps_events_without_external_id() {
        let ics = "\
BEGIN:VEVENT
DTSTART:20261215T090000Z
SUMMARY:A
END:VEVENT
BEGIN:VEVENT
DTSTART:20261216T090000Z
SUMMARY:B
END:VEVENT
";
        let imp = parse_ics(ics);
        let existing = base_event();
        let kept = dedup_by_uid(&imp.events, &[existing]);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn imported_master_expands_through_the_recurrence_engine() {
        use crate::recurrence::expand_occurrences;
        let ics = "\
BEGIN:VCALENDAR
VERSION:2.0
BEGIN:VEVENT
UID:series-1
DTSTART:20261215T090000Z
DTEND:20261215T093000Z
RRULE:FREQ=DAILY;COUNT=3
EXDATE:20261216T090000Z
SUMMARY:Daily standup
END:VEVENT
END:VCALENDAR
";
        let imp = parse_ics(ics);
        assert_eq!(imp.events.len(), 1, "warnings: {:?}", imp.warnings);
        let mut ev = imp.events[0].event.clone();
        ev.rrule = Some("FREQ=DAILY;COUNT=3".into());
        ev.exdates = vec!["20261216T090000Z".into()];
        let starts = expand_occurrences(
            &ev,
            dt(2026, 12, 14, 0, 0),
            dt(2026, 12, 20, 0, 0),
        );
        assert_eq!(starts, vec![dt(2026, 12, 15, 9, 0), dt(2026, 12, 17, 9, 0)]);
    }

    #[test]
    fn export_is_deterministic_for_same_events() {
        // two calls with the same events differ only in DTSTAMP; everything
        // else (UID order, field order) is byte-identical.
        let e = base_event();
        let a = export_ics(&[e.clone()], None);
        let b = export_ics(&[e], None);
        let strip = |s: &str| -> String {
            s.lines()
                .filter(|l| !l.starts_with("DTSTAMP:"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert_eq!(strip(&a), strip(&b));
    }
}
