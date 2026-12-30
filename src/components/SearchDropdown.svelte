<script lang="ts">
  import {
    AlertTriangle,
    Calendar,
    CheckCircle2,
    CheckSquare,
    Command,
    Globe,
    Plus,
    RefreshCw,
    Rows3,
    Settings,
    Sparkles,
    Sun,
    WifiOff,
    X,
  } from 'lucide-svelte';
  import { appStore, isTauriRuntime } from '../lib/stores/app.svelte';
  import { GOOGLE_EVENT_COLORS, resolveEventPalette } from '../lib/colors';
  import {
    fmt,
    formatFullDate,
    formatTimeStr,
    i18n,
    parseYmd,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { parseDateJump } from '../lib/nlp';
  import {
    emptySearchFilter,
    filterSearchCalendars,
    filterSearchEvents,
    filterSearchTasks,
    parseHitTimeMs,
    parseSearchFilterJson,
    serializeSearchFilter,
    type SearchFilterState,
  } from '../lib/search';
  import type {
    AnimationMode,
    CalendarRecord,
    EventInstance,
    Language,
    SavedSearchDto,
    TaskRecord,
    ThemeMode,
  } from '../lib/types';

  interface Props {
    query: string;
    activeIndex: number;
    onChangeActiveIndex: (idx: number) => void;
    onQueryChange: (q: string) => void;
    onClose: () => void;
    onSelectEvent: (ev: EventInstance) => void;
    onCreateEvent: () => void;
    onOpenSettings: () => void;
  }

  let {
    query,
    activeIndex,
    onChangeActiveIndex,
    onQueryChange,
    onClose,
    onSelectEvent,
    onCreateEvent,
    onOpenSettings,
  }: Props = $props();

  const d = $derived(i18n.dict);

  let ftsEvents = $state<EventInstance[]>([]);
  let ftsTasks = $state<TaskRecord[]>([]);
  let ftsCalendars = $state<CalendarRecord[]>([]);
  let savedSearches = $state<SavedSearchDto[]>([]);
  let searchFilter = $state<SearchFilterState>(emptySearchFilter());

  $effect(() => {
    const q = query.trim();
    if (!q || !isTauriRuntime()) {
      ftsEvents = [];
      ftsTasks = [];
      ftsCalendars = [];
      return;
    }
    let cancelled = false;
    const timer = setTimeout(() => {
      void ipc
        .searchFts({ query: q, limit: 8 })
        .then((res) => {
          if (cancelled) return;
          ftsEvents = res.events;
          ftsTasks = res.tasks;
          ftsCalendars = res.calendars ?? [];
        })
        .catch(() => {
          if (cancelled) return;
          ftsEvents = [];
          ftsTasks = [];
          ftsCalendars = [];
        });
    }, 60);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  });

  async function refreshSavedSearches() {
    if (!isTauriRuntime()) {
      savedSearches = [];
      return;
    }
    try {
      savedSearches = (await ipc.listSavedSearches()).slice(0, 5);
    } catch {
      savedSearches = [];
    }
  }

  $effect(() => {
    void refreshSavedSearches();
  });

  const filteredEvents = $derived(filterSearchEvents(ftsEvents, searchFilter));
  const filteredTasks = $derived(filterSearchTasks(ftsTasks, searchFilter));
  const filteredCalendars = $derived(filterSearchCalendars(ftsCalendars, searchFilter));

  function isDateRangeActive(days: number): boolean {
    if (searchFilter.to !== null || !searchFilter.from) return false;
    const fromMs = parseHitTimeMs(searchFilter.from);
    if (fromMs === null) return false;
    const diffMs = appStore.nowMs - fromMs;
    return diffMs >= 0 && Math.floor(diffMs / 86_400_000) === days;
  }

  function toggleDateRange(days: number) {
    if (isDateRangeActive(days)) {
      searchFilter = { ...searchFilter, from: null, to: null };
    } else {
      searchFilter = {
        ...searchFilter,
        from: new Date(appStore.nowMs - days * 86_400_000).toISOString(),
        to: null,
      };
    }
  }

  function clearDateRange() {
    searchFilter = { ...searchFilter, from: null, to: null };
  }

  const calendarScopePos = $derived.by(() => {
    const firstId = searchFilter.calendarIds[0];
    if (!firstId) return -1;
    const pos = appStore.calendars.findIndex((c) => c.id === firstId);
    return pos >= 0 ? pos : -1;
  });

  const calendarScopeLabel = $derived(
    calendarScopePos >= 0
      ? appStore.calendars[calendarScopePos].summary
      : d.palette.filterCalendarAll,
  );

  const rangeAllActive = $derived(searchFilter.from === null && searchFilter.to === null);

  function cycleCalendarScope() {
    const n = appStore.calendars.length;
    const next = calendarScopePos >= 0 ? (calendarScopePos + 1) % (n + 1) : 0;
    const calendarIds = next < n ? [appStore.calendars[next].id] : [];
    searchFilter = { ...searchFilter, calendarIds };
  }

  const colorOn = $derived(searchFilter.colorIds.length > 0);

  function clearColors() {
    if (colorOn) {
      searchFilter = { ...searchFilter, colorIds: [] };
    }
  }

  function toggleColor(id: number) {
    const ids = searchFilter.colorIds.includes(id)
      ? searchFilter.colorIds.filter((c) => c !== id)
      : [...searchFilter.colorIds, id];
    searchFilter = { ...searchFilter, colorIds: ids };
  }

  const COLOR_NAME_KEYS = [
    'color1',
    'color2',
    'color3',
    'color4',
    'color5',
    'color6',
    'color7',
    'color8',
    'color9',
    'color10',
    'color11',
  ] as const;

  function colorName(n: number): string {
    const key = COLOR_NAME_KEYS[n - 1];
    return key ? d.palette[key] : String(n);
  }

  function tintHex(hex: string): string {
    const clean = hex.replace('#', '');
    if (clean.length !== 6) return hex;
    const r = parseInt(clean.slice(0, 2), 16);
    const g = parseInt(clean.slice(2, 4), 16);
    const b = parseInt(clean.slice(4, 6), 16);
    if (![r, g, b].every(Number.isFinite)) return hex;
    return `rgba(${r}, ${g}, ${b}, 0.25)`;
  }

  const canSave = $derived(query.trim().length > 0);

  async function saveCurrentSearch() {
    if (!canSave || !isTauriRuntime()) return;
    try {
      await ipc.saveSavedSearch({
        name: query.trim(),
        query,
        filterJson: serializeSearchFilter(searchFilter),
      });
      await refreshSavedSearches();
    } catch {
      // non-fatal
    }
  }

  function applySavedSearch(row: SavedSearchDto) {
    searchFilter = parseSearchFilterJson(row.filterJson);
    if (row.query !== query) {
      onQueryChange(row.query);
    }
    onChangeActiveIndex(0);
  }

  async function deleteSavedSearch(id: string) {
    if (!isTauriRuntime()) return;
    try {
      await ipc.deleteSavedSearch({ id });
    } catch {
      // non-fatal
    }
    await refreshSavedSearches();
  }

  const dateJumpMatch = $derived(parseDateJump(query));

  export interface SearchDropdownItem {
    id: string;
    group: 'jump' | 'event' | 'task' | 'calendar' | 'action';
    label: string;
    sublabel?: string;
    colorHex?: string;
    run: () => void;
  }

  const staticActions = $derived<SearchDropdownItem[]>([
    {
      id: 'act-new',
      group: 'action',
      label: d.palette.actionNewEvent,
      sublabel: 'C',
      run: () => {
        onClose();
        onCreateEvent();
      },
    },
    {
      id: 'act-quickadd',
      group: 'action',
      label: d.palette.actionQuickAdd,
      sublabel: appStore.settings.quickAddShortcut,
      run: () => {
        onClose();
        if (isTauriRuntime()) void ipc.openWindow({ window: 'quickadd' });
      },
    },
    {
      id: 'act-today',
      group: 'action',
      label: d.palette.actionToday,
      sublabel: 'T',
      run: () => {
        appStore.jumpToday();
        onClose();
      },
    },
    {
      id: 'act-day',
      group: 'action',
      label: d.palette.actionViewDay,
      sublabel: 'D',
      run: () => {
        appStore.setView('day');
        onClose();
      },
    },
    {
      id: 'act-week',
      group: 'action',
      label: d.palette.actionViewWeek,
      sublabel: 'W',
      run: () => {
        appStore.setView('week');
        onClose();
      },
    },
    {
      id: 'act-month',
      group: 'action',
      label: d.palette.actionViewMonth,
      sublabel: 'M',
      run: () => {
        appStore.setView('month');
        onClose();
      },
    },
    {
      id: 'act-agenda',
      group: 'action',
      label: d.palette.actionViewAgenda,
      sublabel: 'A',
      run: () => {
        appStore.setView('agenda');
        onClose();
      },
    },
    {
      id: 'act-theme',
      group: 'action',
      label: d.palette.actionThemeCycle,
      sublabel: appStore.settings.theme,
      run: () => {
        const order: ThemeMode[] = ['system', 'light', 'dark'];
        const next = order[(order.indexOf(appStore.settings.theme) + 1) % order.length];
        void appStore.updateSettings({ theme: next });
        onClose();
      },
    },
    {
      id: 'act-density',
      group: 'action',
      label: d.palette.actionDensityToggle,
      sublabel: appStore.settings.density,
      run: () => {
        const next = appStore.settings.density === 'comfortable' ? 'compact' : 'comfortable';
        void appStore.updateSettings({ density: next });
        onClose();
      },
    },
    {
      id: 'act-anim',
      group: 'action',
      label: d.palette.actionAnimationCycle,
      sublabel: appStore.settings.animationMode,
      run: () => {
        const order: AnimationMode[] = ['full', 'minimal', 'off'];
        const next =
          order[(order.indexOf(appStore.settings.animationMode) + 1) % order.length];
        void appStore.setExplicitAnimationMode(next);
        onClose();
      },
    },
    {
      id: 'act-lang',
      group: 'action',
      label: d.palette.actionLanguageToggle,
      sublabel: appStore.settings.language.toUpperCase(),
      run: () => {
        const order: Language[] = ['en', 'ru', 'uk', 'de', 'id'];
        const next = order[(order.indexOf(appStore.settings.language) + 1) % order.length];
        void appStore.updateSettings({ language: next });
        onClose();
      },
    },
    {
      id: 'act-sync',
      group: 'action',
      label: d.palette.actionSyncNow,
      sublabel:
        appStore.sync.state === 'syncing'
          ? d.topbar.syncSyncing
          : appStore.sync.state === 'error'
            ? d.topbar.syncError
            : appStore.sync.state === 'offline'
              ? d.topbar.syncOffline
              : appStore.isSynced
                ? d.topbar.syncIdle
                : 'R',
      run: () => {
        void appStore.syncNow();
        onClose();
      },
    },
    {
      id: 'act-settings',
      group: 'action',
      label: d.palette.actionSettings,
      run: () => {
        onClose();
        onOpenSettings();
      },
    },
  ]);

  const items = $derived.by(() => {
    const out: SearchDropdownItem[] = [];
    const q = query.trim().toLowerCase();

    if (dateJumpMatch) {
      out.push({
        id: 'jump-date',
        group: 'jump',
        label: fmt(d.palette.jumpToDate, { date: formatFullDate(dateJumpMatch, i18n.lang) }),
        run: () => {
          appStore.setDate(dateJumpMatch);
          onClose();
        },
      });
    }

    for (const ev of filteredEvents) {
      const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark);
      const timeDesc = ev.isAllDay
        ? `${ev.startAt.slice(0, 10)} · ${d.common.allDay}`
        : `${formatFullDate(new Date(ev.startAt), i18n.lang)} · ${formatTimeStr(
            new Date(ev.startAt),
            appStore.settings.timeFormat,
          )}`;
      out.push({
        id: `evt-${ev.instanceKey}`,
        group: 'event',
        label: ev.summary || d.common.untitledEvent,
        sublabel: timeDesc,
        colorHex: pal.solidBg,
        run: () => {
          const targetDate = ev.isAllDay ? parseYmd(ev.startAt) : new Date(ev.startAt);
          appStore.setDate(targetDate);
          onClose();
          onSelectEvent(ev);
        },
      });
    }

    for (const t of filteredTasks) {
      const listTitle =
        appStore.taskLists.find((tl) => tl.id === t.taskListId)?.title ?? d.tasks.title;
      out.push({
        id: `task-${t.id}`,
        group: 'task',
        label: t.title,
        sublabel: t.dueDate ? t.dueDate.slice(0, 10) : listTitle,
        run: () => {
          void appStore.updateSettings({ rightSidebarOpen: true });
          onClose();
        },
      });
    }

    for (const cal of filteredCalendars) {
      out.push({
        id: `cal-${cal.id}`,
        group: 'calendar',
        label: cal.summary,
        colorHex: cal.backgroundColor,
        run: () => {
          void appStore.updateCalendar({
            calendarId: cal.id,
            isSelected: !cal.isSelected,
          });
          onClose();
        },
      });
    }

    const filteredActions = q
      ? staticActions.filter((a) => a.label.toLowerCase().includes(q))
      : staticActions;
    out.push(...filteredActions);

    return out;
  });

  $effect(() => {
    if (activeIndex >= items.length) {
      onChangeActiveIndex(Math.max(0, items.length - 1));
    }
  });

  export function moveSelection(delta: number) {
    if (items.length === 0) return;
    onChangeActiveIndex((activeIndex + delta + items.length) % items.length);
  }

  export function runActive() {
    items[activeIndex]?.run();
  }
</script>

<div
  role="listbox"
  aria-label={d.common.search}
  class="gm3-popover-surface absolute top-full left-0 right-0 z-50 mt-1.5 w-full min-w-[300px] overflow-hidden rounded-2xl border"
  style="--transform-origin: top center; background-color: var(--bg-dropdown); border-color: var(--border-dropdown); box-shadow: var(--shadow-lg);"
>
  <div class="max-h-[58vh] overflow-y-auto p-1.5">
    <!-- Filter chips: date window + calendar scope + Save -->
    <div class="border-b px-2.5 py-1.5" style="border-color: var(--border-grid);">
      <div class="flex flex-wrap items-center gap-1.5">
        {#each [{ days: 7, label: d.palette.filterRange7d }, { days: 30, label: d.palette.filterRange30d }] as chip}
          {@const active = isDateRangeActive(chip.days)}
          <button
            type="button"
            aria-pressed={active}
            onclick={() => toggleDateRange(chip.days)}
            class="gm3-pressable gm3-hover-surface rounded-lg border px-2 py-1 text-[11px] font-medium"
            style={active
              ? 'background-color: var(--accent-container); border-color: var(--accent); color: var(--on-accent-container);'
              : 'background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-muted);'}
          >
            {chip.label}
          </button>
        {/each}

        <button
          type="button"
          aria-pressed={rangeAllActive}
          onclick={clearDateRange}
          class="gm3-pressable gm3-hover-surface rounded-lg border px-2 py-1 text-[11px] font-medium"
          style={rangeAllActive
            ? 'background-color: var(--accent-container); border-color: var(--accent); color: var(--on-accent-container);'
            : 'background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-muted);'}
        >
          {d.palette.filterAll}
        </button>

        <button
          type="button"
          onclick={cycleCalendarScope}
          aria-label={`${d.palette.filterCalendar}: ${calendarScopeLabel}`}
          class="gm3-pressable gm3-hover-surface rounded-lg border px-2 py-1 text-[11px] font-medium"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-muted);"
        >
          {calendarScopeLabel}
        </button>

        <button
          type="button"
          onclick={() => void saveCurrentSearch()}
          aria-label={d.palette.savedSave}
          disabled={!canSave}
          class="gm3-pressable gm3-hover-surface rounded-lg border px-2 py-1 text-[11px] font-medium"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: {canSave
            ? 'var(--accent)'
            : 'var(--text-muted)'};"
        >
          {d.palette.savedSave}
        </button>
      </div>
    </div>

    <!-- Colour chips: multi-select OR over the 11 event palette slots -->
    <div class="border-b px-2.5 py-1.5" style="border-color: var(--border-grid);">
      <span class="text-[10.5px] font-medium" style="color: var(--text-muted);">
        {d.palette.filterColor}
      </span>
      <div class="mt-1 flex flex-wrap items-center gap-1.5">
        <button
          type="button"
          aria-pressed={!colorOn}
          onclick={clearColors}
          class="gm3-pressable gm3-hover-surface rounded-lg border px-2 py-1 text-[10px] font-medium"
          style={colorOn
            ? 'background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-muted);'
            : 'background-color: var(--accent-container); border-color: var(--accent); color: var(--on-accent-container);'}
        >
          {d.palette.filterColorAll}
        </button>

        {#each GOOGLE_EVENT_COLORS as c (c.id)}
          {@const n = Number(c.id)}
          {@const picked = searchFilter.colorIds.includes(n)}
          <button
            type="button"
            aria-pressed={picked}
            aria-label={colorName(n)}
            onclick={() => toggleColor(n)}
            class="gm3-pressable rounded-lg border px-2 py-1 text-[10px] font-medium"
            style="background-color: {tintHex(c.hex)}; border-color: {c.hex}; border-width: {picked
              ? 2
              : 1}px; color: {picked ? 'var(--accent)' : 'var(--text-secondary)'};"
          >
            {colorName(n)}
          </button>
        {/each}
      </div>
    </div>

    <!-- Saved searches: click reloads query + filter, X deletes -->
    {#if savedSearches.length === 0}
      <div
        class="border-b px-2.5 py-1.5 text-[11px]"
        style="border-color: var(--border-grid); color: var(--text-muted);"
      >
        {d.palette.savedEmpty}
      </div>
    {:else}
      <div class="border-b px-2.5 py-1.5" style="border-color: var(--border-grid);">
        <div class="text-[11px] font-semibold" style="color: var(--accent);">
          {d.palette.savedTitle}
        </div>
        <div class="mt-1 space-y-1">
          {#each savedSearches as s (s.id)}
            {@const savedLabel = s.query.trim() ? s.query : s.name}
            <div class="gm3-hover-surface flex items-center justify-between gap-2 rounded-xl px-2 py-1">
              <button
                type="button"
                onclick={() => applySavedSearch(s)}
                class="gm3-pressable gm3-hover-surface min-w-0 flex-1 trunc rounded-lg px-2 py-0.5 text-left text-[12px] font-medium"
                style="color: var(--text-primary);"
              >
                {savedLabel}
              </button>
              <button
                type="button"
                onclick={() => void deleteSavedSearch(s.id)}
                aria-label={d.palette.savedDelete}
                class="gm3-pressable gm3-hover-surface flex h-6 w-6 shrink-0 items-center justify-center rounded-full"
                style="color: var(--text-muted);"
              >
                <X size={11} />
              </button>
            </div>
          {/each}
        </div>
      </div>
    {/if}

    {#if items.length === 0}
      <div class="py-6 text-center text-[13px]" style="color: var(--text-muted);">
        {d.palette.noResults}
      </div>
    {:else}
      {#each items as item, idx (item.id)}
        {@const selected = idx === activeIndex}
        <button
          type="button"
          role="option"
          aria-selected={selected}
          data-highlighted={selected ? 'true' : undefined}
          onmousedown={(e) => {
            e.preventDefault();
            item.run();
          }}
          onmouseenter={() => onChangeActiveIndex(idx)}
          class="ag-dropdown-item flex w-full items-center justify-between gap-3 rounded-xl px-3 py-2 text-left"
          style="color: var(--text-primary); {selected ? 'font-weight: 600;' : ''}"
        >
          <div class="flex min-w-0 items-center gap-2.5">
            {#if (item.group === 'event' || item.group === 'calendar') && item.colorHex}
              <span
                class="h-2.5 w-2.5 shrink-0 rounded-full"
                style="background-color: {item.colorHex};"
              ></span>
            {:else if item.group === 'jump'}
              <Calendar size={14} />
            {:else if item.group === 'task'}
              <CheckSquare size={14} />
            {:else if item.id === 'act-new'}
              <Plus size={14} />
            {:else if item.id === 'act-theme'}
              <Sun size={14} />
            {:else if item.id === 'act-density'}
              <Rows3 size={14} />
            {:else if item.id === 'act-anim'}
              <Sparkles size={14} />
            {:else if item.id === 'act-lang'}
              <Globe size={14} />
            {:else if item.id === 'act-sync'}
              {#if appStore.sync.state === 'offline'}
                <WifiOff size={14} style="color: var(--warning);" />
              {:else if appStore.sync.state === 'error'}
                <AlertTriangle size={14} style="color: var(--danger);" />
              {:else if appStore.sync.state === 'syncing'}
                <RefreshCw
                  size={14}
                  class={appStore.settings.animationMode !== 'off' ? 'gm3-sync-spin' : ''}
                  style="color: var(--text-muted);"
                />
              {:else if appStore.isSynced}
                <CheckCircle2 size={14} style="color: var(--success);" />
              {:else}
                <RefreshCw size={14} />
              {/if}
            {:else if item.id === 'act-settings'}
              <Settings size={14} />
            {:else}
              <Command size={14} />
            {/if}

            <span class="truncate text-[13px] font-medium">{item.label}</span>
          </div>

          {#if item.sublabel}
            <span class="tabular-nums shrink-0 text-[11px]" style="opacity: 0.78;">
              {item.sublabel}
            </span>
          {/if}
        </button>
      {/each}
    {/if}
  </div>
</div>
