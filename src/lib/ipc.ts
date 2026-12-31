import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { openUrl } from '@tauri-apps/plugin-opener';
import type {
  AccountDto,
  AddAccountInput,
  AppSettings,
  BackupInspect,
  BackupSummary,
  BootstrapStateDto,
  BusyRangeDto,
  CalendarRecord,
  CreateCalendarInput,
  CreateEventInput,
  CreateTaskInput,
  DataChangedPayload,
  DiscardResultDto,
  EditScope,
  EntityRemappedPayload,
  EventInstance,
  EventTemplateDto,
  FtsSearchResult,
  IcsImportResultDto,
  MigrationPromptDto,
  MigrationResultDto,
  ObsidianStatusDto,
  OAuthStatusDto,
  PopoverShownPayload,
  RestoreSummary,
  RsvpStatus,
  SavedSearchDto,
  SendUpdates,
  SyncConflictDto,
  SyncIssueDto,
  SyncIssueScope,
  SyncLogLineDto,
  SyncStatusDto,
  TaskListRecord,
  TaskRecord,
  TaskbarHostStatus,
  ToastFocusPayload,
  UpdateCalendarInput,
  UpdateEventInput,
  UpdateTaskInput,
  WindowKind,
} from './types';

export const ipc = {
  getBootstrapState: () => invoke<BootstrapStateDto>('get_bootstrap_state'),

  queryEventInstances: (params: {
    rangeStart: string;
    rangeEnd: string;
    calendarIds?: string[];
  }) => invoke<EventInstance[]>('query_event_instances', params),

  searchFts: (params: { query: string; limit?: number }) =>
    invoke<FtsSearchResult>('search_fts', params),

  listSavedSearches: () => invoke<SavedSearchDto[]>('list_saved_searches'),

  saveSavedSearch: (params: { name: string; query: string; filterJson: string }) =>
    invoke<string>('save_saved_search', params),

  deleteSavedSearch: (params: { id: string }) =>
    invoke<void>('delete_saved_search', params),

  listEventTemplates: () => invoke<EventTemplateDto[]>('list_event_templates'),

  saveEventTemplate: (params: {
    name: string;
    title: string;
    description?: string;
    location?: string;
    durationMinutes?: number;
    colorId?: string | null;
    calendarId?: string | null;
    recurrence?: string | null;
    remindersJson?: string | null;
  }) => invoke<string>('save_event_template', params),

  deleteEventTemplate: (params: { id: string }) =>
    invoke<void>('delete_event_template', params),

  restoreEventTemplate: (params: { template: EventTemplateDto }) =>
    invoke<void>('restore_event_template', params),

  restoreDeletedEvent: (params: { eventId: string; scope: EditScope }) =>
    invoke<void>('restore_deleted_event', params),

  createEvent: (input: CreateEventInput) =>
    invoke<EventInstance>('create_event', { input }),

  updateEvent: (input: UpdateEventInput) =>
    invoke<EventInstance>('update_event', { input }),

  deleteEvent: (params: {
    eventId: string;
    scope: EditScope;
    instanceStart?: string;
    sendUpdates?: SendUpdates;
  }) => invoke<void>('delete_event', params),

  rsvpEvent: (params: {
    eventId: string;
    instanceStart?: string;
    response: RsvpStatus;
    scope?: EditScope;
  }) => invoke<EventInstance>('rsvp_event', params),

  duplicateEvent: (params: { eventId: string; titleSuffix: string }) =>
    invoke<EventInstance>('duplicate_event', params),

  makeOneOffEvent: (params: { eventId: string; sendUpdates?: SendUpdates }) =>
    invoke<EventInstance>('make_one_off_event', params),

  skipEventOccurrence: (params: {
    eventId: string;
    instanceStart: string;
    sendUpdates?: SendUpdates;
  }) => invoke<EventInstance>('skip_event_occurrence', params),

  endSeriesEvent: (params: {
    eventId: string;
    instanceStart: string;
    sendUpdates?: SendUpdates;
  }) => invoke<EventInstance>('end_series_event', params),

  createCalendar: (input: CreateCalendarInput) =>
    invoke<CalendarRecord>('create_calendar', { input }),

  updateCalendar: (input: UpdateCalendarInput) =>
    invoke<CalendarRecord>('update_calendar', { input }),

  deleteCalendar: (params: { calendarId: string }) =>
    invoke<void>('delete_calendar', params),

  listTaskLists: () => invoke<TaskListRecord[]>('list_task_lists'),

  listTasks: (params?: { taskListId?: string; includeCompleted?: boolean }) =>
    invoke<TaskRecord[]>('list_tasks', params ?? {}),

  createTask: (input: CreateTaskInput) =>
    invoke<TaskRecord>('create_task', { input }),

  toggleTask: (params: { taskId: string; completed: boolean }) =>
    invoke<TaskRecord>('toggle_task', params),

  updateTask: (input: UpdateTaskInput) =>
    invoke<TaskRecord>('update_task', { input }),

  deleteTask: (params: { taskId: string }) =>
    invoke<void>('delete_task', params),

  getSettings: () => invoke<AppSettings>('get_settings'),

  updateSettings: (patch: Partial<AppSettings>) =>
    invoke<AppSettings>('update_settings', { patch }),

  oauthStart: (params?: { clientId?: string; clientSecret?: string }) =>
    invoke<OAuthStatusDto>('oauth_start', params ?? {}),

  oauthStatus: () => invoke<OAuthStatusDto>('oauth_status'),

  oauthDisconnect: () => invoke<OAuthStatusDto>('oauth_disconnect'),

  listAccounts: () => invoke<AccountDto[]>('list_accounts'),

  addAccount: (input: AddAccountInput) => invoke<AccountDto>('add_account', { input }),

  removeAccount: (params: { accountId: string }) =>
    invoke<void>('remove_account', params),

  syncNow: () => invoke<SyncStatusDto>('sync_now'),

  getSyncStatus: () => invoke<SyncStatusDto>('get_sync_status'),

  listConflicts: (params?: { includeResolved?: boolean }) =>
    invoke<SyncConflictDto[]>('list_conflicts', params ?? {}),

  restoreConflict: (params: { conflictId: string }) =>
    invoke<void>('restore_conflict', params),

  dismissConflict: (params: { conflictId: string }) =>
    invoke<void>('dismiss_conflict', params),

  obsidianStatus: () => invoke<ObsidianStatusDto>('obsidian_status'),

  obsidianRescan: () => invoke<ObsidianStatusDto>('obsidian_rescan'),

  listSyncIssues: () => invoke<SyncIssueDto[]>('list_sync_issues'),

  clearSyncIssue: (params: { scope: SyncIssueScope; targetId: string }) =>
    invoke<void>('clear_sync_issue', params),

  listSyncLogLines: () => invoke<SyncLogLineDto[]>('list_sync_log_lines'),

  clearSyncLogLines: () => invoke<number>('clear_sync_log_lines'),

  defaultBackupPath: () => invoke<string>('default_backup_path'),

  exportBackup: (params: { path: string }) =>
    invoke<BackupSummary>('export_backup', params),

  inspectBackup: (params: { path: string }) =>
    invoke<BackupInspect>('inspect_backup', params),

  restoreBackup: (params: { path: string }) =>
    invoke<RestoreSummary>('restore_backup', params),

  importIcs: (params: { path: string }) =>
    invoke<IcsImportResultDto>('import_ics', params),

  exportIcs: (params: { from: string; to: string; dir?: string }) =>
    invoke<string>('export_ics', params),

  getBusyRanges: () => invoke<BusyRangeDto[]>('get_busy_ranges'),

  migrateLocalToGoogle: () =>
    invoke<MigrationResultDto>('migrate_local_to_google'),

  discardLocalData: () => invoke<DiscardResultDto>('discard_local_data'),

  openWindow: (params: {
    window: WindowKind;
    focusEventId?: string;
    focusInstanceStart?: string;
  }) => invoke<void>('open_window', params),

  closeCurrentWindow: () => invoke<void>('close_current_window'),

  getTaskbarHostStatus: () =>
    invoke<TaskbarHostStatus>('get_taskbar_host_status'),

  testToastNotification: () => invoke<void>('test_toast_notification'),

  snoozeReminder: (params: {
    eventId: string;
    instanceStart: string;
    minutes?: number;
  }) => invoke<void>('snooze_reminder', params),

  openExternalUrl: (url: string) => openUrl(url),
};

export const events = {
  onDataChanged: (cb: (payload: DataChangedPayload) => void): Promise<UnlistenFn> =>
    listen<DataChangedPayload>('gcal://data-changed', (e) => cb(e.payload)),

  onSyncStatus: (cb: (payload: SyncStatusDto) => void): Promise<UnlistenFn> =>
    listen<SyncStatusDto>('gcal://sync-status', (e) => cb(e.payload)),

  onObsidianChanged: (cb: (payload: ObsidianStatusDto) => void): Promise<UnlistenFn> =>
    listen<ObsidianStatusDto>('gcal://obsidian-changed', (e) => cb(e.payload)),

  onToastFocus: (cb: (payload: ToastFocusPayload) => void): Promise<UnlistenFn> =>
    listen<ToastFocusPayload>('gcal://toast-focus', (e) => cb(e.payload)),

  onSettingsChanged: (cb: (payload: AppSettings) => void): Promise<UnlistenFn> =>
    listen<AppSettings>('gcal://settings-changed', (e) => cb(e.payload)),

  onOAuthState: (cb: (payload: OAuthStatusDto) => void): Promise<UnlistenFn> =>
    listen<OAuthStatusDto>('gcal://oauth-state', (e) => cb(e.payload)),

  onMigrationPrompt: (
    cb: (payload: MigrationPromptDto) => void,
  ): Promise<UnlistenFn> =>
    listen<MigrationPromptDto>('gcal://migration-prompt', (e) => cb(e.payload)),

  onPopoverShown: (
    cb: (payload: PopoverShownPayload) => void,
  ): Promise<UnlistenFn> =>
    listen<PopoverShownPayload>('gcal://popover-shown', (e) => cb(e.payload)),

  onEntityRemapped: (
    cb: (payload: EntityRemappedPayload) => void,
  ): Promise<UnlistenFn> =>
    listen<EntityRemappedPayload>('gcal://entity-remapped', (e) => cb(e.payload)),
};
