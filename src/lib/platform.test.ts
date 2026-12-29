import { describe, expect, it } from 'vitest';
import { inferPlatformLabel } from './locales/helpers';

describe('inferPlatformLabel', () => {
  it('maps known meeting providers dynamically', () => {
    expect(inferPlatformLabel('https://meet.google.com/abc-defg-hij', 'meet')).toBe('Join Meet');
    expect(inferPlatformLabel('https://teams.microsoft.com/l/meetup-join/123', 'teams')).toBe(
      'Join Teams',
    );
    expect(inferPlatformLabel('https://us02web.zoom.us/j/12345', 'zoom')).toBe('Join Zoom');
    expect(inferPlatformLabel('https://discord.gg/invite', 'discord')).toBe('Join Discord');
    expect(inferPlatformLabel('https://meet.jit.si/myroom', 'jitsi')).toBe('Join Jitsi');
    expect(inferPlatformLabel('https://company.webex.com/meet/room', 'webex')).toBe('Join Webex');
  });

  it('infers capitalized domain stem for other URLs and falls back cleanly', () => {
    expect(inferPlatformLabel('https://room.daily.co/standup', 'other')).toBe('Join Daily');
    expect(inferPlatformLabel('https://localhost:3000/call', 'other')).toBe('Join Meeting');
    expect(inferPlatformLabel(null, null)).toBe('Join Meeting');
  });
});
