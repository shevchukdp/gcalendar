<script lang="ts">
  import { CircleCheck, ExternalLink, KeyRound, X } from 'lucide-svelte';
  import { appStore, extractErrorMessage, isTauriRuntime } from '../lib/stores/app.svelte';
  import { i18n } from '../lib/i18n.svelte';
  import { ipc } from '../lib/ipc';
  import { oauthErrorText } from '../lib/locales/helpers';

  interface Props {
    onClose: () => void;
  }

  let { onClose }: Props = $props();

  const d = $derived(i18n.dict);

  let clientId = $state('');
  let clientSecret = $state('');
  let busy = $state(false);
  let errorMsg = $state<string | null>(null);

  async function startOAuth(e: SubmitEvent) {
    e.preventDefault();
    errorMsg = null;

    const trimmedId = clientId.trim();
    const trimmedSecret = clientSecret.trim();

    if (!trimmedId && !appStore.oauth.hasClientCredentials) {
      errorMsg = d.oauth.errMissingClientId;
      return;
    }

    if (!isTauriRuntime()) return;

    busy = true;
    try {
      const status = await ipc.oauthStart({
        clientId: trimmedId || undefined,
        clientSecret: trimmedSecret || undefined,
      });
      appStore.oauth = status;
      if (status.state === 'connected') {
        await appStore.refreshEvents();
        onClose();
      } else if (status.lastError) {
        errorMsg = oauthErrorText(i18n.lang, status.lastError);
      }
    } catch (err) {
      errorMsg = oauthErrorText(i18n.lang, extractErrorMessage(err, d.errors.generic));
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
    aria-labelledby="oauth-wizard-title"
    tabindex="-1"
    class="gm3-modal-surface flex max-h-[90vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border"
    style="background-color: var(--bg-elevated); border-color: var(--border-subtle); box-shadow: var(--shadow-lg);"
  >
    <form onsubmit={startOAuth} class="flex min-h-0 flex-1 flex-col overflow-hidden">
    <div
      class="flex items-center justify-between border-b px-5 py-4"
      style="border-color: var(--border-grid);"
    >
      <div class="flex items-center gap-2.5">
        <span
          class="flex h-8 w-8 items-center justify-center rounded-full"
          style="background-color: var(--accent-container); color: var(--on-accent-container);"
        >
          <KeyRound size={16} />
        </span>
        <h2 id="oauth-wizard-title" class="text-[17px] font-semibold" style="color: var(--text-primary);">
          {d.oauth.title}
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

    <div class="flex-1 space-y-4 overflow-y-auto px-5 py-4 text-[13px]">
      <p style="color: var(--text-secondary);">{d.oauth.subtitle}</p>

      {#if appStore.oauth.hasClientCredentials}
        <div
          class="flex items-start gap-2 rounded-xl border p-3 text-[12px]"
          style="background-color: var(--success-bg); border-color: var(--success-border); color: var(--success);"
        >
          <CircleCheck size={15} class="mt-0.5 shrink-0" />
          <span>
            {d.oauth.savedCredentialsNotice}
            {#if appStore.oauth.clientIdPreview}
              ({appStore.oauth.clientIdPreview})
            {/if}
          </span>
        </div>
      {/if}

      <div class="space-y-3 rounded-xl border p-3.5" style="background-color: var(--bg-surface); border-color: var(--border-grid);">
        <div>
          <h3 class="font-semibold" style="color: var(--text-primary);">{d.oauth.step1Title}</h3>
          <p class="mt-0.5 text-[12px]" style="color: var(--text-muted);">{d.oauth.step1Desc}</p>
          <button
            type="button"
            onclick={() => ipc.openExternalUrl('https://console.cloud.google.com/apis/library')}
            class="gm3-pressable mt-2 inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-[12px] font-medium"
            style="border-color: var(--border-subtle); background-color: var(--bg-elevated); color: var(--accent);"
          >
            <span>{d.oauth.openConsole}</span>
            <ExternalLink size={12} />
          </button>
        </div>

        <div class="border-t pt-2.5" style="border-color: var(--border-grid);">
          <h3 class="font-semibold" style="color: var(--text-primary);">{d.oauth.step2Title}</h3>
          <p class="mt-0.5 text-[12px]" style="color: var(--text-muted);">{d.oauth.step2Desc}</p>
        </div>

        <div class="space-y-2.5 border-t pt-2.5" style="border-color: var(--border-grid);">
          <h3 class="font-semibold" style="color: var(--text-primary);">{d.oauth.step3Title}</h3>

          <div>
            <label class="mb-1 block text-[12px] font-medium" style="color: var(--text-secondary);">
              {d.oauth.clientIdLabel}
              <input
                type="text"
                bind:value={clientId}
                placeholder="1234567890-xxxx.apps.googleusercontent.com"
                class="mt-1 h-9 w-full rounded-lg border px-3 text-[12px]"
                style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            </label>
          </div>

          <div>
            <label class="mb-1 block text-[12px] font-medium" style="color: var(--text-secondary);">
              {d.oauth.clientSecretLabel}
              <input
                type="password"
                bind:value={clientSecret}
                placeholder="GOCSPX-..."
                class="mt-1 h-9 w-full rounded-lg border px-3 text-[12px]"
                style="background-color: var(--bg-elevated); border-color: var(--border-subtle); color: var(--text-primary);"
              />
            </label>
          </div>
        </div>
      </div>

      {#if errorMsg}
        <div
          class="rounded-xl border p-3 text-[12px]"
          style="background-color: var(--danger-bg); border-color: var(--danger-border); color: var(--danger);"
        >
          {errorMsg}
        </div>
      {/if}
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
        type="submit"
        disabled={busy}
        class="gm3-pressable rounded-full px-5 py-1.5 text-[13px] font-semibold disabled:opacity-60"
        style="background-color: var(--accent); color: var(--on-accent);"
      >
        {busy ? d.oauth.connecting : d.oauth.startConnect}
      </button>
    </div>
    </form>
  </div>
</div>
