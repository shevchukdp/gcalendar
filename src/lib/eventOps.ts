import type { EventInstance } from './types';

/** Start instant identifying which occurrence a series action targets. */
export function eventOccurrenceStart(
  ev: Pick<EventInstance, 'startAt' | 'originalStartTime'>,
): string {
  return ev.originalStartTime ?? ev.startAt;
}
