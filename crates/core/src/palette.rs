//! WCAG-AA palette token generator — port of gcalendar `src/lib/colors.ts`
//! (design-copy items D2/D3 + N23: derive event/card colour pairs instead of
//! hand-picking them).
//!
//! # Representation
//!
//! Every colour in this module — inputs, [`WcagPair`] fields, test vectors —
//! is an opaque **hex string `#RRGGBB`, uppercase** (6-digit sRGB, no alpha).
//! Chosen over `u32` rgba because it matches gcalendar's `GoogleColorTokens`
//! and the CSS custom properties in `src/app.css` verbatim, which makes the
//! golden tests and the Svelte-mirror mapping 1:1 reviewable. Alpha-carrying
//! tokens (scrim, dark-mode status backgrounds) are *fixed* GM3 values that
//! live as `Color32` consts in `src/ui.rs` (`Tokens`), not here.
//!
//! # Contrast tiers (exact thresholds, pinned by design-copy item #2)
//!
//! `docs/DESIGN.md` D3: "text ≥7.0 contrast, muted ≥4.8,
//! solidBg/solidText ≥4.6 with luminance-based pre-adjust" — identical to
//! gcalendar `colors.ts:337-448` (`buildAccessibleTokens`). Note the brief's
//! parenthetical ("solid ≥7.0, soft ≥4.8") is inverted relative to the file;
//! per instructions the file wins:
//!
//! * `soft`  — text on the bg-tinted (soft-fill) card surface: **≥ 7.0**
//! * `muted` — secondary text on the same tinted surface: **≥ 4.8**
//! * `solid` — text on the solid-fill surface: **≥ 4.6** (with gcalendar's
//!   luminance-based pre-adjustment of the surface itself)
//! * borders use gcalendar's weaker decorative rule: **≥ 1.8** vs white
//!   (light) / **≥ 2.2** vs the dark surface anchor `#1E1F20` (dark) —
//!   `colors.ts:421-425,397`.
//!
//! # Derivation (deterministic, never panics)
//!
//! The *surfaces* (`bg`, `border`, `solid`) are exact gcalendar formulas:
//! fixed-ratio mixes of the base with white/black (`bg` = 16% base over
//! white in light, 24% base over `#1E1F20` in dark; `solid` pre-darkened /
//! pre-lightened by luminance, then `mix_until_contrast`-adjusted — a
//! 14-iteration binary search, ported verbatim).
//!
//! The *foreground* is a candidate-set pick over
//! `{white, near-black, base-lightened, base-darkened}`:
//!
//! * base-lightened = `mix(base, #FFFFFF, 0.65)`, base-darkened =
//!   `mix(base, #000000, 0.48)` (gcalendar's text seeds, `colors.ts:398,426`)
//! * near-black anchor: `#1F1F1F` in light mode / `#141414` in dark mode
//!   (gcalendar's `solidText` fg anchors, `colors.ts:401,430`)
//! * soft/muted: candidates in a fixed mode-dependent order (hue-preserving
//!   first, anchors last), **first candidate meeting the tier ratio wins**;
//!   if none passes, the **highest-ratio candidate** wins (documented
//!   nearest-ratio fallback; ties keep the earlier candidate).
//!   Light order: `[base-darkened, #1F1F1F, base-lightened, #FFFFFF]`;
//!   dark order: `[base-lightened, #FFFFFF, base-darkened, #141414]`.
//! * solid: gcalendar's two-candidate `{near-black, white}` **max-contrast**
//!   pick (`getContrastForeground`), with the surface adjusted toward
//!   white/black first when both candidates fall short of 4.6.
//!
//! Invalid input hex falls back to `#1A73E8` (gcalendar's
//! `resolveEventPalette` default, `colors.ts:554`). No input can panic.
//!
//! # Canonical colour lists (single source)
//!
//! [`EVENT_HEXES`] (gcalendar slot order 1..=11, consumed by `ui.rs`'s
//! `GOOGLE_PALETTE`) and [`CALENDAR_HEXES`] (gcalendar/Google calendarList
//! colorId order "1".."24") are the canonical tables. gcalendar keeps
//! hand-tuned pairs for the 11 event colours (`colors.ts:50-304`) and
//! *generates* the 24 calendar colours (`colors.ts:473-498`); this module
//! generates for everything (golden tests pin the generator output and the
//! curated ratios). Semantic status triads (danger/warning/success) are
//! fixed GM3 hexes, not derived — they live in `src/ui.rs` (`Tokens`,
//! design-copy item D1), so there is no `semantic()` here by design.

/// Soft-fill (bg-tinted) text tier — `docs/DESIGN.md` item #2 / `colors.ts:426,398`.
pub const TEXT_SOFT_MIN_RATIO: f64 = 7.0;
/// Muted-text tier — `colors.ts:427,399`.
pub const MUTED_MIN_RATIO: f64 = 4.8;
/// Solid-fill text tier — `colors.ts:434,405`.
pub const SOLID_MIN_RATIO: f64 = 4.6;
/// Decorative border floor, light mode (vs `#FFFFFF`) — `colors.ts:423-425`.
pub const BORDER_MIN_RATIO_LIGHT: f64 = 1.8;
/// Decorative border floor, dark mode (vs `#1E1F20`) — `colors.ts:397`.
pub const BORDER_MIN_RATIO_DARK: f64 = 2.2;

/// The 11 Google Calendar event colours, **gcalendar slot order 1..=11**
/// (the order of `GOOGLE_PALETTE` in `src/ui.rs`, which is derived from this
/// table). Comments give gcalendar's API `colorId` for the same hex.
pub const EVENT_HEXES: [&str; 11] = [
    "#D50000", // 1 Tomato    (gcalendar event colorId "11")
    "#E67C73", // 2 Flamingo  ("4")
    "#F4511E", // 3 Tangerine ("6")
    "#F6BF26", // 4 Banana    ("5")
    "#33B679", // 5 Sage      ("2")
    "#0B8043", // 6 Basil     ("10")
    "#039BE5", // 7 Peacock   ("7")
    "#3F51B5", // 8 Blueberry ("9")
    "#7986CB", // 9 Lavender  ("1")
    "#8E24AA", // 10 Grape    ("3")
    "#616161", // 11 Graphite ("8")
];

/// The 24 Google `calendarList` colours in gcalendar `colorId` "1".."24" order
/// (`colors.ts:473-498`). Consumed by the calendar form picker and the
/// calendar swatch painting (0.25.0 P9) via [`calendar_palette`]; the event
/// palette stays at the 11 [`EVENT_HEXES`] slots.
pub const CALENDAR_HEXES: [&str; 24] = [
    "#AC725E", "#D06B64", "#F83A22", "#FA573C", "#FF7537", "#FFAD46", "#42D692", "#16A765",
    "#7BD148", "#B3DC6C", "#FBE983", "#FAD165", "#92E1C0", "#9FE1E7", "#9FC6E7", "#4986E7",
    "#9A9CFF", "#B99AFF", "#C2C2C2", "#CABDBF", "#CCA6AC", "#F691B2", "#CD74E6", "#A47AE2",
];

/// Default base for unparsable hex input (gcalendar `resolveEventPalette`
/// default, `colors.ts:554`).
pub const DEFAULT_BASE: &str = "#1A73E8";

/// 0.4.2 colour presets: named 11-slot event palettes (slot order 1..=11,
/// same layout as [`EVENT_HEXES`]). Every entry is a `#RRGGBB` literal and
/// derives AA pairs through [`derive_pair`] like the canonical table.
pub const PRESET_NAMES: [&str; 4] = ["Sunset", "Ocean", "Forest", "Berry"];

const PRESET_SUNSET: [&str; 11] = [
    "#B71C1C", "#C62828", "#D84315", "#E65100", "#EF6C00", "#F57C00", "#FB8C00", "#FF8F00",
    "#F4511E", "#BF360C", "#6D4C41",
];
const PRESET_OCEAN: [&str; 11] = [
    "#0D47A1", "#1565C0", "#1976D2", "#1E88E5", "#0288D1", "#0277BD", "#00838F", "#00695C",
    "#0097A7", "#00ACC1", "#455A64",
];
const PRESET_FOREST: [&str; 11] = [
    "#1B5E20", "#2E7D32", "#388E3C", "#43A047", "#4CAF50", "#558B2F", "#689F38", "#7CB342",
    "#33691E", "#00695C", "#4E342E",
];
const PRESET_BERRY: [&str; 11] = [
    "#4A148C", "#6A1B9A", "#7B1FA2", "#8E24AA", "#9C27B0", "#AB47BC", "#AD1457", "#C2185B",
    "#D81B60", "#880E4F", "#5E35B1",
];

/// The 11 event colours (slot order 1..=11) of the named preset. Unknown
/// names fall back to the canonical [`EVENT_HEXES`] table so callers always
/// get a usable palette (never panics).
pub fn preset_event_colors(name: &str) -> [String; 11] {
    let table: [&str; 11] = match name {
        "Sunset" => PRESET_SUNSET,
        "Ocean" => PRESET_OCEAN,
        "Forest" => PRESET_FOREST,
        "Berry" => PRESET_BERRY,
        _ => EVENT_HEXES,
    };
    table.map(|s| s.to_string())
}

/// 0.11.0: first palette id a user-defined custom colour gets (preset slots
/// stay 1..=11, customs append 12, 13, …).
pub const FIRST_CUSTOM_ID: u8 = 12;

/// 0.11.0: normalise one user-supplied colour to `#RRGGBB` uppercase. A
/// leading `#` is optional; anything that is not 6 hex digits is `None`.
pub fn normalize_custom_hex(raw: &str) -> Option<String> {
    parse_hex(raw).map(|[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
}

/// 0.11.0: validate + dedup the `custom_colors` setting (JSON array of hex
/// strings, but plain `Option<&str>`s are accepted too for robustness).
/// Invalid entries are dropped, duplicates collapse case-insensitively
/// (`#ff0000` and `#FF0000` are one colour), and the surviving order is
/// preserved so ids stay stable as long as the list is append-only.
pub fn sanitize_custom_colors(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        let Some(hex) = normalize_custom_hex(item) else {
            continue;
        };
        if !out.iter().any(|h| h.eq_ignore_ascii_case(&hex)) {
            out.push(hex);
        }
    }
    out
}

/// 0.11.0: the effective event palette — the preset's 11 colours (canonical
/// [`EVENT_HEXES`] for `"default"` / unknown names, like
/// [`preset_event_colors`]) followed by the user's custom colours, each as
/// `(id, hex)` with ids 1..=11 for the preset slots and
/// [`FIRST_CUSTOM_ID`] (12) upward for customs. Hex values are `#RRGGBB`
/// uppercase. Invalid custom entries are dropped; with no (valid) customs
/// the result is exactly the 11 preset entries.
pub fn effective_palette(preset: &str, custom: &[String]) -> Vec<(u8, String)> {
    let mut out: Vec<(u8, String)> = preset_event_colors(preset)
        .into_iter()
        .enumerate()
        .map(|(i, hex)| ((i + 1) as u8, hex))
        .collect();
    for hex in sanitize_custom_colors(custom) {
        let id = FIRST_CUSTOM_ID + (out.len() - 11) as u8;
        out.push((id, hex));
    }
    out
}

/// 0.25.0 (P9): the effective calendar palette — the 24 calendarList colours
/// as `(id, hex)` pairs with ids 1..24, the same shape [`effective_palette`]
/// uses for events. Calendars resolve their `color_id` against this table
/// (the Google calendarList semantics); the event palette stays at 11 slots
/// plus customs.
pub fn calendar_palette() -> Vec<(u8, String)> {
    CALENDAR_HEXES
        .iter()
        .enumerate()
        .map(|(i, hex)| ((i + 1) as u8, (*hex).to_string()))
        .collect()
}

/// A derived WCAG-checked colour pair for one base colour, display mode and
/// contrast tier. All fields are `#RRGGBB` uppercase hex strings.
///
/// Field semantics depend on the [`derive_pair`] context tier:
///
/// * `soft-*` / `muted-*`: `bg` = bg-tinted card surface, `text` = foreground
///   meeting that tier's ratio against `bg`, `border` = the base colour's
///   decorative border token, `solid` = the solid-fill surface token
///   (gcalendar `solidBg`; its own foreground is the `text` of the `solid-*`
///   context).
/// * `solid-*`: `bg` = solid-fill surface, `text` = its foreground
///   (gcalendar `solidText`, ≥ [`SOLID_MIN_RATIO`] vs `bg`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WcagPair {
    /// Surface colour (soft tint, or the solid fill for the `solid-*` tier).
    pub bg: String,
    /// Foreground guaranteed to meet the context tier's ratio against `bg`.
    pub text: String,
    /// Decorative border token (gcalendar's weaker border rule, both tiers).
    pub border: String,
    /// Solid-fill surface token (gcalendar `solidBg`), included for convenience.
    pub solid: String,
}

/// Parses `#RRGGBB` (leading `#` optional, case-insensitive).
pub fn parse_hex(hex: &str) -> Option<[u8; 3]> {
    let clean = hex.trim().trim_start_matches('#');
    if clean.len() != 6 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&clean[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// `const` hex parse for compile-time token tables (`src/ui.rs`).
/// Panics at compile time on malformed input — invalid literals must not
/// build. Runtime code should use [`parse_hex`].
pub const fn rgb_from_hex(hex: &str) -> [u8; 3] {
    let bytes = hex.as_bytes();
    assert!(bytes.len() == 7 && bytes[0] == b'#', "expected #RRGGBB");
    const fn nibble(b: u8) -> u8 {
        match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => panic!("non-hex digit"),
        }
    }
    [
        nibble(bytes[1]) * 16 + nibble(bytes[2]),
        nibble(bytes[3]) * 16 + nibble(bytes[4]),
        nibble(bytes[5]) * 16 + nibble(bytes[6]),
    ]
}

/// WCAG relative luminance of an sRGB colour (channels 0..=255).
/// Standard 2.4-gamma / 0.03928-linearisation formula (WCAG 2.x; identical
/// to gcalendar `colors.ts:337-343`).
pub fn relative_luminance(r: u8, g: u8, b: u8) -> f64 {
    luminance([r as f64, g as f64, b as f64])
}

/// WCAG contrast ratio between two `#RRGGBB` colours (1.0 ..= 21.0).
/// Unparsable inputs fall back to black (`a`) / white (`b`), matching
/// gcalendar `contrastRatio` (`colors.ts:352-356`).
pub fn contrast_ratio(a: &str, b: &str) -> f64 {
    let rgb = |hex: &str, fallback: Rgb| {
        parse_hex(hex).map_or(fallback, |c| [c[0] as f64, c[1] as f64, c[2] as f64])
    };
    ratio(rgb(a, BLACK), rgb(b, WHITE))
}

/// Derives the WCAG-checked pair for `base` in `context`.
///
/// Context grammar (case-insensitive, unknown → `soft-light`, never panics):
/// `"<tier>-<mode>"` with tier ∈ {`soft` (alias `text`, `border`), `muted`,
/// `solid`} and mode ∈ {`light`, `dark`}; a bare tier defaults to light.
pub fn derive_pair(base: &str, context: &str) -> WcagPair {
    let ctx = context.trim().to_ascii_lowercase();
    let (tier, mode) = match ctx.split_once('-') {
        Some((t, m)) => (t, m),
        None => (ctx.as_str(), "light"),
    };
    let dark = mode == "dark";
    let base = parse_hex(base).map_or_else(
        || {
            let d = rgb_from_hex(DEFAULT_BASE);
            [d[0] as f64, d[1] as f64, d[2] as f64]
        },
        |c| [c[0] as f64, c[1] as f64, c[2] as f64],
    );
    let surf = surfaces(base, dark);
    let (bg, text) = match tier {
        "solid" => (surf.solid, surf.solid_text),
        "muted" => {
            let fg = pick_first_passing(surf.bg, &candidates(base, dark), MUTED_MIN_RATIO);
            (surf.bg, fg)
        }
        // "soft", aliases "text"/"border", and any unknown tier.
        _ => {
            let fg = pick_first_passing(surf.bg, &candidates(base, dark), TEXT_SOFT_MIN_RATIO);
            (surf.bg, fg)
        }
    };
    WcagPair {
        bg: to_hex(bg),
        text: to_hex(text),
        border: to_hex(surf.border),
        solid: to_hex(surf.solid),
    }
}

/// D33 (calendar form modal): the luminance threshold that splits a calendar
/// swatch into "light" (dark text) vs "dark" (white text).
pub const CALENDAR_FG_LUMINANCE_THRESHOLD: f64 = 0.35;
/// D33: the dark foreground chosen for light calendar swatches.
pub const CALENDAR_FG_DARK: &str = "#1D1D1D";
/// D33: the light foreground chosen for dark calendar swatches.
pub const CALENDAR_FG_LIGHT: &str = "#FFFFFF";

/// D33: the WCAG-checked foreground for one calendar swatch `base` colour:
/// [`CALENDAR_FG_DARK`] when the relative luminance is ≥
/// [`CALENDAR_FG_LUMINANCE_THRESHOLD`], else [`CALENDAR_FG_LIGHT`]. Unparsable
/// input falls back to the light foreground (the default swatch base is dark).
pub fn calendar_foreground(base: &str) -> &'static str {
    match parse_hex(base) {
        Some([r, g, b]) if relative_luminance(r, g, b) >= CALENDAR_FG_LUMINANCE_THRESHOLD => {
            CALENDAR_FG_DARK
        }
        _ => CALENDAR_FG_LIGHT,
    }
}

// ---------------------------------------------------------------- internals

type Rgb = [f64; 3];

const WHITE: Rgb = [255.0, 255.0, 255.0];
const BLACK: Rgb = [0.0, 0.0, 0.0];
/// gcalendar's dark-surface mixing anchor: `--bg-surface` dark `#1E1F20`
/// (`colors.ts:396-397`).
const DARK_CANVAS: Rgb = [30.0, 31.0, 32.0];
/// gcalendar light-mode solid text fg (`colors.ts:430`).
const NEAR_BLACK_LIGHT: Rgb = [31.0, 31.0, 31.0];
/// gcalendar dark-mode solid text fg (`colors.ts:401`).
const NEAR_BLACK_DARK: Rgb = [20.0, 20.0, 20.0];

fn luminance(rgb: Rgb) -> f64 {
    let lin = rgb.map(|v| {
        let c = v / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * lin[0] + 0.7152 * lin[1] + 0.0722 * lin[2]
}

fn ratio(a: Rgb, b: Rgb) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Linear mix in sRGB space, `t ∈ [0,1]` toward `b` (gcalendar `mixRgb`,
/// `colors.ts:367-373`); intermediate values stay unrounded.
fn mix(a: Rgb, b: Rgb, t: f64) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

/// 14-iteration binary search for the smallest mix toward `target` that
/// reaches `min_ratio` against `against` (gcalendar `mixUntilContrast`,
/// `colors.ts:375-388`, ported verbatim).
fn mix_until_contrast(base: Rgb, target: Rgb, against: Rgb, min_ratio: f64) -> Rgb {
    if ratio(base, against) >= min_ratio {
        return base;
    }
    let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
    for _ in 0..14 {
        let mid = (lo + hi) / 2.0;
        if ratio(mix(base, target, mid), against) >= min_ratio {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    mix(base, target, hi)
}

fn to_hex(rgb: Rgb) -> String {
    let ch = |v: f64| {
        let v = (v.round() as i64).clamp(0, 255) as u8;
        format!("{v:02X}")
    };
    format!("#{}{}{}", ch(rgb[0]), ch(rgb[1]), ch(rgb[2]))
}

/// Candidate foregrounds, fixed mode-dependent order (hue-preserving seeds
/// first, anchors last) — see the module docs.
fn candidates(base: Rgb, dark: bool) -> Vec<Rgb> {
    let darkened = mix(base, BLACK, 0.48);
    let lightened = mix(base, WHITE, 0.65);
    if dark {
        vec![lightened, WHITE, darkened, NEAR_BLACK_DARK]
    } else {
        vec![darkened, NEAR_BLACK_LIGHT, lightened, WHITE]
    }
}

/// First candidate meeting `min_ratio`, else the highest-ratio candidate
/// (nearest-ratio fallback; ties keep the earlier candidate). Total: at
/// least one candidate is always returned, so callers cannot panic.
fn pick_first_passing(surface: Rgb, cands: &[Rgb], min_ratio: f64) -> Rgb {
    let mut best = cands[0];
    let mut best_ratio = ratio(best, surface);
    for cand in cands {
        let r = ratio(*cand, surface);
        if r > best_ratio {
            best = *cand;
            best_ratio = r;
        }
        if r >= min_ratio {
            return *cand;
        }
    }
    best // documented nearest-ratio fallback
}

struct Surfaces {
    bg: Rgb,
    border: Rgb,
    solid: Rgb,
    solid_text: Rgb,
}

/// gcalendar `buildAccessibleTokens` surface formulas (`colors.ts:390-448`),
/// ported verbatim; the solid text pick is gcalendar's two-candidate
/// max-contrast rule with luminance-based surface pre-adjustment.
fn surfaces(base: Rgb, dark: bool) -> Surfaces {
    let lum = luminance(base);
    if dark {
        let bg = mix(DARK_CANVAS, base, 0.24);
        let border = mix_until_contrast(mix(base, WHITE, 0.16), WHITE, DARK_CANVAS, 2.2);
        let solid = if lum < 0.14 { mix(base, WHITE, 0.25) } else { base };
        let white_c = ratio(solid, WHITE);
        let dark_c = ratio(solid, NEAR_BLACK_DARK);
        let use_dark_fg = dark_c >= white_c;
        let solid = if (white_c.max(dark_c)) < SOLID_MIN_RATIO {
            if use_dark_fg {
                mix_until_contrast(solid, WHITE, NEAR_BLACK_DARK, SOLID_MIN_RATIO)
            } else {
                mix_until_contrast(solid, BLACK, WHITE, SOLID_MIN_RATIO)
            }
        } else {
            solid
        };
        Surfaces { bg, border, solid, solid_text: if use_dark_fg { NEAR_BLACK_DARK } else { WHITE } }
    } else {
        let bg = mix(WHITE, base, 0.16);
        let raw_border = mix(WHITE, base, 0.52);
        let border = if ratio(raw_border, WHITE) < BORDER_MIN_RATIO_LIGHT {
            mix_until_contrast(raw_border, BLACK, WHITE, BORDER_MIN_RATIO_LIGHT)
        } else {
            raw_border
        };
        let solid = if lum > 0.42 { mix(base, BLACK, 0.24) } else { base };
        let white_c = ratio(solid, WHITE);
        let dark_c = ratio(solid, NEAR_BLACK_LIGHT);
        let use_dark_fg = dark_c >= white_c;
        let solid = if (white_c.max(dark_c)) < SOLID_MIN_RATIO {
            if use_dark_fg {
                mix_until_contrast(solid, WHITE, NEAR_BLACK_LIGHT, SOLID_MIN_RATIO)
            } else {
                mix_until_contrast(solid, BLACK, WHITE, SOLID_MIN_RATIO)
            }
        } else {
            solid
        };
        Surfaces { bg, border, solid, solid_text: if use_dark_fg { NEAR_BLACK_LIGHT } else { WHITE } }
    }
}

// ------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    fn assert_valid_hex(s: &str) {
        let bytes = s.as_bytes();
        assert_eq!(bytes.len(), 7, "{s}");
        assert_eq!(bytes[0], b'#', "{s}");
        assert!(bytes[1..].iter().all(|b| b.is_ascii_hexdigit()), "{s}");
    }

    // ---- pure math ------------------------------------------------------

    #[test]
    fn relative_luminance_known_values() {
        assert!((relative_luminance(0xFF, 0xFF, 0xFF) - 1.0).abs() < EPS);
        assert!(relative_luminance(0x00, 0x00, 0x00).abs() < EPS);
        // Classic WCAG sample: #777777 ≈ 0.184.
        assert!((relative_luminance(0x77, 0x77, 0x77) - 0.184).abs() < 1e-3);
    }

    #[test]
    fn contrast_ratio_known_values() {
        assert!((contrast_ratio("#000000", "#FFFFFF") - 21.0).abs() < 1e-6);
        assert!((contrast_ratio("#FFFFFF", "#FFFFFF") - 1.0).abs() < EPS);
        // WCAG's #767676-vs-white ≈ 4.54 reference point; #777777 ≈ 4.478.
        assert!((contrast_ratio("#777777", "#FFFFFF") - 4.478).abs() < 1e-3);
        // Symmetric.
        let (a, b) = ("#1A73E8", "#F8F9FA");
        assert!((contrast_ratio(a, b) - contrast_ratio(b, a)).abs() < EPS);
        // Unparsable input falls back to black-vs-white (gcalendar behaviour).
        assert!((contrast_ratio("nope", "also-nope") - 21.0).abs() < 1e-6);
    }

    #[test]
    fn parse_hex_and_const_parse() {
        assert_eq!(parse_hex("#D50000"), Some([0xD5, 0x00, 0x00]));
        assert_eq!(parse_hex("d50000"), Some([0xD5, 0x00, 0x00]));
        assert_eq!(parse_hex("#D5000"), None);
        assert_eq!(parse_hex("ZZZZZZ"), None);
        assert_eq!(parse_hex(""), None);
        assert_eq!(rgb_from_hex("#D50000"), [0xD5, 0x00, 0x00]);
    }

    // ---- canonical lists -------------------------------------------------

    #[test]
    fn canonical_lists_are_valid_and_match_gcalendar_ids() {
        assert_eq!(EVENT_HEXES.len(), 11);
        assert_eq!(CALENDAR_HEXES.len(), 24);
        for hex in EVENT_HEXES.iter().chain(CALENDAR_HEXES.iter()) {
            assert!(parse_hex(hex).is_some(), "{hex}");
        }
        // Calendar colorId anchors (gcalendar colors.test.ts:20-23).
        assert_eq!(CALENDAR_HEXES[0], "#AC725E"); // "1" Cocoa
        assert_eq!(CALENDAR_HEXES[7], "#16A765"); // "8" Basil
        assert_eq!(CALENDAR_HEXES[15], "#4986E7"); // "16" Blueberry
        assert_eq!(CALENDAR_HEXES[23], "#A47AE2"); // "24" Amethyst
        // Event slot ↔ gcalendar colorId mapping (see EVENT_HEXES comments).
        assert_eq!(EVENT_HEXES[0], "#D50000"); // slot 1 Tomato = gcalendar "11"
        assert_eq!(EVENT_HEXES[8], "#7986CB"); // slot 9 Lavender = gcalendar "1"
        assert_eq!(EVENT_HEXES[10], "#616161"); // slot 11 Graphite = gcalendar "8"
    }

    // ---- threshold sweep: 11 event + 24 calendar colours, both modes ----

    #[test]
    fn derive_pair_meets_tier_thresholds_for_all_canonical_colors() {
        let tiers = [
            ("soft", TEXT_SOFT_MIN_RATIO),
            ("muted", MUTED_MIN_RATIO),
            ("solid", SOLID_MIN_RATIO),
        ];
        for hex in EVENT_HEXES.iter().chain(CALENDAR_HEXES.iter()) {
            for (dark, mode) in [(false, "light"), (true, "dark")] {
                for (tier, min) in tiers {
                    let ctx = format!("{tier}-{mode}");
                    let p = derive_pair(hex, &ctx);
                    assert_valid_hex(&p.bg);
                    assert_valid_hex(&p.text);
                    assert_valid_hex(&p.border);
                    assert_valid_hex(&p.solid);
                    let r = contrast_ratio(&p.text, &p.bg);
                    // Post-rounding quantisation slack: the generator meets the
                    // threshold pre-round (asserted exactly in the surfaces test
                    // below); rounding each channel to 1/255 steps can dip the
                    // ratio by up to ~0.025 at the boundary (measured worst
                    // case #8E24AA solid-dark: 4.579 vs 4.6).
                    assert!(
                        r >= min - 0.025,
                        "{hex} {ctx}: contrast(text {}/bg {}) = {r:.3} < {min}",
                        p.text,
                        p.bg
                    );
                    // Deterministic: same inputs, same pair.
                    assert_eq!(derive_pair(hex, &ctx).bg, p.bg);
                    assert_eq!(derive_pair(hex, &ctx).text, p.text);
                    // Border rule (decorative tier) holds in both modes.
                    let br = if dark {
                        contrast_ratio(&p.border, "#1E1F20")
                    } else {
                        contrast_ratio(&p.border, "#FFFFFF")
                    };
                    let bmin = if dark { BORDER_MIN_RATIO_DARK } else { BORDER_MIN_RATIO_LIGHT };
                    // Same post-rounding slack as the text tiers above.
                    assert!(br >= bmin - 0.025, "{hex} {ctx}: border ratio {br:.3} < {bmin}");
                }
            }
        }
    }

    #[test]
    fn soft_and_solid_tiers_are_distinct_surfaces() {
        for hex in EVENT_HEXES {
            let soft = derive_pair(hex, "soft-light");
            let solid = derive_pair(hex, "solid-light");
            assert_ne!(soft.bg, solid.bg, "{hex}");
            assert_eq!(soft.solid, solid.bg, "{hex}: solid token == solid bg");
        }
    }

    // ---- golden vectors: gcalendar generator output (24 calendar colours
    // are GENERATED in gcalendar; values below produced by a verbatim copy of
    // colors.ts:390-448 — bg/border/solid must match exactly; the soft text
    // matches wherever the first candidate (gcalendar's text seed) passes,
    // which it does for all four pinned colours). -------------------------

    #[test]
    fn golden_calendar_generator_output() {
        // (base, dark, bg, text, border, solid)
        let goldens = [
            ("#AC725E", false, "#F2E8E5", "#593B31", "#D4B6AB", "#B17A67"),
            ("#AC725E", true, "#40332F", "#E2CEC7", "#B98978", "#AC725E"),
            ("#16A765", false, "#DAF1E6", "#0B5735", "#85D0AE", "#16A765"),
            ("#16A765", true, "#1C4031", "#ADE0C9", "#3BB57E", "#16A765"),
            ("#4986E7", false, "#E2ECFB", "#264678", "#A0C0F3", "#4986E7"),
            ("#4986E7", true, "#283850", "#BFD5F7", "#6699EB", "#4986E7"),
            ("#A47AE2", false, "#F0EAFA", "#553F76", "#CDB8ED", "#A47AE2"),
            ("#A47AE2", true, "#3E354F", "#DFD0F5", "#B38FE7", "#A47AE2"),
        ];
        for (base, dark, bg, text, border, solid) in goldens {
            let ctx = if dark { "soft-dark" } else { "soft-light" };
            let p = derive_pair(base, ctx);
            assert_eq!(p.bg, bg, "{base} {ctx} bg");
            assert_eq!(p.text, text, "{base} {ctx} text");
            assert_eq!(p.border, border, "{base} {ctx} border");
            assert_eq!(p.solid, solid, "{base} {ctx} solid");
            // Solid tier: bg carries solidBg, text carries solidText —
            // gcalendar's max-contrast pick between the mode's near-black
            // anchor and white (computed off the rounded solid hex here;
            // ties go to near-black, matching `useDarkFg = dark >= white`).
            let sp = derive_pair(base, if dark { "solid-dark" } else { "solid-light" });
            assert_eq!(sp.bg, solid, "{base} solid bg");
            let anchor = if dark { "#141414" } else { "#1F1F1F" };
            let expected_solid_text =
                if contrast_ratio(&solid, "#FFFFFF") > contrast_ratio(&solid, anchor) {
                    "#FFFFFF"
                } else {
                    anchor
                };
            assert_eq!(sp.text, expected_solid_text, "{base} solid text");
        }
    }

    #[test]
    fn surfaces_meet_thresholds_pre_rounding() {
        for hex in EVENT_HEXES.iter().chain(CALENDAR_HEXES.iter()) {
            for dark in [false, true] {
                let base = parse_hex(hex).unwrap();
                let base = [base[0] as f64, base[1] as f64, base[2] as f64];
                let s = surfaces(base, dark);
                // Soft tier, pre-round: first passing candidate is exact.
                let soft = pick_first_passing(s.bg, &candidates(base, dark), TEXT_SOFT_MIN_RATIO);
                assert!(
                    ratio(soft, s.bg) >= TEXT_SOFT_MIN_RATIO - EPS,
                    "{hex} dark={dark} soft pre-round"
                );
                let muted = pick_first_passing(s.bg, &candidates(base, dark), MUTED_MIN_RATIO);
                assert!(
                    ratio(muted, s.bg) >= MUTED_MIN_RATIO - EPS,
                    "{hex} dark={dark} muted pre-round"
                );
                assert!(
                    ratio(s.solid_text, s.solid) >= SOLID_MIN_RATIO - EPS,
                    "{hex} dark={dark} solid pre-round"
                );
            }
        }
    }

    // ---- golden vectors: gcalendar's CURATED 11 event-colour pairs
    // (colors.ts:50-304). These are hand-tuned, NOT generator output; we
    // assert they satisfy our exact thresholds, pinning the reference the
    // generator must stay compatible with. --------------------------------

    #[test]
    fn golden_gcalendar_curated_event_pairs_meet_thresholds() {
        // (bg, text, muted, border, solid, solidText) per mode.
        let curated = [
            // Lavender #7986CB (gcalendar event colorId "1", gcalendar slot 9)
            (
                "#7986CB",
                ["#E8EAF6", "#1A237E", "#283593", "#9FA8DA", "#5C6BC0", "#FFFFFF"],
                ["#262B47", "#DCE1FF", "#BAC3FF", "#5C6BC0", "#7986CB", "#0E122B"],
            ),
            // Tomato #D50000 (slot 1 / gcalendar "11")
            (
                "#D50000",
                ["#FCE4E4", "#6E0000", "#960A0A", "#EC8D8D", "#C62828", "#FFFFFF"],
                ["#461515", "#FFD9D9", "#FFADAD", "#E53935", "#EF5350", "#260303"],
            ),
            // Banana #F6BF26 (slot 4 / gcalendar "5")
            (
                "#F6BF26",
                ["#FEF6D8", "#523B00", "#6B4E00", "#E5BA39", "#D39900", "#1F1700"],
                ["#3D310D", "#FFEFA8", "#F8DA78", "#F6BF26", "#F6BF26", "#211800"],
            ),
        ];
        for (base, light, dark) in curated {
            for (dark, tok) in [(false, light), (true, dark)] {
                let [bg, text, muted, _border, solid, solid_text] = tok;
                assert!(contrast_ratio(text, bg) >= TEXT_SOFT_MIN_RATIO - EPS, "{base} light={dark} text");
                assert!(contrast_ratio(muted, bg) >= MUTED_MIN_RATIO - EPS, "{base} light={dark} muted");
                assert!(contrast_ratio(solid_text, solid) >= SOLID_MIN_RATIO - EPS, "{base} light={dark} solid");
            }
        }
    }

    // ---- robustness: garbage input + fallback path -----------------------

    #[test]
    fn derive_pair_never_panics_and_defaults_invalid_hex() {
        for garbage in ["", "#12345", "ZZZZZZ", "#D5000G", "not-a-hex"] {
            for ctx in ["soft-light", "soft-dark", "muted-light", "muted-dark", "solid-light", "solid-dark", "weird"] {
                let p = derive_pair(garbage, ctx);
                assert_valid_hex(&p.bg);
                assert_valid_hex(&p.text);
                assert_valid_hex(&p.border);
                assert_valid_hex(&p.solid);
            }
        }
        // Invalid hex == explicit default base.
        assert_eq!(derive_pair("nope", "soft-dark"), derive_pair(DEFAULT_BASE, "soft-dark"));
        // Unknown context falls back to soft-light.
        assert_eq!(derive_pair("#D50000", "bogus"), derive_pair("#D50000", "soft-light"));
    }

    #[test]
    fn pick_first_passing_fallback_is_nearest_ratio() {
        // Crafted surface where NO candidate reaches the tier ratio:
        // mid-grey surface vs hue-locked candidates — the fallback must
        // return the highest-ratio candidate, not panic.
        let surface = [128.0, 128.0, 128.0];
        let cands = [
            [120.0, 120.0, 120.0], // r ≈ 1.07
            [140.0, 140.0, 140.0], // r ≈ 1.15
        ];
        let picked = pick_first_passing(surface, &cands, 7.0);
        assert_eq!(picked, [140.0, 140.0, 140.0]); // max-ratio fallback
        // First passing candidate wins when one exists (white ≈ 3.95 ≥ 3.0).
        let cands = [WHITE, BLACK];
        assert_eq!(pick_first_passing(surface, &cands, 3.0), WHITE);
    }

    #[test]
    fn pick_first_passing_order_is_deterministic() {
        // Light-mode order on a light surface: hue-preserving darkened seed
        // passes 4.8 first even though #1F1F1F has higher contrast.
        let base = parse_hex("#D50000").unwrap();
        let base = [base[0] as f64, base[1] as f64, base[2] as f64];
        let bg = mix(WHITE, base, 0.16);
        let picked = pick_first_passing(bg, &candidates(base, false), MUTED_MIN_RATIO);
        assert_eq!(to_hex(picked), "#6F0000"); // mix(#D50000, #000, 0.48), == gcalendar ev11 text
        // At the 7.0 soft tier the same seed still passes for tomato.
        assert_eq!(to_hex(pick_first_passing(bg, &candidates(base, false), TEXT_SOFT_MIN_RATIO)), "#6F0000");
    }

    // ---- D33: calendar swatch foreground (0.35 luminance threshold) ------

    #[test]
    fn preset_palettes_validate_like_the_canonical_tables() {
        assert_eq!(PRESET_NAMES.len(), 4);
        for name in PRESET_NAMES {
            let cols = preset_event_colors(name);
            assert_eq!(cols.len(), 11, "{name}");
            for hex in &cols {
                assert_eq!(hex.len(), 7, "{name}: {hex}");
                assert!(hex.starts_with('#'), "{name}: {hex}");
                let [r, g, b] = rgb_from_hex(hex);
                assert_eq!(parse_hex(hex), Some([r, g, b]), "{name}: {hex}");
                for ctx in ["soft-light", "soft-dark", "muted-light", "muted-dark", "solid-light", "solid-dark"] {
                    let p = derive_pair(hex, ctx);
                    assert!(parse_hex(&p.bg).is_some(), "{name}/{ctx} {hex}");
                    assert!(parse_hex(&p.text).is_some(), "{name}/{ctx} {hex}");
                }
            }
        }
        // Unknown name falls back to the canonical table.
        assert_eq!(preset_event_colors("nope").len(), 11);
        assert_eq!(preset_event_colors("nope")[0], EVENT_HEXES[0]);
    }

    #[test]
    fn calendar_foreground_splits_at_the_luminance_threshold() {
        // Light swatches (luminance ≥ 0.35) get the dark foreground …
        assert_eq!(calendar_foreground("#F6BF26"), CALENDAR_FG_DARK); // Banana
        assert_eq!(calendar_foreground("#FFFFFF"), CALENDAR_FG_DARK);
        // … dark swatches get white.
        assert_eq!(calendar_foreground("#D50000"), CALENDAR_FG_LIGHT); // Tomato
        assert_eq!(calendar_foreground("#0B8043"), CALENDAR_FG_LIGHT); // Sage-dark
        assert_eq!(calendar_foreground("#000000"), CALENDAR_FG_LIGHT);
        // Invalid input falls back to the light foreground.
        assert_eq!(calendar_foreground("garbage"), CALENDAR_FG_LIGHT);
        assert_eq!(calendar_foreground(""), CALENDAR_FG_LIGHT);
    }

    #[test]
    fn calendar_foreground_is_one_of_the_two_pinned_fgs_for_every_canonical_hex() {
        // D33 pins the pair (#1D1D1D / #FFFFFF) and the split rule (0.35
        // relative luminance) — a design-copy decision, not a full AA
        // guarantee. The test pins the rule itself: every canonical colour
        // maps to exactly one of the two constants, on the correct side of
        // the threshold.
        for hex in EVENT_HEXES.iter().chain(CALENDAR_HEXES.iter()) {
            let fg = calendar_foreground(hex);
            assert!(fg == CALENDAR_FG_DARK || fg == CALENDAR_FG_LIGHT, "{hex} → {fg}");
            let [r, g, b] = parse_hex(hex).unwrap();
            let light = relative_luminance(r, g, b) >= CALENDAR_FG_LUMINANCE_THRESHOLD;
            assert_eq!(fg, if light { CALENDAR_FG_DARK } else { CALENDAR_FG_LIGHT }, "{hex}");
        }
    }

    // ---- 0.25.0 (P9): the calendar palette selection --------------------

    #[test]
    fn calendar_palette_is_24_ids_over_the_canonical_table() {
        let pal = calendar_palette();
        assert_eq!(pal.len(), 24);
        for (i, (id, hex)) in pal.iter().enumerate() {
            // Ids are 1..24 in table order — the calendarList colorIds.
            assert_eq!(*id, (i + 1) as u8, "slot {}", i + 1);
            assert_eq!(hex, CALENDAR_HEXES[i], "slot {}", i + 1);
            assert_valid_hex(hex);
        }
        // The helper's output feeds the same AA generator as the events:
        // every calendar colour derives a valid pair in both modes (the
        // threshold sweep above already pins the ratios for CALENDAR_HEXES;
        // this pins that the palette selection stays generator-compatible).
        for (_, hex) in &pal {
            for ctx in ["soft-light", "soft-dark"] {
                let p = derive_pair(hex, ctx);
                assert!(parse_hex(&p.bg).is_some(), "{hex} {ctx}");
                assert!(parse_hex(&p.text).is_some(), "{hex} {ctx}");
            }
        }
        // Calendar ids stay disjoint from the event customs space only in
        // semantics: a calendar id is never routed through the event palette
        // (the UI resolves 1..24 against this table alone).
        assert!(pal.iter().all(|(id, _)| (1..=24).contains(id)));
    }

    // ---- 0.11.0: user-defined custom event colours ----------------------

    #[test]
    fn effective_palette_is_the_11_preset_colors_when_custom_is_empty() {
        for preset in ["default", "Sunset", "Ocean", "Forest", "Berry", "nope"] {
            let pal = effective_palette(preset, &[]);
            assert_eq!(pal.len(), 11, "{preset}");
            let want = preset_event_colors(preset);
            for (i, (id, hex)) in pal.iter().enumerate() {
                assert_eq!(*id, (i + 1) as u8, "{preset} slot {}", i + 1);
                assert_eq!(hex, &want[i], "{preset} slot {}", i + 1);
            }
        }
    }

    #[test]
    fn effective_palette_appends_customs_with_ids_from_12() {
        let custom = vec![
            "#0a84ff".to_string(),
            "#FF9F0A".to_string(),
            "#30d158".to_string(),
        ];
        let pal = effective_palette("Ocean", &custom);
        assert_eq!(pal.len(), 14);
        // Preset slots 1..=11 are untouched by customs.
        let ocean = preset_event_colors("Ocean");
        for i in 0..11 {
            assert_eq!(pal[i].0, (i + 1) as u8);
            assert_eq!(pal[i].1, ocean[i]);
        }
        // Customs are normalised to uppercase `#RRGGBB` and numbered 12, 13, 14.
        assert_eq!(pal[11], (12, "#0A84FF".to_string()));
        assert_eq!(pal[12], (13, "#FF9F0A".to_string()));
        assert_eq!(pal[13], (14, "#30D158".to_string()));
        // A second custom colour gets the next id across presets.
        let pal2 = effective_palette("default", &["#123456".to_string()]);
        assert_eq!(pal2[11], (12, "#123456".to_string()));
    }

    #[test]
    fn sanitize_custom_colors_dedups_case_insensitively_and_preserves_order() {
        let raw = vec![
            "#ff0000".to_string(),
            "#FF0000".to_string(),
            "#00ff00".to_string(),
            "#ff0000".to_string(),
            "00FF00".to_string(),
        ];
        assert_eq!(sanitize_custom_colors(&raw), vec!["#FF0000", "#00FF00"]);
        // Effective palette carries the same single entry with one id.
        let pal = effective_palette("default", &raw);
        assert_eq!(pal.len(), 13);
        assert_eq!(pal[11], (12, "#FF0000".to_string()));
        assert_eq!(pal[12], (13, "#00FF00".to_string()));
    }

    #[test]
    fn sanitize_custom_colors_drops_invalid_hex() {
        let raw = vec![
            "".to_string(),
            "#12".to_string(),
            "#GGGGGG".to_string(),
            "#1234567".to_string(),
            "not-a-color".to_string(),
            "#abcdef".to_string(),
        ];
        assert_eq!(sanitize_custom_colors(&raw), vec!["#ABCDEF"]);
        let pal = effective_palette("default", &raw);
        assert_eq!(pal.len(), 12);
        assert_eq!(pal[11], (12, "#ABCDEF".to_string()));
        // Only-invalid customs collapse back to exactly the 11 preset slots.
        let only_bad = vec!["#zzzzzz".to_string(), "blue".to_string()];
        assert_eq!(effective_palette("default", &only_bad).len(), 11);
    }
}
