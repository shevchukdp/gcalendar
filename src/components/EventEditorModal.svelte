<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import {
    AlignLeft,
    Bell,
    Briefcase,
    Calendar,
    ChevronDown,
    Eye,
    Lock,
    Mail,
    MapPin,
    Palette,
    Plus,
    Trash2,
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
    i18n,
    pad2,
    parseYmd,
    toLocalYmd,
    toUtcRfc3339,
  } from '../lib/i18n.svelte';
  import { formatReminderText } from '../lib/reminders';
  import Dropdown, { type DropdownOption } from './Dropdown.svelte';
  import type { EventEditorDraft } from './EventQuickCreatePopover.svelte';
  import ReminderEditor from './ReminderEditor.svelte';
  import RruleBuilder from './RruleBuilder.svelte';
  import ScopeDialog from './ScopeDialog.svelte';
  import type {
    AttendeeInput,
    EditScope,
    EventInstance,
    EventTransparency,
    EventVisibility,
    ReminderRule,
    SendUpdates,
  } from '../lib/types';

  interface Props {
    existing?: EventInstance | null;
    initialStart?: Date | null;
    initialEnd?: Date | null;
    initialDraft?: EventEditorDraft | null;
    onClose: () => void;
    onSaved: (ev: EventInstance) => void;
    onDeleteRequest?: (ev: EventInstance) => void;
  }

  let {
    existing = null,
    initialStart = null,
    initialEnd = null,
    initialDraft = null,
    onClose,
    onSaved,
    onDeleteRequest,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const canEditSchedule = $derived(existing ? existing.canEditSchedule : true);
  const isOffline = $derived(appStore.sync.state === 'offline');

  // Form fields
  let summary = $state('');
  let calendarId = $state('');
  let isAllDay = $state(false);
  let startDate = $state('');
  let startTime = $state('09:00');
  let endDate = $state('');
  let endTime = $state('10:00');
  let colorId = $state<string | null>(null);
  let transparency = $state<EventTransparency>('opaque');
  let visibility = $state<EventVisibility>('default');
  let rrule = $state<string | null>(null);
  let location = $state('');
  let description = $state('');

  interface EditorAttendee extends AttendeeInput {
    isOrganizer?: boolean;
  }

  let createMeet = $state(false);
  let attendees = $state<EditorAttendee[]>([]);
  let attendeeInput = $state('');
  let sendUpdates = $state<SendUpdates>('all');
  let useDefaultReminders = $state(true);
  let remindersOverrides = $state<ReminderRule[]>([]);

  // Collapsed-by-default sections (#3)
  let remindersExpanded = $state(false);
  let calSettingsExpanded = $state(false);
  let descExpanded = $state(false);
  let guestsExpanded = $state(false);

  let formError = $state<string | null>(null);
  let saving = $state(false);
  let showScopeDialog = $state(false);

  let titleInputEl: HTMLInputElement | undefined = $state();
  let guestInputEl: HTMLInputElement | undefined = $state();
  let descInputEl: HTMLTextAreaElement | undefined = $state();

  let initializedForKey: string | null = null;

  onMount(() => {
    if (!existing) {
      requestAnimationFrame(() => titleInputEl?.focus());
    }
  });

  $effect(() => {
    const key = existing ? existing.instanceKey : initialDraft ? '__draft__' : '__new__';
    if (initializedForKey === key) return;
    initializedForKey = key;

    untrack(() => {
      if (existing) {
        summary = existing.summary;
        calendarId = existing.calendarId;
        isAllDay = existing.isAllDay;
        if (existing.isAllDay) {
          startDate = existing.startAt.slice(0, 10);
          const endEx = existing.endAt.slice(0, 10);
          endDate = addDaysYmd(endEx, -1);
          if (endDate < startDate) endDate = startDate;
          startTime = '09:00';
          endTime = '10:00';
        } else {
          const s = new Date(existing.startAt);
          const e = new Date(existing.endAt);
          startDate = toLocalYmd(s);
          startTime = `${pad2(s.getHours())}:${pad2(s.getMinutes())}`;
          endDate = toLocalYmd(e);
          endTime = `${pad2(e.getHours())}:${pad2(e.getMinutes())}`;
        }
        colorId = existing.colorId;
        transparency = existing.transparency ?? 'opaque';
        visibility = existing.visibility ?? 'default';
        rrule = existing.rrule;
        location = existing.location;
        description = existing.description;
        createMeet = existing.pendingMeet;
        attendees = existing.attendees.map((a) => ({
          email: a.email,
          displayName: a.displayName,
          optional: a.optional,
          isOrganizer: a.organizer,
        }));
        sendUpdates = existing.pendingSendUpdates ?? 'all';
        useDefaultReminders = existing.useDefaultReminders;
        remindersOverrides = [...existing.remindersOverrides];

        remindersExpanded = false;
        calSettingsExpanded = false;
        descExpanded = Boolean(existing.description.trim());
        guestsExpanded = existing.attendees.length > 0;
      } else if (initialDraft) {
        summary = initialDraft.summary;
        calendarId = initialDraft.calendarId;
        isAllDay = initialDraft.isAllDay;
        startDate = initialDraft.startDate;
        startTime = initialDraft.startTime;
        endDate = initialDraft.endDate;
        endTime = initialDraft.endTime;
        colorId = initialDraft.colorId;
        transparency = initialDraft.transparency;
        visibility = initialDraft.visibility;
        rrule = initialDraft.rrule;
        location = initialDraft.location;
        description = initialDraft.description;
        createMeet = initialDraft.createMeet;
        attendees = initialDraft.attendees.map((a) => ({ ...a }));
        sendUpdates = initialDraft.sendUpdates;
        useDefaultReminders = initialDraft.useDefaultReminders;
        remindersOverrides = [...initialDraft.remindersOverrides];

        remindersExpanded = false;
        calSettingsExpanded = false;
        descExpanded = Boolean(initialDraft.description.trim());
        guestsExpanded = initialDraft.attendees.length > 0;
      } else {
        const s = initialStart ?? new Date(new Date().setMinutes(0, 0, 0) + 3600_000);
        const e = initialEnd ?? new Date(s.getTime() + 3600_000);
        summary = '';
        calendarId = appStore.primaryCalendar?.id ?? appStore.calendars[0]?.id ?? '';
        isAllDay = false;
        startDate = toLocalYmd(s);
        startTime = `${pad2(s.getHours())}:${pad2(s.getMinutes())}`;
        endDate = toLocalYmd(e);
        endTime = `${pad2(e.getHours())}:${pad2(e.getMinutes())}`;
        colorId = null;
        transparency = 'opaque';
        visibility = 'default';
        rrule = null;
        location = '';
        description = '';
        createMeet = false;
        attendees = [];
        sendUpdates = 'all';
        useDefaultReminders = true;
        remindersOverrides = [];

        remindersExpanded = false;
        calSettingsExpanded = false;
        descExpanded = false;
        guestsExpanded = false;
      }
    });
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

  // Live inherited reminder rules from selected sub-calendar & all-day state
  const inheritedCalendarRules = $derived(
    selectedCalendar
      ? isAllDay
        ? selectedCalendar.allDayDefaultReminders
        : selectedCalendar.defaultReminders
      : [],
  );

  const effectiveReminderRules = $derived(
    useDefaultReminders ? inheritedCalendarRules : remindersOverrides,
  );

  const remindersSummaryLabel = $derived.by(() => {
    const n = effectiveReminderRules.length;
    const countText =
      n === 0
        ? d.editor.silentShort
        : n === 1
          ? d.editor.notificationSingle
          : fmt(d.editor.notificationsCount, { n });
    return useDefaultReminders
      ? `${countText} · ${d.reminders.useCalendarDefault}`
      : countText;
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

  const anchorDate = $derived(startDate ? parseYmd(startDate) : new Date());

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

  async function commitSave(scope: EditScope = 'all') {
    formError = null;
    if (canEditSchedule && !summary.trim()) {
      formError = d.editor.validationSummaryRequired;
      return;
    }

    const range = canEditSchedule ? buildUtcRange() : null;
    if (canEditSchedule && !range) {
      formError = d.editor.validationDateOrder;
      return;
    }

    saving = true;
    const attendeePayload: AttendeeInput[] = attendees.map((a) => ({
      email: a.email,
      displayName: a.displayName,
      optional: a.optional,
    }));
    try {
      if (!existing) {
        const created = await appStore.createEvent({
          calendarId,
          summary: summary.trim(),
          description: description.trim() || undefined,
          location: location.trim() || undefined,
          startAt: range!.startAt,
          endAt: range!.endAt,
          startTz: appStore.localTimeZone,
          endTz: appStore.localTimeZone,
          isAllDay,
          colorId,
          rrule,
          useDefaultReminders,
          remindersOverrides: useDefaultReminders ? [] : remindersOverrides,
          attendees: attendeePayload.length > 0 ? attendeePayload : undefined,
          createMeet,
          sendUpdates: attendeePayload.length > 0 ? sendUpdates : undefined,
          visibility,
          transparency,
        });
        if (created) onSaved(created);
      } else if (!canEditSchedule) {
        const updated = await appStore.updateEvent({
          eventId: appStore.resolveEventId(existing.eventId),
          scope: existing.isRecurring ? scope : 'single',
          instanceStart: existing.originalStartTime ?? existing.startAt,
          colorId,
          clearColorId: colorId === null && existing.colorId !== null,
          useDefaultReminders,
          remindersOverrides: useDefaultReminders ? [] : remindersOverrides,
        });
        if (updated) onSaved(updated);
      } else {
        const updated = await appStore.updateEvent({
          eventId: appStore.resolveEventId(existing.eventId),
          scope: existing.isRecurring ? scope : 'all',
          instanceStart: existing.originalStartTime ?? existing.startAt,
          calendarId,
          summary: summary.trim(),
          description,
          location,
          startAt: range!.startAt,
          endAt: range!.endAt,
          startTz: appStore.localTimeZone,
          endTz: appStore.localTimeZone,
          isAllDay,
          colorId,
          clearColorId: colorId === null && existing.colorId !== null,
          rrule,
          clearRrule: rrule === null && existing.rrule !== null,
          useDefaultReminders,
          remindersOverrides: useDefaultReminders ? [] : remindersOverrides,
          attendees: attendeePayload,
          createMeet,
          sendUpdates: attendeePayload.length > 0 ? sendUpdates : undefined,
          visibility,
          transparency,
        });
        if (updated) onSaved(updated);
      }
    } finally {
      saving = false;
    }
  }

  function handleSubmit(e: SubmitEvent) {
    e.preventDefault();
    formError = null;
    if (canEditSchedule && !summary.trim()) {
      formError = d.editor.validationSummaryRequired;
      titleInputEl?.focus();
      return;
    }
    if (canEditSchedule && !buildUtcRange()) {
      formError = d.editor.validationDateOrder;
      return;
    }
    if (existing?.isRecurring) {
      showScopeDialog = true;
      return;
    }
    void commitSave('all');
  }
</script>

<div
  class="gm3-backdrop fixed inset-0 z-50 flex items-center justify-center p-3 sm:p-5"
  style="background-color: var(--bg-scrim);"
>
  <div
    role="dialog"
    aria-modal="true"
    aria-labelledby="event-editor-title"
    tabindex="-1"
    class="gm3-modal-surface flex max-h-[90vh] w-full max-w-[780px] flex-col overflow-hidden rounded-2xl border"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <h2 id="event-editor-title" class="sr-only">
      {existing ? d.editor.editTitle : d.editor.createTitle}
    </h2>

    <form onsubmit={handleSubmit} class="flex min-h-0 flex-1 flex-col overflow-hidden">
      <!-- Top Bar: X + Large Underline Title + Optional Delete + Save Pill -->
      <div class="shrink-0 space-y-3 border-b px-5 pt-4 pb-3.5" style="border-color: var(--border-grid);">
        <div class="flex items-center gap-3">
          <button
            type="button"
            onclick={onClose}
            aria-label={d.common.close}
            class="gm3-pressable gm3-hover-surface flex h-9 w-9 shrink-0 items-center justify-center rounded-full"
            style="color: var(--text-secondary);"
          >
            <X size={18} />
          </button>

          <input
            bind:this={titleInputEl}
            type="text"
            disabled={!canEditSchedule}
            bind:value={summary}
            placeholder={d.editor.summaryPlaceholder}
            class="min-w-0 flex-1 border-b-2 bg-transparent pb-1.5 text-[20px] font-medium outline-none disabled:opacity-60"
            style="border-color: var(--accent); color: var(--text-primary);"
          />

          <div class="flex shrink-0 items-center gap-1.5">
            {#if existing && existing.canEditSchedule && onDeleteRequest}
              <button
                type="button"
                onclick={() => onDeleteRequest(existing)}
                aria-label={d.common.delete}
                class="gm3-pressable gm3-hover-surface flex h-9 w-9 items-center justify-center rounded-full"
                style="color: var(--danger);"
              >
                <Trash2 size={17} />
              </button>
            {/if}
            <button
              type="submit"
              disabled={saving}
              class="gm3-pressable rounded-full px-5 py-2 text-[13px] font-semibold disabled:opacity-50"
              style="background-color: var(--accent); color: var(--on-accent);"
            >
              {saving ? d.common.loading : d.common.save}
            </button>
          </div>
        </div>

        <!-- Inline Date/Time Range, All-Day & Custom RRULE Directly Below Title -->
        <div class="space-y-2 pl-12">
          <div class="flex flex-wrap items-center gap-2">
            <input
              type="date"
              disabled={!canEditSchedule}
              bind:value={startDate}
              aria-label={d.editor.startDate}
              class="tabular-nums h-9 rounded-lg border px-2.5 text-[13px] disabled:opacity-60"
              style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
            />
            {#if !isAllDay}
              <input
                type="time"
                disabled={!canEditSchedule}
                bind:value={startTime}
                aria-label={d.editor.startTime}
                class="tabular-nums h-9 w-28 rounded-lg border px-2 text-[13px] disabled:opacity-60"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            {/if}
            <span class="px-1 text-[12px]" style="color: var(--text-muted);">
              {d.editor.untilWord}
            </span>
            {#if !isAllDay}
              <input
                type="time"
                disabled={!canEditSchedule}
                bind:value={endTime}
                aria-label={d.editor.endTime}
                class="tabular-nums h-9 w-28 rounded-lg border px-2 text-[13px] disabled:opacity-60"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            {/if}
            <input
              type="date"
              disabled={!canEditSchedule}
              bind:value={endDate}
              aria-label={d.editor.endDate}
              class="tabular-nums h-9 rounded-lg border px-2.5 text-[13px] disabled:opacity-60"
              style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
            />
            {#if !isAllDay}
              <span class="text-[11px]" style="color: var(--text-muted);">
                {appStore.localTimeZone}
              </span>
            {/if}
          </div>

          <div class="flex flex-wrap items-center gap-4">
            <label class="flex items-center gap-2 text-[12px] font-medium" style="color: var(--text-primary);">
              <input
                type="checkbox"
                disabled={!canEditSchedule}
                bind:checked={isAllDay}
              />
              <span>{d.common.allDay}</span>
            </label>
          </div>

          <RruleBuilder
            value={rrule}
            {anchorDate}
            disabled={!canEditSchedule}
            onChange={(next) => (rrule = next)}
          />
        </div>

        {#if !canEditSchedule}
          <div
            class="flex items-start gap-2.5 rounded-xl border p-2.5 text-[12px]"
            style="background-color: var(--warning-bg); border-color: var(--warning-border); color: var(--warning);"
          >
            <Lock size={15} class="mt-0.5 shrink-0" />
            <span>{d.editor.readOnlyScheduleNotice}</span>
          </div>
        {/if}

        {#if formError}
          <div
            class="rounded-xl border px-3 py-2 text-[12px] font-medium"
            style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
          >
            {formError}
          </div>
        {/if}
      </div>

      <!-- Scrollable 2-Column Body (Detail acara ~62% | Tamu ~38%) -->
      <div class="flex-1 overflow-y-auto px-5 py-4">
        <div class="grid grid-cols-1 gap-6 md:grid-cols-[1.6fr_1fr]">
          <!-- Left Column: Detail acara -->
          <div class="min-w-0 space-y-2">
            <h3 class="px-2 pb-1 text-[13px] font-semibold" style="color: var(--text-secondary);">
              {d.editor.eventDetailsTab}
            </h3>

            <!-- 1. Google Meet Conferencing -->
            <div class="flex flex-wrap items-center justify-between gap-2 rounded-xl px-2 py-1.5">
              <label
                class="flex items-center gap-2.5 text-[13px] font-medium"
                style="color: var(--text-primary);"
              >
                <input
                  type="checkbox"
                  disabled={!canEditSchedule || Boolean(existing?.meetingUrl)}
                  bind:checked={createMeet}
                />
                <Video size={16} style="color: var(--accent);" />
                <span>
                  {existing?.meetingUrl ? d.editor.googleMeetActive : d.editor.googleMeet}
                </span>
              </label>

              {#if (createMeet && isOffline) || existing?.pendingMeet}
                <span
                  class="rounded-full px-2.5 py-0.5 text-[11px] font-medium"
                  style="background-color: var(--warning-bg); color: var(--warning);"
                >
                  {d.common.pendingUntilOnline}
                </span>
              {/if}
            </div>

            <!-- 2. Location -->
            <div class="flex items-center gap-2.5 px-2 py-1">
              <MapPin size={16} class="shrink-0" style="color: var(--text-muted);" />
              <input
                type="text"
                disabled={!canEditSchedule}
                bind:value={location}
                placeholder={d.editor.addLocationPrompt}
                class="h-9 flex-1 rounded-lg border px-3 text-[13px] disabled:opacity-60"
                style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            </div>

            <!-- 3. Reminders (Collapsed by Default) -->
            <div>
              <button
                type="button"
                onclick={() => (remindersExpanded = !remindersExpanded)}
                aria-expanded={remindersExpanded}
                class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-xl px-2 py-2 text-left"
              >
                <Bell size={16} class="shrink-0" style="color: var(--text-muted);" />
                <span class="min-w-0 flex-1 truncate text-[13px]" style="color: var(--text-primary);">
                  {remindersSummaryLabel}
                </span>
                <ChevronDown
                  size={14}
                  class="shrink-0"
                  style="color: var(--text-muted); transform: rotate({remindersExpanded
                    ? 180
                    : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
                />
              </button>

              {#if remindersExpanded}
                <div class="gm3-collapse-panel ml-7 space-y-2.5 px-2 pt-1 pb-2">
                  <div class="flex flex-wrap gap-4 text-[12px]">
                    <label class="flex cursor-pointer items-center gap-2">
                      <input
                        type="radio"
                        name="reminder-mode"
                        checked={useDefaultReminders}
                        onchange={() => (useDefaultReminders = true)}
                      />
                      <span class="font-medium">{d.reminders.useCalendarDefault}</span>
                    </label>
                    <label class="flex cursor-pointer items-center gap-2">
                      <input
                        type="radio"
                        name="reminder-mode"
                        checked={!useDefaultReminders}
                        onchange={() => (useDefaultReminders = false)}
                      />
                      <span class="font-medium">{d.reminders.customReminders}</span>
                    </label>
                  </div>

                  {#if useDefaultReminders}
                    <div class="rounded-lg px-2.5 py-2 text-[12px]" style="background-color: var(--bg-surface);">
                      <div class="mb-1 flex items-center gap-1.5 font-medium" style="color: var(--text-secondary);">
                        {#if selectedCalendar}
                          <span
                            class="h-2.5 w-2.5 rounded-full"
                            style="background-color: {selectedCalendarHex};"
                          ></span>
                          <span>{selectedCalendar.summary}:</span>
                        {:else}
                          <span>{d.reminders.calendarDefaultsPreview}</span>
                        {/if}
                      </div>
                      {#if inheritedCalendarRules.length === 0}
                        <div style="color: var(--text-muted);">{d.reminders.calendarDefaultsEmpty}</div>
                      {:else}
                        <ul class="space-y-0.5" style="color: var(--text-primary);">
                          {#each inheritedCalendarRules as r, idx (`inh-${idx}-${r.method}-${r.minutes}`)}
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
              {/if}
            </div>

            <!-- 4. Calendar, Color, Availability & Visibility (Collapsed by Default) -->
            <div>
              <button
                type="button"
                onclick={() => (calSettingsExpanded = !calSettingsExpanded)}
                aria-expanded={calSettingsExpanded}
                class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-xl px-2 py-2 text-left"
              >
                <Calendar size={16} class="shrink-0" style="color: var(--text-muted);" />
                <div class="flex min-w-0 flex-1 items-center gap-2 text-[13px]">
                  <span class="truncate font-medium" style="color: var(--text-primary);">
                    {selectedCalendar?.summary ?? d.editor.calendar}
                  </span>
                  <span
                    class="h-2.5 w-2.5 shrink-0 rounded-full"
                    style="background-color: {activeColorHex};"
                  ></span>
                  <span class="truncate text-[12px]" style="color: var(--text-muted);">
                    · {availabilityLabel} · {visibilityLabel}
                  </span>
                </div>
                <ChevronDown
                  size={14}
                  class="shrink-0"
                  style="color: var(--text-muted); transform: rotate({calSettingsExpanded
                    ? 180
                    : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
                />
              </button>

              {#if calSettingsExpanded}
                <div class="gm3-collapse-panel ml-7 grid grid-cols-1 gap-3 px-2 pt-1.5 pb-2 sm:grid-cols-2">
                  <div class="space-y-1">
                    <span class="flex items-center gap-1.5 text-[11px] font-medium" style="color: var(--text-secondary);">
                      <Calendar size={12} />
                      <span>{d.editor.calendar}</span>
                    </span>
                    <Dropdown
                      fullWidth={true}
                      disabled={!canEditSchedule}
                      ariaLabel={d.editor.calendar}
                      value={calendarId}
                      leadingDotColor={selectedCalendarHex}
                      options={calendarOptions}
                      onChange={(v) => (calendarId = v)}
                    />
                  </div>

                  <div class="space-y-1">
                    <span class="flex items-center gap-1.5 text-[11px] font-medium" style="color: var(--text-secondary);">
                      <Palette size={12} />
                      <span>{d.editor.color}</span>
                    </span>
                    <Dropdown
                      fullWidth={true}
                      ariaLabel={d.editor.color}
                      value={colorId ?? '__calendar__'}
                      leadingDotColor={activeColorHex}
                      options={colorOptions}
                      onChange={(v) => (colorId = v === '__calendar__' ? null : v)}
                    />
                  </div>

                  <div class="space-y-1">
                    <span class="flex items-center gap-1.5 text-[11px] font-medium" style="color: var(--text-secondary);">
                      <Briefcase size={12} />
                      <span>{d.editor.availabilityBusy} / {d.editor.availabilityFree}</span>
                    </span>
                    <Dropdown
                      fullWidth={true}
                      disabled={!canEditSchedule}
                      ariaLabel={d.editor.availabilityBusy}
                      value={transparency}
                      options={availabilityOptions}
                      onChange={(v) => (transparency = v as EventTransparency)}
                    />
                  </div>

                  <div class="space-y-1">
                    <span class="flex items-center gap-1.5 text-[11px] font-medium" style="color: var(--text-secondary);">
                      <Eye size={12} />
                      <span>{d.editor.visibilityDefault}</span>
                    </span>
                    <Dropdown
                      fullWidth={true}
                      disabled={!canEditSchedule}
                      ariaLabel={d.editor.visibilityDefault}
                      value={visibility}
                      options={visibilityOptions}
                      onChange={(v) => (visibility = v as EventVisibility)}
                    />
                  </div>
                </div>
              {/if}
            </div>

            <!-- 5. Description (Collapsed by Default Unless Non-Empty) -->
            <div>
              <button
                type="button"
                onclick={() => {
                  descExpanded = !descExpanded;
                  if (descExpanded && canEditSchedule) {
                    requestAnimationFrame(() => descInputEl?.focus());
                  }
                }}
                aria-expanded={descExpanded}
                class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-xl px-2 py-2 text-left"
              >
                <AlignLeft size={16} class="shrink-0" style="color: var(--text-muted);" />
                <span
                  class="min-w-0 flex-1 truncate text-[13px]"
                  style="color: {description.trim() ? 'var(--text-primary)' : 'var(--text-muted)'};"
                >
                  {description.trim() || d.editor.addDescriptionPrompt}
                </span>
                <ChevronDown
                  size={14}
                  class="shrink-0"
                  style="color: var(--text-muted); transform: rotate({descExpanded
                    ? 180
                    : 0}deg); transition: transform var(--dur-press) var(--ease-out);"
                />
              </button>

              {#if descExpanded}
                <div class="gm3-collapse-panel ml-7 px-2 pt-1 pb-2">
                  <textarea
                    bind:this={descInputEl}
                    rows={4}
                    disabled={!canEditSchedule}
                    bind:value={description}
                    placeholder={d.editor.descriptionPlaceholder}
                    class="w-full rounded-lg border p-3 text-[13px] disabled:opacity-60"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  ></textarea>
                </div>
              {/if}
            </div>
          </div>

          <!-- Right Column: Tamu -->
          <div class="min-w-0 space-y-2 border-t pt-4 md:border-t-0 md:border-l md:pt-0 md:pl-5" style="border-color: var(--border-grid);">
            <h3 class="px-2 pb-1 text-[13px] font-semibold" style="color: var(--text-secondary);">
              {d.editor.guestsSection}
            </h3>

            <button
              type="button"
              onclick={() => {
                guestsExpanded = !guestsExpanded;
                if (guestsExpanded && canEditSchedule) {
                  requestAnimationFrame(() => guestInputEl?.focus());
                }
              }}
              aria-expanded={guestsExpanded}
              class="gm3-hover-surface flex w-full items-center gap-2.5 rounded-xl px-2 py-2 text-left"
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
              <div class="gm3-collapse-panel space-y-2.5 px-2 pt-1">
                <div class="flex items-center gap-1.5">
                  <input
                    bind:this={guestInputEl}
                    type="email"
                    disabled={!canEditSchedule}
                    bind:value={attendeeInput}
                    onkeydown={(e) => {
                      if (e.key === 'Enter') {
                        e.preventDefault();
                        addAttendeeEmail();
                      }
                    }}
                    placeholder={d.editor.attendeePlaceholder}
                    class="h-8 min-w-0 flex-1 rounded-lg border px-2.5 text-[12px] disabled:opacity-60"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  />
                  <button
                    type="button"
                    disabled={!canEditSchedule}
                    onclick={addAttendeeEmail}
                    aria-label={d.editor.addAttendee}
                    class="gm3-pressable gm3-hover-surface flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border disabled:opacity-50"
                    style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                  >
                    <Plus size={14} />
                  </button>
                </div>

                {#if attendees.length > 0}
                  <div class="flex flex-wrap gap-1.5">
                    {#each attendees as att (att.email)}
                      <span
                        class="inline-flex max-w-full items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[12px]"
                        style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
                      >
                        <span class="truncate">{att.displayName || att.email}</span>
                        {#if att.isOrganizer}
                          <span class="shrink-0 text-[10px] font-medium" style="color: var(--text-muted);">
                            · {d.detail.organizer}
                          </span>
                        {:else if canEditSchedule}
                          <button
                            type="button"
                            onclick={() => removeAttendee(att.email)}
                            class="shrink-0 rounded-full opacity-70 hover:opacity-100"
                            aria-label={d.common.delete}
                          >
                            <X size={12} />
                          </button>
                        {/if}
                      </span>
                    {/each}
                  </div>

                  <div class="space-y-1.5 border-t pt-2" style="border-color: var(--border-grid);">
                    <div class="flex items-center gap-1.5 text-[11px]" style="color: var(--text-secondary);">
                      <Mail size={13} />
                      <span>{d.editor.sendUpdates}</span>
                    </div>
                    <Dropdown
                      size="sm"
                      fullWidth={true}
                      disabled={!canEditSchedule}
                      ariaLabel={d.editor.sendUpdates}
                      value={sendUpdates}
                      options={sendUpdatesOptions}
                      onChange={(v) => (sendUpdates = v as SendUpdates)}
                    />

                    {#if (isOffline && sendUpdates !== 'none') || existing?.pendingSendUpdates}
                      <span
                        class="inline-block rounded-full px-2.5 py-0.5 text-[11px] font-medium"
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
        </div>
      </div>

      <!-- Footer -->
      <div
        class="flex shrink-0 items-center justify-end gap-2 border-t px-5 py-3"
        style="border-color: var(--border-grid); background-color: var(--bg-surface);"
      >
        <button
          type="button"
          onclick={onClose}
          class="gm3-pressable gm3-hover-surface rounded-full px-4 py-1.5 text-[13px] font-medium"
          style="color: var(--text-secondary);"
        >
          {d.common.cancel}
        </button>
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
</div>

{#if showScopeDialog}
  <ScopeDialog
    mode="edit"
    allowThisAndFollowing={canEditSchedule}
    onSelect={(scope) => {
      showScopeDialog = false;
      void commitSave(scope);
    }}
    onCancel={() => (showScopeDialog = false)}
  />
{/if}
