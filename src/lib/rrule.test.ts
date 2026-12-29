import { describe, expect, it } from 'vitest';
import {
  buildRrule,
  createDefaultRruleConfig,
  formatRruleDescription,
  getRrulePresets,
  parseRrule,
} from './rrule';

describe('rrule builder, parser, and formatter', () => {
  const dec2 = new Date(2026, 11, 2); // Wednesday Dec 2, 2026

  it('builds and parses weekly rule with interval and multiple weekdays', () => {
    const rrule = buildRrule({
      freq: 'WEEKLY',
      interval: 2,
      byDay: ['FR', 'MO', 'WE'],
      monthlyMode: 'dayOfMonth',
      endMode: 'never',
    });
    expect(rrule).toBe('FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE,FR');

    const parsed = parseRrule(rrule, dec2);
    expect(parsed?.freq).toBe('WEEKLY');
    expect(parsed?.interval).toBe(2);
    expect(parsed?.byDay).toEqual(['MO', 'WE', 'FR']);
    expect(parsed?.endMode).toBe('never');
  });

  it('builds and parses monthly nth weekday (e.g. 2TU) with UNTIL date', () => {
    const rrule = buildRrule({
      freq: 'MONTHLY',
      interval: 1,
      byDay: [],
      monthlyMode: 'nthWeekday',
      nthWeekday: { pos: 2, day: 'TU' },
      endMode: 'until',
      until: '2027-06-30',
    });
    expect(rrule).toBe('FREQ=MONTHLY;BYDAY=2TU;UNTIL=20270630T235959Z');

    const parsed = parseRrule(`RRULE:${rrule}`, dec2);
    expect(parsed?.freq).toBe('MONTHLY');
    expect(parsed?.monthlyMode).toBe('nthWeekday');
    expect(parsed?.nthWeekday).toEqual({ pos: 2, day: 'TU' });
    expect(parsed?.endMode).toBe('until');
    expect(parsed?.until).toBe('2027-06-30');
  });

  it('builds and parses COUNT end mode', () => {
    const rrule = buildRrule({
      freq: 'DAILY',
      interval: 3,
      byDay: [],
      monthlyMode: 'dayOfMonth',
      endMode: 'count',
      count: 12,
    });
    expect(rrule).toBe('FREQ=DAILY;INTERVAL=3;COUNT=12');

    const parsed = parseRrule(rrule, dec2);
    expect(parsed?.endMode).toBe('count');
    expect(parsed?.count).toBe(12);
  });

  it('formats bilingual ID and EN human descriptions accurately', () => {
    expect(formatRruleDescription('FREQ=DAILY', 'id', dec2)).toBe('Setiap hari');
    expect(formatRruleDescription('FREQ=DAILY', 'en', dec2)).toBe('Daily');

    const nthDescId = formatRruleDescription('FREQ=MONTHLY;BYDAY=2TU;COUNT=5', 'id', dec2);
    expect(nthDescId).toContain('ke-2 Selasa');
    expect(nthDescId).toContain('5 kali');

    const nthDescEn = formatRruleDescription('FREQ=MONTHLY;BYDAY=2TU;COUNT=5', 'en', dec2);
    expect(nthDescEn).toContain('2nd Tuesday');
    expect(nthDescEn).toContain('5 times');

    expect(formatRruleDescription('FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR', 'id', dec2)).toBe(
      'Setiap hari kerja (Senin–Jumat)',
    );
  });

  it('produces sensible presets and default config', () => {
    const cfg = createDefaultRruleConfig(dec2);
    expect(cfg.freq).toBe('WEEKLY');
    expect(cfg.byDay).toEqual(['WE']);
    const presets = getRrulePresets(dec2, 'id');
    expect(presets.length).toBeGreaterThanOrEqual(6);
    expect(presets[0].rrule).toBeNull();
  });
});
