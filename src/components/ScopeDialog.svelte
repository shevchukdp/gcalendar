<script lang="ts">
  import { onMount } from 'svelte';
  import { X } from 'lucide-svelte';
  import { i18n } from '../lib/i18n.svelte';
  import type { EditScope } from '../lib/types';

  interface Props {
    mode: 'edit' | 'delete';
    allowThisAndFollowing?: boolean;
    onSelect: (scope: EditScope) => void;
    onCancel: () => void;
  }

  let { mode, allowThisAndFollowing = true, onSelect, onCancel }: Props = $props();

  const d = $derived(i18n.dict);
  let chosen = $state<EditScope>('single');

  onMount(() => {
    // Nested scope dialogs (e.g. inside EventEditorModal) must close before the
    // outer modal in the Esc cascade; capture prevents the window bubble handler
    // from closing the parent editor in the same press.
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      e.preventDefault();
      onCancel();
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  });

  const options = $derived(
    [
      { id: 'single' as EditScope, label: d.scope.single },
      ...(allowThisAndFollowing
        ? [{ id: 'this_and_following' as EditScope, label: d.scope.thisAndFollowing }]
        : []),
      { id: 'all' as EditScope, label: d.scope.all },
    ],
  );
</script>

<div
  class="gm3-backdrop fixed inset-0 z-50 flex items-center justify-center p-4"
  style="background-color: var(--bg-scrim);"
>
  <div
    role="dialog"
    aria-modal="true"
    aria-labelledby="scope-dialog-title"
    class="gm3-modal-surface w-full max-w-sm rounded-2xl border p-5"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <div class="flex items-center justify-between gap-2">
      <h2
        id="scope-dialog-title"
        class="text-[18px] font-semibold"
        style="color: var(--text-primary);"
      >
        {mode === 'delete' ? d.scope.deleteTitle : d.scope.editTitle}
      </h2>
      <button
        type="button"
        onclick={onCancel}
        aria-label={d.common.close}
        class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
        style="color: var(--text-secondary);"
      >
        <X size={17} />
      </button>
    </div>

    <div class="mt-4 space-y-2.5 text-[13px]">
      {#each options as opt (opt.id)}
        <label
          class="gm3-hover-surface flex cursor-pointer items-center gap-3 rounded-xl px-2.5 py-2"
        >
          <input
            type="radio"
            name="recurring-scope"
            checked={chosen === opt.id}
            onchange={() => (chosen = opt.id)}
          />
          <span style="color: var(--text-primary);">{opt.label}</span>
        </label>
      {/each}
    </div>

    <div class="mt-5 flex justify-end gap-2">
      <button
        type="button"
        onclick={onCancel}
        class="gm3-pressable gm3-hover-surface rounded-full px-4 py-1.5 text-[13px] font-medium"
        style="color: var(--text-secondary);"
      >
        {d.common.cancel}
      </button>
      <button
        type="button"
        onclick={() => onSelect(chosen)}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold"
        style="background-color: {mode === 'delete' ? 'var(--danger)' : 'var(--accent)'}; color: var(--on-accent);"
      >
        {d.common.confirm}
      </button>
    </div>
  </div>
</div>
