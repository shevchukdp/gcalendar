<script lang="ts">
  import { tick } from 'svelte';
  import { Calendar, MapPin, Repeat, Video } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import {
    addDaysLocal,
    addDaysYmd,
    fmt,
    formatFullDate,
    formatMonthTitle,
    formatTimeStr,
    i18n,
    inferPlatformLabel,
    obsidianErrorText,
    parseYmd,
    toLocalYmd,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import type {
    EventInstance,
    ObsidianDailyNoteDto,
    ObsidianEventDto,
    ObsidianTaskDto,
  } from '../lib/types';

  type AgendaRow =
    | { kind: 'event'; ev: EventInstance; isAllDay: boolean; minute: number }
    | { kind: 'vault'; vault: ObsidianEventDto; minute: number };

  interface AgendaGroup {
    date: Date;
    ymd: string;
    rows: AgendaRow[];
  }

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
  // Stable string, changes only when the local day changes — used for day highlighting
  const todayYmd = $derived(toLocalYmd(new Date(appStore.nowMs)));

  let scrollEl: HTMLDivElement | undefined = $state();
  let didAutoScrollAll = false;

  function minuteFromHm(hm: string | null): number {
    if (!hm) return -1;
    const parts = hm.split(':');
    const h = Number.parseInt(parts[0] ?? '', 10);
    const m = Number.parseInt(parts[1] ?? '', 10);
    if (!Number.isFinite(h) || !Number.isFinite(m)) return -1;
    return h * 60 + m;
  }

  function minuteFromDate(iso: string): number {
    const dt = new Date(iso);
    if (!Number.isFinite(dt.getTime())) return 0;
    return dt.getHours() * 60 + dt.getMinutes();
  }

  function sortAgendaRows(rows: AgendaRow[]): AgendaRow[] {
    return rows.sort((a, b) => {
      const aAllDay = a.kind === 'event' && a.ev.isAllDay;
      const bAllDay = b.kind === 'event' && b.ev.isAllDay;
      if (aAllDay !== bAllDay) return aAllDay ? -1 : 1;
      if (a.kind === 'event' && b.kind === 'event') {
        if (!aAllDay) {
          const diff = Date.parse(a.ev.startAt) - Date.parse(b.ev.startAt);
          if (diff !== 0) return diff;
        }
        return a.ev.summary.localeCompare(b.ev.summary);
      }
      if (a.minute !== b.minute) return a.minute - b.minute;
      const aLabel = a.kind === 'event' ? a.ev.summary : a.vault.title;
      const bLabel = b.kind === 'event' ? b.ev.summary : b.vault.title;
      return aLabel.localeCompare(bLabel);
    });
  }

  const obsEnabled = $derived(appStore.obsidian.enabled);
  const obsSnapshot = $derived(appStore.obsidian.snapshot);
  const obsDailyNote: ObsidianDailyNoteDto | null = $derived(obsSnapshot?.dailyNote ?? null);

  const vaultEventsByYmd = $derived.by(() => {
    const map = new Map<string, ObsidianEventDto[]>();
    if (!obsEnabled || !obsSnapshot) return map;
    for (const vault of obsSnapshot.events) {
      const list = map.get(vault.date);
      if (list) list.push(vault);
      else map.set(vault.date, [vault]);
    }
    return map;
  });

  const groupedDays = $derived.by(() => {
    if (appStore.agendaScope === 'all') {
      const map = new Map<string, AgendaRow[]>();
      const pushDay = (ymd: string, row: AgendaRow) => {
        const list = map.get(ymd);
        if (list) list.push(row);
        else map.set(ymd, [row]);
      };

      for (const ev of appStore.events) {
        const evRow: AgendaRow = {
          kind: 'event',
          ev,
          isAllDay: ev.isAllDay,
          minute: minuteFromDate(ev.startAt),
        };
        if (ev.isAllDay) {
          const startYmd = ev.startAt.slice(0, 10);
          const endYmd = ev.endAt.slice(0, 10);
          if (!startYmd) continue;
          if (endYmd <= startYmd) {
            pushDay(startYmd, evRow);
          } else {
            let cur = startYmd;
            for (let step = 0; step < 60 && cur < endYmd; step++) {
              pushDay(cur, evRow);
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
            pushDay(cur, evRow);
            cur = addDaysYmd(cur, 1);
          }
        }
      }

      if (obsEnabled && obsSnapshot) {
        for (const vault of obsSnapshot.events) {
          pushDay(vault.date, {
            kind: 'vault',
            vault,
            minute: minuteFromHm(vault.start),
          });
        }
      }

      return Array.from(map.entries())
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([ymd, rows]) => ({
          date: parseYmd(ymd),
          ymd,
          rows: sortAgendaRows(rows),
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
    const daysLocal: Date[] = [];
    const daysYmd: string[] = [];
    const dayStartMsArr: number[] = [];
    const dayEndMsArr: number[] = [];
    const ymdToIdx = new Map<string, number>();
    for (let i = 0; i < 21; i++) {
      const day = addDaysLocal(start, i);
      const ymd = toLocalYmd(day);
      daysLocal.push(day);
      daysYmd.push(ymd);
      dayStartMsArr.push(day.getTime());
      dayEndMsArr.push(day.getTime() + 86_400_000);
      ymdToIdx.set(ymd, i);
    }
    const dayRowsArr: AgendaRow[][] = Array.from({ length: 21 }, () => []);

    for (const ev of appStore.events) {
      const evRow: AgendaRow = {
        kind: 'event',
        ev,
        isAllDay: ev.isAllDay,
        minute: minuteFromDate(ev.startAt),
      };
      let lo = -1;
      let hi = -1;
      if (ev.isAllDay) {
        const s = ev.startAt.slice(0, 10);
        const e = ev.endAt.slice(0, 10);
        const firstYmd = daysYmd[0];
        const lastYmd = daysYmd[20];
        const loIdx = ymdToIdx.get(s);
        lo = loIdx !== undefined ? loIdx : s < firstYmd ? 0 : 21;
        const hiIdx = ymdToIdx.get(e);
        hi = hiIdx !== undefined ? hiIdx - 1 : e > lastYmd ? 20 : -1;
      } else {
        const sMs = Date.parse(ev.startAt);
        const eMs = Date.parse(ev.endAt);
        if (!Number.isFinite(sMs) || !Number.isFinite(eMs)) continue;
        // First day whose end is after the event start
        lo = 0;
        while (lo <= 20 && dayEndMsArr[lo] <= sMs) lo++;
        // Last day whose start is before the event end
        hi = 20;
        while (hi >= 0 && dayStartMsArr[hi] >= eMs) hi--;
      }
      for (let i = lo; i <= hi; i++) {
        dayRowsArr[i].push(evRow);
      }
    }

    const groups: AgendaGroup[] = [];
    for (let i = 0; i < 21; i++) {
      const ymd = daysYmd[i];
      const dayRows = dayRowsArr[i];
      for (const vault of vaultEventsByYmd.get(ymd) ?? []) {
        dayRows.push({
          kind: 'vault',
          vault,
          minute: minuteFromHm(vault.start),
        });
      }

      if (dayRows.length > 0) {
        groups.push({ date: daysLocal[i], ymd, rows: sortAgendaRows(dayRows) });
      }
    }
    return groups;
  });

  const visibleEventCount = $derived.by(() => {
    const keys = new Set<string>();
    for (const grp of groupedDays) {
      for (const row of grp.rows) {
        if (row.kind === 'event') keys.add(row.ev.instanceKey);
      }
    }
    return keys.size;
  });

  const vaultTasksInWindow: ObsidianTaskDto[] = $derived.by(() => {
    if (!obsEnabled || !obsSnapshot) return [];
    const isAll = appStore.agendaScope === 'all';
    const startYmd = toLocalYmd(appStore.selectedDate);
    const endYmd = addDaysYmd(startYmd, 20);
    return obsSnapshot.tasks.filter((tk) => {
      if (tk.done || !tk.due) return false;
      if (isAll) return true;
      if (tk.due >= startYmd && tk.due <= endYmd) return true;
      return tk.due < todayYmd;
    });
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
          {@const isTodayDay = grp.ymd === todayYmd}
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
              {#each grp.rows as row, idx (idx)}
                {#if row.kind === 'event'}
                  {@const ev = row.ev}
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
                {:else}
                  {@const vault = row.vault}
                  <div
                    data-vault-card
                    data-vault-source={vault.source}
                    title={vault.source}
                    class="gm3-hover-surface flex items-center justify-between gap-3 rounded-xl border px-3 py-2"
                    style="background-color: var(--bg-surface); border-color: var(--border-grid);"
                  >
                    <div class="flex min-w-0 items-center gap-3">
                      <span
                        class="h-3 w-3 shrink-0 rounded-full"
                        style="background-color: var(--accent);"
                      ></span>
                      <span
                        class="tabular-nums w-28 shrink-0 text-[12px]"
                        style="color: var(--text-secondary);"
                      >
                        {vault.start ?? d.common.allDay}
                      </span>
                      <div
                        class="min-w-0 truncate text-[13px] font-medium"
                        style="color: var(--text-primary);"
                      >
                        {vault.title}
                      </div>
                    </div>
                    <span
                      class="rounded-full px-1.5 py-0.2 text-[10px] font-medium"
                      style="background-color: var(--accent-container); color: var(--on-accent-container);"
                    >
                      {d.obsidian.badge}
                    </span>
                  </div>
                {/if}
              {/each}
            </div>
          </div>
        {/each}
      </div>

      {#if obsEnabled && vaultTasksInWindow.length > 0}
        <div class="mt-6 border-t pt-4" style="border-color: var(--border-grid);">
          <h3 class="flex items-center gap-2 text-[12px] font-semibold" style="color: var(--accent);">
            <span>{d.tasks.title}</span>
            <span
              class="rounded-full px-1.5 py-0.2 text-[10px] font-medium"
              style="background-color: var(--accent-container); color: var(--on-accent-container);"
            >
              {d.obsidian.badge}
            </span>
          </h3>
          <div class="space-y-1.5">
            {#each vaultTasksInWindow as tk (tk.source + tk.title + (tk.due ?? ''))}
              <div
                class="gm3-hover-surface flex items-center justify-between gap-2 rounded-xl border px-2 py-1.5"
                style="background-color: var(--bg-surface); border-color: var(--border-grid);"
              >
                <span class="min-w-0 flex-1 truncate text-[12px]" style="color: var(--text-primary);">
                  ☐ {tk.title}
                </span>
                {#if tk.due}
                  <span class="tabular-nums shrink-0 text-[11px]" style="color: var(--text-muted);">
                    {tk.due}
                  </span>
                {/if}
                <span
                  class="rounded-full px-1.5 py-0.2 text-[10px] font-medium"
                  style="background-color: var(--accent-container); color: var(--on-accent-container);"
                >
                  {d.obsidian.badge}
                </span>
              </div>
            {/each}
          </div>
        </div>
      {/if}

      {#if obsEnabled}
        {@const obsError = appStore.obsidian.vaultError}
        <div class="mt-6 border-t pt-4 space-y-2.5" style="border-color: var(--border-grid);">
          <div class="flex items-center gap-2">
            <span class="text-[12px] font-semibold" style="color: var(--accent);">
              {d.obsidian.dailyNote}
            </span>
            <span
              class="rounded-full px-1.5 py-0.2 text-[10px] font-medium"
              style="background-color: var(--accent-container); color: var(--on-accent-container);"
            >
              {d.obsidian.badge}
            </span>
          </div>

          {#if obsError}
            <div
              class="rounded-xl border px-2.5 py-1.5 text-[11px]"
              style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
            >
              {obsidianErrorText(i18n.lang, obsError)}
            </div>
          {:else if obsDailyNote}
            {@const note = obsDailyNote}
            <div
              class="space-y-2 rounded-xl border p-3 text-[12px]"
              style="background-color: var(--bg-surface); border-color: var(--border-grid);"
            >
              <div class="tabular-nums" style="color: var(--text-muted);">
                {formatFullDate(parseYmd(note.date), i18n.lang)}
              </div>
              <div class="space-y-1">
                {#each note.lines as line, lineIdx (lineIdx)}
                  {#if line.kind === 'heading'}
                    <p class="font-semibold text-[13px]" style="color: var(--text-primary);">
                      {line.text}
                    </p>
                  {:else if line.kind === 'task'}
                    <p
                      class="text-[12px]"
                      style="color: {line.done ? 'var(--text-muted)' : 'var(--text-secondary)'};"
                    >
                      <span>{line.done ? '☑' : '☐'}</span> {line.text}
                    </p>
                  {:else if line.kind === 'bullet'}
                    <p class="text-[12px]" style="color: var(--text-secondary);">• {line.text}</p>
                  {:else if line.kind === 'quote'}
                    <p class="text-[12px]" style="color: var(--text-muted);">│ {line.text}</p>
                  {:else}
                    <p class="text-[12px]" style="color: var(--text-primary);">{line.text}</p>
                  {/if}
                {/each}
              </div>
            </div>
          {:else if obsSnapshot && obsSnapshot.dailyNotesScanned === 0}
            <p class="text-[12px]" style="color: var(--text-muted);">{d.obsidian.noDailyNotes}</p>
          {:else}
            <p class="text-[12px]" style="color: var(--text-muted);">
              {d.obsidian.dailyNoteMissing}
            </p>
          {/if}

          <p class="text-[10px]" style="color: var(--text-muted);">{d.obsidian.readOnly}</p>
        </div>
      {/if}
    {/if}
  </div>
</div>