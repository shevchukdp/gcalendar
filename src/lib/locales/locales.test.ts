import { describe, expect, it } from 'vitest';

import { deLocale } from './de';
import { enLocale } from './en';
import { idLocale } from './id';
import { ruLocale } from './ru';
import { ukLocale } from './uk';
import {
  agendaBadgeText,
  backupExportSummary,
  backupInspectSummary,
  backupPathValid,
  backupRestoreConfirm,
  backupRestoreSummary,
  fmt,
  formatCountdown,
  getVisibleExportRange,
  icsImportFailedText,
  icsImportSummary,
  icsParseErrorText,
  formatMonthTitle,
  getDict,
  inferPlatformLabel,
  monthName,
  monthShortName,
  monthTitleName,
  periodTitleForDay,
  obsidianErrorText,
  oauthErrorText,
  periodTitleForWeek,
  proxyUrlValid,
  syncErrorHintText,
} from './helpers';
import type { Language } from '../types';

function leafPaths(value: unknown, prefix = ''): string[] {
  if (typeof value !== 'object' || value === null) return prefix ? [prefix] : [];
  const out: string[] = [];
  for (const [key, child] of Object.entries(value as Record<string, unknown>)) {
    const path = prefix ? `${prefix}.${key}` : key;
    if (typeof child === 'object' && child !== null && !Array.isArray(child)) {
      out.push(...leafPaths(child, path));
    } else {
      out.push(path);
    }
  }
  return out;
}

describe('gcalendar locale dictionaries', () => {
  it('all five locales expose the same nested key set', () => {
    const expected = leafPaths(enLocale).sort();
    for (const dict of [idLocale, ruLocale, ukLocale, deLocale]) {
      expect(leafPaths(dict).sort()).toEqual(expected);
    }
    expect(expected.length).toBeGreaterThan(380);
  });

  it('getDict routes each language to its dictionary', () => {
    const cases: Array<[Language, unknown]> = [
      ['en', enLocale],
      ['id', idLocale],
      ['ru', ruLocale],
      ['uk', ukLocale],
      ['de', deLocale],
    ];
    for (const [lang, dict] of cases) {
      expect(getDict(lang)).toBe(dict);
    }
  });

  it('adds Russian, Ukrainian and German labels to the language picker', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.settings.languageRu).toBe('Русский');
      expect(dict.settings.languageUk).toBe('Українська');
      expect(dict.settings.languageDe).toBe('Deutsch');
    }
  });
});

describe('Obsidian settings keys and guard error helper', () => {
  it('all fifteen obsidian keys exist across the five dictionaries', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.obsidian.section).toBe('Obsidian');
      expect(dict.obsidian.badge).toBe('vault');
      expect(dict.obsidian.vaultPath.length).toBeGreaterThan(0);
      expect(dict.obsidian.noteFolder.length).toBeGreaterThan(0);
      expect(dict.obsidian.dailyNote.length).toBeGreaterThan(0);
      expect(dict.obsidian.readOnly.length).toBeGreaterThan(0);
    }
    expect(idLocale.obsidian.errNoPath).toBe('Masukkan jalur vault terlebih dahulu');
    expect(ruLocale.obsidian.errNotVault).toContain('Obsidian');
    expect(ukLocale.obsidian.errNotDir.length).toBeGreaterThan(0);
    expect(deLocale.obsidian.scanOk.length).toBeGreaterThan(0);
  });

  it('obsidianErrorText resolves the four guard keys into localized nested strings', () => {
    expect(obsidianErrorText('en', 'obsidian.err_no_path')).toBe('Enter a vault path first');
    expect(obsidianErrorText('ru', 'obsidian.err_not_found')).toBe(ruLocale.obsidian.errNotFound);
    expect(obsidianErrorText('uk', 'obsidian.err_not_dir')).toBe(ukLocale.obsidian.errNotDir);
    expect(obsidianErrorText('de', 'obsidian.err_not_vault')).toBe(deLocale.obsidian.errNotVault);
    expect(obsidianErrorText('en', 'unknown.key')).toBe('unknown.key');
  });
});

describe('Network proxy settings keys and URL validation', () => {
  it('proxy dictionary keys exist across all five locales', () => {
    expect(enLocale.settings.proxySection).toBe('Network proxy');
    expect(idLocale.settings.proxySection).toBe('Proksi jaringan');
    expect(ruLocale.settings.proxySection).toBe('Сетевой прокси');
    expect(ukLocale.settings.proxySection).toBe('Мережевий проксі');
    expect(deLocale.settings.proxySection).toBe('Netzwerk-Proxy');
    expect(enLocale.settings.proxyInvalid).toBe(
      'Invalid proxy URL. Use http:// or https:// (host:port).',
    );
    expect(ruLocale.settings.proxyInvalid).toBe(
      'Неверный адрес прокси. Используйте http:// или https:// (host:port).',
    );
    expect(ukLocale.settings.proxyInvalid).toBe(
      'Невірна адреса проксі. Використовуйте http:// або https:// (host:port).',
    );
    expect(deLocale.settings.proxyInvalid).toBe(
      'Ungültige Proxy-URL. Verwenden Sie http:// oder https:// (Host:Port).',
    );
  });

  it('proxyUrlValid accepts empty/http/https and rejects other forms', () => {
    expect(proxyUrlValid('')).toBe(true);
    expect(proxyUrlValid('   ')).toBe(true);
    expect(proxyUrlValid('http://127.0.0.1:3128')).toBe(true);
    expect(proxyUrlValid('https://proxy.example:8443')).toBe(true);
    expect(proxyUrlValid('http://user:pass@127.0.0.1:3128')).toBe(true);
    expect(proxyUrlValid('HTTP://127.0.0.1:3128')).toBe(true);
    expect(proxyUrlValid('socks5://127.0.0.1:1080')).toBe(false);
    expect(proxyUrlValid('http://')).toBe(false);
    expect(proxyUrlValid('ftp://127.0.0.1')).toBe(false);
    expect(proxyUrlValid('127.0.0.1:3128')).toBe(false);
    expect(proxyUrlValid('not a url')).toBe(false);
  });
});

describe('Sync issues settings keys', () => {
  it('exist in all five locale dictionaries', () => {
    expect(enLocale.settings.syncIssuesSection).toBe('Sync issues');
    expect(idLocale.settings.syncIssuesSection).toBe('Masalah sinkronisasi');
    expect(ruLocale.settings.syncIssuesSection).toBe('Проблемы синхронизации');
    expect(ukLocale.settings.syncIssuesSection).toBe('Проблеми синхронізації');
    expect(deLocale.settings.syncIssuesSection).toBe('Sync-Probleme');
    expect(enLocale.settings.noSyncIssues).toBe('No sync issues.');
    expect(ruLocale.settings.noSyncIssues).toBe('Нет проблем синхронизации.');
    expect(ukLocale.settings.syncIssueClear).toBe('Очистити запис проблеми');
    expect(deLocale.settings.noSyncIssues).toBe('Keine Sync-Probleme.');
  });
});

describe('P40/P41 localized period titles and month labels', () => {
  const dec5 = new Date(2026, 11, 5);
  const dec1 = new Date(2026, 11, 1);

  it('day title uses nominative month names', () => {
    expect(periodTitleForDay('en', dec5)).toBe('5 December 2026');
    expect(periodTitleForDay('ru', dec5)).toBe('5 Декабрь 2026');
    expect(periodTitleForDay('uk', dec5)).toBe('5 Грудень 2026');
    expect(periodTitleForDay('de', dec5)).toBe('5 Dezember 2026');
  });

  it('week title handles same month, cross-month and cross-year forms', () => {
    expect(periodTitleForWeek('en', new Date(2026, 10, 23), new Date(2026, 10, 29))).toBe(
      'November 2026',
    );
    expect(periodTitleForWeek('ru', new Date(2026, 10, 23), new Date(2026, 10, 29))).toBe(
      'Ноябрь 2026',
    );
    expect(periodTitleForWeek('uk', new Date(2026, 10, 30), new Date(2026, 11, 6))).toBe(
      'Листопад – Грудень 2026',
    );
    expect(periodTitleForWeek('de', new Date(2026, 11, 28), new Date(2027, 0, 3))).toBe(
      'Dezember 2026 – Januar 2027',
    );
    expect(periodTitleForWeek('en', new Date(2026, 10, 30), new Date(2026, 11, 6))).toBe(
      'Nov – Dec 2026',
    );
  });

  it('month cell 1st-of-month label uses localized month_name', () => {
    expect(agendaBadgeText('en', dec1)).toBe('1 Dec');
    expect(agendaBadgeText('ru', dec1)).toBe('1 декабря');
    expect(agendaBadgeText('uk', dec1)).toBe('1 грудня');
    expect(agendaBadgeText('de', dec1)).toBe('1 Dezember');
    expect(agendaBadgeText('ru', dec5)).toBe('5');
  });

  it('month header/title helpers are nominative and clamped', () => {
    expect(formatMonthTitle('ru', dec5)).toBe('Декабрь 2026');
    expect(formatMonthTitle('uk', dec5)).toBe('Грудень 2026');
    expect(monthTitleName('en', 12)).toBe('December');
    expect(monthShortName('en', 12)).toBe('Dec');
    expect(monthShortName('ru', 12)).toBe('Декабрь');
    expect(monthShortName('uk', 0)).toBe('Січень');
    expect(monthName('uk', 99)).toBe('грудня');
  });
});

describe('formatted helpers for ru/uk/de', () => {
  it('formatCountdown localizes units', () => {
    const now = Date.UTC(2026, 11, 5, 10, 0, 0);
    expect(formatCountdown(now + 90_000, now, 'ru')).toBe('1 мин 30 с');
    expect(formatCountdown(now + 90_000, now, 'uk')).toBe('1 хв 30 с');
    expect(formatCountdown(now + 90_000, now, 'de')).toBe('1 Min. 30 Sek.');
  });

  it('inferPlatformLabel honors locale dictionary templates', () => {
    const url = 'https://meet.google.com/abc-defg-hij';
    expect(inferPlatformLabel(url, 'meet')).toBe('Join Meet');
    expect(inferPlatformLabel(url, 'meet', 'ru')).toBe('Подключиться к Meet');
    expect(inferPlatformLabel(url, 'meet', 'uk')).toBe('Приєднатися до Meet');
    expect(inferPlatformLabel(url, 'meet', 'de')).toBe('Meet beitreten');
    expect(inferPlatformLabel(null, null, 'ru')).toBe('Подключиться к встрече');
  });
});

describe('ICS import/export keys and visible export range', () => {
  it('twelve ics keys exist across the five dictionaries', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.ics.title.length).toBeGreaterThan(0);
      expect(dict.ics.pathHint.length).toBeGreaterThan(0);
      expect(dict.ics.pathRequired.length).toBeGreaterThan(0);
      expect(dict.ics.parseError).toContain('{err}');
      expect(dict.ics.imported).toContain('{n}');
      expect(dict.ics.skipped).toContain('{n}');
      expect(dict.ics.failed).toContain('{n}');
      expect(dict.ics.exportRange.length).toBeGreaterThan(0);
      expect(dict.ics.importFailed).toContain('{err}');
    }
    expect(idLocale.ics.title).toBe('Impor .ics');
    expect(ruLocale.ics.noEvents.length).toBeGreaterThan(0);
    expect(ukLocale.ics.cancel.length).toBeGreaterThan(0);
    expect(deLocale.ics.import.length).toBeGreaterThan(0);
  });

  it('icsImportSummary joins imported/skipped/failed parts and handles empty', () => {
    expect(icsImportSummary('en', 2, 1, 0)).toBe('2 imported · 1 skipped');
    expect(icsImportSummary('ru', 2, 0, 1)).toBe('импортировано: 2 · ошибок: 1');
    expect(icsImportSummary('uk', 0, 0, 0)).toBe(icsParseErrorText('uk', ukLocale.ics.noEvents));
    expect(icsImportSummary('de', 1, 0, 0)).toBe('1 importiert');
  });

  it('icsParseErrorText and icsImportFailedText substitute {err}', () => {
    expect(icsParseErrorText('en', 'bad')).toContain('bad');
    expect(icsImportFailedText('de', 'boom')).toContain('boom');
  });

  it('getVisibleExportRange covers day/week/month/agenda/all bounds', () => {
    const anchor = new Date(2026, 11, 5, 15, 30, 0);
    const day = getVisibleExportRange(anchor, 'day', 0, 'range');
    expect(day.start.toDateString()).toBe(new Date(2026, 11, 5).toDateString());
    expect(day.end.toDateString()).toBe(new Date(2026, 11, 6).toDateString());
    const week = getVisibleExportRange(anchor, 'week', 1, 'range');
    expect(week.end.getTime() - week.start.getTime()).toBe(7 * 86400000);
    const month = getVisibleExportRange(anchor, 'month', 6, 'range');
    expect(month.end.getTime() - month.start.getTime()).toBeGreaterThan(28 * 86400000);
    const agenda = getVisibleExportRange(anchor, 'agenda', 0, 'range');
    expect(agenda.end.getTime() - agenda.start.getTime()).toBe(21 * 86400000);
    const all = getVisibleExportRange(anchor, 'agenda', 0, 'all');
    expect(all.end.getFullYear() - all.start.getFullYear()).toBeGreaterThanOrEqual(10);
  });
});

describe('Cluster G+H task edit and search palette filter keys', () => {
  it('task edit-card keys exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.tasks.editHint.length).toBeGreaterThan(0);
      expect(dict.tasks.editCancel.length).toBeGreaterThan(0);
      expect(dict.tasks.editSave.length).toBeGreaterThan(0);
      expect(dict.tasks.editNotesPh.length).toBeGreaterThan(0);
      expect(dict.tasks.editDuePh.length).toBeGreaterThan(0);
    }
    expect(idLocale.tasks.editCancel).toBe('Batal');
    expect(ruLocale.tasks.editSave).toBe('Сохранить');
    expect(ukLocale.tasks.editNotesPh).toBe('Нотатки');
    expect(deLocale.tasks.editHint).toBe('Bearbeiten');
  });

  it('search filter/saved and color-name keys exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.palette.filterRange7d.length).toBeGreaterThan(0);
      expect(dict.palette.filterRange30d.length).toBeGreaterThan(0);
      expect(dict.palette.filterAll.length).toBeGreaterThan(0);
      expect(dict.palette.filterCalendarAll.length).toBeGreaterThan(0);
      expect(dict.palette.filterColorAll.length).toBeGreaterThan(0);
      expect(dict.palette.savedSave.length).toBeGreaterThan(0);
      expect(dict.palette.savedDelete.length).toBeGreaterThan(0);
      expect(dict.palette.savedNeedQuery.length).toBeGreaterThan(0);
      expect(dict.palette.color1.length).toBeGreaterThan(0);
      expect(dict.palette.color11.length).toBeGreaterThan(0);
    }
    expect(idLocale.palette.savedEmpty).toBe('Belum ada pencarian tersimpan');
    expect(ruLocale.palette.filterCalendarAll).toBe('Все календари');
    expect(ukLocale.palette.filterCalendar).toBe('Календар');
    expect(deLocale.palette.savedDelete).toContain('Gespeicherte Suche');
  });
});

describe('Cluster I templates row and undo toast locale keys', () => {
  it('templates and events keys exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.templates.title.length).toBeGreaterThan(0);
      expect(dict.templates.save.length).toBeGreaterThan(0);
      expect(dict.templates.apply.length).toBeGreaterThan(0);
      expect(dict.templates.empty.length).toBeGreaterThan(0);
      expect(dict.templates.namePrompt.length).toBeGreaterThan(0);
      expect(dict.templates.delete.length).toBeGreaterThan(0);
      expect(dict.templates.deleteTitle.length).toBeGreaterThan(0);
      expect(dict.templates.deleteConfirm).toContain('{name}');
      expect(dict.templates.saved.length).toBeGreaterThan(0);
      expect(dict.templates.saveEvent.length).toBeGreaterThan(0);
      expect(dict.templates.deletedUndo.length).toBeGreaterThan(0);
      expect(dict.events.seriesDeletedUndo.length).toBeGreaterThan(0);
    }
    expect(idLocale.templates.title).toBe('Template');
    expect(idLocale.templates.save).toBe('Simpan sebagai template');
    expect(idLocale.templates.empty).toBe('Belum ada template');
    expect(ruLocale.templates.deletedUndo).toBe('Шаблон удалён');
    expect(ukLocale.events.seriesDeletedUndo).toBe('Повторювану серію видалено');
    expect(deLocale.templates.deleteTitle).toBe('Vorlage löschen');
  });

  it('delete-confirm placeholders substitute cleanly without leftover braces', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      const text = fmt(dict.templates.deleteConfirm, { name: 'Standup' });
      expect(text).toContain('Standup');
      expect(text).not.toContain('{name}');
    }
    expect(fmt(enLocale.templates.deleteConfirm, { name: 'Standup' })).toBe(
      'Delete template “Standup”? This can’t be undone.',
    );
    expect(fmt(idLocale.templates.deleteConfirm, { name: 'Standup' })).toBe(
      'Hapus template “Standup”? Ini tidak dapat dibatalkan.',
    );
  });
});

describe('Cluster J event ops detail locale keys', () => {
  it('duplicate/series action labels exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.detail.duplicate.length).toBeGreaterThan(0);
      expect(dict.detail.duplicateSuffix.length).toBeGreaterThan(0);
      expect(dict.detail.skipOccurrence.length).toBeGreaterThan(0);
      expect(dict.detail.endSeries.length).toBeGreaterThan(0);
      expect(dict.detail.makeOneOff.length).toBeGreaterThan(0);
      expect(dict.detail.makeOneOffTitle.length).toBeGreaterThan(0);
      expect(dict.detail.makeOneOffConfirm.length).toBeGreaterThan(0);
    }
    expect(idLocale.detail.duplicate).toBe('Duplikat');
    expect(idLocale.detail.skipOccurrence).toBe('Lewati kemunculan ini');
    expect(idLocale.detail.makeOneOffTitle).toBe('Hentikan rangkaian ini?');
    expect(ruLocale.detail.skipOccurrence).toBe('Пропустить это');
    expect(ukLocale.detail.endSeries).toContain('серію');
    expect(deLocale.detail.makeOneOffTitle).toBe('Serie stoppen?');
  });

  it('duplicate suffix wraps titles consistently in parentheses', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.detail.duplicateSuffix.startsWith('(')).toBe(true);
      expect(dict.detail.duplicateSuffix.endsWith(')')).toBe(true);
    }
    expect(enLocale.detail.duplicateSuffix).toBe('(copy)');
    expect(idLocale.detail.duplicateSuffix).toBe('(salinan)');
    expect(ruLocale.detail.duplicateSuffix).toBe('(копия)');
    expect(ukLocale.detail.duplicateSuffix).toBe('(копія)');
    expect(deLocale.detail.duplicateSuffix).toBe('(Kopie)');
  });
});

describe('Cluster K backup/restore settings keys and helpers', () => {
  it('backup keys exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.backup.section.length).toBeGreaterThan(0);
      expect(dict.backup.hint.length).toBeGreaterThan(0);
      expect(dict.backup.pathLabel.length).toBeGreaterThan(0);
      expect(dict.backup.pathPlaceholder).toContain('gcalendar-backup-');
      expect(dict.backup.pathRequired.length).toBeGreaterThan(0);
      expect(dict.backup.defaultPath.length).toBeGreaterThan(0);
      expect(dict.backup.exportButton.length).toBeGreaterThan(0);
      expect(dict.backup.inspectButton.length).toBeGreaterThan(0);
      expect(dict.backup.restoreButton.length).toBeGreaterThan(0);
      expect(dict.backup.confirmTitle.length).toBeGreaterThan(0);
      expect(dict.backup.confirmBody).toContain('{path}');
      expect(dict.backup.confirmAction.length).toBeGreaterThan(0);
      expect(dict.backup.exportedToast).toContain('{rows}');
      expect(dict.backup.exportedToast).toContain('{tables}');
      expect(dict.backup.exportedToast).toContain('{version}');
      expect(dict.backup.inspectedToast).toContain('{unknown}');
      expect(dict.backup.restoredToast).toContain('{skipped}');
    }
    expect(idLocale.backup.section).toBe('Cadangan & Pemulihan');
    expect(idLocale.backup.confirmTitle).toBe('Pulihkan cadangan?');
    expect(ruLocale.backup.restoreButton).toBe('Восстановить резервную копию');
    expect(ukLocale.backup.section).toBe('Резервна копія та відновлення');
    expect(deLocale.backup.inspectButton).toBe('Datei prüfen');
  });

  it('backupPathValid trims whitespace and requires a path', () => {
    expect(backupPathValid('')).toBe(false);
    expect(backupPathValid('   ')).toBe(false);
    expect(backupPathValid(' /tmp/backup.json ')).toBe(true);
    expect(backupPathValid('/tmp/gcalendar-backup.json')).toBe(true);
  });

  it('summary helpers substitute localized placeholders without leftover braces', () => {
    const exportSummary = backupExportSummary('en', {
      version: 5,
      tables: { calendars: 2, events: 10 },
    });
    expect(exportSummary).toBe(
      'Backup exported: 12 rows across 2 tables (schema v5).',
    );
    expect(exportSummary).not.toContain('{');

    const idExport = backupExportSummary('id', {
      version: 5,
      tables: { calendars: 1, tasks: 3 },
    });
    expect(idExport).toBe('Cadangan diekspor: 4 baris di 2 tabel (skema v5).');

    const inspectSummary = backupInspectSummary('uk', {
      version: 5,
      tables: { calendars: 1, events: 2 },
      unknownTables: 1,
      rowTotal: 3,
    });
    expect(inspectSummary).toContain('v5');
    expect(inspectSummary).toContain('невідомих таблиць: 1');
    expect(inspectSummary).not.toContain('{');

    const restoreSummary = backupRestoreSummary('ru', {
      version: 5,
      tables: { calendars: 2, events: 4 },
      skippedUnknownTables: 3,
    });
    expect(restoreSummary).toContain('пропущенных неизвестных таблиц: 3');
    expect(restoreSummary).not.toContain('{');

    const deRestore = backupRestoreSummary('de', {
      version: 5,
      tables: { calendars: 1 },
      skippedUnknownTables: 0,
    });
    expect(deRestore).toContain('1 Zeilen');
    expect(deRestore).toContain('übersprungen: 0');
  });

  it('restore confirmation embeds the trimmed path across locales', () => {
    const path = '/tmp/gcalendar-backup.json';
    for (const lang of ['en', 'id', 'ru', 'uk', 'de'] as const) {
      const text = backupRestoreConfirm(lang, `  ${path}  `);
      expect(text).toContain(path);
      expect(text).not.toContain('{path}');
      expect(text.trim().startsWith('  ')).toBe(false);
    }
    expect(backupRestoreConfirm('en', path)).toContain('/tmp/gcalendar-backup.json');
  });
});

describe('Cluster M log-window and OAuth locale keys', () => {
  it('log-window settings and synclog keys exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.settings.logWindowLabel.length).toBeGreaterThan(0);
      expect(dict.settings.logWindowHint.length).toBeGreaterThan(0);
      expect(dict.synclog.title.length).toBeGreaterThan(0);
      expect(dict.synclog.recent.length).toBeGreaterThan(0);
      expect(dict.synclog.issues.length).toBeGreaterThan(0);
      expect(dict.synclog.empty.length).toBeGreaterThan(0);
    }
    expect(enLocale.settings.logWindowLabel).toBe('Sync log window');
    expect(idLocale.settings.logWindowLabel).toBe('Jendela log sinkronisasi');
    expect(idLocale.synclog.title).toBe('Log sinkronisasi');
    expect(ruLocale.synclog.title).toBe('Журнал синхронизации');
    expect(ukLocale.synclog.empty).toBe(
      'Рядків синхронізації ще немає — запустіть синхронізацію',
    );
    expect(deLocale.settings.logWindowLabel).toBe('Sync-Log-Fenster');
  });

  it('login hints and OAuth error helpers localize access_denied and missing credentials', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.login.needsCreds.length).toBeGreaterThan(0);
      expect(dict.login.accessDenied).toContain('access_denied');
      expect(dict.login.oauthError).toContain('{err}');
    }
    expect(enLocale.login.oauthError).toContain('redirect URIs');
    expect(idLocale.login.accessDenied).toContain('Workspace');
    expect(ruLocale.login.accessDenied).toContain('Workspace');
    expect(ukLocale.login.accessDenied).toContain('Workspace');
    expect(deLocale.login.accessDenied).toContain('Arbeitsplatz-Konten');

    expect(
      oauthErrorText('en', 'Google OAuth error: access_denied'),
    ).toBe(enLocale.login.accessDenied);
    expect(
      oauthErrorText('uk', 'Google OAuth error: access_denied'),
    ).toBe(ukLocale.login.accessDenied);
    expect(
      oauthErrorText('ru', 'Google OAuth Client ID is required — enter it in Settings'),
    ).toBe(ruLocale.login.needsCreds);
    expect(
      oauthErrorText('id', 'Google OAuth error: invalid_request'),
    ).toBe(fmt(idLocale.login.oauthError, { err: 'invalid_request' }));
    expect(oauthErrorText('de', 'network failed')).toBe('network failed');
  });
});

describe('Cluster N sync diagnostics locale keys', () => {
  it('sync diagnostic status and hint keys exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.settings.syncDiagnosticsHeading.length).toBeGreaterThan(0);
      expect(dict.settings.syncDiagnosticsPending).toContain('{n}');
      expect(dict.settings.syncDiagnosticsConflicts).toContain('{n}');
      expect(dict.settings.syncDiagnosticsIssues).toContain('{n}');
      expect(dict.settings.syncDiagnosticsLastSynced.length).toBeGreaterThan(0);
      expect(dict.settings.syncDiagnosticsNever.length).toBeGreaterThan(0);
      expect(dict.settings.syncRetryHint).toContain('{seconds}');
      expect(dict.settings.syncProxyHint.length).toBeGreaterThan(0);
      expect(dict.settings.syncGoneHint.length).toBeGreaterThan(0);
      expect(dict.synclog.diagnosticsHeading.length).toBeGreaterThan(0);
    }
    expect(enLocale.settings.syncDiagnosticsHeading).toBe('Sync diagnostics');
    expect(idLocale.settings.syncDiagnosticsHeading).toBe('Diagnostik sinkronisasi');
    expect(idLocale.synclog.diagnosticsHeading).toBe('Diagnostik');
    expect(ruLocale.settings.syncRetryHint).toContain('{seconds}');
    expect(ukLocale.settings.syncProxyHint).toContain('проксі');
    expect(deLocale.settings.syncDiagnosticsNever).toBe('Nie synchronisiert');
  });

  it('sync error helper localizes diagnostic classes with placeholders filled', () => {
    const retry = syncErrorHintText('en', 'Retryable (429): quota (retry after 7s)');
    expect(retry).toBe(enLocale.settings.syncRetryHint.replace('{seconds}', '7'));
    expect(syncErrorHintText('id', 'Retryable (429): quota (retry after 7s)')).toContain('7');
    expect(syncErrorHintText('ru', 'Gone (410): deleted')).toBe(
      ruLocale.settings.syncGoneHint,
    );
    expect(syncErrorHintText('uk', 'Settings → Network proxy')).toBe(
      ukLocale.settings.syncProxyHint,
    );
    expect(syncErrorHintText('de', 'Gone (410): deleted')).toBe(
      deLocale.settings.syncGoneHint,
    );
    expect(syncErrorHintText('en', 'unexpected failure')).toBe('unexpected failure');
  });
});

describe('Google Accounts settings keys', () => {
  it('account list/add/remove keys and status chips exist across all five locales', () => {
    for (const dict of [enLocale, idLocale, ruLocale, ukLocale, deLocale]) {
      expect(dict.settings.accountsSection.length).toBeGreaterThan(0);
      expect(dict.settings.accountsEmpty.length).toBeGreaterThan(0);
      expect(dict.settings.accountEmailLabel.length).toBeGreaterThan(0);
      expect(dict.settings.accountEmailPlaceholder.length).toBeGreaterThan(0);
      expect(dict.settings.accountDisplayNameLabel.length).toBeGreaterThan(0);
      expect(dict.settings.accountDisplayNamePlaceholder.length).toBeGreaterThan(0);
      expect(dict.settings.accountPrimaryLabel.length).toBeGreaterThan(0);
      expect(dict.settings.accountPrimaryBadge.length).toBeGreaterThan(0);
      expect(dict.settings.accountAddButton.length).toBeGreaterThan(0);
      expect(dict.settings.accountRemoveButton.length).toBeGreaterThan(0);
      expect(dict.settings.accountRemoveLabel).toContain('{email}');
      expect(dict.settings.accountRemoveConfirmTitle.length).toBeGreaterThan(0);
      expect(dict.settings.accountRemoveConfirmBody).toContain('{email}');
      expect(dict.settings.accountRemoveConfirmAction.length).toBeGreaterThan(0);
      expect(dict.settings.accountAddedToast).toContain('{email}');
      expect(dict.settings.accountRemovedToast).toContain('{email}');
      expect(dict.settings.accountStatusConnected.length).toBeGreaterThan(0);
      expect(dict.settings.accountStatusReauth.length).toBeGreaterThan(0);
      expect(dict.settings.accountStatusError.length).toBeGreaterThan(0);
      expect(dict.settings.accountStatusOffline.length).toBeGreaterThan(0);
      expect(dict.settings.accountStatusRevoked.length).toBeGreaterThan(0);
      expect(dict.settings.accountValidationEmail.length).toBeGreaterThan(0);
    }
    expect(enLocale.settings.accountsSection).toBe('Google Accounts');
    expect(idLocale.settings.accountsSection).toBe('Akun Google');
    expect(ruLocale.settings.accountsSection).toBe('Аккаунты Google');
    expect(ukLocale.settings.accountsSection).toBe('Акаунти Google');
    expect(deLocale.settings.accountsSection).toBe('Google-Konten');
    expect(fmt(enLocale.settings.accountAddedToast, { email: 'a@b.com' })).toContain('a@b.com');
    expect(fmt(deLocale.settings.accountRemoveConfirmBody, { email: 'a@b.com' })).toContain('a@b.com');
    expect(idLocale.settings.accountRemoveButton).toBe('Hapus');
  });
});
