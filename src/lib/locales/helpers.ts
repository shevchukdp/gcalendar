import type {
  BackupInspect,
  BackupSummary,
  CalendarView,
  Language,
  MeetingProvider,
  RestoreSummary,
} from '../types';
import { idLocale, type LocaleDictionary } from './id';
import { enLocale } from './en';
import { ruLocale } from './ru';
import { ukLocale } from './uk';
import { deLocale } from './de';
import { parseRetryAfterSeconds, syncDiagnosticKind } from '../syncDiagnostics';

export function getDict(lang: Language): LocaleDictionary {
  switch (lang) {
    case 'en':
      return enLocale;
    case 'ru':
      return ruLocale;
    case 'uk':
      return ukLocale;
    case 'de':
      return deLocale;
    case 'id':
    default:
      return idLocale;
  }
}

export function fmt(template: string, vars: Record<string, string | number>): string {
  return template.replace(/\{(\w+)\}/g, (_, key) =>
    vars[key] !== undefined ? String(vars[key]) : `{${key}}`,
  );
}

export function pad2(n: number): string {
  return String(Math.trunc(n)).padStart(2, '0');
}

export function toLocalYmd(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}

export function parseYmd(ymd: string): Date {
  const [y, m, d] = ymd.slice(0, 10).split('-').map(Number);
  return new Date(y, (m || 1) - 1, d || 1, 0, 0, 0, 0);
}

export function addDaysLocal(date: Date, days: number): Date {
  return new Date(
    date.getFullYear(),
    date.getMonth(),
    date.getDate() + days,
    date.getHours(),
    date.getMinutes(),
    date.getSeconds(),
    0,
  );
}

export function addDaysYmd(ymd: string, days: number): string {
  return toLocalYmd(addDaysLocal(parseYmd(ymd), days));
}

export function isSameLocalDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

export function toUtcRfc3339(date: Date): string {
  return date.toISOString().replace(/\.\d{3}Z$/, 'Z');
}

export function startOfWeekLocal(date: Date, weekStartsOn: 0 | 1 | 6): Date {
  const day = date.getDay();
  const diff = (day - weekStartsOn + 7) % 7;
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() - diff, 0, 0, 0, 0);
}

export function getWeekDates(anchor: Date, weekStartsOn: 0 | 1 | 6): Date[] {
  const start = startOfWeekLocal(anchor, weekStartsOn);
  return Array.from({ length: 7 }, (_, i) => addDaysLocal(start, i));
}

export function getMonthGridDates(anchor: Date, weekStartsOn: 0 | 1 | 6): Date[] {
  const firstOfMonth = new Date(anchor.getFullYear(), anchor.getMonth(), 1);
  const gridStart = startOfWeekLocal(firstOfMonth, weekStartsOn);
  return Array.from({ length: 42 }, (_, i) => addDaysLocal(gridStart, i));
}

export function formatTimeStr(date: Date, timeFormat: '24h' | '12h'): string {
  const h = date.getHours();
  const m = date.getMinutes();
  if (timeFormat === '24h') {
    return `${pad2(h)}:${pad2(m)}`;
  }
  const period = h >= 12 ? 'PM' : 'AM';
  const h12 = h % 12 === 0 ? 12 : h % 12;
  return `${h12}:${pad2(m)} ${period}`;
}

export function formatShortDate(date: Date, lang: Language): string {
  const d = getDict(lang);
  return `${date.getDate()} ${d.months.short[date.getMonth()]}`;
}

export function formatFullDate(date: Date, lang: Language): string {
  const d = getDict(lang);
  return `${d.weekdays.long[date.getDay()]}, ${date.getDate()} ${d.months.long[date.getMonth()]} ${date.getFullYear()}`;
}

export function formatCountdown(targetMs: number, nowMs: number, lang: Language): string {
  const diffSec = Math.max(0, Math.floor((targetMs - nowMs) / 1000));
  const hours = Math.floor(diffSec / 3600);
  const mins = Math.floor((diffSec % 3600) / 60);
  const secs = diffSec % 60;
  if (lang === 'en') {
    if (hours > 0) return `${hours}h ${mins}m`;
    if (mins > 0) return `${mins}m ${pad2(secs)}s`;
    return `${secs}s`;
  }
  if (lang === 'ru') {
    if (hours > 0) return `${hours} ч ${mins} мин`;
    if (mins > 0) return `${mins} мин ${pad2(secs)} с`;
    return `${secs} с`;
  }
  if (lang === 'uk') {
    if (hours > 0) return `${hours} год ${mins} хв`;
    if (mins > 0) return `${mins} хв ${pad2(secs)} с`;
    return `${secs} с`;
  }
  if (lang === 'de') {
    if (hours > 0) return `${hours} Std. ${mins} Min.`;
    if (mins > 0) return `${mins} Min. ${pad2(secs)} Sek.`;
    return `${secs} Sek.`;
  }
  if (hours > 0) return `${hours}j ${mins}m`;
  if (mins > 0) return `${mins}m ${pad2(secs)}d`;
  return `${secs} dtk`;
}

// P40/P41 localized period titles and month-cell labels (mirrors crates/i18n).
const MONTH_TITLES: Record<Language, readonly string[]> = {
  en: ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'],
  ru: ['Январь', 'Февраль', 'Март', 'Апрель', 'Май', 'Июнь', 'Июль', 'Август', 'Сентябрь', 'Октябрь', 'Ноябрь', 'Декабрь'],
  uk: ['Січень', 'Лютий', 'Березень', 'Квітень', 'Травень', 'Червень', 'Липень', 'Серпень', 'Вересень', 'Жовтень', 'Листопад', 'Грудень'],
  de: ['Januar', 'Februar', 'März', 'April', 'Mai', 'Juni', 'Juli', 'August', 'September', 'Oktober', 'November', 'Dezember'],
  id: ['Januari', 'Februari', 'Maret', 'April', 'Mei', 'Juni', 'Juli', 'Agustus', 'September', 'Oktober', 'November', 'Desember'],
};
const MONTH_COMPACT: Record<Language, readonly string[]> = {
  en: ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'],
  ru: MONTH_TITLES.ru,
  uk: MONTH_TITLES.uk,
  de: MONTH_TITLES.de,
  id: MONTH_TITLES.id,
};
function clampMonth(month: number): number {
  return Math.min(12, Math.max(1, Math.trunc(month)));
}
export function monthTitleName(lang: Language, month: number): string {
  const table = MONTH_TITLES[lang] ?? MONTH_TITLES.en;
  return table[clampMonth(month) - 1];
}
export function monthShortName(lang: Language, month: number): string {
  const table = MONTH_COMPACT[lang] ?? MONTH_COMPACT.en;
  return table[clampMonth(month) - 1];
}
export function monthName(lang: Language, month: number): string {
  const d = getDict(lang);
  return d.months.short[clampMonth(month) - 1];
}
export function agendaBadgeText(lang: Language, date: Date): string {
  if (date.getDate() === 1) {
    return `${date.getDate()} ${monthName(lang, date.getMonth() + 1)}`;
  }
  return String(date.getDate());
}
export function periodTitleForDay(lang: Language, date: Date): string {
  return `${date.getDate()} ${monthTitleName(lang, date.getMonth() + 1)} ${date.getFullYear()}`;
}
export function periodTitleForWeek(lang: Language, first: Date, last: Date): string {
  const fy = first.getFullYear();
  const ly = last.getFullYear();
  const fm = first.getMonth() + 1;
  const lm = last.getMonth() + 1;
  if (fy === ly) {
    if (fm === lm) {
      return `${monthTitleName(lang, fm)} ${fy}`;
    }
    return `${monthShortName(lang, fm)} – ${monthShortName(lang, lm)} ${fy}`;
  }
  return `${monthShortName(lang, fm)} ${fy} – ${monthShortName(lang, lm)} ${ly}`;
}
export function obsidianErrorText(lang: Language, key: string): string {
  const d = getDict(lang);
  switch (key) {
    case 'obsidian.err_no_path':
      return d.obsidian.errNoPath;
    case 'obsidian.err_not_found':
      return d.obsidian.errNotFound;
    case 'obsidian.err_not_dir':
      return d.obsidian.errNotDir;
    case 'obsidian.err_not_vault':
      return d.obsidian.errNotVault;
    default:
      return key;
  }
}

export function proxyUrlValid(url: string): boolean {
  const trimmed = url.trim();
  if (trimmed === '') return true;
  const lower = trimmed.toLowerCase();
  if (!lower.startsWith('http://') && !lower.startsWith('https://')) return false;
  try {
    const parsed = new URL(trimmed);
    return (
      parsed.hostname.length > 0 &&
      (parsed.protocol === 'http:' || parsed.protocol === 'https:')
    );
  } catch {
    return false;
  }
}

export function formatMonthTitle(lang: Language, date: Date): string {
  return `${monthTitleName(lang, date.getMonth() + 1)} ${date.getFullYear()}`;
}

const PROVIDER_LABELS: Record<Exclude<MeetingProvider, 'other'>, string> = {
  meet: 'Meet',
  zoom: 'Zoom',
  teams: 'Teams',
  discord: 'Discord',
  webex: 'Webex',
  jitsi: 'Jitsi',
  slack: 'Slack',
  whereby: 'Whereby',
  gather: 'Gather',
  skype: 'Skype',
  goto: 'GoTo',
  chime: 'Chime',
};

export function inferPlatformLabel(
  url: string | null | undefined,
  provider: MeetingProvider | null | undefined,
  lang: Language = 'en',
): string {
  const d = getDict(lang);
  if (provider && provider !== 'other') {
    return fmt(d.detail.joinWith, { provider: PROVIDER_LABELS[provider] });
  }
  if (url) {
    try {
      const parsed = new URL(url.trim());
      const host = parsed.hostname.replace(/^www\./i, '');
      const parts = host.split('.');
      let stem = parts[0] ?? '';
      if (parts.length >= 2) {
        const candidate = parts[parts.length - 2];
        if (
          ['co', 'com', 'org', 'net', 'gov', 'ac'].includes(candidate.toLowerCase()) &&
          parts.length >= 3
        ) {
          stem = parts[parts.length - 3];
        } else {
          stem = candidate;
        }
      }
      const clean = stem.trim();
      if (
        clean &&
        !['localhost', '127', 'example', 'cal'].includes(clean.toLowerCase())
      ) {
        const cap = clean.charAt(0).toUpperCase() + clean.slice(1);
        if (cap.length <= 14) {
          return fmt(d.detail.joinWith, { provider: cap });
        }
      }
    } catch {
      // ignore invalid URL
    }
  }
  return d.sidebar.joinMeeting;
}

export function icsImportSummary(
  lang: Language,
  imported: number,
  skipped: number,
  failed: number,
): string {
  const d = getDict(lang);
  const parts: string[] = [];
  if (imported > 0) parts.push(fmt(d.ics.imported, { n: imported }));
  if (skipped > 0) parts.push(fmt(d.ics.skipped, { n: skipped }));
  if (failed > 0) parts.push(fmt(d.ics.failed, { n: failed }));
  if (parts.length === 0) return fmt(d.ics.parseError, { err: d.ics.noEvents });
  return parts.join(' · ');
}

export function icsParseErrorText(lang: Language, err: string): string {
  return fmt(getDict(lang).ics.parseError, { err });
}

export function icsImportFailedText(lang: Language, err: string): string {
  return fmt(getDict(lang).ics.importFailed, { err });
}

function localMidnight(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate(), 0, 0, 0, 0);
}

function nextLocalMidnight(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate() + 1, 0, 0, 0, 0);
}

/** Visible export span (the old `ui::range`): local-midnight bounds of the
 * displayed period. Agenda scope range is anchor..anchor+20; all is ±5 years. */
export function getVisibleExportRange(
  anchor: Date,
  view: CalendarView,
  weekStartsOn: 0 | 1 | 6,
  agendaScope: 'range' | 'all',
): { start: Date; end: Date } {
  if (view === 'day') {
    return {
      start: localMidnight(anchor),
      end: nextLocalMidnight(anchor),
    };
  }
  if (view === 'week') {
    const start = startOfWeekLocal(anchor, weekStartsOn);
    const end = new Date(
      start.getFullYear(),
      start.getMonth(),
      start.getDate() + 7,
      0,
      0,
      0,
      0,
    );
    return { start, end };
  }
  if (view === 'month') {
    const grid = getMonthGridDates(anchor, weekStartsOn);
    const start = localMidnight(grid[0]);
    const end = nextLocalMidnight(grid[grid.length - 1]);
    return { start, end };
  }
  if (agendaScope === 'all') {
    const first = new Date(anchor.getFullYear() - 5, anchor.getMonth(), anchor.getDate(), 0, 0, 0, 0);
    const last = new Date(anchor.getFullYear() + 5, anchor.getMonth(), anchor.getDate(), 0, 0, 0, 0);
    return { start: first, end: nextLocalMidnight(last) };
  }
  const start = localMidnight(anchor);
  const last = new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate() + 20, 0, 0, 0, 0);
  return { start, end: nextLocalMidnight(last) };
}

export function backupPathValid(raw: string): boolean {
  return raw.trim().length > 0;
}

function backupRowsTotal(tables: Record<string, number>): number {
  return Object.values(tables).reduce(
    (sum, count) => sum + Math.max(0, Math.trunc(count)),
    0,
  );
}

export function backupExportSummary(lang: Language, summary: BackupSummary): string {
  return fmt(getDict(lang).backup.exportedToast, {
    rows: backupRowsTotal(summary.tables),
    tables: Object.keys(summary.tables).length,
    version: summary.version,
  });
}

export function backupInspectSummary(lang: Language, inspect: BackupInspect): string {
  return fmt(getDict(lang).backup.inspectedToast, {
    rows: Math.max(0, Math.trunc(inspect.rowTotal)),
    tables: Object.keys(inspect.tables).length,
    unknown: inspect.unknownTables,
    version: inspect.version,
  });
}

export function backupRestoreSummary(lang: Language, summary: RestoreSummary): string {
  return fmt(getDict(lang).backup.restoredToast, {
    rows: backupRowsTotal(summary.tables),
    tables: Object.keys(summary.tables).length,
    skipped: summary.skippedUnknownTables,
    version: summary.version,
  });
}

export function backupRestoreConfirm(lang: Language, rawPath: string): string {
  return fmt(getDict(lang).backup.confirmBody, { path: rawPath.trim() });
}

/** Localized OAuth failure hint (corporate/Workspace access_denied remediation
 * and missing client credentials). Unknown raw errors pass through unchanged. */
export function oauthErrorText(lang: Language, raw: string): string {
  const d = getDict(lang);
  const trimmed = raw.trim();
  if (trimmed.includes('access_denied')) {
    return d.login.accessDenied;
  }
  if (
    trimmed.includes('Google OAuth Client ID') ||
    trimmed.includes('GOOGLE_CLIENT_ID') ||
    trimmed.includes('Client ID and Client Secret are required')
  ) {
    return d.login.needsCreds;
  }
  const match = trimmed.match(/Google OAuth error:\s*(.+)$/);
  if (match) {
    return fmt(d.login.oauthError, { err: match[1].trim() });
  }
  return trimmed;
}

/** Cluster N sync diagnostics hint: localized retry-after, proxy/middlebox,
 * gone-calendar and expired-auth explanations; unknown raw errors pass through. */
export function syncErrorHintText(lang: Language, raw: string | null | undefined): string {
  const trimmed = (raw ?? '').trim();
  if (!trimmed) return '';
  const d = getDict(lang);
  switch (syncDiagnosticKind(trimmed)) {
    case 'retry_after': {
      const seconds = parseRetryAfterSeconds(trimmed) ?? 0;
      return fmt(d.settings.syncRetryHint, { seconds });
    }
    case 'proxy_hint':
      return d.settings.syncProxyHint;
    case 'gone_calendar':
      return d.settings.syncGoneHint;
    case 'auth_expired':
      return d.settings.expiredSession;
    default:
      return trimmed;
  }
}

