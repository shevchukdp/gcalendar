import type { CalendarRecord, EventInstance, TaskRecord } from './types';

export interface SearchFilterState {
  calendarIds: string[];
  from: string | null;
  to: string | null;
  colorIds: number[];
}

export interface SearchHitView {
  calendarId: string | null;
  timeMs: number | null;
  colorId: number | null;
}

export function emptySearchFilter(): SearchFilterState {
  return { calendarIds: [], from: null, to: null, colorIds: [] };
}

/** Parse the persisted `filter_json` contract (snake_case, like core SearchFilter). */
export function parseSearchFilterJson(raw: string): SearchFilterState {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return emptySearchFilter();
  }
  if (!parsed || typeof parsed !== 'object') return emptySearchFilter();
  const obj = parsed as Record<string, unknown>;
  const calendarIds = Array.isArray(obj.calendar_ids)
    ? obj.calendar_ids.filter((v): v is string => typeof v === 'string')
    : [];
  const colorIds = Array.isArray(obj.color_ids)
    ? obj.color_ids.filter(
        (v): v is number => typeof v === 'number' && Number.isInteger(v) && v >= 0 && v <= 255,
      )
    : [];
  const from = typeof obj.from === 'string' && obj.from.trim() ? obj.from : null;
  const to = typeof obj.to === 'string' && obj.to.trim() ? obj.to : null;
  return { calendarIds, from, to, colorIds };
}

export function serializeSearchFilter(filter: SearchFilterState): string {
  return JSON.stringify({
    calendar_ids: filter.calendarIds,
    from: filter.from ?? null,
    to: filter.to ?? null,
    color_ids: filter.colorIds,
  });
}

export function parsePaletteColorId(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const n = Number(trimmed);
  return n >= 1 && n <= 11 ? n : null;
}

export function parseHitTimeMs(raw: string | null | undefined): number | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const ms = trimmed.length === 10 ? Date.parse(`${trimmed}T00:00:00Z`) : Date.parse(trimmed);
  return Number.isFinite(ms) ? ms : null;
}

export function hitMatchesFilter(view: SearchHitView, filter: SearchFilterState): boolean {
  if (
    filter.calendarIds.length > 0 &&
    (view.calendarId === null || !filter.calendarIds.includes(view.calendarId))
  ) {
    return false;
  }

  const fromMs = filter.from ? parseHitTimeMs(filter.from) : null;
  const toMs = filter.to ? parseHitTimeMs(filter.to) : null;
  if (fromMs !== null || toMs !== null) {
    if (view.timeMs === null) return false;
    if (fromMs !== null && view.timeMs < fromMs) return false;
    if (toMs !== null && view.timeMs > toMs) return false;
  }

  if (
    filter.colorIds.length > 0 &&
    (view.colorId === null || !filter.colorIds.includes(view.colorId))
  ) {
    return false;
  }

  return true;
}

export function filterSearchItems<T>(
  items: T[],
  filter: SearchFilterState,
  view: (item: T) => SearchHitView,
): T[] {
  if (
    filter.calendarIds.length === 0 &&
    filter.from === null &&
    filter.to === null &&
    filter.colorIds.length === 0
  ) {
    return items.slice();
  }
  return items.filter((item) => hitMatchesFilter(view(item), filter));
}

export function filterSearchEvents(
  events: EventInstance[],
  filter: SearchFilterState,
): EventInstance[] {
  return filterSearchItems(events, filter, (ev) => ({
    calendarId: ev.calendarId,
    timeMs: parseHitTimeMs(ev.startAt),
    colorId: parsePaletteColorId(ev.colorId),
  }));
}

export function filterSearchTasks(
  tasks: TaskRecord[],
  filter: SearchFilterState,
): TaskRecord[] {
  return filterSearchItems(tasks, filter, (task) => ({
    calendarId: null,
    timeMs: parseHitTimeMs(task.dueDate),
    colorId: null,
  }));
}

export function filterSearchCalendars(
  calendars: CalendarRecord[],
  filter: SearchFilterState,
): CalendarRecord[] {
  return filterSearchItems(calendars, filter, (cal) => ({
    calendarId: cal.id,
    timeMs: null,
    colorId: parsePaletteColorId(cal.colorId),
  }));
}
