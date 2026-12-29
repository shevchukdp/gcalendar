import type { EventInstance } from './types';
import { parseYmd, toLocalYmd } from './locales/helpers';

export interface PackedTimedEvent {
  event: EventInstance;
  startMinutes: number; // minutes from day start [0..1440)
  endMinutes: number; // minutes from day start (0..1440]
  topPct: number;
  heightPct: number;
  col: number;
  totalCols: number;
  spanCols: number;
  leftPct: number;
  widthPct: number;
  hasConflict: boolean;
  stackDepth: number;
  zIndex: number;
  isStacked: boolean;
}

const STAGGER_THRESHOLD_MINUTES = 30;
const STAGGER_STEP_PCT = 10;
const MAX_STAGGER_LEFT_PCT = 42;
const MAX_NEAR_WAVE_BASE_LEFT_PCT = 28;
const BASE_Z_INDEX = 10;

/**
 * Packs overlapping timed events onto a single day's 24-hour grid using
 * connected-component clustering and Google Calendar-style stacked cascading cards.
 */
export function packTimedEventsForDay(
  events: EventInstance[],
  dayStartLocal: Date,
  minDisplayMinutes = 22,
): PackedTimedEvent[] {
  const dayStartMs = new Date(
    dayStartLocal.getFullYear(),
    dayStartLocal.getMonth(),
    dayStartLocal.getDate(),
    0,
    0,
    0,
    0,
  ).getTime();
  const dayEndMs = dayStartMs + 86_400_000;

  interface Segment {
    event: EventInstance;
    startMin: number;
    endMin: number;
    visualEndMin: number;
  }

  const segments: Segment[] = [];
  for (const ev of events) {
    if (ev.isAllDay) continue;
    const sMs = Date.parse(ev.startAt);
    const eMs = Date.parse(ev.endAt);
    if (!Number.isFinite(sMs) || !Number.isFinite(eMs)) continue;
    if (eMs <= dayStartMs || sMs >= dayEndMs) continue;

    const clippedStart = Math.max(dayStartMs, sMs);
    const clippedEnd = Math.min(dayEndMs, eMs);
    const startMin = (clippedStart - dayStartMs) / 60_000;
    const rawEndMin = Math.max(startMin + 1, (clippedEnd - dayStartMs) / 60_000);
    const visualEndMin = Math.min(1440, Math.max(rawEndMin, startMin + minDisplayMinutes));

    segments.push({ event: ev, startMin, endMin: rawEndMin, visualEndMin });
  }

  segments.sort((a, b) => {
    if (a.startMin !== b.startMin) return a.startMin - b.startMin;
    return b.endMin - a.endMin;
  });

  // Partition into connected overlapping clusters
  const clusters: Segment[][] = [];
  let currentCluster: Segment[] = [];
  let clusterMaxEnd = -1;

  for (const seg of segments) {
    if (currentCluster.length === 0) {
      currentCluster.push(seg);
      clusterMaxEnd = seg.visualEndMin;
    } else if (seg.startMin < clusterMaxEnd) {
      currentCluster.push(seg);
      clusterMaxEnd = Math.max(clusterMaxEnd, seg.visualEndMin);
    } else {
      clusters.push(currentCluster);
      currentCluster = [seg];
      clusterMaxEnd = seg.visualEndMin;
    }
  }
  if (currentCluster.length > 0) {
    clusters.push(currentCluster);
  }

  const packed: PackedTimedEvent[] = [];

  for (const cluster of clusters) {
    // Greedy column placement for col / totalCols / spanCols metadata
    const colEndTimes: number[] = [];
    const placed: { seg: Segment; col: number }[] = [];

    for (const seg of cluster) {
      let chosenCol = -1;
      for (let c = 0; c < colEndTimes.length; c++) {
        if (colEndTimes[c] <= seg.startMin) {
          chosenCol = c;
          colEndTimes[c] = seg.visualEndMin;
          break;
        }
      }
      if (chosenCol === -1) {
        chosenCol = colEndTimes.length;
        colEndTimes.push(seg.visualEndMin);
      }
      placed.push({ seg, col: chosenCol });
    }

    const totalCols = Math.max(1, colEndTimes.length);
    const hasConflict = cluster.length > 1;

    interface CascadedItem {
      seg: Segment;
      col: number;
      spanCols: number;
      idxInCluster: number;
      stackDepth: number;
      waveBaseDepth: number;
      leftPct: number;
      widthPct: number;
      zIndex: number;
      isStacked: boolean;
    }

    const cascaded: CascadedItem[] = [];

    for (let idxInCluster = 0; idxInCluster < placed.length; idxInCluster++) {
      const item = placed[idxInCluster];
      let spanCols = 1;
      for (let nextCol = item.col + 1; nextCol < totalCols; nextCol++) {
        const blocked = placed.some(
          (other) =>
            other !== item &&
            other.col === nextCol &&
            other.seg.startMin < item.seg.visualEndMin &&
            other.seg.visualEndMin > item.seg.startMin,
        );
        if (blocked) break;
        spanCols++;
      }

      const seg = item.seg;
      const activePreds = cascaded.filter(
        (other) => other.seg.startMin <= seg.startMin && other.seg.visualEndMin > seg.startMin,
      );

      if (activePreds.length === 0) {
        cascaded.push({
          seg,
          col: item.col,
          spanCols,
          idxInCluster,
          stackDepth: 0,
          waveBaseDepth: 0,
          leftPct: 0,
          widthPct: 100,
          zIndex: BASE_Z_INDEX + idxInCluster,
          isStacked: false,
        });
        continue;
      }

      const nearPreds = activePreds.filter(
        (other) => seg.startMin - other.seg.startMin < STAGGER_THRESHOLD_MINUTES,
      );

      if (nearPreds.length === 0) {
        const maxActiveDepth = Math.max(...activePreds.map((other) => other.stackDepth));
        const stackDepth = maxActiveDepth + 1;
        const leftPct = Math.min(MAX_STAGGER_LEFT_PCT, stackDepth * STAGGER_STEP_PCT);
        const widthPct = 100 - leftPct;

        cascaded.push({
          seg,
          col: item.col,
          spanCols,
          idxInCluster,
          stackDepth,
          waveBaseDepth: stackDepth,
          leftPct,
          widthPct,
          zIndex: BASE_Z_INDEX + idxInCluster,
          isStacked: true,
        });
        continue;
      }

      const earlierAncestors = activePreds.filter(
        (other) => seg.startMin - other.seg.startMin >= STAGGER_THRESHOLD_MINUTES,
      );
      const activeBaseDepth =
        earlierAncestors.length > 0
          ? Math.max(...earlierAncestors.map((other) => other.stackDepth)) + 1
          : 0;
      const inheritedBaseDepth = Math.max(0, ...nearPreds.map((other) => other.waveBaseDepth));
      const baseDepth = Math.max(activeBaseDepth, inheritedBaseDepth);
      const baseLeft = Math.min(MAX_NEAR_WAVE_BASE_LEFT_PCT, baseDepth * STAGGER_STEP_PCT);
      const avail = 100 - baseLeft;

      const currentEntry: CascadedItem = {
        seg,
        col: item.col,
        spanCols,
        idxInCluster,
        stackDepth: baseDepth,
        waveBaseDepth: baseDepth,
        leftPct: baseLeft,
        widthPct: avail,
        zIndex: BASE_Z_INDEX + idxInCluster,
        isStacked: baseDepth > 0,
      };
      cascaded.push(currentEntry);

      const wave = [...nearPreds, currentEntry].sort((a, b) => a.idxInCluster - b.idxInCluster);
      const groupSize = wave.length;
      const step = avail / groupSize;

      for (let groupIdx = 0; groupIdx < groupSize; groupIdx++) {
        const member = wave[groupIdx];
        const cardLeft = baseLeft + groupIdx * (step * 0.82);
        const cardWidth = Math.min(100 - cardLeft, Math.max(avail * 0.56, step * 1.18));
        member.leftPct = cardLeft;
        member.widthPct = cardWidth;
        member.zIndex = BASE_Z_INDEX + member.idxInCluster;
        member.stackDepth = baseDepth + groupIdx;
        member.waveBaseDepth = baseDepth;
        member.isStacked = member.stackDepth > 0 || groupIdx > 0;
      }
    }

    for (const c of cascaded) {
      const topPct = (c.seg.startMin / 1440) * 100;
      const heightPct = ((c.seg.visualEndMin - c.seg.startMin) / 1440) * 100;

      packed.push({
        event: c.seg.event,
        startMinutes: c.seg.startMin,
        endMinutes: c.seg.endMin,
        topPct,
        heightPct,
        col: c.col,
        totalCols,
        spanCols: c.spanCols,
        leftPct: c.leftPct,
        widthPct: c.widthPct,
        hasConflict,
        stackDepth: c.stackDepth,
        zIndex: c.zIndex,
        isStacked: c.isStacked,
      });
    }
  }

  return packed;
}

export interface PackedAllDaySpan {
  event: EventInstance;
  startCol: number; // 0..daysCount-1
  spanCols: number;
  row: number;
  continuesLeft: boolean;
  continuesRight: boolean;
}

/**
 * Packs All-Day and multi-day events into compact horizontal lanes for Week/Month strips.
 */
export function packAllDayEventsForSpan(
  events: EventInstance[],
  rangeStartLocal: Date,
  daysCount: number,
): PackedAllDaySpan[] {
  const dayYmds = Array.from({ length: daysCount }, (_, i) => {
    const d = new Date(
      rangeStartLocal.getFullYear(),
      rangeStartLocal.getMonth(),
      rangeStartLocal.getDate() + i,
    );
    return toLocalYmd(d);
  });

  const firstYmd = dayYmds[0];
  const lastDate = new Date(
    rangeStartLocal.getFullYear(),
    rangeStartLocal.getMonth(),
    rangeStartLocal.getDate() + daysCount,
  );
  const exclusiveEndYmd = toLocalYmd(lastDate);

  interface RawSpan {
    event: EventInstance;
    startCol: number;
    endCol: number; // inclusive
    continuesLeft: boolean;
    continuesRight: boolean;
  }

  const spans: RawSpan[] = [];

  for (const ev of events) {
    let evStartYmd: string;
    let evEndYmd: string;

    if (ev.isAllDay) {
      evStartYmd = ev.startAt.slice(0, 10);
      evEndYmd = ev.endAt.slice(0, 10);
    } else {
      const s = new Date(ev.startAt);
      const e = new Date(ev.endAt);
      // Include multi-day timed events (>24h or spanning across midnight >=24h) in all-day strip?
      // Standard Google Calendar keeps timed events <24h on grid; >=24h spans on all-day strip.
      if (e.getTime() - s.getTime() < 86_400_000) continue;
      evStartYmd = toLocalYmd(s);
      const ePlus = new Date(e.getFullYear(), e.getMonth(), e.getDate() + 1);
      evEndYmd = toLocalYmd(ePlus);
    }

    if (evEndYmd <= firstYmd || evStartYmd >= exclusiveEndYmd) continue;

    const continuesLeft = evStartYmd < firstYmd;
    const continuesRight = evEndYmd > exclusiveEndYmd;

    const clampedStart = continuesLeft ? firstYmd : evStartYmd;
    const clampedEnd = continuesRight ? exclusiveEndYmd : evEndYmd;

    const startDiff = Math.round(
      (parseYmd(clampedStart).getTime() - parseYmd(firstYmd).getTime()) / 86_400_000,
    );
    const endDiff = Math.round(
      (parseYmd(clampedEnd).getTime() - parseYmd(firstYmd).getTime()) / 86_400_000,
    );

    const startCol = Math.max(0, Math.min(daysCount - 1, startDiff));
    const endCol = Math.max(startCol, Math.min(daysCount - 1, endDiff - 1));

    spans.push({ event: ev, startCol, endCol, continuesLeft, continuesRight });
  }

  spans.sort((a, b) => {
    if (a.startCol !== b.startCol) return a.startCol - b.startCol;
    return b.endCol - b.startCol - (a.endCol - a.startCol);
  });

  const rows: boolean[][] = [];
  const out: PackedAllDaySpan[] = [];

  for (const s of spans) {
    let assignedRow = -1;
    for (let r = 0; r < rows.length; r++) {
      let free = true;
      for (let c = s.startCol; c <= s.endCol; c++) {
        if (rows[r][c]) {
          free = false;
          break;
        }
      }
      if (free) {
        assignedRow = r;
        break;
      }
    }
    if (assignedRow === -1) {
      assignedRow = rows.length;
      rows.push(Array(daysCount).fill(false));
    }
    for (let c = s.startCol; c <= s.endCol; c++) {
      rows[assignedRow][c] = true;
    }
    out.push({
      event: s.event,
      startCol: s.startCol,
      spanCols: s.endCol - s.startCol + 1,
      row: assignedRow,
      continuesLeft: s.continuesLeft,
      continuesRight: s.continuesRight,
    });
  }

  return out;
}
