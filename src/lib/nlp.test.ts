import { describe, expect, it } from 'vitest';
import { parseDateJump, parseQuickAddInput } from './nlp';
import type { CalendarRecord } from './types';

function makeCal(id: string, summary: string, isPrimary = false): Pick<CalendarRecord, 'id' | 'summary' | 'isPrimary'> {
  return { id, summary, isPrimary };
}

describe('nlp.parseQuickAddInput', () => {
  // Wednesday, Dec 2, 2026 10:00 local time
  const anchor = new Date(2026, 11, 2, 10, 0, 0);

  it('parses relative date and 24h time ("tomorrow 14:00")', () => {
    const res = parseQuickAddInput('Design meeting tomorrow 14:00', { now: anchor });
    expect(res.summary).toBe('Design meeting');
    expect(res.isAllDay).toBe(false);
    expect(res.rrule).toBeNull();

    const start = new Date(res.startAt);
    const end = new Date(res.endAt);
    expect(start.getFullYear()).toBe(2026);
    expect(start.getMonth()).toBe(11);
    expect(start.getDate()).toBe(3);
    expect(start.getHours()).toBe(14);
    expect(start.getMinutes()).toBe(0);
    expect(end.getTime() - start.getTime()).toBe(60 * 60_000);
  });

  it('parses "day after tomorrow" as all-day when no time is present', () => {
    const res = parseQuickAddInput('National Seminar day after tomorrow', { now: anchor });
    expect(res.summary).toBe('National Seminar');
    expect(res.isAllDay).toBe(true);
    expect(res.startAt).toBe('2026-12-04');
    expect(res.endAt).toBe('2026-12-05');
  });

  it('parses "today" with explicit time range', () => {
    const res = parseQuickAddInput('Sprint review today 09:30-11:00', { now: anchor });
    expect(res.summary).toBe('Sprint review');
    expect(res.isAllDay).toBe(false);
    const start = new Date(res.startAt);
    const end = new Date(res.endAt);
    expect(start.getDate()).toBe(2);
    expect(start.getHours()).toBe(9);
    expect(start.getMinutes()).toBe(30);
    expect(end.getHours()).toBe(11);
    expect(end.getMinutes()).toBe(0);
  });

  it('parses recurring weekday with duration and calendar hint', () => {
    const calendars = [
      makeCal('c1', 'Personal', true),
      makeCal('c2', 'Study', false),
    ];
    const res = parseQuickAddInput('Standup every Monday 09:00 30m #Study', {
      now: anchor,
      calendars,
    });
    expect(res.summary).toBe('Standup');
    expect(res.rrule).toBe('FREQ=WEEKLY;BYDAY=MO');
    expect(res.calendarHint).toBe('Study');
    expect(res.calendarId).toBe('c2');
    expect(res.isAllDay).toBe(false);

    const start = new Date(res.startAt);
    const end = new Date(res.endAt);
    // Next Monday after Wed Dec 2, 2026 is Dec 7, 2026
    expect(start.getDate()).toBe(7);
    expect(start.getHours()).toBe(9);
    expect(end.getTime() - start.getTime()).toBe(30 * 60_000);
  });

  it('parses English relative date, 12h time, and duration ("tomorrow 2pm 1h")', () => {
    const res = parseQuickAddInput('1:1 Sync tomorrow 2pm 1h', { now: anchor });
    expect(res.summary).toBe('1:1 Sync');
    expect(res.isAllDay).toBe(false);
    const start = new Date(res.startAt);
    const end = new Date(res.endAt);
    expect(start.getDate()).toBe(3);
    expect(start.getHours()).toBe(14);
    expect(end.getHours()).toBe(15);
  });

  it('parses month abbreviation ("15 Dec") and date jumps', () => {
    const res = parseQuickAddInput('Algorithms Final 15 Dec 08:00 2h', { now: anchor });
    expect(res.summary).toBe('Algorithms Final');
    const start = new Date(res.startAt);
    const end = new Date(res.endAt);
    expect(start.getFullYear()).toBe(2026);
    expect(start.getMonth()).toBe(11);
    expect(start.getDate()).toBe(15);
    expect(start.getHours()).toBe(8);
    expect(end.getHours()).toBe(10);

    const jumped = parseDateJump('15 Dec', anchor);
    expect(jumped?.getFullYear()).toBe(2026);
    expect(jumped?.getMonth()).toBe(11);
    expect(jumped?.getDate()).toBe(15);
    expect(parseDateJump('Design review', anchor)).toBeNull();
  });

  it('parses every weekday', () => {
    const res = parseQuickAddInput('Focus block every weekday 08:30 45 minutes', { now: anchor });
    expect(res.rrule).toBe('FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR');
    expect(res.summary).toBe('Focus block');
    const start = new Date(res.startAt);
    const end = new Date(res.endAt);
    expect(end.getTime() - start.getTime()).toBe(45 * 60_000);
  });
});
