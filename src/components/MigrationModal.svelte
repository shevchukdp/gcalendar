<script lang="ts">
  import { Calendar, CheckSquare, UploadCloud, X } from 'lucide-svelte';
  import { appStore, extractErrorMessage, isTauriRuntime } from '../lib/stores/app.svelte';
  import { fmt, i18n } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import type { MigrationPromptDto } from '../lib/types';

  interface Props {
    prompt: MigrationPromptDto;
    onDone: () => void;
  }

  let { prompt, onDone }: Props = $props();

  const d = $derived(i18n.dict);
  let busy = $state(false);
  let errorMsg = $state<string | null>(null);

  async function migrate() {
    if (!isTauriRuntime()) return;
    busy = true;
    errorMsg = null;
    try {
      await ipc.migrateLocalToGoogle();
      appStore.pendingMigration = null;
      await Promise.all([appStore.refreshEvents(), appStore.refreshTasks()]);
      onDone();
    } catch (err) {
      errorMsg = extractErrorMessage(err, d.errors.saveFailed);
    } finally {
      busy = false;
    }
  }

  async function discard() {
    if (!isTauriRuntime()) return;
    busy = true;
    errorMsg = null;
    try {
      await ipc.discardLocalData();
      appStore.pendingMigration = null;
      await Promise.all([appStore.refreshEvents(), appStore.refreshTasks()]);
      onDone();
    } catch (err) {
      errorMsg = extractErrorMessage(err, d.errors.saveFailed);
    } finally {
      busy = false;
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
    aria-labelledby="migration-title"
    class="gm3-modal-surface w-full max-w-md rounded-2xl border p-5"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <div class="flex items-center justify-between gap-3">
      <div class="flex items-center gap-3">
        <span
          class="flex h-10 w-10 items-center justify-center rounded-full"
          style="background-color: var(--accent-container); color: var(--on-accent-container);"
        >
          <UploadCloud size={20} />
        </span>
        <h2 id="migration-title" class="text-[18px] font-semibold" style="color: var(--text-primary);">
          {d.migration.title}
        </h2>
      </div>
      <button
        type="button"
        onclick={onDone}
        aria-label={d.common.close}
        class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
        style="color: var(--text-secondary);"
      >
        <X size={17} />
      </button>
    </div>

    <p class="mt-3 text-[13px]" style="color: var(--text-secondary);">
      {d.migration.subtitle}
    </p>

    <div
      class="mt-3 space-y-2 rounded-xl border p-3 text-[13px]"
      style="background-color: var(--bg-surface); border-color: var(--border-grid);"
    >
      <div class="flex items-center gap-2 font-medium" style="color: var(--text-primary);">
        <Calendar size={15} style="color: var(--accent);" />
        <span class="tabular-nums">{fmt(d.migration.eventsCount, { n: prompt.localEventsCount })}</span>
      </div>
      <div class="flex items-center gap-2 font-medium" style="color: var(--text-primary);">
        <CheckSquare size={15} style="color: var(--accent);" />
        <span class="tabular-nums">{fmt(d.migration.tasksCount, { n: prompt.localTasksCount })}</span>
      </div>
    </div>

    <p class="mt-3 text-[12px]" style="color: var(--text-muted);">
      {fmt(d.migration.targetInfo, {
        cal: prompt.targetCalendarName,
        list: prompt.targetTaskListName,
      })}
    </p>

    {#if errorMsg}
      <div
        class="mt-3 rounded-xl border p-2.5 text-[12px]"
        style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
      >
        {errorMsg}
      </div>
    {/if}

    <div class="mt-5 flex flex-wrap justify-end gap-2">
      <button
        type="button"
        disabled={busy}
        onclick={discard}
        class="gm3-pressable gm3-hover-surface rounded-full border px-4 py-1.5 text-[13px] font-medium disabled:opacity-50"
        style="border-color: var(--danger-border); color: var(--danger);"
      >
        {d.migration.discardButton}
      </button>
      <button
        type="button"
        disabled={busy}
        onclick={migrate}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold disabled:opacity-50"
        style="background-color: var(--accent); color: var(--on-accent);"
      >
        {busy ? d.common.loading : d.migration.migrateButton}
      </button>
    </div>
  </div>
</div>
