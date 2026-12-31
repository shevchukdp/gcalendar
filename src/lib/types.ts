export interface AppError {
  code:
    | 'validation'
    | 'not_found'
    | 'forbidden'
    | 'conflict'
    | 'auth'
    | 'network'
    | 'db'
    | 'desktop'
    | 'internal';
  message: string;
  retryable: boolean;
}

export type Provenance = 'demo' | 'local' | 'google';
export type AccessRole = 'owner' | 'writer' | 'reader' | 'freeBusyReader';
export type EventStatus = 'confirmed' | 'tentative' | 'cancelled';
export type EventVisibility = 'default' | 'public' | 'private';
export type EventTransparency = 'opaque' | 'transparent';
export type RsvpStatus = 'needsAction' | 'accepted' | 'tentative' | 'declined';
export type ReminderMethod = 'popup' | 'email';
export type ReminderUnit = 'minutes' | 'hours' | 'days' | 'weeks';
export type EditScope = 'single' | 'this_and_following' | 'all';
export type SendUpdates = 'all' | 'externalOnly' | 'none';
export type WindowKind = 'main' | 'popover' | 'quickadd';
export type Language = 'id' | 'en' | 'ru' | 'uk' | 'de';
export type ThemeMode = 'system' | 'light' | 'dark';
export type DensityMode = 'comfortable' | 'compact';
export type AnimationMode = 'full' | 'minimal' | 'off';
export type CalendarView = 'day' | 'week' | 'month' | 'agenda';
export type TaskbarPlacement =
  | 'auto'
  | 'left_edge'
  | 'before_notification_area'
  | 'before_start_button';
export type MeetingProvider =
  | 'meet'
  | 'zoom'
  | 'teams'
  | 'discord'
  | 'webex'
  | 'jitsi'
  | 'slack'
  | 'whereby'
  | 'gather'
  | 'skype'
  | 'goto'
  | 'chime'
  | 'other';

export interface ReminderRule {
  method: ReminderMethod;
  minutes: number; // 0..=40320 (up to 4 weeks)
}

export interface Attendee {
  email: string;
  displayName?: string | null;
  responseStatus: RsvpStatus;
  organizer: boolean;
  isSelf: boolean;
  optional: boolean;
}

export interface CalendarRecord {
  id: string;
  summary: string;
  description: string;
  timeZone: string;
  colorId: string | null;
  backgroundColor: string;
  foregroundColor: string;
  accessRole: AccessRole;
  isPrimary: boolean;
  isSelected: boolean;
  defaultReminders: ReminderRule[];
  allDayDefaultReminders: ReminderRule[];
  provenance: Provenance;
  hasSyncToken: boolean;
  updatedAt: string;
}

export interface EventInstance {
  instanceKey: string;
  eventId: string;
  masterEventId: string | null;
  calendarId: string;
  summary: string;
  description: string;
  location: string;
  startAt: string;
  endAt: string;
  startTz: string;
  endTz: string;
  isAllDay: boolean;
  colorId: string | null;
  effectiveColorHex: string;
  status: EventStatus;
  visibility: EventVisibility;
  transparency: EventTransparency;
  rrule: string | null;
  isRecurring: boolean;
  isException: boolean;
  originalStartTime: string | null;
  useDefaultReminders: boolean;
  remindersOverrides: ReminderRule[];
  effectiveReminders: ReminderRule[];
  organizerEmail: string | null;
  organizerDisplayName: string | null;
  isOrganizer: boolean;
  guestsCanModify: boolean;
  canEditSchedule: boolean;
  selfRsvp: RsvpStatus;
  attendees: Attendee[];
  meetingUrl: string | null;
  meetingProvider: MeetingProvider | null;
  pendingMeet: boolean;
  pendingSendUpdates: SendUpdates | null;
  provenance: Provenance;
  updatedAt: string;
}

export interface TaskListRecord {
  id: string;
  title: string;
  isDefault: boolean;
  provenance: Provenance;
  updatedAt: string;
}

export interface TaskRecord {
  id: string;
  taskListId: string;
  title: string;
  notes: string;
  dueDate: string | null;
  status: 'needsAction' | 'completed';
  completedAt: string | null;
  position: string;
  parentTaskId: string | null;
  provenance: Provenance;
  updatedAt: string;
}

export interface AppSettings {
  headerTitle: string | null;
  proxyUrl: string;
  obsidianEnabled: boolean;
  obsidianVaultPath: string;
  obsidianNoteFolder: string;
  language: Language;
  theme: ThemeMode;
  density: DensityMode;
  animationMode: AnimationMode;
  defaultView: CalendarView;
  weekStartsOn: 0 | 1 | 6;
  timeFormat: '24h' | '12h';
  quickAddShortcut: string;
  autostart: boolean;
  snoozeMinutes: number;
  dailyTasksReminderEnabled: boolean;
  dailyTasksReminderTime: string;
  taskbarWidgetEnabled: boolean;
  taskbarPlacement: TaskbarPlacement;
  showTasksInAllDay: boolean;
  leftSidebarOpen: boolean;
  rightSidebarOpen: boolean;
  logWindow: boolean;
}

export type AccountStatus = 'connected' | 'reauth' | 'error' | 'offline' | 'revoked';

export interface AccountDto {
  id: string;
  provider: string;
  accountEmail: string;
  displayName: string | null;
  isPrimary: boolean;
  status: AccountStatus;
  createdAt: string;
  updatedAt: string;
  revokedAt: string | null;
}

export interface AddAccountInput {
  email: string;
  provider?: string;
  displayName?: string;
  isPrimary?: boolean;
}

export interface OAuthStatusDto {
  state: 'disconnected' | 'connecting' | 'connected' | 'expired';
  accountEmail: string | null;
  accountName: string | null;
  hasClientCredentials: boolean;
  clientIdPreview: string | null;
  lastError: string | null;
}

export interface BusyRangeDto {
  calendarId: string;
  start: string;
  end: string;
}

export interface IcsImportResultDto {
  imported: number;
  skipped: number;
  failed: number;
}

export interface SyncStatusDto {
  state: 'idle' | 'syncing' | 'offline' | 'error';
  lastSyncedAt: string | null;
  pendingQueueCount: number;
  openConflictsCount: number;
  lastError: string | null;
}

export interface SyncLogLineDto {
  loggedAt: string;
  line: string;
}

export interface SyncConflictDto {
  id: string;
  entityType: 'calendar' | 'event' | 'task';
  entityId: string;
  summary: string;
  localSnapshotJson: string;
  remoteSnapshotJson: string;
  reason: string;
  status: 'open' | 'restored' | 'dismissed';
  createdAt: string;
  expiresAt: string;
}

export type SyncIssueScope = 'calendar' | 'task_list' | 'tasks';

export interface SyncIssueDto {
  scope: SyncIssueScope;
  targetId: string;
  message: string;
  firstSeen: string;
  lastSeen: string;
}

export type ObsidianLineKind = 'heading' | 'task' | 'bullet' | 'quote' | 'plain';

export interface ObsidianDailyNoteLineDto {
  kind: ObsidianLineKind;
  text: string;
  level: number | null;
  done: boolean | null;
}

export interface ObsidianDailyNoteDto {
  date: string;
  source: string;
  lines: ObsidianDailyNoteLineDto[];
}

export interface ObsidianEventDto {
  date: string;
  title: string;
  start: string | null;
  source: string;
}

export interface ObsidianTaskDto {
  title: string;
  done: boolean;
  due: string | null;
  source: string;
}

export interface ObsidianSnapshotDto {
  events: ObsidianEventDto[];
  tasks: ObsidianTaskDto[];
  dailyNote: ObsidianDailyNoteDto | null;
  dailyNotesScanned: number;
}

export interface ObsidianStatusDto {
  enabled: boolean;
  vaultError: string | null;
  snapshot: ObsidianSnapshotDto | null;
}

export interface MigrationPromptDto {
  localEventsCount: number;
  localTasksCount: number;
  targetCalendarName: string;
  targetTaskListName: string;
}

export interface MigrationResultDto {
  migratedEvents: number;
  migratedTasks: number;
}

export interface DiscardResultDto {
  discardedEvents: number;
  discardedTasks: number;
}

export interface ToastFocusPayload {
  eventId: string;
  instanceStart: string;
  action: 'open' | 'join' | 'snooze';
}

export interface PopoverShownPayload {
  animate: boolean;
}

export interface TaskbarHostStatus {
  mode: 'docked' | 'floating_fallback' | 'disabled';
  width: number;
  height: number;
  dpi: number;
  reason: string | null;
}

export interface BootstrapStateDto {
  settings: AppSettings;
  calendars: CalendarRecord[];
  taskLists: TaskListRecord[];
  oauth: OAuthStatusDto;
  sync: SyncStatusDto;
  taskbarHost: TaskbarHostStatus;
  pendingMigration: MigrationPromptDto | null;
  pendingFocus: ToastFocusPayload | null;
  isDemoMode: boolean;
  localTimeZone: string;
}

export interface FtsSearchResult {
  events: EventInstance[];
  tasks: TaskRecord[];
  calendars: CalendarRecord[];
}

export interface SavedSearchDto {
  id: string;
  name: string;
  query: string;
  filterJson: string;
  createdAt: string;
}

export interface EventTemplateDto {
  id: string;
  name: string;
  title: string;
  description: string;
  location: string;
  durationMinutes: number;
  colorId: string | null;
  calendarId: string | null;
  recurrence: string | null;
  remindersJson: string | null;
  createdAt: string;
}

export interface SaveEventTemplateInput {
  name: string;
  title: string;
  description?: string;
  location?: string;
  durationMinutes?: number;
  colorId?: string | null;
  calendarId?: string | null;
  recurrence?: string | null;
  remindersJson?: string | null;
}

export interface BackupSummary {
  version: number;
  tables: Record<string, number>;
}

export interface RestoreSummary {
  version: number;
  tables: Record<string, number>;
  skippedUnknownTables: number;
}

export interface BackupInspect {
  version: number;
  tables: Record<string, number>;
  unknownTables: number;
  rowTotal: number;
}

export interface DataChangedPayload {
  scopes: ('accounts' | 'calendars' | 'events' | 'tasks' | 'all')[];
  reason: string;
}

export interface EntityRemappedPayload {
  entityType: 'calendar' | 'event' | 'task';
  oldId: string;
  newId: string;
  calendarId?: string | null;
}

export interface AttendeeInput {
  email: string;
  displayName?: string | null;
  optional?: boolean;
}

export interface CreateEventInput {
  calendarId: string;
  summary: string;
  description?: string;
  location?: string;
  startAt: string;
  endAt: string;
  startTz: string;
  endTz: string;
  isAllDay: boolean;
  colorId?: string | null;
  rrule?: string | null;
  useDefaultReminders: boolean;
  remindersOverrides?: ReminderRule[];
  attendees?: AttendeeInput[];
  createMeet?: boolean;
  sendUpdates?: SendUpdates;
  visibility?: EventVisibility;
  transparency?: EventTransparency;
}

export interface UpdateEventInput {
  eventId: string;
  scope: EditScope;
  instanceStart?: string | null;
  calendarId?: string;
  summary?: string;
  description?: string;
  location?: string;
  startAt?: string;
  endAt?: string;
  startTz?: string;
  endTz?: string;
  isAllDay?: boolean;
  colorId?: string | null;
  clearColorId?: boolean;
  rrule?: string | null;
  clearRrule?: boolean;
  useDefaultReminders?: boolean;
  remindersOverrides?: ReminderRule[];
  attendees?: AttendeeInput[];
  createMeet?: boolean;
  sendUpdates?: SendUpdates;
  visibility?: EventVisibility;
  transparency?: EventTransparency;
}

export interface CreateCalendarInput {
  summary: string;
  description?: string;
  colorId?: string | null;
  backgroundColor?: string;
  foregroundColor?: string;
  timeZone?: string;
}

export interface UpdateCalendarInput {
  calendarId: string;
  summary?: string;
  description?: string;
  colorId?: string | null;
  backgroundColor?: string;
  foregroundColor?: string;
  isSelected?: boolean;
  defaultReminders?: ReminderRule[];
  allDayDefaultReminders?: ReminderRule[];
}

export interface CreateTaskInput {
  taskListId: string;
  title: string;
  notes?: string;
  dueDate?: string | null;
}

export interface UpdateTaskInput {
  taskId: string;
  title?: string;
  notes?: string;
  dueDate?: string | null;
  clearDueDate?: boolean;
  status?: 'needsAction' | 'completed';
}
