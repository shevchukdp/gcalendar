import { describe, expect, it } from 'vitest';

import {
  applyTemplate,
  applyTemplateToQuickAdd,
  clampTemplateDuration,
  durationMinutesBetweenTimes,
  parseTimeMinutes,
  templateSnapshotFromQuickAdd,
  timeAfterDuration,
} from './templates';
import type { EventTemplateDto } from './types';

function fullTemplate(): EventTemplateDto {
  return {
    id: 'et-1',
    name: 'standup',
    title: 'Daily standup',
    description: 'Agenda + blockers',
    location: 'Room 4',
    durationMinutes: 45,
    colorId: '9',
    calendarId: 'cal_1',
    recurrence: 'RRULE:FREQ=DAILY',
    remindersJson: '[{"method":"popup","minutes":10}]',
    createdAt: '2026-12-22T09:00:00Z',
  };
}

describe('Quick Add template snapshot helpers', () => {
  it('snapshots trimmed name/title/location and keeps optional fields', () => {
    const snapshot = templateSnapshotFromQuickAdd({
      name: '  Weekly sync  ',
      title: '  Team sync ',
      location: '  Room 4 ',
      durationMinutes: 45,
      calendarId: 'cal-team',
      colorId: '7',
      recurrence: 'RRULE:FREQ=WEEKLY;BYDAY=MO',
      remindersJson: '[{"method":"popup","minutes":10}]',
    });
    expect(snapshot).toEqual({
      name: 'Weekly sync',
      title: 'Team sync',
      description: '',
      location: 'Room 4',
      durationMinutes: 45,
      calendarId: 'cal-team',
      colorId: '7',
      recurrence: 'RRULE:FREQ=WEEKLY;BYDAY=MO',
      remindersJson: '[{"method":"popup","minutes":10}]',
    });
  });

  it('refuses blank names and defaults option fields to null', () => {
    expect(
      templateSnapshotFromQuickAdd({ name: '   ', title: 'Plain', durationMinutes: 30 }),
    ).toBeNull();
    const sparse = templateSnapshotFromQuickAdd({
      name: 'Plain',
      title: 'Focus',
      durationMinutes: 0,
    });
    expect(sparse?.colorId).toBeNull();
    expect(sparse?.calendarId).toBeNull();
    expect(sparse?.recurrence).toBeNull();
    expect(sparse?.remindersJson).toBeNull();
    expect(sparse?.location).toBe('');
    expect(sparse?.description).toBe('');
  });

  it('clamps negative/invalid durations to zero', () => {
    expect(clampTemplateDuration(-120)).toBe(0);
    expect(clampTemplateDuration(Number.NaN)).toBe(0);
    const snapshot = templateSnapshotFromQuickAdd({
      name: 'Inverted',
      title: 'Inverted',
      durationMinutes: -15,
    });
    expect(snapshot?.durationMinutes).toBe(0);
  });
});

describe('template apply prefill mirrors core math', () => {
  it('maps all fields and computes end = start + duration', () => {
    const prefill = applyTemplate(fullTemplate(), 9 * 60);
    expect(prefill.title).toBe('Daily standup');
    expect(prefill.description).toBe('Agenda + blockers');
    expect(prefill.location).toBe('Room 4');
    expect(prefill.durationMinutes).toBe(45);
    expect(prefill.endMinutes).toBe(9 * 60 + 45);
    expect(prefill.colorId).toBe('9');
    expect(prefill.calendarId).toBe('cal_1');
    expect(prefill.recurrence).toBe('RRULE:FREQ=DAILY');
    expect(prefill.remindersJson).toBe('[{"method":"popup","minutes":10}]');
  });

  it('zero duration stays a zero-length anchor and defaults stay null', () => {
    const sparse: EventTemplateDto = {
      id: '',
      name: 'sparse',
      title: 'Focus',
      description: '',
      location: '',
      durationMinutes: 0,
      colorId: null,
      calendarId: null,
      recurrence: null,
      remindersJson: null,
      createdAt: '',
    };
    const prefill = applyTemplate(sparse, 15 * 60 + 30);
    expect(prefill.endMinutes).toBe(15 * 60 + 30);
    expect(prefill.colorId).toBeNull();
    expect(prefill.calendarId).toBeNull();
    expect(prefill.recurrence).toBeNull();
    expect(prefill.remindersJson).toBeNull();
  });

  it('clamps negative duration on apply', () => {
    const template = { ...fullTemplate(), durationMinutes: -120 };
    const prefill = applyTemplate(template, 10 * 60);
    expect(prefill.endMinutes).toBe(10 * 60);
  });

  it('applyTemplateToQuickAdd computes end time and midnight crossing', () => {
    const template = fullTemplate();
    const prefill = applyTemplateToQuickAdd(template, '09:00');
    expect(prefill.title).toBe('Daily standup');
    expect(prefill.location).toBe('Room 4');
    expect(prefill.calendarId).toBe('cal_1');
    expect(prefill.durationMinutes).toBe(45);
    expect(prefill.endTime).toBe('09:45');
    expect(prefill.crossesMidnight).toBe(false);

    const late = applyTemplateToQuickAdd({ ...template, durationMinutes: 60 }, '23:30');
    expect(late.endTime).toBe('00:30');
    expect(late.crossesMidnight).toBe(true);

    const zero = applyTemplateToQuickAdd({ ...template, durationMinutes: 0 }, '09:00');
    expect(zero.endTime).toBeNull();
    expect(zero.crossesMidnight).toBe(false);
  });
});

describe('Quick Add time helpers', () => {
  it('parses 24h HH:mm and rejects malformed times', () => {
    expect(parseTimeMinutes('09:05')).toBe(9 * 60 + 5);
    expect(parseTimeMinutes('23:59')).toBe(23 * 60 + 59);
    expect(parseTimeMinutes('24:00')).toBeNull();
    expect(parseTimeMinutes('9:05')).toBeNull();
    expect(parseTimeMinutes('')).toBeNull();
  });

  it('computes durations including 00:00 next-day end', () => {
    expect(durationMinutesBetweenTimes('09:00', '10:30')).toBe(90);
    expect(durationMinutesBetweenTimes('23:00', '00:00')).toBe(60);
    expect(durationMinutesBetweenTimes('10:30', '09:00')).toBe(0);
    expect(durationMinutesBetweenTimes('bad', '10:00')).toBe(0);
  });

  it('timeAfterDuration wraps midnight and rejects invalid start', () => {
    expect(timeAfterDuration('09:00', 45)).toEqual({
      time: '09:45',
      crossesMidnight: false,
    });
    expect(timeAfterDuration('23:30', 60)).toEqual({
      time: '00:30',
      crossesMidnight: true,
    });
    expect(timeAfterDuration('09:00', 0)).toEqual({
      time: '09:00',
      crossesMidnight: false,
    });
    expect(timeAfterDuration('bad', 30)).toBeNull();
  });
});
