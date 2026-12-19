// Typed IPC boundary — the only bridge to Rust (spec §6).
// In plain-browser/dev mode (no Tauri) we fall back to demo data (Demo Mode).

import { fmtDate, fmtTime, resolveLocale, tr, type Locale } from "./i18n";

export interface TauriLike {
  core: { invoke: (cmd: string, args?: Record<string, unknown>) => Promise<unknown> };
}

/**
 * Command names Demo Mode answers. Cross-checked against the Rust
 * `#[tauri::command]` registry in src-tauri/src/commands.rs by ipc.test.ts.
 * `resolve_conflict` is a legacy alias kept for App.svelte; the Rust-faithful
 * name is `conflicts_resolve` (args `{ id, keepLocal }`).
 */
export const DEMO_COMMANDS: readonly string[] = [
  "accounts_list",
  "calendars_list",
  "events_list",
  "tasks_list",
  "conflicts_list",
  "resolve_conflict",
  "conflicts_resolve",
  "locale_list",
  "locale_set",
  "settings_get",
  "settings_update",
  "sync_status",
  "sync_now",
  "quick_add",
  "quick_add_parse",
  "task_lists_list",
];

const tauri = (): TauriLike | undefined => {
  const g = globalThis as unknown as { __TAURI__?: TauriLike; __TAURI_INTERNALS__?: unknown };
  return g.__TAURI__;
};

export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const t = tauri();
  if (t?.core?.invoke) {
    return (await t.core.invoke(cmd, args)) as T;
  }
  return demo(cmd, args) as T;
}

interface DemoEvent {
  id: string; account: string; calendar: string; summary: string;
  start: string; end: string; allDay: boolean; location?: string;
  mapsUrl?: string; conferences: { name: string; uri: string }[]; rrule?: string;
}

interface DemoTask {
  id: string; summary: string; done: boolean;
  taskListId?: string; notes?: string; due?: string;
}

interface DemoConflict {
  id: string; event: string; field: string; local: string; remote: string;
}

interface DemoTaskList {
  id: string; account: string; externalId: string | null; title: string;
}

const SEED_TASK_LISTS: DemoTaskList[] = [
  { id: "tl1", account: "a1", externalId: null, title: "Tasks" },
];

// Seeds mirror what the Rust shell inserts on first sync.
const SEED_EVENTS: DemoEvent[] = [
  {
    id: "d1", account: "a1", calendar: "c1", summary: "Standup",
    start: "2026-12-15T07:00:00Z", end: "2026-12-15T07:15:00Z", allDay: false,
    location: "Kyiv", mapsUrl: "https://www.google.com/maps/search/?api=1&query=Kyiv",
    conferences: [{ name: "Meet", uri: "https://meet.google.com/abc-defg" }],
    rrule: "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
  },
  {
    id: "d2", account: "a2", calendar: "c2", summary: "Release freeze",
    start: "2026-12-15T12:00:00Z", end: "2026-12-15T13:00:00Z", allDay: false,
    conferences: [{ name: "Zoom", uri: "https://zoom.us/j/1" }],
  },
  {
    // full-day event: [00:00:00, 23:59:59] of its date, same as the Rust store
    id: "d3", account: "a1", calendar: "c1", summary: "Kyiv freeze day",
    start: "2026-12-15T00:00:00Z", end: "2026-12-15T23:59:59Z", allDay: true,
    conferences: [],
  },
];

const SEED_TASKS: DemoTask[] = [
  { id: "t1", summary: "Prepare release notes", done: false },
];

const SEED_CONFLICTS: DemoConflict[] = [
  { id: "k1", event: "d2", field: "summary", local: "Release freeze", remote: "Code freeze" },
  { id: "k2", event: "d1", field: "location", local: "Kyiv", remote: "Kyiv, Ukraine" },
];

let demoEvents: DemoEvent[] = [...SEED_EVENTS];
let demoTasks: DemoTask[] = [...SEED_TASKS];
let demoConflicts: DemoConflict[] = [...SEED_CONFLICTS];
/** Stands in for the `settings` table (spec §5.4) in Demo Mode. */
const demoSettings = new Map<string, string>();
let seq = 0;

/** Restore the seeded demo state (used by the vitest contract tests). */
export function resetDemo(): void {
  demoEvents = [...SEED_EVENTS];
  demoTasks = [...SEED_TASKS];
  demoConflicts = [...SEED_CONFLICTS];
  demoSettings.clear();
  seq = 0;
}

interface DemoParse {
  receipt: string;
  confidence: "low" | "medium" | "high";
  title: string;
  start: string | null;
  end: string | null;
  allDay: boolean;
  durationMinutes: number | null;
  recurrenceHint: {
    freq: "daily" | "weekly";
    byday: number | null;
    count: number | null;
    rrule: string;
  } | null;
  calendarHint: string | null;
  location: string | null;
  warnings: string[];
}

function demoClock(hourText: string, minuteText: string | undefined, mer: string | undefined): { h: number; m: number } | null {
  let h = Number(hourText);
  const m = minuteText ? Number(minuteText) : 0;
  if (!Number.isFinite(h) || !Number.isFinite(m) || m < 0 || m > 59) return null;
  const suffix = mer?.toLowerCase();
  if (suffix === "am" || suffix === "pm") {
    if (h < 1 || h > 12) return null;
    if (suffix === "am" && h === 12) h = 0;
    else if (suffix === "pm" && h !== 12) h += 12;
  } else if (h > 23) {
    return null;
  }
  return { h, m };
}

/**
 * Small Demo Mode stand-in for the Rust `quick_add_parse` command. It keeps
 * the same receipt vocabulary and field shape so the Svelte Quick-Add card
 * renders a live receipt without Tauri, while the real shell delegates to the
 * full `gcalendar_core::nlp::parse_quick_add` parser.
 */
function demoQuickAddParse(text: string, mode?: string | null): DemoParse | null {
  const trimmed = text.trim();
  if (!trimmed || mode === "all_day") return null;
  const locale = resolveLocale(demoSettings.get("ui_locale") ?? "en");
  const today = new Date();
  const dayOffsets: Record<Locale, Record<string, number>> = {
    en: { today: 0, tomorrow: 1, yesterday: -1 },
    ru: { сегодня: 0, завтра: 1, вчера: -1 },
    uk: { сьогодні: 0, завтра: 1, вчора: -1 },
    de: { heute: 0, morgen: 1, gestern: -1 },
  };
  const recurWords: Record<Locale, Record<string, "daily" | "weekly">> = {
    en: { daily: "daily", weekly: "weekly" },
    ru: { ежедневно: "daily", еженедельно: "weekly" },
    uk: { щодня: "daily", щотижня: "weekly" },
    de: { täglich: "daily", wöchentlich: "weekly" },
  };

  let dayOffset: number | null = null;
  let recurrence: "daily" | "weekly" | null = null;
  let calendarHint: string | null = null;
  let location: string | null = null;
  let tags = 0;
  const remaining: string[] = [];
  for (const token of trimmed.split(/\s+/)) {
    if (token.startsWith("#") && token.length > 1) {
      tags++;
      if (calendarHint === null) calendarHint = token.slice(1);
      continue;
    }
    if (token.startsWith("@") && token.length > 1) {
      tags++;
      if (location === null) location = token.slice(1);
      continue;
    }
    const lower = token.toLowerCase();
    const offset = dayOffsets[locale][lower];
    if (dayOffset === null && offset !== undefined) {
      dayOffset = offset;
      continue;
    }
    const recur = recurWords[locale][lower];
    if (recurrence === null && recur !== undefined) {
      recurrence = recur;
      continue;
    }
    remaining.push(token);
  }

  const warnings: string[] = [];
  if (tags > 1) warnings.push("nlp.warn.multi_tag");

  let body = remaining.join(" ");
  let startClock: { h: number; m: number } | null = null;
  let endClock: { h: number; m: number } | null = null;
  let explicitRange = false;
  let durationMinutes: number | null = null;

  const rangeRe = /(\d{1,2})(?::(\d{2}))?\s*(am|pm)?\s*[-–]\s*(\d{1,2})(?::(\d{2}))?\s*(am|pm)?/i;
  const range = rangeRe.exec(body);
  if (range) {
    const a = demoClock(range[1], range[2], range[3]);
    const b = demoClock(range[4], range[5], range[6]);
    if (a && b) {
      startClock = a;
      endClock = b;
      explicitRange = true;
      body = (body.slice(0, range.index) + " " + body.slice(range.index + range[0].length)).trim();
    }
  }
  const singleRe = /(?:^|\s)(\d{1,2})(?::(\d{2}))?\s*(am|pm)?(?=\s|$)/i;
  const single = singleRe.exec(body);
  if (!startClock && single) {
    const c = demoClock(single[1], single[2], single[3]);
    if (c) {
      startClock = c;
      body = (body.slice(0, single.index) + " " + body.slice(single.index + single[0].length)).trim();
    }
  }
  const durationRe = /(?:^|\s)(\d+)\s*(m|min|minutes|мин|минуты|хв|хвилин|h|hour|hours|ч|час|часа|часов|std|stunden)(?=\s|$)/i;
  const dur = durationRe.exec(body);
  if (dur) {
    const unit = dur[2].toLowerCase();
    const isHour = ["h", "hour", "hours", "ч", "час", "часа", "часов", "std", "stunden"].includes(unit);
    durationMinutes = Number(dur[1]) * (isHour ? 60 : 1);
    body = (body.slice(0, dur.index) + " " + body.slice(dur.index + dur[0].length)).trim();
  }

  const title = body.replace(/\s+/g, " ").trim();
  const base = new Date(today.getFullYear(), today.getMonth(), today.getDate() + (dayOffset ?? 0));
  let start: Date | null = null;
  let end: Date | null = null;
  let allDay = false;
  if (startClock) {
    start = new Date(base.getFullYear(), base.getMonth(), base.getDate(), startClock.h, startClock.m, 0, 0);
    if (endClock) {
      end = new Date(base.getFullYear(), base.getMonth(), base.getDate(), endClock.h, endClock.m, 0, 0);
      if (end.getTime() <= start.getTime()) end = new Date(end.getTime() + 24 * 60 * 60000);
    } else {
      const mins = durationMinutes ?? 60;
      end = new Date(start.getTime() + mins * 60000);
    }
  } else if (dayOffset !== null) {
    start = new Date(base.getFullYear(), base.getMonth(), base.getDate(), 0, 0, 0, 0);
    end = new Date(start.getTime() + 24 * 60 * 60000 - 1000);
    allDay = true;
  }

  const confidence: DemoParse["confidence"] = allDay || explicitRange || (startClock && durationMinutes !== null)
    ? "high"
    : startClock || durationMinutes !== null
      ? "medium"
      : "low";

  const parts: string[] = [];
  const todayYmd = `${today.getFullYear()}-${String(today.getMonth() + 1).padStart(2, "0")}-${String(today.getDate()).padStart(2, "0")}`;
  if (allDay && start) {
    const dayLabel = fmtDate(start, locale);
    parts.push(`${tr(locale, "nlp.receipt.all_day")} · ${dayLabel}`);
  } else if (start && end) {
    const when = tr(locale, "nlp.receipt.when")
      .replace("{}", fmtTime(start, locale))
      .replace("{}", fmtTime(end, locale));
    const startYmd = `${start.getFullYear()}-${String(start.getMonth() + 1).padStart(2, "0")}-${String(start.getDate()).padStart(2, "0")}`;
    parts.push(startYmd === todayYmd ? when : `${fmtDate(start, locale)} · ${when}`);
  }
  if (recurrence) {
    const phrase = tr(locale, recurrence === "daily" ? "nlp.recur.daily" : "nlp.recur.weekly");
    parts.push(tr(locale, "nlp.receipt.repeats").replace("{}", phrase));
  }
  if (calendarHint) parts.push(tr(locale, "nlp.receipt.calendar").replace("{}", calendarHint));
  if (location) parts.push(tr(locale, "nlp.receipt.location").replace("{}", location));
  for (const w of warnings) parts.push(tr(locale, w));

  return {
    receipt: parts.join(" · "),
    confidence,
    title,
    start: start ? start.toISOString() : null,
    end: end ? end.toISOString() : null,
    allDay,
    durationMinutes,
    recurrenceHint: recurrence
      ? {
          freq: recurrence,
          byday: null,
          count: null,
          rrule: recurrence === "daily" ? "FREQ=DAILY" : "FREQ=WEEKLY",
        }
      : null,
    calendarHint,
    location,
    warnings,
  };
}

/** Demo Mode fallback for every registered command (spec §6, Demo Mode). */
export function demo(cmd: string, args?: Record<string, unknown>): unknown {
  switch (cmd) {
    case "accounts_list":
      return [
        { id: "a1", provider: "google", account_email: "work@example.com", is_primary: true, status: "connected" },
        { id: "a2", provider: "google", account_email: "pers@example.com", is_primary: false, status: "connected" },
      ];
    case "calendars_list": {
      const ids = args?.accountIds as string[] | undefined;
      return [
        { id: "c1", accountId: "primary", account: "a1", summary: "Work", timeZone: "Europe/Kyiv", primary: true, selected: true, accessRole: "owner" },
        { id: "c2", accountId: "secondary", account: "a2", summary: "Personal", timeZone: "Europe/Kyiv", primary: true, selected: true, accessRole: "writer" },
      ].filter((c) => !ids || ids.length === 0 || ids.includes(c.account));
    }
    case "task_lists_list":
      return [...SEED_TASK_LISTS];
    case "events_list": {
      // overlap semantics, identical to the SQL filter of the real command
      const from = Date.parse(String(args?.from ?? "0001-01-01T00:00:00Z"));
      const to = Date.parse(String(args?.to ?? "9999-12-31T23:59:59Z"));
      const ids = args?.accountIds as string[] | undefined;
      return demoEvents
        .filter(
          (e) =>
            (!ids || ids.length === 0 || ids.includes(e.account)) &&
            Date.parse(e.start) <= to &&
            Date.parse(e.end) >= from,
        )
        // the shell serialises with to_rfc3339(), i.e. a "+00:00" offset
        .map((e) => ({
          ...e,
          start: e.start.replace("Z", "+00:00"),
          end: e.end.replace("Z", "+00:00"),
        }));
    }
    case "tasks_list":
      return [...demoTasks];
    case "conflicts_list":
      return [...demoConflicts];
    case "resolve_conflict": {
      // Legacy alias used by App.svelte: keep the chosen side, drop the
      // conflict. Unknown ids resolve to null here (historical behaviour);
      // prefer `conflicts_resolve` for the Rust-faithful contract below.
      const id = String(args?.id ?? "");
      const side = String(args?.side ?? "local");
      const idx = demoConflicts.findIndex((c) => c.id === id);
      if (idx === -1) return null;
      const [chosen] = demoConflicts.splice(idx, 1);
      return side === "remote" ? chosen.remote : chosen.local;
    }
    case "conflicts_resolve": {
      // Rust-faithful name/args (`conflicts_resolve(id, keep_local)` in
      // commands.rs): the conflict row is dropped either way; `keepLocal`
      // only decides whether the local snapshot is re-enqueued to the outbox
      // (invisible in Demo Mode). Like the Rust `Result<_, String>`, an
      // unknown id rejects `invoke` with the plain error string.
      const id = String(args?.id ?? "");
      const idx = demoConflicts.findIndex((c) => c.id === id);
      if (idx === -1) throw "no such conflict";
      demoConflicts.splice(idx, 1);
      return undefined;
    }
    case "locale_list":
      return ["en", "ru", "uk", "de"];
    case "locale_set": {
      // resolves like `gcalendar_i18n::resolve_locale` and persists under
      // `ui_locale`, exactly as the Rust command does
      const resolved = resolveLocale(String(args?.tag ?? ""));
      demoSettings.set("ui_locale", resolved);
      return resolved;
    }
    case "settings_get":
      return demoSettings.get(String(args?.key ?? "")) ?? null;
    case "settings_update":
      demoSettings.set(String(args?.key ?? ""), String(args?.value ?? ""));
      return undefined;
    case "sync_status":
      return { pending: 0, state: "connected" };
    case "sync_now":
      return { ok: true };
    case "quick_add": {
      const mode = String(args?.mode ?? "time");
      const summary = String(args?.text ?? "");
      const account = String(args?.accountId ?? "a1");
      const calendar = String(args?.calendarId ?? "c1");
      const startMs = args?.start ? Date.parse(String(args.start)) || Date.now() : Date.now();
      const id = `demo-${++seq}`;
      if (mode === "task") {
        demoTasks.push({
          id, summary, done: false,
          taskListId: args?.taskListId ? String(args.taskListId) : undefined,
          notes: args?.notes ? String(args.notes) : undefined,
          due: args?.due ? String(args.due) : undefined,
        });
        return id;
      }
      const location = args?.location ? String(args.location) : undefined;
      if (mode === "all_day") {
        const day = new Date(startMs).toISOString().slice(0, 10);
        demoEvents.push({
          id, account, calendar, summary, location,
          start: `${day}T00:00:00Z`, end: `${day}T23:59:59Z`, allDay: true,
          conferences: [],
        });
        return id;
      }
      // "time": the Rust default duration is start + 30 min when end is omitted
      const endMs = args?.end ? Date.parse(String(args.end)) : startMs + 30 * 60000;
      demoEvents.push({
        id, account, calendar, summary, location,
        start: new Date(startMs).toISOString(),
        end: new Date(endMs).toISOString(),
        allDay: false,
        conferences: [],
      });
      return id;
    }
    case "quick_add_parse":
      return demoQuickAddParse(
        String(args?.text ?? ""),
        args?.mode == null ? null : String(args.mode),
      );
    default:
      return null;
  }
}
