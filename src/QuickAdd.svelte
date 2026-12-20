<script lang="ts">
  import { onMount, tick } from "svelte";
  import { invoke } from "./lib/ipc";
  import { tr, type Locale } from "./lib/i18n";
  import {
    buildQuickAddRange,
    defaultQuickAddRange,
    pad2,
    pickDefaultCalendarId,
    quickAddCalendars,
    toLocalYmd,
    type PopoverCalendar,
    type QuickAddMode,
  } from "./lib/popover";

  let { locale, accounts, onDone }: {
    locale: Locale;
    accounts: { id: string; account_email: string; is_primary: boolean }[];
    onDone: () => void;
  } = $props();

  interface CalendarRow extends PopoverCalendar {
    accountId?: string | null;
    accessRole?: string;
  }

  interface TaskList {
    id: string;
    account?: string;
    title: string;
  }

  interface Parsed {
    receipt: string;
    confidence: "low" | "medium" | "high";
    title: string;
    start: string | null;
    end: string | null;
    allDay: boolean;
    durationMinutes?: number | null;
    recurrenceHint?: {
      freq: string;
      byday?: number | null;
      count?: number | null;
      rrule?: string;
    } | null;
    calendarHint?: string | null;
    location?: string | null;
    warnings?: string[];
  }

  let step = $state<1 | 2>(1);
  let title = $state("");
  let parsed = $state<Parsed | null>(null);
  let parseSeq = 0;
  let mode = $state<"event" | "task">("event");
  let startDate = $state("");
  let endDate = $state("");
  let startTime = $state("09:00");
  let endTime = $state("10:00");
  let allDay = $state(false);
  let calendarId = $state("");
  let location = $state("");
  let taskDue = $state("");
  let taskListId = $state("");
  let taskNotes = $state("");
  let error = $state<string | null>(null);
  let busy = $state(false);
  let calendars = $state<CalendarRow[]>([]);
  let taskLists = $state<TaskList[]>([]);
  let inputEl = $state<HTMLInputElement | undefined>(undefined);
  let titleEl = $state<HTMLInputElement | undefined>(undefined);

  const receipt = $derived(
    parsed
      ? parsed.confidence === "low"
        ? tr(locale, "nlp.low_hint")
        : parsed.receipt || tr(locale, "nlp.low_hint")
      : "",
  );
  // D16: only calendars the account can write to (owner/writer). Default is
  // the primary calendar among them, matching pickDefaultCalendarId.
  const writableCalendars = $derived(quickAddCalendars(calendars, null));
  const effectiveCalendarId = $derived(
    writableCalendars.some((c) => c.id === calendarId)
      ? calendarId
      : pickDefaultCalendarId(writableCalendars, null),
  );
  const effectiveTaskListId = $derived(
    taskLists.some((t) => t.id === taskListId)
      ? taskListId
      : (taskLists[0]?.id ?? ""),
  );

  function closeCard(): void {
    onDone();
  }

  async function loadLists(): Promise<void> {
    const primaryAccount = accounts.find((a) => a.is_primary)?.id ?? accounts[0]?.id ?? null;
    try {
      const rows = await invoke<CalendarRow[]>("calendars_list", {
        accountIds: primaryAccount ? [primaryAccount] : null,
      });
      calendars = rows ?? [];
      calendarId = pickDefaultCalendarId(quickAddCalendars(calendars, null), null);
    } catch {
      calendars = [];
      calendarId = "";
    }
    try {
      const rows = (await invoke<TaskList[]>("task_lists_list")) ?? [];
      taskLists = primaryAccount
        ? rows.filter((t) => !t.account || t.account === primaryAccount)
        : rows;
    } catch {
      taskLists = [];
    }
    taskListId = taskLists[0]?.id ?? "";
  }

  async function parseInput(): Promise<void> {
    const text = title.trim();
    if (!text) {
      parseSeq++;
      parsed = null;
      return;
    }
    const seq = ++parseSeq;
    try {
      const result = await invoke<Parsed | null>("quick_add_parse", { text, mode: null });
      if (seq === parseSeq) parsed = result;
    } catch {
      if (seq === parseSeq) parsed = null;
    }
  }

  function enterStep2(): void {
    const raw = title.trim();
    if (!raw) return;
    // Preserve eframe NL behaviour: Low-confidence parses are ignored on
    // submit (receipt already shows the low hint); High/Medium parsed title
    // drives the summary, falling back to raw text when stripped empty.
    const effective = parsed && parsed.confidence !== "low" ? parsed : null;
    title = effective && effective.title.trim() ? effective.title.trim() : raw;

    const defaults = defaultQuickAddRange(new Date());
    startDate = defaults.startDate;
    endDate = defaults.endDate;
    startTime = defaults.startTime;
    endTime = defaults.endTime;
    allDay = false;
    mode = "event";

    const parsedStart = effective?.start ? new Date(effective.start) : null;
    const parsedEnd = effective?.end ? new Date(effective.end) : null;
    if (parsedStart && !Number.isNaN(parsedStart.getTime())) {
      startDate = toLocalYmd(parsedStart);
      startTime = `${pad2(parsedStart.getHours())}:${pad2(parsedStart.getMinutes())}`;
      allDay = Boolean(effective?.allDay);
      if (allDay) {
        endDate = startDate;
        endTime = startTime;
      } else if (parsedEnd && !Number.isNaN(parsedEnd.getTime())) {
        endDate = toLocalYmd(parsedEnd);
        endTime = `${pad2(parsedEnd.getHours())}:${pad2(parsedEnd.getMinutes())}`;
      } else {
        endDate = startDate;
        const nextHour = new Date(parsedStart.getTime() + 60 * 60_000);
        startTime = `${pad2(parsedStart.getHours())}:${pad2(parsedStart.getMinutes())}`;
        endTime = `${pad2(nextHour.getHours())}:${pad2(nextHour.getMinutes())}`;
      }
    }

    let nextCalendar = pickDefaultCalendarId(writableCalendars, null);
    if (effective?.calendarHint) {
      const hint = effective.calendarHint.trim().toLowerCase();
      const match = writableCalendars.find((c) => c.summary.toLowerCase() === hint);
      if (match) nextCalendar = match.id;
    }
    calendarId = nextCalendar;
    location = effective?.location ?? "";
    // Tempora/eframe defaults the optional task due date to today; a parsed
    // start date overrides it when present, and Clear Date removes it.
    taskDue =
      parsedStart && !Number.isNaN(parsedStart.getTime())
        ? toLocalYmd(parsedStart)
        : toLocalYmd(new Date());
    taskListId = taskLists[0]?.id ?? "";
    taskNotes = "";
    error = null;
    step = 2;
    void tick().then(() => titleEl?.focus({ preventScroll: true }));
  }

  function backToStep1(): void {
    step = 1;
    error = null;
    void tick().then(() => inputEl?.focus({ preventScroll: true }));
  }

  function selectMode(next: "event" | "task"): void {
    mode = next;
    error = null;
  }

  function handleSegKeyDown(e: KeyboardEvent): void {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") {
      return;
    }
    e.preventDefault();
    let idx = mode === "event" ? 0 : 1;
    if (e.key === "ArrowRight") idx = (idx + 1) % 2;
    else if (e.key === "ArrowLeft") idx = (idx - 1 + 2) % 2;
    else if (e.key === "Home") idx = 0;
    else idx = 1;
    selectMode(idx === 0 ? "event" : "task");
    const tablist = (e.currentTarget as HTMLElement | null)?.closest('[role="tablist"]');
    const targetTab = tablist?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[idx];
    targetTab?.focus();
  }

  function onStartDateInput(): void {
    if (mode === "event" && !allDay) endDate = startDate;
  }

  async function submit(): Promise<void> {
    if (busy) return;
    const text = title.trim();
    if (!text) {
      error = tr(locale, "validation.summary");
      titleEl?.focus({ preventScroll: true });
      return;
    }
    error = null;
    if (mode === "task" && !effectiveTaskListId) {
      error = tr(locale, "popover.save_failed");
      return;
    }

    const modeKey: QuickAddMode = mode === "task" ? "task" : allDay ? "all_day" : "time";
    let startAt: string | null = null;
    let endAt: string | null = null;
    if (mode !== "task") {
      const range = buildQuickAddRange({
        mode: modeKey,
        startDate,
        endDate,
        startTime,
        endTime,
      });
      if (!range) {
        error = tr(locale, "validation.end_before_start");
        return;
      }
      startAt = range.startAt;
      endAt = range.endAt;
    } else if (taskDue) {
      startAt = `${taskDue}T00:00:00.000Z`;
    }

    const cal = writableCalendars.find((c) => c.id === effectiveCalendarId) ?? null;
    const calendarIdValue = effectiveCalendarId || "primary";
    const accountId =
      cal?.account ??
      accounts.find((a) => a.is_primary)?.id ??
      accounts[0]?.id ??
      "";
    const dueIso = mode === "task" && taskDue ? `${taskDue}T00:00:00.000Z` : null;

    busy = true;
    try {
      await invoke("quick_add", {
        mode: modeKey,
        accountId,
        calendarId: calendarIdValue,
        text,
        start: startAt,
        end: endAt,
        ...(mode === "event"
          ? { location: location.trim() || null }
          : { taskListId: effectiveTaskListId || null, notes: taskNotes.trim() || null, due: dueIso }),
      });
      busy = false;
      onDone();
    } catch (err) {
      busy = false;
      error =
        typeof err === "string" && err.trim().length > 0
          ? err
          : tr(locale, "popover.save_failed");
    }
  }

  function onFormSubmit(e: SubmitEvent): void {
    e.preventDefault();
    void submit();
  }

  function onKeyDown(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      if (e.defaultPrevented) return;
      e.preventDefault();
      if (step === 2) {
        backToStep1();
        return;
      }
      closeCard();
      return;
    }
    if (
      step === 2 &&
      e.key === "Enter" &&
      !e.shiftKey &&
      !e.ctrlKey &&
      !e.metaKey &&
      !e.altKey
    ) {
      const active = document.activeElement as HTMLElement | null;
      if (active?.tagName === "BUTTON") return;
      e.preventDefault();
      void submit();
    }
  }

  onMount(() => {
    void loadLists();
    window.addEventListener("keydown", onKeyDown);
    const onScrollOrResize = () => {
      closeCard();
    };
    window.addEventListener("scroll", onScrollOrResize, true);
    window.addEventListener("resize", onScrollOrResize);
    requestAnimationFrame(() => inputEl?.focus({ preventScroll: true }));
    return () => {
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("scroll", onScrollOrResize, true);
      window.removeEventListener("resize", onScrollOrResize);
    };
  });
</script>

<div class="qa-card rounded-2xl bg-elevated shadow-lg" role="dialog" aria-label={tr(locale, "quickadd.title")}>
  <header class="qa-header">
    <div class="qa-hdr-left">
      <!-- Sparkles accent icon -->
      <svg class="ico accent sparkles" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M9.937 15.5A2 2 0 0 0 8.5 14.063l-6.135-1.582a.5.5 0 0 1 0-.962L8.5 9.936A2 2 0 0 0 9.937 8.5l1.582-6.135a.5.5 0 0 1 .963 0L14.063 8.5A2 2 0 0 0 15.5 9.937l6.135 1.581a.5.5 0 0 1 0 .964L15.5 14.063a2 2 0 0 0-1.437 1.437l-1.582 6.135a.5.5 0 0 1-.963 0z" />
        <path d="M20 3v4M22 5h-4M4 17v2M5 18H3" />
      </svg>
      <span class="qa-header-title">{tr(locale, "quickadd.title")}</span>
    </div>
    <button
      type="button"
      class="icon-btn qa-close-btn"
      aria-label={tr(locale, "popover.close")}
      title={tr(locale, "popover.close")}
      onclick={closeCard}
    >
      <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <path d="M18 6 6 18M6 6l12 12" />
      </svg>
    </button>
  </header>

  {#if step === 1}
    <div class="qa-step1">
      <div class="qa-step1-body">
        <input
          bind:this={inputEl}
          type="text"
          class="qa-input border-b-2"
          bind:value={title}
          placeholder={tr(locale, "quickadd.placeholder")}
          aria-label={tr(locale, "quickadd.placeholder")}
          oninput={() => void parseInput()}
          onkeydown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              enterStep2();
            }
          }}
        />
        {#if receipt}
          <p class="qa-receipt" aria-live="polite">{receipt}</p>
        {/if}
      </div>
      <footer class="qa-footer qa-footer-row">
        <span class="qa-footer-hint">{tr(locale, "quickadd.hint_esc")}</span>
        <button
          type="button"
          class="next-btn accent pill rounded-full"
          disabled={!title.trim() || busy}
          aria-label={tr(locale, "quickadd.step_next")}
          title={tr(locale, "quickadd.step_next")}
          onclick={enterStep2}
        >
          <span>{tr(locale, "quickadd.step_next")}</span>
          <span aria-hidden="true">→</span>
        </button>
      </footer>
    </div>
  {:else}
    <form class="qa-step2" onsubmit={onFormSubmit}>
      <div class="qa-step2-head">
        <button
          type="button"
          class="icon-btn back-btn small"
          aria-label={tr(locale, "popover.back")}
          title={tr(locale, "quickadd.hint_back")}
          onclick={backToStep1}
        >
          <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M19 12H5M11 6l-6 6 6 6" />
          </svg>
        </button>
        <input
          bind:this={titleEl}
          type="text"
          class="qa-title-input text-base"
          bind:value={title}
          placeholder={tr(locale, "quickadd.placeholder")}
          aria-label={tr(locale, "quickadd.placeholder")}
        />
      </div>

      <div class="qa-seg">
        <div class="seg-grid" role="tablist" aria-label={tr(locale, "quickadd.title")}>
          <button
            type="button"
            role="tab"
            class="seg-tab"
            class:active={mode === "event"}
            aria-selected={mode === "event"}
            tabindex={mode === "event" ? 0 : -1}
            onclick={() => selectMode("event")}
            onkeydown={handleSegKeyDown}
          >
            {tr(locale, "quickadd.time")}
          </button>
          <button
            type="button"
            role="tab"
            class="seg-tab"
            class:active={mode === "task"}
            aria-selected={mode === "task"}
            tabindex={mode === "task" ? 0 : -1}
            onclick={() => selectMode("task")}
            onkeydown={handleSegKeyDown}
          >
            {tr(locale, "quickadd.task")}
          </button>
        </div>
      </div>

      {#if mode === "event"}
        <div class="qa-grid">
          <div class="qa-grid-row">
            <label class="qa-all-day">
              <input type="checkbox" bind:checked={allDay} aria-label={tr(locale, "quickadd.all_day")} />
              <span>{tr(locale, "quickadd.all_day")}</span>
            </label>
          </div>

          <div class="qa-grid-row field-row">
            {#if allDay}
              <input type="date" class="inp date" bind:value={startDate} aria-label={tr(locale, "quickadd.time")} />
              <span class="dash">–</span>
              <input type="date" class="inp date" bind:value={endDate} aria-label={tr(locale, "quickadd.all_day")} />
            {:else}
              <input
                type="date"
                class="inp date"
                bind:value={startDate}
                oninput={onStartDateInput}
                aria-label={tr(locale, "quickadd.time")}
              />
              <input type="time" class="inp time" bind:value={startTime} aria-label={tr(locale, "quickadd.time")} />
              <span class="dash">–</span>
              <input type="time" class="inp time" bind:value={endTime} aria-label={tr(locale, "quickadd.time")} />
            {/if}
          </div>

          <div class="qa-grid-row qa-cal-location-grid">
            <div class="qa-cal-cell">
              <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <rect x="3" y="4" width="18" height="18" rx="2" />
                <path d="M16 2v4M8 2v4M3 10h18" />
              </svg>
              <select
                class="qa-select"
                bind:value={calendarId}
                aria-label={tr(locale, "quickadd.target_calendar")}
              >
                {#each writableCalendars as c (c.id)}
                  <option value={c.id}>{c.summary}</option>
                {:else}
                  <option value="primary">{tr(locale, "quickadd.target_calendar")}</option>
                {/each}
              </select>
            </div>
            <div class="inp-wrap">
              <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0Z" />
                <circle cx="12" cy="10" r="3" />
              </svg>
              <input
                type="text"
                class="inp bare"
                bind:value={location}
                placeholder={tr(locale, "quickadd.location_placeholder")}
                aria-label={tr(locale, "quickadd.location_placeholder")}
              />
            </div>
          </div>
        </div>
      {:else}
        <div class="qa-grid qa-task-grid">
          <div class="qa-grid-row">
            <div class="inp-wrap">
              <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <rect x="3" y="4" width="18" height="18" rx="2" />
                <path d="M16 2v4M8 2v4M3 10h18" />
              </svg>
              <input
                type="date"
                class="inp bare"
                bind:value={taskDue}
                aria-label={tr(locale, "quickadd.task_due_optional")}
                title={tr(locale, "quickadd.task_due_optional")}
              />
              {#if taskDue}
                <button
                  type="button"
                  class="clear-btn"
                  aria-label={tr(locale, "quickadd.clear_date")}
                  title={tr(locale, "quickadd.clear_date")}
                  onclick={() => (taskDue = "")}
                >
                  <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M18 6 6 18M6 6l12 12" />
                  </svg>
                </button>
              {/if}
            </div>
          </div>

          <div class="qa-grid-row">
            <div class="qa-list-cell">
              <svg class="ico xs accent" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M20 6 9 17l-5-5" />
              </svg>
              <select
                class="qa-select"
                bind:value={taskListId}
                aria-label={tr(locale, "quickadd.target_task_list")}
                disabled={taskLists.length === 0}
              >
                {#each taskLists as list (list.id)}
                  <option value={list.id}>{list.title}</option>
                {:else}
                  <option value="">{tr(locale, "quickadd.target_task_list")}</option>
                {/each}
              </select>
            </div>
          </div>

          <div class="qa-grid-row">
            <div class="inp-wrap">
              <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M21 6H3M15 12H3M17 18H3" />
              </svg>
              <input
                type="text"
                class="inp bare"
                bind:value={taskNotes}
                placeholder={tr(locale, "quickadd.task_notes")}
                aria-label={tr(locale, "quickadd.task_notes")}
              />
            </div>
          </div>
        </div>
      {/if}

      {#if error}
        <p class="qa-error" role="alert">{error}</p>
      {/if}

      <footer class="qa-footer qa-footer-row">
        <span class="qa-footer-hint">
          {tr(locale, "quickadd.hint_back")} · {tr(locale, "quickadd.hint_enter")}
        </span>
        <button type="submit" class="save-btn accent pill" disabled={busy || !title.trim()}>
          {#if busy}
            <svg class="gm3-spin" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
              <circle cx="6" cy="6" r="4" stroke-dasharray="16 9" />
            </svg>
          {/if}
          {mode === "task" ? tr(locale, "quickadd.submit_task") : tr(locale, "quickadd.submit")}
        </button>
      </footer>
    </form>
  {/if}
</div>

<style>
  :global(body) { margin: 0; padding: 0; }

  /* D16 frameless rounded-2xl 540×360 card */
  .qa-card {
    width: 540px;
    height: 360px;
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    padding: 10px 14px;
    background: var(--bg-elevated);
    border: 0;
    border-radius: 16px;
    box-shadow: var(--shadow-lg);
    overflow: hidden;
    color: var(--text-primary);
    font-family: var(--font-sans);
  }
  .rounded-2xl { border-radius: 16px; }
  .bg-elevated { background: var(--bg-elevated); }
  .shadow-lg { box-shadow: var(--shadow-lg); }

  .qa-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    height: 36px;
    flex-shrink: 0;
  }
  .qa-hdr-left {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .ico { width: 18px; height: 18px; }
  .ico.sm { width: 14px; height: 14px; }
  .ico.xs { width: 12px; height: 12px; }
  .accent { color: var(--accent); }
  .qa-header-title {
    font-size: 14px;
    font-weight: 600;
    color: var(--text-primary);
  }
  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border: 0;
    border-radius: 9999px;
    padding: 4px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }
  .icon-btn:hover { background: var(--bg-surface-hover); }
  .back-btn { color: var(--text-secondary); }

  .qa-step1 {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .qa-step1-body {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }
  .qa-input {
    width: 100%;
    min-width: 0;
    height: 36px;
    padding: 0 4px;
    border: 0;
    border-radius: 0;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: 18px;
    outline: none;
    text-align: center;
  }
  .border-b-2 { border-bottom: 2px solid var(--accent); }
  .qa-input::placeholder,
  .qa-title-input::placeholder,
  .inp::placeholder {
    color: var(--text-muted);
    opacity: 1;
  }
  .qa-receipt {
    margin: 0;
    color: var(--text-muted);
    font-size: 11px;
    text-align: center;
  }
  .pill { border-radius: 9999px; }
  .rounded-full { border-radius: 9999px; }
  .next-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    flex-shrink: 0;
    padding: 6px 14px;
    border: 0;
    border-radius: 9999px;
    background: var(--accent);
    color: var(--on-accent);
    font: inherit;
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
    transition:
      background var(--dur-popover) var(--ease-out),
      transform var(--dur-press) var(--ease-out);
  }
  .next-btn:hover:not(:disabled) { background: var(--accent-hover); }
  .next-btn:disabled,
  .save-btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .qa-footer {
    padding-top: 6px;
    border-top: 1px solid var(--border-grid);
    color: var(--text-muted);
    font-size: 11px;
    font-weight: 500;
    flex-shrink: 0;
  }
  .qa-footer-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }
  .qa-footer-hint {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
  }

  .qa-step2 {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .qa-step2-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .qa-title-input {
    flex: 1;
    min-width: 0;
    height: 30px;
    padding: 0 4px;
    border: 0;
    border-bottom: 1px solid var(--accent);
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: 16px;
    font-weight: 500;
    outline: none;
  }
  .text-base { font-size: 16px; }

  .qa-seg {
    padding: 2px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-elevated);
    font-size: 11px;
    font-weight: 500;
    flex-shrink: 0;
  }
  .seg-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .seg-tab {
    padding: 4px;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-weight: 500;
    text-align: center;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
  }
  .seg-tab.active {
    background: var(--accent-container);
    color: var(--on-accent-container);
    font-weight: 600;
  }

  .qa-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 6px;
    flex: 1;
    min-height: 0;
  }
  .qa-grid-row {
    display: flex;
    align-items: center;
    gap: 6px;
    grid-column: 1 / -1;
    flex-shrink: 0;
  }
  .qa-cal-location-grid {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
    gap: 6px;
  }
  .qa-cal-cell,
  .qa-list-cell {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .qa-task-grid { flex-shrink: 1; }
  .field-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .qa-all-day {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    color: var(--text-secondary);
  }
  .qa-all-day input { accent-color: var(--accent); }

  .inp {
    height: 32px;
    min-width: 0;
    padding: 0 6px;
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    outline: none;
  }
  .inp:focus { border-color: var(--accent); }
  .inp.date { flex: 1; padding: 0 6px; }
  .inp.time { width: 78px; flex-shrink: 0; padding: 0 4px; }
  .dash { flex-shrink: 0; font-size: 11px; color: var(--text-muted); }

  .inp-wrap {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    gap: 6px;
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
    background: var(--bg-elevated);
  }
  .inp-wrap:focus-within { border-color: var(--accent); }
  .inp-ico { color: var(--text-muted); }
  .inp.bare {
    flex: 1;
    width: 100%;
    height: 30px;
    padding: 0;
    border: 0;
    border-radius: 0;
    background: transparent;
    font-size: 12px;
  }
  .inp.bare:focus { border-color: transparent; }

  .qa-select {
    flex: 1;
    min-width: 0;
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    outline: none;
  }
  .qa-select:focus { border-color: var(--accent); }
  .qa-select:disabled { opacity: 0.6; cursor: default; }

  .clear-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 16px;
    flex-shrink: 0;
    padding: 0;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--text-muted);
    cursor: pointer;
  }
  .clear-btn:hover { background: var(--bg-surface-hover); }

  .save-btn {
    flex-shrink: 0;
    padding: 6px 14px;
    border: 0;
    border-radius: 9999px;
    background: var(--accent);
    color: var(--on-accent);
    font: inherit;
    font-size: 12px;
    font-weight: 600;
    cursor: pointer;
    transition:
      background var(--dur-popover) var(--ease-out),
      transform var(--dur-press) var(--ease-out);
  }
  .save-btn:hover:not(:disabled) { background: var(--accent-hover); }

  .qa-error {
    margin: 0;
    color: var(--danger);
    font-size: 11px;
    font-weight: 500;
  }
</style>
