<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "./lib/ipc";
  import { tr, fmtDate, fmtTime, resolveLocale, type Locale } from "./lib/i18n";
  import { monthMatrix, weekDays, dayBounds } from "./lib/time";
  import QuickAddPanel from "./lib/QuickAddPanel.svelte";

  interface Account { id: string; account_email: string; is_primary: boolean; status: string }
  interface Ev {
    id: string; account: string; calendar: string; summary: string;
    start: string; end: string; allDay: boolean; location?: string;
    mapsUrl?: string; conferences: { name: string; uri: string }[]; rrule?: string;
  }

  let accounts = $state<Account[]>([]);
  let events = $state<Ev[]>([]);
  let selected = $state<string | null>(null); // null = All accounts
  let view = $state<"month" | "week" | "day" | "agenda">("week");
  let palette = $state(false);
  let query = $state("");
  let locale = $state<Locale>(resolveLocale(document.documentElement.lang));
  let quick = $state(false);
  let conflicts = $state<{ id: string; field: string; local: string; remote: string }[]>([]);

  const filtered = $derived(
    events.filter((e) => !selected || e.account === selected)
  );
  const found = $derived(
    query
      ? filtered.filter(
          (e) =>
            e.summary.toLowerCase().includes(query.toLowerCase()) ||
            (e.location ?? "").toLowerCase().includes(query.toLowerCase())
        )
      : filtered
  );

  const WINDOW_DAYS = { month: 31, week: 7, day: 1, agenda: 21 } as const;

  async function load() {
    accounts = (await invoke<Account[]>("accounts_list")) ?? [];
    // the command needs an explicit window (spec §6.1)
    const from = new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()));
    const to = new Date(from.getTime() + WINDOW_DAYS[view] * 86400000);
    events =
      (await invoke<Ev[]>("events_list", {
        accountIds: selected ? [selected] : null,
        from: from.toISOString(),
        to: to.toISOString(),
      })) ?? [];
    conflicts =
      (await invoke<{ id: string; field: string; local: string; remote: string }[]>(
        "conflicts_list"
      )) ?? [];
  }

  onMount(() => {
    load();
    const onKey = (ev: KeyboardEvent) => {
      if (ev.ctrlKey && ev.key.toLowerCase() === "k") { palette = !palette; ev.preventDefault(); }
      if (!palette && !quick) {
        switch (ev.key.toLowerCase()) {
          case "d": view = "day"; break;
          case "w": view = "week"; break;
          case "m": view = "month"; break;
          case "a": view = "agenda"; break;
          case "t": load(); break;
          case "n": quick = true; break;
        }
      }
      // D16 Esc cascade inside QuickAdd: step 2 goes back to step 1, a second
      // Esc closes the card (QuickAdd's own listener invokes onDone). Do not
      // clear the quick flag here while a card is mounted.
      if (ev.key === "Escape") {
        palette = false;
      }
    };
    const onSettings = () => {
      palette = true;
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("gcalendar:settings", onSettings);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("gcalendar:settings", onSettings);
    };
  });

  function select(id: string | null) { selected = id; load(); }

  // §6 Demo Mode: keep the chosen side, drop the conflict, then refresh.
  async function resolve(id: string, side: "local" | "remote") {
    await invoke("resolve_conflict", { id, side });
    conflicts = (await invoke<{ id: string; field: string; local: string; remote: string }[]>(
      "conflicts_list"
    )) ?? [];
    load();
  }

  // §5.7: day columns bucket by the display zone, not UTC midnight.
  const displayTz = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  function onDay(d: Date, list: Ev[]) {
    const [a, b] = dayBounds(displayTz, d.getUTCFullYear(), d.getUTCMonth() + 1, d.getUTCDate());
    return list.filter((e) => {
      const t = Date.parse(e.start);
      return t >= a && t <= b;
    });
  }

  const now = new Date();
  const month = $derived(monthMatrix(now.getUTCFullYear(), now.getUTCMonth() + 1, locale));
  const monday = $derived(weekDays(new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate() - ((now.getUTCDay() + 6) % 7)))));

  // D27: empty day/week grid — true when no displayed day column holds an
  // event (the same condition the eframe time_grid empty message keys off).
  const gridEmpty = $derived(
    (view === "day" ? monday.slice(0, 1) : monday).every((d) => onDay(d, filtered).length === 0)
  );

  // P40: localized compact period title (mirrors `period_title_for_week` /
  // `period_title_for_day` in crates/i18n). English keeps the short month
  // names; ru/uk/de use capitalized nominative full names.
  const monthLabel = (d: Date, singleMonth: boolean): string => {
    const tag = locale === "en" ? "en-GB" : locale;
    const useShort = locale === "en" && !singleMonth;
    const raw = new Intl.DateTimeFormat(tag, {
      month: useShort ? "short" : "long",
      timeZone: "UTC",
    }).format(d);
    return raw.charAt(0).toLocaleUpperCase(tag) + raw.slice(1);
  };

  const periodTitle = $derived.by(() => {
    if (view === "month") {
      return `${monthLabel(now, true)} ${now.getUTCFullYear()}`;
    }
    if (view === "day") {
      return `${now.getUTCDate()} ${monthLabel(now, true)} ${now.getUTCFullYear()}`;
    }
    if (view === "week") {
      const first = monday[0];
      const last = monday[6];
      if (first.getUTCMonth() === last.getUTCMonth()) {
        return `${monthLabel(first, true)} ${first.getUTCFullYear()}`;
      }
      if (first.getUTCFullYear() === last.getUTCFullYear()) {
        return `${monthLabel(first, false)} – ${monthLabel(last, false)} ${first.getUTCFullYear()}`;
      }
      return `${monthLabel(first, false)} ${first.getUTCFullYear()} – ${monthLabel(last, false)} ${last.getUTCFullYear()}`;
    }
    return `${fmtDate(now, locale)} +${WINDOW_DAYS.agenda}d`;
  });
</script>

<header>
  <strong>{tr(locale, "app.title")}</strong>
  <span class="period" title={periodTitle}>{periodTitle}</span>
  <nav>
    {#each ["month", "week", "day", "agenda"] as v}
      <button class={{ active: view === v }} onclick={() => (view = v as "month")}>{tr(locale, `view.${v}`)}</button>
    {/each}
    <button onclick={() => (palette = true)}>{tr(locale, "shortcut.search_hint")}</button>
  </nav>
  {#if conflicts.length}
    <span class="conflict-badge" role="status" title={tr(locale, "topbar.conflicts")}>
      <span class="conflict-count">⚠ {conflicts.length}</span><span class="conflict-full"> {tr(locale, "topbar.conflicts")}</span>
    </span>
  {/if}
  <select value={selected ?? ""} onchange={(e) => select((e.target as HTMLSelectElement).value || null)}>
    <option value="">{tr(locale, "all_accounts")}</option>
    {#each accounts as a}<option value={a.id}>{a.account_email}</option>{/each}
  </select>
</header>

{#if conflicts.length}
  <section class="conflicts" role="status">
    <b>{tr(locale, "conflict.title")}</b>
    {#each conflicts as c}
      <div class="crow">
        <span>{c.field}: {c.local} / {c.remote}</span>
        <button onclick={() => resolve(c.id, "local")}>{tr(locale, "conflict.restore")}</button>
        <button onclick={() => resolve(c.id, "remote")}>{tr(locale, "conflict.keep_remote")}</button>
      </div>
    {/each}
    <button onclick={() => (conflicts = [])}>{tr(locale, "conflict.dismiss")}</button>
  </section>
{/if}

<main>
  {#key view}<div class="gm3-swap">
  {#if view === "month"}
    <table class="month">
      <tbody>
      {#each month as w}
        <tr>
          {#each w as d}
            <td class={{ today: d.toISOString().slice(0, 10) === now.toISOString().slice(0, 10) }}>
              <span>{d.getUTCDate()}</span>
              {#each onDay(d, filtered) as e}
                <div class="chip">{fmtTime(new Date(e.start), locale)} {e.summary}</div>
              {/each}
            </td>
          {/each}
        </tr>
      {/each}
      </tbody>
    </table>
  {:else if view === "week" || view === "day"}
    <div class="cols-wrap">
      <div class="cols">
        {#each (view === "day" ? monday.slice(0, 1) : monday) as d}
          <div class="col">
            <h4>{fmtDate(d, locale)}</h4>
            {#each onDay(d, filtered) as e}
              <article class="ev">
                <b>{fmtTime(new Date(e.start), locale)}</b> {e.summary}
                {#if e.allDay}<i>· {tr(locale, "quickadd.all_day")}</i>{/if}
                {#if e.mapsUrl}<a href={e.mapsUrl} target="_blank" rel="noreferrer">{tr(locale, "location")}</a>{/if}
                {#each e.conferences as c}<a href={c.uri} target="_blank" rel="noreferrer">{c.name}</a>{/each}
              </article>
            {/each}
          </div>
        {/each}
      </div>
      {#if gridEmpty}
        <!-- D27: centered empty message over the day columns (mirrors the
             eframe time_grid empty state: day → free_today, week → no_events). -->
        <p class="grid-empty">
          {view === "day" ? tr(locale, "common.free_today") : tr(locale, "common.no_events")}
        </p>
      {/if}
    </div>
  {:else}
    <ol class="agenda">
      {#each filtered as e}
        <li class="gm3-hover-surface">{fmtDate(new Date(e.start), locale)} {fmtTime(new Date(e.start), locale)} — {e.summary}</li>
      {:else}
        <li>{tr(locale, "no_events")}</li>
      {/each}
    </ol>
  {/if}
  </div>{/key}
</main>

{#if palette}
  <div class="overlay" role="dialog" aria-label={tr(locale, "search")}>
    <!-- svelte-ignore a11y_autofocus -->
    <input autofocus placeholder={tr(locale, "search")} bind:value={query} />
    <ul>{#each found as e}<li>{e.summary} · {e.account}</li>{/each}</ul>
  </div>
{/if}

{#if quick}
  <QuickAddPanel {locale} accounts={accounts} onDone={() => { quick = false; load(); }} />
{/if}

<style>
  /* GM3 tokens come from src/app.css (same values as src/ui.rs). */
  header { display: flex; gap: 8px; align-items: center; padding: 8px; border-bottom: 1px solid var(--border-subtle); min-width: 0; }
  .period { max-width: 100px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text-secondary); font-variant-numeric: tabular-nums; }
  .conflict-badge { color: var(--warning); white-space: nowrap; font-variant-numeric: tabular-nums; }
  .conflict-full { display: none; }
  nav { display: flex; gap: 4px; }
  button {
    border: 1px solid var(--border-subtle);
    background: var(--bg-surface);
    color: var(--text-secondary);
    border-radius: 16px;
    padding: 2px 10px;
    transition: background var(--dur-press) var(--ease-out), color var(--dur-press) var(--ease-out);
  }
  button:hover { background: var(--bg-surface-hover); }
  button.active { color: var(--accent); font-weight: 700; background: var(--accent-container); }
  select { border: 1px solid var(--border-subtle); background: var(--bg-elevated); color: var(--text-primary); border-radius: 8px; padding: 2px 6px; }
  /* D32 grid columns shrink minmax(0,1fr): each day column is an equal 1fr
     track that can shrink past its content instead of overflowing. */
  .cols-wrap { position: relative; }
  .cols { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 8px; }
  /* D27: the centered empty-grid message (overlay over the day columns). */
  .grid-empty {
    position: absolute;
    inset: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    margin: 0;
    font-size: 13px;
    color: var(--text-muted);
    pointer-events: none;
  }
  .col { min-width: 0; }
  .col h4 { font-variant-numeric: tabular-nums; color: var(--text-muted); }
  .ev { border-left: 3px solid var(--accent); padding: 2px 6px; margin: 4px 0; background: var(--bg-surface); }
  .ev b, .chip, td { font-variant-numeric: tabular-nums; }
  .ev a { color: var(--accent); }
  .chip { font-size: 11px; background: var(--accent-container); color: var(--on-accent-container); padding: 0 4px; border-radius: 6px; }
  td.today { background: var(--bg-surface-hover); }
  .agenda { color: var(--text-secondary); }
  .agenda li { font-variant-numeric: tabular-nums; }
  .conflicts { display: grid; gap: 4px; padding: 6px 8px; background: var(--bg-surface); border-bottom: 1px solid var(--border-subtle); }
  .crow { display: flex; gap: 6px; align-items: center; color: var(--text-secondary); }
  .overlay {
    position: fixed; inset: 0; background: rgba(0, 0, 0, 0.4);
    display: grid; place-items: center;
    opacity: 1; transition: opacity var(--dur-drawer) var(--ease-drawer);
  }
  .overlay input, .overlay ul { background: var(--bg-elevated); color: var(--text-primary); }

  /* D32 TopBar label breakpoints (sm/lg/xl).
     sm (<720px, the same floor that auto-collapses the eframe sidebar):
       conflicts badge keeps the count only, period title clamped 100px.
     lg (720px..1119px): badge carries the full "Conflicts" label, period
       title widens to 210px.
     xl (>=1120px): period title unconstrained (none). */
  @media (min-width: 720px) {
    .period { max-width: 210px; }
    .conflict-full { display: inline; }
  }
  @media (min-width: 1120px) {
    .period { max-width: none; }
  }
</style>
