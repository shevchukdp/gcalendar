import type { Language, MeetingProvider } from '../types';
import { idLocale, type LocaleDictionary } from './id';
import { enLocale } from './en';

export function getDict(lang: Language): LocaleDictionary {
  return lang === 'en' ? enLocale : idLocale;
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
  if (hours > 0) return `${hours}j ${mins}m`;
  if (mins > 0) return `${mins}m ${pad2(secs)}d`;
  return `${secs} dtk`;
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
): string {
  if (provider && provider !== 'other') {
    return `Join ${PROVIDER_LABELS[provider]}`;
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
          return `Join ${cap}`;
        }
      }
    } catch {
      // ignore invalid URL
    }
  }
  return 'Join Meeting';
}

