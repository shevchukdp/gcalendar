<script lang="ts">
  import { invoke } from "./lib/ipc";
  import { tr, type Locale } from "./lib/i18n";

  let { locale, accounts, onDone }: {
    locale: Locale;
    accounts: { id: string; account_email: string; is_primary: boolean }[];
    onDone: () => void;
  } = $props();

  let mode = $state<"time" | "all_day" | "task">("time");
  let text = $state("");
  let start = $state("");
  let end = $state("");
  // svelte-ignore state_referenced_locally
  let account = $state(accounts.find((a) => a.is_primary)?.id ?? accounts[0]?.id ?? "");
  let calendar = $state("");
  let busy = $state(false);

  async function submit() {
    if (!text.trim()) return;
    busy = true;
    await invoke("quick_add", {
      mode,
      accountId: account,
      calendarId: calendar || "primary",
      text: text.trim(),
      start: start ? new Date(start).toISOString() : null,
      end: end ? new Date(end).toISOString() : null,
    });
    busy = false;
    text = "";
    onDone();
  }
</script>

<div class="qa" role="dialog" aria-label={tr(locale, "quickadd")}>
  <div class="modes">
    {#each ["time", "all_day", "task"] as m}
      <button class:active={mode === m} onclick={() => (mode = m as "time")}>{tr(locale, `quickadd.${m}`)}</button>
    {/each}
  </div>
  <!-- svelte-ignore a11y_autofocus -->
  <input autofocus placeholder="{tr(locale, 'quickadd')}…" bind:value={text}
    onkeydown={(e) => e.key === "Enter" && submit()} />
  {#if mode !== "all_day"}
    <input type="datetime-local" bind:value={start} />
    {#if mode === "time"}<input type="datetime-local" bind:value={end} />{/if}
  {/if}
  <select bind:value={account}>
    {#each accounts as a}<option value={a.id}>{a.account_email}</option>{/each}
  </select>
  <input placeholder={tr(locale, "panel.calendars")} bind:value={calendar} />
  <button disabled={busy} onclick={submit}>{tr(locale, "quickadd.enter")}</button>
</div>

<style>
  .qa { display: grid; gap: 6px; padding: 10px; }
  .modes { display: flex; gap: 4px; }
  .modes button { border: 1px solid var(--border-subtle); background: var(--bg-surface); color: var(--text-secondary); border-radius: 16px; padding: 2px 10px; transition: background var(--t-pop) var(--ease-out); }
  button.active { color: var(--accent); font-weight: 700; background: var(--accent-container); }
  input, select { border: 1px solid var(--border-subtle); background: var(--bg-elevated); color: var(--text-primary); border-radius: 8px; padding: 2px 6px; font-variant-numeric: tabular-nums; }
</style>
