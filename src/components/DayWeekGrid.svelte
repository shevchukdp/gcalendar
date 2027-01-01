<script lang="ts">
  import { onDestroy, onMount } from 'svelte';
  import { AlertTriangle, Check, Repeat, Video } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import {
    formatTimeStr,
    getWeekDates,
    i18n,
    pad2,
    toLocalYmd,
    toUtcRfc3339,
  } from '../lib/i18n.svelte';
  import { packAllDayEventsForSpan, packTimedEventsForDay } from '../lib/layout';
  import { busyBlocksForDay } from '../lib/busy';
  import type { EventInstance, TaskRecord } from '../lib/types';

  interface DraftSlot {
    start: Date;
    end: Date;
    summary: string;
    colorHex: string;
  }

  interface Props {
    daysCount: 1 | 7;
    selectedEventKey?: string | null;
    draftSlot?: DraftSlot | null;
    canStartSlotCreate?: () => boolean;
    onSelectEvent: (ev: EventInstance, anchorRect?: DOMRect) => void;
    onContextEvent: (ev: EventInstance, x: number, y: number) => void;
    onSlotCreate: (start: Date, end: Date, anchorRect: DOMRect) => void;
    onRescheduleEvent: (
      ev: EventInstance,
      newStartAt: string,
      newEndAt: string,
      kind: 'move' | 'resize',
    ) => void;
  }

  let {
    daysCount,
    selectedEventKey = null,
    draftSlot = null,
    canStartSlotCreate,
    onSelectEvent,
    onContextEvent,
    onSlotCreate,
    onRescheduleEvent,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const hourHeight = $derived(appStore.settings.density === 'compact' ? 44 : 60);
  const totalGridHeight = $derived(hourHeight * 24);
  // Stable string, changes only when the local day changes — used for day highlighting
  const todayYmd = $derived(toLocalYmd(new Date(appStore.nowMs)));
  // Full Date kept for the real-time now indicator (needs hour/minute/second precision)
  const today = $derived(new Date(appStore.nowMs));

  const days = $derived.by(() => {
    if (daysCount === 1) {
      const a = appStore.selectedDate;
      return [new Date(a.getFullYear(), a.getMonth(), a.getDate(), 0, 0, 0, 0)];
    }
    return getWeekDates(appStore.selectedDate, appStore.settings.weekStartsOn);
  });

  const allDaySpans = $derived(
    packAllDayEventsForSpan(appStore.events, days[0], days.length),
  );

  const allDayMaxRows = $derived(
    allDaySpans.reduce((max, s) => Math.max(max, s.row + 1), 0),
  );

  const tasksByDay = $derived.by(() => {
    const map = new Map<string, TaskRecord[]>();
    if (!appStore.settings.showTasksInAllDay) return map;
    for (const t of appStore.tasks) {
      if (!t.dueDate) continue;
      const ymd = t.dueDate.slice(0, 10);
      const list = map.get(ymd) ?? [];
      list.push(t);
      map.set(ymd, list);
    }
    return map;
  });

  const hasAllDayTasks = $derived(
    days.some((day) => (tasksByDay.get(toLocalYmd(day))?.length ?? 0) > 0),
  );

  const packedByDay = $derived(
    days.map((day) => packTimedEventsForDay(appStore.events, day)),
  );

  const busyByDay = $derived.by(() => {
    const selectedIds = new Set(appStore.selectedCalendarIds);
    return days.map((day) =>
      busyBlocksForDay(
        appStore.busyRanges,
        selectedIds,
        day,
        hourHeight,
        totalGridHeight,
      ),
    );
  });

  const nowMinutesOfDay = $derived(
    today.getHours() * 60 + today.getMinutes() + today.getSeconds() / 60,
  );
  const nowTopPx = $derived((nowMinutesOfDay / 1440) * totalGridHeight);

  const hours = Array.from({ length: 24 }, (_, i) => i);

  let scrollEl: HTMLDivElement | undefined = $state();
  let gridColumnsEl: HTMLDivElement | undefined = $state();
  let scrollbarWidth = $state(0);

  function syncScrollbarWidth() {
    if (!scrollEl) return;
    const next = Math.max(0, scrollEl.offsetWidth - scrollEl.clientWidth);
    if (next !== scrollbarWidth) {
      scrollbarWidth = next;
    }
  }

  $effect(() => {
    void hourHeight;
    void daysCount;
    void appStore.settings.leftSidebarOpen;
    void appStore.settings.rightSidebarOpen;
    requestAnimationFrame(syncScrollbarWidth);
  });

  onMount(() => {
    if (scrollEl) {
      const targetHour = Math.max(0, Math.min(16, new Date().getHours() - 2));
      scrollEl.scrollTop =
        appStore.gridScrollTop !== null ? appStore.gridScrollTop : targetHour * hourHeight;
      syncScrollbarWidth();
    }

    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined' && scrollEl) {
      ro = new ResizeObserver(() => syncScrollbarWidth());
      ro.observe(scrollEl);
    }
    window.addEventListener('resize', syncScrollbarWidth);
    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', syncScrollbarWidth);
    };
  });

  function formatHourLabel(hour: number): string {
    if (hour === 0) return '';
    if (appStore.settings.timeFormat === '24h') {
      return `${pad2(hour)}:00`;
    }
    const h12 = hour % 12 === 0 ? 12 : hour % 12;
    return `${h12} ${hour < 12 ? 'AM' : 'PM'}`;
  }

  let activeSlotDragCleanup: (() => void) | null = null;
  let activeEventDragCleanup: (() => void) | null = null;
  let slotDrag = $state<{
    colIdx: number;
    day: Date;
    startMin: number;
    endMin: number;
  } | null>(null);

  onDestroy(() => {
    activeSlotDragCleanup?.();
    activeSlotDragCleanup = null;
    activeEventDragCleanup?.();
    activeEventDragCleanup = null;
  });

  function startSlotCreatePointer(day: Date, colIdx: number, e: PointerEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('[data-event-card],[data-draft-slot]')) return;
    if (canStartSlotCreate && !canStartSlotCreate()) return;

    const colEl = e.currentTarget as HTMLElement;
    const colRect = colEl.getBoundingClientRect();
    if (colRect.height <= 0) return;

    const startY = e.clientY;
    const pointerYToMins = (clientY: number) => {
      const relY = Math.max(0, Math.min(colRect.height, clientY - colRect.top));
      return Math.max(0, Math.min(1440, (relY / colRect.height) * 1440));
    };

    const startRawMin = pointerYToMins(startY);
    const dragAnchorMin = Math.max(0, Math.min(1425, Math.floor(startRawMin / 15) * 15));
    let activated = false;

    const onMove = (moveEv: PointerEvent) => {
      if (!activated) {
        if (Math.abs(moveEv.clientY - startY) < 5) return;
        activated = true;
        try {
          colEl.setPointerCapture(moveEv.pointerId);
        } catch {
          // ignore if capture unavailable
        }
      }
      const curRawMin = pointerYToMins(moveEv.clientY);
      const curSnappedMin = Math.max(0, Math.min(1440, Math.round(curRawMin / 15) * 15));
      let sMin: number;
      let eMin: number;
      if (curSnappedMin >= dragAnchorMin) {
        sMin = dragAnchorMin;
        eMin = Math.min(1440, Math.max(sMin + 15, curSnappedMin));
      } else {
        sMin = Math.max(0, curSnappedMin);
        eMin = Math.min(1440, Math.max(sMin + 15, dragAnchorMin));
      }
      slotDrag = { colIdx, day, startMin: sMin, endMin: eMin };
    };

    const cleanup = () => {
      slotDrag = null;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onCancel);
      activeSlotDragCleanup = null;
    };

    const onUp = () => {
      const wasActivated = activated;
      const finalSlot = slotDrag;
      const draftEl = colEl.querySelector<HTMLElement>('[data-draft-slot]');
      const draftRect = wasActivated && draftEl ? draftEl.getBoundingClientRect() : null;
      cleanup();

      let sMin: number;
      let eMin: number;
      if (wasActivated && finalSlot) {
        sMin = finalSlot.startMin;
        eMin = finalSlot.endMin;
      } else {
        sMin = Math.max(0, Math.min(1410, Math.floor(startRawMin / 30) * 30));
        eMin = Math.min(1440, sMin + 60);
      }

      const start = new Date(
        day.getFullYear(),
        day.getMonth(),
        day.getDate(),
        Math.floor(sMin / 60),
        sMin % 60,
        0,
        0,
      );
      const end = new Date(
        day.getFullYear(),
        day.getMonth(),
        day.getDate(),
        Math.floor(eMin / 60),
        eMin % 60,
        0,
        0,
      );

      let anchorRect = draftRect;
      if (!anchorRect) {
        const latestColRect = colEl.getBoundingClientRect();
        const topPct = (sMin / 1440) * 100;
        const heightPct = (Math.max(15, eMin - sMin) / 1440) * 100;
        anchorRect = new DOMRect(
          latestColRect.left + 2,
          latestColRect.top + (topPct / 100) * latestColRect.height,
          Math.max(24, latestColRect.width - 5),
          Math.max(14, (heightPct / 100) * latestColRect.height),
        );
      }
      onSlotCreate(start, end, anchorRect);
    };

    const onCancel = () => {
      cleanup();
    };

    activeSlotDragCleanup?.();
    activeSlotDragCleanup = cleanup;
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
  }

  interface ColumnDraftDisplay {
    startDateObj: Date;
    endDateObj: Date;
    topPct: number;
    heightPct: number;
    summary: string;
    colorHex: string;
  }

  function getColumnDraft(day: Date, colIdx: number): ColumnDraftDisplay | null {
    if (slotDrag && slotDrag.colIdx === colIdx) {
      const s = new Date(
        day.getFullYear(),
        day.getMonth(),
        day.getDate(),
        Math.floor(slotDrag.startMin / 60),
        slotDrag.startMin % 60,
        0,
        0,
      );
      const e = new Date(
        day.getFullYear(),
        day.getMonth(),
        day.getDate(),
        Math.floor(slotDrag.endMin / 60),
        slotDrag.endMin % 60,
        0,
        0,
      );
      return {
        startDateObj: s,
        endDateObj: e,
        topPct: (slotDrag.startMin / 1440) * 100,
        heightPct: ((slotDrag.endMin - slotDrag.startMin) / 1440) * 100,
        summary: '',
        colorHex:
          appStore.primaryCalendar?.backgroundColor ??
          appStore.calendars[0]?.backgroundColor ??
          '#1A73E8',
      };
    }
    if (!slotDrag && draftSlot) {
      const dayStartMs = new Date(
        day.getFullYear(),
        day.getMonth(),
        day.getDate(),
        0,
        0,
        0,
        0,
      ).getTime();
      const dayEndMs = dayStartMs + 86_400_000;
      const dsMs = draftSlot.start.getTime();
      const deMs = draftSlot.end.getTime();
      if (deMs > dayStartMs && dsMs < dayEndMs) {
        const clippedS = Math.max(dayStartMs, dsMs);
        const clippedE = Math.min(dayEndMs, deMs);
        const startMin = (clippedS - dayStartMs) / 60_000;
        const endMin = Math.min(1440, Math.max(startMin + 15, (clippedE - dayStartMs) / 60_000));
        return {
          startDateObj: draftSlot.start,
          endDateObj: draftSlot.end,
          topPct: (startMin / 1440) * 100,
          heightPct: ((endMin - startMin) / 1440) * 100,
          summary: draftSlot.summary,
          colorHex: draftSlot.colorHex,
        };
      }
    }
    return null;
  }

  // Discrete drag preview badge state (only updated when snapped 15-min slot changes)
  let activeDragPreview = $state<{ key: string; label: string } | null>(null);

  function startEventPointerInteraction(
    e: PointerEvent,
    ev: EventInstance,
    colIdx: number,
    packedStartMin: number,
  ) {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    const isResize = Boolean(target.closest('[data-resize-handle]'));
    const cardEl = e.currentTarget as HTMLElement;
    const origHeightPx = cardEl.offsetHeight;
    const startX = e.clientX;
    const startY = e.clientY;
    const origStartMs = Date.parse(ev.startAt);
    const origEndMs = Date.parse(ev.endAt);
    const origDurMin = Math.max(15, Math.round((origEndMs - origStartMs) / 60_000));
    const colWidth = gridColumnsEl ? gridColumnsEl.clientWidth / days.length : 120;

    let activated = false;
    let lastSnappedMinDelta = 0;
    let lastDayDelta = 0;

    function updatePreview(dayDelta: number, minDelta: number) {
      const shiftedStart = new Date(
        origStartMs + dayDelta * 86_400_000 + minDelta * 60_000,
      );
      const shiftedEnd = isResize
        ? new Date(origStartMs + Math.max(15, origDurMin + minDelta) * 60_000)
        : new Date(origEndMs + dayDelta * 86_400_000 + minDelta * 60_000);
      const label = `${formatTimeStr(shiftedStart, appStore.settings.timeFormat)} – ${formatTimeStr(
        shiftedEnd,
        appStore.settings.timeFormat,
      )}`;
      activeDragPreview = { key: ev.instanceKey, label };
    }

    function onMove(moveEv: PointerEvent) {
      const dx = moveEv.clientX - startX;
      const dy = moveEv.clientY - startY;

      if (!activated) {
        if (Math.hypot(dx, dy) < 5) return;
        if (!ev.canEditSchedule) return;
        activated = true;
        cardEl.classList.add('event-dragging');
        try {
          cardEl.setPointerCapture(moveEv.pointerId);
        } catch {
          // ignore if capture unavailable
        }
      }

      const rawMinDelta = (dy / hourHeight) * 60;
      const snapStep = moveEv.shiftKey ? 30 : 15;
      let snappedMinDelta = Math.round(rawMinDelta / snapStep) * snapStep;

      if (isResize) {
        const minDeltaAllowed = 15 - origDurMin;
        snappedMinDelta = Math.max(minDeltaAllowed, snappedMinDelta);
        const clampedMaxMin = 1440 - packedStartMin;
        const nextDur = Math.min(clampedMaxMin, Math.max(15, origDurMin + snappedMinDelta));
        const nextHeight = (nextDur / 60) * hourHeight;
        cardEl.style.height = `${nextHeight}px`;

        if (snappedMinDelta !== lastSnappedMinDelta) {
          lastSnappedMinDelta = snappedMinDelta;
          updatePreview(0, snappedMinDelta);
        }
      } else {
        let dayDelta = days.length > 1 ? Math.round(dx / colWidth) : 0;
        dayDelta = Math.max(-colIdx, Math.min(days.length - 1 - colIdx, dayDelta));

        // Clamp within 00:00..23:45 on target day
        const minAllowed = -packedStartMin;
        const maxAllowed = 1425 - packedStartMin;
        snappedMinDelta = Math.max(minAllowed, Math.min(maxAllowed, snappedMinDelta));

        const tx = dayDelta * colWidth;
        const ty = (snappedMinDelta / 60) * hourHeight;
        cardEl.style.transform = `translate3d(${tx}px, ${ty}px, 0)`;

        if (snappedMinDelta !== lastSnappedMinDelta || dayDelta !== lastDayDelta) {
          lastSnappedMinDelta = snappedMinDelta;
          lastDayDelta = dayDelta;
          updatePreview(dayDelta, snappedMinDelta);
        }
      }
    }

    function cleanup() {
      cardEl.classList.remove('event-dragging');
      cardEl.style.transform = '';
      if (isResize) {
        cardEl.style.height = `${origHeightPx}px`;
        requestAnimationFrame(() => {
          cardEl.style.height = '';
        });
      }
      activeDragPreview = null;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onCancel);
      activeEventDragCleanup = null;
    }

    function onUp() {
      const wasActivated = activated;
      const finalDayDelta = lastDayDelta;
      const finalMinDelta = lastSnappedMinDelta;
      cleanup();

      if (!wasActivated) {
        onSelectEvent(ev, cardEl.getBoundingClientRect());
        return;
      }

      if (isResize) {
        if (finalMinDelta === 0) return;
        const newEndMs = origStartMs + Math.max(15, origDurMin + finalMinDelta) * 60_000;
        onRescheduleEvent(
          ev,
          toUtcRfc3339(new Date(origStartMs)),
          toUtcRfc3339(new Date(newEndMs)),
          'resize',
        );
      } else {
        if (finalDayDelta === 0 && finalMinDelta === 0) return;
        const shiftMs = finalDayDelta * 86_400_000 + finalMinDelta * 60_000;
        onRescheduleEvent(
          ev,
          toUtcRfc3339(new Date(origStartMs + shiftMs)),
          toUtcRfc3339(new Date(origEndMs + shiftMs)),
          'move',
        );
      }
    }

    function onCancel() {
      cleanup();
    }

    activeEventDragCleanup?.();
    activeEventDragCleanup = cleanup;
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onCancel);
  }
</script>

<div class="flex h-full flex-col overflow-hidden select-none">
  <!-- Sticky Day Headers + All-Day Strip -->
  <div
    class="shrink-0 border-b"
    style="border-color: var(--border-subtle); background-color: var(--bg-canvas);"
  >
    <!-- Weekday + Date Row -->
    <div class="flex" style="padding-right: {scrollbarWidth}px;">
      <div
        class="w-14 shrink-0 border-r py-2.5 sm:py-3 text-right pr-2 text-[11px]"
        style="border-color: var(--border-grid); color: var(--text-muted);"
      >
        {appStore.localTimeZone.split('/').pop()?.replace('_', ' ') ?? ''}
      </div>
      <div
        class="grid flex-1"
        style="grid-template-columns: repeat({days.length}, minmax(0, 1fr));"
      >
        {#each days as day (day.getTime())}
          {@const isTodayDay = toLocalYmd(day) === todayYmd}
          <div
            class="flex flex-col items-center justify-center border-r py-2.5 sm:py-3 last:border-r-0"
            style="border-color: var(--border-grid);"
          >
            <span
              class="text-[11px] font-semibold uppercase tracking-wider"
              style="color: {isTodayDay ? 'var(--accent)' : 'var(--text-muted)'};"
            >
              {d.weekdays.short[day.getDay()]}
            </span>
            <span
              class="tabular-nums mt-0.5 flex h-11 w-11 items-center justify-center rounded-full text-[22px] {isTodayDay
                ? 'font-medium'
                : 'font-normal'}"
              style={isTodayDay
                ? 'background-color: var(--accent); color: var(--on-accent);'
                : 'color: var(--text-primary);'}
            >
              {day.getDate()}
            </span>
          </div>
        {/each}
      </div>
    </div>

    <!-- All-Day & Multi-Day Strip + Dated Tasks -->
    {#if allDaySpans.length > 0 || hasAllDayTasks}
      <div
        class="flex border-t"
        style="border-color: var(--border-grid); padding-right: {scrollbarWidth}px;"
      >
        <div
          class="flex w-14 shrink-0 items-center justify-end border-r pr-2 text-[10px] font-medium"
          style="border-color: var(--border-grid); color: var(--text-muted);"
        >
          {d.common.allDay}
        </div>
        <div class="relative flex-1 py-1">
          {#if allDaySpans.length > 0}
            <div
              class="relative w-full"
              style="height: {allDayMaxRows * 24}px;"
            >
              {#each allDaySpans as span (span.event.instanceKey)}
                {@const pal = resolveEventPalette(
                  span.event.colorId,
                  span.event.effectiveColorHex,
                  appStore.isDark,
                )}
                {@const leftPct = (span.startCol / days.length) * 100}
                {@const widthPct = (span.spanCols / days.length) * 100}
                {@const isActive = selectedEventKey === span.event.instanceKey}
                <button
                  type="button"
                  data-event-card
                  data-event-key={span.event.instanceKey}
                  onclick={(e) =>
                    onSelectEvent(
                      span.event,
                      (e.currentTarget as HTMLElement).getBoundingClientRect(),
                    )}
                  oncontextmenu={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    onContextEvent(span.event, e.clientX, e.clientY);
                  }}
                  class="gm3-pressable absolute flex h-[21px] items-center gap-1.5 overflow-hidden rounded-md px-2 text-left text-[11px] font-medium {isActive
                    ? 'gm3-event-active'
                    : ''}"
                  style="top: {span.row * 24}px; left: calc({leftPct}% + 2px); width: calc({widthPct}% - 4px); background-color: {pal.solidBg}; color: {pal.solidText};"
                >
                  <span
                    class="truncate {span.event.selfRsvp === 'declined' ? 'line-through opacity-75' : ''}"
                  >
                    {span.event.summary || d.common.untitledEvent}
                  </span>
                </button>
              {/each}
            </div>
          {/if}

          {#if hasAllDayTasks}
            <div
              class="grid gap-1 px-0.5 pt-0.5"
              style="grid-template-columns: repeat({days.length}, minmax(0, 1fr));"
            >
              {#each days as day (day.getTime())}
                {@const dayTasks = tasksByDay.get(toLocalYmd(day)) ?? []}
                <div class="flex flex-col gap-0.5">
                  {#each dayTasks as task (task.id)}
                    {@const done = task.status === 'completed'}
                    <button
                      type="button"
                      onclick={() => appStore.toggleTask(task.id, !done)}
                      class="gm3-pressable flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-left text-[11px]"
                      style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                    >
                      <span
                        class="flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded-sm border"
                        style={done
                          ? 'background-color: var(--accent); border-color: var(--accent); color: var(--on-accent);'
                          : 'border-color: var(--text-muted);'}
                      >
                        {#if done}
                          <Check size={10} strokeWidth={3} />
                        {/if}
                      </span>
                      <span class="truncate {done ? 'line-through opacity-60' : ''}">
                        {task.title}
                      </span>
                    </button>
                  {/each}
                </div>
              {/each}
            </div>
          {/if}
        </div>
      </div>
    {/if}
  </div>

  <!-- Scrollable 24h Time Grid -->
  <div
    bind:this={scrollEl}
    onscroll={() => {
      if (scrollEl) appStore.gridScrollTop = scrollEl.scrollTop;
    }}
    class="flex-1 overflow-y-auto overflow-x-hidden"
  >
    <div class="relative flex" style="height: {totalGridHeight}px;">
      <!-- Hour Gutter -->
      <div
        class="relative w-14 shrink-0 border-r"
        style="border-color: var(--border-grid);"
      >
        {#each hours as hr (hr)}
          <div
            class="tabular-nums absolute right-2 -translate-y-1/2 text-[11px]"
            style="top: {hr * hourHeight}px; color: var(--text-muted);"
          >
            {formatHourLabel(hr)}
          </div>
        {/each}
      </div>

      <!-- Day Columns -->
      <div
        bind:this={gridColumnsEl}
        class="relative grid flex-1"
        style="grid-template-columns: repeat({days.length}, minmax(0, 1fr));"
      >
        <!-- Horizontal Hour & Half-Hour Lines -->
        <div class="pointer-events-none absolute inset-0">
          {#each hours as hr (hr)}
            <div
              class="absolute inset-x-0 border-t"
              style="top: {hr * hourHeight}px; border-color: var(--border-grid);"
            ></div>
            <div
              class="absolute inset-x-0 border-t border-dashed opacity-50"
              style="top: {hr * hourHeight + hourHeight / 2}px; border-color: var(--border-grid);"
            ></div>
          {/each}
        </div>

        {#each days as day, colIdx (day.getTime())}
          {@const isTodayDay = toLocalYmd(day) === todayYmd}
          {@const packed = packedByDay[colIdx] ?? []}
          {@const colDraft = getColumnDraft(day, colIdx)}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div
            onpointerdown={(e) => startSlotCreatePointer(day, colIdx, e)}
            class="relative h-full border-r last:border-r-0"
            style="border-color: var(--border-grid); touch-action: pan-y;"
          >
            <!-- Real-time Now Indicator -->
            {#if isTodayDay}
              <div
                class="pointer-events-none absolute inset-x-0 z-30 flex items-center"
                style="top: {nowTopPx}px;"
              >
                <span
                  class="-ml-1.5 h-3 w-3 shrink-0 rounded-full"
                  style="background-color: var(--now-line);"
                ></span>
                <div
                  class="h-[2px] flex-1"
                  style="background-color: var(--now-line);"
                ></div>
              </div>
            {/if}

            <!-- Live Draft Slot Preview (#2) -->
            {#if colDraft}
              {@const draftPal = resolveEventPalette(null, colDraft.colorHex, appStore.isDark)}
              <div
                data-draft-slot
                class="gm3-draft-slot pointer-events-none absolute z-[35] flex flex-col justify-start overflow-hidden rounded-[8px] px-2 py-1 text-left"
                style="
                  top: {colDraft.topPct}%;
                  height: calc({Math.max((15 / 1440) * 100, colDraft.heightPct)}% - 2px);
                  left: 2px;
                  width: calc(100% - 5px);
                  background-color: {draftPal.bg};
                  color: {draftPal.text};
                  border-color: {draftPal.solidBg};
                "
              >
                <div class="truncate text-[12px] font-semibold leading-tight">
                  {colDraft.summary || d.common.untitledEvent}
                </div>
                <div class="tabular-nums mt-0.5 truncate text-[11px] opacity-90">
                  {formatTimeStr(colDraft.startDateObj, appStore.settings.timeFormat)} – {formatTimeStr(
                    colDraft.endDateObj,
                    appStore.settings.timeFormat,
                  )}
                </div>
              </div>
            {/if}

            <!-- Free/busy blocks (freeBusyReader calendars, selected only) -->
            {#each busyByDay[colIdx] ?? [] as block}
              <div
                aria-hidden="true"
                class="pointer-events-none absolute"
                style="
                  z-index: 1;
                  top: {block.topPx}px;
                  height: {block.heightPx}px;
                  left: 2px;
                  width: calc(100% - 4px);
                  background-color: var(--text-muted);
                  opacity: 0.3;
                "
              ></div>
            {/each}

            <!-- Packed Timed Event Cards -->
            {#each packed as item (item.event.instanceKey)}
              {@const ev = item.event}
              {@const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark)}
              {@const sMs = Date.parse(ev.startAt)}
              {@const eMs = Date.parse(ev.endAt)}
              {@const isLive = sMs <= appStore.nowMs && appStore.nowMs < eMs}
              {@const isSoon = sMs > appStore.nowMs && sMs - appStore.nowMs < 15 * 60_000}
              {@const isDeclined = ev.selfRsvp === 'declined'}
              {@const isTentative = ev.selfRsvp === 'tentative' || ev.selfRsvp === 'needsAction'}
              {@const preview =
                activeDragPreview?.key === ev.instanceKey ? activeDragPreview.label : null}

              {@const isActive = selectedEventKey === ev.instanceKey}
              {@const durMinutes = item.endMinutes - item.startMinutes}
              {@const isTall = durMinutes >= 75}

              <div
                data-event-card
                data-event-key={ev.instanceKey}
                role="button"
                tabindex="0"
                onpointerdown={(e) =>
                  startEventPointerInteraction(e, ev, colIdx, item.startMinutes)}
                oncontextmenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  onContextEvent(ev, e.clientX, e.clientY);
                }}
                onkeydown={(e) => {
                  if (e.key === 'Enter' || e.key === ' ') {
                    e.preventDefault();
                    onSelectEvent(ev, (e.currentTarget as HTMLElement).getBoundingClientRect());
                  }
                }}
                class="gm3-event-interactive group absolute flex flex-col justify-between overflow-hidden rounded-[8px] border px-2 py-1 text-left cursor-pointer {item.isStacked
                  ? 'gm3-stacked-card'
                  : ''} {isActive ? 'gm3-event-active' : ''}"
                style="
                  z-index: {isActive ? 45 : item.zIndex};
                  top: {item.topPct}%;
                  height: calc({item.heightPct}% - 2px);
                  left: calc({item.leftPct}% + 2px);
                  width: calc({item.widthPct}% - 5px);
                  background-color: {isLive ? pal.solidBg : pal.bg};
                  color: {isLive ? pal.solidText : pal.text};
                  border-color: {isTentative ? pal.solidBg : pal.border};
                  border-style: {isTentative ? 'dashed' : 'solid'};
                  opacity: {isDeclined ? 0.56 : 1};
                  touch-action: none;
                "
              >
                <div class="min-w-0">
                  <div class="flex items-start gap-1">
                    <span
                      class="mt-1 h-2 w-2 shrink-0 rounded-full"
                      style="background-color: {isLive ? pal.solidText : pal.solidBg};"
                    ></span>
                    <span
                      class="{isTall ? 'line-clamp-2 break-words' : 'truncate'} text-[12px] font-semibold leading-tight {isDeclined ? 'line-through' : ''}"
                    >
                      {ev.summary || d.common.untitledEvent}
                    </span>
                    {#if isLive}
                      <span
                        class="ml-auto shrink-0 rounded px-1 py-0 text-[9px] font-bold uppercase"
                        style="background-color: rgba(0,0,0,0.22); color: inherit;"
                      >
                        {d.common.live}
                      </span>
                    {:else if isSoon}
                      <span
                        class="ml-auto shrink-0 rounded px-1 py-0 text-[9px] font-semibold"
                        style="background-color: {pal.solidBg}; color: {pal.solidText};"
                      >
                        {d.common.soon}
                      </span>
                    {:else if item.hasConflict}
                      <AlertTriangle size={11} class="ml-auto shrink-0 opacity-80" />
                    {/if}
                  </div>

                  {#if durMinutes >= 35 || preview}
                    <div
                      class="tabular-nums mt-0.5 flex items-center gap-1 {isTall
                        ? 'flex-wrap'
                        : 'truncate'} text-[11px] opacity-90"
                    >
                      <span>
                        {preview ??
                          `${formatTimeStr(new Date(sMs), appStore.settings.timeFormat)} – ${formatTimeStr(
                            new Date(eMs),
                            appStore.settings.timeFormat,
                          )}`}
                      </span>
                      {#if ev.meetingUrl}
                        <Video size={11} class="shrink-0" />
                      {/if}
                      {#if ev.isRecurring}
                        <Repeat size={10} class="shrink-0" />
                      {/if}
                    </div>
                  {/if}

                  {#if isTall && ev.location}
                    <div class="mt-0.5 truncate text-[11px] opacity-85">
                      {ev.location}
                    </div>
                  {/if}
                </div>

                {#if ev.canEditSchedule}
                  <div
                    data-resize-handle
                    class="absolute inset-x-0 bottom-0 h-2 cursor-ns-resize opacity-0 transition-opacity group-hover:opacity-100"
                    style="background: linear-gradient(transparent, rgba(0,0,0,0.14));"
                  ></div>
                {/if}
              </div>
            {/each}
          </div>
        {/each}
      </div>
    </div>
  </div>
</div>
