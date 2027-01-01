import { events as tauriEvents, ipc } from '../ipc';
import type {
  AccountDto,
  AddAccountInput,
  AnimationMode,
  AppError,
  AppSettings,
  BackupInspect,
  BackupSummary,
  BusyRangeDto,
  CalendarRecord,
  CalendarView,
  CreateCalendarInput,
  CreateEventInput,
  CreateTaskInput,
  EditScope,
  EventInstance,
  EventTemplateDto,
  MigrationPromptDto,
  ObsidianStatusDto,
  RestoreSummary,
  OAuthStatusDto,
  RsvpStatus,
  SaveEventTemplateInput,
  SendUpdates,
  SyncConflictDto,
  SyncIssueDto,
  SyncIssueScope,
  SyncLogLineDto,
  SyncStatusDto,
  TaskbarHostStatus,
  TaskListRecord,
  TaskRecord,
  ToastFocusPayload,
  UpdateCalendarInput,
  UpdateEventInput,
  UpdateTaskInput,
} from '../types';
import {
  addDaysLocal,
  backupExportSummary,
  backupInspectSummary,
  backupRestoreSummary,
  fmt,
  getMonthGridDates,
  getWeekDates,
  i18n,
  startOfWeekLocal,
  toUtcRfc3339,
} from '../i18n.svelte';

const MOTION_EXPLICIT_STORAGE_KEY = 'gcal_motion_explicit';
const AGENDA_SCOPE_STORAGE_KEY = 'gcal_agenda_scope';

export type AgendaScope = 'range' | 'all';

function loadStoredAgendaScope(): AgendaScope {
  try {
    if (typeof localStorage !== 'undefined') {
      return localStorage.getItem(AGENDA_SCOPE_STORAGE_KEY) === 'all' ? 'all' : 'range';
    }
  } catch {
    // ignore storage errors
  }
  return 'range';
}

function getOsPrefersReducedMotion(): boolean {
  return (
    typeof window !== 'undefined' &&
    window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true
  );
}

function hasExplicitMotionChoice(): boolean {
  try {
    return (
      typeof localStorage !== 'undefined' &&
      localStorage.getItem(MOTION_EXPLICIT_STORAGE_KEY) === '1'
    );
  } catch {
    return false;
  }
}

function markExplicitMotionChoice(): void {
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(MOTION_EXPLICIT_STORAGE_KEY, '1');
    }
  } catch {
    // ignore storage errors
  }
}

export const DEFAULT_SETTINGS: AppSettings = {
  headerTitle: null,
  proxyUrl: '',
  obsidianEnabled: false,
  obsidianVaultPath: '',
  obsidianNoteFolder: '',
  language: 'en',
  theme: 'system',
  density: 'comfortable',
  animationMode: !hasExplicitMotionChoice() && getOsPrefersReducedMotion() ? 'minimal' : 'full',
  defaultView: 'week',
  weekStartsOn: 1,
  timeFormat: '24h',
  quickAddShortcut: 'Ctrl+Alt+N',
  autostart: true,
  snoozeMinutes: 5,
  dailyTasksReminderEnabled: true,
  dailyTasksReminderTime: '08:00',
  taskbarWidgetEnabled: true,
  taskbarPlacement: 'auto',
  showTasksInAllDay: true,
  leftSidebarOpen: true,
  rightSidebarOpen: false,
  logWindow: false,
};

export interface UndoToastItem {
  id: number;
  message: string;
  undoLabel?: string;
  onUndo?: () => Promise<void>;
  closing: boolean;
}

function resolveRemappedId(map: Map<string, string>, id: string): string {
  let cur = id;
  for (let i = 0; i < 8; i++) {
    const next = map.get(cur);
    if (!next || next === cur) break;
    cur = next;
  }
  return cur;
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function extractErrorMessage(err: unknown, fallback: string): string {
  if (typeof err === 'string') return err;
  if (err && typeof err === 'object') {
    const appErr = err as Partial<AppError>;
    if (typeof appErr.message === 'string' && appErr.message.length > 0) {
      return appErr.message;
    }
  }
  return fallback;
}

// UpNext window (today-1 .. today+4) shared by refreshUpNext and by the
// derivation from a covering events snapshot.
function getUpNextRange(): { start: Date; end: Date } {
  const now = new Date();
  const todayStart = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0);
  return {
    start: addDaysLocal(todayStart, -1),
    end: addDaysLocal(todayStart, 4),
  };
}

function parseInstanceBound(raw: string): number {
  if (/^\d{4}-\d{2}-\d{2}$/.test(raw)) {
    const [y, m, d] = raw.split('-').map(Number);
    return new Date(y, (m || 1) - 1, d || 1, 0, 0, 0, 0).getTime();
  }
  const parsed = Date.parse(raw);
  return Number.isNaN(parsed) ? 0 : parsed;
}

export function getVisibleQueryRange(
  anchor: Date,
  view: CalendarView,
  weekStartsOn: 0 | 1 | 6,
  agendaScope: AgendaScope = 'range',
): { start: Date; end: Date } {
  if (view === 'day') {
    const start = new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate(), 0, 0, 0, 0);
    return {
      start: addDaysLocal(start, -1),
      end: addDaysLocal(start, 2),
    };
  }
  if (view === 'week') {
    const weekStart = startOfWeekLocal(anchor, weekStartsOn);
    return {
      start: addDaysLocal(weekStart, -1),
      end: addDaysLocal(weekStart, 8),
    };
  }
  if (view === 'month') {
    const grid = getMonthGridDates(anchor, weekStartsOn);
    return {
      start: addDaysLocal(grid[0], -1),
      end: addDaysLocal(grid[grid.length - 1], 2),
    };
  }
  if (agendaScope === 'all') {
    const now = new Date();
    return {
      start: new Date(now.getFullYear() - 5, 0, 1, 0, 0, 0, 0),
      end: new Date(now.getFullYear() + 5, 11, 31, 23, 59, 59, 999),
    };
  }
  // agenda: show 21 days starting from anchor
  const start = new Date(anchor.getFullYear(), anchor.getMonth(), anchor.getDate(), 0, 0, 0, 0);
  return {
    start: addDaysLocal(start, -1),
    end: addDaysLocal(start, 22),
  };
}

class CalendarAppStore {
  settings = $state<AppSettings>({ ...DEFAULT_SETTINGS });
  calendars = $state<CalendarRecord[]>([]);
  taskLists = $state<TaskListRecord[]>([]);
  accounts = $state<AccountDto[]>([]);
  activeTaskListId = $state<string>('');
  tasks = $state<TaskRecord[]>([]);
  events = $state<EventInstance[]>([]);
  upNextEvents = $state<EventInstance[]>([]);
  completedTasksLoaded = $state<boolean>(false);
  conflicts = $state<SyncConflictDto[]>([]);
  syncIssues = $state<SyncIssueDto[]>([]);
  syncLogLines = $state<SyncLogLineDto[]>([]);
  backupSummary = $state<BackupSummary | null>(null);
  backupInspect = $state<BackupInspect | null>(null);
  restoreSummary = $state<RestoreSummary | null>(null);
  eventTemplates = $state<EventTemplateDto[]>([]);
  obsidian = $state<ObsidianStatusDto>({ enabled: false, vaultError: null, snapshot: null });
  busyRanges = $state<BusyRangeDto[]>([]);

  oauth = $state<OAuthStatusDto>({
    state: 'disconnected',
    accountEmail: null,
    accountName: null,
    hasClientCredentials: false,
    clientIdPreview: null,
    lastError: null,
  });

  sync = $state<SyncStatusDto>({
    state: 'idle',
    lastSyncedAt: null,
    pendingQueueCount: 0,
    openConflictsCount: 0,
    lastError: null,
  });

  taskbarHost = $state<TaskbarHostStatus>({
    mode: 'disabled',
    width: 0,
    height: 0,
    dpi: 96,
    reason: null,
  });

  pendingMigration = $state<MigrationPromptDto | null>(null);
  pendingFocus = $state<ToastFocusPayload | null>(null);
  isDemoMode = $state<boolean>(true);
  localTimeZone = $state<string>(
    typeof Intl !== 'undefined' ? Intl.DateTimeFormat().resolvedOptions().timeZone : 'UTC',
  );

  selectedDate = $state<Date>(new Date());
  currentView = $state<CalendarView>('week');
  agendaScope = $state<AgendaScope>(loadStoredAgendaScope());
  navDirection = $state<-1 | 0 | 1>(0);
  navTransitionKey = $state<number>(0);
  gridScrollTop = $state<number | null>(null);
  loading = $state<boolean>(true);
  eventsLoading = $state<boolean>(false);
  errorBanner = $state<string | null>(null);
  undoToast = $state<UndoToastItem | null>(null);

  nowMs = $state<number>(Date.now());
  systemPrefersDark = $state<boolean>(
    typeof window !== 'undefined' &&
      window.matchMedia?.('(prefers-color-scheme: dark)').matches === true,
  );

  isDark = $derived<boolean>(
    this.settings.theme === 'dark' ||
      (this.settings.theme === 'system' && this.systemPrefersDark),
  );

  selectedCalendarIds = $derived<string[]>(
    this.calendars.filter((c) => c.isSelected).map((c) => c.id),
  );

  primaryCalendar = $derived<CalendarRecord | undefined>(
    this.calendars.find((c) => c.isPrimary) ?? this.calendars[0],
  );

  openConflicts = $derived<SyncConflictDto[]>(
    this.conflicts.filter((c) => c.status === 'open'),
  );

  isSynced = $derived<boolean>(
    this.oauth.state === 'connected' &&
      this.sync.state === 'idle' &&
      Boolean(this.sync.lastSyncedAt) &&
      this.sync.pendingQueueCount === 0,
  );

  private toastTimer: ReturnType<typeof setTimeout> | null = null;
  private toastCloseTimer: ReturnType<typeof setTimeout> | null = null;
  private toastSeq = 0;
  private eventsQuerySeq = 0;
  private lastEventsRange: { startMs: number; endMs: number; seq: number } | null = null;
  private eventsInFlight: Promise<void> | null = null;
  private calendarIdRemaps = new Map<string, string>();
  private eventIdRemaps = new Map<string, string>();
  private taskIdRemaps = new Map<string, string>();
  remapRevision = $state(0);
  private unlisteners: (() => void)[] = [];

  resolveCalendarId(id: string): string {
    return resolveRemappedId(this.calendarIdRemaps, id);
  }

  resolveEventId(id: string): string {
    return resolveRemappedId(this.eventIdRemaps, id);
  }

  resolveTaskId(id: string): string {
    return resolveRemappedId(this.taskIdRemaps, id);
  }
  private tickTimer: ReturnType<typeof setInterval> | null = null;
  private mediaQuery: MediaQueryList | null = null;
  private reducedMotionQuery: MediaQueryList | null = null;
  private windowKind: 'main' | 'popover' | 'quickadd' = 'main';
  private dataChangedTimer: ReturnType<typeof setTimeout> | null = null;
  private pendingDataScopes = new Set<string>();
  private completedFetchInflight: Promise<void> | null = null;
  private syncStatusTimer: ReturnType<typeof setTimeout> | null = null;
  private pendingSyncStatus: SyncStatusDto | null = null;

  applyDocumentAttributes(): void {
    if (typeof document === 'undefined') return;
    const root = document.documentElement;
    root.dataset.theme = this.settings.theme;
    root.dataset.motion = this.settings.animationMode;
    if (this.settings.animationMode === 'full' && hasExplicitMotionChoice()) {
      root.dataset.motionExplicit = 'true';
    } else {
      delete root.dataset.motionExplicit;
    }
    root.dataset.density = this.settings.density;
    i18n.setLanguage(this.settings.language);
    if (this.windowKind === 'main') {
      document.title = this.settings.headerTitle?.trim() || i18n.dict.appName;
    }
  }

  async init(mode: 'main' | 'popover' | 'quickadd'): Promise<() => void> {
    this.windowKind = mode;
    this.loading = true;
    this.setupEnvironmentListeners();

    if (isTauriRuntime()) {
      await this.setupTauriEventListeners(mode);
      try {
        const boot = await ipc.getBootstrapState();
        this.hydrateFromBootstrap(boot, mode);
        if (mode === 'main') {
          await Promise.all([
            this.refreshEvents(),
            this.refreshUpNext(),
            this.refreshTasks(),
            this.refreshConflicts(),
            this.refreshSyncIssues(),
            this.refreshSyncLogLines(),
            this.refreshObsidian(),
            this.refreshBusyRanges(),
            this.refreshAccounts(),
          ]);
        } else if (mode === 'popover') {
          await this.refreshUpNext();
        } else if (mode === 'quickadd') {
          await this.refreshEventTemplates();
        }
      } catch (err) {
        this.errorBanner = extractErrorMessage(err, i18n.dict.errors.loadFailed);
      }
    } else {
      this.applyDocumentAttributes();
    }

    this.loading = false;
    return () => this.dispose();
  }

  private setupEnvironmentListeners(): void {
    if (typeof window !== 'undefined' && window.matchMedia) {
      this.mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
      this.systemPrefersDark = this.mediaQuery.matches;
      const onThemeChange = (e: MediaQueryListEvent) => {
        this.systemPrefersDark = e.matches;
      };
      this.mediaQuery.addEventListener('change', onThemeChange);
      this.unlisteners.push(() => this.mediaQuery?.removeEventListener('change', onThemeChange));

      this.reducedMotionQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
      const onMotionChange = (e: MediaQueryListEvent) => {
        if (!hasExplicitMotionChoice()) {
          void this.updateSettings({ animationMode: e.matches ? 'minimal' : 'full' });
        }
      };
      this.reducedMotionQuery.addEventListener('change', onMotionChange);
      this.unlisteners.push(() =>
        this.reducedMotionQuery?.removeEventListener('change', onMotionChange),
      );
    }

    this.tickTimer = setInterval(() => {
      this.nowMs = Date.now();
    }, 1000);
  }

  private async setupTauriEventListeners(mode: 'main' | 'popover' | 'quickadd'): Promise<void> {
    const un1 = await tauriEvents.onDataChanged((payload) => {
      this.enqueueDataChanged(payload.scopes, mode);
    });

    const un2 = await tauriEvents.onSyncStatus((status) => {
      this.sync = status;
      if (mode !== 'main') return;
      this.enqueueSyncStatusRefresh(status);
    });

    const un3 = await tauriEvents.onSettingsChanged((nextSettings) => {
      this.settings = nextSettings;
      this.applyDocumentAttributes();
      if (mode === 'main' && nextSettings.logWindow) {
        void this.refreshSyncLogLines();
      }
    });

    const un4 = await tauriEvents.onOAuthState((status) => {
      this.oauth = status;
    });

    const un5 = await tauriEvents.onMigrationPrompt((prompt) => {
      this.pendingMigration = prompt;
    });

    const un6 = await tauriEvents.onToastFocus((focus) => {
      this.pendingFocus = focus;
      if (mode === 'popover') {
        void this.refreshUpNext();
      }
    });

    const un8 = await tauriEvents.onObsidianChanged((status) => {
      if (mode === 'main') {
        this.obsidian = status;
      }
    });

    const un7 = await tauriEvents.onEntityRemapped(({ entityType, oldId, newId }) => {
      if (!oldId || !newId || oldId === newId) return;
      if (entityType === 'calendar') {
        this.calendarIdRemaps.set(oldId, newId);
        const remappedCals: CalendarRecord[] = [];
        const seenCalIds = new Set<string>();
        for (const c of this.calendars) {
          const resolvedCalId = c.id === oldId ? newId : this.resolveCalendarId(c.id);
          if (seenCalIds.has(resolvedCalId)) continue;
          seenCalIds.add(resolvedCalId);
          remappedCals.push(
            resolvedCalId !== c.id
              ? { ...c, id: resolvedCalId, provenance: 'google' }
              : c,
          );
        }
        this.calendars = remappedCals;
        const patchEventCalendar = (list: EventInstance[]): EventInstance[] =>
          list.map((ev) => {
            const nextCalId =
              ev.calendarId === oldId ? newId : this.resolveCalendarId(ev.calendarId);
            return nextCalId !== ev.calendarId ? { ...ev, calendarId: nextCalId } : ev;
          });
        this.events = patchEventCalendar(this.events);
        this.upNextEvents = patchEventCalendar(this.upNextEvents);
      } else if (entityType === 'event') {
        this.eventIdRemaps.set(oldId, newId);
        const patchEventList = (list: EventInstance[]): EventInstance[] =>
          list.map((ev) => {
            const nextEventId = ev.eventId === oldId ? newId : this.resolveEventId(ev.eventId);
            const nextMasterId =
              ev.masterEventId === oldId
                ? newId
                : ev.masterEventId
                  ? this.resolveEventId(ev.masterEventId)
                  : null;
            if (nextEventId === ev.eventId && nextMasterId === ev.masterEventId) {
              return ev;
            }
            const nextKey = ev.instanceKey.startsWith(`${ev.eventId}::`)
              ? `${nextEventId}${ev.instanceKey.slice(ev.eventId.length)}`
              : `${nextEventId}::${ev.startAt}`;
            return {
              ...ev,
              eventId: nextEventId,
              masterEventId: nextMasterId,
              instanceKey: nextKey,
            };
          });
        this.events = patchEventList(this.events);
        this.upNextEvents = patchEventList(this.upNextEvents);
        if (this.pendingFocus) {
          const resolvedFocus = this.resolveEventId(this.pendingFocus.eventId);
          if (resolvedFocus !== this.pendingFocus.eventId) {
            this.pendingFocus = { ...this.pendingFocus, eventId: resolvedFocus };
          }
        }
      } else if (entityType === 'task') {
        this.taskIdRemaps.set(oldId, newId);
        this.tasks = this.tasks.map((t) => {
          const resolved = this.resolveTaskId(t.id);
          return resolved !== t.id ? { ...t, id: resolved } : t;
        });
      }
      this.remapRevision += 1;
    });

    this.unlisteners.push(un1, un2, un3, un4, un5, un6, un7, un8);
  }

  private static readonly REFRESH_DEBOUNCE_MS = 120;

  private enqueueDataChanged(
    scopes: string[],
    mode: 'main' | 'popover' | 'quickadd',
  ): void {
    for (const scope of scopes) {
      this.pendingDataScopes.add(scope);
    }
    if (this.dataChangedTimer) return;
    this.dataChangedTimer = setTimeout(() => {
      this.dataChangedTimer = null;
      const merged = [...this.pendingDataScopes];
      this.pendingDataScopes.clear();
      void this.flushDataChanged(merged, mode);
    }, CalendarAppStore.REFRESH_DEBOUNCE_MS);
  }

  private async flushDataChanged(
    scopes: string[],
    mode: 'main' | 'popover' | 'quickadd',
  ): Promise<void> {
    const all = scopes.includes('all');
    if (all || scopes.includes('accounts')) {
      await this.refreshAccounts();
    }
    if (all || scopes.includes('calendars')) {
      // No dedicated list-calendars IPC; bootstrap is the only calendar source.
      try {
        const boot = await ipc.getBootstrapState();
        this.applyCalendarBootstrap(boot);
      } catch {
        // non-fatal: keep previously loaded calendars
      }
    } else if (scopes.includes('tasks') && this.taskLists.length === 0) {
      // Tasks-only scope: avoid a full bootstrap; list task lists directly.
      try {
        this.taskLists = await ipc.listTaskLists();
        this.fixActiveTaskListId();
      } catch {
        // non-fatal
      }
    }
    if (all || scopes.includes('events')) {
      if (mode === 'main') {
        await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      } else if (mode === 'popover') {
        await this.refreshUpNext();
      }
    }
    if ((all || scopes.includes('tasks')) && mode === 'main') {
      await this.refreshTasks();
    }
    if (mode === 'main') {
      if (all || scopes.includes('events') || scopes.includes('tasks')) {
        await this.refreshConflicts();
      }
      if (all || scopes.includes('calendars') || scopes.includes('events')) {
        void this.refreshBusyRanges();
      }
    }
  }

  private applyCalendarBootstrap(
    boot: Awaited<ReturnType<typeof ipc.getBootstrapState>>,
  ): void {
    this.calendars = boot.calendars;
    this.taskLists = boot.taskLists;
    this.fixActiveTaskListId();
    this.isDemoMode = boot.isDemoMode;
  }

  private fixActiveTaskListId(): void {
    if (!this.activeTaskListId || !this.taskLists.some((l) => l.id === this.activeTaskListId)) {
      const def = this.taskLists.find((l) => l.isDefault) ?? this.taskLists[0];
      this.activeTaskListId = def?.id ?? '';
    }
  }

  private enqueueSyncStatusRefresh(status: SyncStatusDto): void {
    this.pendingSyncStatus = status;
    if (this.syncStatusTimer) return;
    this.syncStatusTimer = setTimeout(() => {
      this.syncStatusTimer = null;
      const latest = this.pendingSyncStatus;
      this.pendingSyncStatus = null;
      void this.flushSyncStatusRefresh(latest);
    }, CalendarAppStore.REFRESH_DEBOUNCE_MS);
  }

  private async flushSyncStatusRefresh(status: SyncStatusDto | null): Promise<void> {
    const pending: Promise<unknown>[] = [this.refreshSyncIssues(), this.refreshBusyRanges()];
    if (this.settings.logWindow) {
      pending.push(this.refreshSyncLogLines());
    }
    await Promise.all(pending);
    if (status && status.openConflictsCount !== this.openConflicts.length) {
      await this.refreshConflicts();
    }
  }

  private hydrateFromBootstrap(
    boot: Awaited<ReturnType<typeof ipc.getBootstrapState>>,
    mode: 'main' | 'popover' | 'quickadd',
  ): void {
    const shouldAutoReduce =
      !hasExplicitMotionChoice() &&
      getOsPrefersReducedMotion() &&
      boot.settings.animationMode === 'full';
    this.settings = shouldAutoReduce
      ? { ...boot.settings, animationMode: 'minimal' }
      : boot.settings;
    if (shouldAutoReduce && isTauriRuntime()) {
      void ipc.updateSettings({ animationMode: 'minimal' });
    }
    if (mode === 'main') {
      this.currentView = boot.settings.defaultView;
    }
    this.calendars = boot.calendars;
    this.taskLists = boot.taskLists;
    if (!this.activeTaskListId || !boot.taskLists.some((l) => l.id === this.activeTaskListId)) {
      const def = boot.taskLists.find((l) => l.isDefault) ?? boot.taskLists[0];
      this.activeTaskListId = def?.id ?? '';
    }
    this.oauth = boot.oauth;
    this.sync = boot.sync;
    this.taskbarHost = boot.taskbarHost;
    this.pendingMigration = boot.pendingMigration;
    this.pendingFocus = boot.pendingFocus;
    this.isDemoMode = boot.isDemoMode;
    this.localTimeZone = boot.localTimeZone || this.localTimeZone;
    this.applyDocumentAttributes();
  }

  dispose(): void {
    if (this.tickTimer) {
      clearInterval(this.tickTimer);
      this.tickTimer = null;
    }
    if (this.toastTimer) clearTimeout(this.toastTimer);
    if (this.toastCloseTimer) clearTimeout(this.toastCloseTimer);
    if (this.dataChangedTimer) {
      clearTimeout(this.dataChangedTimer);
      this.dataChangedTimer = null;
    }
    if (this.syncStatusTimer) {
      clearTimeout(this.syncStatusTimer);
      this.syncStatusTimer = null;
    }
    this.pendingDataScopes.clear();
    this.pendingSyncStatus = null;
    for (const un of this.unlisteners) {
      try {
        un();
      } catch {
        // ignore unlisten failure on window teardown
      }
    }
    this.unlisteners = [];
  }

  async refreshEvents(): Promise<void> {
    const seq = ++this.eventsQuerySeq;
    if (!isTauriRuntime()) {
      this.eventsLoading = false;
      return;
    }
    const ids = this.selectedCalendarIds;
    if (ids.length === 0) {
      this.events = [];
      this.lastEventsRange = null;
      this.eventsLoading = false;
      return;
    }
    const { start, end } = getVisibleQueryRange(
      this.selectedDate,
      this.currentView,
      this.settings.weekStartsOn,
      this.agendaScope,
    );
    this.eventsLoading = true;
    const run = this.fetchEvents(seq, start, end, ids);
    this.eventsInFlight = run;
    try {
      await run;
    } finally {
      if (this.eventsInFlight === run) this.eventsInFlight = null;
    }
  }

  private async fetchEvents(
    seq: number,
    start: Date,
    end: Date,
    ids: string[],
  ): Promise<void> {
    try {
      const rows = await ipc.queryEventInstances({
        rangeStart: toUtcRfc3339(start),
        rangeEnd: toUtcRfc3339(end),
        calendarIds: ids,
      });
      if (seq !== this.eventsQuerySeq) return;
      this.events = rows;
      this.lastEventsRange = { startMs: start.getTime(), endMs: end.getTime(), seq };
      // Opportunistically satisfy refreshUpNext from the same snapshot when the
      // visible range fully covers the upNext window.
      this.syncUpNextFromEvents();
    } catch (err) {
      if (seq !== this.eventsQuerySeq) return;
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.loadFailed);
    } finally {
      if (seq === this.eventsQuerySeq) {
        this.eventsLoading = false;
      }
    }
  }

  // Derives upNextEvents from the current events snapshot when (and only when) the
  // last applied events query fully covers the upNext window. Returns true when derived.
  private syncUpNextFromEvents(): boolean {
    const range = this.lastEventsRange;
    if (!range || range.seq !== this.eventsQuerySeq) return false;
    const upNext = getUpNextRange();
    const startMs = upNext.start.getTime();
    const endMs = upNext.end.getTime();
    if (range.startMs > startMs || range.endMs < endMs) return false;
    this.upNextEvents = this.events.filter((ev) => {
      const evEnd = parseInstanceBound(ev.endAt);
      const evStart = parseInstanceBound(ev.startAt);
      return evEnd > startMs && evStart < endMs;
    });
    return true;
  }

  async refreshUpNext(): Promise<void> {
    if (!isTauriRuntime()) return;
    // If an events query is in flight, wait for it so a covering snapshot can be
    // reused instead of issuing a duplicate IPC query.
    const inflight = this.eventsInFlight;
    if (inflight) {
      try {
        await inflight;
      } catch {
        // non-fatal: fall through to derivation/fetch below
      }
    }
    if (this.syncUpNextFromEvents()) return;
    const ids = this.selectedCalendarIds;
    if (ids.length === 0) {
      this.upNextEvents = [];
      return;
    }
    const { start, end } = getUpNextRange();
    try {
      this.upNextEvents = await ipc.queryEventInstances({
        rangeStart: toUtcRfc3339(start),
        rangeEnd: toUtcRfc3339(end),
        calendarIds: ids,
      });
    } catch {
      // non-fatal
    }
  }

  // Default refresh fetches open tasks only. Pass `includeCompleted: true` to load
  // (or keep) completed tasks, or use refreshCompletedTasks() for the lazy path.
  // When called without arguments, the current loaded-mode is preserved so
  // create/toggle/update/delete flows don't silently drop an open completed list.
  async refreshTasks(includeCompleted?: boolean): Promise<void> {
    if (!isTauriRuntime()) return;
    const wantCompleted = includeCompleted ?? this.completedTasksLoaded;
    try {
      this.tasks = await ipc.listTasks({
        taskListId: this.activeTaskListId || undefined,
        includeCompleted: wantCompleted,
      });
      this.completedTasksLoaded = wantCompleted;
    } catch {
      // non-fatal
    }
  }

  // Lazily loads completed tasks (once) for the "Show completed" accordion.
  async refreshCompletedTasks(): Promise<void> {
    if (this.completedTasksLoaded) return;
    if (this.completedFetchInflight) return this.completedFetchInflight;
    this.completedFetchInflight = this.refreshTasks(true).finally(() => {
      this.completedFetchInflight = null;
    });
    return this.completedFetchInflight;
  }

  async refreshConflicts(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.conflicts = await ipc.listConflicts({ includeResolved: false });
    } catch {
      // non-fatal
    }
  }

  async refreshSyncIssues(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.syncIssues = await ipc.listSyncIssues();
    } catch {
      // non-fatal
    }
  }

  async refreshSyncLogLines(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.syncLogLines = await ipc.listSyncLogLines();
    } catch {
      // non-fatal
    }
  }

  async refreshObsidian(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.obsidian = await ipc.obsidianStatus();
    } catch {
      // non-fatal
    }
  }

  async refreshBusyRanges(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.busyRanges = await ipc.getBusyRanges();
    } catch {
      // non-fatal
    }
  }

  async refreshAccounts(): Promise<void> {
    if (!isTauriRuntime()) {
      this.accounts = [];
      return;
    }
    try {
      this.accounts = await ipc.listAccounts();
    } catch {
      // non-fatal
    }
  }

  async refreshEventTemplates(): Promise<void> {
    if (!isTauriRuntime()) {
      this.eventTemplates = [];
      return;
    }
    try {
      this.eventTemplates = await ipc.listEventTemplates();
    } catch {
      this.eventTemplates = [];
    }
  }

  async rescanObsidian(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.obsidian = await ipc.obsidianRescan();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async refreshTaskbarHostStatus(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.taskbarHost = await ipc.getTaskbarHostStatus();
    } catch {
      // ignore
    }
  }

  setDate(date: Date, explicitDir?: -1 | 0 | 1): void {
    const next = new Date(date.getFullYear(), date.getMonth(), date.getDate());
    const prev = this.selectedDate;
    if (next.getTime() !== prev.getTime()) {
      const dir =
        explicitDir !== undefined
          ? explicitDir
          : next.getTime() > prev.getTime()
            ? 1
            : -1;
      this.navDirection = dir;
      this.navTransitionKey += 1;
    }
    this.selectedDate = next;
    void this.refreshEvents();
  }

  setView(view: CalendarView): void {
    if (this.currentView !== view) {
      this.navDirection = 0;
      this.navTransitionKey += 1;
    }
    this.currentView = view;
    void this.refreshEvents();
  }

  setAgendaScope(scope: AgendaScope): void {
    this.agendaScope = scope;
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem(AGENDA_SCOPE_STORAGE_KEY, scope);
      }
    } catch {
      // ignore storage errors
    }
    if (this.currentView === 'agenda') {
      void this.refreshEvents();
    }
  }

  jumpToday(): void {
    this.setDate(new Date());
  }

  stepPeriod(delta: number): void {
    const d = this.selectedDate;
    const dir: -1 | 1 = delta >= 0 ? 1 : -1;
    if (this.currentView === 'day') {
      this.setDate(addDaysLocal(d, delta), dir);
    } else if (this.currentView === 'week') {
      this.setDate(addDaysLocal(d, delta * 7), dir);
    } else if (this.currentView === 'month') {
      this.setDate(new Date(d.getFullYear(), d.getMonth() + delta, 1), dir);
    } else {
      this.setDate(addDaysLocal(d, delta * 7), dir);
    }
  }

  async setExplicitAnimationMode(mode: AnimationMode): Promise<void> {
    markExplicitMotionChoice();
    await this.updateSettings({ animationMode: mode });
  }

  async updateSettings(patch: Partial<AppSettings>): Promise<void> {
    const prev = { ...this.settings };
    this.settings = { ...this.settings, ...patch };
    this.applyDocumentAttributes();
    if (patch.weekStartsOn !== undefined) {
      void this.refreshEvents();
    }
    if (!isTauriRuntime()) return;
    try {
      const saved = await ipc.updateSettings(patch);
      this.settings = saved;
      this.applyDocumentAttributes();
      if (patch.taskbarWidgetEnabled !== undefined || patch.taskbarPlacement !== undefined) {
        setTimeout(() => void this.refreshTaskbarHostStatus(), 250);
      }
      if (
        patch.obsidianEnabled !== undefined ||
        patch.obsidianVaultPath !== undefined ||
        patch.obsidianNoteFolder !== undefined
      ) {
        await this.refreshObsidian();
      }
      if (patch.logWindow !== undefined && saved.logWindow) {
        await this.refreshSyncLogLines();
      }
    } catch (err) {
      this.settings = prev;
      this.applyDocumentAttributes();
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async createCalendar(input: CreateCalendarInput): Promise<CalendarRecord | null> {
    if (!isTauriRuntime()) return null;
    try {
      const created = await ipc.createCalendar(input);
      if (this.calendars.some((c) => c.id === created.id)) {
        this.calendars = this.calendars.map((c) => (c.id === created.id ? created : c));
      } else {
        this.calendars = [...this.calendars, created];
      }
      return created;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async updateCalendar(input: UpdateCalendarInput): Promise<CalendarRecord | null> {
    if (!isTauriRuntime()) return null;
    try {
      const resolvedCalendarId = this.resolveCalendarId(input.calendarId);
      const updated = await ipc.updateCalendar({
        ...input,
        calendarId: resolvedCalendarId,
      });
      this.calendars = this.calendars.map((c) =>
        c.id === updated.id || c.id === input.calendarId || c.id === resolvedCalendarId
          ? updated
          : c,
      );
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return updated;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async addAccount(input: AddAccountInput): Promise<AccountDto | null> {
    if (!isTauriRuntime()) return null;
    try {
      const created = await ipc.addAccount(input);
      if (this.accounts.some((a) => a.id === created.id)) {
        this.accounts = this.accounts.map((a) => (a.id === created.id ? created : a));
      } else {
        this.accounts = [...this.accounts, created];
      }
      this.showToast(fmt(i18n.dict.settings.accountAddedToast, { email: created.accountEmail }));
      return created;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async removeAccount(accountId: string): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    try {
      const email = this.accounts.find((a) => a.id === accountId)?.accountEmail ?? accountId;
      await ipc.removeAccount({ accountId });
      this.accounts = this.accounts.filter((a) => a.id !== accountId);
      this.showToast(fmt(i18n.dict.settings.accountRemovedToast, { email }));
      return true;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return false;
    }
  }

  async deleteCalendar(calendarId: string): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    try {
      const resolvedCalendarId = this.resolveCalendarId(calendarId);
      await ipc.deleteCalendar({ calendarId: resolvedCalendarId });
      this.calendars = this.calendars.filter(
        (c) => c.id !== calendarId && c.id !== resolvedCalendarId,
      );
      this.events = this.events.filter(
        (ev) => ev.calendarId !== calendarId && ev.calendarId !== resolvedCalendarId,
      );
      this.upNextEvents = this.upNextEvents.filter(
        (ev) => ev.calendarId !== calendarId && ev.calendarId !== resolvedCalendarId,
      );
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return true;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return false;
    }
  }

  async createEvent(input: CreateEventInput): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const created = await ipc.createEvent({
        ...input,
        calendarId: this.resolveCalendarId(input.calendarId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return created;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async updateEvent(input: UpdateEventInput): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const updated = await ipc.updateEvent({
        ...input,
        eventId: this.resolveEventId(input.eventId),
        calendarId: input.calendarId ? this.resolveCalendarId(input.calendarId) : undefined,
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return updated;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async deleteEvent(params: {
    eventId: string;
    scope: EditScope;
    instanceStart?: string;
    sendUpdates?: SendUpdates;
  }): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    try {
      await ipc.deleteEvent({
        ...params,
        eventId: this.resolveEventId(params.eventId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return true;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return false;
    }
  }

  async restoreDeletedEvent(params: { eventId: string; scope: EditScope }): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    try {
      await ipc.restoreDeletedEvent({
        eventId: this.resolveEventId(params.eventId),
        scope: params.scope,
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return true;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return false;
    }
  }

  async rsvpEvent(params: {
    eventId: string;
    instanceStart?: string;
    response: RsvpStatus;
    scope?: EditScope;
  }): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const updated = await ipc.rsvpEvent({
        ...params,
        eventId: this.resolveEventId(params.eventId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return updated;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async duplicateEvent(params: {
    eventId: string;
    titleSuffix: string;
  }): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const copied = await ipc.duplicateEvent({
        ...params,
        eventId: this.resolveEventId(params.eventId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return copied;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async makeOneOffEvent(params: {
    eventId: string;
    sendUpdates?: SendUpdates;
  }): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const updated = await ipc.makeOneOffEvent({
        ...params,
        eventId: this.resolveEventId(params.eventId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return updated;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async skipEventOccurrence(params: {
    eventId: string;
    instanceStart: string;
    sendUpdates?: SendUpdates;
  }): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const updated = await ipc.skipEventOccurrence({
        ...params,
        eventId: this.resolveEventId(params.eventId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return updated;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async endSeriesEvent(params: {
    eventId: string;
    instanceStart: string;
    sendUpdates?: SendUpdates;
  }): Promise<EventInstance | null> {
    if (!isTauriRuntime()) return null;
    try {
      const updated = await ipc.endSeriesEvent({
        ...params,
        eventId: this.resolveEventId(params.eventId),
      });
      await Promise.all([this.refreshEvents(), this.refreshUpNext()]);
      return updated;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async createTask(input: CreateTaskInput): Promise<TaskRecord | null> {
    if (!isTauriRuntime()) return null;
    try {
      const created = await ipc.createTask(input);
      await this.refreshTasks();
      return created;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async toggleTask(taskId: string, completed: boolean): Promise<void> {
    const resolvedId = this.resolveTaskId(taskId);
    // Optimistic update so rapid consecutive clicks are never blocked
    this.tasks = this.tasks.map((t) =>
      t.id === taskId || t.id === resolvedId
        ? {
            ...t,
            status: completed ? 'completed' : 'needsAction',
            completedAt: completed ? new Date().toISOString() : null,
          }
        : t,
    );
    if (!isTauriRuntime()) return;
    try {
      await ipc.toggleTask({ taskId: resolvedId, completed });
      if (completed) {
        // Keep the just-checked task in the list so the completion animation
        // finishes and the completed accordion (if open) stays accurate.
        await this.refreshTasks(true);
      } else {
        void this.refreshTasks();
      }
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      await this.refreshTasks();
    }
  }

  async updateTask(input: UpdateTaskInput): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      await ipc.updateTask({
        ...input,
        taskId: this.resolveTaskId(input.taskId),
      });
      await this.refreshTasks();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async deleteTask(taskId: string): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      await ipc.deleteTask({ taskId: this.resolveTaskId(taskId) });
      await this.refreshTasks();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async saveEventTemplate(input: SaveEventTemplateInput): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    try {
      const id = await ipc.saveEventTemplate(input);
      await this.refreshEventTemplates();
      return id;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async deleteEventTemplate(template: EventTemplateDto): Promise<boolean> {
    if (!isTauriRuntime()) return false;
    const snapshot: EventTemplateDto = { ...template };
    try {
      await ipc.deleteEventTemplate({ id: template.id });
      await this.refreshEventTemplates();
      this.showToast(i18n.dict.templates.deletedUndo, async () => {
        try {
          await ipc.restoreEventTemplate({ template: snapshot });
          await this.refreshEventTemplates();
        } catch (err) {
          this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
        }
      });
      return true;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return false;
    }
  }

  async syncNow(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      this.sync = await ipc.syncNow();
      await Promise.all([this.refreshSyncIssues(), this.refreshSyncLogLines()]);
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.generic);
    }
  }

  async restoreConflict(conflictId: string): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      await ipc.restoreConflict({ conflictId });
      await Promise.all([this.refreshConflicts(), this.refreshEvents(), this.refreshTasks()]);
      this.showToast(i18n.dict.settings.conflictRestored);
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async dismissConflict(conflictId: string): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      await ipc.dismissConflict({ conflictId });
      await this.refreshConflicts();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async clearSyncIssue(scope: SyncIssueScope, targetId: string): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      await ipc.clearSyncIssue({ scope, targetId });
      await this.refreshSyncIssues();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async clearSyncLogLines(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      await ipc.clearSyncLogLines();
      await this.refreshSyncLogLines();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
    }
  }

  async defaultBackupPath(): Promise<string | null> {
    if (!isTauriRuntime()) return null;
    try {
      return await ipc.defaultBackupPath();
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.generic);
      return null;
    }
  }

  async exportBackup(rawPath: string): Promise<BackupSummary | null> {
    if (!isTauriRuntime()) return null;
    const path = rawPath.trim();
    if (!path) {
      this.errorBanner = i18n.dict.backup.pathRequired;
      return null;
    }
    try {
      const summary = await ipc.exportBackup({ path });
      this.backupSummary = summary;
      this.showToast(backupExportSummary(i18n.lang, summary));
      return summary;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  async inspectBackup(rawPath: string): Promise<BackupInspect | null> {
    if (!isTauriRuntime()) return null;
    const path = rawPath.trim();
    if (!path) {
      this.errorBanner = i18n.dict.backup.pathRequired;
      return null;
    }
    try {
      const inspect = await ipc.inspectBackup({ path });
      this.backupInspect = inspect;
      this.showToast(backupInspectSummary(i18n.lang, inspect));
      return inspect;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.loadFailed);
      return null;
    }
  }

  async restoreBackup(rawPath: string): Promise<RestoreSummary | null> {
    if (!isTauriRuntime()) return null;
    const path = rawPath.trim();
    if (!path) {
      this.errorBanner = i18n.dict.backup.pathRequired;
      return null;
    }
    try {
      const summary = await ipc.restoreBackup({ path });
      this.restoreSummary = summary;
      await this.refreshAfterRestore();
      this.showToast(backupRestoreSummary(i18n.lang, summary));
      return summary;
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.saveFailed);
      return null;
    }
  }

  private async refreshAfterRestore(): Promise<void> {
    if (!isTauriRuntime()) return;
    try {
      const boot = await ipc.getBootstrapState();
      this.hydrateFromBootstrap(boot, this.windowKind);
      await Promise.all([
        this.refreshEvents(),
        this.refreshUpNext(),
        this.refreshTasks(),
        this.refreshConflicts(),
        this.refreshSyncIssues(),
        this.refreshSyncLogLines(),
        this.refreshObsidian(),
        this.refreshBusyRanges(),
        this.refreshEventTemplates(),
        this.refreshAccounts(),
      ]);
    } catch (err) {
      this.errorBanner = extractErrorMessage(err, i18n.dict.errors.loadFailed);
    }
  }

  showToast(message: string, onUndo?: () => Promise<void>): void {
    if (this.toastTimer) clearTimeout(this.toastTimer);
    if (this.toastCloseTimer) clearTimeout(this.toastCloseTimer);
    const id = ++this.toastSeq;
    this.undoToast = {
      id,
      message,
      undoLabel: onUndo ? i18n.dict.common.undo : undefined,
      onUndo,
      closing: false,
    };
    this.toastTimer = setTimeout(() => {
      this.dismissToast();
    }, 5500);
  }

  dismissToast(): void {
    if (!this.undoToast) return;
    if (this.toastTimer) {
      clearTimeout(this.toastTimer);
      this.toastTimer = null;
    }
    if (this.settings.animationMode === 'off') {
      this.undoToast = null;
      return;
    }
    this.undoToast = { ...this.undoToast, closing: true };
    this.toastCloseTimer = setTimeout(() => {
      this.undoToast = null;
    }, 180);
  }

  async triggerUndo(): Promise<void> {
    const fn = this.undoToast?.onUndo;
    this.dismissToast();
    if (fn) {
      await fn();
    }
  }

  getVisibleWeekDates(): Date[] {
    return getWeekDates(this.selectedDate, this.settings.weekStartsOn);
  }
}

export const appStore = new CalendarAppStore();
