// Contract tests for the Demo Mode fallback of the typed IPC bridge (spec §6).
// These run in plain node: no __TAURI__ global is set, so `invoke` routes to `demo`.

import { describe, it, expect, beforeEach, afterEach } from "vitest";
import { invoke, demo, resetDemo, DEMO_COMMANDS } from "./ipc";
import { SUPPORTED } from "./i18n";

interface Acct { id: string; provider: string; account_email: string; is_primary: boolean; status: string }
interface Cal { id: string; accountId: string; account: string; summary: string; timeZone: string; primary: boolean; selected: boolean; accessRole: string }
interface Ev { id: string; account: string; calendar: string; summary: string; start: string; end: string; allDay: boolean; conferences: { name: string; uri: string }[] }
interface Task { id: string; summary: string; done: boolean }
interface Conflict { id: string; event: string; field: string; local: string; remote: string }

const DAY = "2026-12-15";

async function listEvents(args: Record<string, unknown> = {}) {
  return (await invoke<Ev[]>("events_list", { from: `${DAY}T00:00:00Z`, to: `${DAY}T23:59:59Z`, ...args })) ?? [];
}

describe("demo ipc bridge", () => {
  beforeEach(() => resetDemo());

  it("locale_list mirrors the supported locales", async () => {
    expect(await invoke<string[]>("locale_list")).toEqual(["en", "ru", "uk", "de"]);
  });

  it("sync commands answer without throwing", async () => {
    const now = await invoke<{ ok: boolean }>("sync_now");
    expect(now).toBeTruthy();
    expect(now.ok).toBe(true);
    expect(await invoke("sync_status")).toEqual({ pending: 0, state: "connected" });
  });

  it("accounts_list rows match the Account shape", async () => {
    const rows = (await invoke<Acct[]>("accounts_list")) ?? [];
    expect(rows).toHaveLength(2);
    for (const a of rows) {
      expect(a.provider).toBe("google");
      expect(a.status).toBe("connected");
      expect(typeof a.id).toBe("string");
      expect(a.account_email).toContain("@");
    }
    expect(rows.filter((a) => a.is_primary)).toHaveLength(1);
  });

  it("calendars_list rows reference known accounts", async () => {
    const accounts = (await invoke<Acct[]>("accounts_list")) ?? [];
    const cals = (await invoke<Cal[]>("calendars_list")) ?? [];
    expect(cals).toHaveLength(2);
    for (const c of cals) {
      expect(c.timeZone).toBe("Europe/Kyiv");
      expect(c.selected).toBe(true);
      expect(["owner", "writer", "reader", "freeBusyReader"]).toContain(c.accessRole);
      expect(accounts.some((a) => a.id === c.account)).toBe(true);
    }
    // D16: Quick Add only offers writable calendars; demo seeds are owner/writer.
    expect(cals.filter((c) => c.accessRole === "owner" || c.accessRole === "writer")).toHaveLength(2);
  });

  it("events_list uses SQL overlap semantics (start <= to && end >= from)", async () => {
    // touching boundaries are included, like the SQLite filter of the real command
    const touchingEnd = await listEvents({ to: `${DAY}T07:00:00Z` }); // to == d1.start
    expect(touchingEnd.map((e) => e.id)).toContain("d1");
    const touchingStart = await listEvents({ from: `${DAY}T07:15:00Z`, to: `${DAY}T12:00:00Z` }); // from == d1.end
    expect(touchingStart.map((e) => e.id)).toContain("d1");
    // fully outside on both sides → empty (next day has no seeds)
    const outside = await listEvents({ from: "2026-12-16T00:00:00Z", to: "2026-12-16T12:00:00Z" });
    expect(outside).toEqual([]);
  });

  it("events_list serialises timestamps with a +00:00 offset", async () => {
    for (const e of await listEvents()) {
      expect(e.start.endsWith("+00:00")).toBe(true);
      expect(e.end.endsWith("+00:00")).toBe(true);
    }
  });

  it("all-day events span the whole day and overlap any window inside it", async () => {
    const all = await listEvents();
    const ad = all.find((e) => e.allDay);
    expect(ad).toBeDefined();
    expect(ad?.start).toBe(`${DAY}T00:00:00+00:00`);
    expect(ad?.end).toBe(`${DAY}T23:59:59+00:00`);
    // a short mid-day window still contains the all-day event
    const mid = await listEvents({ from: `${DAY}T09:00:00Z`, to: `${DAY}T09:30:00Z` });
    expect(mid.map((e) => e.id)).toContain(ad?.id);
  });

  it("accountIds filter restricts to the selected accounts", async () => {
    const only = await listEvents({ accountIds: ["a2"] });
    expect(only.map((e) => e.summary)).toEqual(["Release freeze"]);
    const all = await listEvents({ accountIds: null });
    expect(all.length).toBeGreaterThan(only.length);
  });

  it("quick_add time mode creates a 30-minute event", async () => {
    const before = (await listEvents()).length;
    const id = (await invoke<string>("quick_add", {
      mode: "time", text: "Call", accountId: "a1", calendarId: "c1",
      start: `${DAY}T10:00:00Z`, end: null,
    }))!;
    expect(id).toMatch(/^demo-/);
    const after = await listEvents();
    expect(after).toHaveLength(before + 1);
    const made = after.find((e) => e.id === id)!;
    expect(made.summary).toBe("Call");
    expect(made.allDay).toBe(false);
    expect(Date.parse(made.end) - Date.parse(made.start)).toBe(30 * 60000);
    // D16 step-1 NL receipt uses the Rust-shaped parse command.
    expect(await invoke("quick_add_parse", { text: "" })).toBeNull();
    expect(await invoke("quick_add_parse", { text: "x", mode: "all_day" })).toBeNull();
    const parsed = await invoke<{
      receipt: string; confidence: string; title: string; start: string | null; allDay: boolean;
    }>("quick_add_parse", { text: "tomorrow 9:00 standup", mode: "time" });
    expect(parsed).toBeTruthy();
    expect(parsed!.confidence).toBe("medium");
    expect(parsed!.title).toBe("standup");
    expect(parsed!.allDay).toBe(false);
    expect(parsed!.start).toBeTruthy();
    expect(parsed!.receipt.length).toBeGreaterThan(0);
  });

  it("quick_add all_day mode creates a full-day event", async () => {
    const id = (await invoke<string>("quick_add", {
      mode: "all_day", text: "Holiday", accountId: "a1", calendarId: "c1",
      start: "2026-12-16T09:30:00Z",
    }))!;
    const made = (await listEvents({ from: "2026-12-16T00:00:00Z", to: "2026-12-16T23:59:59Z" }))
      .find((e) => e.id === id)!;
    expect(made.allDay).toBe(true);
    expect(made.start).toBe("2026-12-16T00:00:00+00:00");
    expect(made.end).toBe("2026-12-16T23:59:59+00:00");
  });

  it("quick_add task mode appends to tasks_list, not to events", async () => {
    const eventsBefore = (await listEvents()).length;
    const tasksBefore = ((await invoke<Task[]>("tasks_list")) ?? []).length;
    const id = (await invoke<string>("quick_add", {
      mode: "task", text: "Ship demo", accountId: "a1", calendarId: "c1",
    }))!;
    const tasks = (await invoke<Task[]>("tasks_list")) ?? [];
    expect(tasks).toHaveLength(tasksBefore + 1);
    const made = tasks.find((t) => t.id === id)!;
    expect(made.summary).toBe("Ship demo");
    expect(made.done).toBe(false);
    expect((await listEvents()).length).toBe(eventsBefore);
    // D16 task targets use the task-list picker command.
    const lists = (await invoke<{ id: string; title: string }[]>("task_lists_list")) ?? [];
    expect(lists.length).toBeGreaterThan(0);
  });

  it("resolve_conflict keeps the chosen side and drops the conflict", async () => {
    const before = (await invoke<Conflict[]>("conflicts_list")) ?? [];
    expect(before.length).toBeGreaterThanOrEqual(2);
    const remote = before.find((c) => c.id === "k1")!;
    expect(await invoke("resolve_conflict", { id: "k1", side: "remote" })).toBe(remote.remote);
    const local = before.find((c) => c.id === "k2")!;
    expect(await invoke("resolve_conflict", { id: "k2", side: "local" })).toBe(local.local);
    const after = (await invoke<Conflict[]>("conflicts_list")) ?? [];
    expect(after.map((c) => c.id)).not.toContain("k1");
    expect(after.map((c) => c.id)).not.toContain("k2");
    // resolving twice is a no-op returning null
    expect(await invoke("resolve_conflict", { id: "k1", side: "local" })).toBeNull();
  });

  it("unknown commands fall back to null", () => {
    expect(demo("no_such_command")).toBeNull();
  });
});

// ---------- command surface vs the real Tauri registry ----------

describe("command surface vs src-tauri/src/commands.rs", () => {
  // Transcribed from the `#[tauri::command]` registry (read-only cross-check).
  const RUST_COMMANDS = [
    "accounts_list", "accounts_add", "accounts_remove", "accounts_set_primary",
    "calendars_list",
    "events_list", "events_create", "events_update", "events_delete",
    "events_move", "events_copy", "events_split_series",
    "task_lists_list", "tasks_list", "tasks_set",
    "sync_now", "sync_status", "sync_backup",
    "conflicts_list", "conflicts_resolve",
    "settings_get", "settings_update", "locale_set", "locale_list",
    "quick_add", "quick_add_parse",
    "accounts_get_status",
    "native_show_toast", "native_taskbar_set_enabled",
    "shortcuts_set",
    "export_ics", "import_ics",
    "open_window",
  ];
  // Rust-registry names Demo Mode answers (the rest is `resolve_conflict`,
  // the legacy App.svelte alias — see the drift report).
  const IMPLEMENTED = [
    "accounts_list", "calendars_list", "events_list", "tasks_list",
    "conflicts_list", "conflicts_resolve",
    "locale_list", "locale_set", "settings_get", "settings_update",
    "sync_status", "sync_now", "quick_add", "quick_add_parse",
    "task_lists_list",
  ];
  // Known Demo Mode gaps at the time of writing — kept as an executable
  // ledger so the drift can only change by updating this test on purpose.
  const GAPS = [
    "accounts_add", "accounts_remove", "accounts_set_primary", "accounts_get_status",
    "events_create", "events_update", "events_delete", "events_move", "events_copy",
    "events_split_series",
    "tasks_set",
    "sync_backup",
    "native_show_toast", "native_taskbar_set_enabled",
    "shortcuts_set",
    "export_ics", "import_ics",
    "open_window",
  ];

  it("demo never invents command names outside the Rust registry", () => {
    const rustFaithful = DEMO_COMMANDS.filter((c) => c !== "resolve_conflict");
    for (const c of rustFaithful) expect(RUST_COMMANDS).toContain(c);
  });

  it("the implemented set and the gap ledger are exactly as recorded", () => {
    expect([...DEMO_COMMANDS].filter((c) => c !== "resolve_conflict").sort())
      .toEqual([...IMPLEMENTED].sort());
    expect(RUST_COMMANDS.filter((c) => !DEMO_COMMANDS.includes(c)).sort())
      .toEqual([...GAPS].sort());
    expect(IMPLEMENTED.length + GAPS.length).toBe(RUST_COMMANDS.length);
  });

  it("locale_list mirrors the TS catalog SUPPORTED locales", async () => {
    expect(await invoke<string[]>("locale_list")).toEqual(SUPPORTED);
  });

  it("every command the mirror UI calls is answered by demo", () => {
    // App.svelte / Popover.svelte / QuickAdd.svelte call exactly these.
    for (const c of [
      "accounts_list", "calendars_list", "events_list", "conflicts_list",
      "resolve_conflict", "locale_list", "sync_status", "sync_now", "quick_add",
      "quick_add_parse", "task_lists_list",
    ]) {
      expect(DEMO_COMMANDS).toContain(c);
    }
  });

  it("sync_status answers the Rust shape even when accountId is passed", async () => {
    // Rust requires `account_id`; demo has no per-account outbox and answers
    // the same `{ pending, state }` shape for any argument (documented drift).
    expect(await invoke("sync_status", { accountId: "a1" }))
      .toEqual({ pending: 0, state: "connected" });
  });
});

describe("conflicts_resolve (Rust-faithful name and args)", () => {
  beforeEach(() => resetDemo());

  it("drops the conflict row and resolves to undefined (Ok(()))", async () => {
    expect(await invoke("conflicts_resolve", { id: "k1", keepLocal: true })).toBeUndefined();
    expect(await invoke("conflicts_resolve", { id: "k2", keepLocal: false })).toBeUndefined();
    const after = (await invoke<Conflict[]>("conflicts_list")) ?? [];
    expect(after.map((c) => c.id)).not.toContain("k1");
    expect(after.map((c) => c.id)).not.toContain("k2");
  });

  it("unknown ids reject with the Rust error string, like Err(\"no such conflict\")", async () => {
    await expect(invoke("conflicts_resolve", { id: "nope", keepLocal: true }))
      .rejects.toBe("no such conflict");
    // the surviving conflicts are untouched by the failed resolve
    const after = (await invoke<Conflict[]>("conflicts_list")) ?? [];
    expect(after.map((c) => c.id)).toContain("k1");
  });

  it("coexists with the legacy resolve_conflict alias App.svelte uses", async () => {
    expect(await invoke("resolve_conflict", { id: "k1", side: "remote" })).toBeTruthy();
    expect((await invoke<Conflict[]>("conflicts_list")) ?? []).toHaveLength(1);
  });
});

describe("settings / locale Demo Mode fallbacks", () => {
  beforeEach(() => resetDemo());

  it("settings_get returns null for unknown keys and round-trips updates", async () => {
    expect(await invoke("settings_get", { key: "display_timezone" })).toBeNull();
    await invoke("settings_update", { key: "display_timezone", value: "Europe/Kyiv" });
    expect(await invoke("settings_get", { key: "display_timezone" })).toBe("Europe/Kyiv");
    // overwrite, like INSERT OR REPLACE in the Rust settings table
    await invoke("settings_update", { key: "display_timezone", value: "UTC" });
    expect(await invoke("settings_get", { key: "display_timezone" })).toBe("UTC");
  });

  it("locale_set resolves BCP-47 tags and persists ui_locale", async () => {
    expect(await invoke("locale_set", { tag: "uk-UA" })).toBe("uk");
    expect(await invoke("settings_get", { key: "ui_locale" })).toBe("uk");
    expect(await invoke("locale_set", { tag: "zz" })).toBe("en"); // en fallback
    expect(await invoke("settings_get", { key: "ui_locale" })).toBe("en");
    expect(await invoke("locale_set", { tag: "" })).toBe("en");
    expect(await invoke("locale_set", { tag: "de" })).toBe("de");
  });

  it("resetDemo clears the settings store", async () => {
    await invoke("settings_update", { key: "x", value: "1" });
    resetDemo();
    expect(await invoke("settings_get", { key: "x" })).toBeNull();
  });
});

describe("invoke bridge error shaping", () => {
  afterEach(() => {
    delete (globalThis as unknown as { __TAURI__?: unknown }).__TAURI__;
  });

  it("delegates to __TAURI__.core.invoke with (cmd, args) when present", async () => {
    const calls: [string, unknown][] = [];
    (globalThis as unknown as { __TAURI__: unknown }).__TAURI__ = {
      core: {
        invoke: async (cmd: string, args?: Record<string, unknown>) => {
          calls.push([cmd, args]);
          return { ok: true };
        },
      },
    };
    expect(await invoke("sync_now")).toEqual({ ok: true });
    expect(calls).toEqual([["sync_now", undefined]]);
    await invoke("events_list", { from: "2026-12-15T00:00:00Z", to: "2026-12-16T00:00:00Z" });
    expect(calls[1]).toEqual([
      "events_list",
      { from: "2026-12-15T00:00:00Z", to: "2026-12-16T00:00:00Z" },
    ]);
  });

  it("rejects with the Rust Err payload when the bridge rejects", async () => {
    (globalThis as unknown as { __TAURI__: unknown }).__TAURI__ = {
      core: { invoke: async () => Promise.reject("event not found") },
    };
    await expect(invoke("events_move", { id: "x", targetCalendarId: "c2" }))
      .rejects.toBe("event not found");
  });
});
