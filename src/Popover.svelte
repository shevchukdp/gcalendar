<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "./lib/ipc";
  import { tr, fmtTime, resolveLocale, type Locale } from "./lib/i18n";

  interface Ev { id: string; account: string; summary: string; start: string; conferences: { name: string; uri: string }[] }
  interface Account { id: string; account_email: string; is_primary: boolean }

  let upNext = $state<Ev[]>([]);
  let accounts = $state<Account[]>([]);
  let selected = $state<string | null>(null);
  const locale: Locale = resolveLocale(document.documentElement.lang);

  async function load() {
    const from = new Date();
    const to = new Date(from.getTime() + 21 * 86400000); // agenda scope
    const all =
      (await invoke<Ev[]>("events_list", {
        accountIds: selected ? [selected] : null,
        from: from.toISOString(),
        to: to.toISOString(),
      })) ?? [];
    upNext = all.sort((a, b) => a.start.localeCompare(b.start)).slice(0, 5);
    accounts = (await invoke<Account[]>("accounts_list")) ?? [];
  }
  onMount(load);

  async function sync() { await invoke("sync_now"); load(); }
</script>

<div class="pop">
  <h3>{tr(locale, "up_next")}</h3>
  <ol>
    {#each upNext as e}
      <li>
        <b>{fmtTime(new Date(e.start), locale)}</b> {e.summary}
        {#each e.conferences as c}<a href={c.uri} target="_blank" rel="noreferrer">{tr(locale, "join")} {c.name}</a>{/each}
      </li>
    {:else}
      <li>{tr(locale, "no_events")}</li>
    {/each}
  </ol>
  <div class="row">
    <select value={selected ?? ""} onchange={(ev) => { selected = (ev.target as HTMLSelectElement).value || null; load(); }}>
      <option value="">{tr(locale, "all_accounts")}</option>
      {#each accounts as a}<option value={a.id}>{a.account_email}</option>{/each}
    </select>
    <button onclick={sync}>{tr(locale, "sync_now")}</button>
  </div>
</div>

<style>
  .pop { padding: 10px; }
  h3 { color: var(--text-muted); font-size: 12px; margin: 0 0 4px; }
  ol { padding-left: 18px; margin: 0; }
  li b, a { font-variant-numeric: tabular-nums; }
  a { color: var(--accent); }
  .row { display: flex; gap: 6px; }
  select, button { border: 1px solid var(--border-subtle); background: var(--bg-surface); color: var(--text-secondary); border-radius: 16px; padding: 2px 10px; transition: background var(--t-pop) var(--ease-out); }
  select:hover, button:hover { background: var(--bg-surface-hover); }
</style>
