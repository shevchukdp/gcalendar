<script module lang="ts">
  import type {
    AttendeeInput,
    EventTransparency,
    EventVisibility,
    ReminderRule,
    SendUpdates,
  } from '../lib/types';

  export interface EventEditorDraft {
    calendarId: string;
    summary: string;
    isAllDay: boolean;
    startDate: string;
    startTime: string;
    endDate: string;
    endTime: string;
    rrule: string | null;
    location: string;
    description: string;
    colorId: string | null;
    transparency: EventTransparency;
    visibility: EventVisibility;
    useDefaultReminders: boolean;
    remindersOverrides: ReminderRule[];
    attendees: AttendeeInput[];
    createMeet: boolean;
    sendUpdates: SendUpdates;
  }
</script>

<script lang="ts">
  import { onDestroy, onMount, untrack } from 'svelte';
  import {
    AlignLeft,
    Bell,
    Briefcase,
    Calendar,
    Check,
    ChevronDown,
    Clock,
    Eye,
    GripHorizontal,
    Mail,
    MapPin,
    Palette,
    Plus,
    Users,
    Video,
    X,
  } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import {
    GOOGLE_EVENT_COLORS,
    getGoogleColorById,
    resolveCalendarPalette,
    resolveEventPalette,
  } from '../lib/colors';
  import {
    addDaysYmd,
    fmt,
    formatFullDate,
    formatTimeStr,
    i18n,
    pad2,
    parseYmd,
    toLocalYmd,
    toUtcRfc3339,
  } from '../lib/i18n.svelte';
  import { formatReminderText } from '../lib/reminders';
  import { formatRruleDescription } from '../lib/rrule';
  import Dropdown, { type DropdownOption } from './Dropdown.svelte';
  import ReminderEditor from './ReminderEditor.svelte';
  import RruleBuilder from './RruleBuilder.svelte';
  import type { EventInstance } from '../lib/types';

  interface Props {
    initialStart: Date;
    initialEnd: Date;
    initialAllDay?: boolean;
    anchorRect: DOMRect | null;
    onDraftChange?: (
      slot: {
        start: Date;
        end: Date;
        summary: string;
        colorHex: string;
      } | null,
    ) => void;
    onClose: () => void;
    onSaved: (ev: EventInstance) => void;
    onTaskSaved?: () => void;
    onMoreOptions: (draft: EventEditorDraft) => void;
  }

  let {
    initialStart,
    initialEnd,
    initialAllDay = false,
    anchorRect,
    onDraftChange,
    onClose,
    onSaved,
    onTaskSaved,
    onMoreOptions,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const isOffline = $derived(appStore.sync.state === 'offline');

  // Shared title + active tab
  let activeTab = $state<'event' | 'task'>('event');
  let summary = $state('');
  let titleInputEl: HTMLInputElement | undefined = $state();
  let locationInputEl: HTMLInputElement | undefined = $state();
  let descInputEl: HTMLTextAreaElement | undefined = $state();
  let guestInputEl: HTMLInputElement | undefined = $state();

  // Event draft state initialized once from opening slot
  const initStartSnapshot = untrack(() => initialStart);
  const initEndSnapshot = untrack(() => initialEnd);
  const initAllDaySnapshot = untrack(() => initialAllDay);

  let calendarId = $state(
    untrack(() => appStore.primaryCalendar?.id ?? appStore.calendars[0]?.id ?? ''),
  );
  let isAllDay = $state(initAllDaySnapshot);
  let startDate = $state(toLocalYmd(initStartSnapshot));
  let startTime = $state(
    `${pad2(initStartSnapshot.getHours())}:${pad2(initStartSnapshot.getMinutes())}`,
  );
  let endDate = $state(
    initAllDaySnapshot ? toLocalYmd(initStartSnapshot) : toLocalYmd(initEndSnapshot),
  );
  let endTime = $state(
    initAllDaySnapshot &&
      initEndSnapshot.getHours() === 0 &&
      initEndSnapshot.getMinutes() === 0
      ? '10:00'
      : `${pad2(initEndSnapshot.getHours())}:${pad2(initEndSnapshot.getMinutes())}`,
  );
  let rrule = $state<string | null>(null);
  let location = $state('');
  let description = $state('');
  let colorId = $state<string | null>(null);
  let transparency = $state<EventTransparency>('opaque');
  let visibility = $state<EventVisibility>('default');
  let useDefaultReminders = $state(true);
  let remindersOverrides = $state<ReminderRule[]>([]);
  let attendees = $state<AttendeeInput[]>([]);
  let attendeeInput = $state('');
  let createMeet = $state(false);
  let sendUpdates = $state<SendUpdates>('all');

  // Task tab state
  let taskDueDate = $state(toLocalYmd(initStartSnapshot));
  let taskNotes = $state('');
  let taskListId = $state(
    untrack(() => appStore.activeTaskListId ?? appStore.taskLists[0]?.id ?? ''),
  );

  // Collapsed-by-default sections (exact Google Calendar quick-create feel)
  let scheduleExpanded = $state(false);
  let guestsExpanded = $state(false);
  let locationExpanded = $state(false);
  let descExpanded = $state(false);
  let settingsExpanded = $state(false);

  let formError = $state<string | null>(null);
  let saving = $state(false);

  // Floating position & drag state (positioned via left/top for reduced-motion & @starting-style compatibility)
  const POPOVER_W = 448;
  const EST_H = 440;
  const MARGIN = 12;

  let viewportW = $state(typeof window !== 'undefined' ? window.innerWidth : 1200);
  let viewportH = $state(typeof window !== 'undefined' ? window.innerHeight : 780);
  let dragPos = $state<{ x: number; y: number } | null>(null);
  let isDragging = $state(false);
  let dragCleanup: (() => void) | null = null;
  let popoverEl: HTMLDivElement | undefined = $state();
  let scrollBodyEl: HTMLDivElement | undefined = $state();
  let bodyInnerEl: HTMLDivElement | undefined = $state();
  let desiredHeight = $state(EST_H);

  const anchoredPos = $derived.by(() => {
    const effW = Math.min(POPOVER_W, viewportW - MARGIN * 2);
    const maxX = Math.max(MARGIN, viewportW - effW - MARGIN);
    const capH = Math.max(280, Math.min(680, Math.floor(viewportH * 0.88), viewportH - 16 - MARGIN));
    const neededH = Math.min(desiredHeight, capH);

    if (!anchorRect) {
      return {
        x: Math.round(Math.min(maxX, Math.max(MARGIN, (viewportW - effW) / 2))),
        y: Math.round(Math.max(16, Math.min(84, viewportH - MARGIN - neededH))),
        origin: 'top center',
      };
    }

    let x = anchorRect.right + 12;
    let originX = 'left';
    if (x + effW > viewportW - MARGIN) {
      x = anchorRect.left - effW - 12;
      originX = 'right';
    }
    if (x < MARGIN) {
      x = Math.min(maxX, Math.max(MARGIN, anchorRect.left));
      originX = 'top';
    }
    const idealY = Math.max(16, anchorRect.top - 16);
    const y = Math.max(16, Math.min(idealY, viewportH - MARGIN - neededH));
    return {
      x: Math.round(x),
      y: Math.round(y),
      origin: `top ${originX === 'right' ? 'right' : originX === 'left' ? 'left' : 'center'}`,
    };
  });

  const posX = $derived(
    dragPos
      ? Math.max(MARGIN, Math.min(dragPos.x, viewportW - Math.min(POPOVER_W, viewportW - MARGIN * 2) - MARGIN))
      : anchoredPos.x,
  );
  const posY = $derived(
    dragPos ? Math.max(16, Math.min(dragPos.y, viewportH - 64)) : anchoredPos.y,
  );
  const dynamicMaxHeight = $derived(
    Math.max(280, Math.min(680, Math.floor(viewportH * 0.88), viewportH - posY - MARGIN)),
  );

  onMount(() => {
    requestAnimationFrame(() => titleInputEl?.focus());
    const onResize = () => {
      viewportW = window.innerWidth;
      viewportH = window.innerHeight;
    };
    window.addEventListener('resize', onResize);

    const measureDesired = () => {
      if (!popoverEl || !scrollBodyEl || !bodyInnerEl) return;
      const chromeH = Math.max(0, popoverEl.offsetHeight - scrollBodyEl.clientHeight);
      const innerH = bodyInnerEl.offsetHeight + 12;
      desiredHeight = Math.max(280, Math.ceil(chromeH + innerH));
    };

    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(measureDesired);
      if (popoverEl) ro.observe(popoverEl);
      if (bodyInnerEl) ro.observe(bodyInnerEl);
    }
    requestAnimationFrame(measureDesired);

    return () => {
      ro?.disconnect();
      window.removeEventListener('resize', onResize);
    };
  });

  onDestroy(() => {
    dragCleanup?.();
    dragCleanup = null;
  });

  function startPopoverDrag(e: PointerEvent) {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest('button')) return;
    e.preventDefault();

    const rect = popoverEl?.getBoundingClientRect();
    const startMouseX = e.clientX;
    const startMouseY = e.clientY;
    const baseX = rect ? rect.left : posX;
    const baseY = rect ? rect.top : posY;
    isDragging = true;

    const onMove = (moveEv: PointerEvent) => {
      const dx = moveEv.clientX - startMouseX;
      const dy = moveEv.clientY - startMouseY;
      dragPos = { x: baseX + dx, y: baseY + dy };
    };

    const cleanup = () => {
      isDragging = false;
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
      dragCleanup = null;
    };

    const onUp = () => cleanup();

    dragCleanup?.();
    dragCleanup = cleanup;
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    window.addEventListener('pointercancel', onUp);
  }

  // Keep default calendarId / taskListId populated if store finishes bootstrapping
  $effect(() => {
    if (!calendarId && (appStore.primaryCalendar?.id || appStore.calendars[0]?.id)) {
      calendarId = appStore.primaryCalendar?.id ?? appStore.calendars[0]?.id ?? '';
    }
    if (!taskListId && (appStore.activeTaskListId || appStore.taskLists[0]?.id)) {
      taskListId = appStore.activeTaskListId ?? appStore.taskLists[0]?.id ?? '';
    }
  });

  const selectedCalendar = $derived(
    appStore.calendars.find((c) => c.id === calendarId) ?? appStore.primaryCalendar,
  );

  const selectedCalendarHex = $derived(
    selectedCalendar
      ? resolveCalendarPalette(selectedCalendar.colorId, selectedCalendar.backgroundColor, appStore.isDark)
          .solidBg
      : '#4986E7',
  );

  const activeColorHex = $derived(
    colorId
      ? resolveEventPalette(colorId, getGoogleColorById(colorId)?.hex ?? selectedCalendarHex, appStore.isDark)
          .solidBg
      : selectedCalendarHex,
  );

  const anchorDate = $derived(startDate ? parseYmd(startDate) : new Date());

  const inheritedCalendarRules = $derived(
    selectedCalendar
      ? isAllDay
        ? selectedCalendar.allDayDefaultReminders
        : selectedCalendar.defaultReminders
      : [],
  );

  const effectivePreviewRules = $derived(
    useDefaultReminders ? inheritedCalendarRules : remindersOverrides,
  );

  const remindersSummaryText = $derived.by(() => {
    const n = effectivePreviewRules.length;
    if (n === 0) return d.editor.silentShort;
    if (n === 1) return d.editor.notificationSingle;
    return fmt(d.editor.notificationsCount, { n });
  });

  const availabilityLabel = $derived(
    transparency === 'transparent' ? d.editor.availabilityFree : d.editor.availabilityBusy,
  );

  const visibilityLabel = $derived(
    visibility === 'public'
      ? d.editor.visibilityPublic
      : visibility === 'private'
        ? d.editor.visibilityPrivate
        : d.editor.visibilityDefault,
  );

  const scheduleSummaryText = $derived.by(() => {
    if (!startDate) return '';
    const sDate = parseYmd(startDate);
    const eDate = parseYmd(endDate || startDate);
    if (isAllDay) {
      if (endDate <= startDate) {
        return `${formatFullDate(sDate, i18n.lang)} · ${d.common.allDay}`;
      }
      return `${formatFullDate(sDate, i18n.lang)} – ${formatFullDate(eDate, i18n.lang)} · ${d.common.allDay}`;
    }
    const [sh, sm] = startTime.split(':').map(Number);
    const [eh, em] = endTime.split(':').map(Number);
    const sObj = new Date(sDate);
    sObj.setHours(sh || 0, sm || 0, 0, 0);
    const eObj = new Date(eDate);
    eObj.setHours(eh || 0, em || 0, 0, 0);
    const tStr = `${formatTimeStr(sObj, appStore.settings.timeFormat)} – ${formatTimeStr(
      eObj,
      appStore.settings.timeFormat,
    )}`;
    return endDate !== startDate
      ? `${formatFullDate(sDate, i18n.lang)} – ${formatFullDate(eDate, i18n.lang)} · ${tStr}`
      : `${formatFullDate(sDate, i18n.lang)} · ${tStr}`;
  });

  // Live visual draft sync back to DayWeekGrid
  $effect(() => {
    const curTab = activeTab;
    const curSummary = summary;
    const curAllDay = isAllDay;
    const curStartDate = startDate;
    const curStartTime = startTime;
    const curEndDate = endDate;
    const curEndTime = endTime;
    const curHex = activeColorHex;

    if (curTab !== 'event' || curAllDay || !curStartDate) {
      untrack(() => {
        onDraftChange?.(null);
      });
      return;
    }
    const s = parseYmd(curStartDate);
    let e: Date;
    if (curAllDay) {
      e = parseYmd(addDaysYmd(curEndDate || curStartDate, 1));
    } else {
      const [sh, sm] = curStartTime.split(':').map(Number);
      const [eh, em] = curEndTime.split(':').map(Number);
      s.setHours(sh || 0, sm || 0, 0, 0);
      e = parseYmd(curEndDate || curStartDate);
      e.setHours(eh || 0, em || 0, 0, 0);
      if (e <= s) e = new Date(s.getTime() + 1800_000);
    }

    untrack(() => {
      onDraftChange?.({
        start: s,
        end: e,
        summary: curSummary.trim(),
        colorHex: curHex,
      });
    });
  });

  const calendarOptions = $derived<DropdownOption[]>(
    appStore.calendars.map((c) => ({
      value: c.id,
      label: c.summary,
      dotColor: resolveCalendarPalette(c.colorId, c.backgroundColor, appStore.isDark).solidBg,
    })),
  );

  const colorOptions = $derived<DropdownOption[]>([
    {
      value: '__calendar__',
      label: d.editor.calendarColorDefault,
      dotColor: selectedCalendarHex,
    },
    ...GOOGLE_EVENT_COLORS.map((c) => ({
      value: c.id,
      label: i18n.lang === 'en' ? c.nameEn : c.nameId,
      dotColor: c.hex,
    })),
  ]);

  const availabilityOptions = $derived<DropdownOption[]>([
    { value: 'opaque', label: d.editor.availabilityBusy },
    { value: 'transparent', label: d.editor.availabilityFree },
  ]);

  const visibilityOptions = $derived<DropdownOption[]>([
    { value: 'default', label: d.editor.visibilityDefault },
    { value: 'public', label: d.editor.visibilityPublic },
    { value: 'private', label: d.editor.visibilityPrivate },
  ]);

  const sendUpdatesOptions = $derived<DropdownOption[]>([
    { value: 'all', label: d.editor.sendUpdatesAll },
    { value: 'externalOnly', label: d.editor.sendUpdatesExternal },
    { value: 'none', label: d.editor.sendUpdatesNone },
  ]);

  const taskListOptions = $derived<DropdownOption[]>(
    appStore.taskLists.map((tl) => ({ value: tl.id, label: tl.title })),
  );

  function addAttendeeEmail() {
    const raw = attendeeInput.trim();
    if (!raw || !raw.includes('@')) return;
    if (attendees.some((a) => a.email.toLowerCase() === raw.toLowerCase())) {
      attendeeInput = '';
      return;
    }
    attendees = [...attendees, { email: raw, optional: false }];
    attendeeInput = '';
  }

  function removeAttendee(email: string) {
    attendees = attendees.filter((a) => a.email !== email);
  }

  function buildUtcRange(): { startAt: string; endAt: string } | null {
    if (isAllDay) {
      if (!startDate || !endDate || endDate < startDate) return null;
      return {
        startAt: startDate,
        endAt: addDaysYmd(endDate, 1),
      };
    }
    const [sh, sm] = startTime.split(':').map(Number);
    const [eh, em] = endTime.split(':').map(Number);
    const s = parseYmd(startDate);
    s.setHours(sh || 0, sm || 0, 0, 0);
    const e = parseYmd(endDate);
    e.setHours(eh || 0, em || 0, 0, 0);
    if (e <= s) return null;
    return {
      startAt: toUtcRfc3339(s),
      endAt: toUtcRfc3339(e),
    };
  }

  function toEditorDraft(): EventEditorDraft {
    return {
      calendarId,
      summary,
      isAllDay,
      startDate,
      startTime,
      endDate,
      endTime,
      rrule,
      location,
      description,
      colorId,
      transparency,
      visibility,
      useDefaultReminders,
      remindersOverrides: [...remindersOverrides],
      attendees: attendees.map((a) => ({ ...a })),
      createMeet,
      sendUpdates,
    };
  }

  async function handleSave(e: SubmitEvent) {
    e.preventDefault();
    formError = null;
    if (!summary.trim()) {
      formError = d.editor.validationSummaryRequired;
      titleInputEl?.focus();
      return;
    }

    if (activeTab === 'task') {
      const targetList = taskListId || appStore.activeTaskListId || appStore.taskLists[0]?.id;
      if (!targetList) return;
      saving = true;
      try {
        const created = await appStore.createTask({
          taskListId: targetList,
          title: summary.trim(),
          notes: taskNotes.trim() || undefined,
          dueDate: taskDueDate || null,
        });
        if (created) {
          if (onTaskSaved) onTaskSaved();
          else onClose();
        }
      } finally {
        saving = false;
      }
      return;
    }

    const range = buildUtcRange();
    if (!range) {
      formError = d.editor.validationDateOrder;
      scheduleExpanded = true;
      return;
    }

    saving = true;
    try {
      const created = await appStore.createEvent({
        calendarId,
        summary: summary.trim(),
        description: description.trim() || undefined,
        location: location.trim() || undefined,
        startAt: range.startAt,
        endAt: range.endAt,
        startTz: appStore.localTimeZone,
        endTz: appStore.localTimeZone,
        isAllDay,
        colorId,
        rrule,
        useDefaultReminders,
        remindersOverrides: useDefaultReminders ? [] : remindersOverrides,
        attendees: attendees.length > 0 ? attendees : undefined,
        createMeet,
        sendUpdates: attendees.length > 0 ? sendUpdates : undefined,
        visibility,
        transparency,
      });
      if (created) {
        onSaved(created);
      }
    } finally {
      saving = false;
    }
  }
</script>

<div
  bind:this={popoverEl}
  data-quick-create-popover="true"
  role="dialog"
  aria-modal="false"
  aria-label={d.editor.createTitle}
  class="gm3-popover-surface fixed z-40 flex w-[448px] max-w-[calc(100vw-24px)] flex-col overflow-hidden rounded-[24px] border"
  style="
    left: {posX}px;
    top: {posY}px;
    max-height: {dynamicMaxHeight}px;
    --transform-origin: {anchoredPos.origin};
    background-color: var(--bg-elevated);
    border-color: var(--border-subtle);
    box-shadow: var(--shadow-lg);
    color: var(--text-primary);
  "
>
  <!-- Top Drag Handle Bar & Close -->
  <div
    onpointerdown={startPopoverDrag}
    role="presentation"
    class="flex shrink-0 items-center justify-between px-4 pt-2 pb-0.5 {isDragging
      ? 'cursor-grabbing'
      : 'cursor-grab'} select-none"
  >
    <span class="h-6 w-6" aria-hidden="true"></span>
    <span
      class="flex items-center justify-center rounded-full px-3 py-0.5"
      style="color: var(--text-muted);"
    >
      <GripHorizontal size={16} />
    </span>
    <button
      type="button"
      onclick={onClose}
      aria-label={d.common.close}
      class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
      style="color: var(--text-secondary);"
    >
      <X size={16} />
    </button>
  </div>

  <form onsubmit={handleSave} class="flex min-h-0 flex-1 flex-col overflow-hidden">
    <!-- Title & Event/Task Pill Tabs -->
    <div class="shrink-0 space-y-2 px-5 pb-2.5">
      <input
        bind:this={titleInputEl}
        type="text"
        bind:value={summary}
        placeholder={d.editor.summaryPlaceholder}
        class="w-full border-b-2 bg-transparent pb-1.5 text-[19px] font-medium outline-none"
        style="border-color: var(--accent); color: var(--text-primary);"
      />

      <div class="flex items-center gap-1.5" role="tablist" aria-label={d.editor.createTitle}>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'event'}
          onclick={() => {
            formError = null;
            activeTab = 'event';
          }}
          class="gm3-pressable rounded-full px-3.5 py-1 text-[12px] font-semibold"
          style={activeTab === 'event'
            ? 'background-color: var(--accent-container); color: var(--on-accent-container);'
            : 'color: var(--text-secondary);'}
        >
          {d.editor.tabEvent}
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === 'task'}
          onclick={() => {
            formError = null;
            activeTab = 'task';
          }}
          class="gm3-pressable rounded-full px-3.5 py-1 text-[12px] font-semibold"
          style={activeTab === 'task'
            ? 'background-color: var(--accent-container); color: var(--on-accent-container);'
            : 'color: var(--text-secondary);'}
        >
          {d.editor.tabTask}
        </button>
      </div>

      {#if formError}
        <div
          class="rounded-xl border px-3 py-1.5 text-[12px] font-medium"
          style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
        >
          {formError}
        </div>
      {/if}
    </div>

    <!-- Scrollable Body (scrolls strictly when expanded beyond viewport) -->
    <div bind:this={scrollBodyEl} class="min-h-0 flex-1 overflow-y-auto px-4 pb-2.5 text-[13px]">
      <div bind:this={bodyInnerEl} class="space-y-1">
      {#if activeTab === 'task'}
        <!-- Task Quick Create -->
        <div class="space-y-3 px-1 pt-1">
          <div class="flex items-center gap-2.5">
            <Clock size={16} class="shrink-0" style="color: var(--text-muted);" />
            <input
              type="date"
              aria-label={d.tasks.dueDate}
              bind:value={taskDueDate}
              class="tabular-nums h-8 flex-1 rounded-lg border px-2.5 text-[12px]"
              style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
            />
          </div>

          <div class="flex items-start gap-2.5">
            <AlignLeft size={16} class="mt-2 shrink-0" style="color: var(--text-muted);" />
            <textarea
              rows={3}
              bind:value={taskNotes}
              placeholder={d.tasks.notesPlaceholder}
              class="flex-1 rounded-lg border p-2.5 text-[12px]"
              style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
            ></textarea>
          </div>

          {#if taskListOptions.length > 0}
            <div class="flex items-center gap-2.5">
              <Calendar size={16} class="shrink-0" style="color: var(--text-muted);" />
              <div class="min-w-0 flex-1">
                <Dropdown
                  size="sm"
                  fullWidth={true}
                  ariaLabel={d.tasks.listSelector}
                  value={taskListId}
                  options={taskListOptions}
                  onChange={(v) => (taskListId = v)}
                />
              </div>
            </div>
          {/if}
        </div>
      {:else}
        <!-- Event Quick Create: Google Calendar exact field order & compact collapsed rows -->

        <!-- 1. Clock: Schedule & Recurrence -->
        <div>
          <button
            type="button"
            onclick={() => (scheduleExpanded = !scheduleExpanded)}
            aria-expanded={scheduleExpanded}
            class="gm3-hover-surface flex w-full items-start gap-3 rounded-xl px-2.5 py-1.5 text-left"
          >
            <Clock size={16} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
            <div class="min-w-0 flex-1">
              <div class="tabular-nums text-[13px] font-medium" style="color: var(--text-primary);">
                {scheduleSummaryText}
              </div>
              <div class="mt-0.5 truncate text-[11px]" style="color: var(--text-muted);">
                {appStore.localTimeZone}
                {#if rrule}
                  · {formatRruleDescription(rrule, i18n.lang, anchorDate)}
                {/if}
              </div>
            </div>
            <ChevronDown
              size={14}
              class="mt-1 shrink-0"
              style="color: var(--text-muted); transform: rotate({scheduleExpanded
                ? 180
                : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
            />
          </button>

          {#if scheduleExpanded}
            <div class="gm3-collapse-panel ml-7 space-y-2.5 px-2.5 pt-1 pb-2">
              <div class="flex flex-wrap items-center gap-1.5">
                <input
                  type="date"
                  bind:value={startDate}
                  aria-label={d.editor.startDate}
                  class="tabular-nums h-8 min-w-[126px] flex-1 rounded-lg border px-2 text-[12px]"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                />
                {#if !isAllDay}
                  <input
                    type="time"
                    bind:value={startTime}
                    aria-label={d.editor.startTime}
                    class="tabular-nums h-8 w-24 rounded-lg border px-2 text-[12px]"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  />
                {/if}
                <span class="px-0.5 text-[11px]" style="color: var(--text-muted);">
                  {d.editor.untilWord}
                </span>
                {#if !isAllDay}
                  <input
                    type="time"
                    bind:value={endTime}
                    aria-label={d.editor.endTime}
                    class="tabular-nums h-8 w-24 rounded-lg border px-2 text-[12px]"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  />
                {/if}
                <input
                  type="date"
                  bind:value={endDate}
                  aria-label={d.editor.endDate}
                  class="tabular-nums h-8 min-w-[126px] flex-1 rounded-lg border px-2 text-[12px]"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                />
              </div>

              <div class="flex flex-wrap items-center justify-between gap-2">
                <label class="flex items-center gap-2 text-[12px] font-medium" style="color: var(--text-primary);">
                  <input type="checkbox" bind:checked={isAllDay} />
                  <span>{d.common.allDay}</span>
                </label>
                <span class="text-[11px]" style="color: var(--text-muted);">
                  {appStore.localTimeZone}
                </span>
              </div>

              <RruleBuilder
                value={rrule}
                {anchorDate}
                onChange={(next) => (rrule = next)}
              />
            </div>
          {/if}
        </div>

        <!-- 2. Users: Guests -->
        <div>
          <button
            type="button"
            onclick={() => {
              guestsExpanded = !guestsExpanded;
              if (guestsExpanded) requestAnimationFrame(() => guestInputEl?.focus());
            }}
            aria-expanded={guestsExpanded}
            class="gm3-hover-surface flex w-full items-center gap-3 rounded-xl px-2.5 py-1.5 text-left"
          >
            <Users size={16} class="shrink-0" style="color: var(--text-muted);" />
            <span
              class="min-w-0 flex-1 truncate text-[13px]"
              style="color: {attendees.length > 0 ? 'var(--text-primary)' : 'var(--text-muted)'};"
            >
              {attendees.length > 0
                ? `${attendees.length} ${d.editor.guestsSection}`
                : d.editor.addGuestsPrompt}
            </span>
            <ChevronDown
              size={14}
              class="shrink-0"
              style="color: var(--text-muted); transform: rotate({guestsExpanded
                ? 180
                : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
            />
          </button>

          {#if guestsExpanded}
            <div class="gm3-collapse-panel ml-7 space-y-2 px-2.5 pt-1 pb-2">
              <div class="flex items-center gap-1.5">
                <input
                  bind:this={guestInputEl}
                  type="email"
                  bind:value={attendeeInput}
                  onkeydown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      addAttendeeEmail();
                    }
                  }}
                  placeholder={d.editor.attendeePlaceholder}
                  class="h-8 flex-1 rounded-lg border px-2.5 text-[12px]"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                />
                <button
                  type="button"
                  onclick={addAttendeeEmail}
                  aria-label={d.editor.addAttendee}
                  class="gm3-pressable gm3-hover-surface flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                >
                  <Plus size={14} />
                </button>
              </div>

              {#if attendees.length > 0}
                <div class="flex flex-wrap gap-1.5">
                  {#each attendees as att (att.email)}
                    <span
                      class="inline-flex items-center gap-1 rounded-full border px-2.5 py-0.5 text-[11px]"
                      style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                    >
                      <span>{att.displayName || att.email}</span>
                      <button
                        type="button"
                        onclick={() => removeAttendee(att.email)}
                        aria-label={d.common.delete}
                        class="rounded-full opacity-70 hover:opacity-100"
                      >
                        <X size={11} />
                      </button>
                    </span>
                  {/each}
                </div>

                <div class="flex flex-wrap items-center justify-between gap-2 pt-1">
                  <div class="flex items-center gap-2 text-[12px]" style="color: var(--text-secondary);">
                    <Mail size={13} />
                    <Dropdown
                      size="sm"
                      ariaLabel={d.editor.sendUpdates}
                      value={sendUpdates}
                      options={sendUpdatesOptions}
                      onChange={(v) => (sendUpdates = v as SendUpdates)}
                    />
                  </div>
                  {#if isOffline && sendUpdates !== 'none'}
                    <span
                      class="rounded-full px-2 py-0.5 text-[10px] font-medium"
                      style="background-color: var(--warning-bg); color: var(--warning);"
                    >
                      {d.common.pendingUntilOnline}
                    </span>
                  {/if}
                </div>
              {/if}
            </div>
          {/if}
        </div>

        <!-- 3. Video: Google Meet -->
        <div>
          <button
            type="button"
            onclick={() => (createMeet = !createMeet)}
            aria-pressed={createMeet}
            class="gm3-hover-surface flex w-full items-center justify-between gap-2.5 rounded-xl px-2.5 py-1.5 text-left"
          >
            <div class="flex min-w-0 items-center gap-3">
              <Video
                size={16}
                class="shrink-0"
                style="color: {createMeet ? 'var(--accent)' : 'var(--text-muted)'};"
              />
              <span
                class="truncate text-[13px] {createMeet ? 'font-medium' : ''}"
                style="color: {createMeet ? 'var(--text-primary)' : 'var(--text-muted)'};"
              >
                {createMeet ? d.editor.googleMeetActive : d.editor.googleMeet}
              </span>
            </div>

            <div class="flex shrink-0 items-center gap-1.5">
              {#if createMeet && isOffline}
                <span
                  class="rounded-full px-2 py-0.5 text-[10px] font-medium"
                  style="background-color: var(--warning-bg); color: var(--warning);"
                >
                  {d.common.pendingUntilOnline}
                </span>
              {/if}
              {#if createMeet}
                <span
                  class="flex h-5 w-5 items-center justify-center rounded-full"
                  style="background-color: var(--accent-container); color: var(--on-accent-container);"
                >
                  <Check size={12} />
                </span>
              {/if}
            </div>
          </button>
        </div>

        <!-- 4. MapPin: Location -->
        <div>
          <button
            type="button"
            onclick={() => {
              locationExpanded = !locationExpanded;
              if (locationExpanded) requestAnimationFrame(() => locationInputEl?.focus());
            }}
            aria-expanded={locationExpanded}
            class="gm3-hover-surface flex w-full items-center gap-3 rounded-xl px-2.5 py-1.5 text-left"
          >
            <MapPin size={16} class="shrink-0" style="color: var(--text-muted);" />
            <span
              class="min-w-0 flex-1 truncate text-[13px]"
              style="color: {location.trim() ? 'var(--text-primary)' : 'var(--text-muted)'};"
            >
              {location.trim() || d.editor.addLocationPrompt}
            </span>
          </button>

          {#if locationExpanded}
            <div class="gm3-collapse-panel ml-7 px-2.5 pt-1 pb-2">
              <input
                bind:this={locationInputEl}
                type="text"
                bind:value={location}
                placeholder={d.editor.locationPlaceholder}
                class="h-8 w-full rounded-lg border px-2.5 text-[12px]"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            </div>
          {/if}
        </div>

        <!-- 5. AlignLeft: Description -->
        <div>
          <button
            type="button"
            onclick={() => {
              descExpanded = !descExpanded;
              if (descExpanded) requestAnimationFrame(() => descInputEl?.focus());
            }}
            aria-expanded={descExpanded}
            class="gm3-hover-surface flex w-full items-center gap-3 rounded-xl px-2.5 py-1.5 text-left"
          >
            <AlignLeft size={16} class="shrink-0" style="color: var(--text-muted);" />
            <span
              class="min-w-0 flex-1 truncate text-[13px]"
              style="color: {description.trim() ? 'var(--text-primary)' : 'var(--text-muted)'};"
            >
              {description.trim() || d.editor.addDescriptionPrompt}
            </span>
          </button>

          {#if descExpanded}
            <div class="gm3-collapse-panel ml-7 px-2.5 pt-1 pb-2">
              <textarea
                bind:this={descInputEl}
                rows={3}
                bind:value={description}
                placeholder={d.editor.descriptionPlaceholder}
                class="w-full rounded-lg border p-2.5 text-[12px]"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              ></textarea>
            </div>
          {/if}
        </div>

        <!-- 6. Calendar: Calendar, Color, Availability, Visibility & Reminders (COLLAPSED BY DEFAULT) -->
        <div>
          <button
            type="button"
            onclick={() => (settingsExpanded = !settingsExpanded)}
            aria-expanded={settingsExpanded}
            class="gm3-hover-surface flex w-full items-start gap-3 rounded-xl px-2.5 py-1.5 text-left"
          >
            <Calendar size={16} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
            <div class="min-w-0 flex-1">
              <div class="flex items-center gap-2 text-[13px] font-medium" style="color: var(--text-primary);">
                <span class="truncate">{selectedCalendar?.summary ?? d.editor.calendar}</span>
                <span
                  class="h-2.5 w-2.5 shrink-0 rounded-full"
                  style="background-color: {activeColorHex};"
                ></span>
              </div>
              <div class="mt-0.5 truncate text-[11px]" style="color: var(--text-muted);">
                {availabilityLabel} · {visibilityLabel} · {remindersSummaryText}
              </div>
            </div>
            <ChevronDown
              size={14}
              class="mt-1 shrink-0"
              style="color: var(--text-muted); transform: rotate({settingsExpanded
                ? 180
                : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
            />
          </button>

          {#if settingsExpanded}
            <div class="gm3-collapse-panel ml-7 space-y-2.5 px-2.5 pt-1 pb-2">
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div class="space-y-1">
                  <span class="flex items-center gap-1 text-[11px] font-medium" style="color: var(--text-secondary);">
                    <Calendar size={12} />
                    <span>{d.editor.calendar}</span>
                  </span>
                  <Dropdown
                    size="sm"
                    fullWidth={true}
                    ariaLabel={d.editor.calendar}
                    value={calendarId}
                    leadingDotColor={selectedCalendarHex}
                    options={calendarOptions}
                    onChange={(v) => (calendarId = v)}
                  />
                </div>

                <div class="space-y-1">
                  <span class="flex items-center gap-1 text-[11px] font-medium" style="color: var(--text-secondary);">
                    <Palette size={12} />
                    <span>{d.editor.color}</span>
                  </span>
                  <Dropdown
                    size="sm"
                    fullWidth={true}
                    ariaLabel={d.editor.color}
                    value={colorId ?? '__calendar__'}
                    leadingDotColor={activeColorHex}
                    options={colorOptions}
                    onChange={(v) => (colorId = v === '__calendar__' ? null : v)}
                  />
                </div>
              </div>

              <div class="grid grid-cols-2 gap-2">
                <div class="space-y-1">
                  <span class="flex items-center gap-1 text-[11px] font-medium" style="color: var(--text-secondary);">
                    <Briefcase size={12} />
                    <span>{d.editor.availabilityBusy} / {d.editor.availabilityFree}</span>
                  </span>
                  <Dropdown
                    size="sm"
                    fullWidth={true}
                    ariaLabel={d.editor.availabilityBusy}
                    value={transparency}
                    options={availabilityOptions}
                    onChange={(v) => (transparency = v as EventTransparency)}
                  />
                </div>

                <div class="space-y-1">
                  <span class="flex items-center gap-1 text-[11px] font-medium" style="color: var(--text-secondary);">
                    <Eye size={12} />
                    <span>{d.editor.visibilityDefault}</span>
                  </span>
                  <Dropdown
                    size="sm"
                    fullWidth={true}
                    ariaLabel={d.editor.visibilityDefault}
                    value={visibility}
                    options={visibilityOptions}
                    onChange={(v) => (visibility = v as EventVisibility)}
                  />
                </div>
              </div>

              <!-- Reminders inside collapsed Calendar & Settings -->
              <div class="space-y-2 border-t pt-2" style="border-color: var(--border-grid);">
                <div class="flex items-center gap-1.5 text-[11px] font-medium" style="color: var(--text-secondary);">
                  <Bell size={12} />
                  <span>{d.reminders.sectionTitle}</span>
                </div>

                <div class="flex flex-wrap gap-3 text-[12px]">
                  <label class="flex cursor-pointer items-center gap-1.5">
                    <input
                      type="radio"
                      name="qc-reminder-mode"
                      checked={useDefaultReminders}
                      onchange={() => (useDefaultReminders = true)}
                    />
                    <span>{d.reminders.useCalendarDefault}</span>
                  </label>
                  <label class="flex cursor-pointer items-center gap-1.5">
                    <input
                      type="radio"
                      name="qc-reminder-mode"
                      checked={!useDefaultReminders}
                      onchange={() => (useDefaultReminders = false)}
                    />
                    <span>{d.reminders.customReminders}</span>
                  </label>
                </div>

                {#if useDefaultReminders}
                  <div class="text-[11px]" style="color: var(--text-muted);">
                    {#if inheritedCalendarRules.length === 0}
                      {d.reminders.calendarDefaultsEmpty}
                    {:else}
                      <ul class="space-y-0.5" style="color: var(--text-secondary);">
                        {#each inheritedCalendarRules as r, idx (`qc-inh-${idx}-${r.method}-${r.minutes}`)}
                          <li>• {formatReminderText(r, i18n.lang, { includeMethod: true })}</li>
                        {/each}
                      </ul>
                    {/if}
                  </div>
                {:else}
                  <ReminderEditor
                    rules={remindersOverrides}
                    onChange={(next) => (remindersOverrides = next)}
                    emptyHint={d.reminders.customEmptySilent}
                  />
                {/if}
              </div>
            </div>
          {/if}
        </div>
      {/if}
      </div>
    </div>

    <!-- Footer -->
    <div
      class="flex shrink-0 items-center justify-end gap-2 border-t px-5 py-3"
      style="border-color: var(--border-grid);"
    >
      {#if activeTab === 'event'}
        <button
          type="button"
          onclick={() => onMoreOptions(toEditorDraft())}
          class="gm3-pressable gm3-hover-surface rounded-full px-3.5 py-1.5 text-[13px] font-medium"
          style="color: var(--accent);"
        >
          {d.editor.moreOptions}
        </button>
      {/if}
      <button
        type="submit"
        disabled={saving}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold disabled:opacity-50"
        style="background-color: var(--accent); color: var(--on-accent);"
      >
        {saving ? d.common.loading : d.common.save}
      </button>
    </div>
  </form>
</div>
