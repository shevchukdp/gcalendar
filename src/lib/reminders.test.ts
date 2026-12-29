import { describe, expect, it } from 'vitest';
import {
  MAX_REMINDER_MINUTES,
  MAX_REMINDERS_PER_ENTITY,
  deduplicateAndCapReminders,
  formatReminderText,
  minutesToBestUnit,
  resolveEffectiveReminders,
  unitToMinutes,
  validateReminderInput,
} from './reminders';

describe('reminders utilities & Google Calendar parity', () => {
  it('converts reminder units and reverses cleanly to largest exact unit', () => {
    expect(unitToMinutes(10, 'minutes')).toBe(10);
    expect(unitToMinutes(2, 'hours')).toBe(120);
    expect(unitToMinutes(1, 'days')).toBe(1440);
    expect(unitToMinutes(4, 'weeks')).toBe(40320);

    expect(minutesToBestUnit(0)).toEqual({ value: 0, unit: 'minutes' });
    expect(minutesToBestUnit(10)).toEqual({ value: 10, unit: 'minutes' });
    expect(minutesToBestUnit(120)).toEqual({ value: 2, unit: 'hours' });
    expect(minutesToBestUnit(1440)).toEqual({ value: 1, unit: 'days' });
    expect(minutesToBestUnit(20160)).toEqual({ value: 2, unit: 'weeks' });
    expect(minutesToBestUnit(90)).toEqual({ value: 90, unit: 'minutes' });
  });

  it('validates bounds (0..=40320) and deduplicates max 5 rules', () => {
    expect(validateReminderInput(4, 'weeks')).toEqual({
      valid: true,
      minutes: MAX_REMINDER_MINUTES,
    });
    expect(validateReminderInput(5, 'weeks')).toEqual({
      valid: false,
      minutes: 50400,
      errorCode: 'exceeds_max',
    });
    expect(validateReminderInput(-1, 'minutes')).toEqual({
      valid: false,
      minutes: 0,
      errorCode: 'negative',
    });

    const deduped = deduplicateAndCapReminders([
      { method: 'popup', minutes: 10 },
      { method: 'popup', minutes: 10 },
      { method: 'email', minutes: 10 },
      { method: 'popup', minutes: 60 },
      { method: 'popup', minutes: 120 },
      { method: 'popup', minutes: 1440 },
      { method: 'popup', minutes: 2880 },
    ]);
    expect(deduped.rules).toHaveLength(MAX_REMINDERS_PER_ENTITY);
    expect(deduped.hasOverflowCount).toBe(true);
  });

  it('resolves inheritance & keeps empty overrides silent (never injects fallback)', () => {
    const cal = {
      defaultReminders: [{ method: 'popup' as const, minutes: 30 }],
      allDayDefaultReminders: [{ method: 'popup' as const, minutes: 900 }],
    };

    expect(
      resolveEffectiveReminders(
        { isAllDay: false, useDefaultReminders: true, remindersOverrides: [] },
        cal,
      ),
    ).toEqual([{ method: 'popup', minutes: 30 }]);

    expect(
      resolveEffectiveReminders(
        { isAllDay: true, useDefaultReminders: true, remindersOverrides: [] },
        cal,
      ),
    ).toEqual([{ method: 'popup', minutes: 900 }]);

    // Empty custom override MUST stay silent
    expect(
      resolveEffectiveReminders(
        { isAllDay: false, useDefaultReminders: false, remindersOverrides: [] },
        cal,
      ),
    ).toEqual([]);

    // Declined events are always silent
    expect(
      resolveEffectiveReminders(
        {
          isAllDay: false,
          useDefaultReminders: true,
          remindersOverrides: [],
          selfRsvp: 'declined',
        },
        cal,
      ),
    ).toEqual([]);
  });

  it('formats Google Calendar bilingual reminder strings', () => {
    expect(formatReminderText({ method: 'popup', minutes: 10 }, 'id')).toBe('10 menit sebelumnya');
    expect(formatReminderText({ method: 'popup', minutes: 1440 }, 'id')).toBe('1 hari sebelumnya');
    expect(formatReminderText({ method: 'popup', minutes: 0 }, 'id')).toBe('Pada waktu acara');

    expect(formatReminderText({ method: 'popup', minutes: 10 }, 'en')).toBe('10 minutes before');
    expect(formatReminderText({ method: 'popup', minutes: 1440 }, 'en')).toBe('1 day before');
    expect(formatReminderText({ method: 'email', minutes: 60 }, 'en')).toBe('1 hour before (Email)');
  });
});
