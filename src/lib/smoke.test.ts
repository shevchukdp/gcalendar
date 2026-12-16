import { describe, it, expect } from "vitest";
import {
  tr, fmtTime, resolveLocale, pluralForm, eventsCount,
  SUPPORTED, LAUNCH_LOCALES, EN, RU, UK, DE,
} from "./i18n";
import { monthMatrix, weekDays, snapMinutes, overlaps, firstWeekday, dayBounds } from "./time";

describe("i18n", () => {
  it("resolves locales with en fallback", () => {
    expect(resolveLocale("ru-UA")).toBe("ru");
    expect(resolveLocale("uk")).toBe("uk");
    expect(resolveLocale("zz")).toBe("en");
    expect(resolveLocale(null)).toBe("en");
  });

  it("all launch locales translate core keys", () => {
    for (const k of ["view.month", "today", "all_accounts", "quickadd"]) {
      expect(tr("en", k)).not.toBe(k);
      expect(tr("ru", k)).not.toBe(k);
      expect(tr("uk", k)).not.toBe(k);
    }
    expect(tr("ru", "today")).toBe("Сегодня");
    expect(tr("uk", "today")).toBe("Сьогодні");
  });

  it("falls back to en for missing keys", () => {
    expect(tr("ru", "definitely.missing.key")).toBe("definitely.missing.key");
  });

  it("new panel/nav keys match the Rust catalog (single ID source, spec §5.7)", () => {
    // Expected values are transcribed from crates/i18n/src/lib.rs (en/ru/uk + de overlay).
    expect(tr("en", "panel.calendars")).toBe("Calendar");
    expect(tr("ru", "panel.calendars")).toBe("Календарь");
    expect(tr("uk", "panel.calendars")).toBe("Календар");
    expect(tr("de", "panel.calendars")).toBe("Kalender");
    expect(tr("en", "panel.operate")).toBe("Operate");
    expect(tr("ru", "panel.operate")).toBe("Управление");
    expect(tr("uk", "panel.operate")).toBe("Керування");
    expect(tr("de", "panel.operate")).toBe("Bedienung");
    expect(tr("en", "panel.shortcuts")).toBe("Shortcuts");
    expect(tr("ru", "panel.shortcuts")).toBe("Горячие клавиши");
    expect(tr("uk", "panel.shortcuts")).toBe("Гарячі клавіші");
    expect(tr("de", "panel.shortcuts")).toBe("Tastenkürzel");
    expect(tr("en", "nav.next")).toBe("Next");
    expect(tr("ru", "nav.next")).toBe("Вперёд");
    expect(tr("uk", "nav.next")).toBe("Вперед");
    expect(tr("de", "nav.next")).toBe("Weiter");
    expect(tr("de", "panel.sidebar")).toBe("Seitenleiste");
    expect(tr("uk", "rrule.scope")).toBe("це / це та наступні / усі");
  });

  it("de is an additive partial overlay, like the Rust table()", () => {
    expect(tr("de", "view.month")).toBe("Monat");
    expect(tr("de", "today")).toBe("Heute");
    expect(tr("de", "view.agenda")).toBe("Agenda"); // falls back to en
    expect(SUPPORTED).toEqual(["en", "ru", "uk", "de"]);
    expect(tr("en", "app.title")).toBe("gcalendar");
    // 24 h for ru/uk/de, 12 h for en — same rule as prefers_24h; the 12 h
    // form matches the Rust short form byte for byte ("9:15 AM").
    const d = new Date(2026, 11, 15, 9, 15);
    expect(fmtTime(d, "de")).toBe("09:15");
    expect(fmtTime(d, "ru")).toBe("09:15");
    expect(fmtTime(d, "en")).toBe("9:15 AM");
  });

  it("plural categories for ru/uk", () => {
    expect(pluralForm(1)).toBe("one");
    expect(pluralForm(2)).toBe("few");
    expect(pluralForm(4)).toBe("few");
    expect(pluralForm(5)).toBe("many");
    expect(pluralForm(11)).toBe("many");
    expect(pluralForm(21)).toBe("one");
    expect(pluralForm(24)).toBe("few");
    expect(eventsCount("ru", 2)).toBe("2 события");
    expect(eventsCount("ru", 5)).toBe("5 событий");
    expect(eventsCount("uk", 21)).toBe("21 подія");
    expect(eventsCount("en", 1)).toBe("1 event");
    expect(eventsCount("en", 3)).toBe("3 events");
  });

  // ---- new keys (shortcuts / status line / sync thread / detail / validation) ----

  const NEW_KEYS = [
    // shortcuts (gcalendar_native::default_shortcuts ids)
    "shortcut.quick_add", "shortcut.search", "shortcut.create", "shortcut.view_day",
    "shortcut.view_week", "shortcut.view_month", "shortcut.view_agenda", "shortcut.today",
    "shortcut.toggle_sidebar", "shortcut.sync_now", "shortcut.dismiss",
    // period / status strip
    "period.agenda", "status.line", "status.taskbar.on", "status.taskbar.off",
    "status.snoozed", "policy.incremental", "policy.manual",
    // sync thread
    "sync.syncing", "sync.done", "sync.failed", "sync.db_error", "sync.runtime_error",
    "sync.revoked",
    // detail panel
    "detail.snap_motion", "motion.full", "motion.minimal", "motion.off",
    "conflict.reason.both",
    // validation
    "validation.summary", "validation.end_before_start", "validation.reminders_max",
    "validation.reminder_amount", "validation.color",
  ];

  it("key-set parity across the four TS catalogs (single ID source, spec §5.7)", () => {
    const enKeys = Object.keys(EN).sort();
    for (const [loc, cat] of [["ru", RU], ["uk", UK], ["de", DE]] as const) {
      expect(Object.keys(cat).sort(), `${loc} key set differs from en`).toEqual(enKeys);
    }
  });

  it("every new key is covered in all launch locales (and de overlay)", () => {
    for (const loc of LAUNCH_LOCALES) {
      for (const k of NEW_KEYS) {
        const v = tr(loc, k);
        expect(v, `${loc} missing ${k}`).not.toBe(k);
        expect(v.length, `${loc} empty ${k}`).toBeGreaterThan(0);
      }
    }
    // de overlay carries the new keys too
    for (const k of NEW_KEYS) {
      expect(tr("de", k), `de missing ${k}`).not.toBe(k);
    }
    // authoritative en values + real ru/uk translations
    expect(tr("en", "shortcut.create")).toBe("Create event");
    expect(tr("ru", "shortcut.create")).toBe("Создать событие");
    expect(tr("uk", "shortcut.create")).toBe("Створити подію");
    expect(tr("de", "shortcut.create")).toBe("Termin erstellen");
    expect(tr("en", "sync.revoked")).toBe("Access revoked");
    expect(tr("ru", "sync.revoked")).toBe("Доступ отозван");
    expect(tr("uk", "sync.revoked")).toBe("Доступ відкликано");
    expect(tr("en", "status.taskbar.on")).toBe("on");
    expect(tr("ru", "status.taskbar.off")).toBe("выкл");
    expect(tr("uk", "status.taskbar.on")).toBe("увімк");
    expect(tr("en", "policy.manual")).toBe("manual");
    expect(tr("ru", "policy.incremental")).toBe("инкрементально");
    expect(tr("uk", "policy.manual")).toBe("вручну");
    expect(tr("en", "motion.full")).toBe("full");
    expect(tr("ru", "motion.minimal")).toBe("минимальная");
    expect(tr("uk", "motion.off")).toBe("вимк");
    // validation en values must match the core validate() messages exactly
    expect(tr("en", "validation.summary")).toBe("summary is required");
    expect(tr("en", "validation.end_before_start")).toBe("end must not be before start");
    expect(tr("en", "validation.reminders_max")).toBe("at most 5 reminders per event");
    expect(tr("en", "validation.reminder_amount")).toBe("reminder amount must be 0..=40320 minutes");
    expect(tr("en", "validation.color")).toBe("color_id must be within the 11-color Google palette");
    expect(tr("ru", "validation.summary")).toBe("название обязательно");
    expect(tr("uk", "validation.summary")).toBe("назва обов’язкова");
  });

  it("status.line has exactly 13 positional placeholders in every locale", () => {
    const count = (s: string) => (s.match(/\{\}/g) ?? []).length;
    for (const loc of SUPPORTED) {
      expect(count(tr(loc, "status.line")), `${loc} status.line arg count`).toBe(13);
    }
  });

  it("multi-arg keys keep identical placeholder counts across locales", () => {
    const count = (s: string) => (s.match(/\{\}/g) ?? []).length;
    const multi: Array<[string, number]> = [
      ["period.agenda", 2],
      ["status.snoozed", 2],
      ["sync.done", 2],
      ["sync.failed", 1],
      ["sync.db_error", 1],
      ["sync.runtime_error", 1],
      ["detail.snap_motion", 2],
    ];
    for (const [k, n] of multi) {
      for (const loc of SUPPORTED) {
        expect(count(tr(loc, k)), `${loc} ${k} arg count`).toBe(n);
      }
    }
    // every other new key is placeholder-free
    for (const k of ["shortcut.create", "sync.syncing", "sync.revoked", "conflict.reason.both", "validation.color"]) {
      for (const loc of SUPPORTED) {
        expect(count(tr(loc, k)), `${loc} ${k} should have no placeholders`).toBe(0);
      }
    }
  });

  it("de overlay covers the new keys; untouched keys still fall back to en", () => {
    expect(tr("de", "period.agenda")).toBe("{} +{} T.");
    expect(tr("de", "status.taskbar.on")).toBe("ein");
    expect(tr("de", "status.taskbar.off")).toBe("aus");
    expect(tr("de", "policy.manual")).toBe("manuell");
    expect(tr("de", "policy.incremental")).toBe("inkrementell");
    expect(tr("de", "sync.syncing")).toBe("Synchronisiere…");
    expect(tr("de", "sync.revoked")).toBe("Zugriff widerrufen");
    expect(tr("de", "motion.off")).toBe("aus");
    // keys absent from the overlay keep falling back to en
    expect(tr("de", "conflict.title")).toBe("Conflict detected");
    expect(tr("de", "login.ok")).toBe("signed in {}");
  });
});

describe("time", () => {
  it("month matrix is full weeks starting Monday", () => {
    const m = monthMatrix(2026, 12, "ru");
    for (const w of m) {
      expect(w.length).toBe(7);
      expect(w[0].getUTCDay()).toBe(1); // Monday for ru
    }
    // Dec 2026 has 31 days → at least 5 weeks
    expect(m.length).toBeGreaterThanOrEqual(5);
  });

  it("every locale matrix starts on Monday", () => {
    for (const tag of ["en", "ru", "uk", "de"]) {
      expect(monthMatrix(2026, 12, tag)[0][0].getUTCDay()).toBe(firstWeekday(tag));
    }
  });

  it("weekDays returns 7 consecutive days", () => {
    const mon = new Date(Date.UTC(2026, 11, 14));
    const w = weekDays(mon);
    expect(w.length).toBe(7);
    expect(w[6].getUTCDate()).toBe(20);
  });

  it("snap and overlap helpers", () => {
    expect(snapMinutes(92, 15)).toBe(90);
    expect(snapMinutes(98, 15)).toBe(105);
    expect(overlaps({ start: 0, end: 10 }, { start: 9, end: 12 })).toBe(true);
    expect(overlaps({ start: 0, end: 10 }, { start: 10, end: 12 })).toBe(false);
  });

  it("day bounds follow the zone (spec §5.7)", () => {
    const [a, b] = dayBounds("Europe/Kyiv", 2026, 12, 15);
    // Kyiv is UTC+2 in winter → local 00:00 is 22:00Z the day before
    expect(new Date(a).toISOString()).toBe("2026-12-14T22:00:00.000Z");
    expect(new Date(b).toISOString()).toBe("2026-12-15T21:59:59.000Z");
    expect(b).toBeGreaterThan(a);
    // unknown zones fall back to UTC midnight, same as the Rust helper
    const [u] = dayBounds(undefined, 2026, 12, 15);
    expect(new Date(u).toISOString()).toBe("2026-12-15T00:00:00.000Z");
  });
});
