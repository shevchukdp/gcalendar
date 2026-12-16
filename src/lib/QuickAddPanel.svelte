<script lang="ts">
  import QuickAdd from "../QuickAdd.svelte";
  let { locale, accounts, onDone }: {
    locale: import("../lib/i18n").Locale;
    accounts: { id: string; account_email: string; is_primary: boolean }[];
    onDone: () => void;
  } = $props();
</script>

<div class="wrap">
  <QuickAdd {locale} {accounts} {onDone} />
</div>

<style>
  .wrap {
    position: fixed; top: 8px; right: 8px;
    background: var(--bg-elevated);
    border: 1px solid var(--border-subtle);
    border-radius: 12px;
    box-shadow: 0 4px 16px rgba(0, 0, 0, 0.12);
    transform-origin: top right;
    /* GPU-only: transform + opacity, 0ms when the tier is "off" */
    animation: qa-in var(--t-drawer) var(--ease-drawer) both;
  }
  @keyframes qa-in {
    from { transform: scale(0.97); opacity: 0; }
    to { transform: scale(1); opacity: 1; }
  }
</style>
