<script lang="ts">
  import { Trash2, X } from 'lucide-svelte';
  import { fmt, i18n } from '../lib/i18n.svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import type { AccountDto } from '../lib/types';

  interface Props {
    account: AccountDto;
    onClose: () => void;
  }

  let { account, onClose }: Props = $props();

  const d = $derived(i18n.dict);

  let removing = $state(false);
  let errorMsg = $state<string | null>(null);

  async function confirmRemove() {
    if (removing) return;
    const accountId = account.id;
    const closeFn = onClose;
    removing = true;
    errorMsg = null;
    try {
      const ok = await appStore.removeAccount(accountId);
      if (ok) {
        closeFn();
      } else {
        errorMsg = appStore.errorBanner ?? d.errors.saveFailed;
      }
    } finally {
      removing = false;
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
    aria-labelledby="account-del-title"
    class="gm3-modal-surface w-full max-w-sm rounded-2xl border p-5"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <div class="flex items-center justify-between gap-3">
      <div class="flex items-center gap-3">
        <span
          class="flex h-9 w-9 shrink-0 items-center justify-center rounded-full"
          style="background-color: var(--danger-bg); color: var(--danger);"
        >
          <Trash2 size={17} />
        </span>
        <h2
          id="account-del-title"
          class="text-[17px] font-semibold"
          style="color: var(--text-primary);"
        >
          {d.settings.accountRemoveConfirmTitle}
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

    <p class="mt-3 text-[13px] leading-relaxed break-words" style="color: var(--text-secondary);">
      {fmt(d.settings.accountRemoveConfirmBody, { email: account.accountEmail })}
    </p>

    {#if errorMsg}
      <div
        role="alert"
        class="mt-3 rounded-xl border px-3 py-2 text-[12px]"
        style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
      >
        {errorMsg}
      </div>
    {/if}

    <div class="mt-5 flex justify-end gap-2">
      <button
        type="button"
        disabled={removing}
        onclick={onClose}
        class="gm3-pressable gm3-hover-surface rounded-full px-4 py-1.5 text-[13px] font-medium disabled:opacity-50"
        style="color: var(--text-secondary);"
      >
        {d.common.cancel}
      </button>
      <button
        type="button"
        disabled={removing}
        onclick={confirmRemove}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold disabled:opacity-50"
        style="background-color: var(--danger); color: var(--on-accent);"
      >
        {removing ? d.common.loading : d.settings.accountRemoveConfirmAction}
      </button>
    </div>
  </div>
</div>
