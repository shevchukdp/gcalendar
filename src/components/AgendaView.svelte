<script lang="ts">
  import { tick } from 'svelte';
  import { Calendar, MapPin, Repeat, Video } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import {
    addDaysLocal,
    addDaysYmd,
    fmt,
    formatMonthTitle,
    formatTimeStr,
    i18n,
    inferPlatformLabel,
    isSameLocalDay,
    parseYmd,
    toLocalYmd,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import type { EventInstance } from '../lib/types';

  interface Props {
    selectedEventKey?: string | null;
    onSelectEvent: (ev: EventInstance, anchorRect?: DOMRect) => void;
    onContextEvent: (ev: EventInstance, x: number, y: number) => void;
    onCreateEvent: () => void;
  }

  let {
    selectedEventKey = null,
    onSelectEvent,
    onContextEvent,
    onCreateEvent,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const today = $derived(new Date(appStore.nowMs));

  let scrollEl: HTMLDivElement | undefined = $state();
  let didAutoScrollAll = false;

  function sortDayEvents(list: EventInstance[]): EventInstance[] {
    return list.sort((a, b) => {
      if (a.isAllDay !== b.isAllDay) return a.isAllDay ? -1 : 1;
      const diff = Date.parse(a.startAt) - Date.parse(b.startAt);
      if (diff !== 0) return diff;
      return a.summary.localeCompare(b.summary);
    });
  }

  const groupedDays = $derived.by(() => {
    if (appStore.agendaScope === 'all') {
      const map = new Map<string, EventInstance[]>();
      const pushDay = (ymd: string, ev: EventInstance) => {
        const list = map.get(ymd);
        if (list) list.push(ev);
        else map.set(ymd, [ev]);
      };

      for (const ev of appStore.events) {
        if (ev.isAllDay) {
          const startYmd = ev.startAt.slice(0, 10);
          const endYmd = ev.endAt.slice(0, 10);
          if (!startYmd) continue;
          if (endYmd <= startYmd) {
            pushDay(startYmd, ev);
          } else {
            let cur = startYmd;
            for (let step = 0; step < 60 && cur < endYmd; step++) {
              pushDay(cur, ev);
              cur = addDaysYmd(cur, 1);
            }
          }
        } else {
          const sMs = Date.parse(ev.startAt);
          const eMs = Date.parse(ev.endAt);
          if (!Number.isFinite(sMs) || !Number.isFinite(eMs)) continue;
          const startYmd = toLocalYmd(new Date(sMs));
          const endYmd = toLocalYmd(new Date(Math.max(sMs, eMs - 1)));
          let cur = startYmd;
          for (let step = 0; step < 31 && cur <= endYmd; step++) {
            pushDay(cur, ev);
            cur = addDaysYmd(cur, 1);
          }
        }
      }

      return Array.from(map.entries())
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([ymd, list]) => ({
          date: parseYmd(ymd),
          ymd,
          events: sortDayEvents(list),
        }));
    }

    const start = new Date(
      appStore.selectedDate.getFullYear(),
      appStore.selectedDate.getMonth(),
      appStore.selectedDate.getDate(),
      0,
      0,
      0,
      0,
    );
    const groups: { date: Date; ymd: string; events: EventInstance[] }[] = [];

    for (let i = 0; i < 21; i++) {
      const day = addDaysLocal(start, i);
      const ymd = toLocalYmd(day);
      const dayStartMs = day.getTime();
      const dayEndMs = dayStartMs + 86_400_000;

      const dayEvents = appStore.events.filter((ev) => {
        if (ev.isAllDay) {
          return ev.startAt.slice(0, 10) <= ymd && ymd < ev.endAt.slice(0, 10);
        }
        const sMs = Date.parse(ev.startAt);
        const eMs = Date.parse(ev.endAt);
        return eMs > dayStartMs && sMs < dayEndMs;
      });

      if (dayEvents.length > 0) {
        groups.push({ date: day, ymd, events: sortDayEvents(dayEvents) });
      }
    }
    return groups;
  });

  const visibleEventCount = $derived.by(() => {
    const keys = new Set<string>();
    for (const grp of groupedDays) {
      for (const ev of grp.events) {
        keys.add(ev.instanceKey);
      }
    }
    return keys.size;
  });

  async function scrollToTodayOrUpcoming() {
    await tick();
    if (!scrollEl || groupedDays.length === 0) return;
    const tYmd = toLocalYmd(new Date(appStore.nowMs));
    const targetGroup =
      groupedDays.find((g) => g.ymd >= tYmd) ?? groupedDays[groupedDays.length - 1];
    if (!targetGroup) return;
    const row = scrollEl.querySelector<HTMLElement>(
      `[data-agenda-ymd="${CSS.escape(targetGroup.ymd)}"]`,
    );
    row?.scrollIntoView({
      behavior: appStore.settings.animationMode === 'off' ? 'instant' : 'smooth',
      block: 'start',
    });
  }

  $effect(() => {
    const scope = appStore.agendaScope;
    const count = groupedDays.length;
    const isBusy = appStore.eventsLoading;
    if (scope !== 'all') {
      didAutoScrollAll = false;
      return;
    }
    if (!isBusy && count > 0 && !didAutoScrollAll) {
      didAutoScrollAll = true;
      void scrollToTodayOrUpcoming();
    }
  });
</script>

<div class="flex h-full flex-col overflow-hidden">
  <!-- Compact Scope Control Strip -->
  <div
    class="flex shrink-0 flex-wrap items-center justify-between gap-2 border-b px-4 py-2.5 sm:px-6"
    style="border-color: var(--border-grid); background-color: var(--bg-canvas);"
  >
    <div class="flex items-center gap-2.5">
      <div
        class="inline-flex rounded-full border p-0.5 text-[12px] font-medium"
        style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
        role="group"
        aria-label={d.topbar.viewAgenda}
      >
        <button
          type="button"
          aria-pressed={appStore.agendaScope === 'range'}
          onclick={() => appStore.setAgendaScope('range')}
          class="gm3-pressable rounded-full px-3 py-1"
          style={appStore.agendaScope === 'range'
            ? 'background-color: var(--accent-container); color: var(--on-accent-container); font-weight: 600;'
            : 'color: var(--text-secondary);'}
        >
          {d.agenda.scopeRange}
        </button>
        <button
          type="button"
          aria-pressed={appStore.agendaScope === 'all'}
          onclick={() => appStore.setAgendaScope('all')}
          class="gm3-pressable rounded-full px-3 py-1"
          style={appStore.agendaScope === 'all'
            ? 'background-color: var(--accent-container); color: var(--on-accent-container); font-weight: 600;'
            : 'color: var(--text-secondary);'}
        >
          {d.agenda.scopeAll}
        </button>
      </div>

      <span
        class="tabular-nums rounded-full border px-2.5 py-0.5 text-[11px] font-medium"
        style="background-color: var(--bg-surface); border-color: var(--border-grid); color: var(--text-muted);"
      >
        {fmt(d.agenda.totalCount, { n: visibleEventCount })}
      </span>
    </div>

    {#if appStore.agendaScope === 'all' && groupedDays.length > 0}
      <button
        type="button"
        onclick={() => void scrollToTodayOrUpcoming()}
        class="gm3-pressable gm3-hover-surface rounded-full border px-3 py-1 text-[12px] font-medium"
        style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--accent);"
      >
        {d.agenda.todayJump}
      </button>
    {/if}
  </div>

  <!-- Scrollable Agenda Content -->
  <div bind:this={scrollEl} class="min-h-0 flex-1 overflow-y-auto px-4 py-4 sm:px-6">
    {#if groupedDays.length === 0}
      <div
        class="mx-auto mt-16 flex max-w-md flex-col items-center rounded-2xl border p-8 text-center"
        style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
      >
        <Calendar size={32} style="color: var(--accent);" />
        <h2 class="mt-3 text-[17px] font-semibold" style="color: var(--text-primary);">
          {d.common.noEvents}
        </h2>
        <p class="mt-1 text-[13px]" style="color: var(--text-muted);">
          {appStore.agendaScope === 'all' ? d.agenda.allEmpty : d.common.freeToday}
        </p>
        <button
          type="button"
          onclick={onCreateEvent}
          class="gm3-pressable mt-4 rounded-full px-4 py-2 text-[13px] font-medium"
          style="background-color: var(--accent); color: var(--on-accent);"
        >
          {d.editor.createTitle}
        </button>
      </div>
    {:else}
      <div class="mx-auto max-w-4xl divide-y" style="border-color: var(--border-grid);">
        {#each groupedDays as grp (grp.ymd)}
          {@const isTodayDay = isSameLocalDay(grp.date, today)}
          <div
            data-agenda-ymd={grp.ymd}
            class="flex flex-col gap-3 py-4 sm:flex-row sm:gap-6"
          >
            <!-- Date Column -->
            <div class="flex w-40 shrink-0 items-baseline gap-2.5">
              <span
                class="tabular-nums flex h-8 w-8 items-center justify-center rounded-full text-[15px] font-semibold"
                style={isTodayDay
                  ? 'background-color: var(--accent); color: var(--on-accent);'
                  : 'color: var(--text-primary);'}
              >
                {grp.date.getDate()}
              </span>
              <div>
                <div
                  class="text-[12px] font-semibold uppercase"
                  style="color: {isTodayDay ? 'var(--accent)' : 'var(--text-secondary)'};"
                >
                  {formatMonthTitle(i18n.lang, grp.date)}
                </div>
                <div class="text-[12px]" style="color: var(--text-muted);">
                  {d.weekdays.long[grp.date.getDay()]}
                </div>
              </div>
            </div>

            <!-- Event Rows -->
            <div class="flex flex-1 flex-col gap-1.5">
              {#each grp.events as ev (ev.instanceKey)}
                {@const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark)}
                {@const isDeclined = ev.selfRsvp === 'declined'}
                {@const isActive = selectedEventKey === ev.instanceKey}
                <div
                  data-event-card
                  data-event-key={ev.instanceKey}
                  role="button"
                  tabindex="0"
                  onclick={(e) =>
                    onSelectEvent(ev, (e.currentTarget as HTMLElement).getBoundingClientRect())}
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
                  class="gm3-hover-surface gm3-pressable flex cursor-pointer items-center justify-between gap-3 rounded-xl px-3 py-2 {isActive
                    ? 'gm3-event-active'
                    : ''}"
                >
                  <div class="flex min-w-0 items-center gap-3">
                    <span
                      class="h-3 w-3 shrink-0 rounded-full"
                      style="background-color: {pal.solidBg};"
                    ></span>
                    <span
                      class="tabular-nums w-28 shrink-0 text-[12px]"
                      style="color: var(--text-secondary);"
                    >
                      {#if ev.isAllDay}
                        {d.common.allDay}
                      {:else}
                        {formatTimeStr(new Date(ev.startAt), appStore.settings.timeFormat)} – {formatTimeStr(
                          new Date(ev.endAt),
                          appStore.settings.timeFormat,
                        )}
                      {/if}
                    </span>
                    <div class="min-w-0">
                      <div
                        class="truncate text-[13px] font-medium {isDeclined ? 'line-through opacity-60' : ''}"
                        style="color: var(--text-primary);"
                      >
                        {ev.summary || d.common.untitledEvent}
                      </div>
                      {#if ev.location}
                        <div
                          class="mt-0.5 flex items-center gap-1 truncate text-[12px]"
                          style="color: var(--text-muted);"
                        >
                          <MapPin size={11} />
                          <span class="truncate">{ev.location}</span>
                        </div>
                      {/if}
                    </div>
                  </div>

                  <div class="flex shrink-0 items-center gap-2">
                    {#if ev.isRecurring}
                      <Repeat size={13} style="color: var(--text-muted);" />
                    {/if}
                    {#if ev.meetingUrl}
                      <button
                        type="button"
                        onclick={(e) => {
                          e.stopPropagation();
                          if (ev.meetingUrl) void ipc.openExternalUrl(ev.meetingUrl);
                        }}
                        class="gm3-pressable inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11px] font-medium"
                        style="background-color: var(--accent-container); color: var(--on-accent-container);"
                      >
                        <Video size={12} />
                        <span>{inferPlatformLabel(ev.meetingUrl, ev.meetingProvider, i18n.lang)}</span>
                      </button>
                    {/if}
                  </div>
                </div>
              {/each}
            </div>
          </div>
        {/each}
      </div>
    {/if}
  </div>
</div>
