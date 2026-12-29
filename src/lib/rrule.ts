import type { Language } from './types';
import { fmt, getDict, pad2 } from './locales/helpers';

export type RruleFreq = 'DAILY' | 'WEEKLY' | 'MONTHLY' | 'YEARLY';
export type WeekdayCode = 'SU' | 'MO' | 'TU' | 'WE' | 'TH' | 'FR' | 'SA';

export interface RruleNthWeekday {
  pos: number; // 1..4 or -1
  day: WeekdayCode;
}

export interface RruleConfig {
  freq: RruleFreq;
  interval: number;
  byDay: WeekdayCode[];
  monthlyMode: 'dayOfMonth' | 'nthWeekday';
  byMonthDay?: number;
  nthWeekday?: RruleNthWeekday;
  endMode: 'never' | 'until' | 'count';
  until?: string; // YYYY-MM-DD
  count?: number;
}

export const WEEKDAY_CODES: readonly WeekdayCode[] = ['SU', 'MO', 'TU', 'WE', 'TH', 'FR', 'SA'];

export function jsDayToWeekdayCode(jsDay: number): WeekdayCode {
  return WEEKDAY_CODES[((jsDay % 7) + 7) % 7];
}

export function weekdayCodeToJsDay(code: WeekdayCode): number {
  return WEEKDAY_CODES.indexOf(code);
}

export function getNthOfMonthForDate(date: Date): { pos: number; day: WeekdayCode } {
  const dom = date.getDate();
  const nth = Math.ceil(dom / 7);
  const daysInMonth = new Date(date.getFullYear(), date.getMonth() + 1, 0).getDate();
  const isLast = dom + 7 > daysInMonth && nth >= 4;
  return {
    pos: isLast && nth === 5 ? -1 : Math.min(4, nth),
    day: jsDayToWeekdayCode(date.getDay()),
  };
}

export function createDefaultRruleConfig(anchorDate: Date = new Date()): RruleConfig {
  const day = jsDayToWeekdayCode(anchorDate.getDay());
  const nth = getNthOfMonthForDate(anchorDate);
  return {
    freq: 'WEEKLY',
    interval: 1,
    byDay: [day],
    monthlyMode: 'dayOfMonth',
    byMonthDay: anchorDate.getDate(),
    nthWeekday: nth,
    endMode: 'never',
    until: undefined,
    count: 10,
  };
}

function parseUntilYmd(raw: string): string | undefined {
  const m = /^(\d{4})(\d{2})(\d{2})/.exec(raw.trim());
  if (!m) return undefined;
  return `${m[1]}-${m[2]}-${m[3]}`;
}

function formatUntilRfc(ymd: string): string | null {
  const clean = ymd.trim().replace(/-/g, '');
  if (!/^\d{8}$/.test(clean)) return null;
  return `${clean}T235959Z`;
}

export function parseRrule(raw: string | null | undefined, anchorDate: Date = new Date()): RruleConfig | null {
  if (!raw || !raw.trim()) return null;
  const cleaned = raw.trim().replace(/^RRULE:/i, '');
  const parts = new Map<string, string>();
  for (const segment of cleaned.split(';')) {
    const eq = segment.indexOf('=');
    if (eq <= 0) continue;
    parts.set(segment.slice(0, eq).trim().toUpperCase(), segment.slice(eq + 1).trim());
  }

  const freqRaw = parts.get('FREQ')?.toUpperCase();
  if (
    freqRaw !== 'DAILY' &&
    freqRaw !== 'WEEKLY' &&
    freqRaw !== 'MONTHLY' &&
    freqRaw !== 'YEARLY'
  ) {
    return null;
  }

  const intervalNum = Number(parts.get('INTERVAL') ?? '1');
  const interval = Number.isFinite(intervalNum) && intervalNum >= 1 ? Math.floor(intervalNum) : 1;

  const byDay: WeekdayCode[] = [];
  let nthWeekday: RruleNthWeekday | undefined;
  const byDayRaw = parts.get('BYDAY');
  if (byDayRaw) {
    for (const token of byDayRaw.split(',')) {
      const m = /^(-?\d+)?(SU|MO|TU|WE|TH|FR|SA)$/i.exec(token.trim());
      if (!m) continue;
      const code = m[2].toUpperCase() as WeekdayCode;
      if (m[1]) {
        const pos = parseInt(m[1], 10);
        if ((pos >= 1 && pos <= 4) || pos === -1) {
          nthWeekday = { pos, day: code };
        }
      } else if (!byDay.includes(code)) {
        byDay.push(code);
      }
    }
  }

  const byMonthDayRaw = parts.get('BYMONTHDAY');
  const byMonthDay = byMonthDayRaw ? parseInt(byMonthDayRaw, 10) : anchorDate.getDate();

  let monthlyMode: 'dayOfMonth' | 'nthWeekday' = 'dayOfMonth';
  if (freqRaw === 'MONTHLY' && nthWeekday) {
    monthlyMode = 'nthWeekday';
  }

  let endMode: 'never' | 'until' | 'count' = 'never';
  let until: string | undefined;
  let count: number | undefined;
  if (parts.has('UNTIL')) {
    until = parseUntilYmd(parts.get('UNTIL')!);
    if (until) endMode = 'until';
  } else if (parts.has('COUNT')) {
    const c = parseInt(parts.get('COUNT')!, 10);
    if (Number.isFinite(c) && c > 0) {
      count = c;
      endMode = 'count';
    }
  }

  return {
    freq: freqRaw,
    interval,
    byDay:
      freqRaw === 'WEEKLY' && byDay.length === 0
        ? [jsDayToWeekdayCode(anchorDate.getDay())]
        : byDay,
    monthlyMode,
    byMonthDay: Number.isFinite(byMonthDay) ? byMonthDay : anchorDate.getDate(),
    nthWeekday: nthWeekday ?? getNthOfMonthForDate(anchorDate),
    endMode,
    until,
    count: count ?? 10,
  };
}

export function buildRrule(config: RruleConfig): string {
  const tokens: string[] = [`FREQ=${config.freq}`];
  const interval = Math.max(1, Math.floor(config.interval || 1));
  if (interval > 1) {
    tokens.push(`INTERVAL=${interval}`);
  }

  if (config.freq === 'WEEKLY' && config.byDay.length > 0) {
    const sorted = [...new Set(config.byDay)].sort(
      (a, b) => weekdayCodeToJsDay(a) - weekdayCodeToJsDay(b),
    );
    tokens.push(`BYDAY=${sorted.join(',')}`);
  } else if (config.freq === 'MONTHLY') {
    if (config.monthlyMode === 'nthWeekday' && config.nthWeekday) {
      tokens.push(`BYDAY=${config.nthWeekday.pos}${config.nthWeekday.day}`);
    } else if (config.byMonthDay && config.byMonthDay >= 1 && config.byMonthDay <= 31) {
      tokens.push(`BYMONTHDAY=${config.byMonthDay}`);
    }
  }

  if (config.endMode === 'until' && config.until) {
    const untilRfc = formatUntilRfc(config.until);
    if (untilRfc) tokens.push(`UNTIL=${untilRfc}`);
  } else if (config.endMode === 'count' && config.count && config.count > 0) {
    tokens.push(`COUNT=${Math.floor(config.count)}`);
  }

  return tokens.join(';');
}

function ordinalLabel(pos: number, lang: Language): string {
  const d = getDict(lang);
  if (pos === -1) return d.rrule.ordinals[5];
  return d.rrule.ordinals[pos] ?? `${pos}`;
}

export function formatRruleDescription(
  rrule: string | null | undefined,
  lang: Language,
  anchorDate: Date = new Date(),
): string {
  const d = getDict(lang);
  if (!rrule || !rrule.trim()) return d.rrule.none;
  const parsed = parseRrule(rrule, anchorDate);
  if (!parsed) return rrule;

  let base = '';
  const n = parsed.interval;

  if (parsed.freq === 'DAILY') {
    base = n === 1 ? d.rrule.descDaily : fmt(d.rrule.descEveryNDays, { n });
  } else if (parsed.freq === 'WEEKLY') {
    const sortedDays = [...parsed.byDay].sort(
      (a, b) => weekdayCodeToJsDay(a) - weekdayCodeToJsDay(b),
    );
    if (
      n === 1 &&
      sortedDays.length === 5 &&
      sortedDays.join(',') === 'MO,TU,WE,TH,FR'
    ) {
      base = d.rrule.weekdaysOnly;
    } else {
      const daysText = sortedDays
        .map((c) => d.weekdays.long[weekdayCodeToJsDay(c)])
        .join(', ');
      base =
        n === 1
          ? fmt(d.rrule.descWeekly, { days: daysText })
          : fmt(d.rrule.descEveryNWeeks, { n, days: daysText });
    }
  } else if (parsed.freq === 'MONTHLY') {
    const head = n === 1 ? d.rrule.descMonthly : fmt(d.rrule.descEveryNMonths, { n });
    if (parsed.monthlyMode === 'nthWeekday' && parsed.nthWeekday) {
      const nth = ordinalLabel(parsed.nthWeekday.pos, lang);
      const day = d.weekdays.long[weekdayCodeToJsDay(parsed.nthWeekday.day)];
      const part = fmt(d.rrule.descMonthlyNth, { nth, day });
      base = `${head} (${part})`;
    } else {
      const dayNum = parsed.byMonthDay ?? anchorDate.getDate();
      const part = fmt(d.rrule.descMonthlyDay, { day: dayNum });
      base = `${head} (${part})`;
    }
  } else {
    base = n === 1 ? d.rrule.descYearly : fmt(d.rrule.descEveryNYears, { n });
  }

  if (parsed.endMode === 'until' && parsed.until) {
    const [y, m, day] = parsed.until.split('-').map(Number);
    const dateLabel = `${day} ${d.months.short[(m || 1) - 1]} ${y}`;
    return `${base}, ${fmt(d.rrule.descUntil, { date: dateLabel })}`;
  }
  if (parsed.endMode === 'count' && parsed.count) {
    return `${base}, ${fmt(d.rrule.descCount, { n: parsed.count })}`;
  }
  return base;
}

export interface RrulePresetOption {
  id: string;
  label: string;
  rrule: string | null;
}

export function getRrulePresets(anchorDate: Date, lang: Language): RrulePresetOption[] {
  const d = getDict(lang);
  const code = jsDayToWeekdayCode(anchorDate.getDay());
  const dayName = d.weekdays.long[anchorDate.getDay()];
  const nth = getNthOfMonthForDate(anchorDate);
  const dateLabel = `${anchorDate.getDate()} ${d.months.long[anchorDate.getMonth()]}`;

  return [
    { id: 'none', label: d.rrule.none, rrule: null },
    { id: 'daily', label: d.rrule.daily, rrule: 'FREQ=DAILY' },
    {
      id: 'weekly',
      label: fmt(d.rrule.weeklyOn, { day: dayName }),
      rrule: `FREQ=WEEKLY;BYDAY=${code}`,
    },
    {
      id: 'monthly_nth',
      label: fmt(d.rrule.monthlyNth, {
        nth: ordinalLabel(nth.pos, lang),
        day: dayName,
      }),
      rrule: `FREQ=MONTHLY;BYDAY=${nth.pos}${nth.day}`,
    },
    {
      id: 'yearly',
      label: fmt(d.rrule.yearlyOn, { date: dateLabel }),
      rrule: 'FREQ=YEARLY',
    },
    {
      id: 'weekdays',
      label: d.rrule.weekdaysOnly,
      rrule: 'FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR',
    },
  ];
}

export function formatYmdForInput(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`;
}
