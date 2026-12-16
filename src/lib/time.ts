// Date helpers for month/week/day/agenda layout. Every launch locale starts the
// week on Monday (ISO 8601) — spec FR-21, mirroring `gcalendar_i18n::first_weekday`.

export function firstWeekday(_locale: string): number {
  return 1;
}

/**
 * Full-week rows for a month, Monday-first — the exact grid the Rust shell
 * draws (`month_view` in src/ui.rs): `lead` cells come from the previous
 * month and the grid is padded to whole weeks, i.e. `((lead + dim + 6) / 7)
 * * 7` cells, with trailing days spilling into the next month. All cells are
 * UTC-midnight Dates, so the arithmetic is DST-free.
 */
export function monthMatrix(y: number, m: number, locale = "en"): Date[][] {
  const fw = firstWeekday(locale);
  const first = new Date(Date.UTC(y, m - 1, 1));
  const days = new Date(Date.UTC(y, m, 0)).getUTCDate();
  const startDow = first.getUTCDay(); // 0..6, Sunday=0
  const offset = (startDow - fw + 7) % 7; // lead cells from the previous month
  const cells = Math.ceil((offset + days) / 7) * 7; // whole weeks, as in Rust
  const dates: Date[] = [];
  for (let i = -offset; i < cells - offset; i++) {
    // Date.UTC normalises day 0 / day 32+ into the neighbouring months.
    dates.push(new Date(Date.UTC(y, m - 1, 1 + i)));
  }
  const weeks: Date[][] = [];
  for (let i = 0; i < dates.length; i += 7) weeks.push(dates.slice(i, i + 7));
  return weeks;
}

/** Seven consecutive days starting at `monday` (fixed 24 h steps: DST-free). */
export function weekDays(monday: Date): Date[] {
  const out: Date[] = [];
  for (let i = 0; i < 7; i++) out.push(new Date(monday.getTime() + i * 86400000));
  return out;
}

/**
 * Snap a minute value to the drag/resize grid (FR-4), mirroring
 * `gcalendar_core::policy::snap_minutes`: the step is clamped to >= 1 and
 * halves round away from zero (Rust `f64::round`), so -7.5 min at step 15
 * snaps to -15 like the Rust side.
 */
export function snapMinutes(v: number, step = 15): number {
  const s = Math.max(1, step);
  const q = v / s;
  const r = q < 0 ? -Math.round(-q) : Math.round(q);
  return r * s;
}

/** Half-open intersection, the pair predicate of `policy::detect_overlap`:
 *  touching edges (`a.end === b.start`) do NOT overlap. */
export function overlaps(a: { start: number; end: number }, b: { start: number; end: number }): boolean {
  return a.start < b.end && b.start < a.end;
}

/** All intersecting pairs `(i, j)` with `i < j` — `policy::detect_overlap`. */
export function detectOverlapPairs(items: { start: number; end: number }[]): [number, number][] {
  const pairs: [number, number][] = [];
  for (let i = 0; i < items.length; i++) {
    for (let j = i + 1; j < items.length; j++) {
      if (overlaps(items[i], items[j])) pairs.push([i, j]);
    }
  }
  return pairs;
}

/**
 * Side-by-side lane index per item for the stacked/cascading week layout
 * (`assign_lanes` in src/ui.rs): an item whose end is not after its start is
 * clamped to a point interval (`e.end.max(st)` in Rust), and each overlapping
 * pair sharing a lane pushes the later item one lane to the right.
 */
export function assignLanes(items: { start: number; end: number }[]): number[] {
  const pts = items.map((e) => ({ start: e.start, end: Math.max(e.end, e.start) }));
  const lanes = pts.map(() => 0);
  for (const [i, j] of detectOverlapPairs(pts)) {
    if (lanes[i] === lanes[j]) lanes[j] = lanes[i] + 1;
  }
  return lanes;
}

/// Offset (minutes) of `zone` at the instant `at`. Unknown zones fall back to
/// UTC (offset 0), the same fallback as `policy::day_bounds` — `Intl` throws
/// on invalid zone names, Rust parses to `chrono_tz::UTC` instead.
function zoneOffset(zone: string, at: Date): number {
  let dtf: Intl.DateTimeFormat;
  try {
    dtf = new Intl.DateTimeFormat("en-GB", {
      timeZone: zone,
      hour12: false,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
    });
  } catch {
    return 0;
  }
  const p: Record<string, string> = {};
  for (const part of dtf.formatToParts(at)) p[part.type] = part.value;
  const asUtc = Date.UTC(
    Number(p.year),
    Number(p.month) - 1,
    Number(p.day),
    Number(p.hour) % 24,
    Number(p.minute),
    Number(p.second),
  );
  return (asUtc - at.getTime()) / 60000;
}

/// Local-day bounds in the entity/display zone (spec §5.7), as UTC epochs:
/// `[00:00:00, 23:59:59]` local, mirroring `policy::day_bounds` (the end is
/// clamped to at least start + 1 s, exactly like the Rust `.max(start + 1s)`).
export function dayBounds(
  zone: string | undefined,
  y: number,
  m: number,
  d: number,
): [number, number] {
  const z = zone ?? "UTC";
  const naive = Date.UTC(y, m - 1, d, 0, 0, 0);
  const one = (n: number) => {
    const off = zoneOffset(z, new Date(n));
    const refined = zoneOffset(z, new Date(n - off * 60000));
    return n - refined * 60000;
  };
  const start = one(naive);
  const end = one(naive + 86399000);
  return [start, Math.max(end, start + 1000)];
}