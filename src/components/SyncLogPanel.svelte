<script lang="ts">
  import { X } from 'lucide-svelte';
  import { appStore } from '../lib/stores/app.svelte';
  import { i18n } from '../lib/i18n.svelte';

  interface Props {
    settingsOpen: boolean;
  }

  let { settingsOpen }: Props = $props();

  const d = $derived(i18n.dict);
  let recentEl: HTMLDivElement | undefined = $state();

  $effect(() => {
    void appStore.syncLogLines.length;
    if (recentEl) {
      recentEl.scrollTop = recentEl.scrollHeight;
    }
  });

  function closeLogWindow(): void {
    void appStore.updateSettings({ logWindow: false });
  }
</script>

<aside
  aria-labelledby="sync-log-title"
  class="gm3-popover-surface fixed top-[76px] z-40 flex w-[430px] flex-col rounded-xl border p-3 text-[12px]"
  style="right: {settingsOpen ? '488px' : '16px'}; background-color: var(--bg-surface); border-color: var(--border-grid); box-shadow: var(--shadow-lg);"
>
  <div class="flex items-center justify-between gap-2 border-b pb-2" style="border-color: var(--border-grid);">
    <h2 id="sync-log-title" class="text-[13px] font-semibold" style="color: var(--text-primary);">
      {d.synclog.title}
    </h2>
    <button
      type="button"
      onclick={closeLogWindow}
      aria-label={d.common.close}
      class="gm3-pressable gm3-hover-surface flex h-8 w-8 items-center justify-center rounded-full"
      style="color: var(--text-secondary);"
    >
      <X size={17} />
    </button>
  </div>

  <section class="border-t pt-2.5" style="border-color: var(--border-grid);">
    <h3 class="text-[11.5px] font-medium" style="color: var(--text-secondary);">{d.synclog.recent}</h3>
    {#if appStore.syncLogLines.length === 0}
      <p class="mt-1 text-[11px]" style="color: var(--text-muted);">{d.synclog.empty}</p>
    {:else}
      <div
        bind:this={recentEl}
        class="mt-1 flex max-h-[220px] flex-col gap-1 overflow-y-auto"
      >
        {#each appStore.syncLogLines as entry (`${entry.loggedAt}:${entry.line}`)}
          <div class="flex flex-wrap gap-1 text-[10.5px]">
            <span class="tabular-nums shrink-0" style="color: var(--text-muted);">{entry.loggedAt}</span>
            <span style="color: var(--text-secondary);">{entry.line}</span>
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <section class="border-t pt-2.5" style="border-color: var(--border-grid);">
    <h3 class="text-[11.5px] font-medium" style="color: var(--text-secondary);">{d.synclog.issues}</h3>
    {#if appStore.syncIssues.length === 0}
      <p class="mt-1 text-[11px]" style="color: var(--text-muted);">{d.synclog.empty}</p>
    {:else}
      <div class="mt-1 flex max-h-[160px] flex-col gap-1 overflow-y-auto">
        {#each appStore.syncIssues as issue (`${issue.scope}:${issue.targetId}`)}
          <div class="flex flex-wrap gap-1 text-[10.5px]">
            <span class="font-medium" style="color: var(--text-primary);">{issue.scope}</span>
            <span class="tabular-nums shrink-0" style="color: var(--text-muted);">{issue.targetId}</span>
            <span style="color: var(--text-secondary);">{issue.message}</span>
            <span class="tabular-nums shrink-0" style="color: var(--text-muted);">{issue.lastSeen.slice(0, 10)}</span>
          </div>
        {/each}
      </div>
    {/if}
  </section>
</aside>
