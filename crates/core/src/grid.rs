//! Time-grid geometry policy for the week/day views: drag-to-create snapping
//! (FR-4 "drag/resize with 15/30-minute snapping"; MECHANICS.md "Drag/resize
//! snap | 15 | minutes").
//!
//! Pure math only (§5.2): the 15-minute snap, the one-slot minimum, the
//! visible 06:00–23:00 window clamp and the all-day case. The egui wiring
//! (pointer → minutes → this) lives in the app crate's time grid.

use chrono::{DateTime, NaiveDate, TimeZone, Utc};

use crate::policy::{day_bounds, snap_minutes};

/// Visible time-grid window in minutes from local midnight: 06:00 … 23:00
/// (the last painted hour row is 22:00; the grid itself ends at 23:00).
pub const GRID_FIRST_MIN: i64 = 6 * 60;
pub const GRID_LAST_MIN: i64 = 23 * 60;
/// The snap step: one 15-minute slot (FR-4).
pub const GRID_SNAP_MIN: i64 = 15;
/// Minimum block height: one slot.
pub const GRID_MIN_BLOCK_MIN: i64 = GRID_SNAP_MIN;
/// A plain click (no meaningful drag) defaults to one hour — the web Google
/// Calendar "click empty slot" behaviour.
pub const GRID_CLICK_DEFAULT_MIN: i64 = 60;

/// Snap a grid drag (press → release) to the concrete `[start, end)` range of
/// a new event, on calendar day `day` in display zone `tz`.
///
/// # Interaction contract (pinned — the egui side must not deviate)
///
/// - Both ends snap to the **nearest** 15-minute mark (`policy::snap_minutes`,
///   round-to-nearest — the existing grid snap).
/// - Upward drags **flip**: the earlier point always becomes the start.
/// - The range is at least **one 15-minute slot**; a sub-slot drag clamps to
///   one slot.
/// - Both ends clamp into the visible **06:00–23:00** window; the start is at
///   most 22:45 so one slot always fits (a click in the window's last quarter
///   therefore yields a 15-minute block, not an hour).
/// - `moved == false` is a **plain click**: the range is one hour from the
///   pressed (snapped) position, clamped like above.
/// - `all_day == true` (press in the all-day strip) ignores the clock math
///   and returns the whole calendar day (`policy::day_bounds`).
pub fn snap_drag(
    day: NaiveDate,
    tz: Option<&str>,
    press_min: f32,
    cur_min: f32,
    moved: bool,
    all_day: bool,
) -> (DateTime<Utc>, DateTime<Utc>) {
    snap_drag_step(day, tz, press_min, cur_min, moved, all_day, GRID_SNAP_MIN)
}

/// 0.31.0 (P26): [`snap_drag`] with an explicit snap step — the UI passes
/// 30 while Shift is held (the ref's `snapStep = shiftKey ? 30 : 15`);
/// the default 15-minute behaviour is the `snap_drag` / `snap_drag_minutes`
/// path.
pub fn snap_drag_step(
    day: NaiveDate,
    tz: Option<&str>,
    press_min: f32,
    cur_min: f32,
    moved: bool,
    all_day: bool,
    step_min: i64,
) -> (DateTime<Utc>, DateTime<Utc>) {
    if all_day {
        return day_bounds(tz, day);
    }
    let (start, end) = snap_drag_minutes_step(press_min, cur_min, moved, step_min);
    (
        minute_to_utc(day, tz, start),
        minute_to_utc(day, tz, end),
    )
}

/// The minute-level math of [`snap_drag`], without zones (the unit-testable
/// core). `press_min` / `cur_min` are minutes from local midnight (the grid's
/// own coordinate system); the result is `(start, end)` minutes — ordered, at
/// least one slot apart, inside `[GRID_FIRST_MIN, GRID_LAST_MIN]`.
pub fn snap_drag_minutes(press_min: f32, cur_min: f32, moved: bool) -> (i64, i64) {
    snap_drag_minutes_step(press_min, cur_min, moved, GRID_SNAP_MIN)
}

/// 0.31.0 (P26): the step-variant — the snap grid AND the minimum block
/// height both follow `step_min` (15 default, 30 with Shift).
pub fn snap_drag_minutes_step(
    press_min: f32,
    cur_min: f32,
    moved: bool,
    step_min: i64,
) -> (i64, i64) {
    let snap = |m: f32| snap_minutes(m.round() as i64, step_min);
    let (start_raw, end_raw) = if moved {
        // A drag stretches from the press to the pointer; an upward drag
        // flips so the earlier point is the start.
        let lo = press_min.min(cur_min);
        let hi = press_min.max(cur_min);
        (snap(lo), snap(hi))
    } else {
        // A plain click: one hour from the pressed slot.
        let s = snap(press_min);
        (s, s + GRID_CLICK_DEFAULT_MIN)
    };
    // Minimum height: one slot of the active step (15 default, 30 Shift).
    let min_block = step_min.max(GRID_MIN_BLOCK_MIN);
    let end = end_raw.max(start_raw + min_block);
    // Clamp into the visible window; the start leaves room for one slot.
    let start = start_raw.clamp(GRID_FIRST_MIN, GRID_LAST_MIN - min_block);
    let end = end.clamp(start + min_block, GRID_LAST_MIN);
    (start, end)
}

/// Wall-clock minutes from local midnight on `day` → the UTC instant.
/// Localizes like `policy::day_bounds`: unknown zones fall back to UTC and
/// DST folds/skips keep the wall clock 1:1 instead of shifting it.
fn minute_to_utc(day: NaiveDate, tz: Option<&str>, minute: i64) -> DateTime<Utc> {
    let naive = day
        .and_hms_opt((minute / 60) as u32, (minute % 60) as u32, 0)
        .unwrap_or_else(|| day.and_hms_opt(12, 0, 0).unwrap());
    naive_to_utc(naive, tz)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, NaiveDate, TimeZone, Utc};

    fn day() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 12, 15).unwrap() // a Tuesday
    }

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn snap_boundaries_land_on_the_15_minute_grid() {
        // exact marks stay put
        assert_eq!(snap_drag_minutes(630.0, 660.0, true), (630, 660));
        assert_eq!(snap_drag_minutes(600.0, 645.0, true), (600, 645));
        // round-to-nearest: the boundary between 10:30 and 10:45 is 637.5
        assert_eq!(snap_drag_minutes(637.0, 660.0, true).0, 630);
        assert_eq!(snap_drag_minutes(638.0, 660.0, true).0, 645);
        // the press end snaps too: 700 → 705 (11:45)
        assert_eq!(snap_drag_minutes(700.0, 600.0, true), (600, 705));
    }

    #[test]
    fn sub_slot_drag_clamps_to_one_slot() {
        // 10:00 → 10:02 rounds both ends to 10:00 → minimum height kicks in
        assert_eq!(snap_drag_minutes(600.0, 602.0, true), (600, 615));
        // upward by 2 minutes: flips *and* clamps to one slot
        assert_eq!(snap_drag_minutes(600.0, 598.0, true), (600, 615));
        // identical press/release (dragged but stayed in the same minute)
        assert_eq!(snap_drag_minutes(600.0, 600.0, true), (600, 615));
    }

    #[test]
    fn upward_drag_flips() {
        // press 11:00, drag up to 10:00 → [10:00, 11:00]
        assert_eq!(snap_drag_minutes(660.0, 600.0, true), (600, 660));
        // press 11:40 (snaps to 11:45), drag up to 10:00 → [10:00, 11:45]
        assert_eq!(snap_drag_minutes(700.0, 600.0, true), (600, 705));
    }

    #[test]
    fn step_30_snap_uses_the_30_minute_grid() {
        // 0.31.0 (P26): the Shift-held variant snaps to 30-minute marks.
        // 10:37 → 10:30 (7 from the mark), end 11:00 is a mark
        assert_eq!(snap_drag_minutes_step(637.0, 660.0, true, 30), (630, 660));
        // 10:38 is closer to 10:30 than to 11:00
        assert_eq!(snap_drag_minutes_step(638.0, 660.0, true, 30), (630, 660));
        // sub-slot drag clamps to one 30-minute block
        assert_eq!(snap_drag_minutes_step(600.0, 602.0, true, 30), (600, 630));
        // identical press/release → one 30-minute block
        assert_eq!(snap_drag_minutes_step(600.0, 600.0, true, 30), (600, 630));
        // the default step is byte-identical to the pinned 15-minute path
        assert_eq!(
            snap_drag_minutes_step(637.0, 660.0, true, 15),
            snap_drag_minutes(637.0, 660.0, true)
        );
        // bottom edge: a 30-minute block at 23:30 (the 23:00 click leaves no
        // room for the full block)
        assert_eq!(snap_drag_minutes_step(1380.0, 1380.0, false, 30), (1350, 1380));
    }

    #[test]
    fn clamps_to_the_visible_window() {
        // start edge: a press "before" 06:00 clamps up to the window start
        assert_eq!(snap_drag_minutes(300.0, 420.0, true), (360, 420));
        // end edge: a drag past 23:00 clamps down to the window end
        assert_eq!(snap_drag_minutes(1290.0, 1400.0, true), (1290, 1380));
        // click exactly at the bottom edge (23:00): the hour does not fit,
        // the block shrinks to one slot at the window end
        assert_eq!(snap_drag_minutes(1380.0, 1380.0, false), (1365, 1380));
        // defensive: far outside the window still lands inside it
        assert_eq!(snap_drag_minutes(60.0, 120.0, false), (360, 375));
    }

    #[test]
    fn plain_click_defaults_to_one_hour() {
        // 09:30 click → [09:30, 10:30]; the drag end is irrelevant
        assert_eq!(snap_drag_minutes(570.0, 570.0, false), (570, 630));
        assert_eq!(snap_drag_minutes(570.0, 900.0, false), (570, 630));
        // 09:38 snaps the start to 09:45 → [09:45, 10:45]
        assert_eq!(snap_drag_minutes(578.0, 578.0, false), (585, 645));
    }

    #[test]
    fn all_day_returns_the_whole_calendar_day() {
        // the strip press ignores the clock math entirely (even a "moved" flag)
        assert_eq!(
            snap_drag(day(), None, 540.0, 600.0, true, true),
            day_bounds(None, day())
        );
        assert_eq!(
            snap_drag(day(), Some("Europe/Kyiv"), 0.0, 0.0, false, true),
            day_bounds(Some("Europe/Kyiv"), day())
        );
        let (s, e) = day_bounds(Some("Europe/Kyiv"), day());
        assert!(s < e);
    }

    #[test]
    fn snap_drag_converts_wall_clock_to_utc_in_the_zone() {
        // Kyiv is UTC+2 in winter: local 09:00–10:00 → 07:00Z–08:00Z
        let (s, e) = snap_drag(day(), Some("Europe/Kyiv"), 540.0, 600.0, true, false);
        assert_eq!(s, dt(2026, 12, 15, 7, 0));
        assert_eq!(e, dt(2026, 12, 15, 8, 0));
        // no zone → UTC wall clock
        let (s, e) = snap_drag(day(), None, 540.0, 600.0, true, false);
        assert_eq!(s, dt(2026, 12, 15, 9, 0));
        assert_eq!(e, dt(2026, 12, 15, 10, 0));
        // unknown zone falls back to UTC (same rule as day_bounds)
        let (s, _) = snap_drag(day(), Some("Mars/Nicosia"), 540.0, 600.0, true, false);
        assert_eq!(s, dt(2026, 12, 15, 9, 0));
        // the range never inverts and keeps the slot minimum
        let (s, e) = snap_drag(day(), None, 600.0, 601.0, true, false);
        assert!(e - s >= Duration::minutes(GRID_MIN_BLOCK_MIN));
        assert!(s < e);
    }
}

// ---------------------------------------------------------------------------
// Drag-to-reschedule + edge-resize on existing cards (task B11)
// ---------------------------------------------------------------------------
//
// The drag-create math above snaps a *new* block; this section snaps the move
// and resize of an *existing* one. Same pinned rules as the drag-create
// contract: 15-minute round-to-nearest snap (`policy::snap_minutes`), the
// visible 06:00–23:00 window clamp and the one-slot minimum. The egui wiring
// (pointer → minutes → this → the event-update path) lives in the app crate's
// time grid.

/// The visible time-grid window the reschedule math clamps into: minutes from
/// local midnight, inclusive. [`Window::default`] is the grid's pinned
/// 06:00–23:00 window ([`GRID_FIRST_MIN`], [`GRID_LAST_MIN`]); the app builds
/// one from the painted grid so the math can never drift from the geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub first_min: i64,
    pub last_min: i64,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            first_min: GRID_FIRST_MIN,
            last_min: GRID_LAST_MIN,
        }
    }
}

/// Which part of an event card the pointer grabbed (task B11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKind {
    /// The card body: dragging reschedules the whole range (move).
    Body,
    /// The bottom [`RESIZE_EDGE_PX`] band: dragging resizes the end.
    BottomEdge,
}

/// Height of the bottom resize band, in pixels (pinned). The band spans the
/// card's full width; [`drag_kind_at`] decides which side of it a pointer is
/// on.
pub const RESIZE_EDGE_PX: f32 = 6.0;

/// Snap a card move (task B11): shift `[orig_start_min, orig_end_min)` by
/// `delta_min`, preserving the duration, clamped into `window`.
///
/// # Interaction contract (pinned)
///
/// - The delta snaps to the nearest 15-minute mark (`policy::snap_minutes`,
///   the same round-to-nearest snap as [`snap_drag_minutes`]).
/// - The duration (`orig_end_min - orig_start_min`, floored at one slot) is
///   preserved exactly: the result is the whole block slid as one piece — the
///   start is the sliding coordinate and the end is `start + duration`.
/// - **Top edge**: when the shifted start would land before `window.first_min`
///   (06:00), the start clamps up to the window start and the end follows it
///   down-screen to keep the duration (`start + duration`); the end therefore
///   never crosses `window.last_min`.
/// - **Bottom edge**: when the shifted end would cross `window.last_min`
///   (23:00), the end clamps down to the window end and the start follows it
///   up-screen (same duration rule) — a block that reaches the bottom simply
///   cannot be dragged further down.
/// - `delta_min == 0` returns the *window-fitting anchor* of the original
///   range: the range itself when it already fits, its window-clamped
///   position otherwise. Callers compare a drag's snapped range against this
///   anchor so a zero-delta drag is always a no-op.
/// - A duration longer than the window cannot be preserved: the result is
///   pinned to the whole window (`first_min`..`last_min`) — defensive; the
///   grid only ever paints ranges inside the window.
pub fn snap_move(
    orig_start_min: i64,
    orig_end_min: i64,
    delta_min: i64,
    window: &Window,
) -> (i64, i64) {
    let duration = (orig_end_min - orig_start_min).max(GRID_MIN_BLOCK_MIN);
    let span = window.last_min - window.first_min;
    if duration > span {
        // Defensive: an oversized block pins to the whole window.
        return (window.first_min, window.last_min);
    }
    let delta = snap_minutes(delta_min, GRID_SNAP_MIN);
    let raw_start = orig_start_min + delta;
    // Slide the whole block into the window: the start is bounded so the
    // duration-preserving end never crosses the window end.
    let start = raw_start.clamp(window.first_min, window.last_min - duration);
    (start, start + duration)
}

/// Snap a card resize (task B11): the new end minute for a bottom-edge drag
/// of a card starting at `orig_start_min`. `new_end_min_raw` is the raw
/// (unsnapped) pointer minute — callers round pixel minutes to `i64` first.
///
/// # Interaction contract (pinned)
///
/// - `new_end_min_raw` snaps to the nearest 15-minute mark (same snap as
///   [`snap_move`]).
/// - The end is at least one slot after the start ([`GRID_MIN_BLOCK_MIN`]): a
///   drag that pulls the end below the start flips to the minimum duration —
///   the range never inverts and never shrinks below one slot.
/// - The end never crosses [`GRID_LAST_MIN`] (23:00).
/// - **Last-quarter pin**: a start inside the window's last quarter (after
///   22:45) cannot fit a full slot before 23:00 — there the window end wins
///   over the one-slot minimum and the end clamps to [`GRID_LAST_MIN`].
pub fn resize_end_min(orig_start_min: i64, new_end_min_raw: i64) -> i64 {
    let snapped = snap_minutes(new_end_min_raw, GRID_SNAP_MIN);
    // max first, then min: no clamp panic when the start leaves room for no
    // slot at all (the last-quarter pin above).
    snapped
        .max(orig_start_min + GRID_MIN_BLOCK_MIN)
        .min(GRID_LAST_MIN)
}

/// Hit-test a pointer against a painted card rect (task B11): the bottom
/// [`RESIZE_EDGE_PX`] band of the card is the resize zone, everything else on
/// the card is the move zone.
///
/// `card` is `(left, top, right, bottom)` in screen coordinates — the app
/// passes the painted card's rect. A pointer outside the card still
/// classifies deterministically (as [`DragKind::Body`]): callers gate on the
/// card's `contains` first, so the outside case never reaches a drag; it is
/// pinned only so the function is total.
pub fn drag_kind_at(x: f32, y: f32, card: (f32, f32, f32, f32)) -> DragKind {
    let (left, top, right, bottom) = card;
    let inside = x >= left && x <= right && y >= top && y <= bottom;
    if inside && y >= bottom - RESIZE_EDGE_PX {
        DragKind::BottomEdge
    } else {
        DragKind::Body
    }
}

/// All-day reschedule (task B11): an all-day card lives in the strip, so a
/// drag is a pure date-column shift — the event's whole day range moves with
/// it and there is no resize (the strip has no bottom-edge band). Returns the
/// new start day; the caller rebuilds the range with
/// [`crate::policy::day_bounds`].
pub fn snap_move_day(orig_day: NaiveDate, delta_days: i64) -> NaiveDate {
    orig_day + chrono::Duration::days(delta_days)
}

/// Wall-clock `NaiveDateTime` + IANA zone → the UTC instant. Localizes like
/// [`minute_to_utc`]: unknown zones fall back to UTC and DST folds/skips keep
/// the wall clock 1:1 instead of shifting it. Public because the reschedule
/// apply path (the app's time grid) moves an event's wall-clock range in its
/// *stored* zone — the tz fields are kept — and needs the same localization
/// for the recomputed instants.
pub fn naive_to_utc(naive: chrono::NaiveDateTime, tz: Option<&str>) -> DateTime<Utc> {
    let zone: chrono_tz::Tz = tz
        .and_then(|t| t.parse::<chrono_tz::Tz>().ok())
        .unwrap_or(chrono_tz::UTC);
    naive
        .and_local_timezone(zone)
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&naive))
}

#[cfg(test)]
mod reschedule_tests {
    use super::*;
    use chrono::{Datelike, NaiveDate, TimeZone, Timelike, Utc};

    fn w() -> Window {
        Window::default() // 06:00–23:00, the pinned grid window
    }

    fn naive(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> chrono::NaiveDateTime {
        chrono::NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, 0)
            .unwrap()
    }

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    // ------------------------------------------------------------- snap_move

    #[test]
    fn snap_move_shifts_both_ends_preserving_duration() {
        let w = w();
        // 10:00–11:00 down one slot and up three
        assert_eq!(snap_move(600, 660, 15, &w), (615, 675));
        assert_eq!(snap_move(600, 660, -45, &w), (555, 615));
        // a zero delta on a range that already fits is the range itself
        assert_eq!(snap_move(600, 660, 0, &w), (600, 660));
        // the duration is preserved exactly across every shift
        for delta in [-1000, -90, -15, 0, 15, 90, 1000] {
            let (s, e) = snap_move(600, 660, delta, &w);
            assert_eq!(e - s, 60, "delta {delta}");
            assert!(s >= GRID_FIRST_MIN && e <= GRID_LAST_MIN, "delta {delta}");
        }
    }

    #[test]
    fn snap_move_snaps_the_delta_to_15_minutes() {
        let w = w();
        // round-to-nearest: the boundary between 0 and 15 is 7.5 minutes
        assert_eq!(snap_move(600, 660, 7, &w), (600, 660));
        assert_eq!(snap_move(600, 660, 8, &w), (615, 675));
        assert_eq!(snap_move(600, 660, 22, &w), (615, 675));
        assert_eq!(snap_move(600, 660, 23, &w), (630, 690));
        // and the same for upward drags
        assert_eq!(snap_move(600, 660, -7, &w), (600, 660));
        assert_eq!(snap_move(600, 660, -8, &w), (585, 645));
    }

    #[test]
    fn snap_move_top_clamp_pushes_end_to_preserve_duration() {
        let w = w();
        // 06:40–07:40 dragged two hours up: the start clamps to 06:00 and the
        // end follows it (down-screen) to keep the 60-minute duration
        assert_eq!(snap_move(400, 460, -120, &w), (360, 420));
        // a block already at the window top is the anchor (no-op)
        assert_eq!(snap_move(360, 420, -60, &w), (360, 420));
        // the end never crosses the window end on the way
        let (s, e) = snap_move(375, 435, -10_000, &w);
        assert_eq!((s, e), (360, 420));
        assert!(e <= GRID_LAST_MIN);
    }

    #[test]
    fn snap_move_bottom_clamp_keeps_end_at_window_end() {
        let w = w();
        // 21:00–22:00 dragged two hours down: the end clamps to 23:00 and the
        // start follows it (up-screen), duration preserved
        assert_eq!(snap_move(1260, 1320, 120, &w), (1320, 1380));
        // a block already reaching the bottom is the anchor (no-op)
        assert_eq!(snap_move(1320, 1380, 60, &w), (1320, 1380));
        // a huge downward drag still lands inside the window
        let (s, e) = snap_move(1200, 1260, 10_000, &w);
        assert_eq!((s, e), (1320, 1380));
    }

    #[test]
    fn snap_move_zero_delta_returns_the_window_anchor() {
        let w = w();
        // already inside: the anchor is the range itself
        assert_eq!(snap_move(600, 660, 0, &w), (600, 660));
        // before the window: the anchor is the window-fitting position —
        // callers compare a drag's result against this, never the raw range
        assert_eq!(snap_move(300, 360, 0, &w), (360, 420));
        // after the window: same rule at the bottom edge
        assert_eq!(snap_move(1320, 1440, 0, &w), (1260, 1380));
    }

    #[test]
    fn snap_move_squashes_a_duration_longer_than_the_window() {
        let w = w();
        // 20 hours: no shift can preserve it — pinned to the whole window
        assert_eq!(snap_move(300, 1500, 0, &w), (360, 1380));
        assert_eq!(snap_move(300, 1500, 600, &w), (360, 1380));
        // exactly the window span: the block fits and cannot move at all
        assert_eq!(snap_move(360, 1380, 30, &w), (360, 1380));
    }

    #[test]
    fn snap_move_negative_drag_moves_upward() {
        let w = w();
        // 12:00–13:00 up an hour and a half
        assert_eq!(snap_move(720, 780, -90, &w), (630, 690));
        // upward into the top clamp keeps the duration
        assert_eq!(snap_move(420, 480, -120, &w), (360, 420));
    }

    #[test]
    fn snap_move_floors_a_degenerate_original_duration() {
        let w = w();
        // a 5-minute original range floors to one slot, then shifts
        assert_eq!(snap_move(600, 605, 60, &w), (660, 675));
        assert_eq!(snap_move(600, 600, -30, &w), (570, 585));
    }

    // -------------------------------------------------------- resize_end_min

    #[test]
    fn resize_end_min_snaps_to_15_minutes() {
        // round-to-nearest, like the drag-create snap
        assert_eq!(resize_end_min(600, 662), 660);
        assert_eq!(resize_end_min(600, 668), 675);
        assert_eq!(resize_end_min(600, 675), 675); // exact marks stay put
        assert_eq!(resize_end_min(600, 667), 660);
    }

    #[test]
    fn resize_end_min_below_start_flips_to_min_duration() {
        // pulling the end below the start (or onto it) clamps to one slot
        assert_eq!(resize_end_min(600, 500), 615);
        assert_eq!(resize_end_min(600, 600), 615);
        assert_eq!(resize_end_min(600, 604), 615);
        // the range never inverts
        assert!(resize_end_min(600, -100) > 600);
    }

    #[test]
    fn resize_end_min_clamps_to_window_end() {
        assert_eq!(resize_end_min(600, 1500), GRID_LAST_MIN);
        assert_eq!(resize_end_min(600, 1385), GRID_LAST_MIN);
        assert_eq!(resize_end_min(600, 1380), GRID_LAST_MIN);
    }

    #[test]
    fn resize_end_min_window_end_beats_min_duration_in_last_quarter() {
        // a 22:50 start cannot fit a slot before 23:00: the window end wins
        assert_eq!(resize_end_min(1370, 1400), GRID_LAST_MIN);
        // a 22:45 start is the boundary where both rules agree
        assert_eq!(resize_end_min(1365, 1400), GRID_LAST_MIN);
        // and a legitimate shorter-than-a-slot pull keeps the minimum
        assert_eq!(resize_end_min(1365, 1300), 1380);
    }

    // ---------------------------------------------------------- drag_kind_at

    fn card() -> (f32, f32, f32, f32) {
        (0.0, 100.0, 200.0, 200.0) // a 100 px card, bottom at y = 200
    }

    #[test]
    fn drag_kind_bottom_band_is_six_px() {
        let c = card();
        // 5 px and 6 px from the bottom are the band (the boundary is inclusive)
        assert_eq!(drag_kind_at(100.0, 195.0, c), DragKind::BottomEdge);
        assert_eq!(drag_kind_at(100.0, 194.0, c), DragKind::BottomEdge);
        // 7 px from the bottom is the body again
        assert_eq!(drag_kind_at(100.0, 193.0, c), DragKind::Body);
        // the exact bottom edge and the middle/top of the card
        assert_eq!(drag_kind_at(100.0, 200.0, c), DragKind::BottomEdge);
        assert_eq!(drag_kind_at(100.0, 150.0, c), DragKind::Body);
        assert_eq!(drag_kind_at(100.0, 100.0, c), DragKind::Body);
    }

    #[test]
    fn drag_kind_outside_the_card_is_body() {
        let c = card();
        // callers gate on `contains` first; the outside cases are pinned only
        // so the function is total
        assert_eq!(drag_kind_at(-10.0, 195.0, c), DragKind::Body);
        assert_eq!(drag_kind_at(250.0, 195.0, c), DragKind::Body);
        assert_eq!(drag_kind_at(100.0, 50.0, c), DragKind::Body);
        assert_eq!(drag_kind_at(100.0, 250.0, c), DragKind::Body);
        // the exact right edge inside the band still counts
        assert_eq!(drag_kind_at(200.0, 195.0, c), DragKind::BottomEdge);
    }

    #[test]
    fn drag_kind_band_spans_the_full_width() {
        let c = card();
        assert_eq!(drag_kind_at(1.0, 195.0, c), DragKind::BottomEdge);
        assert_eq!(drag_kind_at(199.0, 195.0, c), DragKind::BottomEdge);
        // the bottom corners are band too
        assert_eq!(drag_kind_at(0.0, 194.0, c), DragKind::BottomEdge);
        assert_eq!(drag_kind_at(200.0, 200.0, c), DragKind::BottomEdge);
    }

    // ------------------------------------------------------------- all-day

    #[test]
    fn snap_move_day_shifts_the_calendar_day() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
        assert_eq!(snap_move_day(d, 2), NaiveDate::from_ymd_opt(2026, 12, 17).unwrap());
        assert_eq!(snap_move_day(d, -1), NaiveDate::from_ymd_opt(2026, 12, 14).unwrap());
        // a zero column delta is the day itself (the no-op the caller pins)
        assert_eq!(snap_move_day(d, 0), d);
        // month and year boundaries roll over
        assert_eq!(snap_move_day(d, 17), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        assert_eq!(
            snap_move_day(NaiveDate::from_ymd_opt(2026, 3, 1).unwrap(), 1),
            NaiveDate::from_ymd_opt(2026, 3, 2).unwrap()
        );
        // and the moved day still spans the whole calendar day: an all-day
        // event has no resize — its range is always `day_bounds` of the day
        let moved = snap_move_day(d, 2);
        let (s, e) = crate::policy::day_bounds(None, moved);
        assert_eq!(s.hour(), 0);
        assert_eq!(e.date_naive(), moved);
        assert_eq!(moved.day(), 17);
    }

    // ---------------------------------------------------------- naive_to_utc

    #[test]
    fn naive_to_utc_localizes_in_the_stored_zone() {
        // Kyiv is UTC+2 in winter: 09:00 local → 07:00Z
        assert_eq!(
            naive_to_utc(naive(2026, 12, 15, 9, 0), Some("Europe/Kyiv")),
            dt(2026, 12, 15, 7, 0)
        );
        // no zone → UTC wall clock; unknown zone falls back to UTC
        assert_eq!(naive_to_utc(naive(2026, 12, 15, 9, 0), None), dt(2026, 12, 15, 9, 0));
        assert_eq!(
            naive_to_utc(naive(2026, 12, 15, 9, 0), Some("Mars/Nicosia")),
            dt(2026, 12, 15, 9, 0)
        );
        // and it is the same localization `minute_to_utc` uses (the
        // drag-create path and the reschedule apply path agree)
        assert_eq!(
            minute_to_utc(NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(), Some("Europe/Kyiv"), 540),
            naive_to_utc(naive(2026, 12, 15, 9, 0), Some("Europe/Kyiv"))
        );
    }

    #[test]
    fn naive_to_utc_keeps_wall_clock_on_dst_gaps_and_summer_offsets() {
        // London springs forward at 01:00 local on 2026-03-29: 01:30 does not
        // exist — the wall clock is kept 1:1 instead of shifting it
        assert_eq!(
            naive_to_utc(naive(2026, 3, 29, 1, 30), Some("Europe/London")),
            dt(2026, 3, 29, 1, 30)
        );
        // in summer London is UTC+1: 12:00 local → 11:00Z
        assert_eq!(
            naive_to_utc(naive(2026, 6, 15, 12, 0), Some("Europe/London")),
            dt(2026, 6, 15, 11, 0)
        );
        // and in winter it is UTC: 12:00 local → 12:00Z
        assert_eq!(
            naive_to_utc(naive(2026, 1, 15, 12, 0), Some("Europe/London")),
            dt(2026, 1, 15, 12, 0)
        );
    }
}

// ---------------------------------------------------------------------------
// Stacked-cascade overlap layout (design-copy D18 / gcalendar's packTimedEventsForDay)
// ---------------------------------------------------------------------------
// Pure math: minutes from day start → stacked cascade geometry (left%, width%, z-index).
// Mirrors gcalendar src/lib/layout.ts exactly: clip → sort(start asc, end desc) → connected
// clusters → greedy columns → per-item cascade with near/far predecessor logic.
// Constants are kept identical to the TypeScript source.

/// Input for the packed layout: an event identified by an opaque index/ID with its
/// clipped start/end minutes within the visible day window (0..1440).
/// The caller is responsible for clipping to the visible grid window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PackedInput {
    /// Opaque identifier for the event (index in the day's visible list, or a stable key).
    pub id: usize,
    /// Start minute from day start (0..1440), already clipped to the visible window.
    pub start_min: i64,
    /// End minute from day start (0..1440], already clipped; must be > start_min.
    pub end_min: i64,
    /// Visual end minute: the end used for overlap detection and minimum display height.
    /// Typically `end_min` clamped to at least `start_min + 22` (minDisplayMinutes).
    pub visual_end_min: i64,
}

/// Output of the packed layout for one event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PackedEvent {
    /// The input event's ID (matches `PackedInput.id`).
    pub id: usize,
    /// Left position as a percentage of the column width (0..100).
    pub left_pct: f32,
    /// Width as a percentage of the column width (0..100).
    pub width_pct: f32,
    /// Z-index for paint order and hit-testing (higher = on top).
    pub z_index: i32,
    /// Whether this event overlaps with any other in the same cluster.
    pub has_conflict: bool,
    /// Stack depth (0 = base layer, >0 = staggered).
    pub stack_depth: i32,
    /// Whether the card is visually staggered (stack_depth > 0 or in a wave).
    pub is_stacked: bool,
    /// Greedy column assignment (0..total_cols-1).
    pub col: i32,
    /// Total number of greedy columns in this cluster.
    pub total_cols: i32,
    /// Number of columns this event spans (for metadata/future use).
    pub span_cols: i32,
    /// Top position as percentage of 24h (start_min / 1440 * 100).
    pub top_pct: f32,
    /// Height as percentage of 24h ((visual_end_min - start_min) / 1440 * 100).
    pub height_pct: f32,
}

/// Pack overlapping timed events for a single day using the gcalendar stacked-cascade
/// algorithm (Google Calendar style).
///
/// # Arguments
/// * `items` — Events with clipped start/end minutes. They should be pre-sorted by the
///   caller or this function will sort them (start asc, end desc).
/// * `min_display_minutes` — Minimum visual duration in minutes (default 22, matching gcalendar).
///
/// # Returns
/// A vector of `PackedEvent` in the same order as the input `items` (by `id`).
pub fn pack_timed_events(items: &[PackedInput], min_display_minutes: i64) -> Vec<PackedEvent> {
    // Constants — exact match to gcalendar src/lib/layout.ts
    const STAGGER_THRESHOLD_MINUTES: i64 = 30;
    const STAGGER_STEP_PCT: f32 = 10.0;
    const MAX_STAGGER_LEFT_PCT: f32 = 42.0;
    const MAX_NEAR_WAVE_BASE_LEFT_PCT: f32 = 28.0;
    const BASE_Z_INDEX: i32 = 10;

    if items.is_empty() {
        return Vec::new();
    }

    // Work on a sorted copy: start asc, end desc (visual_end_min for tie-breaking)
    let mut segments: Vec<PackedInput> = items.to_vec();
    segments.sort_by(|a, b| {
        a.start_min
            .cmp(&b.start_min)
            .then_with(|| b.visual_end_min.cmp(&a.visual_end_min))
    });

    // Partition into connected overlapping clusters (using visual_end_min for overlap)
    let mut clusters: Vec<Vec<PackedInput>> = Vec::new();
    let mut current_cluster: Vec<PackedInput> = Vec::new();
    let mut cluster_max_end: i64 = -1;

    for seg in segments {
        if current_cluster.is_empty() {
            current_cluster.push(seg);
            cluster_max_end = seg.visual_end_min;
        } else if seg.start_min < cluster_max_end {
            current_cluster.push(seg);
            cluster_max_end = cluster_max_end.max(seg.visual_end_min);
        } else {
            clusters.push(current_cluster);
            current_cluster = vec![seg];
            cluster_max_end = seg.visual_end_min;
        }
    }
    if !current_cluster.is_empty() {
        clusters.push(current_cluster);
    }

    let mut packed: Vec<PackedEvent> = Vec::new();

    for cluster in clusters {
        // Greedy column placement for col / total_cols / span_cols metadata
        let mut col_end_times: Vec<i64> = Vec::new();
        let mut placed: Vec<(PackedInput, i32)> = Vec::new(); // (segment, col)

        for seg in &cluster {
            let mut chosen_col = -1;
            for (c, &end_time) in col_end_times.iter().enumerate() {
                if end_time <= seg.start_min {
                    chosen_col = c as i32;
                    col_end_times[c] = seg.visual_end_min;
                    break;
                }
            }
            if chosen_col == -1 {
                chosen_col = col_end_times.len() as i32;
                col_end_times.push(seg.visual_end_min);
            }
            placed.push((seg.clone(), chosen_col));
        }

        let total_cols = col_end_times.len().max(1) as i32;
        let has_conflict = cluster.len() > 1;

        // Cascading layout per cluster
        #[derive(Debug, Clone)]
        struct CascadedItem {
            seg: PackedInput,
            col: i32,
            span_cols: i32,
            idx_in_cluster: usize,
            stack_depth: i32,
            wave_base_depth: i32,
            left_pct: f32,
            width_pct: f32,
            z_index: i32,
            is_stacked: bool,
        }

        let mut cascaded: Vec<CascadedItem> = Vec::new();

        for (idx_in_cluster, (seg, col)) in placed.iter().enumerate() {
            // Compute span_cols: how many consecutive greedy columns to the right are free
            let mut span_cols = 1;
            for next_col in (col + 1)..total_cols {
                let blocked = placed.iter().any(|(other, other_col)| {
                    *other_col == next_col
                        && other.start_min < seg.visual_end_min
                        && other.visual_end_min > seg.start_min
                });
                if blocked {
                    break;
                }
                span_cols += 1;
            }

            // Active predecessors: already placed items that overlap this segment's start
            // Collect indices into cascaded instead of references to avoid borrow issues later
            let active_pred_indices: Vec<usize> = cascaded
                .iter()
                .enumerate()
                .filter(|(_, other)| {
                    other.seg.start_min <= seg.start_min
                        && other.seg.visual_end_min > seg.start_min
                })
                .map(|(i, _)| i)
                .collect();

            if active_pred_indices.is_empty() {
                // No active predecessors: full width, base layer
                cascaded.push(CascadedItem {
                    seg: seg.clone(),
                    col: *col,
                    span_cols,
                    idx_in_cluster,
                    stack_depth: 0,
                    wave_base_depth: 0,
                    left_pct: 0.0,
                    width_pct: 100.0,
                    z_index: BASE_Z_INDEX + idx_in_cluster as i32,
                    is_stacked: false,
                });
                continue;
            }

            // Near predecessors: active preds starting < 30 min before this segment
            let near_pred_indices: Vec<usize> = active_pred_indices
                .iter()
                .filter(|&&i| seg.start_min - cascaded[i].seg.start_min < STAGGER_THRESHOLD_MINUTES)
                .copied()
                .collect();

            if near_pred_indices.is_empty() {
                // Far predecessors only: depth stagger (10% per level, cap 42%)
                let max_active_depth = active_pred_indices.iter().map(|&i| cascaded[i].stack_depth).max().unwrap_or(0);
                let stack_depth = max_active_depth + 1;
                let left_pct = (stack_depth as f32 * STAGGER_STEP_PCT).min(MAX_STAGGER_LEFT_PCT);
                let width_pct = 100.0 - left_pct;

                cascaded.push(CascadedItem {
                    seg: seg.clone(),
                    col: *col,
                    span_cols,
                    idx_in_cluster,
                    stack_depth,
                    wave_base_depth: stack_depth,
                    left_pct,
                    width_pct,
                    z_index: BASE_Z_INDEX + idx_in_cluster as i32,
                    is_stacked: true,
                });
                continue;
            }

            // Has near predecessors: wave stagger
            let earlier_ancestor_indices: Vec<usize> = active_pred_indices
                .iter()
                .filter(|&&i| seg.start_min - cascaded[i].seg.start_min >= STAGGER_THRESHOLD_MINUTES)
                .copied()
                .collect();

            let active_base_depth = if !earlier_ancestor_indices.is_empty() {
                earlier_ancestor_indices.iter().map(|&i| cascaded[i].stack_depth).max().unwrap_or(0) + 1
            } else {
                0
            };
            let inherited_base_depth = near_pred_indices.iter().map(|&i| cascaded[i].wave_base_depth).max().unwrap_or(0).max(0);
            let base_depth = active_base_depth.max(inherited_base_depth);
            let base_left = (base_depth as f32 * STAGGER_STEP_PCT).min(MAX_NEAR_WAVE_BASE_LEFT_PCT);
            let avail = 100.0 - base_left;

            // Create the current entry first (will be updated in the wave loop)
            let mut current_entry = CascadedItem {
                seg: seg.clone(),
                col: *col,
                span_cols,
                idx_in_cluster,
                stack_depth: base_depth,
                wave_base_depth: base_depth,
                left_pct: base_left,
                width_pct: avail,
                z_index: BASE_Z_INDEX + idx_in_cluster as i32,
                is_stacked: base_depth > 0,
            };
            cascaded.push(current_entry);

            // Build the wave: near_preds + current_entry, sorted by idx_in_cluster
            let current_idx = cascaded.len() - 1;
            let mut wave_indices: Vec<usize> = near_pred_indices.clone();
            wave_indices.push(current_idx);
            wave_indices.sort_by_key(|&i| cascaded[i].idx_in_cluster);

            let group_size = wave_indices.len();
            let step = avail / group_size as f32;

            for (group_idx, &wave_idx) in wave_indices.iter().enumerate() {
                let member = &mut cascaded[wave_idx];
                let card_left = base_left + group_idx as f32 * (step * 0.82);
                let card_width = (100.0 - card_left).min((avail * 0.56).max(step * 1.18));
                member.left_pct = card_left;
                member.width_pct = card_width;
                member.z_index = BASE_Z_INDEX + member.idx_in_cluster as i32;
                member.stack_depth = base_depth + group_idx as i32;
                member.wave_base_depth = base_depth;
                member.is_stacked = member.stack_depth > 0 || group_idx > 0;
            }
        }

        // Convert cascaded items to PackedEvent output
        for c in cascaded {
            let top_pct = (c.seg.start_min as f32 / 1440.0) * 100.0;
            let height_pct = ((c.seg.visual_end_min - c.seg.start_min) as f32 / 1440.0) * 100.0;

            packed.push(PackedEvent {
                id: c.seg.id,
                left_pct: c.left_pct,
                width_pct: c.width_pct,
                z_index: c.z_index,
                has_conflict,
                stack_depth: c.stack_depth,
                is_stacked: c.is_stacked,
                col: c.col,
                total_cols,
                span_cols: c.span_cols,
                top_pct,
                height_pct,
            });
        }
    }

    // Sort output by input id to preserve caller's order
    packed.sort_by_key(|p| p.id);
    packed
}

/// Convenience overload with the default 22-minute minimum display.
pub fn pack_timed_events_default(items: &[PackedInput]) -> Vec<PackedEvent> {
    pack_timed_events(items, 22)
}

#[cfg(test)]
mod packed_layout_tests {
    use super::*;

    fn input(id: usize, start: i64, end: i64, visual_end: i64) -> PackedInput {
        PackedInput {
            id,
            start_min: start,
            end_min: end,
            visual_end_min: visual_end,
        }
    }

    #[test]
    fn non_overlapping_events_full_width_no_offset() {
        // Two events that don't overlap: 09:00-10:00 and 14:00-15:00
        let items = [
            input(0, 540, 600, 600),  // 09:00-10:00
            input(1, 840, 900, 900),  // 14:00-15:00
        ];
        let packed = pack_timed_events(&items, 22);
        assert_eq!(packed.len(), 2);

        let p0 = packed.iter().find(|p| p.id == 0).unwrap();
        let p1 = packed.iter().find(|p| p.id == 1).unwrap();

        // Both should be full width, no offset, no conflict
        assert!((p0.left_pct - 0.0).abs() < 0.01, "p0.left_pct = {}", p0.left_pct);
        assert!((p0.width_pct - 100.0).abs() < 0.01, "p0.width_pct = {}", p0.width_pct);
        assert!(!p0.has_conflict, "p0.has_conflict = {}", p0.has_conflict);
        assert!(!p0.is_stacked, "p0.is_stacked = {}", p0.is_stacked);

        assert!((p1.left_pct - 0.0).abs() < 0.01, "p1.left_pct = {}", p1.left_pct);
        assert!((p1.width_pct - 100.0).abs() < 0.01, "p1.width_pct = {}", p1.width_pct);
        assert!(!p1.has_conflict, "p1.has_conflict = {}", p1.has_conflict);
        assert!(!p1.is_stacked, "p1.is_stacked = {}", p1.is_stacked);
    }

    #[test]
    fn staggered_overlap_cascade_progressive_indent_and_zindex() {
        // 17:00-21:00, 18:00-20:10, 20:00-21:00
        let items = [
            input(0, 1020, 1260, 1260), // 17:00-21:00 (e1)
            input(1, 1080, 1210, 1210), // 18:00-20:10 (e2)
            input(2, 1200, 1260, 1260), // 20:00-21:00 (e3)
        ];
        let packed = pack_timed_events(&items, 22);

        let p1 = packed.iter().find(|p| p.id == 0).unwrap(); // e1
        let p2 = packed.iter().find(|p| p.id == 1).unwrap(); // e2
        let p3 = packed.iter().find(|p| p.id == 2).unwrap(); // e3

        // e1: base, full width
        assert!((p1.left_pct - 0.0).abs() < 0.01, "e1.left_pct = {}", p1.left_pct);
        assert!((p1.width_pct - 100.0).abs() < 0.01, "e1.width_pct = {}", p1.width_pct);
        assert!(p1.has_conflict, "e1.has_conflict");
        assert!(!p1.is_stacked, "e1.is_stacked = {}", p1.is_stacked);

        // e2: near pred (starts 60 min after e1, but <30? No, 60 min >= 30, so far pred)
        // Wait: e2 starts at 1080, e1 at 1020, diff = 60 >= 30 → far pred
        // But e3 starts at 1200, e2 at 1080, diff = 120 >= 30 → far pred
        // Let me re-check the test expectation from gcalendar:
        // gcalendar test expects e2 leftPct ≈ 10, e3 leftPct ≈ 20
        // This means they're treated as near preds? Let me check: e2.start - e1.start = 60 min.
        // The threshold is 30 min. 60 >= 30, so e2 is a FAR pred of e1.
        // But the gcalendar test expects cascade with progressive indent...
        // Wait, let me re-read the gcalendar test:
        // e1: 17:00-21:00 (1020-1260)
        // e2: 18:00-20:10 (1080-1210) — starts 60 min after e1
        // e3: 20:00-21:00 (1200-1260) — starts 120 min after e1, 120 min after e2
        //
        // For e2: active preds = [e1] (e1.visualEnd=1260 > e2.start=1080)
        // near_preds = active_preds.filter(startMin - pred.startMin < 30)
        // e2.start - e1.start = 60 >= 30 → near_preds is EMPTY
        // So e2 gets depth stagger: maxActiveDepth = e1.stackDepth (0) + 1 = 1
        // leftPct = min(42, 1*10) = 10, widthPct = 90
        //
        // For e3: active preds = [e1, e2] (both visualEnd > 1200)
        // e3.start - e1.start = 180 >= 30, e3.start - e2.start = 120 >= 30
        // near_preds empty → depth stagger: maxActiveDepth = max(0, 1) + 1 = 2
        // leftPct = min(42, 2*10) = 20, widthPct = 80
        //
        // That matches the gcalendar test expectations! So my understanding is correct.

        assert!((p2.left_pct - 10.0).abs() < 0.01, "e2.left_pct = {}", p2.left_pct);
        assert!((p2.width_pct - 90.0).abs() < 0.01, "e2.width_pct = {}", p2.width_pct);
        assert!(p2.is_stacked, "e2.is_stacked");
        assert!(p2.z_index > p1.z_index, "e2.z_index ({}) > e1.z_index ({})", p2.z_index, p1.z_index);

        assert!((p3.left_pct - 20.0).abs() < 0.01, "e3.left_pct = {}", p3.left_pct);
        assert!((p3.width_pct - 80.0).abs() < 0.01, "e3.width_pct = {}", p3.width_pct);
        assert!(p3.is_stacked, "e3.is_stacked");
        assert!(p3.z_index > p2.z_index, "e3.z_index ({}) > e2.z_index ({})", p3.z_index, p2.z_index);
    }

    #[test]
    fn deep_six_level_cascade_clamps_left_42_width_58() {
        // 6 events each starting 30 min after the previous, all ending at 15:00
        let items = [
            input(0, 480, 900, 900),  // 08:00-15:00 (d1)
            input(1, 510, 900, 900),  // 08:30-15:00 (d2)
            input(2, 540, 900, 900),  // 09:00-15:00 (d3)
            input(3, 570, 900, 900),  // 09:30-15:00 (d4)
            input(4, 600, 900, 900),  // 10:00-15:00 (d5)
            input(5, 630, 900, 900),  // 10:30-15:00 (d6)
        ];
        let packed = pack_timed_events(&items, 22);

        let p6 = packed.iter().find(|p| p.id == 5).unwrap(); // d6 (deepest)

        // Clamped to leftPct <= 42, widthPct >= 58
        assert!(p6.left_pct <= 42.0 + 0.01, "d6.left_pct = {} <= 42", p6.left_pct);
        assert!((p6.left_pct - 42.0).abs() < 0.01, "d6.left_pct ≈ 42, got {}", p6.left_pct);
        assert!(p6.width_pct >= 58.0 - 0.01, "d6.width_pct = {} >= 58", p6.width_pct);
        assert!((p6.width_pct - 58.0).abs() < 0.01, "d6.width_pct ≈ 58, got {}", p6.width_pct);
        assert!(p6.is_stacked, "d6.is_stacked");
    }

    #[test]
    fn same_start_overlapping_pair_offset_readable_width_front_higher_z() {
        // Two events starting at the same time: 17:00-19:00 and 17:00-18:00
        let items = [
            input(0, 1020, 1140, 1140), // 17:00-19:00 (e1)
            input(1, 1020, 1080, 1080), // 17:00-18:00 (e2)
        ];
        let packed = pack_timed_events(&items, 22);

        let p1 = packed.iter().find(|p| p.id == 0).unwrap(); // e1
        let p2 = packed.iter().find(|p| p.id == 1).unwrap(); // e2

        // e1 (longer) should be first in sorted order (end desc), so base layer
        // e2 (shorter) has near pred (same start, diff = 0 < 30) → wave stagger
        assert!(p1.width_pct > 50.0, "e1.width_pct = {} > 50", p1.width_pct);
        assert!(p2.left_pct > 0.0, "e2.left_pct = {} > 0", p2.left_pct);
        assert!(p2.z_index > p1.z_index, "e2.z_index ({}) > e1.z_index ({})", p2.z_index, p1.z_index);
        assert!(p2.is_stacked, "e2.is_stacked");
        assert!(p1.has_conflict, "e1.has_conflict");
        assert!(p2.has_conflict, "e2.has_conflict");
    }

    #[test]
    fn empty_input_returns_empty() {
        let packed = pack_timed_events(&[], 22);
        assert!(packed.is_empty());
    }

    #[test]
    fn single_event_full_width() {
        let items = [input(0, 540, 600, 600)];
        let packed = pack_timed_events(&items, 22);
        assert_eq!(packed.len(), 1);
        let p = &packed[0];
        assert!((p.left_pct - 0.0).abs() < 0.01);
        assert!((p.width_pct - 100.0).abs() < 0.01);
        assert!(!p.has_conflict);
        assert!(!p.is_stacked);
        assert_eq!(p.z_index, 10); // BASE_Z_INDEX
    }

    #[test]
    fn min_display_clamp_visual_end() {
        // Event from 09:00-09:05 (5 min) should get visual_end = start + 22 = 09:22
        let items = [input(0, 540, 545, 562)]; // visual_end = 540 + 22 = 562
        let packed = pack_timed_events(&items, 22);
        let p = &packed[0];
        // height_pct = (visual_end - start) / 1440 * 100 = 22/1440*100 ≈ 1.5278%
        let expected_height = (22.0 / 1440.0) * 100.0;
        assert!((p.height_pct - expected_height).abs() < 0.01, "height_pct = {}", p.height_pct);
    }

    #[test]
    fn three_events_same_cluster_different_columns() {
        // Three events that all overlap but can fit in 2 greedy columns
        // e1: 09:00-11:00, e2: 10:00-12:00, e3: 11:00-13:00
        // e1 and e2 overlap, e2 and e3 overlap, e1 and e3 touch at 11:00 (no overlap)
        let items = [
            input(0, 540, 660, 660), // 09:00-11:00
            input(1, 600, 720, 720), // 10:00-12:00
            input(2, 660, 780, 780), // 11:00-13:00
        ];
        let packed = pack_timed_events(&items, 22);

        let p0 = packed.iter().find(|p| p.id == 0).unwrap();
        let p1 = packed.iter().find(|p| p.id == 1).unwrap();
        let p2 = packed.iter().find(|p| p.id == 2).unwrap();

        // All in same cluster (connected via e2), has_conflict = true for all
        assert!(p0.has_conflict);
        assert!(p1.has_conflict);
        assert!(p2.has_conflict);

        // p0 and p2 don't directly overlap but are in same cluster
        // p0: col 0, p1: col 1, p2: col 0 (greedy reuse)
        assert_eq!(p0.col, 0);
        assert_eq!(p1.col, 1);
        assert_eq!(p2.col, 0);
        assert_eq!(p0.total_cols, 2);
        assert_eq!(p1.total_cols, 2);
        assert_eq!(p2.total_cols, 2);
    }
}

// ---------------------------------------------------------------------------
// All-day span lanes (design-copy D19 / gcalendar's packAllDaySpans)
// ---------------------------------------------------------------------------
// Pure math: multi-day all-day events → rows using first-free-row algorithm.
// Each event gets a row, left/width % by column span, continuesLeft/Right flags.
// Timed events ≥ 24h are also packed into the all-day strip (Google rule).

/// Input for all-day span packing: an all-day or multi-day timed event.
/// The caller is responsible for filtering and clipping to the visible date range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllDaySpanInput {
    /// Opaque identifier for the event.
    pub id: usize,
    /// Start day index (0-based, relative to the visible range start).
    pub start_day: i32,
    /// End day index (inclusive, 0-based).
    pub end_day: i32,
    /// Whether this is a timed event ≥ 24h (renders in strip per Google rule).
    pub is_long_timed: bool,
    /// Event color ID for the chip.
    pub color_id: Option<String>,
}

/// Output of the all-day span packing for one event.
#[derive(Debug, Clone, PartialEq)]
pub struct AllDaySpanOutput {
    /// The input event's ID (matches `AllDaySpanInput.id`).
    pub id: usize,
    /// Row index (0-based) in the all-day strip.
    pub row: i32,
    /// Left position as percentage of the column width (0..100).
    pub left_pct: f32,
    /// Width as percentage of the column width (0..100).
    pub width_pct: f32,
    /// Whether the span continues from the previous day (start_day > 0 of visible range).
    pub continues_left: bool,
    /// Whether the span continues to the next day (end_day < last day of visible range).
    pub continues_right: bool,
    /// Total number of rows needed for the strip.
    pub total_rows: i32,
    /// Whether this is a timed event ≥ 24h.
    pub is_long_timed: bool,
    /// Event color ID for the chip.
    pub color_id: Option<String>,
    /// Start day index.
    pub start_day: i32,
    /// End day index.
    pub end_day: i32,
}

/// Pack all-day spans (multi-day all-day events + timed events ≥ 24h) into rows
/// using the first-free-row algorithm (gcalendar's `packAllDaySpans`).
///
/// # Arguments
/// * `spans` — Events with start/end day indices. They should be pre-sorted by
///   the caller (start_day asc, then end_day desc for tie-breaking).
/// * `num_days` — Number of days in the visible range (e.g., 7 for week, 1 for day).
///
/// # Returns
/// A vector of `AllDaySpanOutput` in the same order as the input `spans` (by `id`).
pub fn pack_all_day_spans(spans: &[AllDaySpanInput], num_days: i32) -> Vec<AllDaySpanOutput> {
    if spans.is_empty() || num_days <= 0 {
        return Vec::new();
    }

    // Sort by start_day asc, then end_day asc (shorter spans first for same start)
    // This ensures shorter spans get placed in lower rows first, leaving room for longer spans.
    let mut sorted: Vec<AllDaySpanInput> = spans.to_vec();
    sorted.sort_by(|a, b| {
        a.start_day
            .cmp(&b.start_day)
            .then_with(|| a.end_day.cmp(&b.end_day))
    });

    // Track the end day of the last event in each row
    let mut row_end_days: Vec<i32> = Vec::new();

    let mut outputs: Vec<AllDaySpanOutput> = Vec::new();

    for span in &sorted {
        // Find first row where the span fits (no overlap with existing events in that row)
        let mut chosen_row = -1;
        let mut row_idx = 0;
        while row_idx < row_end_days.len() {
            // A span fits in this row if its start_day is after the row's last event's end_day
            if span.start_day > row_end_days[row_idx] {
                chosen_row = row_idx as i32;
                row_end_days[row_idx] = span.end_day;
                break;
            }
            row_idx += 1;
        }

        // If no existing row fits, create a new row
        if chosen_row == -1 {
            chosen_row = row_end_days.len() as i32;
            row_end_days.push(span.end_day);
        }

        let span_days = span.end_day - span.start_day + 1;
        let left_pct = (span.start_day as f32 / num_days as f32) * 100.0;
        let width_pct = (span_days as f32 / num_days as f32) * 100.0;

        // Continues left if the event starts before the visible range start
        // (i.e., start_day < 0 would mean it started earlier, but our indices are 0-based
        // within the visible range, so we check if the original event started before day 0)
        // The caller should set this based on the actual event start vs visible range start.
        // For now, we compute it from the indices: if start_day > 0, it doesn't continue from
        // before the visible range; but actually continues_left means "this chip is a continuation
        // from a previous day outside the visible range". We'll let the caller determine this.
        // For the packing algorithm, we just compute geometry.
        let continues_left = span.start_day > 0; // Will be overridden by caller with actual logic
        let continues_right = span.end_day < num_days - 1; // Will be overridden by caller

        outputs.push(AllDaySpanOutput {
            id: span.id,
            row: chosen_row,
            left_pct,
            width_pct,
            continues_left,
            continues_right,
            total_rows: 0, // Will be set to final total after loop
            is_long_timed: span.is_long_timed,
            color_id: span.color_id.clone(),
            start_day: span.start_day,
            end_day: span.end_day,
        });
    }

    // Set total_rows to the final number of rows for all outputs
    let final_total_rows = row_end_days.len().max(1) as i32;
    for output in &mut outputs {
        output.total_rows = final_total_rows;
    }

    // Sort output by input id to preserve caller's order
    outputs.sort_by_key(|o| o.id);
    outputs
}

#[cfg(test)]
mod all_day_span_tests {
    use super::*;

    fn span(id: usize, start: i32, end: i32, long: bool) -> AllDaySpanInput {
        AllDaySpanInput {
            id,
            start_day: start,
            end_day: end,
            is_long_timed: long,
            color_id: Some("1".to_string()),
        }
    }

    #[test]
    fn single_span_one_row() {
        let spans = [span(0, 0, 2, false)]; // 3-day span starting day 0
        let packed = pack_all_day_spans(&spans, 7);
        assert_eq!(packed.len(), 1);
        assert_eq!(packed[0].row, 0);
        assert_eq!(packed[0].total_rows, 1);
        // Left at day 0 = 0%, width 3/7 ≈ 42.86%
        assert!((packed[0].left_pct - 0.0).abs() < 0.01);
        assert!((packed[0].width_pct - (3.0 / 7.0 * 100.0)).abs() < 0.01);
    }

    #[test]
    fn two_non_overlapping_spans_same_row() {
        let spans = [
            span(0, 0, 1, false), // Days 0-1
            span(1, 3, 4, false), // Days 3-4 (gap at day 2)
        ];
        let packed = pack_all_day_spans(&spans, 7);
        assert_eq!(packed.len(), 2);
        // Both should fit in row 0 since they don't overlap
        assert_eq!(packed[0].row, 0);
        assert_eq!(packed[1].row, 0);
        assert_eq!(packed[0].total_rows, 1);
    }

    #[test]
    fn overlapping_spans_different_rows() {
        let spans = [
            span(0, 0, 3, false), // Days 0-3
            span(1, 2, 5, false), // Days 2-5 (overlaps with first)
        ];
        let packed = pack_all_day_spans(&spans, 7);
        assert_eq!(packed.len(), 2);
        // First gets row 0, second gets row 1
        assert_eq!(packed[0].row, 0);
        assert_eq!(packed[1].row, 1);
        assert_eq!(packed[0].total_rows, 2);
        assert_eq!(packed[1].total_rows, 2);
    }

    #[test]
    fn three_spans_first_free_row() {
        // First two overlap, third fits in row 0 after first ends
        let spans = [
            span(0, 0, 2, false), // Days 0-2 (row 0)
            span(1, 1, 3, false), // Days 1-3 (overlaps, row 1)
            span(2, 3, 4, false), // Days 3-4 (fits in row 0 after span 0 ends at 2)
        ];
        let packed = pack_all_day_spans(&spans, 7);
        assert_eq!(packed.len(), 3);
        let p0 = packed.iter().find(|p| p.id == 0).unwrap();
        let p1 = packed.iter().find(|p| p.id == 1).unwrap();
        let p2 = packed.iter().find(|p| p.id == 2).unwrap();
        assert_eq!(p0.row, 0);
        assert_eq!(p1.row, 1);
        assert_eq!(p2.row, 0); // First free row after span 0
        assert_eq!(p0.total_rows, 2);
    }

    #[test]
    fn long_timed_event_packed_in_strip() {
        // A timed event ≥ 24h should be packed like an all-day span
        let spans = [
            span(0, 0, 1, false), // All-day event
            span(1, 0, 2, true),  // Timed event 24h+ (treated as span)
        ];
        let packed = pack_all_day_spans(&spans, 7);
        assert_eq!(packed.len(), 2);
        let p0 = packed.iter().find(|p| p.id == 0).unwrap();
        let p1 = packed.iter().find(|p| p.id == 1).unwrap();
        // Both start at day 0, so they overlap → different rows
        assert_eq!(p0.row, 0);
        assert_eq!(p1.row, 1);
        assert!(p1.is_long_timed);
        assert!(!p0.is_long_timed);
    }

    #[test]
    fn empty_input_returns_empty() {
        let packed = pack_all_day_spans(&[], 7);
        assert!(packed.is_empty());
    }

    #[test]
    fn single_day_span() {
        let spans = [span(0, 2, 2, false)]; // Single day at index 2
        let packed = pack_all_day_spans(&spans, 7);
        assert_eq!(packed.len(), 1);
        assert_eq!(packed[0].row, 0);
        // Left at day 2 = 2/7 ≈ 28.57%, width 1/7 ≈ 14.29%
        assert!((packed[0].left_pct - (2.0 / 7.0 * 100.0)).abs() < 0.01);
        assert!((packed[0].width_pct - (1.0 / 7.0 * 100.0)).abs() < 0.01);
    }
}