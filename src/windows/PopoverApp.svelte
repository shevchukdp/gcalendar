<script lang="ts">
  import { onMount, tick } from 'svelte';
  import {
    AlarmClock,
    AlignLeft,
    ArrowLeft,
    ArrowRight,
    Calendar,
    Clock,
    ExternalLink,
    MapPin,
    Video,
    X,
  } from 'lucide-svelte';
  import { appStore, isTauriRuntime } from '../lib/stores/app.svelte';
  import { resolveCalendarPalette, resolveEventPalette } from '../lib/colors';
  import {
    computeSpotlightEvents,
    filterUpcomingPopoverEvents,
    findTodayOrUpcomingGroupYmd,
    groupAgendaByLocalDay,
    isSpotlightActive,
    resolvePopoverPrimaryAction,
  } from '../lib/popover';
  import {
    addDaysYmd,
    fmt,
    formatCountdown,
    formatShortDate,
    formatTimeStr,
    i18n,
    isSameLocalDay,
    pad2,
    parseYmd,
    toLocalYmd,
    toUtcRfc3339,
  } from '../lib/i18n.svelte';
  import { events as tauriEvents, ipc } from '../lib/ipc';
  import Dropdown, { type DropdownOption } from '../components/Dropdown.svelte';
  import type { EventInstance } from '../lib/types';

  const d = $derived(i18n.dict);

  type QuickCreateMode = 'timed' | 'allday' | 'task';
  const MODE_ORDER: QuickCreateMode[] = ['timed', 'allday', 'task'];

  let quickStep = $state<1 | 2>(1);
  let quickTitle = $state('');
  let step2Mode = $state<QuickCreateMode>('timed');
  let step2StartDate = $state('');
  let step2EndDate = $state('');
  let step2StartTime = $state('09:00');
  let step2EndTime = $state('10:00');
  let step2CalendarId = $state('');
  let step2Location = $state('');
  let step2TaskDueDate = $state('');
  let step2TaskListId = $state('');
  let step2TaskNotes = $state('');
  let quickError = $state<string | null>(null);

  let quickInputEl: HTMLInputElement | undefined = $state();
  let step2TitleEl: HTMLInputElement | undefined = $state();
  let creating = $state(false);
  let focusedEventFetched = $state<EventInstance | null>(null);
  let animateEntrance = $state(true);
  let showSeq = $state(0);

  type PopoverScope = 'upcoming' | 'all';
  let popoverScope = $state<PopoverScope>('upcoming');
  let allEvents = $state<EventInstance[]>([]);
  let allEventsLoading = $state(false);
  let allListEl: HTMLDivElement | undefined = $state();
  let allEventsSeq = 0;
  let didAutoScrollAll = false;

  const writableCalendars = $derived.by(() => {
    const writable = appStore.calendars.filter(
      (c) => c.accessRole === 'owner' || c.accessRole === 'writer',
    );
    return writable.length > 0 ? writable : appStore.calendars;
  });

  const defaultTargetCalendarId = $derived(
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

  const step2CalDot = $derived(
    calendarOptions.find((o) => o.value === step2CalendarId)?.dotColor,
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

  const segIndex = $derived<0 | 1 | 2>(
    step2Mode === 'timed' ? 0 : step2Mode === 'allday' ? 1 : 2,
  );

  function resolveValidCalendarId(id: string): string {
    if (id && writableCalendars.some((c) => c.id === id)) return id;
    return defaultTargetCalendarId;
  }

  function resolveValidTaskListId(id: string): string {
    if (id && appStore.taskLists.some((l) => l.id === id)) return id;
    return defaultTaskListId;
  }

  $effect(() => {
    const validCal = resolveValidCalendarId(step2CalendarId);
    if (step2CalendarId !== validCal) {
      step2CalendarId = validCal;
    }
    const validList = resolveValidTaskListId(step2TaskListId);
    if (step2TaskListId !== validList) {
      step2TaskListId = validList;
    }
  });

  function resetQuickAdd() {
    quickStep = 1;
    quickTitle = '';
    step2Mode = 'timed';
    step2CalendarId = defaultTargetCalendarId;
    step2Location = '';
    step2TaskDueDate = '';
    step2TaskListId = defaultTaskListId;
    step2TaskNotes = '';
    quickError = null;
  }

  onMount(() => {
    let cleanupStore: (() => void) | undefined;
    let unlistenPopoverShown: (() => void) | undefined;

    void appStore.init('popover').then((fn) => {
      cleanupStore = fn;
      animateEntrance = appStore.settings.animationMode !== 'off';
      requestAnimationFrame(() => quickInputEl?.focus({ preventScroll: true }));
    });

    if (isTauriRuntime()) {
      void tauriEvents
        .onPopoverShown(({ animate }) => {
          appStore.pendingFocus = null;
          resetQuickAdd();
          didAutoScrollAll = false;
          animateEntrance = animate && appStore.settings.animationMode !== 'off';
          showSeq += 1;
          void appStore.refreshUpNext();
          requestAnimationFrame(() => {
            quickInputEl?.focus({ preventScroll: true });
          });
        })
        .then((un) => {
          unlistenPopoverShown = un;
        });
    }

    const onBlur = () => {
      appStore.pendingFocus = null;
    };
    window.addEventListener('blur', onBlur);

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        e.preventDefault();
        if (quickStep === 2) {
          quickStep = 1;
          quickError = null;
          requestAnimationFrame(() => quickInputEl?.focus({ preventScroll: true }));
          return;
        }
        if (isTauriRuntime()) {
          appStore.pendingFocus = null;
          resetQuickAdd();
          void ipc.closeCurrentWindow();
        }
        return;
      }

      // Type-to-Quick-Add (#10): in Step 1 only, printable keys outside inputs/buttons append & focus
      if (
        quickStep === 1 &&
        e.key.length === 1 &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey
      ) {
        const active = document.activeElement as HTMLElement | null;
        const inEditable =
          active?.tagName === 'INPUT' ||
          active?.tagName === 'TEXTAREA' ||
          active?.tagName === 'SELECT' ||
          active?.isContentEditable;
        const onInteractive =
          e.key === ' ' &&
          Boolean(active?.closest('button, a, select, summary, [role="button"], [role="combobox"]'));
        if (!inEditable && !onInteractive) {
          e.preventDefault();
          quickTitle += e.key;
          quickInputEl?.focus({ preventScroll: true });
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);

    return () => {
      window.removeEventListener('blur', onBlur);
      window.removeEventListener('keydown', onKeyDown);
      unlistenPopoverShown?.();
      cleanupStore?.();
    };
  });

  // Fetch focused event if it sits outside the default 48h window
  $effect(() => {
    const focus = appStore.pendingFocus;
    if (!focus) {
      focusedEventFetched = null;
      return;
    }
    popoverScope = 'upcoming';
    if (!isTauriRuntime()) {
      focusedEventFetched = null;
      return;
    }
    const existing = appStore.upNextEvents.find((e) => e.eventId === focus.eventId);
    if (existing) {
      focusedEventFetched = existing;
      return;
    }
    const baseMs = Date.parse(focus.instanceStart) || Date.now();
    void ipc
      .queryEventInstances({
        rangeStart: toUtcRfc3339(new Date(baseMs - 86_400_000)),
        rangeEnd: toUtcRfc3339(new Date(baseMs + 86_400_000)),
      })
      .then((list) => {
        focusedEventFetched = list.find((e) => e.eventId === focus.eventId) ?? null;
      });
  });

  const spotlightEvents = $derived(
    computeSpotlightEvents(appStore.upNextEvents, appStore.nowMs, focusedEventFetched),
  );
  const spotlightKeys = $derived(new Set(spotlightEvents.map((ev) => ev.instanceKey)));

  const upcomingDays = $derived(
    groupAgendaByLocalDay(
      filterUpcomingPopoverEvents(appStore.upNextEvents, appStore.nowMs),
      spotlightKeys,
    ),
  );

  const allAgendaDays = $derived(groupAgendaByLocalDay(allEvents, spotlightKeys));
  const displayedDays = $derived(popoverScope === 'all' ? allAgendaDays : upcomingDays);
  const todayYmd = $derived(toLocalYmd(new Date(appStore.nowMs)));
  const tomorrowYmd = $derived(addDaysYmd(todayYmd, 1));
  const yesterdayYmd = $derived(addDaysYmd(todayYmd, -1));

  function triggerPrimaryAction(ev: EventInstance) {
    const action = resolvePopoverPrimaryAction(ev, d.popover.goToEvent, i18n.lang);
    if (action.url) {
      void ipc.openExternalUrl(action.url);
    } else {
      void openInMain(ev);
    }
  }

  function setPopoverScope(next: PopoverScope) {
    if (popoverScope === next) return;
    popoverScope = next;
    if (next === 'all') {
      didAutoScrollAll = false;
    }
  }

  async function loadAllAgendaEvents() {
    if (!isTauriRuntime()) return;
    const ids = appStore.selectedCalendarIds;
    if (ids.length === 0) {
      allEvents = [];
      allEventsLoading = false;
      return;
    }
    const seq = ++allEventsSeq;
    allEventsLoading = true;
    const now = new Date();
    const start = new Date(now.getFullYear() - 5, 0, 1, 0, 0, 0, 0);
    const end = new Date(now.getFullYear() + 5, 11, 31, 23, 59, 59, 999);
    try {
      const rows = await ipc.queryEventInstances({
        rangeStart: toUtcRfc3339(start),
        rangeEnd: toUtcRfc3339(end),
        calendarIds: ids,
      });
      if (seq !== allEventsSeq) return;
      allEvents = rows;
    } catch {
      // non-fatal
    } finally {
      if (seq === allEventsSeq) {
        allEventsLoading = false;
      }
    }
  }

  function prefersReducedMotionGate(): boolean {
    if (typeof window === 'undefined') return false;
    return (
      window.matchMedia('(prefers-reduced-motion: reduce)').matches &&
      document.documentElement.dataset.motionExplicit !== 'true'
    );
  }

  async function scrollToTodayOrUpcoming(instant = false) {
    await tick();
    if (!allListEl || allAgendaDays.length === 0) return;
    const targetYmd = findTodayOrUpcomingGroupYmd(allAgendaDays, appStore.nowMs);
    if (!targetYmd) return;
    const row = allListEl.querySelector<HTMLElement>(
      `[data-popover-ymd="${CSS.escape(targetYmd)}"]`,
    );
    const useSmooth =
      !instant &&
      appStore.settings.animationMode === 'full' &&
      !prefersReducedMotionGate();
    row?.scrollIntoView({
      behavior: useSmooth ? 'smooth' : 'instant',
      block: 'start',
    });
  }

  $effect(() => {
    const scope = popoverScope;
    void appStore.selectedCalendarIds;
    void appStore.upNextEvents;
    void appStore.remapRevision;
    if (scope === 'all') {
      void loadAllAgendaEvents();
    }
  });

  $effect(() => {
    const scope = popoverScope;
    const count = allAgendaDays.length;
    const busy = allEventsLoading;
    if (scope !== 'all') {
      didAutoScrollAll = false;
      return;
    }
    if (!busy && count > 0 && !didAutoScrollAll) {
      didAutoScrollAll = true;
      void scrollToTodayOrUpcoming(true);
    }
  });

  function formatAllDayHeader(ymd: string, date: Date): string {
    if (ymd === todayYmd) return `${d.common.today} · ${formatShortDate(date, i18n.lang)}`;
    if (ymd === tomorrowYmd) return `${d.common.tomorrow} · ${formatShortDate(date, i18n.lang)}`;
    if (ymd === yesterdayYmd) return `${d.common.yesterday} · ${formatShortDate(date, i18n.lang)}`;
    return `${d.weekdays.short[date.getDay()]}, ${formatShortDate(date, i18n.lang)} ${date.getFullYear()}`;
  }

  function enterStep2() {
    if (!quickTitle.trim()) return;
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
    step2Mode = 'timed';
    step2StartDate = toLocalYmd(startDt);
    step2EndDate = step2StartDate;
    step2StartTime = `${pad2(startDt.getHours())}:00`;
    step2EndTime = `${pad2(endDt.getHours())}:00`;
    step2CalendarId = resolveValidCalendarId(defaultTargetCalendarId);
    step2Location = '';
    step2TaskDueDate = toLocalYmd(now);
    step2TaskListId = resolveValidTaskListId(step2TaskListId);
    step2TaskNotes = '';
    quickError = null;
    quickStep = 2;
    requestAnimationFrame(() => step2TitleEl?.focus({ preventScroll: true }));
  }

  function selectStep2Mode(nextMode: QuickCreateMode) {
    step2Mode = nextMode;
    quickError = null;
    if (nextMode === 'timed') {
      step2CalendarId = resolveValidCalendarId(step2CalendarId);
      step2EndDate = step2StartDate;
    } else if (nextMode === 'allday') {
      step2CalendarId = resolveValidCalendarId(step2CalendarId);
      if (!step2EndDate || step2EndDate < step2StartDate) {
        step2EndDate = step2StartDate;
      }
    } else {
      step2TaskListId = resolveValidTaskListId(step2TaskListId);
    }
  }

  function handleSegKeyDown(e: KeyboardEvent) {
    if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight' && e.key !== 'Home' && e.key !== 'End') {
      return;
    }
    e.preventDefault();
    let idx = MODE_ORDER.indexOf(step2Mode);
    if (e.key === 'ArrowRight') idx = (idx + 1) % MODE_ORDER.length;
    else if (e.key === 'ArrowLeft') idx = (idx - 1 + MODE_ORDER.length) % MODE_ORDER.length;
    else if (e.key === 'Home') idx = 0;
    else idx = MODE_ORDER.length - 1;
    selectStep2Mode(MODE_ORDER[idx]);
    const tablist = (e.currentTarget as HTMLElement | null)?.closest('[role="tablist"]');
    const targetTab = tablist?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[idx];
    targetTab?.focus();
  }

  function buildStep2Range(): { startAt: string; endAt: string } | null {
    if (step2Mode === 'allday') {
      const effEnd = step2EndDate || step2StartDate;
      if (!step2StartDate || effEnd < step2StartDate) return null;
      return {
        startAt: step2StartDate,
        endAt: addDaysYmd(effEnd, 1),
      };
    }
    const [sh, sm] = step2StartTime.split(':').map(Number);
    const [eh, em] = step2EndTime.split(':').map(Number);
    const s = parseYmd(step2StartDate);
    s.setHours(sh || 0, sm || 0, 0, 0);
    const endDay =
      step2EndTime === '00:00' && step2StartTime !== '00:00'
        ? addDaysYmd(step2StartDate, 1)
        : step2StartDate;
    const e = parseYmd(endDay);
    e.setHours(eh || 0, em || 0, 0, 0);
    if (e <= s) return null;
    return {
      startAt: toUtcRfc3339(s),
      endAt: toUtcRfc3339(e),
    };
  }

  async function handleQuickFormSubmit(e: SubmitEvent) {
    e.preventDefault();
    if (creating) return;

    if (quickStep === 1) {
      enterStep2();
      return;
    }

    quickError = null;
    const title = quickTitle.trim();
    if (!title) {
      quickError = d.editor.validationSummaryRequired;
      step2TitleEl?.focus({ preventScroll: true });
      return;
    }

    if (step2Mode === 'task') {
      if (!isTauriRuntime()) return;
      const listId = resolveValidTaskListId(step2TaskListId);
      if (!listId) {
        quickError = d.errors.saveFailed;
        return;
      }
      creating = true;
      try {
        await ipc.createTask({
          taskListId: listId,
          title,
          notes: step2TaskNotes.trim() || undefined,
          dueDate: step2TaskDueDate || null,
        });
        resetQuickAdd();
        await appStore.refreshTasks();
        requestAnimationFrame(() => quickInputEl?.focus({ preventScroll: true }));
      } catch {
        quickError = d.errors.saveFailed;
      } finally {
        creating = false;
      }
      return;
    }

    const range = buildStep2Range();
    if (!range) {
      quickError = d.editor.validationDateOrder;
      return;
    }

    if (!isTauriRuntime()) return;
    const calId = resolveValidCalendarId(step2CalendarId);
    if (!calId) {
      quickError = d.errors.saveFailed;
      return;
    }

    creating = true;
    try {
      await ipc.createEvent({
        calendarId: appStore.resolveCalendarId(calId),
        summary: title,
        location: step2Location.trim() || undefined,
        startAt: range.startAt,
        endAt: range.endAt,
        startTz: appStore.localTimeZone,
        endTz: appStore.localTimeZone,
        isAllDay: step2Mode === 'allday',
        useDefaultReminders: true,
      });
      resetQuickAdd();
      await appStore.refreshUpNext();
      requestAnimationFrame(() => quickInputEl?.focus({ preventScroll: true }));
    } catch {
      quickError = d.errors.saveFailed;
    } finally {
      creating = false;
    }
  }

  async function snoozeFocused(ev: EventInstance) {
    if (!isTauriRuntime()) return;
    await ipc.snoozeReminder({
      eventId: ev.eventId,
      instanceStart: ev.originalStartTime ?? ev.startAt,
      minutes: appStore.settings.snoozeMinutes,
    });
    appStore.pendingFocus = null;
    await ipc.closeCurrentWindow();
  }

  async function openInMain(ev?: EventInstance) {
    if (!isTauriRuntime()) return;
    appStore.pendingFocus = null;
    await ipc.openWindow({
      window: 'main',
      focusEventId: ev?.eventId,
      focusInstanceStart: ev ? (ev.originalStartTime ?? ev.startAt) : undefined,
    });
    await ipc.closeCurrentWindow();
  }
</script>

<div class="h-full w-full overflow-hidden" style="background-color: var(--bg-canvas);">
  {#key showSeq}
    <div
      class="{animateEntrance ? 'gm3-popover-surface ' : ''}flex h-full w-full flex-col overflow-hidden border"
      style="background-color: var(--bg-canvas); border-color: var(--border-subtle); color: var(--text-primary);"
    >
      <!-- Fixed Header -->
      <header
        class="flex min-h-[48px] shrink-0 items-center justify-between border-b px-3.5 py-2"
        style="background-color: var(--bg-surface); border-color: var(--border-grid);"
      >
        <div class="flex items-center gap-2">
          <Calendar size={16} style="color: var(--accent);" />
          <span class="text-[14px] font-semibold">{d.popover.title}</span>
        </div>

        <div class="flex items-center gap-1">
          <button
            type="button"
            onclick={() => openInMain()}
            class="gm3-pressable gm3-hover-surface inline-flex items-center gap-1 rounded-full border px-2.5 py-1 text-[11px] font-medium"
            style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--accent);"
          >
            <span>{d.common.openInMain}</span>
            <ExternalLink size={11} />
          </button>
          <button
            type="button"
            onclick={() => {
              appStore.pendingFocus = null;
              resetQuickAdd();
              if (isTauriRuntime()) void ipc.closeCurrentWindow();
            }}
            aria-label={d.common.close}
            class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
            style="color: var(--text-secondary);"
          >
            <X size={15} />
          </button>
        </div>
      </header>

      <!-- Hero / Multi-Spotlight Event Section (shown in BOTH Upcoming & All only when running or first reminder fired) -->
      {#if spotlightEvents.length > 0}
        <div class="shrink-0 px-3.5 pt-3 pb-2">
          {#if spotlightEvents.length === 1}
            {@const heroEvent = spotlightEvents[0]}
            {@const pal = resolveEventPalette(
              heroEvent.colorId,
              heroEvent.effectiveColorHex,
              appStore.isDark,
            )}
            {@const sMs = Date.parse(heroEvent.startAt)}
            {@const eMs = Date.parse(heroEvent.endAt)}
            {@const isLive = sMs <= appStore.nowMs && appStore.nowMs < eMs}
            {@const isFocused = appStore.pendingFocus?.eventId === heroEvent.eventId}
            {@const primaryAction = resolvePopoverPrimaryAction(heroEvent, d.popover.goToEvent, i18n.lang)}

            <section
              class="rounded-2xl border p-3.5"
              style="background-color: var(--bg-surface); border-color: {isFocused
                ? 'var(--accent)'
                : 'var(--border-subtle)'};"
            >
              <div class="mb-1.5 flex items-center justify-between gap-2">
                <span
                  class="tabular-nums inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-[11px] font-semibold"
                  style={isLive
                    ? 'background-color: var(--danger-bg); color: var(--danger);'
                    : `background-color: ${pal.bg}; color: ${pal.text};`}
                >
                  <Clock size={11} />
                  {isLive
                    ? fmt(d.sidebar.endsIn, {
                        t: formatCountdown(eMs, appStore.nowMs, i18n.lang),
                      })
                    : fmt(d.sidebar.startsIn, {
                        t: formatCountdown(sMs, appStore.nowMs, i18n.lang),
                      })}
                </span>

                {#if isFocused}
                  <span
                    class="rounded-full px-2 py-0.5 text-[10px] font-semibold"
                    style="background-color: var(--accent-container); color: var(--on-accent-container);"
                  >
                    {d.popover.focusedBadge}
                  </span>
                {/if}
              </div>

              <button
                type="button"
                onclick={() => openInMain(heroEvent)}
                class="block w-full text-left"
              >
                <div class="truncate text-[15px] font-semibold" style="color: var(--text-primary);">
                  {heroEvent.summary || d.common.untitledEvent}
                </div>
                <div class="tabular-nums mt-0.5 text-[12px]" style="color: var(--text-muted);">
                  {isSameLocalDay(new Date(sMs), new Date(appStore.nowMs))
                    ? d.common.today
                    : formatShortDate(new Date(sMs), i18n.lang)} ·
                  {formatTimeStr(new Date(sMs), appStore.settings.timeFormat)} – {formatTimeStr(
                    new Date(eMs),
                    appStore.settings.timeFormat,
                  )}
                </div>
              </button>

              <div class="mt-3 flex items-center gap-2">
                <button
                  type="button"
                  onclick={() => triggerPrimaryAction(heroEvent)}
                  class="gm3-pressable flex flex-1 items-center justify-center gap-1.5 rounded-full py-1.5 text-[12px] font-semibold"
                  style="background-color: var(--accent); color: var(--on-accent);"
                >
                  {#if primaryAction.kind === 'meeting'}
                    <Video size={14} />
                  {:else if primaryAction.kind === 'location_url' || primaryAction.kind === 'location_open'}
                    <MapPin size={13} />
                  {:else}
                    <ExternalLink size={13} />
                  {/if}
                  <span class="truncate">{primaryAction.label}</span>
                </button>

                {#if isFocused}
                  <button
                    type="button"
                    onclick={() => snoozeFocused(heroEvent)}
                    class="gm3-pressable gm3-hover-surface inline-flex items-center justify-center gap-1.5 rounded-full border px-3 py-1.5 text-[12px] font-medium"
                    style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--text-primary);"
                  >
                    <AlarmClock size={13} />
                    <span>{fmt(d.popover.snoozeBtn, { n: appStore.settings.snoozeMinutes })}</span>
                  </button>
                {/if}
              </div>
            </section>
          {:else}
            <section
              class="rounded-2xl border p-2.5"
              style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
            >
              <div class="mb-2 flex items-center justify-between gap-2 px-1">
                <span class="text-[11px] font-semibold" style="color: var(--text-secondary);">
                  {d.popover.nextEvent}
                </span>
                <span
                  class="tabular-nums rounded-full px-2 py-0.5 text-[10px] font-semibold"
                  style="background-color: var(--warning-bg); color: var(--warning);"
                >
                  {fmt(d.popover.overlapBadge, { n: spotlightEvents.length })}
                </span>
              </div>

              <div class="max-h-[168px] space-y-1.5 overflow-y-auto pr-0.5">
                {#each spotlightEvents as ev (ev.instanceKey)}
                  {@const pal = resolveEventPalette(
                    ev.colorId,
                    ev.effectiveColorHex,
                    appStore.isDark,
                  )}
                  {@const sMs = Date.parse(ev.startAt)}
                  {@const eMs = Date.parse(ev.endAt)}
                  {@const isLive = sMs <= appStore.nowMs && appStore.nowMs < eMs}
                  {@const isFocused = appStore.pendingFocus?.eventId === ev.eventId}
                  {@const primaryAction = resolvePopoverPrimaryAction(ev, d.popover.goToEvent, i18n.lang)}
                  <div
                    class="flex items-stretch gap-2 rounded-xl border p-2"
                    style="background-color: var(--bg-elevated); border-color: {isFocused
                      ? 'var(--accent)'
                      : 'var(--border-grid)'};"
                  >
                    <span
                      class="w-1 shrink-0 rounded-full"
                      style="background-color: {pal.solidBg};"
                    ></span>
                    <div class="min-w-0 flex-1">
                      <div class="flex items-center justify-between gap-1.5">
                        <span
                          class="tabular-nums inline-flex items-center gap-1 rounded-full px-1.5 py-0.2 text-[10px] font-semibold"
                          style={isLive
                            ? 'background-color: var(--danger-bg); color: var(--danger);'
                            : `background-color: ${pal.bg}; color: ${pal.text};`}
                        >
                          <Clock size={10} />
                          {isLive
                            ? fmt(d.sidebar.endsIn, {
                                t: formatCountdown(eMs, appStore.nowMs, i18n.lang),
                              })
                            : fmt(d.sidebar.startsIn, {
                                t: formatCountdown(sMs, appStore.nowMs, i18n.lang),
                              })}
                        </span>
                        {#if isFocused}
                          <span
                            class="rounded-full px-1.5 py-0.2 text-[9px] font-semibold"
                            style="background-color: var(--accent-container); color: var(--on-accent-container);"
                          >
                            {d.popover.focusedBadge}
                          </span>
                        {/if}
                      </div>

                      <div class="mt-1 flex items-center justify-between gap-2">
                        <button
                          type="button"
                          onclick={() => openInMain(ev)}
                          class="min-w-0 flex-1 text-left"
                        >
                          <div class="truncate text-[13px] font-semibold" style="color: var(--text-primary);">
                            {ev.summary || d.common.untitledEvent}
                          </div>
                          <div class="tabular-nums text-[11px]" style="color: var(--text-muted);">
                            {formatTimeStr(new Date(sMs), appStore.settings.timeFormat)} – {formatTimeStr(
                              new Date(eMs),
                              appStore.settings.timeFormat,
                            )}
                          </div>
                        </button>

                        <div class="flex shrink-0 items-center gap-1">
                          <button
                            type="button"
                            onclick={() => triggerPrimaryAction(ev)}
                            class="gm3-pressable inline-flex max-w-[120px] items-center gap-1 rounded-full px-2.5 py-1 text-[10px] font-semibold"
                            style="background-color: var(--accent); color: var(--on-accent);"
                          >
                            {#if primaryAction.kind === 'meeting'}
                              <Video size={11} class="shrink-0" />
                            {:else if primaryAction.kind === 'location_url' || primaryAction.kind === 'location_open'}
                              <MapPin size={10} class="shrink-0" />
                            {:else}
                              <ExternalLink size={10} class="shrink-0" />
                            {/if}
                            <span class="truncate">{primaryAction.label}</span>
                          </button>
                          {#if isFocused}
                            <button
                              type="button"
                              onclick={() => snoozeFocused(ev)}
                              title={fmt(d.popover.snoozeBtn, { n: appStore.settings.snoozeMinutes })}
                              aria-label={fmt(d.popover.snoozeBtn, {
                                n: appStore.settings.snoozeMinutes,
                              })}
                              class="gm3-pressable gm3-hover-surface flex h-6 w-6 items-center justify-center rounded-full border"
                              style="border-color: var(--border-subtle); background-color: var(--bg-surface); color: var(--text-primary);"
                            >
                              <AlarmClock size={11} />
                            </button>
                          {/if}
                        </div>
                      </div>
                    </div>
                  </div>
                {/each}
              </div>
            </section>
          {/if}
        </div>
      {/if}

      <!-- Dedicated Scrollable Schedule Section (Unified Upcoming & All Layout with Day Separators) -->
      <section class="flex min-h-0 flex-1 flex-col px-3.5 pb-2 {spotlightEvents.length === 0 ? 'pt-2.5' : ''}">
        <div class="mb-1.5 flex shrink-0 items-center justify-between gap-2 px-0.5">
          <div
            class="inline-flex rounded-full border p-0.5 text-[11px] font-medium"
            style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
            role="group"
            aria-label={d.popover.upcomingList}
          >
            <button
              type="button"
              aria-pressed={popoverScope === 'upcoming'}
              onclick={() => setPopoverScope('upcoming')}
              class="gm3-pressable rounded-full px-2.5 py-0.5"
              style={popoverScope === 'upcoming'
                ? 'background-color: var(--accent-container); color: var(--on-accent-container); font-weight: 600;'
                : 'color: var(--text-secondary);'}
            >
              {d.popover.scopeUpcoming}
            </button>
            <button
              type="button"
              aria-pressed={popoverScope === 'all'}
              onclick={() => setPopoverScope('all')}
              class="gm3-pressable rounded-full px-2.5 py-0.5"
              style={popoverScope === 'all'
                ? 'background-color: var(--accent-container); color: var(--on-accent-container); font-weight: 600;'
                : 'color: var(--text-secondary);'}
            >
              {d.popover.scopeAll}
            </button>
          </div>

          {#if popoverScope === 'all'}
            {#if allAgendaDays.length > 0}
              <button
                type="button"
                onclick={() => void scrollToTodayOrUpcoming(false)}
                class="gm3-pressable gm3-hover-surface rounded-full border px-2.5 py-0.5 text-[11px] font-medium"
                style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--accent);"
              >
                {d.popover.todayJump}
              </button>
            {/if}
          {:else if upcomingDays.length > 0}
            <h2
              class="text-[11px] font-semibold uppercase tracking-wide"
              style="color: var(--text-muted);"
            >
              {d.popover.upcomingList}
            </h2>
          {/if}
        </div>

        {#if popoverScope === 'all' && allEventsLoading && allAgendaDays.length === 0}
          <div class="flex min-h-0 flex-1 items-center justify-center text-[12px]" style="color: var(--text-muted);">
            {d.common.loading}
          </div>
        {:else if displayedDays.length === 0}
          {#if spotlightEvents.length === 0}
            <div class="flex min-h-0 flex-1 items-center justify-center px-3 text-center text-[12px]" style="color: var(--text-muted);">
              {popoverScope === 'all' ? d.popover.allEmpty : d.popover.noUpcoming}
            </div>
          {:else}
            <div class="min-h-0 flex-1"></div>
          {/if}
        {:else}
          <div bind:this={allListEl} class="min-h-0 flex-1 space-y-2 overflow-y-auto pr-0.5">
            {#each displayedDays as grp (grp.ymd)}
              {@const isTodayDay = grp.ymd === todayYmd}
              {@const isPastDay = grp.ymd < todayYmd}
              <div data-popover-ymd={grp.ymd} class="space-y-1">
                <div
                  class="tabular-nums sticky top-0 z-10 border-b px-1 py-1 text-[11px] font-semibold"
                  style="background-color: var(--bg-canvas); border-color: var(--border-grid); color: {isTodayDay
                    ? 'var(--accent)'
                    : isPastDay
                      ? 'var(--text-muted)'
                      : 'var(--text-secondary)'};"
                >
                  {formatAllDayHeader(grp.ymd, grp.date)}
                </div>

                {#each grp.events as ev (ev.instanceKey)}
                  {@const pal = resolveEventPalette(ev.colorId, ev.effectiveColorHex, appStore.isDark)}
                  {@const isPastItem = ev.isAllDay
                    ? grp.ymd < todayYmd
                    : Date.parse(ev.endAt) <= appStore.nowMs}
                  {@const isDeclined = ev.selfRsvp === 'declined'}
                  {@const showAction = isSpotlightActive(ev, appStore.nowMs)}
                  <div
                    class="gm3-hover-surface flex items-center justify-between gap-2 rounded-xl px-2.5 py-2 {isPastItem
                      ? 'opacity-60'
                      : ''}"
                  >
                    <button
                      type="button"
                      onclick={() => openInMain(ev)}
                      class="flex min-w-0 flex-1 items-center gap-2.5 text-left"
                    >
                      <span
                        class="h-2.5 w-2.5 shrink-0 rounded-full"
                        style="background-color: {pal.solidBg};"
                      ></span>
                      <div class="min-w-0 flex-1">
                        <div
                          class="truncate text-[13px] font-medium {isDeclined
                            ? 'line-through opacity-60'
                            : ''}"
                          style="color: var(--text-primary);"
                        >
                          {ev.summary || d.common.untitledEvent}
                        </div>
                        <div class="tabular-nums text-[11px]" style="color: var(--text-muted);">
                          {#if ev.isAllDay}
                            {d.common.allDay}
                          {:else}
                            {formatTimeStr(new Date(ev.startAt), appStore.settings.timeFormat)} – {formatTimeStr(
                              new Date(ev.endAt),
                              appStore.settings.timeFormat,
                            )}
                          {/if}
                        </div>
                      </div>
                    </button>

                    {#if showAction}
                      {@const rowAction = resolvePopoverPrimaryAction(ev, d.popover.goToEvent, i18n.lang)}
                      <button
                        type="button"
                        onclick={() => triggerPrimaryAction(ev)}
                        class="gm3-pressable max-w-[116px] shrink-0 truncate rounded-full px-2.5 py-1 text-[11px] font-medium"
                        style="background-color: var(--accent-container); color: var(--on-accent-container);"
                      >
                        {rowAction.label}
                      </button>
                    {/if}
                  </div>
                {/each}
              </div>
            {/each}
          </div>
        {/if}
      </section>

      <!-- Fixed 2-Step Structured Inline Quick-Add Footer -->
      <form
        onsubmit={handleQuickFormSubmit}
        class="shrink-0 space-y-2 border-t px-3.5 py-2.5"
        style="background-color: var(--bg-surface); border-color: var(--border-grid);"
      >
        {#if quickStep === 1}
          <div class="flex items-center gap-1.5">
            <input
              bind:this={quickInputEl}
              type="text"
              bind:value={quickTitle}
              placeholder={d.popover.quickAddPlaceholder}
              class="h-8 flex-1 rounded-full border px-3 text-[12px]"
              style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
            />
            <button
              type="submit"
              disabled={!quickTitle.trim() || creating}
              aria-label={d.quickadd.stepNext}
              title={d.quickadd.stepNext}
              class="gm3-pressable flex h-8 w-8 shrink-0 items-center justify-center rounded-full disabled:opacity-45"
              style="background-color: var(--accent); color: var(--on-accent);"
            >
              <ArrowRight size={15} />
            </button>
          </div>
        {:else}
          <div class="space-y-2">
            <!-- Back + Editable Title -->
            <div class="flex items-center gap-1.5">
              <button
                type="button"
                onclick={() => {
                  quickStep = 1;
                  quickError = null;
                  requestAnimationFrame(() => quickInputEl?.focus({ preventScroll: true }));
                }}
                aria-label={d.common.back}
                title={d.quickadd.hintBack}
                class="gm3-pressable gm3-hover-surface flex h-7 w-7 shrink-0 items-center justify-center rounded-full"
                style="color: var(--text-secondary);"
              >
                <ArrowLeft size={15} />
              </button>
              <input
                bind:this={step2TitleEl}
                type="text"
                bind:value={quickTitle}
                placeholder={d.editor.summaryPlaceholder}
                class="h-7 min-w-0 flex-1 border-b bg-transparent px-1 text-[13px] font-medium outline-none"
                style="border-color: var(--accent); color: var(--text-primary);"
              />
            </div>

            <!-- 3-Mode Segmented Control: Time Range | All Day | Task -->
            <div
              class="rounded-full border p-0.5 text-[11px] font-medium"
              style="background-color: var(--bg-elevated); border-color: var(--border-subtle);"
            >
              <div
                class="relative grid grid-cols-3"
                role="tablist"
                aria-label={d.detail.schedule}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={step2Mode === 'timed'}
                  tabindex={step2Mode === 'timed' ? 0 : -1}
                  onclick={() => selectStep2Mode('timed')}
                  onkeydown={handleSegKeyDown}
                  class="gm3-seg-tab truncate rounded-full px-1 py-1 text-center font-medium"
                  style="color: var(--text-secondary);"
                >
                  {d.quickadd.timedRange}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={step2Mode === 'allday'}
                  tabindex={step2Mode === 'allday' ? 0 : -1}
                  onclick={() => selectStep2Mode('allday')}
                  onkeydown={handleSegKeyDown}
                  class="gm3-seg-tab truncate rounded-full px-1 py-1 text-center font-medium"
                  style="color: var(--text-secondary);"
                >
                  {d.quickadd.allDay}
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={step2Mode === 'task'}
                  tabindex={step2Mode === 'task' ? 0 : -1}
                  onclick={() => selectStep2Mode('task')}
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

            {#key step2Mode}
              <div class="gm3-seg-panel space-y-2">
                {#if step2Mode !== 'task'}
                  <!-- Date / Time Row -->
                  <div class="flex items-center gap-1.5">
                    <input
                      type="date"
                      bind:value={step2StartDate}
                      oninput={() => {
                        if (step2Mode !== 'allday' || !step2EndDate || step2EndDate < step2StartDate) {
                          step2EndDate = step2StartDate;
                        }
                      }}
                      aria-label={d.editor.startDate}
                      class="tabular-nums h-8 min-w-0 flex-1 rounded-lg border px-2 text-[11px]"
                      style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
                    />
                    {#if step2Mode === 'timed'}
                      <input
                        type="time"
                        bind:value={step2StartTime}
                        aria-label={d.editor.startTime}
                        class="tabular-nums h-8 w-[84px] shrink-0 rounded-lg border px-1.5 text-[11px]"
                        style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
                      />
                      <span class="text-[11px]" style="color: var(--text-muted);">–</span>
                      <input
                        type="time"
                        bind:value={step2EndTime}
                        aria-label={d.editor.endTime}
                        class="tabular-nums h-8 w-[84px] shrink-0 rounded-lg border px-1.5 text-[11px]"
                        style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
                      />
                    {:else}
                      <span class="text-[11px]" style="color: var(--text-muted);">–</span>
                      <input
                        type="date"
                        bind:value={step2EndDate}
                        aria-label={d.editor.endDate}
                        class="tabular-nums h-8 min-w-0 flex-1 rounded-lg border px-2 text-[11px]"
                        style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
                      />
                    {/if}
                  </div>

                  <!-- Target Calendar -->
                  <Dropdown
                    size="sm"
                    fullWidth={true}
                    triggerClass="bg-[var(--bg-elevated)]"
                    ariaLabel={d.quickadd.targetCalendar}
                    value={step2CalendarId}
                    leadingDotColor={step2CalDot}
                    options={calendarOptions}
                    onChange={(v) => (step2CalendarId = v)}
                  />

                  <!-- Location + Save -->
                  <div class="flex items-center gap-1.5">
                    <div
                      class="flex h-8 min-w-0 flex-1 items-center gap-1.5 rounded-lg border px-2"
                      style="background-color: var(--bg-elevated); border-color: var(--border-subtle);"
                    >
                      <MapPin size={13} class="shrink-0" style="color: var(--text-muted);" />
                      <input
                        type="text"
                        bind:value={step2Location}
                        placeholder={d.quickadd.locationPlaceholder}
                        class="min-w-0 flex-1 bg-transparent text-[12px] outline-none"
                        style="color: var(--text-primary);"
                      />
                    </div>
                    <button
                      type="submit"
                      disabled={creating || !quickTitle.trim()}
                      class="gm3-pressable shrink-0 rounded-full px-3.5 py-1.5 text-[12px] font-semibold disabled:opacity-45"
                      style="background-color: var(--accent); color: var(--on-accent);"
                    >
                      {creating ? d.common.loading : d.common.save}
                    </button>
                  </div>
                {:else}
                  <!-- Task Due Date (optional + clear) & Task List -->
                  <div class="flex items-center gap-1.5">
                    <div
                      class="flex h-8 min-w-0 flex-1 items-center gap-1 rounded-lg border px-2"
                      style="background-color: var(--bg-elevated); border-color: var(--border-subtle);"
                    >
                      <Calendar size={13} class="shrink-0" style="color: var(--text-muted);" />
                      <input
                        type="date"
                        bind:value={step2TaskDueDate}
                        aria-label={d.quickadd.taskDueOptional}
                        class="tabular-nums min-w-0 flex-1 bg-transparent text-[11px] outline-none"
                        style="color: var(--text-primary);"
                      />
                      {#if step2TaskDueDate}
                        <button
                          type="button"
                          onclick={() => (step2TaskDueDate = '')}
                          aria-label={d.quickadd.clearDate}
                          title={d.quickadd.clearDate}
                          class="gm3-hover-surface flex h-4 w-4 shrink-0 items-center justify-center rounded-full"
                          style="color: var(--text-muted);"
                        >
                          <X size={11} />
                        </button>
                      {/if}
                    </div>
                    <div class="min-w-0 flex-1">
                      <Dropdown
                        size="sm"
                        fullWidth={true}
                        triggerClass="bg-[var(--bg-elevated)]"
                        ariaLabel={d.quickadd.targetTaskList}
                        placeholder={d.quickadd.targetTaskList}
                        value={step2TaskListId}
                        options={taskListOptions}
                        onChange={(v) => (step2TaskListId = v)}
                      />
                    </div>
                  </div>

                  <!-- Task Notes + Save -->
                  <div class="flex items-center gap-1.5">
                    <div
                      class="flex h-8 min-w-0 flex-1 items-center gap-1.5 rounded-lg border px-2"
                      style="background-color: var(--bg-elevated); border-color: var(--border-subtle);"
                    >
                      <AlignLeft size={13} class="shrink-0" style="color: var(--text-muted);" />
                      <input
                        type="text"
                        bind:value={step2TaskNotes}
                        placeholder={d.quickadd.taskNotesPlaceholder}
                        class="min-w-0 flex-1 bg-transparent text-[12px] outline-none"
                        style="color: var(--text-primary);"
                      />
                    </div>
                    <button
                      type="submit"
                      disabled={creating || !quickTitle.trim()}
                      class="gm3-pressable shrink-0 rounded-full px-3.5 py-1.5 text-[12px] font-semibold disabled:opacity-45"
                      style="background-color: var(--accent); color: var(--on-accent);"
                    >
                      {creating ? d.common.loading : d.common.save}
                    </button>
                  </div>
                {/if}
              </div>
            {/key}

            {#if quickError}
              <p class="text-[11px] font-medium" style="color: var(--danger);">
                {quickError}
              </p>
            {/if}
          </div>
        {/if}
      </form>
    </div>
  {/key}
</div>
