import { describe, expect, it } from "vitest";
import {
  addDaysYmd,
  buildQuickAddRange,
  calendarsForAccount,
  computeSpotlightEvents,
  dayHeaderKind,
  defaultQuickAddRange,
  filterUpcomingPopoverEvents,
  findTodayOrUpcomingGroupYmd,
  formatCountdown,
  getFirstReminderAtMs,
  groupAgendaByLocalDay,
  isEventRunning,
  isSameLocalDay,
  isSpotlightActive,
  parseYmdLocal,
  pickDefaultCalendarId,
  resolvePopoverPrimaryAction,
  toLocalYmd,
  type PopoverCalendar,
  type PopoverEvent,
} from "./popover";

function localIso(y: number, m: number, d: number, h = 0, mi = 0): string {
  return new Date(y, m - 1, d, h, mi, 0, 0).toISOString();
}

function ev(
  partial: Partial<PopoverEvent> & Pick<PopoverEvent, "id" | "start" | "end">,
): PopoverEvent {
  return {
    account: "a1",
    calendar: "c1",
    summary: partial.id,
    allDay: false,
    conferences: [],
    ...partial,
  };
}

// Fixed local "now": Friday 2026-12-18 10:00:00 local time.
const NOW = new Date(2026, 11, 18, 10, 0, 0, 0).getTime();

describe("popover local-date helpers", () => {
  it("round-trips YYYY-MM-DD across month and year boundaries", () => {
    expect(toLocalYmd(new Date(2026, 11, 31))).toBe("2026-12-31");
    expect(addDaysYmd("2026-12-31", 1)).toBe("2027-01-01");
    expect(addDaysYmd("2027-01-01", -1)).toBe("2026-12-31");
    expect(addDaysYmd("2026-02-28", 1)).toBe("2026-03-01");
    const parsed = parseYmdLocal("2026-12-18");
    expect(parsed.getFullYear()).toBe(2026);
    expect(parsed.getMonth()).toBe(11);
    expect(parsed.getDate()).toBe(18);
    expect(parsed.getHours()).toBe(0);
    expect(isSameLocalDay(new Date(2026, 11, 18, 0, 0), new Date(2026, 11, 18, 23, 59))).toBe(true);
    expect(isSameLocalDay(new Date(2026, 11, 18, 23, 59), new Date(2026, 11, 19, 0, 0))).toBe(false);
  });
});

describe("popover spotlight logic", () => {
  it("isEventRunning checks [start, end) for timed, confirmed, accepted events", () => {
    const base = { id: "e", start: localIso(2026, 12, 18, 9, 45), end: localIso(2026, 12, 18, 10, 15) };
    expect(isEventRunning(ev(base), NOW)).toBe(true);
    // start boundary is inclusive
    expect(isEventRunning(ev({ ...base, start: localIso(2026, 12, 18, 10, 0) }), NOW)).toBe(true);
    // end boundary is exclusive
    expect(isEventRunning(ev({ ...base, end: localIso(2026, 12, 18, 10, 0) }), NOW)).toBe(false);
    expect(isEventRunning(ev({ ...base, start: localIso(2026, 12, 18, 10, 30), end: localIso(2026, 12, 18, 11, 0) }), NOW)).toBe(false);
    expect(isEventRunning(ev({ ...base, allDay: true }), NOW)).toBe(false);
    expect(isEventRunning(ev({ ...base, status: "cancelled" }), NOW)).toBe(false);
    expect(isEventRunning(ev({ ...base, selfRsvp: "declined" }), NOW)).toBe(false);
  });

  it("getFirstReminderAtMs picks the earliest trigger and ignores invalid rules", () => {
    const timed = ev({ id: "e", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0) });
    expect(getFirstReminderAtMs(timed)).toBeNull();
    expect(getFirstReminderAtMs({ ...timed, reminders: [] })).toBeNull();
    expect(getFirstReminderAtMs({ ...timed, allDay: true, reminders: [{ minutes: 10 }] })).toBeNull();
    expect(getFirstReminderAtMs({ ...timed, reminders: [{ minutes: -5 }, { minutes: 5 }, { minutes: 15 }] }))
      .toBe(Date.parse(timed.start) - 15 * 60_000);
    expect(getFirstReminderAtMs({ ...timed, reminders: [{ minutes: 0 }] })).toBe(Date.parse(timed.start));
    expect(getFirstReminderAtMs({ ...timed, reminders: [{ minutes: -1 }] })).toBeNull();
  });

  it("isSpotlightActive covers running, reminder-fired-today and rejects other cases", () => {
    const later = ev({ id: "later", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0) });
    expect(isSpotlightActive(later, NOW)).toBe(false);
    // reminder fires at 10:15 (now is 10:00) -> not yet
    expect(isSpotlightActive({ ...later, reminders: [{ minutes: 45 }] }, NOW)).toBe(false);
    // reminder fires at 10:00 (now is 10:00) -> active
    expect(isSpotlightActive({ ...later, reminders: [{ minutes: 60 }] }, NOW)).toBe(true);
    // running event is active without reminders
    expect(isSpotlightActive(ev({ id: "run", start: localIso(2026, 12, 18, 9, 50), end: localIso(2026, 12, 18, 10, 10) }), NOW)).toBe(true);
    // ended event never active
    expect(isSpotlightActive(ev({ id: "past", start: localIso(2026, 12, 18, 8, 0), end: localIso(2026, 12, 18, 9, 0), reminders: [{ minutes: 60 }] }), NOW)).toBe(false);
    // reminder fired for a future day's event: not the same local day -> not active
    expect(isSpotlightActive(ev({ id: "tmr", start: localIso(2026, 12, 19, 9, 0), end: localIso(2026, 12, 19, 10, 0), reminders: [{ minutes: 2880 }] }), NOW)).toBe(false);
    // all-day and declined are never spotlight-active
    const running = { id: "ad", start: localIso(2026, 12, 18, 9, 0), end: localIso(2026, 12, 18, 11, 0) };
    expect(isSpotlightActive(ev({ ...running, allDay: true }), NOW)).toBe(false);
    expect(isSpotlightActive(ev({ ...running, selfRsvp: "declined" }), NOW)).toBe(false);
  });

  it("computeSpotlightEvents returns [] when nothing is running or reminder-triggered", () => {
    const events = [
      ev({ id: "past", start: localIso(2026, 12, 18, 8, 0), end: localIso(2026, 12, 18, 9, 0) }),
      ev({ id: "later", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0) }),
    ];
    expect(computeSpotlightEvents(events, NOW)).toEqual([]);
  });

  it("computeSpotlightEvents orders running first (by start) then reminder-active events", () => {
    const events = [
      ev({ id: "c", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0), reminders: [{ minutes: 60 }] }),
      ev({ id: "r2", start: localIso(2026, 12, 18, 9, 45), end: localIso(2026, 12, 18, 10, 15) }),
      ev({ id: "d", start: localIso(2026, 12, 18, 10, 30), end: localIso(2026, 12, 18, 11, 0) }),
      ev({ id: "r1", start: localIso(2026, 12, 18, 9, 30), end: localIso(2026, 12, 18, 10, 30) }),
    ];
    expect(computeSpotlightEvents(events, NOW).map((e) => e.id)).toEqual(["r1", "r2", "c"]);
  });

  it("computeSpotlightEvents promotes a focused event, dedupes, and drops ended/cancelled focus", () => {
    const running = ev({ id: "r1", start: localIso(2026, 12, 18, 9, 30), end: localIso(2026, 12, 18, 10, 30) });
    const focused = ev({ id: "f", start: localIso(2026, 12, 18, 10, 30), end: localIso(2026, 12, 18, 11, 0) });
    expect(computeSpotlightEvents([running, focused], NOW, focused).map((e) => e.id)).toEqual(["f", "r1"]);
    // a focused running event is not duplicated
    expect(computeSpotlightEvents([running], NOW, running).map((e) => e.id)).toEqual(["r1"]);
    // cancelled focus degrades to the normal spotlight set
    expect(computeSpotlightEvents([running], NOW, { ...focused, status: "cancelled" }).map((e) => e.id)).toEqual(["r1"]);
    // ended timed focus is ignored
    const ended = ev({ id: "ended", start: localIso(2026, 12, 18, 8, 0), end: localIso(2026, 12, 18, 9, 0) });
    expect(computeSpotlightEvents([running], NOW, ended).map((e) => e.id)).toEqual(["r1"]);
    // an all-day focused event is kept (all-day has no meaningful end instant)
    const allDay = ev({ id: "ad", start: "2026-12-18T00:00:00+00:00", end: "2026-12-18T23:59:59+00:00", allDay: true });
    expect(computeSpotlightEvents([running], NOW, allDay).map((e) => e.id)).toEqual(["ad", "r1"]);
  });
});

describe("popover primary action", () => {
  it("resolves meeting links to Join {platform} from name or URL host", () => {
    const zoom = ev({
      id: "z", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      conferences: [{ name: "", uri: " " }, { name: "Zoom", uri: "https://zoom.us/j/1" }],
    });
    expect(resolvePopoverPrimaryAction(zoom)).toEqual({
      kind: "meeting", label: "Join Zoom", url: "https://zoom.us/j/1", platform: "Zoom",
    });
    const meet = ev({
      id: "m", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      conferences: [{ name: "", uri: "https://meet.google.com/abc-defg" }],
    });
    expect(resolvePopoverPrimaryAction(meet)).toMatchObject({ kind: "meeting", label: "Join Meet", platform: "Meet" });
    const teams = ev({
      id: "t", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      conferences: [{ name: "", uri: "https://teams.microsoft.com/l/meetup-join/1" }],
    });
    expect(resolvePopoverPrimaryAction(teams)).toMatchObject({ label: "Join Teams", platform: "Teams" });
    const custom = ev({
      id: "x", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      conferences: [{ name: "Zoom", uri: "https://zoom.us/j/1" }],
    });
    expect(resolvePopoverPrimaryAction(custom, { joinTemplate: "Подключиться: {}" }).label)
      .toBe("Подключиться: Zoom");
  });

  it("resolves a URL inside the location text to location_url and truncates place to 18 chars", () => {
    const located = ev({
      id: "loc", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      location: "Room 5, Building A, 123 Main Street\nhttps://maps.example.com/x",
    });
    const action = resolvePopoverPrimaryAction(located);
    expect(action.kind).toBe("location_url");
    expect(action.url).toBe("https://maps.example.com/x");
    expect(action.place).toBe("Room 5, Building …");
    expect(action.label).toBe("Go to Room 5, Building …");
    expect(Array.from(action.place ?? "")).toHaveLength(18);
    const short = ev({
      id: "kyiv", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      location: "Kyiv",
    });
    expect(resolvePopoverPrimaryAction(short)).toEqual({
      kind: "location_open", label: "Go to Kyiv", url: null, place: "Kyiv",
    });
  });

  it("uses mapsUrl for text-only locations and normalises whitespace", () => {
    const withMaps = ev({
      id: "m", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      location: "  Room   5  \nSuite 2",
      mapsUrl: "https://www.google.com/maps/search/?api=1&query=Room+5",
    });
    expect(resolvePopoverPrimaryAction(withMaps)).toEqual({
      kind: "location_open",
      label: "Go to Room 5",
      url: "https://www.google.com/maps/search/?api=1&query=Room+5",
      place: "Room 5",
    });
    const withoutMaps = ev({
      id: "n", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0),
      location: "Kyiv", mapsUrl: "   ",
    });
    expect(resolvePopoverPrimaryAction(withoutMaps).url).toBeNull();
  });

  it("falls back to Go to Event (customisable) with no URL", () => {
    const bare = ev({ id: "b", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0) });
    expect(resolvePopoverPrimaryAction(bare)).toEqual({
      kind: "open", label: "Go to Event", url: null,
    });
    expect(resolvePopoverPrimaryAction(bare, { goToEvent: "Открыть событие" }).label)
      .toBe("Открыть событие");
  });
});

describe("popover agenda filtering and grouping", () => {
  it("filterUpcomingPopoverEvents keeps active/future timed events and today-or-later all-day spans", () => {
    const events = [
      ev({ id: "ended", start: localIso(2026, 12, 18, 9, 0), end: localIso(2026, 12, 18, 9, 30) }),
      ev({ id: "running", start: localIso(2026, 12, 18, 9, 45), end: localIso(2026, 12, 18, 10, 15) }),
      ev({ id: "future", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0) }),
      ev({ id: "ad-today", start: "2026-12-18T00:00:00+00:00", end: "2026-12-18T23:59:59+00:00", allDay: true }),
      ev({ id: "ad-past", start: "2026-12-17T00:00:00+00:00", end: "2026-12-17T23:59:59+00:00", allDay: true }),
      ev({ id: "ad-span", start: "2026-12-17T00:00:00+00:00", end: "2026-12-19T00:00:00+00:00", allDay: true }),
      ev({ id: "cancelled", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0), status: "cancelled" }),
      ev({ id: "declined", start: localIso(2026, 12, 18, 11, 0), end: localIso(2026, 12, 18, 12, 0), selfRsvp: "declined" }),
    ];
    expect(filterUpcomingPopoverEvents(events, NOW).map((e) => e.id)).toEqual([
      "running", "future", "ad-today", "ad-span",
    ]);
  });

  it("groupAgendaByLocalDay sorts all-day first then timed, skips cancelled, honours excludeKeys", () => {
    const allDay = ev({ id: "ad", start: "2026-12-18T00:00:00+00:00", end: "2026-12-18T23:59:59+00:00", allDay: true });
    const nine = ev({ id: "nine", start: localIso(2026, 12, 18, 9, 0), end: localIso(2026, 12, 18, 10, 0) });
    const eight = ev({ id: "eight", start: localIso(2026, 12, 18, 8, 0), end: localIso(2026, 12, 18, 8, 30) });
    const cancelled = ev({ id: "c", start: localIso(2026, 12, 18, 7, 0), end: localIso(2026, 12, 18, 7, 30), status: "cancelled" });
    const groups = groupAgendaByLocalDay([nine, cancelled, allDay, eight]);
    expect(groups).toHaveLength(1);
    expect(groups[0].ymd).toBe("2026-12-18");
    expect(groups[0].events.map((e) => e.id)).toEqual(["ad", "eight", "nine"]);
    const excluded = groupAgendaByLocalDay([nine, allDay, eight], new Set(["eight", "nine"]));
    expect(excluded).toHaveLength(1);
    expect(excluded[0].events.map((e) => e.id)).toEqual(["ad"]);
    expect(groupAgendaByLocalDay([nine, allDay, eight], new Set(["ad", "eight", "nine"]))).toEqual([]);
  });

  it("groups timed events spanning midnight into both local days", () => {
    const overnight = ev({
      id: "night",
      start: new Date(2026, 11, 18, 23, 30, 0, 0).toISOString(),
      end: new Date(2026, 11, 19, 0, 30, 0, 0).toISOString(),
    });
    const groups = groupAgendaByLocalDay([overnight]);
    expect(groups.map((g) => g.ymd)).toEqual(["2026-12-18", "2026-12-19"]);
    for (const g of groups) {
      expect(g.events.map((e) => e.id)).toEqual(["night"]);
      expect(g.date.getHours()).toBe(0);
    }
  });

  it("expands multi-day all-day spans across covered days", () => {
    const span = ev({
      id: "span", start: "2026-12-18T00:00:00+00:00", end: "2026-12-21T00:00:00+00:00", allDay: true,
    });
    expect(groupAgendaByLocalDay([span]).map((g) => g.ymd)).toEqual([
      "2026-12-18", "2026-12-19", "2026-12-20",
    ]);
  });

  it("findTodayOrUpcomingGroupYmd picks today, nearest future, or last past day", () => {
    const mk = (ymd: string) => ({ ymd, date: parseYmdLocal(ymd), events: [] });
    expect(findTodayOrUpcomingGroupYmd([], NOW)).toBeNull();
    expect(findTodayOrUpcomingGroupYmd([mk("2026-12-17"), mk("2026-12-18"), mk("2026-12-20")], NOW)).toBe("2026-12-18");
    expect(findTodayOrUpcomingGroupYmd([mk("2026-12-19"), mk("2026-12-20")], NOW)).toBe("2026-12-19");
    expect(findTodayOrUpcomingGroupYmd([mk("2026-12-15"), mk("2026-12-16")], NOW)).toBe("2026-12-16");
  });
});

describe("popover countdown and day headers", () => {
  it("formatCountdown renders compact h/m/s strings clamped at zero", () => {
    expect(formatCountdown(NOW + (3600 + 5 * 60 + 9) * 1000, NOW)).toBe("1h 5m");
    expect(formatCountdown(NOW + 303 * 1000, NOW)).toBe("5m 03s");
    expect(formatCountdown(NOW + 45 * 1000, NOW)).toBe("45s");
    expect(formatCountdown(NOW - 10_000, NOW)).toBe("0s");
    expect(formatCountdown(NOW + (3600 + 5 * 60) * 1000, NOW, { h: "ч", m: "мин", s: "с" })).toBe("1ч 5мин");
  });

  it("dayHeaderKind classifies today/tomorrow/yesterday across month boundaries", () => {
    expect(dayHeaderKind("2026-12-18", "2026-12-18")).toBe("today");
    expect(dayHeaderKind("2026-12-19", "2026-12-18")).toBe("tomorrow");
    expect(dayHeaderKind("2026-12-17", "2026-12-18")).toBe("yesterday");
    expect(dayHeaderKind("2026-12-25", "2026-12-18")).toBe("other");
    expect(dayHeaderKind("2027-01-01", "2026-12-31")).toBe("tomorrow");
    expect(dayHeaderKind("2026-12-30", "2026-12-31")).toBe("yesterday");
  });
});

describe("popover quick-add ranges and calendar targets", () => {
  it("buildQuickAddRange builds timed ISO windows and rolls 00:00 end to next day", () => {
    const range = buildQuickAddRange({
      mode: "time", startDate: "2026-12-18", endDate: "2026-12-18", startTime: "09:00", endTime: "10:30",
    });
    expect(range).toEqual({
      startAt: new Date(2026, 11, 18, 9, 0, 0, 0).toISOString(),
      endAt: new Date(2026, 11, 18, 10, 30, 0, 0).toISOString(),
    });
    const acrossMidnight = buildQuickAddRange({
      mode: "time", startDate: "2026-12-18", endDate: "2026-12-18", startTime: "22:30", endTime: "00:00",
    });
    expect(acrossMidnight).toEqual({
      startAt: new Date(2026, 11, 18, 22, 30, 0, 0).toISOString(),
      endAt: new Date(2026, 11, 19, 0, 0, 0, 0).toISOString(),
    });
    const midnightToMidnight = buildQuickAddRange({
      mode: "time", startDate: "2026-12-18", endDate: "2026-12-18", startTime: "00:00", endTime: "00:00",
    });
    expect(midnightToMidnight).toBeNull();
    expect(buildQuickAddRange({
      mode: "time", startDate: "2026-12-18", endDate: "2026-12-18", startTime: "10:00", endTime: "09:00",
    })).toBeNull();
    expect(buildQuickAddRange({
      mode: "time", startDate: "12/18/2026", endDate: "", startTime: "09:00", endTime: "10:00",
    })).toBeNull();
    expect(buildQuickAddRange({
      mode: "time", startDate: "2026-12-18", endDate: "", startTime: "9:00", endTime: "10:00",
    })).toBeNull();
  });

  it("buildQuickAddRange builds all-day UTC date windows and rejects task mode", () => {
    expect(buildQuickAddRange({
      mode: "all_day", startDate: "2026-12-18", endDate: "2026-12-19", startTime: "", endTime: "",
    })).toEqual({ startAt: "2026-12-18T00:00:00.000Z", endAt: "2026-12-20T00:00:00.000Z" });
    // missing or earlier end date falls back to a single day
    expect(buildQuickAddRange({
      mode: "all_day", startDate: "2026-12-18", endDate: "", startTime: "", endTime: "",
    })).toEqual({ startAt: "2026-12-18T00:00:00.000Z", endAt: "2026-12-19T00:00:00.000Z" });
    expect(buildQuickAddRange({
      mode: "all_day", startDate: "2026-12-18", endDate: "2026-12-17", startTime: "", endTime: "",
    })).toEqual({ startAt: "2026-12-18T00:00:00.000Z", endAt: "2026-12-19T00:00:00.000Z" });
    expect(buildQuickAddRange({
      mode: "all_day", startDate: "", endDate: "", startTime: "", endTime: "",
    })).toBeNull();
    expect(buildQuickAddRange({
      mode: "task", startDate: "2026-12-18", endDate: "2026-12-18", startTime: "09:00", endTime: "10:00",
    })).toBeNull();
  });

  it("defaultQuickAddRange picks the next full hour and handles the year rollover", () => {
    expect(defaultQuickAddRange(new Date(2026, 11, 18, 10, 15))).toEqual({
      startDate: "2026-12-18", endDate: "2026-12-18", startTime: "11:00", endTime: "12:00",
    });
    expect(defaultQuickAddRange(new Date(2026, 11, 31, 23, 20))).toEqual({
      startDate: "2027-01-01", endDate: "2027-01-01", startTime: "00:00", endTime: "01:00",
    });
  });

  it("filters calendars by account and picks the primary target calendar", () => {
    const calendars: PopoverCalendar[] = [
      { id: "c2", account: "a2", summary: "Personal", primary: true },
      { id: "c1", account: "a1", summary: "Work", selected: true },
      { id: "c3", account: "a1", summary: "Family", primary: true, selected: true },
    ];
    expect(calendarsForAccount(calendars, "a1").map((c) => c.id)).toEqual(["c1", "c3"]);
    expect(calendarsForAccount(calendars, null).map((c) => c.id)).toEqual(["c2", "c1", "c3"]);
    expect(calendarsForAccount(calendars, "zz")).toEqual([]);
    expect(pickDefaultCalendarId(calendars, "a1")).toBe("c3");
    expect(pickDefaultCalendarId(calendars, "a2")).toBe("c2");
    expect(pickDefaultCalendarId(calendars, null)).toBe("c2");
    expect(pickDefaultCalendarId([], "a1")).toBe("");
  });
});
