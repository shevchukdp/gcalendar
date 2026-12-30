<script lang="ts">
  import {
    Bell,
    Calendar,
    Clock,
    Copy,
    ExternalLink,
    Lock,
    MapPin,
    Pencil,
    Repeat,
    Trash2,
    Users,
    Video,
    X,
  } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import { formatFullDate, formatTimeStr, i18n, inferPlatformLabel, parseYmd } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { formatReminderText } from '../lib/reminders';
  import { formatRruleDescription } from '../lib/rrule';
  import type { EventInstance, RsvpStatus } from '../lib/types';

  interface Props {
    event: EventInstance;
    closing?: boolean;
    onClose: () => void;
    onEdit: (ev: EventInstance) => void;
    onDelete: (ev: EventInstance) => void;
    onRsvp: (ev: EventInstance, status: RsvpStatus) => void;
    onDuplicate: (ev: EventInstance) => void;
    onSkipOccurrence: (ev: EventInstance) => void;
    onEndSeries: (ev: EventInstance) => void;
    onMakeOneOff: (ev: EventInstance) => void;
  }

  let {
    event,
    closing = false,
    onClose,
    onEdit,
    onDelete,
    onRsvp,
    onDuplicate,
    onSkipOccurrence,
    onEndSeries,
    onMakeOneOff,
  }: Props = $props();

  const d = $derived(i18n.dict);
  const calendar = $derived(appStore.calendars.find((c) => c.id === event.calendarId));
  const calendarWritable = $derived(
    !calendar || calendar.accessRole === 'owner' || calendar.accessRole === 'writer',
  );
  const palette = $derived(
    resolveEventPalette(event.colorId, event.effectiveColorHex, appStore.isDark),
  );

  let linkCopied = $state(false);

  const scheduleText = $derived.by(() => {
    if (event.isAllDay) {
      const start = parseYmd(event.startAt);
      const endEx = parseYmd(event.endAt);
      const endInc = new Date(endEx.getFullYear(), endEx.getMonth(), endEx.getDate() - 1);
      if (endInc.getTime() <= start.getTime()) {
        return `${formatFullDate(start, i18n.lang)} · ${d.common.allDay}`;
      }
      return `${formatFullDate(start, i18n.lang)} – ${formatFullDate(endInc, i18n.lang)}`;
    }
    const s = new Date(event.startAt);
    const e = new Date(event.endAt);
    const sameDay =
      s.getFullYear() === e.getFullYear() &&
      s.getMonth() === e.getMonth() &&
      s.getDate() === e.getDate();
    if (sameDay) {
      return `${formatFullDate(s, i18n.lang)} · ${formatTimeStr(s, appStore.settings.timeFormat)} – ${formatTimeStr(e, appStore.settings.timeFormat)}`;
    }
    return `${formatFullDate(s, i18n.lang)} ${formatTimeStr(s, appStore.settings.timeFormat)} – ${formatFullDate(e, i18n.lang)} ${formatTimeStr(e, appStore.settings.timeFormat)}`;
  });

  const joinLabel = $derived(
    inferPlatformLabel(event.meetingUrl, event.meetingProvider, i18n.lang),
  );

  async function copyMeetingLink() {
    if (!event.meetingUrl) return;
    try {
      await navigator.clipboard.writeText(event.meetingUrl);
      linkCopied = true;
      setTimeout(() => {
        linkCopied = false;
      }, 1800);
    } catch {
      // ignore clipboard errors
    }
  }
</script>

<aside
  data-closing={closing ? 'true' : 'false'}
  aria-label={d.detail.title}
  class="gm3-drawer-right fixed inset-y-0 right-0 z-40 flex w-full max-w-[392px] flex-col border-l"
  style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
>
  <!-- Header Actions -->
  <div
    class="flex items-center justify-between border-b px-4 py-3"
    style="border-color: var(--border-grid);"
  >
    <div class="flex items-center gap-2">
      <span
        class="h-3.5 w-3.5 rounded-full"
        style="background-color: {palette.solidBg};"
      ></span>
      <span class="text-[13px] font-medium" style="color: var(--text-secondary);">
        {calendar?.summary ?? d.detail.calendar}
      </span>
    </div>

    <div class="flex items-center gap-1">
      <button
        type="button"
        onclick={() => onEdit(event)}
        title={d.common.edit}
        aria-label={d.common.edit}
        class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
        style="color: var(--text-secondary);"
      >
        <Pencil size={16} />
      </button>
      <button
        type="button"
        disabled={!calendarWritable}
        onclick={() => {
          if (!calendarWritable) return;
          onDuplicate(event);
        }}
        title={d.detail.duplicate}
        aria-label={d.detail.duplicate}
        class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full disabled:cursor-not-allowed disabled:opacity-45"
        style="color: var(--text-secondary);"
      >
        <Copy size={16} />
      </button>
      {#if event.canEditSchedule}
        <button
          type="button"
          onclick={() => onDelete(event)}
          title={d.common.delete}
          aria-label={d.common.delete}
          class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
          style="color: var(--danger);"
        >
          <Trash2 size={16} />
        </button>
      {/if}
      <button
        type="button"
        onclick={onClose}
        title={d.common.close}
        aria-label={d.common.close}
        class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
        style="color: var(--text-secondary);"
      >
        <X size={17} />
      </button>
    </div>
  </div>

  <!-- Body -->
  <div class="flex-1 space-y-5 overflow-y-auto px-5 py-4">
    <!-- Title & Status -->
    <div>
      <h2
        class="text-[20px] leading-snug font-semibold {event.selfRsvp === 'declined' ? 'line-through opacity-65' : ''}"
        style="color: var(--text-primary);"
      >
        {event.summary || d.common.untitledEvent}
      </h2>

      <div class="mt-2 flex flex-wrap gap-1.5">
        {#if event.pendingMeet}
          <span
            class="inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium"
            style="background-color: var(--warning-bg); color: var(--warning);"
          >
            Meet · {d.common.pendingUntilOnline}
          </span>
        {/if}
        {#if event.pendingSendUpdates}
          <span
            class="inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-[11px] font-medium"
            style="background-color: var(--warning-bg); color: var(--warning);"
          >
            {d.editor.sendUpdates} · {d.common.pendingUntilOnline}
          </span>
        {/if}
      </div>

      {#if !event.canEditSchedule}
        <div
          class="mt-3 flex items-start gap-2 rounded-xl border p-2.5 text-[12px]"
          style="background-color: var(--bg-surface); border-color: var(--border-grid); color: var(--text-secondary);"
        >
          <Lock size={14} class="mt-0.5 shrink-0" />
          <span>{d.detail.readOnlyHint}</span>
        </div>
      {/if}
    </div>

    <!-- Join Meeting CTA -->
    {#if event.meetingUrl}
      <div class="flex items-center gap-2">
        <button
          type="button"
          onclick={() => event.meetingUrl && ipc.openExternalUrl(event.meetingUrl)}
          class="gm3-pressable flex flex-1 items-center justify-center gap-2 rounded-full px-4 py-2.5 text-[13px] font-semibold"
          style="background-color: var(--accent); color: var(--on-accent);"
        >
          <Video size={16} />
          <span>{joinLabel}</span>
          <ExternalLink size={14} />
        </button>
        <button
          type="button"
          onclick={copyMeetingLink}
          title={d.common.copyLink}
          class="gm3-pressable gm3-hover-surface flex h-10 items-center gap-1.5 rounded-full border px-3 text-[12px]"
          style="border-color: var(--border-subtle); color: var(--text-secondary);"
        >
          <Copy size={14} />
          <span>{linkCopied ? d.common.copied : d.common.copyLink}</span>
        </button>
      </div>
    {/if}

    <!-- Schedule -->
    <div class="space-y-3 text-[13px]">
      <div class="flex items-start gap-3">
        <Clock size={17} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
        <div>
          <div class="tabular-nums font-medium" style="color: var(--text-primary);">
            {scheduleText}
          </div>
          {#if !event.isAllDay}
            <div class="text-[12px]" style="color: var(--text-muted);">
              {event.startTz}
            </div>
          {/if}
        </div>
      </div>

      {#if event.rrule}
        <div class="flex items-start gap-3">
          <Repeat size={17} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
          <span style="color: var(--text-secondary);">
            {formatRruleDescription(
              event.rrule,
              i18n.lang,
              event.isAllDay ? parseYmd(event.startAt) : new Date(event.startAt),
            )}
          </span>
        </div>
      {/if}

      {#if event.isRecurring}
        <div class="mt-2 flex flex-wrap gap-1.5">
          <button
            type="button"
            disabled={!event.canEditSchedule}
            onclick={() => {
              if (!event.canEditSchedule) return;
              onSkipOccurrence(event);
            }}
            title={d.detail.skipOccurrence}
            aria-label={d.detail.skipOccurrence}
            class="gm3-pressable gm3-hover-surface rounded-full border px-3 py-1 text-[12px] font-medium disabled:cursor-not-allowed disabled:opacity-45"
            style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-secondary);"
          >
            <span>{d.detail.skipOccurrence}</span>
          </button>
          <button
            type="button"
            disabled={!event.canEditSchedule}
            onclick={() => {
              if (!event.canEditSchedule) return;
              onEndSeries(event);
            }}
            title={d.detail.endSeries}
            aria-label={d.detail.endSeries}
            class="gm3-pressable gm3-hover-surface rounded-full border px-3 py-1 text-[12px] font-medium disabled:cursor-not-allowed disabled:opacity-45"
            style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-secondary);"
          >
            <span>{d.detail.endSeries}</span>
          </button>
          <button
            type="button"
            disabled={!event.canEditSchedule}
            onclick={() => {
              if (!event.canEditSchedule) return;
              onMakeOneOff(event);
            }}
            title={d.detail.makeOneOff}
            aria-label={d.detail.makeOneOff}
            class="gm3-pressable gm3-hover-surface rounded-full border px-3 py-1 text-[12px] font-medium disabled:cursor-not-allowed disabled:opacity-45"
            style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-secondary);"
          >
            <span>{d.detail.makeOneOff}</span>
          </button>
        </div>
      {/if}

      {#if event.location}
        <div class="flex items-start gap-3">
          <MapPin size={17} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
          <span class="break-words" style="color: var(--text-primary);">{event.location}</span>
        </div>
      {/if}

      <!-- Reminders -->
      <div class="flex items-start gap-3">
        <Bell size={17} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
        <div class="space-y-1">
          {#if event.effectiveReminders.length === 0}
            <span style="color: var(--text-muted);">{d.detail.noReminders}</span>
          {:else}
            {#each event.effectiveReminders as rem, idx (`${rem.method}-${rem.minutes}-${idx}`)}
              <div style="color: var(--text-primary);">
                {formatReminderText(rem, i18n.lang)}
              </div>
            {/each}
          {/if}
          {#if event.useDefaultReminders}
            <div class="text-[11px]" style="color: var(--text-muted);">
              {d.detail.usingCalendarDefault}
            </div>
          {/if}
        </div>
      </div>

      <!-- Description -->
      {#if event.description}
        <div
          class="border-t pt-3 text-[13px] whitespace-pre-wrap"
          style="border-color: var(--border-grid); color: var(--text-secondary);"
        >
          {event.description}
        </div>
      {/if}

      <!-- Attendees & Organizer -->
      {#if event.attendees.length > 0 || event.organizerEmail}
        <div class="border-t pt-3" style="border-color: var(--border-grid);">
          <div class="mb-2 flex items-center gap-2 text-[12px] font-semibold" style="color: var(--text-secondary);">
            <Users size={15} />
            <span>{d.detail.attendees} ({event.attendees.length})</span>
          </div>
          {#if event.organizerEmail}
            <div class="mb-2 text-[12px]" style="color: var(--text-muted);">
              {d.detail.organizer}: {event.organizerDisplayName || event.organizerEmail}
            </div>
          {/if}
          <ul class="space-y-1.5">
            {#each event.attendees as att (att.email)}
              <li class="flex items-center justify-between gap-2 text-[12px]">
                <span class="truncate" style="color: var(--text-primary);">
                  {att.displayName || att.email}
                  {#if att.isSelf}
                    <span style="color: var(--text-muted);"> {d.detail.selfSuffix}</span>
                  {/if}
                </span>
                <span
                  class="shrink-0 rounded-full px-2 py-0.5 text-[11px] font-medium"
                  style={att.responseStatus === 'accepted'
                    ? 'background-color: var(--success-bg); color: var(--success);'
                    : att.responseStatus === 'declined'
                      ? 'background-color: var(--danger-bg); color: var(--danger);'
                      : att.responseStatus === 'tentative'
                        ? 'background-color: var(--warning-bg); color: var(--warning);'
                        : 'background-color: var(--bg-surface); color: var(--text-muted);'}
                >
                  {att.responseStatus === 'accepted'
                    ? d.detail.rsvpYes
                    : att.responseStatus === 'declined'
                      ? d.detail.rsvpNo
                      : att.responseStatus === 'tentative'
                        ? d.detail.rsvpMaybe
                        : d.detail.rsvpPending}
                </span>
              </li>
            {/each}
          </ul>
        </div>
      {/if}
    </div>
  </div>

  <!-- Footer Inline RSVP -->
  {#if event.attendees.length > 0 || !event.isOrganizer}
    <div
      class="flex items-center justify-between gap-2 border-t px-5 py-3"
      style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
    >
      <span class="text-[12px] font-medium" style="color: var(--text-secondary);">
        {d.detail.rsvpPrompt}
      </span>
      <div class="flex items-center gap-1.5">
        {#each [
          { status: 'accepted' as RsvpStatus, label: d.detail.rsvpYes },
          { status: 'tentative' as RsvpStatus, label: d.detail.rsvpMaybe },
          { status: 'declined' as RsvpStatus, label: d.detail.rsvpNo },
        ] as opt (opt.status)}
          {@const active = event.selfRsvp === opt.status}
          <button
            type="button"
            onclick={() => onRsvp(event, opt.status)}
            class="gm3-pressable rounded-full border px-3 py-1 text-[12px] font-medium"
            style={active
              ? 'background-color: var(--accent-container); border-color: var(--accent); color: var(--on-accent-container);'
              : 'background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);'}
          >
            {opt.label}
          </button>
        {/each}
      </div>
    </div>
  {:else}
    <div
      class="flex items-center justify-end gap-2 border-t px-5 py-3"
      style="background-color: var(--bg-surface); border-color: var(--border-subtle);"
    >
      <button
        type="button"
        onclick={() => onEdit(event)}
        class="gm3-pressable inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 text-[13px] font-medium"
        style="background-color: var(--accent-container); color: var(--on-accent-container);"
      >
        <Calendar size={14} />
        <span>{d.common.edit}</span>
      </button>
    </div>
  {/if}
</aside>
