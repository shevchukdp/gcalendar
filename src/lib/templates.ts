import type { EventTemplateDto, SaveEventTemplateInput } from './types';
import { pad2 } from './locales/helpers';

/**
 * Quick Add template prefill helpers (pure mirrors of the core template math):
 * a template snapshots the current Quick Add form and applying one prefill
 * sets the title, location, calendar and duration without touching the date.
 */
export function clampTemplateDuration(minutes: number): number {
  if (!Number.isFinite(minutes)) return 0;
  return Math.max(0, Math.trunc(minutes));
}

export function templateSnapshotFromQuickAdd(input: {
  name: string;
  title: string;
  location?: string;
  durationMinutes?: number;
  colorId?: string | null;
  calendarId?: string | null;
  recurrence?: string | null;
  remindersJson?: string | null;
}): SaveEventTemplateInput | null {
  const name = input.name.trim();
  if (!name) return null;
  return {
    name,
    title: input.title.trim(),
    description: '',
    location: (input.location ?? '').trim(),
    durationMinutes: clampTemplateDuration(input.durationMinutes ?? 0),
    colorId: input.colorId ?? null,
    calendarId: input.calendarId ?? null,
    recurrence: input.recurrence ?? null,
    remindersJson: input.remindersJson ?? null,
  };
}

export function parseTimeMinutes(value: string): number | null {
  const match = /^(\d{2}):(\d{2})$/.exec(value.trim());
  if (!match) return null;
  const hours = Number(match[1]);
  const minutes = Number(match[2]);
  if (hours < 0 || hours > 23 || minutes < 0 || minutes > 59) return null;
  return hours * 60 + minutes;
}

/** Duration between two Quick Add time fields; `00:00` end means next day. */
export function durationMinutesBetweenTimes(startTime: string, endTime: string): number {
  const start = parseTimeMinutes(startTime);
  const end = parseTimeMinutes(endTime);
  if (start === null || end === null) return 0;
  if (end === 0 && start !== 0) return 24 * 60 - start;
  return Math.max(0, end - start);
}

export function timeAfterDuration(
  startTime: string,
  durationMinutes: number,
): { time: string; crossesMidnight: boolean } | null {
  const start = parseTimeMinutes(startTime);
  if (start === null) return null;
  const duration = clampTemplateDuration(durationMinutes);
  const raw = start + duration;
  const dayMinutes = 24 * 60;
  const inDay = raw % dayMinutes;
  return {
    time: `${pad2(Math.floor(inDay / 60))}:${pad2(inDay % 60)}`,
    crossesMidnight: raw >= dayMinutes,
  };
}

export interface TemplatePrefill {
  title: string;
  description: string;
  location: string;
  durationMinutes: number;
  endMinutes: number;
  colorId: string | null;
  calendarId: string | null;
  recurrence: string | null;
  remindersJson: string | null;
}

/** Mirror of core `apply_template`: end = start + clamped duration. */
export function applyTemplate(template: EventTemplateDto, startMinutes: number): TemplatePrefill {
  const durationMinutes = clampTemplateDuration(template.durationMinutes);
  const start = Math.max(0, Math.floor(startMinutes));
  return {
    title: template.title,
    description: template.description,
    location: template.location,
    durationMinutes,
    endMinutes: start + durationMinutes,
    colorId: template.colorId,
    calendarId: template.calendarId,
    recurrence: template.recurrence,
    remindersJson: template.remindersJson,
  };
}

export interface QuickAddTemplatePrefill {
  title: string;
  location: string;
  calendarId: string | null;
  durationMinutes: number;
  endTime: string | null;
  crossesMidnight: boolean;
}

export function applyTemplateToQuickAdd(
  template: EventTemplateDto,
  startTime: string,
): QuickAddTemplatePrefill {
  const durationMinutes = clampTemplateDuration(template.durationMinutes);
  const next = durationMinutes > 0 ? timeAfterDuration(startTime, durationMinutes) : null;
  return {
    title: template.title,
    location: template.location,
    calendarId: template.calendarId,
    durationMinutes,
    endTime: next?.time ?? null,
    crossesMidnight: next?.crossesMidnight ?? false,
  };
}
