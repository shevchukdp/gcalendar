<script lang="ts">
  import { untrack } from 'svelte';
  import { Bell, X } from 'lucide-svelte';
  import { i18n } from '../lib/i18n.svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { resolveCalendarPalette } from '../lib/colors';
  import ReminderEditor from './ReminderEditor.svelte';
  import type { CalendarRecord, ReminderRule } from '../lib/types';

  interface Props {
    calendar: CalendarRecord;
    onClose: () => void;
  }

  let { calendar, onClose }: Props = $props();

  const d = $derived(i18n.dict);
  const pal = $derived(
    resolveCalendarPalette(calendar.colorId, calendar.backgroundColor, appStore.isDark),
  );

  let timedRules = $state<ReminderRule[]>([]);
  let allDayRules = $state<ReminderRule[]>([]);
  let saving = $state(false);
  let initializedCalId: string | null = null;

  $effect(() => {
    const id = calendar.id;
    if (initializedCalId === id) return;
    initializedCalId = id;
    untrack(() => {
      timedRules = [...calendar.defaultReminders];
      allDayRules = [...calendar.allDayDefaultReminders];
    });
  });

  async function save() {
    const targetId = calendar.id;
    const closeFn = onClose;
    saving = true;
    const updated = await appStore.updateCalendar({
      calendarId: targetId,
      defaultReminders: timedRules,
      allDayDefaultReminders: allDayRules,
    });
    saving = false;
    if (updated) closeFn();
  }
</script>

<div
  class="gm3-backdrop fixed inset-0 z-50 flex items-center justify-center p-4"
  style="background-color: var(--bg-scrim);"
>
  <div
    role="dialog"
    aria-modal="true"
    aria-labelledby="cal-rem-title"
    class="gm3-modal-surface flex max-h-[88vh] w-full max-w-lg flex-col rounded-2xl border"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <div
      class="flex items-center justify-between border-b px-5 py-4"
      style="border-color: var(--border-grid);"
    >
      <div class="flex items-center gap-2.5">
        <span
          class="flex h-8 w-8 items-center justify-center rounded-full"
          style="background-color: {pal.bg}; color: {pal.text};"
        >
          <Bell size={16} />
        </span>
        <div>
          <h2 id="cal-rem-title" class="text-[17px] font-semibold" style="color: var(--text-primary);">
            {d.reminders.calendarModalTitle}
          </h2>
          <p class="text-[12px]" style="color: var(--text-muted);">{calendar.summary}</p>
        </div>
      </div>

      <button
        type="button"
        onclick={onClose}
        aria-label={d.common.close}
        class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
        style="color: var(--text-secondary);"
      >
        <X size={17} />
      </button>
    </div>

    <div class="flex-1 space-y-5 overflow-y-auto px-5 py-4">
      <section>
        <h3 class="text-[13px] font-semibold" style="color: var(--text-primary);">
          {d.reminders.calendarModalTimed}
        </h3>
        <p class="mb-2.5 text-[12px]" style="color: var(--text-muted);">
          {d.reminders.calendarModalTimedHint}
        </p>
        <ReminderEditor
          rules={timedRules}
          onChange={(next) => (timedRules = next)}
          emptyHint={d.reminders.calendarDefaultsEmpty}
        />
      </section>

      <section class="border-t pt-4" style="border-color: var(--border-grid);">
        <h3 class="text-[13px] font-semibold" style="color: var(--text-primary);">
          {d.reminders.calendarModalAllDay}
        </h3>
        <p class="mb-2.5 text-[12px]" style="color: var(--text-muted);">
          {d.reminders.calendarModalAllDayHint}
        </p>
        <ReminderEditor
          rules={allDayRules}
          onChange={(next) => (allDayRules = next)}
          emptyHint={d.reminders.calendarDefaultsEmpty}
        />
      </section>
    </div>

    <div
      class="flex justify-end gap-2 border-t px-5 py-3.5"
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
        type="button"
        disabled={saving}
        onclick={save}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold disabled:opacity-50"
        style="background-color: var(--accent); color: var(--on-accent);"
      >
        {saving ? d.common.loading : d.common.save}
      </button>
    </div>
  </div>
</div>
