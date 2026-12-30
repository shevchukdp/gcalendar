<script lang="ts">
  import { onMount } from 'svelte';
  import {
    AlignLeft,
    ArrowLeft,
    ArrowRight,
    Calendar,
    CheckCircle2,
    MapPin,
    Sparkles,
    Trash2,
    X,
  } from 'lucide-svelte';
  import { appStore, isTauriRuntime } from '../lib/stores/app.svelte';
  import { resolveCalendarPalette } from '../lib/colors';
  import {
    addDaysYmd,
    i18n,
    pad2,
    parseYmd,
    toLocalYmd,
    toUtcRfc3339,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import {
    applyTemplateToQuickAdd,
    durationMinutesBetweenTimes,
    templateSnapshotFromQuickAdd,
  } from '../lib/templates';
  import type { EventTemplateDto } from '../lib/types';
  import Dropdown, { type DropdownOption } from '../components/Dropdown.svelte';
  import TemplateDeleteDialog from '../components/TemplateDeleteDialog.svelte';
  import UndoToast from '../components/UndoToast.svelte';

  const d = $derived(i18n.dict);

  type QuickAddMode = 'timed' | 'allday' | 'task';
  const MODE_ORDER: QuickAddMode[] = ['timed', 'allday', 'task'];

  let step = $state<1 | 2>(1);
  let quickTitle = $state('');
  let mode = $state<QuickAddMode>('timed');
  let startDate = $state('');
  let endDate = $state('');
  let startTime = $state('09:00');
  let endTime = $state('10:00');
  let selectedCalendarId = $state('');
  let location = $state('');
  let taskDueDate = $state('');
  let selectedTaskListId = $state('');
  let taskNotes = $state('');
  let templateName = $state('');
  let selectedTemplateId = $state('');
  let pendingDeleteTemplate = $state<EventTemplateDto | null>(null);
  let formError = $state<string | null>(null);
  let saving = $state(false);
  let templateSaving = $state(false);

  let inputEl: HTMLInputElement | undefined = $state();
  let step2TitleEl: HTMLInputElement | undefined = $state();

  const writableCalendars = $derived.by(() => {
    const writable = appStore.calendars.filter(
      (c) => c.accessRole === 'owner' || c.accessRole === 'writer',
    );
    return writable.length > 0 ? writable : appStore.calendars;
  });

  const defaultCalendarId = $derived(
    writableCalendars.find((c) => c.isPrimary)?.id ??
      writableCalendars[0]?.id ??
      appStore.primaryCalendar?.id ??
      appStore.calendars[0]?.id ??
      '',
  );

  const calendarOptions = $derived<DropdownOption[]>(
    writableCalendars.map((cal) => ({
      value: cal.id,
      label: cal.summary,
      dotColor: resolveCalendarPalette(cal.colorId, cal.backgroundColor, appStore.isDark).solidBg,
    })),
  );

  const selectedCalendarDot = $derived(
    calendarOptions.find((o) => o.value === selectedCalendarId)?.dotColor,
  );

  const defaultTaskListId = $derived(
    appStore.activeTaskListId ||
      appStore.taskLists.find((l) => l.isDefault)?.id ||
      appStore.taskLists[0]?.id ||
      '',
  );

  const taskListOptions = $derived<DropdownOption[]>(
    appStore.taskLists.map((list) => ({
      value: list.id,
      label: list.title,
    })),
  );

  const templateOptions = $derived<DropdownOption[]>(
    appStore.eventTemplates.map((template) => ({
      value: template.id,
      label: template.name,
    })),
  );

  const segIndex = $derived<0 | 1 | 2>(
    mode === 'timed' ? 0 : mode === 'allday' ? 1 : 2,
  );

  function resolveValidCalendarId(id: string): string {
    if (id && writableCalendars.some((c) => c.id === id)) return id;
    return defaultCalendarId;
  }

  function resolveValidTaskListId(id: string): string {
    if (id && appStore.taskLists.some((l) => l.id === id)) return id;
    return defaultTaskListId;
  }

  $effect(() => {
    const validCal = resolveValidCalendarId(selectedCalendarId);
    if (selectedCalendarId !== validCal) {
      selectedCalendarId = validCal;
    }
    const validList = resolveValidTaskListId(selectedTaskListId);
    if (selectedTaskListId !== validList) {
      selectedTaskListId = validList;
    }
  });

  $effect(() => {
    if (
      selectedTemplateId &&
      !appStore.eventTemplates.some((template) => template.id === selectedTemplateId)
    ) {
      selectedTemplateId = '';
    }
  });

  onMount(() => {
    inputEl?.focus({ preventScroll: true });
    let cleanupStore: (() => void) | undefined;
    void appStore.init('quickadd').then((fn) => {
      cleanupStore = fn;
      selectedCalendarId = resolveValidCalendarId(selectedCalendarId);
      selectedTaskListId = resolveValidTaskListId(selectedTaskListId);
      requestAnimationFrame(() => inputEl?.focus({ preventScroll: true }));
    });

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        e.preventDefault();
        if (pendingDeleteTemplate) {
          pendingDeleteTemplate = null;
          return;
        }
        if (step === 2) {
          step = 1;
          formError = null;
          requestAnimationFrame(() => inputEl?.focus({ preventScroll: true }));
          return;
        }
        if (isTauriRuntime()) {
          void ipc.closeCurrentWindow();
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);

    return () => {
      window.removeEventListener('keydown', onKeyDown);
      cleanupStore?.();
    };
  });

  function enterStep2() {
    formError = null;
    if (!quickTitle.trim()) {
      formError = d.editor.validationSummaryRequired;
      inputEl?.focus({ preventScroll: true });
      return;
    }
    const now = new Date();
    const startDt = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate(),
      now.getHours() + 1,
      0,
      0,
      0,
    );
    const endDt = new Date(startDt.getTime() + 3600_000);
    mode = 'timed';
    startDate = toLocalYmd(startDt);
    endDate = startDate;
    startTime = `${pad2(startDt.getHours())}:00`;
    endTime = `${pad2(endDt.getHours())}:00`;
    selectedCalendarId = resolveValidCalendarId(selectedCalendarId);
    location = '';
    templateName = quickTitle.trim();
    taskDueDate = toLocalYmd(now);
    selectedTaskListId = resolveValidTaskListId(selectedTaskListId);
    taskNotes = '';
    step = 2;
    requestAnimationFrame(() => step2TitleEl?.focus({ preventScroll: true }));
  }

  function selectMode(nextMode: QuickAddMode) {
    mode = nextMode;
    formError = null;
    if (nextMode === 'timed') {
      selectedCalendarId = resolveValidCalendarId(selectedCalendarId);
      endDate = startDate;
    } else if (nextMode === 'allday') {
      selectedCalendarId = resolveValidCalendarId(selectedCalendarId);
      if (!endDate || endDate < startDate) endDate = startDate;
    } else {
      selectedTaskListId = resolveValidTaskListId(selectedTaskListId);
    }
  }

  function handleSegKeyDown(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }
    e.preventDefault();
    let idx = MODE_ORDER.indexOf(mode);
    if (e.key === 'ArrowRight') idx = (idx + 1) % MODE_ORDER.length;
    else if (e.key === 'ArrowLeft') idx = (idx - 1 + MODE_ORDER.length) % MODE_ORDER.length;
    else if (e.key === 'Home') idx = 0;
    else idx = MODE_ORDER.length - 1;
    selectMode(MODE_ORDER[idx]);
    const tablist = (e.currentTarget as HTMLElement | null)?.closest('[role="tablist"]');
    const targetTab = tablist?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[idx];
    targetTab?.focus();
  }

  function buildUtcRange(): { startAt: string; endAt: string } | null {
    const effEnd = endDate || startDate;
    if (mode === 'allday') {
      if (!startDate || effEnd < startDate) return null;
      return {
        startAt: startDate,
        endAt: addDaysYmd(effEnd, 1),
      };
    }
    const [sh, sm] = startTime.split(':').map(Number);
    const [eh, em] = endTime.split(':').map(Number);
    const s = parseYmd(startDate);
    s.setHours(sh || 0, sm || 0, 0, 0);
    const endDay =
      endDate && endDate !== startDate
        ? endDate
        : endTime === '00:00' && startTime !== '00:00'
          ? addDaysYmd(startDate, 1)
          : startDate;
    const e = parseYmd(endDay);
    e.setHours(eh || 0, em || 0, 0, 0);
    if (e <= s) return null;
    return {
      startAt: toUtcRfc3339(s),
      endAt: toUtcRfc3339(e),
    };
  }

  function currentDurationMinutes(): number {
    if (mode === 'timed') {
      return durationMinutesBetweenTimes(startTime, endTime);
    }
    if (mode === 'allday') {
      if (!startDate) return 0;
      const effEnd = endDate && endDate >= startDate ? endDate : startDate;
      const start = parseYmd(startDate);
      const end = parseYmd(effEnd);
      const days = Math.max(
        0,
        Math.round((end.getTime() - start.getTime()) / 86_400_000) + 1,
      );
      return days * 24 * 60;
    }
    return 0;
  }

  function applyTemplate(template: EventTemplateDto) {
    const prefill = applyTemplateToQuickAdd(template, startTime);
    quickTitle = prefill.title || template.name;
    location = prefill.location;
    if (prefill.calendarId && writableCalendars.some((c) => c.id === prefill.calendarId)) {
      selectedCalendarId = prefill.calendarId;
    } else {
      selectedCalendarId = resolveValidCalendarId(selectedCalendarId);
    }
    mode = 'timed';
    selectedTemplateId = template.id;
    formError = null;
    const baseDate = startDate || toLocalYmd(new Date());
    startDate = baseDate;
    if (prefill.endTime) {
      endTime = prefill.endTime;
      endDate = prefill.crossesMidnight ? addDaysYmd(baseDate, 1) : baseDate;
    } else {
      endDate = baseDate;
    }
    requestAnimationFrame(() => step2TitleEl?.focus({ preventScroll: true }));
  }

  function applyTemplateById(id: string) {
    const template = appStore.eventTemplates.find((t) => t.id === id);
    if (template) applyTemplate(template);
  }

  function openDeleteDialog(template: EventTemplateDto) {
    pendingDeleteTemplate = { ...template };
  }

  async function handleSaveTemplate() {
    if (templateSaving || mode === 'task' || !templateName.trim() || !quickTitle.trim()) return;
    const snapshot = templateSnapshotFromQuickAdd({
      name: templateName,
      title: quickTitle,
      location,
      durationMinutes: currentDurationMinutes(),
      calendarId: selectedCalendarId || null,
    });
    if (!snapshot) {
      formError = d.templates.namePrompt;
      return;
    }
    if (!isTauriRuntime()) return;
    templateSaving = true;
    formError = null;
    try {
      const id = await appStore.saveEventTemplate(snapshot);
      if (id) {
        templateName = '';
        appStore.showToast(d.templates.saved);
      } else {
        formError = appStore.errorBanner ?? d.errors.saveFailed;
      }
    } finally {
      templateSaving = false;
    }
  }

  async function handleSubmit(e: SubmitEvent) {
    e.preventDefault();
    if (saving) return;

    if (step === 1) {
      enterStep2();
      return;
    }

    formError = null;
    const title = quickTitle.trim();
    if (!title) {
      formError = d.editor.validationSummaryRequired;
      step2TitleEl?.focus({ preventScroll: true });
      return;
    }

    if (mode === 'task') {
      const listId = resolveValidTaskListId(selectedTaskListId);
      if (!listId) {
        formError = d.errors.saveFailed;
        return;
      }
      if (!isTauriRuntime()) return;
      saving = true;
      try {
        await ipc.createTask({
          taskListId: listId,
          title,
          notes: taskNotes.trim() || undefined,
          dueDate: taskDueDate || null,
        });
        await ipc.closeCurrentWindow();
      } catch {
        formError = d.errors.saveFailed;
      } finally {
        saving = false;
      }
      return;
    }

    const range = buildUtcRange();
    if (!range) {
      formError = d.editor.validationDateOrder;
      return;
    }

    const calId = resolveValidCalendarId(selectedCalendarId);
    if (!calId) {
      formError = d.errors.saveFailed;
      return;
    }
    if (!isTauriRuntime()) return;

    saving = true;
    try {
      await ipc.createEvent({
        calendarId: appStore.resolveCalendarId(calId),
        summary: title,
        location: location.trim() || undefined,
        startAt: range.startAt,
        endAt: range.endAt,
        startTz: appStore.localTimeZone,
        endTz: appStore.localTimeZone,
        isAllDay: mode === 'allday',
        useDefaultReminders: true,
      });
      await ipc.closeCurrentWindow();
    } catch {
      formError = d.errors.saveFailed;
    } finally {
      saving = false;
    }
  }
</script>

<!-- Instant 0ms Frameless Overlay without blocking interactive Step 2 transitions -->
<div
  class="flex h-full w-full flex-col justify-between overflow-hidden rounded-2xl border p-4"
  style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary); box-shadow: var(--shadow-lg);"
>
  <form onsubmit={handleSubmit} class="flex h-full flex-col justify-between gap-3">
    <!-- Top Header -->
    <div class="flex shrink-0 items-center justify-between">
      <div class="flex items-center gap-2 text-[12px] font-semibold" style="color: var(--accent);">
        <Sparkles size={14} />
        <span>{d.quickadd.title}</span>
      </div>
      <button
        type="button"
        onclick={() => isTauriRuntime() && ipc.closeCurrentWindow()}
        aria-label={d.common.close}
        class="flex h-6 w-6 items-center justify-center rounded-full"
        style="color: var(--text-muted);"
      >
        <X size={15} />
      </button>
    </div>

    {#if step === 1}
      <div class="flex flex-1 flex-col justify-center gap-3">
        <input
          bind:this={inputEl}
          bind:value={quickTitle}
          type="text"
          placeholder={d.quickadd.placeholder}
          class="w-full border-b-2 bg-transparent pb-2 text-[18px] font-medium outline-none"
          style="border-color: var(--accent); color: var(--text-primary);"
        />
        {#if formError}
          <p class="text-[12px] font-medium" style="color: var(--danger);">{formError}</p>
        {/if}
      </div>

      <div
        class="flex shrink-0 items-center justify-between gap-2 border-t pt-2.5"
        style="border-color: var(--border-grid);"
      >
        <span class="text-[11px]" style="color: var(--text-muted);">
          {d.quickadd.hintEsc}
        </span>
        <button
          type="submit"
          disabled={!quickTitle.trim() || saving}
          class="inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 text-[12px] font-semibold disabled:opacity-45"
          style="background-color: var(--accent); color: var(--on-accent);"
        >
          <span>{d.quickadd.stepNext}</span>
          <ArrowRight size={14} />
        </button>
      </div>
    {:else}
      <!-- Step 2: Structured Schedule, Calendar, Location -->
      <div class="flex-1 space-y-2.5 overflow-y-auto pr-0.5">
        <div class="flex items-center gap-2">
          <button
            type="button"
            onclick={() => {
              step = 1;
              formError = null;
              requestAnimationFrame(() => inputEl?.focus({ preventScroll: true }));
            }}
            aria-label={d.common.back}
            title={d.quickadd.hintBack}
            class="gm3-hover-surface flex h-7 w-7 shrink-0 items-center justify-center rounded-full"
            style="color: var(--text-secondary);"
          >
            <ArrowLeft size={16} />
          </button>
          <input
            bind:this={step2TitleEl}
            bind:value={quickTitle}
            type="text"
            placeholder={d.editor.summaryPlaceholder}
            class="min-w-0 flex-1 border-b-2 bg-transparent pb-1 text-[16px] font-medium outline-none"
            style="border-color: var(--accent); color: var(--text-primary);"
          />
        </div>

        <!-- 3-Mode Segmented Control: Time Range | All Day | Task -->
        <div
          class="rounded-full border p-0.5 text-[12px] font-medium"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
        >
          <div
            class="relative grid grid-cols-3"
            role="tablist"
            aria-label={d.detail.schedule}
          >
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'timed'}
              tabindex={mode === 'timed' ? 0 : -1}
              onclick={() => selectMode('timed')}
              onkeydown={handleSegKeyDown}
              class="gm3-seg-tab truncate rounded-full px-1 py-1 text-center font-medium"
              style="color: var(--text-secondary);"
            >
              {d.quickadd.timedRange}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'allday'}
              tabindex={mode === 'allday' ? 0 : -1}
              onclick={() => selectMode('allday')}
              onkeydown={handleSegKeyDown}
              class="gm3-seg-tab truncate rounded-full px-1 py-1 text-center font-medium"
              style="color: var(--text-secondary);"
            >
              {d.quickadd.allDay}
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={mode === 'task'}
              tabindex={mode === 'task' ? 0 : -1}
              onclick={() => selectMode('task')}
              onkeydown={handleSegKeyDown}
              class="gm3-seg-tab truncate rounded-full px-1 py-1 text-center font-medium"
              style="color: var(--text-secondary);"
            >
              {d.quickadd.taskOption}
            </button>

            <div class="gm3-seg-active-layer" data-seg-index={segIndex} aria-hidden="true">
              <span class="truncate px-1 py-1 text-center font-medium">{d.quickadd.timedRange}</span>
              <span class="truncate px-1 py-1 text-center font-medium">{d.quickadd.allDay}</span>
              <span class="truncate px-1 py-1 text-center font-medium">{d.quickadd.taskOption}</span>
            </div>
          </div>
        </div>

        {#key mode}
          <div class="gm3-seg-panel space-y-2.5">
            {#if mode !== 'task'}
              <!-- Date/Time Inputs -->
              <div class="flex flex-wrap items-center gap-1.5">
                <input
                  type="date"
                  bind:value={startDate}
                  oninput={() => {
                    if (mode !== 'allday' || !endDate || startDate > endDate) {
                      endDate = startDate;
                    }
                  }}
                  aria-label={d.editor.startDate}
                  class="tabular-nums h-8 min-w-[120px] flex-1 rounded-lg border px-2 text-[12px]"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                />
                {#if mode === 'timed'}
                  <input
                    type="time"
                    bind:value={startTime}
                    aria-label={d.editor.startTime}
                    class="tabular-nums h-8 w-24 rounded-lg border px-2 text-[12px]"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  />
                  <span class="px-0.5 text-[11px]" style="color: var(--text-muted);">
                    {d.editor.untilWord}
                  </span>
                  <input
                    type="time"
                    bind:value={endTime}
                    aria-label={d.editor.endTime}
                    class="tabular-nums h-8 w-24 rounded-lg border px-2 text-[12px]"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  />
                {:else}
                  <span class="px-0.5 text-[11px]" style="color: var(--text-muted);">
                    {d.editor.untilWord}
                  </span>
                  <input
                    type="date"
                    bind:value={endDate}
                    aria-label={d.editor.endDate}
                    class="tabular-nums h-8 min-w-[120px] flex-1 rounded-lg border px-2 text-[12px]"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  />
                {/if}
              </div>

              <!-- Target Calendar & Location -->
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div class="flex items-center gap-1.5">
                  <Calendar size={14} class="shrink-0" style="color: var(--text-muted);" />
                  <div class="min-w-0 flex-1">
                    <Dropdown
                      size="sm"
                      fullWidth={true}
                      ariaLabel={d.quickadd.targetCalendar}
                      value={selectedCalendarId}
                      leadingDotColor={selectedCalendarDot}
                      options={calendarOptions}
                      onChange={(v) => (selectedCalendarId = v)}
                    />
                  </div>
                </div>

                <div
                  class="flex h-8 items-center gap-1.5 rounded-lg border px-2.5"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
                >
                  <MapPin size={14} class="shrink-0" style="color: var(--text-muted);" />
                  <input
                    type="text"
                    bind:value={location}
                    placeholder={d.quickadd.locationPlaceholder}
                    class="min-w-0 flex-1 bg-transparent text-[12px] outline-none"
                    style="color: var(--text-primary);"
                  />
                </div>
              </div>
            {:else}
              <!-- Task Due Date (optional, default today + clear) & Task List -->
              <div class="grid grid-cols-1 gap-2 sm:grid-cols-2">
                <div
                  class="flex h-8 items-center gap-1.5 rounded-lg border px-2"
                  style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
                >
                  <Calendar size={14} class="shrink-0" style="color: var(--text-muted);" />
                  <input
                    type="date"
                    bind:value={taskDueDate}
                    aria-label={d.quickadd.taskDueOptional}
                    class="tabular-nums min-w-0 flex-1 bg-transparent text-[12px] outline-none"
                    style="color: var(--text-primary);"
                  />
                  {#if taskDueDate}
                    <button
                      type="button"
                      onclick={() => (taskDueDate = '')}
                      aria-label={d.quickadd.clearDate}
                      title={d.quickadd.clearDate}
                      class="gm3-hover-surface flex h-5 w-5 shrink-0 items-center justify-center rounded-full"
                      style="color: var(--text-muted);"
                    >
                      <X size={12} />
                    </button>
                  {/if}
                </div>

                <div class="flex items-center gap-1.5">
                  <CheckCircle2 size={14} class="shrink-0" style="color: var(--accent);" />
                  <div class="min-w-0 flex-1">
                    <Dropdown
                      size="sm"
                      fullWidth={true}
                      ariaLabel={d.quickadd.targetTaskList}
                      placeholder={d.quickadd.targetTaskList}
                      value={selectedTaskListId}
                      options={taskListOptions}
                      onChange={(v) => (selectedTaskListId = v)}
                    />
                  </div>
                </div>
              </div>

              <!-- Optional Task Notes -->
              <div
                class="flex h-8 items-center gap-1.5 rounded-lg border px-2.5"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
              >
                <AlignLeft size={14} class="shrink-0" style="color: var(--text-muted);" />
                <input
                  type="text"
                  bind:value={taskNotes}
                  placeholder={d.quickadd.taskNotesPlaceholder}
                  class="min-w-0 flex-1 bg-transparent text-[12px] outline-none"
                  style="color: var(--text-primary);"
                />
              </div>
            {/if}
          </div>
        {/key}

        <!-- Templates row: save current form, pick a prefilled template, delete with confirm -->
        <div
          class="rounded-lg border px-2 py-1.5 text-[11px]"
          style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
        >
          <div class="flex items-center gap-1.5 font-semibold" style="color: var(--text-secondary);">
            <Sparkles size={12} class="shrink-0" />
            <span>{d.templates.title}</span>
          </div>

          {#if appStore.eventTemplates.length === 0}
            <p class="mt-1 text-[11px]" style="color: var(--text-muted);">
              {d.templates.empty}
            </p>
          {:else}
            <div class="mt-1">
              <Dropdown
                size="sm"
                fullWidth={true}
                ariaLabel={d.templates.title}
                placeholder={d.templates.title}
                value={selectedTemplateId}
                options={templateOptions}
                onChange={(v) => {
                  selectedTemplateId = v;
                  applyTemplateById(v);
                }}
              />
            </div>

            <div class="mt-1 space-y-1">
              {#each appStore.eventTemplates as template (template.id)}
                <div
                  class="gm3-hover-surface flex items-center justify-between gap-2 rounded-xl px-2 py-1"
                >
                  <button
                    type="button"
                    onclick={() => applyTemplate(template)}
                    aria-label={template.name}
                    class="gm3-pressable gm3-hover-surface min-w-0 flex-1 trunc rounded-lg px-2 py-0.5 text-left text-[12px] font-medium"
                    style="color: var(--text-primary);"
                  >
                    {template.name}
                  </button>
                  <button
                    type="button"
                    onclick={() => openDeleteDialog(template)}
                    aria-label={d.templates.delete}
                    title={d.templates.delete}
                    class="gm3-pressable gm3-hover-surface flex h-6 w-6 shrink-0 items-center justify-center rounded-full"
                    style="color: var(--text-muted);"
                  >
                    <Trash2 size={11} />
                  </button>
                </div>
              {/each}
            </div>
          {/if}

          <div class="mt-1 flex items-center gap-1.5">
            <input
              bind:value={templateName}
              type="text"
              placeholder={d.templates.namePrompt}
              aria-label={d.templates.namePrompt}
              class="min-w-0 flex-1 rounded-lg border bg-transparent px-2 text-[11px]"
              style="border-color: var(--border-subtle); color: var(--text-primary);"
            />
            <button
              type="button"
              onclick={handleSaveTemplate}
              disabled={mode === 'task' || templateSaving || !templateName.trim() || !quickTitle.trim()}
              aria-label={d.templates.save}
              title={d.templates.save}
              class="gm3-pressable gm3-hover-surface rounded-full px-2 py-1 text-[11px] font-medium disabled:opacity-45"
              style="color: var(--accent);"
            >
              {templateSaving ? d.common.loading : d.templates.save}
            </button>
          </div>
        </div>

        {#if formError}
          <p class="text-[11px] font-medium" style="color: var(--danger);">{formError}</p>
        {/if}
      </div>

      <!-- Footer -->
      <div
        class="flex shrink-0 items-center justify-between gap-2 border-t pt-2.5"
        style="border-color: var(--border-grid);"
      >
        <span class="text-[11px]" style="color: var(--text-muted);">
          {d.quickadd.hintBack} · {d.quickadd.hintEnter}
        </span>
        <button
          type="submit"
          disabled={!quickTitle.trim() || saving}
          class="rounded-full px-4 py-1.5 text-[12px] font-semibold disabled:opacity-45"
          style="background-color: var(--accent); color: var(--on-accent);"
        >
          {saving ? d.common.loading : mode === 'task' ? d.quickadd.submitTask : d.quickadd.submit}
        </button>
      </div>
    {/if}
  </form>
</div>

{#if pendingDeleteTemplate}
  {@const templateToDelete = pendingDeleteTemplate}
  <TemplateDeleteDialog
    template={templateToDelete}
    onClose={() => (pendingDeleteTemplate = null)}
  />
{/if}

<UndoToast />
