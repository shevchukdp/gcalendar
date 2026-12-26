<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { invoke } from "./lib/ipc";
  import { fmtTime, resolveLocale, tr, type Locale } from "./lib/i18n";
  import {
    buildQuickAddRange,
    calendarsForAccount,
    computeSpotlightEvents,
    dayHeaderKind,
    defaultQuickAddRange,
    filterUpcomingPopoverEvents,
    findTodayOrUpcomingGroupYmd,
    formatCountdown,
    groupAgendaByLocalDay,
    isEventDeclined,
    isEventRunning,
    isSameLocalDay,
    isSpotlightActive,
    pickDefaultCalendarId,
    resolvePopoverPrimaryAction,
    toLocalYmd,
    type PopoverCalendar,
    type PopoverEvent,
    type QuickAddMode,
  } from "./lib/popover";

  interface Account {
    id: string;
    account_email: string;
    is_primary: boolean;
    provider?: string;
    status?: string;
  }

  interface TaskList {
    id: string;
    account?: string;
    title: string;
  }

  interface TauriWindowHandle {
    label: string;
    show(): Promise<void>;
    setFocus(): Promise<void>;
    hide(): Promise<void>;
  }

  interface TauriGlobal {
    webviewWindow?: {
      getCurrentWebviewWindow?: () => TauriWindowHandle;
      getAllWebviewWindows?: () => Promise<TauriWindowHandle[]>;
    };
    event?: {
      listen?: <T = unknown>(
        event: string,
        handler: (event: { payload: T }) => void,
      ) => Promise<() => void>;
    };
  }

  let {
    focusedEventId = null,
    focusedInstanceStart = null,
    snoozeMinutes = 5,
    onSnooze,
  }: {
    /** Notification-focus hook: highlights this event in the hero spotlight. */
    focusedEventId?: string | null;
    /** Occurrence start of the focused event (D15 notification focus). */
    focusedInstanceStart?: string | null;
    /** Snooze duration in minutes used by the Snooze button. */
    snoozeMinutes?: number;
    /** Optional override for Snooze (defaults to persisting `snooze:<id>`). */
    onSnooze?: (ev: PopoverEvent, minutes: number) => void;
  } = $props();

  type Scope = "upcoming" | "all";
  type Step2Mode = "timed" | "allday" | "task";
  type OpenMenu = "calendar" | "tasklist" | null;

  const MODE_ORDER: Step2Mode[] = ["timed", "allday", "task"];
  const PALETTE = [
    "#1a73e8",
    "#0b8043",
    "#d93025",
    "#f9ab00",
    "#9334e6",
    "#00897b",
    "#e8710a",
    "#5f6368",
  ];
  const PAST_DAYS = 7;
  const FUTURE_DAYS = 30;

  const locale: Locale = resolveLocale(document.documentElement.lang);
  const L = (key: string) => tr(locale, key);

  let nowMs = $state(Date.now());
  let accounts = $state<Account[]>([]);
  let calendars = $state<PopoverCalendar[]>([]);
  let events = $state<PopoverEvent[]>([]);
  let taskLists = $state<TaskList[]>([]);
  let selectedAccount = $state<string | null>(null);
  let scope = $state<Scope>("upcoming");
  let dismissedFocusId = $state<string | null>(null);
  // D15 notification focus: the prop seeds the first paint; `popover-focus`
  // events from `open_window` replace it, and `popover-shown` / window blur
  // clear it so a "From Notification" hero never sticks across opens.
  let focusId = $state<string | null>(untrack(() => focusedEventId ?? null));
  let focusStart = $state<string | null>(untrack(() => focusedInstanceStart ?? null));
  let focusFetchKey: string | null = null;

  let listEl = $state<HTMLDivElement | undefined>(undefined);
  let dropdownRoot = $state<HTMLDivElement | undefined>(undefined);

  let quickStep = $state<1 | 2>(1);
  let quickTitle = $state("");
  let step2Mode = $state<Step2Mode>("timed");
  let step2StartDate = $state("");
  let step2EndDate = $state("");
  let step2StartTime = $state("09:00");
  let step2EndTime = $state("10:00");
  let step2CalendarId = $state("");
  let step2Location = $state("");
  let step2TaskDueDate = $state("");
  let step2TaskListId = $state("");
  let step2TaskNotes = $state("");
  let quickError = $state<string | null>(null);
  let creating = $state(false);
  let openMenu = $state<OpenMenu>(null);
  let quickInputEl = $state<HTMLInputElement | undefined>(undefined);
  let step2TitleEl = $state<HTMLInputElement | undefined>(undefined);

  let loadSeq = 0;

  const todayYmd = $derived(toLocalYmd(new Date(nowMs)));
  const activeFocusId = $derived(
    focusId && focusId !== dismissedFocusId ? focusId : null,
  );
  const focusedEvent = $derived(
    activeFocusId ? (events.find((e) => e.id === activeFocusId) ?? null) : null,
  );
  const spotlightEvents = $derived(computeSpotlightEvents(events, nowMs, focusedEvent));
  const spotlightKeys = $derived(new Set(spotlightEvents.map((e) => e.id)));
  const upcomingDays = $derived(
    groupAgendaByLocalDay(filterUpcomingPopoverEvents(events, nowMs), spotlightKeys),
  );
  const allDays = $derived(groupAgendaByLocalDay(events, spotlightKeys));
  const displayedDays = $derived(scope === "all" ? allDays : upcomingDays);

  const calendarOptions = $derived(calendarsForAccount(calendars, selectedAccount));
  const effectiveCalendarId = $derived(
    calendarOptions.some((c) => c.id === step2CalendarId)
      ? step2CalendarId
      : pickDefaultCalendarId(calendars, selectedAccount),
  );
  const selectedCalendar = $derived(
    calendars.find((c) => c.id === effectiveCalendarId) ?? null,
  );
  const calendarColors = $derived.by(() => {
    const map = new Map<string, string>();
    calendars.forEach((c, i) => map.set(c.id, PALETTE[i % PALETTE.length]));
    return map;
  });
  const segIndex = $derived<0 | 1 | 2>(
    step2Mode === "timed" ? 0 : step2Mode === "allday" ? 1 : 2,
  );
  const effectiveTaskListId = $derived(
    taskLists.some((t) => t.id === step2TaskListId)
      ? step2TaskListId
      : (taskLists[0]?.id ?? ""),
  );
  const selectedTaskList = $derived(
    taskLists.find((t) => t.id === effectiveTaskListId) ?? null,
  );

  function fmt(template: string, value: string | number): string {
    return template.split("{}").join(String(value));
  }

  function fmtShortDate(d: Date): string {
    return d.toLocaleDateString(locale === "en" ? "en-GB" : locale, {
      weekday: "short",
      day: "numeric",
      month: "short",
    });
  }

  function colorFor(calendarId: string): string {
    return calendarColors.get(calendarId) ?? PALETTE[0];
  }

  function tauriGlobal(): TauriGlobal | undefined {
    return (globalThis as unknown as { __TAURI__?: TauriGlobal }).__TAURI__;
  }

  async function hidePopover(): Promise<void> {
    try {
      await invoke("popover_hide");
      return;
    } catch {
      // fall through to the direct window handle when the command is absent
    }
    try {
      await tauriGlobal()?.webviewWindow?.getCurrentWebviewWindow?.().hide();
    } catch {
      // demo mode / no window: nothing to hide
    }
  }

  async function openInMain(): Promise<void> {
    try {
      const wins = await tauriGlobal()?.webviewWindow?.getAllWebviewWindows?.();
      const main = wins?.find((w) => w.label === "main");
      if (main) {
        await main.show();
        await main.setFocus();
      }
    } catch {
      // demo mode: nothing to focus
    }
    await hidePopover();
  }

  function closePopover(): void {
    resetQuickAdd();
    void hidePopover();
  }

  async function loadData(): Promise<void> {
    const seq = ++loadSeq;
    const now = new Date();
    const from = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() - PAST_DAYS,
    ).toISOString();
    const to = new Date(
      now.getFullYear(),
      now.getMonth(),
      now.getDate() + FUTURE_DAYS,
      23,
      59,
      59,
      999,
    ).toISOString();
    const accountIds = selectedAccount ? [selectedAccount] : null;
    try {
      const [evRows, calRows] = await Promise.all([
        invoke<PopoverEvent[]>("events_list", { accountIds, from, to }),
        invoke<PopoverCalendar[]>("calendars_list", { accountIds }),
      ]);
      if (seq !== loadSeq) return;
      events = evRows ?? [];
      calendars = calRows ?? [];
    } catch {
      if (seq !== loadSeq) return;
      events = [];
      calendars = [];
    }
    void ensureFocusedEventLoaded();
  }

  /**
   * D15: when the notification-focused event falls outside the popover's
   * default window, fetch it with a ±1d query around its occurrence start
   * and merge the row into `events` (the hero spotlight then picks it up).
   */
  async function ensureFocusedEventLoaded(): Promise<void> {
    const id = focusId;
    if (!id || events.some((e) => e.id === id)) return;
    const start = focusStart;
    const anchorMs = start ? Date.parse(start) : Number.NaN;
    if (!Number.isFinite(anchorMs)) return;
    const key = `${id}|${start}`;
    if (focusFetchKey === key) return;
    focusFetchKey = key;
    try {
      const from = new Date(anchorMs - 86_400_000).toISOString();
      const to = new Date(anchorMs + 86_400_000).toISOString();
      const accountIds = selectedAccount ? [selectedAccount] : null;
      const rows = await invoke<PopoverEvent[]>("events_list", { accountIds, from, to });
      if (focusId !== id || focusStart !== start) return;
      const hit = (rows ?? []).find((e) => e.id === id);
      if (hit && !events.some((e) => e.id === hit.id)) {
        events = [...events, hit];
      }
    } catch {
      // best-effort: the hero falls back to whatever the default window loaded
    } finally {
      if (focusFetchKey === key) focusFetchKey = null;
    }
  }

  function applyFocus(id: string, start: string | null): void {
    focusId = id;
    focusStart = start;
    dismissedFocusId = null;
    void ensureFocusedEventLoaded();
  }

  function clearFocus(): void {
    focusId = null;
    focusStart = null;
    dismissedFocusId = null;
    focusFetchKey = null;
  }

  function selectAccount(id: string | null): void {
    if (selectedAccount === id) return;
    selectedAccount = id;
    openMenu = null;
    void loadData();
  }

  function primaryActionFor(ev: PopoverEvent) {
    return resolvePopoverPrimaryAction(ev, {
      goToEvent: L("popover.go_to_event"),
      joinTemplate: L("popover.join_platform"),
      goToTemplate: L("popover.go_to_place"),
    });
  }

  function triggerPrimaryAction(ev: PopoverEvent): void {
    const action = primaryActionFor(ev);
    if (action.url) {
      window.open(action.url, "_blank", "noopener");
      return;
    }
    void openInMain();
  }

  function isFocused(ev: PopoverEvent): boolean {
    return activeFocusId !== null && ev.id === activeFocusId;
  }

  function snoozeFocused(ev: PopoverEvent): void {
    if (onSnooze) {
      onSnooze(ev, snoozeMinutes);
    } else {
      // Same `snooze:<event_id>` settings row the `gcal://snooze` deep link
      // writes (deep_link::persist_snooze); the reminder scheduler consumes it.
      const until = new Date(Date.now() + snoozeMinutes * 60_000).toISOString();
      void invoke("settings_update", { key: `snooze:${ev.id}`, value: until }).catch(() => {});
    }
    dismissedFocusId = activeFocusId;
  }

  function countdownLabel(ev: PopoverEvent): string {
    const live = isEventRunning(ev, nowMs);
    const target = live ? Date.parse(ev.end) : Date.parse(ev.start);
    const value = formatCountdown(target, nowMs);
    return live ? fmt(L("popover.ends_in"), value) : fmt(L("popover.starts_in"), value);
  }

  function heroWhen(ev: PopoverEvent): string {
    const s = new Date(ev.start);
    const e = new Date(ev.end);
    const day = isSameLocalDay(s, new Date(nowMs)) ? L("today") : fmtShortDate(s);
    if (ev.allDay) return `${day} · ${L("quickadd.all_day")}`;
    return `${day} · ${fmtTime(s, locale)} – ${fmtTime(e, locale)}`;
  }

  function eventTimeLabel(ev: PopoverEvent): string {
    if (ev.allDay) return L("quickadd.all_day");
    return `${fmtTime(new Date(ev.start), locale)} – ${fmtTime(new Date(ev.end), locale)}`;
  }

  function headerLabel(grp: { ymd: string; date: Date }): string {
    const kind = dayHeaderKind(grp.ymd, todayYmd);
    const date = fmtShortDate(grp.date);
    if (kind === "today") return `${L("today")} · ${date}`;
    if (kind === "tomorrow") return `${L("popover.tomorrow")} · ${date}`;
    if (kind === "yesterday") return `${L("popover.yesterday")} · ${date}`;
    return date;
  }

  function isPastItem(ev: PopoverEvent, ymd: string): boolean {
    if (ev.allDay) return ymd < todayYmd;
    return Date.parse(ev.end) <= nowMs;
  }

  async function scrollToTodayOrUpcoming(instant = false): Promise<void> {
    await tick();
    if (!listEl) return;
    const targetYmd = findTodayOrUpcomingGroupYmd(allDays, nowMs);
    if (!targetYmd) return;
    const row = listEl.querySelector<HTMLElement>(
      `[data-popover-ymd="${CSS.escape(targetYmd)}"]`,
    );
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const behavior: ScrollBehavior =
      instant || reduced || document.documentElement.dataset.motion !== "full"
        ? "auto"
        : "smooth";
    row?.scrollIntoView({ behavior, block: "start" });
  }

  async function setScope(next: Scope): Promise<void> {
    if (scope === next) return;
    scope = next;
    openMenu = null;
    if (next === "all") {
      await scrollToTodayOrUpcoming(true);
    }
  }

  function resetQuickAdd(): void {
    quickStep = 1;
    quickTitle = "";
    step2Mode = "timed";
    step2CalendarId = "";
    step2Location = "";
    step2TaskDueDate = "";
    step2TaskListId = "";
    step2TaskNotes = "";
    quickError = null;
    openMenu = null;
  }

  function backToStep1(): void {
    quickStep = 1;
    quickError = null;
    openMenu = null;
    void tick().then(() => quickInputEl?.focus({ preventScroll: true }));
  }

  function enterStep2(): void {
    if (!quickTitle.trim()) return;
    const now = new Date();
    const defaults = defaultQuickAddRange(now);
    step2Mode = "timed";
    step2StartDate = defaults.startDate;
    step2EndDate = defaults.endDate;
    step2StartTime = defaults.startTime;
    step2EndTime = defaults.endTime;
    step2CalendarId = pickDefaultCalendarId(calendars, selectedAccount);
    step2Location = "";
    step2TaskDueDate = toLocalYmd(now);
    step2TaskListId = taskLists[0]?.id ?? "";
    step2TaskNotes = "";
    quickError = null;
    openMenu = null;
    quickStep = 2;
    void tick().then(() => step2TitleEl?.focus({ preventScroll: true }));
  }

  function selectStep2Mode(next: Step2Mode): void {
    step2Mode = next;
    quickError = null;
    openMenu = null;
    if (next === "timed") {
      step2EndDate = step2StartDate;
    } else if (next === "allday" && (!step2EndDate || step2EndDate < step2StartDate)) {
      step2EndDate = step2StartDate;
    }
  }

  function onStartDateInput(): void {
    if (step2Mode === "timed") {
      step2EndDate = step2StartDate;
    } else if (!step2EndDate || step2EndDate < step2StartDate) {
      step2EndDate = step2StartDate;
    }
  }

  function handleSegKeyDown(e: KeyboardEvent): void {
    if (e.key !== "ArrowLeft" && e.key !== "ArrowRight" && e.key !== "Home" && e.key !== "End") {
      return;
    }
    e.preventDefault();
    let idx = MODE_ORDER.indexOf(step2Mode);
    if (e.key === "ArrowRight") idx = (idx + 1) % MODE_ORDER.length;
    else if (e.key === "ArrowLeft") idx = (idx - 1 + MODE_ORDER.length) % MODE_ORDER.length;
    else if (e.key === "Home") idx = 0;
    else idx = MODE_ORDER.length - 1;
    selectStep2Mode(MODE_ORDER[idx]);
    const tablist = (e.currentTarget as HTMLElement | null)?.closest('[role="tablist"]');
    const targetTab = tablist?.querySelectorAll<HTMLButtonElement>('[role="tab"]')[idx];
    targetTab?.focus();
  }

  function selectCalendar(id: string): void {
    step2CalendarId = id;
    openMenu = null;
  }

  function selectTaskList(id: string): void {
    step2TaskListId = id;
    openMenu = null;
  }

  async function handleSubmit(e: SubmitEvent): Promise<void> {
    e.preventDefault();
    if (creating) return;
    if (quickStep === 1) {
      enterStep2();
      return;
    }

    quickError = null;
    openMenu = null;
    const title = quickTitle.trim();
    if (!title) {
      quickError = L("validation.summary");
      step2TitleEl?.focus({ preventScroll: true });
      return;
    }

    const mode: QuickAddMode =
      step2Mode === "timed" ? "time" : step2Mode === "allday" ? "all_day" : "task";

    let start: string | null = null;
    let end: string | null = null;
    if (mode !== "task") {
      const range = buildQuickAddRange({
        mode,
        startDate: step2StartDate,
        endDate: step2EndDate,
        startTime: step2StartTime,
        endTime: step2EndTime,
      });
      if (!range) {
        quickError = L("validation.end_before_start");
        return;
      }
      start = range.startAt;
      end = range.endAt;
    }

    const cal =
      calendarOptions.find((c) => c.id === effectiveCalendarId) ??
      calendars.find((c) => c.id === effectiveCalendarId) ??
      null;
    const calendarId = effectiveCalendarId || "primary";
    const accountId =
      selectedAccount ??
      cal?.account ??
      accounts.find((a) => a.is_primary)?.id ??
      accounts[0]?.id ??
      "";

    creating = true;
    try {
      await invoke("quick_add", {
        mode,
        accountId,
        calendarId,
        text: title,
        start,
        end,
      });
      resetQuickAdd();
      await loadData();
      await tick();
      quickInputEl?.focus({ preventScroll: true });
    } catch (err) {
      quickError =
        typeof err === "string" && err.trim().length > 0 ? err : L("popover.save_failed");
    } finally {
      creating = false;
    }
  }

  function onPointerDown(e: PointerEvent): void {
    if (!openMenu) return;
    const target = e.target as Node | null;
    if (dropdownRoot && target && dropdownRoot.contains(target)) return;
    openMenu = null;
  }

  function onKeyDown(e: KeyboardEvent): void {
    if (e.key === "Escape") {
      if (e.defaultPrevented) return;
      e.preventDefault();
      if (openMenu) {
        openMenu = null;
        return;
      }
      if (quickStep === 2) {
        backToStep1();
        return;
      }
      resetQuickAdd();
      void hidePopover();
      return;
    }

    // Type-to-quick-add: in step 1, a printable key outside an editable field
    // starts the title and focuses the pill input.
    if (
      quickStep === 1 &&
      e.key.length === 1 &&
      !e.ctrlKey &&
      !e.metaKey &&
      !e.altKey
    ) {
      const active = document.activeElement as HTMLElement | null;
      const inEditable =
        active?.tagName === "INPUT" ||
        active?.tagName === "TEXTAREA" ||
        active?.tagName === "SELECT" ||
        active?.isContentEditable === true;
      const onInteractive =
        e.key === " " &&
        Boolean(
          active?.closest(
            "button, a, select, summary, [role='button'], [role='combobox'], [role='tab']",
          ),
        );
      if (!inEditable && !onInteractive) {
        e.preventDefault();
        quickTitle += e.key;
        quickInputEl?.focus({ preventScroll: true });
      }
    }
  }

  onMount(() => {
    void (async () => {
      try {
        accounts = (await invoke<Account[]>("accounts_list")) ?? [];
      } catch {
        accounts = [];
      }
      try {
        taskLists = (await invoke<TaskList[]>("task_lists_list")) ?? [];
      } catch {
        taskLists = [];
      }
      await loadData();
      requestAnimationFrame(() => quickInputEl?.focus({ preventScroll: true }));
    })();

    const timer = window.setInterval(() => {
      nowMs = Date.now();
    }, 1000);
    window.addEventListener("keydown", onKeyDown);
    window.addEventListener("pointerdown", onPointerDown);
    const onScrollOrResize = () => {
      openMenu = null;
    };
    window.addEventListener("scroll", onScrollOrResize, true);
    window.addEventListener("resize", onScrollOrResize);

    // D15 notification focus: `open_window` / the `gcal://event` deep link
    // emits `popover-shown` (clear stale focus) then `popover-focus` (apply
    // `{ focusEventId, focusInstanceStart }`). Blur also clears the focus.
    let disposed = false;
    const unlisten: Array<() => void> = [];
    const register = <T,>(name: string, handler: (event: { payload: T }) => void) => {
      const api = tauriGlobal()?.event;
      if (!api?.listen) return;
      void api
        .listen<T>(name, handler)
        .then((off) => {
          if (disposed) off?.();
          else if (typeof off === "function") unlisten.push(off);
        })
        .catch(() => {});
    };
    register("popover-shown", () => clearFocus());
    register<{ focusEventId?: string | null; focusInstanceStart?: string | null }>(
      "popover-focus",
      (event) => {
        const payload = event.payload ?? {};
        const id = typeof payload.focusEventId === "string" ? payload.focusEventId.trim() : "";
        if (!id) {
          clearFocus();
          return;
        }
        const start =
          typeof payload.focusInstanceStart === "string" && payload.focusInstanceStart.trim()
            ? payload.focusInstanceStart
            : null;
        applyFocus(id, start);
      },
    );
    const onBlur = () => clearFocus();
    window.addEventListener("blur", onBlur);

    return () => {
      disposed = true;
      for (const off of unlisten) off();
      window.removeEventListener("blur", onBlur);
      window.clearInterval(timer);
      window.removeEventListener("keydown", onKeyDown);
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("scroll", onScrollOrResize, true);
      window.removeEventListener("resize", onScrollOrResize);
    };
  });
</script>

<div class="popover">
  <header class="hdr">
    <div class="hdr-left">
      <svg class="ico accent" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
        <rect x="3" y="4" width="18" height="18" rx="2" />
        <path d="M16 2v4M8 2v4M3 10h18" />
      </svg>
      <span class="hdr-title">{L("popover.title")}</span>
    </div>
    <div class="hdr-right">
      <button
        type="button"
        class="open-app-btn"
        aria-label={L("popover.open_app")}
        title={L("popover.open_app")}
        onclick={() => void openInMain()}
      >
        <span>{L("popover.open_app")}</span>
        <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
        </svg>
      </button>
      <button
        type="button"
        class="icon-btn"
        aria-label={L("popover.close")}
        title={L("popover.close")}
        onclick={closePopover}
      >
        <svg class="ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
          <path d="M18 6 6 18M6 6l12 12" />
        </svg>
      </button>
    </div>
  </header>

  {#if accounts.length > 1}
    <div class="account-bar" role="group" aria-label={L("accounts")}>
      <button
        type="button"
        class={{ "acct-tab": true, active: selectedAccount === null }}
        aria-pressed={selectedAccount === null}
        aria-label={L("all_accounts")}
        title={L("all_accounts")}
        onclick={() => selectAccount(null)}
      >
        {L("all_accounts")}
      </button>
      {#each accounts as a (a.id)}
        <button
          type="button"
          class={{ "acct-tab": true, active: selectedAccount === a.id }}
          aria-pressed={selectedAccount === a.id}
          aria-label={a.account_email}
          title={a.account_email}
          onclick={() => selectAccount(a.id)}
        >
          {a.account_email}
        </button>
      {/each}
    </div>
  {/if}

  {#if spotlightEvents.length > 0}
    <div class="hero-wrap">
      {#if spotlightEvents.length === 1}
        {const ev = $derived(spotlightEvents[0])}
        {const live = $derived(isEventRunning(ev, nowMs))}
        {const focused = $derived(isFocused(ev))}
        {const action = $derived(primaryActionFor(ev))}
        <section class={{ "hero-card": true, "gm3-reveal-actions": true, focused }}>
          <div class="hero-top">
            <span class={{ "countdown": true, live }}>
              <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <circle cx="12" cy="12" r="10" />
                <path d="M12 6v6l4 2" />
              </svg>
              <span class="nums">{countdownLabel(ev)}</span>
            </span>
            {#if focused}
              <span class="focused-badge">{L("popover.focused_badge")}</span>
            {/if}
          </div>

          <button type="button" class="hero-main" onclick={() => void openInMain()}>
            <span class="hero-title">{ev.summary || L("popover.untitled")}</span>
            <span class="hero-when nums">{heroWhen(ev)}</span>
          </button>

          <div class="hero-actions">
            <button
              type="button"
              class="primary-action"
              aria-label={action.label}
              title={action.label}
              onclick={() => triggerPrimaryAction(ev)}
            >
              {#if action.kind === "meeting"}
                <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="m22 8-6 4 6 4V8Z" />
                  <rect x="2" y="6" width="14" height="12" rx="2" />
                </svg>
              {:else if action.kind === "location_url" || action.kind === "location_open"}
                <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0Z" />
                  <circle cx="12" cy="10" r="3" />
                </svg>
              {:else}
                <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
                </svg>
              {/if}
              <span class="truncate">{action.label}</span>
            </button>

            {#if focused}
              <button
                type="button"
                class="snooze-btn"
                aria-label={fmt(L("popover.snooze_btn"), snoozeMinutes)}
                title={fmt(L("popover.snooze_btn"), snoozeMinutes)}
                onclick={() => snoozeFocused(ev)}
              >
                <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                  <circle cx="12" cy="13" r="8" />
                  <path d="M12 9v4l2 2M5 3 2 6M22 6l-3-3" />
                </svg>
                <span>{fmt(L("popover.snooze_btn"), snoozeMinutes)}</span>
              </button>
            {/if}
          </div>
        </section>
      {:else}
        <section class="overlap-card">
          <div class="overlap-head">
            <span class="overlap-title">{L("popover.next_event")}</span>
            <span class="overlap-badge nums">{fmt(L("popover.overlap_badge"), spotlightEvents.length)}</span>
          </div>

          <div class="overlap-list">
            {#each spotlightEvents as ev (ev.id)}
              {const live = $derived(isEventRunning(ev, nowMs))}
              {const focused = $derived(isFocused(ev))}
              {const action = $derived(primaryActionFor(ev))}
              <div class={{ "overlap-row": true, "gm3-reveal-actions": true, focused }}>
                <span class="row-bar" style="background-color: {colorFor(ev.calendar)}"></span>
                <div class="overlap-body">
                  <div class="overlap-top">
                    <span class={{ "countdown": true, "small": true, live }}>
                      <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <circle cx="12" cy="12" r="10" />
                        <path d="M12 6v6l4 2" />
                      </svg>
                      <span class="nums">{countdownLabel(ev)}</span>
                    </span>
                    {#if focused}
                      <span class="focused-badge small">{L("popover.focused_badge")}</span>
                    {/if}
                  </div>

                  <div class="overlap-main">
                    <button type="button" class="hero-main" onclick={() => void openInMain()}>
                      <span class="row-title">{ev.summary || L("popover.untitled")}</span>
                      <span class="row-time nums">{eventTimeLabel(ev)}</span>
                    </button>
                    <div class="overlap-actions">
                      <button
                        type="button"
                        class="primary-action compact"
                        aria-label={action.label}
                        title={action.label}
                        onclick={() => triggerPrimaryAction(ev)}
                      >
                        {#if action.kind === "meeting"}
                          <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="m22 8-6 4 6 4V8Z" />
                            <rect x="2" y="6" width="14" height="12" rx="2" />
                          </svg>
                        {:else if action.kind === "location_url" || action.kind === "location_open"}
                          <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0Z" />
                            <circle cx="12" cy="10" r="3" />
                          </svg>
                        {:else}
                          <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <path d="M15 3h6v6M10 14 21 3M18 13v6a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2h6" />
                          </svg>
                        {/if}
                        <span class="truncate">{action.label}</span>
                      </button>
                      {#if focused}
                        <button
                          type="button"
                          class="icon-pill"
                          aria-label={fmt(L("popover.snooze_btn"), snoozeMinutes)}
                          title={fmt(L("popover.snooze_btn"), snoozeMinutes)}
                          onclick={() => snoozeFocused(ev)}
                        >
                          <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                            <circle cx="12" cy="13" r="8" />
                            <path d="M12 9v4l2 2M5 3 2 6M22 6l-3-3" />
                          </svg>
                        </button>
                      {/if}
                    </div>
                  </div>
                </div>
              </div>
            {/each}
          </div>
        </section>
      {/if}
    </div>
  {/if}

  <section class={{ "schedule": true, tight: spotlightEvents.length === 0 }}>
    <div class="toolbar">
      <div class="scope-group" role="group" aria-label={L("popover.upcoming_list")}>
        <button
          type="button"
          class={{ "scope-btn": true, active: scope === "upcoming" }}
          aria-pressed={scope === "upcoming"}
          onclick={() => void setScope("upcoming")}
        >
          {L("popover.scope_upcoming")}
        </button>
        <button
          type="button"
          class={{ "scope-btn": true, active: scope === "all" }}
          aria-pressed={scope === "all"}
          onclick={() => void setScope("all")}
        >
          {L("popover.scope_all")}
        </button>
      </div>

      {#if scope === "all"}
        {#if allDays.length > 0}
          <button
            type="button"
            class="today-jump"
            onclick={() => void scrollToTodayOrUpcoming(false)}
          >
            {L("popover.today_jump")}
          </button>
        {/if}
      {:else if upcomingDays.length > 0}
        <h2 class="upcoming-heading">{L("popover.upcoming_list")}</h2>
      {/if}
    </div>

    {#if displayedDays.length === 0}
      {#if spotlightEvents.length === 0}
        <div class="empty">
          <!-- D27: empty-state card — mirrors the eframe `empty_state_card`
               recipe (surface + border + r12, title + hint). No CTA. -->
          <div class="empty-card">
            <p class="empty-title">
              {scope === "all" ? L("popover.all_empty") : L("popover.no_upcoming")}
            </p>
            <p class="empty-hint">{L("agenda.empty_hint")}</p>
          </div>
        </div>
      {:else}
        <div class="empty-spacer"></div>
      {/if}
    {:else}
      <div class="agenda" bind:this={listEl}>
        {#each displayedDays as grp (grp.ymd)}
          {const isTodayDay = $derived(grp.ymd === todayYmd)}
          {const isPastDay = $derived(grp.ymd < todayYmd)}
          <div class="day-group" data-popover-ymd={grp.ymd}>
            <div class={{ "day-header": true, today: isTodayDay, past: isPastDay }}>
              {headerLabel(grp)}
            </div>
            {#each grp.events as ev (ev.id)}
              {const declined = $derived(isEventDeclined(ev))}
              <div class={{ "agenda-row": true, "gm3-reveal-actions": true, "past-item": isPastItem(ev, grp.ymd) }}>
                <button type="button" class="row-main" onclick={() => void openInMain()}>
                  <span class="dot" style="background-color: {colorFor(ev.calendar)}"></span>
                  <span class="row-text">
                    <span class={{ "row-title": true, declined }}>
                      {ev.summary || L("popover.untitled")}
                    </span>
                    <span class="row-time nums">{eventTimeLabel(ev)}</span>
                  </span>
                </button>
                {#if isSpotlightActive(ev, nowMs)}
                  {const rowAction = $derived(primaryActionFor(ev))}
                  <button
                    type="button"
                    class="row-chip"
                    onclick={() => triggerPrimaryAction(ev)}
                  >
                    {rowAction.label}
                  </button>
                {/if}
              </div>
            {/each}
          </div>
        {/each}
      </div>
    {/if}
  </section>

  <form class="quick" onsubmit={handleSubmit}>
    {#if quickStep === 1}
      <div class="step1">
        <input
          bind:this={quickInputEl}
          type="text"
          class="quick-input"
          bind:value={quickTitle}
          placeholder={L("popover.quick_add_placeholder")}
          aria-label={L("popover.quick_add_placeholder")}
        />
        <button
          type="submit"
          class="next-btn"
          disabled={!quickTitle.trim() || creating}
          aria-label={L("popover.next_step")}
          title={L("popover.next_step")}
        >
          <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M5 12h14M13 6l6 6-6 6" />
          </svg>
        </button>
      </div>
    {:else}
      <div class="step2">
        <div class="step2-head">
          <button
            type="button"
            class="icon-btn small"
            aria-label={L("popover.back")}
            title={L("popover.back")}
            onclick={backToStep1}
          >
            <svg class="ico sm" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
              <path d="M19 12H5M11 6l-6 6 6 6" />
            </svg>
          </button>
          <input
            bind:this={step2TitleEl}
            type="text"
            class="step2-title"
            bind:value={quickTitle}
            placeholder={L("popover.quick_add_placeholder")}
            aria-label={L("popover.quick_add_placeholder")}
          />
        </div>

        <div class="seg">
          <div class="seg-grid" role="tablist" aria-label={L("quickadd")}>
            <button
              type="button"
              role="tab"
              class="seg-tab"
              aria-selected={step2Mode === "timed"}
              tabindex={step2Mode === "timed" ? 0 : -1}
              onclick={() => selectStep2Mode("timed")}
              onkeydown={handleSegKeyDown}
            >
              {L("quickadd.time")}
            </button>
            <button
              type="button"
              role="tab"
              class="seg-tab"
              aria-selected={step2Mode === "allday"}
              tabindex={step2Mode === "allday" ? 0 : -1}
              onclick={() => selectStep2Mode("allday")}
              onkeydown={handleSegKeyDown}
            >
              {L("quickadd.all_day")}
            </button>
            <button
              type="button"
              role="tab"
              class="seg-tab"
              aria-selected={step2Mode === "task"}
              tabindex={step2Mode === "task" ? 0 : -1}
              onclick={() => selectStep2Mode("task")}
              onkeydown={handleSegKeyDown}
            >
              {L("quickadd.task")}
            </button>
            <div class="seg-active" data-seg-index={segIndex} aria-hidden="true">
              <span>{L("quickadd.time")}</span>
              <span>{L("quickadd.all_day")}</span>
              <span>{L("quickadd.task")}</span>
            </div>
          </div>
        </div>

        {#key step2Mode}
          <div class="seg-panel">
            {#if step2Mode !== "task"}
              <div class="field-row">
                <input
                  type="date"
                  class="inp date"
                  bind:value={step2StartDate}
                  oninput={onStartDateInput}
                  aria-label={L("quickadd.time")}
                />
                {#if step2Mode === "timed"}
                  <input
                    type="time"
                    class="inp time"
                    bind:value={step2StartTime}
                    aria-label={L("quickadd.time")}
                  />
                  <span class="dash">–</span>
                  <input
                    type="time"
                    class="inp time"
                    bind:value={step2EndTime}
                    aria-label={L("quickadd.time")}
                  />
                {:else}
                  <span class="dash">–</span>
                  <input
                    type="date"
                    class="inp date"
                    bind:value={step2EndDate}
                    aria-label={L("quickadd.all_day")}
                  />
                {/if}
              </div>

              <div class="dd" bind:this={dropdownRoot}>
                <button
                  type="button"
                  class="dd-trigger"
                  role="combobox"
                  aria-haspopup="listbox"
                  aria-controls="popover-calendar-listbox"
                  aria-expanded={openMenu === "calendar"}
                  aria-label={L("popover.target_calendar")}
                  title={L("popover.target_calendar")}
                  onclick={() => (openMenu = openMenu === "calendar" ? null : "calendar")}
                >
                  <span class="dot" style="background-color: {colorFor(effectiveCalendarId)}"></span>
                  <span class="dd-label">{selectedCalendar?.summary ?? L("panel.calendars")}</span>
                  <svg class="ico xs dd-chevron" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="m6 9 6 6 6-6" />
                  </svg>
                </button>
                {#if openMenu === "calendar"}
                  <div id="popover-calendar-listbox" class="dd-menu" role="listbox" aria-label={L("popover.target_calendar")}>
                    {#each calendarOptions as c (c.id)}
                      <button
                        type="button"
                        role="option"
                        class="dd-option"
                        aria-selected={c.id === effectiveCalendarId}
                        onclick={() => selectCalendar(c.id)}
                      >
                        <span class="dot" style="background-color: {colorFor(c.id)}"></span>
                        <span class="dd-option-label">{c.summary}</span>
                        {#if c.id === effectiveCalendarId}
                          <svg class="dd-check gm3-check" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 6.5 4.5 9 10 3" /></svg>
                        {/if}
                      </button>
                    {:else}
                      <div class="dd-empty">{L("popover.no_calendars")}</div>
                    {/each}
                  </div>
                {/if}
              </div>

              <div class="field-row">
                <div class="inp-wrap">
                  <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M20 10c0 6-8 12-8 12s-8-6-8-12a8 8 0 0 1 16 0Z" />
                    <circle cx="12" cy="10" r="3" />
                  </svg>
                  <input
                    type="text"
                    class="inp bare"
                    bind:value={step2Location}
                    placeholder={L("popover.location_placeholder")}
                    aria-label={L("popover.location_placeholder")}
                  />
                </div>
                <button
                  type="submit"
                  class="save-btn"
                  disabled={creating || !quickTitle.trim()}
                >
                  {L("popover.save")}
                </button>
              </div>
            {:else}
              <div class="field-row">
                <div class="inp-wrap">
                  <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <rect x="3" y="4" width="18" height="18" rx="2" />
                    <path d="M16 2v4M8 2v4M3 10h18" />
                  </svg>
                  <input
                    type="date"
                    class="inp bare"
                    bind:value={step2TaskDueDate}
                    aria-label={L("popover.task_due")}
                    title={L("popover.task_due")}
                  />
                  {#if step2TaskDueDate}
                    <button
                      type="button"
                      class="clear-btn"
                      aria-label={L("popover.clear_date")}
                      title={L("popover.clear_date")}
                      onclick={() => (step2TaskDueDate = "")}
                    >
                      <svg class="ico xs" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                        <path d="M18 6 6 18M6 6l12 12" />
                      </svg>
                    </button>
                  {/if}
                </div>

                <div class="dd grow" bind:this={dropdownRoot}>
                  <button
                    type="button"
                    class="dd-trigger"
                    role="combobox"
                    aria-haspopup="listbox"
                    aria-controls="popover-tasklist-listbox"
                    aria-expanded={openMenu === "tasklist"}
                    aria-label={L("popover.task_list")}
                    title={L("popover.task_list")}
                    disabled={taskLists.length === 0}
                    onclick={() => (openMenu = openMenu === "tasklist" ? null : "tasklist")}
                  >
                    <span class="dd-label">{selectedTaskList?.title ?? L("popover.task_list")}</span>
                    <svg class="ico xs dd-chevron" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                      <path d="m6 9 6 6 6-6" />
                    </svg>
                  </button>
                  {#if openMenu === "tasklist"}
                    <div id="popover-tasklist-listbox" class="dd-menu" role="listbox" aria-label={L("popover.task_list")}>
                      {#each taskLists as list (list.id)}
                        <button
                          type="button"
                          role="option"
                          class="dd-option"
                          aria-selected={list.id === effectiveTaskListId}
                          onclick={() => selectTaskList(list.id)}
                        >
                          <span class="dd-option-label">{list.title}</span>
                          {#if list.id === effectiveTaskListId}
                            <svg class="dd-check gm3-check" width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2 6.5 4.5 9 10 3" /></svg>
                          {/if}
                        </button>
                      {/each}
                    </div>
                  {/if}
                </div>
              </div>

              <div class="field-row">
                <div class="inp-wrap">
                  <svg class="ico xs inp-ico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                    <path d="M21 6H3M15 12H3M17 18H3" />
                  </svg>
                  <input
                    type="text"
                    class="inp bare"
                    bind:value={step2TaskNotes}
                    placeholder={L("popover.task_notes")}
                    aria-label={L("popover.task_notes")}
                  />
                </div>
                <button
                  type="submit"
                  class="save-btn"
                  disabled={creating || !quickTitle.trim()}
                >
                  {L("popover.save")}
                </button>
              </div>
            {/if}
          </div>
        {/key}

        {#if quickError}
          <p class="quick-error" role="alert">{quickError}</p>
        {/if}
      </div>
    {/if}
  </form>
</div>

<style>
  .popover {
    display: flex;
    flex-direction: column;
    width: 100vw;
    height: 100vh;
    overflow: hidden;
    background: var(--bg-canvas);
    color: var(--text-primary);
    font-family: var(--font-sans);
    font-size: 12px;
    line-height: 1.35;
    box-sizing: border-box;
  }

  .popover *,
  .popover *::before,
  .popover *::after {
    box-sizing: border-box;
  }

  .nums {
    font-variant-numeric: tabular-nums;
  }

  .truncate {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ico {
    width: 16px;
    height: 16px;
    flex-shrink: 0;
  }

  .ico.xs {
    width: 11px;
    height: 11px;
  }

  .ico.sm {
    width: 14px;
    height: 14px;
  }

  .ico.accent {
    color: var(--accent);
  }

  /* Header (48px) */
  .hdr {
    display: flex;
    align-items: center;
    justify-content: space-between;
    min-height: 48px;
    flex-shrink: 0;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border-grid);
    background: var(--bg-surface);
  }

  .hdr-left {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .hdr-title {
    font-size: 14px;
    font-weight: 600;
  }

  .hdr-right {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .open-app-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 4px 10px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-elevated);
    color: var(--accent);
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .open-app-btn:hover {
    background: var(--bg-surface-hover);
  }

  .open-app-btn:active,
  .icon-btn:active,
  .primary-action:active,
  .snooze-btn:active,
  .next-btn:active,
  .save-btn:active,
  .scope-btn:active,
  .acct-tab:active,
  .today-jump:active,
  .row-chip:active,
  .icon-pill:active,
  .dd-trigger:active,
  .dd-option:active,
  .row-main:active,
  .hero-main:active {
    transform: scale(0.98);
    transition: transform var(--dur-press) var(--ease-out);
  }

  .open-app-btn:focus-visible,
  .icon-btn:focus-visible,
  .primary-action:focus-visible,
  .snooze-btn:focus-visible,
  .next-btn:focus-visible,
  .save-btn:focus-visible,
  .scope-btn:focus-visible,
  .acct-tab:focus-visible,
  .today-jump:focus-visible,
  .row-chip:focus-visible,
  .icon-pill:focus-visible,
  .dd-trigger:focus-visible,
  .dd-option:focus-visible,
  .row-main:focus-visible,
  .hero-main:focus-visible,
  .seg-tab:focus-visible,
  .clear-btn:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 1px;
  }

  .icon-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .icon-btn.small {
    width: 26px;
    height: 26px;
    flex-shrink: 0;
  }

  .icon-btn:hover {
    background: var(--bg-surface-hover);
  }

  /* Multi-account tabs (gcal-specific) */
  .account-bar {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
    padding: 5px 14px;
    overflow-x: auto;
    scrollbar-width: none;
    border-bottom: 1px solid var(--border-grid);
    background: var(--bg-canvas);
  }

  .account-bar::-webkit-scrollbar {
    display: none;
  }

  .acct-tab {
    flex-shrink: 0;
    max-width: 160px;
    padding: 2px 9px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-surface);
    color: var(--text-secondary);
    font: inherit;
    font-size: 10.5px;
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
    transition:
      background var(--dur-popover) var(--ease-out),
      color var(--dur-popover) var(--ease-out);
  }

  .acct-tab:hover {
    background: var(--bg-surface-hover);
  }

  .acct-tab.active {
    background: var(--accent-container);
    border-color: transparent;
    color: var(--on-accent-container);
    font-weight: 600;
  }

  /* Hero spotlight */
  .hero-wrap {
    flex-shrink: 0;
    padding: 12px 14px 8px;
  }

  .hero-card {
    padding: 14px;
    border: 1px solid var(--border-subtle);
    border-radius: 16px;
    background: var(--bg-surface);
    transition: border-color var(--dur-popover) var(--ease-out);
  }

  .hero-card.focused {
    border-color: var(--accent);
  }

  .hero-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 6px;
  }

  .countdown {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 2px 10px;
    border-radius: 9999px;
    background: var(--accent-container);
    color: var(--on-accent-container);
    font-size: 11px;
    font-weight: 600;
  }

  .countdown.live {
    background: var(--danger-bg);
    color: var(--danger);
  }

  .countdown.small {
    gap: 4px;
    padding: 1px 6px;
    font-size: 10px;
  }

  .focused-badge {
    padding: 2px 8px;
    border-radius: 9999px;
    background: var(--accent-container);
    color: var(--on-accent-container);
    font-size: 10px;
    font-weight: 600;
    white-space: nowrap;
  }

  .focused-badge.small {
    padding: 1px 6px;
    font-size: 9px;
  }

  .hero-main {
    display: block;
    width: 100%;
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .hero-title {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 15px;
    font-weight: 600;
    color: var(--text-primary);
  }

  .hero-when {
    display: block;
    margin-top: 2px;
    font-size: 12px;
    color: var(--text-muted);
  }

  .hero-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
  }

  .primary-action {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 6px 12px;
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

  .primary-action:hover {
    background: var(--accent-hover);
  }

  .primary-action.compact {
    flex: 0 1 auto;
    max-width: 120px;
    padding: 4px 10px;
    font-size: 10px;
  }

  .snooze-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    flex-shrink: 0;
    padding: 6px 12px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .snooze-btn:hover {
    background: var(--bg-surface-hover);
  }

  /* Overlap variant */
  .overlap-card {
    padding: 10px;
    border: 1px solid var(--border-subtle);
    border-radius: 16px;
    background: var(--bg-surface);
  }

  .overlap-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-bottom: 8px;
    padding: 0 4px;
  }

  .overlap-title {
    font-size: 11px;
    font-weight: 600;
    color: var(--text-secondary);
  }

  .overlap-badge {
    padding: 2px 8px;
    border-radius: 9999px;
    background: var(--warning-bg);
    color: var(--warning);
    font-size: 10px;
    font-weight: 600;
  }

  .overlap-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 168px;
    overflow-y: auto;
    padding-right: 2px;
  }

  .overlap-row {
    display: flex;
    align-items: stretch;
    gap: 8px;
    padding: 8px;
    border: 1px solid var(--border-grid);
    border-radius: 12px;
    background: var(--bg-elevated);
  }

  .overlap-row.focused {
    border-color: var(--accent);
  }

  .row-bar {
    width: 4px;
    flex-shrink: 0;
    border-radius: 9999px;
  }

  .overlap-body {
    flex: 1;
    min-width: 0;
  }

  .overlap-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }

  .overlap-main {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    margin-top: 4px;
  }

  .overlap-main .hero-main {
    flex: 1;
    min-width: 0;
  }

  .overlap-actions {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .icon-pill {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-surface);
    color: var(--text-primary);
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .icon-pill:hover {
    background: var(--bg-surface-hover);
  }

  /* Schedule */
  .schedule {
    display: flex;
    flex: 1;
    min-height: 0;
    flex-direction: column;
    padding: 0 14px 8px;
  }

  .schedule.tight {
    padding-top: 10px;
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-shrink: 0;
    margin-bottom: 6px;
    padding: 0 2px;
  }

  .scope-group {
    display: inline-flex;
    padding: 2px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-surface);
  }

  .scope-btn {
    padding: 2px 10px;
    border: 0;
    border-radius: 9999px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
    transition:
      background var(--dur-popover) var(--ease-out),
      color var(--dur-popover) var(--ease-out);
  }

  .scope-btn:hover {
    color: var(--text-primary);
  }

  .scope-btn.active {
    background: var(--accent-container);
    color: var(--on-accent-container);
    font-weight: 600;
  }

  .today-jump {
    padding: 2px 10px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-elevated);
    color: var(--accent);
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .today-jump:hover {
    background: var(--bg-surface-hover);
  }

  .upcoming-heading {
    margin: 0;
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--text-muted);
  }

  .empty {
    display: flex;
    flex: 1;
    min-height: 0;
    align-items: center;
    justify-content: center;
    padding: 0 12px;
    text-align: center;
    font-size: 12px;
    color: var(--text-muted);
  }

  /* D27: the empty-state card (surface + border + r12 + title + hint,
     mirroring the eframe `empty_state_card`; no CTA). */
  .empty-card {
    background: var(--bg-surface);
    border: 1px solid var(--border-subtle);
    border-radius: 12px;
    padding: 14px 16px;
    text-align: center;
    max-width: 300px;
  }

  .empty-title {
    margin: 0;
    font-size: 12px;
    color: var(--text-primary);
  }

  .empty-hint {
    margin: 4px 0 0;
    font-size: 11px;
    color: var(--text-muted);
  }

  .empty-spacer {
    flex: 1;
    min-height: 0;
  }

  .agenda {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-right: 2px;
    scrollbar-width: thin;
    scrollbar-color: var(--scrollbar-thumb) transparent;
  }

  .agenda::-webkit-scrollbar,
  .overlap-list::-webkit-scrollbar {
    width: 6px;
  }

  .agenda::-webkit-scrollbar-thumb,
  .overlap-list::-webkit-scrollbar-thumb {
    border-radius: 9999px;
    background: var(--scrollbar-thumb);
  }

  .day-group {
    margin-bottom: 8px;
  }

  .day-header {
    position: sticky;
    top: 0;
    z-index: 10;
    padding: 4px 4px;
    border-bottom: 1px solid var(--border-grid);
    background: var(--bg-canvas);
    color: var(--text-secondary);
    font-size: 11px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .day-header.today {
    color: var(--accent);
  }

  .day-header.past {
    color: var(--text-muted);
  }

  .agenda-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 10px;
    border-radius: 12px;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .agenda-row:hover {
    background: var(--bg-surface-hover);
  }

  .agenda-row.past-item {
    opacity: 0.6;
  }

  .row-main {
    display: flex;
    flex: 1;
    min-width: 0;
    align-items: center;
    gap: 10px;
    padding: 0;
    border: 0;
    background: transparent;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .dot {
    width: 10px;
    height: 10px;
    flex-shrink: 0;
    border-radius: 9999px;
  }

  .row-text {
    display: flex;
    flex: 1;
    min-width: 0;
    flex-direction: column;
  }

  .row-title {
    display: block;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 13px;
    font-weight: 500;
    color: var(--text-primary);
  }

  .row-title.declined {
    text-decoration: line-through;
    opacity: 0.6;
  }

  .row-time {
    display: block;
    font-size: 11px;
    color: var(--text-muted);
  }

  .row-chip {
    flex-shrink: 0;
    max-width: 116px;
    padding: 4px 10px;
    border: 0;
    border-radius: 9999px;
    background: var(--accent-container);
    color: var(--on-accent-container);
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .row-chip:hover {
    filter: brightness(0.96);
  }

  /* Quick-add footer */
  .quick {
    flex-shrink: 0;
    padding: 10px 14px;
    border-top: 1px solid var(--border-grid);
    background: var(--bg-surface);
  }

  .step1 {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .quick-input {
    flex: 1;
    min-width: 0;
    height: 32px;
    padding: 0 12px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    outline: none;
    transition: border-color var(--dur-popover) var(--ease-out);
  }

  .quick-input::placeholder,
  .step2-title::placeholder,
  .inp::placeholder {
    color: var(--text-muted);
    opacity: 1;
  }

  .quick-input:focus {
    border-color: var(--accent);
  }

  .next-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    flex-shrink: 0;
    padding: 0;
    border: 0;
    border-radius: 9999px;
    background: var(--accent);
    color: var(--on-accent);
    cursor: pointer;
    transition:
      background var(--dur-popover) var(--ease-out),
      transform var(--dur-press) var(--ease-out);
  }

  .next-btn:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  .next-btn:disabled,
  .save-btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .step2 {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .step2-head {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .step2-title {
    flex: 1;
    min-width: 0;
    height: 28px;
    padding: 0 4px;
    border: 0;
    border-bottom: 1px solid var(--accent);
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: 13px;
    font-weight: 500;
    outline: none;
  }

  /* 3-mode segmented control: clip-path pill wipe 220ms */
  .seg {
    padding: 2px;
    border: 1px solid var(--border-subtle);
    border-radius: 9999px;
    background: var(--bg-elevated);
    font-size: 11px;
    font-weight: 500;
  }

  .seg-grid {
    position: relative;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
  }

  .seg-tab {
    position: relative;
    z-index: 0;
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

  .seg-tab:focus-visible {
    z-index: 2;
  }

  .seg-active {
    position: absolute;
    inset: 0;
    z-index: 1;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    border-radius: 9999px;
    background: var(--accent-container);
    color: var(--on-accent-container);
    pointer-events: none;
    user-select: none;
    clip-path: inset(0 66.6667% 0 0 round 9999px);
    transition: clip-path 220ms var(--ease-in-out);
    will-change: clip-path;
  }

  .seg-active[data-seg-index="1"] {
    clip-path: inset(0 33.3333% 0 33.3333% round 9999px);
  }

  .seg-active[data-seg-index="2"] {
    clip-path: inset(0 0 0 66.6667% round 9999px);
  }

  .seg-active span {
    padding: 4px;
    font-weight: 600;
    text-align: center;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .seg-panel {
    display: flex;
    flex-direction: column;
    gap: 8px;
    opacity: 1;
    transform: none;
    transition:
      opacity var(--dur-popover) var(--ease-out),
      transform var(--dur-popover) var(--ease-out);
  }

  :global(:root[data-motion="minimal"]) .seg-active {
    transition: clip-path 110ms var(--ease-out);
  }

  :global(:root[data-motion="off"]) .seg-active,
  :global(:root[data-motion="off"]) .seg-panel {
    transition: none;
    transform: none;
  }

  .field-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .inp {
    height: 32px;
    min-width: 0;
    padding: 0 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    font-size: 11px;
    font-variant-numeric: tabular-nums;
    outline: none;
  }

  .inp:focus {
    border-color: var(--accent);
  }

  .inp.date {
    flex: 1;
    padding: 0 6px;
  }

  .inp.time {
    width: 78px;
    flex-shrink: 0;
    padding: 0 4px;
  }

  .dash {
    flex-shrink: 0;
    font-size: 11px;
    color: var(--text-muted);
  }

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

  .inp-wrap:focus-within {
    border-color: var(--accent);
  }

  .inp-ico {
    color: var(--text-muted);
  }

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

  .inp.bare:focus {
    border-color: transparent;
  }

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

  .clear-btn:hover {
    background: var(--bg-surface-hover);
  }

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

  .save-btn:hover:not(:disabled) {
    background: var(--accent-hover);
  }

  /* Calendar / task-list dropdown */
  .dd {
    position: relative;
  }

  .dd.grow {
    flex: 1;
    min-width: 0;
  }

  .dd-trigger {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 8px;
    background: var(--bg-elevated);
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
    transition: background var(--dur-popover) var(--ease-out);
  }

  .dd-trigger:hover:not(:disabled) {
    background: var(--bg-surface-hover);
  }

  .dd-trigger:disabled {
    opacity: 0.6;
    cursor: default;
  }

  .dd-label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dd-chevron {
    color: var(--text-muted);
  }

  .dd-menu {
    position: absolute;
    left: 0;
    right: 0;
    bottom: calc(100% + 4px);
    z-index: 30;
    max-height: 168px;
    overflow-y: auto;
    padding: 4px;
    border: 1px solid var(--border-dropdown);
    border-radius: 12px;
    background: var(--bg-dropdown);
    box-shadow: var(--shadow-md);
  }

  .dd-option {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 8px;
    border: 0;
    border-radius: 8px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }

  .dd-option:hover,
  .dd-option[aria-selected="true"] {
    background: var(--bg-dropdown-hover);
  }

  .dd-option-label {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dd-check {
    flex-shrink: 0;
    color: var(--accent);
    font-size: 11px;
  }

  .dd-empty {
    padding: 8px;
    color: var(--text-muted);
    font-size: 12px;
    text-align: center;
  }

  .quick-error {
    margin: 0;
    color: var(--danger);
    font-size: 11px;
    font-weight: 500;
  }

  @media (prefers-reduced-motion: reduce) {
    :global(:root:not([data-motion-explicit="true"]):not([data-motion="off"])) .seg-active {
      transition: none;
    }
  }
</style>
