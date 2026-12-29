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
  } from 'lucide-svelte';
  import { appStore, isTauriRuntime } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import {
    fmt,
    formatFullDate,
    formatTimeStr,
    i18n,
    parseYmd,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { parseDateJump } from '../lib/nlp';
  import type { AnimationMode, EventInstance, Language, TaskRecord, ThemeMode } from '../lib/types';

  interface Props {
    query: string;
    activeIndex: number;
    onChangeActiveIndex: (idx: number) => void;
    onClose: () => void;
    onSelectEvent: (ev: EventInstance) => void;
    onCreateEvent: () => void;
    onOpenSettings: () => void;
  }

  let {
    query,
    activeIndex,
    onChangeActiveIndex,
    onClose,
    onSelectEvent,
    onCreateEvent,
    onOpenSettings,
  }: Props = $props();

  const d = $derived(i18n.dict);

  let ftsEvents = $state<EventInstance[]>([]);
  let ftsTasks = $state<TaskRecord[]>([]);

  $effect(() => {
    const q = query.trim();
    if (!q || !isTauriRuntime()) {
      ftsEvents = [];
      ftsTasks = [];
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
        })
        .catch(() => {
          if (cancelled) return;
          ftsEvents = [];
          ftsTasks = [];
        });
    }, 60);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  });

  const dateJumpMatch = $derived(parseDateJump(query));

  export interface SearchDropdownItem {
    id: string;
    group: 'jump' | 'event' | 'task' | 'action';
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

    for (const ev of ftsEvents) {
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

    for (const t of ftsTasks) {
      out.push({
        id: `task-${t.id}`,
        group: 'task',
        label: t.title,
        sublabel: t.dueDate ? t.dueDate.slice(0, 10) : d.tasks.title,
        run: () => {
          void appStore.updateSettings({ rightSidebarOpen: true });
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
            {#if item.group === 'event' && item.colorHex}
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
