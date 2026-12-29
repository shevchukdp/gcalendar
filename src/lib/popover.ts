import {
  addDaysYmd,
  inferPlatformLabel,
  isSameLocalDay,
  parseYmd,
  toLocalYmd,
} from './locales/helpers';
import type { EventInstance, Language } from './types';

export interface AgendaDayGroup {
  ymd: string;
  date: Date;
  events: EventInstance[];
}

export interface PopoverPrimaryAction {
  kind: 'meeting' | 'location_url' | 'location_open' | 'open';
  label: string;
  url: string | null;
}

const MAX_LOCATION_LABEL_CHARS = 18;

function compareTimedEvents(a: EventInstance, b: EventInstance): number {
  const sDiff = Date.parse(a.startAt) - Date.parse(b.startAt);
  if (sDiff !== 0) return sDiff;
  const eDiff = Date.parse(a.endAt) - Date.parse(b.endAt);
  if (eDiff !== 0) return eDiff;
  return (a.summary || '').localeCompare(b.summary || '');
}

function compareDayEvents(a: EventInstance, b: EventInstance): number {
  if (a.isAllDay !== b.isAllDay) return a.isAllDay ? -1 : 1;
  return compareTimedEvents(a, b);
}

/**
 * Returns the earliest (first) reminder trigger timestamp in epoch ms for a timed event,
 * or `null` when the event has no effective reminders.
 */
export function getFirstReminderAtMs(ev: EventInstance): number | null {
  if (ev.isAllDay) return null;
  const startMs = Date.parse(ev.startAt);
  if (!Number.isFinite(startMs)) return null;
  if (!ev.effectiveReminders || ev.effectiveReminders.length === 0) return null;

  let maxMinutes = -1;
  for (const rule of ev.effectiveReminders) {
    if (typeof rule.minutes === 'number' && Number.isFinite(rule.minutes) && rule.minutes >= 0) {
      if (rule.minutes > maxMinutes) {
        maxMinutes = rule.minutes;
      }
    }
  }
  if (maxMinutes < 0) return null;
  return startMs - maxMinutes * 60_000;
}

/**
 * True when a timed event is currently in progress (`start <= now < end`).
 */
export function isEventRunning(ev: EventInstance, nowMs: number): boolean {
  if (ev.isAllDay || ev.status === 'cancelled' || ev.selfRsvp === 'declined') {
    return false;
  }
  const sMs = Date.parse(ev.startAt);
  const eMs = Date.parse(ev.endAt);
  return Number.isFinite(sMs) && Number.isFinite(eMs) && sMs <= nowMs && nowMs < eMs;
}

/**
 * True when an event belongs in the Popover Spotlight and is eligible for its
 * Join / Go to action button: either currently running (`start <= now < end`)
 * OR it starts today (local calendar day) and its earliest effective reminder
 * has already fired (`now >= firstReminderAtMs`).
 */
export function isSpotlightActive(ev: EventInstance, nowMs: number): boolean {
  if (ev.isAllDay || ev.status === 'cancelled' || ev.selfRsvp === 'declined') {
    return false;
  }
  const sMs = Date.parse(ev.startAt);
  const eMs = Date.parse(ev.endAt);
  if (!Number.isFinite(sMs) || !Number.isFinite(eMs) || eMs <= nowMs) {
    return false;
  }
  if (sMs <= nowMs) {
    return true;
  }
  if (!isSameLocalDay(new Date(sMs), new Date(nowMs))) {
    return false;
  }
  const firstReminderMs = getFirstReminderAtMs(ev);
  return firstReminderMs !== null && nowMs >= firstReminderMs;
}

/**
 * Collects all events currently eligible for the Popover Spotlight:
 * - any focused event from a notification (if not cancelled/ended)
 * - ALL currently running events (never bumped out by other upcoming events)
 * - ALL upcoming timed events whose first reminder has already fired
 *
 * Returns `[]` when nothing is running or reminder-triggered so the UI hides Spotlight cleanly.
 */
export function computeSpotlightEvents(
  events: readonly EventInstance[],
  nowMs: number,
  focusedEvent?: EventInstance | null,
): EventInstance[] {
  const active: EventInstance[] = [];
  const seen = new Set<string>();

  if (focusedEvent && focusedEvent.status !== 'cancelled') {
    const endMs = focusedEvent.isAllDay ? Number.POSITIVE_INFINITY : Date.parse(focusedEvent.endAt);
    if (focusedEvent.isAllDay || (Number.isFinite(endMs) && endMs > nowMs)) {
      active.push(focusedEvent);
      seen.add(focusedEvent.instanceKey);
    }
  }

  const qualifying = events
    .filter((ev) => !seen.has(ev.instanceKey) && isSpotlightActive(ev, nowMs))
    .sort((a, b) => {
      const aLive = isEventRunning(a, nowMs) ? 0 : 1;
      const bLive = isEventRunning(b, nowMs) ? 0 : 1;
      if (aLive !== bLive) return aLive - bLive;
      return compareTimedEvents(a, b);
    });

  for (const ev of qualifying) {
    seen.add(ev.instanceKey);
    active.push(ev);
  }

  return active;
}

function extractHttpUrlFromText(text: string): string | null {
  for (const line of text.split(/\r?\n/)) {
    for (const token of line.split(/\s+/)) {
      const stripped = token.replace(/^[([<"'`]+/, '');
      const lower = stripped.toLowerCase();
      if (lower.startsWith('http://') || lower.startsWith('https://')) {
        const cleaned = stripped.replace(/[.,;)\]>'"`]+$/, '');
        if (cleaned) return cleaned;
      }
    }
  }
  return null;
}

function truncateLabel(input: string, maxChars: number): string {
  const chars = Array.from(input);
  if (chars.length <= maxChars) return input;
  return `${chars.slice(0, maxChars - 1).join('')}…`;
}

/**
 * Mirrors desktop toast primary action resolution (`resolve_toast_primary_action`):
 * meeting URL -> Join <Platform>, location URL -> Go to <place>, location text -> Go to <place>,
 * fallback -> Go to Event.
 */
export function resolvePopoverPrimaryAction(
  ev: EventInstance,
  goToEventLabel = 'Go to Event',
  lang: Language = 'en',
): PopoverPrimaryAction {
  const meetingUrl = ev.meetingUrl?.trim();
  if (meetingUrl) {
    return {
      kind: 'meeting',
      label: inferPlatformLabel(meetingUrl, ev.meetingProvider, lang),
      url: meetingUrl,
    };
  }

  const firstLine = (ev.location || '')
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.length > 0);
  if (firstLine) {
    const normalized = firstLine.split(/\s+/).join(' ');
    const locationUrl = extractHttpUrlFromText(ev.location);
    const place = truncateLabel(normalized, MAX_LOCATION_LABEL_CHARS);
    if (locationUrl) {
      return {
        kind: 'location_url',
        label: `Go to ${place}`,
        url: locationUrl,
      };
    }
    return {
      kind: 'location_open',
      label: `Go to ${place}`,
      url: null,
    };
  }

  return {
    kind: 'open',
    label: goToEventLabel,
    url: null,
  };
}

/**
 * Filters events for the Popover "Upcoming" scope: non-cancelled, non-declined
 * timed events that haven't ended yet and all-day events still active today or later.
 */
export function filterUpcomingPopoverEvents(
  events: readonly EventInstance[],
  nowMs: number,
): EventInstance[] {
  const todayYmd = toLocalYmd(new Date(nowMs));
  return events.filter((ev) => {
    if (ev.status === 'cancelled' || ev.selfRsvp === 'declined') return false;
    if (ev.isAllDay) {
      const startYmd = ev.startAt.slice(0, 10);
      const endYmd = ev.endAt.slice(0, 10);
      if (!/^\d{4}-\d{2}-\d{2}$/.test(startYmd)) return false;
      return endYmd > startYmd ? endYmd > todayYmd : startYmd >= todayYmd;
    }
    const endMs = Date.parse(ev.endAt);
    return Number.isFinite(endMs) && endMs > nowMs;
  });
}

/**
 * Groups all non-cancelled events (all-day + timed, including multi-day spans)
 * by local `YYYY-MM-DD`, sorted chronologically by day and within each day.
 * Optionally omits events present in `excludeKeys` (and drops days that become empty).
 */
export function groupAgendaByLocalDay(
  events: readonly EventInstance[],
  excludeKeys?: ReadonlySet<string>,
): AgendaDayGroup[] {
  const byDay = new Map<string, EventInstance[]>();
  const dayKeys = new Map<string, Set<string>>();

  const pushDay = (ymd: string, ev: EventInstance) => {
    let seen = dayKeys.get(ymd);
    if (!seen) {
      seen = new Set();
      dayKeys.set(ymd, seen);
    }
    if (seen.has(ev.instanceKey)) return;
    seen.add(ev.instanceKey);

    const list = byDay.get(ymd);
    if (list) list.push(ev);
    else byDay.set(ymd, [ev]);
  };

  for (const ev of events) {
    if (ev.status === 'cancelled') continue;
    if (excludeKeys?.has(ev.instanceKey)) continue;
    if (ev.isAllDay) {
      const startYmd = ev.startAt.slice(0, 10);
      const endYmd = ev.endAt.slice(0, 10);
      if (!/^\d{4}-\d{2}-\d{2}$/.test(startYmd)) continue;
      if (!endYmd || endYmd <= startYmd) {
        pushDay(startYmd, ev);
      } else {
        let cur = startYmd;
        for (let step = 0; step < 60 && cur < endYmd; step++) {
          pushDay(cur, ev);
          cur = addDaysYmd(cur, 1);
        }
      }
    } else {
      const sMs = Date.parse(ev.startAt);
      const eMs = Date.parse(ev.endAt);
      if (!Number.isFinite(sMs) || !Number.isFinite(eMs)) continue;
      const startYmd = toLocalYmd(new Date(sMs));
      const endYmd = toLocalYmd(new Date(Math.max(sMs, eMs - 1)));
      let cur = startYmd;
      for (let step = 0; step < 31 && cur <= endYmd; step++) {
        pushDay(cur, ev);
        cur = addDaysYmd(cur, 1);
      }
    }
  }

  return Array.from(byDay.entries())
    .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
    .map(([ymd, list]) => ({
      ymd,
      date: parseYmd(ymd),
      events: [...list].sort(compareDayEvents),
    }));
}

/**
 * Finds today's day group key, or the nearest upcoming day key (falling back to the last past day).
 */
export function findTodayOrUpcomingGroupYmd(
  groups: readonly AgendaDayGroup[],
  nowMs: number,
): string | null {
  if (groups.length === 0) return null;
  const todayYmd = toLocalYmd(new Date(nowMs));
  const target = groups.find((g) => g.ymd >= todayYmd) ?? groups[groups.length - 1];
  return target?.ymd ?? null;
}
