//! Reminder scheduler host (Theme A2, gcalendar 0.2).
//!
//! The shell side of the pure boot/wake catch-up model in
//! `gcalendar_native::scheduler` (read-only): one async task on the Tauri
//! runtime owns the clocks, the reminder rows and the persisted state, and
//! feeds one [`TickClock`] per tick into the model's `plan_catch_up`.
//!
//! # Tick cadence and phase
//!
//! Ticks land on the **15 s wall-clock grid** (`TICK_SECS`, pinned by the
//! scheduler theme): each iteration sleeps until the next UNIX-epoch
//! multiple of 15 s ([`next_phase`]) instead of sleeping a flat 15 s, so a
//! late tick (GC pause, sleep wake) re-phases instead of drifting. The
//! model itself pins no phase — this is the host's rule, and
//! `tick_phase_two_ticks_15s_apart_stay_in_phase` pins it here.
//!
//! # Boot catch-up and wake detection
//!
//! * **Boot** — a process start has no previous tick; the model's restart
//!   rule is "fresh monotonic epoch ⇒ no monotonic elapsed ⇒ catch-up".
//!   [`boot_clock`] realises that by placing the last tick
//!   `SLEEP_DRIFT_SECS + 1` (46 s) in the wall past with zero monotonic
//!   elapsed, so `plan_catch_up` takes its catch-up branch (multi-offset
//!   dedup + same-day `Stale` filter) exactly once at start.
//! * **Wake** — every later tick passes its *real* wall/monotonic readings.
//!   Detection is the model's [`sleep_detected`]: wall-elapsed minus
//!   monotonic-elapsed **strictly > 45 s** between two consecutive ticks
//!   means the machine slept, and the same `plan_catch_up` call switches to
//!   the catch-up pass. The host never second-guesses the threshold.
//!
//! # Firing
//!
//! Each tick collects the popup reminder rows the db can currently fire
//! ([`collect_due`]: event reminder list × occurrence expansion, gated by
//! `snoozed_reminders`), filters them through the model with the persisted
//! `fired_reminders` keys, then for every survivor:
//!
//! 1. builds the `ToastSpec` (mirrors `commands::toast_spec_for_event` —
//!    that fn is private to `commands`, the 0.2 platform classifier is
//!    `None` in both paths),
//! 2. displays it through the [`ToastSink`] trait (production:
//!    [`WinrtToast`] → `toast_winrt::show_toast`; tests stub the sink —
//!    the trait seam is the documented stubbing choice),
//! 3. commits `mark_reminder_fired` (+ consumes any consumed snooze) —
//!    even when the display failed: the plan decided to fire, the toast is
//!    a courtesy surface (same best-effort contract as
//!    `commands::native_show_toast`), so a failed display must not re-fire.
//!
//! Display and commit run *outside* the `AppState` lock hold of the db
//! work (the lock is taken, released, re-taken) — mirroring
//! `native_show_toast`'s "never hold the lock across a blocking WinRT
//! call".
//!
//! # Snooze-row consumption (the B1 hook)
//!
//! `deep_link::persist_snooze` writes settings rows `snooze:<event_id>` =
//! RFC3339 `now + mins`, because the deep link carries only the event id —
//! the db's `snoozed_reminders` table is keyed by the reminder dedupe key
//! `{account}|{calendar}|{event}|{instance}|{reminder-index}`
//! (`gcalendar_core::policy::reminder_key`, built by
//! `gcalendar_native::schedule_for`). [`consume_snooze_rows`] bridges the
//! two worlds every tick, **before** the due-row scan (a snooze clicked
//! one tick before the due time gates that fire):
//!
//! * map `event_id` → dedupe key via [`snooze_key_for_event`]: the event's
//!   `schedule_for` rows over `[now − 1 d, now + 7 d]`; the re-armed
//!   reminder is the **latest one already due** (`fire_at <= now`, i.e. the
//!   one that just fired and prompted the snooze) or, when none has fired
//!   yet, the **next upcoming** one (smallest `fire_at`);
//! * `Db::set_snooze(key, until)` (INSERT OR REPLACE), then **delete the
//!   settings row**;
//! * unparseable values and rows whose event no longer exists are cleared
//!   as orphans (they can never apply; keeping them would log forever).
//!
//! **Dedup rule — applying twice is a no-op:** the settings row is deleted
//! after the first apply, so a second pass finds nothing; and even if the
//! delete were lost (crash between the two writes), the re-apply is an
//! `INSERT OR REPLACE` of the *same* `until` value — idempotent.
//!
//! # Exit
//!
//! The task lives until process exit (Tauri's runtime drops it). A
//! [`request_shutdown`] flag is provided for embedders that want a clean
//! stop; nothing in the shell calls it yet.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use gcalendar_core::models::Event;
use gcalendar_db::Db;
use gcalendar_native::scheduler::{CatchUpInput, ReminderDue, SLEEP_DRIFT_SECS, plan_catch_up};
use gcalendar_native::toast::{ReminderState, ToastSpec, select_primary_action};
use tauri::Manager;

/// Tick cadence in seconds (pinned by the scheduler theme).
pub const TICK_SECS: i64 = 15;

/// Missed-by window: a reminder due more than this many minutes in the past
/// is dropped, never dumped late (the model's `drop_after_mins`). Host
/// choice for 0.2 — one hour covers a typical commute/lunch miss without
/// resurrecting day-old toasts (the same-day `Stale` rule guards catch-up
/// beyond that).
pub const DROP_AFTER_MINS: u32 = 60;

/// Settings-row prefix written by `deep_link::persist_snooze` (B1).
pub const SNOOZE_SETTING_PREFIX: &str = "snooze:";

/// Cooperative exit flag (cheap `CancellationToken` stand-in): the loop
/// checks it before every sleep and after every wake.
static SHUTDOWN: AtomicBool = AtomicBool::new(false);

/// Ask the scheduler host to stop after the current tick. Not wired to any
/// UI yet (the task otherwise lives until process exit) — kept as the
/// embedder-facing stop API.
#[allow(dead_code)]
pub fn request_shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
}

// ── display seam ─────────────────────────────────────────────────────────────

/// Toast display seam: the host never calls WinRT directly, so tests stub
/// this instead of the OS (documented stubbing choice — the alternative,
/// gating on `cfg(target_os)`, would leave the firing path untested on
/// every platform).
pub trait ToastSink: Send + Sync {
    /// Best-effort display; `tag` is the locale tag (en/ru/uk/de).
    fn show(&self, spec: &ToastSpec, tag: &str) -> Result<(), String>;
}

/// Production sink: the B1 WinRT path (no-op on non-Windows).
pub struct WinrtToast;

impl ToastSink for WinrtToast {
    fn show(&self, spec: &ToastSpec, tag: &str) -> Result<(), String> {
        crate::toast_winrt::show_toast(spec, tag)
    }
}

// ── clocks ───────────────────────────────────────────────────────────────────

/// One tick's clock readings (all four belong to the same tick).
#[derive(Debug, Clone, Copy)]
pub struct TickClock {
    /// Current wall clock, UTC.
    pub now_wall: DateTime<Utc>,
    /// Current monotonic seconds (process epoch).
    pub now_mono: f64,
    /// Wall clock of the previous tick (boot: forced 46 s past — see
    /// [`boot_clock`]).
    pub last_wall: DateTime<Utc>,
    /// Monotonic seconds of the previous tick.
    pub last_mono: f64,
}

/// The boot clock: a restart is the model's "fresh monotonic epoch ⇒ no
/// monotonic elapsed" case, so the last tick is placed `SLEEP_DRIFT_SECS +
/// 1` (46 s) in the wall past — drift 46 > 45 forces the model's catch-up
/// pass exactly once at start (same-day dedup + one fire per event).
pub fn boot_clock(now_wall: DateTime<Utc>, now_mono: f64) -> TickClock {
    TickClock {
        now_wall,
        now_mono,
        last_wall: now_wall - chrono::Duration::seconds(SLEEP_DRIFT_SECS as i64 + 1),
        last_mono: now_mono,
    }
}

/// The next strict UNIX-epoch multiple of [`TICK_SECS`] after `now` — the
/// phase grid every tick re-aligns to (an exact-boundary `now` yields
/// `now + 15 s`).
pub fn next_phase(now: DateTime<Utc>) -> DateTime<Utc> {
    let next = (now.timestamp() / TICK_SECS + 1) * TICK_SECS;
    DateTime::from_timestamp(next, 0).unwrap_or(now)
}

/// Start of the current LOCAL calendar day in UTC (the model resolves the
/// day from the shell's zone; 0.2 uses the system zone — per-account zones
/// are a 0.2 follow-on).
pub fn local_today_start_utc(now: DateTime<Utc>) -> DateTime<Utc> {
    let local_now = now.with_timezone(&chrono::Local);
    let midnight = local_now
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|naive| naive.and_local_timezone(chrono::Local).earliest())
        .unwrap_or(local_now);
    midnight.with_timezone(&Utc)
}

// ── reminder rows ────────────────────────────────────────────────────────────

/// The popup reminder rows the db can currently fire, plus the events they
/// came from (callers that need an event body can use the map; `prepare`
/// resolves the few firing rows through [`find_event`] instead).
///
/// Scan window `[now − 1 d, now + 3 d]`: long enough for "1 day before"
/// offsets and catch-up misses, short enough to stay cheap. Rows are
/// snooze-gated here (`snoozed_reminders.until > now` ⇒ not due yet);
/// fired-key filtering happens in the model's plan instead.
pub fn collect_due(
    db: &Db,
    now: DateTime<Utc>,
) -> Result<(Vec<ReminderDue>, HashMap<String, Event>), String> {
    let from = now - chrono::Duration::days(1);
    let to = now + chrono::Duration::days(3);
    let events = db.list_events(None, from, to).map_err(|e| format!("list_events: {e}"))?;
    let mut rows = Vec::new();
    let mut map = HashMap::new();
    for ev in &events {
        map.insert(ev.id.clone(), ev.clone());
        let starts = gcalendar_core::expand_occurrences(ev, from, to);
        for s in gcalendar_native::schedule_for(ev, &starts) {
            if !s.method_popup {
                continue; // non-popup reminders are the frontend mirror's job
            }
            if let Some(until) = db.snooze_until(&s.dedupe_key).map_err(|e| format!("snooze: {e}"))? {
                if until > now {
                    continue; // snoozed: not due until `until`
                }
            }
            rows.push(ReminderDue {
                event_id: ev.id.clone(),
                offset_mins: offset_mins_for(ev, &s.dedupe_key),
                due_at: s.fire_at,
                dedupe_key: s.dedupe_key.clone(),
            });
        }
    }
    Ok((rows, map))
}

/// The reminder offset (minutes before the event) a scheduled row was
/// built from. The dedupe key's last segment is the reminder index
/// (`{account}|{calendar}|{event}|{ts}|{idx}`); an unparseable suffix
/// degrades to offset 0 (only affects catch-up multi-offset ordering,
/// never firing correctness).
fn offset_mins_for(ev: &Event, dedupe_key: &str) -> i64 {
    let idx = dedupe_key
        .rsplit('|')
        .next()
        .and_then(|s| s.parse::<usize>().ok());
    idx.and_then(|i| ev.reminders.get(i))
        .map(|r| r.minutes_before())
        .unwrap_or(0)
}

/// The persisted fired keys among `rows` (restart-safe dedup input for the
/// model).
pub fn fired_keys(db: &Db, rows: &[ReminderDue]) -> Result<HashSet<String>, String> {
    let mut out = HashSet::new();
    for r in rows {
        if db
            .is_reminder_fired(&r.dedupe_key)
            .map_err(|e| format!("is_reminder_fired: {e}"))?
        {
            out.insert(r.dedupe_key.clone());
        }
    }
    Ok(out)
}

/// The model's input for one tick, built from the db's current state.
pub fn catch_up_input(
    db: &Db,
    clock: &TickClock,
    today_start_utc: DateTime<Utc>,
) -> Result<CatchUpInput, String> {
    let (rows, _events) = collect_due(db, clock.now_wall)?;
    let fired = fired_keys(db, &rows)?;
    Ok(CatchUpInput {
        now_wall: clock.now_wall,
        now_mono: clock.now_mono,
        last_tick_wall: clock.last_wall,
        last_tick_mono: clock.last_mono,
        due_reminders: rows,
        fired_keys: fired,
        drop_after_mins: DROP_AFTER_MINS,
        today_start_utc,
    })
}

// ── snooze-row consumption (the B1 hook) ─────────────────────────────────────

/// The dedupe key a `snooze:<event_id>` settings row re-arms, or `None`
/// when the event (or any of its popup-capable schedule rows) is gone.
///
/// Mapping rule (documented in the module docs): the event's
/// `schedule_for` rows over `[now − 1 d, now + 7 d]`; the re-armed
/// reminder is the latest one already due (`fire_at <= now` — the one that
/// just fired and prompted the snooze click), else the next upcoming one.
pub fn snooze_key_for_event(
    db: &Db,
    event_id: &str,
    now: DateTime<Utc>,
) -> Result<Option<String>, String> {
    let ev = find_event(db, event_id)?;
    let Some(ev) = ev else { return Ok(None) };
    let from = now - chrono::Duration::days(1);
    let to = now + chrono::Duration::days(7);
    let starts = gcalendar_core::expand_occurrences(&ev, from, to);
    let sched = gcalendar_native::schedule_for(&ev, &starts);
    let pick = sched
        .iter()
        .filter(|s| s.fire_at <= now)
        .max_by_key(|s| s.fire_at)
        .or_else(|| sched.iter().min_by_key(|s| s.fire_at))
        .map(|s| s.dedupe_key.clone());
    Ok(pick)
}

/// Apply + clear every `snooze:<event_id>` settings row (see the module
/// docs). Returns the applied `(dedupe_key, until)` pairs. Idempotent:
/// the row is deleted after applying, and a lost delete re-applies the
/// same `until` via INSERT OR REPLACE — a no-op either way.
pub fn consume_snooze_rows(
    db: &Db,
    now: DateTime<Utc>,
) -> Result<Vec<(String, DateTime<Utc>)>, String> {
    let mut applied = Vec::new();
    for (key, value) in list_snooze_setting_rows(db)? {
        let event_id = key
            .strip_prefix(SNOOZE_SETTING_PREFIX)
            .unwrap_or_default()
            .to_string();
        let until = DateTime::parse_from_rfc3339(&value)
            .map(|d| d.with_timezone(&Utc))
            .ok();
        match (until, snooze_key_for_event(db, &event_id, now)?) {
            (Some(until), Some(dedupe_key)) => {
                db.set_snooze(&dedupe_key, until)
                    .map_err(|e| format!("set_snooze {dedupe_key}: {e}"))?;
                applied.push((dedupe_key, until));
            }
            _ => {
                // Unparseable value or unknown event: the row can never
                // apply — clear it instead of logging it every tick.
                eprintln!(
                    "gcalendar: scheduler dropped stale snooze row {key} (event '{event_id}' \
                     gone or value unparseable)"
                );
            }
        }
        delete_setting_row(db, &key)?;
    }
    Ok(applied)
}

/// All settings rows under the `snooze:` prefix, ordered by key.
fn list_snooze_setting_rows(db: &Db) -> Result<Vec<(String, String)>, String> {
    let mut st = db
        .conn()
        .prepare("SELECT key, value FROM settings WHERE key LIKE 'snooze:%' ORDER BY key")
        .map_err(|e| format!("snooze scan: {e}"))?;
    let rows = st
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| format!("snooze scan: {e}"))?;
    rows.collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|e| format!("snooze scan: {e}"))
}

fn delete_setting_row(db: &Db, key: &str) -> Result<(), String> {
    db.conn()
        .execute("DELETE FROM settings WHERE key=?1", rusqlite::params![key])
        .map_err(|e| format!("snooze row clear {key}: {e}"))?;
    Ok(())
}

/// Event lookup by id (same shape as `commands::find_event` — the db has
/// no per-id getter; `MIN/MAX_UTC` disables the overlap filter).
fn find_event(db: &Db, id: &str) -> Result<Option<Event>, String> {
    let events = db
        .list_events(None, DateTime::<Utc>::MIN_UTC, DateTime::<Utc>::MAX_UTC)
        .map_err(|e| format!("list_events: {e}"))?;
    Ok(events.into_iter().find(|e| e.id == id))
}

// ── one tick ─────────────────────────────────────────────────────────────────

/// What one tick decided: the toasts to display (row + spec) and the
/// snooze rows applied this tick (for logging).
#[derive(Debug, Default)]
pub struct Prepared {
    pub fire: Vec<(ReminderDue, ToastSpec)>,
    pub snoozes_applied: Vec<(String, DateTime<Utc>)>,
}

/// Compute one tick against `db` (no display, no writes beyond the snooze
/// rows the consumption applies). Normal vs catch-up is the model's
/// decision from the clock readings — the host passes them through.
pub fn prepare(db: &Db, clock: &TickClock, today_start_utc: DateTime<Utc>) -> Result<Prepared, String> {
    // Snooze rows first: a snooze clicked one tick before the due time must
    // gate that fire (collect_due reads snoozed_reminders).
    let snoozes = consume_snooze_rows(db, clock.now_wall)?;
    let plan = plan_catch_up(catch_up_input(db, clock, today_start_utc)?);
    // The firing rows are few (0–2 per tick), so the per-row event lookup
    // (a full-table scan in the db's API shape) stays cheap and keeps the
    // model's row output the single source of truth for what fires.
    let fire = plan
        .to_fire
        .into_iter()
        .filter_map(|row| {
            let ev = find_event(db, &row.event_id).ok().flatten()?;
            Some((row, toast_spec_for_event(&ev, clock.now_wall)))
        })
        .collect();
    Ok(Prepared {
        fire,
        snoozes_applied: snoozes,
    })
}

/// Display every prepared toast (best-effort: a failure is logged, the
/// remaining toasts still show — and the commit still fires them, see the
/// module docs).
pub fn present(sink: &impl ToastSink, prepared: &Prepared, locale: &str) {
    for (row, spec) in &prepared.fire {
        match sink.show(spec, locale) {
            Ok(()) => eprintln!(
                "gcalendar: scheduler fired {} (due {})",
                row.dedupe_key,
                row.due_at.to_rfc3339()
            ),
            Err(e) => eprintln!(
                "gcalendar: scheduler toast display failed for {}: {e}",
                row.dedupe_key
            ),
        }
    }
}

/// Persist the tick's outcome: `mark_reminder_fired` for every fired row
/// (restart-safe dedup) and consume the snooze of any row that had one
/// (the snooze served its single re-arm).
pub fn commit(db: &Db, prepared: &Prepared) -> Result<(), String> {
    for (row, _) in &prepared.fire {
        db.mark_reminder_fired(&row.dedupe_key)
            .map_err(|e| format!("mark_reminder_fired: {e}"))?;
        if db
            .snooze_until(&row.dedupe_key)
            .map_err(|e| format!("snooze: {e}"))?
            .is_some()
        {
            db.clear_snooze(&row.dedupe_key)
                .map_err(|e| format!("clear_snooze: {e}"))?;
        }
    }
    Ok(())
}

/// The `ToastSpec` for a firing event — mirrors `commands::toast_spec_for_event`
/// (that fn is private to `commands`; the 0.2 platform classifier is
/// `None` in both paths, so the pinned precedence gives the same action).
/// `now` is the tick's wall clock, not the real one, so tests stay
/// deterministic.
pub fn toast_spec_for_event(ev: &Event, now: DateTime<Utc>) -> ToastSpec {
    let state = if ev.start <= now {
        ReminderState::InProgress
    } else {
        ReminderState::Lead
    };
    ToastSpec {
        event_summary: ev.summary.clone(),
        event_start: ev.start,
        event_end: ev.end,
        state,
        action: select_primary_action(ev, None),
        event_id: ev.id.clone(),
    }
}

// ── the host task ────────────────────────────────────────────────────────────

/// Run the scheduler host until process exit (or [`request_shutdown`]).
/// Spawned once from `main`'s setup on the Tauri runtime.
pub async fn run<R: tauri::Runtime>(app: tauri::AppHandle<R>) {
    let sink = WinrtToast;
    let mono0 = Instant::now();

    // Boot catch-up: once, through the model's catch-up branch (see
    // `boot_clock`).
    let boot = boot_clock(Utc::now(), mono0.elapsed().as_secs_f64());
    do_tick(&app, &sink, &boot);
    let mut last_wall = boot.now_wall;
    let mut last_mono = boot.now_mono;

    while !SHUTDOWN.load(Ordering::SeqCst) {
        // Phase-aligned sleep: land on the 15 s grid, not on "15 s after
        // the last (possibly late) tick".
        let now = Utc::now();
        let wait = (next_phase(now) - now)
            .to_std()
            .unwrap_or(Duration::from_secs(TICK_SECS as u64));
        tokio::time::sleep(wait).await;
        if SHUTDOWN.load(Ordering::SeqCst) {
            break;
        }
        // Real readings: wake-from-sleep detection is the model's —
        // wall-vs-monotonic drift strictly > 45 s between these two
        // consecutive ticks switches `plan_catch_up` to the catch-up pass.
        let wall = Utc::now();
        let mono = mono0.elapsed().as_secs_f64();
        let clock = TickClock {
            now_wall: wall,
            now_mono: mono,
            last_wall,
            last_mono,
        };
        do_tick(&app, &sink, &clock);
        last_wall = wall;
        last_mono = mono;
    }
}

/// One tick on the live app: db work under the state lock, display outside
/// it (never hold the lock across a blocking WinRT call — the
/// `native_show_toast` contract), commit under a fresh lock hold. Every
/// failure is logged; the task never dies and never takes the app down.
fn do_tick<R: tauri::Runtime>(app: &tauri::AppHandle<R>, sink: &impl ToastSink, clock: &TickClock) {
    let st = app.state::<Mutex<crate::commands::AppState>>();
    let (prepared, locale) = {
        let Ok(g) = st.lock() else {
            eprintln!("gcalendar: scheduler: state lock poisoned; tick skipped");
            return;
        };
        let locale = g.locale();
        match prepare(&g.db, clock, local_today_start_utc(clock.now_wall)) {
            Ok(p) => (p, locale),
            Err(e) => {
                eprintln!("gcalendar: scheduler tick failed: {e}");
                return;
            }
        }
    };
    present(sink, &prepared, &locale);
    for (key, until) in &prepared.snoozes_applied {
        eprintln!("gcalendar: scheduler applied snooze {key} until {}", until.to_rfc3339());
    }
    match st.lock() {
        Ok(g) => {
            if let Err(e) = commit(&g.db, &prepared) {
                eprintln!("gcalendar: scheduler commit failed: {e}");
            }
        }
        Err(_) => {
            eprintln!("gcalendar: scheduler: state lock poisoned; fired keys not committed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gcalendar_native::scheduler::sleep_detected;
    use gcalendar_core::models::{
        Account, AccountStatus, Calendar, Conference, Provenance, Reminder, ReminderMethod,
        ReminderUnit,
    };
    use chrono::TimeZone;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    fn dt_s(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    fn popup(mins: i64) -> Reminder {
        Reminder {
            method: ReminderMethod::Popup,
            amount: mins,
            unit: ReminderUnit::Minute,
        }
    }

    fn account_row() -> Account {
        Account {
            id: "a1".into(),
            provider: "google".into(),
            account_email: "u@example.com".into(),
            display_name: Some("U".into()),
            is_primary: true,
            status: AccountStatus::Connected,
            created_at: dt(2026, 12, 1, 0, 0),
            updated_at: dt(2026, 12, 1, 0, 0),
            revoked_at: None,
        }
    }

    fn calendar_row() -> Calendar {
        Calendar {
            id: "c1".into(),
            account_id: "a1".into(),
            external_id: Some("primary".into()),
            summary: "Primary".into(),
            description: None,
            time_zone: Some("Europe/Kyiv".into()),
            color_id: None,
            is_primary: true,
            is_selected: true,
            provenance: Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn event_row(
        id: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        reminders: Vec<Reminder>,
    ) -> Event {
        Event {
            id: id.into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: Some(format!("g-{id}")),
            source_key: None,
            summary: format!("E{id}"),
            description: None,
            location: Some("Kyiv".into()),
            start,
            end,
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None, // one occurrence keeps every test deterministic
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders,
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

    fn db_with_event(
        id: &str,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
        reminders: Vec<Reminder>,
    ) -> Db {
        let db = Db::open_in_memory().unwrap();
        db.upsert_account(&account_row()).unwrap();
        db.upsert_calendar(&calendar_row()).unwrap();
        db.upsert_event(&event_row(id, start, end, reminders))
            .unwrap();
        db
    }

    /// A normal-tick clock: 15 s wall/monotonic elapsed (drift 0).
    fn normal(now: DateTime<Utc>) -> TickClock {
        TickClock {
            now_wall: now,
            now_mono: 100.0,
            last_wall: now - chrono::Duration::seconds(15),
            last_mono: 85.0,
        }
    }

    /// A slept clock: 2 h wall elapsed, monotonic frozen (drift 7200 > 45).
    fn slept(now: DateTime<Utc>) -> TickClock {
        TickClock {
            now_wall: now,
            now_mono: 100.0,
            last_wall: now - chrono::Duration::hours(2),
            last_mono: 100.0,
        }
    }

    /// Test stub for the display seam: records `(event_id, tag)` per call.
    struct RecordingSink {
        calls: Mutex<Vec<(String, String)>>,
        fail: bool,
    }

    impl RecordingSink {
        fn new() -> Self {
            RecordingSink {
                calls: Mutex::new(Vec::new()),
                fail: false,
            }
        }
        fn failing() -> Self {
            RecordingSink {
                calls: Mutex::new(Vec::new()),
                fail: true,
            }
        }
    }

    impl ToastSink for RecordingSink {
        fn show(&self, spec: &ToastSpec, tag: &str) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push((spec.event_id.clone(), tag.to_string()));
            if self.fail {
                Err("stub failure".into())
            } else {
                Ok(())
            }
        }
    }

    // ── tick phase ───────────────────────────────────────────────────────────

    /// Two ticks 15 s apart stay on the 15 s grid: every `next_phase`
    /// result is an epoch multiple of 15, and a tick that lands 14 s late
    /// re-phases onto the next boundary instead of drifting.
    #[test]
    fn tick_phase_two_ticks_15s_apart_stay_in_phase() {
        let t0 = dt_s(2026, 12, 17, 12, 0, 7); // off-grid start
        let p1 = next_phase(t0);
        assert_eq!(p1.timestamp() % TICK_SECS, 0, "ticks must land on the grid");
        assert!(p1 > t0, "the phase is strictly next");
        assert!((p1 - t0).num_seconds() <= TICK_SECS);

        // the following tick, 14 s after p1 (a late wake), lands on p1+15:
        // the grid is preserved, no drift accumulates
        assert_eq!(
            next_phase(p1 + chrono::Duration::seconds(14)),
            p1 + chrono::Duration::seconds(TICK_SECS)
        );
        // exactly on the boundary: still strictly the next one
        assert_eq!(
            next_phase(p1),
            p1 + chrono::Duration::seconds(TICK_SECS)
        );
    }

    // ── drift / catch-up ─────────────────────────────────────────────────────

    /// Drift > 45 s (the model's threshold) switches the tick to the
    /// catch-up pass: two offsets of one event collapse to one fire (the
    /// largest offset wins), while a normal tick fires every offset.
    #[test]
    fn drift_over_45s_triggers_catchup() {
        let now = dt(2026, 12, 17, 12, 0);
        let today = dt(2026, 12, 17, 0, 0);
        // event 12:10 with popup reminders 10 and 30 min before → due
        // 12:00 and 11:50, both within the drop window at `now`.
        let db = db_with_event(
            "e1",
            dt(2026, 12, 17, 12, 10),
            dt(2026, 12, 17, 12, 40),
            vec![popup(10), popup(30)],
        );

        let p = prepare(&db, &normal(now), today).unwrap();
        assert_eq!(p.fire.len(), 2, "normal tick: every offset fires");

        let c = prepare(&db, &slept(now), today).unwrap();
        assert_eq!(c.fire.len(), 1, "catch-up: one fire per event");
        assert_eq!(c.fire[0].0.offset_mins, 30, "largest offset wins");
    }

    /// The boot clock forces the model's catch-up branch exactly once at
    /// start (restart = fresh monotonic epoch = drift > 45).
    #[test]
    fn boot_clock_counts_as_sleep_for_the_model() {
        let now = dt(2026, 12, 17, 12, 0);
        let today = dt(2026, 12, 17, 0, 0);
        let boot = boot_clock(now, 0.5);
        let input = CatchUpInput {
            now_wall: boot.now_wall,
            now_mono: boot.now_mono,
            last_tick_wall: boot.last_wall,
            last_tick_mono: boot.last_mono,
            due_reminders: vec![],
            fired_keys: HashSet::new(),
            drop_after_mins: DROP_AFTER_MINS,
            today_start_utc: today,
        };
        assert!(sleep_detected(&input), "boot must take the catch-up branch");

        let db = db_with_event(
            "e1",
            dt(2026, 12, 17, 12, 10),
            dt(2026, 12, 17, 12, 40),
            vec![popup(10), popup(30)],
        );
        let b = prepare(&db, &boot, today).unwrap();
        assert_eq!(b.fire.len(), 1, "boot catch-up collapses the offsets");
    }

    // ── same-day dedup ───────────────────────────────────────────────────────

    /// Same-day dedup: on the catch-up pass a reminder due on an earlier
    /// local day is `Stale` even inside the drop window; a normal tick
    /// still fires it late (the model's pinned rule).
    #[test]
    fn same_day_dedup_drops_yesterday_rows_on_catchup_only() {
        let now = dt(2026, 12, 17, 0, 10);
        let today = dt(2026, 12, 17, 0, 0);
        // due Dec 16 23:50 (5 min before the 23:55 start) — 20 min late,
        // inside the 60-min drop window, but yesterday's local day
        let db = db_with_event(
            "e1",
            dt(2026, 12, 16, 23, 55),
            dt(2026, 12, 17, 0, 25),
            vec![popup(5)],
        );

        let c = prepare(&db, &slept(now), today).unwrap();
        assert!(c.fire.is_empty(), "catch-up must not dump yesterday's toast");

        let n = prepare(&db, &normal(now), today).unwrap();
        assert_eq!(n.fire.len(), 1, "a normal tick fires it late, in-window");
    }

    // ── snooze-row consumption ───────────────────────────────────────────────

    /// Row present → `set_snooze` applied on the mapped dedupe key and the
    /// settings row cleared; row absent → no-op, idempotent.
    #[test]
    fn snooze_row_consumption_applies_and_clears() {
        let now = dt(2026, 12, 17, 12, 0);
        let db = db_with_event(
            "e1",
            dt(2026, 12, 17, 12, 10),
            dt(2026, 12, 17, 12, 40),
            vec![popup(10)],
        );
        let until = now + chrono::Duration::minutes(10);
        db.set_setting("snooze:e1", &until.to_rfc3339()).unwrap();

        let applied = consume_snooze_rows(&db, now).unwrap();
        assert_eq!(applied.len(), 1);
        let (key, u) = &applied[0];
        // the mapping lands on the reminder dedupe key (FR-16 shape)
        assert!(key.starts_with("a1|c1|e1|") && key.ends_with("|0"), "{key}");
        assert_eq!(u, &until);
        assert_eq!(db.snooze_until(key).unwrap(), Some(until));
        // the settings row is cleared after applying
        assert!(db.setting("snooze:e1").unwrap().is_none());

        // idempotent: no row → no-op, and the applied snooze survives
        let again = consume_snooze_rows(&db, now).unwrap();
        assert!(again.is_empty());
        assert_eq!(db.snooze_until(key).unwrap(), Some(until));
    }

    /// An unapplyable row (event gone) is cleared, not re-logged forever.
    #[test]
    fn snooze_row_unknown_event_is_cleared_as_orphan() {
        let now = dt(2026, 12, 17, 12, 0);
        let db = Db::open_in_memory().unwrap();
        db.set_setting("snooze:ghost", &now.to_rfc3339()).unwrap();

        let applied = consume_snooze_rows(&db, now).unwrap();
        assert!(applied.is_empty());
        assert!(db.setting("snooze:ghost").unwrap().is_none());
    }

    /// A snoozed reminder does not fire until `until`; after it passes the
    /// row fires again and the commit consumes the snooze (single re-arm).
    #[test]
    fn snoozed_reminder_does_not_fire_until_until() {
        let now = dt(2026, 12, 17, 12, 0);
        let today = dt(2026, 12, 17, 0, 0);
        let db = db_with_event(
            "e1",
            dt(2026, 12, 17, 12, 10),
            dt(2026, 12, 17, 12, 40),
            vec![popup(10)],
        );
        let key = snooze_key_for_event(&db, "e1", now).unwrap().unwrap();
        db.set_snooze(&key, now + chrono::Duration::minutes(10))
            .unwrap();

        assert!(
            prepare(&db, &normal(now), today).unwrap().fire.is_empty(),
            "snoozed rows are gated out of the due scan"
        );

        // after `until` passes the row is due again (11 min late, in-window)
        let later = now + chrono::Duration::minutes(11);
        let clock = TickClock {
            now_wall: later,
            now_mono: 115.0,
            last_wall: now,
            last_mono: 100.0,
        };
        let p = prepare(&db, &clock, today).unwrap();
        assert_eq!(p.fire.len(), 1);
        commit(&db, &p).unwrap();
        assert!(db.snooze_until(&key).unwrap().is_none(), "single re-arm");
        // and the fired key blocks any further fire the same day
        assert!(prepare(&db, &clock, today).unwrap().fire.is_empty());
    }

    // ── firing ───────────────────────────────────────────────────────────────

    /// Popup firing produces exactly one `show_toast` call per firing row
    /// (stubbed sink); non-popup reminders never display; a failing sink
    /// does not panic `present` (best-effort contract).
    #[test]
    fn popup_firing_produces_show_toast_calls() {
        let now = dt(2026, 12, 17, 12, 0);
        let today = dt(2026, 12, 17, 0, 0);
        let start = dt(2026, 12, 17, 12, 10);
        let end = dt(2026, 12, 17, 12, 40);

        let popup_db = db_with_event("e1", start, end, vec![popup(10)]);
        let p = prepare(&popup_db, &normal(now), today).unwrap();
        assert_eq!(p.fire.len(), 1);

        let sink = RecordingSink::new();
        present(&sink, &p, "en");
        let calls = sink.calls.lock().unwrap();
        assert_eq!(calls.len(), 1, "one display per firing row");
        assert_eq!(calls[0], ("e1".to_string(), "en".to_string()));
        drop(calls);

        // a non-popup reminder is never displayed by the host
        let email_db = db_with_event(
            "e2",
            start,
            end,
            vec![Reminder {
                method: ReminderMethod::Email,
                amount: 10,
                unit: ReminderUnit::Minute,
            }],
        );
        let p2 = prepare(&email_db, &normal(now), today).unwrap();
        assert!(p2.fire.is_empty());
        let sink2 = RecordingSink::new();
        present(&sink2, &p2, "en");
        assert!(sink2.calls.lock().unwrap().is_empty());

        // a failing sink: `present` logs and continues, never panics
        let sink3 = RecordingSink::failing();
        present(&sink3, &p, "de");
        assert_eq!(sink3.calls.lock().unwrap().len(), 1);
    }

    /// The commit marks the fired key: the next tick the same day does not
    /// re-fire (restart-safe same-day dedup).
    #[test]
    fn fired_key_blocks_a_second_tick_same_day() {
        let now = dt(2026, 12, 17, 12, 0);
        let today = dt(2026, 12, 17, 0, 0);
        let db = db_with_event(
            "e1",
            dt(2026, 12, 17, 12, 10),
            dt(2026, 12, 17, 12, 40),
            vec![popup(10)],
        );
        let p = prepare(&db, &normal(now), today).unwrap();
        assert_eq!(p.fire.len(), 1);
        commit(&db, &p).unwrap();
        assert!(db.is_reminder_fired(&p.fire[0].0.dedupe_key).unwrap());
        assert!(prepare(&db, &normal(now), today).unwrap().fire.is_empty());
    }

    /// The spec mirrors `commands::toast_spec_for_event`: no conference +
    /// location → `GoToLocation`, lead vs in-progress by the tick's `now`.
    #[test]
    fn toast_spec_mirrors_the_command_path() {
        let now = dt(2026, 12, 17, 12, 0);
        let lead = event_row("e1", dt(2026, 12, 17, 12, 10), dt(2026, 12, 17, 12, 40), vec![]);
        let spec = toast_spec_for_event(&lead, now);
        assert_eq!(spec.event_id, "e1");
        assert_eq!(spec.event_summary, "Ee1");
        assert!(matches!(spec.state, ReminderState::Lead));
        assert!(matches!(
            spec.action,
            gcalendar_native::toast::ToastAction::GoToLocation
        ));

        let ongoing = event_row("e2", dt(2026, 12, 17, 11, 0), dt(2026, 12, 17, 12, 40), vec![]);
        assert!(matches!(
            toast_spec_for_event(&ongoing, now).state,
            ReminderState::InProgress
        ));
    }

    /// `Conference` is part of the event shape used by the spec mirror —
    /// keep the import honest (a conference turns the action into `Join`).
    #[test]
    fn conference_event_spec_uses_the_join_action() {
        let mut ev = event_row("e3", dt(2026, 12, 17, 12, 10), dt(2026, 12, 17, 12, 40), vec![]);
        ev.conferences = vec![Conference {
            name: "Meet".into(),
            entry_point: "https://meet.google.com/abc-defg".into(),
        }];
        let spec = toast_spec_for_event(&ev, dt(2026, 12, 17, 12, 0));
        assert!(matches!(
            spec.action,
            gcalendar_native::toast::ToastAction::Join(_)
        ));
    }
}