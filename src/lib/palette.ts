// WCAG-AA palette token generator — TypeScript mirror of crates/core/src/palette.rs
// This mirrors the Rust core's canonical lists and math for Svelte surfaces.
// The Rust core (gcalendar-core) is the authoritative implementation.

/**
 * Parses `#RRGGBB` (leading `#` optional, case-insensitive).
 * Returns [r, g, b] as 0-255 integers, or null on invalid input.
 */
export function parseHex(hex: string): [number, number, number] | null {
  const clean = hex.trim().replace(/^#/, '');
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ];
}

/**
 * WCAG relative luminance of an sRGB colour (channels 0..=255).
 * Standard 2.4-gamma / 0.03928-linearisation formula (WCAG 2.x).
 */
export function relativeLuminance(r: number, g: number, b: number): number {
  const lin = [r, g, b].map((v) => {
    const c = v / 255;
    return c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2];
}

/**
 * WCAG contrast ratio between two `#RRGGBB` colours (1.0 ..= 21.0).
 * Unparsable inputs fall back to black vs white (matching Tempora behavior).
 */
export function contrastRatio(a: string, b: string): number {
  const rgb = (hex: string, fallback: [number, number, number]) => {
    const parsed = parseHex(hex);
    return parsed ? [parsed[0], parsed[1], parsed[2]] : fallback;
  };
  const aRgb = rgb(a, [0, 0, 0]);
  const bRgb = rgb(b, [255, 255, 255]);
  const la = relativeLuminance(aRgb[0], aRgb[1], aRgb[2]);
  const lb = relativeLuminance(bRgb[0], bRgb[1], bRgb[2]);
  return (Math.max(la, lb) + 0.05) / (Math.min(la, lb) + 0.05);
}

/** Picks light or dark foreground with highest WCAG contrast against `bgHex`. */
export function getContrastForeground(
  bgHex: string,
  lightHex = '#FFFFFF',
  darkHex = '#111111'
): string {
  return contrastRatio(bgHex, lightHex) >= contrastRatio(bgHex, darkHex)
    ? lightHex
    : darkHex;
}

/** Linear mix in sRGB space, t ∈ [0,1] toward b. */
function mix(a: number[], b: number[], t: number): number[] {
  return [
    a[0] + (b[0] - a[0]) * t,
    a[1] + (b[1] - a[1]) * t,
    a[2] + (b[2] - a[2]) * t,
  ];
}

/** Binary search for smallest mix toward target reaching minRatio against against. */
function mixUntilContrast(
  base: number[],
  target: number[],
  against: number[],
  minRatio: number
): number[] {
  if (contrastRatio(rgbToHex(base), rgbToHex(against)) >= minRatio) return base;
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 14; i++) {
    const mid = (lo + hi) / 2;
    if (contrastRatio(rgbToHex(mix(base, target, mid)), rgbToHex(against)) >= minRatio) {
      hi = mid;
    } else {
      lo = mid;
    }
  }
  return mix(base, target, hi);
}

function rgbToHex(rgb: number[]): string {
  const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  return '#' + [clamp(rgb[0]), clamp(rgb[1]), clamp(rgb[2])]
    .map((v) => v.toString(16).padStart(2, '0'))
    .join('')
    .toUpperCase();
}

// ─── Contrast thresholds (pinned from tempora-design-copy.md D3) ────────────

/** Soft-fill (bg-tinted) text tier — ≥ 7.0 */
export const TEXT_SOFT_MIN_RATIO = 7.0;
/** Muted-text tier — ≥ 4.8 */
export const MUTED_MIN_RATIO = 4.8;
/** Solid-fill text tier — ≥ 4.6 */
export const SOLID_MIN_RATIO = 4.6;
/** Decorative border floor, light mode (vs #FFFFFF) — ≥ 1.8 */
export const BORDER_MIN_RATIO_LIGHT = 1.8;
/** Decorative border floor, dark mode (vs #1E1F20) — ≥ 2.2 */
export const BORDER_MIN_RATIO_DARK = 2.2;

// ─── Canonical colour lists (single source, mirrored from palette.rs) ───────

/**
 * The 11 Google Calendar event colours, gcalendar slot order 1..=11.
 * Matches `palette::EVENT_HEXES` in the Rust core.
 */
export const EVENT_HEXES: readonly string[] = [
  '#D50000', // 1 Tomato    (Tempora event colorId "11")
  '#E67C73', // 2 Flamingo  ("4")
  '#F4511E', // 3 Tangerine ("6")
  '#F6BF26', // 4 Banana    ("5")
  '#33B679', // 5 Sage      ("2")
  '#0B8043', // 6 Basil     ("10")
  '#039BE5', // 7 Peacock   ("7")
  '#3F51B5', // 8 Blueberry ("9")
  '#7986CB', // 9 Lavender  ("1")
  '#8E24AA', // 10 Grape    ("3")
  '#616161', // 11 Graphite ("8")
] as const;

/**
 * The 24 Google `calendarList` colours in Tempora colorId "1".."24" order.
 * Matches `palette::CALENDAR_HEXES` in the Rust core.
 */
export const CALENDAR_HEXES: readonly string[] = [
  '#AC725E',
  '#D06B64',
  '#F83A22',
  '#FA573C',
  '#FF7537',
  '#FFAD46',
  '#42D692',
  '#16A765',
  '#7BD148',
  '#B3DC6C',
  '#FBE983',
  '#FAD165',
  '#92E1C0',
  '#9FE1E7',
  '#9FC6E7',
  '#4986E7',
  '#9A9CFF',
  '#B99AFF',
  '#C2C2C2',
  '#CABDBF',
  '#CCA6AC',
  '#F691B2',
  '#CD74E6',
  '#A47AE2',
] as const;

/** Default base for unparsable hex input (Tempora's resolveEventPalette default). */
export const DEFAULT_BASE = '#1A73E8';

/** Derived WCAG-checked colour pair for one base colour, display mode and contrast tier. */
export interface WcagPair {
  /** Surface colour (soft tint, or the solid fill for the `solid-*` tier). */
  bg: string;
  /** Foreground guaranteed to meet the context tier's ratio against `bg`. */
  text: string;
  /** Decorative border token (weaker border rule, both tiers). */
  border: string;
  /** Solid-fill surface token (Tempora `solidBg`). */
  solid: string;
}

/**
 * Derives the WCAG-checked pair for `base` in `context`.
 *
 * Context grammar (case-insensitive, unknown → `soft-light`):
 * `"<tier>-<mode>"` with tier ∈ {`soft` (alias `text`, `border`), `muted`, `solid`}
 * and mode ∈ {`light`, `dark`}; a bare tier defaults to light.
 */
export function derivePair(base: string, context: string): WcagPair {
  const ctx = context.trim().toLowerCase();
  const [tierRaw, modeRaw] = ctx.split('-');
  const tier = tierRaw ?? 'soft';
  const dark = modeRaw === 'dark';

  const baseRgb = parseHex(base) ?? parseHex(DEFAULT_BASE)!;
  const baseF = baseRgb.map((v) => v) as [number, number, number];

  const white: [number, number, number] = [255, 255, 255];
  const black: [number, number, number] = [0, 0, 0];
  const darkCanvas: [number, number, number] = [30, 31, 32];
  const nearBlackLight: [number, number, number] = [31, 31, 31];
  const nearBlackDark: [number, number, number] = [20, 20, 20];

  const lum = relativeLuminance(baseRgb[0], baseRgb[1], baseRgb[2]);

  // ─── Surfaces (verbatim port of Tempora buildAccessibleTokens) ────────────
  let bg: number[];
  let border: number[];
  let solid: number[];
  let solidText: string;

  if (dark) {
    bg = mix(darkCanvas, baseF, 0.24);
    const rawBorder = mix(baseF, white, 0.16);
    border = mixUntilContrast(rawBorder, white, darkCanvas, BORDER_MIN_RATIO_DARK);

    solid = lum < 0.14 ? mix(baseF, white, 0.25) : baseF;
    const whiteContrast = contrastRatio(rgbToHex(solid), '#FFFFFF');
    const darkContrast = contrastRatio(rgbToHex(solid), '#141414');
    const useDarkFg = darkContrast >= whiteContrast;
    if (Math.max(whiteContrast, darkContrast) < SOLID_MIN_RATIO) {
      solid = useDarkFg
        ? mixUntilContrast(solid, white, nearBlackDark, SOLID_MIN_RATIO)
        : mixUntilContrast(solid, black, white, SOLID_MIN_RATIO);
    }
    solidText = useDarkFg ? '#141414' : '#FFFFFF';
  } else {
    bg = mix(white, baseF, 0.16);
    const rawBorder = mix(white, baseF, 0.52);
    border =
      contrastRatio(rgbToHex(rawBorder), '#FFFFFF') < BORDER_MIN_RATIO_LIGHT
        ? mixUntilContrast(rawBorder, black, white, BORDER_MIN_RATIO_LIGHT)
        : rawBorder;

    solid = lum > 0.42 ? mix(baseF, black, 0.24) : baseF;
    const whiteContrast = contrastRatio(rgbToHex(solid), '#FFFFFF');
    const darkContrast = contrastRatio(rgbToHex(solid), '#1F1F1F');
    const useDarkFg = darkContrast >= whiteContrast;
    if (Math.max(whiteContrast, darkContrast) < SOLID_MIN_RATIO) {
      solid = useDarkFg
        ? mixUntilContrast(solid, white, nearBlackLight, SOLID_MIN_RATIO)
        : mixUntilContrast(solid, black, white, SOLID_MIN_RATIO);
    }
    solidText = useDarkFg ? '#1F1F1F' : '#FFFFFF';
  }

  // ─── Foreground pick (candidate-set + nearest-ratio fallback) ─────────────
  const darkened = mix(baseF, black, 0.48);
  const lightened = mix(baseF, white, 0.65);
  const candidates = dark
    ? [lightened, white, darkened, nearBlackDark]
    : [darkened, nearBlackLight, lightened, white];

  const pickFirstPassing = (
    surface: number[],
    cands: number[][],
    minRatio: number
  ): number[] => {
    let best = cands[0];
    let bestRatio = contrastRatio(rgbToHex(best), rgbToHex(surface));
    for (const cand of cands) {
      const r = contrastRatio(rgbToHex(cand), rgbToHex(surface));
      if (r > bestRatio) {
        best = cand;
        bestRatio = r;
      }
      if (r >= minRatio) return cand;
    }
    return best; // nearest-ratio fallback
  };

  let text: string;
  if (tier === 'solid') {
    text = solidText;
  } else if (tier === 'muted') {
    text = rgbToHex(pickFirstPassing(bg, candidates, MUTED_MIN_RATIO));
  } else {
    // soft, text, border, or unknown
    text = rgbToHex(pickFirstPassing(bg, candidates, TEXT_SOFT_MIN_RATIO));
  }

  return {
    bg: rgbToHex(bg),
    text,
    border: rgbToHex(border),
    solid: rgbToHex(solid),
  };
}