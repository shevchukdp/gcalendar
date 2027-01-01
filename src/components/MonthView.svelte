<script lang="ts">
  import { Check, Repeat, Video } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import {
    agendaBadgeText,
    fmt,
    formatTimeStr,
    getMonthGridDates,
    i18n,
    toLocalYmd,
  } from '../lib/i18n.svelte';
  import type { EventInstance, TaskRecord } from '../lib/types';

  interface Props {
    selectedEventKey?: string | null;
    onSelectEvent: (ev: EventInstance, anchorRect?: DOMRect) => void;
    onContextEvent: (ev: EventInstance, x: number, y: number) => void;
    onDayCreate: (day: Date, anchorRect: DOMRect) => void;
    onJumpToDay: (day: Date) => void;
  }

  let {
    selectedEventKey = null,
    onSelectEvent,
    onContextEvent,
    onDayCreate,
    onJumpToDay,
  }: Props = $props();

  const d = $derived(i18n.dict);
  // Stable string, changes only when the local day changes — safe for day highlighting
  const todayYmd = $derived(toLocalYmd(new Date(appStore.nowMs)));

  const gridDays = $derived(
    getMonthGridDates(appStore.selectedDate, appStore.settings.weekStartsOn),
  );

  const eventsByYmd = $derived.by(() => {
    const map = new Map<string, EventInstance[]>();
    for (const day of gridDays) {
      const dayYmd = toLocalYmd(day);
      const dayStartMs = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 0, 0, 0, 0).getTime();
      const dayEndMs = dayStartMs + 86_400_000;

      const dayEvents = appStore.events.filter((ev) => {
        if (ev.isAllDay) {
          const s = ev.startAt.slice(0, 10);
          const e = ev.endAt.slice(0, 10);
          return s <= dayYmd && dayYmd < e;
        }
        const sMs = Date.parse(ev.startAt);
        const eMs = Date.parse(ev.endAt);
        return eMs > dayStartMs && sMs < dayEndMs;
      });
      map.set(dayYmd, dayEvents);
    }
    return map;
  });

  const tasksByYmd = $derived.by(() => {
    const map = new Map<string, TaskRecord[]>();
    if (!appStore.settings.showTasksInAllDay) return map;
    const gridYmds = new Set(gridDays.map((day) => toLocalYmd(day)));
    for (const t of appStore.tasks) {
      const ymd = t.dueDate?.slice(0, 10);
      if (!ymd || !gridYmds.has(ymd)) continue;
      const list = map.get(ymd) ?? [];
      list.push(t);
      map.set(ymd, list);
    }
    return map;
  });

  const weekdayHeaders = $derived.by(() => {
    const start = appStore.settings.weekStartsOn;
    return Array.from({ length: 7 }, (_, i) => d.weekdays.short[(start + i) % 7]);
  });

  const maxChipsPerCell = $derived(appStore.settings.density === 'compact' ? 3 : 4);

  let overflowDayYmd = $state<string | null>(null);
</script>

<div class="flex h-full flex-col overflow-hidden select-none">
  <!-- Weekday Header Row -->
  <div
    class="grid shrink-0 grid-cols-7 border-b"
    style="border-color: var(--border-subtle); background-color: var(--bg-canvas);"
  >
    {#each weekdayHeaders as h, idx (idx)}
      <div
        class="border-r py-2.5 text-center text-[11px] font-semibold uppercase tracking-wide last:border-r-0"
        style="border-color: var(--border-grid); color: var(--text-muted);"
      >
        {h}
      </div>
    {/each}
  </div>

  <!-- 6x7 Month Cells -->
  <div class="grid flex-1 grid-cols-7 grid-rows-6 overflow-hidden">
    {#each gridDays as day (day.getTime())}
      {@const ymd = toLocalYmd(day)}
      {@const inMonth = day.getMonth() === appStore.selectedDate.getMonth()}
      {@const isTodayDay = ymd === todayYmd}
      {@const dayEvents = eventsByYmd.get(ymd) ?? []}
      {@const dayTasks = tasksByYmd.get(ymd) ?? []}
      {@const combinedCount = dayEvents.length + dayTasks.length}
      {@const visibleEvents = dayEvents.slice(0, maxChipsPerCell)}
      {@const remainingSlots = Math.max(0, maxChipsPerCell - visibleEvents.length)}
      {@const visibleTasks = dayTasks.slice(0, remainingSlots)}
      {@const hiddenCount = Math.max(0, combinedCount - visibleEvents.length - visibleTasks.length)}

      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div
        onclick={(e) => {
          if ((e.target as HTMLElement).closest('button')) return;
          onDayCreate(day, (e.currentTarget as HTMLElement).getBoundingClientRect());
        }}
        class="relative flex min-h-0 flex-col border-r border-b p-1.5 transition-colors"
        style="border-color: var(--border-grid); background-color: {inMonth ? 'var(--bg-canvas)' : 'var(--bg-surface)'};"
      >
        <div class="mb-1 flex items-center justify-between">
          <button
            type="button"
            onclick={() => onJumpToDay(day)}
            class="gm3-pressable tabular-nums flex h-6 min-w-6 items-center justify-center rounded-full px-1 text-[12px] font-medium"
            style={isTodayDay
              ? 'background-color: var(--accent); color: var(--on-accent); font-weight: 600;'
              : `color: ${inMonth ? 'var(--text-primary)' : 'var(--text-muted)'};`}
          >
            {agendaBadgeText(i18n.lang, day)}
          </button>
        </div>

        <div class="flex min-h-0 flex-1 flex-col gap-0.5 overflow-hidden">
          {#each visibleEvents as ev (ev.instanceKey)}
            {@const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark)}
            {@const isDeclined = ev.selfRsvp === 'declined'}
            {@const isActive = selectedEventKey === ev.instanceKey}
            <button
              type="button"
              data-event-card
              data-event-key={ev.instanceKey}
              onclick={(e) =>
                onSelectEvent(ev, (e.currentTarget as HTMLElement).getBoundingClientRect())}
              oncontextmenu={(e) => {
                e.preventDefault();
                e.stopPropagation();
                onContextEvent(ev, e.clientX, e.clientY);
              }}
              class="gm3-pressable flex h-[20px] w-full shrink-0 items-center gap-1 rounded px-1.5 text-left text-[11px] {isActive
                ? 'gm3-event-active'
                : ''}"
              style={ev.isAllDay
                ? `background-color: ${pal.solidBg}; color: ${pal.solidText}; opacity: ${isDeclined ? 0.55 : 1};`
                : `background-color: ${pal.bg}; color: ${pal.text}; opacity: ${isDeclined ? 0.55 : 1};`}
            >
              {#if !ev.isAllDay}
                <span
                  class="h-2 w-2 shrink-0 rounded-full"
                  style="background-color: {pal.solidBg};"
                ></span>
                <span class="tabular-nums shrink-0 opacity-85">
                  {formatTimeStr(new Date(ev.startAt), appStore.settings.timeFormat)}
                </span>
              {/if}
              <span class="truncate font-medium {isDeclined ? 'line-through' : ''}">
                {ev.summary || d.common.untitledEvent}
              </span>
              {#if ev.meetingUrl}
                <Video size={10} class="ml-auto shrink-0 opacity-80" />
              {:else if ev.isRecurring}
                <Repeat size={10} class="ml-auto shrink-0 opacity-75" />
              {/if}
            </button>
          {/each}

          {#each visibleTasks as task (task.id)}
            {@const done = task.status === 'completed'}
            <button
              type="button"
              onclick={() => appStore.toggleTask(task.id, !done)}
              class="gm3-pressable flex h-[20px] w-full shrink-0 items-center gap-1 rounded border px-1.5 text-left text-[11px]"
              style="background-color: var(--bg-surface); border-color: var(--border-grid); color: var(--text-primary);"
            >
              <Check size={10} style="color: {done ? 'var(--accent)' : 'var(--text-muted)'};" />
              <span class="truncate {done ? 'line-through opacity-60' : ''}">
                {task.title}
              </span>
            </button>
          {/each}

          {#if hiddenCount > 0}
            <button
              type="button"
              onclick={() => (overflowDayYmd = overflowDayYmd === ymd ? null : ymd)}
              class="gm3-hover-surface rounded px-1.5 py-0.5 text-left text-[11px] font-medium"
              style="color: var(--text-secondary);"
            >
              {fmt(d.common.moreCount, { n: hiddenCount })}
            </button>
          {/if}
        </div>

        <!-- Day Overflow Popover -->
        {#if overflowDayYmd === ymd}
          <div
            class="gm3-popover-surface absolute inset-x-1 top-8 z-30 max-h-56 space-y-1 overflow-y-auto rounded-xl border p-2"
            style="--transform-origin: top center; background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
          >
            <div class="mb-1 flex items-center justify-between text-[11px] font-semibold">
              <span>{day.getDate()} {d.months.short[day.getMonth()]}</span>
              <button
                type="button"
                onclick={() => (overflowDayYmd = null)}
                class="rounded px-1 text-[11px]"
                style="color: var(--text-muted);"
              >
                ×
              </button>
            </div>
            {#each dayEvents as ev (ev.instanceKey)}
              {@const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark)}
              {@const isActive = selectedEventKey === ev.instanceKey}
              <button
                type="button"
                data-event-card
                data-event-key={ev.instanceKey}
                onclick={(e) => {
                  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
                  overflowDayYmd = null;
                  onSelectEvent(ev, rect);
                }}
                oncontextmenu={(e) => {
                  e.preventDefault();
                  e.stopPropagation();
                  onContextEvent(ev, e.clientX, e.clientY);
                }}
                class="flex w-full items-center gap-1.5 rounded px-1.5 py-1 text-left text-[11px] {isActive
                  ? 'gm3-event-active'
                  : ''}"
                style="background-color: {pal.bg}; color: {pal.text};"
              >
                <span class="h-2 w-2 shrink-0 rounded-full" style="background-color: {pal.solidBg};"></span>
                <span class="truncate font-medium">{ev.summary || d.common.untitledEvent}</span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/each}
  </div>
</div>
