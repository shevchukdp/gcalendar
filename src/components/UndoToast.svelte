<script lang="ts">
  import { X } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { i18n } from '../lib/i18n.svelte';

  const d = $derived(i18n.dict);
</script>

{#if appStore.undoToast}
  {@const toast = appStore.undoToast}
  <div
    class="pointer-events-none fixed inset-x-0 bottom-5 z-50 flex justify-center px-4"
  >
    <div
      role="status"
      data-closing={toast.closing ? 'true' : 'false'}
      class="gm3-toast-surface pointer-events-auto flex items-center gap-3 rounded-xl border px-4 py-2.5 text-[13px]"
      style="background-color: var(--text-primary); color: var(--bg-canvas); border-color: transparent; box-shadow: var(--shadow-lg);"
    >
      <span class="font-medium">{toast.message}</span>
      {#if toast.undoLabel && toast.onUndo}
        <button
          type="button"
          onclick={() => appStore.triggerUndo()}
          class="gm3-pressable rounded-md px-2 py-0.5 font-semibold"
          style="color: var(--accent-container);"
        >
          {toast.undoLabel}
        </button>
      {/if}
      <button
        type="button"
        onclick={() => appStore.dismissToast()}
        aria-label={d.common.close}
        class="gm3-pressable flex h-6 w-6 items-center justify-center rounded-full opacity-75 hover:opacity-100"
      >
        <X size={14} />
      </button>
    </div>
  </div>
{/if}
