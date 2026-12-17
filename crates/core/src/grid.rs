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
    if all_day {
        return day_bounds(tz, day);
    }
    let (start, end) = snap_drag_minutes(press_min, cur_min, moved);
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
    let snap = |m: f32| snap_minutes(m.round() as i64, GRID_SNAP_MIN);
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
    // Minimum height: one 15-minute slot.
    let end = end_raw.max(start_raw + GRID_MIN_BLOCK_MIN);
    // Clamp into the visible window; the start leaves room for one slot.
    let start = start_raw.clamp(GRID_FIRST_MIN, GRID_LAST_MIN - GRID_MIN_BLOCK_MIN);
    let end = end.clamp(start + GRID_MIN_BLOCK_MIN, GRID_LAST_MIN);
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