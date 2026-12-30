<script lang="ts">
  import { Upload, X } from 'lucide-svelte';
  import { i18n } from '../lib/i18n.svelte';
  import { modalBackdropClickOnBackdrop } from '../lib/modal';

  interface Props {
    initialPath: string;
    onSubmit: (rawPath: string) => void;
    onClose: () => void;
  }

  let { initialPath, onSubmit, onClose }: Props = $props();

  const d = $derived(i18n.dict);
  let draftPath = $state('');
  $effect(() => {
    draftPath = initialPath;
  });

  function submit() {
    onSubmit(draftPath);
  }
</script>

<div
  role="presentation"
  class="gm3-backdrop fixed inset-0 z-50 flex items-center justify-center p-4"
  style="background-color: var(--bg-scrim);"
  onclick={(e) => {
    if (modalBackdropClickOnBackdrop(e.target === e.currentTarget, true)) {
      onClose();
    }
  }}
  onkeydown={(e) => {
    if (
      (e.key === 'Enter' || e.key === ' ') &&
      modalBackdropClickOnBackdrop(e.target === e.currentTarget, true)
    ) {
      e.preventDefault();
      onClose();
    }
  }}
>
  <div
    role="dialog"
    aria-modal="true"
    aria-labelledby="ics-import-title"
    class="gm3-modal-surface w-full max-w-md rounded-2xl border p-5"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <div class="flex items-center justify-between border-b pb-4" style="border-color: var(--border-grid);">
      <div class="flex items-center gap-2.5">
        <span
          class="flex h-8 w-8 shrink-0 items-center justify-center rounded-full"
          style="background-color: var(--accent-container); color: var(--on-accent-container);"
        >
          <Upload size={15} />
        </span>
        <h2 id="ics-import-title" class="text-[17px] font-semibold" style="color: var(--text-primary);">
          {d.ics.title}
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

    <label class="mt-4 block space-y-1.5">
      <span class="block text-[12px] font-medium" style="color: var(--text-secondary);">
        {d.ics.pathHint}
      </span>
      <input
        type="text"
        bind:value={draftPath}
        placeholder={d.ics.pathHint}
        class="h-10 w-full rounded-xl border px-3 text-[13px] font-medium outline-none"
        style="background-color: var(--bg-surface); border-color: var(--border-subtle); color: var(--text-primary);"
        onkeydown={(e) => {
          if (e.key === 'Enter') {
            e.preventDefault();
            submit();
          }
        }}
      />
    </label>

    <div class="mt-5 flex justify-end gap-2">
      <button
        type="button"
        onclick={onClose}
        class="gm3-pressable gm3-hover-surface rounded-full px-4 py-1.5 text-[13px] font-medium"
        style="color: var(--text-secondary);"
      >
        {d.ics.cancel}
      </button>
      <button
        type="button"
        onclick={submit}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold"
        style="background-color: var(--accent); color: var(--on-accent);"
      >
        {d.ics.import}
      </button>
    </div>
  </div>
</div>
