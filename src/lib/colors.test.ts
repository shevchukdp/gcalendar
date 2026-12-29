import { describe, expect, it } from 'vitest';
import {
  GOOGLE_CALENDAR_COLORS,
  GOOGLE_EVENT_COLORS,
  contrastRatio,
  getContrastForeground,
  getGoogleCalendarColorById,
  getGoogleColorById,
  resolveCalendarPalette,
  resolveEventPalette,
} from './colors';

describe('Google Calendar & Event color palettes', () => {
  it('defines all 24 official Google Calendar colors "1".."24" with exact hex codes', () => {
    expect(GOOGLE_CALENDAR_COLORS).toHaveLength(24);
    expect(GOOGLE_CALENDAR_COLORS.map((c) => c.id)).toEqual(
      Array.from({ length: 24 }, (_, i) => String(i + 1)),
    );

    expect(getGoogleCalendarColorById('1')?.hex).toBe('#AC725E');
    expect(getGoogleCalendarColorById('8')?.hex).toBe('#16A765');
    expect(getGoogleCalendarColorById('16')?.hex).toBe('#4986E7');
    expect(getGoogleCalendarColorById('24')?.hex).toBe('#A47AE2');
    expect(getGoogleCalendarColorById('25')).toBeNull();
    expect(getGoogleCalendarColorById(null)).toBeNull();
  });

  it('distinguishes incompatible calendar colorId vs event colorId namespaces', () => {
    // Event colorId "1" is Lavender #7986CB; Calendar colorId "1" is Cocoa #AC725E
    expect(getGoogleColorById('1')?.hex).toBe('#7986CB');
    expect(getGoogleCalendarColorById('1')?.hex).toBe('#AC725E');

    const eventPal = resolveEventPalette('1', undefined, false);
    const calPal = resolveCalendarPalette('1', undefined, false);
    expect(eventPal.solidBg).not.toBe(calPal.solidBg);

    // Event colorId "9" is Blueberry #3F51B5; Calendar colorId "9" is Pistachio #7BD148
    expect(getGoogleColorById('9')?.hex).toBe('#3F51B5');
    expect(getGoogleCalendarColorById('9')?.hex).toBe('#7BD148');

    // Calendar colorId "16" is Blueberry #4986E7 (absent from 1..11 event namespace)
    expect(getGoogleColorById('16')).toBeNull();
    expect(getGoogleCalendarColorById('16')?.hex).toBe('#4986E7');
  });

  it('maintains WCAG AA contrast (>= 4.5:1) across all 24 calendar colors in light & dark mode', () => {
    for (const color of GOOGLE_CALENDAR_COLORS) {
      for (const isDark of [false, true]) {
        const pal = resolveCalendarPalette(color.id, undefined, isDark);
        expect(contrastRatio(pal.text, pal.bg)).toBeGreaterThanOrEqual(4.5);
        expect(contrastRatio(pal.mutedText, pal.bg)).toBeGreaterThanOrEqual(4.5);
        expect(contrastRatio(pal.solidText, pal.solidBg)).toBeGreaterThanOrEqual(4.5);
      }
      const fg = getContrastForeground(color.hex, '#FFFFFF', '#111111');
      expect(contrastRatio(fg, color.hex)).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('keeps event color palettes accessible and falls back cleanly for custom hexes', () => {
    for (const color of GOOGLE_EVENT_COLORS) {
      for (const isDark of [false, true]) {
        const pal = resolveEventPalette(color.id, undefined, isDark);
        expect(contrastRatio(pal.text, pal.bg)).toBeGreaterThanOrEqual(4.5);
        expect(contrastRatio(pal.mutedText, pal.bg)).toBeGreaterThanOrEqual(4.5);
        expect(contrastRatio(pal.solidText, pal.solidBg)).toBeGreaterThanOrEqual(3.5);
      }
    }

    const customLight = resolveCalendarPalette(null, '#224488', false);
    const customDark = resolveCalendarPalette(undefined, '#224488', true);
    expect(contrastRatio(customLight.text, customLight.bg)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(customLight.solidText, customLight.solidBg)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(customDark.text, customDark.bg)).toBeGreaterThanOrEqual(4.5);
    expect(contrastRatio(customDark.solidText, customDark.solidBg)).toBeGreaterThanOrEqual(4.5);

    // Invalid hex falls back safely to default calendar palette
    const invalid = resolveCalendarPalette(null, 'not-a-hex', false);
    expect(invalid.solidBg).toMatch(/^#[0-9A-F]{6}$/);
  });
});
