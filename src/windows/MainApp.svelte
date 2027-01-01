<script lang="ts">
  import { onMount, tick } from 'svelte';
  import { AlertTriangle, Sparkles, X } from 'lucide-svelte';
  import { getCurrentWebview } from '@tauri-apps/api/webview';
  import { appStore, extractErrorMessage, isTauriRuntime } from '../lib/stores/app.svelte';
  import { resolveCalendarPalette } from '../lib/colors';
  import {
    getVisibleExportRange,
    i18n,
    icsImportFailedText,
    icsImportSummary,
    icsParseErrorText,
    toUtcRfc3339,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { createHorizontalSwipeController } from '../lib/swipe';
  import TopBar from '../components/TopBar.svelte';
  import LeftSidebar from '../components/LeftSidebar.svelte';
  import DayWeekGrid from '../components/DayWeekGrid.svelte';
  import MonthView from '../components/MonthView.svelte';
  import AgendaView from '../components/AgendaView.svelte';
  import EventPreviewPopover from '../components/EventPreviewPopover.svelte';
  import EventContextMenu from '../components/EventContextMenu.svelte';
  import EventDetailDrawer from '../components/EventDetailDrawer.svelte';
  import EventQuickCreatePopover, {
    type EventEditorDraft,
  } from '../components/EventQuickCreatePopover.svelte';
  import CalendarContextMenu from '../components/CalendarContextMenu.svelte';
  import TasksSidebar from '../components/TasksSidebar.svelte';
  import SettingsDrawer from '../components/SettingsDrawer.svelte';
  import SyncLogPanel from '../components/SyncLogPanel.svelte';
  import UndoToast from '../components/UndoToast.svelte';
  import { eventOccurrenceStart } from '../lib/eventOps';
  import type {
    AccountDto,
    CalendarRecord,
    EditScope,
    EventInstance,
    RsvpStatus,
  } from '../lib/types';

  const d = $derived(i18n.dict);

  let viewportWidth = $state(
    typeof window !== 'undefined' ? window.innerWidth : 1200,
  );
  let narrowAutoCollapsed = $derived(viewportWidth < 720);
  let showLeftSidebar = $derived(
    appStore.settings.leftSidebarOpen && !narrowAutoCollapsed,
  );

  let topBarRef: TopBar | undefined = $state();
  let mainEl: HTMLElement | undefined = $state();
  let swipeStageEl: HTMLDivElement | undefined = $state();

  // Active overlays & Floating Event Preview + Context Menu
  let previewEvent = $state<EventInstance | null>(null);
  let previewAnchorRect = $state<DOMRect | null>(null);
  let quickCreate = $state<{
    start: Date;
    end: Date;
    allDay: boolean;
    anchorRect: DOMRect | null;
  } | null>(null);
  let draftSlot = $state<{
    start: Date;
    end: Date;
    summary: string;
    colorHex: string;
  } | null>(null);
  let contextMenu = $state<{ event: EventInstance; x: number; y: number } | null>(null);

  let selectedEvent = $state<EventInstance | null>(null);
  let detailClosing = $state(false);
  let editorOpen = $state(false);
  let editorExisting = $state<EventInstance | null>(null);
  let editorInitialStart = $state<Date | null>(null);
  let editorInitialEnd = $state<Date | null>(null);
  let editorDraft = $state<EventEditorDraft | null>(null);

  let calendarRemModal = $state<CalendarRecord | null>(null);
  let calContextMenu = $state<{ calendar: CalendarRecord; x: number; y: number } | null>(null);
  let calFormModal = $state<{ open: boolean; existing: CalendarRecord | null }>({
    open: false,
    existing: null,
  });
  let calDeleteDialog = $state<CalendarRecord | null>(null);
  let icsImportOpen = $state(false);
  let icsImportPath = $state('');
  let settingsOpen = $state(false);
  let oauthWizardOpen = $state(false);

  let pendingDeleteEvent = $state<EventInstance | null>(null);
  let pendingMakeOneOff = $state<EventInstance | null>(null);
  let pendingBackupRestore = $state<string | null>(null);
  let pendingRemoveAccount = $state<AccountDto | null>(null);
  let pendingReschedule = $state<{
    ev: EventInstance;
    newStartAt: string;
    newEndAt: string;
    kind: 'move' | 'resize';
  } | null>(null);

  const activeEventKey = $derived(
    selectedEvent?.instanceKey ?? previewEvent?.instanceKey ?? null,
  );

  function syncRemappedEvent(cur: EventInstance): EventInstance | null {
    const resolvedId = appStore.resolveEventId(cur.eventId);
    const resolvedKey = cur.instanceKey.startsWith(`${cur.eventId}::`)
      ? `${resolvedId}::${cur.instanceKey.slice(cur.eventId.length + 2)}`
      : `${resolvedId}::${cur.startAt}`;
    const fresh =
      appStore.events.find((e) => e.instanceKey === cur.instanceKey) ??
      appStore.events.find((e) => e.instanceKey === resolvedKey) ??
      (resolvedId !== cur.eventId
        ? appStore.events.find((e) => e.eventId === resolvedId && e.startAt === cur.startAt)
        : undefined);
    if (fresh) {
      return fresh === cur ? null : fresh;
    }
    if (resolvedId !== cur.eventId || resolvedKey !== cur.instanceKey) {
      return { ...cur, eventId: resolvedId, instanceKey: resolvedKey };
    }
    return null;
  }

  // Keep active event overlays synchronized after background refresh or live ID remap
  $effect(() => {
    void appStore.remapRevision;
    void appStore.events;
    if (selectedEvent) {
      const next = syncRemappedEvent(selectedEvent);
      if (next) selectedEvent = next;
    }
    if (previewEvent) {
      const next = syncRemappedEvent(previewEvent);
      if (next) previewEvent = next;
    }
    if (contextMenu) {
      const next = syncRemappedEvent(contextMenu.event);
      if (next) contextMenu = { ...contextMenu, event: next };
    }
    if (pendingDeleteEvent) {
      const next = syncRemappedEvent(pendingDeleteEvent);
      if (next) pendingDeleteEvent = next;
    }
    if (pendingMakeOneOff) {
      const next = syncRemappedEvent(pendingMakeOneOff);
      if (next) pendingMakeOneOff = next;
    }
    if (pendingReschedule) {
      const next = syncRemappedEvent(pendingReschedule.ev);
      if (next) pendingReschedule = { ...pendingReschedule, ev: next };
    }
  });

  function syncRemappedCalendar(cur: CalendarRecord): CalendarRecord | null {
    const resolvedId = appStore.resolveCalendarId(cur.id);
    const fresh =
      appStore.calendars.find((c) => c.id === cur.id) ??
      appStore.calendars.find((c) => c.id === resolvedId);
    if (fresh) {
      return fresh === cur ? null : fresh;
    }
    if (resolvedId !== cur.id) {
      return { ...cur, id: resolvedId };
    }
    return null;
  }

  $effect(() => {
    void appStore.remapRevision;
    void appStore.calendars;
    if (calendarRemModal) {
      const next = syncRemappedCalendar(calendarRemModal);
      if (next) calendarRemModal = next;
    }
    if (calContextMenu) {
      const next = syncRemappedCalendar(calContextMenu.calendar);
      if (next) calContextMenu = { ...calContextMenu, calendar: next };
    }
    if (calFormModal.open && calFormModal.existing) {
      const next = syncRemappedCalendar(calFormModal.existing);
      if (next) calFormModal = { ...calFormModal, existing: next };
    }
    if (calDeleteDialog) {
      const next = syncRemappedCalendar(calDeleteDialog);
      if (next) calDeleteDialog = next;
    }
  });

  // Auto-focus an event passed via open_window / pendingFocus
  $effect(() => {
    void appStore.remapRevision;
    const focus = appStore.pendingFocus;
    if (!focus || appStore.loading) return;
    const parsedDate = Date.parse(focus.instanceStart);
    if (Number.isFinite(parsedDate)) {
      const target = new Date(parsedDate);
      if (target.toDateString() !== appStore.selectedDate.toDateString()) {
        appStore.setDate(target);
        return;
      }
    }
    const focusId = appStore.resolveEventId(focus.eventId);
    const found =
      appStore.events.find((e) => e.eventId === focusId || e.eventId === focus.eventId) ??
      appStore.upNextEvents.find((e) => e.eventId === focusId || e.eventId === focus.eventId);
    if (found) {
      appStore.pendingFocus = null;
      openDetail(found);
    }
  });

  onMount(() => {
    let cleanupStore: (() => void) | undefined;
    void appStore.init('main').then((fn) => {
      cleanupStore = fn;
    });

    let dragUnlisten: (() => void) | undefined;
    if (isTauriRuntime()) {
      void getCurrentWebview()
        .onDragDropEvent((event) => {
          if (event.payload.type === 'drop') {
            void handleDroppedIcsPaths(event.payload.paths);
          }
        })
        .then((unlisten) => {
          dragUnlisten = unlisten;
        });
    }

    const onResize = () => {
      viewportWidth = window.innerWidth;
    };
    window.addEventListener('resize', onResize);

    // Dismiss floating preview when clicking empty grid/sidebars (without blocking clicks on other event cards)
    let suppressedSlotDismiss = false;
    let suppressResetTimer: ReturnType<typeof setTimeout> | null = null;
    let suppressClickCleanup: (() => void) | null = null;

    const resetSuppressedDismiss = () => {
      suppressedSlotDismiss = false;
      if (suppressResetTimer !== null) {
        clearTimeout(suppressResetTimer);
        suppressResetTimer = null;
      }
      if (suppressClickCleanup) {
        suppressClickCleanup();
        suppressClickCleanup = null;
      }
    };

    const onPointerDown = (e: PointerEvent) => {
      if (!previewEvent && !quickCreate) return;
      const target = e.target as HTMLElement | null;
      if (!target) return;
      if (
        target.closest('[data-event-preview]') ||
        target.closest('[data-event-card]') ||
        target.closest('[data-event-context-menu]') ||
        target.closest('[data-quick-create-popover]') ||
        target.closest('[data-draft-slot]') ||
        target.closest('[data-ag-dropdown]')
      ) {
        return;
      }
      resetSuppressedDismiss();
      suppressedSlotDismiss = true;
      if (previewEvent) closePreview();
      if (quickCreate) closeQuickCreate();
      const onCaptureClick = () => {
        setTimeout(resetSuppressedDismiss, 0);
      };
      window.addEventListener('click', onCaptureClick, true);
      suppressClickCleanup = () => window.removeEventListener('click', onCaptureClick, true);
      suppressResetTimer = setTimeout(resetSuppressedDismiss, 350);
    };
    window.addEventListener('pointerdown', onPointerDown, true);

    const onWindowClick = (e: MouseEvent) => {
      const target = e.target instanceof Element ? e.target : null;
      if (!target || target.closest('.gm3-drawer-right')) return;
      if (settingsOpen && !target.closest('[data-settings-toggle]')) settingsOpen = false;
      if (selectedEvent) closeDetail();
    };
    window.addEventListener('click', onWindowClick, true);

    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        topBarRef?.focusSearch();
        return;
      }

      if (e.key === 'Escape') {
        if (e.defaultPrevented) return;
        if (icsImportOpen) {
          icsImportOpen = false;
          return;
        }
        if (calContextMenu) {
          calContextMenu = null;
          return;
        }
        if (contextMenu) {
          contextMenu = null;
          return;
        }
        if (calDeleteDialog) {
          calDeleteDialog = null;
          return;
        }
        if (calFormModal.open) {
          calFormModal = { open: false, existing: null };
          return;
        }
        if (pendingDeleteEvent) {
          pendingDeleteEvent = null;
          return;
        }
        if (pendingMakeOneOff) {
          pendingMakeOneOff = null;
          return;
        }
        if (pendingBackupRestore) {
          pendingBackupRestore = null;
          return;
        }
        if (pendingRemoveAccount) {
          pendingRemoveAccount = null;
          return;
        }
        if (pendingReschedule) {
          pendingReschedule = null;
          return;
        }
        if (appStore.pendingMigration) {
          appStore.pendingMigration = null;
          return;
        }
        if (oauthWizardOpen) {
          oauthWizardOpen = false;
          return;
        }
        if (calendarRemModal) {
          calendarRemModal = null;
          return;
        }
        if (editorOpen) {
          editorOpen = false;
          editorDraft = null;
          return;
        }
        if (quickCreate) {
          closeQuickCreate();
          return;
        }
        if (settingsOpen) {
          settingsOpen = false;
          return;
        }
        if (selectedEvent) {
          closeDetail();
          return;
        }
        if (previewEvent) {
          closePreview();
          return;
        }
        topBarRef?.closeMenus();
        return;
      }

      const target = e.target as HTMLElement | null;
      const inEditable =
        target?.tagName === 'INPUT' ||
        target?.tagName === 'TEXTAREA' ||
        target?.tagName === 'SELECT' ||
        target?.isContentEditable;
      if (inEditable || e.ctrlKey || e.metaKey || e.altKey) return;
      if (
        editorOpen ||
        quickCreate ||
        oauthWizardOpen ||
        calendarRemModal ||
        calFormModal.open ||
        calDeleteDialog ||
        icsImportOpen ||
        pendingDeleteEvent ||
        pendingMakeOneOff ||
        pendingBackupRestore ||
        pendingRemoveAccount ||
        pendingReschedule ||
        appStore.pendingMigration
      ) {
        return;
      }

      const key = e.key.toLowerCase();
      if (key === 'c') {
        e.preventDefault();
        openCreateModal();
      } else if (key === 'd') {
        e.preventDefault();
        appStore.setView('day');
      } else if (key === 'w') {
        e.preventDefault();
        appStore.setView('week');
      } else if (key === 'm') {
        e.preventDefault();
        appStore.setView('month');
      } else if (key === 'a') {
        e.preventDefault();
        appStore.setView('agenda');
      } else if (key === 't') {
        e.preventDefault();
        appStore.jumpToday();
      } else if (key === 's') {
        e.preventDefault();
        toggleLeftSidebar();
      } else if (key === 'r') {
        e.preventDefault();
        void appStore.syncNow();
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        appStore.stepPeriod(-1);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        appStore.stepPeriod(1);
      }
    };

    window.addEventListener('keydown', onKeyDown);

    // Touchpad 2-finger horizontal swipe navigation with continuous inertia lock
    const swipeCtrl = createHorizontalSwipeController({ quietUnlockMs: 200 });
    let swipeIdleTimer: ReturnType<typeof setTimeout> | null = null;
    let swipeQuietTimer: ReturnType<typeof setTimeout> | null = null;
    let swipeSnapTimer: ReturnType<typeof setTimeout> | null = null;

    const clearSwipeTimers = () => {
      if (swipeIdleTimer !== null) {
        clearTimeout(swipeIdleTimer);
        swipeIdleTimer = null;
      }
      if (swipeQuietTimer !== null) {
        clearTimeout(swipeQuietTimer);
        swipeQuietTimer = null;
      }
      if (swipeSnapTimer !== null) {
        clearTimeout(swipeSnapTimer);
        swipeSnapTimer = null;
      }
    };

    const scheduleQuietUnlock = () => {
      if (swipeQuietTimer !== null) clearTimeout(swipeQuietTimer);
      swipeQuietTimer = setTimeout(() => {
        swipeQuietTimer = null;
        swipeCtrl.onQuietTimeout();
      }, 200);
    };

    const canAnimateSwipe = () => {
      if (appStore.settings.animationMode !== 'full') return false;
      const osReduced =
        typeof window !== 'undefined' &&
        window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;
      const explicitFull =
        typeof document !== 'undefined' &&
        document.documentElement.dataset.motionExplicit === 'true';
      return !osReduced || explicitFull;
    };

    const snapBackSwipe = () => {
      if (!swipeStageEl) return;
      if (!canAnimateSwipe()) {
        swipeStageEl.style.transition = '';
        swipeStageEl.style.transform = '';
        return;
      }
      swipeStageEl.style.transition = 'transform 180ms var(--ease-out)';
      swipeStageEl.style.transform = 'translate3d(0px, 0, 0)';
      if (swipeSnapTimer !== null) clearTimeout(swipeSnapTimer);
      swipeSnapTimer = setTimeout(() => {
        swipeSnapTimer = null;
        if (swipeStageEl) {
          swipeStageEl.style.transition = '';
          swipeStageEl.style.transform = '';
        }
      }, 190);
    };

    const hasHorizontalScrollAncestor = (
      eventTarget: EventTarget | null,
      boundary: HTMLElement,
    ) => {
      let el = eventTarget instanceof HTMLElement ? eventTarget : null;
      while (el && el !== boundary) {
        if (el.scrollWidth > el.clientWidth + 1) {
          const ox = window.getComputedStyle(el).overflowX;
          if (ox === 'auto' || ox === 'scroll') return true;
        }
        el = el.parentElement;
      }
      return false;
    };

    const onMainWheel = (e: WheelEvent) => {
      if (e.ctrlKey || e.metaKey) return;
      if (
        editorOpen ||
        quickCreate ||
        settingsOpen ||
        oauthWizardOpen ||
        calendarRemModal ||
        calFormModal.open ||
        calDeleteDialog ||
        calContextMenu ||
        contextMenu ||
        pendingDeleteEvent ||
        pendingMakeOneOff ||
        pendingBackupRestore ||
        pendingRemoveAccount ||
        pendingReschedule ||
        appStore.pendingMigration
      ) {
        return;
      }
      if (appStore.currentView === 'agenda' && appStore.agendaScope === 'all') return;
      if (mainEl && hasHorizontalScrollAncestor(e.target, mainEl)) return;

      const res = swipeCtrl.onWheel({
        deltaX: e.deltaX,
        deltaY: e.deltaY,
        deltaMode: e.deltaMode,
        nowMs: e.timeStamp || performance.now(),
      });
      if (res.action === 'ignore') return;

      e.preventDefault();

      if (res.action === 'locked') {
        scheduleQuietUnlock();
        return;
      }

      if (swipeIdleTimer !== null) {
        clearTimeout(swipeIdleTimer);
        swipeIdleTimer = null;
      }
      if (swipeSnapTimer !== null) {
        clearTimeout(swipeSnapTimer);
        swipeSnapTimer = null;
      }

      if (res.action === 'commit') {
        if (swipeStageEl) {
          swipeStageEl.style.transition = '';
          swipeStageEl.style.transform = '';
        }
        if (previewEvent) closePreview();
        scheduleQuietUnlock();
        appStore.stepPeriod(res.stepDir);
        return;
      }

      if (canAnimateSwipe() && swipeStageEl) {
        const damped = Math.min(64, Math.abs(res.accumX) * 0.42);
        const tx = (res.accumX > 0 ? -1 : 1) * damped;
        swipeStageEl.style.transition = 'none';
        swipeStageEl.style.transform = `translate3d(${tx}px, 0, 0)`;
      }

      swipeIdleTimer = setTimeout(() => {
        swipeIdleTimer = null;
        swipeCtrl.reset();
        snapBackSwipe();
      }, 120);
    };

    const currentMainEl = mainEl;
    currentMainEl?.addEventListener('wheel', onMainWheel, { passive: false });

    // Expose slot guard closure check via helper ref
    slotDismissCheck = () => suppressedSlotDismiss;

    return () => {
      resetSuppressedDismiss();
      clearDetailCloseTimer();
      clearSwipeTimers();
      swipeCtrl.reset();
      currentMainEl?.removeEventListener('wheel', onMainWheel);
      window.removeEventListener('resize', onResize);
      window.removeEventListener('pointerdown', onPointerDown, true);
      window.removeEventListener('click', onWindowClick, true);
      window.removeEventListener('keydown', onKeyDown);
      dragUnlisten?.();
      cleanupStore?.();
    };
  });

  let slotDismissCheck: () => boolean = () => false;
  let detailCloseTimer: ReturnType<typeof setTimeout> | null = null;

  function clearDetailCloseTimer() {
    if (detailCloseTimer !== null) {
      clearTimeout(detailCloseTimer);
      detailCloseTimer = null;
    }
  }

  function toggleLeftSidebar() {
    void appStore.updateSettings({
      leftSidebarOpen: !appStore.settings.leftSidebarOpen,
    });
  }

  function toggleTasksSidebar() {
    void appStore.updateSettings({
      rightSidebarOpen: !appStore.settings.rightSidebarOpen,
    });
  }

  function closeQuickCreate() {
    quickCreate = null;
    draftSlot = null;
  }

  async function submitIcsImport(rawPath: string) {
    const path = rawPath.trim();
    icsImportPath = rawPath;
    icsImportOpen = false;
    if (!path) {
      appStore.showToast(d.ics.pathRequired);
      return;
    }
    try {
      const res = await ipc.importIcs({ path });
      appStore.showToast(icsImportSummary(i18n.lang, res.imported, res.skipped, res.failed));
      icsImportPath = '';
    } catch (err) {
      appStore.showToast(
        icsParseErrorText(i18n.lang, extractErrorMessage(err, d.ics.parseError)),
      );
    }
  }

  async function handleExportIcs() {
    try {
      const { start, end } = getVisibleExportRange(
        appStore.selectedDate,
        appStore.currentView,
        appStore.settings.weekStartsOn,
        appStore.agendaScope,
      );
      const path = await ipc.exportIcs({
        from: toUtcRfc3339(start),
        to: toUtcRfc3339(end),
      });
      appStore.showToast(`${d.ics.exportRange} · ${path}`);
    } catch (err) {
      appStore.showToast(
        icsImportFailedText(i18n.lang, extractErrorMessage(err, d.errors.generic)),
      );
    }
  }

  async function handleDroppedIcsPaths(paths: string[]) {
    const icsPaths = paths.filter((p) => p.toLowerCase().endsWith('.ics'));
    if (icsPaths.length === 0) return;
    let imported = 0;
    let skipped = 0;
    let failed = 0;
    let parseErr: string | null = null;
    for (const path of icsPaths) {
      try {
        const res = await ipc.importIcs({ path });
        imported += res.imported;
        skipped += res.skipped;
        failed += res.failed;
      } catch (err) {
        failed += 1;
        parseErr = extractErrorMessage(err, d.ics.parseError);
      }
    }
    if (imported === 0 && skipped === 0 && failed === 0) {
      appStore.showToast(icsParseErrorText(i18n.lang, d.ics.noEvents));
    } else if (imported === 0 && skipped === 0 && failed > 0) {
      appStore.showToast(icsParseErrorText(i18n.lang, parseErr ?? ''));
    } else {
      appStore.showToast(icsImportSummary(i18n.lang, imported, skipped, failed));
    }
  }

  async function openPreview(ev: EventInstance, anchorRect?: DOMRect) {
    clearDetailCloseTimer();
    closeQuickCreate();
    contextMenu = null;
    if (selectedEvent) {
      selectedEvent = null;
      detailClosing = false;
    }
    previewEvent = ev;
    if (anchorRect) {
      previewAnchorRect = anchorRect;
    } else {
      await tick();
      const el = document.querySelector(`[data-event-key="${CSS.escape(ev.instanceKey)}"]`);
      previewAnchorRect = el ? el.getBoundingClientRect() : null;
    }
  }

  function closePreview() {
    previewEvent = null;
    previewAnchorRect = null;
  }

  function openDetail(ev: EventInstance) {
    clearDetailCloseTimer();
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    detailClosing = false;
    selectedEvent = ev;
  }

  function closeDetail() {
    if (!selectedEvent) return;
    clearDetailCloseTimer();
    if (appStore.settings.animationMode === 'off') {
      selectedEvent = null;
      return;
    }
    detailClosing = true;
    detailCloseTimer = setTimeout(() => {
      detailCloseTimer = null;
      selectedEvent = null;
      detailClosing = false;
    }, 220);
  }

  function openCreateModal(start?: Date, end?: Date) {
    if (slotDismissCheck()) return;
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    editorExisting = null;
    editorDraft = null;
    if (start && end) {
      editorInitialStart = start;
      editorInitialEnd = end;
    } else {
      const base = new Date(appStore.selectedDate);
      const now = new Date();
      base.setHours(now.getHours() + 1, 0, 0, 0);
      editorInitialStart = base;
      editorInitialEnd = new Date(base.getTime() + 3600_000);
    }
    editorOpen = true;
  }

  function openQuickCreate(
    start?: Date,
    end?: Date,
    anchorRect?: DOMRect | null,
    dayAllDay = false,
  ) {
    if (slotDismissCheck()) return;
    clearDetailCloseTimer();
    closePreview();
    contextMenu = null;
    selectedEvent = null;
    detailClosing = false;
    editorOpen = false;
    editorDraft = null;
    let s: Date;
    let e: Date;
    if (start && end) {
      s = start;
      e = end;
    } else {
      const base = new Date(appStore.selectedDate);
      const now = new Date();
      base.setHours(now.getHours() + 1, 0, 0, 0);
      s = base;
      e = new Date(base.getTime() + 3600_000);
    }
    const targetCal = appStore.primaryCalendar ?? appStore.calendars[0];
    const colorHex = targetCal
      ? resolveCalendarPalette(targetCal.colorId, targetCal.backgroundColor, appStore.isDark)
          .solidBg
      : '#4986E7';
    quickCreate = {
      start: s,
      end: e,
      allDay: dayAllDay,
      anchorRect: anchorRect ?? null,
    };
    draftSlot = dayAllDay ? null : { start: s, end: e, summary: '', colorHex };
  }

  function openEditModal(ev: EventInstance) {
    clearDetailCloseTimer();
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    selectedEvent = null;
    detailClosing = false;
    editorExisting = ev;
    editorInitialStart = null;
    editorInitialEnd = null;
    editorDraft = null;
    editorOpen = true;
  }

  async function executeReschedule(
    ev: EventInstance,
    newStartAt: string,
    newEndAt: string,
    scope: EditScope,
    kind: 'move' | 'resize',
  ) {
    const oldStartAt = ev.startAt;
    const oldEndAt = ev.endAt;
    const updated = await appStore.updateEvent({
      eventId: ev.eventId,
      scope,
      instanceStart: ev.originalStartTime ?? ev.startAt,
      startAt: newStartAt,
      endAt: newEndAt,
      startTz: ev.startTz,
      endTz: ev.endTz,
    });

    if (updated && scope !== 'this_and_following') {
      const msg = kind === 'resize' ? d.detail.eventResized : d.detail.eventMoved;
      appStore.showToast(msg, async () => {
        await appStore.updateEvent({
          eventId: updated.eventId,
          scope: scope === 'all' ? 'all' : 'single',
          instanceStart: updated.originalStartTime ?? updated.startAt,
          startAt: oldStartAt,
          endAt: oldEndAt,
          startTz: ev.startTz,
          endTz: ev.endTz,
        });
      });
    }
  }

  function handleRescheduleRequest(
    ev: EventInstance,
    newStartAt: string,
    newEndAt: string,
    kind: 'move' | 'resize',
  ) {
    closeQuickCreate();
    closePreview();
    if (ev.isRecurring) {
      pendingReschedule = { ev, newStartAt, newEndAt, kind };
      return;
    }
    void executeReschedule(ev, newStartAt, newEndAt, 'all', kind);
  }

  async function executeDelete(ev: EventInstance, scope: EditScope) {
    const ok = await appStore.deleteEvent({
      eventId: ev.eventId,
      scope,
      instanceStart: ev.originalStartTime ?? ev.startAt,
    });
    if (ok) {
      if (selectedEvent?.eventId === ev.eventId) selectedEvent = null;
      if (previewEvent?.eventId === ev.eventId) closePreview();
      if (editorOpen && editorExisting?.eventId === ev.eventId) editorOpen = false;
      appStore.showToast(
        ev.isRecurring ? d.events.seriesDeletedUndo : d.detail.eventDeleted,
        ev.isRecurring
          ? async () => {
              await appStore.restoreDeletedEvent({
                eventId: ev.eventId,
                scope,
              });
            }
          : async () => {
              await appStore.createEvent({
                calendarId: ev.calendarId,
                summary: ev.summary,
                description: ev.description || undefined,
                location: ev.location || undefined,
                startAt: ev.startAt,
                endAt: ev.endAt,
                startTz: ev.startTz,
                endTz: ev.endTz,
                isAllDay: ev.isAllDay,
                colorId: ev.colorId,
                rrule: ev.rrule,
                useDefaultReminders: ev.useDefaultReminders,
                remindersOverrides: ev.useDefaultReminders
                  ? undefined
                  : ev.remindersOverrides,
                visibility: ev.visibility,
                transparency: ev.transparency,
              });
            },
      );
    }
  }

  function handleDeleteRequest(ev: EventInstance) {
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    if (ev.isRecurring) {
      pendingDeleteEvent = ev;
      return;
    }
    void executeDelete(ev, 'all');
  }

  async function executeDuplicate(ev: EventInstance) {
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    const copied = await appStore.duplicateEvent({
      eventId: ev.eventId,
      titleSuffix: d.detail.duplicateSuffix,
    });
    if (copied) {
      clearDetailCloseTimer();
      detailClosing = false;
      selectedEvent = copied;
    }
  }

  async function executeSkipOccurrence(ev: EventInstance) {
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    const updated = await appStore.skipEventOccurrence({
      eventId: ev.eventId,
      instanceStart: eventOccurrenceStart(ev),
    });
    if (updated) {
      clearDetailCloseTimer();
      detailClosing = false;
      selectedEvent = null;
    }
  }

  async function executeEndSeries(ev: EventInstance) {
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    const updated = await appStore.endSeriesEvent({
      eventId: ev.eventId,
      instanceStart: eventOccurrenceStart(ev),
    });
    if (updated) {
      clearDetailCloseTimer();
      detailClosing = false;
      selectedEvent = null;
    }
  }

  function handleMakeOneOffRequest(ev: EventInstance) {
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    pendingMakeOneOff = ev;
  }

  async function executeMakeOneOff(ev: EventInstance): Promise<boolean> {
    closeQuickCreate();
    closePreview();
    contextMenu = null;
    const updated = await appStore.makeOneOffEvent({ eventId: ev.eventId });
    if (updated) {
      clearDetailCloseTimer();
      detailClosing = false;
      selectedEvent = updated;
      return true;
    }
    return false;
  }

  async function executeRestoreBackup(rawPath: string): Promise<boolean> {
    const summary = await appStore.restoreBackup(rawPath);
    return summary !== null;
  }

  async function handleRsvp(ev: EventInstance, response: RsvpStatus) {
    const updated = await appStore.rsvpEvent({
      eventId: ev.eventId,
      instanceStart: ev.originalStartTime ?? ev.startAt,
      response,
      scope: ev.isRecurring ? 'single' : 'all',
    });
    if (updated) {
      if (selectedEvent?.instanceKey === ev.instanceKey) {
        selectedEvent = updated;
      }
      if (previewEvent?.instanceKey === ev.instanceKey) {
        previewEvent = updated;
      }
    }
  }

  const viewSlideClass = $derived(
    appStore.navDirection === 1
      ? 'gm3-date-slide-next'
      : appStore.navDirection === -1
        ? 'gm3-date-slide-prev'
        : 'gm3-view-stage',
  );
</script>

<div
  class="flex h-screen w-screen flex-col overflow-hidden"
  style="background-color: var(--bg-canvas); color: var(--text-primary);"
>
  <TopBar
    bind:this={topBarRef}
    onSelectEvent={(ev) => void openPreview(ev)}
    onCreateEvent={() => openCreateModal()}
    onOpenSettings={() => {
      closeQuickCreate();
      closePreview();
      settingsOpen = !settingsOpen;
    }}
    onToggleLeftSidebar={toggleLeftSidebar}
    onToggleTasks={toggleTasksSidebar}
  />

  <!-- Status Banners (Demo / Auth Expired / Error) -->
  {#if appStore.oauth.state === 'expired'}
    <div
      class="flex shrink-0 items-center justify-between gap-3 border-b px-4 py-1.5 text-[12px]"
      style="background-color: var(--warning-bg); border-color: var(--warning-border); color: var(--warning);"
    >
      <div class="flex items-center gap-2">
        <AlertTriangle size={14} />
        <span>{d.common.authExpiredBanner}</span>
      </div>
      <button
        type="button"
        onclick={() => (oauthWizardOpen = true)}
        class="gm3-pressable rounded-full px-3 py-0.5 font-semibold"
        style="background-color: var(--accent); color: var(--on-accent);"
      >
        {d.common.reconnectGoogle}
      </button>
    </div>
  {:else if appStore.isDemoMode}
    <div
      class="flex shrink-0 items-center justify-between gap-3 border-b px-4 py-1.5 text-[12px]"
      style="background-color: var(--bg-surface); border-color: var(--border-grid); color: var(--text-secondary);"
    >
      <div class="flex items-center gap-2">
        <Sparkles size={14} style="color: var(--accent);" />
        <span>{d.common.demoModeBanner}</span>
      </div>
      <button
        type="button"
        onclick={() => (oauthWizardOpen = true)}
        class="gm3-pressable shrink-0 rounded-full px-3 py-0.5 text-[12px] font-semibold"
        style="background-color: var(--accent-container); color: var(--on-accent-container);"
      >
        {d.common.connectGoogle}
      </button>
    </div>
  {/if}

  {#if appStore.errorBanner}
    <div
      role="alert"
      class="flex shrink-0 items-center justify-between gap-3 border-b px-4 py-1.5 text-[12px]"
      style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
    >
      <span>{appStore.errorBanner}</span>
      <button
        type="button"
        onclick={() => (appStore.errorBanner = null)}
        aria-label={d.common.close}
        class="rounded-full p-0.5"
      >
        <X size={14} />
      </button>
    </div>
  {/if}

  <!-- Workspace Body -->
  <div class="flex min-h-0 flex-1 overflow-hidden">
    <div
      class="gm3-left-sidebar-wrap"
      data-open={showLeftSidebar ? 'true' : 'false'}
      inert={!showLeftSidebar}
    >
      <div class="gm3-left-sidebar-inner">
        <LeftSidebar
          selectedEventKey={activeEventKey}
          onCreateEvent={() => openCreateModal()}
          onSelectEvent={(ev, rect) => void openPreview(ev, rect)}
          onContextEvent={(ev, x, y) => {
            calContextMenu = null;
            contextMenu = { event: ev, x, y };
          }}
          onCreateCalendar={() => {
            calContextMenu = null;
            contextMenu = null;
            calFormModal = { open: true, existing: null };
          }}
          onOpenCalendarMenu={(cal, x, y) => {
            contextMenu = null;
            calContextMenu = { calendar: cal, x, y };
          }}
        />
      </div>
    </div>

    <main bind:this={mainEl} class="relative z-0 isolate min-w-0 flex-1 overflow-hidden">
      <div bind:this={swipeStageEl} class="h-full">
        {#key `${appStore.currentView}-${appStore.navTransitionKey}`}
          <div class="h-full {viewSlideClass}">
            {#if appStore.currentView === 'day'}
            <DayWeekGrid
              daysCount={1}
              selectedEventKey={activeEventKey}
              {draftSlot}
              canStartSlotCreate={() => !slotDismissCheck()}
              onSelectEvent={(ev, rect) => void openPreview(ev, rect)}
              onContextEvent={(ev, x, y) => (contextMenu = { event: ev, x, y })}
              onSlotCreate={(s, e, rect) => openQuickCreate(s, e, rect)}
              onRescheduleEvent={handleRescheduleRequest}
            />
          {:else if appStore.currentView === 'week'}
            <DayWeekGrid
              daysCount={7}
              selectedEventKey={activeEventKey}
              {draftSlot}
              canStartSlotCreate={() => !slotDismissCheck()}
              onSelectEvent={(ev, rect) => void openPreview(ev, rect)}
              onContextEvent={(ev, x, y) => (contextMenu = { event: ev, x, y })}
              onSlotCreate={(s, e, rect) => openQuickCreate(s, e, rect)}
              onRescheduleEvent={handleRescheduleRequest}
            />
          {:else if appStore.currentView === 'month'}
            <MonthView
              selectedEventKey={activeEventKey}
              onSelectEvent={(ev, rect) => void openPreview(ev, rect)}
              onContextEvent={(ev, x, y) => (contextMenu = { event: ev, x, y })}
              onDayCreate={(day, rect) => {
                if (slotDismissCheck()) return;
                const s = new Date(day.getFullYear(), day.getMonth(), day.getDate(), 9, 0, 0, 0);
                const e = new Date(s.getTime() + 3600_000);
                openQuickCreate(s, e, rect, true);
              }}
              onJumpToDay={(day) => {
                appStore.setDate(day);
                appStore.setView('day');
              }}
            />
          {:else}
            <AgendaView
              selectedEventKey={activeEventKey}
              onSelectEvent={(ev, rect) => void openPreview(ev, rect)}
              onContextEvent={(ev, x, y) => (contextMenu = { event: ev, x, y })}
              onCreateEvent={() => openCreateModal()}
            />
          {/if}
          </div>
        {/key}
      </div>
    </main>

    <div
      class="gm3-right-sidebar-wrap"
      data-open={appStore.settings.rightSidebarOpen ? 'true' : 'false'}
      inert={!appStore.settings.rightSidebarOpen}
    >
      <div class="gm3-right-sidebar-inner">
        <TasksSidebar
          onClose={() => void appStore.updateSettings({ rightSidebarOpen: false })}
        />
      </div>
    </div>
  </div>

  <!-- Floating Event Preview (#7) -->
  {#if previewEvent}
    <EventPreviewPopover
      event={previewEvent}
      anchorRect={previewAnchorRect}
      onClose={closePreview}
      onExpand={openDetail}
      onEdit={openEditModal}
      onDelete={handleDeleteRequest}
      onRsvp={handleRsvp}
    />
  {/if}

  <!-- Floating Quick Create Popover (#2) -->
  {#if quickCreate}
    <EventQuickCreatePopover
      initialStart={quickCreate.start}
      initialEnd={quickCreate.end}
      initialAllDay={quickCreate.allDay}
      anchorRect={quickCreate.anchorRect}
      onDraftChange={(slot) => (draftSlot = slot)}
      onClose={closeQuickCreate}
      onSaved={() => {
        closeQuickCreate();
      }}
      onTaskSaved={() => {
        closeQuickCreate();
      }}
      onMoreOptions={(draft) => {
        closeQuickCreate();
        editorExisting = null;
        editorInitialStart = null;
        editorInitialEnd = null;
        editorDraft = draft;
        editorOpen = true;
      }}
    />
  {/if}

  <!-- Right-Click / More-Menu Calendar Context Menu -->
  {#if calContextMenu}
    <CalendarContextMenu
      calendar={calContextMenu.calendar}
      x={calContextMenu.x}
      y={calContextMenu.y}
      onClose={() => (calContextMenu = null)}
      onEdit={(cal) => (calFormModal = { open: true, existing: cal })}
      onReminders={(cal) => (calendarRemModal = cal)}
      onDelete={(cal) => (calDeleteDialog = cal)}
      onImportIcs={() => {
        icsImportOpen = true;
      }}
      onExportIcs={() => void handleExportIcs()}
    />
  {/if}

  <!-- Right-Click Event Context Menu (#9) -->
  {#if contextMenu}
    <EventContextMenu
      event={contextMenu.event}
      x={contextMenu.x}
      y={contextMenu.y}
      onClose={() => (contextMenu = null)}
      onEdit={openEditModal}
      onDelete={handleDeleteRequest}
    />
  {/if}

  <!-- Overlays -->
  {#if selectedEvent}
    <EventDetailDrawer
      event={selectedEvent}
      closing={detailClosing}
      onClose={closeDetail}
      onEdit={openEditModal}
      onDelete={handleDeleteRequest}
      onRsvp={handleRsvp}
      onDuplicate={(ev) => void executeDuplicate(ev)}
      onSkipOccurrence={(ev) => void executeSkipOccurrence(ev)}
      onEndSeries={(ev) => void executeEndSeries(ev)}
      onMakeOneOff={handleMakeOneOffRequest}
    />
  {/if}

  {#if editorOpen}
    {#await import('../components/EventEditorModal.svelte') then { default: EventEditorModal }}
    <EventEditorModal
      existing={editorExisting}
      initialStart={editorInitialStart}
      initialEnd={editorInitialEnd}
      initialDraft={editorDraft}
      onClose={() => {
        editorOpen = false;
        editorDraft = null;
      }}
      onSaved={(saved) => {
        clearDetailCloseTimer();
        detailClosing = false;
        editorOpen = false;
        editorDraft = null;
        selectedEvent = saved;
      }}
      onDeleteRequest={handleDeleteRequest}
    />
    {/await}
  {/if}

  {#if calendarRemModal}
    {#await import('../components/CalendarReminderModal.svelte') then { default: CalendarReminderModal }}
    <CalendarReminderModal
      calendar={calendarRemModal}
      onClose={() => (calendarRemModal = null)}
    />
    {/await}
  {/if}

  {#if calFormModal.open}
    {#await import('../components/CalendarFormModal.svelte') then { default: CalendarFormModal }}
    <CalendarFormModal
      existing={calFormModal.existing}
      onClose={() => (calFormModal = { open: false, existing: null })}
    />
    {/await}
  {/if}

  {#if calDeleteDialog}
    {#await import('../components/CalendarDeleteDialog.svelte') then { default: CalendarDeleteDialog }}
    <CalendarDeleteDialog
      calendar={calDeleteDialog}
      onClose={() => (calDeleteDialog = null)}
    />
    {/await}
  {/if}

  {#if icsImportOpen}
    {#await import('../components/IcsImportModal.svelte') then { default: IcsImportModal }}
    <IcsImportModal
      initialPath={icsImportPath}
      onSubmit={(p) => void submitIcsImport(p)}
      onClose={() => (icsImportOpen = false)}
    />
    {/await}
  {/if}

  {#if settingsOpen}
    <SettingsDrawer
      onClose={() => (settingsOpen = false)}
      onOpenOAuth={() => (oauthWizardOpen = true)}
      onRestoreBackup={(path) => (pendingBackupRestore = path.trim())}
      onRemoveAccount={(account) => (pendingRemoveAccount = account)}
    />
  {/if}

  {#if appStore.settings.logWindow}
    <SyncLogPanel settingsOpen={settingsOpen} />
  {/if}

  {#if oauthWizardOpen}
    {#await import('../components/OAuthWizardModal.svelte') then { default: OAuthWizardModal }}
    <OAuthWizardModal onClose={() => (oauthWizardOpen = false)} />
    {/await}
  {/if}

  {#if appStore.pendingMigration}
    {#await import('../components/MigrationModal.svelte') then { default: MigrationModal }}
    <MigrationModal
      prompt={appStore.pendingMigration}
      onDone={() => {
        appStore.pendingMigration = null;
      }}
    />
    {/await}
  {/if}

  {#if pendingDeleteEvent}
    {@const ev = pendingDeleteEvent}
    {#await import('../components/ScopeDialog.svelte') then { default: ScopeDialog }}
    <ScopeDialog
      mode="delete"
      allowThisAndFollowing={ev.canEditSchedule}
      onSelect={(scope) => {
        pendingDeleteEvent = null;
        void executeDelete(ev, scope);
      }}
      onCancel={() => (pendingDeleteEvent = null)}
    />
    {/await}
  {/if}

  {#if pendingMakeOneOff}
    {#await import('../components/MakeOneOffDialog.svelte') then { default: MakeOneOffDialog }}
    <MakeOneOffDialog
      event={pendingMakeOneOff}
      onConfirm={executeMakeOneOff}
      onClose={() => (pendingMakeOneOff = null)}
    />
    {/await}
  {/if}

  {#if pendingReschedule}
    {@const req = pendingReschedule}
    {#await import('../components/ScopeDialog.svelte') then { default: ScopeDialog }}
    <ScopeDialog
      mode="edit"
      allowThisAndFollowing={req.ev.canEditSchedule}
      onSelect={(scope) => {
        pendingReschedule = null;
        void executeReschedule(req.ev, req.newStartAt, req.newEndAt, scope, req.kind);
      }}
      onCancel={() => (pendingReschedule = null)}
    />
    {/await}
  {/if}

  {#if pendingBackupRestore}
    {#await import('../components/BackupRestoreDialog.svelte') then { default: BackupRestoreDialog }}
    <BackupRestoreDialog
      path={pendingBackupRestore}
      onConfirm={executeRestoreBackup}
      onClose={() => (pendingBackupRestore = null)}
    />
    {/await}
  {/if}

  {#if pendingRemoveAccount}
    {#await import('../components/AccountDeleteDialog.svelte') then { default: AccountDeleteDialog }}
    <AccountDeleteDialog
      account={pendingRemoveAccount}
      onClose={() => (pendingRemoveAccount = null)}
    />
    {/await}
  {/if}

  <UndoToast />
</div>
