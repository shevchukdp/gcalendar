<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { Bell, Check, Download, Lock, Pencil, Trash2, Upload } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { i18n } from '../lib/i18n.svelte';
  import {
    GOOGLE_CALENDAR_COLORS,
    getContrastForeground,
    resolveCalendarPalette,
    type GoogleCalendarColor,
  } from '../lib/colors';
  import type { CalendarRecord } from '../lib/types';

  interface Props {
    calendar: CalendarRecord;
    x: number;
    y: number;
    onClose: () => void;
    onEdit: (cal: CalendarRecord) => void;
    onReminders: (cal: CalendarRecord) => void;
    onDelete: (cal: CalendarRecord) => void;
    onImportIcs: () => void;
    onExportIcs: () => void;
  }

  let {
    calendar,
    x,
    y,
    onClose,
    onEdit,
    onReminders,
    onDelete,
    onImportIcs,
    onExportIcs,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const MARGIN = 8;

  let menuEl: HTMLDivElement | undefined = $state();
  let menuWidth = $state(236);
  let menuHeight = $state(312);

  const clampedPos = $derived.by(() => {
    const vw = typeof window !== 'undefined' ? window.innerWidth : 1200;
    const vh = typeof window !== 'undefined' ? window.innerHeight : 780;
    const maxX = Math.max(MARGIN, vw - menuWidth - MARGIN);
    const maxY = Math.max(MARGIN, vh - menuHeight - MARGIN);
    const clampedX = Math.round(Math.min(Math.max(MARGIN, x), maxX));
    const clampedY = Math.round(Math.min(Math.max(MARGIN, y), maxY));
    const originX = clampedX < x ? 'right' : 'left';
    const originY = clampedY < y ? 'bottom' : 'top';
    return {
      x: clampedX,
      y: clampedY,
      transformOrigin: `${originY} ${originX}`,
    };
  });

  const calPalette = $derived(
    resolveCalendarPalette(calendar.colorId, calendar.backgroundColor, appStore.isDark),
  );
  const isOwner = $derived(calendar.accessRole === 'owner');
  const activeHexUpper = $derived(calendar.backgroundColor.trim().toUpperCase());

  function isSwatchActive(color: GoogleCalendarColor): boolean {
    if (calendar.colorId) return calendar.colorId === color.id;
    return activeHexUpper === color.hex;
  }

  function handleEdit() {
    const target = calendar;
    const closeFn = onClose;
    const editFn = onEdit;
    closeFn();
    editFn(target);
  }

  function handleReminders() {
    const target = calendar;
    const closeFn = onClose;
    const remFn = onReminders;
    closeFn();
    remFn(target);
  }

  function handleImportIcs() {
    const closeFn = onClose;
    const fn = onImportIcs;
    closeFn();
    fn();
  }

  function handleExportIcs() {
    const closeFn = onClose;
    const fn = onExportIcs;
    closeFn();
    fn();
  }

  function handleDelete() {
    if (calendar.isPrimary) return;
    const target = calendar;
    const closeFn = onClose;
    const delFn = onDelete;
    closeFn();
    delFn(target);
  }

  function handleSelectColor(color: GoogleCalendarColor) {
    const calId = calendar.id;
    const closeFn = onClose;
    closeFn();
    void appStore.updateCalendar({
      calendarId: calId,
      colorId: color.id,
      backgroundColor: color.hex,
      foregroundColor: getContrastForeground(color.hex, '#FFFFFF', '#1D1D1D'),
    });
  }

  onMount(() => {
    void tick().then(() => {
      if (menuEl) {
        menuWidth = menuEl.offsetWidth || 236;
        menuHeight = menuEl.offsetHeight || 312;
      }
    });

    const onPointerDown = (e: PointerEvent) => {
      if (menuEl && !menuEl.contains(e.target as Node)) {
        onClose();
      }
    };
    const onScrollOrResize = () => onClose();
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };

    window.addEventListener('pointerdown', onPointerDown, true);
    window.addEventListener('scroll', onScrollOrResize, true);
    window.addEventListener('resize', onScrollOrResize);
    window.addEventListener('keydown', onKeyDown);

    return () => {
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('scroll', onScrollOrResize, true);
      window.removeEventListener('resize', onScrollOrResize);
      window.removeEventListener('keydown', onKeyDown);
    };
  });
</script>

<div
  bind:this={menuEl}
  data-calendar-context-menu
  role="menu"
  aria-label={calendar.summary}
  class="gm3-context-menu fixed z-50 w-[236px] rounded-xl border p-1.5 select-none"
  style="
    left: {clampedPos.x}px;
    top: {clampedPos.y}px;
    --transform-origin: {clampedPos.transformOrigin};
    background-color: var(--bg-elevated);
    border-color: var(--border-subtle);
    box-shadow: var(--shadow-lg);
  "
>
  <!-- Calendar header summary -->
  <div
    class="mb-1 flex items-center gap-2 border-b px-2.5 py-1.5"
    style="border-color: var(--border-grid);"
  >
    <span
      class="h-2.5 w-2.5 shrink-0 rounded-full"
      style="background-color: {calPalette.solidBg};"
    ></span>
    <span class="min-w-0 flex-1 truncate text-[12px] font-semibold" style="color: var(--text-primary);">
      {calendar.summary}
    </span>
    {#if calendar.isPrimary}
      <span
        class="shrink-0 rounded px-1.5 py-0.2 text-[10px] font-medium"
        style="background-color: var(--bg-surface-hover); color: var(--text-muted);"
      >
        {d.sidebar.primaryBadge}
      </span>
    {/if}
  </div>

  <!-- Rename / Edit info -->
  <button
    type="button"
    role="menuitem"
    onclick={handleEdit}
    class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-[13px] font-medium"
    style="color: var(--text-primary);"
  >
    <Pencil size={14} style="color: var(--text-secondary);" />
    <span>{d.calendars.menuEditInfo}</span>
  </button>

  <!-- Default reminders -->
  <button
    type="button"
    role="menuitem"
    onclick={handleReminders}
    class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-[13px] font-medium"
    style="color: var(--text-primary);"
  >
    <Bell size={14} style="color: var(--text-secondary);" />
    <span>{d.calendars.menuReminders}</span>
  </button>

  <!-- ICS import -->
  <button
    type="button"
    role="menuitem"
    onclick={handleImportIcs}
    class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-[13px] font-medium"
    style="color: var(--text-primary);"
  >
    <Upload size={14} style="color: var(--text-secondary);" />
    <span>{d.ics.import}</span>
  </button>

  <!-- ICS export current range -->
  <button
    type="button"
    role="menuitem"
    onclick={handleExportIcs}
    class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-lg px-2.5 py-1.5 text-left text-[13px] font-medium"
    style="color: var(--text-primary);"
  >
    <Download size={14} style="color: var(--text-secondary);" />
    <span>{d.ics.exportRange}</span>
  </button>

  <!-- 24-Color Google Calendar Swatch Grid (6x4) -->
  <div class="my-1.5 border-y px-2 py-2" style="border-color: var(--border-grid);">
    <div class="mb-1.5 text-[11px] font-semibold" style="color: var(--text-muted);">
      {d.calendars.menuColor}
    </div>
    <div class="grid grid-cols-6 gap-1.5">
      {#each GOOGLE_CALENDAR_COLORS as color (color.id)}
        {@const active = isSwatchActive(color)}
        {@const label = i18n.lang === 'en' ? color.nameEn : color.nameId}
        <button
          type="button"
          onclick={() => handleSelectColor(color)}
          title={label}
          aria-label={label}
          aria-pressed={active}
          class="gm3-pressable mx-auto flex h-6 w-6 items-center justify-center rounded-full border"
          style="
            background-color: {color.hex};
            border-color: rgba(128, 128, 128, 0.28);
            color: {getContrastForeground(color.hex)};
            {active ? 'box-shadow: 0 0 0 2px var(--bg-elevated), 0 0 0 3.5px var(--accent);' : ''}
          "
        >
          {#if active}
            <Check size={12} strokeWidth={3} />
          {/if}
        </button>
      {/each}
    </div>
  </div>

  <!-- Delete / Unsubscribe (disabled + lock tooltip for Primary) -->
  <div title={calendar.isPrimary ? d.calendars.primaryDeleteLocked : undefined}>
    <button
      type="button"
      role="menuitem"
      disabled={calendar.isPrimary}
      aria-label={calendar.isPrimary
        ? `${d.calendars.menuDelete} — ${d.calendars.primaryDeleteLocked}`
        : isOwner
          ? d.calendars.menuDelete
          : d.calendars.menuUnsubscribe}
      onclick={handleDelete}
      class="gm3-hover-surface flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-[13px] font-medium disabled:cursor-not-allowed disabled:opacity-45"
      style="color: var(--danger);"
    >
      <span class="flex items-center gap-2.5">
        <Trash2 size={14} />
        <span>{isOwner ? d.calendars.menuDelete : d.calendars.menuUnsubscribe}</span>
      </span>
      {#if calendar.isPrimary}
        <Lock size={12} style="color: var(--text-muted);" />
      {/if}
    </button>
  </div>
</div>
