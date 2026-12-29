import { describe, expect, it } from 'vitest';

import {
  emptySearchFilter,
  filterSearchItems,
  hitMatchesFilter,
  parseHitTimeMs,
  parsePaletteColorId,
  parseSearchFilterJson,
  serializeSearchFilter,
  type SearchHitView,
  type SearchFilterState,
} from './search';

function ms(hour: number): number {
  return Date.UTC(2026, 11, 22, hour, 0, 0);
}

function hit(
  calendarId: string | null,
  timeMs: number | null,
  colorId: number | null,
): SearchHitView {
  return { calendarId, timeMs, colorId };
}

describe('saved-search filter JSON contract', () => {
  it('legacy empty filter parses to pass-through defaults', () => {
    expect(parseSearchFilterJson('{}')).toEqual(emptySearchFilter());
    expect(parseSearchFilterJson('{"calendar_ids":["c1"]}')).toEqual({
      calendarIds: ['c1'],
      from: null,
      to: null,
      colorIds: [],
    });
  });

  it('malformed JSON and wrong field types fall back safely', () => {
    expect(parseSearchFilterJson('not json')).toEqual(emptySearchFilter());
    expect(parseSearchFilterJson('null')).toEqual(emptySearchFilter());
    expect(parseSearchFilterJson('{"calendar_ids":[1],"color_ids":[1,"x",0,-1,256,12],"from":42}')).toEqual({
      calendarIds: [],
      from: null,
      to: null,
      colorIds: [1, 0, 12],
    });
  });

  it('serialize uses the snake_case persistence shape and round-trips', () => {
    const filter: SearchFilterState = {
      calendarIds: ['cal-a'],
      from: '2026-12-15T12:00:00Z',
      to: null,
      colorIds: [2, 7],
    };
    const raw = serializeSearchFilter(filter);
    expect(raw).toBe(
      '{"calendar_ids":["cal-a"],"from":"2026-12-15T12:00:00Z","to":null,"color_ids":[2,7]}',
    );
    expect(parseSearchFilterJson(raw)).toEqual(filter);
  });
});

describe('search hit filter parity with gcalendar_core::search', () => {
  it('empty filter passes all hits through', () => {
    const hits = [hit('c1', ms(9), 1), hit(null, null, null)];
    expect(filterSearchItems(hits, emptySearchFilter(), (h) => h)).toEqual(hits);
  });

  it('date window boundaries are inclusive and unanchored hits drop', () => {
    const hits = [
      hit('c1', ms(8), null),
      hit('c1', ms(9), null),
      hit('c1', ms(12), null),
      hit('c1', ms(15), null),
      hit('c1', ms(16), null),
      hit(null, null, null),
    ];
    const f: SearchFilterState = {
      calendarIds: [],
      from: new Date(ms(9)).toISOString(),
      to: new Date(ms(15)).toISOString(),
      colorIds: [],
    };
    expect(filterSearchItems(hits, f, (h) => h)).toEqual([hit('c1', ms(9), null), hit('c1', ms(12), null), hit('c1', ms(15), null)]);
  });

  it('calendar scope drops tasks but keeps a calendar hit reporting its own id', () => {
    const hits = [
      hit('c1', ms(9), null),
      hit('c2', ms(9), null),
      hit(null, ms(9), null),
      hit('c1', null, null),
    ];
    const f: SearchFilterState = {
      calendarIds: ['c1'],
      from: null,
      to: null,
      colorIds: [],
    };
    expect(filterSearchItems(hits, f, (h) => h)).toEqual([hit('c1', ms(9), null), hit('c1', null, null)]);
  });

  it('colour scope is OR within slots and drops hits with a default colour', () => {
    const hits = [
      hit('c1', ms(9), 1),
      hit('c1', ms(9), 7),
      hit('c1', ms(9), null),
      hit(null, null, 1),
    ];
    const f: SearchFilterState = {
      calendarIds: [],
      from: null,
      to: null,
      colorIds: [1],
    };
    expect(filterSearchItems(hits, f, (h) => h)).toEqual([hit('c1', ms(9), 1), hit(null, null, 1)]);
  });

  it('dimensions combine with AND', () => {
    const hits = [
      hit('c1', ms(9), 1),
      hit('c2', ms(9), 1),
      hit('c1', ms(20), 1),
      hit('c1', ms(9), 7),
      hit(null, ms(9), null),
    ];
    const f: SearchFilterState = {
      calendarIds: ['c1'],
      from: new Date(ms(9)).toISOString(),
      to: new Date(ms(15)).toISOString(),
      colorIds: [1],
    };
    expect(filterSearchItems(hits, f, (h) => h)).toEqual([hit('c1', ms(9), 1)]);
    expect(hitMatchesFilter(hit('c1', ms(9), 1), f)).toBe(true);
    expect(hitMatchesFilter(hit('c1', ms(9), null), f)).toBe(false);
  });

  it('parses palette ids and date-only due anchors defensively', () => {
    expect(parsePaletteColorId('11')).toBe(11);
    expect(parsePaletteColorId('12')).toBeNull();
    expect(parsePaletteColorId('lavender')).toBeNull();
    expect(parsePaletteColorId(null)).toBeNull();
    expect(parseHitTimeMs('2026-12-22')).toBe(Date.parse('2026-12-22T00:00:00Z'));
    expect(parseHitTimeMs('bad')).toBeNull();
  });
});
