<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlertTriangle,
    Calendar,
    CheckCircle2,
    ChevronLeft,
    ChevronRight,
    ListTodo,
    Menu,
    RefreshCw,
    Rows3,
    Search,
    Settings,
    WifiOff,
    X,
  } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { fmt, getWeekDates, i18n } from '../lib/i18n.svelte';
  import Dropdown, { type DropdownOption } from './Dropdown.svelte';
  import SearchDropdown from './SearchDropdown.svelte';
  import type { CalendarView, EventInstance } from '../lib/types';

  interface Props {
    onSelectEvent: (ev: EventInstance) => void;
    onCreateEvent: () => void;
    onOpenSettings: () => void;
    onToggleLeftSidebar: () => void;
    onToggleTasks: () => void;
  }

  let {
    onSelectEvent,
    onCreateEvent,
    onOpenSettings,
    onToggleLeftSidebar,
    onToggleTasks,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const displayHeaderTitle = $derived(
    appStore.settings.headerTitle?.trim() || d.appName,
  );

  // Inline editable header title (#1)
  let editingHeader = $state(false);
  let headerDraft = $state('');
  let headerInputEl: HTMLInputElement | undefined = $state();

  function startEditHeader() {
    headerDraft = displayHeaderTitle;
    editingHeader = true;
    requestAnimationFrame(() => {
      headerInputEl?.focus();
      headerInputEl?.select();
    });
  }

  function saveHeader() {
    if (!editingHeader) return;
    editingHeader = false;
    const trimmed = headerDraft.trim().slice(0, 32);
    const nextVal = trimmed && trimmed !== d.appName ? trimmed : null;
    if (nextVal !== appStore.settings.headerTitle) {
      void appStore.updateSettings({ headerTitle: nextVal ?? '' });
    }
  }

  function cancelHeader() {
    editingHeader = false;
  }

  // Inline search bar + anchored SearchDropdown (#2)
  let searchQuery = $state('');
  let searchOpen = $state(false);
  let searchActiveIndex = $state(0);
  let searchInputEl: HTMLInputElement | undefined = $state();
  let searchWrapEl: HTMLDivElement | undefined = $state();
  let dropdownRef: SearchDropdown | undefined = $state();
  let viewDropdownRef: Dropdown | undefined = $state();

  export function focusSearch() {
    searchOpen = true;
    requestAnimationFrame(() => {
      searchInputEl?.focus();
      searchInputEl?.select();
    });
  }

  export function closeMenus() {
    searchOpen = false;
    editingHeader = false;
    viewDropdownRef?.close();
  }

  onMount(() => {
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node;
      if (searchOpen && searchWrapEl && !searchWrapEl.contains(target)) {
        searchOpen = false;
      }
    };
    window.addEventListener('pointerdown', onPointerDown, true);
    return () => window.removeEventListener('pointerdown', onPointerDown, true);
  });

  const periodTitle = $derived.by(() => {
    const anchor = appStore.selectedDate;
    const months = d.months.long;
    const shortMonths = d.months.short;
    if (appStore.currentView === 'day') {
      return `${anchor.getDate()} ${months[anchor.getMonth()]} ${anchor.getFullYear()}`;
    }
    if (appStore.currentView === 'week') {
      const days = getWeekDates(anchor, appStore.settings.weekStartsOn);
      const first = days[0];
      const last = days[6];
      if (first.getMonth() === last.getMonth()) {
        return `${months[first.getMonth()]} ${first.getFullYear()}`;
      }
      if (first.getFullYear() === last.getFullYear()) {
        return `${shortMonths[first.getMonth()]} – ${shortMonths[last.getMonth()]} ${first.getFullYear()}`;
      }
      return `${shortMonths[first.getMonth()]} ${first.getFullYear()} – ${shortMonths[last.getMonth()]} ${last.getFullYear()}`;
    }
    return `${months[anchor.getMonth()]} ${anchor.getFullYear()}`;
  });

  const viewDropdownOptions = $derived<DropdownOption[]>([
    { value: 'day', label: d.topbar.viewDay, hint: 'D' },
    { value: 'week', label: d.topbar.viewWeek, hint: 'W' },
    { value: 'month', label: d.topbar.viewMonth, hint: 'M' },
    { value: 'agenda', label: d.topbar.viewAgenda, hint: 'A' },
  ]);

  function toggleDensity() {
    const next = appStore.settings.density === 'comfortable' ? 'compact' : 'comfortable';
    void appStore.updateSettings({ density: next });
  }

  function handleSearchKeyDown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      searchOpen = false;
      searchInputEl?.blur();
      return;
    }
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      searchOpen = true;
      dropdownRef?.moveSelection(1);
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      searchOpen = true;
      dropdownRef?.moveSelection(-1);
    } else if (e.key === 'Enter') {
      e.preventDefault();
      dropdownRef?.runActive();
    }
  }
</script>

<header
  class="relative z-30 flex h-[68px] min-h-[68px] shrink-0 items-center justify-between gap-1 border-b px-2.5 py-2.5 select-none sm:gap-2 sm:px-4"
  style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
>
  <!-- Left: Sidebar toggle, Editable Header Name, Today, Nav, Period Title -->
  <div class="flex min-w-0 shrink-0 items-center gap-1 sm:gap-1.5">
    <button
      type="button"
      onclick={onToggleLeftSidebar}
      title={d.topbar.toggleSidebar}
      aria-label={d.topbar.toggleSidebar}
      class="gm3-pressable gm3-hover-surface flex h-9 w-9 shrink-0 items-center justify-center rounded-full"
      style="color: var(--text-secondary);"
    >
      <Menu size={19} />
    </button>

    <div class="mr-1 hidden items-center gap-2 lg:flex">
      <span
        class="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg"
        style="background-color: var(--accent-container); color: var(--on-accent-container);"
      >
        <Calendar size={17} />
      </span>

      {#if editingHeader}
        <input
          bind:this={headerInputEl}
          bind:value={headerDraft}
          maxlength={32}
          onblur={saveHeader}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault();
              saveHeader();
            } else if (e.key === 'Escape') {
              e.preventDefault();
              cancelHeader();
            }
          }}
          aria-label={d.settings.headerName}
          class="h-8 w-36 rounded-md border px-2 text-[15px] font-semibold outline-none"
          style="background-color: var(--bg-elevated); border-color: var(--accent); color: var(--text-primary);"
        />
      {:else}
        <button
          type="button"
          onclick={startEditHeader}
          title={d.topbar.editHeaderTitle}
          class="gm3-hover-surface max-w-[160px] truncate rounded-md px-1.5 py-0.5 text-[17px] font-semibold tracking-tight"
          style="color: var(--text-primary);"
        >
          {displayHeaderTitle}
        </button>
      {/if}
    </div>

    <button
      type="button"
      onclick={() => appStore.jumpToday()}
      title="T"
      class="gm3-pressable gm3-hover-surface instant-surface h-9 shrink-0 rounded-full border px-2.5 text-[13px] font-medium md:px-3.5"
      style="border-color: var(--border-subtle); color: var(--text-primary); background-color: var(--bg-elevated);"
    >
      {d.common.today}
    </button>

    <div class="flex items-center">
      <button
        type="button"
        onclick={() => appStore.stepPeriod(-1)}
        title={d.topbar.prevPeriod}
        aria-label={d.topbar.prevPeriod}
        class="gm3-pressable gm3-hover-surface instant-surface flex h-9 w-8 items-center justify-center rounded-full lg:w-9"
        style="color: var(--text-secondary);"
      >
        <ChevronLeft size={19} />
      </button>
      <button
        type="button"
        onclick={() => appStore.stepPeriod(1)}
        title={d.topbar.nextPeriod}
        aria-label={d.topbar.nextPeriod}
        class="gm3-pressable gm3-hover-surface instant-surface flex h-9 w-8 items-center justify-center rounded-full lg:w-9"
        style="color: var(--text-secondary);"
      >
        <ChevronRight size={19} />
      </button>
    </div>

    <h1
      class="tabular-nums max-w-[100px] truncate text-[18px] font-medium sm:max-w-[116px] sm:text-[20px] md:max-w-[140px] lg:max-w-[210px] xl:max-w-none xl:text-[21px]"
      style="color: var(--text-primary);"
    >
      {periodTitle}
    </h1>
  </div>

  <!-- Center: Full-Width Inline Search Bar + Anchored SearchDropdown -->
  <div class="min-w-[120px] flex-1 px-1 sm:px-2 lg:px-6">
    <div bind:this={searchWrapEl} class="relative w-full">
      <div
        class="flex h-10 w-full items-center gap-2 rounded-full border px-3.5"
        style="border-color: {searchOpen
          ? 'var(--accent)'
          : 'var(--border-subtle)'}; background-color: var(--bg-elevated);"
      >
        <Search size={16} class="shrink-0" style="color: var(--text-muted);" />
        <input
          bind:this={searchInputEl}
          bind:value={searchQuery}
          type="text"
          onfocus={() => (searchOpen = true)}
          oninput={() => {
            searchOpen = true;
            searchActiveIndex = 0;
          }}
          onkeydown={handleSearchKeyDown}
          placeholder={d.common.search}
          aria-label={d.topbar.searchShortcut}
          class="min-w-0 flex-1 bg-transparent text-[13px] outline-none"
          style="color: var(--text-primary);"
        />
        {#if searchQuery}
          <button
            type="button"
            onclick={() => {
              searchQuery = '';
              searchInputEl?.focus();
            }}
            aria-label={d.common.close}
            class="flex h-5 w-5 shrink-0 items-center justify-center rounded-full"
            style="color: var(--text-muted);"
          >
            <X size={13} />
          </button>
        {:else}
          <kbd
            class="hidden rounded px-1.5 py-0.5 text-[10px] font-medium lg:inline"
            style="background-color: var(--bg-surface); color: var(--text-muted);"
          >
            Ctrl+K
          </kbd>
        {/if}
      </div>

      {#if searchOpen}
        <SearchDropdown
          bind:this={dropdownRef}
          query={searchQuery}
          activeIndex={searchActiveIndex}
          onChangeActiveIndex={(idx) => (searchActiveIndex = idx)}
          onClose={() => {
            searchOpen = false;
            searchInputEl?.blur();
          }}
          {onSelectEvent}
          {onCreateEvent}
          {onOpenSettings}
        />
      {/if}
    </div>
  </div>

  <!-- Right: Conflict/Sync, View Dropdown, Density, Tasks, Settings -->
  <div class="flex shrink-0 items-center gap-1 lg:gap-1.5">
    <!-- Open Conflicts Badge -->
    {#if appStore.openConflicts.length > 0}
      <button
        type="button"
        onclick={onOpenSettings}
        title={fmt(d.topbar.openConflicts, { n: appStore.openConflicts.length })}
        class="gm3-pressable tabular-nums flex h-9 items-center gap-1 rounded-full border px-2 text-[12px] font-medium xl:gap-1.5 xl:px-2.5"
        style="background-color: var(--warning-bg); border-color: var(--warning-border); color: var(--warning);"
      >
        <AlertTriangle size={14} />
        <span class="hidden xl:inline">
          {fmt(d.topbar.openConflicts, { n: appStore.openConflicts.length })}
        </span>
        <span class="xl:hidden">{appStore.openConflicts.length}</span>
      </button>
    {/if}

    <!-- Sync Status Button -->
    <button
      type="button"
      onclick={() => appStore.syncNow()}
      title={appStore.sync.state === 'syncing'
        ? d.topbar.syncSyncing
        : appStore.sync.state === 'error'
          ? appStore.sync.lastError
            ? `${d.topbar.syncError}: ${appStore.sync.lastError}`
            : d.topbar.syncError
          : appStore.sync.state === 'offline'
            ? d.topbar.syncOffline
            : appStore.isSynced
              ? d.topbar.syncIdle
              : d.topbar.syncNow}
      aria-label={d.topbar.syncNow}
      class="gm3-pressable gm3-hover-surface flex h-9 min-w-8 items-center justify-center gap-1 rounded-full px-1.5 text-[12px] sm:min-w-9 sm:px-2"
      style="color: {appStore.sync.state === 'error'
        ? 'var(--danger)'
        : appStore.sync.state === 'offline'
          ? 'var(--warning)'
          : appStore.sync.state === 'syncing'
            ? 'var(--text-muted)'
            : appStore.isSynced
              ? 'var(--success)'
              : 'var(--text-secondary)'};"
    >
      {#if appStore.sync.state === 'offline'}
        <WifiOff size={16} />
      {:else if appStore.sync.state === 'error'}
        <AlertTriangle size={16} />
      {:else if appStore.sync.state === 'syncing'}
        <RefreshCw
          size={16}
          class={appStore.settings.animationMode !== 'off' ? 'gm3-sync-spin' : ''}
        />
      {:else if appStore.isSynced}
        <CheckCircle2 size={16} />
      {:else}
        <RefreshCw size={16} />
      {/if}
      {#if appStore.sync.pendingQueueCount > 0}
        <span
          class="tabular-nums rounded-full px-1.5 py-0.2 text-[11px] font-medium"
          style="background-color: var(--accent-container); color: var(--on-accent-container);"
        >
          {appStore.sync.pendingQueueCount}
        </span>
      {/if}
    </button>

    <!-- Unified Antigravity View Switcher Dropdown (#1) -->
    <Dropdown
      bind:this={viewDropdownRef}
      pillTrigger={true}
      align="right"
      menuWidth="176px"
      triggerClass="px-2.5 sm:px-3"
      ariaLabel={d.topbar.viewMenuLabel}
      value={appStore.currentView}
      options={viewDropdownOptions}
      onChange={(v) => appStore.setView(v as CalendarView)}
    />

    <!-- Density Toggle -->
    <button
      type="button"
      onclick={toggleDensity}
      title={`${d.topbar.densityLabel}: ${appStore.settings.density === 'compact' ? d.topbar.densityCompact : d.topbar.densityComfortable}`}
      class="gm3-pressable gm3-hover-surface hidden h-9 items-center gap-1.5 rounded-full border px-2.5 text-[12px] lg:flex xl:px-3"
      style="border-color: var(--border-subtle); color: var(--text-secondary); background-color: var(--bg-elevated);"
    >
      <Rows3 size={14} />
      <span class="hidden xl:inline">
        {appStore.settings.density === 'compact'
          ? d.topbar.densityCompact
          : d.topbar.densityComfortable}
      </span>
    </button>

    <!-- Tasks Rail Toggle -->
    <button
      type="button"
      onclick={onToggleTasks}
      title={d.topbar.tasksToggle}
      aria-label={d.topbar.tasksToggle}
      aria-pressed={appStore.settings.rightSidebarOpen}
      class="gm3-pressable flex h-9 w-9 items-center justify-center rounded-full"
      style={appStore.settings.rightSidebarOpen
        ? 'background-color: var(--accent-container); color: var(--on-accent-container);'
        : 'color: var(--text-secondary);'}
    >
      <ListTodo size={18} />
    </button>

    <!-- Settings Gear -->
    <button
      type="button"
      onclick={onOpenSettings}
      title={d.topbar.settings}
      aria-label={d.topbar.settings}
      class="gm3-pressable gm3-hover-surface flex h-9 w-9 items-center justify-center rounded-full"
      style="color: var(--text-secondary);"
    >
      <Settings size={18} />
    </button>
  </div>
</header>
