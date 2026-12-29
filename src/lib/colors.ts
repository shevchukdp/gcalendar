export interface GoogleColorTokens {
  bg: string;
  text: string;
  mutedText: string;
  border: string;
  solidBg: string;
  solidText: string;
}

export type GoogleColorKey =
  | 'lavender'
  | 'sage'
  | 'grape'
  | 'flamingo'
  | 'banana'
  | 'tangerine'
  | 'peacock'
  | 'graphite'
  | 'blueberry'
  | 'basil'
  | 'tomato'
  | 'cocoa'
  | 'pumpkin'
  | 'mango'
  | 'eucalyptus'
  | 'pistachio'
  | 'avocado'
  | 'citron'
  | 'cobalt'
  | 'wisteria'
  | 'birch'
  | 'radicchio'
  | 'cherryBlossom'
  | 'amethyst';

export interface GoogleCalendarColor {
  id: string;
  key: GoogleColorKey;
  nameId: string;
  nameEn: string;
  hex: string;
  light: GoogleColorTokens;
  dark: GoogleColorTokens;
}

/**
 * Official 11 Google Calendar event colors (IDs 1..11) with WCAG AA accessible
 * Light & Dark foreground/surface pairs.
 */
export const GOOGLE_EVENT_COLORS: readonly GoogleCalendarColor[] = [
  {
    id: '1',
    key: 'lavender',
    nameId: 'Lavender',
    nameEn: 'Lavender',
    hex: '#7986CB',
    light: {
      bg: '#E8EAF6',
      text: '#1A237E',
      mutedText: '#283593',
      border: '#9FA8DA',
      solidBg: '#5C6BC0',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#262B47',
      text: '#DCE1FF',
      mutedText: '#BAC3FF',
      border: '#5C6BC0',
      solidBg: '#7986CB',
      solidText: '#0E122B',
    },
  },
  {
    id: '2',
    key: 'sage',
    nameId: 'Sage',
    nameEn: 'Sage',
    hex: '#33B679',
    light: {
      bg: '#E2F5EC',
      text: '#084C2E',
      mutedText: '#0D623D',
      border: '#7AD3A8',
      solidBg: '#1E8E5A',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#163829',
      text: '#C8F7DF',
      mutedText: '#9FE6C3',
      border: '#33B679',
      solidBg: '#33B679',
      solidText: '#052416',
    },
  },
  {
    id: '3',
    key: 'grape',
    nameId: 'Anggur',
    nameEn: 'Grape',
    hex: '#8E24AA',
    light: {
      bg: '#F3E5F5',
      text: '#4A0D5C',
      mutedText: '#6A1B9A',
      border: '#CE93D8',
      solidBg: '#8E24AA',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#3A1845',
      text: '#F5D6FF',
      mutedText: '#E2A9F5',
      border: '#AB47BC',
      solidBg: '#BA68C8',
      solidText: '#1F0726',
    },
  },
  {
    id: '4',
    key: 'flamingo',
    nameId: 'Flamingo',
    nameEn: 'Flamingo',
    hex: '#E67C73',
    light: {
      bg: '#FCEAE8',
      text: '#6E1E17',
      mutedText: '#8E2920',
      border: '#F0A8A1',
      solidBg: '#C64A3F',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#44201D',
      text: '#FFDAD6',
      mutedText: '#F5B5AE',
      border: '#E67C73',
      solidBg: '#E67C73',
      solidText: '#2B0B08',
    },
  },
  {
    id: '5',
    key: 'banana',
    nameId: 'Pisang',
    nameEn: 'Banana',
    hex: '#F6BF26',
    light: {
      bg: '#FEF6D8',
      text: '#523B00',
      mutedText: '#6B4E00',
      border: '#E5BA39',
      solidBg: '#D39900',
      solidText: '#1F1700',
    },
    dark: {
      bg: '#3D310D',
      text: '#FFEFA8',
      mutedText: '#F8DA78',
      border: '#F6BF26',
      solidBg: '#F6BF26',
      solidText: '#211800',
    },
  },
  {
    id: '6',
    key: 'tangerine',
    nameId: 'Jeruk',
    nameEn: 'Tangerine',
    hex: '#F4511E',
    light: {
      bg: '#FDEBE5',
      text: '#6D1D06',
      mutedText: '#91290A',
      border: '#F79D80',
      solidBg: '#C83A0E',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#471E12',
      text: '#FFDBD0',
      mutedText: '#FFB49C',
      border: '#F4511E',
      solidBg: '#FF7043',
      solidText: '#2B0B02',
    },
  },
  {
    id: '7',
    key: 'peacock',
    nameId: 'Merak',
    nameEn: 'Peacock',
    hex: '#039BE5',
    light: {
      bg: '#E1F5FE',
      text: '#004369',
      mutedText: '#01579B',
      border: '#66C7F4',
      solidBg: '#0277BD',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#0D3349',
      text: '#C8ECFF',
      mutedText: '#90D7FC',
      border: '#29B6F6',
      solidBg: '#29B6F6',
      solidText: '#031F30',
    },
  },
  {
    id: '8',
    key: 'graphite',
    nameId: 'Grafit',
    nameEn: 'Graphite',
    hex: '#616161',
    light: {
      bg: '#EFEFEF',
      text: '#212121',
      mutedText: '#424242',
      border: '#BDBDBD',
      solidBg: '#616161',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#313234',
      text: '#EDEDED',
      mutedText: '#C7C7C7',
      border: '#757575',
      solidBg: '#9E9E9E',
      solidText: '#141414',
    },
  },
  {
    id: '9',
    key: 'blueberry',
    nameId: 'Bluberi',
    nameEn: 'Blueberry',
    hex: '#3F51B5',
    light: {
      bg: '#E6E9FA',
      text: '#162061',
      mutedText: '#233185',
      border: '#8C9AE0',
      solidBg: '#3949AB',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#1E254B',
      text: '#DAE0FF',
      mutedText: '#B2BFFF',
      border: '#5C6BC0',
      solidBg: '#7986CB',
      solidText: '#0B102E',
    },
  },
  {
    id: '10',
    key: 'basil',
    nameId: 'Kemangi',
    nameEn: 'Basil',
    hex: '#0B8043',
    light: {
      bg: '#E3F3EA',
      text: '#054423',
      mutedText: '#085E31',
      border: '#6AC494',
      solidBg: '#0B8043',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#103622',
      text: '#C7F5DC',
      mutedText: '#91E2B7',
      border: '#2E9E63',
      solidBg: '#34A86B',
      solidText: '#032010',
    },
  },
  {
    id: '11',
    key: 'tomato',
    nameId: 'Tomat',
    nameEn: 'Tomato',
    hex: '#D50000',
    light: {
      bg: '#FCE4E4',
      text: '#6E0000',
      mutedText: '#960A0A',
      border: '#EC8D8D',
      solidBg: '#C62828',
      solidText: '#FFFFFF',
    },
    dark: {
      bg: '#461515',
      text: '#FFD9D9',
      mutedText: '#FFADAD',
      border: '#E53935',
      solidBg: '#EF5350',
      solidText: '#260303',
    },
  },
] as const;

type Rgb = [number, number, number];

const EVENT_COLOR_BY_ID = new Map<string, GoogleCalendarColor>(
  GOOGLE_EVENT_COLORS.map((c) => [c.id, c]),
);

const EVENT_COLOR_BY_HEX = new Map<string, GoogleCalendarColor>(
  GOOGLE_EVENT_COLORS.map((c) => [c.hex.toUpperCase(), c]),
);

function parseHexRgb(hex: string): Rgb | null {
  const clean = hex.trim().replace(/^#/, '');
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ];
}

function rgbToHex(r: number, g: number, b: number): string {
  const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  return (
    '#' +
    [clamp(r), clamp(g), clamp(b)]
      .map((v) => v.toString(16).padStart(2, '0'))
      .join('')
      .toUpperCase()
  );
}

function relativeLuminance(r: number, g: number, b: number): number {
  const srgb = [r, g, b].map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * srgb[0] + 0.7152 * srgb[1] + 0.0722 * srgb[2];
}

function contrastRatioRgb(a: Rgb, b: Rgb): number {
  const la = relativeLuminance(a[0], a[1], a[2]);
  const lb = relativeLuminance(b[0], b[1], b[2]);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** Computes WCAG contrast ratio between two `#RRGGBB` hex colors. */
export function contrastRatio(hexA: string, hexB: string): number {
  const a = parseHexRgb(hexA) ?? [0, 0, 0];
  const b = parseHexRgb(hexB) ?? [255, 255, 255];
  return contrastRatioRgb(a, b);
}

/** Picks light or dark foreground text color with highest WCAG contrast against `bgHex`. */
export function getContrastForeground(
  bgHex: string,
  lightHex = '#FFFFFF',
  darkHex = '#111111',
): string {
  return contrastRatio(bgHex, lightHex) >= contrastRatio(bgHex, darkHex) ? lightHex : darkHex;
}

function mixRgb(a: Rgb, b: Rgb, t: number): Rgb {
  return [
    a[0] + (b[0] - a[0]) * t,
    a[1] + (b[1] - a[1]) * t,
    a[2] + (b[2] - a[2]) * t,
  ];
}

function mixUntilContrast(base: Rgb, target: Rgb, against: Rgb, minRatio: number): Rgb {
  if (contrastRatioRgb(base, against) >= minRatio) return base;
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 14; i++) {
    const mid = (lo + hi) / 2;
    if (contrastRatioRgb(mixRgb(base, target, mid), against) >= minRatio) {
      hi = mid;
    } else {
      lo = mid;
    }
  }
  return mixRgb(base, target, hi);
}

function buildAccessibleTokens(rgb: Rgb, isDark: boolean): GoogleColorTokens {
  const white: Rgb = [255, 255, 255];
  const black: Rgb = [0, 0, 0];
  const lum = relativeLuminance(rgb[0], rgb[1], rgb[2]);

  if (isDark) {
    const bgRgb = mixRgb([30, 31, 32], rgb, 0.24);
    const borderRgb = mixUntilContrast(mixRgb(rgb, white, 0.16), white, [30, 31, 32], 2.2);
    const textRgb = mixUntilContrast(mixRgb(rgb, white, 0.65), white, bgRgb, 7.0);
    const mutedRgb = mixUntilContrast(mixRgb(rgb, white, 0.5), white, bgRgb, 4.8);
    let solidRgb = lum < 0.14 ? mixRgb(rgb, white, 0.25) : rgb;
    const darkFg: Rgb = [20, 20, 20];
    const whiteContrast = contrastRatioRgb(solidRgb, white);
    const darkContrast = contrastRatioRgb(solidRgb, darkFg);
    const useDarkFg = darkContrast >= whiteContrast;
    if (Math.max(whiteContrast, darkContrast) < 4.6) {
      solidRgb = useDarkFg
        ? mixUntilContrast(solidRgb, white, darkFg, 4.6)
        : mixUntilContrast(solidRgb, black, white, 4.6);
    }
    return {
      bg: rgbToHex(...bgRgb),
      text: rgbToHex(...textRgb),
      mutedText: rgbToHex(...mutedRgb),
      border: rgbToHex(...borderRgb),
      solidBg: rgbToHex(...solidRgb),
      solidText: useDarkFg ? '#141414' : '#FFFFFF',
    };
  }

  const bgRgb = mixRgb(white, rgb, 0.16);
  const rawBorderRgb = mixRgb(white, rgb, 0.52);
  const borderRgb =
    contrastRatioRgb(rawBorderRgb, white) < 1.8
      ? mixUntilContrast(rawBorderRgb, black, white, 1.8)
      : rawBorderRgb;
  const textRgb = mixUntilContrast(mixRgb(rgb, black, 0.48), black, bgRgb, 7.0);
  const mutedRgb = mixUntilContrast(mixRgb(rgb, black, 0.36), black, bgRgb, 4.8);

  let solidRgb = lum > 0.42 ? mixRgb(rgb, black, 0.24) : rgb;
  const darkFg: Rgb = [31, 31, 31];
  const whiteContrast = contrastRatioRgb(solidRgb, white);
  const darkContrast = contrastRatioRgb(solidRgb, darkFg);
  const useDarkFg = darkContrast >= whiteContrast;
  if (Math.max(whiteContrast, darkContrast) < 4.6) {
    solidRgb = useDarkFg
      ? mixUntilContrast(solidRgb, white, darkFg, 4.6)
      : mixUntilContrast(solidRgb, black, white, 4.6);
  }

  return {
    bg: rgbToHex(...bgRgb),
    text: rgbToHex(...textRgb),
    mutedText: rgbToHex(...mutedRgb),
    border: rgbToHex(...borderRgb),
    solidBg: rgbToHex(...solidRgb),
    solidText: useDarkFg ? '#1F1F1F' : '#FFFFFF',
  };
}

function makeCalendarColor(
  id: string,
  key: GoogleColorKey,
  nameEn: string,
  nameId: string,
  hex: string,
): GoogleCalendarColor {
  const rgb = parseHexRgb(hex) ?? [73, 134, 231];
  return {
    id,
    key,
    nameId,
    nameEn,
    hex: hex.toUpperCase(),
    light: buildAccessibleTokens(rgb, false),
    dark: buildAccessibleTokens(rgb, true),
  };
}

/**
 * Official 24 Google Calendar `calendarList` colors (IDs "1".."24") with
 * WCAG AA accessible Light & Dark foreground/surface tokens.
 */
export const GOOGLE_CALENDAR_COLORS: readonly GoogleCalendarColor[] = [
  makeCalendarColor('1', 'cocoa', 'Cocoa', 'Kakao', '#AC725E'),
  makeCalendarColor('2', 'flamingo', 'Flamingo', 'Flamingo', '#D06B64'),
  makeCalendarColor('3', 'tomato', 'Tomato', 'Tomat', '#F83A22'),
  makeCalendarColor('4', 'tangerine', 'Tangerine', 'Mandarin', '#FA573C'),
  makeCalendarColor('5', 'pumpkin', 'Pumpkin', 'Labu', '#FF7537'),
  makeCalendarColor('6', 'mango', 'Mango', 'Mangga', '#FFAD46'),
  makeCalendarColor('7', 'eucalyptus', 'Eucalyptus', 'Eukaliptus', '#42D692'),
  makeCalendarColor('8', 'basil', 'Basil', 'Kemangi', '#16A765'),
  makeCalendarColor('9', 'pistachio', 'Pistachio', 'Pistasio', '#7BD148'),
  makeCalendarColor('10', 'avocado', 'Avocado', 'Alpukat', '#B3DC6C'),
  makeCalendarColor('11', 'citron', 'Citron', 'Sitrun', '#FBE983'),
  makeCalendarColor('12', 'banana', 'Banana', 'Pisang', '#FAD165'),
  makeCalendarColor('13', 'sage', 'Sage', 'Sage', '#92E1C0'),
  makeCalendarColor('14', 'peacock', 'Peacock', 'Merak', '#9FE1E7'),
  makeCalendarColor('15', 'cobalt', 'Cobalt', 'Kobalt', '#9FC6E7'),
  makeCalendarColor('16', 'blueberry', 'Blueberry', 'Bluberi', '#4986E7'),
  makeCalendarColor('17', 'lavender', 'Lavender', 'Lavender', '#9A9CFF'),
  makeCalendarColor('18', 'wisteria', 'Wisteria', 'Wisteria', '#B99AFF'),
  makeCalendarColor('19', 'graphite', 'Graphite', 'Grafit', '#C2C2C2'),
  makeCalendarColor('20', 'birch', 'Birch', 'Birch', '#CABDBF'),
  makeCalendarColor('21', 'radicchio', 'Radicchio', 'Radikio', '#CCA6AC'),
  makeCalendarColor('22', 'cherryBlossom', 'Cherry Blossom', 'Sakura', '#F691B2'),
  makeCalendarColor('23', 'grape', 'Grape', 'Anggur', '#CD74E6'),
  makeCalendarColor('24', 'amethyst', 'Amethyst', 'Kecubung', '#A47AE2'),
] as const;

const CALENDAR_COLOR_BY_ID = new Map<string, GoogleCalendarColor>(
  GOOGLE_CALENDAR_COLORS.map((c) => [c.id, c]),
);

const CALENDAR_COLOR_BY_HEX = new Map<string, GoogleCalendarColor>(
  GOOGLE_CALENDAR_COLORS.map((c) => [c.hex.toUpperCase(), c]),
);

export function getGoogleColorById(colorId: string | null | undefined): GoogleCalendarColor | null {
  if (!colorId) return null;
  return EVENT_COLOR_BY_ID.get(colorId) ?? null;
}

export function getGoogleCalendarColorById(
  colorId: string | null | undefined,
): GoogleCalendarColor | null {
  if (!colorId) return null;
  return CALENDAR_COLOR_BY_ID.get(colorId) ?? null;
}

function resolvePaletteFromMaps(
  colorId: string | null | undefined,
  fallbackHex: string | null | undefined,
  isDark: boolean,
  byIdMap: Map<string, GoogleCalendarColor>,
  byHexMap: Map<string, GoogleCalendarColor>,
  defaultHex: string,
  defaultRgb: Rgb,
): GoogleColorTokens {
  const byId = colorId ? byIdMap.get(colorId) : undefined;
  if (byId) return isDark ? byId.dark : byId.light;

  const normalized = (fallbackHex ?? defaultHex).trim().toUpperCase();
  const byHex = byHexMap.get(normalized);
  if (byHex) return isDark ? byHex.dark : byHex.light;

  const rgb = parseHexRgb(normalized) ?? defaultRgb;
  return buildAccessibleTokens(rgb, isDark);
}

/**
 * Resolves WCAG AA color tokens for any Google event colorId ("1".."11") or arbitrary event hex.
 */
export function resolveEventPalette(
  colorId: string | null | undefined,
  fallbackHex: string | null | undefined,
  isDark: boolean,
): GoogleColorTokens {
  return resolvePaletteFromMaps(
    colorId,
    fallbackHex,
    isDark,
    EVENT_COLOR_BY_ID,
    EVENT_COLOR_BY_HEX,
    '#1A73E8',
    [26, 115, 232],
  );
}

/**
 * Resolves WCAG AA color tokens for any Google calendar colorId ("1".."24") or arbitrary calendar hex.
 */
export function resolveCalendarPalette(
  colorId: string | null | undefined,
  fallbackHex: string | null | undefined,
  isDark: boolean,
): GoogleColorTokens {
  return resolvePaletteFromMaps(
    colorId,
    fallbackHex,
    isDark,
    CALENDAR_COLOR_BY_ID,
    CALENDAR_COLOR_BY_HEX,
    '#4986E7',
    [73, 134, 231],
  );
}
