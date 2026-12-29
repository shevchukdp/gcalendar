<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import { Calendar, Check, Palette, X } from 'lucide-svelte';
  import { i18n } from '../lib/i18n.svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import {
    GOOGLE_CALENDAR_COLORS,
    getContrastForeground,
    getGoogleCalendarColorById,
  } from '../lib/colors';
  import type { CalendarRecord } from '../lib/types';

  interface Props {
    existing?: CalendarRecord | null;
    onClose: () => void;
  }

  let { existing = null, onClose }: Props = $props();

  const d = $derived(i18n.dict);

  let summary = $state('');
  let description = $state('');
  let colorId = $state('16');
  let saving = $state(false);
  let formError = $state<string | null>(null);

  let nameInputEl: HTMLInputElement | undefined = $state();
  let initializedKey: string | null = null;

  function resolveInitialColorId(cal: CalendarRecord | null): string {
    if (!cal) return '16';
    if (cal.colorId && getGoogleCalendarColorById(cal.colorId)) {
      return cal.colorId;
    }
    const upper = cal.backgroundColor.trim().toUpperCase();
    return GOOGLE_CALENDAR_COLORS.find((c) => c.hex === upper)?.id ?? '16';
  }

  $effect(() => {
    const key = existing ? existing.id : '__create__';
    if (initializedKey === key) return;
    initializedKey = key;
    untrack(() => {
      if (existing) {
        summary = existing.summary;
        description = existing.description;
        colorId = resolveInitialColorId(existing);
      } else {
        summary = '';
        description = '';
        colorId = '16';
      }
      formError = null;
    });
  });

  onMount(() => {
    requestAnimationFrame(() => {
      nameInputEl?.focus();
      if (existing) nameInputEl?.select();
    });
  });

  const isEdit = $derived(Boolean(existing));
  const canEditDescription = $derived(!existing || existing.accessRole === 'owner');
  const activeColor = $derived(
    getGoogleCalendarColorById(colorId) ?? getGoogleCalendarColorById('16')!,
  );

  async function handleSubmit(e: SubmitEvent) {
    e.preventDefault();
    if (saving) return;

    const trimmedName = summary.trim();
    if (!trimmedName) {
      formError = d.calendars.validationNameRequired;
      nameInputEl?.focus();
      return;
    }

    const target = existing;
    const closeFn = onClose;
    const selectedColor = activeColor;
    const allowDesc = !target || target.accessRole === 'owner';
    const trimmedDesc = description.trim();

    formError = null;
    saving = true;

    try {
      if (target) {
        const updated = await appStore.updateCalendar({
          calendarId: target.id,
          summary: trimmedName,
          ...(allowDesc ? { description: trimmedDesc } : {}),
          colorId: selectedColor.id,
          backgroundColor: selectedColor.hex,
          foregroundColor: getContrastForeground(selectedColor.hex, '#FFFFFF', '#1D1D1D'),
        });
        if (updated) {
          closeFn();
        } else {
          formError = appStore.errorBanner ?? d.errors.saveFailed;
        }
      } else {
        const created = await appStore.createCalendar({
          summary: trimmedName,
          description: trimmedDesc || undefined,
          colorId: selectedColor.id,
          backgroundColor: selectedColor.hex,
          foregroundColor: getContrastForeground(selectedColor.hex, '#FFFFFF', '#1D1D1D'),
          timeZone: appStore.localTimeZone,
        });
        if (created) {
          closeFn();
        } else {
          formError = appStore.errorBanner ?? d.errors.saveFailed;
        }
      }
    } finally {
      saving = false;
    }
  }
</script>

<div
  class="gm3-backdrop fixed inset-0 z-50 flex items-center justify-center p-4"
  style="background-color: var(--bg-scrim);"
>
  <div
    role="dialog"
    aria-modal="true"
    aria-labelledby="cal-form-title"
    class="gm3-modal-surface flex max-h-[88vh] w-full max-w-md flex-col overflow-hidden rounded-2xl border"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <form onsubmit={handleSubmit} class="flex flex-col overflow-hidden">
      <!-- Header -->
      <div
        class="flex items-center justify-between border-b px-5 py-4"
        style="border-color: var(--border-grid);"
      >
        <div class="flex items-center gap-2.5">
          <span
            class="flex h-8 w-8 items-center justify-center rounded-full border"
            style="
              background-color: {activeColor.hex};
              border-color: rgba(128, 128, 128, 0.28);
              color: {getContrastForeground(activeColor.hex)};
            "
          >
            <Calendar size={15} />
          </span>
          <h2 id="cal-form-title" class="text-[17px] font-semibold" style="color: var(--text-primary);">
            {isEdit ? d.calendars.editTitle : d.calendars.createTitle}
          </h2>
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

      <!-- Body -->
      <div class="flex-1 space-y-4 overflow-y-auto px-5 py-4">
        <label class="block space-y-1.5">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.calendars.nameLabel}
          </span>
          <input
            bind:this={nameInputEl}
            type="text"
            maxlength={120}
            bind:value={summary}
            placeholder={d.calendars.namePlaceholder}
            class="h-10 w-full rounded-xl border px-3 text-[13px] font-medium outline-none"
            style="background-color: var(--bg-surface); border-color: {formError
              ? 'var(--danger)'
              : 'var(--border-subtle)'}; color: var(--text-primary);"
          />
        </label>

        <label class="block space-y-1.5">
          <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
            {d.calendars.descriptionLabel}
            <span class="font-normal" style="color: var(--text-muted);">
              ({d.common.optional})
            </span>
          </span>
          <textarea
            rows={3}
            disabled={!canEditDescription}
            bind:value={description}
            placeholder={d.calendars.descriptionPlaceholder}
            class="w-full rounded-xl border p-3 text-[13px] outline-none disabled:cursor-not-allowed disabled:opacity-60"
            style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
          ></textarea>
          {#if !canEditDescription}
            <p class="text-[11px]" style="color: var(--text-muted);">
              {d.calendars.descriptionNonOwnerHint}
            </p>
          {/if}
        </label>

        <!-- 24-Color Official Google Calendar Swatch Picker -->
        <div class="space-y-2">
          <div class="flex items-center justify-between gap-2">
            <span class="flex items-center gap-1.5 text-[12px] font-medium" style="color: var(--text-secondary);">
              <Palette size={13} />
              <span>{d.calendars.colorLabel}</span>
            </span>
            <span class="text-[12px] font-medium" style="color: var(--text-muted);">
              {i18n.lang === 'en' ? activeColor.nameEn : activeColor.nameId}
            </span>
          </div>

          <div
            class="grid grid-cols-6 gap-2 rounded-xl border p-3 sm:grid-cols-8"
            style="background-color: var(--bg-surface); border-color: var(--border-grid);"
          >
            {#each GOOGLE_CALENDAR_COLORS as color (color.id)}
              {@const active = colorId === color.id}
              {@const label = i18n.lang === 'en' ? color.nameEn : color.nameId}
              <button
                type="button"
                onclick={() => (colorId = color.id)}
                title={label}
                aria-label={label}
                aria-pressed={active}
                class="gm3-pressable mx-auto flex h-7 w-7 items-center justify-center rounded-full border"
                style="
                  background-color: {color.hex};
                  border-color: rgba(128, 128, 128, 0.28);
                  color: {getContrastForeground(color.hex)};
                  {active ? 'box-shadow: 0 0 0 2px var(--bg-surface), 0 0 0 4px var(--accent);' : ''}
                "
              >
                {#if active}
                  <Check size={13} strokeWidth={3} />
                {/if}
              </button>
            {/each}
          </div>
        </div>

        {#if formError}
          <div
            role="alert"
            class="rounded-xl border px-3 py-2 text-[12px]"
            style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
          >
            {formError}
          </div>
        {/if}
      </div>

      <!-- Footer -->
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
          type="submit"
          disabled={saving}
          class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold disabled:opacity-50"
          style="background-color: var(--accent); color: var(--on-accent);"
        >
          {saving ? d.common.loading : isEdit ? d.common.save : d.common.create}
        </button>
      </div>
    </form>
  </div>
</div>
