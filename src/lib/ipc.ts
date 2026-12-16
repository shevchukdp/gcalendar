// Typed IPC boundary — the only bridge to Rust (spec §6).
// In plain-browser/dev mode (no Tauri) we fall back to demo data (Demo Mode).

import { resolveLocale } from "./i18n";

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
}

interface DemoConflict {
  id: string; event: string; field: string; local: string; remote: string;
}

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

/** Demo Mode fallback for every registered command (spec §6, Demo Mode). */
export function demo(cmd: string, args?: Record<string, unknown>): unknown {
  switch (cmd) {
    case "accounts_list":
      return [
        { id: "a1", provider: "google", account_email: "work@example.com", is_primary: true, status: "connected" },
        { id: "a2", provider: "google", account_email: "pers@example.com", is_primary: false, status: "connected" },
      ];
    case "calendars_list":
      return [
        { id: "c1", accountId: "primary", account: "a1", summary: "Work", timeZone: "Europe/Kyiv", primary: true, selected: true },
        { id: "c2", accountId: "secondary", account: "a2", summary: "Personal", timeZone: "Europe/Kyiv", primary: true, selected: true },
      ];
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
        demoTasks.push({ id, summary, done: false });
        return id;
      }
      if (mode === "all_day") {
        const day = new Date(startMs).toISOString().slice(0, 10);
        demoEvents.push({
          id, account, calendar, summary,
          start: `${day}T00:00:00Z`, end: `${day}T23:59:59Z`, allDay: true,
          conferences: [],
        });
        return id;
      }
      // "time": the Rust default duration is start + 30 min when end is omitted
      const endMs = args?.end ? Date.parse(String(args.end)) : startMs + 30 * 60000;
      demoEvents.push({
        id, account, calendar, summary,
        start: new Date(startMs).toISOString(),
        end: new Date(endMs).toISOString(),
        allDay: false,
        conferences: [],
      });
      return id;
    }
    default:
      return null;
  }
}
