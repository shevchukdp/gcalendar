import type { CalendarRecord, Language, ReminderMethod, ReminderRule, ReminderUnit } from './types';
import { fmt, getDict } from './locales/helpers';

export const MAX_REMINDER_MINUTES = 40_320; // 4 weeks (Google Calendar limit)
export const MAX_REMINDERS_PER_ENTITY = 5;

export const UNIT_MULTIPLIERS: Record<ReminderUnit, number> = {
  minutes: 1,
  hours: 60,
  days: 1_440,
  weeks: 10_080,
};

export interface ReminderValidationResult {
  valid: boolean;
  minutes: number;
  errorCode?: 'negative' | 'exceeds_max' | 'invalid_number';
}

export function unitToMinutes(value: number, unit: ReminderUnit): number {
  return Math.round(value * UNIT_MULTIPLIERS[unit]);
}

export function minutesToBestUnit(totalMinutes: number): { value: number; unit: ReminderUnit } {
  const mins = Math.max(0, Math.round(totalMinutes));
  if (mins === 0) return { value: 0, unit: 'minutes' };
  if (mins % UNIT_MULTIPLIERS.weeks === 0) {
    return { value: mins / UNIT_MULTIPLIERS.weeks, unit: 'weeks' };
  }
  if (mins % UNIT_MULTIPLIERS.days === 0) {
    return { value: mins / UNIT_MULTIPLIERS.days, unit: 'days' };
  }
  if (mins % UNIT_MULTIPLIERS.hours === 0) {
    return { value: mins / UNIT_MULTIPLIERS.hours, unit: 'hours' };
  }
  return { value: mins, unit: 'minutes' };
}

export function validateReminderInput(value: number, unit: ReminderUnit): ReminderValidationResult {
  if (!Number.isFinite(value) || Number.isNaN(value)) {
    return { valid: false, minutes: 0, errorCode: 'invalid_number' };
  }
  if (value < 0) {
    return { valid: false, minutes: 0, errorCode: 'negative' };
  }
  const minutes = unitToMinutes(value, unit);
  if (minutes > MAX_REMINDER_MINUTES) {
    return { valid: false, minutes, errorCode: 'exceeds_max' };
  }
  return { valid: true, minutes };
}

export function deduplicateAndCapReminders(rules: ReminderRule[]): {
  rules: ReminderRule[];
  hasOverflowCount: boolean;
  hasOverflowMinutes: boolean;
} {
  const seen = new Set<string>();
  const out: ReminderRule[] = [];
  let hasOverflowMinutes = false;

  for (const r of rules) {
    if (r.minutes < 0 || r.minutes > MAX_REMINDER_MINUTES) {
      hasOverflowMinutes = true;
      continue;
    }
    const key = `${r.method}:${r.minutes}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({ method: r.method, minutes: Math.round(r.minutes) });
    if (out.length >= MAX_REMINDERS_PER_ENTITY) break;
  }

  return {
    rules: out,
    hasOverflowCount: rules.length > MAX_REMINDERS_PER_ENTITY,
    hasOverflowMinutes,
  };
}

/**
 * Exact parity with Rust `resolve_effective_reminders`:
 * - Cancelled or declined events are silenced ([]).
 * - If useDefaultReminders: inherits calendar.allDayDefaultReminders or calendar.defaultReminders.
 * - If !useDefaultReminders: returns remindersOverrides as-is (empty stays silent; NEVER injects fallback).
 */
export function resolveEffectiveReminders(
  params: {
    isAllDay: boolean;
    useDefaultReminders: boolean;
    remindersOverrides: ReminderRule[];
    status?: string;
    selfRsvp?: string;
  },
  calendar: Pick<CalendarRecord, 'defaultReminders' | 'allDayDefaultReminders'> | null | undefined,
): ReminderRule[] {
  if (params.status === 'cancelled' || params.selfRsvp === 'declined') {
    return [];
  }
  if (params.useDefaultReminders) {
    if (!calendar) return [];
    return params.isAllDay ? [...calendar.allDayDefaultReminders] : [...calendar.defaultReminders];
  }
  return [...params.remindersOverrides];
}

export function formatReminderText(
  rule: ReminderRule,
  lang: Language,
  options?: { includeMethod?: boolean },
): string {
  const d = getDict(lang);
  const { value, unit } = minutesToBestUnit(rule.minutes);

  let base: string;
  if (rule.minutes === 0) {
    base = d.reminders.atTimeOfEvent;
  } else {
    const unitLabel =
      unit === 'weeks'
        ? lang === 'en' && value === 1
          ? 'week'
          : d.reminders.unitWeeks
        : unit === 'days'
          ? lang === 'en' && value === 1
            ? 'day'
            : d.reminders.unitDays
          : unit === 'hours'
            ? lang === 'en' && value === 1
              ? 'hour'
              : d.reminders.unitHours
            : lang === 'en' && value === 1
              ? 'minute'
              : d.reminders.unitMinutes;
    base = fmt(d.reminders.beforeFormat, { n: value, unit: unitLabel });
  }

  if (options?.includeMethod) {
    const methodLabel =
      rule.method === 'email' ? d.reminders.methodEmail : d.reminders.methodPopup;
    return `${methodLabel}: ${base}`;
  }
  if (rule.method === 'email') {
    return `${base} ${d.reminders.emailSuffix}`;
  }
  return base;
}

export function defaultNewReminderRule(existing: ReminderRule[]): ReminderRule {
  const candidates: ReminderRule[] = [
    { method: 'popup', minutes: 10 },
    { method: 'popup', minutes: 30 },
    { method: 'popup', minutes: 60 },
    { method: 'popup', minutes: 1440 },
    { method: 'email', minutes: 10 },
  ];
  for (const c of candidates) {
    if (!existing.some((r) => r.method === c.method && r.minutes === c.minutes)) {
      return c;
    }
  }
  return { method: 'popup', minutes: 15 };
}

export function methodLabel(method: ReminderMethod, lang: Language): string {
  const d = getDict(lang);
  return method === 'email' ? d.reminders.methodEmail : d.reminders.methodPopup;
}
