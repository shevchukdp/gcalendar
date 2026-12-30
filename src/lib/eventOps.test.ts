import { describe, expect, it } from 'vitest';

import { eventOccurrenceStart } from './eventOps';

describe('Cluster J event ops occurrence start', () => {
  it('prefers originalStartTime for recurring occurrences', () => {
    expect(
      eventOccurrenceStart({
        startAt: '2026-12-30T10:00:00Z',
        originalStartTime: '2026-12-30T09:00:00Z',
      }),
    ).toBe('2026-12-30T09:00:00Z');
  });

  it('falls back to startAt for masters and single events', () => {
    expect(
      eventOccurrenceStart({
        startAt: '2026-12-30T10:00:00Z',
        originalStartTime: null,
      }),
    ).toBe('2026-12-30T10:00:00Z');
    expect(
      eventOccurrenceStart({
        startAt: '2026-12-30',
        originalStartTime: null,
      }),
    ).toBe('2026-12-30');
  });
});
