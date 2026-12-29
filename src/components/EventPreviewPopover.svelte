<script lang="ts">
  import {
    Bell,
    Clock,
    ExternalLink,
    Lock,
    MapPin,
    Maximize2,
    Pencil,
    Repeat,
    Trash2,
    Video,
    X,
  } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveEventPalette } from '../lib/colors';
  import {
    formatFullDate,
    formatTimeStr,
    i18n,
    inferPlatformLabel,
    parseYmd,
  } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { formatReminderText } from '../lib/reminders';
  import { formatRruleDescription } from '../lib/rrule';
  import type { EventInstance, RsvpStatus } from '../lib/types';

  interface Props {
    event: EventInstance;
    anchorRect: DOMRect | null;
    onClose: () => void;
    onExpand: (ev: EventInstance) => void;
    onEdit: (ev: EventInstance) => void;
    onDelete: (ev: EventInstance) => void;
    onRsvp: (ev: EventInstance, status: RsvpStatus) => void;
  }

  let { event, anchorRect, onClose, onExpand, onEdit, onDelete, onRsvp }: Props = $props();

  const d = $derived(i18n.dict);
  const calendar = $derived(appStore.calendars.find((c) => c.id === event.calendarId));
  const palette = $derived(
    resolveEventPalette(event.colorId, event.effectiveColorHex, appStore.isDark),
  );

  const POPOVER_W = 348;
  const POPOVER_EST_H = 380;
  const MARGIN = 12;

  let viewportW = $state(typeof window !== 'undefined' ? window.innerWidth : 1200);
  let viewportH = $state(typeof window !== 'undefined' ? window.innerHeight : 780);

  $effect(() => {
    const onResize = () => {
      viewportW = window.innerWidth;
      viewportH = window.innerHeight;
    };
    window.addEventListener('resize', onResize);
    return () => window.removeEventListener('resize', onResize);
  });

  const pos = $derived.by(() => {
    const maxX = Math.max(MARGIN, viewportW - POPOVER_W - MARGIN);
    const maxY = Math.max(60, viewportH - POPOVER_EST_H - MARGIN);

    if (!anchorRect) {
      return {
        x: Math.round(Math.min(maxX, Math.max(MARGIN, (viewportW - POPOVER_W) / 2))),
        y: Math.round(Math.min(maxY, 84)),
      };
    }

    // Prefer right side of the event card; fall back to left side if overflowing
    let x = anchorRect.right + 10;
    if (x + POPOVER_W > viewportW - MARGIN) {
      x = anchorRect.left - POPOVER_W - 10;
    }
    if (x < MARGIN) {
      x = Math.min(maxX, Math.max(MARGIN, anchorRect.left));
    }
    const y = Math.min(maxY, Math.max(60, anchorRect.top));
    return { x: Math.round(x), y: Math.round(y) };
  });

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
    return `${formatFullDate(s, i18n.lang)} · ${formatTimeStr(
      s,
      appStore.settings.timeFormat,
    )} – ${formatTimeStr(e, appStore.settings.timeFormat)}`;
  });

  const joinLabel = $derived(
    inferPlatformLabel(event.meetingUrl, event.meetingProvider, i18n.lang),
  );
</script>

<div
  data-event-preview
  role="dialog"
  aria-label={event.summary || d.detail.title}
  class="gm3-floating-preview fixed left-0 top-0 z-40 w-[348px] max-w-[calc(100vw-24px)] overflow-y-auto rounded-2xl border"
  style="
    transform: translate3d({pos.x}px, {pos.y}px, 0);
    max-height: {Math.max(240, viewportH - pos.y - MARGIN)}px;
    background-color: var(--bg-elevated);
    border-color: var(--border-subtle);
    box-shadow: var(--shadow-lg);
  "
>
  {#key event.instanceKey}
    <div class="gm3-preview-swap">
      <!-- Top Action Bar -->
      <div
        class="flex items-center justify-between border-b px-3.5 py-2.5"
        style="border-color: var(--border-grid);"
      >
        <div class="flex min-w-0 items-center gap-2">
          <span
            class="h-3 w-3 shrink-0 rounded-full"
            style="background-color: {palette.solidBg};"
          ></span>
          <span class="truncate text-[12px] font-medium" style="color: var(--text-secondary);">
            {calendar?.summary ?? d.detail.calendar}
          </span>
        </div>

        <div class="flex shrink-0 items-center gap-0.5">
          <button
            type="button"
            onclick={() => onEdit(event)}
            title={d.common.edit}
            aria-label={d.common.edit}
            class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
            style="color: var(--text-secondary);"
          >
            <Pencil size={14} />
          </button>
          {#if event.canEditSchedule}
            <button
              type="button"
              onclick={() => onDelete(event)}
              title={d.common.delete}
              aria-label={d.common.delete}
              class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
              style="color: var(--danger);"
            >
              <Trash2 size={14} />
            </button>
          {/if}
          <button
            type="button"
            onclick={() => onExpand(event)}
            title={d.detail.viewFullDetails}
            aria-label={d.detail.viewFullDetails}
            class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
            style="color: var(--text-secondary);"
          >
            <Maximize2 size={14} />
          </button>
          <button
            type="button"
            onclick={onClose}
            title={d.common.close}
            aria-label={d.common.close}
            class="gm3-pressable gm3-hover-surface flex h-7 w-7 items-center justify-center rounded-full"
            style="color: var(--text-secondary);"
          >
            <X size={15} />
          </button>
        </div>
      </div>

      <!-- Body -->
      <div class="space-y-3 px-4 py-3.5 text-[13px]">
        <div class="flex items-start justify-between gap-2">
          <h3
            class="text-[16px] leading-snug font-semibold {event.selfRsvp === 'declined'
              ? 'line-through opacity-65'
              : ''}"
            style="color: var(--text-primary);"
          >
            {event.summary || d.common.untitledEvent}
          </h3>
          {#if !event.canEditSchedule}
            <Lock size={14} class="mt-1 shrink-0" style="color: var(--text-muted);" />
          {/if}
        </div>

        <div class="space-y-2 text-[12px]">
          <div class="flex items-start gap-2.5">
            <Clock size={14} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
            <span class="tabular-nums" style="color: var(--text-primary);">{scheduleText}</span>
          </div>

          {#if event.rrule}
            <div class="flex items-start gap-2.5">
              <Repeat size={14} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
              <span style="color: var(--text-secondary);">
                {formatRruleDescription(
                  event.rrule,
                  i18n.lang,
                  event.isAllDay ? parseYmd(event.startAt) : new Date(event.startAt),
                )}
              </span>
            </div>
          {/if}

          {#if event.location}
            <div class="flex items-start gap-2.5">
              <MapPin size={14} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
              <span class="line-clamp-2 break-words" style="color: var(--text-secondary);">
                {event.location}
              </span>
            </div>
          {/if}

          {#if event.effectiveReminders.length > 0}
            <div class="flex items-start gap-2.5">
              <Bell size={14} class="mt-0.5 shrink-0" style="color: var(--text-muted);" />
              <span style="color: var(--text-secondary);">
                {formatReminderText(event.effectiveReminders[0], i18n.lang)}
                {#if event.effectiveReminders.length > 1}
                  <span style="color: var(--text-muted);">
                    (+{event.effectiveReminders.length - 1})
                  </span>
                {/if}
              </span>
            </div>
          {/if}
        </div>

        {#if event.meetingUrl}
          <button
            type="button"
            onclick={() => event.meetingUrl && ipc.openExternalUrl(event.meetingUrl)}
            class="gm3-pressable flex w-full items-center justify-center gap-2 rounded-full px-3.5 py-2 text-[12px] font-semibold"
            style="background-color: var(--accent); color: var(--on-accent);"
          >
            <Video size={14} />
            <span>{joinLabel}</span>
            <ExternalLink size={12} />
          </button>
        {/if}

        <!-- Footer: Expand Link + Inline RSVP -->
        <div
          class="flex flex-wrap items-center justify-between gap-2 border-t pt-2.5"
          style="border-color: var(--border-grid);"
        >
          {#if event.attendees.length > 0 || !event.isOrganizer}
            <div class="flex items-center gap-1">
              {#each [
                { status: 'accepted' as RsvpStatus, label: d.detail.rsvpYes },
                { status: 'tentative' as RsvpStatus, label: d.detail.rsvpMaybe },
                { status: 'declined' as RsvpStatus, label: d.detail.rsvpNo },
              ] as opt (opt.status)}
                {@const active = event.selfRsvp === opt.status}
                <button
                  type="button"
                  onclick={() => onRsvp(event, opt.status)}
                  class="gm3-pressable rounded-full border px-2.5 py-0.5 text-[11px] font-medium"
                  style={active
                    ? 'background-color: var(--accent-container); border-color: var(--accent); color: var(--on-accent-container);'
                    : 'background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);'}
                >
                  {opt.label}
                </button>
              {/each}
            </div>
          {:else}
            <span></span>
          {/if}

          <button
            type="button"
            onclick={() => onExpand(event)}
            class="gm3-pressable rounded-full px-2.5 py-1 text-[11px] font-semibold"
            style="color: var(--accent);"
          >
            {d.detail.viewFullDetails}
          </button>
        </div>
      </div>
    </div>
  {/key}
</div>
