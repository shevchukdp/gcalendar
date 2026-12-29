<script lang="ts">
  import { Check, ChevronLeft, ChevronRight, Clock, MoreVertical, Plus, Video } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import {
    fmt,
    formatCountdown,
    formatMonthTitle,
    formatTimeStr,
    getMonthGridDates,
    i18n,
    inferPlatformLabel,
    isSameLocalDay,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { resolveCalendarPalette, resolveEventPalette } from '../lib/colors';
  import type { CalendarRecord, EventInstance } from '../lib/types';

  interface Props {
    selectedEventKey?: string | null;
    onCreateEvent: () => void;
    onSelectEvent: (ev: EventInstance, anchorRect?: DOMRect) => void;
    onContextEvent?: (ev: EventInstance, x: number, y: number) => void;
    onCreateCalendar: () => void;
    onOpenCalendarMenu: (cal: CalendarRecord, x: number, y: number) => void;
  }

  let {
    selectedEventKey = null,
    onCreateEvent,
    onSelectEvent,
    onContextEvent,
    onCreateCalendar,
    onOpenCalendarMenu,
  }: Props = $props();

  const d = $derived(i18n.dict);

  let miniMonthAnchor = $state(
    new Date(appStore.selectedDate.getFullYear(), appStore.selectedDate.getMonth(), 1),
  );

  $effect(() => {
    const sel = appStore.selectedDate;
    miniMonthAnchor = new Date(sel.getFullYear(), sel.getMonth(), 1);
  });

  const miniDays = $derived(
    getMonthGridDates(miniMonthAnchor, appStore.settings.weekStartsOn),
  );

  const weekdayHeaders = $derived.by(() => {
    const start = appStore.settings.weekStartsOn;
    return Array.from({ length: 7 }, (_, i) => d.weekdays.narrow[(start + i) % 7]);
  });

  const today = $derived(new Date(appStore.nowMs));

  const upNextInfo = $derived.by(() => {
    const now = appStore.nowMs;
    const timed = appStore.upNextEvents
      .filter(
        (ev) =>
          !ev.isAllDay &&
          ev.status !== 'cancelled' &&
          ev.selfRsvp !== 'declined' &&
          Date.parse(ev.endAt) > now,
      )
      .sort((a, b) => Date.parse(a.startAt) - Date.parse(b.startAt));

    if (timed.length === 0) return null;

    const soonPreempt = timed.find((ev) => {
      const s = Date.parse(ev.startAt);
      return s > now && s - now < 15 * 60_000;
    });
    if (soonPreempt) {
      return { event: soonPreempt, isLive: false };
    }

    const live = timed.find((ev) => {
      const s = Date.parse(ev.startAt);
      const e = Date.parse(ev.endAt);
      return s <= now && now < e;
    });
    if (live) {
      return { event: live, isLive: true };
    }

    return { event: timed[0], isLive: false };
  });

  function stepMiniMonth(delta: number) {
    miniMonthAnchor = new Date(
      miniMonthAnchor.getFullYear(),
      miniMonthAnchor.getMonth() + delta,
      1,
    );
  }

  function toggleCalendar(cal: CalendarRecord) {
    void appStore.updateCalendar({
      calendarId: cal.id,
      isSelected: !cal.isSelected,
    });
  }

  function joinUpNext(ev: EventInstance, e: MouseEvent) {
    e.stopPropagation();
    if (ev.meetingUrl) {
      void ipc.openExternalUrl(ev.meetingUrl);
    }
  }
</script>

<aside
  class="flex h-full w-full flex-col gap-3 overflow-y-auto border-r px-3 py-3 select-none"
  style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
>
  <!-- Primary Create FAB Pill -->
  <div>
    <button
      type="button"
      onclick={onCreateEvent}
      title="C"
      class="gm3-pressable inline-flex h-11 items-center gap-3 rounded-2xl border px-5 text-[14px] font-medium"
      style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary); box-shadow: var(--shadow-sm);"
    >
      <Plus size={20} style="color: var(--accent);" />
      <span>{d.sidebar.createButton}</span>
    </button>
  </div>

  <!-- Mini-Calendar Month Picker -->
  <section aria-label="Mini calendar">
    <div class="mb-1.5 flex items-center justify-between px-1">
      <span class="text-[13px] font-semibold" style="color: var(--text-primary);">
        {formatMonthTitle(i18n.lang, miniMonthAnchor)}
      </span>
      <div class="flex items-center gap-0.5">
        <button
          type="button"
          onclick={() => stepMiniMonth(-1)}
          aria-label={d.topbar.prevPeriod}
          class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
          style="color: var(--text-secondary);"
        >
          <ChevronLeft size={15} />
        </button>
        <button
          type="button"
          onclick={() => stepMiniMonth(1)}
          aria-label={d.topbar.nextPeriod}
          class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
          style="color: var(--text-secondary);"
        >
          <ChevronRight size={15} />
        </button>
      </div>
    </div>

    <div class="grid grid-cols-7 gap-y-0.5 text-center">
      {#each weekdayHeaders as h, idx (idx)}
        <div
          class="py-1 text-[11px] font-medium"
          style="color: var(--text-muted);"
        >
          {h}
        </div>
      {/each}

      {#each miniDays as day (day.getTime())}
        {@const inMonth = day.getMonth() === miniMonthAnchor.getMonth()}
        {@const isTodayDay = isSameLocalDay(day, today)}
        {@const isSelectedDay = isSameLocalDay(day, appStore.selectedDate)}
        <button
          type="button"
          onclick={() => appStore.setDate(day)}
          class="gm3-pressable instant-surface tabular-nums mx-auto flex h-7 w-7 items-center justify-center rounded-full text-[12px]"
          style={isTodayDay
            ? 'background-color: var(--accent); color: var(--on-accent); font-weight: 600;'
            : isSelectedDay
              ? 'background-color: var(--accent-container); color: var(--on-accent-container); font-weight: 600;'
              : `color: ${inMonth ? 'var(--text-primary)' : 'var(--text-muted)'}; opacity: ${inMonth ? 1 : 0.5};`}
        >
          {day.getDate()}
        </button>
      {/each}
    </div>
  </section>

  <!-- Up Next Countdown Card -->
  <section class="border-t pt-3" style="border-color: var(--border-grid);">
    <h2 class="mb-1.5 px-1 text-[12px] font-semibold" style="color: var(--text-secondary);">
      {d.sidebar.upNext}
    </h2>
    {#if upNextInfo}
      {@const ev = upNextInfo.event}
      {@const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark)}
      {@const startMs = Date.parse(ev.startAt)}
      {@const endMs = Date.parse(ev.endAt)}
      {@const isActive = selectedEventKey === ev.instanceKey}
      <div
        data-event-card
        data-event-key={ev.instanceKey}
        role="button"
        tabindex="0"
        onclick={(e) =>
          onSelectEvent(ev, (e.currentTarget as HTMLElement).getBoundingClientRect())}
        oncontextmenu={(e) => {
          if (!onContextEvent) return;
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
        class="gm3-pressable cursor-pointer rounded-xl border p-3 text-left {isActive
          ? 'gm3-event-active'
          : ''}"
        style="background-color: var(--bg-elevated); border-color: var(--border-subtle);"
      >
        <div class="mb-1.5 flex items-center justify-between gap-2">
          <span
            class="inline-flex items-center gap-1.5 rounded-full px-2 py-0.5 text-[11px] font-semibold tabular-nums"
            style={upNextInfo.isLive
              ? `background-color: var(--danger-bg); color: var(--danger);`
              : `background-color: ${pal.bg}; color: ${pal.text};`}
          >
            <Clock size={11} />
            {upNextInfo.isLive
              ? fmt(d.sidebar.endsIn, { t: formatCountdown(endMs, appStore.nowMs, i18n.lang) })
              : fmt(d.sidebar.startsIn, { t: formatCountdown(startMs, appStore.nowMs, i18n.lang) })}
          </span>
        </div>
        <div class="truncate text-[13px] font-semibold" style="color: var(--text-primary);">
          {ev.summary || d.common.untitledEvent}
        </div>
        <div class="tabular-nums mt-0.5 text-[12px]" style="color: var(--text-muted);">
          {formatTimeStr(new Date(startMs), appStore.settings.timeFormat)} – {formatTimeStr(
            new Date(endMs),
            appStore.settings.timeFormat,
          )}
        </div>
        {#if ev.meetingUrl}
          <button
            type="button"
            onclick={(e) => joinUpNext(ev, e)}
            class="gm3-pressable mt-2.5 flex w-full items-center justify-center gap-1.5 rounded-full py-1.5 text-[12px] font-medium"
            style="background-color: var(--accent); color: var(--on-accent);"
          >
            <Video size={13} />
            <span>{inferPlatformLabel(ev.meetingUrl, ev.meetingProvider, i18n.lang)}</span>
          </button>
        {/if}
      </div>
    {:else}
      <p class="px-1 text-[12px]" style="color: var(--text-muted);">
        {d.sidebar.noUpcoming}
      </p>
    {/if}
  </section>

  <!-- Sub-Calendars List -->
  <section class="border-t pt-3" style="border-color: var(--border-grid);">
    <div class="mb-1.5 flex items-center justify-between px-1">
      <h2 class="text-[12px] font-semibold" style="color: var(--text-secondary);">
        {d.sidebar.myCalendars}
      </h2>
      <button
        type="button"
        onclick={onCreateCalendar}
        title={d.sidebar.addCalendar}
        aria-label={d.sidebar.addCalendar}
        class="gm3-pressable gm3-hover-surface flex h-6 w-6 items-center justify-center rounded-full"
        style="color: var(--text-secondary);"
      >
        <Plus size={14} />
      </button>
    </div>
    <div class="flex flex-col gap-0.5">
      {#each appStore.calendars as cal (cal.id)}
        {@const pal = resolveCalendarPalette(cal.colorId, cal.backgroundColor, appStore.isDark)}
        <div
          class="gm3-hover-surface group flex items-center justify-between gap-1 rounded-lg px-1.5"
        >
          <button
            type="button"
            onclick={() => toggleCalendar(cal)}
            oncontextmenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpenCalendarMenu(cal, e.clientX, e.clientY);
            }}
            class="flex min-w-0 flex-1 items-center gap-2.5 py-1.5 text-left"
          >
            <span
              class="flex h-4 w-4 shrink-0 items-center justify-center rounded border"
              style={cal.isSelected
                ? `background-color: ${pal.solidBg}; border-color: ${pal.solidBg}; color: ${pal.solidText};`
                : `border-color: ${pal.solidBg}; background-color: transparent;`}
            >
              {#if cal.isSelected}
                <Check size={12} strokeWidth={3} />
              {/if}
            </span>
            <span
              class="truncate text-[13px]"
              style="color: var(--text-primary);"
            >
              {cal.summary}
            </span>
            {#if cal.isPrimary}
              <span
                class="shrink-0 rounded px-1.5 py-0.2 text-[10px] font-medium"
                style="background-color: var(--bg-surface-hover); color: var(--text-muted);"
              >
                {d.sidebar.primaryBadge}
              </span>
            {/if}
          </button>

          <button
            type="button"
            onclick={(e) => {
              e.stopPropagation();
              const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
              onOpenCalendarMenu(cal, rect.left, rect.bottom + 4);
            }}
            oncontextmenu={(e) => {
              e.preventDefault();
              e.stopPropagation();
              onOpenCalendarMenu(cal, e.clientX, e.clientY);
            }}
            title={d.sidebar.calendarMenuTooltip}
            aria-label={`${d.sidebar.calendarMenuTooltip}: ${cal.summary}`}
            class="gm3-pressable gm3-hover-surface flex h-6 w-6 shrink-0 items-center justify-center rounded-full opacity-0 transition-opacity group-hover:opacity-100 group-focus-within:opacity-100 focus-visible:opacity-100"
            style="color: var(--text-secondary);"
          >
            <MoreVertical size={13} />
          </button>
        </div>
      {/each}
    </div>
  </section>
</aside>
