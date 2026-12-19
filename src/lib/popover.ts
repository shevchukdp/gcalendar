// Pure popover logic mirroring Tempora's src/lib/popover.ts, adapted to
// gcalendar's Event JSON shape (`events_list` returns camelCase rows with
// `conferences: [{ name, uri }]`, `location`, `mapsUrl`, no status/reminders).
// Everything here is deterministic: callers inject `now` (epoch ms / Date).

export interface ConferenceLink {
  name: string;
  uri: string;
}

export interface PopoverEvent {
  id: string;
  account: string;
  calendar: string;
  summary: string;
  start: string;
  end: string;
  allDay: boolean;
  location?: string | null;
  mapsUrl?: string | null;
  conferences?: readonly ConferenceLink[] | null;
  rrule?: string | null;
  /**
   * Optional fields tolerated when present. `events_list` does not emit them
   * today; spotlight/declined logic still honours them when a caller supplies
   * richer rows (e.g. a notification-focused event from the main store).
   */
  status?: string | null;
  selfRsvp?: string | null;
  reminders?: readonly { minutes?: number | null }[] | null;
}

export interface AgendaDayGroup {
  ymd: string;
  date: Date;
  events: PopoverEvent[];
}

export interface PopoverPrimaryAction {
  kind: "meeting" | "location_url" | "location_open" | "open";
  label: string;
  url: string | null;
  platform?: string;
  place?: string;
}

export interface PrimaryActionLabels {
  /** Fallback label when there is neither a meeting link nor a location. */
  goToEvent?: string;
  /** Template with one `{}` placeholder, e.g. "Join {}". */
  joinTemplate?: string;
  /** Template with one `{}` placeholder, e.g. "Go to {}". */
  goToTemplate?: string;
}

export interface PopoverCalendar {
  id: string;
  account: string;
  summary: string;
  primary?: boolean;
  selected?: boolean;
  timeZone?: string;
  /** Google calendarList access role (owner/writer/reader/freeBusyReader). */
  accessRole?: string;
}

/** D16: Quick Add targets must be writable (owner or writer). */
export function isWritableCalendar(calendar: PopoverCalendar): boolean {
  return calendar.accessRole === "owner" || calendar.accessRole === "writer";
}

/** Writable calendars for an account filter; null filter keeps all accounts. */
export function quickAddCalendars(
  calendars: readonly PopoverCalendar[],
  accountId?: string | null,
): PopoverCalendar[] {
  return calendarsForAccount(calendars, accountId).filter(isWritableCalendar);
}

export type QuickAddMode = "time" | "all_day" | "task";

export interface QuickAddRangeInput {
  mode: QuickAddMode;
  startDate: string;
  endDate: string;
  startTime: string;
  endTime: string;
}

export interface QuickAddRange {
  startAt: string;
  endAt: string;
}

export interface QuickAddDefaults {
  startDate: string;
  endDate: string;
  startTime: string;
  endTime: string;
}

export const MAX_LOCATION_LABEL_CHARS = 18;

export function pad2(n: number): string {
  return String(Math.trunc(n)).padStart(2, "0");
}

export function eventKey(ev: PopoverEvent): string {
  return ev.id;
}

export function toLocalYmd(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

export function parseYmdLocal(ymd: string): Date {
  const [y, m, d] = ymd.slice(0, 10).split("-").map(Number);
  return new Date(y || 1970, (m || 1) - 1, d || 1, 0, 0, 0, 0);
}

export function addDaysYmd(ymd: string, days: number): string {
  const d = parseYmdLocal(ymd);
  d.setDate(d.getDate() + days);
  return toLocalYmd(d);
}

export function isSameLocalDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

export function isEventCancelled(ev: PopoverEvent): boolean {
  return (ev.status ?? "").toLowerCase() === "cancelled";
}

export function isEventDeclined(ev: PopoverEvent): boolean {
  return (ev.selfRsvp ?? "").toLowerCase() === "declined";
}

function compareTimedEvents(a: PopoverEvent, b: PopoverEvent): number {
  const sDiff = Date.parse(a.start) - Date.parse(b.start);
  if (sDiff !== 0) return sDiff;
  const eDiff = Date.parse(a.end) - Date.parse(b.end);
  if (eDiff !== 0) return eDiff;
  const as = a.summary || "";
  const bs = b.summary || "";
  return as < bs ? -1 : as > bs ? 1 : 0;
}

function compareDayEvents(a: PopoverEvent, b: PopoverEvent): number {
  if (a.allDay !== b.allDay) return a.allDay ? -1 : 1;
  return compareTimedEvents(a, b);
}

/**
 * Earliest reminder trigger timestamp (epoch ms) for a timed event, or null
 * when the row carries no usable reminders. `events_list` rows have none, so
 * only explicit reminder arrays supplied by callers light this up.
 */
export function getFirstReminderAtMs(ev: PopoverEvent): number | null {
  if (ev.allDay) return null;
  const startMs = Date.parse(ev.start);
  if (!Number.isFinite(startMs)) return null;
  const rules = ev.reminders;
  if (!rules || rules.length === 0) return null;
  let maxMinutes = -1;
  for (const rule of rules) {
    const minutes = rule?.minutes;
    if (typeof minutes === "number" && Number.isFinite(minutes) && minutes >= 0 && minutes > maxMinutes) {
      maxMinutes = minutes;
    }
  }
  if (maxMinutes < 0) return null;
  return startMs - maxMinutes * 60_000;
}

/** True when a timed, non-cancelled, non-declined event is in progress. */
export function isEventRunning(ev: PopoverEvent, nowMs: number): boolean {
  if (ev.allDay || isEventCancelled(ev) || isEventDeclined(ev)) return false;
  const sMs = Date.parse(ev.start);
  const eMs = Date.parse(ev.end);
  return Number.isFinite(sMs) && Number.isFinite(eMs) && sMs <= nowMs && nowMs < eMs;
}

/**
 * Spotlight eligibility: a timed event is running right now, or it starts
 * today (local day) and its earliest reminder has already fired.
 */
export function isSpotlightActive(ev: PopoverEvent, nowMs: number): boolean {
  if (ev.allDay || isEventCancelled(ev) || isEventDeclined(ev)) return false;
  const sMs = Date.parse(ev.start);
  const eMs = Date.parse(ev.end);
  if (!Number.isFinite(sMs) || !Number.isFinite(eMs) || eMs <= nowMs) return false;
  if (sMs <= nowMs) return true;
  if (!isSameLocalDay(new Date(sMs), new Date(nowMs))) return false;
  const firstReminderMs = getFirstReminderAtMs(ev);
  return firstReminderMs !== null && nowMs >= firstReminderMs;
}

/**
 * Collects spotlight events: the focused event first (notification focus,
 * kept while not ended), then every running / reminder-triggered event,
 * running ones ahead of upcoming ones, deduped by event id.
 */
export function computeSpotlightEvents(
  events: readonly PopoverEvent[],
  nowMs: number,
  focusedEvent?: PopoverEvent | null,
): PopoverEvent[] {
  const active: PopoverEvent[] = [];
  const seen = new Set<string>();

  if (focusedEvent && !isEventCancelled(focusedEvent) && !isEventDeclined(focusedEvent)) {
    const endMs = focusedEvent.allDay ? Number.POSITIVE_INFINITY : Date.parse(focusedEvent.end);
    if (focusedEvent.allDay || (Number.isFinite(endMs) && endMs > nowMs)) {
      active.push(focusedEvent);
      seen.add(eventKey(focusedEvent));
    }
  }

  const qualifying = events
    .filter((ev) => !seen.has(eventKey(ev)) && isSpotlightActive(ev, nowMs))
    .sort((a, b) => {
      const aLive = isEventRunning(a, nowMs) ? 0 : 1;
      const bLive = isEventRunning(b, nowMs) ? 0 : 1;
      if (aLive !== bLive) return aLive - bLive;
      return compareTimedEvents(a, b);
    });

  for (const ev of qualifying) {
    if (seen.has(eventKey(ev))) continue;
    seen.add(eventKey(ev));
    active.push(ev);
  }
  return active;
}

function extractHttpUrlFromText(text: string): string | null {
  for (const line of text.split(/\r?\n/)) {
    for (const token of line.split(/\s+/)) {
      const stripped = token.replace(/^[([<"'`]+/, "");
      const lower = stripped.toLowerCase();
      if (lower.startsWith("http://") || lower.startsWith("https://")) {
        const cleaned = stripped.replace(/[.,;)\]>'"`]+$/, "");
        if (cleaned) return cleaned;
      }
    }
  }
  return null;
}

function truncateLabel(input: string, maxChars: number): string {
  const chars = Array.from(input);
  if (chars.length <= maxChars) return input;
  return `${chars.slice(0, maxChars - 1).join("")}…`;
}

function fillTemplate(template: string, value: string): string {
  return template.includes("{}") ? template.split("{}").join(value) : `${template} ${value}`;
}

const PROVIDER_HOSTS: readonly [RegExp, string][] = [
  [/(^|\.)meet\.google\.com$/i, "Meet"],
  [/(^|\.)zoom\.(us|com)$/i, "Zoom"],
  [/(^|\.)teams\.(microsoft|live)\.com$/i, "Teams"],
  [/(^|\.)webex\.com$/i, "Webex"],
  [/(^|\.)slack\.com$/i, "Slack"],
  [/(^|\.)discord\.(com|gg)$/i, "Discord"],
  [/(^|\.)jitsi\.org$/i, "Jitsi"],
  [/(^|\.)whereby\.com$/i, "Whereby"],
  [/(^|\.)gather\.town$/i, "Gather"],
  [/(^|\.)skype\.com$/i, "Skype"],
  [/(^|\.)chime\.aws$/i, "Chime"],
  [/(^|\.)gotomeeting\.com$/i, "GoTo"],
  [/(^|\.)bluejeans\.com$/i, "BlueJeans"],
];

/** Provider label from the conference name, else inferred from the URL host. */
export function inferPlatformLabel(
  name: string | null | undefined,
  url: string | null | undefined,
): string {
  const n = (name ?? "").trim();
  if (n) return n;
  const u = (url ?? "").trim();
  if (u) {
    try {
      const host = new URL(u).hostname.toLowerCase();
      for (const [pattern, label] of PROVIDER_HOSTS) {
        if (pattern.test(host)) return label;
      }
      const first = host.split(".").filter(Boolean)[0];
      if (first) return first.charAt(0).toUpperCase() + first.slice(1);
    } catch {
      // not a parseable URL — fall through to the generic label
    }
  }
  return "Meeting";
}

/**
 * Primary spotlight action:
 * conference URI -> Join {platform}, location URL -> Go to {place},
 * location text (with mapsUrl when present) -> Go to {place},
 * otherwise -> Go to Event (open in main).
 */
export function resolvePopoverPrimaryAction(
  ev: PopoverEvent,
  labels: PrimaryActionLabels = {},
): PopoverPrimaryAction {
  const goToEventLabel = labels.goToEvent ?? "Go to Event";
  const joinTemplate = labels.joinTemplate ?? "Join {}";
  const goToTemplate = labels.goToTemplate ?? "Go to {}";

  const conf = (ev.conferences ?? []).find((c) => (c?.uri ?? "").trim().length > 0);
  if (conf) {
    const uri = conf.uri.trim();
    const platform = inferPlatformLabel(conf.name, uri);
    return { kind: "meeting", label: fillTemplate(joinTemplate, platform), url: uri, platform };
  }

  const locationText = ev.location ?? "";
  const firstLine = locationText
    .split(/\r?\n/)
    .map((line) => line.trim())
    .find((line) => line.length > 0);
  if (firstLine) {
    const normalized = firstLine.split(/\s+/).join(" ");
    const place = truncateLabel(normalized, MAX_LOCATION_LABEL_CHARS);
    const locationUrl = extractHttpUrlFromText(locationText);
    if (locationUrl) {
      return { kind: "location_url", label: fillTemplate(goToTemplate, place), url: locationUrl, place };
    }
    const maps = (ev.mapsUrl ?? "").trim() || null;
    return { kind: "location_open", label: fillTemplate(goToTemplate, place), url: maps, place };
  }

  return { kind: "open", label: goToEventLabel, url: null };
}

/** Upcoming scope: active timed events and all-day events from today onward. */
export function filterUpcomingPopoverEvents(
  events: readonly PopoverEvent[],
  nowMs: number,
): PopoverEvent[] {
  const todayYmd = toLocalYmd(new Date(nowMs));
  return events.filter((ev) => {
    if (isEventCancelled(ev) || isEventDeclined(ev)) return false;
    if (ev.allDay) {
      const startYmd = ev.start.slice(0, 10);
      const endYmd = ev.end.slice(0, 10);
      if (!/^\d{4}-\d{2}-\d{2}$/.test(startYmd)) return false;
      return endYmd > startYmd ? endYmd > todayYmd : startYmd >= todayYmd;
    }
    const endMs = Date.parse(ev.end);
    return Number.isFinite(endMs) && endMs > nowMs;
  });
}

/**
 * Groups non-cancelled events by local `YYYY-MM-DD`, sorted chronologically
 * per day (all-day first, then timed by start/end/summary). Multi-day spans
 * appear on each day they cover. `excludeKeys` drops spotlight duplicates.
 */
export function groupAgendaByLocalDay(
  events: readonly PopoverEvent[],
  excludeKeys?: ReadonlySet<string>,
): AgendaDayGroup[] {
  const byDay = new Map<string, PopoverEvent[]>();
  const dayKeys = new Map<string, Set<string>>();

  const pushDay = (ymd: string, ev: PopoverEvent) => {
    let seen = dayKeys.get(ymd);
    if (!seen) {
      seen = new Set();
      dayKeys.set(ymd, seen);
    }
    const key = eventKey(ev);
    if (seen.has(key)) return;
    seen.add(key);
    const list = byDay.get(ymd);
    if (list) list.push(ev);
    else byDay.set(ymd, [ev]);
  };

  for (const ev of events) {
    if (isEventCancelled(ev)) continue;
    if (excludeKeys?.has(eventKey(ev))) continue;
    if (ev.allDay) {
      const startYmd = ev.start.slice(0, 10);
      const endYmd = ev.end.slice(0, 10);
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
      const sMs = Date.parse(ev.start);
      const eMs = Date.parse(ev.end);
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
      date: parseYmdLocal(ymd),
      events: [...list].sort(compareDayEvents),
    }));
}

/**
 * Today's group key when present, else the nearest upcoming day key,
 * falling back to the last past day (for the "Today" jump in All scope).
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

export interface CountdownUnits {
  h?: string;
  m?: string;
  s?: string;
}

/** Compact countdown: "1h 5m", "5m 03s", "45s" (clamped at zero). */
export function formatCountdown(
  targetMs: number,
  nowMs: number,
  units: CountdownUnits = {},
): string {
  const hU = units.h ?? "h";
  const mU = units.m ?? "m";
  const sU = units.s ?? "s";
  const diffSec = Math.max(0, Math.floor((targetMs - nowMs) / 1000));
  const hours = Math.floor(diffSec / 3600);
  const mins = Math.floor((diffSec % 3600) / 60);
  const secs = diffSec % 60;
  if (hours > 0) return `${hours}${hU} ${mins}${mU}`;
  if (mins > 0) return `${mins}${mU} ${pad2(secs)}${sU}`;
  return `${secs}${sU}`;
}

export type DayHeaderKind = "today" | "tomorrow" | "yesterday" | "other";

export function dayHeaderKind(ymd: string, todayYmd: string): DayHeaderKind {
  if (ymd === todayYmd) return "today";
  if (ymd === addDaysYmd(todayYmd, 1)) return "tomorrow";
  if (ymd === addDaysYmd(todayYmd, -1)) return "yesterday";
  return "other";
}

const YMD_RE = /^\d{4}-\d{2}-\d{2}$/;
const TIME_RE = /^(\d{2}):(\d{2})$/;

/**
 * Turns the step-2 form into ISO instants for `quick_add`.
 * Timed: local date + times (end 00:00 after a non-midnight start rolls to
 * the next day, like Tempora); all-day: UTC midnight of the calendar date
 * (matching the store's all-day rows). Returns null on invalid input.
 */
export function buildQuickAddRange(input: QuickAddRangeInput): QuickAddRange | null {
  if (!YMD_RE.test(input.startDate)) return null;

  if (input.mode === "all_day") {
    const validEnd = YMD_RE.test(input.endDate) && input.endDate >= input.startDate;
    const effEnd = validEnd ? input.endDate : input.startDate;
    return {
      startAt: `${input.startDate}T00:00:00.000Z`,
      endAt: `${addDaysYmd(effEnd, 1)}T00:00:00.000Z`,
    };
  }

  if (input.mode !== "time") return null;

  const st = TIME_RE.exec(input.startTime);
  const et = TIME_RE.exec(input.endTime);
  if (!st || !et) return null;

  const [sy, sm, sd] = input.startDate.split("-").map(Number);
  const start = new Date(sy, sm - 1, sd, Number(st[1]), Number(st[2]), 0, 0);
  const endDay =
    input.endTime === "00:00" && input.startTime !== "00:00"
      ? addDaysYmd(input.startDate, 1)
      : input.startDate;
  const [ey, em, ed] = endDay.split("-").map(Number);
  const end = new Date(ey, em - 1, ed, Number(et[1]), Number(et[2]), 0, 0);
  if (!(end.getTime() > start.getTime())) return null;
  return { startAt: start.toISOString(), endAt: end.toISOString() };
}

/** Default step-2 values: next full hour, one hour long. */
export function defaultQuickAddRange(now: Date): QuickAddDefaults {
  const start = new Date(
    now.getFullYear(),
    now.getMonth(),
    now.getDate(),
    now.getHours() + 1,
    0,
    0,
    0,
  );
  const end = new Date(start.getTime() + 3600_000);
  return {
    startDate: toLocalYmd(start),
    endDate: toLocalYmd(start),
    startTime: `${pad2(start.getHours())}:${pad2(start.getMinutes())}`,
    endTime: `${pad2(end.getHours())}:${pad2(end.getMinutes())}`,
  };
}

/** Calendars belonging to an account filter (all calendars when filter is null). */
export function calendarsForAccount(
  calendars: readonly PopoverCalendar[],
  accountId: string | null | undefined,
): PopoverCalendar[] {
  if (!accountId) return [...calendars];
  return calendars.filter((c) => c.account === accountId);
}

/** Default quick-add target: primary calendar of the filter, else selected, else first. */
export function pickDefaultCalendarId(
  calendars: readonly PopoverCalendar[],
  preferredAccountId?: string | null,
): string {
  const list = calendarsForAccount(calendars, preferredAccountId);
  const chosen = list.find((c) => c.primary) ?? list.find((c) => c.selected) ?? list[0];
  return chosen?.id ?? "";
}
