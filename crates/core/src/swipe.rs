//! 0.31.0 (P27): the deterministic two-finger horizontal-swipe state machine
//! (ported from the reference's `src/lib/swipe.ts:36-140`; constants from
//! `swipe.ts:43-50`).
//!
//! Pure + unit-testable: feed it horizontal wheel deltas (one call per
//! event, monotonic timestamps) and it commits a ±1 period step exactly
//! once per gesture — then a momentum LOCK swallows the trackpad's scroll
//! tail. The lock only unlocks on:
//!
//! - a quiet gap (≥ [`SWIPE_QUIET_GAP_MS`]),
//! - a clear direction reversal (≥ [`SWIPE_REVERSAL_PX`] px opposite after
//!   ≥ [`SWIPE_REVERSAL_MS`] ms), or
//! - a fresh re-acceleration spike (≥ [`SWIPE_REACCEL_PX`] px at ≥
//!   [`SWIPE_REACCEL_RATIO`]× the decayed rate after ≥ [`SWIPE_REACCEL_MS`]
//!   ms, decay floor [`SWIPE_DECAY_FLOOR_PX`]).
//!
//! The egui wiring (`ui::time_grid`) feeds this only with horizontal
//! deltas (`|delta.x| > |delta.y|`); vertical events are left to the
//! ScrollArea.

/// Commit threshold: the accumulated horizontal delta in px.
pub const SWIPE_THRESHOLD_PX: f32 = 75.0;
/// The quiet gap (ms) that unlocks the momentum lock.
pub const SWIPE_QUIET_GAP_MS: u64 = 200;
/// The reversal magnitude (px) that unlocks after [`SWIPE_REVERSAL_MS`].
pub const SWIPE_REVERSAL_PX: f32 = 8.0;
/// How long (ms) the pointer must have moved before a reversal counts.
pub const SWIPE_REVERSAL_MS: u64 = 80;
/// The re-acceleration spike magnitude (px).
pub const SWIPE_REACCEL_PX: f32 = 22.0;
/// The spike ratio over the decayed rate that counts as re-acceleration.
pub const SWIPE_REACCEL_RATIO: f32 = 2.4;
/// How long (ms) the lock must have held before re-acceleration counts.
pub const SWIPE_REACCEL_MS: u64 = 180;
/// The decayed-rate floor (px) below which a spike can no longer fire.
pub const SWIPE_DECAY_FLOOR_PX: f32 = 10.0;

/// One horizontal-swipe gesture tracker (the ref's `SwipeGesture`).
#[derive(Debug, Default)]
pub struct SwipeTracker {
    /// Accumulated signed px since the last commit (the pre-commit ramp).
    pending: f32,
    /// Timestamp (ms) of the last horizontal event.
    last_event_ms: u64,
    /// Whether the momentum lock is held (a commit just happened).
    locked: bool,
    /// Timestamp (ms) of the commit that set the lock.
    locked_at_ms: u64,
    /// The committed direction (+1 next, −1 prev) while locked.
    locked_dir: i32,
    /// The signed delta of the last event (the spike-rate baseline).
    last_delta: f32,
    /// Timestamp (ms) of the last event (for the reversal/spike timers).
    last_delta_ms: u64,
}

impl SwipeTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// The committed direction (+1 / −1) while locked, for the wiring's
    /// "ignore opposite micro-events" rule.
    pub fn locked_direction(&self) -> i32 {
        self.locked_dir
    }

    /// Feed one horizontal delta (signed px) at a monotonic timestamp (ms).
    /// Returns `Some(dir)` when a period step commits (±1), `None`
    /// otherwise. Vertical deltas are NOT fed to this machine by the wiring.
    pub fn on_delta(&mut self, delta_px: f32, now_ms: u64) -> Option<i32> {
        if delta_px == 0.0 {
            return None;
        }
        let dt = now_ms.saturating_sub(self.last_event_ms);

        if self.locked {
            // A quiet gap releases the gesture — this delta starts the
            // fresh ramp.
            if dt >= SWIPE_QUIET_GAP_MS {
                self.locked = false;
                self.pending = delta_px;
                self.last_event_ms = now_ms;
                self.last_delta = delta_px;
                self.last_delta_ms = now_ms;
                return if self.pending.abs() >= SWIPE_THRESHOLD_PX {
                    self.lock()
                } else {
                    None
                };
            }
            // A clear reversal (opposite, ≥ 8 px, ≥ 80 ms after the commit)
            // re-arms the ramp in the new direction — the reversal delta
            // starts the fresh accumulation.
            if now_ms.saturating_sub(self.locked_at_ms) >= SWIPE_REVERSAL_MS
                && (delta_px < 0.0 && self.locked_dir > 0
                    || delta_px > 0.0 && self.locked_dir < 0)
                && delta_px.abs() >= SWIPE_REVERSAL_PX
            {
                self.locked = false;
                self.pending = delta_px;
                self.last_event_ms = now_ms;
                self.last_delta = delta_px;
                self.last_delta_ms = now_ms;
                return if self.pending.abs() >= SWIPE_THRESHOLD_PX {
                    self.lock()
                } else {
                    None
                };
            }
            // A fresh re-acceleration spike (≥ 22 px at ≥ 2.4× the decayed
            // rate, ≥ 180 ms after the commit; the decayed rate has a 10 px
            // floor so a long tail can never re-arm on noise).
            let locked_for = now_ms.saturating_sub(self.locked_at_ms);
            let decayed = self.last_delta.max(SWIPE_DECAY_FLOOR_PX);
            if locked_for >= SWIPE_REACCEL_MS
                && delta_px.abs() >= SWIPE_REACCEL_PX
                && delta_px.abs() >= decayed.abs() * SWIPE_REACCEL_RATIO
            {
                // Unlock into a fresh gesture in the spike's direction.
                self.locked = false;
                self.pending = delta_px;
                self.last_event_ms = now_ms;
                self.last_delta = delta_px;
                self.last_delta_ms = now_ms;
                if self.pending.abs() >= SWIPE_THRESHOLD_PX {
                    self.lock()
                } else {
                    None
                }
            } else {
                // The momentum tail: absorbed, no step.
                self.last_event_ms = now_ms;
                self.last_delta = delta_px;
                self.last_delta_ms = now_ms;
                None
            }
        } else {
            // Pre-commit ramp: accumulate in the current direction. A
            // change of direction within the ramp restarts the accumulation
            // (the ref restarts on sign flip).
            if self.pending != 0.0
                && (self.pending > 0.0) != (delta_px > 0.0)
            {
                self.pending = 0.0;
            }
            self.pending += delta_px;
            self.last_event_ms = now_ms;
            self.last_delta = delta_px;
            self.last_delta_ms = now_ms;
            if self.pending.abs() >= SWIPE_THRESHOLD_PX {
                self.lock()
            } else {
                None
            }
        }
    }

    /// Commit a step in the accumulated direction and engage the lock.
    fn lock(&mut self) -> Option<i32> {
        let dir: i32 = if self.pending > 0.0 { 1 } else { -1 };
        self.locked = true;
        self.locked_at_ms = self.last_event_ms;
        self.locked_dir = dir;
        self.pending = 0.0;
        Some(dir)
    }

    /// Reset the whole gesture (a view change, an overlay opening, or a
    /// grid drag latching — the wiring calls this so a swipe never
    /// commits into the wrong target).
    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tracker() -> SwipeTracker {
        SwipeTracker::new()
    }

    #[test]
    fn accumulates_to_the_threshold_then_commits() {
        let mut t = tracker();
        // three 30 px pushes = 90 px ≥ 75 → commit
        assert_eq!(t.on_delta(-30.0, 10), None);
        assert_eq!(t.on_delta(-30.0, 20), None);
        assert_eq!(t.on_delta(-30.0, 30), Some(-1));
    }

    #[test]
    fn a_single_spike_over_the_threshold_commits_immediately() {
        let mut t = tracker();
        assert_eq!(t.on_delta(-80.0, 10), Some(-1));
        assert_eq!(t.on_delta(80.0, 10), None); // locked: tail absorbed
    }

    #[test]
    fn opposite_micro_events_are_absorbed_while_locked() {
        let mut t = tracker();
        t.on_delta(-80.0, 10);
        // small opposite deltas: below the reversal magnitude → absorbed
        assert_eq!(t.on_delta(4.0, 100), None);
        assert_eq!(t.on_delta(-3.0, 200), None);
    }

    #[test]
    fn quiet_gap_releases_the_lock() {
        let mut t = tracker();
        t.on_delta(-80.0, 10);
        // 200 ms of silence releases the gesture
        assert_eq!(t.on_delta(-40.0, 230), None); // fresh ramp
        assert_eq!(t.on_delta(-40.0, 240), Some(-1));
    }

    #[test]
    fn clear_reversal_re_arms_the_ramp() {
        let mut t = tracker();
        t.on_delta(-80.0, 10);
        // ≥ 80 ms after the commit, ≥ 8 px opposite → re-arm forward
        assert_eq!(t.on_delta(10.0, 100), None);
        assert_eq!(t.on_delta(30.0, 110), None);
        assert_eq!(t.on_delta(30.0, 120), None); // 70 px
        assert_eq!(t.on_delta(30.0, 130), Some(1)); // 100 px ≥ 75 → commit +1
    }

    #[test]
    fn re_acceleration_spike_unlocks() {
        let mut t = tracker();
        t.on_delta(80.0, 10); // commit +1
        // the tail decays: 4 → 3 px (the decayed rate floors at 10 px)
        assert_eq!(t.on_delta(4.0, 100), None);
        assert_eq!(t.on_delta(3.0, 190), None);
        // a fresh spike: ≥ 22 px, ≥ 2.4× the decayed rate (10 → 24 px),
        // ≥ 180 ms after the commit → releases the lock into a fresh ramp
        assert_eq!(t.on_delta(30.0, 280), None);
        assert_eq!(t.on_delta(50.0, 290), Some(1)); // 30 + 50 = 80 ≥ 75
    }

    #[test]
    fn sign_flip_inside_the_ramp_restarts_the_accumulation() {
        let mut t = tracker();
        assert_eq!(t.on_delta(-40.0, 10), None);
        assert_eq!(t.on_delta(40.0, 20), None); // flip: restart forward at 40 px
        assert_eq!(t.on_delta(40.0, 30), Some(1)); // 80 px → commit
    }

    #[test]
    fn zero_deltas_are_no_ops() {
        let mut t = tracker();
        assert_eq!(t.on_delta(0.0, 10), None);
        assert_eq!(t.on_delta(0.0, 20), None);
        assert_eq!(t.pending, 0.0);
    }

    #[test]
    fn reset_clears_the_gesture() {
        let mut t = tracker();
        t.on_delta(-40.0, 10);
        t.reset();
        assert_eq!(t.on_delta(-40.0, 20), None); // fresh ramp, 40 px
        assert_eq!(t.on_delta(-40.0, 30), Some(-1)); // 80 px → commit
    }

    #[test]
    fn momentum_tail_cannot_rearm_on_noise() {
        let mut t = tracker();
        t.on_delta(-80.0, 10);
        // a long tail of tiny deltas (the decayed rate floors at 10 px, so
        // nothing under 24 px is a spike) — no steps, ever, while the tail
        // keeps the machine warm.
        for i in 1..12 {
            assert_eq!(t.on_delta(-2.0, 20 + i * 10), None);
        }
    }
}
