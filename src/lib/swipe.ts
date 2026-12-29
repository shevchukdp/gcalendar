export interface HorizontalSwipeOptions {
  thresholdPx?: number;
  quietUnlockMs?: number;
  minReaccelElapsedMs?: number;
  decayFloorPx?: number;
  reaccelSpikeMinPx?: number;
  reaccelRatio?: number;
  reversalUnlockPx?: number;
  reversalMinElapsedMs?: number;
}

export interface HorizontalSwipeInput {
  deltaX: number;
  deltaY: number;
  deltaMode?: number;
  nowMs: number;
}

export type HorizontalSwipeResult =
  | { action: 'ignore' }
  | { action: 'track'; accumX: number }
  | { action: 'commit'; stepDir: -1 | 1; accumX: 0 }
  | { action: 'locked'; accumX: 0 };

export interface HorizontalSwipeController {
  onWheel: (input: HorizontalSwipeInput) => HorizontalSwipeResult;
  onQuietTimeout: () => void;
  reset: () => void;
  isLocked: () => boolean;
}

/**
 * Deterministic 2-finger touchpad swipe state machine.
 * Stays locked through long Windows Precision Touchpad inertia trails without a
 * fixed max-duration timeout, unlocking only after a quiet gap, clear reversal,
 * or fresh re-acceleration spike following real velocity decay.
 */
export function createHorizontalSwipeController(
  options: HorizontalSwipeOptions = {},
): HorizontalSwipeController {
  const thresholdPx = options.thresholdPx ?? 75;
  const quietUnlockMs = options.quietUnlockMs ?? 200;
  const minReaccelElapsedMs = options.minReaccelElapsedMs ?? 180;
  const decayFloorPx = options.decayFloorPx ?? 10;
  const reaccelSpikeMinPx = options.reaccelSpikeMinPx ?? 22;
  const reaccelRatio = options.reaccelRatio ?? 2.4;
  const reversalUnlockPx = options.reversalUnlockPx ?? 8;
  const reversalMinElapsedMs = options.reversalMinElapsedMs ?? 80;

  let accumX = 0;
  let locked = false;
  let lockedDir: -1 | 1 = 1;
  let lockedAtMs = 0;
  let lastWheelAtMs: number | null = null;
  let lastAbsDeltaX = 0;
  let minAbsSinceLock = Infinity;

  function onQuietTimeout(): void {
    locked = false;
    accumX = 0;
  }

  function reset(): void {
    accumX = 0;
    locked = false;
    lockedDir = 1;
    lockedAtMs = 0;
    lastWheelAtMs = null;
    lastAbsDeltaX = 0;
    minAbsSinceLock = Infinity;
  }

  function onWheel(input: HorizontalSwipeInput): HorizontalSwipeResult {
    const scale = input.deltaMode === 1 ? 16 : 1;
    const dx = input.deltaX * scale;
    const dy = input.deltaY * scale;
    const nowMs = input.nowMs;

    if (Math.abs(dx) <= Math.abs(dy) * 1.35 || Math.abs(dx) < 1) {
      return { action: 'ignore' };
    }

    if (lastWheelAtMs !== null && nowMs - lastWheelAtMs >= quietUnlockMs) {
      locked = false;
      accumX = 0;
    }

    const absX = Math.abs(dx);
    const dir: -1 | 1 = dx > 0 ? 1 : -1;

    if (locked) {
      const elapsed = nowMs - lockedAtMs;
      const reversed =
        dir !== lockedDir && absX >= reversalUnlockPx && elapsed >= reversalMinElapsedMs;
      const reaccelerated =
        dir === lockedDir &&
        elapsed >= minReaccelElapsedMs &&
        minAbsSinceLock <= decayFloorPx &&
        absX >= reaccelSpikeMinPx &&
        absX >= lastAbsDeltaX * reaccelRatio;

      if (!reversed && !reaccelerated) {
        minAbsSinceLock = Math.min(minAbsSinceLock, absX);
        lastAbsDeltaX = absX;
        lastWheelAtMs = nowMs;
        return { action: 'locked', accumX: 0 };
      }

      locked = false;
      accumX = 0;
    }

    if (accumX !== 0 && ((accumX > 0 && dx < 0) || (accumX < 0 && dx > 0))) {
      accumX = 0;
    }

    accumX += dx;
    lastWheelAtMs = nowMs;

    if (Math.abs(accumX) >= thresholdPx) {
      const stepDir: -1 | 1 = accumX > 0 ? 1 : -1;
      accumX = 0;
      locked = true;
      lockedDir = stepDir;
      lockedAtMs = nowMs;
      lastAbsDeltaX = absX;
      minAbsSinceLock = absX;
      return { action: 'commit', stepDir, accumX: 0 };
    }

    return { action: 'track', accumX };
  }

  return {
    onWheel,
    onQuietTimeout,
    reset,
    isLocked: () => locked,
  };
}
