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

  it("de covers the full key set, like the Rust table()", () => {
    expect(tr("de", "view.month")).toBe("Monat");
    expect(tr("de", "today")).toBe("Heute");
    expect(tr("de", "view.agenda")).toBe("Agenda"); // German form of the en key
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

  it("calendar delete dialog keys exist in every locale (task D34)", () => {
    const keys = [
      "calendars.delete_title", "calendars.delete_confirm",
      "calendars.delete_events_count.one", "calendars.delete_events_count.few",
      "calendars.delete_events_count.many", "calendars.delete_events_count.other",
      "calendars.delete_pending", "calendars.delete_primary_blocked",
      "calendars.delete_action", "calendars.delete_cancel",
    ];
    for (const loc of SUPPORTED) {
      for (const k of keys) {
        expect(tr(loc, k), `${loc} ${k}`).not.toBe(k);
      }
    }
    expect(tr("de", "calendars.delete_cancel")).toBe("Abbrechen");
    expect(tr("ru", "calendars.delete_events_count.few")).toContain("{}");
    expect(tr("uk", "calendars.delete_primary_blocked")).toBe("Основний календар видалити не можна.");
  });

  // ---- new keys (shortcuts / status line / sync thread / detail / validation) ----

  const NEW_KEYS = [
    // shortcuts (gcalendar_native::default_shortcuts ids)
    "shortcut.quick_add", "shortcut.search", "shortcut.search_hint", "shortcut.create",
    "shortcut.view_day", "shortcut.view_week", "shortcut.view_month", "shortcut.view_agenda",
    "shortcut.today", "shortcut.toggle_sidebar", "shortcut.sync_now", "shortcut.dismiss",
    // period / status strip
    "period.agenda", "status.line", "status.taskbar.on", "status.taskbar.off",
    "status.snoozed", "policy.incremental", "policy.manual",
    // sync thread
    "sync.syncing", "sync.done", "sync.failed", "sync.db_error", "sync.runtime_error",
    "sync.revoked",
    // detail panel
    "detail.snap_motion", "motion.full", "motion.minimal", "motion.reduced", "motion.off",
    "tasks.deleted_undo",
    "conflict.reason.both",
    // validation
    "validation.summary", "validation.end_before_start", "validation.reminders_max",
    "validation.reminder_amount", "validation.color",
    // Tauri command errors and the Svelte mirror labels
    "conflict.keep_remote", "login.keyring_failed",
    "create.drag_hint", "create.created", "grid.moved_calendar", "quickadd.default_title", "quickadd.default_task_title",
    "err.no_port", "err.userinfo_failed", "err.id_required", "err.no_conflict",
    "err.no_account", "err.not_directory", "err.event_not_found", "err.network",
    // Obsidian Phase 1 (ROADMAP-0.3): read-only vault connector
    "obsidian.section", "obsidian.enable", "obsidian.vault_path", "obsidian.note_folder",
    "obsidian.rescan", "obsidian.badge", "obsidian.daily_note", "obsidian.daily_note_missing",
    "obsidian.no_daily_notes", "obsidian.scan_ok", "obsidian.err_no_path", "obsidian.err_not_found",
    "obsidian.err_not_dir", "obsidian.err_not_vault", "obsidian.read_only",
    // 0.5.2 ICS import (modal + status-line summary)
    "ics.import", "ics.title", "ics.path_hint", "ics.cancel", "ics.path_required",
    "ics.parse_error", "ics.no_events", "ics.imported", "ics.skipped", "ics.failed",
    // 0.4.3 Quick-Add NLP recurrence + expanded presets
    "quickadd.schedule.recurrence_hint",
    "rec.preset.every_2_weeks", "rec.preset.monthly_day_1",
    // 0.5.3: backup & restore (settings-drawer section + path modal)
    "settings.section_backup", "backup.export", "backup.restore", "backup.title",
    // 0.38.0 settings Sync issues section
    "settings.section_sync_issues", "settings.no_sync_issues", "settings.sync_issue_clear",
    "backup.path_label", "backup.export_hint", "backup.restore_hint", "backup.confirm",
    "backup.confirm_restore", "backup.cancel", "backup.export_ok", "backup.restore_ok",
    "backup.inspect_line", "backup.corrupt", "backup.version_mismatch",
    // 0.5.1 + 0.6.0 event templates (save/apply/delete in Quick Add)
    "templates.title", "templates.save", "templates.apply", "templates.empty",
    "templates.name_prompt", "templates.delete",
    // 0.13.0 safe deletes (template + recurring-series confirm) and save-event-as-template
    "templates.delete_title", "templates.delete_confirm", "templates.saved",
    "templates.save_event", "events.delete_series_title",
    "events.delete_series_confirm", "events.delete_series_action",
    // 0.7.0 search colour chips (multi-select OR over SearchFilter.color_ids)
    "search.filter.color_all",
    // 0.8.0 colour filter chip label (was missing from the smoke list)
    "search.filter.color",
    // 0.11.0 user-defined custom event colours
    "colors.custom", "colors.add_custom", "settings.custom_colors",
    "settings.custom_colors_empty",
    // 0.10.0 duplicate action (detail panel copy glyph + title suffix)
    "event.duplicate", "event.duplicate_suffix",
    // 0.9.0 occurrence exceptions (detail panel: skip / end this and following)
    "rec.skip_this", "rec.end_this_and_following",
    // 0.15.0 undo toasts for the safe deletes (template + recurring series)
    "templates.deleted_undo", "events.series_deleted_undo",
    // 0.14.0 convert one-off events into recurring series
    "rec.make_recurring", "rec.make_recurring.title", "rec.make_recurring.week_days",
    "rec.make_recurring.confirm", "rec.make_recurring.cancel",
    // 0.16.0 make-it-one-off
    "rec.make_one_off", "rec.make_one_off_title", "rec.make_one_off_exdate_confirm",
    // 0.17.0 partial-sync warning line
    "sync.partial",
    // 0.19.0 durable sync-issue records (sidebar chip tooltip)
    "sync.issues",
    // 0.23.0 network proxy (settings-drawer section + live-commit gate)
    "settings.section_proxy", "settings.proxy_label", "settings.proxy_hint",
    "settings.proxy_invalid",
    // 0.24.0 sync log window (on/off setting + floating log panel)
    "settings.log_window_label", "settings.log_window_hint",
    "synclog.title", "synclog.recent", "synclog.issues", "synclog.empty",
    // 0.28.0 (P17) event hover-preview popover (Remind pill)
    "preview.remind",
    // 0.32.0 (P29-P31) search rows + palette actions group + date-jump row
    "search.jump_to", "palette.actions",
    "palette.action.new_event", "palette.action.quick_add",
    "palette.action.cycle_theme", "palette.action.toggle_density",
    "palette.action.cycle_animation", "palette.action.cycle_language",
    "palette.action.sync", "palette.density.compact", "palette.density.comfortable",
    // 0.33.0 (P32) inline task edit card (tasks rail)
    "task.edit.hint", "task.edit.cancel", "task.edit.save",
    "task.edit.notes_ph", "task.edit.due_ph",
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
    // command errors and mirror labels have explicit translations too
    expect(tr("en", "conflict.keep_remote")).toBe("Keep remote");
    expect(tr("ru", "conflict.keep_remote")).toBe("Оставить удалённую версию");
    expect(tr("uk", "conflict.keep_remote")).toBe("Зберегти віддалену версію");
    expect(tr("de", "conflict.keep_remote")).toBe("Remote-Version behalten");
    expect(tr("en", "shortcut.search_hint")).toBe("Search (Ctrl+K)");
    expect(tr("de", "shortcut.search_hint")).toBe("Suchen (Ctrl+K)");
    expect(tr("en", "settings.section_sync_issues")).toBe("Sync issues");
    expect(tr("en", "settings.no_sync_issues")).toBe("No sync issues");
    expect(tr("en", "settings.sync_issue_clear")).toBe("Clear issue");
    expect(tr("ru", "settings.section_sync_issues")).toBe("Проблемы синхронизации");
    expect(tr("uk", "settings.section_sync_issues")).toBe("Проблеми синхронізації");
    expect(tr("de", "settings.sync_issue_clear")).toBe("Sync-Problem entfernen");
    expect(tr("en", "tasks.deleted_undo")).toBe("Task deleted");
    expect(tr("ru", "tasks.deleted_undo")).toBe("Задача удалена");
    expect(tr("uk", "tasks.deleted_undo")).toBe("Завдання видалено");
    expect(tr("de", "tasks.deleted_undo")).toBe("Aufgabe gelöscht");
    expect(tr("en", "grid.moved_calendar")).toBe("Event moved to calendar “{}”");
    expect(tr("ru", "grid.moved_calendar")).toBe("Событие перемещено в календарь «{}»");
    expect(tr("uk", "grid.moved_calendar")).toBe("Подію переміщено в календар «{}»");
    expect(tr("de", "grid.moved_calendar")).toBe("Termin verschoben nach Kalender „{}“");
    expect(tr("en", "err.not_directory")).toBe("not a directory: {}");
    expect(tr("ru", "err.network")).toBe("ошибка сети: {}");
    expect(tr("uk", "err.id_required")).toBe("потрібен ідентифікатор");
    expect(tr("de", "err.event_not_found")).toBe("Termin nicht gefunden");
    // 0.10.0 duplicate action values
    expect(tr("en", "event.duplicate")).toBe("Duplicate");
    expect(tr("ru", "event.duplicate")).toBe("Дублировать");
    expect(tr("uk", "event.duplicate")).toBe("Дублювати");
    expect(tr("de", "event.duplicate")).toBe("Duplizieren");
    expect(tr("en", "event.duplicate_suffix")).toBe("(copy)");
    expect(tr("ru", "event.duplicate_suffix")).toBe("(копия)");
    expect(tr("uk", "event.duplicate_suffix")).toBe("(копія)");
    expect(tr("de", "event.duplicate_suffix")).toBe("(Kopie)");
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
      ["login.keyring_failed", 1],
      ["err.not_directory", 1],
      ["err.network", 1],
    ["grid.moved_calendar", 1],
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

  it("de covers the new keys with its own German values", () => {
    expect(tr("de", "period.agenda")).toBe("{} +{} T.");
    expect(tr("de", "status.taskbar.on")).toBe("ein");
    expect(tr("de", "status.taskbar.off")).toBe("aus");
    expect(tr("de", "policy.manual")).toBe("manuell");
    expect(tr("de", "policy.incremental")).toBe("inkrementell");
    expect(tr("de", "sync.syncing")).toBe("Synchronisiere…");
    expect(tr("de", "sync.revoked")).toBe("Zugriff widerrufen");
    expect(tr("de", "motion.off")).toBe("aus");
    // previously-fallback keys now carry German translations (full de catalog)
    expect(tr("de", "conflict.title")).toBe("Konflikt erkannt");
    expect(tr("de", "login.ok")).toBe("angemeldet {}");
    expect(tr("de", "up_next")).toBe("Als Nächstes");
    expect(tr("de", "color.11")).toBe("Graphit");
    expect(tr("de", "err.no_port")).toBe("kein freier Loopback-Port");
    expect(tr("de", "err.network")).toBe("Netzwerkfehler: {}");
    expect(tr("de", "shortcut.search_hint")).toBe("Suchen (Ctrl+K)");
  });

  it("de placeholder counts match en for multi-arg keys", () => {
    const count = (s: string) => (s.match(/\{\}/g) ?? []).length;
    for (const k of ["sync.pending", "login.csrf", "login.exchange_failed", "login.userinfo_failed", "login.store_busy", "login.keyring_failed", "login.ok", "status.snoozed", "err.not_directory", "err.network"]) {
      expect(count(tr("de", k)), `de ${k} arg count`).toBe(count(EN[k]));
    }
  });

  // ---- OAuth client-credentials wizard (task B7) ----

  const OAUTH_KEYS = [
    "oauth.title", "oauth.client_id", "oauth.client_secret", "oauth.save",
    "oauth.saved", "oauth.from_env", "oauth.preview", "oauth.test",
    "oauth.test_ok", "oauth.test_failed", "oauth.missing", "oauth.save_failed",
  ];

  it("oauth.* keys exist, are translated and keep placeholder parity", () => {
    const count = (s: string) => (s.match(/\{\}/g) ?? []).length;
    for (const loc of SUPPORTED) {
      for (const k of OAUTH_KEYS) {
        const v = tr(loc, k);
        expect(v, `${loc} missing ${k}`).not.toBe(k);
        expect(v.length, `${loc} empty ${k}`).toBeGreaterThan(0);
      }
    }
    // ru/uk/de carry their own values (never the en string)
    for (const loc of ["ru", "uk", "de"] as const) {
      for (const k of OAUTH_KEYS) {
        expect(tr(loc, k), `${loc} did not translate ${k}`).not.toBe(tr("en", k));
      }
    }
    // placeholder parity: only test_failed / save_failed take one arg
    for (const loc of SUPPORTED) {
      expect(count(tr(loc, "oauth.test_failed")), `${loc} test_failed`).toBe(1);
      expect(count(tr(loc, "oauth.save_failed")), `${loc} save_failed`).toBe(1);
      expect(count(tr(loc, "oauth.title")), `${loc} title`).toBe(0);
    }
    // authoritative values (transcribed from crates/i18n/src/lib.rs)
    expect(tr("en", "oauth.title")).toBe("Google API credentials");
    expect(tr("de", "oauth.title")).toBe("Google-API-Zugangsdaten");
    expect(tr("de", "oauth.saved")).toBe("Client-Zugangsdaten im Schlüsselbund gespeichert");
    expect(tr("de", "oauth.client_id")).toBe("Client-ID");
    expect(tr("ru", "oauth.client_id")).toBe("Идентификатор клиента");
    expect(tr("uk", "oauth.client_secret")).toBe("Секрет клієнта");
  });

  // ---- Recurrence builder + human description (task B6) ----

  const REC_KEYS = [
    "rec.label", "rec.freq.daily", "rec.freq.weekly", "rec.freq.monthly",
    "rec.every_n_days", "rec.every_n_weeks", "rec.every_n_months", "rec.byday.on",
    "rec.and", "rec.monthly_on_day", "rec.count_times", "rec.until_date",
    "rec.exceptions", "rec.added_dates", "rec.unsupported",
    "rec.preset.daily", "rec.preset.weekly", "rec.preset.monthly", "rec.preset.weekdays",
    "rec.custom", "rec.freq.day", "rec.freq.week", "rec.freq.month", "rec.interval",
    "rec.day_of_month", "rec.end_after", "rec.times", "rec.end_by", "rec.date_hint",
    "rec.show_raw", "rec.hide_raw", "rec.raw_hint", "rec.clear",
  ];

  it("rec.* keys exist, are translated and keep placeholder parity", () => {
    const count = (s: string) => (s.match(/\{\}/g) ?? []).length;
    for (const loc of SUPPORTED) {
      for (const k of REC_KEYS) {
        const v = tr(loc, k);
        expect(v, `${loc} missing ${k}`).not.toBe(k);
        expect(v.length, `${loc} empty ${k}`).toBeGreaterThan(0);
      }
    }
    // ru/uk/de carry their own values (never the en string) — except
    // rec.count_times, the universal "× {}" notation (mirrors nlp.recur.count)
    for (const loc of ["ru", "uk", "de"] as const) {
      for (const k of REC_KEYS) {
        if (k === "rec.count_times") continue;
        expect(tr(loc, k), `${loc} did not translate ${k}`).not.toBe(tr("en", k));
      }
    }
    // placeholder parity: the template keys take one arg, labels none
    for (const loc of SUPPORTED) {
      for (const k of ["rec.every_n_days", "rec.every_n_weeks", "rec.every_n_months", "rec.byday.on", "rec.monthly_on_day", "rec.count_times", "rec.until_date", "rec.exceptions", "rec.added_dates", "rec.unsupported"]) {
        expect(count(tr(loc, k)), `${loc} ${k} arg count`).toBe(1);
      }
      for (const k of ["rec.label", "rec.freq.weekly", "rec.preset.weekdays", "rec.and", "rec.date_hint"]) {
        expect(count(tr(loc, k)), `${loc} ${k} arg count`).toBe(0);
      }
    }
    // authoritative values (transcribed from crates/i18n/src/lib.rs)
    expect(tr("en", "rec.freq.weekly")).toBe("weekly");
    expect(tr("ru", "rec.freq.weekly")).toBe("еженедельно");
    expect(tr("uk", "rec.freq.weekly")).toBe("щотижня");
    expect(tr("de", "rec.freq.weekly")).toBe("wöchentlich");
    expect(tr("de", "rec.monthly_on_day")).toBe("monatlich am {}.");
    expect(tr("ru", "rec.preset.weekdays")).toBe("будни");
    expect(tr("uk", "rec.preset.weekdays")).toBe("будні");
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
