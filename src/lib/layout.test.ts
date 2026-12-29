import { describe, expect, it } from 'vitest';
import { packAllDayEventsForSpan, packTimedEventsForDay } from './layout';
import type { EventInstance } from './types';

function makeEvent(partial: Partial<EventInstance> & Pick<EventInstance, 'eventId' | 'startAt' | 'endAt'>): EventInstance {
  return {
    instanceKey: `${partial.eventId}::${partial.startAt}`,
    eventId: partial.eventId,
    masterEventId: null,
    calendarId: 'cal_1',
    summary: partial.summary ?? partial.eventId,
    description: '',
    location: '',
    startAt: partial.startAt,
    endAt: partial.endAt,
    startTz: 'Asia/Jakarta',
    endTz: 'Asia/Jakarta',
    isAllDay: partial.isAllDay ?? false,
    colorId: null,
    effectiveColorHex: '#1A73E8',
    status: 'confirmed',
    visibility: 'default',
    transparency: 'opaque',
    rrule: null,
    isRecurring: false,
    isException: false,
    originalStartTime: null,
    useDefaultReminders: true,
    remindersOverrides: [],
    effectiveReminders: [],
    organizerEmail: null,
    organizerDisplayName: null,
    isOrganizer: true,
    guestsCanModify: false,
    canEditSchedule: true,
    selfRsvp: 'accepted',
    attendees: [],
    meetingUrl: null,
    meetingProvider: null,
    pendingMeet: false,
    pendingSendUpdates: null,
    provenance: 'local',
    updatedAt: '2026-12-02T00:00:00Z',
  };
}

function localIso(year: number, monthIdx: number, day: number, hour: number, minute = 0): string {
  return new Date(year, monthIdx, day, hour, minute, 0, 0).toISOString();
}

describe('layout overlapping stacked cascade packing', () => {
  const day = new Date(2026, 11, 2);

  it('gives non-overlapping events full 100% width with no stack offset', () => {
    const events = [
      makeEvent({ eventId: 'e1', startAt: localIso(2026, 11, 2, 9, 0), endAt: localIso(2026, 11, 2, 10, 0) }),
      makeEvent({ eventId: 'e2', startAt: localIso(2026, 11, 2, 14, 0), endAt: localIso(2026, 11, 2, 15, 0) }),
    ];
    const packed = packTimedEventsForDay(events, day);
    expect(packed).toHaveLength(2);
    expect(packed[0].leftPct).toBeCloseTo(0);
    expect(packed[0].widthPct).toBeCloseTo(100);
    expect(packed[0].hasConflict).toBe(false);
    expect(packed[0].isStacked).toBe(false);
    expect(packed[1].leftPct).toBeCloseTo(0);
    expect(packed[1].widthPct).toBeCloseTo(100);
    expect(packed[1].hasConflict).toBe(false);
    expect(packed[1].isStacked).toBe(false);
  });

  it('cascades staggered overlapping events with progressive indent and z-index', () => {
    const events = [
      makeEvent({ eventId: 'e1', startAt: localIso(2026, 11, 2, 17, 0), endAt: localIso(2026, 11, 2, 21, 0) }),
      makeEvent({ eventId: 'e2', startAt: localIso(2026, 11, 2, 18, 0), endAt: localIso(2026, 11, 2, 20, 10) }),
      makeEvent({ eventId: 'e3', startAt: localIso(2026, 11, 2, 20, 0), endAt: localIso(2026, 11, 2, 21, 0) }),
    ];

    const packed = packTimedEventsForDay(events, day);
    const byId = new Map(packed.map((p) => [p.event.eventId, p]));

    const p1 = byId.get('e1')!;
    const p2 = byId.get('e2')!;
    const p3 = byId.get('e3')!;

    expect(p1.leftPct).toBeCloseTo(0);
    expect(p1.widthPct).toBeCloseTo(100);
    expect(p1.hasConflict).toBe(true);
    expect(p1.isStacked).toBe(false);

    expect(p2.leftPct).toBeCloseTo(10);
    expect(p2.widthPct).toBeCloseTo(90);
    expect(p2.isStacked).toBe(true);
    expect(p2.zIndex).toBeGreaterThan(p1.zIndex);

    expect(p3.leftPct).toBeCloseTo(20);
    expect(p3.widthPct).toBeCloseTo(80);
    expect(p3.isStacked).toBe(true);
    expect(p3.zIndex).toBeGreaterThan(p2.zIndex);
  });

  it('clamps deep 6-level staggered cascade to leftPct <= 42 and widthPct >= 58', () => {
    const events = [
      makeEvent({ eventId: 'd1', startAt: localIso(2026, 11, 2, 8, 0), endAt: localIso(2026, 11, 2, 15, 0) }),
      makeEvent({ eventId: 'd2', startAt: localIso(2026, 11, 2, 8, 30), endAt: localIso(2026, 11, 2, 15, 0) }),
      makeEvent({ eventId: 'd3', startAt: localIso(2026, 11, 2, 9, 0), endAt: localIso(2026, 11, 2, 15, 0) }),
      makeEvent({ eventId: 'd4', startAt: localIso(2026, 11, 2, 9, 30), endAt: localIso(2026, 11, 2, 15, 0) }),
      makeEvent({ eventId: 'd5', startAt: localIso(2026, 11, 2, 10, 0), endAt: localIso(2026, 11, 2, 15, 0) }),
      makeEvent({ eventId: 'd6', startAt: localIso(2026, 11, 2, 10, 30), endAt: localIso(2026, 11, 2, 15, 0) }),
    ];

    const packed = packTimedEventsForDay(events, day);
    const deepest = packed.find((p) => p.event.eventId === 'd6')!;

    expect(deepest.leftPct).toBeLessThanOrEqual(42);
    expect(deepest.leftPct).toBeCloseTo(42);
    expect(deepest.widthPct).toBeGreaterThanOrEqual(58);
    expect(deepest.widthPct).toBeCloseTo(58);
    expect(deepest.isStacked).toBe(true);
  });

  it('offsets same-start overlapping pair while keeping readable width and higher z-index on front card', () => {
    const events = [
      makeEvent({ eventId: 'e1', startAt: localIso(2026, 11, 2, 17, 0), endAt: localIso(2026, 11, 2, 19, 0) }),
      makeEvent({ eventId: 'e2', startAt: localIso(2026, 11, 2, 17, 0), endAt: localIso(2026, 11, 2, 18, 0) }),
    ];

    const packed = packTimedEventsForDay(events, day);
    const p1 = packed.find((p) => p.event.eventId === 'e1')!;
    const p2 = packed.find((p) => p.event.eventId === 'e2')!;

    expect(p1.widthPct).toBeGreaterThan(50);
    expect(p2.leftPct).toBeGreaterThan(0);
    expect(p2.zIndex).toBeGreaterThan(p1.zIndex);
    expect(p2.isStacked).toBe(true);
    expect(p1.hasConflict).toBe(true);
    expect(p2.hasConflict).toBe(true);
  });

  it('packs multi-day all-day events across week strip without row collisions', () => {
    const weekStart = new Date(2026, 11, 1); // Tue Dec 1
    const events = [
      makeEvent({ eventId: 'a1', startAt: '2026-11-30', endAt: '2026-12-03', isAllDay: true }),
      makeEvent({ eventId: 'a2', startAt: '2026-12-02', endAt: '2026-12-05', isAllDay: true }),
      makeEvent({ eventId: 'a3', startAt: '2026-12-03', endAt: '2026-12-04', isAllDay: true }),
    ];
    const spans = packAllDayEventsForSpan(events, weekStart, 7);
    const byId = new Map(spans.map((s) => [s.event.eventId, s]));

    expect(byId.get('a1')?.continuesLeft).toBe(true);
    expect(byId.get('a1')?.startCol).toBe(0);
    expect(byId.get('a1')?.spanCols).toBe(2);
    expect(byId.get('a1')?.row).toBe(0);

    expect(byId.get('a2')?.row).toBe(1); // overlaps a1 on Dec 2
    expect(byId.get('a3')?.row).toBe(0); // Dec 3 can reuse row 0 since a1 ended before Dec 3
  });
});
