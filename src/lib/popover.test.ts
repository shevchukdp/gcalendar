import { describe, expect, it } from 'vitest';
import {
  computeSpotlightEvents,
  filterUpcomingPopoverEvents,
  findTodayOrUpcomingGroupYmd,
  getFirstReminderAtMs,
  groupAgendaByLocalDay,
  isSpotlightActive,
  resolvePopoverPrimaryAction,
} from './popover';
import type { EventInstance } from './types';

function makeEvent(
  partial: Partial<EventInstance> & Pick<EventInstance, 'eventId' | 'startAt' | 'endAt'>,
): EventInstance {
  return {
    instanceKey: partial.instanceKey ?? `${partial.eventId}::${partial.startAt}`,
    eventId: partial.eventId,
    masterEventId: null,
    calendarId: partial.calendarId ?? 'cal_1',
    summary: partial.summary ?? partial.eventId,
    description: partial.description ?? '',
    location: partial.location ?? '',
    startAt: partial.startAt,
    endAt: partial.endAt,
    startTz: 'Asia/Jakarta',
    endTz: 'Asia/Jakarta',
    isAllDay: partial.isAllDay ?? false,
    colorId: null,
    effectiveColorHex: '#4986E7',
    status: partial.status ?? 'confirmed',
    visibility: 'default',
    transparency: 'opaque',
    rrule: null,
    isRecurring: false,
    isException: false,
    originalStartTime: null,
    useDefaultReminders: true,
    remindersOverrides: [],
    effectiveReminders: partial.effectiveReminders ?? [],
    organizerEmail: null,
    organizerDisplayName: null,
    isOrganizer: true,
    guestsCanModify: false,
    canEditSchedule: true,
    selfRsvp: partial.selfRsvp ?? 'accepted',
    attendees: [],
    meetingUrl: partial.meetingUrl ?? null,
    meetingProvider: partial.meetingProvider ?? null,
    pendingMeet: false,
    pendingSendUpdates: null,
    provenance: 'local',
    updatedAt: '2026-12-06T00:00:00Z',
  };
}

function localMs(year: number, monthIdx: number, day: number, hour: number, minute = 0): number {
  return new Date(year, monthIdx, day, hour, minute, 0, 0).getTime();
}

function localIso(year: number, monthIdx: number, day: number, hour: number, minute = 0): string {
  return new Date(year, monthIdx, day, hour, minute, 0, 0).toISOString();
}

describe('getFirstReminderAtMs & isSpotlightActive', () => {
  it('activates only once the earliest reminder fires or while the event is running', () => {
    const ev = makeEvent({
      eventId: 'meeting',
      startAt: localIso(2026, 11, 6, 15, 0),
      endAt: localIso(2026, 11, 6, 16, 0),
      effectiveReminders: [
        { method: 'popup', minutes: 10 },
        { method: 'popup', minutes: 30 },
      ],
    });

    expect(getFirstReminderAtMs(ev)).toBe(localMs(2026, 11, 6, 14, 30));
    expect(isSpotlightActive(ev, localMs(2026, 11, 6, 14, 29))).toBe(false);
    expect(isSpotlightActive(ev, localMs(2026, 11, 6, 14, 30))).toBe(true);
    expect(isSpotlightActive(ev, localMs(2026, 11, 6, 15, 30))).toBe(true);
    expect(isSpotlightActive(ev, localMs(2026, 11, 6, 16, 0))).toBe(false);
  });

  it('activates a running event even when it has zero reminders', () => {
    const silent = makeEvent({
      eventId: 'silent',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 15, 0),
      effectiveReminders: [],
    });

    expect(getFirstReminderAtMs(silent)).toBeNull();
    expect(isSpotlightActive(silent, localMs(2026, 11, 6, 11, 59))).toBe(false);
    expect(isSpotlightActive(silent, localMs(2026, 11, 6, 12, 0))).toBe(true);
    expect(isSpotlightActive(silent, localMs(2026, 11, 6, 13, 43))).toBe(true);
  });

  it('keeps tomorrow events with early reminders out of Spotlight while still activating cross-midnight running events', () => {
    const now = localMs(2026, 11, 6, 15, 30);
    const tomorrowEarlyReminder = makeEvent({
      eventId: 'tomorrow-reminded',
      startAt: localIso(2026, 11, 7, 10, 0),
      endAt: localIso(2026, 11, 7, 12, 0),
      effectiveReminders: [{ method: 'popup', minutes: 1440 }],
    });
    const crossMidnightRunning = makeEvent({
      eventId: 'cross-midnight',
      startAt: localIso(2026, 11, 5, 23, 0),
      endAt: localIso(2026, 11, 6, 16, 0),
      effectiveReminders: [],
    });
    const todayReminded = makeEvent({
      eventId: 'today-reminded',
      startAt: localIso(2026, 11, 6, 19, 0),
      endAt: localIso(2026, 11, 6, 21, 0),
      effectiveReminders: [{ method: 'popup', minutes: 240 }],
    });

    expect(getFirstReminderAtMs(tomorrowEarlyReminder)).toBeLessThanOrEqual(now);
    expect(isSpotlightActive(tomorrowEarlyReminder, now)).toBe(false);
    expect(isSpotlightActive(crossMidnightRunning, now)).toBe(true);
    expect(isSpotlightActive(todayReminded, now)).toBe(true);

    expect(
      computeSpotlightEvents(
        [crossMidnightRunning, todayReminded, tomorrowEarlyReminder],
        now,
      ).map((ev) => ev.eventId),
    ).toEqual(['cross-midnight', 'today-reminded']);
  });
});

describe('computeSpotlightEvents', () => {
  it('returns empty array when no event is running and no reminder has fired yet', () => {
    const now = localMs(2026, 11, 6, 13, 43);
    const farFuture = makeEvent({
      eventId: 'far',
      startAt: localIso(2026, 11, 6, 19, 0),
      endAt: localIso(2026, 11, 6, 20, 0),
      effectiveReminders: [{ method: 'popup', minutes: 15 }],
    });
    const allDay = makeEvent({
      eventId: 'allday',
      startAt: '2026-12-06',
      endAt: '2026-12-07',
      isAllDay: true,
    });
    const ended = makeEvent({
      eventId: 'ended',
      startAt: localIso(2026, 11, 6, 8, 0),
      endAt: localIso(2026, 11, 6, 9, 0),
    });

    expect(computeSpotlightEvents([farFuture, allDay, ended], now)).toEqual([]);
  });

  it('never drops a running event when another non-overlapping event triggers its reminder', () => {
    const now = localMs(2026, 11, 6, 14, 50);
    const runningLong = makeEvent({
      eventId: 'running-long',
      startAt: localIso(2026, 11, 6, 8, 0),
      endAt: localIso(2026, 11, 6, 15, 0),
      effectiveReminders: [{ method: 'popup', minutes: 10 }],
    });
    const backToBackReminded = makeEvent({
      eventId: 'next-reminded',
      startAt: localIso(2026, 11, 6, 15, 0),
      endAt: localIso(2026, 11, 6, 16, 0),
      effectiveReminders: [{ method: 'popup', minutes: 15 }],
    });
    const laterNotReminded = makeEvent({
      eventId: 'later',
      startAt: localIso(2026, 11, 6, 19, 0),
      endAt: localIso(2026, 11, 6, 20, 0),
      effectiveReminders: [{ method: 'popup', minutes: 15 }],
    });

    const spotlight = computeSpotlightEvents(
      [laterNotReminded, backToBackReminded, runningLong],
      now,
    );
    expect(spotlight.map((e) => e.eventId)).toEqual(['running-long', 'next-reminded']);
  });

  it('orders focused event first, then running events, then reminder-triggered upcoming events', () => {
    const now = localMs(2026, 11, 6, 13, 45);
    const running = makeEvent({
      eventId: 'running',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 15, 0),
    });
    const reminded = makeEvent({
      eventId: 'reminded',
      startAt: localIso(2026, 11, 6, 14, 0),
      endAt: localIso(2026, 11, 6, 14, 30),
      effectiveReminders: [{ method: 'popup', minutes: 30 }],
    });
    const focused = makeEvent({
      eventId: 'focused',
      startAt: localIso(2026, 11, 6, 18, 0),
      endAt: localIso(2026, 11, 6, 19, 0),
    });

    const spotlight = computeSpotlightEvents([reminded, running, focused], now, focused);
    expect(spotlight.map((e) => e.eventId)).toEqual(['focused', 'running', 'reminded']);
  });
});

describe('resolvePopoverPrimaryAction', () => {
  it('resolves meeting URL, location URL, plain location, and fallback Go to Event', () => {
    const withMeet = makeEvent({
      eventId: 'm1',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 13, 0),
      meetingUrl: 'https://teams.microsoft.com/l/meetup-join/abc',
      meetingProvider: 'teams',
      location: 'Room 101',
    });
    expect(resolvePopoverPrimaryAction(withMeet)).toEqual({
      kind: 'meeting',
      label: 'Join Teams',
      url: 'https://teams.microsoft.com/l/meetup-join/abc',
    });

    const withLocationUrl = makeEvent({
      eventId: 'm2',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 13, 0),
      location: 'https://maps.google.com/?q=ITS',
    });
    expect(resolvePopoverPrimaryAction(withLocationUrl)).toEqual({
      kind: 'location_url',
      label: 'Go to https://maps.goog…',
      url: 'https://maps.google.com/?q=ITS',
    });

    const withPlainLocation = makeEvent({
      eventId: 'm3',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 13, 0),
      location: 'Ruang Rapat 2',
    });
    expect(resolvePopoverPrimaryAction(withPlainLocation)).toEqual({
      kind: 'location_open',
      label: 'Go to Ruang Rapat 2',
      url: null,
    });

    const plain = makeEvent({
      eventId: 'm4',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 13, 0),
    });
    expect(resolvePopoverPrimaryAction(plain, 'Buka Acara')).toEqual({
      kind: 'open',
      label: 'Buka Acara',
      url: null,
    });
  });
});

describe('filterUpcomingPopoverEvents, groupAgendaByLocalDay & findTodayOrUpcomingGroupYmd', () => {
  it('excludes spotlighted events cleanly and drops day groups that become empty', () => {
    const now = localMs(2026, 11, 6, 13, 43);
    const live = makeEvent({
      eventId: 'live',
      startAt: localIso(2026, 11, 6, 12, 0),
      endAt: localIso(2026, 11, 6, 15, 0),
    });
    const tomorrow = makeEvent({
      eventId: 'tomorrow',
      startAt: localIso(2026, 11, 7, 10, 0),
      endAt: localIso(2026, 11, 7, 11, 0),
    });
    const past = makeEvent({
      eventId: 'past',
      startAt: localIso(2026, 11, 5, 10, 0),
      endAt: localIso(2026, 11, 5, 11, 0),
    });

    const upcoming = filterUpcomingPopoverEvents([past, live, tomorrow], now);
    expect(upcoming.map((e) => e.eventId)).toEqual(['live', 'tomorrow']);

    const exclude = new Set([live.instanceKey]);
    const upcomingGroups = groupAgendaByLocalDay(upcoming, exclude);
    expect(upcomingGroups.map((g) => g.ymd)).toEqual(['2026-12-07']);

    const allGroups = groupAgendaByLocalDay([past, live, tomorrow], exclude);
    expect(allGroups.map((g) => g.ymd)).toEqual(['2026-12-05', '2026-12-07']);
    expect(findTodayOrUpcomingGroupYmd(allGroups, now)).toBe('2026-12-07');
  });

  it('groups past, all-day, multi-day, and timed events sorted cleanly by day and time', () => {
    const past = makeEvent({
      eventId: 'past',
      summary: 'Yesterday Retro',
      startAt: localIso(2026, 11, 5, 15, 0),
      endAt: localIso(2026, 11, 5, 16, 0),
    });
    const todayLate = makeEvent({
      eventId: 'today-late',
      summary: 'Design Review',
      startAt: localIso(2026, 11, 6, 14, 0),
      endAt: localIso(2026, 11, 6, 15, 0),
    });
    const todayEarly = makeEvent({
      eventId: 'today-early',
      summary: 'Standup',
      startAt: localIso(2026, 11, 6, 9, 0),
      endAt: localIso(2026, 11, 6, 9, 30),
    });
    const multiAllDay = makeEvent({
      eventId: 'allday-span',
      summary: 'Offsite',
      startAt: '2026-12-06',
      endAt: '2026-12-08',
      isAllDay: true,
    });
    const cancelled = makeEvent({
      eventId: 'cancelled',
      startAt: localIso(2026, 11, 6, 11, 0),
      endAt: localIso(2026, 11, 6, 12, 0),
      status: 'cancelled',
    });

    const groups = groupAgendaByLocalDay([todayLate, past, multiAllDay, cancelled, todayEarly]);
    expect(groups.map((g) => g.ymd)).toEqual(['2026-12-05', '2026-12-06', '2026-12-07']);
    expect(groups[0].events.map((e) => e.eventId)).toEqual(['past']);
    expect(groups[1].events.map((e) => e.eventId)).toEqual([
      'allday-span',
      'today-early',
      'today-late',
    ]);
    expect(groups[2].events.map((e) => e.eventId)).toEqual(['allday-span']);

    expect(findTodayOrUpcomingGroupYmd(groups, localMs(2026, 11, 6, 10, 0))).toBe('2026-12-06');
  });
});
