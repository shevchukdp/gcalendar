import { describe, expect, it } from 'vitest';

import { busyBlocksForDay } from './busy';
import type { BusyRangeDto } from './types';

function localIso(y: number, m: number, d: number, h: number, min: number): string {
  return new Date(y, m, d, h, min, 0, 0).toISOString();
}

describe('busyBlocksForDay free/busy clipping', () => {
  const day = new Date(2026, 11, 16, 0, 0, 0, 0);
  const hourHeight = 60;
  const totalGridHeight = hourHeight * 24;

  it('paints selected freeBusyReader intervals clipped to the day column', () => {
    const ranges: BusyRangeDto[] = [
      {
        calendarId: 'cal-fb',
        start: localIso(2026, 11, 16, 7, 30),
        end: localIso(2026, 11, 16, 9, 0),
      },
    ];
    const blocks = busyBlocksForDay(
      ranges,
      new Set(['cal-fb']),
      day,
      hourHeight,
      totalGridHeight,
    );
    expect(blocks).toEqual([{ topPx: 450, heightPx: 90 }]);
  });

  it('ignores unselected calendars, invalid rows and out-of-day intervals', () => {
    const ranges: BusyRangeDto[] = [
      {
        calendarId: 'cal-owner',
        start: localIso(2026, 11, 16, 7, 30),
        end: localIso(2026, 11, 16, 9, 0),
      },
      {
        calendarId: 'cal-fb',
        start: 'bad',
        end: localIso(2026, 11, 16, 9, 0),
      },
      {
        calendarId: 'cal-fb',
        start: localIso(2026, 11, 17, 7, 30),
        end: localIso(2026, 11, 17, 9, 0),
      },
    ];
    expect(
      busyBlocksForDay(
        ranges,
        new Set(['cal-fb']),
        day,
        hourHeight,
        totalGridHeight,
      ),
    ).toEqual([]);
  });

  it('enforces the 22-minute display minimum and clamps to the grid bottom', () => {
    const short: BusyRangeDto[] = [
      {
        calendarId: 'cal-fb',
        start: localIso(2026, 11, 16, 7, 30),
        end: localIso(2026, 11, 16, 7, 35),
      },
    ];
    expect(
      busyBlocksForDay(
        short,
        new Set(['cal-fb']),
        day,
        hourHeight,
        totalGridHeight,
      )[0],
    ).toEqual({ topPx: 450, heightPx: 22 });

    const nearBottom: BusyRangeDto[] = [
      {
        calendarId: 'cal-fb',
        start: localIso(2026, 11, 16, 23, 50),
        end: localIso(2026, 11, 17, 0, 20),
      },
    ];
    const block = busyBlocksForDay(
      nearBottom,
      new Set(['cal-fb']),
      day,
      hourHeight,
      totalGridHeight,
    )[0];
    expect(block.topPx).toBe(1430);
    expect(block.heightPx).toBe(10);
  });
});
