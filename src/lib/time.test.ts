// Edge-case coverage for the pure date/layout helpers, cross-checked against
// the Rust shell: month grid (`month_view` in src/ui.rs), week columns
// (`week_days`), snapping (`policy::snap_minutes`), overlap pairs and lanes
// (`policy::detect_overlap` + `assign_lanes`), day bounds (`policy::day_bounds`).

import { describe, it, expect } from "vitest";
import {
  monthMatrix,
  weekDays,
  snapMinutes,
  overlaps,
  detectOverlapPairs,
  assignLanes,
  firstWeekday,
  dayBounds,
} from "./time";

const DAY_MS = 86400000;
const iso = (d: Date) => d.toISOString();

describe("monthMatrix", () => {
  it("Dec 2026 is exactly five weeks — the Rust whole-week formula (regression: 6 weeks)", () => {
    // Dec 1 2026 is a Tuesday: lead = 1, dim = 31 → ((1 + 31 + 6) / 7) * 7 = 35.
    const m = monthMatrix(2026, 12, "en");
    expect(m.length).toBe(5);
    expect(m.flat()).toHaveLength(35);
    expect(iso(m[0][0])).toBe("2026-11-30T00:00:00.000Z"); // Monday lead cell
    expect(iso(m[4][6])).toBe("2027-01-03T00:00:00.000Z"); // trailing spill
  });

  it("a month starting on Monday needs no trailing week", () => {
    // Feb 2021: Feb 1 is a Monday, 28 days → exactly 4 whole weeks.
    const m = monthMatrix(2021, 2, "en");
    expect(m.length).toBe(4);
    expect(iso(m[0][0])).toBe("2021-02-01T00:00:00.000Z");
    expect(iso(m[3][6])).toBe("2021-02-28T00:00:00.000Z");
  });

  it("a month starting on Sunday pads six lead days from the previous month", () => {
    // Feb 2026: Feb 1 is a Sunday → offset 6; 6 + 28 = 34 ≤ 35 cells.
    const m = monthMatrix(2026, 2, "en");
    expect(m.length).toBe(5);
    expect(iso(m[0][0])).toBe("2026-01-26T00:00:00.000Z"); // Monday
    expect(iso(m[4][6])).toBe("2026-03-01T00:00:00.000Z");
  });

  it("leap-year February keeps Feb 29 in the grid", () => {
    // Feb 2024: Feb 1 is a Thursday, 29 days → lead 3, 35 cells.
    const m = monthMatrix(2024, 2, "en").flat();
    expect(m).toHaveLength(35);
    expect(iso(m[0])).toBe("2024-01-29T00:00:00.000Z");
    expect(m.some((d) => iso(d) === "2024-02-29T00:00:00.000Z")).toBe(true);
    expect(iso(m[34])).toBe("2024-03-03T00:00:00.000Z");
  });

  it("every row is seven consecutive UTC-midnight days starting on Monday", () => {
    for (const [y, mo] of [
      [2026, 12], [2026, 2], [2024, 2], [2021, 2], [2026, 1], [2027, 1], [2025, 8],
    ] as const) {
      const m = monthMatrix(y, mo, "en");
      for (const w of m) {
        expect(w).toHaveLength(7);
        expect(w[0].getUTCDay()).toBe(1); // Monday-first for every locale
        for (let i = 1; i < 7; i++) {
          expect(w[i].getTime() - w[i - 1].getTime()).toBe(DAY_MS);
          expect(w[i].getUTCHours()).toBe(0);
        }
      }
      // rows are consecutive too: the grid is one unbroken day sequence
      const flat = m.flat();
      for (let i = 1; i < flat.length; i++) {
        expect(flat[i].getTime() - flat[i - 1].getTime()).toBe(DAY_MS);
      }
    }
  });

  it("lead and trailing cells cross month and year boundaries", () => {
    const jan = monthMatrix(2026, 1, "en").flat();
    expect(iso(jan[0])).toBe("2025-12-29T00:00:00.000Z"); // lead in Dec 2025
    expect(jan.some((d) => iso(d) === "2026-02-01T00:00:00.000Z")).toBe(true); // spill
    const dec = monthMatrix(2026, 12, "en").flat();
    expect(iso(dec[dec.length - 1])).toBe("2027-01-03T00:00:00.000Z"); // spill into 2027
  });

  it("first row agrees with weekDays on the lead cell", () => {
    const m = monthMatrix(2026, 12, "ru");
    expect(weekDays(m[0][0])).toEqual(m[0]);
  });

  it("all launch locales share the Monday grid", () => {
    for (const tag of ["en", "ru", "uk", "de"]) {
      for (const [y, mo] of [[2026, 12], [2026, 2], [2024, 2]] as const) {
        const m = monthMatrix(y, mo, tag);
        expect(m[0][0].getUTCDay()).toBe(firstWeekday(tag));
        expect(m[0][0].getUTCDay()).toBe(1);
      }
    }
  });
});

describe("weekDays", () => {
  it("returns seven consecutive days from the given Monday", () => {
    const mon = new Date(Date.UTC(2026, 11, 14));
    const w = weekDays(mon);
    expect(w).toHaveLength(7);
    expect(w[0].getTime()).toBe(mon.getTime());
    expect(iso(w[6])).toBe("2026-12-20T00:00:00.000Z");
  });

  it("spans two months", () => {
    const w = weekDays(new Date(Date.UTC(2026, 10, 30))); // Mon Nov 30 2026
    expect(iso(w[0])).toBe("2026-11-30T00:00:00.000Z");
    expect(iso(w[6])).toBe("2026-12-06T00:00:00.000Z");
  });

  it("spans a year boundary", () => {
    const w = weekDays(new Date(Date.UTC(2026, 11, 28))); // Mon Dec 28 2026
    expect(iso(w[0])).toBe("2026-12-28T00:00:00.000Z");
    expect(iso(w[6])).toBe("2027-01-03T00:00:00.000Z");
  });

  it("uses fixed 24 h steps across DST transitions (DST-less arithmetic)", () => {
    // US DST starts Sun 2026-03-08; Kyiv's is Sun 2026-03-29. Fixed epoch
    // steps keep every cell at UTC midnight regardless of zone rules.
    for (const start of [Date.UTC(2026, 2, 2), Date.UTC(2026, 2, 23)]) {
      const w = weekDays(new Date(start));
      expect(w).toHaveLength(7);
      for (let i = 0; i < 7; i++) {
        expect(w[i].getTime() - start).toBe(i * DAY_MS);
        expect(w[i].getUTCHours()).toBe(0);
        expect(w[i].getUTCMinutes()).toBe(0);
      }
    }
  });

  it("does not mutate the input date", () => {
    const mon = new Date(Date.UTC(2026, 11, 14));
    const before = mon.getTime();
    weekDays(mon);
    expect(mon.getTime()).toBe(before);
  });
});

describe("snapMinutes", () => {
  it("matches the Rust policy tests", () => {
    expect(snapMinutes(92, 15)).toBe(90);
    expect(snapMinutes(98, 15)).toBe(105);
    expect(snapMinutes(8, 30)).toBe(0);
  });

  it("leaves exact grid points untouched", () => {
    expect(snapMinutes(0, 15)).toBe(0);
    expect(snapMinutes(90, 15)).toBe(90);
    expect(snapMinutes(45, 15)).toBe(45);
    expect(snapMinutes(60, 60)).toBe(60);
  });

  it("snaps grid boundaries to the nearer step", () => {
    expect(snapMinutes(7, 15)).toBe(0); // 7/15 < 0.5
    expect(snapMinutes(8, 15)).toBe(15); // 8/15 > 0.5
    expect(snapMinutes(14, 30)).toBe(0);
    expect(snapMinutes(16, 30)).toBe(30);
  });

  it("rounds halves away from zero, like Rust f64::round", () => {
    expect(snapMinutes(7.5, 15)).toBe(15);
    expect(snapMinutes(-7.5, 15)).toBe(-15); // JS Math.round(-0.5) would give 0
    expect(snapMinutes(-8, 15)).toBe(-15);
    expect(snapMinutes(-92, 15)).toBe(-90);
  });

  it("clamps the step to at least 1, like the Rust helper", () => {
    expect(snapMinutes(92, 0)).toBe(92); // step → 1
    expect(snapMinutes(92, -15)).toBe(92); // negative step → 1
    expect(snapMinutes(7, 0)).toBe(7);
  });

  it("defaults to the 15-minute drag grid", () => {
    expect(snapMinutes(37)).toBe(30);
    expect(snapMinutes(38)).toBe(45);
    expect(snapMinutes(1439)).toBe(1440); // end of day snaps to the next midnight
  });
});

describe("overlaps / detectOverlapPairs", () => {
  it("touching edges do not overlap (half-open semantics)", () => {
    expect(overlaps({ start: 0, end: 10 }, { start: 10, end: 20 })).toBe(false);
    expect(overlaps({ start: 10, end: 20 }, { start: 0, end: 10 })).toBe(false);
  });

  it("detects partial overlap, containment and identity; symmetric", () => {
    expect(overlaps({ start: 0, end: 10 }, { start: 9, end: 12 })).toBe(true);
    expect(overlaps({ start: 9, end: 12 }, { start: 0, end: 10 })).toBe(true);
    expect(overlaps({ start: 2, end: 8 }, { start: 0, end: 10 })).toBe(true); // contained
    expect(overlaps({ start: 0, end: 10 }, { start: 0, end: 10 })).toBe(true); // identical
    expect(overlaps({ start: 0, end: 5 }, { start: 20, end: 30 })).toBe(false);
  });

  it("a point interval overlaps only what strictly contains it", () => {
    expect(overlaps({ start: 5, end: 5 }, { start: 0, end: 10 })).toBe(true);
    expect(overlaps({ start: 10, end: 10 }, { start: 0, end: 10 })).toBe(false); // on the edge
    expect(overlaps({ start: 5, end: 5 }, { start: 5, end: 5 })).toBe(false);
  });

  it("pairs are ordered i < j and skip non-intersecting combinations", () => {
    const chain = [
      { start: 0, end: 10 },
      { start: 5, end: 15 },
      { start: 10, end: 20 },
    ];
    expect(detectOverlapPairs(chain)).toEqual([
      [0, 1],
      [1, 2],
    ]); // (0,2) touch at 10 → no pair
    expect(detectOverlapPairs([])).toEqual([]);
    expect(detectOverlapPairs([{ start: 0, end: 1 }])).toEqual([]);
  });
});

describe("assignLanes", () => {
  it("three mutually overlapping events get three lanes", () => {
    const three = [
      { start: 0, end: 10 },
      { start: 2, end: 8 },
      { start: 4, end: 12 },
    ];
    expect(assignLanes(three)).toEqual([0, 1, 2]);
  });

  it("a chain of overlaps alternates back to lane 0 (Rust trace)", () => {
    // a–b and b–c overlap, a–c only touch → [0, 1, 0] exactly as assign_lanes
    const chain = [
      { start: 0, end: 10 },
      { start: 5, end: 15 },
      { start: 10, end: 20 },
    ];
    expect(assignLanes(chain)).toEqual([0, 1, 0]);
  });

  it("disjoint and merely touching events stay in lane 0", () => {
    expect(assignLanes([
      { start: 0, end: 10 },
      { start: 10, end: 20 },
      { start: 20, end: 30 },
    ])).toEqual([0, 0, 0]);
    expect(assignLanes([])).toEqual([]);
  });

  it("clamps an end-before-start item to a point interval (e.end.max(st))", () => {
    // point at 5 inside (0,10): overlaps → pushed to lane 1
    expect(assignLanes([
      { start: 0, end: 10 },
      { start: 5, end: 5 },
    ])).toEqual([0, 1]);
    // point exactly on the boundary does not overlap
    expect(assignLanes([
      { start: 0, end: 10 },
      { start: 10, end: 3 },
    ])).toEqual([0, 0]);
  });

  it("lane order follows input order, like the Rust index-based loop", () => {
    expect(assignLanes([
      { start: 5, end: 15 },
      { start: 0, end: 10 },
    ])).toEqual([0, 1]);
  });
});

describe("firstWeekday", () => {
  it("is Monday (ISO) for every locale, matching gcalendar_i18n::first_weekday", () => {
    for (const tag of ["en", "ru", "uk", "de", "en-US", "uk-UA", "fr", ""]) {
      expect(firstWeekday(tag)).toBe(1);
    }
  });
});

describe("dayBounds", () => {
  it("Kyiv in winter: local 00:00 is 22:00Z the day before (UTC+2)", () => {
    const [a, b] = dayBounds("Europe/Kyiv", 2026, 12, 15);
    expect(iso(new Date(a))).toBe("2026-12-14T22:00:00.000Z");
    expect(iso(new Date(b))).toBe("2026-12-15T21:59:59.000Z");
    expect(b - a).toBe(86399000);
  });

  it("UTC and undefined zone give UTC midnight bounds", () => {
    for (const z of ["UTC", undefined]) {
      const [a, b] = dayBounds(z, 2026, 12, 15);
      expect(iso(new Date(a))).toBe("2026-12-15T00:00:00.000Z");
      expect(iso(new Date(b))).toBe("2026-12-15T23:59:59.000Z");
    }
  });

  it("Tokyo (UTC+9, no DST) shifts nine hours back", () => {
    const [a, b] = dayBounds("Asia/Tokyo", 2026, 12, 15);
    expect(iso(new Date(a))).toBe("2026-12-14T15:00:00.000Z");
    expect(iso(new Date(b))).toBe("2026-12-15T14:59:59.000Z");
  });

  it("a fixed-offset zone (Etc/GMT+5 = UTC-5) needs no refinement", () => {
    const [a, b] = dayBounds("Etc/GMT+5", 2026, 12, 15);
    expect(iso(new Date(a))).toBe("2026-12-15T05:00:00.000Z");
    expect(iso(new Date(b))).toBe("2026-12-16T04:59:59.000Z");
    expect(b - a).toBe(86399000);
  });

  it("follows DST in a real zone: New York is UTC-4 in June, UTC-5 in December", () => {
    const [summerA, summerB] = dayBounds("America/New_York", 2026, 6, 15);
    expect(iso(new Date(summerA))).toBe("2026-06-15T04:00:00.000Z");
    expect(iso(new Date(summerB))).toBe("2026-06-16T03:59:59.000Z");
    const [winterA, winterB] = dayBounds("America/New_York", 2026, 12, 15);
    expect(iso(new Date(winterA))).toBe("2026-12-15T05:00:00.000Z");
    expect(iso(new Date(winterB))).toBe("2026-12-16T04:59:59.000Z");
  });

  it("unknown zones fall back to UTC instead of throwing (Rust: chrono_tz::UTC)", () => {
    // the Rust policy test uses "Mars/Nicosia"; Intl throws RangeError on it
    for (const z of ["Mars/Nicosia", "", "not/a/zone"]) {
      const [a, b] = dayBounds(z, 2026, 12, 15);
      expect(iso(new Date(a))).toBe("2026-12-15T00:00:00.000Z");
      expect(iso(new Date(b))).toBe("2026-12-15T23:59:59.000Z");
    }
  });

  it("spans month and year edges correctly", () => {
    const [nye] = dayBounds("Europe/Kyiv", 2027, 1, 1);
    expect(iso(new Date(nye))).toBe("2026-12-31T22:00:00.000Z");
    const [,nye2] = dayBounds("Europe/Kyiv", 2026, 12, 31);
    expect(iso(new Date(nye2))).toBe("2026-12-31T21:59:59.000Z");
    const [feb28] = dayBounds("UTC", 2024, 2, 29); // leap day exists
    expect(iso(new Date(feb28))).toBe("2024-02-29T00:00:00.000Z");
  });

  it("end is always after start (Rust clamps to start + 1 s)", () => {
    for (const z of ["UTC", "Europe/Kyiv", "Asia/Tokyo", "America/New_York", "Mars/Nicosia"]) {
      const [a, b] = dayBounds(z, 2026, 3, 29); // Kyiv/NY DST-change day
      expect(b).toBeGreaterThan(a);
    }
  });
});