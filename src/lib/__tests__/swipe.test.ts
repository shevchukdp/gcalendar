import { describe, expect, it } from 'vitest';
import { createHorizontalSwipeController } from '../swipe';

describe('createHorizontalSwipeController', () => {
  it('commits once and stays locked across 1200ms+ decaying touchpad inertia', () => {
    const ctrl = createHorizontalSwipeController();

    // Build up swipe to trigger commit at t=30ms
    expect(ctrl.onWheel({ deltaX: 30, deltaY: 0, nowMs: 10 })).toEqual({
      action: 'track',
      accumX: 30,
    });
    expect(ctrl.onWheel({ deltaX: 30, deltaY: 0, nowMs: 20 })).toEqual({
      action: 'track',
      accumX: 60,
    });
    expect(ctrl.onWheel({ deltaX: 25, deltaY: 2, nowMs: 30 })).toEqual({
      action: 'commit',
      stepDir: 1,
      accumX: 0,
    });
    expect(ctrl.isLocked()).toBe(true);

    // Simulate 1200ms+ Precision Touchpad inertia events arriving every 40ms with >250ms total
    const inertiaDeltas = [
      22, 20, 18, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 7, 6, 6, 5, 5, 4, 4, 3, 3, 2, 2, 2, 1.5, 1.5, 1.2, 1.1, 1.0,
    ];
    let t = 70;
    for (const d of inertiaDeltas) {
      const res = ctrl.onWheel({ deltaX: d, deltaY: 0, nowMs: t });
      expect(res.action).toBe('locked');
      t += 40; // spans past 1200ms while always < 200ms gap
    }
    expect(t).toBeGreaterThan(1200);
    expect(ctrl.isLocked()).toBe(true);
  });

  it('unlocks cleanly after >= 200ms quiet gap and commits a second swipe', () => {
    const ctrl = createHorizontalSwipeController();

    ctrl.onWheel({ deltaX: 80, deltaY: 0, nowMs: 10 });
    expect(ctrl.isLocked()).toBe(true);

    // Small quiet-gap violation stays locked
    expect(ctrl.onWheel({ deltaX: 30, deltaY: 0, nowMs: 150 }).action).toBe('locked');

    // >= 200ms quiet gap unlocks cleanly
    expect(ctrl.onWheel({ deltaX: 80, deltaY: 0, nowMs: 360 })).toEqual({
      action: 'commit',
      stepDir: 1,
      accumX: 0,
    });

    // Also test explicit quiet timeout callback
    ctrl.onQuietTimeout();
    expect(ctrl.isLocked()).toBe(false);
    expect(ctrl.onWheel({ deltaX: -20, deltaY: 0, nowMs: 400 })).toEqual({
      action: 'track',
      accumX: -20,
    });
  });

  it('unlocks on deliberate opposite-direction reversal after min elapsed', () => {
    const ctrl = createHorizontalSwipeController();

    expect(ctrl.onWheel({ deltaX: 85, deltaY: 0, nowMs: 100 }).action).toBe('commit');

    // Too soon (< 80ms) or tiny (< 8px) opposite noise stays locked
    expect(ctrl.onWheel({ deltaX: -12, deltaY: 0, nowMs: 150 }).action).toBe('locked');
    expect(ctrl.onWheel({ deltaX: -5, deltaY: 0, nowMs: 210 }).action).toBe('locked');

    // Deliberate opposite swipe (>= 8px, >= 80ms after lock) unlocks and tracks -1 direction
    expect(ctrl.onWheel({ deltaX: -24, deltaY: 0, nowMs: 230 })).toEqual({
      action: 'track',
      accumX: -24,
    });
    expect(ctrl.isLocked()).toBe(false);
  });

  it('unlocks on genuine same-direction re-acceleration after decaying to low velocity', () => {
    const ctrl = createHorizontalSwipeController();

    expect(ctrl.onWheel({ deltaX: 80, deltaY: 0, nowMs: 0 }).action).toBe('commit');

    // Decay down below decayFloorPx (10)
    expect(ctrl.onWheel({ deltaX: 16, deltaY: 0, nowMs: 60 }).action).toBe('locked');
    expect(ctrl.onWheel({ deltaX: 6, deltaY: 0, nowMs: 140 }).action).toBe('locked');

    // Sudden strong re-acceleration spike (>= 22px and >= 2.4x last 6px, elapsed >= 180ms)
    expect(ctrl.onWheel({ deltaX: 28, deltaY: 0, nowMs: 220 })).toEqual({
      action: 'track',
      accumX: 28,
    });
    expect(ctrl.isLocked()).toBe(false);
  });

  it('ignores vertical/diagonal scroll and scales deltaMode === 1 line units', () => {
    const ctrl = createHorizontalSwipeController();

    expect(ctrl.onWheel({ deltaX: 20, deltaY: 20, nowMs: 10 })).toEqual({
      action: 'ignore',
    });
    expect(ctrl.onWheel({ deltaX: 0.5, deltaY: 0, nowMs: 20 })).toEqual({
      action: 'ignore',
    });

    // deltaMode === 1 scales deltaX by 16 -> 5 * 16 = 80 >= 75 -> commits
    expect(ctrl.onWheel({ deltaX: 5, deltaY: 0, deltaMode: 1, nowMs: 30 })).toEqual({
      action: 'commit',
      stepDir: 1,
      accumX: 0,
    });
  });
});
