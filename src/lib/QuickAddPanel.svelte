<script lang="ts">
  import QuickAdd from "../QuickAdd.svelte";
  let { locale, accounts, onDone }: {
    locale: import("../lib/i18n").Locale;
    accounts: { id: string; account_email: string; is_primary: boolean }[];
    onDone: () => void;
  } = $props();
</script>

<div class="wrap rounded-2xl bg-elevated shadow-lg">
  <QuickAdd {locale} {accounts} {onDone} />
</div>

<style>
  /* D16 standalone card frame: frameless 540×360 rounded-2xl card. */
  .wrap {
    position: fixed; top: 8px; right: 8px;
    width: 540px;
    height: 360px;
    overflow: hidden;
    background: var(--bg-elevated);
    border: 0;
    border-radius: 16px;
    box-shadow: var(--shadow-lg);
    transform-origin: top right;
    /* GPU-only: transform + opacity, 0ms when the tier is "off" */
    animation: qa-in var(--dur-drawer) var(--ease-drawer) both;
  }
  .rounded-2xl { border-radius: 16px; }
  .bg-elevated { background: var(--bg-elevated); }
  .shadow-lg { box-shadow: var(--shadow-lg); }
  @keyframes qa-in {
    from { transform: scale(0.97); opacity: 0; }
    to { transform: scale(1); opacity: 1; }
  }
</style>
