import type { CalendarRecord } from './types';
import { addDaysLocal, pad2, toLocalYmd, toUtcRfc3339 } from './locales/helpers';
import { jsDayToWeekdayCode, type WeekdayCode } from './rrule';

export interface ParsedQuickAdd {
  summary: string;
  startAt: string;
  endAt: string;
  isAllDay: boolean;
  rrule: string | null;
  calendarHint: string | null;
  calendarId: string | null;
  matchedDate?: boolean;
}

export interface QuickAddParseOptions {
  now?: Date;
  calendars?: Pick<CalendarRecord, 'id' | 'summary' | 'isPrimary'>[];
  defaultDurationMinutes?: number;
}

const MONTH_MAP: Record<string, number> = {
  jan: 0,
  januari: 0,
  january: 0,
  feb: 1,
  februari: 1,
  february: 1,
  mar: 2,
  maret: 2,
  march: 2,
  apr: 3,
  april: 3,
  mei: 4,
  may: 4,
  jun: 5,
  juni: 5,
  june: 5,
  jul: 6,
  juli: 6,
  july: 6,
  agu: 7,
  agustus: 7,
  aug: 7,
  august: 7,
  sep: 8,
  sept: 8,
  september: 8,
  okt: 9,
  oktober: 9,
  oct: 9,
  october: 9,
  nov: 10,
  november: 10,
  des: 11,
  desember: 11,
  dec: 11,
  december: 11,
};

const WEEKDAY_MAP: Record<string, { jsDay: number; code: WeekdayCode }> = {
  minggu: { jsDay: 0, code: 'SU' },
  ahad: { jsDay: 0, code: 'SU' },
  sun: { jsDay: 0, code: 'SU' },
  sunday: { jsDay: 0, code: 'SU' },
  senin: { jsDay: 1, code: 'MO' },
  mon: { jsDay: 1, code: 'MO' },
  monday: { jsDay: 1, code: 'MO' },
  selasa: { jsDay: 2, code: 'TU' },
  tue: { jsDay: 2, code: 'TU' },
  tues: { jsDay: 2, code: 'TU' },
  tuesday: { jsDay: 2, code: 'TU' },
  rabu: { jsDay: 3, code: 'WE' },
  wed: { jsDay: 3, code: 'WE' },
  wednesday: { jsDay: 3, code: 'WE' },
  kamis: { jsDay: 4, code: 'TH' },
  thu: { jsDay: 4, code: 'TH' },
  thur: { jsDay: 4, code: 'TH' },
  thurs: { jsDay: 4, code: 'TH' },
  thursday: { jsDay: 4, code: 'TH' },
  jumat: { jsDay: 5, code: 'FR' },
  "jum'at": { jsDay: 5, code: 'FR' },
  fri: { jsDay: 5, code: 'FR' },
  friday: { jsDay: 5, code: 'FR' },
  sabtu: { jsDay: 6, code: 'SA' },
  sat: { jsDay: 6, code: 'SA' },
  saturday: { jsDay: 6, code: 'SA' },
};

function nextOccurrenceOfWeekday(anchor: Date, targetJsDay: number, includeToday = false): Date {
  const cur = anchor.getDay();
  let diff = (targetJsDay - cur + 7) % 7;
  if (diff === 0 && !includeToday) diff = 7;
  return addDaysLocal(anchor, diff);
}

function stripMatch(text: string, fullMatch: string): string {
  return text.replace(fullMatch, ' ');
}

function resolveHourWithMeridiem(
  hour: number,
  meridiemRaw: string | undefined,
): number {
  const m = meridiemRaw?.toLowerCase();
  if (!m) return hour;
  if (m === 'am' || m === 'pagi') {
    return hour === 12 ? 0 : hour;
  }
  if (m === 'pm' || m === 'siang' || m === 'sore' || m === 'malam') {
    if (m === 'siang' && hour >= 11 && hour <= 14) return hour;
    return hour < 12 ? hour + 12 : hour;
  }
  return hour;
}

/**
 * Bilingual Indonesian & English natural-language Quick-Add parser.
 * Supports:
 * - Relative dates: "hari ini", "today", "besok", "tomorrow", "lusa", "day after tomorrow",
 *   "minggu depan", "next week", weekday names ("Senin", "Monday", etc.)
 * - Explicit dates: "15 Des", "15 Desember 2026", "Dec 15", "2026-12-15", "15/12"
 * - Times & ranges: "14:00", "14.00", "2pm", "2:30pm", "09:00-10:30", "jam 9 pagi", "pukul 14:00"
 * - Durations: "30m", "30 mnt", "30 menit", "1h", "1.5h", "1 jam"
 * - Recurrence: "tiap Senin", "every Monday", "tiap hari", "every day", "weekdays", "hari kerja"
 * - Calendar hint: "#Kuliah", "@Work"
 */
export function parseQuickAddInput(
  rawInput: string,
  options: QuickAddParseOptions = {},
): ParsedQuickAdd {
  const now = options.now ? new Date(options.now.getTime()) : new Date();
  const baseDate = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0);
  const defaultDuration = options.defaultDurationMinutes ?? 60;

  let working = rawInput.trim();

  // 1. Extract calendar hint (#Tag or @Tag)
  let calendarHint: string | null = null;
  let calendarId: string | null = null;
  const calTagMatch = /(?:^|\s)[#@]([\p{L}\p{N}_-]+)/u.exec(working);
  if (calTagMatch) {
    calendarHint = calTagMatch[1];
    working = stripMatch(working, calTagMatch[0]);
    if (options.calendars && options.calendars.length > 0) {
      const needle = calendarHint.toLowerCase();
      const found =
        options.calendars.find((c) => c.summary.toLowerCase() === needle) ??
        options.calendars.find((c) => c.summary.toLowerCase().includes(needle));
      if (found) calendarId = found.id;
    }
  }

  // 2. Extract explicit all-day marker
  let forcedAllDay = false;
  const allDayRegex = /\b(seharian|sepanjang hari|all[\s-]?day)\b/i;
  const allDayMatch = allDayRegex.exec(working);
  if (allDayMatch) {
    forcedAllDay = true;
    working = stripMatch(working, allDayMatch[0]);
  }

  // 3. Extract recurrence (tiap ... / setiap ... / every ... / daily / weekly / weekdays)
  let rrule: string | null = null;
  let targetDate = new Date(baseDate.getTime());
  let dateExplicitlyMatched = false;

  const weekdayTokensPattern =
    '(?:minggu|ahad|senin|selasa|rabu|kamis|jumat|jum\'at|sabtu|sun|sunday|mon|monday|tue|tues|tuesday|wed|wednesday|thu|thur|thurs|thursday|fri|friday|sat|saturday)';

  const recWeekdayRegex = new RegExp(
    `\\b(?:setiap|tiap|every)\\s+(${weekdayTokensPattern}(?:\\s*(?:,|dan|and|&)\\s*${weekdayTokensPattern})*)`,
    'i',
  );
  const recWeekdayMatch = recWeekdayRegex.exec(working);
  if (recWeekdayMatch) {
    const dayMatches = recWeekdayMatch[1]
      .toLowerCase()
      .split(/(?:\s*,\s*|\s+(?:dan|and)\s+|\s*&\s*)/)
      .map((t) => WEEKDAY_MAP[t.trim()])
      .filter(Boolean);
    if (dayMatches.length > 0) {
      const codes = [...new Set(dayMatches.map((d) => d.code))];
      rrule = `FREQ=WEEKLY;BYDAY=${codes.join(',')}`;
      targetDate = nextOccurrenceOfWeekday(baseDate, dayMatches[0].jsDay, true);
      dateExplicitlyMatched = true;
      working = stripMatch(working, recWeekdayMatch[0]);
    }
  }

  if (!rrule) {
    const recSimpleRegex =
      /\b(?:(setiap|tiap|every)\s+(hari kerja|weekdays?|hari|day|minggu|week|bulan|month|tahun|year)|(daily|harian|weekly|mingguan|monthly|bulanan|yearly|tahunan|weekdays?))\b/i;
    const recSimpleMatch = recSimpleRegex.exec(working);
    if (recSimpleMatch) {
      const unit = (recSimpleMatch[2] || recSimpleMatch[3] || '').toLowerCase();
      if (unit.startsWith('hari kerja') || unit.startsWith('weekday')) {
        rrule = 'FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR';
        const d = baseDate.getDay();
        if (d === 0) targetDate = addDaysLocal(baseDate, 1);
        else if (d === 6) targetDate = addDaysLocal(baseDate, 2);
      } else if (unit === 'hari' || unit === 'day' || unit === 'daily' || unit === 'harian') {
        rrule = 'FREQ=DAILY';
      } else if (unit === 'minggu' || unit === 'week' || unit === 'weekly' || unit === 'mingguan') {
        rrule = `FREQ=WEEKLY;BYDAY=${jsDayToWeekdayCode(baseDate.getDay())}`;
      } else if (unit === 'bulan' || unit === 'month' || unit === 'monthly' || unit === 'bulanan') {
        rrule = 'FREQ=MONTHLY';
      } else if (unit === 'tahun' || unit === 'year' || unit === 'yearly' || unit === 'tahunan') {
        rrule = 'FREQ=YEARLY';
      }
      working = stripMatch(working, recSimpleMatch[0]);
    }
  }

  // 4. Extract date phrases (if not already set by recurrence weekday)
  if (!dateExplicitlyMatched) {
    const relRegex =
      /\b(hari ini|today|besok|tomorrow|tmr|lusa|day after tomorrow|minggu depan|next week)\b/i;
    const relMatch = relRegex.exec(working);
    if (relMatch) {
      const token = relMatch[1].toLowerCase();
      if (token === 'besok' || token === 'tomorrow' || token === 'tmr') {
        targetDate = addDaysLocal(baseDate, 1);
      } else if (token === 'lusa' || token === 'day after tomorrow') {
        targetDate = addDaysLocal(baseDate, 2);
      } else if (token === 'minggu depan' || token === 'next week') {
        targetDate = addDaysLocal(baseDate, 7);
      }
      dateExplicitlyMatched = true;
      working = stripMatch(working, relMatch[0]);
    }
  }

  if (!dateExplicitlyMatched) {
    // ISO date: YYYY-MM-DD
    const isoMatch = /\b(\d{4})-(\d{2})-(\d{2})\b/.exec(working);
    if (isoMatch) {
      targetDate = new Date(
        parseInt(isoMatch[1], 10),
        parseInt(isoMatch[2], 10) - 1,
        parseInt(isoMatch[3], 10),
      );
      dateExplicitlyMatched = true;
      working = stripMatch(working, isoMatch[0]);
    }
  }

  if (!dateExplicitlyMatched) {
    // "15 Des" / "15 Desember 2026"
    const monthNames = Object.keys(MONTH_MAP).join('|');
    const dmMatch = new RegExp(`\\b(\\d{1,2})\\s+(${monthNames})(?:\\s+(\\d{4}))?\\b`, 'i').exec(
      working,
    );
    if (dmMatch) {
      const day = parseInt(dmMatch[1], 10);
      const monthIdx = MONTH_MAP[dmMatch[2].toLowerCase()];
      let year = dmMatch[3] ? parseInt(dmMatch[3], 10) : baseDate.getFullYear();
      if (!dmMatch[3]) {
        const candidate = new Date(year, monthIdx, day);
        if (candidate < baseDate) year += 1;
      }
      targetDate = new Date(year, monthIdx, day);
      dateExplicitlyMatched = true;
      working = stripMatch(working, dmMatch[0]);
    } else {
      // "Dec 15" / "December 15 2026"
      const mdMatch = new RegExp(`\\b(${monthNames})\\s+(\\d{1,2})(?:,?\\s+(\\d{4}))?\\b`, 'i').exec(
        working,
      );
      if (mdMatch) {
        const monthIdx = MONTH_MAP[mdMatch[1].toLowerCase()];
        const day = parseInt(mdMatch[2], 10);
        let year = mdMatch[3] ? parseInt(mdMatch[3], 10) : baseDate.getFullYear();
        if (!mdMatch[3]) {
          const candidate = new Date(year, monthIdx, day);
          if (candidate < baseDate) year += 1;
        }
        targetDate = new Date(year, monthIdx, day);
        dateExplicitlyMatched = true;
        working = stripMatch(working, mdMatch[0]);
      }
    }
  }

  if (!dateExplicitlyMatched) {
    // DD/MM or DD/MM/YYYY
    const slashMatch = /\b(\d{1,2})\/(\d{1,2})(?:\/(\d{4}))?\b/.exec(working);
    if (slashMatch) {
      const day = parseInt(slashMatch[1], 10);
      const monthIdx = parseInt(slashMatch[2], 10) - 1;
      if (monthIdx >= 0 && monthIdx <= 11 && day >= 1 && day <= 31) {
        const year = slashMatch[3] ? parseInt(slashMatch[3], 10) : baseDate.getFullYear();
        targetDate = new Date(year, monthIdx, day);
        dateExplicitlyMatched = true;
        working = stripMatch(working, slashMatch[0]);
      }
    }
  }

  if (!dateExplicitlyMatched) {
    // Standalone weekday: "Senin depan" / "next Monday" / "Jumat"
    const wdRegex = new RegExp(
      `\\b(?:(next|depan)\\s+)?(${weekdayTokensPattern})(?:\\s+(depan))?\\b`,
      'i',
    );
    const wdMatch = wdRegex.exec(working);
    if (wdMatch) {
      const info = WEEKDAY_MAP[wdMatch[2].toLowerCase()];
      if (info) {
        const forceNext = Boolean(wdMatch[1] || wdMatch[3]);
        targetDate = nextOccurrenceOfWeekday(baseDate, info.jsDay, !forceNext);
        if (forceNext && targetDate.getTime() === baseDate.getTime()) {
          targetDate = addDaysLocal(targetDate, 7);
        }
        dateExplicitlyMatched = true;
        working = stripMatch(working, wdMatch[0]);
      }
    }
  }

  // 5. Extract duration (30m, 1h, 1.5h, 45 menit, 2 jam)
  let durationMinutes: number | null = null;
  const durRegex =
    /\b(\d+(?:[.,]\d+)?)\s*(h|hr|hrs|hours?|j|jam|m|min|mins|minutes?|mnt|menit)\b/i;
  const durMatch = durRegex.exec(working);
  if (durMatch) {
    const val = parseFloat(durMatch[1].replace(',', '.'));
    const unit = durMatch[2].toLowerCase();
    if (Number.isFinite(val) && val > 0) {
      if (unit.startsWith('h') || unit.startsWith('j')) {
        durationMinutes = Math.round(val * 60);
      } else {
        durationMinutes = Math.round(val);
      }
      working = stripMatch(working, durMatch[0]);
    }
  }

  // 6. Extract time range or single time
  let startHour: number | null = null;
  let startMin = 0;
  let endHour: number | null = null;
  let endMin = 0;

  // Time range: 09:00-10:30 or 2pm-3:30pm
  const rangeRegex =
    /(?:^|\s)(?:pukul|jam|at)?\s*(\d{1,2})(?:[:.](\d{2}))?\s*(am|pm)?\s*(?:-|–|to|sampai|s\/d)\s*(\d{1,2})(?:[:.](\d{2}))?\s*(am|pm)?(?=\s|$)/i;
  const rangeMatch = rangeRegex.exec(working);
  if (rangeMatch && (rangeMatch[2] || rangeMatch[3] || rangeMatch[5] || rangeMatch[6])) {
    const sh = resolveHourWithMeridiem(parseInt(rangeMatch[1], 10), rangeMatch[3] || rangeMatch[6]);
    const sm = rangeMatch[2] ? parseInt(rangeMatch[2], 10) : 0;
    const eh = resolveHourWithMeridiem(parseInt(rangeMatch[4], 10), rangeMatch[6] || rangeMatch[3]);
    const em = rangeMatch[5] ? parseInt(rangeMatch[5], 10) : 0;
    if (sh >= 0 && sh <= 23 && sm >= 0 && sm <= 59 && eh >= 0 && eh <= 23 && em >= 0 && em <= 59) {
      startHour = sh;
      startMin = sm;
      endHour = eh;
      endMin = em;
      working = stripMatch(working, rangeMatch[0]);
    }
  }

  if (startHour === null) {
    // 14:00, 14.00, 2pm, 2:30pm, jam 9 pagi, pukul 14:00
    const singleTimeRegex =
      /\b(?:(?:pukul|jam|at)\s+)?(\d{1,2})(?:[:.](\d{2}))\s*(am|pm|pagi|siang|sore|malam)?\b|\b(?:(?:pukul|jam|at)\s+)(\d{1,2})\s*(am|pm|pagi|siang|sore|malam)?\b|\b(\d{1,2})\s*(am|pm)\b/i;
    const timeMatch = singleTimeRegex.exec(working);
    if (timeMatch) {
      if (timeMatch[1] !== undefined) {
        const h = resolveHourWithMeridiem(parseInt(timeMatch[1], 10), timeMatch[3]);
        const m = parseInt(timeMatch[2], 10);
        if (h >= 0 && h <= 23 && m >= 0 && m <= 59) {
          startHour = h;
          startMin = m;
          working = stripMatch(working, timeMatch[0]);
        }
      } else if (timeMatch[4] !== undefined) {
        const h = resolveHourWithMeridiem(parseInt(timeMatch[4], 10), timeMatch[5]);
        if (h >= 0 && h <= 23) {
          startHour = h;
          startMin = 0;
          working = stripMatch(working, timeMatch[0]);
        }
      } else if (timeMatch[6] !== undefined) {
        const h = resolveHourWithMeridiem(parseInt(timeMatch[6], 10), timeMatch[7]);
        if (h >= 0 && h <= 23) {
          startHour = h;
          startMin = 0;
          working = stripMatch(working, timeMatch[0]);
        }
      }
    }
  }

  // Clean up leftover prepositions/connectors at edges ("at ", "pada ", "jam ")
  const cleanedSummary = working
    .replace(/\s+/g, ' ')
    .replace(/^(?:pada|di|on|at)\s+/i, '')
    .replace(/\s+(?:pada|on|at)$/i, '')
    .trim();

  const summary = cleanedSummary || rawInput.trim();
  const isAllDay = forcedAllDay || startHour === null;

  if (isAllDay) {
    const startYmd = toLocalYmd(targetDate);
    const endYmd = toLocalYmd(addDaysLocal(targetDate, 1));
    return {
      summary,
      startAt: startYmd,
      endAt: endYmd,
      isAllDay: true,
      rrule,
      calendarHint,
      calendarId,
      matchedDate: dateExplicitlyMatched,
    };
  }

  const startDate = new Date(
    targetDate.getFullYear(),
    targetDate.getMonth(),
    targetDate.getDate(),
    startHour!,
    startMin,
    0,
    0,
  );

  let endDate: Date;
  if (endHour !== null) {
    endDate = new Date(
      targetDate.getFullYear(),
      targetDate.getMonth(),
      targetDate.getDate(),
      endHour,
      endMin,
      0,
      0,
    );
    if (endDate <= startDate) {
      endDate = new Date(startDate.getTime() + (durationMinutes ?? defaultDuration) * 60_000);
    }
  } else {
    const dur = durationMinutes ?? defaultDuration;
    endDate = new Date(startDate.getTime() + dur * 60_000);
  }

  return {
    summary,
    startAt: toUtcRfc3339(startDate),
    endAt: toUtcRfc3339(endDate),
    isAllDay: false,
    rrule,
    calendarHint,
    calendarId,
    matchedDate: dateExplicitlyMatched,
  };
}

/**
 * Parses a pure date jump string for Ctrl+K Command Palette (e.g. "15 Des", "besok", "2026-12-20").
 */
export function parseDateJump(input: string, now: Date = new Date()): Date | null {
  const trimmed = input.trim();
  if (!trimmed) return null;
  const parsed = parseQuickAddInput(trimmed, { now });
  if (!parsed.matchedDate) return null;
  const ymd = parsed.isAllDay ? parsed.startAt : toLocalYmd(new Date(parsed.startAt));
  const [y, m, d] = ymd.split('-').map(Number);
  return new Date(y, m - 1, d);
}

export function formatParsedTimeSummary(parsed: ParsedQuickAdd): string {
  if (parsed.isAllDay) return parsed.startAt;
  const s = new Date(parsed.startAt);
  const e = new Date(parsed.endAt);
  return `${toLocalYmd(s)} ${pad2(s.getHours())}:${pad2(s.getMinutes())}–${pad2(e.getHours())}:${pad2(e.getMinutes())}`;
}
