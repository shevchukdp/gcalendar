import type { BusyRangeDto } from './types';

export interface BusyBlockPx {
  topPx: number;
  heightPx: number;
}

/**
 * Clip free/busy intervals to one rendered day column, keeping only selected
 * calendars. Mirrors the old `busy_block_minutes` + min-display-height paint
 * math: minutes since the column's local midnight, clipped to the 1440-minute
 * grid, with a 22-minute minimum painted height clamped to the grid bottom.
 */
export function busyBlocksForDay(
  ranges: BusyRangeDto[],
  selectedCalendarIds: Set<string>,
  day: Date,
  hourHeight: number,
  totalGridHeight: number,
): BusyBlockPx[] {
  const dayStart = new Date(
    day.getFullYear(),
    day.getMonth(),
    day.getDate(),
    0,
    0,
    0,
    0,
  ).getTime();
  const dayEnd = new Date(
    day.getFullYear(),
    day.getMonth(),
    day.getDate() + 1,
    0,
    0,
    0,
    0,
  ).getTime();
  const minDisplayPx = (22 / 60) * hourHeight;
  const out: BusyBlockPx[] = [];
  for (const range of ranges) {
    if (!selectedCalendarIds.has(range.calendarId)) continue;
    const startMs = Date.parse(range.start);
    const endMs = Date.parse(range.end);
    if (!Number.isFinite(startMs) || !Number.isFinite(endMs)) continue;
    const clippedStart = Math.max(startMs, dayStart);
    const clippedEnd = Math.min(endMs, dayEnd);
    if (clippedEnd <= clippedStart) continue;
    const startMin = Math.max(0, (clippedStart - dayStart) / 60_000);
    const endMin = Math.min(1440, (clippedEnd - dayStart) / 60_000);
    if (endMin <= startMin) continue;
    const topPx = (startMin / 60) * hourHeight;
    if (topPx >= totalGridHeight) continue;
    const rawHeight = ((endMin - startMin) / 60) * hourHeight;
    const heightPx = Math.min(
      Math.max(rawHeight, minDisplayPx),
      totalGridHeight - topPx,
    );
    if (heightPx <= 0) continue;
    out.push({ topPx, heightPx });
  }
  return out;
}
