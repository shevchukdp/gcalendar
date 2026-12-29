import rustSource from '../../crates/i18n/src/lib.rs?raw';
import { describe, expect, it } from 'vitest';

import {
  DE,
  EN,
  RU,
  SUPPORTED,
  UK,
  eventsCount,
  fmtTime,
  pluralForm,
  resolveLocale,
  tr,
} from './i18n';


function rustCatalog(fn: string): Record<string, string> {
  const start = rustSource.indexOf(`fn ${fn}()`);
  if (start === -1) throw new Error(`missing Rust catalog fn ${fn}`);
  const end = rustSource.indexOf('\n}', start);
  const chunk = rustSource.slice(start, end);
  const out: Record<string, string> = {};
  for (const m of chunk.matchAll(/"(?<k>[^"]+)"\s*=>\s*"((?:[^"\\]|\\[\s\S])*)"/g)) {
    const raw = m[2];
    out[m[1]] = raw
      .replace(/\\n/g, '\n')
      .replace(/\\t/g, '\t')
      .replace(/\\r/g, '\r')
      .replace(/\\"/g, '"')
      .replace(/\\\\/g, '\\');
  }
  return out;
}

describe('gcalendar TS mirror parity with Rust source of truth', () => {
  it('matches every Rust catalog key/value for en/ru/uk/de', () => {
    const rust = {
      en: rustCatalog('en'),
      ru: rustCatalog('ru'),
      uk: rustCatalog('uk'),
      de: rustCatalog('de_overlay'),
    };
    const ts = { en: EN, ru: RU, uk: UK, de: DE };
    for (const locale of ['en', 'ru', 'uk', 'de'] as const) {
      expect(Object.keys(ts[locale]).sort()).toEqual(Object.keys(rust[locale]).sort());
      expect(ts[locale]).toEqual(rust[locale]);
    }
  });
});

describe('gcalendar TS mirror parity', () => {
  it('mirrors all 674 Rust catalog keys in every locale', () => {
    const expected = Object.keys(EN).sort();
    expect(expected.length).toBe(674);
    for (const cat of [RU, UK, DE]) {
      expect(Object.keys(cat).sort()).toEqual(expected);
    }
    expect(SUPPORTED).toEqual(['en', 'ru', 'uk', 'de']);
  });

  it('contains our overlay translations in ru/uk/de', () => {
    expect(tr('ru', 'search.jump_to')).toBe('Перейти к {0}');
    expect(tr('uk', 'search.jump_to')).toBe('Перейти до {0}');
    expect(tr('de', 'settings.section_proxy')).toBe('Netzwerk-Proxy');
    expect(tr('uk', 'settings.language')).toBe('Мова');
    expect(tr('de', 'view.month')).toBe('Monat');
    expect(tr('ru', 'settings.section_sync_issues')).toBe('Проблемы синхронизации');
  });

  it('resolves locale tags, plural categories and localized formatting', () => {
    expect(resolveLocale('ru-UA')).toBe('ru');
    expect(resolveLocale('uk-UA')).toBe('uk');
    expect(resolveLocale('de-DE')).toBe('de');
    expect(resolveLocale('xx')).toBe('en');
    expect(pluralForm(1)).toBe('one');
    expect(pluralForm(2)).toBe('few');
    expect(pluralForm(5)).toBe('many');
    expect(pluralForm(11)).toBe('many');
    expect(eventsCount('ru', 2)).toBe('2 события');
    expect(eventsCount('uk', 2)).toBe('2 події');
    expect(eventsCount('de', 2)).toBe('2 Termine');
    const d = new Date(2026, 11, 5, 9, 5, 0);
    expect(fmtTime(d, 'ru')).toMatch(/09:05|9:05/);
    expect(fmtTime(d, 'de')).toMatch(/09:05|9:05/);
  });
});
