//! GM3 “Operate” surface: tokens, header, sidebar, the four views, the
//! slide-over detail/editor, Quick Add and the command palette.

use chrono::{DateTime, Datelike, NaiveDate, NaiveTime, TimeZone, Timelike, Utc};
use eframe::egui::{self, Color32, FontId, Frame, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use uuid::Uuid;

use gcalendar_core::grid::{AllDaySpanInput, DragKind, Window, naive_to_utc, PackedInput, pack_all_day_spans, pack_timed_events_default};
use gcalendar_core::models::{AccountStatus, Attendee, Calendar, Event, EventStatus, next_local_calendar_id, next_local_dup_id, Provenance, Reminder, ReminderUnit, Task, TaskStatus};
use gcalendar_core::palette;
use gcalendar_core::policy::{local_date, snooze_new_due, task_due_state, DueState};
use gcalendar_core::Clock;
use gcalendar_core::recurrence::{
    end_series_at, make_one_off, make_recurring, parse_rrule, preset_monthly_day,
    preset_monthly_nth, preset_weekdays, rrule_from_builder, skip_occurrence, RecurrenceConfig,
    RecurrenceFreq, RecurrenceParts, PRESET_DAILY, PRESET_WEEKLY, PRESET_YEARLY,
};

use crate::data;
use crate::{
    AgendaScope, GridCardDragState, GridDragState, HoverPreview, QuickAddMode, QuickAddDraft,
    QuickAddScheduleDraft, QuickAddGuestsDraft, QuickAddAttendee, QuickAddSendUpdates,
    QuickAddMeetDraft, QuickAddCalendarSettingsDraft, QuickAddPopoverDrag, GCalendarApp,
    ViewMode,
};

// ----- GM3 tokens, light -----
const L_CANVAS: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const L_SURFACE: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFD);
const L_HOVER: Color32 = Color32::from_rgb(0xEE, 0xF3, 0xFC);
const L_BORDER: Color32 = Color32::from_rgb(0xDA, 0xDC, 0xE0);
const L_GRID: Color32 = Color32::from_rgb(0xE8, 0xEA, 0xED);
const L_TEXT: Color32 = Color32::from_rgb(0x1F, 0x1F, 0x1F);
const L_TEXT2: Color32 = Color32::from_rgb(0x44, 0x47, 0x46);
const L_MUTED: Color32 = Color32::from_rgb(0x5F, 0x63, 0x68);
const L_ACCENT: Color32 = Color32::from_rgb(0x1A, 0x73, 0xE8);
const L_ACCENT_C: Color32 = Color32::from_rgb(0xD3, 0xE3, 0xFD);
const L_ON_ACCENT: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
const L_ON_ACCENT_C: Color32 = Color32::from_rgb(0x04, 0x1E, 0x49);
const L_NOW: Color32 = Color32::from_rgb(0xEA, 0x43, 0x35);

// ----- GM3 tokens, dark -----
const D_CANVAS: Color32 = Color32::from_rgb(0x13, 0x13, 0x14);
const D_SURFACE: Color32 = Color32::from_rgb(0x1E, 0x1F, 0x20);
const D_HOVER: Color32 = Color32::from_rgb(0x2A, 0x2C, 0x2E);
const D_BORDER: Color32 = Color32::from_rgb(0x3C, 0x40, 0x43);
const D_GRID: Color32 = Color32::from_rgb(0x2D, 0x2F, 0x31);
const D_TEXT: Color32 = Color32::from_rgb(0xE3, 0xE3, 0xE3);
const D_TEXT2: Color32 = Color32::from_rgb(0xC4, 0xC7, 0xC5);
const D_MUTED: Color32 = Color32::from_rgb(0x9A, 0xA0, 0xA6);
const D_ACCENT: Color32 = Color32::from_rgb(0x8A, 0xB4, 0xF8);
const D_ACCENT_C: Color32 = Color32::from_rgb(0x00, 0x4A, 0x77);
const D_ON_ACCENT: Color32 = Color32::from_rgb(0x04, 0x1E, 0x49);
const D_ON_ACCENT_C: Color32 = Color32::from_rgb(0xD3, 0xE3, 0xFD);
const D_NOW: Color32 = Color32::from_rgb(0xF2, 0x8B, 0x82);

// ----- GM3 semantic status + surface extras, light -----
// Tempora app.css:16-51 (design-copy item D1). Alpha consts mirror the CSS
// rgba() values: alpha byte = round(a * 255), premultiplied by egui exactly
// like CSS compositing. Shadow consts carry layer-1 colour+alpha only (egui
// paints flat; offsets/blur live in src/app.css).
const L_DANGER: Color32 = c32("#B3261E");
const L_DANGER_BG: Color32 = c32("#FCE8E6");
const L_DANGER_BORDER: Color32 = c32("#F2B8B5");
const L_WARNING: Color32 = c32("#9A5B00");
const L_WARNING_BG: Color32 = c32("#FEF7E0");
const L_WARNING_BORDER: Color32 = c32("#F6C96C");
const L_SUCCESS: Color32 = c32("#137333");
const L_SUCCESS_BG: Color32 = c32("#E6F4EA");
const L_SUCCESS_BORDER: Color32 = c32("#A8DAB5");
const L_SCRIM: Color32 = Color32::from_rgba_unmultiplied_const(15, 23, 42, 92); // rgba(15,23,42,.36)
const L_DROPDOWN: Color32 = c32("#FFFFFF");
const L_DROPDOWN_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(15, 23, 42, 15); // rgba(15,23,42,.06)
const L_DROPDOWN_BORDER: Color32 = c32("#DADCE0");
const L_SHADOW_SM: Color32 = Color32::from_rgba_unmultiplied_const(60, 64, 67, 36); // rgba(60,64,67,.14)
const L_SHADOW_MD: Color32 = Color32::from_rgba_unmultiplied_const(60, 64, 67, 36); // rgba(60,64,67,.14)
const L_SHADOW_LG: Color32 = Color32::from_rgba_unmultiplied_const(60, 64, 67, 51); // rgba(60,64,67,.2)
const L_SCROLLBAR: Color32 = Color32::from_rgba_unmultiplied_const(95, 99, 104, 82); // rgba(95,99,104,.32)
const L_SCROLLBAR_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(95, 99, 104, 140); // rgba(95,99,104,.55)

// ----- GM3 semantic status + surface extras, dark -----
// Tempora app.css:74-110. Status fills/borders are translucent in dark mode.
const D_DANGER: Color32 = c32("#F2B8B5");
const D_DANGER_BG: Color32 = Color32::from_rgba_unmultiplied_const(179, 38, 30, 61); // rgba(179,38,30,.24)
const D_DANGER_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(242, 184, 181, 102); // rgba(242,184,181,.4)
const D_WARNING: Color32 = c32("#FDD663");
const D_WARNING_BG: Color32 = Color32::from_rgba_unmultiplied_const(249, 171, 0, 41); // rgba(249,171,0,.16)
const D_WARNING_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(253, 214, 99, 89); // rgba(253,214,99,.35)
const D_SUCCESS: Color32 = c32("#81C995");
const D_SUCCESS_BG: Color32 = Color32::from_rgba_unmultiplied_const(19, 115, 51, 61); // rgba(19,115,51,.24)
const D_SUCCESS_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(129, 201, 149, 97); // rgba(129,201,149,.38)
const D_SCRIM: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 148); // rgba(0,0,0,.58)
const D_DROPDOWN: Color32 = c32("#18181A");
const D_DROPDOWN_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 23); // rgba(255,255,255,.09)
const D_DROPDOWN_BORDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 28); // rgba(255,255,255,.11)
const D_SHADOW_SM: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 89); // rgba(0,0,0,.35)
const D_SHADOW_MD: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 115); // rgba(0,0,0,.45)
const D_SHADOW_LG: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 143); // rgba(0,0,0,.56)
const D_SCROLLBAR: Color32 = Color32::from_rgba_unmultiplied_const(154, 160, 166, 71); // rgba(154,160,166,.28)
const D_SCROLLBAR_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(154, 160, 166, 128); // rgba(154,160,166,.5)

// ----- 6-duration motion set (full tier) -----
// Tempora app.css:61-66 (--dur-press/popover/modal/drawer/view/check), ms.
// Theme-independent; the minimal/off tiers are a settings-layer concern
// (implemented in src/app.css via data-motion; design-copy item D12 wires
// the setting later).
const MOTION_PRESS_MS: u32 = 140;
const MOTION_POPOVER_MS: u32 = 180;
const MOTION_MODAL_MS: u32 = 200;
const MOTION_DRAWER_MS: u32 = 240;
const MOTION_VIEW_MS: u32 = 160;
const MOTION_CHECK_MS: u32 = 160;

// ----- 6-duration motion set (minimal tier, exact table) -----
// 0.20.0: canonical order press, popover, modal, drawer, view, check.
const MOTION_MINIMAL_MS: [u32; 6] = [90, 120, 120, 140, 100, 100];

// ----- 6-duration motion set (reduced motion via OS preference) -----
// P14: When OS prefers reduced motion and user hasn't explicitly set a tier,
// clamp to these shorter durations (ref app.css:191-200).
// 0/110/110/120/90/90 ms per design copy.
const MOTION_REDUCED_MS: [u32; 6] = [0, 110, 110, 120, 90, 90];

const MOTION_IDX_POPOVER: usize = 1;
/// 0.21.0: modal fade-in slot (`--dur-modal`; now used by [`show_modal`]).
const MOTION_IDX_MODAL: usize = 2;
const MOTION_IDX_DRAWER: usize = 3;
const MOTION_IDX_VIEW: usize = 4;
const MOTION_IDX_CHECK: usize = 5;

/// `#RRGGBB` const → [`Color32`] (compile-time checked by
/// [`palette::rgb_from_hex`]; malformed literals fail the build).
const fn c32(hex: &str) -> Color32 {
    let [r, g, b] = palette::rgb_from_hex(hex);
    Color32::from_rgb(r, g, b)
}

/// The Google Calendar 11-colour event palette, slots 1..=11 — derived from
/// the canonical [`palette::EVENT_HEXES`] table (single source, D2/D3).
pub const GOOGLE_PALETTE: [Color32; 11] = [
    c32(palette::EVENT_HEXES[0]),  // 1 Tomato
    c32(palette::EVENT_HEXES[1]),  // 2 Flamingo
    c32(palette::EVENT_HEXES[2]),  // 3 Tangerine
    c32(palette::EVENT_HEXES[3]),  // 4 Banana
    c32(palette::EVENT_HEXES[4]),  // 5 Sage
    c32(palette::EVENT_HEXES[5]),  // 6 Basil
    c32(palette::EVENT_HEXES[6]),  // 7 Peacock
    c32(palette::EVENT_HEXES[7]),  // 8 Blueberry
    c32(palette::EVENT_HEXES[8]),  // 9 Lavender
    c32(palette::EVENT_HEXES[9]),  // 10 Grape
    c32(palette::EVENT_HEXES[10]), // 11 Graphite
];

/// The week/day time grid spans the full day (task D6/N29: 00:00–24:00, was
/// 06:00–22:00). Hour height is density-driven (task D12): 60 px comfortable,
/// 44 px compact (ref DayWeekGrid.svelte:53 `density === 'compact' ? 44 : 60`).
/// Keep FIRST_HOUR/LAST_HOUR 0-23; the grid total height adapts automatically.
const FIRST_HOUR: u32 = 0;
const LAST_HOUR: u32 = 23;
/// Hour height in pixels, driven by the density setting.
/// Comfortable = 60 px, compact = 44 px (ref DayWeekGrid.svelte:53).
fn hour_px(density_compact: bool) -> f32 {
    if density_compact { 44.0 } else { HOUR_PX }
}
/// Comfortable-mode hour height — the default the tests and the pure grid
/// helpers pin against (`hour_px(false)`).
pub const HOUR_PX: f32 = 60.0;
/// Day-header row, all-day strip row and bottom padding of the grid
/// allocation — shared by `time_grid` and the scroll-target estimate
/// (`scroll_target_px`) so the two can never drift apart (task D6/N29).
const GRID_HEADER_H: f32 = 36.0;
/// Height of one all-day row (design-copy D19: strip height = rows × 24px;
/// chips 21px rounded-md).
const ALL_DAY_ROW_H: f32 = 24.0;
/// Legacy single-row height (kept for compat during transition; will be removed).
const ALL_DAY_H: f32 = ALL_DAY_ROW_H;
const GRID_PAD_H: f32 = 6.0;
/// Task D10: the detail drawer is Tempora's 392 px right slide-over
/// (`max-w-[392px]`, EventDetailDrawer.svelte:87); the egui panel was 268 px.
/// 0.26.0 (P6): the panel now slides in from the right edge over the tier's
/// drawer duration with the ease-drawer approximation + a 0.4→1 fade (ref
/// gm3-drawer-right) and carries the `shadow_lg` elevation. The close stays
/// instant — the accepted egui-side deviation the settings drawer carries too.
const DETAIL_PANEL_WIDTH: f32 = 392.0;
/// 0.26.0 (P4/P5): the content drift while a side panel collapses — the
/// reference's inner `translateX(∓20px)` on the collapsing sidebar/rail
/// (app.css:443, 483). Full tier only; Minimal degrades to opacity-only.
const PANEL_CONTENT_DRIFT_PX: f32 = 20.0;
/// 0.26.0 (P6): the detail panel's resting elevation — `shadow_lg` reaches
/// ~44 px past the panel edge (blur 32 + offset [0,12]); the panel's clip is
/// widened this far left so the shadow survives the panel boundary.
const DETAIL_SHADOW_REACH_PX: f32 = 48.0;
/// 0.26.0 (P7): the date-navigation slide distance — the reference's
/// `gm3-slide-next/prev` translateX(±22px) (app.css:495-517).
const VIEW_SLIDE_PX: f32 = 22.0;
/// 0.26.0: a panel narrower than this is treated as closed — avoids painting
/// a sliver of squeezed widgets at the tail of a collapse animation.
const MOTION_EPS_PX: f32 = 0.5;
/// D11: the tasks right rail is a 264 px panel (design copy) — tasks migrated
/// out of the 224 px left sidebar into this dedicated right-side home.
const TASKS_RAIL_WIDTH: f32 = 264.0;
/// D11: the central-panel floor. Whatever edge panels are open, the calendar
/// grid keeps at least this much width; when the tasks rail would squeeze the
/// central area below it, the detail panel yields (see
/// `detail_yields_to_tasks_rail`).
const CENTRAL_MIN_WIDTH_PX: f32 = 240.0;

/// D11: whether the detail panel yields (hides) to the tasks right rail. The
/// detail panel is selection-transient while the rail is a persistent
/// workspace, so when the rail is open and the visible edge panels (sidebar +
/// detail + rail) would leave the central grid narrower than
/// [`CENTRAL_MIN_WIDTH_PX`], the detail panel gives up its space and the rail
/// stays. Pure — the D32 `sidebar_auto_collapsed` pattern: unit-tested without
/// an egui context (see `mod tests`).
fn detail_yields_to_tasks_rail(
    tasks_rail_open: bool,
    sidebar_visibly_open: bool,
    viewport_width: f32,
) -> bool {
    if !tasks_rail_open {
        return false;
    }
    let left = if sidebar_visibly_open { SIDEBAR_WIDTH } else { 0.0 };
    let edges = left + TASKS_RAIL_WIDTH + DETAIL_PANEL_WIDTH;
    viewport_width - edges < CENTRAL_MIN_WIDTH_PX
}
/// The copy-link pill flips to "Copied" for 1.8 s (Tempora
/// EventDetailDrawer.svelte:70-81), then flips back.
const DETAIL_COPIED_MS: i64 = 1800;

pub struct Tokens {
    pub canvas: Color32,
    pub surface: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub grid: Color32,
    pub text: Color32,
    pub text2: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_container: Color32,
    pub on_accent: Color32,
    pub on_accent_container: Color32,
    pub now: Color32,
    // ----- D1 semantic status triads (Tempora app.css:36-44 light / 95-103 dark)
    pub danger: Color32,
    pub danger_bg: Color32,
    pub danger_border: Color32,
    pub warning: Color32,
    pub warning_bg: Color32,
    pub warning_border: Color32,
    pub success: Color32,
    pub success_bg: Color32,
    pub success_border: Color32,
    // ----- D1 surface extras
    /// Modal/dialog dimmer (`--bg-scrim`).
    pub scrim: Color32,
    /// Dropdown surface + hover + border (`--bg-dropdown*`, `--border-dropdown`).
    pub dropdown: Color32,
    pub dropdown_hover: Color32,
    pub dropdown_border: Color32,
    /// Shadow scale, layer-1 colour+alpha (`--shadow-sm|md|lg`; egui paints
    /// flat — offsets/blur are CSS-only, see src/app.css).
    pub shadow_sm: Color32,
    pub shadow_md: Color32,
    pub shadow_lg: Color32,
    /// Scrollbar thumb colours (`--scrollbar-thumb(-hover)`).
    ///
    /// 0.25.0 (P15) deviation note: egui 0.38 offers no per-`ScrollArea`
    /// scrollbar styling — verified against the egui-0.38.1 source: the
    /// handle colour comes from the global `WidgetVisuals`
    /// (`widgets.inactive/hovered/active.bg_fill`, shared with every other
    /// widget), the track from `visuals.extreme_bg_color`, and the geometry
    /// from the global `Spacing::scroll` (`ScrollStyle`). Restyling any of
    /// those globally would recolour unrelated widgets, so the egui side
    /// keeps its default scrollbars and these tokens stay reserved for the
    /// Tauri shell CSS (`src/app.css`), where the 7 px thin scrollbar lives.
    pub scrollbar_thumb: Color32,
    pub scrollbar_thumb_hover: Color32,
    // ----- 6-duration motion set, full tier, ms (`--dur-*`, app.css:61-66)
    pub press_ms: u32,
    pub popover_ms: u32,
    pub modal_ms: u32,
    pub drawer_ms: u32,
    pub view_ms: u32,
    pub check_ms: u32,
}

pub fn tokens(dark: bool) -> Tokens {
    if dark {
        Tokens {
            canvas: D_CANVAS,
            surface: D_SURFACE,
            hover: D_HOVER,
            border: D_BORDER,
            grid: D_GRID,
            text: D_TEXT,
            text2: D_TEXT2,
            muted: D_MUTED,
            accent: D_ACCENT,
            accent_container: D_ACCENT_C,
            on_accent: D_ON_ACCENT,
            on_accent_container: D_ON_ACCENT_C,
            now: D_NOW,
            danger: D_DANGER,
            danger_bg: D_DANGER_BG,
            danger_border: D_DANGER_BORDER,
            warning: D_WARNING,
            warning_bg: D_WARNING_BG,
            warning_border: D_WARNING_BORDER,
            success: D_SUCCESS,
            success_bg: D_SUCCESS_BG,
            success_border: D_SUCCESS_BORDER,
            scrim: D_SCRIM,
            dropdown: D_DROPDOWN,
            dropdown_hover: D_DROPDOWN_HOVER,
            dropdown_border: D_DROPDOWN_BORDER,
            shadow_sm: D_SHADOW_SM,
            shadow_md: D_SHADOW_MD,
            shadow_lg: D_SHADOW_LG,
            scrollbar_thumb: D_SCROLLBAR,
            scrollbar_thumb_hover: D_SCROLLBAR_HOVER,
            press_ms: MOTION_PRESS_MS,
            popover_ms: MOTION_POPOVER_MS,
            modal_ms: MOTION_MODAL_MS,
            drawer_ms: MOTION_DRAWER_MS,
            view_ms: MOTION_VIEW_MS,
            check_ms: MOTION_CHECK_MS,
        }
    } else {
        Tokens {
            canvas: L_CANVAS,
            surface: L_SURFACE,
            hover: L_HOVER,
            border: L_BORDER,
            grid: L_GRID,
            text: L_TEXT,
            text2: L_TEXT2,
            muted: L_MUTED,
            accent: L_ACCENT,
            accent_container: L_ACCENT_C,
            on_accent: L_ON_ACCENT,
            on_accent_container: L_ON_ACCENT_C,
            now: L_NOW,
            danger: L_DANGER,
            danger_bg: L_DANGER_BG,
            danger_border: L_DANGER_BORDER,
            warning: L_WARNING,
            warning_bg: L_WARNING_BG,
            warning_border: L_WARNING_BORDER,
            success: L_SUCCESS,
            success_bg: L_SUCCESS_BG,
            success_border: L_SUCCESS_BORDER,
            scrim: L_SCRIM,
            dropdown: L_DROPDOWN,
            dropdown_hover: L_DROPDOWN_HOVER,
            dropdown_border: L_DROPDOWN_BORDER,
            shadow_sm: L_SHADOW_SM,
            shadow_md: L_SHADOW_MD,
            shadow_lg: L_SHADOW_LG,
            scrollbar_thumb: L_SCROLLBAR,
            scrollbar_thumb_hover: L_SCROLLBAR_HOVER,
            press_ms: MOTION_PRESS_MS,
            popover_ms: MOTION_POPOVER_MS,
            modal_ms: MOTION_MODAL_MS,
            drawer_ms: MOTION_DRAWER_MS,
            view_ms: MOTION_VIEW_MS,
            check_ms: MOTION_CHECK_MS,
        }
    }
}

/// Installs the GM3 look; also used when the theme is toggled at runtime.
///
/// egui 0.38 keeps one [`egui::Style`] per [`egui::Theme`] and picks between
/// them with the context's theme preference (0.31 had a single global style).
/// Both theme styles are therefore installed with the same GM3 overrides, and
/// the preference is pinned to `dark` so the app's own toggle — not the OS —
/// decides which style is active (the 0.31 behaviour, where `set_style`
/// replaced the one and only style).
pub fn install(ctx: &egui::Context, dark: bool) {
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.set_style_of(egui::Theme::Dark, gm3_style(true));
    ctx.set_style_of(egui::Theme::Light, gm3_style(false));
    // Pixels-per-point is left to eframe: forcing 1.0 would ignore Windows
    // display scaling (125 % / 150 %) and render the UI physically tiny.
    install_fonts(ctx);
}

/// The GM3 [`egui::Style`] for one theme: the 0.31 token overrides, unchanged.
fn gm3_style(dark: bool) -> egui::Style {
    let t = tokens(dark);
    let mut style = egui::Style::default();
    style.visuals = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
    let v = &mut style.visuals;
    v.override_text_color = Some(t.text);
    v.panel_fill = t.canvas;
    v.faint_bg_color = t.surface;
    v.extreme_bg_color = t.canvas;
    v.widgets.noninteractive.bg_fill = t.canvas;
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, t.muted);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, t.border);
    v.widgets.inactive.bg_fill = t.surface;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, t.text2);
    v.widgets.hovered.bg_fill = t.hover;
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, t.accent);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, t.accent);
    v.widgets.active.bg_fill = t.accent_container;
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, t.on_accent_container);
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, t.accent);
    v.selection.bg_fill = t.accent_container;
    v.selection.stroke = Stroke::new(1.0_f32, t.accent);
    // 0.29.0 (P21): the text cursor renders in the accent colour of the
    // current theme (the reference caret treatment); blink/preview defaults
    // are kept.
    v.text_cursor.stroke.color = t.accent;
    style.spacing.item_spacing = Vec2::new(8.0, 5.0);
    style
}

/// DESIGN.md typography. The web shell uses the `Plus Jakarta Sans → Inter →
/// Segoe UI Variable Text → Segoe UI` stack (see `src/app.css`); egui keeps its
/// bundled offline fonts. P12: Inter family is installed as the proportional font
/// (bundled TTF), while `Monospace` (Hack) remains for tabular figures in time
/// gutters and numerals.
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    // P12: 0.27.0 — the reference design system's UI face (the Inter family,
    // OFL-licensed, `packaging/fonts/Inter-Regular.ttf` + `packaging/fonts/OFL.txt`)
    // becomes the proportional family. `Monospace` (Hack) stays first in the
    // monospace list so the tabular-figure numerals (time gutters, countdowns,
    // the P10 date badges) keep their aligned digit columns.
    fonts.font_data.insert(
        "Inter".to_owned(),
        std::sync::Arc::new(egui::FontData::from_static(&INTER_TTF)),
    );
    fonts
        .families
        .get_mut(&egui::FontFamily::Proportional)
        .unwrap()
        .insert(0, "Inter".to_owned());
    fonts
        .families
        .get_mut(&egui::FontFamily::Monospace)
        .unwrap()
        .insert(0, "Hack".to_owned());
    ctx.set_fonts(fonts);
}

const INTER_TTF: &[u8] = include_bytes!("../packaging/fonts/Inter-Regular.ttf");

fn txt(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into()).size(size).color(color)
}

fn strong(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into()).size(size).color(color).strong()
}

/// Tabular figures (DESIGN.md): the monospace family keeps digit columns aligned.
fn num(s: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(s.into()).font(FontId::monospace(size)).color(color)
}

/// P13: 0.27.0 — the `:focus-visible` ring (the reference design system draws
/// a 2 px accent ring with a 2 px offset around focused high-value controls).
/// egui has no global focus-ring style API, so the ring is painted manually
/// with the widget's painter *after* the content (high z within the frame)
/// and only while `focused`. Applied to the named surfaces only — the
/// search pill (which doubles as the command-palette query field), the
/// quick-add title field, and the modal dialog inputs.
fn draw_focus_ring(ui: &egui::Ui, widget_rect: egui::Rect, focused: bool, t: &Tokens) {
    if !focused || widget_rect.width() <= 0.0 || widget_rect.height() <= 0.0 {
        return;
    }
    // 2 px offset (expand each side by 2) + 2 px stroke, matching the
    // reference ring geometry; the `Outside` stroke kind keeps the ring
    // entirely clear of the control's own border.
    let ring = widget_rect.expand(2.0);
    ui.painter()
        .rect_stroke(ring, 2.0, egui::Stroke::new(2.0, t.accent), egui::StrokeKind::Outside);
}

/// Draws one frame. egui 0.38 hands the app the root [`egui::Ui`] (no margin,
/// no background) instead of a bare [`egui::Context`]: the panels are shown
/// into that `Ui`, and — unlike 0.31, where the central panel did not consume
/// the root cursor — the `CentralPanel` must come **last**, after every edge
/// panel. The status bar and the detail panel therefore no longer overlap the
/// central area; it ends exactly where they begin.
pub fn draw(ui: &mut egui::Ui, app: &mut GCalendarApp) {
    let t = tokens(app.dark);
    // The windows (palette, dialogs, toasts) are ctx-shown, as before.
    let ctx = ui.ctx().clone();
    // 0.36.0 (P36): the sidebar calendar rows repaint below in this frame;
    // start clean so a hidden sidebar never leaves stale drop targets.
    app.calendar_row_rects.clear();
    // 0.37.0: drop inline task-edit temp data whose task vanished (sync
    // reload / account removal / backup restore) so the transient map does not
    // grow across the session.
    purge_orphan_task_edit_temps(&ctx, &app.tasks);

    // Task D32: viewport-width-driven sidebar auto-collapse.
    // When the viewport is narrower than 720 px, the sidebar is visually
    // collapsed but the stored `sidebar_open` flag is NEVER written back.
    // Widening the window restores the stored state.
    let viewport_width = ctx.viewport_rect().size().x;
    let sidebar_visibly_open = app.sidebar_open && !crate::sidebar_auto_collapsed(viewport_width);

    // 0.26.0 (P4–P7): the panel-motion family resolves its shared state once
    // per frame — one eased value per surface over the tier's drawer/view
    // duration. [`PanelAnim::frame_value`] owns the settle and the 16 ms
    // repaint loop (the settings-drawer pattern), so no panel grows a bespoke
    // timer; Off (0 ms) resolves to the target instantly — zero animation,
    // no repaint loop.
    let durations = motion_durations(&t, app.animation);
    let drawer_ms = durations[MOTION_IDX_DRAWER];
    let view_ms = durations[MOTION_IDX_VIEW];

    // P4: the sidebar edge-detects the STORED `sidebar_open` flag — the D32
    // auto-collapse (viewport resize) stays a hard cut and never animates, so
    // the floor logic at `sidebar_auto_collapsed` is untouched. While the
    // viewport is forcing the hard cut, retargets are skipped too — no
    // animation state (or repaint loop) is restarted behind the closed panel.
    if !crate::sidebar_auto_collapsed(viewport_width) {
        app.sidebar_anim.retarget(app.sidebar_open);
    }
    let sidebar_v = app.sidebar_anim.frame_value(&ctx, drawer_ms);
    let sidebar_w = if crate::sidebar_auto_collapsed(viewport_width) {
        0.0
    } else {
        SIDEBAR_WIDTH * sidebar_v
    };

    // P5: the tasks rail edge-detects its stored flag the same way.
    app.rail_anim.retarget(app.tasks_rail_open);
    let rail_v = app.rail_anim.frame_value(&ctx, drawer_ms);
    let rail_w = TASKS_RAIL_WIDTH * rail_v;

    // Task D4: 68 px topbar (brand chip, editable title, search pill, state cluster).
    egui::Panel::top("header").exact_size(68.0).show(ui, |ui| header(ui, app, &t));

    // P4: the sidebar slides/collapses over its width — the central panel
    // reflows every animation frame (the accepted SidePanel pattern). The D32
    // floor keeps the centre ≥ 496 px whenever the sidebar is visibly open
    // (720 − 224), so the expansion never squeezes it below
    // `CENTRAL_MIN_WIDTH_PX`.
    if sidebar_w > MOTION_EPS_PX {
        egui::Panel::left("sidebar")
            .exact_size(sidebar_w)
            .show(ui, |ui| {
                // Full tier: the content drifts −20 px while collapsing (ref
                // translateX(-20px), clipped by the panel edge); Minimal
                // degrades to opacity-only (ref minimal block: transform
                // none). Off never gets here with v < 1.
                let (drift, opacity) = match app.animation {
                    crate::MotionMode::Full => (-PANEL_CONTENT_DRIFT_PX * (1.0 - sidebar_v), 1.0),
                    // P14: Reduced strips the transform (the reference's
                    // reduced-motion block keeps only the opacity fade).
                    crate::MotionMode::Minimal | crate::MotionMode::Reduced => (0.0, sidebar_v),
                    crate::MotionMode::Off => (0.0, 1.0),
                };
                let stage = ui.available_rect_before_wrap();
                motion_stage(ui, "sidebar_stage", stage, drift, opacity, |ui| {
                    sidebar(ui, app, &t)
                });
            });
    }
    let detail_id = app.selected.clone();
    // D11: when the tasks rail is open and the edge panels would squeeze the
    // central grid below the floor, the detail panel yields (selection-
    // transient) so the persistent rail + grid keep their space.
    // 0.26.0 (P5): the rule is respected DURING the rail animation — a
    // collapsing rail keeps claiming its animated width until it is fully
    // gone, so the detail panel does not pop back in mid-slide.
    let detail_yields = detail_yields_to_tasks_rail(
        app.tasks_rail_open || rail_w > MOTION_EPS_PX,
        sidebar_visibly_open,
        viewport_width,
    );

    // P6: the detail panel slides in from the right edge (ref
    // gm3-drawer-right: translateX(100%)→0 + opacity 0.4→1 over drawer_ms).
    // Slide-in only — the close stays instant, the same accepted egui-side
    // deviation the settings drawer carries. The panel stays fully
    // interactable while it slides, and its layout space is reserved from the
    // first frame, so nothing is delayed.
    let detail_ev = detail_id
        .as_ref()
        .and_then(|id| app.events.iter().find(|e| &e.id == id).cloned());
    if detail_ev.is_none() {
        app.detail_anim.settle(false);
    } else if app.detail_anim.is_settled_closed() {
        app.detail_anim.retarget(true);
    }
    let detail_v = app.detail_anim.frame_value(&ctx, drawer_ms);

    egui::Panel::bottom("status").exact_size(20.0).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(strong(
                gcalendar_i18n::tr(&app.locale, "panel.operate").unwrap_or_default(),
                10.0,
                t.accent,
            ));
            let full = app.status_line.clone();
            // The 13-field line is truncated at narrow widths; the hover text
            // always carries the complete status.
            ui.add(egui::Label::new(txt(full.clone(), 10.0, t.muted)).truncate())
                .on_hover_text(full);
        });
    });

    if let Some(ev) = detail_ev
        && !detail_yields
    {
        // The panel can outgrow the window (5 reminders + attendees + conference
        // + editor), so it scrolls instead of clipping its bottom.
        egui::Panel::right("detail")
            .exact_size(DETAIL_PANEL_WIDTH)
            // 0.26.0 (P6): the panel's own frame becomes a transparent track —
            // the elevated surface (fill + border + shadow_lg) is the sliding
            // card below, so the whole drawer arrives from the screen edge.
            .frame(
                egui::Frame::default()
                    .fill(t.canvas)
                    .inner_margin(egui::Margin::same(0)),
            )
            .show(ui, |ui| {
                // The shadow reaches ~44 px past the panel edge (blur 32 +
                // offset 12); widen the clip that far left so the resting
                // elevation paints over the central area instead of being cut
                // off at the panel boundary. The bottom stays clipped — the
                // status bar keeps its own chrome.
                let clip = ui.clip_rect();
                ui.set_clip_rect(egui::Rect::from_min_size(
                    clip.min + egui::vec2(-DETAIL_SHADOW_REACH_PX, 0.0),
                    egui::vec2(clip.width() + DETAIL_SHADOW_REACH_PX, clip.height()),
                ));
                // Full: slide from the right + fade 0.4→1; Minimal: fade only
                // (ref minimal block: opacity 0→1, transform none); Off: v = 1.
                let (dx, opacity) = match app.animation {
                    crate::MotionMode::Full => (
                        DETAIL_PANEL_WIDTH * (1.0 - detail_v),
                        0.4 + 0.6 * detail_v,
                    ),
                    crate::MotionMode::Minimal | crate::MotionMode::Reduced => (0.0, detail_v),
                    crate::MotionMode::Off => (0.0, 1.0),
                };
                let stage = ui.available_rect_before_wrap();
                motion_stage(ui, "detail_stage", stage, dx, opacity, |ui| {
                    // shadow_lg on the panel frame — the undo-toast values
                    // (offset [0,12], blur 32). `surface` + border stand in for
                    // the reference's elevated bg (gcal has no elevated token,
                    // same note as the settings drawer); the 8/2 inner margin
                    // keeps the content inset the static panel used to give.
                    egui::Frame::default()
                        .fill(t.surface)
                        .stroke(Stroke::new(1.0, t.border))
                        .inner_margin(egui::Margin::symmetric(8, 2))
                        .shadow(egui::epaint::Shadow {
                            color: t.shadow_lg,
                            offset: [0, 12],
                            blur: 32,
                            spread: 0,
                        })
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    detail(&ctx, ui, app, &t, &ev);
                                });
                        });
                });
            });
    }

    // D11: the tasks right rail (264 px). Added after the detail panel so the
    // detail stays outermost (screen edge) and the rail sits between the detail
    // and the central grid; the CentralPanel stays last (see the module note).
    // 0.26.0 (P5): the rail slides/collapses over its width with the same
    // grammar as the sidebar.
    if rail_w > MOTION_EPS_PX {
        egui::Panel::right("tasks_rail")
            .exact_size(rail_w)
            .show(ui, |ui| {
                // Full: the content drifts +20 px while collapsing (ref
                // translateX(+20px)); Minimal degrades to opacity-only.
                let (drift, opacity) = match app.animation {
                    crate::MotionMode::Full => (PANEL_CONTENT_DRIFT_PX * (1.0 - rail_v), 1.0),
                    // P14: Reduced strips the transform (opacity fade only).
                    crate::MotionMode::Minimal | crate::MotionMode::Reduced => (0.0, rail_v),
                    crate::MotionMode::Off => (0.0, 1.0),
                };
                let stage = ui.available_rect_before_wrap();
                motion_stage(ui, "tasks_rail_stage", stage, drift, opacity, |ui| {
                    tasks_rail(ui, app, &t)
                });
            });
    }
    egui::CentralPanel::default().show(ui, |ui| {
        // 0.26.0 (P7): view-stage motion. A date navigation slides the stage
        // ±22 px with the 0.65→1 fade (`nav_dir` picks the direction); a view
        // switch fades 0.72→1. Minimal degrades both to the fade-soft; the
        // palette / quick-add / day-jump surfaces never pulse, so they stay
        // instant. The child stage is clipped by the central panel — the
        // shifted content never bleeds into the edge panels.
        let view_v = app.view_anim.frame_value(&ctx, view_ms);
        let (dx, opacity) = view_stage_motion(app.animation, app.nav_dir, view_v);
        let stage = ui.available_rect_before_wrap();
        motion_stage(ui, "view_stage", stage, dx, opacity, |ui| match app.view {
            ViewMode::Day => {
                let days = [app.anchor];
                week_day_grid(ui, app, &t, &days);
            }
            ViewMode::Week => {
                let days = week_days(app.anchor);
                week_day_grid(ui, app, &t, &days);
            }
            ViewMode::Month => {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| month_view(ui, app, &t));
            }
            ViewMode::Agenda => agenda_view(ui, app, &t),
        });
    });
    if app.palette_open {
        palette(&ctx, app, &t);
    }
    event_hover_preview(&ctx, app, &t);
    render_event_menu(&ctx, app, &t);
    if app.quickadd_open {
        quick_add(&ctx, app, &t);
    }
    if app.ics_import_open {
        ics_import_window(&ctx, app, &t);
    }
    if app.storage_prompt {
        storage_chooser(&ctx, app, &t);
    }
    if app.settings_open {
        settings_drawer(&ctx, app, &t);
    }
    // 0.24.0: the sync-log overlay panel (top-right of the main frame).
    if app.log_window {
        sync_log_panel(&ctx, app, &t);
    }
    migration_modal(&ctx, app, &t);
    backup_modal(&ctx, app, &t);
    reminder_editor_modal(&ctx, app, &t);
    calendar_delete_modal(&ctx, app, &t);
    template_delete_modal(&ctx, app, &t);
    recurring_delete_modal(&ctx, app, &t);
    calendar_form_modal(&ctx, app, &t);
    calendar_share_modal(&ctx, app, &t);
    make_recurring_modal(&ctx, app, &t);
    make_one_off_modal(&ctx, app, &t);
    conflicts_modal(&ctx, app, &t);
    if app.reminders_enabled && !app.notifications.is_empty() {
        reminder_toasts(&ctx, app, &t);
    }
    undo_toast(&ctx, app, &t);
}

/// Task D24 undo toast state: one slot at a time. `message_key` names the
/// mutation (`detail.event_moved|resized|deleted`, 0.15.0
/// `templates.deleted_undo` / `events.series_deleted_undo`), `revert`
/// restores the pre-change row through the existing persistence path.
pub struct UndoToast {
    pub message_key: &'static str,
    pub shown_at: std::time::Instant,
    pub revert: Box<dyn FnOnce(&mut GCalendarApp)>,
}

/// 5.5 s toast lifetime (design-copy D24).
const UNDO_TOAST_MS: u64 = 5_500;
/// 180 ms slide-up enter (`--dur-popover`); egui approximates translateY with
/// a Y-offset + alpha ramp.
const UNDO_TOAST_ENTER_MS: f32 = MOTION_POPOVER_MS as f32;
/// Approximate full toast height for the translateY(100%) start offset.
const UNDO_TOAST_SLIDE_PX: f32 = 56.0;
/// Floats `bottom-5` (20 px) above the window's bottom edge — exactly on top
/// of the 20 px status strip (UndoToast.svelte: `bottom-5`).
const UNDO_TOAST_BOTTOM_PX: f32 = 20.0;

/// Pure: the single slot is spent (the toast dismisses itself) after
/// [`UNDO_TOAST_MS`].
fn undo_toast_expired(elapsed_ms: u64) -> bool {
    elapsed_ms >= UNDO_TOAST_MS
}

/// Pure: eased 0..=1 enter progress — ease-out cubic over
/// [`UNDO_TOAST_ENTER_MS`] (the `gm3-toast-surface` 180 ms translateY ramp).
fn undo_toast_ease(elapsed_ms: f32) -> f32 {
    let p = (elapsed_ms / UNDO_TOAST_ENTER_MS).clamp(0.0, 1.0);
    1.0 - (1.0 - p).powi(3)
}

/// 0.20.0: the undo-toast enter progress over the resolved tier duration
/// (`Off` → 1.0 instant, `Minimal` → exact popover duration 120 ms). Pure.
fn undo_toast_ease_scaled(elapsed_ms: f32, duration_ms: u32) -> f32 {
    if duration_ms == 0 {
        return 1.0;
    }
    if duration_ms as f32 == UNDO_TOAST_ENTER_MS {
        return undo_toast_ease(elapsed_ms);
    }
    let p = (elapsed_ms / duration_ms as f32).clamp(0.0, 1.0);
    1.0 - (1.0 - p).powi(3)
}

/// Replaces the single undo-toast slot with a fresh message + revert closure.
fn push_undo_toast(
    app: &mut GCalendarApp,
    message_key: &'static str,
    revert: impl FnOnce(&mut GCalendarApp) + 'static,
) {
    app.undo_toast = Some(UndoToast {
        message_key,
        shown_at: std::time::Instant::now(),
        revert: Box::new(revert),
    });
}

/// Pure: put a moved/resized event's pre-drag instants back into the
/// in-memory snapshot. Returns the restored row for the persistence path;
/// `None` when the event vanished from the snapshot (a sync reload replaced
/// it mid-undo — nothing to restore).
fn restore_event_range_in(events: &mut Vec<Event>, prev: &Event) -> Option<Event> {
    let idx = events.iter().position(|e| e.id == prev.id)?;
    events[idx].start = prev.start;
    events[idx].end = prev.end;
    Some(events[idx].clone())
}

/// Restores an event's pre-drag start/end and re-persists it. The revert's
/// update op queues *behind* the move/resize op (same `op-{id}-update` shape),
/// so the outbox replays both and Google ends on the pre-drag range.
fn restore_event_range(app: &mut GCalendarApp, prev: &Event) {
    if let Some(updated) = restore_event_range_in(&mut app.events, prev) {
        app.persist_event_update(&updated);
    }
}

/// 0.36.0 (P36): put a calendar-moved event's pre-drag calendar back into the
/// in-memory snapshot. Returns the restored row for the persistence path;
/// `None` when the event vanished from the snapshot.
fn restore_event_calendar_in(events: &mut Vec<Event>, prev: &Event) -> Option<Event> {
    let idx = events.iter().position(|e| e.id == prev.id)?;
    events[idx].calendar_id = prev.calendar_id.clone();
    Some(events[idx].clone())
}

/// Restores an event's pre-drag calendar and re-persists it. The revert's
/// move op queues *behind* the original move (same `op-{id}-move` shape), so
/// the outbox replays both and Google ends on the pre-drag calendar.
fn restore_event_calendar(app: &mut GCalendarApp, prev: &Event, moved_to: &str) {
    if let Some(updated) = restore_event_calendar_in(&mut app.events, prev) {
        app.persist_event_move_calendar(moved_to, &updated);
    }
}

/// Pure: put a deleted event back into the in-memory snapshot with the
/// tombstone cleared — replace the row when one is present (defensive: the
/// delete removed it, a sync reload would filter it), else append it.
fn restore_deleted_event_in(events: &mut Vec<Event>, prev: &Event) -> Event {
    let mut restored = prev.clone();
    restored.deleted_at = None;
    match events.iter().position(|e| e.id == restored.id) {
        Some(idx) => events[idx] = restored.clone(),
        None => events.push(restored.clone()),
    }
    restored
}

/// 0.37.0: put a deleted task back into the in-memory snapshot with the
/// tombstone cleared — replace the row when one is present, else append it.
fn restore_deleted_task_in(tasks: &mut Vec<Task>, prev: &Task) -> Task {
    let mut restored = prev.clone();
    restored.deleted_at = None;
    match tasks.iter().position(|t| t.id == restored.id) {
        Some(idx) => tasks[idx] = restored.clone(),
        None => tasks.push(restored.clone()),
    }
    restored
}

/// 0.37.0: queued task `delete` ops matching a restored Google task's external
/// id — dropped by the undo revert so the next sync cannot erase the restored
/// task remotely.
fn cancel_task_delete_op_seqs(
    ops: &[(i64, String, String, String)],
    external_id: &str,
) -> Vec<i64> {
    ops.iter()
        .filter(|(_, entity, entity_id, action)| {
            entity == "task" && action == "delete" && entity_id == external_id
        })
        .map(|(seq, _, _, _)| *seq)
        .collect()
}

/// 0.37.0: remove the transient task-edit temp entries for one task id
/// (open flag, draft, checkbox animation anchor). Called on delete / undo.
fn purge_task_edit_temp(ctx: &egui::Context, task_id: &str) {
    ctx.data_mut(|d| {
        d.remove::<bool>(egui::Id::unique(("task_edit_open", task_id)));
        d.remove::<TaskEditDraft>(egui::Id::unique(("task_edit_draft", task_id)));
        d.remove::<Option<std::time::Instant>>(task_checkbox_anim_id(task_id));
    });
}

/// 0.37.0: prune inline-edit drafts whose task no longer exists in the loaded
/// task list. Scans TaskEditDraft temp values, so it catches sync reloads,
/// account removal and backup restore — not just the UI delete button.
fn purge_orphan_task_edit_temps(ctx: &egui::Context, tasks: &[Task]) {
    let drafts: Vec<TaskEditDraft> = ctx
        .data(|d| d.iter_temp_by_type::<TaskEditDraft>().cloned().collect());
    for draft in drafts {
        if draft.task_id.is_empty() || tasks.iter().any(|t| t.id == draft.task_id) {
            continue;
        }
        purge_task_edit_temp(ctx, &draft.task_id);
    }
}

/// Pure: which queued `delete` ops (outbox rows as `pending_ops` returns
/// them, narrowed to the fields the undo needs) must be dropped when the
/// deleted event comes back — otherwise the op would erase the restored row
/// from Google on the next sync. The delete op carries the Google id
/// (`delete_event_from_detail`), so the match is on the external id; the
/// restored row's own update op is enqueued after the cleanup.
fn cancel_delete_op_seqs(
    ops: &[(i64, String, String, String)], // (seq, entity, entity_id, action)
    external_id: &str,
) -> Vec<i64> {
    ops.iter()
        .filter(|(_, entity, entity_id, action)| {
            entity == "event" && action == "delete" && entity_id == external_id
        })
        .map(|(seq, _, _, _)| *seq)
        .collect()
}

/// Bottom-center fixed undo toast with inverse colors (`bg` = text-primary,
/// text = bg-canvas), rounded-xl, shadow-lg; content = message + "Undo"
/// (accent-container ink) + X close. Slides up on entry (alpha + Y ramp).
fn undo_toast(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let Some(toast) = app.undo_toast.as_ref() else {
        return;
    };
    let message_key = toast.message_key;
    let elapsed = toast.shown_at.elapsed();
    if undo_toast_expired(elapsed.as_millis() as u64) {
        app.undo_toast = None;
        return;
    }
    let lifetime = std::time::Duration::from_millis(UNDO_TOAST_MS);
    let popover_ms = motion_durations(t, app.animation)[MOTION_IDX_POPOVER];
    let eased = undo_toast_ease_scaled(elapsed.as_secs_f32() * 1000.0, popover_ms);
    let alpha = eased;
    let slide_y = (1.0 - eased) * UNDO_TOAST_SLIDE_PX;

    if eased < 1.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    } else {
        ctx.request_repaint_after(lifetime - elapsed);
    }

    let bg = t.text.gamma_multiply(alpha);
    let fg = t.canvas.gamma_multiply(alpha);
    let action_fg = t.accent_container.gamma_multiply(alpha);
    let shadow = t.shadow_lg.gamma_multiply(alpha);
    let message = gcalendar_i18n::tr(&app.locale, message_key).unwrap_or_default();
    let undo_label = gcalendar_i18n::tr(&app.locale, "common.undo").unwrap_or_default();
    let close_label = gcalendar_i18n::tr(&app.locale, "popover.close").unwrap_or_default();

    let mut do_undo = false;
    let mut dismiss = false;
    egui::Area::new(egui::Id::unique("undo_toast"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -UNDO_TOAST_BOTTOM_PX + slide_y])
        .interactable(true)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(bg)
                .corner_radius(12.0)
                .inner_margin(egui::Margin::symmetric(16, 10))
                .shadow(egui::epaint::Shadow {
                    color: shadow,
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        ui.label(txt(message.clone(), 13.0, fg));
                        if ui
                            .add(
                                egui::Button::new(strong(undo_label.clone(), 13.0, action_fg))
                                    .frame(false),
                            )
                            .clicked()
                        {
                            do_undo = true;
                        }
                        if ui
                            .add(egui::Button::new(txt("✕", 12.0, fg)).frame(false))
                            .on_hover_text(close_label.clone())
                            .clicked()
                        {
                            dismiss = true;
                        }
                    });
                });
        });

    if do_undo {
        if let Some(toast) = app.undo_toast.take() {
            (toast.revert)(app);
        }
    } else if dismiss {
        app.undo_toast = None;
    }
}

#[cfg(test)]
mod undo_toast_tests {
    use super::*;

    fn ev(id: &str, start: &str, end: &str) -> Event {
        Event {
            id: id.into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Undo me".into(),
            description: None,
            location: None,
            start: start.parse().unwrap(),
            end: end.parse().unwrap(),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn toast_slot_expires_after_5500_ms() {
        assert!(!undo_toast_expired(0));
        assert!(!undo_toast_expired(5_499));
        assert!(undo_toast_expired(5_500));
        assert!(undo_toast_expired(6_000));
    }

    #[test]
    fn enter_ease_is_a_180_ms_ease_out_cubic_ramp() {
        assert_eq!(undo_toast_ease(0.0), 0.0);
        // monotonic rise inside the window
        let mut prev = 0.0;
        for ms in [30.0, 60.0, 90.0, 120.0, 150.0] {
            let v = undo_toast_ease(ms);
            assert!(v > prev && v < 1.0, "{ms} ms -> {v}");
            prev = v;
        }
        // settled (and clamped) once the 180 ms ramp is over
        assert_eq!(undo_toast_ease(180.0), 1.0);
        assert_eq!(undo_toast_ease(1_000.0), 1.0);
    }

    #[test]
    fn range_revert_restores_the_pre_drag_instants() {
        let original = ev("e1", "2026-12-18T10:00:00Z", "2026-12-18T11:00:00Z");
        let mut moved = original.clone();
        moved.start = "2026-12-18T10:30:00Z".parse().unwrap();
        moved.end = "2026-12-18T11:30:00Z".parse().unwrap();
        let mut events = vec![moved];
        let restored = restore_event_range_in(&mut events, &original).unwrap();
        assert_eq!(events[0].start, original.start);
        assert_eq!(events[0].end, original.end);
        assert_eq!(restored.start, original.start);
        // the event vanished mid-undo (a sync reload replaced it): no restore
        assert!(restore_event_range_in(&mut vec![], &original).is_none());
    }

    #[test]
    fn delete_revert_reinserts_the_row_with_the_tombstone_cleared() {
        let mut deleted = ev("e1", "2026-12-18T10:00:00Z", "2026-12-18T11:00:00Z");
        deleted.deleted_at = Some(Utc::now());
        // a sync reload filtered the tombstoned row: the revert appends it
        let mut events: Vec<Event> = vec![];
        let restored = restore_deleted_event_in(&mut events, &deleted);
        assert_eq!(events.len(), 1);
        assert!(restored.deleted_at.is_none());
        assert!(events[0].deleted_at.is_none());
        // a stale row with the same id is replaced, not duplicated
        events[0].summary = "stale".into();
        let again = restore_deleted_event_in(&mut events, &deleted);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "Undo me");
        assert!(again.deleted_at.is_none());
    }

    #[test]
    fn delete_undo_cancels_only_the_matching_delete_op() {
        let ops: Vec<(i64, String, String, String)> = vec![
            (1, "event".into(), "g-9".into(), "delete".into()), // the op to drop
            (2, "event".into(), "g-9".into(), "update".into()), // restored row's own op
            (3, "event".into(), "g-8".into(), "delete".into()), // another event's delete
            (4, "task".into(), "g-9".into(), "delete".into()),  // not an event
        ];
        assert_eq!(cancel_delete_op_seqs(&ops, "g-9"), vec![1]);
        // a local-only event never had a delete op: nothing to cancel
        assert!(cancel_delete_op_seqs(&ops, "local-1").is_empty());
    }
}

/// In-app reminder notifications (FR-9): one card per due reminder with
/// open / join / snooze / dismiss actions. Fired reminders are deduplicated in
/// the store, so a reminder never pops twice for the same occurrence.
fn reminder_toasts(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let mut dismiss: Option<usize> = None;
    let mut snooze: Option<usize> = None;
    let mut open: Option<String> = None;
    let mut join: Option<String> = None;
    egui::Window::new(gcalendar_i18n::tr(&app.locale, "up_next").unwrap_or_default())
        .default_pos([640.0, 60.0])
        .resizable(false)
        .collapsible(false)
        .show(ctx, |ui| {
            for (i, n) in app.notifications.iter().enumerate() {
                ui.group(|ui| {
                    ui.label(strong(n.title.clone(), 12.0, t.text));
                    let when = if n.all_day {
                        gcalendar_i18n::format_datetime(
                            &app.locale,
                            &n.when,
                            gcalendar_i18n::DateFormat::Short,
                        )
                    } else {
                        app.hm(&n.when)
                    };
                    ui.label(txt(when, 11.0, t.muted));
                    ui.horizontal(|ui| {
                        if ui
                            .small_button(txt(gcalendar_i18n::tr(&app.locale, "editor.summary").unwrap_or_default(), 11.0, t.accent))
                            .clicked()
                        {
                            open = Some(n.event_id.clone());
                        }
                        if let (Some(url), Some(label)) = (&n.join_url, &n.join_label) {
                            if ui
                                .small_button(txt(gcalendar_i18n::tr(&app.locale, "join").unwrap_or_default(), 11.0, t.accent))
                                .on_hover_text(format!("{label}: {url}"))
                                .clicked()
                            {
                                join = Some(url.clone());
                            }
                        }
                        if ui
                            .small_button(txt(gcalendar_i18n::tr(&app.locale, "snooze").unwrap_or_default(), 11.0, t.text2))
                            .clicked()
                        {
                            snooze = Some(i);
                        }
                        if ui
                            .small_button(txt(gcalendar_i18n::tr(&app.locale, "conflict.dismiss").unwrap_or_default(), 11.0, t.muted))
                            .clicked()
                        {
                            dismiss = Some(i);
                        }
                    });
                });
                ui.add_space(3.0);
            }
        });
    if let Some(id) = open {
        app.selected = Some(id);
        app.selected_occurrence = None;
        app.notifications.clear();
    }
    if let Some(url) = join {
        crate::open_https(&url);
        app.notifications.clear();
    }
    if let Some(i) = snooze {
        app.snooze_notification(i);
    }
    if let Some(i) = dismiss {
        app.dismiss_notification(i);
    }
}

/// 0.22.0: the storage chooser's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
pub(crate) fn storage_chooser_area_id() -> egui::Id {
    egui::Id::unique("storage-chooser-window")
}

/// First-run / "Change…" modal: pick where the SQLite store lives (spec §5.4).
/// Nothing is written until the user confirms, so a fresh install stays clean
/// until the choice is made.
fn storage_chooser(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let locale = app.locale.clone();
    let spec = ModalSpec {
        id: storage_chooser_area_id(),
        title_key: "storage.title",
        pos: [320.0, 180.0],
        min_width: 0.0,
        max_width: None,
        close_on_outside: false,
    };
    let mut confirm = false;
    let mut cancel = false;
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
        ui.add_space(2.0);
        for loc in crate::storage::DataLocation::ALL {
            let path = loc.dir().map(|p| p.display().to_string()).unwrap_or_default();
            let label = gcalendar_i18n::tr(
                &app.locale,
                match loc {
                    crate::storage::DataLocation::GlobalAppData => "storage.option.global",
                    crate::storage::DataLocation::UserAppData => "storage.option.user",
                    crate::storage::DataLocation::Portable => "storage.option.portable",
                },
            )
            .unwrap_or_default();
            let selected = app.storage_pending == loc;
            if ui
                .selectable_label(selected, strong(label.clone(), 12.0, t.text))
                .clicked()
            {
                app.storage_pending = loc;
            }
            let desc_key = match loc {
                crate::storage::DataLocation::GlobalAppData => "storage.desc.global",
                crate::storage::DataLocation::UserAppData => "storage.desc.user",
                crate::storage::DataLocation::Portable => "storage.desc.portable",
            };
            let tpl = gcalendar_i18n::tr(&app.locale, desc_key).unwrap_or_default();
            ui.add(
                egui::Label::new(
                    txt(gcalendar_i18n::fmt_msg(&tpl, &[&path]), 11.0, t.muted),
                )
                .wrap(),
            );
            ui.add_space(4.0);
        }
        ui.separator();
        let note =
            gcalendar_i18n::tr(&app.locale, "storage.note").unwrap_or_default();
        ui.add(egui::Label::new(txt(note, 11.0, t.muted)).wrap());
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .button(
                    strong(
                        gcalendar_i18n::tr(&app.locale, "storage.confirm").unwrap_or_default(),
                        12.0,
                        t.text,
                    ),
                )
                .clicked()
            {
                confirm = true;
            }
            if ui
                .button(gcalendar_i18n::tr(&app.locale, "storage.cancel").unwrap_or_default())
                .clicked()
            {
                cancel = true;
            }
        });
    });
    if confirm {
        app.confirm_storage_choice();
    } else if (cancel || result.chrome_close_clicked) && app.data_dir.is_none() {
        // No store chosen: keep running on the in-memory demo snapshot but stop
        // asking on every frame.
        app.storage_prompt = false;
        app.status_line = app.build_status_line();
    }
}

// ------------------------------------------------------ demo data migration

/// Transient state for the demo → Google dialog. It lives in egui's persisted
/// frame data (like `RecurrenceDraft`) so the app model and its startup code do
/// not need a parallel set of UI-only fields.
#[derive(Clone, Default)]
pub struct MigrationModal {
    open: bool,
    dismissed: bool,
    confirm: Option<MigrationAction>,
    result: Option<gcalendar_db::MigrationResult>,
    error: Option<String>,
    job: std::sync::Arc<std::sync::Mutex<MigrationJob>>,
}

/// Transient state for the calendar default reminders editor modal.
/// Follows the same egui-persisted-data pattern as `MigrationModal`.
#[derive(Clone, Default)]
struct ReminderEditorModal {
    open: bool,
    calendar_id: Option<String>,
    calendar_name: String,
    timed_reminders: Vec<ReminderDraft>,
    all_day_reminders: Vec<ReminderDraft>,
    busy: bool,
    error: Option<String>,
    saved_flash: bool,
}

/// One reminder row being edited in the modal.
#[derive(Clone)]
struct ReminderDraft {
    amount: i64,
    unit: gcalendar_core::models::ReminderUnit,
    method: gcalendar_core::models::ReminderMethod,
}

impl Default for ReminderDraft {
    fn default() -> Self {
        Self {
            amount: 15,
            unit: gcalendar_core::models::ReminderUnit::Minute,
            method: gcalendar_core::models::ReminderMethod::Popup,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MigrationAction {
    Promote,
    Discard,
}

impl MigrationAction {
    fn promote(self) -> bool {
        self == Self::Promote
    }
}

#[derive(Clone, Default)]
struct MigrationJob {
    busy: bool,
    outcome: Option<Result<gcalendar_db::MigrationResult, String>>,
}

fn migration_modal_id() -> egui::Id {
    egui::Id::unique("demo-migration-modal")
}

/// 0.22.0: the demo-migration modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn migration_area_id() -> egui::Id {
    egui::Id::unique("demo-migration-window")
}

fn migration_inventory(app: &GCalendarApp) -> gcalendar_core::migration::DemoInventory {
    gcalendar_core::migration::classify_demo_rows(
        &app.calendars,
        &app.events,
        &app.task_lists,
        &app.tasks,
    )
}

fn has_demo_rows(inventory: &gcalendar_core::migration::DemoInventory) -> bool {
    !inventory.calendars.is_empty()
        || !inventory.events.is_empty()
        || !inventory.task_lists.is_empty()
        || !inventory.tasks.is_empty()
}

/// Manual entry point in the settings/sidebar section. Automatic presentation
/// happens after the first account with tokens appears (see `migration_modal`).
fn open_migration_modal(ctx: &egui::Context) {
    let id = migration_modal_id();
    reset_modal_anim_start(ctx, migration_area_id());
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<MigrationModal>(id))
        .unwrap_or_default();
    modal.open = true;
    modal.dismissed = false;
    modal.confirm = None;
    modal.result = None;
    modal.error = None;
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

fn apply_migration_outcome(
    app: &mut GCalendarApp,
    modal: &mut MigrationModal,
    outcome: Result<gcalendar_db::MigrationResult, String>,
) {
    match outcome {
        Ok(result) => {
            modal.result = Some(result);
            modal.error = None;
            // Promotion flips provenance; discard removes rows. Both need the
            // same full snapshot refresh so no deleted/promoted row lingers.
            app.reload_from_db();
        }
        Err(error) => modal.error = Some(error),
    }
}

fn start_migration(
    ctx: &egui::Context,
    app: &mut GCalendarApp,
    modal: &mut MigrationModal,
    action: MigrationAction,
) {
    modal.confirm = None;
    modal.result = None;
    modal.error = None;
    let Some(db) = app.db.as_ref() else {
        modal.error = Some(
            gcalendar_i18n::tr(&app.locale, "login.no_db")
                .unwrap_or_else(|| "login.no_db".into()),
        );
        return;
    };
    let path = db.path().map(str::to_string);
    if let Some(path) = path {
        {
            let mut job = modal.job.lock().unwrap_or_else(|p| p.into_inner());
            job.busy = true;
            job.outcome = None;
        }
        modal.open = true;
        let job = std::sync::Arc::clone(&modal.job);
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            let outcome = gcalendar_db::Db::open(&path)
                .and_then(|mut db| db.migrate_demo_rows(action.promote()))
                .map_err(|e| e.to_string());
            let mut job = job.lock().unwrap_or_else(|p| p.into_inner());
            job.outcome = Some(outcome);
            job.busy = false;
            drop(job);
            repaint.request_repaint();
        });
    } else {
        // Screenshot/test stores are in-memory and cannot be reopened by path.
        // Their transaction is small and runs against the existing connection.
        let outcome = app
            .db
            .as_mut()
            .expect("db checked above")
            .migrate_demo_rows(action.promote())
            .map_err(|e| e.to_string());
        apply_migration_outcome(app, modal, outcome);
    }
}

/// Post-sign-in demo-data prompt, also available on demand from the sidebar.
/// The first click only selects an action; a second, explicit confirmation is
/// required before the transactional executor runs.
fn migration_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = migration_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<MigrationModal>(id))
        .unwrap_or_default();

    let outcome = {
        let mut job = modal.job.lock().unwrap_or_else(|p| p.into_inner());
        job.outcome.take()
    };
    if let Some(outcome) = outcome {
        apply_migration_outcome(app, &mut modal, outcome);
    }
    let busy = modal.job.lock().unwrap_or_else(|p| p.into_inner()).busy;
    let inventory = migration_inventory(app);
    let demo_rows = has_demo_rows(&inventory);

    let was_open = modal.open;
    if !demo_rows && modal.result.is_none() && !busy {
        modal.open = false;
    }
    // Minimal automatic trigger: the first successful sign-in refreshes
    // `has_tokens`; never stack this behind the first-run storage chooser.
    if demo_rows
        && app.has_tokens
        && !app.storage_prompt
        && !modal.dismissed
        && modal.result.is_none()
    {
        modal.open = true;
    }
    if modal.open && !was_open {
        reset_modal_anim_start(ctx, migration_area_id());
    }

    if modal.open {
        let locale = app.locale.clone();
        let mut start = None;
        let mut back = false;
        let mut defer = false;
        let mut close = false;
        let events = inventory.events.len().to_string();
        let tasks = inventory.tasks.len().to_string();
        let spec = ModalSpec {
            id: migration_area_id(),
            title_key: "migration.title",
            pos: [340.0, 160.0],
            min_width: 0.0,
            max_width: None,
            close_on_outside: false,
        };
        let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            if busy {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(txt(
                        gcalendar_i18n::tr(&app.locale, "migration.busy")
                            .unwrap_or_default(),
                        12.0,
                        t.muted,
                    ));
                });
                ui.horizontal(|ui| {
                    ui.add_enabled(
                        false,
                        egui::Button::new(
                            gcalendar_i18n::tr(&app.locale, "migration.promote")
                                .unwrap_or_default(),
                        ),
                    );
                    ui.add_enabled(
                        false,
                        egui::Button::new(
                            gcalendar_i18n::tr(&app.locale, "migration.discard")
                                .unwrap_or_default(),
                        ),
                    );
                });
            } else if let Some(result) = modal.result {
                let (key, count) = if result.promoted > 0 {
                    ("migration.promoted", result.promoted)
                } else if result.discarded > 0 {
                    ("migration.discarded", result.discarded)
                } else {
                    ("migration.noop", 0)
                };
                let template = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
                let count = count.to_string();
                ui.add(
                    egui::Label::new(txt(
                        gcalendar_i18n::fmt_msg(&template, &[&count]),
                        12.0,
                        t.text2,
                    ))
                    .wrap(),
                );
                if ui
                    .button(txt(
                        gcalendar_i18n::tr(&app.locale, "migration.close")
                            .unwrap_or_default(),
                        12.0,
                        t.accent,
                    ))
                    .clicked()
                {
                    close = true;
                }
            } else if let Some(action) = modal.confirm {
                let key = if action.promote() {
                    "migration.confirm_promote"
                } else {
                    "migration.confirm_discard"
                };
                let template = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
                ui.add(
                    egui::Label::new(txt(
                        gcalendar_i18n::fmt_msg(&template, &[&events, &tasks]),
                        12.0,
                        t.text2,
                    ))
                    .wrap(),
                );
                ui.horizontal(|ui| {
                    if ui
                        .button(txt(
                            gcalendar_i18n::tr(&app.locale, "migration.confirm")
                                .unwrap_or_default(),
                            12.0,
                            t.accent,
                        ))
                        .clicked()
                    {
                        start = Some(action);
                    }
                    if ui
                        .button(
                            gcalendar_i18n::tr(&app.locale, "migration.cancel")
                                .unwrap_or_default(),
                        )
                        .clicked()
                    {
                        back = true;
                    }
                });
            } else {
                ui.add(
                    egui::Label::new(txt(
                        gcalendar_i18n::tr(&app.locale, "migration.description")
                            .unwrap_or_default(),
                        12.0,
                        t.text2,
                    ))
                    .wrap(),
                );
                let template =
                    gcalendar_i18n::tr(&app.locale, "migration.counts").unwrap_or_default();
                ui.label(txt(
                    gcalendar_i18n::fmt_msg(&template, &[&events, &tasks]),
                    12.0,
                    t.text,
                ));
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .button(txt(
                            gcalendar_i18n::tr(&app.locale, "migration.promote")
                                .unwrap_or_default(),
                            12.0,
                            t.accent,
                        ))
                        .clicked()
                    {
                        modal.confirm = Some(MigrationAction::Promote);
                    }
                    if ui
                        .button(txt(
                            gcalendar_i18n::tr(&app.locale, "migration.discard")
                                .unwrap_or_default(),
                            12.0,
                            t.now,
                        ))
                        .clicked()
                    {
                        modal.confirm = Some(MigrationAction::Discard);
                    }
                    if ui
                        .button(
                            gcalendar_i18n::tr(&app.locale, "migration.later")
                                .unwrap_or_default(),
                        )
                        .clicked()
                    {
                        defer = true;
                    }
                });
            }
            if let Some(error) = &modal.error {
                let template =
                    gcalendar_i18n::tr(&app.locale, "migration.failed").unwrap_or_default();
                ui.add(
                    egui::Label::new(txt(
                        gcalendar_i18n::fmt_msg(&template, &[error]),
                        11.0,
                        t.now,
                    ))
                    .wrap(),
                );
            }
        });

        if back {
            modal.confirm = None;
        }
        if defer || result.chrome_close_clicked {
            modal.open = false;
            modal.dismissed = true;
            modal.confirm = None;
            modal.error = None;
        }
        if close {
            modal.open = false;
            modal.dismissed = false;
            modal.result = None;
            modal.error = None;
        }
        if let Some(action) = start {
            start_migration(ctx, app, &mut modal, action);
        }
    }

    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// Unique ID for the reminder editor modal's persisted state.
fn reminder_editor_modal_id() -> egui::Id {
    egui::Id::unique("reminder-editor-modal")
}

/// 0.22.0: the reminder-editor modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn reminder_editor_area_id() -> egui::Id {
    egui::Id::unique("reminder-editor-window")
}

/// Open the reminder editor for a specific calendar.
fn open_reminder_editor_modal(ctx: &egui::Context, calendar_id: String, calendar_name: String) {
    let id = reminder_editor_modal_id();
    reset_modal_anim_start(ctx, reminder_editor_area_id());
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<ReminderEditorModal>(id))
        .unwrap_or_default();
    modal.open = true;
    modal.calendar_id = Some(calendar_id);
    modal.calendar_name = calendar_name;
    modal.timed_reminders.clear();
    modal.all_day_reminders.clear();
    modal.busy = false;
    modal.error = None;
    modal.saved_flash = false;
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// Load the current calendar default reminders into the modal for editing.
fn load_reminder_editor_modal(app: &GCalendarApp, modal: &mut ReminderEditorModal) {
    let Some(cal_id) = &modal.calendar_id else { return };
    let Some(db) = &app.db else { return };
    if let Ok(Some((timed, all_day))) = db.calendar_default_reminders(cal_id) {
        modal.timed_reminders = timed
            .into_iter()
            .map(|r| ReminderDraft {
                amount: r.amount,
                unit: r.unit,
                method: r.method,
            })
            .collect();
        modal.all_day_reminders = all_day
            .into_iter()
            .map(|r| ReminderDraft {
                amount: r.amount,
                unit: r.unit,
                method: r.method,
            })
            .collect();
    }
}

/// Calendar-defaults reminder cap guard: the Google API accepts at most 5
/// overrides per calendar, the same bound D35's [`EVENT_REMINDER_MAX`]
/// enforces per event — applied here per section (timed list ≤ 5, all-day
/// list ≤ 5, matching the modal's two-section structure). Pure — unit-tested.
fn check_reminders_cap(rows: &[ReminderDraft]) -> Result<(), &'static str> {
    if rows.len() > EVENT_REMINDER_MAX {
        return Err("validation.reminders_max");
    }
    Ok(())
}

/// Save the edited reminders to the staged settings.
fn save_reminder_editor_modal(app: &mut GCalendarApp, modal: &mut ReminderEditorModal) {
    let Some(cal_id) = &modal.calendar_id else { return };
    let Some(db) = &app.db else { return };
    // Belt-and-braces: the add buttons are disabled at the cap, so this
    // should be unreachable — but if a list somehow exceeds 5 rows, refuse
    // to stage it (the API would reject >5 overrides per calendar).
    if check_reminders_cap(&modal.timed_reminders).is_err()
        || check_reminders_cap(&modal.all_day_reminders).is_err()
    {
        modal.error = Some(
            gcalendar_i18n::tr(&app.locale, "validation.reminders_max").unwrap_or_default(),
        );
        return;
    }
    let timed: Vec<gcalendar_core::models::Reminder> = modal
        .timed_reminders
        .iter()
        .map(|d| gcalendar_core::models::Reminder {
            method: d.method,
            amount: d.amount,
            unit: d.unit,
        })
        .collect();
    let all_day: Vec<gcalendar_core::models::Reminder> = modal
        .all_day_reminders
        .iter()
        .map(|d| gcalendar_core::models::Reminder {
            method: d.method,
            amount: d.amount,
            unit: d.unit,
        })
        .collect();
    match db.stage_calendar_default_reminders(cal_id, &timed, &all_day) {
        Ok(()) => {
            modal.saved_flash = true;
            modal.error = None;
            // Flash the status line as well (like the shortcut hotkey row does).
            app.status_line = gcalendar_i18n::tr(&app.locale, "reminder_editor.saved").unwrap_or_default();
        }
        Err(e) => modal.error = Some(e.to_string()),
    }
}

/// Check if a calendar has staged reminders pending sync.
fn has_staged_reminders(app: &GCalendarApp, calendar_id: &str) -> bool {
    app.db
        .as_ref()
        .and_then(|db| db.staged_calendar_default_reminders().ok())
        .is_some_and(|staged| staged.iter().any(|(id, _, _)| id == calendar_id))
}

/// Format a reminder for preview display (e.g., "15 min before", "1 day before").
fn format_reminder_preview(app: &GCalendarApp, r: &ReminderDraft) -> String {
    let unit_str = match r.unit {
        gcalendar_core::models::ReminderUnit::Minute => {
            gcalendar_i18n::tr(&app.locale, "minutes_short").unwrap_or_default()
        }
        gcalendar_core::models::ReminderUnit::Hour => {
            gcalendar_i18n::tr(&app.locale, "hours_short").unwrap_or_default()
        }
        gcalendar_core::models::ReminderUnit::Day => {
            gcalendar_i18n::tr(&app.locale, "days_short").unwrap_or_default()
        }
        gcalendar_core::models::ReminderUnit::Week => {
            gcalendar_i18n::tr(&app.locale, "weeks_short").unwrap_or_default()
        }
    };
    let method_str = gcalendar_i18n::tr(
        &app.locale,
        if r.method == gcalendar_core::models::ReminderMethod::Email {
            "reminder_editor.method_email"
        } else {
            "reminder_editor.method_popup"
        },
    )
    .unwrap_or_default();
    format!("{} {} ({})", r.amount, unit_str, method_str)
}

/// Render the reminder editor modal.
fn reminder_editor_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = reminder_editor_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<ReminderEditorModal>(id))
        .unwrap_or_default();

    // Load data on first open
    if modal.open && modal.timed_reminders.is_empty() && modal.all_day_reminders.is_empty() {
        load_reminder_editor_modal(app, &mut modal);
    }

    if modal.open {
        let locale = app.locale.clone();
        let mut close = false;
        let mut save = false;

        let spec = ModalSpec {
            id: reminder_editor_area_id(),
            title_key: "reminder_editor.title",
            pos: [340.0, 160.0],
            min_width: 0.0,
            max_width: None,
            close_on_outside: false,
        };
        let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
                if modal.busy {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(txt(
                            gcalendar_i18n::tr(&app.locale, "migration.busy").unwrap_or_default(),
                            12.0,
                            t.muted,
                        ));
                    });
                } else {
                    // Timed reminders section
                    ui.label(strong(
                        gcalendar_i18n::tr(&app.locale, "reminder_editor.timed").unwrap_or_default(),
                        12.0,
                        t.text,
                    ));
                    ui.add_space(2.0);
                    let mut timed_remove_idx: Option<usize> = None;
                    for (i, draft) in modal.timed_reminders.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(txt(
                                gcalendar_i18n::tr(&app.locale, "reminder_editor.minutes").unwrap_or_default(),
                                11.0,
                                t.muted,
                            ));
                            let mut amount_str = draft.amount.to_string();
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut amount_str)
                                        .desired_width(48.0)
                                        .hint_text("15"),
                                )
                                .changed()
                            {
                                if let Ok(v) = amount_str.parse::<i64>() {
                                    if (0..=40320).contains(&v) {
                                        draft.amount = v;
                                    }
                                }
                            }
                            // Unit selector
                            egui::ComboBox::from_id_salt(("unit", i))
                                .selected_text(unit_name(app, draft.unit))
                                .show_ui(ui, |ui| {
                                    for u in [
                                        gcalendar_core::models::ReminderUnit::Minute,
                                        gcalendar_core::models::ReminderUnit::Hour,
                                        gcalendar_core::models::ReminderUnit::Day,
                                        gcalendar_core::models::ReminderUnit::Week,
                                    ] {
                                        ui.selectable_value(&mut draft.unit, u, unit_name(app, u));
                                    }
                                });
                            // Method selector
                            egui::ComboBox::from_id_salt(("method", i))
                                .selected_text(
                                    gcalendar_i18n::tr(
                                        &app.locale,
                                        if draft.method == gcalendar_core::models::ReminderMethod::Email {
                                            "reminder_editor.method_email"
                                        } else {
                                            "reminder_editor.method_popup"
                                        },
                                    )
                                    .unwrap_or_default(),
                                )
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.method,
                                        gcalendar_core::models::ReminderMethod::Popup,
                                        gcalendar_i18n::tr(&app.locale, "reminder_editor.method_popup").unwrap_or_default(),
                                    );
                                    ui.selectable_value(
                                        &mut draft.method,
                                        gcalendar_core::models::ReminderMethod::Email,
                                        gcalendar_i18n::tr(&app.locale, "reminder_editor.method_email").unwrap_or_default(),
                                    );
                                });
                            if ui
                                .small_button(txt(gcalendar_i18n::tr(&app.locale, "reminder_editor.remove").unwrap_or_default(), 11.0, t.now))
                                .clicked()
                            {
                                timed_remove_idx = Some(i);
                            }
                        });
                    }
                    if let Some(idx) = timed_remove_idx {
                        modal.timed_reminders.remove(idx);
                    }
                    // Add row — disabled at the 5-row cap (Google API bound),
                    // mirroring the D35 event editor's `at_cap` pattern.
                    let timed_at_cap = modal.timed_reminders.len() >= EVENT_REMINDER_MAX;
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !timed_at_cap,
                                egui::Button::new(txt(
                                    gcalendar_i18n::tr(&app.locale, "reminder_editor.add").unwrap_or_default(),
                                    11.0,
                                    t.accent,
                                )),
                            )
                            .clicked()
                        {
                            modal.timed_reminders.push(ReminderDraft {
                                amount: 15,
                                unit: gcalendar_core::models::ReminderUnit::Minute,
                                method: gcalendar_core::models::ReminderMethod::Popup,
                            });
                        }
                    });
                    if timed_at_cap {
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(txt(
                                gcalendar_i18n::tr(&app.locale, "validation.reminders_max").unwrap_or_default(),
                                10.5,
                                t.muted,
                            ))
                            .wrap(),
                        );
                    }
                    ui.add_space(8.0);

                    // All-day reminders section
                    ui.label(strong(
                        gcalendar_i18n::tr(&app.locale, "reminder_editor.all_day").unwrap_or_default(),
                        12.0,
                        t.text,
                    ));
                    ui.add_space(2.0);
                    let mut allday_remove_idx: Option<usize> = None;
                    for (i, draft) in modal.all_day_reminders.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(txt(
                                gcalendar_i18n::tr(&app.locale, "reminder_editor.minutes").unwrap_or_default(),
                                11.0,
                                t.muted,
                            ));
                            let mut amount_str = draft.amount.to_string();
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut amount_str)
                                        .desired_width(48.0)
                                        .hint_text("1440"),
                                )
                                .changed()
                            {
                                if let Ok(v) = amount_str.parse::<i64>() {
                                    if (0..=40320).contains(&v) {
                                        draft.amount = v;
                                    }
                                }
                            }
                            egui::ComboBox::from_id_salt(("unit_allday", i))
                                .selected_text(unit_name(app, draft.unit))
                                .show_ui(ui, |ui| {
                                    for u in [
                                        gcalendar_core::models::ReminderUnit::Minute,
                                        gcalendar_core::models::ReminderUnit::Hour,
                                        gcalendar_core::models::ReminderUnit::Day,
                                        gcalendar_core::models::ReminderUnit::Week,
                                    ] {
                                        ui.selectable_value(&mut draft.unit, u, unit_name(app, u));
                                    }
                                });
                            egui::ComboBox::from_id_salt(("method_allday", i))
                                .selected_text(
                                    gcalendar_i18n::tr(
                                        &app.locale,
                                        if draft.method == gcalendar_core::models::ReminderMethod::Email {
                                            "reminder_editor.method_email"
                                        } else {
                                            "reminder_editor.method_popup"
                                        },
                                    )
                                    .unwrap_or_default(),
                                )
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut draft.method,
                                        gcalendar_core::models::ReminderMethod::Popup,
                                        gcalendar_i18n::tr(&app.locale, "reminder_editor.method_popup").unwrap_or_default(),
                                    );
                                    ui.selectable_value(
                                        &mut draft.method,
                                        gcalendar_core::models::ReminderMethod::Email,
                                        gcalendar_i18n::tr(&app.locale, "reminder_editor.method_email").unwrap_or_default(),
                                    );
                                });
                            if ui
                                .small_button(txt(gcalendar_i18n::tr(&app.locale, "reminder_editor.remove").unwrap_or_default(), 11.0, t.now))
                                .clicked()
                            {
                                allday_remove_idx = Some(i);
                            }
                        });
                    }
                    if let Some(idx) = allday_remove_idx {
                        modal.all_day_reminders.remove(idx);
                    }
                    // Add row — disabled at the 5-row cap (Google API bound),
                    // mirroring the D35 event editor's `at_cap` pattern.
                    let all_day_at_cap = modal.all_day_reminders.len() >= EVENT_REMINDER_MAX;
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(
                                !all_day_at_cap,
                                egui::Button::new(txt(
                                    gcalendar_i18n::tr(&app.locale, "reminder_editor.add").unwrap_or_default(),
                                    11.0,
                                    t.accent,
                                )),
                            )
                            .clicked()
                        {
                            modal.all_day_reminders.push(ReminderDraft {
                                amount: 1440,
                                unit: gcalendar_core::models::ReminderUnit::Day,
                                method: gcalendar_core::models::ReminderMethod::Popup,
                            });
                        }
                    });
                    if all_day_at_cap {
                        ui.add_space(2.0);
                        ui.add(
                            egui::Label::new(txt(
                                gcalendar_i18n::tr(&app.locale, "validation.reminders_max").unwrap_or_default(),
                                10.5,
                                t.muted,
                            ))
                            .wrap(),
                        );
                    }
                    ui.add_space(8.0);

                    // Live preview
                    ui.separator();
                    ui.label(strong(
                        gcalendar_i18n::tr(&app.locale, "reminder_editor.preview").unwrap_or_default(),
                        11.0,
                        t.text2,
                    ));
                    let preview_parts: Vec<String> = modal
                        .timed_reminders
                        .iter()
                        .chain(modal.all_day_reminders.iter())
                        .map(|d| format_reminder_preview(app, d))
                        .collect();
                    let preview_text = if preview_parts.is_empty() {
                        gcalendar_i18n::tr(&app.locale, "no_events").unwrap_or_default()
                    } else {
                        preview_parts.join(", ")
                    };
                    ui.add(egui::Label::new(txt(preview_text, 11.0, t.muted)).wrap());

                    // Staged indicator
                    if let Some(cal_id) = &modal.calendar_id {
                        if has_staged_reminders(app, cal_id) {
                            ui.horizontal(|ui| {
                                ui.painter().circle_filled(
                                    ui.cursor().min + egui::vec2(5.0, 5.0),
                                    4.0,
                                    egui::Color32::from_rgb(0xE8, 0xA8, 0x38), // amber
                                );
                                ui.add_space(12.0);
                                ui.label(txt(
                                    gcalendar_i18n::tr(&app.locale, "reminder_editor.staged").unwrap_or_default(),
                                    11.0,
                                    egui::Color32::from_rgb(0xE8, 0xA8, 0x38),
                                ));
                            });
                        }
                    }

                    // Error display
                    if let Some(error) = &modal.error {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(txt(error.clone(), 11.0, t.now)).wrap(),
                        );
                    }

                    // Saved flash
                    if modal.saved_flash {
                        ui.add_space(4.0);
                        ui.label(txt(
                            gcalendar_i18n::tr(&app.locale, "reminder_editor.saved").unwrap_or_default(),
                            11.0,
                            t.accent,
                        ));
                        modal.saved_flash = false;
                    }

                    ui.add_space(8.0);
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .button(txt(gcalendar_i18n::tr(&app.locale, "reminder_editor.save").unwrap_or_default(), 12.0, t.accent))
                                .clicked()
                            {
                                save = true;
                            }
                            if ui
                                .button(txt(gcalendar_i18n::tr(&app.locale, "reminder_editor.cancel").unwrap_or_default(), 12.0, t.text2))
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                }
            });

        if save {
            save_reminder_editor_modal(app, &mut modal);
        }
        if close || result.chrome_close_clicked {
            modal.open = false;
            modal.calendar_id = None;
            modal.calendar_name.clear();
            modal.timed_reminders.clear();
            modal.all_day_reminders.clear();
            modal.error = None;
        }
    }

    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

// ------------------------------------------------ task D34: calendar delete

/// Design copy `max-w-md` = 28 rem ≈ 448 px: the confirm dialog never grows
/// past this, long calendar names wrap instead.
const CALENDAR_DELETE_MAX_W: f32 = 448.0;

/// D34: transient state for the calendar delete confirm dialog (same
/// egui-persisted pattern as [`ReminderEditorModal`]). One dialog for every
/// calendar — the target is re-stamped on each open.
#[derive(Debug, Clone, Default)]
struct CalendarDeleteModal {
    open: bool,
    calendar_id: Option<String>,
    calendar_name: String,
    /// Store error from the last confirm attempt (rendered in the dialog,
    /// reset on open/close) — the raw message, like the reminder editor.
    error: Option<String>,
}

impl CalendarDeleteModal {
    /// Close and drop the target + error (Cancel / Esc / successful delete).
    fn close(&mut self) {
        self.open = false;
        self.calendar_id = None;
        self.calendar_name.clear();
        self.error = None;
    }
}

/// Unique ID for the calendar delete dialog's persisted state.
fn calendar_delete_modal_id() -> egui::Id {
    egui::Id::unique("calendar-delete-modal")
}

/// 0.22.0: the calendar-delete modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn calendar_delete_area_id() -> egui::Id {
    egui::Id::unique("calendar-delete-window")
}

/// Plural-safe catalog key for the `N events will be deleted` line: the
/// suffix follows the locale's CLDR category ([`gcalendar_i18n::plural`]),
/// so ru/uk pick one / few / many and en/de pick one / other.
fn delete_events_count_key(tag: &str, n: usize) -> &'static str {
    match gcalendar_i18n::plural(tag, n as i64) {
        gcalendar_i18n::PluralCategory::One => "calendars.delete_events_count.one",
        gcalendar_i18n::PluralCategory::Few => "calendars.delete_events_count.few",
        gcalendar_i18n::PluralCategory::Many => "calendars.delete_events_count.many",
        gcalendar_i18n::PluralCategory::Other => "calendars.delete_events_count.other",
    }
}

/// Open the delete dialog for one calendar. Primary calendars are blocked
/// upstream (src-analysis #89: the row is managed by Google and never
/// deleted here) — the dialog never even opens for them, and the sidebar
/// renders no affordance on a primary row at all.
fn open_calendar_delete_modal(ctx: &egui::Context, calendar: &Calendar) {
    if calendar.is_primary {
        return;
    }
    let id = calendar_delete_modal_id();
    reset_modal_anim_start(ctx, calendar_delete_area_id());
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            CalendarDeleteModal {
                open: true,
                calendar_id: Some(calendar.id.clone()),
                calendar_name: calendar.summary.clone(),
                error: None,
            },
        )
    });
}

/// D34: the calendar delete confirm dialog (design-copy `CalendarDeleteDialog`
/// / src-analysis #89): a max-w-md modal with the calendar dot + name header,
/// the "Delete “…”?" prompt, the plural-safe "N events will be deleted" line,
/// the pending-events guard card (the danger Delete pill is disabled while
/// event ops of this calendar are queued for sync) and Cancel + Delete
/// (danger) pills. The guard numbers are re-snapshotted every frame, so a
/// sync flush or a pull between open and confirm re-arms the guard without
/// reopening the dialog.
fn calendar_delete_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = calendar_delete_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<CalendarDeleteModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let cid = modal.calendar_id.clone().unwrap_or_default();
    // Live snapshot each frame: a sync flush or a pull between open and
    // confirm re-arms the guard without reopening the dialog.
    let cal_idx = app.calendars.iter().position(|c| c.id == cid);
    // Defensive second layer: the open path refuses primary calendars, but a
    // stale dialog target must still show the guard and disable Delete.
    let is_primary = cal_idx.is_some_and(|i| app.calendars[i].is_primary);
    let cal_color_id = cal_idx.and_then(|i| app.calendars[i].color_id);
    let dot = match cal_color_id {
        Some(cid) if cid >= palette::FIRST_CUSTOM_ID => palette_color_for(app, Some(cid), t),
        _ => palette_color(cal_idx.map(|i| (i % 11 + 1) as u8), t),
    };
    let event_count = app
        .events
        .iter()
        .filter(|e| e.calendar_id == cid && e.deleted_at.is_none())
        .count();
    let pending = app.pending_event_ops_for_calendar(&cid);
    let blocked = is_primary || pending > 0;

    let mut confirm = false;
    let mut cancel = false;
    let name = modal.calendar_name.clone();
    let spec = ModalSpec {
        id: calendar_delete_area_id(),
        title_key: "calendars.delete_title",
        pos: [360.0, 200.0],
        min_width: 320.0,
        max_width: Some(CALENDAR_DELETE_MAX_W),
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            // Header: the calendar dot + name.
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 4.5, dot);
                ui.add(egui::Label::new(strong(name.clone(), 14.0, t.text)).wrap());
            });
            ui.add_space(6.0);
            // Prompt: Delete “<name>”? This can’t be undone.
            let confirm_tpl = tr("calendars.delete_confirm");
            ui.add(
                egui::Label::new(txt(
                    gcalendar_i18n::fmt_msg(&confirm_tpl, &[&name]),
                    12.0,
                    t.text2,
                ))
                .wrap(),
            );
            ui.add_space(4.0);
            // Plural-safe count line: N event(s) will be deleted.
            let count_key = delete_events_count_key(&locale, event_count);
            let count_tpl = tr(count_key);
            ui.add(
                egui::Label::new(txt(
                    gcalendar_i18n::fmt_msg(&count_tpl, &[&event_count.to_string()]),
                    12.0,
                    t.warning,
                ))
                .wrap(),
            );
            // Guard card (warning triad): queued event ops block the delete.
            if pending > 0 {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(t.warning_bg)
                    .stroke(Stroke::new(1.0, t.warning_border))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        let tpl = tr("calendars.delete_pending");
                        ui.add(
                            egui::Label::new(txt(
                                gcalendar_i18n::fmt_msg(&tpl, &[&pending.to_string()]),
                                11.0,
                                t.warning,
                            ))
                            .wrap(),
                        );
                    });
            }
            // Primary guard card: shown only if a stale dialog target turned
            // out to be the primary calendar.
            if is_primary {
                ui.add_space(6.0);
                egui::Frame::NONE
                    .fill(t.warning_bg)
                    .stroke(Stroke::new(1.0, t.warning_border))
                    .corner_radius(6.0)
                    .inner_margin(egui::Margin::symmetric(8, 6))
                    .show(ui, |ui| {
                        ui.add(
                            egui::Label::new(txt(tr("calendars.delete_primary_blocked"), 11.0, t.warning))
                                .wrap(),
                        );
                    });
            }
            if let Some(error) = &modal.error {
                ui.add_space(6.0);
                ui.add(egui::Label::new(txt(error.clone(), 11.0, t.danger)).wrap());
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            // Pills, right-aligned: Delete (danger) rightmost, Cancel to its left.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // The danger pill: disabled while a guard holds, so a
                // mid-flush confirm can never race the outbox.
                let delete_pill = egui::Button::new(txt(tr("calendars.delete_action"), 12.0, t.danger))
                    .fill(t.danger_bg)
                    .stroke(Stroke::new(1.0, t.danger_border))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add_enabled(!blocked, delete_pill).clicked() {
                    confirm = true;
                }
                let cancel_pill = egui::Button::new(txt(tr("calendars.delete_cancel"), 12.0, t.text2))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(cancel_pill).clicked() {
                    cancel = true;
                }
            });
        });

    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if confirm && !blocked {
        if let Some(cid) = modal.calendar_id.clone() {
            match app.delete_calendar(&cid) {
                crate::DeleteCalendarOutcome::Deleted(_) => modal.close(),
                crate::DeleteCalendarOutcome::Store(msg) => {
                    modal.error = Some(msg);
                }
                // The calendar is already gone (e.g. a sync pull removed it
                // while the dialog was open) — nothing left to confirm.
                crate::DeleteCalendarOutcome::NotFound => modal.close(),
                // Gate outcomes cannot win here: the open path refuses
                // primary calendars and the pill is disabled while the live
                // snapshot shows queued ops. Stay open; the next frame's
                // live snapshot renders the matching guard card.
                crate::DeleteCalendarOutcome::PrimaryBlocked
                | crate::DeleteCalendarOutcome::PendingEvents(_) => {}
            }
        }
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

// ------------------------------------------------ 0.14.0: “Make it repeat…”

/// 0.14.0: transient state for the “Make it repeat…” dialog — converts a
/// one-off event into the master of a new recurring series. Same
/// egui-persisted pattern as [`CalendarDeleteModal`]; one dialog for the
/// whole app — the target event is re-stamped (and the frequency / day /
/// interval controls re-prefilled from the event's own start) on each open.
#[derive(Debug, Clone, Default)]
struct MakeRecurringModal {
    open: bool,
    /// Target event id (live-snapshotted every frame; a vanished or
    /// already-recurring target closes the dialog).
    event_id: Option<String>,
    /// Frequency pill row: 0 daily, 1 weekly, 2 monthly, 3 yearly.
    freq: u8,
    /// ×1..×9 interval (`1` = omitted from the RRULE string, per the
    /// `RecurrenceConfig` docs).
    interval: u32,
    /// Weekly: ISO weekdays 1–7 as toggle chips; empty selection = the
    /// event's own weekday (bare `FREQ=WEEKLY`, the builder's documented
    /// default).
    byday: [bool; 7],
    /// Monthly: 0 = “on day N” (day of month), 1 = “on the Nth <weekday>”.
    monthly_mode: u8,
    /// Monthly “on day N” buffer (1..=31; default = the event's own day).
    bymonthday: String,
    /// Nth-weekday mode: `1..=4` or `-1` (last) + ISO weekday `1..=7`.
    nth: i64,
    nth_weekday: u32,
}

impl MakeRecurringModal {
    /// Close and drop the target + drafts (Cancel / Esc / a vanished target).
    fn close(&mut self) {
        *self = Self { open: false, ..Self::default() };
    }
}

/// Unique ID for the make-recurring modal's persisted state.
fn make_recurring_modal_id() -> egui::Id {
    egui::Id::unique("make-recurring-modal")
}

/// 0.22.0: the make-recurring modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
pub(crate) fn make_recurring_area_id() -> egui::Id {
    egui::Id::unique("make-recurring-window")
}

/// 0.14.0: open the “Make it repeat…” dialog for a one-off event. The
/// frequency defaults to weekly with the event's own weekday preselected;
/// the monthly mode defaults to the event's own day of month; the interval
/// defaults to 1. “Own weekday” / “own day” are read from the event's
/// LOCAL start (its IANA zone, falling back to the app's display zone —
/// the same resolution as the detail panel's schedule line).
pub(crate) fn open_make_recurring_modal(ctx: &egui::Context, app: &GCalendarApp, ev: &Event) {
    reset_modal_anim_start(ctx, make_recurring_area_id());
    let tz = ev
        .start_timezone
        .clone()
        .filter(|s| !s.is_empty())
        .or_else(|| app.display_tz.clone());
    let own = local_date(tz.as_deref(), &ev.start);
    let own_weekday = own.weekday().num_days_from_monday() as u32 + 1; // ISO 1..=7
    let id = make_recurring_modal_id();
    let byday = {
        let mut b = [false; 7];
        b[(own_weekday - 1) as usize] = true;
        b
    };
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            MakeRecurringModal {
                open: true,
                event_id: Some(ev.id.clone()),
                freq: 1, // weekly — the headline repeat pattern
                interval: 1,
                byday,
                monthly_mode: 0,
                bymonthday: own.day().to_string(),
                nth: (own_weekday as i64).clamp(1, 4),
                nth_weekday: own_weekday,
            },
        )
    });
}

// ---------------------------------------------- 0.16.0: “Make it one-off”

/// 0.16.0: transient state for the make-it-one-off confirm dialog (same
/// egui-persisted pattern as [`RecurringDeleteModal`]). Opened only when
/// the series has skipped occurrences (non-empty EXDATEs) — the confirm
/// makes the dropped EXDATEs explicit; a series without exceptions takes
/// the direct action with no dialog.
#[derive(Debug, Clone, Default)]
struct MakeOneOffModal {
    open: bool,
    event_id: Option<String>,
    event_title: String,
}

impl MakeOneOffModal {
    /// Close and drop the target (Cancel / Esc / confirmed conversion).
    fn close(&mut self) {
        self.open = false;
        self.event_id = None;
        self.event_title.clear();
    }
}

/// Unique ID for the make-one-off dialog's persisted state.
fn make_one_off_modal_id() -> egui::Id {
    egui::Id::unique("make-one-off-modal")
}

/// 0.22.0: the make-one-off modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn make_one_off_area_id() -> egui::Id {
    egui::Id::unique("make-one-off-window")
}

/// 0.16.0: open the make-it-one-off confirm dialog for one recurring series
/// whose skipped occurrences (EXDATEs) would be dropped by clearing the
/// repeat.
fn open_make_one_off_modal(ctx: &egui::Context, ev: &Event) {
    let id = make_one_off_modal_id();
    reset_modal_anim_start(ctx, make_one_off_area_id());
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            MakeOneOffModal {
                open: true,
                event_id: Some(ev.id.clone()),
                event_title: ev.summary.clone(),
            },
        )
    });
}

// ---------------------------------------------- 0.13.0: safe deletes

/// 0.13.0: transient state for the template delete confirm dialog (same
/// egui-persisted pattern as [`CalendarDeleteModal`]). One dialog for every
/// template — the target is re-stamped on each open.
#[derive(Debug, Clone, Default)]
struct TemplateDeleteModal {
    open: bool,
    template_id: Option<String>,
    template_name: String,
}

impl TemplateDeleteModal {
    /// Close and drop the target (Cancel / Esc / confirmed delete).
    fn close(&mut self) {
        self.open = false;
        self.template_id = None;
        self.template_name.clear();
    }
}

/// Unique ID for the template delete dialog's persisted state.
fn template_delete_modal_id() -> egui::Id {
    egui::Id::unique("template-delete-modal")
}

/// 0.21.0: the template-delete modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn template_delete_area_id() -> egui::Id {
    egui::Id::unique("template-delete-window")
}

/// 0.13.0: open the delete confirm dialog for one template. Replaces the
/// old one-click delete in the Quick Add template row.
fn open_template_delete_modal(ctx: &egui::Context, template: &gcalendar_core::templates::EventTemplate) {
    let id = template_delete_modal_id();
    reset_modal_anim_start(ctx, template_delete_area_id());
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            TemplateDeleteModal {
                open: true,
                template_id: Some(template.id.clone()),
                template_name: template.name.clone(),            },
        )
    });
}

/// 0.14.0: the “Make it repeat…” dialog — frequency presets (daily /
/// weekly / monthly / yearly), weekly weekday chips, the monthly “on day N”
/// / “on the Nth <weekday>” options and the ×1..×9 interval. Confirm runs
/// the pure core [`gcalendar_core::make_recurring`] helper (assigns the
/// rendered RRULE, clears stale EXDATEs, stamps master identity) and
/// persists through the existing event-update path — the 0.12.0
/// full-fidelity payload carries the new RRULE to Google, and the grid
/// re-expands the fresh series on the next frame.
fn make_recurring_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = make_recurring_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<MakeRecurringModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    // Live snapshot each frame: a deleted target (or one a sync pull just
    // made recurring) closes the dialog instead of double-converting.
    let target = modal.event_id.clone().unwrap_or_default();
    let ev_idx = app.events.iter().position(|e| e.id == target);
    if ev_idx.map_or(true, |i| app.events[i].is_recurring()) {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
        return;
    }

    let mut confirm = false;
    let mut cancel = false;
    let summary = app.events[ev_idx.unwrap()].summary.clone();
    let spec = ModalSpec {
        id: make_recurring_area_id(),
        title_key: "rec.make_recurring.title",
        pos: [360.0, 180.0],
        min_width: 320.0,
        max_width: None,
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            // Header: the event's title.
            ui.add(egui::Label::new(strong(summary.clone(), 14.0, t.text)).wrap());
            ui.add_space(8.0);
            // ---- frequency preset row (daily / weekly / monthly / yearly) ----
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                for (i, key) in [
                    "rec.freq.daily",
                    "rec.freq.weekly",
                    "rec.freq.monthly",
                    "rec.freq.yearly",
                ]
                .iter()
                .enumerate()
                {
                    let active = modal.freq == i as u8;
                    let fg = if active { t.on_accent_container } else { t.text2 };
                    let pill = egui::Button::new(txt(tr(key), 11.0, fg))
                        .fill(if active { t.accent_container } else { t.surface })
                        .stroke(Stroke::new(1.0, t.border))
                        .corner_radius(12.0);
                    if ui.add(pill).clicked() {
                        modal.freq = i as u8;
                    }
                }
            });
            // ---- interval (×1..×9; 1 is omitted from the RRULE string) ----
            ui.horizontal(|ui| {
                ui.label(txt(tr("rec.interval"), 11.0, t.muted));
                if ui.add(egui::DragValue::new(&mut modal.interval).range(1..=9)).changed() {
                    modal.interval = modal.interval.clamp(1, 9);
                }
            });
            // ---- weekly: weekday chips (default = the event's own weekday) ----
            if modal.freq == 1 {
                ui.horizontal_wrapped(|ui| {
                    ui.label(txt(tr("rec.make_recurring.week_days"), 11.0, t.muted));
                    let monday = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
                    for i in 0..7usize {
                        let d = monday
                            .checked_add_days(chrono::Days::new(i as u64))
                            .unwrap_or(monday);
                        let name = gcalendar_i18n::weekday_name(&locale, &d);
                        if ui
                            .add(egui::Button::selectable(modal.byday[i], name))
                            .clicked()
                        {
                            modal.byday[i] = !modal.byday[i];
                        }
                    }
                });
            }
            // ---- monthly: “on day N” | “on the Nth <weekday>” ----
            if modal.freq == 2 {
                ui.horizontal(|ui| {
                    for (mode, key) in [
                        (0u8, "rec.day_of_month"),
                        (1u8, "rec.monthly.by_nth"),
                    ] {
                        if ui
                            .add(egui::Button::selectable(modal.monthly_mode == mode, tr(key)))
                            .clicked()
                        {
                            modal.monthly_mode = mode;
                        }
                    }
                });
                if modal.monthly_mode == 0 {
                    // “on day N”: 1..=31, defaulting to the event's own day
                    // (the buffer is stamped on open; a cleared or invalid
                    // value falls back to the RFC 5545 own-day default on
                    // confirm — the builder omits BYMONTHDAY then).
                    ui.horizontal(|ui| {
                        ui.label(txt(tr("rec.day_of_month"), 11.0, t.muted));
                        ui.add(egui::TextEdit::singleline(&mut modal.bymonthday).desired_width(40.0));
                    });
                } else {
                    // “on the Nth <weekday>”: ordinal chips + weekday chips.
                    ui.horizontal(|ui| {
                        for pos in [1i64, 2, 3, 4, -1] {
                            let key = match pos {
                                1 => "rec.nth.1",
                                2 => "rec.nth.2",
                                3 => "rec.nth.3",
                                4 => "rec.nth.4",
                                _ => "rec.nth.last",
                            };
                            if ui
                                .add(egui::Button::selectable(modal.nth == pos, tr(key)))
                                .clicked()
                            {
                                modal.nth = pos;
                            }
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        let monday = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
                        for i in 0..7usize {
                            let d = monday
                                .checked_add_days(chrono::Days::new(i as u64))
                                .unwrap_or(monday);
                            let name = gcalendar_i18n::weekday_name(&locale, &d);
                            if ui
                                .add(
                                    egui::Button::selectable(
                                        modal.nth_weekday == (i as u32 + 1),
                                        name,
                                    ),
                                )
                                .clicked()
                            {
                                modal.nth_weekday = i as u32 + 1;
                            }
                        }
                    });
                }
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            // Pills, right-aligned: confirm (accent) rightmost, Cancel left.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 0.25.0 (P2): accent-filled surface → the dedicated
                // on-accent foreground token.
                let confirm_pill = egui::Button::new(
                    txt(tr("rec.make_recurring.confirm"), 12.0, t.on_accent),
                )
                .fill(t.accent)
                .corner_radius(14.0)
                .min_size(Vec2::new(110.0, 28.0));
                if ui.add(confirm_pill).clicked() {
                    confirm = true;
                }
                let cancel_pill = egui::Button::new(txt(tr("rec.make_recurring.cancel"), 12.0, t.text2))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(cancel_pill).clicked() {
                    cancel = true;
                }
            });
        });

    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if confirm {
        let cfg = RecurrenceConfig {
            freq: match modal.freq {
                0 => RecurrenceFreq::Daily,
                1 => RecurrenceFreq::Weekly,
                2 => RecurrenceFreq::Monthly,
                _ => RecurrenceFreq::Yearly,
            },
            interval: modal.interval.clamp(1, 9),
            byday: (0..7).filter(|i| modal.byday[*i]).map(|i| i as u32 + 1).collect(),
            bymonthday: if modal.freq == 2 && modal.monthly_mode == 0 {
                modal
                    .bymonthday
                    .parse::<i64>()
                    .ok()
                    .filter(|n| (1..=31).contains(n))
            } else {
                None
            },
            byday_nth: (modal.freq == 2 && modal.monthly_mode == 1)
                .then_some((modal.nth, modal.nth_weekday)),
            count: None,
            until: None,
        };
        // `make_recurring` returns false only for an unbuildable config;
        // the dialog's controls can only produce buildable ones, so a false
        // result keeps the dialog open (nothing was changed).
        if let Some(i) = app.events.iter().position(|e| e.id == target)
            && make_recurring(&mut app.events[i], &cfg)
        {
            let updated = app.events[i].clone();
            app.persist_event_update(&updated);
            app.status_line = app.build_status_line();
            modal.close();
        }
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}
/// 0.13.0: the template delete confirm dialog — title, "Delete template
/// “…”? This can’t be undone." prompt, Cancel + Delete (danger) pills.
/// Mirrors [`calendar_delete_modal`]'s layout and pill style.
fn template_delete_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = template_delete_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<TemplateDeleteModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let name = modal.template_name.clone();
    let spec = ModalSpec {
        id: template_delete_area_id(),
        title_key: "templates.delete_title",
        pos: [360.0, 200.0],
        min_width: 320.0,
        max_width: Some(CALENDAR_DELETE_MAX_W),
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
        let mut confirm = false;
        let mut cancel = false;
        ui.add(egui::Label::new(strong(name.clone(), 14.0, t.text)).wrap());
        ui.add_space(6.0);
        let confirm_tpl = tr("templates.delete_confirm");
        ui.add(
            egui::Label::new(txt(
                gcalendar_i18n::fmt_msg(&confirm_tpl, &[&name]),
                12.0,
                t.text2,
            ))
            .wrap(),
        );
        ui.add_space(8.0);
        ui.separator();
        ui.add_space(6.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let delete_pill = egui::Button::new(txt(tr("calendars.delete_action"), 12.0, t.danger))
                .fill(t.danger_bg)
                .stroke(Stroke::new(1.0, t.danger_border))
                .corner_radius(14.0)
                .min_size(Vec2::new(76.0, 28.0));
            if ui.add(delete_pill).clicked() {
                confirm = true;
            }
            let cancel_pill = egui::Button::new(txt(tr("calendars.delete_cancel"), 12.0, t.text2))
                .corner_radius(14.0)
                .min_size(Vec2::new(76.0, 28.0));
            if ui.add(cancel_pill).clicked() {
                cancel = true;
            }
        });
        (confirm, cancel)
    });

    let (confirm, cancel) = result.inner;
    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if confirm {
        if let Some(tid) = modal.template_id.clone() {
            // 0.15.0: snapshot the row before the delete so the undo toast
            // can re-insert it under the same id.
            let restore = app.event_templates.iter().find(|t| t.id == tid).cloned();
            app.remove_event_template(&tid);
            if let Some(tpl) = restore {
                push_undo_toast(app, "templates.deleted_undo", move |app| {
                    app.restore_event_template(&tpl);
                });
            }
        }
        modal.close();
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}
/// Esc on the “Make it repeat…” dialog ≈ its Cancel button: close and drop
/// the drafts (nothing is persisted until Confirm). Mirrors the cancel
/// branch of `make_recurring_modal` exactly.
pub fn close_make_recurring_modal(ctx: &egui::Context) {
    let id = make_recurring_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<MakeRecurringModal>(id))
        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// 0.16.0: the make-it-one-off confirm dialog — makes it explicit that the
/// series' skipped occurrences (EXDATEs) are dropped when the repeat is
/// cleared. Confirm runs the pure core [`make_one_off`] helper on the
/// target event and persists through the existing event-update path — the
/// 0.12.0 full-fidelity payload carries the now-empty recurrence to
/// Google, the 0.9.0 skip/end buttons disappear and "Make it repeat…"
/// appears again on the next frame.
fn make_one_off_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = make_one_off_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<MakeOneOffModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let mut confirm = false;
    let mut cancel = false;
    let name = modal.event_title.clone();
    let spec = ModalSpec {
        id: make_one_off_area_id(),
        title_key: "rec.make_one_off_title",
        pos: [360.0, 200.0],
        min_width: 320.0,
        max_width: Some(CALENDAR_DELETE_MAX_W),
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            ui.add(egui::Label::new(strong(name.clone(), 14.0, t.text)).wrap());
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(txt(tr("rec.make_one_off_exdate_confirm"), 12.0, t.text2))
                    .wrap(),
            );
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let confirm_pill = egui::Button::new(txt(tr("rec.make_one_off"), 12.0, t.danger))
                    .fill(t.danger_bg)
                    .stroke(Stroke::new(1.0, t.danger_border))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(confirm_pill).clicked() {
                    confirm = true;
                }
                let cancel_pill = egui::Button::new(txt(tr("calendars.delete_cancel"), 12.0, t.text2))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(cancel_pill).clicked() {
                    cancel = true;
                }
            });
        });

    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if confirm {
        if let Some(eid) = modal.event_id.clone()
            && let Some(ev) = app.events.iter().find(|e| e.id == eid).cloned()
        {
            apply_make_one_off(app, &ev);
        }
        // The event is already gone (or a sync pull just converted it):
        // nothing left to confirm — close like the calendar dialog's
        // NotFound.
        modal.close();
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// 0.16.0: Esc on the make-it-one-off dialog ≈ its Cancel pill — the series
/// stays recurring; nothing is persisted until Confirm.
pub fn close_make_one_off_modal(ctx: &egui::Context) {
    let id = make_one_off_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<MakeOneOffModal>(id))
        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}
/// 0.13.0: Esc on the template delete dialog ≈ its Cancel pill.
pub fn close_template_delete_modal(ctx: &egui::Context) {
    let id = template_delete_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<TemplateDeleteModal>(id))
        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// 0.13.0: transient state for the recurring-series delete confirm dialog
/// (same egui-persisted pattern as [`CalendarDeleteModal`]).
#[derive(Debug, Clone, Default)]
struct RecurringDeleteModal {
    open: bool,
    event_id: Option<String>,
    event_title: String,
}

impl RecurringDeleteModal {
    /// Close and drop the target (Cancel / Esc / confirmed delete).
    fn close(&mut self) {
        self.open = false;
        self.event_id = None;
        self.event_title.clear();
    }
}

/// Unique ID for the recurring-series delete dialog's persisted state.
fn recurring_delete_modal_id() -> egui::Id {
    egui::Id::unique("recurring-delete-modal")
}

/// 0.22.0: the recurring-delete modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn recurring_delete_area_id() -> egui::Id {
    egui::Id::unique("recurring-delete-window")
}

/// 0.13.0: open the delete confirm dialog for one recurring series. The
/// detail panel's Trash glyph routes recurring events here; non-recurring
/// events keep the immediate delete with its undo toast.
fn open_recurring_delete_modal(ctx: &egui::Context, ev: &Event) {
    let id = recurring_delete_modal_id();
    reset_modal_anim_start(ctx, recurring_delete_area_id());
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            RecurringDeleteModal {
                open: true,
                event_id: Some(ev.id.clone()),
                event_title: ev.summary.clone(),
            },
        )
    });
}

/// 0.13.0: the recurring-series delete confirm dialog — makes it explicit
/// that the whole series is removed (not just the selected occurrence).
/// Confirm runs [`delete_event_from_detail`] on the target event.
fn recurring_delete_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = recurring_delete_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<RecurringDeleteModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let mut confirm = false;
    let mut cancel = false;
    let name = modal.event_title.clone();
    let spec = ModalSpec {
        id: recurring_delete_area_id(),
        title_key: "events.delete_series_title",
        pos: [360.0, 200.0],
        min_width: 320.0,
        max_width: Some(CALENDAR_DELETE_MAX_W),
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            ui.add(egui::Label::new(strong(name.clone(), 14.0, t.text)).wrap());
            ui.add_space(6.0);
            let confirm_tpl = tr("events.delete_series_confirm");
            ui.add(
                egui::Label::new(txt(
                    gcalendar_i18n::fmt_msg(&confirm_tpl, &[&name]),
                    12.0,
                    t.text2,
                ))
                .wrap(),
            );
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let delete_pill = egui::Button::new(txt(tr("events.delete_series_action"), 12.0, t.danger))
                    .fill(t.danger_bg)
                    .stroke(Stroke::new(1.0, t.danger_border))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(delete_pill).clicked() {
                    confirm = true;
                }
                let cancel_pill = egui::Button::new(txt(tr("calendars.delete_cancel"), 12.0, t.text2))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(cancel_pill).clicked() {
                    cancel = true;
                }
            });
        });

    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if confirm {
        if let Some(eid) = modal.event_id.clone()
            && let Some(ev) = app.events.iter().find(|e| e.id == eid).cloned()
        {
            // 0.15.0: same delete path as a one-off event (tombstone +
            // outbox `delete` op), but the undo toast names the series —
            // the shared revert re-inserts the event with its rrule intact
            // and neutralises the queued delete op exactly like the
            // one-off undo does.
            delete_event_from_detail(app, &ev, "events.series_deleted_undo");
        }
        // The event is already gone (or the stale target no longer exists):
        // nothing left to confirm — close like the calendar dialog's NotFound.
        modal.close();
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// 0.13.0: Esc on the recurring-series delete dialog ≈ its Cancel pill.
pub fn close_recurring_delete_modal(ctx: &egui::Context) {
    let id = recurring_delete_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<RecurringDeleteModal>(id))        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

// ------------------------------------------------- task D21: Esc cascade

/// The modal overlays whose state lives in egui's persisted data (not on
/// `GCalendarApp`): the Esc cascade in `main.rs` reads and closes them
/// through these helpers because the modal structs' fields are private to
/// this module. Returns `(migration_modal_open, reminder_editor_modal_open,
/// calendar_delete_modal_open, calendar_form_modal_open,
/// calendar_share_modal_open, template_delete_modal_open,
/// recurring_delete_modal_open, make_recurring_modal_open,
/// make_one_off_modal_open)` for the current frame.
pub fn persisted_modals_open(ctx: &egui::Context) -> (
    bool, bool, bool, bool, bool, bool, bool, bool, bool,
) {
    let migration = ctx
        .data_mut(|d| d.get_persisted::<MigrationModal>(migration_modal_id()))
        .is_some_and(|m| m.open);
    let reminders = ctx
        .data_mut(|d| d.get_persisted::<ReminderEditorModal>(reminder_editor_modal_id()))
        .is_some_and(|m| m.open);
    let calendar_delete = ctx
        .data_mut(|d| d.get_persisted::<CalendarDeleteModal>(calendar_delete_modal_id()))
        .is_some_and(|m| m.open);
    let calendar_form = ctx
        .data_mut(|d| d.get_persisted::<CalendarFormModal>(calendar_form_modal_id()))
        .is_some_and(|m| m.open);
    let calendar_share = ctx
        .data_mut(|d| d.get_persisted::<CalendarShareModal>(calendar_share_modal_id()))
        .is_some_and(|m| m.open);
    let template_delete = ctx
        .data_mut(|d| d.get_persisted::<TemplateDeleteModal>(template_delete_modal_id()))
        .is_some_and(|m| m.open);
    let recurring_delete = ctx
        .data_mut(|d| d.get_persisted::<RecurringDeleteModal>(recurring_delete_modal_id()))
        .is_some_and(|m| m.open);
    let make_recurring = ctx
        .data_mut(|d| d.get_persisted::<MakeRecurringModal>(make_recurring_modal_id()))
        .is_some_and(|m| m.open);
    let make_one_off = ctx
        .data_mut(|d| d.get_persisted::<MakeOneOffModal>(make_one_off_modal_id()))
        .is_some_and(|m| m.open);
    (
        migration,
        reminders,
        calendar_delete,
        calendar_form,
        calendar_share,
        template_delete,
        recurring_delete,
        make_recurring,
        make_one_off,
    )
}

/// Esc on the demo-migration modal ≈ its "Later" button: dismiss without
/// acting on the demo rows and stop auto-presenting (`dismissed`). Mirrors
/// the defer branch of `migration_modal` exactly.
pub fn close_migration_modal(ctx: &egui::Context) {
    let id = migration_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<MigrationModal>(id))
        .filter(|m| m.open)
    {
        modal.open = false;
        modal.dismissed = true;
        modal.confirm = None;
        modal.error = None;
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// Esc on the calendar default-reminders modal ≈ its Cancel button: close
/// and drop the draft. Mirrors the cancel branch of `reminder_editor_modal`
/// exactly.
pub fn close_reminder_editor_modal(ctx: &egui::Context) {
    let id = reminder_editor_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<ReminderEditorModal>(id))
        .filter(|m| m.open)
    {
        modal.open = false;
        modal.calendar_id = None;
        modal.calendar_name.clear();
        modal.timed_reminders.clear();
        modal.all_day_reminders.clear();
        modal.error = None;
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// Esc on the D34 calendar delete confirm dialog ≈ its Cancel pill: close
/// and drop the target + error. Mirrors the cancel branch of
/// `calendar_delete_modal` exactly.
pub fn close_calendar_delete_modal(ctx: &egui::Context) {
    let id = calendar_delete_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<CalendarDeleteModal>(id))
        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// Esc on the D33 calendar form modal ≈ its Cancel pill: close and drop the
/// target + drafts. Mirrors the cancel branch of `calendar_form_modal`
/// exactly.
pub fn close_calendar_form_modal(ctx: &egui::Context) {
    let id = calendar_form_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<CalendarFormModal>(id))
        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

// -------------------------------------------------- task D33: calendar form modal

const CALENDAR_FORM_MAX_W: f32 = 448.0;

/// D33: transient state for the calendar form modal (create/edit) — same
/// egui-persisted pattern as [`CalendarDeleteModal`]. One modal for every
/// calendar: `calendar_id` None = create mode, Some(id) = edit that
/// calendar; the fields are re-stamped on each open.
#[derive(Debug, Clone, Default)]
struct CalendarFormModal {
    open: bool,
    /// None = create mode (a new local calendar); Some(id) = edit mode.
    calendar_id: Option<String>,
    /// Header badge: true = Google-backed, false = local (also create mode).
    google_backed: bool,
    name: String,
    description: String,
    /// Chosen palette slot 1..=11; None = no explicit color.
    color_id: Option<u8>,
    time_zone: String,
    /// Localized inline validation message (name required), reset on open.
    error: Option<String>,
}

impl CalendarFormModal {
    /// Close and drop the target + drafts (Cancel / Esc / successful save).
    fn close(&mut self) {
        self.open = false;
        self.calendar_id = None;
        self.google_backed = false;
        self.name.clear();
        self.description.clear();
        self.color_id = None;
        self.time_zone.clear();
        self.error = None;
    }
}

/// Unique ID for the calendar form modal's persisted state.
fn calendar_form_modal_id() -> egui::Id {
    egui::Id::unique("calendar-form-modal")
}

/// 0.22.0: the calendar-form modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn calendar_form_area_id() -> egui::Id {
    egui::Id::unique("calendar-form-window")
}

/// D33: open the form modal. `calendar` None = create mode (empty form for
/// a new local calendar); Some = edit mode, prefilled from the stored
/// calendar.
fn open_calendar_form_modal(ctx: &egui::Context, calendar: Option<&Calendar>) {
    let (calendar_id, google_backed, name, description, color_id, time_zone) = match calendar {
        Some(c) => (
            Some(c.id.clone()),
            c.external_id.is_some() || matches!(c.provenance, Provenance::Google),
            c.summary.clone(),
            c.description.clone().unwrap_or_default(),
            c.color_id,
            c.time_zone.clone().unwrap_or_default(),
        ),
        None => (None, false, String::new(), String::new(), None, String::new()),
    };
    let id = calendar_form_modal_id();
    reset_modal_anim_start(ctx, calendar_form_area_id());
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            CalendarFormModal {
                open: true,
                calendar_id,
                google_backed,
                name,
                description,
                color_id,
                time_zone,
                error: None,
            },
        )
    });
}

/// D33: write the swatch pair of a calendar — background = the chosen
/// palette hex, foreground = the 0.35-luminance WCAG pick
/// ([`palette::calendar_foreground`]). No-op without a store or without a
/// color (the bg/fg columns keep their values/defaults).
///
/// 0.25.0 (P9): calendar colorIds resolve against the 24-color calendarList
/// palette (`palette::CALENDAR_HEXES`, ids 1..24) — the event palette (and
/// its custom ids >= 12) no longer feeds calendar swatches.
fn write_calendar_swatch_colors(app: &GCalendarApp, calendar_id: &str, color_id: Option<u8>) {
    let Some(db) = app.db.as_ref() else { return };
    let Some(slot) = color_id.filter(|n| gcalendar_core::models::is_valid_color_id(*n)) else {
        return;
    };
    let Some(hex) = palette::CALENDAR_HEXES.get(slot as usize - 1) else {
        return;
    };
    let fg = palette::calendar_foreground(hex);
    let _ = db.set_calendar_colors(calendar_id, hex, fg);
}

/// D33: the calendar form modal (create/edit): name + description +
/// 24-color calendar swatch grid + timezone, with a Local/Google source badge, the
/// name-required inline validation and Save/Cancel pills. Mirrors the D34
/// delete-dialog pattern (egui-persisted state, live snapshot, success on
/// the status line). Saving writes through the store like
/// `add_local_subcalendar` + `persist_calendar_selection` do; create mode
/// takes the next free `cal-local-{n}` id (shared `next_local_calendar_id`
/// helper) under the primary, else first, account — the import_ics rule.
fn calendar_form_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = calendar_form_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<CalendarFormModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());

    let mut save = false;
    let mut cancel = false;
    // Editable draft buffers — moved out so the TextEdits can borrow them.
    let mut name = modal.name.clone();
    let mut description = modal.description.clone();
    let mut time_zone = modal.time_zone.clone();
    let mut color_id = modal.color_id;

    let spec = ModalSpec {
        id: calendar_form_area_id(),
        title_key: "calendars.form_title",
        pos: [360.0, 160.0],
        min_width: 320.0,
        max_width: Some(CALENDAR_FORM_MAX_W),
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            // Header: title + source badge (Google-backed vs local).
            let badge_key = if modal.google_backed {
                "calendars.form_google"
            } else {
                "calendars.form_local"
            };
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(strong(tr("calendars.form_title"), 14.0, t.text)));
                ui.add_space(6.0);
                ui.colored_label(t.muted, txt(tr(badge_key), 11.0, t.muted));
            });
            ui.add_space(8.0);
            // Name (required — the Save gate below mirrors the model rule).
            ui.label(txt(tr("calendars.form_name"), 12.0, t.muted));
            ui.add(
                egui::TextEdit::singleline(&mut name)
                    .hint_text(tr("calendars.form_name_placeholder"))
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);
            // Description (owner-editable, optional).
            ui.label(txt(tr("calendars.form_description"), 12.0, t.muted));
            ui.add(
                egui::TextEdit::multiline(&mut description)
                    .hint_text(tr("calendars.form_description_placeholder"))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(6.0);
            // Color: the 24-color calendar palette (0.25.0 P9) — Google's
            // calendarList colorIds 1..24 (`palette::CALENDAR_HEXES`), 12
            // columns × 2 rows. Events keep the 11-color event palette.
            // No ring = no explicit color (the model's None).
            ui.label(txt(tr("calendars.form_color"), 12.0, t.muted));
            ui.add_space(2.0);
            let grid_id = egui::Id::unique("calendar-form-swatches");
            let mut picked: Option<u8> = None;
            egui::Grid::new(grid_id)
                .num_columns(12)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    for (i, hex) in palette::CALENDAR_HEXES.iter().enumerate() {
                        let slot = (i + 1) as u8;
                        let swatch = hex_color(hex, t.accent);
                        let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::click());
                        // Hover label = the hex string: the `color.N` i18n
                        // keys name the *event* colours, and reusing them
                        // here would mislabel the calendar palette (the hex
                        // needs no new keys).
                        let resp = resp.on_hover_text((*hex).to_string());
                        ui.painter().rect_filled(rect, 5.0, swatch);
                        if color_id == Some(slot) {
                            // Selection ring in the text color (theme-aware).
                            ui.painter().rect_stroke(
                                rect.expand(2.0),
                                7.0,
                                Stroke::new(2.0, t.text),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if resp.clicked() {
                            picked = Some(slot);
                        }
                    }
                });
            if picked.is_some() {
                color_id = picked;
            }
            // The 0.4.2 presets row is gone from this form: the named
            // presets are *event* palettes (Sunset/Ocean/Forest/Berry), and
            // the calendar picker is the 24-color calendarList palette,
            // which has no presets of its own.
            ui.add_space(6.0);
            // Timezone: free-text IANA name (same input as Quick Add).
            ui.label(txt(tr("calendars.form_timezone"), 12.0, t.muted));
            ui.add(
                egui::TextEdit::singleline(&mut time_zone)
                    .hint_text("Europe/Kyiv")
                    .desired_width(f32::INFINITY),
            );
            // Inline validation (name required), same slot as the delete
            // dialog's error line.
            if let Some(error) = &modal.error {
                ui.add_space(6.0);
                ui.add(egui::Label::new(txt(error.clone(), 11.0, t.danger)).wrap());
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            // Pills, right-aligned: Save rightmost, Cancel to its left.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 0.25.0 (P2): accent-filled surface → on-accent token
                // (the container token was dark-on-blue in light mode).
                let save_pill = egui::Button::new(txt(tr("calendars.form_save"), 12.0, t.on_accent))
                    .fill(t.accent)
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(save_pill).clicked() {
                    save = true;
                }
                let cancel_pill = egui::Button::new(txt(tr("calendars.form_cancel"), 12.0, t.text2))
                    .corner_radius(14.0)
                    .min_size(Vec2::new(76.0, 28.0));
                if ui.add(cancel_pill).clicked() {
                    cancel = true;
                }
            });
        });

    // Review blocker fix: immediate mode re-renders from the persisted
    // struct every frame, so the draft buffers edited above (TextEdit text,
    // swatch pick) must be written BACK into `modal` here — otherwise the
    // next frame's clone discards them and typed text vanishes between
    // frames. The Cancel / successful-Save paths close the modal right
    // after (which clears the struct); the validation-failure path keeps
    // the error AND the drafts so the next frame shows both.
    modal.name = name;
    modal.description = description;
    modal.time_zone = time_zone;
    modal.color_id = color_id;

    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if save {
        let name_t = modal.name.trim().to_string();
        if name_t.is_empty() {
            // Invalid save: keep the modal open with the error; the drafts
            // above are persisted, so nothing invalid is saved.
            modal.error = Some(tr("calendars.form_name_required"));
        } else {
            let description_t = trimmed(modal.description.clone());
            let time_zone_t = trimmed(modal.time_zone.clone());
            match modal.calendar_id.clone() {
                Some(cid) => {
                    // Edit in place: the stored identity (external id,
                    // provenance, primary/selection flags) stays untouched.
                    match app.calendars.iter_mut().find(|c| c.id == cid) {
                        Some(c) => {
                            c.summary = name_t;
                            c.description = description_t;
                            c.color_id = color_id;
                            c.time_zone = time_zone_t;
                            app.persist_calendar_selection();
                            write_calendar_swatch_colors(app, &cid, color_id);
                            app.status_line = tr("calendars.form_updated");
                            modal.close();
                        }
                        // The target is gone (e.g. a sync pull removed it
                        // while the form was open) — nothing left to edit.
                        None => modal.close(),
                    }
                }
                None => {
                    // Create: next free `cal-local-{n}` (shared pure helper,
                    // scans from 1) under the account chosen by the
                    // documented import_ics rule — the primary account,
                    // else the first (same expression as `calendar_save_in`).
                    // With no accounts at all there is nothing to attach a
                    // calendar to — defensive no-op close.
                    let account_id = app
                        .accounts
                        .iter()
                        .find(|a| a.is_primary)
                        .or_else(|| app.accounts.first())
                        .map(|a| a.id.clone());
                    if let Some(account_id) = account_id {
                        let taken: Vec<String> =
                            app.calendars.iter().map(|c| c.id.clone()).collect();
                        let new_id = next_local_calendar_id(&taken);
                        app.calendars.push(Calendar {
                            id: new_id.clone(),
                            account_id,
                            external_id: None,
                            summary: name_t,
                            description: description_t,
                            time_zone: time_zone_t,
                            color_id,
                            is_primary: false,
                            is_selected: true,
                            provenance: Provenance::Local,
                            sync_token: None,
                            etag: None,
                            deleted_at: None,
                        });
                        app.persist_calendar_selection();
                        write_calendar_swatch_colors(app, &new_id, color_id);
                        app.status_line = tr("calendars.form_created");
                    }
                    modal.close();
                }
            }
        }
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// D33 helper: trim to None when empty (the model stores empty optional
/// fields as None, mirroring the IPC command's `trimmed_non_empty`).
fn trimmed(s: String) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

// ------------------------------------------- task: Calendar ACL / sharing

const CALENDAR_SHARE_MAX_W: f32 = 448.0;

/// Whether a calendar can be shared via the Google calendarAcl API: the same
/// Google-backed rule as the D33 form's source badge (external id present or
/// Google provenance). Local calendars (`cal-local-*`, `Provenance::Local`)
/// have no backend to share with — the context menu renders the item
/// disabled with the not-shareable hint, and the open path refuses them as a
/// second layer.
fn calendar_shareable(calendar: &Calendar) -> bool {
    calendar.external_id.is_some() || matches!(calendar.provenance, Provenance::Google)
}

/// Simple invitee-email validation for the share row: non-empty, carries an
/// `@`, no whitespace. Google does the authoritative check; this only catches
/// obvious typos before a round-trip.
fn valid_invite_email(email: &str) -> bool {
    !email.is_empty() && email.contains('@') && !email.chars().any(char::is_whitespace)
}

/// One ACL operation the modal can run. These are LIVE API calls from the UI
/// action path — ACL rules are not outbox-synced content, so there is no
/// queue/pull side: the worker thread calls the client directly and the
/// outcome lands in the modal's job slot.
enum AclOp {
    List,
    Invite { email: String, role: gcalendar_google::AclRole },
    Revoke { rule_id: String },
}

/// One completed ACL op. Error strings are already locale-formatted (the
/// worker thread owns the i18n); see [`map_acl_error`] for the categories.
enum AclJobOutcome {
    /// The ACL list loaded.
    List(Vec<gcalendar_google::CalendarAclRule>),
    /// A rule changed: inserted (invite) or deleted (revoke, carries the id).
    Changed(AclChange),
    /// The account has no stored tokens (checked on open; a race lands here).
    NoToken,
    Failed(AclFailure),
}

enum AclChange {
    Inserted(gcalendar_google::CalendarAclRule),
    Deleted(String),
}

/// Failure categories (roadmap decision): 401 / dead grant → [`AclFailure::Reauth`]
/// (the existing auth-failure path), transport → [`AclFailure::Network`]
/// (status line), everything else (403/404/contract) →
/// [`AclFailure::Api`] (inline modal error).
enum AclFailure {
    Reauth,
    Network(String),
    Api(String),
}

/// The Share modal's background-job slot (the migration-modal
/// `Arc<Mutex<…>>` pattern): exactly one op in flight at a time.
#[derive(Default)]
struct AclJob {
    busy: bool,
    /// The in-flight op is the ACL list fetch — drives the inline fallback
    /// for a network failure, so the modal never hangs on "Loading…".
    is_list: bool,
    outcome: Option<AclJobOutcome>,
}

/// Transient state for the Share-calendar modal — same egui-persisted
/// pattern as [`CalendarFormModal`]. Opened from the calendar context menu
/// for Google-backed calendars only.
#[derive(Clone)]
struct CalendarShareModal {
    open: bool,
    calendar_id: Option<String>,
    calendar_name: String,
    /// Account owning the calendar: token lookup + the "(you)" marker.
    account_id: String,
    account_email: String,
    /// The Google calendar id for the ACL API (external id, else the row id —
    /// the sync engine's rule for calendar-level calls).
    google_calendar_id: String,
    /// The loaded ACL rules (empty while loading).
    entries: Vec<gcalendar_google::CalendarAclRule>,
    /// Invite-row drafts.
    invite_email: String,
    invite_role: gcalendar_google::AclRole,
    job: std::sync::Arc<std::sync::Mutex<AclJob>>,
    /// Inline modal error (validation / 403 / 404 / auth / list network),
    /// reset on a successful op.
    error: Option<String>,
}

impl Default for CalendarShareModal {
    fn default() -> Self {
        Self {
            open: false,
            calendar_id: None,
            calendar_name: String::new(),
            account_id: String::new(),
            account_email: String::new(),
            google_calendar_id: String::new(),
            entries: Vec::new(),
            invite_email: String::new(),
            invite_role: gcalendar_google::AclRole::Reader,
            job: std::sync::Arc::new(std::sync::Mutex::new(AclJob::default())),
            error: None,
        }
    }
}

impl CalendarShareModal {
    /// Close and drop the target + drafts (Cancel / Esc / target gone).
    fn close(&mut self) {
        self.open = false;
        self.calendar_id = None;
        self.calendar_name.clear();
        self.account_id.clear();
        self.account_email.clear();
        self.google_calendar_id.clear();
        self.entries.clear();
        self.invite_email.clear();
        self.invite_role = gcalendar_google::AclRole::Reader;
        self.error = None;
    }
}

/// Unique ID for the share modal's persisted state.
fn calendar_share_modal_id() -> egui::Id {
    egui::Id::unique("calendar-share-modal")
}

/// 0.22.0: the share modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
pub(crate) fn calendar_share_area_id() -> egui::Id {
    egui::Id::unique("calendar-share-window")
}

/// 0.22.0: test accessor — the persisted invite-role draft of the calendar
/// share modal (`None` while the modal state is absent). Used by the
/// headless popup-in-modal test in `main.rs`.
pub(crate) fn calendar_share_invite_role(
    ctx: &egui::Context,
) -> Option<gcalendar_google::AclRole> {
    ctx.data_mut(|d| d.get_persisted::<CalendarShareModal>(calendar_share_modal_id()))
        .map(|m| m.invite_role)
}

/// The existing auth-failure path (the sync engine's `mark_status` rule): a
/// 401/dead grant marks THIS account Reauth without touching the others —
/// store + in-memory snapshot, so the auth banner reflects it.
fn mark_account_reauth(app: &mut GCalendarApp, account_id: &str) {
    if let Some(db) = app.db.as_ref()
        && let Ok(list) = db.list_accounts()
        && let Some(mut a) = list.into_iter().find(|a| a.id == account_id)
    {
        a.status = AccountStatus::Reauth;
        let _ = db.upsert_account(&a);
    }
    if let Some(a) = app.accounts.iter_mut().find(|a| a.id == account_id) {
        a.status = AccountStatus::Reauth;
    }
}

/// Land an inserted rule: replace the existing rule with the same scope
/// (Google re-shares in place), else append.
fn upsert_acl_entry(
    entries: &mut Vec<gcalendar_google::CalendarAclRule>,
    rule: gcalendar_google::CalendarAclRule,
) {
    match entries.iter().position(|r| {
        r.scope.scope_type == rule.scope.scope_type && r.scope.value == rule.scope.value
    }) {
        Some(i) => entries[i] = rule,
        None => entries.push(rule),
    }
}

/// Map a Google error onto the modal's failure categories (never panics):
/// 401 / dead grant → Reauth, transport → Network, everything else → Api
/// with the Google message wrapped in the localized
/// `calendar.share.failed` template.
fn map_acl_error(e: &gcalendar_google::client::GoogleError, locale: &str) -> AclFailure {
    let tr = |k: &str| gcalendar_i18n::tr(locale, k).unwrap_or_else(|| k.to_string());
    match e {
        gcalendar_google::client::GoogleError::Reauth(_)
        | gcalendar_google::client::GoogleError::Api { status: 401, .. } => AclFailure::Reauth,
        gcalendar_google::client::GoogleError::Http(_) => {
            AclFailure::Network(tr("calendar.share.network"))
        }
        other => {
            let detail = match other {
                gcalendar_google::client::GoogleError::Api { message, .. } => message.clone(),
                gcalendar_google::client::GoogleError::Auth(m) => m.clone(),
                gcalendar_google::client::GoogleError::Db(e) => e.to_string(),
                other => other.to_string(),
            };
            AclFailure::Api(gcalendar_i18n::fmt_msg(&tr("calendar.share.failed"), &[&detail]))
        }
    }
}

/// Run one ACL operation (worker-thread side). The account's tokens are
/// checked on open; a race between check and thread lands here as NoToken.
fn run_acl_op(
    account_id: &str,
    google_calendar_id: &str,
    locale: &str,
    op: AclOp,
) -> AclJobOutcome {
    let Some(tokens) = crate::load_tokens(account_id) else {
        return AclJobOutcome::NoToken;
    };
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return AclJobOutcome::Failed(AclFailure::Network(
            gcalendar_i18n::tr(locale, "calendar.share.network").unwrap_or_default(),
        ));
    };
    let client = gcalendar_google::client::HttpGoogle::new();
    match op {
        AclOp::List => match rt.block_on(client.acl_list(&tokens, google_calendar_id)) {
            Ok(rules) => AclJobOutcome::List(rules),
            Err(e) => AclJobOutcome::Failed(map_acl_error(&e, locale)),
        },
        AclOp::Invite { email, role } => {
            let payload = gcalendar_google::acl::acl_invite_payload(&email, role);
            match rt.block_on(client.acl_insert(&tokens, google_calendar_id, payload)) {
                Ok(rule) => AclJobOutcome::Changed(AclChange::Inserted(rule)),
                Err(e) => AclJobOutcome::Failed(map_acl_error(&e, locale)),
            }
        }
        AclOp::Revoke { rule_id } => {
            match rt.block_on(client.acl_delete(&tokens, google_calendar_id, &rule_id)) {
                Ok(()) => AclJobOutcome::Changed(AclChange::Deleted(rule_id)),
                Err(e) => AclJobOutcome::Failed(map_acl_error(&e, locale)),
            }
        }
    }
}

/// Spawn one ACL operation on a background thread (the migration-modal job
/// pattern): mark the slot busy, run the live API call off the UI thread,
/// post the outcome back and request a repaint.
fn spawn_acl_job(
    ctx: &egui::Context,
    job: &std::sync::Arc<std::sync::Mutex<AclJob>>,
    account_id: &str,
    google_calendar_id: &str,
    locale: &str,
    op: AclOp,
) {
    {
        let mut slot = job.lock().unwrap_or_else(|p| p.into_inner());
        slot.busy = true;
        slot.is_list = matches!(op, AclOp::List);
        slot.outcome = None;
    }
    let job = std::sync::Arc::clone(job);
    let repaint = ctx.clone();
    let account_id = account_id.to_string();
    let google_calendar_id = google_calendar_id.to_string();
    let locale = locale.to_string();
    std::thread::spawn(move || {
        let outcome = run_acl_op(&account_id, &google_calendar_id, &locale, op);
        let mut slot = job.lock().unwrap_or_else(|p| p.into_inner());
        slot.outcome = Some(outcome);
        slot.busy = false;
        drop(slot);
        repaint.request_repaint();
    });
}

/// Open the Share modal for one calendar. Local calendars are refused (the
/// menu renders the item disabled with the hint; this is the second layer).
/// Stamps the target + account, then kicks the ACL list fetch as a live
/// background call.
pub(crate) fn open_calendar_share_modal(
    ctx: &egui::Context,
    app: &mut GCalendarApp,
    calendar: &Calendar,
) {
    if !calendar_shareable(calendar) {
        return;
    }
    let Some(account) = app.accounts.iter().find(|a| a.id == calendar.account_id) else {
        return;
    };
    let google_calendar_id = calendar
        .external_id
        .clone()
        .unwrap_or_else(|| calendar.id.clone());
    let id = calendar_share_modal_id();
    reset_modal_anim_start(ctx, calendar_share_area_id());
    let job = std::sync::Arc::new(std::sync::Mutex::new(AclJob::default()));
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            CalendarShareModal {
                open: true,
                calendar_id: Some(calendar.id.clone()),
                calendar_name: calendar.summary.clone(),
                account_id: account.id.clone(),
                account_email: account.account_email.clone(),
                google_calendar_id: google_calendar_id.clone(),
                entries: Vec::new(),
                invite_email: String::new(),
                invite_role: gcalendar_google::AclRole::Reader,
                job: std::sync::Arc::clone(&job),
                error: None,
            },
        )
    });
    // No stored tokens → open with the sign-in hint instead of a doomed
    // request (the worker's NoToken outcome covers the check/thread race).
    if crate::load_tokens(&account.id).is_none() {
        if let Some(mut modal) = ctx.data_mut(|d| d.get_persisted::<CalendarShareModal>(id)) {
            modal.error = Some(
                gcalendar_i18n::tr(&app.locale, "calendar.share.no_token")
                    .unwrap_or_else(|| "calendar.share.no_token".into()),
            );
            ctx.data_mut(|d| d.insert_persisted(id, modal));
        }
        return;
    }
    spawn_acl_job(
        ctx,
        &job,
        &account.id,
        &google_calendar_id,
        &app.locale,
        AclOp::List,
    );
}

/// Capture-only (documentation screenshots — the `feature_shots` harness in
/// main.rs): open the Share modal seeded with demo ACL rules, no token check
/// and no network job, so a headless capture shows a populated "People with
/// access" list. Mirrors the persisted state [`open_calendar_share_modal`]
/// inserts; the live open path above is untouched.
pub fn open_share_modal_for_capture(
    ctx: &egui::Context,
    calendar: &Calendar,
    account_email: &str,
) {
    let rule = |who: &str, role: &str| gcalendar_google::CalendarAclRule {
        kind: "calendarAcl".into(),
        etag: None,
        id: Some(format!("user:{who}")),
        role: role.into(),
        scope: gcalendar_google::AclScope {
            scope_type: "user".into(),
            value: Some(who.into()),
        },
    };
    let id = calendar_share_modal_id();
    reset_modal_anim_start(ctx, calendar_share_area_id());
    // Settle the fade-in for the still frame: the capture path renders a
    // single frame, so a fresh `Instant::now()` would leave the panel
    // mid-fade (anim_p ≈ 0 → translucent scrim + panel). Backdating the
    // start makes progress resolve to 1.0 — the settled, fully-opaque state
    // the documentation shows. Production open paths keep the fresh reset
    // (above) so the fade plays there.
    let settled = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(5))
        .unwrap_or_else(std::time::Instant::now);
    ctx.data_mut(|d| {
        d.insert_temp(calendar_share_area_id().with("modal_anim_start"), Some(settled));
    });
    ctx.data_mut(|d| {
        d.insert_persisted(
            id,
            CalendarShareModal {
                open: true,
                calendar_id: Some(calendar.id.clone()),
                calendar_name: calendar.summary.clone(),
                account_id: calendar.account_id.clone(),
                account_email: account_email.into(),
                google_calendar_id: calendar
                    .external_id
                    .clone()
                    .unwrap_or_else(|| calendar.id.clone()),
                entries: vec![
                    rule(account_email, "owner"),
                    rule("ana@gcalendar.local", "writer"),
                    rule("team@example.com", "reader"),
                ],
                invite_email: String::new(),
                invite_role: gcalendar_google::AclRole::Reader,
                job: Default::default(),
                error: None,
            },
        )
    });
}

/// Esc on the Share modal ≈ its Cancel pill: close and drop the target +
/// drafts. Mirrors the cancel branch of `calendar_share_modal` exactly.
pub fn close_calendar_share_modal(ctx: &egui::Context) {
    let id = calendar_share_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<CalendarShareModal>(id))
        .filter(|m| m.open)
    {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// The Share-calendar modal (roadmap 0.3 "Calendar ACL / sharing"): the live
/// ACL list (subject + role + "(you)" marker + per-entry Revoke), an invite
/// row (email field + role dropdown over the four grantable roles) and
/// Share/Cancel pills. Mirrors the D33/D34 modal pattern (egui-persisted
/// state, live snapshot, inline errors, status-line flashes). ACL ops run as
/// direct live client calls on a background thread — not outbox-synced
/// content (see [`spawn_acl_job`]).
fn calendar_share_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = calendar_share_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<CalendarShareModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());

    // Stale-target guard: a sync pull removed the calendar while the modal
    // was open — nothing left to share (same live-snapshot rule as the
    // delete dialog).
    let target_gone = modal
        .calendar_id
        .as_deref()
        .is_none_or(|cid| !app.calendars.iter().any(|c| c.id == cid));
    if target_gone {
        modal.close();
        ctx.data_mut(|d| d.insert_persisted(id, modal));
        return;
    }

    // Poll the background ACL job (migration-modal pattern): apply one
    // completed outcome before rendering.
    let (job_busy, outcome, was_list) = {
        let mut slot = modal.job.lock().unwrap_or_else(|p| p.into_inner());
        (slot.busy, slot.outcome.take(), slot.is_list)
    };
    let mut inserted_landed = false;
    if let Some(outcome) = outcome {
        match outcome {
            AclJobOutcome::List(rules) => {
                modal.entries = rules;
                modal.error = None;
            }
            AclJobOutcome::Changed(AclChange::Inserted(rule)) => {
                upsert_acl_entry(&mut modal.entries, rule);
                modal.invite_email.clear();
                modal.error = None;
                inserted_landed = true;
                app.status_line = tr("calendar.share.granted");
            }
            AclJobOutcome::Changed(AclChange::Deleted(rule_id)) => {
                modal
                    .entries
                    .retain(|r| r.id.as_deref() != Some(rule_id.as_str()));
                modal.error = None;
                app.status_line = tr("calendar.share.revoked");
            }
            AclJobOutcome::NoToken => {
                modal.error = Some(tr("calendar.share.no_token"));
            }
            AclJobOutcome::Failed(AclFailure::Reauth) => {
                // 401 / dead grant → the existing auth-failure path.
                modal.error = Some(tr("calendar.share.auth"));
                let account_id = modal.account_id.clone();
                mark_account_reauth(app, &account_id);
            }
            AclJobOutcome::Failed(AclFailure::Network(msg)) => {
                // Network → status-line message (roadmap decision); also
                // inline when it was the list fetch, so the modal never hangs.
                app.status_line = msg.clone();
                if was_list {
                    modal.error = Some(msg);
                }
            }
            AclJobOutcome::Failed(AclFailure::Api(msg)) => {
                // 403/404/contract → inline modal error.
                modal.error = Some(msg);
            }
        }
    }

    let mut cancel = false;
    let mut invite = false;
    let mut revoke_id: Option<String> = None;
    // Draft buffers — moved out so the widgets can borrow them; written back
    // below (the form modal's immediate-mode rule).
    let mut invite_email = modal.invite_email.clone();
    let mut invite_role = modal.invite_role;
    let calendar_name = modal.calendar_name.clone();
    let account_email = modal.account_email.clone();
    let entries: Vec<gcalendar_google::CalendarAclRule> = modal.entries.clone();

    let spec = ModalSpec {
        id: calendar_share_area_id(),
        title_key: "calendar.share.title",
        pos: [360.0, 180.0],
        min_width: 320.0,
        max_width: Some(CALENDAR_SHARE_MAX_W),
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            // Header: title + the calendar name.
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(strong(tr("calendar.share.title"), 14.0, t.text)));
                ui.add_space(6.0);
                ui.add(egui::Label::new(txt(calendar_name.clone(), 12.0, t.muted)));
            });
            ui.add_space(8.0);
            // People with access: the live ACL list.
            ui.label(txt(tr("calendar.share.people"), 12.0, t.muted));
            ui.add_space(2.0);
            if job_busy {
                ui.add(egui::Label::new(txt(tr("calendar.share.loading"), 11.0, t.muted)));
            } else if entries.is_empty() {
                ui.add(egui::Label::new(txt(tr("calendar.share.empty"), 11.0, t.muted)));
            } else {
                for rule in entries {
                    ui.horizontal(|ui| {
                        ui.add(egui::Label::new(txt(rule.subject(), 12.0, t.text)));
                        if rule.is_self(&account_email) {
                            ui.colored_label(
                                t.muted,
                                txt(tr("calendar.share.you"), 11.0, t.muted),
                            );
                        }
                        // Role: parsed → i18n label; unknown wire value → raw.
                        let role_text = rule
                            .role()
                            .map(|r| tr(r.label_key()))
                            .unwrap_or_else(|| rule.role.clone());
                        ui.colored_label(t.text2, txt(role_text, 11.0, t.text2));
                        // Revoke: never for your own entry (Google refuses it)
                        // and only when Google gave the rule an id.
                        if !rule.is_self(&account_email)
                            && let Some(rule_id) = rule.id.clone()
                        {
                            let revoke =
                                egui::Button::new(txt(tr("calendar.share.revoke"), 11.0, t.danger))
                                    .corner_radius(10.0);
                            if ui.add_enabled(!job_busy, revoke).clicked() {
                                revoke_id = Some(rule_id);
                            }
                        }
                    });
                }
            }
            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            // Invite row: email field + role dropdown.
            ui.label(txt(tr("calendar.share.invite"), 12.0, t.muted));
            ui.horizontal(|ui| {
                let email_resp = ui.add(
                    egui::TextEdit::singleline(&mut invite_email)
                        .hint_text(tr("calendar.share.email_placeholder"))
                        .desired_width(180.0),
                );
                // P13: 0.27.0 — focus-visible ring on the modal dialog input.
                draw_focus_ring(ui, email_resp.rect, email_resp.has_focus(), t);
                egui::ComboBox::from_id_salt("calendar-share-role")
                    .selected_text(tr(invite_role.label_key()))
                    .show_ui(ui, |ui| {
                        for role in gcalendar_google::AclRole::GRANTABLE {
                            ui.selectable_value(&mut invite_role, role, tr(role.label_key()));
                        }
                    });
            });
            // Inline error (validation / 403 / 404 / auth / list network).
            if let Some(error) = &modal.error {
                ui.add_space(6.0);
                ui.add(egui::Label::new(txt(error.clone(), 11.0, t.danger)).wrap());
            }
            ui.add_space(8.0);
            // Pills, right-aligned: Share rightmost, Cancel to its left.
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // 0.25.0 (P2): accent-filled surface → on-accent token.
                let share_pill =
                    egui::Button::new(txt(tr("calendar.share.add"), 12.0, t.on_accent))
                        .fill(t.accent)
                        .corner_radius(14.0)
                        .min_size(Vec2::new(76.0, 28.0));
                if ui.add_enabled(!job_busy, share_pill).clicked() {
                    invite = true;
                }
                let cancel_pill =
                    egui::Button::new(txt(tr("calendars.form_cancel"), 12.0, t.text2))
                        .corner_radius(14.0)
                        .min_size(Vec2::new(76.0, 28.0));
                if ui.add(cancel_pill).clicked() {
                    cancel = true;
                }
            });
        });

    // Write the draft buffers back — unless a successful invite just cleared
    // the email (the clear must survive into the next frame).
    if !inserted_landed {
        modal.invite_email = invite_email;
    }
    modal.invite_role = invite_role;

    if cancel || result.chrome_close_clicked {
        modal.close();
    }
    if invite && !job_busy {
        let email = modal.invite_email.trim().to_string();
        if !valid_invite_email(&email) {
            modal.error = Some(tr("calendar.share.invalid_email"));
        } else {
            let role = modal.invite_role;
            let account_id = modal.account_id.clone();
            let gid = modal.google_calendar_id.clone();
            let job = std::sync::Arc::clone(&modal.job);
            spawn_acl_job(ctx, &job, &account_id, &gid, &locale, AclOp::Invite { email, role });
            modal.error = None;
        }
    }
    if let Some(rule_id) = revoke_id
        && !job_busy
    {
        let account_id = modal.account_id.clone();
        let gid = modal.google_calendar_id.clone();
        let job = std::sync::Arc::clone(&modal.job);
        spawn_acl_job(ctx, &job, &account_id, &gid, &locale, AclOp::Revoke { rule_id });
        modal.error = None;
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

// ------------------------------------------------------------------ header

/// Task D4: keyboard shortcut hint shown next to each view in the view
/// dropdown (mirrors the D/W/M/A single-key shortcuts).
fn view_hint(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Day => "D",
        ViewMode::Week => "W",
        ViewMode::Month => "M",
        ViewMode::Agenda => "A",
    }
}

/// i18n key of a view's display name (same keys the old selectable labels used).
fn view_i18n_key(mode: ViewMode) -> &'static str {
    match mode {
        ViewMode::Day => "view.day",
        ViewMode::Week => "view.week",
        ViewMode::Month => "view.month",
        ViewMode::Agenda => "view.agenda",
    }
}

/// Task D4: dropdown trigger / menu label: localized view name + shortcut hint,
/// e.g. `"Week (W)"`.
fn view_trigger_label(mode: ViewMode, locale: &str) -> String {
    let name = gcalendar_i18n::tr(locale, view_i18n_key(mode)).unwrap_or_default();
    format!("{name} ({})", view_hint(mode))
}

/// Task D4: visible header title — the stored `header_title` setting when set,
/// else the i18n `app.title` fallback.
fn header_title_text(stored: &str, locale: &str) -> String {
    let s = stored.trim();
    if s.is_empty() {
        gcalendar_i18n::tr(locale, "app.title").unwrap_or_else(|| "gcalendar".into())
    } else {
        s.to_string()
    }
}

/// Task D4: normalize the inline title editor's draft before persisting:
/// trimmed and capped at 32 characters (`""` clears the setting).
fn normalize_header_title(input: &str) -> String {
    input.trim().chars().take(32).collect()
}

/// Task D4: visual state of the topbar sync button.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SyncVisual {
    /// A sync is running (accent + spinning-ish glyph).
    Busy,
    /// Idle but outbox rows await sync (warning-ish + count).
    Pending,
    /// Idle with an empty outbox (muted check).
    Idle,
}

fn sync_visual(in_flight: bool, pending: i64) -> SyncVisual {
    if in_flight {
        SyncVisual::Busy
    } else if pending > 0 {
        SyncVisual::Pending
    } else {
        SyncVisual::Idle
    }
}

/// Task D4: sync button label: `⟳` while in flight, `⟳ {n}` when the outbox has
/// pending/failed rows, `✓` when everything is synced.
fn sync_button_label(in_flight: bool, pending: i64) -> String {
    match sync_visual(in_flight, pending) {
        SyncVisual::Busy => "⟳".into(),
        SyncVisual::Pending => format!("⟳ {pending}"),
        SyncVisual::Idle => "✓".into(),
    }
}

/// Task D4: sync button colour per state (idle = success, busy = accent,
/// pending = now/warm tone).
fn sync_button_color(state: SyncVisual, t: &Tokens) -> Color32 {
    match state {
        SyncVisual::Busy => t.accent,
        SyncVisual::Pending => t.now,
        SyncVisual::Idle => t.success,
    }
}

/// 0.25.0 (P11): the spin angle (radians, clockwise) for the busy sync
/// glyph, or 0.0 when not spinning. The loop is a 0.9 s linear rotation —
/// the reference design system's `gm3-spin` (0.9s linear infinite). egui has
/// no CSS animation, but `epaint::TextShape` carries a native `angle`
/// (rotation about the shape's `pos`), so the ⟳ glyph rotates per frame;
/// the start instant lives in ctx temp data (set on the first busy frame,
/// cleared when idle) and a 16 ms repaint keeps the rotation moving.
/// `MotionMode::Off` resolves to `spinning = false` at the call site —
/// static glyph, no repaint loop.
fn sync_spin_angle(ctx: &egui::Context, spinning: bool) -> f32 {
    const LOOP_MS: f32 = 900.0;
    let id = egui::Id::unique("sync_spin_start");
    if !spinning {
        ctx.data_mut(|d| d.insert_temp(id, None::<std::time::Instant>));
        return 0.0;
    }
    let start: Option<std::time::Instant> = ctx.data(|d| d.get_temp(id)).flatten();
    let start = start.unwrap_or_else(|| {
        let now = std::time::Instant::now();
        ctx.data_mut(|d| d.insert_temp(id, Some(now)));
        now
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(16));
    (start.elapsed().as_millis() as f32 / LOOP_MS).fract() * std::f32::consts::TAU
}

/// Task D4: 68 px topbar. Three clusters: left (brand chip, click-to-edit app
/// title, Today pill, ‹ ›, period title), middle (search pill with magnifier,
/// `Ctrl+K` kbd hint, X clear), right (conflicts badge, state-colored sync
/// button with pending chip, view dropdown with D/W/M/A hints, density toggle,
/// tasks toggle, gear menu, sidebar toggle).
///
/// The pending-sync count comes from `gcalendar_db::Db::pending_sync_count()`
/// only when a real store is open (`app.db` is `Some` and not screenshot mode);
/// the count is a tiny indexed `COUNT(*)` so it is read per frame.
///
/// Density: the toggle + persisted `density` setting land here; hour height
/// is density-driven (task D12): 60 px comfortable (default), 44 px compact.
fn header(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    let ctx = ui.ctx().clone();
    let locale = app.locale.clone();
    let title_text = header_title_text(&app.header_title, &locale);
    let view_label = view_trigger_label(app.view, &locale);
    let pending = if app.db.is_some() && app.screenshot.is_none() {
        app.db
            .as_ref()
            .and_then(|d| d.pending_sync_count().ok())
            .unwrap_or(0)
    } else {
        0
    };
    let sync_label = sync_button_label(app.sync_in_flight, pending);
    let sync_color = sync_button_color(sync_visual(app.sync_in_flight, pending), t);
    let conflicts = app.conflicts.len();
    let has_migration = has_demo_rows(&migration_inventory(app));
    // "Reminders…" in the gear menu targets the selected account's first
    // calendar, same scope the sidebar lists.
    let reminder_cal = app
        .calendars
        .iter()
        .find(|c| app.selected_account.as_ref().map_or(true, |a| &c.account_id == a))
        .or_else(|| app.calendars.first())
        .map(|c| (c.id.clone(), c.summary.clone()));

    ui.horizontal_centered(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;

        // ---- left cluster ------------------------------------------------
        let (chip_rect, _) = ui.allocate_exact_size(Vec2::new(32.0, 32.0), Sense::hover());
        ui.painter().rect_filled(chip_rect, 8.0, t.accent_container);
        ui.painter().text(
            chip_rect.center(),
            egui::Align2::CENTER_CENTER,
            "▦",
            FontId::proportional(16.0),
            t.on_accent_container,
        );
        ui.label(strong("gCal", 12.0, t.muted));
        ui.add_space(2.0);

        // Click-to-edit app title (Tempora headerTitle): label → inline
        // TextEdit (32-char cap), Enter/blur commits to db setting
        // `header_title`, Esc reverts.
        if app.header_title_editing {
            let edit_id = egui::Id::unique("topbar-header-title-edit");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut app.header_title_draft)
                    .id(edit_id)
                    .char_limit(32)
                    .font(FontId::proportional(15.0))
                    .desired_width(150.0),
            );
            if !resp.has_focus() && !resp.lost_focus() {
                resp.request_focus();
            }
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
            if esc {
                app.header_title_editing = false;
                app.header_title_draft.clear();
            } else if enter || resp.lost_focus() {
                let clean = normalize_header_title(&app.header_title_draft);
                app.header_title = clean.clone();
                if let Some(d) = app.db.as_ref() {
                    // Empty string clears the override: `header_title_text`
                    // then falls back to the i18n `app.title`.
                    let _ = d.set_setting("header_title", &clean);
                }
                app.header_title_draft = clean;
                app.header_title_editing = false;
            }
        } else {
            let title_resp = ui
                .add(egui::Label::new(strong(title_text, 15.0, t.text)).sense(Sense::click()))
                .on_hover_text(
                    gcalendar_i18n::tr(&locale, "topbar.edit_title").unwrap_or_default(),
                );
            if title_resp.clicked() {
                app.header_title_editing = true;
                app.header_title_draft = header_title_text(&app.header_title, &locale);
                ui.memory_mut(|m| m.request_focus(egui::Id::unique("topbar-header-title-edit")));
            }
        }

        if ui
            .add(
                egui::Button::new(txt(
                    gcalendar_i18n::tr(&locale, "today").unwrap_or_default(),
                    12.0,
                    t.accent,
                ))
                .corner_radius(14.0),
            )
            .clicked()
        {
            // Today in the display timezone, same rule as the `T` shortcut.
            // 0.26.0 (P7): the anchor jump slides the view stage in the
            // travel direction (a no-op when already on today).
            let to = gcalendar_core::policy::local_date(app.display_tz.as_deref(), &Utc::now());
            app.jump_anchor(to);
        }
        if ui
            .button("‹")
            .on_hover_text(gcalendar_i18n::tr(&locale, "nav.prev").unwrap_or_default())
            .clicked()
        {
            app.shift(-1);
        }
        if ui
            .button("›")
            .on_hover_text(gcalendar_i18n::tr(&locale, "nav.next").unwrap_or_default())
            .clicked()
        {
            app.shift(1);
        }
        ui.add(egui::Label::new(txt(period_title(app), 14.0, t.text2)).truncate());

        // ---- center: search pill ------------------------------------------
        // Narrow windows shrink the search box instead of clipping buttons.
        let search_w = (ui.available_width() * 0.26).clamp(88.0, 240.0);
        let search_id = egui::Id::unique("topbar-search");
        let focused = ui.memory(|m| m.has_focus(search_id));
        let search_stroke = if focused {
            Stroke::new(1.0, t.accent)
        } else {
            Stroke::new(1.0, t.border)
        };
        let pill_resp = Frame::NONE
            .fill(t.surface)
            .stroke(search_stroke)
            .corner_radius(18.0)
            .inner_margin(egui::Margin::symmetric(10, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if ui
                        .add(egui::Label::new(txt("⌕", 13.0, t.muted)).sense(Sense::click()))
                        .on_hover_text(
                            gcalendar_i18n::tr(&locale, "search.hint").unwrap_or_default(),
                        )
                        .clicked()
                    {
                        app.open_palette();
                    }
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut app.palette_query)
                            .id(search_id)
                            .frame(Frame::NONE)
                            .font(FontId::proportional(12.5))
                            .hint_text(
                                gcalendar_i18n::tr(&locale, "search.hint").unwrap_or_default(),
                            )
                            .desired_width(search_w),
                    );
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        app.open_palette();
                    }
                    if !app.palette_query.is_empty()
                        && ui
                            .add(
                                egui::Button::new(txt("✕", 10.0, t.muted))
                                    .frame(false)
                                    .corner_radius(10.0),
                            )
                            .on_hover_text(
                                gcalendar_i18n::tr(&locale, "search.hint").unwrap_or_default(),
                            )
                            .clicked()
                    {
                        app.palette_query.clear();
                    }
                    if ui
                        .add(
                            egui::Label::new(txt("Ctrl+K", 10.0, t.muted))
                                .sense(Sense::click()),
                        )
                        .on_hover_text(
                            gcalendar_i18n::tr(&locale, "search.hint").unwrap_or_default(),
                        )
                        .clicked()
                    {
                        app.open_palette();
                    }
                });
            });
        // P13: 0.27.0 — focus-visible ring. The search pill doubles as the
        // command palette's query field (Ctrl+K opens the palette over this
        // same input), so one ring covers both named P13 surfaces.
        draw_focus_ring(ui, pill_resp.response.rect, focused, &t);
        // 0.28.0 (P16): the anchored search dropdown attaches to this rect.
        app.search_pill_rect = Some(pill_resp.response.rect);

        // ---- right cluster (right-to-left insertion order) ----------------
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Sidebar toggle stays a visible button.
            if ui
                .button("☰")
                .on_hover_text(gcalendar_i18n::tr(&locale, "panel.sidebar").unwrap_or_default())
                .clicked()
            {
                app.sidebar_open = !app.sidebar_open;
            }
            // Gear: theme toggle, .ics export/import, Reminders…, Migration.
            ui.menu_button(txt("⚙", 14.0, t.text), |ui| {
                let theme_glyph = if app.dark { "◐" } else { "◑" };
                if ui
                    .button(format!(
                        "{theme_glyph}  {}",
                        gcalendar_i18n::tr(&locale, "panel.theme").unwrap_or_default()
                    ))
                    .clicked()
                {
                    app.dark = !app.dark;
                    install(&ctx, app.dark);
                }
                ui.separator();
                if ui
                    .button(
                        gcalendar_i18n::tr(&locale, "ics.export_range").unwrap_or_default(),
                    )
                    .clicked()
                {
                    app.export_ics_range();
                }
                if ui
                    .button(gcalendar_i18n::tr(&locale, "ics.import").unwrap_or_default())
                    .clicked()
                {
                    open_ics_import_window(&ctx, app);
                }
                if let Some((cal_id, cal_name)) = &reminder_cal
                    && ui
                        .button(
                            gcalendar_i18n::tr(&locale, "reminder_editor.open")
                                .unwrap_or_default(),
                        )
                        .clicked()
                {
                    open_reminder_editor_modal(&ctx, cal_id.clone(), cal_name.clone());
                }
                if has_migration
                    && ui
                        .button(
                            gcalendar_i18n::tr(&locale, "migration.open").unwrap_or_default(),
                        )
                        .clicked()
                {
                    open_migration_modal(&ctx);
                }
            })
            .response
            .on_hover_text(gcalendar_i18n::tr(&locale, "topbar.settings").unwrap_or_default());

            // Tasks toggle (D11): accent when the tasks right rail is shown.
            // Repointed from the old left-sidebar `tasks_open` section.
            if ui
                .selectable_label(
                    app.tasks_rail_open,
                    txt(
                        "☑",
                        14.0,
                        if app.tasks_rail_open { t.accent } else { t.text2 },
                    ),
                )
                .on_hover_text(gcalendar_i18n::tr(&locale, "tasks.rail_toggle").unwrap_or_default())
                .clicked()
            {
                set_tasks_rail_open(app, !app.tasks_rail_open);
            }

            // Density toggle (state persisted as `density` = compact|comfortable).
            let density_glyph = if app.density_compact { "▦" } else { "▤" };
            if ui
                .selectable_label(
                    app.density_compact,
                    txt(
                        density_glyph,
                        14.0,
                        if app.density_compact { t.accent } else { t.text2 },
                    ),
                )
                .on_hover_text(gcalendar_i18n::tr(&locale, "topbar.density").unwrap_or_default())
                .clicked()
            {
                app.density_compact = !app.density_compact;
                if let Some(d) = app.db.as_ref() {
                    let value = if app.density_compact { "compact" } else { "comfortable" };
                    let _ = d.set_setting("density", value);
                }
            }

            // View dropdown (replaces the four selectable view labels) with
            // D/W/M/A shortcut hints in the 176 px menu.
            ui.menu_button(txt(view_label, 12.0, t.text), |ui| {
                ui.set_min_width(176.0);
                for mode in [
                    ViewMode::Day,
                    ViewMode::Week,
                    ViewMode::Month,
                    ViewMode::Agenda,
                ] {
                    let label = view_trigger_label(mode, &locale);
                    if ui
                        .add(egui::Button::selectable(app.view == mode, label))
                        .clicked()
                    {
                        // 0.26.0 (P7): the view switch fades the stage in
                        // (`switch_view`); a repeat switch is a no-op.
                        app.switch_view(mode);
                    }
                }
            })
            .response
            .on_hover_text(gcalendar_i18n::tr(&locale, "topbar.views").unwrap_or_default());

            // State-colored sync button: busy / pending count / idle.
            // 0.25.0 (P11): while a sync is in flight (and motion isn't
            // Off), the ⟳ glyph spins — the button label goes transparent
            // (keeping the button's exact geometry) and a rotated copy of
            // the glyph paints on top, once per 16 ms frame over the 0.9 s
            // linear loop.
            let spinning = app.sync_in_flight && app.animation != crate::MotionMode::Off;
            let spin_angle = sync_spin_angle(&ctx, spinning);
            let sync_btn_fg = if spinning { Color32::TRANSPARENT } else { sync_color };
            let sync_resp = ui
                .add(
                    egui::Button::new(txt(sync_label.clone(), 12.0, sync_btn_fg))
                        .corner_radius(14.0),
                )
                .on_hover_text(gcalendar_i18n::tr(&locale, "sync_now").unwrap_or_default());
            if sync_resp.clicked() {
                app.start_sync();
            }
            if spinning {
                let galley = ui
                    .painter()
                    .layout_no_wrap("⟳".to_string(), FontId::proportional(12.0), sync_color);
                // Rotate about the glyph's centre: the tessellator rotates
                // the whole galley about `TextShape::pos`, so place the
                // galley top-left such that `pos + R(angle)·(size/2)` lands
                // on the button centre (Rot2::from_angle = the tessellator's
                // own rotation, clockwise on screen).
                let (s, c) = spin_angle.sin_cos();
                let half = galley.size() / 2.0;
                let center = sync_resp.rect.center();
                let pos =
                    center - egui::vec2(c * half.x - s * half.y, s * half.x + c * half.y);
                let mut glyph = egui::epaint::TextShape::new(pos, galley, sync_color);
                glyph.angle = spin_angle;
                ui.painter().add(glyph);
            }

            // Conflicts badge (0.4.1): opens the conflicts modal — each row
            // offers Restore local / Keep remote plus a bulk resolve.
            if conflicts > 0 {
                // 0.29.0 (P19): the conflicts indicator is now a warning-triad
                // pill (soft warning fill + 1 px warning border, rounded-full,
                // ref TopBar conflict pill) instead of a bare glyph. The
                // tooltip and click-to-open are unchanged.
                let responded = egui::Frame::NONE
                    .fill(t.warning_bg)
                    .stroke(Stroke::new(1.0, t.warning))
                    .corner_radius(12.0)
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            ui.add(egui::Label::new(txt("⚠", 12.0, t.warning)));
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(conflicts.to_string())
                                        .monospace()
                                        .size(12.0)
                                        .color(t.warning),
                                ),
                            );
                        });
                    })
                    .response
                    .on_hover_text(
                        gcalendar_i18n::tr(&locale, "topbar.conflicts").unwrap_or_default(),
                    )
                    .clicked();
                if responded {
                    open_conflicts_modal(&ctx);
                }
            }
        });
    });
}

fn period_title(app: &GCalendarApp) -> String {
    let (fd, td) = view_span(app);
    if app.view == ViewMode::Month {
        // The grid is padded to whole weeks, so the title comes from the
        // anchored month itself, not from the first (possibly leading) cell.
        let first = first_of_month(app.anchor);
        return gcalendar_i18n::format_month(&app.locale, first.year(), first.month());
    }
    if app.view == ViewMode::Agenda {
        let template = gcalendar_i18n::tr(&app.locale, "period.agenda").unwrap_or_else(|| "{} +{}d".into());
        return gcalendar_i18n::fmt_msg(
            &template,
            &[&fmt_day(&app.locale, fd), &app.agenda_days.to_string()],
        );
    }
    if fd == td {
        return gcalendar_i18n::period_title_for_day(&app.locale, fd);
    }
    gcalendar_i18n::period_title_for_week(&app.locale, fd, td)
}

fn fmt_day(tag: &str, d: NaiveDate) -> String {
    let dt = Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
    gcalendar_i18n::format_datetime(tag, &dt, gcalendar_i18n::DateFormat::Short)
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// P10: 0.27.0 — the agenda date badge (1st-of-month label). Uses the
/// i18n crate's localized short month names ("1 Dec" / "1 января").
fn agenda_badge_text(tag: &str, d: NaiveDate) -> String {
    if d.day() == 1 {
        format!("{} {}", d.day(), gcalendar_i18n::month_name(tag, d.month()))
    } else {
        d.day().to_string()
    }
}

fn first_of_month(d: NaiveDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d)
}

/// Inclusive `[first, last]` calendar days visible in the active view, in the
/// display zone. The week always starts on Monday; the month view always
/// starts on the 1st and pads to whole weeks.
fn view_span(app: &GCalendarApp) -> (NaiveDate, NaiveDate) {
    match app.view {
        ViewMode::Day => (app.anchor, app.anchor),
        ViewMode::Week => {
            let days = week_days(app.anchor);
            (days[0], days[6])
        }
        ViewMode::Month => {
            let first = first_of_month(app.anchor);
            let lead = first.weekday().num_days_from_monday() as i64;
            let cells = ((lead + days_in_month(first) as i64 + 6) / 7) * 7;
            let base = first - chrono::Duration::days(lead);
            (base, base + chrono::Duration::days(cells - 1))
        }
        ViewMode::Agenda => agenda_scope_span(app.anchor, app.agenda_days, app.agenda_scope),
    }
}

/// Visible period, bounded by the display zone (spec §5.7): (from, to).
pub fn range(app: &GCalendarApp) -> (DateTime<Utc>, DateTime<Utc>) {
    let (first, last) = view_span(app);
    let tz = app.display_tz.as_deref();
    let (from, _) = gcalendar_core::policy::day_bounds(tz, first);
    let (_, to) = gcalendar_core::policy::day_bounds(tz, last);
    (from, to)
}

// ----------------------------------------------------------------- sidebar

/// Task D5: Tempora LeftSidebar is a 224 px rail (`max-w-[224px]` in the
/// design copy); the egui panel had grown to 230 px.
const SIDEBAR_WIDTH: f32 = 224.0;

/// D5 FAB: the keyboard hint shown on the Create pill. Pinned to the
/// `create` entry of the shared shortcut map by
/// `fab_hint_matches_the_create_shortcut`, so the hint can never drift from
/// the actual shortcut.
const FAB_HINT: &str = "C";
/// D5 sidebar geometry (design-copy D5 / Tempora LeftSidebar.svelte):
/// h-11 rounded-2xl FAB pill, 7×28 px circular mini-month cells with h-7
/// nav buttons, 16 px swatch checkbox rows.
const SIDEBAR_FAB_H: f32 = 44.0;
const SIDEBAR_FAB_RADIUS: f32 = 16.0;
const MINI_CELL: f32 = 28.0;
const MINI_GAP: f32 = 2.0;
const MINI_NAV: f32 = 28.0;
const SWATCH: f32 = 16.0;
const CAL_ROW_H: f32 = 28.0;

/// N24/D5 preempt window: an event starting in less than 15 minutes
/// outranks a live event in the Up-Next card (design-copy N24/D5 rule:
/// "event starting <15 min outranks live event").
const PREEMPT_WINDOW_SECS: i64 = 15 * 60;

/// D5 Up-Next card geometry: rounded border card with padding, and a
/// rounded countdown chip (danger-bg for live, accent-container for
/// upcoming).
const UP_NEXT_CARD_PAD: f32 = 8.0;
const UP_NEXT_CARD_RADIUS: f32 = 8.0;
const UP_NEXT_CHIP_H: f32 = 20.0;
const UP_NEXT_CHIP_RADIUS: f32 = 4.0;

/// N24/D5 preempt predicate: true while `start` is strictly within the next
/// 15 minutes (already-started events never qualify).
fn is_up_next_preempt(now: DateTime<Utc>, start: DateTime<Utc>) -> bool {
    let secs = (start - now).num_seconds();
    secs > 0 && secs < PREEMPT_WINDOW_SECS
}

/// N24 Up-Next scan window: from `now` through the end of tomorrow in the
/// display zone ("today/tomorrow, not ended").
fn up_next_window(tz: Option<&str>, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let today = gcalendar_core::policy::local_date(tz, &now);
    let (_, to) = gcalendar_core::policy::day_bounds(tz, today + chrono::Duration::days(1));
    (now, to)
}

/// D5 card scan window: from the start of today in the display zone through
/// the end of tomorrow, so currently-live occurrences that started today are
/// included alongside upcoming ones.
fn up_next_card_window(tz: Option<&str>, now: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let today = gcalendar_core::policy::local_date(tz, &now);
    let (from, _) = gcalendar_core::policy::day_bounds(tz, today);
    let (_, to) = gcalendar_core::policy::day_bounds(tz, today + chrono::Duration::days(1));
    (from, to)
}

/// End instant of one concrete occurrence: recurring instances keep the
/// master's duration instead of the master row's end date.
fn occurrence_end(ev: &Event, st: DateTime<Utc>) -> DateTime<Utc> {
    st + ev.end.signed_duration_since(ev.start)
}

/// D5 Up-Next selection with live-event support and the preempt rule:
/// - upcoming events starting in <15 min (preempt) outrank live events;
/// - otherwise a live event (started, not ended) outranks later upcoming;
/// - otherwise the earliest upcoming non-all-day occurrence.
/// Ordering/truncation is delegated to [`gcalendar_native::up_next`] — no
/// duplicate sort logic here.
#[derive(Debug, Clone)]
struct UpNextSelection {
    ev: Event,
    start: DateTime<Utc>,
    live: bool,
}

/// Feed the bucket through the shared native tray model ordering
/// ([`gcalendar_native::up_next`]: start time then account id, stable) and
/// resolve the top `TrayItem` back to its occurrence.
fn earliest_by_native_up_next(
    bucket: Vec<(Event, DateTime<Utc>)>,
) -> Option<(Event, DateTime<Utc>)> {
    let items: Vec<gcalendar_native::TrayItem> = bucket
        .iter()
        .map(|(ev, st)| gcalendar_native::TrayItem {
            account_id: ev.account_id.clone(),
            summary: ev.id.clone(), // stable id key to resolve the tray item back
            start: *st,
            is_task: false,
        })
        .collect();
    let top = gcalendar_native::up_next(&items, 1).into_iter().next()?;
    bucket.into_iter().find(|(ev, st)| {
        ev.id == top.summary && ev.account_id == top.account_id && *st == top.start
    })
}

fn select_up_next(
    occ: &[(Event, DateTime<Utc>)],
    now: DateTime<Utc>,
) -> Option<UpNextSelection> {
    let mut preempt: Vec<(Event, DateTime<Utc>)> = Vec::new();
    let mut live: Vec<(Event, DateTime<Utc>)> = Vec::new();
    let mut upcoming: Vec<(Event, DateTime<Utc>)> = Vec::new();
    for (ev, st) in occ {
        if ev.all_day {
            continue;
        }
        let end = occurrence_end(ev, *st);
        if end <= now {
            continue;
        }
        if *st <= now {
            live.push((ev.clone(), *st));
        } else if is_up_next_preempt(now, *st) {
            preempt.push((ev.clone(), *st));
        } else {
            upcoming.push((ev.clone(), *st));
        }
    }
    if let Some((ev, st)) = earliest_by_native_up_next(preempt) {
        return Some(UpNextSelection { ev, start: st, live: false });
    }
    if let Some((ev, st)) = earliest_by_native_up_next(live) {
        return Some(UpNextSelection { ev, start: st, live: true });
    }
    earliest_by_native_up_next(upcoming).map(|(ev, st)| UpNextSelection {
        ev,
        start: st,
        live: false,
    })
}

/// Compatibility helper (same signature the sidebar tests pin): returns the
/// selected event + start under the D5 preempt/live rules.
fn pick_up_next(
    occ: &[(Event, DateTime<Utc>)],
    now: DateTime<Utc>,
) -> Option<(Event, DateTime<Utc>)> {
    select_up_next(occ, now).map(|s| (s.ev, s.start))
}

/// D5 countdown chip text: `sidebar.starts_in` / `sidebar.ends_in` templates
/// with the localized `minutes_short` unit ("Starts in 45 min",
/// "Начнётся через 45 мин", "Почнеться через 45 хв", "Beginnt in 45 Min.").
fn up_next_chip_text(locale: &str, key: &str, minutes: i64) -> String {
    let unit = gcalendar_i18n::tr(locale, "minutes_short")
        .unwrap_or_else(|| "min".to_string());
    let arg = format!("{} {}", minutes.max(1), unit);
    let tpl = gcalendar_i18n::tr(locale, key).unwrap_or_default();
    gcalendar_i18n::fmt_msg(&tpl, &[arg.as_str()])
}

/// Ceiling minute count for the chip (minimum 1 min, matching the pill
/// formatter's ceiling rule for positive deltas).
fn up_next_chip_minutes(now: DateTime<Utc>, target: DateTime<Utc>) -> i64 {
    let secs = (target - now).num_seconds().max(0);
    ((secs + 59) / 60).max(1)
}

/// Paint the lucide-style Clock icon for upcoming chips (circle + hands).
fn paint_up_next_clock(painter: &egui::Painter, center: Pos2, color: Color32) {
    let stroke = Stroke::new(1.2_f32, color);
    painter.circle_stroke(center, 3.6, stroke);
    painter.line_segment([center, center + Vec2::new(0.0, -2.2)], stroke);
    painter.line_segment([center, center + Vec2::new(1.7, 0.2)], stroke);
}

/// N24 countdown line, reusing the pill model's formatter
/// ([`gcalendar_native::pill::format_countdown`]) so the sidebar carries the
/// same locale-aware phrasing as the taskbar pill ("in 45 min" per catalog:
/// en "ends in {} min", ru "через {} мин", uk "за {} хв", de "in {} Min.").
/// Returns `None` at the formatter's idle boundary (<= 30 raw seconds to
/// start); the card then shows the start time instead.
fn up_next_countdown_text(
    locale: &str,
    now: DateTime<Utc>,
    start: DateTime<Utc>,
) -> Option<String> {
    let (key, args) = gcalendar_native::pill::format_countdown(now, start);
    if key != "pill.ends_in" {
        return None;
    }
    let tpl = gcalendar_i18n::tr(locale, &key)?;
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    Some(gcalendar_i18n::fmt_msg(&tpl, &refs))
}

/// N25 day -> event-count map by local date (drives the mini-month dots).
fn day_event_counts(
    occ: &[(Event, DateTime<Utc>)],
    tz: Option<&str>,
) -> std::collections::HashMap<NaiveDate, usize> {
    let mut m: std::collections::HashMap<NaiveDate, usize> = std::collections::HashMap::new();
    for (_, st) in occ {
        *m.entry(gcalendar_core::policy::local_date(tz, st)).or_default() += 1;
    }
    m
}

/// N25 grid layout for the month containing `first` (always the 1st):
/// (base date = the Monday on/before the 1st, cell count padded to whole
/// weeks). Same Monday-first rule as [`view_span`]'s Month branch.
fn mini_month_layout(first: NaiveDate) -> (NaiveDate, i64) {
    let lead = first.weekday().num_days_from_monday() as i64;
    let cells = ((lead + days_in_month(first) as i64 + 6) / 7) * 7;
    (first - chrono::Duration::days(lead), cells)
}

/// D5: Create FAB pill at the very top of the sidebar — 44 px tall, 16 px
/// rounded pill, accent-coloured plus glyph, localized "Create" label and
/// the "C" keyboard hint. Clicking it opens the existing Quick Add dialog
/// (the same effect as the `C` shortcut).
fn draw_create_fab(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, SIDEBAR_FAB_H), Sense::hover());
    let id = ui.scope_id().with("sidebar_create_fab");
    let resp = ui.interact(rect, id, Sense::click());
    // Tempora LeftSidebar.svelte:127-140: an elevated (surface) pill with a
    // subtle border and `--shadow-sm`; the plus glyph alone carries the
    // accent. egui paints shadows flat - the offset translucent rect mirrors
    // the layer-1 shadow token the D1 scale defines for egui side.
    let fill = if resp.hovered() { t.hover } else { t.surface };
    ui.painter()
        .rect_filled(rect.translate(egui::vec2(0.0, 1.0)), SIDEBAR_FAB_RADIUS, t.shadow_sm);
    ui.painter()
        .rect_filled(rect, SIDEBAR_FAB_RADIUS, fill);
    ui.painter().rect_stroke(
        rect,
        SIDEBAR_FAB_RADIUS,
        Stroke::new(1.0_f32, t.border),
        egui::StrokeKind::Inside,
    );
    // Plus glyph in the accent colour on the left.
    ui.painter().text(
        Pos2::new(rect.left() + 18.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        "+",
        FontId::proportional(18.0),
        t.accent,
    );
    // Localized Create label after the plus glyph (Tempora: `gap-3 px-5`),
    // text-primary like the design source (key from the D5 catalog; never a
    // hard-coded English word).
    let label = gcalendar_i18n::tr(&app.locale, "sidebar.create").unwrap_or_default();
    ui.painter().text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        t.text,
    );
    // Keyboard hint on the right edge, muted.
    ui.painter().text(
        Pos2::new(rect.right() - 14.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        FAB_HINT,
        FontId::proportional(10.0),
        t.muted,
    );
    let resp = resp.on_hover_text(
        gcalendar_i18n::tr(&app.locale, "sidebar.create").unwrap_or_default(),
    );
    if resp.clicked() {
        app.quickadd_open = true;
    }
    ui.add_space(6.0);
}

/// D5: the Up-Next card under the mini-month — rounded card with border and
/// padding. Live event → danger-bg "Ends in …" chip; upcoming → accent
/// container "Starts in …" chip with a painted Clock icon; title 13 semibold;
/// time 12 muted; an accent-pill provider/platform Join button when the event
/// carries a conference URL; <15 min preempt outranks a live event. Selection
/// and ordering reuse the shared tray model from `crates/native`.
fn draw_up_next_card(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, now: DateTime<Utc>) {
    ui.label(strong(
        gcalendar_i18n::tr(&app.locale, "sidebar.upnext").unwrap_or_default(),
        12.0,
        t.text,
    ));
    let tz = app.display_tz.clone();
    let (from, to) = up_next_card_window(tz.as_deref(), now);
    let occ = app.occurrences(from, to);

    // Build the shared tray model snapshot (accounts + native-ranked items).
    // `up_next` from crates/native owns the deterministic order (start time,
    // then account id); the card never duplicates that sort.
    let tray_items: Vec<gcalendar_native::TrayItem> = occ
        .iter()
        .filter(|(ev, st)| !ev.all_day && occurrence_end(ev, *st) > now)
        .map(|(ev, st)| gcalendar_native::TrayItem {
            account_id: ev.account_id.clone(),
            summary: ev.id.clone(),
            start: *st,
            is_task: false,
        })
        .collect();
    let tray = gcalendar_native::TrayModel {
        accounts: app
            .accounts
            .iter()
            .map(|a| gcalendar_native::TrayAccount {
                id: a.id.clone(),
                label: a.display_name.clone().unwrap_or_else(|| a.account_email.clone()),
                selected: app.selected_account.as_deref() == Some(a.id.as_str()),
            })
            .collect(),
        up_next: gcalendar_native::up_next(&tray_items, 1),
        pending_changes: app
            .db
            .as_ref()
            .and_then(|d| d.pending_sync_count().ok())
            .unwrap_or(0) as usize,
    };
    if tray.up_next.is_empty() {
        ui.label(txt(
            gcalendar_i18n::tr(&app.locale, "sidebar.no_upcoming").unwrap_or_default(),
            11.0,
            t.muted,
        ));
        ui.add_space(4.0);
        return;
    }
    let Some(sel) = select_up_next(&occ, now) else {
        ui.label(txt(
            gcalendar_i18n::tr(&app.locale, "sidebar.no_upcoming").unwrap_or_default(),
            11.0,
            t.muted,
        ));
        ui.add_space(4.0);
        return;
    };
    let ev = sel.ev;
    let start = sel.start;
    let live = sel.live;

    let frame = Frame::NONE
        .fill(t.surface)
        .stroke(Stroke::new(1.0_f32, t.border))
        .inner_margin(UP_NEXT_CARD_PAD)
        .corner_radius(UP_NEXT_CARD_RADIUS);
    let mut join_clicked = false;
    let id = ui.scope_id().with("upnext_card");
    let ir = frame.show(ui, |ui| {
        // title: 13 px semibold, truncated to the card width
        ui.add(
            egui::Label::new(strong(ev.summary.clone(), 13.0, t.text)).truncate(),
        );
        // time 12 muted
        let time_text = {
            let d = gcalendar_core::policy::local_date(tz.as_deref(), &start);
            let today = gcalendar_core::policy::local_date(tz.as_deref(), &now);
            if d == today {
                app.hm(&start)
            } else {
                // the window only ever spans today/tomorrow, so the weekday
                // is unambiguous
                format!("{} · {}", short_weekday(&app.locale, &d), app.hm(&start))
            }
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(txt(time_text, 12.0, t.muted));

            // Countdown chip: live = danger-bg / "Ends in …" (minutes to the
            // occurrence end); upcoming = accent-container / "Starts in …" +
            // Clock icon (minutes to the start).
            let chip_target = if live {
                occurrence_end(&ev, start)
            } else {
                start
            };
            let chip_key = if live {
                "sidebar.ends_in"
            } else {
                "sidebar.starts_in"
            };
            let chip_text = up_next_chip_text(
                &app.locale,
                chip_key,
                up_next_chip_minutes(now, chip_target),
            );
            let chip_fg = if live { t.danger } else { t.on_accent_container };
            let chip_bg = if live {
                t.danger_bg
            } else {
                t.accent_container
            };
            let galley = ui.painter().layout_no_wrap(
                chip_text.clone(),
                FontId::proportional(10.5),
                chip_fg,
            );
            let icon_w = if live { 0.0 } else { 12.0 };
            let chip_w = (galley.size().x + icon_w + 10.0)
                .min(ui.available_width().max(24.0));
            let chip_rect = ui
                .allocate_exact_size(Vec2::new(chip_w, UP_NEXT_CHIP_H), Sense::hover())
                .0;
            ui.painter()
                .rect_filled(chip_rect, UP_NEXT_CHIP_RADIUS, chip_bg);
            let mut text_x = chip_rect.left() + 5.0;
            if !live {
                paint_up_next_clock(
                    ui.painter(),
                    Pos2::new(chip_rect.left() + 8.0, chip_rect.center().y),
                    t.accent,
                );
                text_x += icon_w;
            }
            ui.painter().text(
                Pos2::new(text_x, chip_rect.center().y),
                egui::Align2::LEFT_CENTER,
                chip_text,
                FontId::proportional(10.5),
                chip_fg,
            );
        });
        // Join accent pill + provider/platform label when a meeting URL exists
        if !ev.conferences.is_empty() {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let c = &ev.conferences[0];
                    let provider = gcalendar_core::providers::classify_meeting(
                        &c.entry_point,
                        (!c.name.trim().is_empty()).then_some(c.name.as_str()),
                    );
                    let base =
                        gcalendar_i18n::tr(&app.locale, "sidebar.join").unwrap_or_default();
                    let label = conference_join_label(provider, &base);
                    // Accent pill: accent-container fill with the paired
                    // on-accent-container foreground token.
                    if ui
                        .add(
                            egui::Button::new(txt(label, 10.5, t.on_accent_container))
                                .fill(t.accent_container)
                                .corner_radius(10.0),
                        )
                        .on_hover_text(c.entry_point.clone())
                        .clicked()
                    {
                        join_clicked = true;
                        // the same HTTPS-only browser helper as the detail
                        // panel (B5): remote conference data must never
                        // launch javascript:/file:/data:; unsupported schemes
                        // fall back to the status line.
                        if !crate::open_https(&c.entry_point) {
                            app.status_line = c.entry_point.clone();
                        }
                    }
                });
            });
        }
    });
    // whole-card click; the Join button consumes its own clicks first
    let resp = ui.interact(ir.response.rect, id, Sense::click());
    if resp.clicked() && !join_clicked {
        // the existing event-open path (agenda row / grid card / palette):
        // select the event + open the editor
        app.selected = Some(ev.id.clone());
        app.selected_occurrence = Some(start);
        app.editor_open = true;
    }
    ui.add_space(6.0);
}

/// D5 mini-month month state: `stored` (the ‹ › buttons / day click) wins;
/// `None` follows today's month (the default).
fn mini_month_shown_first(today: NaiveDate, stored: Option<NaiveDate>) -> NaiveDate {
    stored.map(first_of_month).unwrap_or_else(|| first_of_month(today))
}

/// D5 ‹ › step: move the displayed month first-of-month by `dir` months
/// without leaving the first day of the target month.
fn mini_month_step(first: NaiveDate, dir: i64) -> NaiveDate {
    let month_index = first.year() as i64 * 12 + (first.month() as i64 - 1) + dir;
    let year = month_index.div_euclid(12) as i32;
    let month = (month_index.rem_euclid(12) + 1) as u32;
    NaiveDate::from_ymd_opt(year, month, 1).unwrap_or(first)
}

/// D5 selected-day predicate: only a cell in the displayed month matching the
/// calendar anchor is selected (`accent-container` fill).
fn mini_month_is_selected(anchor: NaiveDate, day: NaiveDate, shown_first: NaiveDate) -> bool {
    anchor == day && anchor.month() == shown_first.month() && anchor.year() == shown_first.year()
}

/// Out-of-month mini-month cells paint at 50 % opacity (design-copy D5).
fn sidebar_half_opacity(color: Color32) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), color.a() / 2)
}

/// D5: the mini-month card — a 7×28 px Grid of circular selectable day cells
/// (today = accent fill, selected = accent-container, out-month = 50 %
/// opacity), narrow weekday headers and ‹ › month buttons. Clicking a day
/// jumps the main view through the existing month-view path
/// (`anchor = day; view = Day`).
fn draw_mini_month(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, now: DateTime<Utc>) {
    let tz = app.display_tz.clone();
    let today = gcalendar_core::policy::local_date(tz.as_deref(), &now);
    let shown_first = mini_month_shown_first(today, app.mini_month_first);
    let (base, cells) = mini_month_layout(shown_first);
    let (from, _) = gcalendar_core::policy::day_bounds(tz.as_deref(), base);
    let (_, to) = gcalendar_core::policy::day_bounds(
        tz.as_deref(),
        base + chrono::Duration::days(cells),
    );
    let occ = app.occurrences(from, to);
    let counts = day_event_counts(&occ, tz.as_deref());

    ui.add_space(2.0);
    // Header row: ‹ › nav pills (h-7 = 28 px) around the localized
    // "Month YYYY" title (the same helper as the month-view period title).
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        // ‹ previous month
        let (prev_rect, prev_resp) =
            ui.allocate_exact_size(Vec2::new(MINI_NAV, MINI_NAV), Sense::click());
        ui.painter().rect_filled(prev_rect, 12.0, t.surface);
        ui.painter().rect_stroke(
            prev_rect,
            12.0,
            Stroke::new(1.0_f32, t.border),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            prev_rect.center(),
            egui::Align2::CENTER_CENTER,
            "‹",
            FontId::proportional(15.0),
            t.text2,
        );
        if prev_resp
            .on_hover_text(gcalendar_i18n::tr(&app.locale, "nav.prev").unwrap_or_default())
            .clicked()
        {
            app.mini_month_first = Some(mini_month_step(shown_first, -1));
        }

        ui.label(strong(
            gcalendar_i18n::format_month(&app.locale, shown_first.year(), shown_first.month()),
            12.0,
            t.text,
        ));

        // › next month
        let (next_rect, next_resp) =
            ui.allocate_exact_size(Vec2::new(MINI_NAV, MINI_NAV), Sense::click());
        ui.painter().rect_filled(next_rect, 12.0, t.surface);
        ui.painter().rect_stroke(
            next_rect,
            12.0,
            Stroke::new(1.0_f32, t.border),
            egui::StrokeKind::Inside,
        );
        ui.painter().text(
            next_rect.center(),
            egui::Align2::CENTER_CENTER,
            "›",
            FontId::proportional(15.0),
            t.text2,
        );
        if next_resp
            .on_hover_text(gcalendar_i18n::tr(&app.locale, "nav.next").unwrap_or_default())
            .clicked()
        {
            app.mini_month_first = Some(mini_month_step(shown_first, 1));
        }
    });

    // 7-column Grid of 28 px circular day cells with 2 px gaps.
    let mut clicked: Option<NaiveDate> = None;
    egui::Grid::new("sidebar_mini_month")
        .num_columns(7)
        .spacing(Vec2::new(MINI_GAP, MINI_GAP))
        .min_col_width(MINI_CELL)
        .max_col_width(MINI_CELL)
        .show(ui, |ui| {
            // Narrow weekday header row (one 28 px column each); the
            // design-copy D5 header is 11 px (`text-[11px]` in Tempora's
            // LeftSidebar weekdayHeaders).
            for i in 0..7i64 {
                let d = base + chrono::Duration::days(i);
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(MINI_CELL, 14.0), Sense::hover());
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    short_weekday(&app.locale, &d),
                    FontId::proportional(11.0),
                    t.muted,
                );
            }
            ui.end_row();

            for i in 0..cells {
                let d = base + chrono::Duration::days(i);
                let in_month =
                    d.month() == shown_first.month() && d.year() == shown_first.year();
                let is_today = d == today;
                let is_selected = mini_month_is_selected(app.anchor, d, shown_first);
                let events = counts.get(&d).copied().unwrap_or(0);
                let (rect, resp) = ui
                    .allocate_exact_size(Vec2::new(MINI_CELL, MINI_CELL), Sense::click());
                if resp.clicked() {
                    clicked = Some(d);
                }

                // Circular background: today = accent fill; selected =
                // accent-container; hover on in-month days = hover tint.
                let mut fill = if is_today {
                    t.accent
                } else if is_selected {
                    t.accent_container
                } else if resp.hovered() && in_month {
                    t.hover
                } else {
                    Color32::TRANSPARENT
                };
                // Tempora keeps the today/selected fills at full strength
                // even when such a day pokes into an adjacent month; only
                // plain out-month days fade to 50 %.
                if !in_month && !is_today && !is_selected {
                    fill = sidebar_half_opacity(fill);
                }
                if fill != Color32::TRANSPARENT {
                    ui.painter().circle_filled(rect.center(), MINI_CELL / 2.0, fill);
                }

                // 0.25.0 (P2): today = accent fill → the on-accent token;
                // selected = accent-container fill → its paired token.
                let mut color = if is_today {
                    t.on_accent
                } else if is_selected {
                    t.on_accent_container
                } else if in_month {
                    t.text
                } else {
                    t.muted
                };
                if !in_month && !is_today && !is_selected {
                    color = sidebar_half_opacity(color);
                }
                let nudge = if in_month && events > 0 { 1.5 } else { 0.0 };
                ui.painter().text(
                    rect.center() - Vec2::new(0.0, nudge),
                    egui::Align2::CENTER_CENTER,
                    d.day().to_string(),
                    // Monospace = the codebase's tabular-figure family; 12 px
                    // matches Tempora's `text-[12px]` day buttons.
                    FontId::monospace(12.0),
                    color,
                );
                if in_month && events > 0 {
                    // event dot at the cell bottom
                    ui.painter().circle_filled(
                        Pos2::new(rect.center().x, rect.bottom() - 3.0),
                        1.5,
                        sidebar_half_opacity(t.text2),
                    );
                }
                if (i + 1) % 7 == 0 {
                    ui.end_row();
                }
            }
        });

    if let Some(d) = clicked {
        // Snaps the mini-month to the clicked day's month + the existing
        // day-jump path (month-view cell click: anchor = day, view = Day).
        app.mini_month_first = Some(first_of_month(d));
        app.anchor = d;
        app.view = ViewMode::Day;
    }
    ui.add_space(2.0);
}

#[cfg(test)]
mod sidebar_tests {
    use super::*;
    use gcalendar_core::models::{EventStatus, Visibility};

    #[test]
    fn fab_hint_matches_the_create_shortcut() {
        let entry = gcalendar_native::default_shortcuts()
            .into_iter()
            .find(|(_, what)| *what == "create")
            .expect("create shortcut is part of the shared map");
        assert_eq!(entry.0, FAB_HINT);
        assert_eq!(FAB_HINT, "C");
    }

    #[test]
    fn sidebar_width_and_fab_geometry_match_d5() {
        assert_eq!(SIDEBAR_WIDTH, 224.0);
        assert_eq!(SIDEBAR_FAB_H, 44.0);
        assert_eq!(SIDEBAR_FAB_RADIUS, 16.0);
    }

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    fn dt_s(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, s).unwrap()
    }

    fn ev(id: &str, start: DateTime<Utc>, end: DateTime<Utc>, all_day: bool) -> Event {
        Event {
            id: id.into(),
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            external_id: None,
            source_key: None,
            summary: format!("event {id}"),
            description: None,
            location: None,
            start,
            end,
            all_day,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: EventStatus::Confirmed,
            visibility: Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn up_next_preempt_is_strictly_under_15_min() {
        let now = dt(2026, 12, 18, 10, 0);
        assert!(is_up_next_preempt(now, now + chrono::Duration::seconds(1)));
        assert!(is_up_next_preempt(
            now,
            now + chrono::Duration::seconds(14 * 60 + 59)
        ));
        // exactly 15 min: not preempt
        assert!(!is_up_next_preempt(
            now,
            now + chrono::Duration::seconds(15 * 60)
        ));
        assert!(!is_up_next_preempt(now, now + chrono::Duration::hours(1)));
        // started / in the past: not preempt (the card only shows start >= now)
        assert!(!is_up_next_preempt(now, now));
        assert!(!is_up_next_preempt(now, now - chrono::Duration::seconds(60)));
    }

    #[test]
    fn up_next_window_spans_today_through_tomorrow() {
        let now = dt(2026, 12, 18, 10, 0);
        let (from, to) = up_next_window(None, now);
        assert_eq!(from, now);
        // UTC (tz = None): through the end of tomorrow, 2026-12-19
        assert_eq!(to, dt_s(2026, 12, 19, 23, 59, 59));
        // a zone shifts the window: Kyiv is UTC+2 in winter
        let (_, to_kyiv) = up_next_window(Some("Europe/Kyiv"), now);
        assert_eq!(to_kyiv, dt_s(2026, 12, 19, 21, 59, 59));
    }

    #[test]
    fn up_next_card_window_includes_today_live_from_local_midnight() {
        let now = dt(2026, 12, 18, 10, 0);
        let (from, to) = up_next_card_window(None, now);
        assert_eq!(from, dt(2026, 12, 18, 0, 0));
        assert_eq!(to, dt_s(2026, 12, 19, 23, 59, 59));
        // Kyiv is UTC+2 in winter: local midnight is 22:00Z the prior day
        let (from_kyiv, _) = up_next_card_window(Some("Europe/Kyiv"), now);
        assert_eq!(from_kyiv, dt(2026, 12, 17, 22, 0));
    }

    #[test]
    fn pick_up_next_live_outranks_later_upcoming_and_skips_all_day_past_and_ended() {
        let now = dt(2026, 12, 18, 10, 0);
        let past = ev("past", dt(2026, 12, 18, 8, 0), dt(2026, 12, 18, 9, 0), false);
        let live = ev("live", dt(2026, 12, 18, 9, 30), dt(2026, 12, 18, 10, 30), false);
        let all_day_today = ev(
            "ad",
            dt(2026, 12, 18, 0, 0),
            dt(2026, 12, 19, 0, 0),
            true,
        );
        let soon = ev("soon", dt(2026, 12, 18, 10, 30), dt(2026, 12, 18, 11, 0), false);
        let later = ev("later", dt(2026, 12, 18, 14, 0), dt(2026, 12, 18, 15, 0), false);
        let occ = vec![
            (past.clone(), past.start),
            (live.clone(), live.start),
            (all_day_today.clone(), all_day_today.start),
            (soon.clone(), soon.start),
            (later.clone(), later.start),
        ];
        // live event is ongoing; soon is 30 min away (>15 min, not preempt)
        let (picked, st) = pick_up_next(&occ, now).unwrap();
        assert_eq!(picked.id, "live");
        assert_eq!(st, live.start);
        // live-only + all-day: live qualifies under D5
        let only_live = vec![
            (live.clone(), live.start),
            (all_day_today.clone(), all_day_today.start),
        ];
        let (picked_live, _) = pick_up_next(&only_live, now).unwrap();
        assert_eq!(picked_live.id, "live");
        // nothing upcoming/live -> None
        assert!(pick_up_next(&[(all_day_today.clone(), all_day_today.start)], now).is_none());
        assert!(pick_up_next(&[(past.clone(), past.start)], now).is_none());
    }

    #[test]
    fn pick_up_next_preempt_under_15_min_outranks_live() {
        let now = dt(2026, 12, 18, 10, 0);
        let live = ev("live", dt(2026, 12, 18, 9, 30), dt(2026, 12, 18, 10, 30), false);
        let preempt = ev("preempt", dt(2026, 12, 18, 10, 10), dt(2026, 12, 18, 10, 40), false);
        let exactly_15 = ev("edge", dt(2026, 12, 18, 10, 15), dt(2026, 12, 18, 10, 45), false);
        let occ = vec![
            (live.clone(), live.start),
            (preempt.clone(), preempt.start),
        ];
        let sel = select_up_next(&occ, now).unwrap();
        assert_eq!(sel.ev.id, "preempt");
        assert_eq!(sel.start, preempt.start);
        assert!(!sel.live);
        // exactly 15 min is NOT preempt -> live wins
        let occ_edge = vec![
            (live.clone(), live.start),
            (exactly_15.clone(), exactly_15.start),
        ];
        let sel_edge = select_up_next(&occ_edge, now).unwrap();
        assert_eq!(sel_edge.ev.id, "live");
        assert!(sel_edge.live);
    }

    #[test]
    fn pick_up_next_live_flag_and_occurrence_end_for_recurring() {
        let now = dt(2026, 12, 18, 10, 0);
        let live = ev("live", dt(2026, 12, 18, 9, 30), dt(2026, 12, 18, 10, 30), false);
        let sel = select_up_next(&[(live.clone(), live.start)], now).unwrap();
        assert!(sel.live);
        assert_eq!(occurrence_end(&live, live.start), live.end);
        // a recurring occurrence keeps the master duration (2 h)
        let master = ev("rec", dt(2026, 12, 1, 9, 0), dt(2026, 12, 1, 11, 0), false);
        let st = dt(2026, 12, 18, 9, 30);
        assert_eq!(occurrence_end(&master, st), dt(2026, 12, 18, 11, 30));
        let sel_rec = select_up_next(&[(master.clone(), st)], now).unwrap();
        assert!(sel_rec.live);
    }

    #[test]
    fn up_next_chip_text_uses_starts_in_and_ends_in_templates() {
        assert_eq!(
            up_next_chip_text("en", "sidebar.starts_in", 45),
            "Starts in 45 min"
        );
        assert_eq!(
            up_next_chip_text("ru", "sidebar.starts_in", 45),
            "Начнётся через 45 мин"
        );
        assert_eq!(
            up_next_chip_text("uk", "sidebar.starts_in", 45),
            "Почнеться через 45 хв"
        );
        assert_eq!(
            up_next_chip_text("de", "sidebar.starts_in", 45),
            "Beginnt in 45 Min."
        );
        assert_eq!(up_next_chip_text("en", "sidebar.ends_in", 10), "Ends in 10 min");
        assert_eq!(up_next_chip_text("ru", "sidebar.ends_in", 10), "Закончится через 10 мин");
        assert_eq!(up_next_chip_text("uk", "sidebar.ends_in", 10), "Закінчиться через 10 хв");
        assert_eq!(up_next_chip_text("de", "sidebar.ends_in", 10), "Endet in 10 Min.");
    }

    #[test]
    fn up_next_chip_minutes_rounds_up_with_floor_one() {
        let now = dt(2026, 12, 18, 10, 0);
        assert_eq!(up_next_chip_minutes(now, now + chrono::Duration::seconds(25)), 1);
        assert_eq!(up_next_chip_minutes(now, now + chrono::Duration::minutes(1)), 1);
        assert_eq!(up_next_chip_minutes(now, now + chrono::Duration::minutes(1) + chrono::Duration::seconds(1)), 2);
        assert_eq!(up_next_chip_minutes(now, now + chrono::Duration::minutes(45)), 45);
    }

    #[test]
    fn up_next_countdown_reuses_the_pill_phrasing() {
        let now = dt(2026, 12, 18, 10, 0);
        // 45 min away -> the pill "ends_in" phrasing in every catalog
        let start = now + chrono::Duration::minutes(45);
        assert_eq!(
            up_next_countdown_text("en", now, start).as_deref(),
            Some("ends in 45 min")
        );
        assert_eq!(
            up_next_countdown_text("ru", now, start).as_deref(),
            Some("через 45 мин")
        );
        assert_eq!(
            up_next_countdown_text("uk", now, start).as_deref(),
            Some("за 45 хв")
        );
        assert_eq!(
            up_next_countdown_text("de", now, start).as_deref(),
            Some("in 45 Min.")
        );
        // <= 30 s -> the formatter's idle boundary -> None (the card falls
        // back to the start time)
        let very_soon = now + chrono::Duration::seconds(25);
        assert_eq!(up_next_countdown_text("en", now, very_soon), None);
    }

    #[test]
    fn day_event_counts_groups_by_local_date() {
        // two occurrences on the same UTC day + one the next day
        let a = ev("a", dt(2026, 12, 18, 8, 0), dt(2026, 12, 18, 9, 0), false);
        let b = ev("b", dt(2026, 12, 18, 18, 0), dt(2026, 12, 18, 19, 0), false);
        let c = ev("c", dt(2026, 12, 19, 8, 0), dt(2026, 12, 19, 9, 0), false);
        let occ = vec![
            (a, dt(2026, 12, 18, 8, 0)),
            (b, dt(2026, 12, 18, 18, 0)),
            (c, dt(2026, 12, 19, 8, 0)),
        ];
        let counts = day_event_counts(&occ, None);
        assert_eq!(
            counts.get(&NaiveDate::from_ymd_opt(2026, 12, 18).unwrap()),
            Some(&2)
        );
        assert_eq!(
            counts.get(&NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()),
            Some(&1)
        );
        assert_eq!(counts.len(), 2);
        // a zone shifts the grouping: Kyiv is UTC+2 in winter, so 22:30Z on
        // the 18th is already the 19th locally
        let late = ev("late", dt(2026, 12, 18, 22, 30), dt(2026, 12, 18, 23, 0), false);
        let occ2 = vec![(late, dt(2026, 12, 18, 22, 30))];
        let counts2 = day_event_counts(&occ2, Some("Europe/Kyiv"));
        assert_eq!(
            counts2.get(&NaiveDate::from_ymd_opt(2026, 12, 19).unwrap()),
            Some(&1)
        );
    }

    #[test]
    fn mini_month_layout_pads_to_whole_monday_weeks() {
        // Dec 2026: the 1st is a Tuesday -> lead 1, 31 days -> 35 cells (5 rows)
        let (base, cells) = mini_month_layout(NaiveDate::from_ymd_opt(2026, 12, 1).unwrap());
        assert_eq!(base, NaiveDate::from_ymd_opt(2026, 11, 30).unwrap()); // Monday
        assert_eq!(cells, 35);
        // Feb 2026: the 1st is a Sunday -> lead 6, 28 days -> 35 cells
        let (base, cells) = mini_month_layout(NaiveDate::from_ymd_opt(2026, 2, 1).unwrap());
        assert_eq!(base, NaiveDate::from_ymd_opt(2026, 1, 26).unwrap());
        assert_eq!(cells, 35);
        // Jan 2023: Sunday-start 31-day month -> 42 cells (6 rows)
        let (_base, cells) = mini_month_layout(NaiveDate::from_ymd_opt(2023, 1, 1).unwrap());
        assert_eq!(cells, 42);
        // invariants for every month of 2026
        for m in 1..=12u32 {
            let first = NaiveDate::from_ymd_opt(2026, m, 1).unwrap();
            let (b, c) = mini_month_layout(first);
            assert_eq!(b.weekday().num_days_from_monday(), 0, "month {m} base");
            assert_eq!(c % 7, 0, "month {m} whole weeks");
            assert!(
                first >= b && first < b + chrono::Duration::days(c),
                "month {m} contains the 1st"
            );
            let lead = first.weekday().num_days_from_monday() as i64;
            assert_eq!(
                c,
                ((lead + days_in_month(first) as i64 + 6) / 7) * 7,
                "month {m} cell count"
            );
        }
    }

    #[test]
    fn mini_month_nav_steps_across_year_boundaries() {
        let jan = NaiveDate::from_ymd_opt(2026, 1, 1).unwrap();
        let dec_prev = NaiveDate::from_ymd_opt(2025, 12, 1).unwrap();
        let dec = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let jan_next = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        assert_eq!(mini_month_step(jan, -1), dec_prev);
        assert_eq!(mini_month_step(dec, 1), jan_next);
        assert_eq!(mini_month_step(jan, 1), NaiveDate::from_ymd_opt(2026, 2, 1).unwrap());
    }

    #[test]
    fn mini_month_defaults_to_today_and_follows_stored_month() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        assert_eq!(
            mini_month_shown_first(today, None),
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()
        );
        assert_eq!(
            mini_month_shown_first(
                today,
                Some(NaiveDate::from_ymd_opt(2026, 10, 17).unwrap())
            ),
            NaiveDate::from_ymd_opt(2026, 10, 1).unwrap()
        );
    }

    #[test]
    fn mini_month_selected_only_in_the_displayed_month() {
        let dec = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        let dec_day = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let nov_day = NaiveDate::from_ymd_opt(2026, 11, 30).unwrap();
        assert!(mini_month_is_selected(dec_day, dec_day, dec));
        assert!(!mini_month_is_selected(dec_day, nov_day, dec));
        assert!(!mini_month_is_selected(
            NaiveDate::from_ymd_opt(2026, 11, 30).unwrap(),
            nov_day,
            dec
        ));
    }

    #[test]
    fn mini_month_geometry_is_7x28_circular() {
        assert_eq!(MINI_CELL, 28.0);
        assert_eq!(MINI_GAP, 2.0);
        assert_eq!(MINI_NAV, 28.0);
    }

    #[test]
    fn calendar_row_geometry_is_16px_swatch_in_28px_row() {
        assert_eq!(SWATCH, 16.0);
        assert_eq!(CAL_ROW_H, 28.0);
        let row = Rect::from_min_size(Pos2::new(200.0, 40.0), Vec2::new(220.0, CAL_ROW_H));
        let swatch = calendar_swatch_rect(row);
        assert_eq!(swatch.width(), SWATCH);
        assert_eq!(swatch.height(), SWATCH);
        assert_eq!(swatch.left(), row.left() + 2.0);
        assert_eq!(swatch.center().y, row.center().y);
        let dots = calendar_more_dots_rect(row);
        assert_eq!(dots.right(), row.right());
        assert_eq!(dots.height(), CAL_ROW_H);
    }

    #[test]
    fn calendar_row_colors_cycle_the_11_palette_ids() {
        let t = tokens(false);
        assert_eq!(calendar_row_color(0, None, &t), palette_color(Some(1), &t));
        assert_eq!(calendar_row_color(10, None, &t), palette_color(Some(11), &t));
        assert_eq!(calendar_row_color(11, None, &t), palette_color(Some(1), &t));
        assert_eq!(calendar_row_color(21, None, &t), palette_color(Some(11), &t));
    }

    #[test]
    fn calendar_swatch_check_color_matches_solid_pair() {
        let swatch = GOOGLE_PALETTE[0];
        let hex = color32_to_hex(swatch);
        for (dark, mode) in [(false, "solid-light"), (true, "solid-dark")] {
            let pair = palette::derive_pair(&hex, mode);
            assert_eq!(
                calendar_check_color(swatch, dark),
                hex_color(&pair.solid, swatch)
            );
        }
    }

    #[test]
    fn calendar_menu_anchor_clamps_and_falls_back() {
        let row = Rect::from_min_size(Pos2::new(200.0, 40.0), Vec2::new(220.0, CAL_ROW_H));
        assert_eq!(
            calendar_menu_anchor(None, row),
            Pos2::new(row.right(), row.top())
        );
        let inside = Pos2::new(250.0, 50.0);
        assert_eq!(calendar_menu_anchor(Some(inside), row), inside);
        assert_eq!(
            calendar_menu_anchor(Some(Pos2::new(900.0, 10.0)), row),
            Pos2::new(row.right(), row.top())
        );
    }

    #[test]
    fn calendar_menu_closes_only_on_outside_clicks() {
        let menu = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(180.0, 80.0));
        assert!(calendar_menu_outside_click(menu, Some(Pos2::new(99.0, 100.0))));
        assert!(!calendar_menu_outside_click(menu, None));
        assert!(!calendar_menu_outside_click(menu, Some(Pos2::new(120.0, 120.0))));
    }

    #[test]
    fn calendar_menu_labels_exist_in_all_four_locales() {
        for locale in ["en", "ru", "uk", "de"] {
            for key in [
                "sidebar.my_calendars",
                "sidebar.calendar_menu",
                "sidebar.add_calendar",
                "sidebar.primary_badge",
                "reminder_editor.open",
            ] {
                assert!(
                    gcalendar_i18n::tr(locale, key).is_some(),
                    "{locale} missing {key}"
                );
            }
        }
    }
}

// -------------------------------------------------------- D5 calendar rows
//
// Tempora LeftSidebar calendar rows: a 16 px swatch checkbox (filled + painted
// check when on, outline stroke when off), a 13 px truncated calendar name, a
// 10 px localized Primary badge, and hover-revealed MoreVertical dots that open
// the anchored `sidebar.calendar_menu` context menu. Right-click anywhere on a
// row opens the same menu. Visibility toggles persist through
// `persist_calendar_selection` (the stored preference path).

/// Swatch colour for sidebar row `index`: palette colour ids cycle 1..=11
/// exactly like the month chips and event dots.
fn calendar_row_color(index: usize, color_id: Option<u8>, t: &Tokens) -> Color32 {
    // Prefer the explicitly chosen color_id, fall back to index cycling.
    if let Some(cid) = color_id {
        if (1..=11).contains(&cid) {
            return palette_color(Some(cid), t);
        }
    }
    // Fallback: cycle through the 11-color Google palette based on index.
    // (This legacy path is kept for calendars created before color_id was added.)
    palette_color(Some(((index % 11) + 1) as u8), t)
}

/// 0.25.0 (P9): calendar `color_id`s resolve against the 24-color
/// calendarList palette (`palette::CALENDAR_HEXES`, ids 1..24 — the
/// semantics the Google calendarList API and the calendar form use), not
/// the 11-color event palette. Ids outside 1..24 (legacy anomalies from the
/// pre-P9 event-palette picker, e.g. custom ids >= 12 that fall past the
/// table) fall back to the index-cycled palette.
fn calendar_row_color_for(app: &GCalendarApp, index: usize, t: &Tokens) -> Color32 {
    let n = palette::CALENDAR_HEXES.len() as u8;
    match app.calendars.get(index).and_then(|c| c.color_id) {
        Some(cid) if (1..=n).contains(&cid) => {
            hex_color(palette::CALENDAR_HEXES[(cid - 1) as usize], t.accent)
        }
        _ => calendar_row_color(index, None, t),
    }
}

/// Contrast-safe foreground for the painted check inside a filled swatch
/// (`palette::derive_pair` solid tier, theme-aware like month chips).
fn calendar_check_color(swatch: Color32, dark: bool) -> Color32 {
    let hex = color32_to_hex(swatch);
    let ctx_mode = if dark { "solid-dark" } else { "solid-light" };
    let pair = palette::derive_pair(&hex, ctx_mode);
    hex_color(&pair.solid, swatch)
}

/// Paint the 16 px calendar visibility swatch: on = filled rounded swatch +
/// painted check glyph; off = rounded outline stroke (no fill).
fn paint_calendar_swatch(
    p: &egui::Painter,
    rect: Rect,
    color: Color32,
    on: bool,
    dark: bool,
) {
    if on {
        p.rect_filled(rect, 4.0, color);
        let check = calendar_check_color(color, dark);
        let stroke = Stroke::new(1.6_f32, check);
        let c = rect.center();
        let knee = Pos2::new(c.x - 1.0, c.y + 2.2);
        p.line_segment([Pos2::new(c.x - 3.2, c.y + 0.0), knee], stroke);
        p.line_segment([knee, Pos2::new(c.x + 3.2, c.y - 2.6)], stroke);
    } else {
        p.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.2_f32, color),
            egui::StrokeKind::Inside,
        );
    }
}

/// Geometry of a calendar row's swatch within the 28 px row.
fn calendar_swatch_rect(row: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(row.left() + 2.0, row.center().y - SWATCH / 2.0),
        Vec2::new(SWATCH, SWATCH),
    )
}

/// Hit/geometry slot for the hover-revealed MoreVertical dots (three vertical
/// dots at the right edge of the row).
fn calendar_more_dots_rect(row: Rect) -> Rect {
    Rect::from_min_size(
        Pos2::new(row.right() - 9.0, row.top()),
        Vec2::new(9.0, row.height()),
    )
}

/// Paint MoreVertical (three vertically stacked dots) at the right edge.
fn paint_more_vertical_dots(p: &egui::Painter, dots_rect: Rect, color: Color32) {
    let cx = dots_rect.center().x;
    let cy = dots_rect.center().y;
    for dy in [-4.0_f32, 0.0, 4.0] {
        p.circle_filled(Pos2::new(cx, cy + dy), 1.2, color);
    }
}

/// Paint `text` left-aligned at `pos` (vertical center) at `size`, truncating
/// with `…` to fit `max_w` pixels.
fn paint_text_truncated(
    p: &egui::Painter,
    pos: Pos2,
    text: &str,
    size: f32,
    color: Color32,
    max_w: f32,
) {
    let font = FontId::proportional(size);
    let full_w = p.layout_no_wrap(text.to_string(), font.clone(), color).size().x;
    if full_w <= max_w {
        p.text(pos, egui::Align2::LEFT_CENTER, text.to_string(), font, color);
        return;
    }
    let ellipsis = "…";
    let ell_w = p
        .layout_no_wrap(ellipsis.to_string(), font.clone(), color)
        .size()
        .x;
    let mut out = String::new();
    for ch in text.chars() {
        let candidate = format!("{out}{ch}");
        let w = p
            .layout_no_wrap(candidate.clone(), font.clone(), color)
            .size()
            .x;
        if w + ell_w > max_w {
            break;
        }
        out.push(ch);
    }
    p.text(
        pos,
        egui::Align2::LEFT_CENTER,
        format!("{out}{ellipsis}"),
        font,
        color,
    );
}

/// D5 secondary-click anchor: the pointer press position when available,
/// clamped to the row, else the row's top-right corner.
fn calendar_menu_anchor(pointer: Option<Pos2>, row: Rect) -> Pos2 {
    let p = pointer.unwrap_or(row.right_top());
    Pos2::new(p.x.clamp(row.left(), row.right()), p.y.clamp(row.top(), row.bottom()))
}

/// D5 context menu dismissal predicate: a click outside the menu rect closes
/// the menu (clicks inside keep it open, including its own option buttons).
fn calendar_menu_outside_click(menu_rect: Rect, click_pos: Option<Pos2>) -> bool {
    click_pos.is_some_and(|p| !menu_rect.contains(p))
}

/// Create a local sub-calendar under `account_id` (the calendar-menu option).
/// Local provenance + selected visibility; persisted through the existing
/// calendar preference path. Returns the new calendar id.
fn add_local_subcalendar(app: &mut GCalendarApp, account_id: &str) -> String {
    let mut n = app.calendars.len() as u32 + 1;
    loop {
        let id = format!("cal-local-{n}");
        if !app.calendars.iter().any(|c| c.id == id) {
            let base = gcalendar_i18n::tr(&app.locale, "panel.calendars")
                .unwrap_or_else(|| "Calendar".into());
            app.calendars.push(Calendar {
                id: id.clone(),
                account_id: account_id.to_string(),
                external_id: None,
                summary: format!("{base} {n}"),
                description: None,
                time_zone: None,
                color_id: None,
                is_primary: false,
                is_selected: true,
                provenance: Provenance::Local,
                sync_token: None,
                etag: None,
                deleted_at: None,
            });
            app.persist_calendar_selection();
            return id;
        }
        n += 1;
    }
}

/// D5 My Calendars rows. Returns `true` when a row opened/replaced the context
/// menu on this frame (used to avoid dismissing the freshly anchored menu on
/// the same pointer click that opened it).
fn draw_calendar_rows(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) -> bool {
    // D33: the "+" create entry beside the section header. Shown exactly
    // while an account exists to attach a calendar to (fresh start before
    // login hides it) — the same "primary, else first" rule the save path
    // uses, so the gate never offers a create that would no-op.
    let has_account = !app.accounts.is_empty();
    let mut open_create_form = false;
    ui.horizontal(|ui| {
        ui.label(strong(
            gcalendar_i18n::tr(&app.locale, "sidebar.my_calendars").unwrap_or_default(),
            12.0,
            t.text,
        ));
        if has_account {
            let add_btn = ui.add(
                egui::Button::new(txt("+", 13.0, t.text))
                    .frame(false)
                    .min_size(Vec2::new(20.0, 20.0)),
            );
            if add_btn.clicked() {
                open_create_form = true;
            }
            add_btn.on_hover_text(
                gcalendar_i18n::tr(&app.locale, "sidebar.add_calendar").unwrap_or_default(),
            );
        }
    });
    if open_create_form {
        open_calendar_form_modal(ui.ctx(), None);
    }
    ui.add_space(2.0);
    let mut menu_opened = false;
    let idx: Vec<usize> = app.calendars.iter().enumerate().map(|(i, _)| i).collect();
    for i in idx {
        let acc = app.selected_account.clone();
        if let Some(a) = &acc
            && app.calendars[i].account_id != *a
        {
            continue;
        }
        let cal_id = app.calendars[i].id.clone();
        let cal_name = app.calendars[i].summary.clone();
        let is_primary = app.calendars[i].is_primary;
        let selected = app.calendars[i].is_selected;
        let staged = has_staged_reminders(app, &cal_id);
        let dot = calendar_row_color_for(app, i, t);

        let row_w = ui.available_width();
        let (row_rect, resp) =
            ui.allocate_exact_size(Vec2::new(row_w, CAL_ROW_H), Sense::click());
        // 0.36.0 (P36): capture the row rect for the grid card drop-target
        // check, and highlight the row while a card drag hovers over it.
        app.calendar_row_rects.push((cal_id.clone(), row_rect));
        let drag_hover = app
            .grid_card_drag
            .as_ref()
            .is_some_and(|d| d.dragging && row_rect.contains(d.cur_pos));
        let hovered = resp.hovered() || drag_hover;
        if hovered {
            ui.painter().rect_filled(row_rect, 6.0, t.hover);
        }

        let swatch_rect = calendar_swatch_rect(row_rect);
        paint_calendar_swatch(ui.painter(), swatch_rect, dot, selected, app.dark);
        if staged {
            // Staged reminder edits keep their amber indicator on the swatch.
            ui.painter().circle_filled(
                Pos2::new(swatch_rect.right() - 2.0, swatch_rect.top() + 2.0),
                1.8,
                t.warning,
            );
        }

        let dots_rect = calendar_more_dots_rect(row_rect);
        ui.interact(
            swatch_rect,
            ui.make_persistent_id(("calendar_row_swatch", cal_id.as_str())),
            Sense::hover(),
        )
        .on_hover_text(match app.calendars[i].color_id {
            Some(cid) if cid >= palette::FIRST_CUSTOM_ID => color_name_for(app, cid),
            _ => color_name(&app.locale, (i % 11 + 1) as u8),
        });
        ui.interact(
            dots_rect,
            ui.make_persistent_id(("calendar_row_dots", cal_id.as_str())),
            Sense::hover(),
        )
        .on_hover_text(
            gcalendar_i18n::tr(&app.locale, "sidebar.calendar_menu").unwrap_or_default(),
        );
        let badge_label = gcalendar_i18n::tr(&app.locale, "sidebar.primary_badge")
            .unwrap_or_default();
        let badge_font = FontId::proportional(10.0);
        let badge_w = if is_primary {
            ui.painter()
                .layout_no_wrap(badge_label.clone(), badge_font.clone(), t.on_accent_container)
                .size()
                .x
                + 6.0
        } else {
            0.0
        };
        let badge_rect = Rect::from_min_size(
            Pos2::new(dots_rect.left() - badge_w - 4.0, row_rect.center().y - 7.0),
            Vec2::new(badge_w, 14.0),
        );
        let name_pos = Pos2::new(swatch_rect.right() + 6.0, row_rect.center().y);
        let name_max_w = (if is_primary {
            badge_rect.left() - 4.0
        } else {
            dots_rect.left() - 4.0
        } - name_pos.x)
            .max(10.0);
        paint_text_truncated(
            ui.painter(),
            name_pos,
            &cal_name,
            13.0,
            t.text,
            name_max_w,
        );

        if is_primary && badge_w > 0.0 {
            ui.painter()
                .rect_filled(badge_rect, 3.0, t.accent_container);
            ui.painter().text(
                Pos2::new(badge_rect.left() + 3.0, badge_rect.center().y),
                egui::Align2::LEFT_CENTER,
                badge_label,
                badge_font,
                t.on_accent_container,
            );
        }

        // MoreVertical dots are revealed only while the row is hovered.
        if hovered {
            paint_more_vertical_dots(ui.painter(), dots_rect, t.text2);
        }

        if resp.secondary_clicked() {
            let anchor =
                calendar_menu_anchor(resp.interact_pointer_pos(), row_rect);
            app.cal_menu = Some((cal_id.clone(), anchor));
            menu_opened = true;
        } else if resp.clicked() {
            let click_pos = resp.interact_pointer_pos();
            if click_pos.is_some_and(|p| swatch_rect.contains(p)) {
                app.calendars[i].is_selected = !selected;
                app.persist_calendar_selection();
            } else if click_pos.is_some_and(|p| dots_rect.contains(p)) {
                let anchor = Pos2::new(dots_rect.right() - 4.5, dots_rect.center().y);
                app.cal_menu = Some((cal_id.clone(), anchor));
                menu_opened = true;
            }
        }
    }
    menu_opened
}

/// The anchored calendar context menu (`sidebar.calendar_menu`) with the
/// options: `sidebar.add_calendar` (create a local sub-calendar),
/// `detail.edit` (D33 form modal — edit this calendar's info),
/// `reminder_editor.open` (open the reminder editor for this calendar),
/// `calendar.share.menu` (Share modal — Google-backed calendars only;
/// disabled with a hint on local ones) and `calendars.delete_action`
/// (D34 delete dialog — non-primary calendars only).
fn render_calendar_menu(
    ctx: &egui::Context,
    app: &mut GCalendarApp,
    t: &Tokens,
    opened_this_frame: bool,
) {
    let Some((cal_id, anchor)) = app.cal_menu.clone() else {
        return;
    };
    let Some(cal) = app.calendars.iter().find(|c| c.id == cal_id).cloned() else {
        app.cal_menu = None;
        return;
    };
    let cal_name = cal.summary.clone();
    let cal_account = cal.account_id.clone();
    let title = gcalendar_i18n::tr(&app.locale, "sidebar.calendar_menu").unwrap_or_default();
    let add_label =
        gcalendar_i18n::tr(&app.locale, "sidebar.add_calendar").unwrap_or_default();
    let edit_label =
        gcalendar_i18n::tr(&app.locale, "detail.edit").unwrap_or_default();
    let reminder_label = gcalendar_i18n::tr(&app.locale, "reminder_editor.open").unwrap_or_default();
    // ICS: reuse the gear-menu flow (the typed-path import window + the
    // current-range export) — the context menu only opens the same actions.
    let import_ics_label = gcalendar_i18n::tr(&app.locale, "ics.import").unwrap_or_default();
    let export_ics_label =
        gcalendar_i18n::tr(&app.locale, "ics.export_range").unwrap_or_default();
    let delete_label =
        gcalendar_i18n::tr(&app.locale, "calendars.delete_action").unwrap_or_default();
    // Calendar ACL / sharing (roadmap 0.3): Google-backed calendars open the
    // Share modal; local calendars have no Google backend, so the item
    // renders disabled with the not-shareable hint.
    let share_label =
        gcalendar_i18n::tr(&app.locale, "calendar.share.menu").unwrap_or_default();
    let share_hint =
        gcalendar_i18n::tr(&app.locale, "calendar.share.local").unwrap_or_default();
    let shareable = calendar_shareable(&cal);
    let is_primary = cal.is_primary;

    let mut add_calendar = false;
    let mut edit_info = false;
    let mut open_reminder = false;
    let mut open_share = false;
    let mut delete_calendar = false;
    let mut import_ics = false;
    let mut export_ics = false;
    let menu_resp = egui::Area::new(egui::Id::unique("sidebar_calendar_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos(anchor)
        .show(ctx, |ui| {
            let frame = egui::Frame::NONE
                .fill(t.dropdown)
                .stroke(Stroke::new(1.0_f32, t.dropdown_border))
                .shadow(egui::epaint::Shadow {
                    color: t.shadow_md,
                    offset: [0, 4],
                    blur: 12,
                    spread: 0,
                })
                .inner_margin(8.0)
                .corner_radius(8.0);
            frame
                .show(ui, |ui| {
                    ui.set_min_width(180.0);
                    ui.label(strong(title.clone(), 12.0, t.text));
                    ui.add_space(4.0);
                    if ui.button(txt(add_label.clone(), 12.0, t.text)).clicked() {
                        add_calendar = true;
                    }
                    // D33: open the calendar form modal for THIS calendar
                    // (edit mode). Reuses `detail.edit` — the 14-key D33
                    // catalog adds no dedicated menu label.
                    if ui.button(txt(edit_label.clone(), 12.0, t.text)).clicked() {
                        edit_info = true;
                    }
                    if ui
                        .button(txt(reminder_label.clone(), 12.0, t.text))
                        .clicked()
                    {
                        open_reminder = true;
                    }
                    if ui
                        .button(txt(import_ics_label.clone(), 12.0, t.text))
                        .clicked()
                    {
                        import_ics = true;
                    }
                    if ui
                        .button(txt(export_ics_label.clone(), 12.0, t.text))
                        .clicked()
                    {
                        export_ics = true;
                    }
                    // Calendar ACL / sharing: a disabled egui widget gets no
                    // hover of its own, so the not-shareable hint rides a
                    // separate hover-only interaction on the same rect.
                    if shareable {
                        if ui.button(txt(share_label.clone(), 12.0, t.text)).clicked() {
                            open_share = true;
                        }
                    } else {
                        let disabled = ui.add_enabled(
                            false,
                            egui::Button::new(txt(share_label.clone(), 12.0, t.muted)),
                        );
                        ui.interact(
                            disabled.rect,
                            ui.make_persistent_id((
                                "calendar_share_disabled_hint",
                                cal_id.as_str(),
                            )),
                            Sense::hover(),
                        )
                        .on_hover_text(share_hint.clone());
                    }
                    // D34: delete-dialog trigger. Non-primary calendars only —
                    // the primary calendar is blocked upstream, so a primary
                    // row's menu renders no delete item at all (the dialog's
                    // open path refuses it as a second layer).
                    if !is_primary
                        && ui
                            .button(txt(delete_label.clone(), 12.0, t.danger))
                            .clicked()
                        {
                            delete_calendar = true;
                        }
                })
                .response
                .rect
        });
    let menu_rect = menu_resp.inner;

    if add_calendar {
        add_local_subcalendar(app, &cal_account);
    }
    if edit_info {
        open_calendar_form_modal(ctx, Some(&cal));
    }
    if open_reminder {
        open_reminder_editor_modal(ctx, cal_id.clone(), cal_name);
    }
    if import_ics {
        // The same typed-path import window the gear menu opens.
        open_ics_import_window(ctx, app);
    }
    if export_ics {
        // Materialises the visible range as an expanded .ics (same pure path
        // the gear menu uses); a toast reports the written file.
        app.export_ics_range();
    }
    if open_share {
        open_calendar_share_modal(ctx, app, &cal);
    }
    if delete_calendar {
        open_calendar_delete_modal(ctx, &cal);
    }

    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let click_pos = ctx.input(|i| {
        if i.pointer.any_click() {
            i.pointer.latest_pos()
        } else {
            None
        }
    });
    let outside = calendar_menu_outside_click(menu_rect, click_pos);
    if add_calendar || edit_info || open_reminder || open_share || delete_calendar || import_ics || export_ics || esc || (!opened_this_frame && outside) {
        app.cal_menu = None;
    }
}

/// D5 account section rows above My Calendars: Tempora-style 28 px rows with a
/// painted primary/open ring and truncated display name. Selection still goes
/// through `selected_account`; the login/default/remove actions stay intact.
/// 0.31.0 (P28): the event-card context menu — a compact elevated surface
/// (the `cal_menu` chrome: dropdown fill + border + shadow, the ref's
/// EventContextMenu) with two actions: **Edit** (opens the detail editor
/// exactly as a plain click) and **Delete** (the existing delete-with-undo
/// path; disabled + lock glyph when the calendar's access role is
/// reader/freeBusyReader — the detail panel's read-only predicate). Outside
/// click, Escape, or a committed action closes it. The anchor is clamped
/// to the screen with an 8 px margin (an estimated 176 × 96 px footprint).
fn render_event_menu(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let Some((ev_id, anchor)) = app.event_menu.clone() else {
        return;
    };
    let Some(ev) = app.events.iter().find(|e| e.id == ev_id).cloned() else {
        app.event_menu = None;
        return;
    };
    let read_only = app
        .db
        .as_ref()
        .and_then(|db| db.calendar_access_role(&ev.calendar_id).ok().flatten())
        .is_some_and(|role| matches!(role.as_str(), "reader" | "freeBusyReader"));
    let edit_label =
        gcalendar_i18n::tr(&app.locale, "detail.edit").unwrap_or_default();
    let delete_label =
        gcalendar_i18n::tr(&app.locale, "detail.delete").unwrap_or_default();

    // Clamp to the viewport with an 8 px margin (the ref's EventContextMenu
    // rule) — an estimated footprint keeps the menu on-screen in one pass.
    let screen = ctx.input(|i| i.viewport_rect());
    let est_w = 176.0;
    let est_h = 96.0;
    let mut ax = anchor.x.max(8.0);
    let mut ay = anchor.y.max(8.0);
    if ax + est_w > screen.right() - 8.0 {
        ax = (screen.right() - 8.0 - est_w).max(8.0);
    }
    if ay + est_h > screen.bottom() - 8.0 {
        ay = (screen.bottom() - 8.0 - est_h).max(8.0);
    }

    let mut edit_event = false;
    let mut delete_event = false;
    let menu_resp = egui::Area::new(egui::Id::unique("event_context_menu"))
        .order(egui::Order::Foreground)
        .fixed_pos([ax, ay])
        .show(ctx, |ui| {
            let frame = egui::Frame::NONE
                .fill(t.dropdown)
                .stroke(Stroke::new(1.0_f32, t.dropdown_border))
                .shadow(egui::epaint::Shadow {
                    color: t.shadow_md,
                    offset: [0, 4],
                    blur: 12,
                    spread: 0,
                })
                .inner_margin(8.0)
                .corner_radius(8.0);
            frame.show(ui, |ui| {
                ui.set_min_width(est_w);
                if ui.button(txt(edit_label.clone(), 12.0, t.text)).clicked() {
                    edit_event = true;
                }
                if read_only {
                    // The disabled widget gets no hover of its own — the
                    // read-only hint rides a separate hover-only
                    // interaction on the same rect (the cal_menu idiom).
                    let disabled = ui.add_enabled(
                        false,
                        egui::Button::new(txt(delete_label.clone(), 12.0, t.muted)),
                    );
                    ui.interact(
                        disabled.rect,
                        ui.make_persistent_id(("event_menu_delete_disabled", ev_id.as_str())),
                        Sense::hover(),
                    )
                    .on_hover_text(
                        gcalendar_i18n::tr(&app.locale, "detail.read_only_hint")
                            .unwrap_or_default(),
                    );
                } else if ui
                    .button(txt(delete_label.clone(), 12.0, t.danger))
                    .clicked()
                {
                    delete_event = true;
                }
            }).response.rect
        });
    let menu_rect = menu_resp.inner;

    if edit_event {
        // Master-level edit (the palette/quick-add semantics: no
        // occurrence target) — the detail editor opens on the master row.
        let ev_id = ev.id.clone();
        app.selected = Some(ev_id);
        app.selected_occurrence = None;
        app.editor_open = true;
        app.event_menu = None;
    }
    if delete_event {
        delete_event_from_detail(app, &ev, "detail.event_deleted");
        app.event_menu = None;
    }

    let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    // The opening frame's secondary click is NOT an outside click.
    let just_opened = ctx.input(|i| i.pointer.secondary_clicked());
    let click_pos = ctx.input(|i| {
        if i.pointer.any_click() {
            i.pointer.latest_pos()
        } else {
            None
        }
    });
    let outside = calendar_menu_outside_click(menu_rect, click_pos);
    if esc || (!just_opened && outside) {
        app.event_menu = None;
    }
}

fn draw_account_rows(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    ui.label(strong(
        gcalendar_i18n::tr(&app.locale, "accounts").unwrap_or_default(),
        12.0,
        t.text,
    ));
    ui.add_space(2.0);
    if ui
        .selectable_label(
            app.selected_account.is_none(),
            gcalendar_i18n::tr(&app.locale, "all_accounts").unwrap_or_default(),
        )
        .clicked()
    {
        app.selected_account = None;
    }
    for i in 0..app.accounts.len() {
        let a = &app.accounts[i];
        let id = Some(a.id.clone());
        let title = a
            .display_name
            .clone()
            .unwrap_or_else(|| a.account_email.clone());
        let is_primary = a.is_primary;
        let row_w = ui.available_width();
        let (row_rect, resp) =
            ui.allocate_exact_size(Vec2::new(row_w, CAL_ROW_H), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(row_rect, 6.0, t.hover);
        }
        let ring = Rect::from_min_size(
            Pos2::new(row_rect.left() + 2.0, row_rect.center().y - SWATCH / 2.0),
            Vec2::new(SWATCH, SWATCH),
        );
        if is_primary {
            ui.painter().circle_filled(ring.center(), 6.5, t.accent);
        } else {
            ui.painter().circle_stroke(
                ring.center(),
                6.5,
                Stroke::new(1.2_f32, t.accent),
            );
        }
        ui.interact(
            ring,
            ui.make_persistent_id(("account_row_ring", i)),
            Sense::hover(),
        )
        .on_hover_text(title.clone());
        let name_pos = Pos2::new(ring.right() + 6.0, row_rect.center().y);
        // 0.19.0: per-account pull-failure chip — durable sync issues stay
        // visible between passes (a dead calendar used to be invisible).
        let issues: Vec<&gcalendar_db::SyncIssue> = app
            .sync_issues
            .iter()
            .filter(|i| i.account_id == a.id)
            .collect();
        let chip_galley = if issues.is_empty() {
            None
        } else {
            Some(
                ui.painter()
                    .layout_no_wrap(format!("⚠ {}", issues.len()), egui::FontId::proportional(11.0), t.now),
            )
        };
        let chip_w = chip_galley.as_ref().map(|g| g.size().x + 10.0).unwrap_or(0.0);
        let name_max_w = (row_rect.right() - 4.0 - chip_w - name_pos.x).max(10.0);
        paint_text_truncated(
            ui.painter(),
            name_pos,
            &title,
            13.0,
            t.text,
            name_max_w,
        );
        if let Some(galley) = &chip_galley {
            let top_left = Pos2::new(
                row_rect.right() - 4.0 - galley.size().x,
                row_rect.center().y - galley.size().y / 2.0,
            );
            ui.painter().galley(top_left, galley.clone(), t.now);
            let mut tip = gcalendar_i18n::tr(&app.locale, "sync.issues").unwrap_or_default();
            for i in &issues {
                let name = app
                    .calendars
                    .iter()
                    .find(|c| c.id == i.target_id)
                    .map(|c| c.summary.clone())
                    .unwrap_or_else(|| i.target_id.clone());
                tip.push_str(&format!("\n{name}: {}", i.message));
            }
            ui.interact(
                Rect::from_center_size(
                    Pos2::new(
                        row_rect.right() - 4.0 - galley.size().x / 2.0,
                        row_rect.center().y,
                    ),
                    galley.size() + Vec2::new(8.0, 6.0),
                ),
                ui.make_persistent_id(("account_issue_chip", i)),
                Sense::hover(),
            )
            .on_hover_text(tip);
        }
        if resp.clicked() {
            app.selected_account = id;
        }
    }
}

fn sidebar(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    // N24: the Up-Next countdown is time-derived — request a 1 s repaint
    // wakeup from the draw path while the sidebar is visible. No new timer
    // thread: egui coalesces repaint requests, so in Week/Day views the D7
    // cadence added in logic() simply re-arms the same deadline, and in
    // Month/Agenda views this is the card's own refresh.
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs(1));
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(3.0);
        // D5 section order (top -> bottom): Create FAB pill, mini-month,
        // Up-Next card, account rows, My Calendars rows.
        draw_create_fab(ui, app, t);
        ui.add_space(2.0);
        let now = Utc::now();
        draw_mini_month(ui, app, t, now);
        ui.add_space(2.0);
        draw_up_next_card(ui, app, t, now);
        ui.add_space(5.0);
        draw_account_rows(ui, app, t);
        // account actions share the catalog with the tray (§5.7); wrap so a
        // narrow sidebar or expanded pseudo-locale never widens the panel
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(gcalendar_i18n::tr(&app.locale, "add_account").unwrap_or_default())
                .clicked()
            {
                app.start_login(ui.ctx());
            }
            if ui
                .button(gcalendar_i18n::tr(&app.locale, "default_account").unwrap_or_default())
                .clicked()
            {
                if let Some(d) = app.db.as_ref() {
                    if let Some(id) = &app.selected_account {
                        let _ = d.set_setting("default_account_id", id);
                    }
                }
                app.default_account_id = app.selected_account.clone();
            }
            if ui
                .button(gcalendar_i18n::tr(&app.locale, "remove_account").unwrap_or_default())
                .clicked()
            {
                app.remove_selected_account();
            }
        });

        ui.add_space(5.0);
        let menu_opened = draw_calendar_rows(ui, app, t);
        render_calendar_menu(ui.ctx(), app, t, menu_opened);

        ui.add_space(5.0);
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "panel.shortcuts").unwrap_or_default(), 12.0, t.text));
        for (key, what) in gcalendar_native::default_shortcuts() {
            let label = gcalendar_i18n::tr(&app.locale, &format!("shortcut.{what}"))
                .unwrap_or_else(|| what.to_string());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.monospace(txt(key, 10.5, t.text2));
                ui.label(txt(label, 10.5, t.muted));
            });
        }
        // Rebindable OS hotkey for the keep-alive popover (B4): persisted in
        // the shared settings table. The Tauri shell applies `shortcuts_set`
        // changes live; eframe-side writes are picked up at the next shell
        // launch (or live if the change went through a shell surface).
        {
            let current = app
                .db
                .as_ref()
                .and_then(|d| d.setting("shortcut:global").ok().flatten())
                .unwrap_or_else(|| "Ctrl+Alt+Space".into());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.label(txt(
                    gcalendar_i18n::tr(&app.locale, "shortcut.popover_hotkey")
                        .unwrap_or_default(),
                    10.5,
                    t.muted,
                ));
                let mut combo = current;
                if ui
                    .add(egui::TextEdit::singleline(&mut combo).desired_width(110.0))
                    .changed()
                {
                    let trimmed = combo.trim().to_string();
                    let value = if trimmed.is_empty() {
                        "Ctrl+Alt+Space".into()
                    } else {
                        trimmed
                    };
                    if let Some(d) = app.db.as_ref() {
                        let _ = d.set_setting("shortcut:global", &value);
                    }
                    app.status_line =
                        gcalendar_i18n::tr(&app.locale, "shortcut.saved").unwrap_or_default();
                }
            });
        }
        ui.add_space(5.0);
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "panel.sync").unwrap_or_default(), 12.0, t.text));
        // per-account health lines, same strings as the tray (§5.8)
        for a in app
            .accounts
            .iter()
            .filter(|a| app.selected_account.as_ref().map_or(true, |s| &a.id == s))
        {
            let key = match a.status {
                AccountStatus::Offline => "sync.offline",
                AccountStatus::Reauth => "sync.reauth",
                AccountStatus::Error => "sync.error",
                AccountStatus::Revoked => "sync.revoked",
                AccountStatus::Connected => "sync.pending",
            };
            let title = a.display_name.clone().unwrap_or_else(|| a.account_email.clone());
            let template = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
            let line = if a.status == AccountStatus::Connected {
                let pending = app
                    .events
                    .iter()
                    .filter(|e| e.account_id == a.id && e.deleted_at.is_none() && e.external_id.is_none())
                    .count()
                    .to_string();
                format!("{title}: {}", gcalendar_i18n::fmt_msg(&template, &[&pending]))
            } else {
                format!("{title}: {template}")
            };
            let color = match a.status {
                AccountStatus::Reauth | AccountStatus::Error | AccountStatus::Revoked => t.now,
                _ => t.muted,
            };
            ui.label(txt(line, 10.5, color));
        }
        // Demo migration is automatic after sign-in, with a settings/sidebar
        // entry point for users who chose "Not now" or want to review it first.
        if has_demo_rows(&migration_inventory(app)) {
            ui.add_space(5.0);
            if ui
                .small_button(
                    gcalendar_i18n::tr(&app.locale, "migration.open").unwrap_or_default(),
                )
                .clicked()
            {
                open_migration_modal(ui.ctx());
            }
        }
        // §5.4 profile: where the store lives, with a way to move it.
        ui.add_space(5.0);
        let cur_tpl =
            gcalendar_i18n::tr(&app.locale, "storage.current").unwrap_or_default();
        ui.add(
            egui::Label::new(
                txt(
                    gcalendar_i18n::fmt_msg(&cur_tpl, &[&app.data_dir_label()]),
                    10.5,
                    t.muted,
                ),
            )
            .wrap(),
        );
        if ui
            .small_button(
                gcalendar_i18n::tr(&app.locale, "storage.change").unwrap_or_default(),
            )
            .on_hover_text(gcalendar_i18n::tr(&app.locale, "storage.note").unwrap_or_default())
            .clicked()
        {
            app.open_storage_prompt(ui.ctx());
        }
    });
}

/// 0.11.0: the user's custom event colours — the `custom_colors` settings
/// row (a JSON array of hex strings). Invalid entries are dropped and
/// duplicates collapse case-insensitively (see
/// [`palette::sanitize_custom_colors`]); a missing/malformed row is empty.
pub(crate) fn custom_event_colors(app: &GCalendarApp) -> Vec<String> {
    let raw: Vec<String> = db_setting(app, "custom_colors")
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default();
    palette::sanitize_custom_colors(&raw)
}

/// 0.11.0: persist the `custom_colors` JSON array settings row.
fn write_custom_event_colors(app: &GCalendarApp, colors: &[String]) {
    let cleaned = palette::sanitize_custom_colors(colors);
    if let Ok(json) = serde_json::to_string(&cleaned) {
        db_set(app, "custom_colors", &json);
    }
}

/// 0.11.0: append one custom colour (normalised, case-insensitively deduped)
/// to the `custom_colors` row. Returns its palette id (12, 13, …) when the
/// colour is new or already present, `None` when the hex is invalid.
fn add_custom_event_color(app: &GCalendarApp, raw_hex: &str) -> Option<u8> {
    let hex = palette::normalize_custom_hex(raw_hex)?;
    let mut colors = custom_event_colors(app);
    if !colors.iter().any(|c| c.eq_ignore_ascii_case(&hex)) {
        colors.push(hex.clone());
        write_custom_event_colors(app, &colors);
    }
    palette::effective_palette(&active_preset_name(app), &colors)
        .into_iter()
        .find(|(_, h)| h.eq_ignore_ascii_case(&hex))
        .map(|(id, _)| id)
}

/// 0.11.0: the `color_preset` settings row (`"default"` when unset).
pub(crate) fn active_preset_name(app: &GCalendarApp) -> String {
    db_setting(app, "color_preset").unwrap_or_else(|| "default".into())
}

/// 0.4.2: the 11 slots of the working palette — the canonical
/// [`palette::EVENT_HEXES`] or the `color_preset` settings row's preset
/// (unknown/unset falls back to the canonical table). Kept for the grid /
/// preset-row callers that only need the base 11 slots; 0.11.0 custom
/// colours live in [`custom_event_colors`].
fn active_event_colors(app: &GCalendarApp) -> [String; 11] {
    palette::preset_event_colors(&active_preset_name(app))
}

/// 0.11.0: the effective event palette (preset slots 1..=11 + custom
/// colours 12, 13, …) as `(id, hex)` pairs — the single source the grid,
/// pickers, search chips and ICS export all read.
pub(crate) fn effective_event_palette(app: &GCalendarApp) -> Vec<(u8, String)> {
    palette::effective_palette(&active_preset_name(app), &custom_event_colors(app))
}

/// 0.11.0: palette-aware colour resolution — preset ids and custom ids both
/// resolve through [`effective_event_palette`]; unknown ids fall back to the
/// accent token.
fn palette_color_for(app: &GCalendarApp, id: Option<u8>, t: &Tokens) -> Color32 {
    let Some(id) = id else { return t.accent };
    if (1..=11).contains(&id) {
        return palette_color(Some(id), t);
    }
    match effective_event_palette(app).into_iter().find(|(n, _)| *n == id) {
        Some((_, hex)) => hex_color(&hex, t.accent),
        None => t.accent,
    }
}

/// 0.4.2: the "Presets" row — one swatch group per [`palette::PRESET_NAMES`]
/// entry (a chip of the preset's primary colour + its name). Returns the
/// preset name when clicked so the caller fills the edited control with the
/// preset's primary colour (slot 0).
fn presets_row(ui: &mut egui::Ui, app: &GCalendarApp, t: &Tokens) -> Option<&'static str> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "settings.presets").unwrap_or_default(), 10.5, t.muted));
        for name in palette::PRESET_NAMES {
            let cols = palette::preset_event_colors(name);
            let primary = hex_color(&cols[0], t.accent);
            let label = gcalendar_i18n::tr(&app.locale, &format!("preset.{name}")).unwrap_or_else(|| name.to_string());
            let resp = ui
                .add(
                    egui::Button::new(txt(label, 10.5, t.text2))
                        .fill(primary.gamma_multiply(0.22))
                        .stroke(Stroke::new(1.0, primary))
                        .corner_radius(10.0),
                )
                .on_hover_text(&cols[..5].join(" · "));
            if resp.clicked() {
                picked = Some(name);
            }
        }
    });
    picked
}

fn palette_color(id: Option<u8>, t: &Tokens) -> Color32 {
    match id {
        Some(n) if (1..=11).contains(&n) => GOOGLE_PALETTE[(n - 1) as usize],
        _ => t.accent,
    }
}

// --------------------------------------------------------------- time grid

fn week_days(anchor: NaiveDate) -> Vec<NaiveDate> {
    let idx = anchor.weekday().num_days_from_monday() as i64;
    let start = anchor - chrono::Duration::days(idx);
    (0..7).map(|d| start + chrono::Duration::days(d)).collect()
}

fn hour_label(app: &GCalendarApp, h: u32) -> String {
    if gcalendar_i18n::prefers_24h(&app.locale) {
        format!("{h:02}:00")
    } else {
        let mer = if h >= 12 { "PM" } else { "AM" };
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12} {mer}")
    }
}

/// Clips a painted label to the card width (painter text does not ellipsize).
fn clip_text(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

/// One painted event card in the grid: geometry + the occurrence it shows.
/// Computed before painting so the drag-to-create press can tell an empty
/// slot from a card (a press on a card belongs to the card, not the grid).
#[derive(Clone)]
struct CardGeom {
    /// Day column index (keeps the card interaction id stable).
    day_idx: usize,
    /// Index within the column's overlap lanes (id stability).
    idx: usize,
    rect: Rect,
    ev: Event,
    start: DateTime<Utc>,
    /// Painted display-zone minutes from local midnight (window-clamped, like
    /// the rect): the coordinate system the drag-to-reschedule math works in
    /// (task B11).
    start_min: f32,
    end_min: f32,
    /// Z-index from the packed layout (higher = on top). Used for hit-testing
    /// (topmost card wins) and paint order (sort by z_index ascending).
    z_index: i32,
}

/// Screen y → minutes from local midnight inside the visible grid window
/// (clamped to `[start_min, 24:00]` with the full-day window — task D6/N29);
/// the inverse of the card y-mapping. `hour_px` is the density-driven hour
/// height (`hour_px(density_compact)` — 0.25.0 P1).
fn grid_min_at(top: f32, start_min: f32, y: f32, hour_px: f32) -> f32 {
    let m = start_min + (y - top) / hour_px * 60.0;
    m.clamp(start_min, (LAST_HOUR + 1) as f32 * 60.0)
}

/// Screen x → day column index, clamped to the visible columns.
fn grid_day_at(rect_left: f32, gutter: f32, col_w: f32, n: usize, x: f32) -> usize {
    let i = (x - rect_left - gutter) / col_w;
    i.floor().clamp(0.0, (n.saturating_sub(1)) as f32) as usize
}

// ------------------------------------------------- 24 h grid geometry (D6/N29)
//
// Pure helpers shared by the paint and the one-shot scroll-to-now; the egui
// wiring around them is checked by hand, the math is unit-tested below.

/// Grid-relative y (px from the grid top) of the now-line for `now_min`
/// minutes past local midnight, inside the `FIRST_HOUR..=LAST_HOUR` window
/// and clamped to it (task D6/N29).
fn now_line_y(now_min: f32, hour_px: f32) -> f32 {
    let start = FIRST_HOUR as f32 * 60.0;
    let span = (LAST_HOUR + 1 - FIRST_HOUR) as f32; // hours
    ((now_min - start) / 60.0 * hour_px).clamp(0.0, span * hour_px)
}

/// Screen y of the now-line: the grid's painted top (which already carries
/// the scroll offset — `top` is derived from the allocated rect) plus the
/// now position inside the window.
fn now_line_screen_y(grid_top: f32, now_min: f32, hour_px: f32) -> f32 {
    grid_top + now_line_y(now_min, hour_px)
}

/// One-shot scroll offset (px) for the week/day grid: puts `now − 2 h` at the
/// top edge, clamped to `[0, content_h − viewport_h]` (task D6/N29 — Tempora's
/// `clamp(hours − 2, 0, 16) * hourHeight`, generalised to the density-driven
/// hour height (0.25.0 P1) and the real viewport). `content_h` mirrors
/// `time_grid`'s allocation exactly.
fn scroll_target_px(now_min: f32, strip_h: f32, viewport_h: f32, hour_px: f32) -> f32 {
    let content_h =
        GRID_HEADER_H + strip_h + (LAST_HOUR + 1 - FIRST_HOUR) as f32 * hour_px + GRID_PAD_H;
    let desired = GRID_HEADER_H + strip_h + (now_min - 120.0) / 60.0 * hour_px;
    desired.clamp(0.0, (content_h - viewport_h).max(0.0))
}

/// 0.30.0 (P24): the tasks whose due date falls on a visible day, in
/// (day, original) order — one extra all-day-strip row per task, the chip
/// painted into the due day's column. Gated by the persisted
/// `show_tasks_in_allday` switch (default ON — the settings-row pattern);
/// shared by the strip paint in `time_grid` and the scroll-target estimate
/// in `week_day_grid` so neither can drift from the other.
fn allday_task_strip(app: &GCalendarApp, days: &[NaiveDate]) -> (Vec<usize>, Vec<u32>) {
    let show = db_setting(app, "show_tasks_in_allday")
        .map(|v| v == "1")
        .unwrap_or(true);
    if !show {
        return (Vec::new(), Vec::new());
    }
    let tz = app.display_tz.as_deref();
    let mut task_idx: Vec<usize> = Vec::new();
    let mut day_of: Vec<u32> = Vec::new();
    for (di, day) in days.iter().enumerate() {
        for (i, t) in app.tasks.iter().enumerate() {
            if t.due
                .as_ref()
                .is_some_and(|due| local_date(tz, due) == *day)
            {
                task_idx.push(i);
                day_of.push(di as u32);
            }
        }
    }
    (task_idx, day_of)
}

/// Packed all-day span for rendering in the strip.
/// Contains the event, its assigned row, and geometry (left/width %).
#[derive(Debug, Clone)]
struct PackedAllDaySpan {
    event: Event,
    row: i32,
    left_pct: f32,
    width_pct: f32,
    continues_left: bool,
    continues_right: bool,
    is_long_timed: bool,
    color_id: Option<u8>,
    start_day: i32,
    end_day: i32,
}

/// Pack all-day events + timed events ≥ 24h into rows for the all-day strip.
/// Returns the packed spans and the total number of rows needed.
/// Shared by the strip paint in `time_grid` and the scroll-target estimate in
/// `week_day_grid` so neither can drift from the other.
fn pack_all_day_strip(
    occ: &[(Event, DateTime<Utc>)],
    days: &[NaiveDate],
    tz_ref: Option<&str>,
) -> (Vec<PackedAllDaySpan>, i32) {
    let num_days = days.len() as i32;
    if num_days == 0 {
        return (Vec::new(), 0);
    }

    // Collect all-day events and timed events ≥ 24h
    let mut spans: Vec<AllDaySpanInput> = Vec::new();
    for (idx, (ev, st)) in occ.iter().enumerate() {
        let sd = gcalendar_core::policy::local_date(tz_ref, st);
        let end_raw = ev.end - chrono::Duration::seconds(1);
        let ed = gcalendar_core::policy::local_date(tz_ref, &end_raw.max(*st));

        // Check if this event intersects the visible day range
        let vis_start = days.first().copied();
        let vis_end = days.last().copied();
        if let (Some(vs), Some(ve)) = (vis_start, vis_end) {
            if ed < vs || sd > ve {
                continue; // Event is completely outside visible range
            }
        }

        let is_all_day = ev.all_day;
        let duration = ev.end - *st;
        let is_long_timed = !is_all_day && duration >= chrono::Duration::hours(24);

        if !is_all_day && !is_long_timed {
            continue; // Regular timed event, not for the all-day strip
        }

        // Compute day indices relative to the visible range start
        let vis_start = days[0];
        let start_day = (sd - vis_start).num_days().max(0) as i32;
        let end_day = (ed - vis_start).num_days().min(i64::from(num_days - 1)) as i32;

        // Determine continues_left/right based on actual event bounds vs visible range
        let continues_left = sd < vis_start;
        let continues_right = ed > days[num_days as usize - 1];

        spans.push(AllDaySpanInput {
            id: idx,
            start_day,
            end_day,
            is_long_timed,
            color_id: ev.color_id.map(|c| c.to_string()),
        });
    }

    // Sort by start_day asc, then end_day desc (longer spans first)
    spans.sort_by(|a, b| {
        a.start_day
            .cmp(&b.start_day)
            .then_with(|| b.end_day.cmp(&a.end_day))
    });

    // Pack using the core algorithm
    let packed_outputs = pack_all_day_spans(&spans, num_days);

    // Convert to our render struct with the actual event data and continues flags
    let mut result: Vec<PackedAllDaySpan> = Vec::new();
    let total_rows = packed_outputs.iter().map(|o| o.total_rows).max().unwrap_or(0);

    for output in packed_outputs {
        // Find the original event
        let (ev, st) = &occ[output.id];
        let sd = gcalendar_core::policy::local_date(tz_ref, st);
        let end_raw = ev.end - chrono::Duration::seconds(1);
        let ed = gcalendar_core::policy::local_date(tz_ref, &end_raw.max(*st));
        let vis_start = days[0];
        let continues_left = sd < vis_start;
        let continues_right = ed > days[num_days as usize - 1];

        result.push(PackedAllDaySpan {
            event: ev.clone(),
            row: output.row,
            left_pct: output.left_pct,
            width_pct: output.width_pct,
            continues_left,
            continues_right,
            is_long_timed: output.is_long_timed,
            color_id: ev.color_id,
            start_day: output.start_day,
            end_day: output.end_day,
        });
    }

    (result, total_rows)
}

/// The week/day time grid inside its vertical scroll area (the same area the
/// 06:00–22:00 grid already used — the full 24 h content simply scrolls in
/// it, no new window). A pending scroll request (view/anchor change or boot —
/// `GCalendarApp::grid_scroll_pending`, set in `logic`) is applied once as a
/// `vertical_scroll_offset` of `scroll_target_px`; egui clamps it to the real
/// scroll range, and the one-shot form never fights later user scrolling.
fn week_day_grid(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, days: &[NaiveDate]) {
    let mut sa = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if app.grid_scroll_pending {
        app.grid_scroll_pending = false;
        let tz_ref = app.display_tz.as_deref();
        let now = Utc::now();
        let nl = gcalendar_core::policy::local_naive(tz_ref, &now);
        let now_min = nl.hour() as f32 * 60.0 + nl.minute() as f32 + nl.second() as f32 / 60.0;
        // The strip height is data-dependent; only this rare frame pays for
        // the extra occurrence pass (shared `pack_all_day_strip` rollup).
        let (from, to) = range(app);
        let (_, total_rows) = pack_all_day_strip(&app.occurrences(from, to), days, tz_ref);
        let strip_h = {
            let mut h = if total_rows > 0 {
                total_rows as f32 * ALL_DAY_ROW_H
            } else {
                0.0
            };
            // 0.30.0 (P24): the task rows sit below the event rows — the
            // scroll target must leave room for them too.
            h += allday_task_strip(app, days).0.len() as f32 * ALL_DAY_ROW_H;
            h
        };
        let target = scroll_target_px(
            now_min,
            strip_h,
            ui.available_size().y,
            hour_px(app.density_compact),
        );
        sa = sa.vertical_scroll_offset(target);
    }
    sa.show(ui, |ui| time_grid(ui, app, t, days));
}

/// Week/day time grid: the full 00:00–24:00 window with hour rows, lane
/// layout for overlapping events, the all-day strip and the "now" line
/// (task D6/N29: the window was 06:00–22:00; the taller content scrolls in
/// the same `ScrollArea` — see `week_day_grid`).
///
/// # Drag-to-create — interaction contract (pinned)
///
/// Like web Google Calendar: press an empty slot, drag to stretch a block,
/// release to open Quick Add prefilled with the drawn range.
///
/// - **Press** on an empty slot of an hour row (right of the hour gutter,
///   below the day header, above the grid's bottom padding, not on an event
///   card) records the press; the start snaps to the 15-minute grid
///   (`gcalendar_core::grid::snap_drag`, nearest mark) inside the visible
///   00:00–24:00 window. A press in the all-day strip switches the drag to
///   all-day mode for that column's day. Presses on event cards, in the
///   gutter or in the header never create.
/// - **Drag**: a translucent accent ghost block stretches to the pointer; the
///   end snaps to 15 minutes, upward drags flip (the earlier point becomes
///   the start), the block is at least one 15-minute slot and both ends clamp
///   to the window (see `gcalendar_core::grid::snap_drag`).
/// - **Release** after a drag: Quick Add opens in time-range mode prefilled
///   with exactly the drawn `[start, end)` — all-day mode for a strip press —
///   title empty. Creation goes through the existing `submit_quick_add`
///   (local row + outbox for Google accounts); nothing new in the sync layer.
/// - **Plain click** (press + release without a meaningful drag): the same
///   prefill with a default 1-hour duration at the pressed slot (web GCal
///   "click empty slot"); in the window's last quarter the block shrinks to
///   one slot to fit.
/// - The drag state is stamped with the view + anchor it started in and
///   dropped when they change (a view switch mid-drag cancels it); Escape
///   cancels it too. It never survives a frame without the pointer.
///
/// The snapping math is pure and unit-tested in `gcalendar_core::grid`.
///
/// # Drag-to-reschedule + edge-resize (task B11) — interaction contract
///
/// Like web Google Calendar: press an existing card to move it, or grab its
/// bottom edge band to resize it.
///
/// - **Press** on a card records the press (`GridCardDragState`): the card
///   body is a move, the bottom `grid::RESIZE_EDGE_PX`-pixel band a resize
///   (`grid::drag_kind_at`). A press on an all-day strip chip moves that
///   all-day event (a date-column shift; the strip has no resize). Presses in
///   the gutter/header never act; a press on an empty slot still drag-creates
///   (the contract above is unchanged).
/// - **Drag**: a translucent accent ghost (alpha-70, the drag-create ghost
///   style) paints the snapped new range — a shifted copy of the card, or a
///   resized block — plus a live label with the new time range (the grid's own
///   12/24 h formatting via `app.hm`). No other card re-layouts while
///   dragging: the shift is visual only until release.
/// - **Release**: the snapped range goes through the pure math
///   (`grid::snap_move` / `grid::resize_end_min` — 15-minute round-to-nearest
///   snap, duration preserved, window-clamped) and is persisted through the
///   existing event-update path — the same local-row write + outbox `update`
///   op the detail editor uses (`GCalendarApp::persist_event_update`). When
///   the snapped range equals the press-time range nothing is persisted (the
///   gesture was a plain click, which opens the editor as before).
/// - **Zone-awareness**: a timed move keeps the event's stored timezone
///   fields and moves its wall-clock range — the UTC instants are recomputed
///   in the stored zone (`grid::naive_to_utc`). An all-day move only shifts
///   the date (`grid::snap_move_day` + `policy::day_bounds`).
/// - **Recurring events are refused**: the editor edits the master row (no
///   instance-level edit exists yet — the outbox payload carries no
///   EXDATE/RDATE), so a card move could only rewrite the whole series; the
///   drag is cancelled at latch time with the `grid.cannot_move_recurring`
///   toast instead. A plain click still opens the editor.
/// - Escape cancels; a view/anchor switch mid-drag drops the state; the state
///   never survives a frame without the pointer. The reschedule math is pure
///   and unit-tested in `gcalendar_core::grid` (`reschedule_tests`).
fn time_grid(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, days: &[NaiveDate]) {
    let tz = app.display_tz.clone();
    let tz_ref = tz.as_deref();
    let (from, to) = range(app);
    let occ = app.occurrences(from, to);
    let n = days.len().max(1);
    let gutter = 52.0f32;
    let header_h = GRID_HEADER_H;
    let start_min = FIRST_HOUR * 60;
    let end_min = (LAST_HOUR + 1) * 60;
    // 0.25.0 (P1): the density-driven hour height (60 px comfortable /
    // 44 px compact) — every y-mapping below multiplies by `hp`, and the
    // pure helpers (`grid_min_at`, `now_line_y`, `scroll_target_px`) take it
    // as a parameter so paint and hit-test can never drift apart.
    let hp = hour_px(app.density_compact);
    let grid_h = (end_min - start_min) as f32 / 60.0 * hp;

    // All-day strip: pack multi-day spans into rows using first-free-row algorithm
    // (design-copy D19). Includes all-day events and timed events ≥ 24h (Google rule).
    // Strip height = rows × 24px; chips 21px rounded-md.
    let (packed_spans, total_rows) = pack_all_day_strip(&occ, days, tz_ref);
    let has_all_day = !packed_spans.is_empty();
    // 0.30.0 (P24): task chips own the rows below the all-day event rows;
    // the strip height (and the scroll math that mirrors it) counts both.
    let (task_strip_idx, task_day_of) = allday_task_strip(app, days);
    let has_tasks = !task_strip_idx.is_empty();
    let strip_rows = total_rows + task_strip_idx.len() as i32;
    let has_strip = has_all_day || has_tasks;
    let all_day_h = if has_strip {
        strip_rows as f32 * ALL_DAY_ROW_H
    } else {
        0.0
    };

    let width = ui.available_width().max(320.0);
    let total = Vec2::new(width, header_h + all_day_h + grid_h + GRID_PAD_H);
    // `click_and_drag`: the grid itself is the drag surface for the
    // drag-to-create contract above; event cards keep their own click sense
    // on top (egui resolves the overlap — see the contract doc).
    let (rect, resp) = ui.allocate_exact_size(total, Sense::click_and_drag());
    let p = ui.painter().clone();
    let col_w = ((rect.width() - gutter) / n as f32).max(38.0);
    let now = Utc::now();
    let today = gcalendar_core::policy::local_date(tz_ref, &now);

    // 0.30.0 (P22): the per-day header is now the reference's weekday-over-
    // date-circle layout — weekday name (10 px, uppercase) above the date
    // numeral in a circle; today = filled accent circle with on-accent
    // numeral, other days = numeral only. The display-timezone's short city
    // name sits right-aligned in the gutter corner (the grid already renders
    // in `display_tz`).
    for (i, d) in days.iter().enumerate() {
        let x = rect.left() + gutter + i as f32 * col_w + col_w / 2.0;
        let is_today = *d == today;
        let wd = gcalendar_i18n::weekday_name(&app.locale, d).to_uppercase();
        p.text(
            Pos2::new(x, rect.top() + 2.0),
            egui::Align2::CENTER_TOP,
            wd,
            FontId::proportional(10.0),
            if is_today { t.accent } else { t.muted },
        );
        let circle_c = Pos2::new(x, rect.top() + 26.0);
        let circle_r = 10.0;
        let num = d.day().to_string();
        if is_today {
            p.circle_filled(circle_c, circle_r, t.accent);
            p.text(
                circle_c,
                egui::Align2::CENTER_CENTER,
                num,
                FontId::monospace(12.0),
                t.on_accent,
            );
        } else {
            p.text(
                circle_c,
                egui::Align2::CENTER_CENTER,
                num,
                FontId::monospace(13.0),
                t.text,
            );
        }
    }
    let tz_short = app
        .display_tz
        .as_deref()
        .map(|s| s.rsplit('/').next().unwrap_or("UTC"))
        .unwrap_or("UTC");
    p.text(
        Pos2::new(rect.left() + gutter - 4.0, rect.top() + 2.0),
        egui::Align2::RIGHT_TOP,
        tz_short.to_string(),
        FontId::proportional(10.0),
        t.muted,
    );

    let strip_top = rect.top() + header_h;
    if has_strip {
        let strip =
            Rect::from_min_size(Pos2::new(rect.left(), strip_top), Vec2::new(rect.width(), all_day_h));
        p.rect_filled(strip, 0.0, t.surface);
        p.line(
            vec![Pos2::new(rect.left(), strip.bottom()), Pos2::new(rect.right(), strip.bottom())],
            Stroke::new(1.0_f32, t.grid),
        );

        // Draw horizontal row separators within the strip (event rows +
        // 0.30.0 P24 task rows)
        for row in 1..strip_rows {
            let y = strip_top + row as f32 * ALL_DAY_ROW_H;
            p.line(
                vec![Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
                Stroke::new(1.0_f32, t.grid),
            );
        }

        // Render each packed span as a chip in its assigned row
        for span in &packed_spans {
            let row_top = strip_top + span.row as f32 * ALL_DAY_ROW_H;
            // Chip height: 21px (design-copy D19), vertically centered in 24px row
            let chip_h = 21.0;
            let chip_y = row_top + (ALL_DAY_ROW_H - chip_h) / 2.0;

            // Chip horizontal position: left_pct/width_pct of column width
            let col_content_w = (col_w - 6.0).max(24.0); // account for 3px padding on each side
            let chip_left = rect.left() + gutter + span.left_pct / 100.0 * col_content_w;
            let chip_width = (span.width_pct / 100.0 * col_content_w).max(24.0);

            let chip = Rect::from_min_size(
                Pos2::new(chip_left, chip_y),
                Vec2::new(chip_width, chip_h),
            );

            // Visual indication for continues_left/right: slightly different rounding
            let corner_radius = if span.continues_left || span.continues_right {
                2.0 // Less rounded on the continuing side (will be handled by rect_filled)
            } else {
                4.0 // Standard rounded-md
            };

            // D2: all-day chips are solid cards — the solid pair of the
            // event colour (solidBg + its AA foreground), never the old
            // accent container fill.
            let fill = palette_color_for(app, span.color_id, t);
            let colors = card_colors(&color32_to_hex(fill), app.dark, CardStyle::Solid);
            let chip_bg = hex_color(&colors.bg, t.accent_container);
            let chip_fg = hex_color(&colors.fg, t.on_accent_container);
            // 0.30.0 (P23): declined all-day chips render faded + strikethrough
            // — the same treatment the timed cards already get (D2).
            let account_email = app
                .accounts
                .iter()
                .find(|a| a.id == span.event.account_id)
                .map(|a| a.account_email.as_str());
            let declined = card_declined(self_response_status(&span.event, account_email));
            let chip_opacity = if declined { CARD_DECLINED_OPACITY } else { 1.0 };
            let chip_bg = apply_opacity(chip_bg, chip_opacity);
            let chip_fg = apply_opacity(chip_fg, chip_opacity);

            // Draw chip with rounded corners
            p.rect_filled(chip, corner_radius, chip_bg);

            // If continues_left, draw a small left arrow indicator
            if span.continues_left {
                let arrow_size = 8.0;
                let arrow_x = chip.left() + 2.0;
                let arrow_y = chip.center().y;
                p.text(
                    Pos2::new(arrow_x, arrow_y),
                    egui::Align2::LEFT_CENTER,
                    "◀",
                    FontId::proportional(8.0),
                    chip_fg,
                );
            }

            // If continues_right, draw a small right arrow indicator
            if span.continues_right {
                let arrow_size = 8.0;
                let arrow_x = chip.right() - 10.0;
                let arrow_y = chip.center().y;
                p.text(
                    Pos2::new(arrow_x, arrow_y),
                    egui::Align2::RIGHT_CENTER,
                    "▶",
                    FontId::proportional(8.0),
                    chip_fg,
                );
            }

            // Draw event title
            let max_chars = ((chip.width() - 16.0) / 5.4).max(3.0) as usize;
            let text = if span.continues_left || span.continues_right {
                format!("{}", span.event.summary)
            } else {
                span.event.summary.clone()
            };
            let title_rect = p.text(
                Pos2::new(chip.left() + 8.0, chip.center().y),
                egui::Align2::LEFT_CENTER,
                clip_text(&text, max_chars),
                FontId::proportional(10.0),
                chip_fg,
            );
            if declined {
                // 0.30.0 (P23): line-through across the title galley (the
                // timed-card idiom).
                let sy = title_rect.center().y;
                p.line(
                    vec![Pos2::new(title_rect.left(), sy), Pos2::new(title_rect.right(), sy)],
                    Stroke::new(1.0_f32, chip_fg),
                );
            }
        }

        // 0.30.0 (P24): task chips — one row per task, the chip painted into
        // the due day's column. 10 px checkbox square (accent-filled + check
        // glyph when done) + truncated 10 px title; done chips are muted
        // with a line-through. Pressing a chip toggles completion (the
        // press block below hit-tests the same geometry).
        for (ri, &ti) in task_strip_idx.iter().enumerate() {
            let task = &app.tasks[ti];
            let done = task.status == TaskStatus::Completed;
            let row_top =
                strip_top + (total_rows + ri as i32) as f32 * ALL_DAY_ROW_H;
            let task_chip_h = 21.0;
            let chip_y = row_top + (ALL_DAY_ROW_H - task_chip_h) / 2.0;
            let di = task_day_of[ri] as usize;
            let col_content_w = (col_w - 6.0).max(24.0);
            let chip_left = rect.left() + gutter + di as f32 * col_w + 3.0;
            let chip_width = col_content_w;
            let chip = Rect::from_min_size(
                Pos2::new(chip_left, chip_y),
                Vec2::new(chip_width, task_chip_h),
            );
            p.rect_filled(chip, 4.0, t.surface);
            p.rect_stroke(
                chip.shrink(0.5),
                4.0,
                Stroke::new(1.0_f32, if done { t.border } else { t.muted }),
                egui::StrokeKind::Middle,
            );
            let sq = Rect::from_min_size(
                Pos2::new(chip.left() + 6.0, chip.center().y - 5.0),
                Vec2::splat(10.0),
            );
            if done {
                p.rect_filled(sq, 2.0, t.accent);
                p.text(
                    sq.center(),
                    egui::Align2::CENTER_CENTER,
                    "✓",
                    FontId::proportional(8.0),
                    t.on_accent,
                );
            } else {
                p.rect_stroke(
                    sq.shrink(0.5),
                    2.0,
                    Stroke::new(1.0_f32, t.muted),
                    egui::StrokeKind::Middle,
                );
            }
            let title = clip_text(
                &task.title,
                ((chip.width() - 32.0) / 5.0).max(3.0) as usize,
            );
            let fg = if done { t.muted } else { t.text };
            let title_rect = p.text(
                Pos2::new(chip.left() + 22.0, chip.center().y),
                egui::Align2::LEFT_CENTER,
                title,
                FontId::proportional(10.0),
                fg,
            );
            if done {
                p.line(
                    vec![
                        Pos2::new(title_rect.left(), title_rect.center().y),
                        Pos2::new(title_rect.right(), title_rect.center().y),
                    ],
                    Stroke::new(1.0_f32, t.muted),
                );
            }
        }
    }

    let top = strip_top + all_day_h;
    let grid = Rect::from_min_size(Pos2::new(rect.left(), top), Vec2::new(rect.width(), grid_h));
    p.rect_filled(grid, 0.0, t.canvas);

    for h in 0..=(LAST_HOUR - FIRST_HOUR) {
        let y = top + h as f32 * hp;
        p.line(vec![Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0_f32, t.grid));
        // 0.29.0 (P18): dashed half-hour line between the solid hour lines
        // (ref grid ruling — paint-only, no geometry change).
        let half_y = y + hp / 2.0;
        p.extend(egui::Shape::dashed_line(
            &[Pos2::new(rect.left(), half_y), Pos2::new(rect.right(), half_y)],
            Stroke::new(1.0_f32, apply_opacity(t.grid, 0.5)),
            2.5,
            2.5,
        ));
        // 0.29.0 (P18): the 0-hour row keeps its line but loses the gutter
        // label (ref hides it: `if (hour === 0) return ''`).
        if FIRST_HOUR + h != 0 {
            p.text(
                Pos2::new(rect.left() + gutter - 5.0, y + 2.0),
                egui::Align2::RIGHT_TOP,
                hour_label(app, FIRST_HOUR + h),
                FontId::monospace(10.0),
                t.muted,
            );
        }
    }
    for i in 0..=n {
        let x = rect.left() + gutter + i as f32 * col_w;
        p.line(vec![Pos2::new(x, top), Pos2::new(x, grid.bottom())], Stroke::new(1.0_f32, t.grid));
    }

    // D27: empty day/week grid — a centered, muted message over the visible
    // slice of the empty time area (painter-only, no widget: the
    // drag-to-create contract below is untouched). Centering on the visible
    // slice (not the whole 24 h content) keeps it on screen at any scroll
    // position; it never shows while occurrences exist.
    if occ.is_empty() {
        let visible = grid.intersect(ui.clip_rect());
        if visible.is_positive() {
            p.text(
                visible.center(),
                egui::Align2::CENTER_CENTER,
                gcalendar_i18n::tr(
                    &app.locale,
                    grid_empty_message_key(days.len()),
                )
                .unwrap_or_default(),
                FontId::proportional(13.0),
                t.muted,
            );
        }
    }

    // Card geometry for every column, computed up front: the drag-to-create
    // press needs to tell "empty slot" from "on a card" before the cards are
    // painted (they are painted below from the same data).
    let mut cards: Vec<CardGeom> = Vec::new();
    for (i, d) in days.iter().enumerate() {
        let x0 = rect.left() + gutter + i as f32 * col_w + 2.0;
        // Only occurrences that intersect the visible 00:00–24:00 grid; the
        // positions are computed in the display zone so they agree with `app.hm`.
        let visible: Vec<(Event, DateTime<Utc>, f32, f32)> = occ
            .iter()
            .filter(|(ev, st)| {
                !ev.all_day && gcalendar_core::policy::local_date(tz_ref, st) == *d
            })
            .filter_map(|(ev, st)| {
                let sl = gcalendar_core::policy::local_naive(tz_ref, st);
                let el = gcalendar_core::policy::local_naive(tz_ref, &ev.end);
                let sm = (sl.hour() * 60 + sl.minute()) as f32 + sl.second() as f32 / 60.0;
                let mut en = (el.hour() * 60 + el.minute()) as f32 + el.second() as f32 / 60.0;
                if ev.end <= *st || en <= sm {
                    en = sm + 15.0;
                }
                if sm >= end_min as f32 || en <= start_min as f32 {
                    return None;
                }
                Some((ev.clone(), *st, sm.max(start_min as f32), en.min(end_min as f32)))
            })
            .collect();

        // Prepare input for the packed layout algorithm (Tempora's stacked-cascade).
        // Uses minutes from day start (0..1440), clipped to the visible window.
        // The algorithm expects visual_end_min >= start_min + 22 (min display).
        // We use the clamped sm/en as start_min/end_min, and ensure visual_end_min
        // is at least start_min + 22.
        let packed_inputs: Vec<PackedInput> = visible
            .iter()
            .enumerate()
            .map(|(idx, (_, _, sm, en))| {
                let start_min = sm.round() as i64;
                let end_min = en.round() as i64;
                let visual_end_min = end_min.max(start_min + 22);
                PackedInput {
                    id: idx,
                    start_min,
                    end_min,
                    visual_end_min,
                }
            })
            .collect();

        // Run the packed layout algorithm (pure function from core crate).
        let packed = pack_timed_events_default(&packed_inputs);

        // Convert packed layout to card geometries.
        // left_pct/width_pct are percentages of the column width (minus 4px padding).
        // Paint order: sort by z_index ascending so higher z paints on top.
        // Min display height: 22 minutes = 22 * hour_px / 60 pixels.
        let min_display_h = 22.0 / 60.0 * hp;
        let col_content_w = (col_w - 4.0).max(24.0);

        // Build CardGeom entries with packed layout geometry
        for (vis_idx, (ev, st, sm, en)) in visible.into_iter().enumerate() {
            // Find the packed result for this event (by index)
            let packed_ev = packed.iter().find(|p| p.id == vis_idx).unwrap();
            let y0 = top + (sm - start_min as f32) / 60.0 * hp;
            let y1 = top + (en - start_min as f32) / 60.0 * hp;
            let card_h = (y1 - y0).max(min_display_h).min(grid.bottom() - y0);
            let left = x0 + packed_ev.left_pct / 100.0 * col_content_w;
            let width = (packed_ev.width_pct / 100.0 * col_content_w).max(24.0);
            let card = Rect::from_min_size(Pos2::new(left, y0), Vec2::new(width, card_h));
            cards.push(CardGeom {
                day_idx: i,
                idx: vis_idx,
                rect: card,
                ev,
                start: st,
                start_min: sm,
                end_min: en,
                z_index: packed_ev.z_index, // store z_index for hit-testing and paint order
            });
        }
    }

    // ------------------------------------------------ drag-to-create input
    // (contract: the `time_grid` doc comment; the math is pure in
    // `gcalendar_core::grid::snap_drag`).
    let ctx = ui.ctx().clone();
    let pointer_down = ctx.input(|i| i.pointer.button_down(egui::PointerButton::Primary));

    // The visible window the reschedule math clamps into (task B11): built
    // from the painted grid so the pure math can never drift from the
    // geometry. The painted-frame geometry below is shared by the ghost paint,
    // the live label and the release commit.
    let window = Window {
        first_min: start_min as i64,
        last_min: end_min as i64,
    };
    let frame = CardDragFrame {
        top,
        start_min: start_min as f32,
        window,
        days,
        rect_left: rect.left(),
        gutter,
        col_w,
        hour_px: hp,
    };
    // The strip's chip rects (same geometry the strip paints): a press on a
    // chip reschedules that all-day event instead of drag-creating (B11).
    // Returns (row, span_index) if a chip is hit, None otherwise.
    let hit_test_all_day_chip = |pos: Pos2| -> Option<(i32, usize)> {
        if !has_all_day || pos.y < strip_top || pos.y >= top {
            return None;
        }
        let row = ((pos.y - strip_top) / ALL_DAY_ROW_H).floor() as i32;
        if row < 0 || row >= total_rows {
            return None;
        }
        let col_content_w = (col_w - 6.0).max(24.0);
        for (idx, span) in packed_spans.iter().enumerate() {
            if span.row != row {
                continue;
            }
            let chip_left = rect.left() + gutter + span.left_pct / 100.0 * col_content_w;
            let chip_width = (span.width_pct / 100.0 * col_content_w).max(24.0);
            let chip_h = 21.0;
            let chip_y = strip_top + span.row as f32 * ALL_DAY_ROW_H + (ALL_DAY_ROW_H - chip_h) / 2.0;
            let chip = Rect::from_min_size(Pos2::new(chip_left, chip_y), Vec2::new(chip_width, chip_h));
            if chip.contains(pos) {
                return Some((row, idx));
            }
        }
        None
    };

    // 0.30.0 (P24): hit-test the task chips (the same geometry the paint
    // pass above used) — a press toggles completion instead of starting a
    // strip drag.
    let hit_task_chip = |pos: Pos2| -> Option<usize> {
        if !has_tasks || pos.y < strip_top || pos.y >= top {
            return None;
        }
        for (ri, &ti) in task_strip_idx.iter().enumerate() {
            let row_top =
                strip_top + (total_rows + ri as i32) as f32 * ALL_DAY_ROW_H;
            let task_chip_h = 21.0;
            let chip_y = row_top + (ALL_DAY_ROW_H - task_chip_h) / 2.0;
            let di = task_day_of[ri] as usize;
            let col_content_w = (col_w - 6.0).max(24.0);
            let chip_left = rect.left() + gutter + di as f32 * col_w + 3.0;
            let chip = Rect::from_min_size(
                Pos2::new(chip_left, chip_y),
                Vec2::new(col_content_w, task_chip_h),
            );
            if chip.contains(pos) {
                return Some(ti);
            }
        }
        None
    };

    // Drop a drag stamped by an earlier view/anchor (view switch mid-drag).
    if let Some(d) = &app.grid_drag
        && (d.view != app.view || d.anchor != app.anchor)
    {
        app.grid_drag = None;
    }
    if let Some(d) = &app.grid_card_drag
        && (d.view != app.view || d.anchor != app.anchor)
    {
        app.grid_card_drag = None;
    }

    // 0.31.0 (P28): a secondary click on an all-day chip opens the same
    // event context menu as the grid cards (the chip hit-test reuses the
    // span geometry, so a press on a task chip or an empty cell is a
    // no-op — only real event chips open the menu).
    if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Secondary))
        && let Some(pos) = ctx.input(|i| i.pointer.latest_pos())
        && pos.y >= rect.top() + header_h
        && pos.y < top
        && let Some((_, span_idx)) = hit_test_all_day_chip(pos)
    {
        let span = &packed_spans[span_idx];
        app.event_menu = Some((span.event.id.clone(), pos));
    }

    // A fresh press inside the grid area anchors a gesture: a card/all-day-chip
    // press reschedules that event (task B11), an empty slot drag-creates
    // (the contract above). The gutter and the header never act.
    if ctx.input(|i| i.pointer.button_pressed(egui::PointerButton::Primary))
        && let Some(pos) = ctx.input(|i| i.pointer.latest_pos())
        && rect.contains(pos)
    {
        let in_gutter = pos.x < rect.left() + gutter;
        if in_gutter || pos.y < rect.top() + header_h {
            // the hour gutter and the day header are not interactive surfaces
        } else if pos.y < top {
            // All-day strip: a press on an existing chip reschedules that
            // event; an empty cell drag-creates for the pressed column.
            // 0.30.0 (P24): a press on a task chip toggles that task's
            // completion (durable — store + outbox, FR-6) and does NOT
            // start a drag gesture.
            if let Some(ti) = hit_task_chip(pos) {
                let mut task = app.tasks[ti].clone();
                task.status = if task.status == TaskStatus::Completed {
                    TaskStatus::NeedsAction
                } else {
                    TaskStatus::Completed
                };
                let updated = task.clone();
                app.tasks[ti] = task;
                app.persist_task_update(&updated);
            } else if let Some((row, span_idx)) = hit_test_all_day_chip(pos) {
                let span = &packed_spans[span_idx];
                let ev = &span.event;
                app.grid_card_drag = Some(GridCardDragState {
                    view: app.view,
                    anchor: app.anchor,
                    event_id: ev.id.clone(),
                    kind: DragKind::Body, // the strip has no resize band
                    press_pos: pos,
                    orig_start_min: 0,
                    orig_end_min: 0,
                    day: days[span.start_day as usize],
                    all_day: true,
                    recurring: ev.is_recurring(),
                    dragging: false,
                    cur_pos: pos,
                });
            } else {
                // Empty area in the all-day strip: drag-create for the pressed column
                let col = grid_day_at(rect.left(), gutter, col_w, n, pos.x);
                app.grid_drag = Some(GridDragState {
                    view: app.view,
                    anchor: app.anchor,
                    press_pos: pos,
                    day: days[col],
                    all_day: true,
                    dragging: false,
                    cur_pos: pos,
                });
            }
        } else if pos.y > grid.bottom() {
            // the allocation's bottom padding is not grid
        } else if let Some(card) = cards
            .iter()
            .filter(|c| c.rect.contains(pos))
            .max_by_key(|c| c.z_index)
        {
            // A press on an event card reschedules/resizes it (task B11);
            // recurring cards are refused at drag-latch time (the struct's
            // doc comment pins why), a plain click still opens the editor.
            // Hit-test selects the TOPMOST (highest z_index) card containing the point.
            app.grid_card_drag = Some(GridCardDragState {
                view: app.view,
                anchor: app.anchor,
                event_id: card.ev.id.clone(),
                kind: card_drag_kind(card, pos),
                press_pos: pos,
                orig_start_min: card.start_min.round() as i64,
                orig_end_min: card.end_min.round() as i64,
                day: days[card.day_idx],
                all_day: false,
                recurring: card.ev.is_recurring(),
                dragging: false,
                cur_pos: pos,
            });
        } else {
            // Empty slot: the drag-to-create contract above, unchanged.
            let col = grid_day_at(rect.left(), gutter, col_w, n, pos.x);
            app.grid_drag = Some(GridDragState {
                view: app.view,
                anchor: app.anchor,
                press_pos: pos,
                day: days[col],
                all_day: false,
                dragging: false,
                cur_pos: pos,
            });
        }
    }

    // egui latched the press into a drag (moved past the click distance).
    if resp.drag_started()
        && let Some(d) = &mut app.grid_drag
    {
        d.dragging = true;
    }

    // egui latched a drag on a card: reschedule/resize it (task B11). A
    // recurring card refuses — the editor edits the master row and the outbox
    // carries no EXDATE/RDATE, so a card move could only rewrite the whole
    // series (see `GridCardDragState`'s doc); a plain click still opens it.
    if resp.drag_started() {
        if app.grid_card_drag.as_ref().is_some_and(|d| d.recurring) {
            app.grid_card_drag = None;
            app.status_line = gcalendar_i18n::tr(&app.locale, "grid.cannot_move_recurring")
                .unwrap_or_default();
        } else if let Some(d) = &mut app.grid_card_drag {
            d.dragging = true;
        }
    }

    // While the drag lives, the ghost follows the pointer.
    if let Some(d) = &mut app.grid_drag
        && d.dragging
        && pointer_down
        && let Some(pos) = ctx.input(|i| i.pointer.latest_pos())
    {
        d.cur_pos = pos;
    }
    if let Some(d) = &mut app.grid_card_drag
        && d.dragging
        && pointer_down
        && let Some(pos) = ctx.input(|i| i.pointer.latest_pos())
    {
        d.cur_pos = pos;
    }

    // Release: a latched drag commits the drawn range; a plain click (no
    // meaningful drag) commits the 1-hour default — both pinned. Escape
    // cancels instead (handle_shortcuts already cleared the state; the guard
    // below covers the same-frame case).
    if resp.drag_stopped() {
        let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        // 0.31.0 (P26): Shift held at release snaps to 30-minute steps
        // (the ref's `snapStep = shiftKey ? 30 : 15`); the default stays 15.
        let shift = ctx.input(|i| i.modifiers.shift);
        let step_min: i64 = if shift { 30 } else { 15 };
        if let Some(d) = app.grid_drag.take()
            && d.dragging
            && !escaped
        {
            let press_min = grid_min_at(top, start_min as f32, d.press_pos.y, hp);
            let cur_min = grid_min_at(top, start_min as f32, d.cur_pos.y, hp);
            open_quickadd_from_grid(app, d.day, press_min, cur_min, true, d.all_day, step_min);
        }
    } else if resp.clicked() {
        if let Some(d) = app.grid_drag.take()
            && !d.dragging
        {
            let press_min = grid_min_at(top, start_min as f32, d.press_pos.y, hp);
            open_quickadd_from_grid(app, d.day, press_min, press_min, false, d.all_day, 15);
        }
    }

    // Release of a card drag (task B11): commit the snapped new range through
    // the existing event-update path; a no-op range (snapped == press-time
    // range) persists nothing — the gesture was a plain click, which opens the
    // editor as before. Escape cancels (handle_shortcuts already cleared the
    // state; the guard below covers the same-frame case).
    //
    // 0.9.0: a plain click (press without drag) on a grid card — timed or
    // all-day strip — also records the clicked occurrence in
    // `selected_occurrence`, so the detail panel's exception actions target
    // the instance the user actually clicked. The full-grid card hit-test
    // never reached the card's own `resp.clicked()`, so this path left the
    // master start as the target (stale-occurrence leak).
    if resp.drag_stopped() {
        let escaped = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if let Some(d) = app.grid_card_drag.take() {
            if d.dragging {
                if !escaped {
                    // 0.36.0 (P36): a card released over a sidebar calendar row
                    // moves the event to that calendar instead of rescheduling.
                    if let Some(target) =
                        calendar_drop_target(d.cur_pos, &app.calendar_row_rects)
                    {
                        commit_card_calendar_move(app, &d, &target);
                    } else {
                        commit_card_drag(app, &d, &frame);
                    }
                }
            } else {
                let clicked = resp.clicked();
                let ev = app.events.iter().find(|e| e.id == d.event_id).cloned();
                if clicked && let Some(ev) = ev {
                    let occ = if d.all_day {
                        d.day.and_hms_opt(0, 0, 0).map(|n| n.and_utc()).unwrap_or(ev.start)
                    } else {
                        d.day
                            .and_hms_opt(
                                d.orig_start_min as u32 / 60,
                                d.orig_start_min as u32 % 60,
                                0,
                            )
                            .map(|n| n.and_utc())
                            .unwrap_or(ev.start)
                    };
                    app.selected = Some(ev.id.clone());
                    app.selected_occurrence = Some(occ);
                    app.editor_open = true;
                }
            }
        }
    }

    // Drop a press that neither became a drag nor a click (e.g. a long hold
    // past egui's click duration) — the pointer is already up.
    if let Some(d) = &app.grid_drag
        && !d.dragging
        && !pointer_down
    {
        app.grid_drag = None;
    }
    if let Some(d) = &app.grid_card_drag
        && !d.dragging
        && !pointer_down
    {
        app.grid_card_drag = None;
    }

    // First-run-style hint: hovering an *empty* part of the grid (no card
    // under the pointer) reveals how to create by dragging.
    let over_card = ctx
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|pos| cards.iter().any(|c| c.rect.contains(pos)));
    if !over_card
        && let Some(hint) = gcalendar_i18n::tr(&app.locale, "create.drag_hint")
    {
        resp.on_hover_text(hint);
    }

    // 0.35.0 (P35): free-busy blocks — muted translucent rects for the busy
    // intervals of freeBusyReader calendars (selected calendars only), clipped
    // to each column's day window and the visible grid. Painted before the
    // cards so the cards stay above in z-order.
    if !app.busy_ranges.is_empty() {
        let min_display_h = 22.0 / 60.0 * hp;
        let col_content_w = (col_w - 4.0).max(24.0);
        for (i, d) in days.iter().enumerate() {
            let x0 = rect.left() + gutter + i as f32 * col_w + 2.0;
            let (day_start, day_end) = gcalendar_core::policy::day_bounds(tz_ref, *d);
            for (cal_id, s, e) in &app.busy_ranges {
                if !app.calendars.iter().any(|c| c.id == *cal_id && c.is_selected) {
                    continue;
                }
                let Some((sm, em)) = busy_block_minutes(
                    *s,
                    *e,
                    day_start,
                    day_end,
                    start_min as i64,
                    end_min as i64,
                ) else {
                    continue;
                };
                let y0 = top + (sm - start_min as f32) / 60.0 * hp;
                let y1 = top + (em - start_min as f32) / 60.0 * hp;
                let y1 = y1.max(y0 + min_display_h).min(grid.bottom());
                if y0 >= grid.bottom() {
                    continue;
                }
                let r = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x0 + col_content_w, y1));
                ui.painter().rect_filled(r, 0.0, apply_opacity(t.muted, 0.30));
            }
        }
    }

    // Paint order: sort by z_index ascending so higher z-index paints on top
    // (matching the packed layout's zIndex semantics). The selected card
    // sorts last of all (0.25.0 P3b): its accent ring + shadow paint above
    // every neighbour — the egui stand-in for the design copy's z-index bump.
    let mut sorted_cards = cards.clone();
    sorted_cards.sort_by_key(|c| {
        (
            app.selected.as_ref().is_some_and(|s| s == &c.ev.id),
            c.z_index,
        )
    });
    for c in &sorted_cards {
        let selected = app.selected.as_ref().is_some_and(|s| s == &c.ev.id);
        let id = ui.scope_id().with(("card", c.day_idx, c.idx, c.ev.id.as_str()));
        draw_card(ui, app, t, c.rect, &c.ev, &c.start, selected, id);
    }

    // "Now" line (task D6/N29): a 2 px line in the now token across the
    // gutter + all columns, a 12 px dot overhanging the gutter/column
    // boundary by 6 px (Tempora's `-ml-1.5` dot) and a small time chip in
    // the gutter. Painted after the cards so it sits above them (the design
    // copy's "z above cards"); only when one of the painted days is today
    // (Tempora's `isTodayDay` gate — a week without today has no now-line).
    if days.iter().any(|d| *d == today) {
        let now_local = gcalendar_core::policy::local_naive(tz_ref, &now);
        let mins = now_local.hour() as f32 * 60.0
            + now_local.minute() as f32
            + now_local.second() as f32 / 60.0;
        let y = now_line_screen_y(top, mins, hp);
        p.line(
            vec![Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)],
            Stroke::new(2.0_f32, t.now),
        );
        p.circle_filled(Pos2::new(rect.left() + gutter, y), 6.0, t.now);
        // The time label ("14:37" / "2:37 PM" — the grid's own format via
        // `app.hm`; a formatted time, no translation key): a chip in the now
        // colour with the canvas colour as text, width-clamped so the 12-hour
        // form never spills past the grid's left edge.
        let label = app.hm(&now);
        let w = ((label.chars().count() as f32) * 5.8 + 8.0).min(gutter - 6.0);
        let chip = Rect::from_min_size(
            Pos2::new(rect.left() + gutter - 4.0 - w, y - 7.0),
            Vec2::new(w, 14.0),
        );
        p.rect_filled(chip, 3.0, t.now);
        p.text(
            Pos2::new(chip.center().x, y),
            egui::Align2::CENTER_CENTER,
            label.as_str(),
            FontId::monospace(9.5),
            t.canvas,
        );
    }

    // Drag-to-create ghost: the ref's draft slot (0.31.0 P26) — the
    // primary calendar's soft palette fill + 1 px solid border, radius 8;
    // a live `HH:mm – HH:mm` label (inside when the block is ≥ 35 px tall,
    // above the block otherwise — the B11 card-drag idiom). All-day presses
    // highlight the pressed column's strip cell instead.
    if let Some(d) = &app.grid_drag
        && d.dragging
        && let Some(col) = days.iter().position(|x| *x == d.day)
    {
        let shift = ctx.input(|i| i.modifiers.shift);
        let step_min: i64 = if shift { 30 } else { 15 };
        if d.all_day {
            let x0 = rect.left() + gutter + col as f32 * col_w;
            let cell = Rect::from_min_size(
                Pos2::new(x0, rect.top() + header_h),
                Vec2::new(col_w, all_day_h),
            );
            let fill = Color32::from_rgba_unmultiplied(t.accent.r(), t.accent.g(), t.accent.b(), 70);
            p.rect_filled(cell, 0.0, fill);
        } else {
            let press_min = grid_min_at(top, start_min as f32, d.press_pos.y, hp);
            let cur_min = grid_min_at(top, start_min as f32, d.cur_pos.y, hp);
            let (s, e) = gcalendar_core::grid::snap_drag_minutes_step(press_min, cur_min, true, step_min);
            let y0 = top + (s as f32 - start_min as f32) / 60.0 * hp;
            let y1 = top + (e as f32 - start_min as f32) / 60.0 * hp;
            let x0 = rect.left() + gutter + col as f32 * col_w + 2.0;
            let block = Rect::from_min_size(
                Pos2::new(x0, y0),
                Vec2::new((col_w - 4.0).max(24.0), (y1 - y0).max(14.0)),
            );
            // 0.31.0 (P26): the draft slot wears the primary calendar's
            // palette — soft bg fill + 1 px solid border (the ref's
            // `gm3-draft-slot` treatment), replacing the old translucent
            // accent block.
            let draft_fill = palette_color_for(
                app,
                app.calendars.first().and_then(|c| c.color_id),
                t,
            );
            let draft_colors =
                card_colors(&color32_to_hex(draft_fill), app.dark, CardStyle::Soft);
            let bg = hex_color(&draft_colors.bg, t.surface);
            let border = hex_color(&draft_colors.accent, t.border);
            let fg = hex_color(&draft_colors.fg, t.text);
            p.rect_filled(block, 8.0, bg);
            p.rect_stroke(
                block,
                8.0,
                Stroke::new(1.0_f32, border),
                egui::StrokeKind::Middle,
            );
            // Live label: the snapped range in the grid's own time format
            // (the same `app.hm` the B11 reschedule ghost shows); it only
            // changes when the snapped slot changes.
            let (start_dt, end_dt) = gcalendar_core::grid::snap_drag_step(
                d.day,
                tz_ref,
                press_min,
                cur_min,
                true,
                false,
                step_min,
            );
            let label = format!("{} – {}", app.hm(&start_dt), app.hm(&end_dt));
            if block.height() >= 35.0 {
                // the card_rows threshold idiom — enough room to carry text
                p.text(
                    Pos2::new(block.left() + 6.0, block.top() + 4.0),
                    egui::Align2::LEFT_TOP,
                    label,
                    FontId::monospace(10.0),
                    fg,
                );
            } else {
                p.text(
                    Pos2::new(block.left() + 4.0, block.top() - 13.0),
                    egui::Align2::LEFT_TOP,
                    label,
                    FontId::monospace(10.0),
                    fg,
                );
            }
        }
    }

    // Drag-to-reschedule ghost (task B11): a translucent copy of the dragged
    // card at the snapped new range + a live label with the new time range.
    // No other card re-layouts while dragging — the shift is visual only
    // until release (the release commits through the event-update path).
    if let Some(d) = &app.grid_card_drag
        && d.dragging
    {
        let fill = Color32::from_rgba_unmultiplied(t.accent.r(), t.accent.g(), t.accent.b(), 70);
        let drop_target = calendar_drop_target(d.cur_pos, &app.calendar_row_rects);
        if d.all_day {
            if let Some(ev) = app.events.iter().find(|e| e.id == d.event_id) {
                // Ghost cell at the column under the pointer; a no-op drag
                // keeps it on the chip's own column. 0.36.0 (P36): hovering a
                // sidebar calendar row pins the ghost to the chip's own column
                // and labels the destination calendar.
                let (col, label) = if let Some(target) = drop_target.clone() {
                    let col = days.iter().position(|x| *x == d.day).unwrap_or(0);
                    let label = app
                        .calendars
                        .iter()
                        .find(|c| c.id == target)
                        .map(|c| c.summary.clone())
                        .unwrap_or_default();
                    (col, label)
                } else {
                    let col = grid_day_at(rect.left(), gutter, col_w, n, d.cur_pos.x);
                    let moved = all_day_drag_range(ev, d, &frame, tz_ref);
                    // Live label: the new day range (the current day on a no-op).
                    let (sd, ed) = match &moved {
                        Some((sd, ed, _, _)) => (*sd, *ed),
                        None => {
                            let sd = gcalendar_core::policy::local_date(tz_ref, &ev.start);
                            (sd, sd)
                        }
                    };
                    let label = if ed > sd {
                        format!(
                            "{} – {}",
                            fmt_day(&app.locale, sd),
                            fmt_day(&app.locale, ed)
                        )
                    } else {
                        fmt_day(&app.locale, sd)
                    };
                    (col, label)
                };
                let x0 = rect.left() + gutter + col as f32 * col_w;
                let cell = Rect::from_min_size(
                    Pos2::new(x0, rect.top() + header_h),
                    Vec2::new(col_w, all_day_h),
                );
                p.rect_filled(cell, 0.0, fill);
                p.rect_stroke(
                    cell,
                    0.0,
                    Stroke::new(1.5_f32, t.accent),
                    egui::StrokeKind::Inside,
                );
                let max_chars = ((cell.width() - 6.0) / 5.4).max(3.0) as usize;
                p.text(
                    Pos2::new(cell.left() + 3.0, cell.center().y),
                    egui::Align2::LEFT_CENTER,
                    clip_text(&label, max_chars),
                    FontId::proportional(10.0),
                    t.text,
                );
            }
        } else if let Some(ev) = app.events.iter().find(|e| e.id == d.event_id)
            && let Some(card) = cards.iter().find(|c| c.ev.id == d.event_id)
        {
            let (ghost, label) = if let Some(target) = drop_target.clone() {
                // P36: hovering a sidebar calendar row pins the ghost to the
                // card's own rect and labels the destination calendar.
                let label = app
                    .calendars
                    .iter()
                    .find(|c| c.id == target)
                    .map(|c| c.summary.clone())
                    .unwrap_or_default();
                (card.rect, label)
            } else {
                let drag = timed_drag(ev, d, &frame);
                let (s, e) = drag.mins;
                let y0 = top + (s as f32 - start_min as f32) / 60.0 * hp;
                let y1 = top + (e as f32 - start_min as f32) / 60.0 * hp;
                let ghost = Rect::from_min_size(
                    Pos2::new(card.rect.left(), y0),
                    Vec2::new(card.rect.width(), (y1 - y0).max(14.0)),
                );
                // Live label: the new range in the grid's own time format
                // (12/24 h per the locale settings — the same `app.hm` the card
                // labels use); a no-op drag shows the current range.
                let label = match &drag.range {
                    Some((ns, ne)) => format!("{} – {}", app.hm(ns), app.hm(ne)),
                    None => format!("{} – {}", app.hm(&card.start), app.hm(&card.ev.end)),
                };
                (ghost, label)
            };
            // P3a: the reschedule ghost mirrors the card radius (8 px).
            p.rect_filled(ghost, 8.0, fill);
            p.rect_stroke(
                ghost,
                8.0,
                Stroke::new(1.5_f32, t.accent),
                egui::StrokeKind::Inside,
            );
            p.text(
                Pos2::new(ghost.left() + 4.0, ghost.top() - 13.0),
                egui::Align2::LEFT_TOP,
                label,
                FontId::monospace(10.0),
                t.text,
            );
        }
    }

    // 0.31.0 (P27): two-finger horizontal swipe → period navigation. The
    // pure state machine (gcalendar_core::swipe) sees only the HORIZONTAL
    // wheel deltas (|dx| > |dy|) — the vertical ones are left to the
    // ScrollArea. A live grid drag, an open quick-add, or an open menu /
    // settings drawer resets the gesture so a swipe never steps into the
    // wrong target. A commit steps the period through the existing
    // `shift(±1)` path (the keyboard arrows use the same function).
    if matches!(app.view, ViewMode::Week | ViewMode::Day)
        && app.grid_drag.is_none()
        && app.grid_card_drag.is_none()
        && !app.quickadd_open
        && app.cal_menu.is_none()
        && !app.settings_open
    {
        let now_ms = (ctx.input(|i| i.time) * 1000.0) as u64;
        ctx.input(|i| {
            for ev in i.events.iter() {
                if let egui::Event::MouseWheel { delta, .. } = ev {
                    if delta.x.abs() > delta.y.abs() && delta.x != 0.0 {
                        let dir = app.swipe.on_delta(delta.x, now_ms);
                        if let Some(dir) = dir {
                            app.shift(dir as i64);
                        }
                    }
                }
            }
            false
        });
    } else {
        app.swipe.reset();
    }
}

/// Route a finished grid drag (or plain click) into the existing Quick Add
/// mechanism: the dialog opens prefilled with the drawn `[start, end)` range
/// in time-range mode (or the pressed day in all-day mode), title empty.
/// Creation itself stays in `submit_quick_add` (local row + outbox for Google
/// accounts) — nothing new is added to the sync layer.
fn open_quickadd_from_grid(
    app: &mut GCalendarApp,
    day: NaiveDate,
    press_min: f32,
    cur_min: f32,
    moved: bool,
    all_day: bool,
    step_min: i64,
) {
    let (start, end) = gcalendar_core::grid::snap_drag_step(
        day,
        app.display_tz.as_deref(),
        press_min,
        cur_min,
        moved,
        all_day,
        step_min,
    );
    app.quickadd_mode = if all_day {
        QuickAddMode::AllDay
    } else {
        QuickAddMode::TimeRange
    };
    app.quickadd_prefill = Some((start, end, all_day));
    app.quickadd_text.clear();
    app.quickadd_open = true;
}

/// The painted-frame geometry an in-progress card drag is interpreted against
/// (task B11): built once per frame in `time_grid` while a card drag lives,
/// shared by the ghost paint, the live label and the release commit.
struct CardDragFrame<'a> {
    /// y of the grid top (the 00:00 row — task D6/N29) in screen coordinates.
    top: f32,
    /// Minutes from local midnight at the grid top.
    start_min: f32,
    /// The visible window the pure reschedule math clamps into.
    window: Window,
    /// Visible day columns (the all-day day-column shift).
    days: &'a [NaiveDate],
    /// Left edge of the grid allocation (screen coordinates).
    rect_left: f32,
    /// Width of the hour gutter.
    gutter: f32,
    /// Width of one day column.
    col_w: f32,
    /// Density-driven hour height (0.25.0 P1) — the same `hp` the grid
    /// paints with, so the drag math and the pixels never drift apart.
    hour_px: f32,
}

/// Which part of the card the press grabbed (task B11): the bottom
/// `grid::RESIZE_EDGE_PX` band resizes, the rest moves.
fn card_drag_kind(card: &CardGeom, pos: Pos2) -> DragKind {
    let r = card.rect;
    gcalendar_core::grid::drag_kind_at(pos.x, pos.y, (r.left(), r.top(), r.right(), r.bottom()))
}

/// The resolved result of an in-progress timed card drag (task B11).
struct TimedDrag {
    /// The snapped painted minute range (display zone, window-clamped) —
    /// drives the ghost block.
    mins: (i64, i64),
    /// The new `[start, end)` UTC instants to persist; `None` = the snapped
    /// range equals the press-time range (no-op — the release persists
    /// nothing and the gesture stays a plain click).
    range: Option<(DateTime<Utc>, DateTime<Utc>)>,
}

/// Resolve an in-progress timed card drag — move (body) or resize (bottom
/// edge) — into the snapped minute range and the new UTC instants (task
/// B11). The wall-clock range in the event's own stored zone moves by the
/// snapped, window-clamped minute delta; the UTC instants are recomputed
/// against the stored tz fields, which the drag keeps. A zero-delta move
/// compares against the window-fitting anchor (`grid::snap_move`'s zero
/// delta), so it is always a no-op.
fn timed_drag(ev: &Event, d: &GridCardDragState, f: &CardDragFrame<'_>) -> TimedDrag {
    let press_min = grid_min_at(f.top, f.start_min, d.press_pos.y, f.hour_px);
    let cur_min = grid_min_at(f.top, f.start_min, d.cur_pos.y, f.hour_px);
    match d.kind {
        DragKind::Body => {
            let delta = (cur_min - press_min).round() as i64;
            let (s, e) = gcalendar_core::grid::snap_move(
                d.orig_start_min,
                d.orig_end_min,
                delta,
                &f.window,
            );
            if (s, e) == (d.orig_start_min, d.orig_end_min) {
                return TimedDrag { mins: (s, e), range: None };
            }
            // The applied delta is the clamped one: the event never leaves the
            // visible window. Both ends shift by it in the event's own zone.
            let applied = s - d.orig_start_min;
            let shift = chrono::Duration::minutes(applied);
            let start_tz = ev.start_timezone.as_deref();
            let end_tz = ev.end_timezone.as_deref();
            let ns = gcalendar_core::grid::naive_to_utc(
                gcalendar_core::policy::local_naive(start_tz, &ev.start) + shift,
                start_tz,
            );
            let ne = gcalendar_core::grid::naive_to_utc(
                gcalendar_core::policy::local_naive(end_tz, &ev.end) + shift,
                end_tz,
            );
            TimedDrag {
                mins: (s, e),
                range: Some((ns, ne)),
            }
        }
        DragKind::BottomEdge => {
            // Resize: the start is pinned; only the end moves.
            let raw = cur_min.round() as i64;
            let e = gcalendar_core::grid::resize_end_min(d.orig_start_min, raw);
            if e == d.orig_end_min {
                return TimedDrag {
                    mins: (d.orig_start_min, e),
                    range: None,
                };
            }
            let applied = e - d.orig_end_min;
            let end_tz = ev.end_timezone.as_deref();
            let ne = gcalendar_core::grid::naive_to_utc(
                gcalendar_core::policy::local_naive(end_tz, &ev.end)
                    + chrono::Duration::minutes(applied),
                end_tz,
            );
            TimedDrag {
                mins: (d.orig_start_min, e),
                range: Some((ev.start, ne)),
            }
        }
    }
}

/// Resolve an in-progress all-day chip drag (task B11): only the date moves —
/// the event's whole day range shifts by the column delta (`grid::
/// snap_move_day`), rebuilt with `policy::day_bounds` in the display zone.
/// Returns the new start/end days plus the new UTC instants; `None` = the day
/// did not change (no-op). All-day has no resize (the strip has no bottom-edge
/// band — the press state always carries `DragKind::Body`).
fn all_day_drag_range(
    ev: &Event,
    d: &GridCardDragState,
    f: &CardDragFrame<'_>,
    tz: Option<&str>,
) -> Option<(NaiveDate, NaiveDate, DateTime<Utc>, DateTime<Utc>)> {
    let col = grid_day_at(f.rect_left, f.gutter, f.col_w, f.days.len(), d.cur_pos.x);
    let delta = (f.days[col] - d.day).num_days();
    if delta == 0 {
        return None;
    }
    let sd = gcalendar_core::policy::local_date(tz, &ev.start);
    let end_raw = ev.end - chrono::Duration::seconds(1);
    let ed = gcalendar_core::policy::local_date(tz, &end_raw.max(ev.start));
    let ns_day = gcalendar_core::grid::snap_move_day(sd, delta);
    let ne_day = gcalendar_core::grid::snap_move_day(ed, delta);
    let start = gcalendar_core::policy::day_bounds(tz, ns_day).0;
    let end = gcalendar_core::policy::day_bounds(tz, ne_day).1;
    Some((ns_day, ne_day, start, end))
}

/// Release path of a card drag (task B11): resolve the snapped new range with
/// the pure grid math and persist it through the existing event-update path —
/// the same local-row write + outbox `update` op the detail editor's edits use
/// (`GCalendarApp::persist_event_update`). A no-op range (snapped ==
/// press-time range) persists nothing; the status line carries the toast.
///
/// Timed events keep their stored timezone fields and move their wall-clock
/// range (the UTC instants are recomputed in the stored zone); all-day events
/// only move their date. Recurring cards never reach here — the drag is
/// refused at latch time (see `GridCardDragState`'s doc).
/// 0.36.0 (P36): pure drop-target hit-test over the sidebar calendar rows
/// painted this frame. Returns the calendar id whose row contains `pos`
/// (first match; rows never overlap vertically).
fn calendar_drop_target(pos: Pos2, rects: &[(String, Rect)]) -> Option<String> {
    rects
        .iter()
        .find(|(_, r)| r.contains(pos))
        .map(|(id, _)| id.clone())
}

/// 0.36.0 (P36): cross-calendar card drop. Reassigns the dragged event to the
/// calendar row under the pointer and persists through
/// [`GCalendarApp::persist_event_move_calendar`] (local row + Google `move`
/// op when applicable). Same-calendar drops and rows from another account
/// are no-ops; a vanished event is ignored. Queues the D24 undo toast whose
/// revert moves the event back into its previous calendar.
fn commit_card_calendar_move(app: &mut GCalendarApp, d: &GridCardDragState, target_calendar_id: &str) {
    let Some(idx) = app.events.iter().position(|e| e.id == d.event_id) else {
        return;
    };
    let Some((target_id, target_account, target_name)) = app
        .calendars
        .iter()
        .find(|c| c.id == target_calendar_id && c.account_id == app.events[idx].account_id)
        .map(|c| (c.id.clone(), c.account_id.clone(), c.summary.clone()))
    else {
        return;
    };
    if target_account != app.events[idx].account_id || app.events[idx].calendar_id == target_id {
        return;
    }
    let prev = app.events[idx].clone();
    app.events[idx].calendar_id = target_id.clone();
    let updated = app.events[idx].clone();
    app.persist_event_move_calendar(&prev.calendar_id, &updated);
    push_undo_toast(app, "detail.event_moved", move |app| {
        restore_event_calendar(app, &prev, &target_id);
    });
    if let Some(tpl) = gcalendar_i18n::tr(&app.locale, "grid.moved_calendar") {
        app.status_line = gcalendar_i18n::fmt_msg(&tpl, &[&target_name]);
    }
}

fn commit_card_drag(app: &mut GCalendarApp, d: &GridCardDragState, f: &CardDragFrame<'_>) {
    let Some(idx) = app.events.iter().position(|e| e.id == d.event_id) else {
        return; // the event vanished mid-drag (sync): nothing to commit
    };
    if d.all_day {
        let Some((_, _, start, end)) =
            all_day_drag_range(&app.events[idx], d, f, app.display_tz.as_deref())
        else {
            return; // the day did not change: no-op
        };
        let prev = app.events[idx].clone();
        app.events[idx].start = start;
        app.events[idx].end = end;
        let updated = app.events[idx].clone();
        app.persist_event_update(&updated);
        push_undo_toast(app, "detail.event_moved", move |app| {
            restore_event_range(app, &prev);
        });
        app.status_line =
            gcalendar_i18n::tr(&app.locale, "grid.moved").unwrap_or_default();
        return;
    }
    let ev = app.events[idx].clone();
    let Some((start, end)) = timed_drag(&ev, d, f).range else {
        return; // snapped == original: no-op (a plain click opens the editor)
    };
    let prev = app.events[idx].clone();
    app.events[idx].start = start;
    app.events[idx].end = end;
    let updated = app.events[idx].clone();
    app.persist_event_update(&updated);
    let moved = d.kind == DragKind::Body;
    push_undo_toast(
        app,
        if moved {
            "detail.event_moved"
        } else {
            "detail.event_resized"
        },
        move |app| {
            restore_event_range(app, &prev);
        },
    );
    app.status_line = gcalendar_i18n::tr(
        &app.locale,
        if moved { "grid.moved" } else { "grid.resized" },
    )
    .unwrap_or_default();
}

// ------------------------------------------------- event-card model (D2)
//
// Tempora `DayWeekGrid.svelte:744-861` card block, expressed as pure helpers
// first (unit-tested below) and painted by `draw_card`:
//
// * surface: soft tint + dark text by default, solid fill + solid text when
//   the occurrence is live (`now ∈ [start, end)`); all-day cards are solid;
// * 8 px colour dot at the left of the title row;
// * LIVE chip (9 px uppercase on `rgba(0,0,0,.22)`) when live; SOON chip
//   when the occurrence starts in strictly under 15 minutes; conflict ⚠ chip
//   when `app.conflicts` holds a `"event:<id>"` record (same signal `detail`
//   uses — there is no per-occurrence overlap flag on `Event`);
// * tentative = dashed border (`EventStatus::Tentative`);
// * declined = 56 % opacity + struck-through title (the `Event` model has
//   no self-RSVP column: the account's own attendee row in `ev.attendees`
//   is matched by the account e-mail and its Google `responseStatus` read);
// * adaptive rows: time row at card height >= 35 px, location row
//   (map-pin glyph + location) at >= 75 px, 2-line title clamp on tall cards.

/// Card surface mode (Tempora `isLive ? solid : soft`; all-day cards are
/// solid per the design copy).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardStyle {
    Soft,
    Solid,
}

/// Timed cards render soft unless the occurrence is live; all-day cards
/// (time-grid strip) always render solid.
fn card_style(is_all_day: bool, is_live: bool) -> CardStyle {
    if is_all_day || is_live {
        CardStyle::Solid
    } else {
        CardStyle::Soft
    }
}

/// SOON lead time: strictly under 15 minutes before the start (Tempora
/// `sMs - nowMs < 15 * 60_000`, start still in the future).
const CARD_SOON_MINUTES: i64 = 15;
/// Time row threshold, px of card height (Tempora `durMinutes >= 35`).
const CARD_TIME_ROW_MIN_H: f32 = 35.0;
/// Location row threshold, px of card height (Tempora `isTall`, 75 min of
/// duration at the 42 px hour token = 52.5 px; the design copy's ≥ 75 min is
/// expressed against the card height so both thresholds share one ruler).
const CARD_LOCATION_ROW_MIN_H: f32 = 75.0;
/// Declined card opacity (Tempora `opacity: 0.56`).
const CARD_DECLINED_OPACITY: f32 = 0.56;
/// The 8 px colour dot at the start of the title row (Tempora `h-2 w-2`).
const CARD_DOT_PX: f32 = 8.0;
/// LIVE chip background: Tempora `rgba(0,0,0,0.22)` → alpha 56/255.
const CARD_LIVE_CHIP: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 56);
/// Card inner padding + title line advance (px, at the 10 px mono title).
const CARD_PAD_X: f32 = 4.0;
const CARD_TITLE_LINE_H: f32 = 12.0;
const CARD_META_LINE_H: f32 = 11.0;

/// `(live, soon)` for one occurrence.
///
/// * live: `start <= now < end` (half-open, like Tempora `isLive`);
/// * soon: `0 < start - now < 15 min` (strict both ends — at exactly 15:00
///   the chip is gone, at `start == now` the event is live instead).
fn card_badges(
    start: DateTime<Utc>,
    end: DateTime<Utc>,
    now: DateTime<Utc>,
) -> (bool, bool) {
    let live = now >= start && now < end;
    let soon = start > now && (start - now) < chrono::Duration::minutes(CARD_SOON_MINUTES);
    (live, soon)
}

/// Adaptive rows by card height: `(show_time_row, show_location_row)` —
/// time row at >= 35 px, location row at >= 75 px.
fn card_rows(card_h: f32) -> (bool, bool) {
    (
        card_h >= CARD_TIME_ROW_MIN_H,
        card_h >= CARD_LOCATION_ROW_MIN_H,
    )
}

/// Title line budget: 2 lines on tall cards (location-row height), else 1.
fn card_title_lines(card_h: f32) -> usize {
    if card_h >= CARD_LOCATION_ROW_MIN_H {
        2
    } else {
        1
    }
}

/// Tentative occurrences draw a dashed border instead of the solid stroke
/// (Tempora `isTentative` → `border-style: dashed`). Driven by the event's
/// own `EventStatus::Tentative`; Confirmed (and Cancelled, which the grid
/// does not paint) stay solid.
fn card_tentative(status: EventStatus) -> bool {
    status == EventStatus::Tentative
}

/// Declined occurrences render at 56 % opacity with a struck-through title
/// (Tempora `selfRsvp === 'declined'`). Input is the self attendee's Google
/// `responseStatus` (`"declined"`, case-insensitive; `None`/other = not
/// declined).
fn card_declined(response_status: Option<&str>) -> bool {
    response_status.is_some_and(|s| s.trim().eq_ignore_ascii_case("declined"))
}

/// The account's own attendee row in `ev.attendees`: matched by the account
/// e-mail (case-insensitive, trimmed — the `Attendee` model has no `self`
/// flag and `Event` has no self-RSVP column). Returns its `response_status`.
fn self_response_status<'a>(ev: &'a Event, account_email: Option<&str>) -> Option<&'a str> {
    let email = account_email?.trim();
    if email.is_empty() {
        return None;
    }
    ev.attendees
        .iter()
        .find(|a| a.email.trim().eq_ignore_ascii_case(email))
        .and_then(|a| a.response_status.as_deref())
}

/// True when `conflicts` holds an unresolved sync conflict for this event —
/// `ConflictRecord.entity` is `"event:<id>"` (the lookup `detail()` uses).
fn event_has_conflict(
    conflicts: &[gcalendar_core::policy::ConflictRecord],
    event_id: &str,
) -> bool {
    let entity = format!("event:{event_id}");
    conflicts.iter().any(|c| c.entity == entity)
}

/// Resolved colours for one card/ chip, as `#RRGGBB` hex strings straight
/// from [`palette::derive_pair`] (D3):
///
/// * `Soft` — `soft-light|dark`: `bg` tinted surface, `fg` ≥ 7.0 contrast,
///   `border` decorative border, `accent` = the event colour anchor
///   (`solidBg`, Tempora's dot / tentative-border colour on soft cards);
/// * `Solid` — `solid-light|dark`: `bg` solid fill, `fg` its ≥ 4.6
///   foreground, `border` decorative border, `accent` = the solid fill.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CardColors {
    bg: String,
    fg: String,
    border: String,
    accent: String,
}

fn card_colors(base_hex: &str, dark: bool, style: CardStyle) -> CardColors {
    let mode = if dark { "dark" } else { "light" };
    match style {
        CardStyle::Soft => {
            let p = palette::derive_pair(base_hex, &format!("soft-{mode}"));
            CardColors { bg: p.bg, fg: p.text, border: p.border, accent: p.solid }
        }
        CardStyle::Solid => {
            let p = palette::derive_pair(base_hex, &format!("solid-{mode}"));
            let accent = p.bg.clone();
            CardColors { bg: p.bg, fg: p.text, border: p.border, accent }
        }
    }
}

/// Stroke colour hex for the card outline. Tentative cards dash in the
/// event's solid colour on soft cards (Tempora `border-color: pal.solidBg`)
/// and in the card text colour on solid cards, where the solid fill would
/// equal the background and vanish. Non-tentative cards use `border`.
fn card_border_color(colors: &CardColors, style: CardStyle, tentative: bool) -> &str {
    if tentative {
        match style {
            CardStyle::Soft => &colors.accent,
            CardStyle::Solid => &colors.fg,
        }
    } else {
        &colors.border
    }
}

/// Card-level opacity (declined = 0.56) applied to a colour by scaling its
/// alpha channel; opaque palette colours keep their RGB.
fn apply_opacity(c: Color32, opacity: f32) -> Color32 {
    let factor = opacity.clamp(0.0, 1.0);
    let a = ((c.a() as f32) * factor).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

/// 0.35.0 (P35): clip one busy interval to a day column's window — returns
/// the (start_min, end_min) minutes-from-midnight bounds clipped to the
/// visible grid window, or None when the interval misses the column/window.
/// Pure: the paint path and the tests share this math.
fn busy_block_minutes(
    busy_start: DateTime<Utc>,
    busy_end: DateTime<Utc>,
    day_start: DateTime<Utc>,
    day_end: DateTime<Utc>,
    start_min: i64,
    end_min: i64,
) -> Option<(f32, f32)> {
    let st = busy_start.max(day_start);
    let en = busy_end.min(day_end);
    if en <= st {
        return None;
    }
    // Minutes since the column's local midnight boundary (day_bounds returns
    // the tz-aware midnight instants, so the elapsed span is exact even on
    // DST-shifted days).
    let sm = (st - day_start).num_seconds() as f32 / 60.0;
    let em = (en - day_start).num_seconds() as f32 / 60.0;
    let smc = sm.max(start_min as f32);
    let emc = em.min(end_min as f32);
    if emc <= smc {
        return None;
    }
    Some((smc, emc))
}

/// Badge labels render uppercase like Tempora's `uppercase` class.
fn badge_upper(label: &str) -> String {
    label.trim().to_uppercase()
}

/// Deterministic title clamp for painted text: at most `max_lines` lines of
/// at most `max_chars` chars each. Single-line cards keep the old
/// `clip_text` behaviour; multi-line cards break at the last space inside
/// the window (falling back to a hard char break) and ellipsize the last
/// visible line when the title still overflows.
fn clamp_title_lines(text: &str, max_chars: usize, max_lines: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let max_lines = max_lines.max(1);
    let mut out: Vec<String> = Vec::with_capacity(max_lines);
    let mut rest = text.trim().to_string();
    if rest.is_empty() {
        return vec![String::new()];
    }
    for line_idx in 0..max_lines {
        if rest.is_empty() {
            break;
        }
        if rest.chars().count() <= max_chars {
            out.push(rest.clone());
            break;
        }
        if line_idx + 1 == max_lines {
            out.push(clip_text(&rest, max_chars));
            break;
        }
        let window: String = rest.chars().take(max_chars).collect();
        let break_at = window
            .rfind(' ')
            .map(|b| window[..b].chars().count())
            .filter(|&n| n > 0)
            .unwrap_or(max_chars);
        let head: String = rest.chars().take(break_at).collect();
        out.push(head.trim_end().to_string());
        rest = rest
            .chars()
            .skip(break_at)
            .collect::<String>()
            .trim_start()
            .to_string();
    }
    out
}

/// Paints a dashed rectangle outline (tentative border, D2): four dashed
/// edges inset so the stroke stays inside `rect` (Tempora `border-style:
/// dashed`; egui has no per-side border style).
fn paint_dashed_rect(
    p: &egui::Painter,
    rect: Rect,
    stroke_w: f32,
    color: Color32,
    dash: f32,
    gap: f32,
) {
    let stroke = Stroke::new(stroke_w, color);
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        p.extend(egui::Shape::dashed_line(&[a, b], stroke, dash, gap));
    }
}

/// 8 px map-pin glyph for the location row (Tempora `MapPin` icon): a round
/// head, a pointed tail and a hole in the card fill (`hole`). Painted as
/// shapes so it does not depend on an emoji font being bundled.
fn paint_map_pin(p: &egui::Painter, center: Pos2, color: Color32, hole: Color32) {
    let head = Pos2::new(center.x, center.y - 1.4);
    p.circle_filled(head, 2.6, color);
    p.add(egui::Shape::convex_polygon(
        vec![
            Pos2::new(center.x - 2.1, center.y - 0.1),
            Pos2::new(center.x + 2.1, center.y - 0.1),
            Pos2::new(center.x, center.y + 4.2),
        ],
        color,
        Stroke::NONE,
    ));
    p.circle_filled(head, 1.0, hole);
}

fn draw_card(
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    card: Rect,
    ev: &Event,
    st: &DateTime<Utc>,
    // `app.selected == ev.id` — the selected card gets the accent ring +
    // elevation (0.25.0 P3b); the caller paints it last (see the card sort
    // in `time_grid`), the egui stand-in for the design copy's z-index bump.
    selected: bool,
    id: egui::Id,
) -> () {
    let now = app.clock.now();
    // Occurrence end: recurring instances keep the master's duration.
    let occ_end = *st + ev.end.signed_duration_since(ev.start);
    let (is_live, is_soon) = card_badges(*st, occ_end, now);
    let style = card_style(ev.all_day, is_live);
    let fill = palette_color_for(app, ev.color_id, t);
    let colors = card_colors(&color32_to_hex(fill), app.dark, style);
    let account_email = app
        .accounts
        .iter()
        .find(|a| a.id == ev.account_id)
        .map(|a| a.account_email.as_str());
    let declined = card_declined(self_response_status(ev, account_email));
    let tentative = card_tentative(ev.status);
    let conflict = event_has_conflict(&app.conflicts, &ev.id);

    // Declined cards render the whole card at 56 % opacity (D2).
    let opacity = if declined { CARD_DECLINED_OPACITY } else { 1.0 };
    let bg = apply_opacity(hex_color(&colors.bg, t.surface), opacity);
    let fg = apply_opacity(hex_color(&colors.fg, t.text), opacity);
    let meta = apply_opacity(hex_color(&colors.fg, t.text), opacity * 0.9);
    // Dot = the event colour anchor on soft cards, the solid text colour on
    // solid cards (Tempora `isLive ? pal.solidText : pal.solidBg`).
    let dot_c = apply_opacity(
        match style {
            CardStyle::Soft => hex_color(&colors.accent, fill),
            CardStyle::Solid => hex_color(&colors.fg, t.text),
        },
        opacity,
    );
    let border_c = apply_opacity(
        hex_color(card_border_color(&colors, style, tentative), t.border),
        opacity,
    );

    let pad_y = if card.height() < 20.0 { 1.0 } else { 3.0 };
    let title_y = card.top() + pad_y;
    let title_x = card.left() + CARD_PAD_X + CARD_DOT_PX + 3.0;
    // Monospace title: the software rasterizer samples the proportional atlas
    // unreliably, and tabular figures suit a time grid anyway.
    let title_font = FontId::monospace(10.0);

    let p = ui.painter();
    // P3b: the selected card gets the `shadow_md` elevation layer first
    // (gm3_frame's layer: offset [0,4], blur 12) so it reads as lifted off
    // the grid; the card itself paints last in the loop, ring and shadow
    // included, above every neighbour.
    if selected {
        p.add(
            egui::epaint::Shadow {
                color: t.shadow_md,
                offset: [0, 4],
                blur: 12,
                spread: 0,
            }
            .as_shape(card, 8.0),
        );
    }
    // P3a: 8 px corner radius (ref DayWeekGrid.svelte:778 rounded-[8px];
    // the draft-slot ghosts in `time_grid` use the same radius).
    p.rect_filled(card, 8.0, bg);
    if tentative {
        // Inset by half the stroke so the dashed outline stays inside `card`
        // (same footprint as the solid `StrokeKind::Inside` stroke).
        paint_dashed_rect(p, card.shrink(0.5), 1.0, border_c, 8.0, 2.5);
    } else {
        p.rect_stroke(
            card,
            8.0,
            Stroke::new(1.0_f32, border_c),
            egui::StrokeKind::Inside,
        );
    }
    // P3b: selected card = 2 px accent ring hugging the card edge (the
    // reference design system's `box-shadow: 0 0 0 2px accent` on the active
    // card). `StrokeKind::Outside` keeps the ring outside the card rect, so
    // the fill and border stay untouched.
    if selected {
        p.rect_stroke(
            card,
            8.0,
            Stroke::new(2.0_f32, t.accent),
            egui::StrokeKind::Outside,
        );
    }

    // ---- title-row chips, right-aligned: [⚠ conflict][LIVE | SOON] --------
    // LIVE: uppercase `card.live` on rgba(0,0,0,.22), text inherits the card
    // foreground (solid text). SOON: uppercase `card.soon` on the warning
    // triad. Conflict: ⚠ on the warning triad.
    let mut specs: Vec<(String, Color32, Color32)> = Vec::new();
    if is_live {
        let label = gcalendar_i18n::tr(&app.locale, "card.live").unwrap_or_default();
        specs.push((
            badge_upper(&label),
            apply_opacity(CARD_LIVE_CHIP, opacity),
            fg,
        ));
    } else if is_soon {
        let label = gcalendar_i18n::tr(&app.locale, "card.soon").unwrap_or_default();
        specs.push((
            badge_upper(&label),
            apply_opacity(t.warning_bg, opacity),
            apply_opacity(t.warning, opacity),
        ));
    }
    if conflict {
        specs.push((
            "⚠".to_string(),
            apply_opacity(t.warning_bg, opacity),
            apply_opacity(t.warning, opacity),
        ));
    }
    let chip_pad = 2.0;
    let chip_gap = 2.0;
    let chip_font = FontId::proportional(9.0);
    let chip_drop_px = CARD_DOT_PX + 6.0;
    let mut cursor = card.right() - CARD_PAD_X;
    let mut chips: Vec<(Rect, std::sync::Arc<egui::Galley>, Color32, Color32)> = Vec::new();
    for (text, chip_bg, chip_fg) in specs {
        let g = p.layout_no_wrap(text, chip_font.clone(), chip_fg);
        let w = (g.size().x + chip_pad * 2.0).ceil();
        let h = g.size().y.max(11.0);
        if cursor - w < card.left() + chip_drop_px {
            break; // no room left: drop the chip instead of painting over the title
        }
        let y = title_y + (CARD_TITLE_LINE_H - h) / 2.0;
        let r = Rect::from_min_size(Pos2::new(cursor - w, y), Vec2::new(w, h));
        chips.push((r, g, chip_bg, chip_fg));
        cursor -= w + chip_gap;
    }
    for (r, g, chip_bg, chip_fg) in &chips {
        p.rect_filled(*r, 2.0, *chip_bg);
        p.galley(Pos2::new(r.left() + chip_pad, r.top()), g.clone(), *chip_fg);
    }

    // ---- 8 px colour dot + title (1 line, or 2 clamped lines when tall) ---
    p.circle_filled(
        Pos2::new(
            card.left() + CARD_PAD_X + CARD_DOT_PX / 2.0,
            title_y + CARD_TITLE_LINE_H / 2.0,
        ),
        CARD_DOT_PX / 2.0,
        dot_c,
    );
    let reserved: f32 = chips.iter().map(|(r, ..)| r.width() + chip_gap).sum();
    let avail_w = (card.right() - CARD_PAD_X - reserved - title_x).max(6.0);
    let max_chars = ((avail_w / 6.0).floor().max(1.0)) as usize;
    let lines = card_title_lines(card.height());
    let title_lines = clamp_title_lines(&ev.summary, max_chars, lines);
    let mut row_y = title_y;
    for line in &title_lines {
        let rect = p.text(
            Pos2::new(title_x, row_y),
            egui::Align2::LEFT_TOP,
            line.as_str(),
            title_font.clone(),
            fg,
        );
        if declined {
            // Declined: line-through across the painted title galley.
            let sy = rect.center().y;
            p.line(
                vec![Pos2::new(rect.left(), sy), Pos2::new(rect.right(), sy)],
                Stroke::new(1.0_f32, fg),
            );
        }
        row_y += CARD_TITLE_LINE_H;
    }

    // ---- adaptive meta rows: time >= 35 px, location >= 75 px -------------
    let (show_time, show_location) = card_rows(card.height());
    if show_time {
        let range = format!("{} – {}", app.hm(st), app.hm(&occ_end));
        let avail = (card.width() - 2.0 * CARD_PAD_X).max(0.0);
        let max_meta_chars = ((avail / 5.7).floor().max(3.0)) as usize;
        p.text(
            Pos2::new(card.left() + CARD_PAD_X, row_y),
            egui::Align2::LEFT_TOP,
            clip_text(&range, max_meta_chars),
            FontId::monospace(9.5),
            meta,
        );
        row_y += CARD_META_LINE_H;
    }
    if show_location {
        if let Some(loc) = ev.location.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            let pin_w = 7.0;
            let avail = (card.width() - 2.0 * CARD_PAD_X - pin_w - 2.0).max(0.0);
            let max_loc_chars = ((avail / 5.5).floor().max(3.0)) as usize;
            paint_map_pin(
                p,
                Pos2::new(card.left() + CARD_PAD_X + 3.5, row_y + 5.0),
                meta,
                bg,
            );
            p.text(
                Pos2::new(card.left() + CARD_PAD_X + pin_w + 2.0, row_y),
                egui::Align2::LEFT_TOP,
                clip_text(loc, max_loc_chars),
                FontId::proportional(9.5),
                meta,
            );
        }
    }

    let resp = ui.interact(card, id, Sense::click());
    // Bottom-edge hover hint (task B11): the `grid::RESIZE_EDGE_PX` band
    // resizes the end. Recurring cards refuse the drag, so they never promise
    // it; egui's built-in hover cursor — no new cursor infrastructure.
    let on_resize_band = !ev.is_recurring()
        && ui
            .ctx()
            .input(|i| i.pointer.hover_pos())
            .is_some_and(|pos| {
                card.contains(pos) && pos.y >= card.bottom() - gcalendar_core::grid::RESIZE_EDGE_PX
            });
    let resp = if on_resize_band {
        resp.on_hover_cursor(egui::CursorIcon::ResizeVertical)
    } else {
        resp
    };
    if resp.clicked() {
        app.selected = Some(ev.id.clone());
        app.selected_occurrence = Some(*st);
        app.editor_open = true;
    }
    // 0.31.0 (P28): right-click → the event context menu (Edit / Delete).
    // A secondary click never starts a drag — the drag-to-reschedule
    // contract latches on the primary button only (the press block in
    // `time_grid` reads `button_pressed(Primary)`).
    if resp.secondary_clicked() {
        let anchor = resp.interact_pointer_pos().unwrap_or_else(|| card.center());
        app.event_menu = Some((ev.id.clone(), anchor));
    }
    // 0.28.0 (P17): hover-preview dwell tracking. A resting pointer starts
    // (or continues) the dwell timer; a press, an active grid drag, or the
    // pointer leaving the card (checked in `event_hover_preview`) clears it.
    let primary_down = ui.ctx().input(|i| i.pointer.primary_down());
    let dragging = app.grid_card_drag.is_some() || app.grid_drag.is_some();
    if resp.hovered() && !primary_down && !dragging {
        let ev_id = ev.id.clone();
        match &app.hover_preview {
            Some(pv) if pv.event_id == ev_id && pv.anchor_rect == card => {}
            _ => {
                app.hover_preview = Some(HoverPreview {
                    event_id: ev_id,
                    anchor_rect: card,
                    since: std::time::Instant::now(),
                    visible_since: None,
                });
            }
        }
    }
}

fn short_weekday(tag: &str, d: &NaiveDate) -> String {
    gcalendar_i18n::weekday_name(tag, d).to_string()
}

// ------------------------------------------------------------------- month

/// Maximum visible chips per month cell before "+N more" appears.
const MONTH_CHIP_CAP: usize = 3;
/// Chip height in pixels (≈ h-20px).
const MONTH_CHIP_H: f32 = 20.0;
/// Day number button diameter (h-6 min-w-6 rounded-full ≈ 24px).
const MONTH_DAY_BTN_SIZE: f32 = 24.0;
/// Overflow popover max height (max-h-56 ≈ 224px).
const MONTH_POPOVER_MAX_H: f32 = 224.0;

fn month_view(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    let first = first_of_month(app.anchor);
    let lead = first.weekday().num_days_from_monday() as i64;
    let dim = days_in_month(first) as i64;
    let cells = ((lead + dim + 6) / 7) * 7;
    let base = first - chrono::Duration::days(lead);
    let tz = app.display_tz.clone();
    let (from, _) = gcalendar_core::policy::day_bounds(tz.as_deref(), base);
    let (_, to) =
        gcalendar_core::policy::day_bounds(tz.as_deref(), base + chrono::Duration::days(cells));
    let occ = app.occurrences(from, to);
    let mut occ_map: std::collections::HashMap<NaiveDate, Vec<(Event, DateTime<Utc>)>> =
        std::collections::HashMap::new();
    for (e, st) in occ {
        occ_map
            .entry(gcalendar_core::policy::local_date(tz.as_deref(), &st))
            .or_default()
            .push((e, st));
    }
    let today = gcalendar_core::policy::local_date(tz.as_deref(), &Utc::now());

    // Seven equal columns that fit the panel at the default window and at the
    // 900 px minimum (7×40 + 6×4 = 304 px, still inside the narrowest central
    // area); long titles are ellipsized instead of widening a column.
    let spacing = 4.0;
    let col_w = (((ui.available_width() - spacing * 6.0) / 7.0).floor() - 1.0).max(40.0);

    egui::Grid::new("month")
        .num_columns(7)
        .spacing(Vec2::new(spacing, spacing))
        .min_col_width(col_w)
        .max_col_width(col_w)
        .show(ui, |ui| {
            // Weekday header row
            for i in 0..7i64 {
                let d = base + chrono::Duration::days(i);
                ui.add(egui::Label::new(txt(short_weekday(&app.locale, &d), 10.0, t.muted)).truncate());
            }
            ui.end_row();

            // Day cells
            for i in 0..cells {
                let d = base + chrono::Duration::days(i);
                let in_month = d.month() == first.month();
                let is_today = d == today;
                let is_first_of_month = d.day() == 1;
                let items = occ_map.get(&d).cloned().unwrap_or_default();

                // Cell frame: out-of-month gets surface bg, in-month gets canvas/hover
                let cell_fill = if !in_month {
                    t.surface
                } else if is_today {
                    t.hover
                } else {
                    t.canvas
                };
                let frame = Frame::NONE
                    .fill(cell_fill)
                    .stroke(Stroke::new(1.0_f32, t.grid))
                    .inner_margin(4.0)
                    .corner_radius(4.0);

                let _cell_id = ui.scope_id().with(("month_cell", i));
                let cell_rect = frame.show(ui, |ui| {
                    ui.set_min_width(col_w - 8.0);
                    ui.set_max_width(col_w - 8.0);
                    ui.set_min_height(80.0);

                    // Day number button (top-left, circular)
                    let _day_btn_rect = {
                        let btn_size = MONTH_DAY_BTN_SIZE;
                        let btn_rect = Rect::from_min_size(
                            ui.cursor().min,
                            Vec2::new(btn_size, btn_size),
                        );
                        let _btn_id = ui.make_persistent_id(("month_day_btn", i));
                        let is_today_circle = is_today && in_month;

                        let btn_fill = if is_today_circle { t.accent } else { Color32::TRANSPARENT };
                        let btn_text_color = if is_today_circle { t.on_accent } else if in_month { t.text } else { t.muted };

                        // 1st of month shows "1 Dec" style (agenda badge grammar),
                        // otherwise just the day number
                        let day_label = agenda_badge_text(&app.locale, d);

                        let resp = ui
                            .allocate_rect(btn_rect, Sense::click())
                            .on_hover_text(day_label.clone());
                        let painter = ui.painter();

                        // Paint circular background
                        if is_today_circle {
                            painter.circle_filled(btn_rect.center(), btn_size / 2.0, btn_fill);
                        } else if resp.hovered() {
                            painter.circle_filled(btn_rect.center(), btn_size / 2.0, t.hover);
                        }

                        // Paint day text centered
                        let font_size = if is_first_of_month { 9.0 } else { 11.0 };
                        painter.text(
                            btn_rect.center(),
                            egui::Align2::CENTER_CENTER,
                            day_label,
                            FontId::monospace(font_size),
                            btn_text_color,
                        );

                        // Click on day number -> jump to Day view
                        if resp.clicked() {
                            app.anchor = d;
                            app.view = ViewMode::Day;
                        }

                        // Advance cursor past the day button
                        ui.advance_cursor_after_rect(btn_rect);
                        btn_rect
                    };

                    ui.add_space(2.0);

                    // Event chips
                    let visible_chips = items.iter().take(MONTH_CHIP_CAP).collect::<Vec<_>>();
                    let overflow_count = items.len().saturating_sub(MONTH_CHIP_CAP);

                    for (e, st) in &visible_chips {
                        draw_month_chip(ui, app, t, e, st);
                    }

                    // "+N more" button
                    if overflow_count > 0 {
                        let _more_id = ui.make_persistent_id(("month_more", i));
                        let more_tpl = gcalendar_i18n::tr(&app.locale, "common.more_count")
                            .unwrap_or_else(|| "+{} more".to_string());
                        let more_text = gcalendar_i18n::fmt_msg(
                            &more_tpl,
                            &[&overflow_count.to_string()],
                        );
                        let more_hover = more_text.clone();
                        let resp = ui.add_sized(
                            [ui.available_width(), MONTH_CHIP_H],
                            egui::Button::new(txt(more_text, 10.0, t.accent))
                                .frame(false)
                                .min_size(Vec2::ZERO)
                                .wrap_mode(egui::TextWrapMode::Truncate),
                        ).on_hover_cursor(egui::CursorIcon::PointingHand)
                         .on_hover_text(more_hover);

                        if resp.clicked() {
                            // Toggle popover: if already open for this date, close; else open
                            if app.month_overflow == Some(d) {
                                app.month_overflow = None;
                            } else {
                                app.month_overflow = Some(d);
                            }
                        }
                    }
                }).response.rect;

                // Close popover if clicking this cell's background (different from the open popover's date)
                let frame_resp = ui.interact(cell_rect, ui.make_persistent_id(("month_cell_bg", i)), Sense::click());
                if frame_resp.clicked() && app.month_overflow != Some(d) {
                    app.month_overflow = None;
                }

                // Empty cell background click -> quick-create at 09:00
                // This fires when clicking the cell background (not day button, chips, or +N more)
                if frame_resp.clicked() && app.month_overflow != Some(d) {
                    // Create a timed event at 09:00 on this date
                    let day_start = gcalendar_core::policy::local_naive(app.display_tz.as_deref(), &Utc::now())
                        .date()
                        .and_hms_opt(9, 0, 0)
                        .unwrap();
                    // Convert to UTC in display timezone
                    let tz = app.display_tz.as_deref();
                    let start_utc = naive_to_utc(day_start, tz);
                    let end_utc = start_utc + chrono::Duration::hours(1);

                    app.quickadd_mode = QuickAddMode::TimeRange;
                    app.quickadd_prefill = Some((start_utc, end_utc, false));
                    app.quickadd_text.clear();
                    app.quickadd_open = true;
                    app.month_overflow = None; // Close any open popover
                }

                if (i + 1) % 7 == 0 {
                    ui.end_row();
                }
            }
        });

    // Render overflow popover if open
    if let Some(popover_date) = app.month_overflow {
        // Find the cell rect for anchoring (we need to track it)
        // For simplicity, we'll render the popover at the cell's screen position
        // using an egui::Area. We need to know the cell's rect.
        // Since we can't easily get it after the grid, we'll use a different approach:
        // store the cell rect during rendering, or use the cursor position.
        // Let's use egui::Area with a fixed anchor near the cell.
        render_month_overflow_popover(ui.ctx(), app, t, popover_date, &occ_map);
    }
}

/// Draw a single month-view event chip (~20px tall).
fn draw_month_chip(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, ev: &Event, st: &DateTime<Utc>) {
    let fill = palette_color_for(app, ev.color_id, t);
    let hex = color32_to_hex(fill);
    let ctx_mode = if app.dark { "soft-dark" } else { "soft-light" };
    let solid_ctx = if app.dark { "solid-dark" } else { "solid-light" };

    let pair = if ev.all_day {
        palette::derive_pair(&hex, solid_ctx)
    } else {
        palette::derive_pair(&hex, ctx_mode)
    };

    let chip_bg = hex_color(&pair.bg, t.surface);
    let chip_text = hex_color(&pair.text, t.text);
    let chip_solid = hex_color(&pair.solid, fill);

    let available_w = ui.available_width().max(60.0);
    let chip_rect = ui.allocate_exact_size(Vec2::new(available_w, MONTH_CHIP_H), Sense::click()).0;

    let p = ui.painter();
    p.rect_filled(chip_rect, 4.0, chip_bg);
    if ev.all_day {
        // All-day: solid border using the solid color
        p.rect_stroke(chip_rect, 4.0, Stroke::new(1.0, chip_solid), egui::StrokeKind::Inside);
    }

    // Layout: [8px dot for timed] [time for timed] [title] [Video icon] [Repeat icon]
    let mut x = chip_rect.left() + 4.0;
    let y_center = chip_rect.center().y;

    if !ev.all_day {
        // 8px color dot
        let dot_r = 4.0;
        p.circle_filled(Pos2::new(x + dot_r, y_center), dot_r, chip_solid);
        x += dot_r * 2.0 + 4.0;

        // Start time
        let time_str = app.hm(st);
        let time_galley = p.layout_no_wrap(time_str, FontId::monospace(9.0), chip_text);
        p.galley(Pos2::new(x, y_center - time_galley.size().y / 2.0), time_galley.clone(), chip_text);
        x += time_galley.size().x + 4.0;
    }

    // Title (truncated)
    let title = &ev.summary;
    let max_title_w = (chip_rect.right() - x - 8.0).max(20.0); // reserve space for icons
    let title_galley = p.layout(
        title.clone(),
        FontId::proportional(10.0),
        chip_text,
        max_title_w,
    );
    let title_text = if title_galley.size().x > max_title_w {
        // Truncate with ellipsis
        let ellipsis = "…".to_string();
        let ellipsis_w = p.layout_no_wrap(ellipsis.clone(), FontId::proportional(10.0), chip_text).size().x;
        let avail = max_title_w - ellipsis_w;
        let mut truncated = String::new();
        for ch in title.chars() {
            let test = format!("{}{}", truncated, ch);
            let test_w = p.layout_no_wrap(test, FontId::proportional(10.0), chip_text).size().x;
            if test_w > avail {
                break;
            }
            truncated.push(ch);
        }
        format!("{}{}", truncated, ellipsis)
    } else {
        title.clone()
    };
    let final_galley = p.layout_no_wrap(title_text, FontId::proportional(10.0), chip_text);
    p.galley(Pos2::new(x, y_center - final_galley.size().y / 2.0), final_galley.clone(), chip_text);
    x += final_galley.size().x + 4.0;

    // Trailing icons: Video (conferences) and Repeat (recurring)
    let icon_size = 12.0;
    if !ev.conferences.is_empty() {
        // Video icon (simple rectangle with triangle - using text as placeholder)
        let video_galley = p.layout_no_wrap("▶".to_string(), FontId::proportional(icon_size), chip_text);
        p.galley(Pos2::new(x, y_center - video_galley.size().y / 2.0), video_galley.clone(), chip_text);
        x += video_galley.size().x + 2.0;
    }
    if ev.is_recurring() {
        let repeat_galley = p.layout_no_wrap("⟳".to_string(), FontId::proportional(icon_size), chip_text);
        p.galley(Pos2::new(x, y_center - repeat_galley.size().y / 2.0), repeat_galley.clone(), chip_text);
        // x += repeat_galley.size().x + 2.0;
    }

    let resp = ui
        .interact(chip_rect, ui.make_persistent_id(("month_chip", ev.id.as_str())), Sense::click())
        .on_hover_text(ev.summary.clone());
    if resp.clicked() {
        app.selected = Some(ev.id.clone());
        app.selected_occurrence = Some(*st);
        app.editor_open = true;
        app.month_overflow = None; // Close popover on event click
    }
}

/// Render the anchored overflow popover for a month cell.
fn render_month_overflow_popover(
    ctx: &egui::Context,
    app: &mut GCalendarApp,
    t: &Tokens,
    date: NaiveDate,
    occ_map: &std::collections::HashMap<NaiveDate, Vec<(Event, DateTime<Utc>)>>,
) {
    let items = occ_map.get(&date).cloned().unwrap_or_default();
    if items.is_empty() {
        app.month_overflow = None;
        return;
    }

    // Header: "D Mon" + close button
    let header = format!(
        "{} {}",
        date.day(),
        gcalendar_i18n::weekday_name(&app.locale, &date)
    );

    // Use egui::Area anchored to the cursor position as a reasonable approximation
    // (the "+N more" button was just clicked, so cursor is near it)
    let cursor_pos = ctx.input(|i| i.pointer.latest_pos()).unwrap_or(Pos2::new(400.0, 300.0));

    egui::Area::new(egui::Id::unique("month_overflow_popover"))
        .order(egui::Order::Foreground)
        .fixed_pos(cursor_pos)
        .show(ctx, |ui| {
            let frame = egui::Frame::popup(&ctx.style_of(egui::Theme::Dark))
                .fill(t.surface)
                .stroke(Stroke::new(1.0, t.border))
                .shadow(egui::epaint::Shadow {
                    color: t.shadow_md,
                    offset: [0, 4],
                    blur: 12,
                    spread: 0,
                })
                .inner_margin(8.0)
                .corner_radius(egui::CornerRadius::same(12));

            frame.show(ui, |ui| {
                ui.set_max_height(MONTH_POPOVER_MAX_H);
                ui.set_min_width(240.0);

                // Header row
                ui.horizontal(|ui| {
                    ui.label(strong(header, 12.0, t.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .small_button("✕")
                            .on_hover_text(
                                gcalendar_i18n::tr(&app.locale, "popover.close").unwrap_or_default(),
                            )
                            .clicked()
                        {
                            app.month_overflow = None;
                        }
                    });
                });
                ui.add_space(4.0);

                // Scrollable event list
                egui::ScrollArea::vertical()
                    .max_height(MONTH_POPOVER_MAX_H - 60.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (ev, st) in &items {
                            ui.horizontal(|ui| {
                                let fill = palette_color_for(app, ev.color_id, t);
                                let hex = color32_to_hex(fill);
                                let ctx_mode = if app.dark { "soft-dark" } else { "soft-light" };
                                let pair = palette::derive_pair(&hex, ctx_mode);
                                let dot_color = hex_color(&pair.solid, fill);

                                // Color dot (8px)
                                let dot_rect = ui.allocate_exact_size(Vec2::new(8.0, 8.0), Sense::hover()).0;
                                ui.painter().circle_filled(dot_rect.center(), 4.0, dot_color);

                                // Time for timed events
                                if !ev.all_day {
                                    ui.label(txt(app.hm(st), 11.0, t.text2));
                                } else {
                                    ui.add_space(40.0); // align with timed events
                                }

                                // Title
                                let title_resp = ui.add(
                                    egui::Label::new(txt(ev.summary.clone(), 11.0, t.text))
                                        .truncate()
                                        .sense(Sense::click()),
                                );
                                if title_resp.clicked() {
                                    app.selected = Some(ev.id.clone());
                                    app.selected_occurrence = Some(*st);
                                    app.editor_open = true;
                                    app.month_overflow = None;
                                }

                                // Trailing icons
                                if !ev.conferences.is_empty() {
                                    ui.label(txt("▶", 12.0, t.muted));
                                }
                                if ev.is_recurring() {
                                    ui.label(txt("⟳", 12.0, t.muted));
                                }
                            });
                            ui.add_space(2.0);
                        }
                    });
            });
        });
}

/// Helper to close the month overflow popover (called on view change, Esc, etc.)
pub fn close_month_overflow(app: &mut GCalendarApp) {
    app.month_overflow = None;
}

fn days_in_month(d: NaiveDate) -> u32 {
    let (y, m) = (d.year(), d.month());
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

// ------------------------------------------------------------------ agenda

/// N27: switch the agenda scope (21-day window / All ±5y), persisting the
/// choice to the `agenda_scope` settings row (the `setting`/`set_setting`
/// pattern, like `shortcut:global`/`sync_policy`). The write is read back at
/// the next startup (`GCalendarApp::new`); the in-memory change is instant.
pub fn set_agenda_scope(app: &mut GCalendarApp, scope: AgendaScope) {
    app.agenda_scope = scope;
    if let Some(d) = app.db.as_ref() {
        let _ = d.set_setting("agenda_scope", scope.key());
    }
}

/// D11: toggle the tasks right rail and persist the choice to the
/// `tasks_rail_open` settings row (the same `setting`/`set_setting` pattern as
/// `density` / `agenda_scope`). The write is read back at the next startup
/// (`GCalendarApp::new`); the in-memory change is instant. Replaces the old
/// in-memory-only `tasks_open` flag of the left-sidebar tasks section.
fn set_tasks_rail_open(app: &mut GCalendarApp, open: bool) {
    app.tasks_rail_open = open;
    if let Some(d) = app.db.as_ref() {
        let _ = d.set_setting("tasks_rail_open", if open { "1" } else { "0" });
    }
}

/// N27: the agenda date window for a scope, as inclusive `(first, last)`
/// calendar days. `TwentyOneDays` = the existing `agenda_days` window
/// (anchor .. anchor + days − 1); `All` = anchor ± 5 years (the design copy
/// pins ±5y, keeping the anchor's month/day and falling back to the anchor
/// itself when the date is not valid in the shifted year, e.g. Feb 29). Pure
/// so the window math is unit-testable.
pub fn agenda_scope_span(
    anchor: NaiveDate,
    days: i64,
    scope: AgendaScope,
) -> (NaiveDate, NaiveDate) {
    match scope {
        AgendaScope::TwentyOneDays => (
            anchor,
            anchor + chrono::Duration::days((days - 1).max(0)),
        ),
        AgendaScope::All => {
            let first =
                NaiveDate::from_ymd_opt(anchor.year() - 5, anchor.month(), anchor.day())
                    .unwrap_or(anchor);
            let last =
                NaiveDate::from_ymd_opt(anchor.year() + 5, anchor.month(), anchor.day())
                    .unwrap_or(anchor);
            (first, last)
        }
    }
}

/// N27/N35: the agenda renders its empty-state card when the active scope
/// window holds no event occurrences. Pure predicate so the empty detection
/// is unit-testable.
pub fn agenda_has_no_events(occurrences: &[(Event, DateTime<Utc>)]) -> bool {
    occurrences.is_empty()
}

/// D27: the day/week grid's empty-state message key — the single-column day
/// view gets the friendly "free today" line, the week view the generic
/// "no events" (`common.no_events`, the namespaced twin of the top-level
/// `no_events` — same pattern as `pill.no_events`). Pure so the choice is
/// unit-testable (same pattern as `agenda_has_no_events`).
pub fn grid_empty_message_key(day_count: usize) -> &'static str {
    if day_count <= 1 {
        "common.free_today"
    } else {
        "common.no_events"
    }
}

/// N35: the centered empty-state card (text + CTA): a rounded surface card,
/// centered, with a localized title, an optional one-line hint and an
/// optional "Open Quick Add" CTA (the existing `quickadd_open` trigger).
/// Used by the agenda (events empty under the active scope) and the tasks
/// list (kept minimal: title + CTA, no hint).
fn empty_state_card(
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    title: String,
    hint: Option<String>,
    with_cta: bool,
) {
    let cta_label = gcalendar_i18n::tr(&app.locale, "agenda.open_quick_add").unwrap_or_default();
    ui.add_space(10.0);
    let frame = egui::Frame::default()
        .fill(t.surface)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(12.0)
        .inner_margin(20.0);
    // Outer `vertical_centered` centers the card in the view; the inner one
    // (inside the frame) centers the content in the card.
    ui.vertical_centered(|ui| {
        frame.show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(strong(title, 15.0, t.text));
                if let Some(h) = hint {
                    ui.label(txt(h, 12.0, t.muted));
                }
                if with_cta {
                    let btn = egui::Button::new(txt(cta_label, 12.0, t.on_accent_container))
                        .fill(t.accent_container)
                        .min_size(egui::vec2(0.0, 32.0));
                    if ui.add(btn).clicked() {
                        app.quickadd_open = true;
                    }
                }
            });
        });
    });
    ui.add_space(10.0);
}

/// D13: transient animation state for the agenda scope pill, kept in egui
/// memory (never persisted, no schema change): when the scope switches, the
/// `accent_container` pill slides from the old segment to the new one over
/// `Tokens::view_ms`.
#[derive(Clone)]
struct AgendaSegAnim {
    /// When the slide started.
    at: std::time::Instant,
    /// Segment index the pill slides *from* (0 = 21d, 1 = All).
    from: usize,
}

/// D13: scope → segment index mapping (0 = 21d, 1 = All) used by the
/// segmented control's sliding pill. Pure.
fn agenda_scope_seg_index(scope: AgendaScope) -> usize {
    match scope {
        AgendaScope::TwentyOneDays => 0,
        AgendaScope::All => 1,
    }
}

/// D13: agenda scope segmented control — a GM3 pill shell (rounded container,
/// 1 px border, 2 px inner pad) with an `accent_container` pill behind the
/// active option, mirroring the Svelte mirror's `.seg`/`.seg-active` sliding
/// indicator (src/Popover.svelte:2060-2119). The pill slides across segments
/// over `Tokens::view_ms` (160 ms) with the settings-drawer ease-out-cubic +
/// `request_repaint_after(16 ms)` pattern. Clicks route through
/// [`set_agenda_scope`] unchanged: persistence and the N27 tests are intact.
fn agenda_scope_seg(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    let ctx = ui.ctx().clone();
    const KEYS: [&str; 2] = ["agenda.scope_21d", "agenda.scope_all"];
    let font = FontId::proportional(11.0);
    let labels: [String; 2] = [
        gcalendar_i18n::tr(&app.locale, KEYS[0]).unwrap_or_default(),
        gcalendar_i18n::tr(&app.locale, KEYS[1]).unwrap_or_default(),
    ];
    // Equal-width segments sized to the wider label (the Svelte grid uses
    // equal columns), so the pill only ever translates horizontally.
    let p = ui.painter();
    let g0 = p.layout_no_wrap(labels[0].clone(), font.clone(), Color32::WHITE);
    let g1 = p.layout_no_wrap(labels[1].clone(), font.clone(), Color32::WHITE);
    let pad_x = 12.0;
    let seg_w = g0.size().x.max(g1.size().x) + pad_x * 2.0;
    let seg_h = g0.size().y.max(g1.size().y) + 8.0;

    let old_idx = agenda_scope_seg_index(app.agenda_scope);
    // Shell: rounded container (Svelte `.seg`: 2 px pad, 1 px border, fully
    // rounded; `surface` stands in for the missing bg-elevated token, the
    // same substitution the settings drawer makes).
    let frame = egui::Frame::default()
        .fill(t.surface)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(999.0)
        .inner_margin(egui::Margin::same(2));
    frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // Two transparent click cells; the pill + labels are painted
            // manually so the pill can sit *behind* the text while sliding.
            let (rect0, resp0) =
                ui.allocate_at_least(Vec2::new(seg_w, seg_h), egui::Sense::click());
            let (rect1, resp1) =
                ui.allocate_at_least(Vec2::new(seg_w, seg_h), egui::Sense::click());
            // Clicks: keep `set_agenda_scope` as the handler (persistence);
            // clicking the active segment is a no-op (N27 behaviour).
            // (`on_hover_cursor` consumes the response, so chain it.)
            let clicked0 = resp0
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(gcalendar_i18n::tr(&app.locale, "agenda.scope_21d").unwrap_or_default())
                .clicked();
            let clicked1 = resp1
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(gcalendar_i18n::tr(&app.locale, "agenda.scope_all").unwrap_or_default())
                .clicked();
            if clicked0 && old_idx != 0 {
                set_agenda_scope(app, AgendaScope::TwentyOneDays);
            }
            if clicked1 && old_idx != 1 {
                set_agenda_scope(app, AgendaScope::All);
            }
            let anim_id = egui::Id::new("agenda_scope_seg_anim");
            if agenda_scope_seg_index(app.agenda_scope) != old_idx {
                ctx.data_mut(|d| {
                    d.insert_temp(
                        anim_id,
                        AgendaSegAnim {
                            at: std::time::Instant::now(),
                            from: old_idx,
                        },
                    );
                });
            }
            let new_idx = agenda_scope_seg_index(app.agenda_scope);
            let anim: Option<AgendaSegAnim> = ctx.data(|d| d.get_temp(anim_id));
            let view_ms = motion_durations(t, app.animation)[MOTION_IDX_VIEW];
            let (raw, from_idx) = anim
                .map(|a| {
                    (
                        anim_progress(a.at.elapsed().as_millis() as f32, view_ms),
                        a.from,
                    )
                })
                .unwrap_or((1.0, new_idx));
            let eased = settings_ease(raw);
            let from_rect = if from_idx == 0 { rect0 } else { rect1 };
            let to_rect = if new_idx == 0 { rect0 } else { rect1 };
            let x = from_rect.left() + (to_rect.left() - from_rect.left()) * eased;
            let pill = Rect::from_min_size(Pos2::new(x, to_rect.top()), Vec2::new(seg_w, seg_h));
            let p = ui.painter();
            // Pill first, labels after → the labels paint on top of the pill.
            p.rect_filled(pill, 999.0, t.accent_container);
            for (i, rect) in [(0usize, rect0), (1usize, rect1)] {
                let fg = if i == new_idx {
                    t.on_accent_container
                } else {
                    t.text2
                };
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    labels[i].clone(),
                    font.clone(),
                    fg,
                );
            }
            if raw < 1.0 {
                ctx.request_repaint_after(std::time::Duration::from_millis(16));
            }
        });
    });
}

fn agenda_view(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    let (from, to) = range(app);
    let occ = app.occurrences(from, to);
    // Obsidian Phase 1: merge the vault events into the same list. The window
    // is the agenda's local-date span; vault rows are read-only (no click →
    // editor) and carry the "vault" source badge. `from_d`/`to_d` are Copy,
    // so the scroll closure below can reuse them without borrowing `app`.
    let tz = app.display_tz.as_deref();
    let from_d = gcalendar_core::policy::local_date(tz, &from);
    let to_d = gcalendar_core::policy::local_date(tz, &to);
    let vault_events: Vec<gcalendar_obsidian::VaultEvent> = if app.obsidian_enabled {
        app.vault
            .as_ref()
            .map(|s| {
                gcalendar_obsidian::events_in_window(&s.events, from_d, to_d)
                    .into_iter()
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut rows: Vec<AgendaRow> = occ
        .iter()
        .cloned()
        .map(|(ev, st)| AgendaRow::Google(ev, st))
        .collect();
    rows.extend(vault_events.iter().cloned().map(AgendaRow::Vault));
    rows.sort_by(|a, b| a.sort_key(tz).cmp(&b.sort_key(tz)));
    // P10: today's agenda group gets the emphasized date badge. `today` is
    // Copy (NaiveDate), so the scroll closure captures it without borrowing
    // `app` (the `tz` borrow above would otherwise clash with the closure's
    // mutable `app` capture).
    let today = gcalendar_core::policy::local_date(tz, &Utc::now());
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        // ---- N27/D13 strip: scope segmented control + count chip + today-jump ----
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            // D13: GM3 segmented scope control (sliding accent pill).
            agenda_scope_seg(ui, app, t);
            // Count chip: the number of events in the active scope window
            // (localized via the `{n}` template); D13: wrapped in a pill chip.
            let n = occ.len().to_string();
            let count_tpl = gcalendar_i18n::tr(&app.locale, "agenda.count")
                .unwrap_or_else(|| "{} events".into());
            let chip = egui::Frame::default()
                .fill(t.surface)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(999.0)
                .inner_margin(egui::Margin::symmetric(10, 4));
            chip.show(ui, |ui| {
                ui.label(txt(gcalendar_i18n::fmt_msg(&count_tpl, &[&n]), 11.0, t.accent));
            });
            // Today-jump: anchor = today (the same rule as the `T` key).
            // D13: pill button styled like `settings_pill`, fully rounded.
            if ui
                .add(
                    egui::Button::new(txt(
                        gcalendar_i18n::tr(&app.locale, "agenda.today_jump").unwrap_or_default(),
                        11.0,
                        t.accent,
                    ))
                    .fill(t.canvas)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(999.0),
                )
                .clicked()
            {
                // 0.26.0 (P7): the same slide rule as the `T` key.
                let to =
                    gcalendar_core::policy::local_date(app.display_tz.as_deref(), &app.clock.now());
                app.jump_anchor(to);
            }
        });
        ui.add_space(6.0);

        // ---- events ----
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "events").unwrap_or_default(), 12.0, t.accent));
        // N35 empty-state: shown only when the *whole* merged list is empty —
        // no Google occurrences (the N27 predicate, unchanged) *and* no vault
        // rows (Obsidian Phase 1 merge).
        if agenda_has_no_events(&occ) && vault_events.is_empty() {
            // N35: centered empty-state card (scope-aware title + hint + CTA).
            let title = if app.agenda_scope == AgendaScope::All {
                gcalendar_i18n::tr(&app.locale, "agenda.empty_all").unwrap_or_default()
            } else {
                gcalendar_i18n::tr(&app.locale, "agenda.empty_21d").unwrap_or_default()
            };
            empty_state_card(
                ui,
                app,
                t,
                title,
                Some(gcalendar_i18n::tr(&app.locale, "agenda.empty_hint").unwrap_or_default()),
                true,
            );
        } else {
            let mut last: Option<NaiveDate> = None;
            for row in rows {
                // Obsidian Phase 1: the day header now covers vault rows too —
                // the merged list is sorted by (local date, time), so the
                // header logic is unchanged, just fed by both sources.
                let d = match &row {
                    AgendaRow::Google(_, st) => {
                        gcalendar_core::policy::local_date(app.display_tz.as_deref(), st)
                    }
                    AgendaRow::Vault(ev) => ev.date,
                };
                if last != Some(d) {
                    // P10: day header as a rounded-full date badge (the
                    // reference's h-8 w-8 circle, scaled to gcalendar's
                    // density: 28 px). Day numeral in tabular monospace;
                    // the 1st of a month carries the localized short month
                    // name. Today's group is emphasized (accent-container
                    // fill); groups stay separated by the 1 px grid stroke.
                    ui.add_space(4.0);
                    let is_today = d == today;
                    let badge_text = agenda_badge_text(&app.locale, d);
                    let badge_fill = if is_today { t.accent_container } else { t.surface };
                    let badge_color = if is_today { t.on_accent_container } else { t.text };
                    let (slot_rect, _slot_resp) =
                        ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    let p = ui.painter();
                    p.circle_filled(slot_rect.center(), 14.0, badge_fill);
                    if !is_today {
                        p.circle_stroke(slot_rect.center(), 13.5, egui::Stroke::new(1.0, t.grid));
                    }
                    // Tabular numeral (+ short month name on the 1st),
                    // centered in the circle.
                    p.text(
                        slot_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        badge_text,
                        egui::FontId::monospace(10.0),
                        badge_color,
                    );
                    last = Some(d);
                }
                match row {
                    AgendaRow::Google(ev, st) => {
                        let fill = palette_color_for(app, ev.color_id, t);
                        // D13: D2 soft card — surface fill, 8 px radius; the
                        // click → selected/editor_open behaviour is unchanged.
                        let card = egui::Frame::default()
                            .fill(t.surface)
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(8, 2));
                        card.show(ui, |ui| {
                            let (rect, resp) = ui.allocate_at_least(
                                Vec2::new(ui.available_width(), 18.0),
                                Sense::click(),
                            );
                            if resp.clicked() {
                                app.selected = Some(ev.id.clone());
                                app.selected_occurrence = Some(st);
                                app.editor_open = true;
                            }
                            let p = ui.painter();
                            p.circle_filled(
                                Pos2::new(rect.left() + 5.0, rect.center().y),
                                3.0,
                                fill,
                            );
                            p.text(
                                Pos2::new(rect.left() + 14.0, rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                format!(
                                    "{}  {} · {}",
                                    app.hm(&st),
                                    ev.summary,
                                    duration_label(app, &ev)
                                ),
                                FontId::proportional(12.0),
                                t.text,
                            );
                        });
                    }
                    AgendaRow::Vault(ev) => {
                        // Obsidian Phase 1: read-only vault row — the same
                        // card recipe as the Google rows, but no click →
                        // editor behaviour (display-only until Phase 2) and
                        // the "vault" source badge on the right (D5 badge
                        // recipe: accent-container fill, 3 px radius, 10 px
                        // on-accent-container text, 14 px tall).
                        let card = egui::Frame::default()
                            .fill(t.surface)
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(8, 2));
                        card.show(ui, |ui| {
                            let (rect, _) = ui.allocate_at_least(
                                Vec2::new(ui.available_width(), 18.0),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            // Vault rows carry no calendar palette colour —
                            // the accent dot marks them at a glance.
                            p.circle_filled(
                                Pos2::new(rect.left() + 5.0, rect.center().y),
                                3.0,
                                t.accent,
                            );
                            let label = match ev.start {
                                Some(s) => format!("{}  {}", vault_hm(app, s), ev.title),
                                None => ev.title.clone(),
                            };
                            let badge = set_tr(app, "obsidian.badge");
                            let badge_w = badge_width(p, t, &badge);
                            paint_text_truncated(
                                p,
                                Pos2::new(rect.left() + 14.0, rect.center().y),
                                &label,
                                12.0,
                                t.text,
                                (rect.right() - rect.left() - badge_w - 22.0).max(10.0),
                            );
                            paint_vault_badge(
                                p,
                                t,
                                rect.right() - badge_w - 4.0,
                                rect.center().y,
                                &badge,
                            );
                        });
                    }
                }
            }
        }
        ui.add_space(6.0);
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "tasks").unwrap_or_default(), 12.0, t.accent));
        // The 21-day agenda window (agenda_days) bounds FUTURE dues only:
        // open tasks that are already overdue keep their row no matter how
        // far back the due day fell — a past-due task must not vanish when
        // the window scrolls past it (pinned here and by
        // policy::task_due_state_is_window_independent).
        let now = app.clock.now();
        let tz = app.display_tz.as_deref();
        let items: Vec<Task> = app
            .tasks
            .iter()
            .filter(|x| x.status == TaskStatus::NeedsAction)
            .filter(|x| app.selected_account.as_ref().map_or(true, |a| &x.account_id == a))
            .filter(|x| {
                x.due.map_or(false, |du| {
                    (du >= from && du <= to)
                        || gcalendar_core::policy::overdue_days(&du, &now, tz) > 0
                })
            })
            .cloned()
            .collect();
        // Obsidian Phase 1: open vault tasks follow the same rule as the
        // Google list above (due inside the window **or** already overdue;
        // tasks without a due date have no date to place and stay out of the
        // timeline) — read-only rows with the vault badge.
        let vault_tasks: Vec<gcalendar_obsidian::VaultTask> = if app.obsidian_enabled {
            app.vault
                .as_ref()
                .map(|s| {
                    let today = gcalendar_core::policy::local_date(tz, &now);
                    gcalendar_obsidian::open_tasks_in_window(&s.tasks, from_d, to_d, today)
                        .into_iter()
                        .cloned()
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        if items.is_empty() && vault_tasks.is_empty() {
            // N35: the tasks list can render empty — a minimal localized
            // "no tasks" line (no card, to stay out of the way of the events
            // empty-state above). Obsidian Phase 1: shown only when *both*
            // the Google and the vault lists are empty.
            ui.label(txt(
                gcalendar_i18n::tr(&app.locale, "tasks.empty").unwrap_or_default(),
                12.0,
                t.muted,
            ));
        }
        for task in items {
            ui.horizontal(|ui| {
                ui.label(txt(format!("☐ {}", task.title), 12.0, t.text2));
                task_due_badge(ui, app, t, &task);
            });
        }
        for task in vault_tasks {
            ui.horizontal(|ui| {
                ui.label(txt(format!("☐ {}", task.title), 12.0, t.text2));
                if let Some(due) = task.due {
                    ui.add_space(6.0);
                    ui.label(txt(gcalendar_i18n::format_date(&app.locale, &due), 11.0, t.muted));
                }
                ui.add_space(6.0);
                vault_badge_chip(ui, t, &set_tr(app, "obsidian.badge"));
            });
        }

        // ---- Obsidian Phase 1: read-only daily-note panel ----
        if app.obsidian_enabled {
            ui.add_space(10.0);
            daily_note_panel(ui, app, t);
        }
    });
}

/// Obsidian Phase 1: one row of the merged agenda list — a Google event
/// occurrence or a read-only Obsidian vault event (ROADMAP-0.3 Phase 1).
/// Both sort by (local date, wall-clock time); a vault event without a time
/// sorts first within its day (`NaiveTime::MIN`).
enum AgendaRow {
    Google(Event, DateTime<Utc>),
    Vault(gcalendar_obsidian::VaultEvent),
}

impl AgendaRow {
    /// The (local date, wall-clock time) the merged list is sorted by. The
    /// Google side resolves through the display zone (`local_naive`); the
    /// vault side reads the note's own date + naive `HH:MM` (notes carry no
    /// time zone — their times are display-zone wall clock).
    fn sort_key(&self, tz: Option<&str>) -> (NaiveDate, NaiveTime) {
        match self {
            AgendaRow::Google(_, st) => (
                gcalendar_core::policy::local_date(tz, st),
                gcalendar_core::policy::local_naive(tz, st).time(),
            ),
            AgendaRow::Vault(ev) => (ev.date, ev.start.unwrap_or(NaiveTime::MIN)),
        }
    }
}

/// Obsidian Phase 1: wall-clock time of a vault event under the locale's
/// 12/24 h preference — [`GCalendarApp::hm`] for a note's naive `HH:MM`.
fn vault_hm(app: &GCalendarApp, tm: NaiveTime) -> String {
    let (h, m) = (tm.hour(), tm.minute());
    if gcalendar_i18n::prefers_24h(&app.locale) {
        format!("{h:02}:{m:02}")
    } else {
        let mer = if h >= 12 { "PM" } else { "AM" };
        let h12 = if h % 12 == 0 { 12 } else { h % 12 };
        format!("{h12}:{m:02} {mer}")
    }
}

/// Obsidian Phase 1: width of the "vault" badge label (D5 badge recipe:
/// 10 px on-accent-container text + 3 px padding per side).
fn badge_width(p: &egui::Painter, t: &Tokens, label: &str) -> f32 {
    p.layout_no_wrap(label.to_string(), FontId::proportional(10.0), t.on_accent_container)
        .size()
        .x
        + 6.0
}

/// Obsidian Phase 1: paint the "vault" source badge — the D5 calendar-row
/// badge recipe verbatim (accent-container fill, 3 px radius, 10 px
/// on-accent-container text, 14 px tall).
fn paint_vault_badge(p: &egui::Painter, t: &Tokens, left: f32, center_y: f32, label: &str) {
    let w = badge_width(p, t, label);
    let rect = Rect::from_min_size(Pos2::new(left, center_y - 7.0), Vec2::new(w, 14.0));
    p.rect_filled(rect, 3.0, t.accent_container);
    p.text(
        Pos2::new(rect.left() + 3.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label.to_string(),
        FontId::proportional(10.0),
        t.on_accent_container,
    );
}

/// Obsidian Phase 1: the "vault" badge as a chip for horizontal layouts
/// (task rows, daily-note header) — same tokens/recipe as
/// [`paint_vault_badge`].
fn vault_badge_chip(ui: &mut egui::Ui, t: &Tokens, label: &str) {
    egui::Frame::default()
        .fill(t.accent_container)
        .corner_radius(3.0)
        .inner_margin(egui::Margin::symmetric(3, 1))
        .show(ui, |ui| {
            ui.label(txt(label.to_string(), 10.0, t.on_accent_container));
        });
}

/// How the daily-note panel renders one body line (pure — [`classify_note_line`]
/// is unit-tested below; the panel is the only consumer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoteLineClass {
    /// `#`…`######` heading (1–6).
    Heading(u32),
    /// `- [ ]` / `- [x]` checklist item.
    Task { done: bool },
    /// `- ` / `* ` / `+ ` bullet.
    Bullet,
    /// `> ` blockquote.
    Quote,
    Plain,
}

/// Classify one trimmed daily-note body line for the read-only panel. Pure:
/// heading level, task checked-state, bullet/quote/plain — no FS, no state.
fn classify_note_line(line: &str) -> NoteLineClass {
    let trimmed = line.trim_start();
    // headings: 1–6 `#` followed by whitespace + content
    let hashes = trimmed.chars().take_while(|&c| c == '#').count();
    if (1..=6).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if rest.starts_with(char::is_whitespace) && !rest.trim().is_empty() {
            return NoteLineClass::Heading(hashes as u32);
        }
    }
    // list items: `- ` / `* ` / `+ ` prefixes; `[ ]`/`[x]` marks a task
    if let Some(rest) = trimmed
        .strip_prefix("- ")
        .or_else(|| trimmed.strip_prefix("* "))
        .or_else(|| trimmed.strip_prefix("+ "))
    {
        let rest = rest.trim_start();
        if let Some(stripped) = rest.strip_prefix('[')
            && let Some(close) = stripped.find(']')
        {
            let mark = stripped[..close].trim();
            let after = stripped[close + 1..].trim_start();
            if !after.is_empty() {
                if mark.is_empty() {
                    return NoteLineClass::Task { done: false };
                }
                if mark.eq_ignore_ascii_case("x") {
                    return NoteLineClass::Task { done: true };
                }
            }
        }
        return NoteLineClass::Bullet;
    }
    if trimmed.starts_with('>') {
        return NoteLineClass::Quote;
    }
    NoteLineClass::Plain
}

/// Obsidian Phase 1: the read-only daily-note panel — today's note
/// (`YYYY-MM-DD.md` from the vault / note folder) rendered as plain text
/// with wikilinks/markdown links resolved to display text. Display-only:
/// Phase 1 has no edit path (ROADMAP-0.3 acceptance: read-only, local-only).
fn daily_note_panel(ui: &mut egui::Ui, app: &GCalendarApp, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.label(strong(set_tr(app, "obsidian.daily_note"), 12.0, t.accent));
        ui.add_space(6.0);
        vault_badge_chip(ui, t, &set_tr(app, "obsidian.badge"));
    });
    ui.add_space(4.0);
    let snap = app.vault.as_ref();
    match snap.and_then(|s| s.daily_note.as_ref()) {
        Some(note) => {
            let card = egui::Frame::default()
                .fill(t.surface)
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(10, 6));
            card.show(ui, |ui| {
                ui.label(txt(gcalendar_i18n::format_date(&app.locale, &note.date), 11.0, t.muted));
                ui.add_space(4.0);
                for line in note.body.lines() {
                    let line = line.trim_end();
                    if line.trim().is_empty() {
                        ui.add_space(3.0);
                        continue;
                    }
                    match classify_note_line(line) {
                        NoteLineClass::Heading(level) => {
                            ui.add_space(4.0);
                            let text = gcalendar_obsidian::clean_inline_links(
                                line.trim_start_matches('#').trim(),
                            );
                            ui.label(strong(text, (13.5 - level as f32 * 0.5).max(11.5), t.text));
                        }
                        NoteLineClass::Task { done } => {
                            // strip the `- [ ]` / `- [x]` marker; the rest of
                            // the line (incl. any Obsidian-Tasks emoji dates)
                            // is the note's own text.
                            let rest = line
                                .trim_start()
                                .trim_start_matches(['-', '*', '+'])
                                .trim_start();
                            let rest = rest
                                .strip_prefix('[')
                                .and_then(|r| r.split_once(']'))
                                .map(|(_, after)| after.trim_start())
                                .unwrap_or(rest);
                            let text = gcalendar_obsidian::clean_inline_links(rest);
                            let (mark, color) = if done {
                                ("☑ ", t.muted)
                            } else {
                                ("☐ ", t.text2)
                            };
                            ui.label(txt(format!("{mark}{text}"), 12.0, color));
                        }
                        NoteLineClass::Bullet => {
                            let rest = line
                                .trim_start()
                                .trim_start_matches(['-', '*', '+'])
                                .trim_start();
                            ui.label(txt(
                                format!("• {}", gcalendar_obsidian::clean_inline_links(rest)),
                                12.0,
                                t.text2,
                            ));
                        }
                        NoteLineClass::Quote => {
                            let rest = line.trim_start().trim_start_matches('>').trim_start();
                            ui.label(txt(
                                format!("│ {}", gcalendar_obsidian::clean_inline_links(rest)),
                                12.0,
                                t.muted,
                            ));
                        }
                        NoteLineClass::Plain => {
                            ui.label(txt(gcalendar_obsidian::clean_inline_links(line), 12.0, t.text));
                        }
                    }
                }
            });
        }
        None => {
            // No today-note: the guard error (if any) wins, then the
            // "no daily notes at all" state, then the plain missing-note line.
            let (msg, color) = if let Some(err) = app.vault_error {
                (set_tr(app, err), t.danger)
            } else if snap.map(|s| s.daily_notes_scanned == 0).unwrap_or(true) {
                (set_tr(app, "obsidian.no_daily_notes"), t.muted)
            } else {
                (set_tr(app, "obsidian.daily_note_missing"), t.muted)
            };
            ui.label(txt(msg, 12.0, color));
        }
    }
    ui.add_space(4.0);
    // Privacy hint (ROADMAP-0.3 acceptance: read-only + local-only).
    ui.label(txt(set_tr(app, "obsidian.read_only"), 10.5, t.muted));
}

fn duration_label(app: &GCalendarApp, ev: &Event) -> String {
    let m = ev.end.signed_duration_since(ev.start).num_minutes().max(0);
    let unit = gcalendar_i18n::tr(&app.locale, "minutes_short").unwrap_or_default();
    format!("{m} {unit}")
}

/// Due badge + click-to-snooze for one open task row (agenda list and Tasks
/// sidebar). Badge: due today → accent, overdue → warning with the whole
/// local-day count via `task.overdue` ({days}-arg, same positional `{}`
/// format as the duration keys). Judged in the display zone — the same zone
/// source (`display_tz`) that resolves "today" for the agenda window.
fn task_due_badge(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, task: &Task) {
    let tz = app.display_tz.as_deref();
    let now = app.clock.now();
    let state = task_due_state(task.due, &now, tz);
    let badge = match state {
        DueState::DueToday => {
            Some(gcalendar_i18n::tr(&app.locale, "task.due_today").unwrap_or_default())
        }
        DueState::Overdue(days) => {
            let tpl = gcalendar_i18n::tr(&app.locale, "task.overdue").unwrap_or_default();
            Some(gcalendar_i18n::fmt_msg(&tpl, &[&days.to_string()]))
        }
        DueState::Open => None,
    };
    if let Some(text) = badge {
        let color = if matches!(state, DueState::Overdue(_)) { t.now } else { t.accent };
        ui.label(txt(text, 11.0, color));
    }
    if !matches!(state, DueState::Open) {
        if ui
            .small_button(txt(
                gcalendar_i18n::tr(&app.locale, "task.snooze").unwrap_or_default(),
                10.0,
                t.text2,
            ))
            .clicked()
        {
            snooze_task(app, &task.id);
        }
    }
}

/// One snooze press: the due instant moves one rung up the task ladder
/// (+1h — see `policy::snooze_new_due`), the change is stored durably via
/// the same `task/update` outbox op the status toggle uses, and the status
/// line confirms with `task.snoozed` ("Snoozed to {date}").
fn snooze_task(app: &mut GCalendarApp, task_id: &str) {
    if let Some(i) = app.tasks.iter().position(|x| x.id == task_id) {
        if let Some(du) = app.tasks[i].due {
            let new_due = snooze_new_due(du, 0);
            app.tasks[i].due = Some(new_due);
            // durable: store + outbox, never memory only (FR-6)
            let updated = app.tasks[i].clone();
            app.persist_task_update(&updated);
            let tpl = gcalendar_i18n::tr(&app.locale, "task.snoozed").unwrap_or_default();
            let day = gcalendar_core::policy::local_date(app.display_tz.as_deref(), &new_due);
            app.status_line = gcalendar_i18n::fmt_msg(&tpl, &[&fmt_day(&app.locale, day)]);
        }
    }
}

// ------------------------------------------------------------- tasks rail

/// D11: the tasks right rail (264px) — the dedicated home tasks migrated into
/// from the old left-sidebar section. A fixed header (title + open-task count
/// + ✕ close), a scrolling body with one section per in-scope task list, and a
/// fixed footer "Add task" button that opens Quick Add in Task mode. Each list
/// renders its open tasks as durable checkbox rows (`persist_task_update`:
/// store + outbox, never memory-only — FR-6) with due badges, plus a collapsed
/// "Completed" section. With no task lists in scope it shows the same empty
/// card the sidebar section used; a list with zero tasks keeps the muted "no
/// tasks" line (D27).
fn tasks_rail(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    // Task lists in the current account scope (same filter as the old section).
    let lists: Vec<(String, String)> = app
        .task_lists
        .iter()
        .filter(|l| app.selected_account.as_ref().map_or(true, |a| &l.account_id == a))
        .map(|l| (l.id.clone(), l.title.clone()))
        .collect();
    // Open-task count across the in-scope lists (the header badge).
    let open_count = app
        .tasks
        .iter()
        .filter(|x| x.status == TaskStatus::NeedsAction)
        .filter(|x| lists.iter().any(|(lid, _)| x.task_list_id == *lid))
        .count();

    // Header: title + open count + ✕ close (right-aligned, settings-drawer ✕).
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(strong(
            gcalendar_i18n::tr(&app.locale, "tasks").unwrap_or_default(),
            13.0,
            t.text,
        ));
        if open_count > 0 {
            ui.label(num(open_count.to_string(), 11.0, t.muted));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(10.0);
            if ui
                .add(
                    egui::Button::new(txt("✕", 12.0, t.text2))
                        .frame(false)
                        .corner_radius(14.0),
                )
                .on_hover_text(gcalendar_i18n::tr(&app.locale, "tasks.rail_toggle").unwrap_or_default())
                .clicked()
            {
                set_tasks_rail_open(app, false);
            }
        });
    });
    ui.separator();

    // Footer "Add task" reserved height: the body ScrollArea is capped to the
    // space left above it so the footer stays pinned at the rail's bottom.
    const FOOTER_H: f32 = 46.0;
    let body_max = (ui.available_height() - FOOTER_H).max(0.0);

    if lists.is_empty() {
        // N35/D11: no task lists in this account scope — the same centered
        // card the sidebar section used (title + CTA, no hint).
        empty_state_card(
            ui,
            app,
            t,
            gcalendar_i18n::tr(&app.locale, "tasks.empty").unwrap_or_default(),
            None,
            true,
        );
    } else {
        egui::ScrollArea::vertical()
            .max_height(body_max)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(4.0);
                for (lid, title) in &lists {
                    ui.label(txt(title, 11.0, t.muted));
                    let open: Vec<Task> = app
                        .tasks
                        .iter()
                        .filter(|x| x.task_list_id == *lid && x.status == TaskStatus::NeedsAction)
                        .cloned()
                        .collect();
                    let done: Vec<Task> = app
                        .tasks
                        .iter()
                        .filter(|x| x.task_list_id == *lid && x.status == TaskStatus::Completed)
                        .cloned()
                        .collect();
                    if open.is_empty() && done.is_empty() {
                        // D27: a task list can exist with zero tasks — a muted
                        // "no tasks" line under the list title (same key as the
                        // agenda's empty line, N35).
                        ui.label(txt(
                            gcalendar_i18n::tr(&app.locale, "tasks.empty").unwrap_or_default(),
                            11.0,
                            t.muted,
                        ));
                    }
                    for task in &open {
                        task_row(ui, app, t, task, true);
                    }
                    if !done.is_empty() {
                        completed_section(ui, app, t, lid, &done);
                    }
                }
                ui.add_space(4.0);
            });
    }

    // Footer: "Add task" → Quick Add in Task mode (centered, fresh draft).
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        if ui
            .button(gcalendar_i18n::tr(&app.locale, "tasks.rail_add").unwrap_or_default())
            .clicked()
        {
            // Open Quick Add in Task mode with a clean form: the popover title
            // binds to `quickadd_draft.title`, so dropping the draft lets
            // `quick_add` re-init a fresh one (the grid-path `quickadd_text`
            // and the anchored position are cleared too; anchor=None centres).
            app.quickadd_mode = QuickAddMode::Task;
            app.quickadd_draft = None;
            app.quickadd_text.clear();
            app.quickadd_prefill = None;
            app.quickadd_anchor = None;
            app.quickadd_open = true;
        }
    });
}

/// 0.20.0: task-rail checkbox checkmark geometry relative to the box centre:
/// a short descending stroke then the long ascending stroke (same glyph shape
/// as the 16 px calendar swatch check). The path reveal is proportional to
/// this polyline's total Euclidean length.
const TASK_CHECK_START: Vec2 = Vec2::new(-3.2, 0.0);
const TASK_CHECK_KNEE: Vec2 = Vec2::new(-1.0, 2.2);
const TASK_CHECK_END: Vec2 = Vec2::new(3.2, -2.6);

/// 0.37.0 (Tempora TasksSidebar parity): the trailing trash-button slot
/// (24 px — the reference's `h-6 w-6` button) and the hover pencil slot (18 px
/// open rows only). Both reserve space in the row layout; the trash glyph is
/// revealed on row hover / focus-within (the reference's opacity transition).
const TASK_DELETE_SLOT: f32 = 24.0;
const TASK_PENCIL_SLOT: f32 = 18.0;

/// 0.20.0: the partial checkmark polyline for reveal progress `p`.
/// `p <= 0` → empty, `p >= 1` → both segments, intermediate values reveal the
/// first `p` fraction of the total path length (splitting the segment join
/// proportionally). Pure.
fn checkmark_reveal(p: f32) -> Vec<[Vec2; 2]> {
    let p = p.clamp(0.0, 1.0);
    if p <= 0.0 {
        return Vec::new();
    }
    let segs = [
        [TASK_CHECK_START, TASK_CHECK_KNEE],
        [TASK_CHECK_KNEE, TASK_CHECK_END],
    ];
    let lens = [
        (TASK_CHECK_KNEE - TASK_CHECK_START).length(),
        (TASK_CHECK_END - TASK_CHECK_KNEE).length(),
    ];
    let total = lens[0] + lens[1];
    let target = p * total;
    let mut out = Vec::new();
    let mut acc = 0.0;
    for (i, seg) in segs.iter().enumerate() {
        let len = lens[i];
        if target <= acc {
            break;
        }
        if target >= acc + len {
            out.push(*seg);
        } else {
            let frac = (target - acc) / len;
            let end = seg[0] + (seg[1] - seg[0]) * frac;
            out.push([seg[0], end]);
            break;
        }
        acc += len;
    }
    out
}

/// 0.20.0: persistent egui-data id for a task checkbox's draw-in animation.
fn task_checkbox_anim_id(task_id: &str) -> egui::Id {
    egui::Id::unique(("tasks_rail_check_anim", task_id))
}

/// 0.33.0 (P32): the transient inline edit draft for a task row — the ref's
/// TasksSidebar edit-card fields (title / notes / due). Kept in egui temp
/// data keyed by the task id (UI-only, not persisted; the Save pill is the
/// durable path via `persist_task_update`).
#[derive(Clone, Default)]
struct TaskEditDraft {
    /// 0.37.0: owning task id — lets the orphan purge remove drafts for tasks
    /// that vanished from the loaded task list.
    task_id: String,
    title: String,
    notes: String,
    due: String,
}

/// 0.33.0 (P32): the Save-pill body — writes the draft into the durable
/// store + outbox through the canonical `persist_task_update` (never
/// memory-only: FR-6, same path the checkbox uses). An empty due CLEARS it
/// (the ref's `clearDueDate` rule); the due text parses as a builder date
/// (`parse_builder_date`: `%Y-%m-%d` / `%Y%m%d`) or a relative day (the
/// 0.32.0 date-jump parser); an unparseable due keeps the stored value (the
/// field stays editable; no crash).
fn save_task_edit(app: &mut GCalendarApp, task: &Task, d: &TaskEditDraft) {
    let Some(i) = app.tasks.iter().position(|x| x.id == task.id) else {
        return;
    };
    let mut updated = app.tasks[i].clone();
    let title = d.title.trim();
    if !title.is_empty() {
        updated.title = title.to_string();
    }
    let notes = d.notes.trim();
    updated.notes = (!notes.is_empty()).then(|| notes.to_string());
    let due_s = d.due.trim();
    if due_s.is_empty() {
        updated.due = None; // the ref's clearDueDate rule
    } else {
        let tz = app.display_tz.as_deref().unwrap_or("");
        let nd = parse_builder_date(due_s).or_else(|| {
            gcalendar_core::nlp::parse_date_jump(due_s, &app.locale, app.clock.now(), tz)
        });
        if let Some(nd) = nd {
            updated.due = Some(gcalendar_core::policy::day_bounds(Some(tz), nd).0);
        }
    }
    app.tasks[i] = updated.clone();
    app.persist_task_update(&updated);
}

/// 0.37.0: durable task delete — tombstone + Google Tasks delete op through
/// [`GCalendarApp::persist_task_delete`], drop the row from `app.tasks`, purge
/// its transient edit temp data, and queue the undo toast whose revert restores
/// the tombstone-cleared row and drops the queued delete op.
fn delete_task_row(app: &mut GCalendarApp, task: &Task, ctx: &egui::Context) {
    let restore = task.clone();
    if !app.persist_task_delete(task) {
        return;
    }
    app.tasks.retain(|t| t.id != task.id);
    purge_task_edit_temp(ctx, &task.id);
    app.palette_hits = None;
    app.status_line = app.build_status_line();
    push_undo_toast(app, "tasks.deleted_undo", move |app| {
        revert_deleted_task(app, &restore);
    });
}

/// 0.37.0: undo revert for a deleted task — restore the tombstone-cleared row
/// and drop any queued task delete op for its Google external id (the remote
/// task was never erased, so no compensating update op is needed).
fn revert_deleted_task(app: &mut GCalendarApp, restore: &Task) {
    let restored = restore_deleted_task_in(&mut app.tasks, restore);
    if let Some(ext) = restored.external_id.clone()
        && let Some(db) = app.db.as_ref()
        && let Ok(ops) = db.pending_ops(&restored.account_id)
    {
        let narrowed: Vec<_> = ops
            .into_iter()
            .map(|(seq, entity, entity_id, action, ..)| (seq, entity, entity_id, action))
            .collect();
        for seq in cancel_task_delete_op_seqs(&narrowed, &ext) {
            let _ = db.complete_op(seq);
        }
    }
    app.status_line = app.build_status_line();
}

/// 0.33.0 (P32): the inline edit card — the ref's TasksSidebar card (the
/// rounded, accent-bordered card with a title input, a 2-row notes, a due
/// text input and the Cancel / Save pills). Cancel / Esc close the card
/// without touching the durable store (it is transient egui data).
fn task_edit_card(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, task: &Task) {
    let open_id = egui::Id::unique(("task_edit_open", task.id.as_str()));
    let draft_id = egui::Id::unique(("task_edit_draft", task.id.as_str()));
    let ctx = ui.ctx().clone();
    let mut draft = ctx
        .data(|d| d.get_temp::<TaskEditDraft>(draft_id))
        .unwrap_or_default();
    let close = |ctx: &egui::Context| {
        ctx.data_mut(|d| {
            d.remove::<bool>(open_id);
            d.remove::<TaskEditDraft>(draft_id);
        });
    };
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        close(&ctx);
        return;
    }
    let avail = ui.available_width();
    let inner = ui.scope(|ui| {
        ui.add_space(2.0);
        ui.add(
            egui::TextEdit::singleline(&mut draft.title)
                .font(FontId::proportional(12.0))
                .desired_width(avail.max(60.0)),
        );
        ui.add(
            egui::TextEdit::multiline(&mut draft.notes)
                .desired_rows(2)
                .font(FontId::proportional(11.0))
                .desired_width(avail.max(60.0))
                .hint_text(txt(set_tr(app, "task.edit.notes_ph"), 11.0, t.muted)),
        );
        ui.add(
            egui::TextEdit::singleline(&mut draft.due)
                .font(FontId::proportional(11.0))
                .desired_width(avail.max(60.0))
                .hint_text(txt(set_tr(app, "task.edit.due_ph"), 11.0, t.muted)),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Cancel / Save pills (the calendars-delete-row idiom: frameless
            // 14 px-radius buttons).
            let cancel_pill =
                egui::Button::new(txt(set_tr(app, "task.edit.cancel"), 12.0, t.text2))
                    .corner_radius(14.0);
            if ui.add(cancel_pill).clicked() {
                close(&ctx);
            }
            let save_pill =
                egui::Button::new(txt(set_tr(app, "task.edit.save"), 12.0, t.on_accent))
                    .corner_radius(14.0);
            if ui.add(save_pill).clicked() {
                save_task_edit(app, task, &draft);
                close(&ctx);
            }
        });
        ui.add_space(2.0);
    });
    // the accent card border (4-arg rect_stroke, StrokeKind::Middle — the
    // 0.38.1 signature).
    ui.painter().rect_stroke(
        inner.response.rect,
        10.0,
        egui::Stroke::new(1.0, t.accent),
        egui::StrokeKind::Middle,
    );
}

/// D11: one task row in the rail — a durable checkbox (store + outbox via
/// `persist_task_update`, never memory-only: FR-6) plus the due badge + snooze
/// for open tasks (the same path as the agenda). This is the migrated body of
/// the old left-sidebar task row.
///
/// 0.33.0 (P32): the checkbox slot keeps the completion toggle; the title
/// slot (open rows only, `editable`) opens the inline edit card — the ref's
/// TasksSidebar affordance (the hover ✎ + the title click). Completed-section
/// rows pass `editable = false` and keep the checkbox-only row (the ref's
/// completed-section delete is out of scope).
fn task_row(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, task: &Task, editable: bool) {
    let done = task.status == TaskStatus::Completed;
    // P32: while the inline edit card is open, the row is replaced by the
    // card itself (the ref's card-in-place behavior).
    if editable && !done {
        let open_id = egui::Id::unique(("task_edit_open", task.id.as_str()));
        let edit_open = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
        if edit_open {
            task_edit_card(ui, app, t, task);
            return;
        }
    }
    let color = if done { t.muted } else { t.text2 };
    // clone the title: the row keeps using `task` for the badge
    let title = task.title.clone();
    let delete_label = set_tr(app, "detail.delete");
    // 0.37.0 (Tempora TasksSidebar parity): open rows show the task notes as a
    // muted second line under the title when present; completed rows keep the
    // title-only look.
    let notes_line: Option<String> = (!done && editable)
        .then(|| task.notes.as_deref().map(str::trim).filter(|n| !n.is_empty()))
        .flatten()
        .map(str::to_string);
    ui.horizontal(|ui| {
        // Keep the legacy checkbox leading slot (icon_width + icon_spacing = 18 px)
        // so the title/badge start positions stay unchanged with the 16 px box.
        let gap = (ui.spacing().icon_width + ui.spacing().icon_spacing - SWATCH).max(0.0);
        let title_raw_w = ui
            .painter()
            .layout_no_wrap(title.clone(), FontId::proportional(11.0), color)
            .size()
            .x;
        // P32: the hover-pencil slot (open rows only) + the split hit zones
        // below (checkbox slot toggles, title slot opens the edit card).
        let pencil_slot = f32::from(editable && !done) * TASK_PENCIL_SLOT;
        // 0.37.0: trailing trash-button slot on every row (the reference's
        // 24 px button; revealed on hover/focus-within).
        let delete_slot = TASK_DELETE_SLOT;
        let max_title_w = (ui.available_size().x - SWATCH - gap - pencil_slot - delete_slot).max(0.0);
        let title_w = title_raw_w.min(max_title_w);
        // 0.37.0: row height carries the 24 px trash button slot and, for rows
        // with notes, one extra muted notes line (12 px).
        let base_h = ui.spacing().interact_size.y.max(SWATCH).max(TASK_DELETE_SLOT);
        let notes_h = if notes_line.is_some() { 12.0 } else { 0.0 };
        let row_h = base_h + notes_h;
        let row_w = SWATCH + gap + title_w + pencil_slot + delete_slot;
        let (row_rect, row_resp) = ui.allocate_exact_size(Vec2::new(row_w, row_h), Sense::click());
        let ctx = ui.ctx().clone();
        let anim_id = task_checkbox_anim_id(task.id.as_str());
        let top_center_y = row_rect.min.y + base_h / 2.0;
        let box_zone = Rect::from_min_max(
            row_rect.min,
            Pos2::new(row_rect.min.x + SWATCH + gap + 4.0, row_rect.max.y),
        );
        // P32/P33 review #4: leave an 8 px margin on the right edge of the
        // title zone for the due badge (open rows only — the badge is drawn
        // after the row; completed rows keep their plain checkbox-only rect).
        let title_margin = if editable && !done { 8.0 } else { 0.0 };
        let title_zone = Rect::from_min_max(
            Pos2::new(row_rect.min.x + SWATCH + gap, row_rect.min.y),
            Pos2::new(row_rect.max.x - delete_slot - title_margin, row_rect.max.y),
        );
        let delete_rect = Rect::from_min_size(
            Pos2::new(
                row_rect.max.x - delete_slot,
                row_rect.min.y + (base_h - TASK_DELETE_SLOT) / 2.0,
            ),
            Vec2::splat(TASK_DELETE_SLOT),
        );
        let box_resp = ui.interact(
            box_zone,
            egui::Id::unique(("task_row_box", task.id.as_str())),
            Sense::click(),
        );
        let title_resp = ui.interact(
            title_zone,
            egui::Id::unique(("task_row_title", task.id.as_str())),
            Sense::click(),
        );
        let delete_resp = ui.interact(
            delete_rect,
            egui::Id::unique(("task_row_delete", task.id.as_str())),
            Sense::click(),
        );
        delete_resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), delete_label.as_str())
        });
        let delete_resp = delete_resp.on_hover_text(delete_label.clone());
        if delete_resp.clicked() {
            delete_task_row(app, task, &ctx);
            return;
        }
        let mut done = done;
        if box_resp.clicked() {
            done = !done;
            if let Some(i) = app.tasks.iter().position(|x| x.id == task.id) {
                app.tasks[i].status =
                    if done { TaskStatus::Completed } else { TaskStatus::NeedsAction };
                // durable: store + outbox, never memory only (FR-6)
                let updated = app.tasks[i].clone();
                app.persist_task_update(&updated);
            }
            if done {
                ctx.data_mut(|d| d.insert_temp(anim_id, Some(std::time::Instant::now())));
            } else {
                ctx.data_mut(|d| d.insert_temp(anim_id, None::<std::time::Instant>));
            }
        }
        // 0.37.0: restore egui::Checkbox accessibility semantics on the
        // custom painted box — AccessKit CheckBox role with the toggled state
        // and the task title, plus the focus-visible ring.
        box_resp.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::CheckBox,
                ui.is_enabled(),
                done,
                title.as_str(),
            )
        });
        if title_resp.clicked() && editable && !done {
            // P32: open the inline edit card pre-filled from the task (the
            // due is the display-zone ISO date the save path parses back).
            let open_id = egui::Id::unique(("task_edit_open", task.id.as_str()));
            let already_open = ctx.data(|d| d.get_temp::<bool>(open_id).unwrap_or(false));
            if !already_open {
                let due_prefill = task.due.as_ref().map(|d| {
                    gcalendar_core::policy::local_date(app.display_tz.as_deref(), d)
                        .format("%Y-%m-%d")
                        .to_string()
                });
                let draft = TaskEditDraft {
                    task_id: task.id.clone(),
                    title: task.title.clone(),
                    notes: task.notes.clone().unwrap_or_default(),
                    due: due_prefill.unwrap_or_default(),
                };
                ctx.data_mut(|d| {
                    d.insert_temp(open_id, true);
                    d.insert_temp(
                        egui::Id::unique(("task_edit_draft", task.id.as_str())),
                        draft,
                    );
                });
            }
        }
        let anim_at: Option<std::time::Instant> = ctx
            .data(|d| d.get_temp::<Option<std::time::Instant>>(anim_id))
            .flatten();
        let check_ms = motion_durations(t, app.animation)[MOTION_IDX_CHECK];
        let raw = anim_at
            .map(|at| anim_progress(at.elapsed().as_millis() as f32, check_ms))
            .unwrap_or(1.0);
        if done && raw < 1.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        let reveal_p = if done { settings_ease(raw) } else { 0.0 };
        let vis = *ui.style().interact(&box_resp); // verified: Style::interact exists (egui/style/mod.rs:208); lightning #1 FP
        let box_rect = Rect::from_min_size(
            Pos2::new(row_rect.left(), top_center_y - SWATCH / 2.0),
            Vec2::splat(SWATCH),
        );
        ui.painter().rect_filled(box_rect, 4.0, vis.bg_fill);
        ui.painter().rect_stroke(
            box_rect,
            4.0,
            vis.bg_stroke,
            egui::StrokeKind::Inside,
        );
        if done {
            let center = box_rect.center();
            let stroke = Stroke::new(1.6_f32, vis.fg_stroke.color);
            for seg in checkmark_reveal(reveal_p) {
                let a = Pos2::new(center.x + seg[0].x, center.y + seg[0].y);
                let b = Pos2::new(center.x + seg[1].x, center.y + seg[1].y);
                ui.painter().line_segment([a, b], stroke);
            }
        }
        draw_focus_ring(ui, box_rect, box_resp.has_focus(), t);
        let text_pos = Pos2::new(box_rect.right() + gap, top_center_y);
        paint_text_truncated(ui.painter(), text_pos, &title, 11.0, color, title_w);
        // 0.37.0: notes preview line under the title (open rows only), muted
        // like the reference's tasks notes div, truncated to the title width.
        if let Some(notes) = notes_line.as_deref() {
            paint_text_truncated(
                ui.painter(),
                Pos2::new(box_rect.right() + gap, row_rect.min.y + base_h + 6.0),
                notes,
                11.0,
                t.muted,
                title_w,
            );
        }
        // P32: the hover pencil (open rows only) — the ref's reveal-on-hover
        // edit affordance (the `task.edit.hint` tooltip). The pencil slot sits
        // just left of the trailing trash slot.
        if editable && !done && title_resp.hovered() {
            ui.painter().text(
                Pos2::new(row_rect.max.x - delete_slot - 13.0, top_center_y),
                egui::Align2::LEFT_CENTER,
                "✎".to_string(),
                FontId::proportional(11.0),
                t.muted,
            );
        }
        // 0.37.0 (Tempora TasksSidebar parity): the trash button is revealed on
        // row hover or focus-within (the reference's opacity-0→1 hover/focus
        // transition); clicking it deletes the task durably.
        let reveal_delete = row_resp.hovered()
            || row_resp.has_focus()
            || box_resp.hovered()
            || box_resp.has_focus()
            || title_resp.hovered()
            || title_resp.has_focus()
            || delete_resp.hovered()
            || delete_resp.has_focus();
        if reveal_delete {
            if delete_resp.hovered() || delete_resp.has_focus() {
                ui.painter().rect_filled(delete_rect, 12.0, t.hover);
            }
            draw_detail_glyph(
                ui.painter(),
                delete_rect.shrink(4.0),
                DetailGlyph::Trash,
                t.muted,
            );
            draw_focus_ring(ui, delete_rect, delete_resp.has_focus(), t);
        }
        // due badge + snooze for open tasks (same path as agenda)
        if !done {
            task_due_badge(ui, app, t, task);
        }
    });
}
/// D11: the collapsed "Completed" section of a task list. Starts closed; the
/// disclosure reads "Show completed (N)" while collapsed and flips to the
/// "Completed (N)" heading once expanded. Open/closed state is transient egui
/// data keyed by the list id (UI-only, not persisted — same as the other
/// toggles). Completed rows use the same durable checkbox path as open tasks.
fn completed_section(
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    list_id: &str,
    done: &[Task],
) {
    let id = egui::Id::unique(("tasks_rail_completed_open", list_id));
    // P33: the collapse-reveal animation anchor (the Instant of the last
    // toggle; the same transient-egui-data idiom as the open flag).
    let anim_id = egui::Id::unique(("tasks_rail_completed_anim", list_id));
    let open = ui.ctx().data(|d| d.get_temp::<bool>(id).unwrap_or(false));
    let key = if open {
        "tasks.rail_completed"
    } else {
        "tasks.rail_show_completed"
    };
    let label = format!(
        "{} ({})",
        gcalendar_i18n::tr(&app.locale, key).unwrap_or_default(),
        done.len()
    );
    // P33: the reveal progress — 1.0 (expanded) ↔ 0.0 (collapsed). Full tier:
    // the press duration with settings_ease (the ref's ChevronDown
    // transform:rotate(180deg) transition); Minimal / Reduced degrade to a
    // static chevron + opacity-only (the v1 motion-family rules); Off is
    // instant.
    let full = matches!(app.animation, crate::MotionMode::Full);
    let press_ms = motion_durations(t, app.animation)[0];
    let at: Option<std::time::Instant> = ui
        .ctx()
        .data(|d| d.get_temp::<Option<std::time::Instant>>(anim_id))
        .flatten();
    let raw = if full {
        at.map(|a| anim_progress(a.elapsed().as_millis() as f32, press_ms))
            .unwrap_or(1.0)
    } else {
        1.0
    };
    if full && raw < 1.0 {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(16));
    }
    let p = if full { settings_ease(raw) } else { 1.0 };
    let target: f32 = f32::from(open);
    // `value` eases from the previous state toward the toggle target.
    let value = (1.0 - target) + (2.0 * target - 1.0) * p;
    let inner = ui.scope(|ui| {
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            // P33: the rotating chevron (▸ collapsed → ▾ expanded) — a two-
            // segment "v" rotated over the press duration (the ref's
            // ChevronDown transform:rotate(180deg)).
            let (c_rect, _) = ui.allocate_exact_size(Vec2::new(12.0, 12.0), Sense::click());
            let c = c_rect.center();
            // P33: θ = (value − 1)·π/2 → collapsed (value=0) θ=−π/2 ⇒ ▸
            // (vertex right), expanded (value=1) θ=0 ⇒ ▾ (vertex down).
            let theta = (value - 1.0) * std::f32::consts::FRAC_PI_2;
            let rot = |pt: Vec2| {
                c + Vec2::new(
                    pt.x * theta.cos() - pt.y * theta.sin(),
                    pt.x * theta.sin() + pt.y * theta.cos(),
                )
            };
            let a = rot(Vec2::new(-3.0, -2.0));
            let b = rot(Vec2::new(0.0, 2.0));
            let c2 = rot(Vec2::new(3.0, -2.0));
            let chevron = Stroke::new(1.5, t.muted);
            ui.painter().line_segment([a, b], chevron);
            ui.painter().line_segment([b, c2], chevron);
            ui.label(txt(label, 11.0, t.muted));
        });
    });
    let row_resp = ui.interact(
        inner.response.rect,
        egui::Id::unique(("tasks_rail_completed_row", list_id)),
        Sense::click(),
    );
    if row_resp.clicked() {
        ui.ctx().data_mut(|d| {
            d.insert_temp(id, !open);
            d.insert_temp(anim_id, Some(std::time::Instant::now()));
        });
    }
    if open {
        // P33: the revealed rows fade in (opacity-only on the non-Full
        // tiers) + a few px of translateY while settling (Full only). The
        // negative space advance is safe: Placer::advance_cursor adds the
        // amount without clamping (egui/layout.rs:674-692) — lightning #3 FP.
        let alpha = if full { value } else { 1.0 };
        let shift = if full { (1.0 - value) * 4.0 } else { 0.0 };
        ui.set_opacity(alpha);
        if shift > 0.05 {
            ui.add_space(-shift);
        }
        for task in done {
            task_row(ui, app, t, task, false);
        }
        ui.set_opacity(1.0);
        if shift > 0.05 {
            ui.add_space(shift);
        }
    }
}

// ------------------------------------------------------------------ detail

/// Task D10: the detail drawer upgrade. The egui panel keeps its static right
/// slide-over (no slide animation — egui panels don't animate; accepted), but
/// adopts Tempora's 392 px width, header action cluster, 20 px title with the
/// declined line-through, pending outbox chips, read-only hint card, the Join
/// Extract the first matching meeting provider URL from free-text fields.
/// Tries description then location; returns (provider, url) or (Other, "").
/// The returned URL has the scheme stripped (everything after "://", trimmed
/// at the first delimiter). Classification reuses the shared provider
/// classifier (crates/core/src/providers.rs::classify_meeting).
fn first_meeting_url_from_text(description: &Option<String>, location: &Option<String>) -> (gcalendar_core::providers::MeetingProvider, String) {
    // Collect candidate text sources: description first, then location.
    let mut texts = Vec::new();
    if let Some(desc) = description {
        if !desc.trim().is_empty() {
            texts.push(desc.as_str());
        }
    }
    if let Some(loc) = location {
        if !loc.trim().is_empty() {
            texts.push(loc.as_str());
        }
    }
    for text in &texts {
        // Find all https?:// URLs in the text.
        let mut pos = 0;
        while let Some(idx) = text[pos..].find("://") {
            let start = pos + idx;
            let rest = &text[start + 3..];
            let end = rest.find(|c: char| " \n\r<>)|:;,?#\"'".contains(c))
                .unwrap_or(rest.len());
            let url_candidate = &rest[..end.min(rest.len())];
            // Try to classify this URL.
            let provider = gcalendar_core::providers::classify_meeting(url_candidate, None);
            if provider != gcalendar_core::providers::MeetingProvider::Other {
                return (provider, url_candidate.to_string());
            }
            // Advance past this URL attempt.
            pos = start + 3 + end.min(rest.len());
        }
    }
    (gcalendar_core::providers::MeetingProvider::Other, String::new())
}

/// CTA row with the 1.8 s "Copied" pill, the icon info rows, the pre-wrapped
/// description, the organizer/attendee block with RSVP chips, and the footer.
///
/// The inline editor (summary / all-day / colour / recurrence builder) stays
/// inside the panel: in gcalendar the detail panel *is* the editor, so the
/// header Pencil and the footer pill both go through the canonical
/// `selected` + `editor_open` open path.
/// 0.9.0: which occurrence the detail panel's exception actions target.
///
/// `selected_occurrence` is set by every path that opens an occurrence (grid
/// card, agenda row, month chip, overflow popover, up-next card, all-day
/// strip, detail pencil, full-details pill) and cleared on deselect, so a
/// stale selection cannot leak into the next event. The master start is the
/// last-resort fallback (palette / quick-add / events opened without an
/// occurrence context).
fn occurrence_to_act_on(selected: Option<DateTime<Utc>>, ev: &Event) -> DateTime<Utc> {
    selected.filter(|t| *t >= ev.start).unwrap_or(ev.start)
}

fn detail(ctx: &egui::Context, ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, ev: &Event) {
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    // cloned up front: the header closure below also mints `app` mutably
    // (the delete path), and a live `&Calendar` borrow would collide
    let cal_summary = app
        .calendars
        .iter()
        .find(|c| c.id == ev.calendar_id)
        .map(|c| c.summary.clone());
    let me = app
        .accounts
        .iter()
        .find(|a| a.id == ev.account_id)
        .map(|a| a.account_email.clone());
    let own = own_response_status(&ev.attendees, me.as_deref());

    // ---- header: calendar dot + name · edit / delete / close ----
    ui.horizontal(|ui| {
        let (dot, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
        ui.painter()
            .circle_filled(dot.center(), 4.0, palette_color_for(app, ev.color_id, t));
        ui.label(txt(
            cal_summary.clone().unwrap_or_default(),
            12.0,
            t.text2,
        ));
        // right_to_left: first inserted lands rightmost → visual order
        // Pencil · Copy · Trash · X from left to right.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if detail_icon_button(ui, t, DetailGlyph::Close, t.text2, &tr("detail.close")) {
                // D21: Esc owns the overlay cascade; the X is the panel's own
                // dismiss affordance (same effect as `EscTarget::Detail`).
                app.selected = None;
                app.selected_occurrence = None;
            }
            if detail_icon_button(ui, t, DetailGlyph::Trash, t.danger, &tr("detail.delete")) {
                // 0.13.0: a recurring series asks before the whole series is
                // removed; a single event keeps the immediate delete + undo.
                if ev.is_recurring() {
                    open_recurring_delete_modal(ctx, ev);
                } else {
                    delete_event_from_detail(app, ev, "detail.event_deleted");
                }
            }
            if detail_icon_button(ui, t, DetailGlyph::Copy, t.text2, &tr("event.duplicate")) {
                duplicate_event_from_detail(app, ev);
            }
            if detail_icon_button(ui, t, DetailGlyph::Pencil, t.text2, &tr("detail.view_full_details"))
            {
                app.selected = Some(ev.id.clone());
                // 0.9.0: keep the opened occurrence — the editor opens on the
                // same instance the detail panel showed (stale-selection fix).
                if app.selected_occurrence.is_none() {
                    app.selected_occurrence = Some(ev.start);
                }
                app.editor_open = true;
            }
        });
    });

    // ---- title: 20 px, line-through when the signed-in user declined ----
    ui.add_space(2.0);
    let mut title = RichText::new(ev.summary.clone())
        .size(20.0)
        .color(t.text)
        .strong();
    if title_struck(own) {
        title = title.strikethrough();
    }
    ui.label(title);

    // ---- pending outbox chips (warning) ----
    let ops = app
        .db
        .as_ref()
        .and_then(|db| db.pending_ops(&ev.account_id).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|(_seq, entity, entity_id, action, payload, _group, _step)| {
            (entity, entity_id, action, payload)
        })
        .collect::<Vec<_>>();
    let pending = pending_ops_for_event(&ops, &ev.id, ev.external_id.as_deref());
    if !pending.is_empty() {
        ui.add_space(4.0);
        let label =
            gcalendar_i18n::fmt_msg(&tr("sync.pending"), &[&pending.len().to_string()]);
        // a queued guest-notification choice (B9 `sendUpdates` in the op
        // payload) gets the "staged, pending sync" tooltip on the chip
        let hover = if pending.iter().any(|p| p.send_updates_queued) {
            tr("reminder_editor.staged")
        } else {
            String::new()
        };
        detail_chip(ui, t, t.warning, t.warning_bg, t.warning_border, label, &hover);
    }

    // ---- read-only hint card (calendar access_role reader/freeBusyReader) ----
    let read_only = app
        .db
        .as_ref()
        .and_then(|db| db.calendar_access_role(&ev.calendar_id).ok().flatten())
        .is_some_and(|role| matches!(role.as_str(), "reader" | "freeBusyReader"));
    if read_only {
        ui.add_space(6.0);
        egui::Frame::NONE
            .fill(t.surface)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(10.0)
            .inner_margin(egui::Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    let (rect, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    draw_detail_glyph(ui.painter(), rect, DetailGlyph::Lock, t.muted);
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(txt(tr("detail.read_only_hint"), 11.0, t.text2)).wrap());
                });
            });
    }

// ---- Join CTA row: flex-1 accent pill + copy-link border pill ----
    // First check conference data (existing behavior).
    // Also pre-detect meeting URLs from description/location (B5 extension),
    // so the provider/url are available in both the conference-data and text-detected paths.
    let mut has_join = !ev.conferences.is_empty();
    let (detected_provider, detected_url) = first_meeting_url_from_text(&ev.description, &ev.location);
    if !has_join {
        has_join = detected_provider != gcalendar_core::providers::MeetingProvider::Other;
    }
    if has_join {
        ui.add_space(8.0);
        let join_label = tr("join.button");
        if !ev.conferences.is_empty() {
            // Existing conference data path — use the first conference.
            let c = &ev.conferences[0];
            let provider = gcalendar_core::providers::classify_meeting(
                &c.entry_point,
                (!c.name.trim().is_empty()).then_some(c.name.as_str()),
            );
            let label = conference_join_label(provider, &join_label);
            let url = c.entry_point.clone();
            ui.horizontal(|ui| {
                // The accent pill takes the leftover width (flex-1); the
                // copy-link border pill keeps a fixed slot.
                let copy_w = 92.0;
                let join_w = (ui.available_width() - copy_w - 8.0).max(120.0);
                // Accent-pill foreground: 0.25.0 (P2) — the dedicated
                // on-accent token (#fff light / #041e49 dark); Tokens
                // carries it now, so the old local canvas approximation
                // ("readable ink on accent in both themes") is gone.
                let on_accent = t.on_accent;
                let join_btn = ui
                    .add_sized(
                        Vec2::new(join_w, 30.0),
                        egui::Button::new(txt(label.clone(), 12.5, on_accent))
                            .fill(t.accent)
                            .corner_radius(15.0),
                    )
                    .on_hover_text(url.clone());
                // Video / ExternalLink glyphs painted at the pill edges (the
                // bundled fonts carry ▶ ↗ but no lucide video/link glyph).
                ui.painter().text(
                    Pos2::new(join_btn.rect.left() + 12.0, join_btn.rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "▶",
                    FontId::monospace(10.0),
                    on_accent,
                );
                ui.painter().text(
                    Pos2::new(join_btn.rect.right() - 12.0, join_btn.rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "↗",
                    FontId::monospace(9.0),
                    on_accent,
                );
                if join_btn.clicked() {
                    // Same HTTPS-only browser helper as before (B5): remote
                    // conference data must never launch javascript:/file:/data:;
                    // unsupported schemes fall back to the status line.
                    if !crate::open_https(&url) {
                        app.status_line = url.clone();
                    }
                }
                // Copy-link border pill: "Copied" for 1.8 s after a copy.
                let copied_id = egui::Id::unique(("detail-copied-at", url.as_str()));
                let stored = ctx.data_mut(|d| d.get_persisted::<i64>(copied_id));
                let copied = copied_active(stored, now_ms());
                let copy_btn = ui
                    .add_sized(
                        Vec2::new(copy_w, 30.0),
                        egui::Button::new(txt(
                            if copied { tr("detail.copied") } else { tr("detail.copy_link") },
                            11.0,
                            t.text2,
                        ))
                        .fill(t.surface)
                        .stroke(Stroke::new(1.0, t.border))
                        .corner_radius(15.0),
                    )
                    .on_hover_text(url.clone());
                if copy_btn.clicked() {
                    // egui 0.38 copies through a CopyText output command.
                    ctx.copy_text(url.clone());
                    ctx.data_mut(|d| d.insert_persisted(copied_id, now_ms()));
                    // wake up once so the pill flips back on its own
                    ctx.request_repaint_after(std::time::Duration::from_millis(
                        DETAIL_COPIED_MS as u64 + 100,
                    ));
                    app.status_line = tr("join.copied");
                }
            });
        } else {
            // New: detected URL from description/location text.
            let label = conference_join_label(detected_provider, &join_label);
            let url = detected_url;
            ui.horizontal(|ui| {
                // The accent pill takes the leftover width (flex-1); the
                // copy-link border pill keeps a fixed slot.
                let copy_w = 92.0;
                let join_w = (ui.available_width() - copy_w - 8.0).max(120.0);
                // Accent-pill foreground: 0.25.0 (P2) — the dedicated
                // on-accent token (#fff light / #041e49 dark); Tokens
                // carries it now, so the old local canvas approximation
                // ("readable ink on accent in both themes") is gone.
                let on_accent = t.on_accent;
                let join_btn = ui
                    .add_sized(
                        Vec2::new(join_w, 30.0),
                        egui::Button::new(txt(label.clone(), 12.5, on_accent))
                            .fill(t.accent)
                            .corner_radius(15.0),
                    )
                    .on_hover_text(url.clone());
                // Video / ExternalLink glyphs painted at the pill edges (the
                // bundled fonts carry ▶ ↗ but no lucide video/link glyph).
                ui.painter().text(
                    Pos2::new(join_btn.rect.left() + 12.0, join_btn.rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "▶",
                    FontId::monospace(10.0),
                    on_accent,
                );
                ui.painter().text(
                    Pos2::new(join_btn.rect.right() - 12.0, join_btn.rect.center().y),
                    egui::Align2::RIGHT_CENTER,
                    "↗",
                    FontId::monospace(9.0),
                    on_accent,
                );
                if join_btn.clicked() {
                    // Same HTTPS-only browser helper as before (B5): remote
                    // conference data must never launch javascript:/file:/data:;
                    // unsupported schemes fall back to the status line.
                    if !crate::open_https(&url) {
                        app.status_line = url.clone();
                    }
                }
                // Copy-link border pill: "Copied" for 1.8 s after a copy.
                let copied_id = egui::Id::unique(("detail-copied-at", url.as_str()));
                let stored = ctx.data_mut(|d| d.get_persisted::<i64>(copied_id));
                let copied = copied_active(stored, now_ms());
                let copy_btn = ui
                    .add_sized(
                        Vec2::new(copy_w, 30.0),
                        egui::Button::new(txt(
                            if copied { tr("detail.copied") } else { tr("detail.copy_link") },
                            11.0,
                            t.text2,
                        ))
                        .fill(t.surface)
                        .stroke(Stroke::new(1.0, t.border))
                        .corner_radius(15.0),
                    )
                    .on_hover_text(url.clone());
                if copy_btn.clicked() {
                    // egui 0.38 copies through a CopyText output command.
                    ctx.copy_text(url.clone());
                    ctx.data_mut(|d| d.insert_persisted(copied_id, now_ms()));
                    // wake up once so the pill flips back on its own
                    ctx.request_repaint_after(std::time::Duration::from_millis(
                        DETAIL_COPIED_MS as u64 + 100,
                    ));
                    app.status_line = tr("join.copied");
                }
            });
        }
        if ev.conferences.len() > 3 || (!ev.conferences.is_empty() && ev.conferences.len() > 3) {
            // When we only have a detected URL (no conference data), still show "more" if
            // there are multiple conferences from conferenceData.
        }
        if !ev.conferences.is_empty() && ev.conferences.len() > 3 {
            ui.label(txt(tr("join.more"), 11.0, t.muted));
        }
    }

    // ---- icon info rows: Clock · Repeat · MapPin · Bell ----
    ui.add_space(8.0);
    detail_row(ui, t, RowIcon::Painted(DetailGlyph::Clock), |ui| {
        ui.label(txt(schedule_text(app, ev), 12.0, t.text));
        if !ev.all_day {
            let tz = ev
                .start_timezone
                .clone()
                .or_else(|| app.display_tz.clone())
                .unwrap_or_default();
            if !tz.is_empty() {
                ui.label(txt(tz, 11.0, t.muted));
            }
        }
    });
    if ev.is_recurring() {
        let parts = parse_rrule(ev.rrule.as_deref().unwrap_or(""));
        let desc = describe_recurrence(&locale, &parts, ev.exdates.len(), ev.rdates.len());
        if !desc.is_empty() {
            detail_row(ui, t, RowIcon::Text("↻", 12.0), |ui| {
                ui.add(egui::Label::new(txt(desc, 11.5, t.text2)).wrap());
            });
        }
        // 0.9.0: occurrence exceptions — skip this occurrence (EXDATE) or end
        // the series from it (UNTIL close). Immediate actions on the
        // existing event-update path; no confirm dialog or overlay.
        // The occurrence comes from `selected_occurrence`, which every open
        // path sets; the master start is only the fallback for master-level
        // selection (palette / quick-add) and for events without a recurring
        // instance context.
        let occ = occurrence_to_act_on(app.selected_occurrence, ev);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if ui
                .add(egui::Button::new(txt(tr("rec.skip_this"), 11.0, t.text2)))
                .clicked()
            {
                // A duplicate skip is a no-op (the instant is already
                // excluded); only a real change persists + queues the op.
                if let Some(i) = app.events.iter().position(|e| e.id == ev.id)
                    && skip_occurrence(&mut app.events[i], occ)
                {
                    let updated = app.events[i].clone();
                    app.persist_event_update(&updated);
                    app.status_line = app.build_status_line();
                }
            }
            if ui
                .add(egui::Button::new(txt(tr("rec.end_this_and_following"), 11.0, t.text2)))
                .clicked()
            {
                if let Some(i) = app.events.iter().position(|e| e.id == ev.id) {
                    end_series_at(&mut app.events[i], occ);
                    let updated = app.events[i].clone();
                    app.persist_event_update(&updated);
                    app.status_line = app.build_status_line();
                }
            }
            // 0.16.0: the inverse of 0.14.0's "Make it repeat…" — turn the
            // whole series back into a plain one-off. Direct action when
            // there are no skipped occurrences (lossless for the event
            // itself); a non-empty EXDATE list drops data, so it asks
            // first (the make-one-off confirm dialog, 0.13.0 pattern).
            if ui
                .add(egui::Button::new(txt(tr("rec.make_one_off"), 11.0, t.text2)))
                .clicked()
            {
                if ev.exdates.is_empty() {
                    apply_make_one_off(app, ev);
                } else {
                    open_make_one_off_modal(ctx, ev);
                }
            }
        });
    }
    // 0.14.0: a one-off event becomes the master of a new series — the
    // “Make it repeat…” action opens the frequency / day / interval surface
    // and persists the new RRULE through the existing event-update path
    // (recurring events instead carry the 0.9.0 skip/end actions above).
    if !ev.is_recurring() {
        ui.horizontal(|ui| {
            if ui
                .add(egui::Button::new(txt(tr("rec.make_recurring"), 11.0, t.accent)))
                .clicked()
            {
                open_make_recurring_modal(ctx, app, ev);
            }
        });
    }
    if let Some(loc) = ev.location.as_deref().filter(|s| !s.trim().is_empty()) {
        let maps = ev.maps_url();
        detail_row(ui, t, RowIcon::Painted(DetailGlyph::Pin), |ui| {
            ui.add(egui::Label::new(txt(loc.to_string(), 11.5, t.text)).wrap());
            if let Some(u) = maps {
                if ui
                    .small_button(txt(tr("open_map"), 10.5, t.accent))
                    .clicked()
                {
                    crate::open_browser(&u);
                }
            }
        });
    }
    // Bell row: the C4 useDefault inheritance + the snooze ladder, restyled
    // under the icon with the two new text states.
    detail_row(ui, t, RowIcon::Painted(DetailGlyph::Bell), |ui| {
        let use_default_id = egui::Id::unique(("use_default_reminders", ev.id.as_str()));
        let mut use_default = ctx
            .data_mut(|d| d.get_persisted::<bool>(use_default_id))
            .unwrap_or(true); // DEFAULT ON
        if ui
            .checkbox(
                &mut use_default,
                txt(tr("reminder_editor.use_default"), 10.5, t.text2),
            )
            .changed()
        {
            ctx.data_mut(|d| d.insert_persisted(use_default_id, use_default));
        }
        let display = effective_reminders(app, ev, use_default);
        for (ri, r) in display.iter().enumerate() {
            let method = if r.method == gcalendar_core::models::ReminderMethod::Email {
                "reminder.email"
            } else {
                "reminder.popup"
            };
            ui.horizontal(|ui| {
                ui.label(txt(
                    format!("{} {} · {}", r.amount, unit_name(app, r.unit), tr(method)),
                    11.0,
                    t.text2,
                ));
                if ui
                    .small_button(txt(tr("snooze"), 10.5, t.accent))
                    .clicked()
                {
                    // one ladder step per press: 1 → 5 → 10 → 30 minutes,
                    // stored per dedupe key (FR-8).
                    let minutes = app.snooze_press(ev, ri);
                    let tpl = gcalendar_i18n::tr(&app.locale, "status.snoozed").unwrap_or_default();
                    app.status_line = gcalendar_i18n::fmt_msg(
                        &tpl,
                        &[
                            &gcalendar_i18n::tr(&app.locale, "snooze").unwrap_or_default(),
                            &minutes.to_string(),
                        ],
                    );
                }
            });
        }
        if display.is_empty() {
            ui.label(txt(
                if use_default {
                    tr("detail.using_calendar_default")
                } else {
                    tr("detail.no_reminders")
                },
                11.0,
                t.muted,
            ));
        } else if use_default {
            ui.label(txt(tr("detail.using_calendar_default"), 10.5, t.muted));
        }
        // D35: with the calendar defaults overridden (useDefault OFF) the
        // reminder list becomes editable per-event rows; with it ON the
        // read-only inherited display above stays as-is (no editing).
        if !use_default {
            event_reminders_editor(ctx, ui, app, t, ev);
        }
    });

    // ---- description (pre-wrap) ----
    if let Some(desc) = ev.description.as_deref().filter(|s| !s.trim().is_empty()) {
        ui.separator();
        ui.add_space(4.0);
        ui.add(egui::Label::new(txt(desc.to_string(), 11.5, t.text2)).wrap());
    }

    // ---- organizer + attendees with RSVP chips ----
    if !ev.attendees.is_empty() || ev.organizer.is_some() {
        ui.separator();
        ui.add_space(4.0);
        if let Some(org) = ev.organizer.as_deref().filter(|s| !s.trim().is_empty()) {
            ui.label(txt(format!("{}: {}", tr("detail.organizer"), org), 11.0, t.muted));
        }
        for a in &ev.attendees {
            let name = a.display_name.clone().unwrap_or_else(|| a.email.clone());
            let suffix = if is_self_attendee(&a.email, me.as_deref()) {
                format!(" {}", tr("detail.self_suffix"))
            } else {
                String::new()
            };
            let tone = rsvp_tone(a.response_status.as_deref());
            let (fg, bg, border) = rsvp_chip_colors(tone, t);
            ui.horizontal(|ui| {
                ui.add(egui::Label::new(txt(format!("{name}{suffix}"), 11.5, t.text)).truncate());
                detail_chip(ui, t, fg, bg, border, tr(rsvp_chip_key(tone)), "");
            });
        }
    }

    // ---- inline editor (gcalendar edits events inside the panel) ----
    ui.separator();
    if let Some(i) = app.events.iter().position(|e| e.id == ev.id) {
        let mut summary = app.events[i].summary.clone();
        // 0.29.0 (P20): the panel's primary input — frameless, larger text,
        // and a 2 px accent underline across the widget's bottom edge (ref
        // underlined-title editor header). Hint text + persist-on-change are
        // unchanged.
        let summary_resp = ui.add(
            egui::TextEdit::singleline(&mut summary)
                .frame(egui::Frame::NONE)
                .desired_width(f32::INFINITY)
                .font(FontId::proportional(15.0))
                .hint_text(gcalendar_i18n::tr(&app.locale, "editor.summary").unwrap_or_default()),
        );
        ui.painter().line(
            vec![
                summary_resp.rect.left_bottom(),
                summary_resp.rect.right_bottom(),
            ],
            Stroke::new(2.0, t.accent),
        );
        // P13: 0.27.0 — focus-visible ring on the modal dialog's primary input.
        draw_focus_ring(ui, summary_resp.rect, summary_resp.has_focus(), t);
        if summary_resp.changed() {
            app.events[i].summary = summary.clone();
            // durable + queued for Google (FR-4 / §5.6 outbox)
            let updated = app.events[i].clone();
            app.persist_event_update(&updated);
        }
        if ui
            .checkbox(&mut app.events[i].all_day, txt(gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default(), 11.0, t.text2))
            .clicked()
        {
            let updated = app.events[i].clone();
            app.persist_event_update(&updated);
            app.status_line = app.build_status_line();
        }
        let mut color = app.events[i].color_id.unwrap_or(7);
        // 0.11.0: the picker shows the effective palette (preset slots 1..=11
        // plus user-defined custom colours 12, 13, …). Custom slots render as
        // their own colour dot with the hex as the hover label; the trailing
        // colour button is the "Add custom color" affordance.
        let palette_now = effective_event_palette(app);
        ui.horizontal_wrapped(|ui| {
            for (n, hex) in palette_now.iter() {
                let n = *n;
                let label = if color == n { "●" } else { "○" };
                let is_custom = n >= palette::FIRST_CUSTOM_ID;
                let resp = if is_custom {
                    ui.selectable_label(color == n, label).on_hover_text(hex.clone())
                } else {
                    ui.selectable_label(color == n, color_name(&app.locale, n))
                };
                if resp.clicked() {
                    color = n;
                    app.events[i].color_id = Some(n);
                    let updated = app.events[i].clone();
                    app.persist_event_update(&updated);
                }
            }
            // Add custom colour — egui's SRGB button opens the full picker;
            // any change appends the hex to `custom_colors` (dedup) and
            // selects the new palette id for this event.
            let mut srgb = [0xD5u8, 0x00, 0x00];
            let add = egui::widgets::color_picker::color_edit_button_srgb(ui, &mut srgb)
                .on_hover_text(gcalendar_i18n::tr(&app.locale, "colors.add_custom").unwrap_or_default());
            if add.changed()
                && let Some(new_id) = add_custom_event_color(app, &color32_to_hex(Color32::from_rgb(srgb[0], srgb[1], srgb[2])))
            {
                color = new_id;
                app.events[i].color_id = Some(new_id);
                let updated = app.events[i].clone();
                app.persist_event_update(&updated);
            }
        });
        // 0.4.2: presets row — a click fills the edited slot with the preset's
        // primary colour (slot 0 → palette slot 1).
        if presets_row(ui, app, t).is_some() {
            app.events[i].color_id = Some(1);
            let updated = app.events[i].clone();
            app.persist_event_update(&updated);
        }
        // The recurrence builder (task B6): presets + custom + raw hatch over
        // the same `Event.rrule` field and commit path as before.
        recurrence_editor(ui, app, t, ev);
    }
    let motion = match app.animation {
        crate::MotionMode::Full => "motion.full",
        crate::MotionMode::Minimal => "motion.minimal",
        // P14: the OS-resolved reduced tier (never user-selectable) reports
        // its own tier name.
        crate::MotionMode::Reduced => "motion.reduced",
        crate::MotionMode::Off => "motion.off",
    };
    let snap_tpl = gcalendar_i18n::tr(&app.locale, "detail.snap_motion").unwrap_or_default();
    ui.label(txt(
        gcalendar_i18n::fmt_msg(
            &snap_tpl,
            &[
                &app.snap_minutes.to_string(),
                &gcalendar_i18n::tr(&app.locale, motion).unwrap_or_default(),
            ],
        ),
        10.5,
        t.muted,
    ));
    if let Some(cf) =
        app.conflicts.iter().find(|c| c.entity == format!("event:{}", ev.id)).cloned()
    {
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "conflict.title").unwrap_or_default(), 11.0, t.now));
        let reason = conflict_reason(&app.locale, &cf.reason);
        ui.label(txt(reason, 11.0, t.muted));
        ui.horizontal(|ui| {
            if ui.small_button(txt(gcalendar_i18n::tr(&app.locale, "conflict.restore").unwrap_or_default(), 11.0, t.accent)).clicked() {
                // push the stored local copy back through the outbox, then drop
                // the record for good (FR-18)
                app.resolve_conflict(&cf.id, true);
            }
            if ui.small_button(txt(gcalendar_i18n::tr(&app.locale, "conflict.dismiss").unwrap_or_default(), 11.0, t.muted)).clicked() {
                app.resolve_conflict(&cf.id, false);
            }
        });
    }

    // ---- 0.13.0: save-this-event-as-template ----
    // Inline name field + Save pill: on save the event snapshot goes through
    // `save_event_as_template` (status line confirms) and the field + open
    // flag collapse again. State is egui-persisted so the draft survives the
    // per-frame redraw.
    {
        let open_id = egui::Id::unique(("detail_save_template_open", ev.id.as_str()));
        let name_id = egui::Id::unique(("detail_save_template_name", ev.id.as_str()));
        let mut save_template_open = ctx
            .data_mut(|d| d.get_persisted::<bool>(open_id))
            .unwrap_or(false);
        let mut save_template_name = ctx
            .data_mut(|d| d.get_persisted::<String>(name_id))
            .unwrap_or_default();
        ui.add_space(4.0);
        if ui
            .add(egui::Button::new(txt(tr("templates.save_event"), 11.5, t.accent)))
            .clicked()
        {
            save_template_open = !save_template_open;
            if save_template_open && save_template_name.trim().is_empty() {
                save_template_name = ev.summary.clone();
            }
        }
        if save_template_open {
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut save_template_name)
                        .hint_text(tr("templates.name_prompt"))
                        .desired_width(200.0),
                );
                let save_resp = ui.add_enabled(
                    !save_template_name.trim().is_empty(),
                    egui::Button::new(txt(tr("templates.save"), 11.0, t.accent)).corner_radius(10.0),
                );
                if save_resp.clicked() && app.save_event_as_template(ev, &save_template_name) {
                    save_template_open = false;
                    save_template_name.clear();
                }
                if ui
                    .add(egui::Button::new(txt(tr("calendars.delete_cancel"), 11.0, t.text2)))
                    .clicked()
                {
                    save_template_open = false;
                    save_template_name.clear();
                }
            });
        }
        ctx.data_mut(|d| d.insert_persisted(open_id, save_template_open));
        ctx.data_mut(|d| d.insert_persisted(name_id, save_template_name));
    }

    // ---- footer: own RSVP chip (read-only) + the editor pill ----
    // No RSVP write path exists in gcalendar (the outbox carries no attendee
    // changes and no `responseStatus` op), so the Yes/Maybe/No pills are not
    // faked: the footer shows the signed-in user's current response as a
    // read-only chip and the editor pill as the primary action. Wiring a real
    // `events.respond` op is the documented follow-up.
    ui.separator();
    ui.horizontal(|ui| {
        if let Some(status) = own {
            let tone = rsvp_tone(Some(status));
            let (fg, bg, border) = rsvp_chip_colors(tone, t);
            detail_chip(ui, t, fg, bg, border, tr(rsvp_chip_key(tone)), "");
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(
                    egui::Button::new(txt(tr("detail.view_full_details"), 12.0, t.on_accent_container))
                        .fill(t.accent_container)
                        .stroke(Stroke::new(1.0, t.accent))
                        .corner_radius(15.0),
                )
                .clicked()
            {
                app.selected = Some(ev.id.clone());
                app.selected_occurrence = Some(occurrence_to_act_on(app.selected_occurrence, ev));
                app.editor_open = true;
            }
        });
    });
}

/// Milliseconds since the Unix epoch (the copy-pill timestamp).
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// One painted glyph of the detail panel. The bundled fonts (Ubuntu-Light +
/// Hack + egui-icons) carry no pencil / trash / lock / clock / pin / bell
/// glyph — verified against the TTF `cmap` tables — so these are painted as
/// line art instead of text glyphs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DetailGlyph {
    Pencil,
    Copy,
    Trash,
    Close,
    Lock,
    Clock,
    Pin,
    Bell,
}

/// Row icon: a painted [`DetailGlyph`], or a text glyph the bundled monospace
/// font does carry (e.g. '↻' for the recurrence row).
#[derive(Clone, Copy)]
enum RowIcon {
    Painted(DetailGlyph),
    Text(&'static str, f32),
}

/// Paints one [`DetailGlyph`] into `r` as line art, centred on the rect.
fn draw_detail_glyph(p: &egui::Painter, r: Rect, glyph: DetailGlyph, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let pt = |x: f32, y: f32| Pos2::new(r.min.x + x * r.width(), r.min.y + y * r.height());
    let unit = r.width().min(r.height());
    match glyph {
        DetailGlyph::Close => {
            p.line_segment([pt(0.25, 0.25), pt(0.75, 0.75)], stroke);
            p.line_segment([pt(0.25, 0.75), pt(0.75, 0.25)], stroke);
        }
        DetailGlyph::Pencil => {
            // body: closed parallelogram + a divider across the tip
            p.add(egui::Shape::convex_polygon(
                vec![pt(0.22, 0.78), pt(0.62, 0.26), pt(0.76, 0.40), pt(0.36, 0.92)],
                Color32::TRANSPARENT,
                stroke,
            ));
            p.line_segment([pt(0.56, 0.34), pt(0.70, 0.48)], stroke);
        }
        DetailGlyph::Copy => {
            // two offset sheets (lucide "copy"): the back sheet's visible
            // top-left corner, then the full front sheet
            p.line_segment([pt(0.17, 0.67), pt(0.17, 0.17)], stroke);
            p.line_segment([pt(0.17, 0.17), pt(0.58, 0.17)], stroke);
            p.line_segment([pt(0.58, 0.17), pt(0.58, 0.33)], stroke);
            p.rect_stroke(
                Rect::from_two_pos(pt(0.33, 0.33), pt(0.83, 0.83)),
                2.0,
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        DetailGlyph::Trash => {
            p.line_segment([pt(0.18, 0.26), pt(0.82, 0.26)], stroke); // lid
            p.line_segment([pt(0.40, 0.26), pt(0.40, 0.16)], stroke); // handle
            p.line_segment([pt(0.40, 0.16), pt(0.60, 0.16)], stroke);
            p.line_segment([pt(0.60, 0.16), pt(0.60, 0.26)], stroke);
            p.line_segment([pt(0.28, 0.26), pt(0.34, 0.86)], stroke); // body
            p.line_segment([pt(0.72, 0.26), pt(0.66, 0.86)], stroke);
            p.line_segment([pt(0.34, 0.86), pt(0.66, 0.86)], stroke);
            p.line_segment([pt(0.45, 0.38), pt(0.47, 0.74)], stroke); // ribs
            p.line_segment([pt(0.55, 0.38), pt(0.53, 0.74)], stroke);
        }
        DetailGlyph::Lock => {
            p.rect_stroke(
                Rect::from_two_pos(pt(0.26, 0.44), pt(0.74, 0.86)),
                2.0,
                stroke,
                egui::StrokeKind::Middle,
            );
            p.line_segment([pt(0.36, 0.44), pt(0.36, 0.28)], stroke); // shackle
            p.line_segment([pt(0.36, 0.28), pt(0.64, 0.28)], stroke);
            p.line_segment([pt(0.64, 0.28), pt(0.64, 0.44)], stroke);
            p.circle_filled(pt(0.5, 0.63), 0.07 * unit, color); // keyhole
        }
        DetailGlyph::Clock => {
            let c = pt(0.5, 0.5);
            p.circle_stroke(c, 0.38 * unit, stroke);
            p.line_segment([c, pt(0.5, 0.24)], stroke);
            p.line_segment([c, pt(0.68, 0.5)], stroke);
        }
        DetailGlyph::Pin => {
            let c = pt(0.5, 0.36);
            p.circle_stroke(c, 0.20 * unit, stroke);
            p.line_segment([pt(0.36, 0.50), pt(0.5, 0.88)], stroke);
            p.line_segment([pt(0.64, 0.50), pt(0.5, 0.88)], stroke);
            p.circle_filled(c, 0.07 * unit, color);
        }
        DetailGlyph::Bell => {
            p.line_segment([pt(0.5, 0.12), pt(0.5, 0.22)], stroke); // knob
            p.line_segment([pt(0.5, 0.22), pt(0.30, 0.62)], stroke); // dome
            p.line_segment([pt(0.5, 0.22), pt(0.70, 0.62)], stroke);
            p.line_segment([pt(0.24, 0.62), pt(0.76, 0.62)], stroke); // rim
            p.circle_filled(pt(0.5, 0.76), 0.07 * unit, color); // clapper
        }
    }
}

/// A 22×22 icon button: painted glyph, hover surface, accessible hover text.
/// Returns true on click.
fn detail_icon_button(
    ui: &mut egui::Ui,
    t: &Tokens,
    glyph: DetailGlyph,
    color: Color32,
    hover: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, t.hover);
    }
    draw_detail_glyph(ui.painter(), rect.shrink(4.0), glyph, color);
    resp.on_hover_text(hover).clicked()
}

/// One info row: 16 px icon column + wrapping content.
fn detail_row(ui: &mut egui::Ui, t: &Tokens, icon: RowIcon, body: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal_top(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
        match icon {
            RowIcon::Painted(g) => draw_detail_glyph(ui.painter(), rect, g, t.muted),
            RowIcon::Text(ch, size) => {
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    ch,
                    FontId::monospace(size),
                    t.muted,
                );
            }
        }
        ui.add_space(2.0);
        ui.vertical(body);
    });
}

/// A rounded status pill (pending chips, RSVP chips). `hover` (empty = none)
/// attaches a tooltip to the pill's label.
fn detail_chip(
    ui: &mut egui::Ui,
    _t: &Tokens,
    fg: Color32,
    bg: Color32,
    border: Color32,
    label: String,
    hover: &str,
) {
    egui::Frame::NONE
        .fill(bg)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(9.0)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            let label = ui.label(txt(label, 10.5, fg));
            if !hover.is_empty() {
                label.on_hover_text(hover);
            }
        });
}

/// Task D10 delete: tombstone the local row through the existing upsert path
/// and queue the Google `delete` op the sync engine already executes
/// (`crates/sync`: `("event","delete")` → `event_delete`, with the B9
/// guest-safe `sendUpdates` rule). The op carries the Google event id as
/// `entity_id` and the calendar's external id, mirroring how the reference
/// Tauri delete queues its op. Local-only events (no external id) tombstone
/// without an op — nothing to push. The row leaves `app.events` immediately
/// so the panel closes; `list_events` filters tombstones on the next reload.
/// 0.15.0: the undo toast's `message_key` is a parameter — the detail-panel
/// trash keeps `detail.event_deleted` (unchanged), the recurring-series
/// confirm dialog passes `events.series_deleted_undo`. Both share the same
/// persistence + outbox revert via [`revert_deleted_event`].
pub fn delete_event_from_detail(
    app: &mut GCalendarApp,
    ev: &Event,
    toast_key: &'static str,
) {
    let restore = ev.clone();
    let mut tomb = ev.clone();
    tomb.deleted_at = Some(Utc::now());
    if let Some(db) = app.db.as_ref()
        && db.upsert_event(&tomb).is_ok()
    {
        if let Some(ext) = ev.external_id.as_deref() {
            let cal_ext = app
                .calendars
                .iter()
                .find(|c| c.id == ev.calendar_id)
                .and_then(|c| c.external_id.clone())
                .unwrap_or_else(|| ev.calendar_id.clone());
            let payload = serde_json::json!({ "calendarId": cal_ext });
            let _ = db.enqueue(
                &ev.account_id,
                "event",
                ext,
                "delete",
                &format!("op-{}-delete", ev.id),
                Some(&payload.to_string()),
                None,
                0,
            );
        }
    }
    app.events.retain(|e| e.id != ev.id);
    app.selected = None;
    app.selected_occurrence = None;
    app.editor_open = false;
    app.status_line = app.build_status_line();
    push_undo_toast(app, toast_key, move |app| {
        revert_deleted_event(app, &restore);
    });
}

/// Shared undo revert for a deleted event (0.15.0): put the row back
/// tombstone-cleared, drop the queued Google `delete` op (otherwise the
/// next sync would erase the restored row remotely), and re-enqueue the
/// restored row's own `update` op — the exact outbox state a one-off
/// delete + undo leaves. The recurring-series undo runs this same body, so
/// both toasts end on identical outbox rows.
pub fn revert_deleted_event(app: &mut GCalendarApp, restore: &Event) {
    let restored = restore_deleted_event_in(&mut app.events, restore);
    // Drop the queued delete op before the restored row's own update op,
    // or the next sync would erase it from Google again.
    if let Some(ext) = restored.external_id.clone()
        && let Some(db) = app.db.as_ref()
        && let Ok(ops) = db.pending_ops(&restored.account_id)
    {
        let narrowed: Vec<_> = ops
            .into_iter()
            .map(|(seq, entity, entity_id, action, ..)| (seq, entity, entity_id, action))
            .collect();
        for seq in cancel_delete_op_seqs(&narrowed, &ext) {
            let _ = db.complete_op(seq);
        }
    }
    app.persist_event_update(&restored);
    app.status_line = app.build_status_line();
}

/// 0.10.0: duplicate the open event in one click (detail panel Copy glyph).
/// The copy is an independent local event under a fresh `local-dup-{n}` id
/// (the shared [`next_local_dup_id`] helper: scan-from-1 over the taken
/// event ids, so a second duplicate in the same session — or after a
/// restart, when the persisted rows are reloaded into `events` — gets the
/// next free slot and can never collide, 0.16.0):
/// title + localized suffix, `start` shifted to the next occurrence unit of
/// the event's recurrence (core `duplicate_shift`: weekly +7 d, monthly
/// +1 mo with end-of-month clamp, daily +1 d, yearly +1 y, none +1 d) with
/// the original duration preserved, every other field (location,
/// description, color, calendar, reminders, RRULE/EXDATE/RDATE) copied.
/// The original stays untouched. The copy goes through the same persist
/// path as Quick-Add (`persist_event`: local row + outbox `insert` for
/// Google accounts) and becomes the selection, so it shows in the detail
/// panel and grid immediately.
pub fn duplicate_event_from_detail(app: &mut GCalendarApp, ev: &Event) {
    let taken: Vec<String> = app.events.iter().map(|e| e.id.clone()).collect();
    let id = next_local_dup_id(&taken);
    let suffix = gcalendar_i18n::tr(&app.locale, "event.duplicate_suffix")
        .unwrap_or_else(|| "(copy)".to_string());
    let copy = gcalendar_core::recurrence::duplicate_event(ev, &id, &suffix);
    app.persist_event(&copy);
    app.events.push(copy);
    app.selected = Some(id);
    app.editor_open = false;
    app.status_line = app.build_status_line();
}

/// 0.16.0: apply the make-it-one-off conversion to the event — both the
/// direct detail-panel action (no skipped occurrences, lossless for the
/// event itself) and the confirm dialog's Confirm pill (EXDATEs dropped,
/// made explicit by the dialog). Clears the RRULE + EXDATEs through the
/// pure core [`make_one_off`] helper (a no-op `false` when the event
/// carries no rule) and persists through the existing event-update path.
pub fn apply_make_one_off(app: &mut GCalendarApp, ev: &Event) {
    if let Some(i) = app.events.iter().position(|e| e.id == ev.id)
        && make_one_off(&mut app.events[i])
    {
        let updated = app.events[i].clone();
        app.persist_event_update(&updated);
        app.status_line = app.build_status_line();
    }
}

/// The reminders the Bell row displays: the calendar defaults when the useDefault
/// checkbox is ON and the calendar row/store provides them, otherwise the
/// event's own list (display inheritance only — the event row keeps its own
/// list untouched).
fn effective_reminders(app: &GCalendarApp, ev: &Event, use_default: bool) -> Vec<Reminder> {
    if !use_default {
        return ev.reminders.clone();
    }
    if let Some(cal) = app.calendars.iter().find(|c| c.id == ev.calendar_id) {
        if let Some(db) = &app.db {
            if let Ok(Some((timed, all_day))) = db.calendar_default_reminders(&cal.id) {
                return if ev.all_day { all_day } else { timed };
            }
        }
    }
    ev.reminders.clone()
}

/// D35: transient state for the event detail's inline reminder editor (the
/// Bell row, useDefault OFF). egui-persisted per event id — the same pattern
/// as the `use_default_reminders` flag in the Bell row. While `dirty` is
/// false the rows mirror the stored `Event.reminders` every frame (an
/// external change, e.g. a sync pull, stays visible); the first
/// edit/add/remove flips `dirty` and the rows become the edit buffer until
/// Save — after a successful save the mirror resumes on the new state.
#[derive(Clone, Default)]
struct EventReminderDrafts {
    rows: Vec<ReminderDraft>,
    dirty: bool,
    error: Option<String>,
    saved_flash: bool,
}

/// D35: the per-event reminder cap — the same bound `Event::validate`
/// enforces (crates/core models.rs). Note: the calendar-defaults modal keeps
/// its pre-existing (uncapped) add behavior; aligning it is a noted
/// follow-up, out of D35's scope.
const EVENT_REMINDER_MAX: usize = 5;

/// D35: the save-path guard — convert the editor rows into the stored
/// reminder list, enforcing the 5-row cap. `Err` carries the i18n key for
/// the error line. Pure — unit-tested.
fn plan_event_reminders_save(rows: &[ReminderDraft]) -> Result<Vec<Reminder>, &'static str> {
    if rows.len() > EVENT_REMINDER_MAX {
        return Err("validation.reminders_max");
    }
    Ok(rows
        .iter()
        .map(|d| Reminder {
            method: d.method,
            amount: d.amount,
            unit: d.unit,
        })
        .collect())
}

/// D35: the inline per-event reminder editor under the Bell row (rendered
/// only while the useDefault checkbox is OFF — per-event overrides). The
/// rows reuse the `ReminderEditorModal` row pattern (amount + unit + method
/// + remove, add button below) as a *parallel* editor: the calendar modal's
/// rows are interleaved with its two-section modal chrome and staged-sync
/// logic, so factoring a shared helper would mean refactoring D11/C4 code
/// for no behavioral gain here (noted in the task report).
///
/// Save goes through the event's normal persist path with
/// `sendUpdates=none` (see `GCalendarApp::persist_event_reminders`): the
/// minimal PATCH body touches nothing but `reminders` remotely and never
/// notifies attendees. The read-only list above stays the snooze surface
/// for the stored reminders. Esc is the detail panel's own (inline editing —
/// no new overlay slot in the Esc cascade).
fn event_reminders_editor(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    ev: &Event,
) {
    // cloned up front (the `detail()` pattern): the `tr` closure must not
    // hold a borrow of `app` across the save block's mutable use below.
    let locale = app.locale.clone();
    let tr = |k: &str| {
        gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string())
    };
    let id = egui::Id::unique(("event_reminder_drafts", ev.id.as_str()));
    let mut drafts = ctx
        .data_mut(|d| d.get_persisted::<EventReminderDrafts>(id))
        .unwrap_or_default();
    // Mirror the stored rows while untouched.
    if !drafts.dirty {
        drafts.rows = ev
            .reminders
            .iter()
            .map(|r| ReminderDraft {
                amount: r.amount,
                unit: r.unit,
                method: r.method,
            })
            .collect();
        drafts.error = None;
    }

    ui.add_space(4.0);
    let mut edited = false;
    let mut remove_idx: Option<usize> = None;
    for (i, draft) in drafts.rows.iter_mut().enumerate() {
        ui.horizontal(|ui| {
            let mut amount_str = draft.amount.to_string();
            if ui
                .add(
                    egui::TextEdit::singleline(&mut amount_str)
                        .desired_width(48.0)
                        .hint_text("15"),
                )
                .changed()
                && let Ok(v) = amount_str.parse::<i64>()
                && (0..=40320).contains(&v)
            {
                draft.amount = v;
                edited = true;
            }
            egui::ComboBox::from_id_salt(("event_reminder_unit", i))
                .selected_text(unit_name(app, draft.unit))
                .show_ui(ui, |ui| {
                    for u in [
                        ReminderUnit::Minute,
                        ReminderUnit::Hour,
                        ReminderUnit::Day,
                        ReminderUnit::Week,
                    ] {
                        if ui.selectable_value(&mut draft.unit, u, unit_name(app, u)).changed() {
                            edited = true;
                        }
                    }
                });
            egui::ComboBox::from_id_salt(("event_reminder_method", i))
                .selected_text(
                    if draft.method == gcalendar_core::models::ReminderMethod::Email {
                        tr("reminder_editor.method_email")
                    } else {
                        tr("reminder_editor.method_popup")
                    },
                )
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(
                            &mut draft.method,
                            gcalendar_core::models::ReminderMethod::Popup,
                            tr("reminder_editor.method_popup"),
                        )
                        .changed()
                    {
                        edited = true;
                    }
                    if ui
                        .selectable_value(
                            &mut draft.method,
                            gcalendar_core::models::ReminderMethod::Email,
                            tr("reminder_editor.method_email"),
                        )
                        .changed()
                    {
                        edited = true;
                    }
                });
            if ui
                .small_button(txt(tr("reminder_editor.remove"), 11.0, t.now))
                .clicked()
            {
                remove_idx = Some(i);
            }
        });
    }
    if let Some(idx) = remove_idx {
        drafts.rows.remove(idx);
        edited = true;
    }
    if edited {
        drafts.dirty = true;
    }

    // Add row — disabled at the 5-row cap (Event::validate's bound), with
    // the bound surfaced instead of a dead button.
    let at_cap = drafts.rows.len() >= EVENT_REMINDER_MAX;
    if ui
        .add_enabled(
            !at_cap,
            egui::Button::new(txt(tr("reminder_editor.add"), 11.0, t.accent)),
        )
        .clicked()
    {
        drafts.rows.push(ReminderDraft::default());
        drafts.dirty = true;
    }
    if at_cap {
        ui.add_space(2.0);
        ui.add(
            egui::Label::new(txt(tr("validation.reminders_max"), 10.5, t.muted)).wrap(),
        );
    }

    // Save: enforce the cap once more (defense in depth), then the event's
    // normal persist + outbox path with sendUpdates=none.
    if ui
        .button(txt(tr("reminder_editor.save"), 12.0, t.accent))
        .clicked()
    {
        match plan_event_reminders_save(&drafts.rows) {
            Err(key) => drafts.error = Some(tr(key)),
            Ok(reminders) => {
                if let Some(i) = app.events.iter().position(|e| e.id == ev.id) {
                    app.events[i].reminders = reminders;
                    let updated = app.events[i].clone();
                    app.persist_event_reminders(&updated);
                    drafts.dirty = false;
                    drafts.error = None;
                    drafts.saved_flash = true;
                    app.status_line = gcalendar_i18n::tr(&app.locale, "reminder_editor.saved")
                        .unwrap_or_default();
                }
            }
        }
    }

    if let Some(error) = drafts.error.clone() {
        ui.add_space(2.0);
        ui.add(egui::Label::new(txt(error, 11.0, t.now)).wrap());
    }
    if drafts.saved_flash {
        ui.label(txt(tr("reminder_editor.saved"), 11.0, t.accent));
        drafts.saved_flash = false;
    }

    ctx.data_mut(|d| d.insert_persisted(id, drafts));
}

/// Tempora's schedule line (EventDetailDrawer.svelte:44-64): all-day spans show
/// the date range (a single day shows "date · all day"), timed events show
/// "date · hm – hm" and both ends across midnight.
fn schedule_text(app: &GCalendarApp, ev: &Event) -> String {
    let day = |d: &DateTime<Utc>| gcalendar_core::policy::local_date(app.display_tz.as_deref(), d);
    if ev.all_day {
        let start_day = day(&ev.start);
        let end_inc = day(&ev.end) - chrono::Duration::days(1);
        if end_inc <= start_day {
            format!(
                "{} · {}",
                gcalendar_i18n::format_date(&app.locale, &start_day),
                gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default()
            )
        } else {
            format!(
                "{} – {}",
                gcalendar_i18n::format_date(&app.locale, &start_day),
                gcalendar_i18n::format_date(&app.locale, &end_inc)
            )
        }
    } else {
        let sd = day(&ev.start);
        let ed = day(&ev.end);
        if sd == ed {
            format!(
                "{} · {} – {}",
                gcalendar_i18n::format_date(&app.locale, &sd),
                app.hm(&ev.start),
                app.hm(&ev.end)
            )
        } else {
            format!(
                "{} {} – {} {}",
                gcalendar_i18n::format_date(&app.locale, &sd),
                app.hm(&ev.start),
                gcalendar_i18n::format_date(&app.locale, &ed),
                app.hm(&ev.end)
            )
        }
    }
}

/// RSVP chip tone from a Google wire status (`accepted` / `declined` /
/// `tentative` / `needsAction`); `None` and anything unknown read as the
/// neutral "needs action" chip.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RsvpTone {
    Accepted,
    Declined,
    Tentative,
    NeedsAction,
}

fn rsvp_tone(status: Option<&str>) -> RsvpTone {
    match status
        .map(|s| s.trim().to_ascii_lowercase())
        .as_deref()
    {
        Some("accepted") => RsvpTone::Accepted,
        Some("declined") => RsvpTone::Declined,
        Some("tentative") => RsvpTone::Tentative,
        _ => RsvpTone::NeedsAction,
    }
}

fn rsvp_chip_key(tone: RsvpTone) -> &'static str {
    match tone {
        RsvpTone::Accepted => "detail.rsvp_accepted",
        RsvpTone::Declined => "detail.rsvp_declined",
        RsvpTone::Tentative => "detail.rsvp_tentative",
        RsvpTone::NeedsAction => "detail.rsvp_needs_action",
    }
}

/// RSVP chip colours: accepted = success, declined = danger, tentative =
/// warning, everything else neutral (Tempora EventDetailDrawer.svelte:298-304).
fn rsvp_chip_colors(tone: RsvpTone, t: &Tokens) -> (Color32, Color32, Color32) {
    match tone {
        RsvpTone::Accepted => (t.success, t.success_bg, t.success_border),
        RsvpTone::Declined => (t.danger, t.danger_bg, t.danger_border),
        RsvpTone::Tentative => (t.warning, t.warning_bg, t.warning_border),
        RsvpTone::NeedsAction => (t.muted, t.surface, t.border),
    }
}

/// "(you)" matching: the attendee is the signed-in account when the emails
/// agree case-insensitively; without an account email nothing is "you".
fn is_self_attendee(email: &str, me: Option<&str>) -> bool {
    me.is_some_and(|m| !m.trim().is_empty() && m.eq_ignore_ascii_case(email.trim()))
}

/// The signed-in user's own response status on this event (the attendee row
/// whose email matches the account), if any.
fn own_response_status<'a>(attendees: &'a [Attendee], me: Option<&str>) -> Option<&'a str> {
    attendees
        .iter()
        .find(|a| is_self_attendee(&a.email, me))
        .and_then(|a| a.response_status.as_deref())
}

/// The 20 px title gets a line-through when the signed-in user declined the
/// invitation (Tempora EventDetailDrawer.svelte:146).
fn title_struck(own: Option<&str>) -> bool {
    rsvp_tone(own) == RsvpTone::Declined
}

/// One pending outbox row as the detail panel sees it: the op action plus
/// whether the payload carries an explicit queued `sendUpdates` choice (B9).
#[derive(Clone, Debug, PartialEq, Eq)]
struct PendingOpView {
    action: String,
    send_updates_queued: bool,
}

/// Pure: which `sync_queue` rows belong to this event (by local id or Google
/// id), in queue order. The panel turns the list into the warning pending
/// chip; the per-row `send_updates_queued` flag records whether a guest
/// notification choice is waiting in the same queue.
fn pending_ops_for_event(
    ops: &[(String, String, String, Option<String>)], // (entity, entity_id, action, payload_json)
    event_id: &str,
    external_id: Option<&str>,
) -> Vec<PendingOpView> {
    ops.iter()
        .filter(|(entity, entity_id, _, _)| {
            entity == "event"
                && (entity_id == event_id
                    || external_id.is_some_and(|x| x == entity_id))
        })
        .map(|(_, _, action, payload)| PendingOpView {
            action: action.clone(),
            send_updates_queued: payload
                .as_deref()
                .and_then(|p| serde_json::from_str::<serde_json::Value>(p).ok())
                .and_then(|v| {
                    v.get("sendUpdates")
                        .and_then(|s| s.as_str())
                        .map(|s| !s.trim().is_empty())
                })
                .unwrap_or(false),
        })
        .collect()
}

/// The "Copied" pill state: true while the last copy happened less than
/// [`DETAIL_COPIED_MS`] ago.
fn copied_active(stored_ms: Option<i64>, now: i64) -> bool {
    stored_ms.is_some_and(|t| now.saturating_sub(t) < DETAIL_COPIED_MS)
}

#[cfg(test)]
mod detail_tests {
    use super::*;

    /// 0.9.0: occurrence actions target `selected_occurrence` when present;
    /// the master start is the last-resort fallback (no selection, or a
    /// stale instant earlier than the master).
    #[test]
    fn occurrence_to_act_on_prefers_selected_and_falls_back_to_master() {
        let master: DateTime<Utc> = "2026-12-13T09:00:00Z".parse().unwrap();
        let ev = Event {
            id: "ev-occ".into(),
            account_id: "a1".into(),
            calendar_id: "c1".into(),
            external_id: None,
            source_key: None,
            summary: "Weekly".into(),
            description: None,
            location: None,
            start: master,
            end: "2026-12-13T10:00:00Z".parse().unwrap(),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: Some("FREQ=WEEKLY;BYDAY=SU".into()),
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: gcalendar_core::models::EventStatus::Confirmed,
            visibility: gcalendar_core::models::Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        };
        let occ: DateTime<Utc> = "2026-12-27T09:00:00Z".parse().unwrap();
        assert_eq!(occurrence_to_act_on(Some(occ), &ev), occ);
        // No occurrence recorded → master start.
        assert_eq!(occurrence_to_act_on(None, &ev), master);
        // Stale/foreign instant before the master is not trusted.
        let stale: DateTime<Utc> = "2025-01-01T00:00:00Z".parse().unwrap();
        assert_eq!(occurrence_to_act_on(Some(stale), &ev), master);
    }

    fn att(email: &str, status: Option<&str>) -> Attendee {
        Attendee {
            email: email.into(),
            display_name: None,
            response_status: status.map(str::to_string),
            optional: false,
        }
    }

    #[test]
    fn rsvp_tone_maps_the_google_wire_statuses() {
        assert_eq!(rsvp_tone(Some("accepted")), RsvpTone::Accepted);
        assert_eq!(rsvp_tone(Some("declined")), RsvpTone::Declined);
        assert_eq!(rsvp_tone(Some("tentative")), RsvpTone::Tentative);
        assert_eq!(rsvp_tone(Some("needsAction")), RsvpTone::NeedsAction);
        // case-insensitive; unknown and missing read as the neutral chip
        assert_eq!(rsvp_tone(Some("ACCEPTED")), RsvpTone::Accepted);
        assert_eq!(rsvp_tone(Some("bogus")), RsvpTone::NeedsAction);
        assert_eq!(rsvp_tone(None), RsvpTone::NeedsAction);
    }

    #[test]
    fn rsvp_chip_keys_are_distinct_and_catalogued_in_all_locales() {
        let keys = [
            rsvp_chip_key(RsvpTone::Accepted),
            rsvp_chip_key(RsvpTone::Declined),
            rsvp_chip_key(RsvpTone::Tentative),
            rsvp_chip_key(RsvpTone::NeedsAction),
        ];
        for k in keys {
            assert!(k.starts_with("detail.rsvp_"), "{k}");
        }
        assert_eq!(
            keys.iter().collect::<std::collections::BTreeSet<_>>().len(),
            4,
            "the four tones must own four distinct keys"
        );
        for tag in ["en", "ru", "uk", "de"] {
            for k in keys {
                assert!(gcalendar_i18n::tr(tag, k).is_some(), "{tag} missing {k}");
            }
        }
    }

    #[test]
    fn self_suffix_matches_the_signed_in_account_case_insensitively() {
        assert!(is_self_attendee("Me@Example.com", Some("me@example.com")));
        assert!(!is_self_attendee("other@example.com", Some("me@example.com")));
        assert!(!is_self_attendee("me@example.com", None));
        assert!(!is_self_attendee("me@example.com", Some("   ")));
    }

    #[test]
    fn own_response_and_strikethrough_follow_the_self_attendee() {
        let attendees = vec![att("ana@x", Some("accepted")), att("me@x", Some("declined"))];
        let own = own_response_status(&attendees, Some("me@x"));
        assert_eq!(own, Some("declined"));
        assert!(title_struck(own));
        // a different attendee's status never strikes the title
        assert!(!title_struck(own_response_status(&attendees, Some("ana@x"))));
        // no matching account → no strike
        assert!(!title_struck(own_response_status(&attendees, None)));
    }

    #[test]
    fn pending_ops_match_the_event_by_local_or_google_id() {
        let ops: Vec<(String, String, String, Option<String>)> = vec![
            ("event".into(), "ev-1".into(), "update".into(), None),
            (
                "event".into(),
                "g-9".into(),
                "delete".into(),
                Some(r#"{"sendUpdates":"all"}"#.into()),
            ),
            ("task".into(), "ev-1".into(), "update".into(), None),
            ("event".into(), "other".into(), "insert".into(), None),
        ];
        let mine = pending_ops_for_event(&ops, "ev-1", Some("g-9"));
        assert_eq!(mine.len(), 2);
        assert_eq!(mine[0].action, "update");
        assert!(!mine[0].send_updates_queued);
        assert_eq!(mine[1].action, "delete");
        assert!(mine[1].send_updates_queued);
        // no match → no chips
        assert!(pending_ops_for_event(&ops, "nope", None).is_empty());
        // external-id-only rows (the reference Tauri delete shape) still match
        assert_eq!(pending_ops_for_event(&ops, "local-1", Some("g-9")).len(), 1);
    }

    #[test]
    fn copied_pill_window_is_1800_ms() {
        assert!(!copied_active(None, 5_000));
        assert!(copied_active(Some(4_000), 5_799));
        assert!(!copied_active(Some(4_000), 5_800));
        // backwards clock skew: saturating_sub keeps the pill on, never off
        assert!(copied_active(Some(4_000), 3_000));
    }
}

/// Builds the provider-specific action label from the shared meeting
/// classifier. Brand names stay in Rust (they are product names); the action
/// word itself comes from the localized `join.button` message.
fn conference_join_label(
    provider: gcalendar_core::providers::MeetingProvider,
    join_label: &str,
) -> String {
    use gcalendar_core::providers::MeetingProvider;

    let brand = match provider {
        MeetingProvider::GoogleMeet => "Meet",
        MeetingProvider::MicrosoftTeams => "Teams",
        MeetingProvider::Zoom => "Zoom",
        MeetingProvider::Webex => "Webex",
        MeetingProvider::Slack => "Slack",
        MeetingProvider::Jitsi => "Jitsi",
        MeetingProvider::Whereby => "Whereby",
        MeetingProvider::GoToMeeting => "GoToMeeting",
        MeetingProvider::BlueJeans => "BlueJeans",
        MeetingProvider::Discord => "Discord",
        MeetingProvider::Hangouts => "Hangouts",
        MeetingProvider::MicrosoftLoop => "Loop",
        MeetingProvider::Other => "meeting",
    };
    format!("{join_label} {brand}")
}

#[cfg(test)]
mod conference_join_tests {
    use super::conference_join_label;
    use gcalendar_core::providers::MeetingProvider;

    #[test]
    fn maps_every_provider_to_its_join_label() {
        let cases = [
            (MeetingProvider::GoogleMeet, "Join Meet"),
            (MeetingProvider::MicrosoftTeams, "Join Teams"),
            (MeetingProvider::Zoom, "Join Zoom"),
            (MeetingProvider::Webex, "Join Webex"),
            (MeetingProvider::Slack, "Join Slack"),
            (MeetingProvider::Jitsi, "Join Jitsi"),
            (MeetingProvider::Whereby, "Join Whereby"),
            (MeetingProvider::GoToMeeting, "Join GoToMeeting"),
            (MeetingProvider::BlueJeans, "Join BlueJeans"),
            (MeetingProvider::Discord, "Join Discord"),
            (MeetingProvider::Hangouts, "Join Hangouts"),
            (MeetingProvider::MicrosoftLoop, "Join Loop"),
            (MeetingProvider::Other, "Join meeting"),
        ];
        for (provider, expected) in cases {
            assert_eq!(conference_join_label(provider, "Join"), expected);
        }
    }
}

// ---------------------------------------------------------------------------
// Recurrence builder (task B6): preset chips + custom section + raw-string
// hatch, all writing the canonical RRULE string into `Event.rrule` through
// the existing commit path (`persist_event_update`) — no new model field.
//
// The pure parse/build helpers live in `gcalendar_core::recurrence`; the
// sentence composition lives here because core is locale-neutral (it does
// not depend on gcalendar-i18n, and its docs pin locale-neutral formatting —
// the nlp warnings use the same stable-id-resolved-by-the-shell pattern).
// ---------------------------------------------------------------------------

/// One-line human description of an event's recurrence: "weekly on Fri" /
/// "еженедельно, по пт" / "wöchentlich, Fr" / "weekly on Mon and Wed until
/// 12 Dec 2026", with " · 3 exceptions · 2 added dates" suffixes. Empty rule
/// and no exceptions → "" (the caller shows nothing).
///
/// Unknown tokens ride along verbatim (`RecurrenceParts::extras`) — the
/// description never silently drops anything the rule says. EXDATE/RDATE
/// counts are event fields, not RRULE tokens — the caller passes them.
fn describe_recurrence(
    locale: &str,
    parts: &RecurrenceParts,
    exdates: usize,
    rdates: usize,
) -> String {
    let tr = |k: &str| gcalendar_i18n::tr(locale, k).unwrap_or_else(|| k.to_string());
    let mut segs: Vec<String> = Vec::new();
    // "monthly on the Nth <weekday>": "monthly on the 2nd Fri" /
    // "monatlich am 2. Fr" / "ежемесячно: 2-й пт" (task D31)
    let nth_phrase = |pos: i64, iso: u32| {
        let ordinal = tr(nth_pos_key(pos));
        let day = gcalendar_i18n::weekday_name(locale, &iso_weekday_date(iso));
        gcalendar_i18n::fmt_msg(&tr("rec.monthly_on_nth"), &[&ordinal, &day])
    };
    // 1. frequency phrase — the monthly Nth-weekday / BYMONTHDAY forms
    //    replace the bare word; an interval ≥ 2 uses "every N
    //    days/weeks/months/years"; otherwise the bare freq word.
    let mut phrase = match (parts.freq, parts.bymonthday, parts.byday_nth) {
        (Some(RecurrenceFreq::Monthly), _, Some((pos, iso))) => nth_phrase(pos, iso),
        (Some(RecurrenceFreq::Monthly), Some(d), None) => {
            gcalendar_i18n::fmt_msg(&tr("rec.monthly_on_day"), &[&d.to_string()])
        }
        (Some(freq), _, _) => match parts.interval {
            Some(n) if n > 1 => {
                let key = match freq {
                    RecurrenceFreq::Daily => "rec.every_n_days",
                    RecurrenceFreq::Weekly => "rec.every_n_weeks",
                    RecurrenceFreq::Monthly => "rec.every_n_months",
                    RecurrenceFreq::Yearly => "rec.every_n_years",
                };
                gcalendar_i18n::fmt_msg(&tr(key), &[&n.to_string()])
            }
            _ => tr(match freq {
                RecurrenceFreq::Daily => "rec.freq.daily",
                RecurrenceFreq::Weekly => "rec.freq.weekly",
                RecurrenceFreq::Monthly => "rec.freq.monthly",
                RecurrenceFreq::Yearly => "rec.freq.yearly",
            }),
        },
        // malformed rule (known field, no FREQ): still describe what is there
        (None, Some(d), _) => {
            gcalendar_i18n::fmt_msg(&tr("rec.monthly_on_day"), &[&d.to_string()])
        }
        (None, None, Some((pos, iso))) => nth_phrase(pos, iso),
        (None, None, None) => String::new(),
    };
    // 2. fragments that append to the phrase — the templates own their
    //    separator (" on {}", ", по {}", " × {}", " until {}"); an orphan
    //    fragment (no freq phrase yet) loses its leading separator.
    let mut append = |frag: String| {
        if phrase.is_empty() {
            phrase = frag.trim_start().to_string();
        } else {
            phrase.push_str(&frag);
        }
    };
    if !parts.byday.is_empty() {
        let names: Vec<&str> = parts
            .byday
            .iter()
            .map(|d| gcalendar_i18n::weekday_name(locale, &iso_weekday_date(*d)))
            .collect();
        let days = names.join(&format!(" {} ", tr("rec.and")));
        append(gcalendar_i18n::fmt_msg(&tr("rec.byday.on"), &[&days]));
    }
    if let Some(n) = parts.count {
        append(gcalendar_i18n::fmt_msg(&tr("rec.count_times"), &[&n.to_string()]));
    }
    if let Some(d) = parts.until {
        append(gcalendar_i18n::fmt_msg(
            &tr("rec.until_date"),
            &[&gcalendar_i18n::format_date(locale, &d)],
        ));
    }
    if !phrase.is_empty() {
        segs.push(phrase);
    }
    // 3. verbatim unknown tokens — never silently dropped (pinned)
    if !parts.extras.is_empty() {
        segs.push(parts.extras.join(", "));
    }
    // 4. EXDATE/RDATE counts
    if exdates > 0 {
        segs.push(gcalendar_i18n::fmt_msg(&tr("rec.exceptions"), &[&exdates.to_string()]));
    }
    if rdates > 0 {
        segs.push(gcalendar_i18n::fmt_msg(&tr("rec.added_dates"), &[&rdates.to_string()]));
    }
    segs.join(" · ")
}

/// ISO weekday (1 = Mon … 7 = Sun) → a concrete date for `weekday_name`
/// (anchor: 2026-12-14 is a Monday, same as the i18n tests).
fn iso_weekday_date(iso: u32) -> NaiveDate {
    let monday = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
    monday
        .checked_add_days(chrono::Days::new((iso.clamp(1, 7) - 1) as u64))
        .unwrap_or(monday)
}

/// The builder's date field accepts `YYYY-MM-DD` or `YYYYMMDD`.
fn parse_builder_date(s: &str) -> Option<NaiveDate> {
    let s = s.trim();
    NaiveDate::parse_from_str(s, "%Y-%m-%d")
        .or_else(|_| NaiveDate::parse_from_str(s, "%Y%m%d"))
        .ok()
}

/// The preset dropdown's entries (task D31 parity with the reference RRULE
/// builder: None / Daily / Weekly-anchor / Monthly-by-Nth / Yearly /
/// Weekdays + Custom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum RecurrencePreset {
    None,
    Daily,
    Weekly,
    Every2Weeks,
    MonthlyNth,
    MonthlyDay1,
    Yearly,
    Weekdays,
    Custom,
}

impl RecurrencePreset {
    const ALL: [RecurrencePreset; 9] = [
        Self::None,
        Self::Daily,
        Self::Weekly,
        Self::Every2Weeks,
        Self::MonthlyNth,
        Self::MonthlyDay1,
        Self::Yearly,
        Self::Weekdays,
        Self::Custom,
    ];

    fn label_key(self) -> &'static str {
        match self {
            Self::None => "rec.preset.none",
            Self::Daily => "rec.preset.daily",
            Self::Weekly => "rec.preset.weekly",
            Self::Every2Weeks => "rec.preset.every_2_weeks",
            Self::MonthlyNth => "rec.preset.monthly_nth",
            Self::MonthlyDay1 => "rec.preset.monthly_day_1",
            Self::Yearly => "rec.preset.yearly",
            Self::Weekdays => "rec.preset.weekdays",
            Self::Custom => "rec.custom",
        }
    }

    /// Canonical NLP phrase for a preset (0.4.3): selecting a preset in the
    /// Quick-Add picker fills the recurrence phrase field with it, and the
    /// phrase round-trips back to the same canonical rule through
    /// [`gcalendar_core::recur_nlp::parse_recurrence_phrase`]. `None`/`Custom`
    /// clear the field (no fixed phrase).
    fn phrase_for(self) -> Option<&'static str> {
        match self {
            Self::Daily => Some("every day"),
            Self::Weekly => Some("every week"),
            Self::Every2Weeks => Some("every 2 weeks"),
            Self::MonthlyDay1 => Some("every month on the 1st"),
            Self::MonthlyNth => Some("every first monday"),
            Self::Yearly => Some("every year"),
            Self::Weekdays => Some("weekdays"),
            Self::None | Self::Custom => None,
        }
    }

    /// Which preset a rule's structured parts describe (`Custom` for
    /// anything the presets do not cover, `None` for an empty rule).
    fn of_parts(parts: &RecurrenceParts) -> Self {
        if parts.is_empty() {
            return Self::None;
        }
        if !parts.extras.is_empty() {
            return Self::Custom;
        }
        let every = parts.interval.unwrap_or(1) == 1;
        match parts.freq {
            Some(RecurrenceFreq::Daily)
                if every
                    && parts.byday.is_empty()
                    && parts.bymonthday.is_none()
                    && parts.byday_nth.is_none() =>
            {
                Self::Daily
            }
            Some(RecurrenceFreq::Weekly) if every && parts.bymonthday.is_none() && parts.byday_nth.is_none() => {
                if parts.byday.is_empty() {
                    Self::Weekly
                } else if parts.byday == [1, 2, 3, 4, 5] {
                    Self::Weekdays
                } else {
                    Self::Custom
                }
            }
            Some(RecurrenceFreq::Weekly)
                if parts.interval == Some(2)
                    && parts.byday.is_empty()
                    && parts.bymonthday.is_none()
                    && parts.byday_nth.is_none() =>
            {
                Self::Every2Weeks
            }
            Some(RecurrenceFreq::Monthly)
                if every
                    && parts.byday.is_empty()
                    && parts.byday_nth.is_none()
                    && parts.bymonthday == Some(1) =>
            {
                Self::MonthlyDay1
            }
            Some(RecurrenceFreq::Monthly)
                if every && parts.byday_nth.is_some() && parts.bymonthday.is_none() =>
            {
                Self::MonthlyNth
            }
            Some(RecurrenceFreq::Yearly)
                if every
                    && parts.byday.is_empty()
                    && parts.bymonthday.is_none()
                    && parts.byday_nth.is_none() =>
            {
                Self::Yearly
            }
            _ => Self::Custom,
        }
    }
}

/// Monthly builder mode: fixed day of month vs the Nth weekday.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MonthlyMode {
    DayOfMonth,
    NthWeekday,
}

/// Ends row: never / on a date / after N occurrences.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EndsMode {
    Never,
    OnDate,
    AfterN,
}

/// Catalog key for the ordinal of a "monthly on the Nth <weekday>" rule
/// (`1..=4` or anything else = last, i.e. `-1`).
fn nth_pos_key(pos: i64) -> &'static str {
    match pos {
        1 => "rec.nth.1",
        2 => "rec.nth.2",
        3 => "rec.nth.3",
        4 => "rec.nth.4",
        _ => "rec.nth.last",
    }
}

/// Catalog key for a frequency in the custom panel's dropdown.
fn freq_option_key(freq: RecurrenceFreq) -> &'static str {
    match freq {
        RecurrenceFreq::Daily => "rec.freq.day",
        RecurrenceFreq::Weekly => "rec.freq.week",
        RecurrenceFreq::Monthly => "rec.freq.month",
        RecurrenceFreq::Yearly => "rec.freq.year",
    }
}

/// Transient builder state, kept in egui's persisted data keyed by event id
/// — no new model or app field: `Event.rrule` stays the single source of
/// truth and the commit path is the existing `persist_event_update`.
#[derive(Clone)]
struct RecurrenceDraft {
    /// The raw `Event.rrule` this draft mirrors; a mismatch (external edit,
    /// sync, nlp prefill) re-syncs the controls from it.
    source: String,
    /// UI state (not data): custom section open, raw editor visible.
    expanded: bool,
    show_raw: bool,
    /// The preset the dropdown shows (`Custom` when the rule is not one of
    /// the preset shapes).
    preset: RecurrencePreset,
    // builder state — mirrors `source` through `parse_rrule`
    freq: RecurrenceFreq,
    interval: u32,
    byday: [bool; 7],
    monthly_mode: MonthlyMode,
    bymonthday: String,
    /// Nth-weekday mode: `1..=4` or `-1` (last) + ISO weekday `1..=7`.
    nth: i64,
    nth_weekday: u32,
    ends: EndsMode,
    count: String,
    until: String,
    /// Raw editor buffer (verbatim — the power-user hatch).
    raw: String,
}

impl Default for RecurrenceDraft {
    fn default() -> Self {
        Self {
            source: String::new(),
            expanded: false,
            show_raw: false,
            preset: RecurrencePreset::None,
            freq: RecurrenceFreq::Daily,
            interval: 1,
            byday: [false; 7],
            monthly_mode: MonthlyMode::DayOfMonth,
            bymonthday: String::new(),
            nth: 1,
            nth_weekday: 1,
            ends: EndsMode::Never,
            count: String::new(),
            until: String::new(),
            raw: String::new(),
        }
    }
}

impl RecurrenceDraft {
    /// Rebuild the controls from the current raw string, keeping the UI
    /// state (`expanded`/`show_raw`). Called when `source` no longer matches
    /// `Event.rrule`.
    fn sync_from(&mut self, current: &str, parts: &RecurrenceParts) {
        self.source = current.to_string();
        self.preset = RecurrencePreset::of_parts(parts);
        self.freq = parts.freq.unwrap_or(RecurrenceFreq::Daily);
        self.interval = parts.interval.unwrap_or(1).clamp(1, 99);
        self.byday = [false; 7];
        for d in &parts.byday {
            if (1..=7).contains(d) {
                self.byday[*d as usize - 1] = true;
            }
        }
        self.bymonthday = parts.bymonthday.map(|n| n.to_string()).unwrap_or_default();
        if let Some((pos, iso)) = parts.byday_nth {
            self.monthly_mode = MonthlyMode::NthWeekday;
            self.nth = pos;
            self.nth_weekday = iso.clamp(1, 7);
        } else {
            self.monthly_mode = MonthlyMode::DayOfMonth;
        }
        self.count = parts
            .count
            .filter(|n| *n > 0)
            .map(|n| n.to_string())
            .unwrap_or_default();
        self.until = parts
            .until
            .map(|d| d.format("%Y-%m-%d").to_string())
            .unwrap_or_default();
        self.ends = if parts.count.is_some() {
            EndsMode::AfterN
        } else if parts.until.is_some() {
            EndsMode::OnDate
        } else {
            EndsMode::Never
        };
        self.raw = current.to_string();
    }

    /// Apply a preset config to the controls (the commit happens through
    /// [`Self::to_rrule`] like any builder edit).
    fn apply_config(&mut self, cfg: &RecurrenceConfig) {
        self.freq = cfg.freq;
        self.interval = cfg.interval.clamp(1, 99);
        self.byday = [false; 7];
        for d in &cfg.byday {
            if (1..=7).contains(d) {
                self.byday[*d as usize - 1] = true;
            }
        }
        self.bymonthday = cfg.bymonthday.map(|n| n.to_string()).unwrap_or_default();
        if let Some((pos, iso)) = cfg.byday_nth {
            self.monthly_mode = MonthlyMode::NthWeekday;
            self.nth = pos;
            self.nth_weekday = iso.clamp(1, 7);
        } else {
            self.monthly_mode = MonthlyMode::DayOfMonth;
        }
        self.count = String::new();
        self.until = String::new();
        self.ends = EndsMode::Never;
    }

    /// The RRULE this draft's controls describe. `None` = write nothing: a
    /// non-empty but unparseable numeric/date field keeps the last valid
    /// rule (never silently overwrite mid-typing). Empty fields clear their
    /// part.
    fn to_rrule(&self) -> Option<String> {
        let monthly = self.freq == RecurrenceFreq::Monthly;
        let bymonthday = match (monthly && self.monthly_mode == MonthlyMode::DayOfMonth, self.bymonthday.trim()) {
            (false, _) | (true, "") => None,
            // negative days (-1 = last) round-trip too — a raw/external rule
            // carrying them must not be lossy when a control is touched
            (true, t) => match t.parse::<i64>() {
                Ok(n) if n != 0 && (-31..=31).contains(&n) => Some(n),
                _ => return None,
            },
        };
        let byday_nth = if monthly && self.monthly_mode == MonthlyMode::NthWeekday {
            Some((self.nth, self.nth_weekday.clamp(1, 7)))
        } else {
            None
        };
        let count = match self.count.trim() {
            "" => None,
            t => match t.parse::<u32>() {
                Ok(n) if n > 0 => Some(n),
                _ => return None,
            },
        };
        let until = match self.until.trim() {
            "" => None,
            t => match parse_builder_date(t) {
                Some(d) => Some(d),
                None => return None,
            },
        };
        Some(rrule_from_builder(RecurrenceConfig {
            freq: self.freq,
            interval: self.interval.clamp(1, 99),
            byday: (0..7).filter(|i| self.byday[*i]).map(|i| i as u32 + 1).collect(),
            bymonthday,
            byday_nth,
            count,
            until,
        }))
    }
}

/// Commit a recurrence change through the existing event-update path
/// (durable row + queued `update` op — FR-4/§5.6), never a new commit path.
fn commit_rrule(app: &mut GCalendarApp, idx: usize, rule: Option<String>) {
    app.events[idx].rrule = rule;
    let updated = app.events[idx].clone();
    app.persist_event_update(&updated);
}

/// The recurrence editor (task D31 parity with the reference RRULE builder):
/// a preset dropdown (None / Daily / Weekly / Monthly-by-Nth / Yearly /
/// Weekdays + Custom), an expandable custom panel (Every N + frequency
/// dropdown, weekly day toggles, monthly by-day-of-month | Nth-weekday,
/// Ends: Never / On date / After N occurrences), a live human description
/// under the builder, and a raw-string hatch. Every edit writes the
/// canonical RRULE string into `Event.rrule` through [`commit_rrule`] — the
/// same field and commit path as the old raw-string editing, no new model
/// field. Rules carrying tokens outside the builder grammar lock the
/// controls and show those tokens verbatim plus a note — a lossy rebuild
/// that dropped them would be a silent overwrite.
fn recurrence_editor(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, ev: &Event) {
    let Some(idx) = app.events.iter().position(|e| e.id == ev.id) else {
        return;
    };
    // a local locale clone so the `tr` closure never spans a mutable `app`
    // borrow (the commit calls below need `&mut app`)
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let current = app.events[idx].rrule.clone().unwrap_or_default();
    let parts = parse_rrule(&current);
    let locked = parts.has_unsupported();
    // anchors for the presets: the event's own ISO weekday (1 = Mon … 7 =
    // Sun); the day-of-month is read from `ev.start` directly where needed
    let anchor_weekday = ev.start.naive_utc().weekday().number_from_monday();

    // draft state (egui persisted data, keyed by event id)
    let draft_id = egui::Id::unique(("recurrence-draft", ev.id.as_str()));
    let mut draft = ui
        .ctx()
        .data_mut(|d| d.get_persisted::<RecurrenceDraft>(draft_id))
        .unwrap_or_default();
    if draft.source != current {
        draft.sync_from(&current, &parts);
    }
    let mut dirty = false; // a builder control changed this frame

    // --- preset dropdown: None / Daily / Weekly (anchor weekday) / Monthly
    //     Nth weekday / Yearly / Weekdays + Custom ---
    ui.horizontal(|ui| {
        ui.label(txt(tr("rec.label"), 11.0, t.muted));
        let mut choice = draft.preset;
        ui.add_enabled_ui(!locked, |ui| {
            egui::ComboBox::from_id_salt(("rec-preset", ev.id.as_str()))
                .selected_text(tr(choice.label_key()))
                .show_ui(ui, |ui| {
                    for p in RecurrencePreset::ALL {
                        ui.selectable_value(&mut choice, p, tr(p.label_key()));
                    }
                });
        });
        if choice != draft.preset && !locked {
            match choice {
                // clears the recurrence entirely (back to a single event)
                RecurrencePreset::None => {
                    commit_rrule(app, idx, None);
                    draft.sync_from("", &parse_rrule(""));
                }
                RecurrencePreset::Custom => draft.expanded = true,
                RecurrencePreset::Daily => {
                    draft.apply_config(&PRESET_DAILY);
                    dirty = true;
                }
                RecurrencePreset::Weekly => {
                    draft.apply_config(&PRESET_WEEKLY);
                    dirty = true;
                }
                RecurrencePreset::Every2Weeks => {
                    let cfg = RecurrenceConfig {
                        interval: 2,
                        ..PRESET_WEEKLY
                    };
                    draft.apply_config(&cfg);
                    dirty = true;
                }
                RecurrencePreset::MonthlyDay1 => {
                    draft.apply_config(&preset_monthly_day(1));
                    dirty = true;
                }
                RecurrencePreset::MonthlyNth => {
                    draft.apply_config(&preset_monthly_nth(1, anchor_weekday));
                    draft.expanded = true;
                    dirty = true;
                }
                RecurrencePreset::Yearly => {
                    draft.apply_config(&PRESET_YEARLY);
                    dirty = true;
                }
                RecurrencePreset::Weekdays => {
                    draft.apply_config(&preset_weekdays());
                    dirty = true;
                }
            }
            draft.preset = choice;
        }
    });

    // --- custom section (expandable) ---
    if ui
        .small_button(txt(
            format!("{} {}", tr("rec.custom"), if draft.expanded { "▾" } else { "▸" }),
            11.0,
            t.accent,
        ))
        .clicked()
    {
        draft.expanded = !draft.expanded;
    }
    if draft.expanded {
        // Every N + frequency dropdown (day / week / month / year)
        ui.horizontal(|ui| {
            ui.label(txt(tr("rec.every"), 11.0, t.muted));
            // 1..=99, the reference builder's "Every N" input range; a wider
            // external INTERVAL must also survive a round-trip (no silent
            // clamp-rewrite on the next edit)
            let resp = ui.add_enabled(!locked, egui::DragValue::new(&mut draft.interval).range(1..=99));
            if resp.changed() {
                dirty = true;
            }
            ui.add_enabled_ui(!locked, |ui| {
                egui::ComboBox::from_id_salt(("rec-freq", ev.id.as_str()))
                    .selected_text(tr(freq_option_key(draft.freq)))
                    .show_ui(ui, |ui| {
                        for (f, key) in [
                            (RecurrenceFreq::Daily, "rec.freq.day"),
                            (RecurrenceFreq::Weekly, "rec.freq.week"),
                            (RecurrenceFreq::Monthly, "rec.freq.month"),
                            (RecurrenceFreq::Yearly, "rec.freq.year"),
                        ] {
                            if ui.selectable_value(&mut draft.freq, f, tr(key)).changed() {
                                dirty = true;
                            }
                        }
                    });
            });
        });
        // weekday multi-toggle (weekly only) — i18n weekday names
        if draft.freq == RecurrenceFreq::Weekly {
            ui.horizontal_wrapped(|ui| {
                let monday = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
                for i in 0..7usize {
                    let d = monday
                        .checked_add_days(chrono::Days::new(i as u64))
                        .unwrap_or(monday);
                    let name = gcalendar_i18n::weekday_name(&locale, &d);
                    if ui
                        .add_enabled(!locked, egui::Button::selectable(draft.byday[i], name))
                        .clicked()
                    {
                        draft.byday[i] = !draft.byday[i];
                        dirty = true;
                    }
                }
            });
        }
        // monthly: by day of month | Nth weekday (ordinal + weekday dropdowns)
        if draft.freq == RecurrenceFreq::Monthly {
            ui.horizontal(|ui| {
                for (mode, key) in [
                    (MonthlyMode::DayOfMonth, "rec.day_of_month"),
                    (MonthlyMode::NthWeekday, "rec.monthly.by_nth"),
                ] {
                    if ui
                        .add_enabled(!locked, egui::Button::selectable(draft.monthly_mode == mode, tr(key)))
                        .clicked()
                    {
                        draft.monthly_mode = mode;
                        if mode == MonthlyMode::NthWeekday && draft.nth_weekday == 1 {
                            draft.nth_weekday = anchor_weekday;
                        }
                        dirty = true;
                    }
                }
            });
            match draft.monthly_mode {
                MonthlyMode::DayOfMonth => {
                    ui.horizontal(|ui| {
                        ui.label(txt(tr("rec.day_of_month"), 11.0, t.muted));
                        let resp = ui.add_enabled(
                            !locked,
                            egui::TextEdit::singleline(&mut draft.bymonthday).desired_width(40.0),
                        );
                        if resp.changed() {
                            dirty = true;
                        }
                    });
                }
                MonthlyMode::NthWeekday => {
                    ui.horizontal(|ui| {
                        ui.add_enabled_ui(!locked, |ui| {
                            egui::ComboBox::from_id_salt(("rec-nth-pos", ev.id.as_str()))
                                .selected_text(tr(nth_pos_key(draft.nth)))
                                .show_ui(ui, |ui| {
                                    for pos in [1i64, 2, 3, 4, -1] {
                                        if ui
                                            .selectable_value(&mut draft.nth, pos, tr(nth_pos_key(pos)))
                                            .changed()
                                        {
                                            dirty = true;
                                        }
                                    }
                                });
                            egui::ComboBox::from_id_salt(("rec-nth-day", ev.id.as_str()))
                                .selected_text(gcalendar_i18n::weekday_name(
                                    &locale,
                                    &iso_weekday_date(draft.nth_weekday),
                                ))
                                .show_ui(ui, |ui| {
                                    for iso in 1..=7u32 {
                                        let name = gcalendar_i18n::weekday_name(
                                            &locale,
                                            &iso_weekday_date(iso),
                                        );
                                        if ui
                                            .selectable_value(&mut draft.nth_weekday, iso, name)
                                            .changed()
                                        {
                                            dirty = true;
                                        }
                                    }
                                });
                        });
                    });
                }
            }
        }
        // Ends: Never / On date / After N occurrences
        ui.horizontal(|ui| {
            ui.label(txt(tr("rec.ends"), 11.0, t.muted));
            for (mode, key) in [
                (EndsMode::Never, "rec.ends.never"),
                (EndsMode::OnDate, "rec.ends.on_date"),
                (EndsMode::AfterN, "rec.ends.after"),
            ] {
                if ui
                    .add_enabled(!locked, egui::Button::selectable(draft.ends == mode, tr(key)))
                    .clicked()
                    && draft.ends != mode
                {
                    draft.ends = mode;
                    match mode {
                        EndsMode::Never => {
                            draft.count.clear();
                            draft.until.clear();
                        }
                        EndsMode::OnDate => draft.count.clear(),
                        EndsMode::AfterN => draft.until.clear(),
                    }
                    dirty = true;
                }
            }
        });
        match draft.ends {
            EndsMode::Never => {}
            EndsMode::OnDate => {
                ui.horizontal(|ui| {
                    ui.label(txt(tr("rec.end_by"), 11.0, t.muted));
                    let resp = ui.add_enabled(
                        !locked,
                        egui::TextEdit::singleline(&mut draft.until)
                            .desired_width(90.0)
                            .hint_text(tr("rec.date_hint")),
                    );
                    if resp.changed() {
                        dirty = true;
                    }
                });
            }
            EndsMode::AfterN => {
                ui.horizontal(|ui| {
                    ui.label(txt(tr("rec.end_after"), 11.0, t.muted));
                    let resp = ui.add_enabled(
                        !locked,
                        egui::TextEdit::singleline(&mut draft.count).desired_width(36.0),
                    );
                    if resp.changed() {
                        dirty = true;
                    }
                    ui.label(txt(tr("rec.times"), 11.0, t.muted));
                });
            }
        }
    }

    // --- commit builder edits (one place; invalid mid-typing values write
    //     nothing — the last valid rule stays, the typed text survives) ---
    if dirty && !locked {
        if let Some(rule) = draft.to_rrule() {
            if rule != draft.source {
                commit_rrule(app, idx, Some(rule.clone()));
                draft.source = rule.clone();
                draft.raw = rule.clone();
                draft.preset = RecurrencePreset::of_parts(&parse_rrule(&rule));
            }
        }
    }

    // --- live human description + unsupported-tokens note (under the
    //     builder, per the task; reflects the just-committed value) ---
    let final_rule = app.events[idx].rrule.clone().unwrap_or_default();
    let final_parts = parse_rrule(&final_rule);
    let desc = describe_recurrence(
        &locale,
        &final_parts,
        app.events[idx].exdates.len(),
        app.events[idx].rdates.len(),
    );
    if !desc.is_empty() {
        ui.label(txt(desc, 11.5, t.text2));
    }
    if final_parts.has_unsupported() {
        let note =
            gcalendar_i18n::fmt_msg(&tr("rec.unsupported"), &[&final_parts.extras.join(", ")]);
        ui.label(txt(note, 10.0, t.muted));
    }

    // --- raw-string hatch (power users): verbatim writes; the builder
    //     controls re-parse the raw string (round-trip through the builder)
    if ui
        .small_button(txt(
            tr(if draft.show_raw { "rec.hide_raw" } else { "rec.show_raw" }),
            11.0,
            t.muted,
        ))
        .clicked()
    {
        draft.show_raw = !draft.show_raw;
    }
    if draft.show_raw {
        let resp = ui.add(
            egui::TextEdit::multiline(&mut draft.raw)
                .font(FontId::monospace(11.0))
                .hint_text(tr("rec.raw_hint")),
        );
        if resp.changed() {
            let rule = if draft.raw.trim().is_empty() {
                None
            } else {
                Some(draft.raw.clone())
            };
            commit_rrule(app, idx, rule.clone());
            let after = rule.unwrap_or_default();
            draft.sync_from(&after, &parse_rrule(&after));
        }
    }

    // the edit-scope label stays with the area: edits apply to the series
    // through this same field (this / this & following / all)
    if !current.is_empty() {
        ui.label(txt(tr("rrule.scope"), 11.0, t.muted));
    }

    ui.ctx().data_mut(|d| d.insert_persisted(draft_id, draft));
}

/// Google palette colour name for the swatch hover/accessible label. 0.11.0:
/// custom palette ids (>= 12) have no catalog name — they show their own
/// `#RRGGBB` hex string.
fn color_name(locale: &str, n: u8) -> String {
    gcalendar_i18n::tr(locale, &format!("color.{n}"))
        .unwrap_or_else(|| n.to_string())
}

/// 0.11.0: palette-aware colour label — preset slots get their localized
/// name, custom ids (>= 12) get the hex string from the effective palette.
fn color_name_for(app: &GCalendarApp, n: u8) -> String {
    if n < palette::FIRST_CUSTOM_ID {
        return color_name(&app.locale, n);
    }
    effective_event_palette(app)
        .into_iter()
        .find(|(id, _)| *id == n)
        .map(|(_, hex)| hex)
        .unwrap_or_else(|| n.to_string())
}

/// [`Color32`] → `#RRGGBB` uppercase (the representation core::palette speaks).
fn color32_to_hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}

/// `#RRGGBB` → [`Color32`], with a token fallback for unparsable input
/// (palette outputs are always valid; the fallback is defensive only).
fn hex_color(hex: &str, fallback: Color32) -> Color32 {
    Color32::from_hex(hex).unwrap_or(fallback)
}

/// Conflict reason → localized text. The engine stores a human-readable
/// reason; known ones map onto catalog keys, anything else falls back to the
/// stored string.
fn conflict_reason(locale: &str, reason: &str) -> String {
    if reason.contains("both") {
        return gcalendar_i18n::tr(locale, "conflict.reason.both")
            .unwrap_or_else(|| reason.to_string());
    }
    gcalendar_i18n::tr(locale, reason).unwrap_or_else(|| reason.to_string())
}

fn unit_name(app: &GCalendarApp, u: ReminderUnit) -> String {
    let key = match u {
        ReminderUnit::Minute => "minutes_short",
        ReminderUnit::Hour => "hours_short",
        ReminderUnit::Day => "days_short",
        ReminderUnit::Week => "weeks_short",
    };
    gcalendar_i18n::tr(&app.locale, key).unwrap_or_default()
}

// -------------------------------------------------------- palette/quickadd

/// The search box (FR-15). Routes the query through `Db::search_all` — real
/// FTS5 over event summary/description/location, task title/notes and calendar
/// summary — instead of a title-only substring filter, so the box is genuinely
/// full-text. Results are grouped by entity type (events / tasks / calendars),
/// capped at 9, and scoped to the selected account.
/// 0.28.0 (P16): one search hit row — rounded (8 px) background that
/// lights up on hover or when the keyboard highlight is on this row
/// (`app.palette_highlight`); a highlighted row is scrolled into view
/// (the results render inside the panel's `ScrollArea`).
/// 0.32.0 (P30): the palette's static actions group — one kind per row.
/// Each row runs the SAME code path as its keyboard shortcut (the KeyAction
/// bodies in main.rs) or the shared settings setters; the cycle toggles'
/// sublabels show the current value.
#[derive(Clone, Copy)]
enum PaletteActionKind {
    NewEvent,
    QuickAddToggle,
    Today,
    ViewDay,
    ViewWeek,
    ViewMonth,
    ViewAgenda,
    CycleTheme,
    ToggleDensity,
    CycleAnimation,
    CycleLanguage,
    Sync,
    Settings,
}

/// 0.32.0 (P30): run one actions-row — the shortcut's code path (the
/// KeyAction body) or the settings setter; the caller closes the palette.
fn run_palette_action(app: &mut GCalendarApp, ctx: &egui::Context, kind: PaletteActionKind) {
    match kind {
        // KeyAction::Create body.
        PaletteActionKind::NewEvent => app.quickadd_open = true,
        // KeyAction::QuickAddToggle body.
        PaletteActionKind::QuickAddToggle => {
            app.quickadd_open = !app.quickadd_open;
            if !app.quickadd_open {
                // closing the dialog drops a stale grid prefill with it
                app.quickadd_prefill = None;
            }
        }
        // KeyAction::Today body (the 0.26.0 P7 anchor jump).
        PaletteActionKind::Today => {
            let to = gcalendar_core::policy::local_date(
                app.display_tz.as_deref(),
                &app.clock.now(),
            );
            app.jump_anchor(to);
        }
        PaletteActionKind::ViewDay => app.switch_view(ViewMode::Day),
        PaletteActionKind::ViewWeek => app.switch_view(ViewMode::Week),
        PaletteActionKind::ViewMonth => app.switch_view(ViewMode::Month),
        PaletteActionKind::ViewAgenda => app.switch_view(ViewMode::Agenda),
        PaletteActionKind::CycleTheme => palette_cycle_theme(app, ctx),
        PaletteActionKind::ToggleDensity => palette_toggle_density(app),
        PaletteActionKind::CycleAnimation => palette_cycle_animation(app),
        PaletteActionKind::CycleLanguage => palette_cycle_language(app),
        // KeyAction::Sync body (`R` / F5 — "Sync now").
        PaletteActionKind::Sync => app.start_sync(),
        PaletteActionKind::Settings => app.settings_open = true,
    }
}

/// 0.32.0 (P30): the cycle-theme action — steps system → light → dark and
/// applies exactly like the settings row (persist + live install + the
/// Tauri shell's `theme_mode` fan-out).
fn palette_cycle_theme(app: &mut GCalendarApp, ctx: &egui::Context) {
    let cur = db_setting(app, "theme_mode").unwrap_or_else(|| "system".into());
    let next = match cur.as_str() {
        "system" => "light",
        "light" => "dark",
        _ => "system",
    };
    let mode = crate::ThemeMode::from_stored(next);
    let system_dark = ctx.system_theme() == Some(egui::Theme::Dark);
    let dark = crate::resolve_theme(mode, system_dark);
    app.theme_mode = mode;
    app.last_system_dark = system_dark;
    app.dark = dark;
    ctx.set_theme(mode.preference());
    install(ctx, dark);
    db_set(app, "theme_mode", next);
}

/// 0.32.0 (P30): the density toggle — the topbar setter's exact body
/// (flip + the `density` setting row).
fn palette_toggle_density(app: &mut GCalendarApp) {
    app.density_compact = !app.density_compact;
    if let Some(d) = app.db.as_ref() {
        let value = if app.density_compact { "compact" } else { "comfortable" };
        let _ = d.set_setting("density", value);
    }
}

/// 0.32.0 (P30): the animation-mode cycle (full → minimal → off) — the
/// settings row's exact setter.
fn palette_cycle_animation(app: &mut GCalendarApp) {
    let cur = db_setting(app, "animation_mode").unwrap_or_else(|| "full".into());
    let next = match cur.as_str() {
        "full" => "minimal",
        "minimal" => "off",
        _ => "full",
    };
    app.animation = crate::MotionMode::from_stored(next);
    db_set(app, "animation_mode", next);
}

/// 0.32.0 (P30): the language cycle (en → ru → uk → de) — the settings row's
/// exact setter (live re-render + the `ui_locale` row).
fn palette_cycle_language(app: &mut GCalendarApp) {
    // The cycle is en → ru → uk → de → en (the launch-locale order, the
    // settings row's full list).
    let next = match app.locale.as_str() {
        "ru" => "uk",
        "uk" => "de",
        "de" => "en",
        // "en" (and any unrecognized tag) → the first launch locale.
        _ => "ru",
    };
    app.locale = gcalendar_i18n::resolve_locale(Some(next));
    db_set(app, "ui_locale", next);
}

/// 0.32.0 (P30): the Sync row's sublabel — the pending-changes word for
/// the selected account (the topbar's `sync.pending` template), or None
/// when the outbox is empty.
fn sync_state_sublabel(app: &GCalendarApp) -> Option<String> {
    let db = app.db.as_ref()?;
    let account_id = app.selected_account.as_ref()?;
    let ops = db.pending_ops(account_id).ok()?;
    (ops.len() > 0).then(|| {
        gcalendar_i18n::fmt_msg(
            &gcalendar_i18n::tr(&app.locale, "sync.pending").unwrap_or_default(),
            &[&ops.len().to_string()],
        )
    })
}

/// 0.32.0 (P29): the hit row gained the ref SearchDropdown's row chrome —
/// a leading colour dot (the event's calendar palette solid) and a
/// right-aligned muted sublabel (event date/time, task due date or list
/// title, calendar rows keep the plain label + a swatch dot). The click
/// target stays the title button exactly as before; the sublabel paints
/// at ≈ 0.78 alpha in tabular monospace (the ref's `tabular-nums …
/// opacity: 0.78` sublabel).
fn search_hit_row(
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    row: usize,
    label: String,
    sub: Option<String>,
    dot: Option<Color32>,
    on_click: impl FnOnce(&mut GCalendarApp),
) {
    let highlighted = row == app.palette_highlight;
    let sub_color = apply_opacity(t.muted, 0.78);
    let resp = egui::Frame::NONE
        .fill(if highlighted { t.hover } else { Color32::TRANSPARENT })
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                if let Some(c) = dot {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(8.0, 12.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 4.0, c);
                    ui.add_space(2.0);
                }
                if ui.button(txt(label, 12.0, t.text)).clicked() {
                    on_click(app);
                }
                if let Some(sub) = sub {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(txt(sub, 10.0, sub_color));
                    });
                }
            });
        });
    if highlighted {
        ui.scroll_to_rect(resp.response.rect, Some(egui::Align::Center));
    }
}

/// 0.32.0 (P29): the event row sublabel — "MMM d · HH:mm" in the display
/// timezone (the all-day events show the date + the existing
/// `quickadd.all_day` word; a foreign year appends itself). Reuses the
/// hover-preview date idiom (`policy::local_date` + `month_name`).
fn search_event_sublabel(app: &GCalendarApp, e: &Event) -> String {
    let tz = app.display_tz.as_deref();
    let ev_date = gcalendar_core::policy::local_date(tz, &e.start);
    let today = gcalendar_core::policy::local_date(tz, &Utc::now());
    let mut s = format!(
        "{} {}",
        gcalendar_i18n::month_name(&app.locale, ev_date.month0() + 1),
        ev_date.day()
    );
    if ev_date.year() != today.year() {
        s.push_str(&format!(" {}", ev_date.year()));
    }
    if e.all_day {
        s.push_str(&format!(" · {}", gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default()));
    } else {
        s.push_str(&format!(" · {}", app.hm(&e.start)));
    }
    s
}

/// 0.32.0 (P29): the task row sublabel — the due date (display timezone,
/// same "MMM d" form) or the owning list's title when there is no due.
fn search_task_sublabel(app: &GCalendarApp, task: &Task) -> Option<String> {
    if let Some(due) = task.due {
        let tz = app.display_tz.as_deref();
        let due_date = gcalendar_core::policy::local_date(tz, &due);
        let today = gcalendar_core::policy::local_date(tz, &Utc::now());
        let mut s = format!(
            "{} {}",
            gcalendar_i18n::month_name(&app.locale, due_date.month0() + 1),
            due_date.day()
        );
        if due_date.year() != today.year() {
            s.push_str(&format!(" {}", due_date.year()));
        }
        Some(s)
    } else {
        app.task_lists
            .iter()
            .find(|l| l.id == task.task_list_id)
            .map(|l| l.title.clone())
    }
}

/// 0.28.0 (P17): the event hover-preview popover. After a 450 ms dwell on a
/// card (`app.hover_preview`, tracked in `draw_card`) a 348 px elevated
/// popover (16 px radius, shadow, opacity-only enter — the panel grammar,
/// tier-aware) anchors below the card (flipped above near the screen
/// bottom). Content: colour dot + title, time range (+ date when not
/// today) + calendar name, location and attendees when present, and
/// Join / Remind pills. Suppressed while a press/drag is active and cleared
/// when the pointer leaves the painted anchor rect.
const HOVER_PREVIEW_DWELL_MS: u64 = 450;
const HOVER_PREVIEW_W: f32 = 348.0;

fn event_hover_preview(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let pv = match app.hover_preview.take() {
        Some(pv) => pv,
        None => return,
    };
    // Keep it only while the pointer rests on the painted anchor rect and no
    // grid drag is in progress; anything else clears the stale hover (this is
    // also how view/anchor changes kill a lingering preview — the card rects
    // move, the pointer is no longer inside the old anchor).
    let resting = ctx
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|p| pv.anchor_rect.contains(p));
    let dragging = app.grid_card_drag.is_some() || app.grid_drag.is_some();
    if !resting || dragging {
        return;
    }
    app.hover_preview = Some(pv.clone());
    let elapsed_ms = pv.since.elapsed().as_millis();
    if elapsed_ms < HOVER_PREVIEW_DWELL_MS as u128 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
        return;
    }
    // The enter animation clocks against the moment the preview became
    // visible, not the hover start (dwell is invisible).
    let visible_since = match pv.visible_since {
        Some(v) => v,
        None => {
            let v = std::time::Instant::now();
            app.hover_preview
                .as_mut()
                .map(|p| p.visible_since = Some(v));
            v
        }
    };
    let Some(ev) = app.events.iter().find(|e| e.id == pv.event_id).cloned() else {
        return;
    };

    let elapsed_v = visible_since.elapsed().as_secs_f32() * 1000.0;
    let popover_ms = motion_durations(t, app.animation)[MOTION_IDX_POPOVER];
    let alpha = anim_progress(elapsed_v, popover_ms);
    if alpha < 1.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    let monitor = ctx
        .input(|i| i.viewport().monitor_size)
        .unwrap_or(egui::vec2(1100.0, 700.0));
    let left = (pv.anchor_rect.center().x - HOVER_PREVIEW_W / 2.0)
        .clamp(12.0, (monitor.x - HOVER_PREVIEW_W - 12.0).max(12.0));
    let est_h = 168.0;
    let below = pv.anchor_rect.bottom() + 6.0;
    let top = if below + est_h > monitor.y - 8.0 {
        (pv.anchor_rect.top() - 6.0 - est_h).max(8.0)
    } else {
        below
    };

    let cal_name = app
        .calendars
        .iter()
        .find(|c| c.id == ev.calendar_id)
        .map(|c| c.summary.clone())
        .unwrap_or_default();
    let fill = palette_color_for(app, ev.color_id, t);
    let time_range = if ev.all_day {
        gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default()
    } else {
        format!("{} – {}", app.hm(&ev.start), app.hm(&ev.end))
    };
    let tz = app.display_tz.clone();
    let ev_date = gcalendar_core::policy::local_date(tz.as_deref(), &ev.start);
    let today = gcalendar_core::policy::local_date(tz.as_deref(), &Utc::now());
    let date_label = if ev_date != today {
        Some(format!(
            " · {} {}",
            gcalendar_i18n::weekday_name(&app.locale, &ev_date),
            gcalendar_i18n::month_name(&app.locale, ev_date.month0() + 1)
        ))
    } else {
        None
    };
    let join_url = ev.conferences.first().map(|c| c.entry_point.clone());
    let attendee_names: Vec<String> = ev
        .attendees
        .iter()
        .take(3)
        .map(|a| a.display_name.clone().unwrap_or_else(|| a.email.clone()))
        .collect();
    let more = ev.attendees.len().saturating_sub(3);

    let mut join_clicked: Option<String> = None;
    let mut remind_clicked = false;

    egui::Area::new(egui::Id::unique("event-hover-preview"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::LEFT_TOP, [left, top])
        .interactable(true)
        .show(ctx, |ui| {
            if alpha < 1.0 {
                ui.multiply_opacity(alpha);
            }
            egui::Frame::default()
                .fill(t.surface)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(16.0)
                .inner_margin(egui::Margin::symmetric(14, 12))
                .shadow(egui::epaint::Shadow {
                    color: t.shadow_lg,
                    offset: [0, 12],
                    blur: 32,
                    spread: 0,
                })
                .show(ui, |ui| {
                    ui.set_width(HOVER_PREVIEW_W - 28.0);
                    // Row 1: colour dot + title.
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::Label::new(txt("●", 13.0, fill)).sense(egui::Sense::hover()),
                        );
                        ui.label(strong(ev.summary.clone(), 13.0, t.text));
                    });
                    // Row 2: time range (+ date when not today) + calendar name.
                    ui.horizontal(|ui| {
                        ui.label(
                            txt(
                                format!("{time_range}{}", date_label.unwrap_or_default()),
                                11.0,
                                t.muted,
                            ),
                        );
                        if !cal_name.is_empty() {
                            ui.label(txt(format!(" · {cal_name}"), 11.0, t.muted));
                        }
                    });
                    // Row 3: location (when present).
                    if let Some(loc) = ev
                        .location
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        ui.label(txt(loc.to_string(), 11.0, t.text2));
                    }
                    // Row 4: attendees (when present) — first three + "+N".
                    if !attendee_names.is_empty() {
                        let mut names = attendee_names.join(", ");
                        if more > 0 {
                            names = format!("{names} +{more}");
                        }
                        ui.label(txt(names, 11.0, t.text2));
                    }
                    // Row 5: pills — Join (only with a conference link) + Remind.
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if let Some(url) = &join_url {
                            if ui
                                .add(
                                    egui::Button::new(
                                        txt(
                                            gcalendar_i18n::tr(&app.locale, "join")
                                                .unwrap_or_default(),
                                            11.0,
                                            t.accent,
                                        ),
                                    )
                                    .frame(false)
                                    .corner_radius(10.0),
                                )
                                .on_hover_text(url.clone())
                                .clicked()
                            {
                                join_clicked = Some(url.clone());
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    txt(
                                        gcalendar_i18n::tr(&app.locale, "preview.remind")
                                            .unwrap_or_default(),
                                        11.0,
                                        t.text2,
                                    ),
                                )
                                .frame(false)
                                .corner_radius(10.0),
                            )
                            .clicked()
                        {
                            remind_clicked = true;
                        }
                    });
                });
            if let Some(url) = join_clicked.clone() {
                crate::open_browser(&url);
            }
            if remind_clicked {
                open_reminder_editor_modal(ctx, ev.calendar_id.clone(), cal_name.clone());
            }
        });
}

fn palette(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    // 0.28.0 (P16): the search results open as an anchored dropdown below
    // the topbar search pill instead of a floating Window at a fixed
    // position. The command palette itself stays "instant" (DESIGN.md:33)
    // — only the anchor surface gets the 180 ms panel-grammar enter, and
    // as a panel surface it degrades to opacity-only in Minimal/Reduced
    // and is instant in Off. The legacy floating Window is kept as the
    // fallback for the first frame (before the pill has laid out).
    let monitor =
        ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(1100.0, 700.0));

    // Entry clock: the closed→open transition stamped `palette_open_at`
    // (`open_palette`). The ramp resolves against the popover duration —
    // Off (0 ms) resolves instantly, so no repaint loop in that tier.
    let elapsed_ms = app.palette_open_at.elapsed().as_secs_f32() * 1000.0;
    let popover_ms = motion_durations(t, app.animation)[MOTION_IDX_POPOVER];
    let eased = anim_progress(elapsed_ms, popover_ms);
    let alpha = match app.animation {
        crate::MotionMode::Off => 1.0,
        _ => eased,
    };
    if alpha < 1.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    // Anchor geometry: centred on the pill, below it, clamped to the
    // screen so a small window never pushes the panel off-viewport
    // (width and available height are both clamped).
    let panel_w = app
        .search_pill_rect
        .map(|r| r.width())
        .unwrap_or(480.0)
        .max(480.0)
        .min((monitor.x - 32.0).max(320.0));
    let left = app
        .search_pill_rect
        .map(|r| {
            (r.left() + (r.width() - panel_w) / 2.0).clamp(16.0, (monitor.x - panel_w - 16.0).max(16.0))
        })
        .unwrap_or((monitor.x - panel_w) / 2.0);
    let top = app
        .search_pill_rect
        .map(|r| (r.bottom() + 6.0).min((monitor.y - 200.0).max(60.0)))
        .unwrap_or(60.0);
    let avail_h = (monitor.y - top - 16.0).max(160.0);

    // Cached per (query, account) so the store isn't re-queried each frame.
    let hits = app.palette_hits_current();
    // Split the (already relevance-ordered) hits into events, tasks and
    // calendars, preserving their order within each group.
    let (events, rest): (Vec<_>, Vec<_>) = hits
        .iter()
        .take(9)
        .partition(|h| matches!(h, gcalendar_db::SearchHit::Event(_)));
    let (tasks, calendars): (Vec<_>, Vec<_>) =
        rest.into_iter().partition(|h| matches!(h, gcalendar_db::SearchHit::Task(_)));

    // ---- 0.32.0 (P31): the date-jump row ----
    // A bare date intent ("tomorrow", "next monday", "25 dec") prepends a
    // "Jump to …" row above the events group (the ref's date-jump search
    // behavior). The row is computed from the query alone — the FTS hit
    // list and its cache are untouched.
    let jump_date = gcalendar_core::nlp::parse_date_jump(
        &app.palette_query,
        &app.locale,
        app.clock.now(),
        app.display_tz.as_deref().unwrap_or(""),
    );
    let jump_label = jump_date.as_ref().map(|d| {
        let tpl = gcalendar_i18n::tr(&app.locale, "search.jump_to").unwrap_or_default();
        gcalendar_i18n::fmt_msg(&tpl, &[&gcalendar_i18n::format_date(&app.locale, d)])
    });

    // ---- 0.32.0 (P30): the static actions group ----
    // Shown in full on an empty query, filtered by substring otherwise
    // (the ref's staticActions rule). Shortcut rows carry their key hint;
    // the cycle toggles carry the current value as the right slot.
    let query_l = app.palette_query.trim().to_lowercase();
    let theme_sub = match db_setting(app, "theme_mode").as_deref().unwrap_or("system") {
        "light" => set_tr(app, "settings.theme.light"),
        "dark" => set_tr(app, "settings.theme.dark"),
        _ => set_tr(app, "settings.theme.system"),
    };
    let anim_sub = match db_setting(app, "animation_mode").as_deref().unwrap_or("full") {
        "minimal" => set_tr(app, "settings.animation.minimal"),
        "off" => set_tr(app, "settings.animation.off"),
        _ => set_tr(app, "settings.animation.full"),
    };
    let lang_sub = app.locale.to_uppercase();
    let density_sub = if app.density_compact {
        set_tr(app, "palette.density.compact")
    } else {
        set_tr(app, "palette.density.comfortable")
    };
    let sync_sub = sync_state_sublabel(app);
    let all_actions: Vec<(PaletteActionKind, String, Option<&'static str>, Option<String>)> = vec![
        (
            PaletteActionKind::NewEvent,
            set_tr(app, "palette.action.new_event"),
            Some("C"),
            None,
        ),
        (
            PaletteActionKind::QuickAddToggle,
            set_tr(app, "palette.action.quick_add"),
            Some("Ctrl+Alt+N"),
            None,
        ),
        (PaletteActionKind::Today, set_tr(app, "today"), Some("T"), None),
        (
            PaletteActionKind::ViewDay,
            view_trigger_label(ViewMode::Day, &app.locale),
            Some("D"),
            None,
        ),
        (
            PaletteActionKind::ViewWeek,
            view_trigger_label(ViewMode::Week, &app.locale),
            Some("W"),
            None,
        ),
        (
            PaletteActionKind::ViewMonth,
            view_trigger_label(ViewMode::Month, &app.locale),
            Some("M"),
            None,
        ),
        (
            PaletteActionKind::ViewAgenda,
            view_trigger_label(ViewMode::Agenda, &app.locale),
            Some("A"),
            None,
        ),
        (
            PaletteActionKind::CycleTheme,
            set_tr(app, "palette.action.cycle_theme"),
            None,
            Some(theme_sub),
        ),
        (
            PaletteActionKind::ToggleDensity,
            set_tr(app, "palette.action.toggle_density"),
            None,
            Some(density_sub),
        ),
        (
            PaletteActionKind::CycleAnimation,
            set_tr(app, "palette.action.cycle_animation"),
            None,
            Some(anim_sub),
        ),
        (
            PaletteActionKind::CycleLanguage,
            set_tr(app, "palette.action.cycle_language"),
            None,
            Some(lang_sub),
        ),
        (
            PaletteActionKind::Sync,
            set_tr(app, "palette.action.sync"),
            Some("R"),
            sync_sub.clone(),
        ),
        (
            PaletteActionKind::Settings,
            set_tr(app, "settings"),
            None,
            None,
        ),
    ];
    let actions: Vec<_> = if query_l.is_empty() {
        all_actions
    } else {
        all_actions
            .into_iter()
            .filter(|(_, label, hint, _)| {
                label.to_lowercase().contains(&query_l)
                    || hint.is_some_and(|h| h.to_lowercase().contains(&query_l))
            })
            .collect()
    };
    let jump_offset = usize::from(jump_date.is_some());

    // ---- 0.28.0 (P16): keyboard highlight tracking ----
    // Up/Down move the highlight (End/Home jump), Enter activates the
    // highlighted row — the same actions the row buttons run on click.
    // 0.32.0: the row order is [jump?, events, tasks, calendars, actions…].
    let total_rows =
        jump_offset + events.len() + tasks.len() + calendars.len() + actions.len();
    app.palette_highlight = app.palette_highlight.min(total_rows.saturating_sub(1));
    let key = |k: egui::Key| ctx.input(|i| i.key_pressed(k));
    if key(egui::Key::ArrowDown) {
        app.palette_highlight = (app.palette_highlight + 1).min(total_rows.saturating_sub(1));
    }
    if key(egui::Key::ArrowUp) {
        app.palette_highlight = app.palette_highlight.saturating_sub(1);
    }
    if key(egui::Key::Home) {
        app.palette_highlight = 0;
    }
    if key(egui::Key::End) {
        app.palette_highlight = total_rows.saturating_sub(1);
    }
    let highlighted = app.palette_highlight;
    let mut activate = |row: usize| {
        let row = row.min(total_rows.saturating_sub(1));
        let row = if jump_date.is_some() {
            if row == 0 {
                // P31: the jump — the anchor moves (the 0.30.0 P25
                // scroll-target math lands the grid on the new date; the
                // view is kept, matching the ref's date-jump).
                if let Some(d) = jump_date {
                    app.anchor = d;
                }
                app.palette_open = false;
                return;
            }
            row - 1
        } else {
            row
        };
        if row < events.len() {
            let (id, _) = match &events[row] {
                gcalendar_db::SearchHit::Event(e) => (e.id.clone(), e.summary.clone()),
                _ => unreachable!(),
            };
            app.selected = Some(id);
            app.selected_occurrence = None;
            app.editor_open = true;
            app.palette_open = false;
        } else if row < events.len() + tasks.len() {
            if tasks[row - events.len()].as_task().is_some() {
                set_tasks_rail_open(app, true);
                app.palette_open = false;
            }
        } else if let Some(cal) = calendars[row - events.len() - tasks.len()].as_calendar() {
            let id = cal.id.clone();
            if let Some(i) = app.calendars.iter().position(|c| c.id == id) {
                app.calendars[i].is_selected = !app.calendars[i].is_selected;
                app.persist_calendar_selection();
            }
            app.palette_open = false;
        } else if let Some((kind, _, _, _)) = actions.get(row - events.len() - tasks.len() - calendars.len()) {
            // P30: an actions row runs its shortcut's code path.
            run_palette_action(app, ctx, *kind);
            app.palette_open = false;
        }
    };
    if key(egui::Key::Enter) && total_rows > 0 {
        activate(highlighted);
    }
    drop(activate);

    // Shared content — the anchored Area and the fallback Window both run
    // it (the hit-list logic is unchanged, only the rows gained the
    // highlight affordance).
    // Captured before the content closure (it borrows `app` for its
    // whole scope, so `app` fields are only read here while it is alive).
    let anchor = app.search_pill_rect;
    let win_title = gcalendar_i18n::tr(&app.locale, "search").unwrap_or_default();
    let mut content = |ui: &mut egui::Ui| {
            // ---- 0.4.0: filter chips + saved searches (above the results) ----
            ui.horizontal(|ui| {
                // Date-range chips: 7d/30d open an open-ended window over the
                // hit's time (event start / task due); All clears it. Active
                // state is derived from `from` so it is stable across frames.
                let now = app.clock.now();
                for (key, days) in [("search.filter.range7d", 7), ("search.filter.range30d", 30)] {
                    let active = app.search_filter
                        .from
                        .is_some_and(|f| now.signed_duration_since(f).num_days() == days);
                    if ui
                        .add(
                            egui::Button::new(txt(
                                gcalendar_i18n::tr(&app.locale, key).unwrap_or_default(),
                                11.0,
                                if active { t.accent } else { t.muted },
                            ))
                            .fill(if active { t.accent_container } else { t.surface })
                            .corner_radius(10.0),
                        )
                        .clicked()
                    {
                        app.search_filter.from =
                            if active { None } else { Some(now - chrono::Duration::days(days)) };
                        app.search_filter.to = None;
                        app.palette_hits = None;
                    }
                }
                let all_active =
                    app.search_filter.from.is_none() && app.search_filter.to.is_none();
                if ui
                    .add(
                        egui::Button::new(txt(
                            gcalendar_i18n::tr(&app.locale, "search.filter.all")
                                .unwrap_or_default(),
                            11.0,
                            if all_active { t.accent } else { t.muted },
                        ))
                        .fill(if all_active { t.accent_container } else { t.surface })
                        .corner_radius(10.0),
                    )
                    .clicked()
                {
                    app.search_filter.from = None;
                    app.search_filter.to = None;
                    app.palette_hits = None;
                }
                // Calendar-scope chip: cycles all → cal 0 → … → all; the
                // label shows the current scope.
                let n = app.calendars.len();
                let pos = app.search_filter
                    .calendar_ids
                    .first()
                    .and_then(|id| app.calendars.iter().position(|c| &c.id == id));
                let scope_label = match pos {
                    Some(i) => app.calendars[i].summary.clone(),
                    None => gcalendar_i18n::tr(&app.locale, "search.filter.calendar_all")
                        .unwrap_or_default(),
                };
                if ui
                    .add(
                        egui::Button::new(txt(scope_label, 11.0, t.muted))
                            .fill(t.surface)
                            .corner_radius(10.0),
                    )
                    .on_hover_text(
                        gcalendar_i18n::tr(&app.locale, "search.filter.calendar")
                            .unwrap_or_default(),
                    )
                    .clicked()
                {
                    // pos None → next 0 (first calendar or "all" when there
                    // are none); last index wraps to `n` = "all".
                    let next = pos.map(|i| (i + 1) % (n + 1)).unwrap_or(0);
                    app.search_filter.calendar_ids = match next {
                        i if i < n => vec![app.calendars[i].id.clone()],
                        _ => vec![],
                    };
                    app.palette_hits = None;
                }
                // Save the current (query, filter) snapshot; needs a query.
                let can_save = !app.palette_query.trim().is_empty();
                let save = ui.add_enabled(
                    can_save,
                    egui::Button::new(txt(
                        gcalendar_i18n::tr(&app.locale, "search.saved.save").unwrap_or_default(),
                        11.0,
                        if can_save { t.accent } else { t.muted },
                    ))
                    .fill(t.surface)
                    .corner_radius(10.0),
                );
                let save = if can_save {
                    save
                } else {
                    save.on_hover_text(
                        gcalendar_i18n::tr(&app.locale, "search.saved.need_query")
                            .unwrap_or_default(),
                    )
                };
                if save.clicked() {
                    app.save_current_search();
                }
            });

            // ---- 0.7.0: colour chips — multi-select OR over the 11 palette
            //     slots. A swatch toggles its slot id (1..=11) in
            //     `search_filter.color_ids`; an empty list = no colour
            //     restriction. Swatches render the *effective* event palette
            //     (preset slots 1..=11 + 0.11.0 custom colours 12+) via
            //     `effective_event_palette`, so the chips match what the grid
            //     shows.
            let cols = effective_event_palette(app);
            let color_on = !app.search_filter.color_ids.is_empty();
            ui.horizontal_wrapped(|ui| {
                ui.label(txt(
                    gcalendar_i18n::tr(&app.locale, "search.filter.color")
                        .unwrap_or_default(),
                    10.5,
                    t.muted,
                ));
                // "All colours" chip: active while no slot is picked;
                // clicking it clears the pick (mirrors the date-range
                // "All" chip).
                if ui
                    .add(
                        egui::Button::new(txt(
                            gcalendar_i18n::tr(&app.locale, "search.filter.color_all")
                                .unwrap_or_default(),
                            10.5,
                            if color_on { t.muted } else { t.accent },
                        ))
                        .fill(if color_on { t.surface } else { t.accent_container })
                        .corner_radius(10.0),
                    )
                    .clicked()
                {
                    if color_on {
                        app.search_filter.color_ids.clear();
                        app.palette_hits = None;
                    }
                }
                for (n, hex) in cols.iter() {
                    let n = *n;
                    let picked = app.search_filter.color_ids.iter().any(|c| *c == n);
                    let sw = hex_color(hex, t.accent);
                    let label = if n >= palette::FIRST_CUSTOM_ID {
                        hex.clone()
                    } else {
                        color_name(&app.locale, n)
                    };
                    if ui
                        .add(
                            egui::Button::new(txt(
                                label,
                                10.5,
                                if picked { t.accent } else { t.text2 },
                            ))
                            .fill(sw.gamma_multiply(0.25))
                            .stroke(Stroke::new(if picked { 2.0 } else { 1.0 }, sw))
                            .corner_radius(10.0),
                        )
                        .clicked()
                    {
                        let ids = &mut app.search_filter.color_ids;
                        match ids.iter().position(|c| *c == n) {
                            Some(pos) => {
                                ids.remove(pos);
                                // Reaching the empty state is a filter
                                // change too — drop the cached hits.
                                if ids.is_empty() {
                                    app.palette_hits = None;
                                }
                            }
                            None => {
                                ids.push(n);
                                app.palette_hits = None;
                            }
                        }
                    }
                }
            });

            // Saved searches: click reloads the (query, filter), ✕ deletes.
            if app.saved_searches.is_empty() {
                ui.label(txt(
                    gcalendar_i18n::tr(&app.locale, "search.saved.empty").unwrap_or_default(),
                    11.0,
                    t.muted,
                ));
            } else {
                ui.label(strong(
                    gcalendar_i18n::tr(&app.locale, "search.saved.title").unwrap_or_default(),
                    11.0,
                    t.accent,
                ));
                let saved: Vec<gcalendar_db::SavedSearch> =
                    app.saved_searches.iter().take(5).cloned().collect();
                for s in &saved {
                    let label = if s.query.trim().is_empty() {
                        s.name.clone()
                    } else {
                        s.query.clone()
                    };
                    ui.horizontal(|ui| {
                        if ui.button(txt(label, 12.0, t.text)).clicked() {
                            app.apply_saved_search(s);
                        }
                        if ui
                            .add(
                                egui::Button::new(txt("✕", 11.0, t.muted))
                                    .frame(false)
                                    .corner_radius(8.0),
                            )
                            .on_hover_text(
                                gcalendar_i18n::tr(&app.locale, "search.saved.delete")
                                    .unwrap_or_default(),
                            )
                            .clicked()
                        {
                            app.remove_saved_search(&s.id);
                        }
                    });
                }
            }
            // P31: the date-jump row — above the events group (the ref's
            // 'jump' group), only when the query parses to a bare date.
            if let Some(label) = jump_label.clone() {
                let target = jump_date.unwrap_or(app.anchor);
                search_hit_row(ui, app, t, 0, label, None, None, |app| {
                    // The same anchor jump the keyboard path runs.
                    app.anchor = target;
                    app.palette_open = false;
                });
            }
            // Events (open in the editor, as before).
            if !events.is_empty() {
                ui.label(strong(gcalendar_i18n::tr(&app.locale, "events").unwrap_or_default(), 12.0, t.accent));
            }
            for (i, h) in events.iter().enumerate() {
                let ev = match h {
                    gcalendar_db::SearchHit::Event(e) => e,
                    _ => unreachable!(),
                };
                // P29: colour dot (the event's palette solid) + the
                // "MMM d · HH:mm" sublabel (all-day → date + the word).
                let dot = Some(palette_color_for(app, ev.color_id, t));
                let sub = Some(search_event_sublabel(app, ev));
                search_hit_row(ui, app, t, i + jump_offset, ev.summary.clone(), sub, dot, |app| {
                    let id = ev.id.clone();
                    app.selected = Some(id);
                    app.selected_occurrence = None;
                    app.editor_open = true;
                    app.palette_open = false;
                });
            }

            // Tasks (D11: open the tasks right rail so the task is visible —
            // tasks migrated out of the left sidebar, so the sidebar no longer
            // has to open for them).
            if !tasks.is_empty() {
                ui.label(strong(gcalendar_i18n::tr(&app.locale, "tasks").unwrap_or_default(), 12.0, t.accent));
            }
            for (i, h) in tasks.iter().enumerate() {
                if let Some(task) = h.as_task() {
                    // P29: the due-date sublabel (or the list title when
                    // there is no due) — no dot on task rows (the ref's
                    // task rows show the due date only).
                    let sub = search_task_sublabel(app, task);
                    search_hit_row(ui, app, t, events.len() + i + jump_offset, task.title.clone(), sub, None, |app| {
                        set_tasks_rail_open(app, true);
                        app.palette_open = false;
                    });
                }
            }

            // Calendars (toggle visibility, persisted).
            if !calendars.is_empty() {
                ui.label(strong(gcalendar_i18n::tr(&app.locale, "panel.calendars").unwrap_or_default(), 12.0, t.accent));
            }
            for (i, h) in calendars.iter().enumerate() {
                if let Some(cal) = h.as_calendar() {
                    // P29: the small swatch dot (the calendar's palette
                    // solid) next to the plain label.
                    let dot = Some(palette_color_for(app, cal.color_id, t));
                    search_hit_row(
                        ui,
                        app,
                        t,
                        events.len() + tasks.len() + i + jump_offset,
                        cal.summary.clone(),
                        None,
                        dot,
                        |app| {
                            let id = cal.id.clone();
                            if let Some(j) = app.calendars.iter().position(|c| c.id == id) {
                                app.calendars[j].is_selected = !app.calendars[j].is_selected;
                                app.persist_calendar_selection();
                            }
                            app.palette_open = false;
                        },
                    );
                }
            }

            // P30: the actions group — the full list on an empty query,
            // the substring-filtered rows otherwise (the ref's rule).
            // Shortcut rows show their key hint in the right slot; the
            // cycle toggles show the current value instead; Sync shows the
            // pending-changes word (falling back to the hint).
            if !actions.is_empty() {
                ui.label(strong(set_tr(app, "palette.actions"), 12.0, t.accent));
                for (i, (kind, label, hint, sub)) in actions.iter().enumerate() {
                    let right = sub
                        .clone()
                        .or_else(|| hint.map(|h| h.to_string()));
                    let idx =
                        events.len() + tasks.len() + calendars.len() + i + jump_offset;
                    let kind = *kind;
                    search_hit_row(ui, app, t, idx, label.clone(), right, None, move |app| {
                        run_palette_action(app, ctx, kind);
                        app.palette_open = false;
                    });
                }
            }

            if hits.is_empty() && !app.palette_query.trim().is_empty() {
                ui.label(txt("—", 12.0, t.muted));
            }

            let n = app
                .tasks
                .iter()
                .filter(|x| x.status == TaskStatus::NeedsAction)
                .filter(|x| {
                    app.selected_account
                        .as_ref()
                        .map_or(true, |sel| &x.account_id == sel)
                })
                .count();
            ui.label(txt(
                format!("{} {}", n, gcalendar_i18n::tr(&app.locale, "palette.tasks").unwrap_or_default()),
                11.0,
                t.muted,
            ));
        
    };
    if let Some(_anchor) = anchor {
        egui::Area::new(egui::Id::unique("search_dropdown"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::LEFT_TOP, [left, top])
            .interactable(true)
            .show(ctx, |ui| {
                if alpha < 1.0 {
                    ui.multiply_opacity(alpha);
                }
                egui::Frame::default()
                    .fill(t.surface)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(12.0)
                    .shadow(egui::epaint::Shadow {
                        color: t.shadow_lg,
                        offset: [0, 8],
                        blur: 24,
                        spread: 0,
                    })
                    .show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .max_height(avail_h)
                            .show(ui, |ui| {
                                ui.set_max_width(panel_w - 24.0);
                                content(ui);
                            });
                    });
            });
    } else {
        // First frame: the pill has not laid out yet, so the legacy
        // floating Window keeps working (it is a one-frame fallback).
        egui::Window::new(win_title)
            .default_pos([300.0, 60.0])
            .show(ctx, |ui| {
                if alpha < 1.0 {
                    ui.multiply_opacity(alpha);
                }
                content(ui);
            });
    }
}

fn quick_add(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    // Initialize draft on first open
    if app.quickadd_draft.is_none() {
        let now = Utc::now();
        let prefill = app.quickadd_prefill;
        let (start, end, all_day) = prefill.unwrap_or((
            now,
            now + chrono::Duration::minutes(app.snap(30)),
            false,
        ));
        let display_tz = app.display_tz.clone().unwrap_or_else(|| "UTC".to_string());
        app.quickadd_draft = Some(QuickAddDraft {
            title: String::new(),
            schedule: QuickAddScheduleDraft {
                start: Some(start),
                end: Some(end),
                all_day,
                timezone: display_tz.clone(),
                rrule: None,
                recurrence_phrase: String::new(),
            },
            guests: QuickAddGuestsDraft::default(),
            meet: QuickAddMeetDraft::default(),
            location: String::new(),
            description: String::new(),
            calendar_settings: QuickAddCalendarSettingsDraft {
                calendar_id: None,
                color_id: None,
                availability: gcalendar_core::models::Availability::Busy,
                visibility: gcalendar_core::models::Visibility::Default,
                reminders_use_default: true,
                reminders_custom: vec![],
            },
        });
        // Initialize sections as collapsed by default
        app.quickadd_sections_open = [false; 6];
        // 0.5.1: refresh the template picker's list on every open (the
        // store is the source of truth; saves/deletes reload through the
        // same method).
        app.reload_event_templates();
    }

    // Compute anchored position
    let monitor_size = ctx.input(|i| i.viewport().monitor_size).unwrap_or(egui::vec2(800.0, 600.0));
    let popover_width = 448.0;
    let popover_max_height = (monitor_size.y * 0.88).min(680.0).max(280.0);
    let margin = 12.0;

    let anchor_pos = app.quickadd_anchor.unwrap_or_else(|| {
        egui::pos2(monitor_size.x / 2.0, monitor_size.y / 2.0)
    });

    // Try right of anchor first, flip left on overflow
    let mut popover_pos = egui::pos2(anchor_pos.x + 16.0, anchor_pos.y - popover_max_height / 2.0);
    if popover_pos.x + popover_width > monitor_size.x - margin {
        popover_pos.x = anchor_pos.x - popover_width - 16.0;
    }
    // Clamp Y
    popover_pos.y = popover_pos.y.clamp(margin, monitor_size.y - popover_max_height - margin);

    // Use egui::Area for fixed positioning with drag support
    let area_id = egui::Id::unique("quick_add_popover");

    egui::Area::new(area_id)
        .fixed_pos(popover_pos)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            // Check if click outside to close
            let popover_rect = ui.max_rect();
            let response = ui.allocate_rect(popover_rect, egui::Sense::hover());
            if ctx.input(|i| i.pointer.any_click()) && !response.rect.contains(ctx.input(|i| i.pointer.interact_pos().unwrap_or_default())) {
                // Click outside - will be handled by the overlay cascade
            }

            let frame = egui::Frame::popup(&ctx.style_of(egui::Theme::Dark))
                .fill(t.surface)
                .corner_radius(egui::CornerRadius::same(24))
                .shadow(egui::epaint::Shadow {
                    color: t.shadow_lg,
                    offset: [0, 4],
                    blur: 16,
                    spread: 0,
                })
                .stroke(egui::Stroke::new(1.0, t.border))
                .inner_margin(0.0);

            frame.show(ui, |ui| {
                ui.set_min_width(popover_width);
                ui.set_max_width(popover_width);
                ui.set_max_height(popover_max_height);

                    // Grip bar + close button
                    ui.horizontal(|ui| {
                        // Grip handle
                        let (grip_rect, grip_resp) = ui.allocate_exact_size(
                            egui::vec2(popover_width - 48.0, 32.0),
                            egui::Sense::drag(),
                        );
                        if grip_resp.dragged() {
                            if app.quickadd_popover_drag.is_none() {
                                app.quickadd_popover_drag = Some(QuickAddPopoverDrag {
                                    start_pos: ctx.input(|i| i.pointer.interact_pos().unwrap_or_default()),
                                    popover_pos,
                                });
                            }
                            if let Some(drag) = &mut app.quickadd_popover_drag {
                                let delta = ctx.input(|i| i.pointer.interact_pos().unwrap_or_default()) - drag.start_pos;
                                drag.popover_pos += delta;
                                // Clamp to screen
                                drag.popover_pos.x = drag.popover_pos.x.clamp(margin, monitor_size.x - popover_width - margin);
                                drag.popover_pos.y = drag.popover_pos.y.clamp(margin, monitor_size.y - popover_max_height - margin);
                                app.quickadd_anchor = Some(drag.popover_pos);
                            }
                        } else if grip_resp.drag_stopped() {
                            app.quickadd_popover_drag = None;
                        }
                        let grip_resp = grip_resp.on_hover_text(
                            gcalendar_i18n::tr(&app.locale, "quickadd.title").unwrap_or_default(),
                        );
                        ui.add_space(8.0);
                        // Grip visual
                        let painter = ui.painter();
                        let grip_center = grip_rect.center();
                        for i in 0..3 {
                            let x = grip_center.x - 12.0 + i as f32 * 12.0;
                            painter.circle_filled(
                                egui::pos2(x, grip_center.y),
                                2.0,
                                t.muted,
                            );
                        }

                        // Close button
                        let (close_rect, close_resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
                        let close_resp = close_resp.on_hover_text(
                            gcalendar_i18n::tr(&app.locale, "popover.close").unwrap_or_default(),
                        );
                        if close_resp.clicked() {
                            app.quickadd_open = false;
                            app.quickadd_draft = None;
                            app.quickadd_prefill = None;
                        }
                        let painter = ui.painter();
                        let cr = close_rect.center();
                        painter.line_segment([
                            cr - egui::vec2(6.0, 6.0),
                            cr + egui::vec2(6.0, 6.0),
                        ], egui::Stroke::new(2.0, t.muted));
                        painter.line_segment([
                            cr + egui::vec2(-6.0, 6.0),
                            cr + egui::vec2(6.0, -6.0),
                        ], egui::Stroke::new(2.0, t.muted));
                    });

                    // Title input
                    ui.add_space(8.0);
                    let title_response = ui.add(
                        egui::TextEdit::singleline(
                            &mut app.quickadd_draft.as_mut().unwrap().title
                        )
                        .font(egui::FontId::proportional(19.0))
                        .hint_text(gcalendar_i18n::tr(&app.locale, "quickadd.title_placeholder").unwrap_or_default())
                        .desired_width(popover_width - 32.0)
                    );
                    // Autofocus on first frame
                    if app.quickadd_open && !ctx.memory(|m| m.has_focus(title_response.id)) {
                        title_response.request_focus();
                    }
                    // Bottom border accent
                    let title_rect = title_response.rect;
                    ui.painter().line_segment([
                        title_rect.left_bottom(),
                        title_rect.right_bottom(),
                    ], egui::Stroke::new(2.0, t.accent));
                    // P13: 0.27.0 — the quick-add title field is auto-focused
                    // on open; the ring makes the focus state explicit (the
                    // underline accent alone is easy to miss on the 19 px
                    // headline size).
                    draw_focus_ring(
                        ui,
                        title_response.rect,
                        title_response.has_focus(),
                        t,
                    );
                    ui.add_space(12.0);

                    // Event | Task pill tabs
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        for (mode, key) in [
                            (QuickAddMode::TimeRange, "quickadd.time"),
                            (QuickAddMode::Task, "quickadd.task"),
                        ] {
                            let is_active = app.quickadd_mode == mode;
                            let label = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
                            let resp = ui.selectable_label(is_active, &label);
                            if resp.clicked() {
                                app.quickadd_mode = mode;
                            }
                            // Style: accent container for active
                            if is_active {
                                let rect = resp.rect;
                                ui.painter().rect_filled(
                                    rect.expand(4.0),
                                    egui::CornerRadius::same(8),
                                    t.accent_container,
                                );
                                // Repaint label on top
                                ui.painter().text(
                                    rect.center(),
                                    egui::Align2::CENTER_CENTER,
                                    label,
                                    egui::FontId::proportional(13.0),
                                    t.accent,
                                );
                            }
                        }
                        // All-day as a toggle chip
                        let draft = app.quickadd_draft.as_mut().unwrap();
                        let mut all_day = draft.schedule.all_day;
                        let all_day_label = gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default();
                        let resp = ui.selectable_label(all_day, all_day_label);
                        if resp.clicked() {
                            draft.schedule.all_day = !all_day;
                        }
                    });
                    ui.add_space(12.0);

                    // Six collapsible sections
                    let section_labels = [
                        ("quickadd.schedule.summary", "🕐"), // Clock
                        ("quickadd.guests.add", "👥"),         // Users
                        ("quickadd.meet.video_call", "📹"),    // Video Meet
                        ("quickadd.location", "📍"),           // MapPin
                        ("quickadd.description", "📝"),        // AlignLeft
                        ("quickadd.calendar_settings", "⚙️"),  // Calendar settings
                    ];

                    for (i, (key, icon)) in section_labels.iter().enumerate() {
                        let is_open = app.quickadd_sections_open[i];
                        let label = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
                        
                        // Summary line for collapsed state
                        let summary = match i {
                            0 => {
                                let d = &app.quickadd_draft.as_ref().unwrap().schedule;
                                if d.all_day {
                                    gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default()
                                } else if let (Some(s), Some(e)) = (d.start, d.end) {
                                    format!("{} – {}", app.hm(&s), app.hm(&e))
                                } else {
                                    String::new()
                                }
                            }
                            1 => {
                                let g = &app.quickadd_draft.as_ref().unwrap().guests;
                                if g.attendees.is_empty() {
                                    gcalendar_i18n::tr(&app.locale, "quickadd.guests.add").unwrap_or_default()
                                } else {
                                    gcalendar_i18n::fmt_msg(
                                        &gcalendar_i18n::tr(&app.locale, "quickadd.guests.count").unwrap_or_default(),
                                        &[&g.attendees.len().to_string()],
                                    )
                                }
                            }
                            2 => {
                                let m = &app.quickadd_draft.as_ref().unwrap().meet;
                                if m.enabled {
                                    gcalendar_i18n::tr(&app.locale, "quickadd.meet.video_call").unwrap_or_default()
                                } else {
                                    String::new()
                                }
                            }
                            3 => {
                                let loc = &app.quickadd_draft.as_ref().unwrap().location;
                                if loc.is_empty() { String::new() } else { loc.clone() }
                            }
                            4 => {
                                let desc = &app.quickadd_draft.as_ref().unwrap().description;
                                if desc.is_empty() { String::new() } else { desc.clone() }
                            }
                            5 => {
                                let cs = &app.quickadd_draft.as_ref().unwrap().calendar_settings;
                                if let Some(cal_id) = &cs.calendar_id {
                                    if let Some(cal) = app.calendars.iter().find(|c| &c.id == cal_id) {
                                        cal.summary.clone()
                                    } else { String::new() }
                                } else { String::new() }
                            }
                            _ => String::new(),
                        };

                        // Collapsible header
                        ui.horizontal(|ui| {
                            ui.add_space(16.0);
                            // Icon
                            ui.label(txt(icon.to_string(), 16.0, t.text));
                            ui.add_space(8.0);
                            // Label
                            ui.label(txt(label.clone(), 14.0, t.text));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.add_space(16.0);
                                // Chevron
                                let chevron = if is_open { "▲" } else { "▼" };
                                ui.label(txt(chevron.to_string(), 12.0, t.muted));
                            });
                        });
                        ui.add_space(4.0);

                        if !summary.is_empty() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.add_space(40.0);
                                ui.label(txt(summary, 12.0, t.muted));
                            });
                        }
                        ui.add_space(4.0);

                        // Click to toggle
                        let header_rect = ui.max_rect();
                        let header_response = ui.allocate_rect(
                            egui::Rect::from_min_size(
                                header_rect.min - egui::vec2(0.0, 20.0),
                                egui::vec2(popover_width, 40.0),
                            ),
                            egui::Sense::click(),
                        );
                        if header_response.clicked() {
                            app.quickadd_sections_open[i] = !is_open;
                        }

                        // Expanded content
                        if is_open {
                            ui.add_space(8.0);
                            match i {
                                0 => render_schedule_section(ui, app, t, popover_width, ctx),
                                1 => render_guests_section(ui, app, t, popover_width),
                                2 => render_meet_section(ui, app, t, popover_width),
                                3 => render_location_section(ui, app, t, popover_width),
                                4 => render_description_section(ui, app, t, popover_width),
                                5 => render_calendar_settings_section(ui, app, t, popover_width),
                                _ => {}
                            }
                            ui.add_space(8.0);
                        }

                        // Divider
                        ui.add_space(4.0);
                        ui.painter().line_segment([
                            egui::pos2(16.0, ui.max_rect().max.y),
                            egui::pos2(popover_width - 16.0, ui.max_rect().max.y),
                        ], egui::Stroke::new(1.0, t.border));
                        ui.add_space(8.0);
                    }

                    // Footer: More options | Save
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        let more_label = gcalendar_i18n::tr(&app.locale, "quickadd.more_options").unwrap_or_default();
                        if ui.button(txt(more_label, 13.0, t.accent)).clicked() {
                            app.quickadd_handoff_to_editor = true;
                            app.quickadd_open = false;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(16.0);
                            let save_label = gcalendar_i18n::tr(&app.locale, "quickadd.save").unwrap_or_default();
                            // Always enabled: an empty title saves with a localized
                            // default title (see submit_quick_add_popover), so a
                            // dragged grid span is never lost behind a dead button.
                            // 0.25.0 (P2): accent-filled surface → on-accent token.
                            let save_resp = ui.add(
                                egui::Button::new(txt(save_label, 13.0, t.on_accent))
                                    .fill(t.accent)
                                    .corner_radius(egui::CornerRadius::same(20))
                                    .min_size(egui::vec2(80.0, 36.0)),
                            );
                            if save_resp.clicked() {
                                submit_quick_add_popover(app);
                            }
                        });
                    });
                    ui.add_space(16.0);
                });
        });

    // Update anchor if we dragged the popover
    if let Some(drag) = &app.quickadd_popover_drag {
        app.quickadd_anchor = Some(drag.popover_pos);
    }

    // Handle keyboard navigation for tabs (same as before)
    if !ctx.text_edit_focused()
        && crate::next_esc_target(&app.overlay_snapshot(ctx)) == crate::EscTarget::QuickAdd
    {
        const MODES: [QuickAddMode; 2] = [
            QuickAddMode::TimeRange,
            QuickAddMode::Task,
        ];
        let current = MODES
            .iter()
            .position(|m| *m == app.quickadd_mode)
            .unwrap_or(0);
        let next = if ctx.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
            (current + MODES.len() - 1) % MODES.len()
        } else if ctx.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
            (current + 1) % MODES.len()
        } else if ctx.input(|i| i.key_pressed(egui::Key::Home)) {
            0
        } else if ctx.input(|i| i.key_pressed(egui::Key::End)) {
            MODES.len() - 1
        } else {
            current
        };
        if next != current {
            app.quickadd_mode = MODES[next];
        }
    }
}

// Section renderers
fn render_schedule_section(
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    width: f32,
    ctx: &egui::Context,
) {
    let draft = app.quickadd_draft.as_mut().unwrap();
    let schedule = &mut draft.schedule;
    // Keep the selection while the user edits fields; the phrase text is the
    // source of truth for the rule, so the derived preset is only for display.
    let preset_id = egui::Id::new("quickadd_rec_preset");
    let mut preset: RecurrencePreset = ui
        .ctx()
        .data_mut(|d| d.get_persisted::<RecurrencePreset>(preset_id))
        .unwrap_or(RecurrencePreset::None);

    ui.horizontal(|ui| {
        ui.add_space(40.0);
        // Date/time inputs
        let start = schedule.start.unwrap_or_else(|| Utc::now());
        let end = schedule.end.unwrap_or_else(|| Utc::now() + chrono::Duration::minutes(30));
        
        let date_str = gcalendar_i18n::format_datetime(&app.locale, &start, gcalendar_i18n::DateFormat::Short);
        ui.label(txt(date_str, 13.0, t.text));
        
        if !schedule.all_day {
            let start_time = start.format("%H:%M").to_string();
            let end_time = end.format("%H:%M").to_string();
            ui.label(txt(format!("{} – {}", start_time, end_time), 13.0, t.text));
        }
    });
    // All-day checkbox
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        let mut all_day = schedule.all_day;
        if ui.checkbox(&mut all_day, gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default()).changed() {
            schedule.all_day = all_day;
        }
    });
    // Timezone
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "quickadd.schedule.timezone").unwrap_or_default(), 13.0, t.muted));
        ui.add_space(8.0);
        ui.text_edit_singleline(&mut schedule.timezone);
    });
    // Recurrence preset picker: selecting a preset fills the phrase field
    // below with its canonical NLP phrase (0.4.3); the phrase is parsed on
    // save into the RRULE.
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "rec.label").unwrap_or_default(), 13.0, t.muted));
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("quickadd_rec_preset")
            .selected_text(gcalendar_i18n::tr(&app.locale, preset.label_key()).unwrap_or_default())
            .show_ui(ui, |ui| {
                for p in RecurrencePreset::ALL {
                    ui.selectable_value(
                        &mut preset,
                        p,
                        txt(gcalendar_i18n::tr(&app.locale, p.label_key()).unwrap_or_default(), 13.0, t.text),
                    );
                }
            });
        if let Some(phrase) = preset.phrase_for() {
            schedule.recurrence_phrase = phrase.to_string();
        }
        ui.ctx().data_mut(|d| d.insert_persisted(preset_id, preset));
    });
    // 0.4.3 NLP recurrence: free-text phrase, parsed on save (empty → untouched)
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        let mut phrase = std::mem::take(&mut schedule.recurrence_phrase);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut phrase)
                .id(egui::Id::new("quickadd_recurrence_phrase"))
                .font(egui::FontId::proportional(13.0))
                .text_color(t.text)
                .hint_text(gcalendar_i18n::tr(&app.locale, "quickadd.schedule.recurrence_hint").unwrap_or_default())
                .desired_width(width - 100.0),
        );
        // Keep one canonical rule in both places: a valid typed phrase
        // updates the schedule's rrule; an empty/unparseable phrase leaves
        // the preset's rule untouched.
        if resp.changed() {
            if let Some(parsed) = gcalendar_core::recur_nlp::parse_recurrence_phrase(
                phrase.trim(),
                &app.locale,
                Utc::now(),
            ) {
                schedule.rrule = Some(parsed.rrule);
            }
        }
        schedule.recurrence_phrase = phrase;
    });

    // Templates (0.5.1): a picker over the saved templates — selecting a
    // name prefills the current draft (the pure half is
    // gcalendar_core::templates::apply_template) — plus the "save as
    // template" name field. The list is reloaded on every popover open.
    {
        let templates = app.event_templates.clone();
        let mut delete_target: Option<gcalendar_core::templates::EventTemplate> = None;
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            ui.label(txt(
                gcalendar_i18n::tr(&app.locale, "templates.title").unwrap_or_default(),
                13.0,
                t.muted,
            ));
            ui.add_space(8.0);
            if templates.is_empty() {
                ui.label(txt(
                    gcalendar_i18n::tr(&app.locale, "templates.empty").unwrap_or_default(),
                    11.0,
                    t.muted,
                ));
            } else {
                egui::ComboBox::from_id_salt("quickadd_template")
                    .selected_text(
                        gcalendar_i18n::tr(&app.locale, "templates.apply").unwrap_or_default(),
                    )
                    .show_ui(ui, |ui| {
                        for tmpl in &templates {
                            let name = tmpl.name.clone();
                            if ui.button(txt(name, 12.0, t.text)).clicked() {
                                app.apply_event_template(tmpl);
                            }
                        }
                    });
                let delete_label =
                    gcalendar_i18n::tr(&app.locale, "templates.delete").unwrap_or_default();
                for tmpl in &templates {
                    let resp = ui
                        .small_button(txt(delete_label.clone(), 11.0, t.muted))
                        .on_hover_text(tmpl.name.clone());
                    if resp.clicked() {
                        delete_target = Some(tmpl.clone());
                    }
                }
            }
        });
        // 0.13.0: deleting a template asks first — the confirm dialog owns
        // the actual `remove_event_template` call.
        if let Some(tmpl) = delete_target {
            open_template_delete_modal(ctx, &tmpl);
        }
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            let prompt =
                gcalendar_i18n::tr(&app.locale, "templates.name_prompt").unwrap_or_default();
            ui.add(
                egui::TextEdit::singleline(&mut app.quickadd_template_name)
                    .hint_text(prompt)
                    .desired_width(width - 180.0),
            );
            let save_label =
                gcalendar_i18n::tr(&app.locale, "templates.save").unwrap_or_default();
            let save_resp = ui.add_enabled(
                !app.quickadd_template_name.trim().is_empty(),
                egui::Button::new(txt(save_label, 11.0, t.accent)).corner_radius(10.0),
            );
            if save_resp.clicked() {
                let name = app.quickadd_template_name.clone();
                app.save_current_event_template(&name);
            }
        });
    }
}

fn render_guests_section(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, width: f32) {
    let draft = app.quickadd_draft.as_mut().unwrap();
    let guests = &mut draft.guests;

    // Email input + Plus button
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        let mut email = String::new();
        let resp = ui.add(
            egui::TextEdit::singleline(&mut email)
                .hint_text(gcalendar_i18n::tr(&app.locale, "quickadd.guests.add").unwrap_or_default())
                .desired_width(width - 100.0),
        );
        if resp.lost_focus() && !email.trim().is_empty() {
            guests.attendees.push(QuickAddAttendee {
                email: email.trim().to_string(),
                name: None,
                status: gcalendar_core::models::AttendeeStatus::NeedsAction,
            });
        }
        if ui
            .button("+")
            .on_hover_text(
                gcalendar_i18n::tr(&app.locale, "quickadd.guests.add").unwrap_or_default(),
            )
            .clicked()
            && !email.trim().is_empty()
        {
            guests.attendees.push(QuickAddAttendee {
                email: email.trim().to_string(),
                name: None,
                status: gcalendar_core::models::AttendeeStatus::NeedsAction,
            });
        }
    });
    // Attendee chips
    if !guests.attendees.is_empty() {
        let mut to_remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.add_space(40.0);
            for (idx, attendee) in guests.attendees.iter().enumerate() {
                let (chip_rect, _) = ui.allocate_exact_size(egui::vec2(120.0, 28.0), egui::Sense::hover());
                ui.painter().rect_filled(
                    chip_rect,
                    egui::CornerRadius::same(14),
                    t.accent_container,
                );
                ui.painter().text(
                    chip_rect.center() - egui::vec2(16.0, 0.0),
                    egui::Align2::CENTER_CENTER,
                    attendee.email.clone(),
                    egui::FontId::proportional(12.0),
                    t.text,
                );
                // X button
                let x_rect = egui::Rect::from_min_size(
                    chip_rect.right_top() - egui::vec2(24.0, 0.0),
                    egui::vec2(24.0, 28.0),
                );
                let x_resp = ui
                    .allocate_rect(x_rect, egui::Sense::click())
                    .on_hover_text(
                        gcalendar_i18n::tr(&app.locale, "reminder_editor.remove").unwrap_or_default(),
                    );
                if x_resp.clicked() {
                    to_remove = Some(idx);
                }
                ui.painter().text(
                    x_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "✕",
                    egui::FontId::proportional(10.0),
                    t.muted,
                );
            }
        });
        if let Some(idx) = to_remove {
            guests.attendees.remove(idx);
        }
    }
    // Send updates dropdown
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt("Send updates:", 12.0, t.muted));
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("send_updates")
            .selected_text(match guests.send_updates {
                QuickAddSendUpdates::All => "All guests",
                QuickAddSendUpdates::ExternalOnly => "External only",
                QuickAddSendUpdates::None => "Don't send",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut guests.send_updates, QuickAddSendUpdates::All, "All guests");
                ui.selectable_value(&mut guests.send_updates, QuickAddSendUpdates::ExternalOnly, "External only");
                ui.selectable_value(&mut guests.send_updates, QuickAddSendUpdates::None, "Don't send");
            });
    });
    // Offline warning chip
    if guests.offline_warning {
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            let (chip_rect, _) = ui.allocate_exact_size(egui::vec2(width - 80.0, 28.0), egui::Sense::hover());
            ui.painter().rect_filled(chip_rect, egui::CornerRadius::same(14), t.warning_bg);
            ui.painter().text(
                chip_rect.center(),
                egui::Align2::CENTER_CENTER,
                gcalendar_i18n::tr(&app.locale, "quickadd.guests.pending_until_online").unwrap_or_default(),
                egui::FontId::proportional(12.0),
                t.warning,
            );
        });
    }
}

fn render_meet_section(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, width: f32) {
    let draft = app.quickadd_draft.as_mut().unwrap();
    let meet = &mut draft.meet;

    ui.horizontal(|ui| {
        ui.add_space(40.0);
        // Toggle with accent icon + check circle
        let mut enabled = meet.enabled;
        if ui.checkbox(&mut enabled, gcalendar_i18n::tr(&app.locale, "quickadd.meet.video_call").unwrap_or_default()).changed() {
            meet.enabled = enabled;
        }
        if enabled {
            ui.label(txt("✓", 16.0, t.accent));
        }
    });
    // Offline warning
    if meet.offline_warning {
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            let (chip_rect, _) = ui.allocate_exact_size(egui::vec2(width - 80.0, 28.0), egui::Sense::hover());
            ui.painter().rect_filled(chip_rect, egui::CornerRadius::same(14), t.warning_bg);
            ui.painter().text(
                chip_rect.center(),
                egui::Align2::CENTER_CENTER,
                gcalendar_i18n::tr(&app.locale, "quickadd.meet.offline").unwrap_or_default(),
                egui::FontId::proportional(12.0),
                t.warning,
            );
        });
    }
}

fn render_location_section(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, width: f32) {
    let draft = app.quickadd_draft.as_mut().unwrap();
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.add(
            egui::TextEdit::singleline(&mut draft.location)
                .hint_text(gcalendar_i18n::tr(&app.locale, "popover.location_placeholder").unwrap_or_default())
                .desired_width(width - 80.0),
        );
    });
}

fn render_description_section(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, width: f32) {
    let draft = app.quickadd_draft.as_mut().unwrap();
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.add(
            egui::TextEdit::multiline(&mut draft.description)
                .hint_text("Add description...")
                .desired_width(width - 80.0)
                .desired_rows(3),
        );
    });
}

fn render_calendar_settings_section(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, width: f32) {
    let draft = app.quickadd_draft.as_mut().unwrap();
    let cs = &mut draft.calendar_settings;

    // Calendar dropdown (with dot color)
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "quickadd.calendar").unwrap_or_default(), 13.0, t.muted));
        ui.add_space(8.0);
        let selected_cal = cs.calendar_id.as_ref()
            .and_then(|id| app.calendars.iter().find(|c| &c.id == id))
            .map(|c| c.summary.clone())
            .unwrap_or_else(|| gcalendar_i18n::tr(&app.locale, "popover.target_calendar").unwrap_or_default());
        egui::ComboBox::from_id_salt("quickadd_calendar")
            .selected_text(selected_cal)
            .show_ui(ui, |ui| {
                for cal in &app.calendars {
                    // Calendar doesn't have color_id, use accent
                    let mut text = cal.summary.clone();
                    // Could add a color dot here
                    ui.selectable_value(&mut cs.calendar_id, Some(cal.id.clone()), text);
                }
            });
    });
    // Color dropdown (11 colors + "Calendar default")
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "quickadd.color").unwrap_or_default(), 13.0, t.muted));
        ui.add_space(8.0);
        let selected_color = cs.color_id.as_ref()
            .map(|id| format!("Color {}", id))
            .unwrap_or_else(|| gcalendar_i18n::tr(&app.locale, "quickadd.calendar").unwrap_or_default() + " default");
        egui::ComboBox::from_id_salt("quickadd_color")
            .selected_text(selected_color)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut cs.color_id, None, "Calendar default");
                for (id, name) in GOOGLE_COLOR_NAMES {
                    ui.selectable_value(&mut cs.color_id, Some(id.parse::<u8>().unwrap_or(1)), *name);
                }
            });
    });
    // Availability dropdown
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "quickadd.availability").unwrap_or_default(), 13.0, t.muted));
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("quickadd_availability")
            .selected_text(match cs.availability {
                gcalendar_core::models::Availability::Busy => "Busy",
                gcalendar_core::models::Availability::Free => "Free",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut cs.availability, gcalendar_core::models::Availability::Busy, "Busy");
                ui.selectable_value(&mut cs.availability, gcalendar_core::models::Availability::Free, "Free");
            });
    });
    // Visibility dropdown
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "quickadd.visibility").unwrap_or_default(), 13.0, t.muted));
        ui.add_space(8.0);
        egui::ComboBox::from_id_salt("quickadd_visibility")
            .selected_text(match cs.visibility {
                gcalendar_core::models::Visibility::Default => "Default",
                gcalendar_core::models::Visibility::Public => "Public",
                gcalendar_core::models::Visibility::Private => "Private",
                gcalendar_core::models::Visibility::Confidential => "Confidential",
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut cs.visibility, gcalendar_core::models::Visibility::Default, "Default");
                ui.selectable_value(&mut cs.visibility, gcalendar_core::models::Visibility::Public, "Public");
                ui.selectable_value(&mut cs.visibility, gcalendar_core::models::Visibility::Private, "Private");
                ui.selectable_value(&mut cs.visibility, gcalendar_core::models::Visibility::Confidential, "Confidential");
            });
    });
    // Reminders: use-default radio with inherited list preview | custom ReminderEditor
    ui.horizontal(|ui| {
        ui.add_space(40.0);
        let mut use_default = cs.reminders_use_default;
        if ui.checkbox(&mut use_default, gcalendar_i18n::tr(&app.locale, "quickadd.reminders.use_default").unwrap_or_default()).changed() {
            cs.reminders_use_default = use_default;
        }
    });
    if !cs.reminders_use_default {
        // Locale-cloned helpers: `cs` borrows `app.quickadd_draft`, so the
        // `unit_name(app, …)` helper can't be called inside the row loop.
        let locale = app.locale.clone();
        let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
        let unit_label = |u: ReminderUnit| -> String {
            let key = match u {
                ReminderUnit::Minute => "minutes_short",
                ReminderUnit::Hour => "hours_short",
                ReminderUnit::Day => "days_short",
                ReminderUnit::Week => "weeks_short",
            };
            tr(key)
        };
        // Custom reminders — add/edit/remove rows mirroring the D35 editor.
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            ui.label(txt(tr("quickadd.reminders.custom"), 13.0, t.muted));
        });
        let mut remove_idx: Option<usize> = None;
        for (i, reminder) in cs.reminders_custom.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.add_space(40.0);
                let mut amount_str = reminder.amount.to_string();
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut amount_str)
                            .desired_width(48.0)
                            .hint_text("15"),
                    )
                    .changed()
                    && let Ok(v) = amount_str.parse::<i64>()
                    && (0..=40320).contains(&v)
                {
                    reminder.amount = v;
                }
                egui::ComboBox::from_id_salt(("quickadd_reminder_unit", i))
                    .selected_text(unit_label(reminder.unit))
                    .show_ui(ui, |ui| {
                        for u in [
                            ReminderUnit::Minute,
                            ReminderUnit::Hour,
                            ReminderUnit::Day,
                            ReminderUnit::Week,
                        ] {
                            ui.selectable_value(&mut reminder.unit, u, unit_label(u));
                        }
                    });
                egui::ComboBox::from_id_salt(("quickadd_reminder_method", i))
                    .selected_text(
                        if reminder.method == gcalendar_core::models::ReminderMethod::Email {
                            tr("reminder_editor.method_email")
                        } else {
                            tr("reminder_editor.method_popup")
                        },
                    )
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut reminder.method,
                            gcalendar_core::models::ReminderMethod::Popup,
                            tr("reminder_editor.method_popup"),
                        );
                        ui.selectable_value(
                            &mut reminder.method,
                            gcalendar_core::models::ReminderMethod::Email,
                            tr("reminder_editor.method_email"),
                        );
                    });
                if ui
                    .small_button(txt(tr("reminder_editor.remove"), 11.0, t.now))
                    .clicked()
                {
                    remove_idx = Some(i);
                }
            });
        }
        if let Some(idx) = remove_idx {
            cs.reminders_custom.remove(idx);
        }
        // Add row — disabled at the 5-row cap (Event::validate's bound).
        let at_cap = cs.reminders_custom.len() >= EVENT_REMINDER_MAX;
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            if ui
                .add_enabled(
                    !at_cap,
                    egui::Button::new(txt(tr("reminder_editor.add"), 11.0, t.accent)),
                )
                .clicked()
            {
                cs.reminders_custom.push(Reminder {
                    method: gcalendar_core::models::ReminderMethod::Popup,
                    amount: 15,
                    unit: ReminderUnit::Minute,
                });
            }
        });
        if at_cap {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.add_space(40.0);
                ui.add(
                    egui::Label::new(txt(tr("validation.reminders_max"), 10.5, t.muted)).wrap(),
                );
            });
        }
    } else {
        ui.horizontal(|ui| {
            ui.add_space(40.0);
            ui.label(txt(gcalendar_i18n::tr(&app.locale, "detail.using_calendar_default").unwrap_or_default(), 12.0, t.muted));
        });
    }
}

/// Quick-Add: the `Event.reminders` list for the event created by the
/// popover. "Use default" stages no overrides (the calendar defaults apply);
/// otherwise the custom rows carry over — capped at the same 5-row bound
/// `Event::validate` enforces. Pure — unit-tested.
fn plan_quickadd_reminders_save(
    cs: &QuickAddCalendarSettingsDraft,
) -> Result<Vec<Reminder>, &'static str> {
    if cs.reminders_use_default {
        return Ok(Vec::new());
    }
    if cs.reminders_custom.len() > EVENT_REMINDER_MAX {
        return Err("validation.reminders_max");
    }
    Ok(cs.reminders_custom.clone())
}

// Submit from the new popover
/// The localized default title a Quick Add save gets when the user left the
/// title empty: a dragged grid span is stored with the mode's default title
/// instead of being discarded (drag-to-create regression, user report).
fn default_quickadd_title(mode: &QuickAddMode, locale: &str) -> String {
    let key = match mode {
        QuickAddMode::Task => "quickadd.default_task_title",
        _ => "quickadd.default_title",
    };
    gcalendar_i18n::tr(locale, key).unwrap_or_default()
}

fn submit_quick_add_popover(app: &mut GCalendarApp) {
    let draft = app.quickadd_draft.take().unwrap();
    // An empty title no longer discards a dragged grid span (user report:
    // drag establishes a visible range, but nothing is ever stored). The
    // range is kept and a localized default title per mode fills in.
    let text = {
        let t = draft.title.trim().to_string();
        if t.is_empty() {
            default_quickadd_title(&app.quickadd_mode, &app.locale)
        } else {
            t
        }
    };
    let acc = app
        .quickadd_account
        .clone()
        .or_else(|| app.selected_account.clone())
        .or_else(|| app.default_account_id.clone())
        .unwrap_or_else(|| data::WORK.to_string());
    let now = Utc::now();
    let prefill = app.quickadd_prefill.take();
    let from_grid = prefill.is_some();
    let (mut start, mut end, mut all_day) =
        prefill.unwrap_or((now, now + chrono::Duration::minutes(app.snap(30)), false));
    
    // Apply schedule from draft
    if let Some(s) = draft.schedule.start { start = s; }
    if let Some(e) = draft.schedule.end { end = e; }
    all_day = draft.schedule.all_day;
    // 0.4.3: an NLP recurrence phrase overrides the rrule when it parses;
    // its time anchor (e.g. "at 9") is applied to the start/end wall clock.
    let phrase = draft.schedule.recurrence_phrase.trim();
    let mut rrule = draft.schedule.rrule.clone();
    if !phrase.is_empty() {
        if let Some(parsed) =
            gcalendar_core::recur_nlp::parse_recurrence_phrase(phrase, &app.locale, now)
        {
            rrule = Some(parsed.rrule);
            if !all_day {
                if let Some(at) = &parsed.at {
                    if let (Some(hh), Some(mm)) = (
                        at.get(0..2).and_then(|s| s.parse::<u32>().ok()),
                        at.get(3..5).and_then(|s| s.parse::<u32>().ok()),
                    ) {
                        if (0..=23).contains(&hh) && (0..=59).contains(&mm) {
                            let dur = end.signed_duration_since(start);
                            let local_start = start.with_timezone(&chrono::Local);
                            let date = local_start.date_naive();
                            let new_start = date
                                .and_time(
                                    NaiveTime::from_hms_opt(hh, mm, 0).unwrap_or_default(),
                                )
                                .and_local_timezone(chrono::Local)
                                .single();
                            if let Some(ns) = new_start {
                                start = ns.with_timezone(&Utc);
                                end = start + dur.max(chrono::Duration::minutes(1));
                            }
                        }
                    }
                }
            }
        }
    }
    let location = if draft.location.is_empty() { None } else { Some(draft.location.clone()) };
    let description = if draft.description.is_empty() { None } else { Some(draft.description.clone()) };
    let description_for_task = description.clone();
    
    let calendar_id = draft.calendar_settings.calendar_id.clone()
        .or_else(|| app.calendars.iter().find(|c| c.account_id == acc).map(|c| c.id.clone()))
        .unwrap_or_else(|| "cal-local".to_string());
    let color_id = draft.calendar_settings.color_id;
    let _availability = draft.calendar_settings.availability;
    let visibility = draft.calendar_settings.visibility;
    let reminders = match plan_quickadd_reminders_save(&draft.calendar_settings) {
        Ok(r) => r,
        Err(key) => {
            app.status_line = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
            app.quickadd_draft = Some(draft); // restore draft on error
            return;
        }
    };
    let attendees = draft.guests.attendees.clone().into_iter().map(|a| gcalendar_core::models::Attendee {
        email: a.email,
        display_name: a.name,
        response_status: Some(a.status.to_string().to_lowercase()),
        optional: false,
    }).collect();
    let conferences = if draft.meet.enabled {
        vec![gcalendar_core::models::Conference {
            name: "Google Meet".to_string(),
            entry_point: format!("https://meet.google.com/{}", Uuid::new_v4().to_string().split('-').next().unwrap()),
        }]
    } else {
        vec![]
    };

    let id = format!("local-{}", now.timestamp_millis());
    let mut e = Event {
        id: id.clone(),
        account_id: acc.clone(),
        calendar_id,
        external_id: None,
        source_key: None,
        summary: text.clone(),
        description,
        location,
        start,
        end,
        all_day,
        start_timezone: Some(app.display_tz.clone().unwrap_or_else(|| "UTC".to_string())),
        end_timezone: Some(app.display_tz.clone().unwrap_or_else(|| "UTC".to_string())),
        rrule,
        exdates: vec![],
        rdates: vec![],
        recurring_event_id: None,
        original_start_time: None,
        reminders,
        attendees,
        organizer: None,
        conferences,
        status: gcalendar_core::models::EventStatus::Confirmed,
        visibility,
        color_id,
        etag: None,
        deleted_at: None,
    };
    let mut grid_created = false;
    match app.quickadd_mode {
        QuickAddMode::Task => {
            let tl = app
                .task_lists
                .iter()
                .find(|l| l.account_id == acc)
                .map(|x| x.id.clone())
                .or_else(|| app.task_lists.first().map(|x| x.id.clone()))
                .unwrap_or_default();
            let id = format!("local-t-{}", now.timestamp_millis());
            let task = gcalendar_core::models::Task {
                id,
                account_id: acc,
                task_list_id: tl,
                external_id: None,
                title: text,
                notes: description_for_task,
                status: TaskStatus::NeedsAction,
                due: draft.schedule.start,
                parent_task_id: None,
                position: None,
                etag: None,
                deleted_at: None,
            };
            app.persist_task(&task);
            app.tasks.push(task);
        }
        mode => {
            if mode == QuickAddMode::AllDay && !from_grid {
                e.all_day = true;
                let today = gcalendar_core::policy::local_date(app.display_tz.as_deref(), &now);
                let (day_start, day_end) =
                    gcalendar_core::policy::day_bounds(app.display_tz.as_deref(), today);
                e.start = day_start;
                e.end = day_end;
            }
            let errs: Vec<String> = e
                .validate()
                .iter()
                .map(|m| localize_validation(&app.locale, m))
                .collect();
            if !errs.is_empty() {
                app.status_line = errs.join("; ");
                app.quickadd_draft = Some(draft); // restore draft on error
                return;
            }
            app.persist_event(&e);
            app.events.push(e);
            app.selected = Some(id);
            app.selected_occurrence = None;
            grid_created = from_grid;
        }
    }
    app.quickadd_open = false;
    app.quickadd_prefill = None;
    app.status_line = if grid_created {
        gcalendar_i18n::tr(&app.locale, "create.created").unwrap_or_default()
    } else {
        app.build_status_line()
    };
}

// Google Calendar color palette (11 colors)
const GOOGLE_COLORS: &[(&str, egui::Color32)] = &[
    ("1", egui::Color32::from_rgb(226, 87, 87)),    // Tomato
    ("2", egui::Color32::from_rgb(239, 116, 116)),  // Flamingo
    ("3", egui::Color32::from_rgb(255, 162, 66)),   // Tangerine
    ("4", egui::Color32::from_rgb(255, 213, 79)),   // Banana
    ("5", egui::Color32::from_rgb(167, 204, 147)),  // Sage
    ("6", egui::Color32::from_rgb(119, 186, 139)),  // Basil
    ("7", egui::Color32::from_rgb(74, 174, 178)),   // Peacock
    ("8", egui::Color32::from_rgb(79, 149, 230)),   // Blueberry
    ("9", egui::Color32::from_rgb(159, 128, 217)),  // Lavender
    ("10", egui::Color32::from_rgb(194, 123, 160)), // Grape
    ("11", egui::Color32::from_rgb(102, 102, 102)), // Graphite
];

const GOOGLE_COLOR_NAMES: &[(&str, &str)] = &[
    ("1", "Tomato"),
    ("2", "Flamingo"),
    ("3", "Tangerine"),
    ("4", "Banana"),
    ("5", "Sage"),
    ("6", "Basil"),
    ("7", "Peacock"),
    ("8", "Blueberry"),
    ("9", "Lavender"),
    ("10", "Grape"),
    ("11", "Graphite"),
];

fn submit_quick_add(app: &mut GCalendarApp) {
    let text = app.quickadd_text.trim().to_string();
    if text.is_empty() {
        app.quickadd_open = false;
        // a dismissed dialog must not keep a stale grid prefill around
        app.quickadd_prefill = None;
        return;
    }
    let acc = app
        .quickadd_account
        .clone()
        .or_else(|| app.selected_account.clone())
        .or_else(|| app.default_account_id.clone())
        .unwrap_or_else(|| data::WORK.to_string());
    let now = Utc::now();
    // A grid drag paints the range (drag-to-create prefill); without one the
    // dialog keeps its default: now → now + snap(30).
    let prefill = app.quickadd_prefill.take();
    let from_grid = prefill.is_some();
    let (mut start, mut end, mut all_day) =
        prefill.unwrap_or((now, now + chrono::Duration::minutes(app.snap(30)), false));
    // NL quick-add (crates/core/src/nlp.rs): High/Medium parses override the
    // range — typed text beats a dragged grid slot — and fill summary,
    // location and the raw recurrence hint. Low keeps the current behaviour
    // exactly (title only, default/grid range). AllDay mode never parses.
    let nlp = app
        .quickadd_nlp()
        .filter(|p| p.confidence != gcalendar_core::nlp::Confidence::Low);
    let mut summary = text.clone();
    let mut location: Option<String> = None;
    let mut rrule: Option<String> = None;
    if let Some(p) = &nlp {
        if let Some(s) = p.start {
            start = s;
            end = p.end.unwrap_or_else(|| {
                s + chrono::Duration::minutes(gcalendar_core::nlp::DEFAULT_EVENT_MINUTES)
            });
            all_day = p.all_day;
        }
        // A parse that strips everything (e.g. "завтра") keeps the raw text
        // as the title instead of failing validation.
        if !p.title.trim().is_empty() {
            summary = p.title.clone();
        }
        location = p.location.clone();
        if let Some(h) = &p.recurrence_hint {
            rrule = Some(h.to_rrule());
        }
    }
    let mut calendar = app
        .calendars
        .iter()
        .find(|c| c.account_id == acc)
        .map(|c| c.id.clone())
        .unwrap_or_else(|| "cal-local".to_string());
    // `#calendar-name` hint → matching calendar of the target account
    // (case-insensitive, unicode-safe); no match keeps the default calendar.
    if let Some(hint) = nlp.as_ref().and_then(|p| p.calendar_hint.as_ref()) {
        if let Some(c) = app.calendars.iter().find(|c| {
            c.account_id == acc && c.summary.to_lowercase() == hint.to_lowercase()
        }) {
            calendar = c.id.clone();
        }
    }
    let id = format!("local-{}", now.timestamp_millis());
    let mut e = Event {
        id: id.clone(),
        account_id: acc.clone(),
        calendar_id: calendar,
        external_id: None,
        source_key: None,
        summary: summary.clone(),
        description: None,
        location,
        start,
        end,
        all_day,
        start_timezone: app.display_tz.clone(),
        end_timezone: app.display_tz.clone(),
        rrule,
        exdates: vec![],
        rdates: vec![],
        recurring_event_id: None,
        original_start_time: None,
        reminders: vec![],
        attendees: vec![],
        organizer: None,
        conferences: vec![],
        status: gcalendar_core::models::EventStatus::Confirmed,
        visibility: gcalendar_core::models::Visibility::Default,
        color_id: None,
        etag: None,
        deleted_at: None,
    };
    let mut grid_created = false;
    match app.quickadd_mode {
        QuickAddMode::Task => {
            let tl = app
                .task_lists
                .iter()
                .find(|l| l.account_id == acc)
                .map(|x| x.id.clone())
                .or_else(|| app.task_lists.first().map(|x| x.id.clone()))
                .unwrap_or_default();
            let id = format!("local-t-{}", now.timestamp_millis());
            let task = gcalendar_core::models::Task {
                id,
                account_id: acc,
                task_list_id: tl,
                external_id: None,
                title: summary,
                notes: None,
                status: TaskStatus::NeedsAction,
                // NL quick-add: a parsed start becomes the due date
                due: Some(nlp.as_ref().and_then(|p| p.start).unwrap_or(now)),
                parent_task_id: None,
                position: None,
                etag: None,
                deleted_at: None,
            };
            app.persist_task(&task);
            app.tasks.push(task);
        }
        mode => {
            // The dialog's All-day mode *without* a grid prefill anchors on
            // midnight of *today in the display zone*, so an all-day entry
            // never lands on the wrong day near midnight. A grid prefill
            // (drag-to-create) already carries the exact day/range.
            if mode == QuickAddMode::AllDay && !from_grid {
                e.all_day = true;
                let today = gcalendar_core::policy::local_date(app.display_tz.as_deref(), &now);
                let (day_start, day_end) =
                    gcalendar_core::policy::day_bounds(app.display_tz.as_deref(), today);
                e.start = day_start;
                e.end = day_end;
            }
            let errs: Vec<String> = e
                .validate()
                .iter()
                .map(|m| localize_validation(&app.locale, m))
                .collect();
            if !errs.is_empty() {
                app.status_line = errs.join("; ");
                return;
            }
            // The existing create path: local row + outbox insert op for
            // Google accounts (spec §5.6) — drag-to-create adds nothing here.
            app.persist_event(&e);
            app.events.push(e);
            app.selected = Some(id);
            app.selected_occurrence = None;
            grid_created = from_grid;
        }
    }
    app.quickadd_text.clear();
    app.quickadd_open = false;
    app.status_line = if grid_created {
        // feedback for the grid drag-to-create flow (the dialog closed itself)
        gcalendar_i18n::tr(&app.locale, "create.created").unwrap_or_default()
    } else {
        app.build_status_line()
    };
}

/// 0.22.0: the .ics import modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
pub(crate) fn ics_import_area_id() -> egui::Id {
    egui::Id::unique("ics-import-window")
}

/// 0.22.0: the one .ics import open path (gear menu + calendar menu): clear
/// the typed path, raise the open flag and reset the modal fade start.
pub(crate) fn open_ics_import_window(ctx: &egui::Context, app: &mut GCalendarApp) {
    app.ics_import_path.clear();
    app.ics_import_open = true;
    reset_modal_anim_start(ctx, ics_import_area_id());
}

/// .ics import window (header menu "Import .ics…"): a path TextEdit instead
/// of a native file dialog — this stack ships no `rfd`/dialog crate and new
/// deps are off the table, so it mirrors the first-run `storage_chooser`
/// pattern (a plain egui window over a text field). Enter or the button
/// submits; Esc closes it through the app-level cascade in `main.rs`
/// (task D21: one Esc press closes exactly one overlay, so the window no
/// longer checks Escape locally — a higher-priority overlay must not be
/// closed by the same press).
fn ics_import_window(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    if !app.ics_import_open {
        return;
    }
    let locale = app.locale.clone();
    let spec = ModalSpec {
        id: ics_import_area_id(),
        title_key: "ics.title",
        pos: [380.0, 140.0],
        min_width: 0.0,
        max_width: None,
        close_on_outside: true,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            ui.label(txt(
                gcalendar_i18n::tr(&app.locale, "ics.path_hint").unwrap_or_default(),
                11.0,
                t.muted,
            ));
            let resp = ui.add(
                egui::TextEdit::singleline(&mut app.ics_import_path)
                    .hint_text(gcalendar_i18n::tr(&app.locale, "ics.path_hint").unwrap_or_default())
                    .desired_width(300.0),
            );
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                app.submit_ics_import();
            }
            ui.horizontal(|ui| {
                if ui
                    .button(txt(gcalendar_i18n::tr(&app.locale, "ics.import").unwrap_or_default(), 12.0, t.accent))
                    .clicked()
                {
                    app.submit_ics_import();
                }
                if ui
                    .button(txt(gcalendar_i18n::tr(&app.locale, "ics.cancel").unwrap_or_default(), 12.0, t.text))
                    .clicked()
                {
                    app.ics_import_open = false;
                }
            });
        });
    // The framework ✕ and backdrop click map onto the same open flag as the
    // Cancel button; the Esc cascade in `main.rs` closes it through
    // `EscTarget::IcsImport`.
    if result.backdrop_clicked || result.chrome_close_clicked {
        app.ics_import_open = false;
    }
}

/// Maps `core::models::Event::validate` messages onto the locale catalog.
fn localize_validation(locale: &str, msg: &str) -> String {
    let key = match msg {
        "summary is required" => "validation.summary",
        "end must not be before start" => "validation.end_before_start",
        "at most 5 reminders per event" => "validation.reminders_max",
        "reminder amount must be 0..=40320 minutes" => "validation.reminder_amount",
        "color_id must be within the 11-color Google palette" => "validation.color",
        _ => return msg.to_string(),
    };
    gcalendar_i18n::tr(locale, key).unwrap_or_else(|| msg.to_string())
}

// ---------------------------------------------------------- settings drawer (task D8)
//
// Tempora's 460 px right slide-over (SettingsDrawer.svelte:86-626), extracted
// from gcalendar's sidebar-embedded settings. Every control applies instantly
// — no Save button, no restart: writes go straight to the settings table and
// the live app state, and fan out to the native surfaces that read the same
// keys (the Tauri shell: taskbar host, autostart, global shortcut, theme /
// motion — each control's comment names its fan-out). gcal's storage-profile
// section (which Tempora lacks) is kept as section ⑥.
//
// egui areas/panels carry no slide animation, so the 240 ms gm3-drawer-right
// transition is reproduced as a width ease over [`Tokens::drawer_ms`] (the
// close is instant — the accepted egui-side deviation, same note as the D10
// detail panel). Like Tempora there is no scrim: the drawer is a fixed right
// panel closed by its X (and the Esc cascade, which `main.rs` owns).

/// Task D8: the drawer's width — Tempora `max-w-[460px]`.
pub const SETTINGS_DRAWER_WIDTH: f32 = 460.0;

/// Task D8: the "sent" check-mark on the Test Toast button lives 2.5 s
/// (Tempora SettingsDrawer.svelte:60-67).
const SETTINGS_TOAST_SENT_MS: u128 = 2500;

/// Task D8: slide-in easing — an ease-out cubic approximating the CSS
/// `--ease-drawer` cubic-bezier(0.32, 0.72, 0, 1) (src/app.css:50). Pure.
fn settings_ease(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    1.0 - (1.0 - p).powi(3)
}

/// 0.20.0: resolve the six motion durations (ms) for the current tier.
/// Full → the full-tier `Tokens` values, Minimal → the exact minimal table,
/// Reduced (P14) → the OS reduced-motion clamp (0/110/110/120/90/90),
/// Off → all zero (instant animations).
fn motion_durations(t: &Tokens, mode: crate::MotionMode) -> [u32; 6] {
    match mode {
        crate::MotionMode::Full => [
            t.press_ms,
            t.popover_ms,
            t.modal_ms,
            t.drawer_ms,
            t.view_ms,
            t.check_ms,
        ],
        crate::MotionMode::Minimal => MOTION_MINIMAL_MS,
        crate::MotionMode::Reduced => MOTION_REDUCED_MS,
        crate::MotionMode::Off => [0; 6],
    }
}

/// 0.20.0: progress of a timed ease over the resolved tier `duration_ms`.
/// `duration_ms == 0` (Off) → instant completion (1.0). Pure.
fn anim_progress(elapsed_ms: f32, duration_ms: u32) -> f32 {
    if duration_ms == 0 {
        return 1.0;
    }
    (elapsed_ms / duration_ms as f32).clamp(0.0, 1.0)
}

// ------------------------------------------------- 0.26.0: panel-motion family (P4–P7)
//
// The reference design system moves every panel and view transition with one
// grammar: a width/offset eases over the tier's duration with the
// ease-drawer approximation, the content drifts or fades a few px, and the
// Minimal/Off tiers degrade it (opacity-only / instant). Rather than a bespoke
// timer per panel, the four consumers — the left sidebar (P4), the tasks rail
// (P5), the detail panel (P6) and the view stage (P7) — share this ONE helper:
// an optional start instant + the open target it heads toward.
// [`PanelAnim::frame_value`] owns the settle and the 16 ms repaint loop (the
// settings-drawer pattern), so no panel grows its own clock, and Off (0 ms)
// resolves to the target instantly — zero animation, no repaint loop.

/// 0.26.0: the shared panel-motion state (P4–P7). See the section note above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelAnim {
    /// Animation start instant; `None` = settled (nothing animating).
    at: Option<std::time::Instant>,
    /// The open state the animation heads toward; the sidebar/rail
    /// edge-detect their stored flags against it via [`PanelAnim::retarget`].
    target: bool,
    /// Normalised start (0 = closed / entering, 1 = open) captured at
    /// (re)target time — a mid-flight toggle eases from where the panel
    /// actually is instead of jumping.
    from: f32,
    /// The last resolved visual value — the anchor a mid-flight retarget
    /// eases from.
    last: f32,
}

impl PanelAnim {
    /// Settled state for a surface whose open state is `open` — the
    /// first-frame initialiser (P7: never animate on the first frame).
    pub fn settled(open: bool) -> Self {
        let v = if open { 1.0 } else { 0.0 };
        Self {
            at: None,
            target: open,
            from: v,
            last: v,
        }
    }

    /// P4/P5: edge-detect an open/close panel — when `open` differs from the
    /// current target, (re)start the ease toward it from the last resolved
    /// value (a mid-flight toggle never jumps). Returns whether a retarget
    /// happened.
    pub fn retarget(&mut self, open: bool) -> bool {
        if open == self.target {
            return false;
        }
        self.at = Some(std::time::Instant::now());
        self.from = self.last;
        self.target = open;
        true
    }

    /// P7: one-shot enter pulse — the view stage has no closed state, so
    /// every date navigation / view switch restarts the ease from the
    /// entering end (0). The direction rides along in `GCalendarApp::nav_dir`.
    pub fn pulse(&mut self) {
        self.at = Some(std::time::Instant::now());
        self.from = 0.0;
        self.target = true;
        self.last = 0.0;
    }

    /// Hard-settle at `open` with no animation — the detail panel's instant
    /// close path (P6: slide-in only, per spec) and the capture harness.
    pub fn settle(&mut self, open: bool) {
        *self = Self::settled(open);
    }

    /// True when no animation is running.
    pub fn is_settled(&self) -> bool {
        self.at.is_none()
    }

    /// True when settled at the closed end — the detail slide-in trigger
    /// (P6): a selection while settled-closed starts the slide; a selection
    /// while the panel is already open (or animating in) does not restart it.
    pub fn is_settled_closed(&self) -> bool {
        self.at.is_none() && !self.target
    }

    /// Resolve this frame's visual value (0 = closed / entering, 1 = open):
    /// eases [`settings_ease`] over the tier-resolved `duration_ms`, settles
    /// when the progress reaches 1.0, and requests a 16 ms repaint while
    /// animating (the settings-drawer pattern). `duration_ms == 0` (Off)
    /// resolves to the target instantly — zero animation, no repaint loop.
    pub fn frame_value(&mut self, ctx: &egui::Context, duration_ms: u32) -> f32 {
        let v = match self.at {
            None => {
                if self.target {
                    1.0
                } else {
                    0.0
                }
            }
            Some(at) => {
                let p = anim_progress(at.elapsed().as_millis() as f32, duration_ms);
                if p >= 1.0 {
                    self.at = None; // settled on the target
                    self.to_value()
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(16));
                    self.from + (self.to_value() - self.from) * settings_ease(p)
                }
            }
        };
        self.last = v;
        v
    }

    /// The settled value for the current target (1 = open, 0 = closed).
    fn to_value(&self) -> f32 {
        if self.target {
            1.0
        } else {
            0.0
        }
    }
}

/// 0.26.0: draw `content` inside an animating stage — a child ui laid out at
/// `rect` shifted horizontally by `dx` px (the reference's translateX, clipped
/// by the inherited panel clip so shifted content never bleeds into the
/// neighbouring panels), at painter opacity `opacity`. The child's id scope is
/// explicit, so scroll/memory ids stay stable across frames whether or not the
/// stage is mid-animation.
fn motion_stage<R>(
    ui: &mut egui::Ui,
    id: &str,
    rect: egui::Rect,
    dx: f32,
    opacity: f32,
    content: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let shifted = egui::Rect::from_min_size(rect.min + egui::vec2(dx, 0.0), rect.size());
    let mut child = ui.new_child(egui::UiBuilder::new().id(egui::Id::new(id)).max_rect(shifted));
    // The content drifts/fades INSIDE the panel boundary (the reference's
    // `overflow: hidden`): without this clip the drifted content would bleed
    // past the shrinking panel edge during P4/P5 collapse and P7 date slides.
    child.set_clip_rect(rect);
    if opacity < 1.0 {
        child.multiply_opacity(opacity);
    }
    content(&mut child)
}

/// 0.26.0 (P7): the view-stage motion for the current tier / direction /
/// progress — returns `(offset_x, opacity)`. Full + a date-navigation
/// direction slides ±22 px with the 0.65→1 fade (ref gm3-slide-next/prev); a
/// view switch (dir 0) fades 0.72→1 (ref gm3-view-stage); Minimal degrades the
/// date slide to the fade-soft (ref app.css:535-538). Off resolves to the
/// resting state (v = 1). Pure.
fn view_stage_motion(mode: crate::MotionMode, nav_dir: i8, v: f32) -> (f32, f32) {
    match mode {
        crate::MotionMode::Full if nav_dir != 0 => {
            (VIEW_SLIDE_PX * (1.0 - v) * nav_dir as f32, 0.65 + 0.35 * v)
        }
        // View switch (Full) and every Minimal date slide: fade-soft only.
        _ => (0.0, 0.72 + 0.28 * v),
    }
}

#[cfg(test)]
mod panel_motion_tests {
    use super::*;

    fn ctx() -> egui::Context {
        egui::Context::default()
    }

    #[test]
    fn settled_panels_resolve_to_their_state() {
        let mut open = PanelAnim::settled(true);
        let mut closed = PanelAnim::settled(false);
        assert_eq!(open.frame_value(&ctx(), 240), 1.0);
        assert_eq!(closed.frame_value(&ctx(), 240), 0.0);
        assert!(open.is_settled() && closed.is_settled());
        assert!(closed.is_settled_closed());
        assert!(!open.is_settled_closed());
    }

    #[test]
    fn off_tier_resolves_instantly_without_repainting() {
        // duration 0 (MotionMode::Off) → the value snaps to the target and the
        // animation settles on the same frame: no repaint loop.
        let mut a = PanelAnim::settled(false);
        assert!(a.retarget(true));
        assert_eq!(a.frame_value(&ctx(), 0), 1.0);
        assert!(a.is_settled());
    }

    #[test]
    fn retarget_eases_from_the_current_value_midflight() {
        // A collapse started mid-expansion eases from where the panel is, it
        // does not jump back to the open end.
        let mut a = PanelAnim::settled(false);
        a.retarget(true); // start expanding
        let _ = a.frame_value(&ctx(), 240); // p ≈ 0 → still ~0
        assert!(a.retarget(false)); // user toggles back mid-flight
        // from = last (≈0), target = closed → the value keeps easing toward 0
        let v = a.frame_value(&ctx(), 240);
        assert!(v <= 0.1, "mid-flight retarget must not jump: {v}");
    }

    #[test]
    fn pulse_restarts_the_enter_from_the_entering_end() {
        let mut a = PanelAnim::settled(true);
        assert_eq!(a.frame_value(&ctx(), 240), 1.0); // settled open
        a.pulse();
        assert!(!a.is_settled());
        // A huge duration keeps p ≈ 0: the stage re-enters from 0, not from
        // the resting 1 — the pulse restarts the whole enter.
        assert!(a.frame_value(&ctx(), 160_000) < 0.1);
    }

    #[test]
    fn settle_hard_resets_without_animating() {
        let mut a = PanelAnim::settled(false);
        a.retarget(true);
        a.settle(false);
        assert!(a.is_settled());
        assert_eq!(a.frame_value(&ctx(), 240), 0.0);
    }

    #[test]
    fn view_stage_motion_full_slide() {
        // Date navigation: ±22 px + 0.65→1, per the travel direction.
        let (dx, op) = view_stage_motion(crate::MotionMode::Full, 1, 0.0);
        assert!((dx - 22.0).abs() < 1e-4 && (op - 0.65).abs() < 1e-4);
        let (dx, _) = view_stage_motion(crate::MotionMode::Full, -1, 0.5);
        assert!((dx + 11.0).abs() < 1e-4);
        let (dx, op) = view_stage_motion(crate::MotionMode::Full, 1, 1.0);
        assert_eq!(dx, 0.0);
        assert_eq!(op, 1.0);
    }

    #[test]
    fn view_stage_motion_fade_paths() {
        // View switch (dir 0): fade 0.72→1. Minimal: the date slide degrades
        // to the same fade-soft.
        let (dx, op) = view_stage_motion(crate::MotionMode::Full, 0, 0.0);
        assert_eq!(dx, 0.0);
        assert!((op - 0.72).abs() < 1e-4);
        let (dx, op) = view_stage_motion(crate::MotionMode::Minimal, 1, 0.0);
        assert_eq!(dx, 0.0);
        assert!((op - 0.72).abs() < 1e-4);
        let (dx, op) = view_stage_motion(crate::MotionMode::Minimal, -1, 1.0);
        assert_eq!(dx, 0.0);
        assert_eq!(op, 1.0);
    }
}

/// 0.21.0: GM3 modal panel chrome frame — rounded surface panel with the
/// subtle border stroke, 8 px inner margin.
///
/// 0.25.0 (P8): 16 px radius + the `shadow_lg` layer — the reference design
/// system's `rounded-2xl` elevated card (its `--shadow-lg` is the stronger
/// two-layer elevation; egui paints the flat layer-1 colour, as everywhere
/// else in `Tokens`). The month-overflow popup keeps its own 12 px chrome —
/// it is not a modal. (P8c scale-in enter stays an accepted deviation: egui
/// 0.38 has no widget transform-scale API; the fade-in is unchanged.)
fn gm3_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::default()
        .fill(t.surface)
        .stroke(Stroke::new(1.0, t.border))
        .corner_radius(16.0)
        .inner_margin(egui::Margin::same(8))
        .shadow(egui::epaint::Shadow {
            color: t.shadow_lg,
            offset: [0, 4],
            blur: 12,
            spread: 0,
        })
}

/// 0.21.0: modal frame at fade progress `p` — fill, stroke and shadow faded.
fn modal_frame(t: &Tokens, p: f32) -> egui::Frame {
    gm3_frame(t).multiply_with_opacity(p)
}

/// 0.21.0: premultiplied scrim at fade progress `p`. `Tokens::scrim` is stored
/// premultiplied (`Color32::from_rgba_unmultiplied_const`), so
/// `gamma_multiply` scales all four channels — the correct premultiplied fade.
fn modal_scrim(t: &Tokens, p: f32) -> Color32 {
    t.scrim.gamma_multiply(p)
}

/// 0.21.0: modal fade ease over the tier's modal duration (ms). Off (0 ms)
/// resolves to instant completion (1.0). Pure.
fn modal_eased_progress(elapsed_ms: f32, duration_ms: u32) -> f32 {
    settings_ease(anim_progress(elapsed_ms, duration_ms))
}

/// 0.21.0: backdrop-click dismissal gate: only dismissible modals report a
/// backdrop click; blocking confirms always force `false`. Pure.
fn modal_backdrop_clicked(close_on_outside: bool, clicked: bool) -> bool {
    close_on_outside && clicked
}

/// 0.21.0: reset the modal fade-in start instant. The ONE reset mechanism:
/// each site's open path calls this every time it opens the modal (the helper
/// does not guess first frames). Stored as `Option<Instant>` temp data under
/// `modal_id.with("modal_anim_start")`; absent → progress resolves to 1.0.
pub(crate) fn reset_modal_anim_start(ctx: &egui::Context, modal_id: egui::Id) {
    ctx.data_mut(|d| {
        d.insert_temp(
            modal_id.with("modal_anim_start"),
            Some(std::time::Instant::now()),
        )
    });
}

/// 0.21.0: declarative descriptor for an Area-based modal panel.
pub(crate) struct ModalSpec<'a> {
    /// Explicit stable id (modal area geometry, temp anim data, tests).
    pub(crate) id: egui::Id,
    /// Localized panel title key (`tr(locale, title_key)`); rendered as the
    /// 18 px semibold header.
    pub(crate) title_key: &'a str,
    /// Fixed top-left position, replicating the site's old Window `default_pos`.
    pub(crate) pos: [f32; 2],
    /// Content minimum width in px.
    pub(crate) min_width: f32,
    /// Optional content maximum width in px.
    pub(crate) max_width: Option<f32>,
    /// Whether a backdrop click dismisses the modal (true only for dismissible
    /// modals; blocking confirms ignore backdrop clicks).
    pub(crate) close_on_outside: bool,
}

/// 0.21.0: result of [`show_modal`]. The framework deliberately handles NO
/// Escape (`main.rs`'s `next_esc_target` / `apply_esc_target` cascade remains
/// the sole Escape authority) and never closes anything itself: the caller maps
/// `backdrop_clicked` / `chrome_close_clicked` onto its existing close state.
pub(crate) struct ModalResult<R> {
    /// Return value of the panel content closure.
    pub(crate) inner: R,
    /// Backdrop click, gated by `close_on_outside`.
    pub(crate) backdrop_clicked: bool,
    /// Click on the framework's top-right ✕ chrome button.
    pub(crate) chrome_close_clicked: bool,
}

/// 0.21.0: Area-based modal framework: GM3 framed panel with a premultiplied
/// scrim backdrop and fade-in enter animation over the tier's modal duration.
/// Never consumes Escape (the caller's central Esc cascade stays authoritative).
///
/// Callers MUST call `reset_modal_anim_start(ctx, spec.id)` when opening the
/// modal, otherwise the fade is skipped (p resolves to 1.0).
pub(crate) fn show_modal<R>(
    ctx: &egui::Context,
    locale: &str,
    t: &Tokens,
    motion: crate::MotionMode,
    spec: ModalSpec<'_>,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> ModalResult<R> {
    let duration_ms = motion_durations(t, motion)[MOTION_IDX_MODAL];
    let anim_id = spec.id.with("modal_anim_start");
    let anim_at: Option<std::time::Instant> = ctx
        .data(|d| d.get_temp::<Option<std::time::Instant>>(anim_id))
        .flatten();
    let elapsed_ms = anim_at
        .map(|at| at.elapsed().as_millis() as f32)
        .unwrap_or(duration_ms as f32);
    let p = modal_eased_progress(elapsed_ms, duration_ms);
    if p < 1.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }

    let title = gcalendar_i18n::tr(locale, spec.title_key)
        .unwrap_or_else(|| spec.title_key.to_string());
    let close_label = gcalendar_i18n::tr(locale, "popover.close").unwrap_or_default();

    let area = egui::Area::new(spec.id)
        .kind(egui::UiKind::Modal)
        .order(egui::Order::Foreground)
        .fixed_pos(egui::pos2(spec.pos[0], spec.pos[1]))
        .fade_in(false)
        .sense(egui::Sense::hover())
        .interactable(true);
    let mut chrome_close_clicked = false;
    let modal_resp = egui::Modal::new(spec.id)
        .area(area)
        .frame(modal_frame(t, p))
        .backdrop_color(modal_scrim(t, p))
        .show(ctx, |ui| {
            ui.multiply_opacity(p);
            ui.set_min_width(spec.min_width);
            if let Some(max_width) = spec.max_width {
                ui.set_max_width(max_width);
            }
            ui.horizontal(|ui| {
                ui.label(strong(title, 18.0, t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(txt("✕", 13.0, t.text2))
                                .frame(false)
                                .corner_radius(16.0),
                        )
                        .on_hover_text(close_label)
                        .clicked()
                    {
                        chrome_close_clicked = true;
                    }
                });
            });
            add_contents(ui)
        });
    ModalResult {
        inner: modal_resp.inner,
        backdrop_clicked: modal_backdrop_clicked(
            spec.close_on_outside,
            modal_resp.backdrop_response.clicked(),
        ),
        chrome_close_clicked,
    }
}

/// Task D8: the taskbar-host badge state. Derived from the two settings the
/// deskband host writes (`taskbar_enabled` + `taskbar_spike_ok`) through the
/// same decision function the Tauri shell uses
/// ([`gcalendar_native::taskbar_decision`]), so the badge can never disagree
/// with the host. Pure.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum HostBadge {
    /// Flag on + host attached: success.
    Docked,
    /// Flag on + host not attached (tray fallback): warning.
    Floating,
    /// Flag off: neutral.
    Disabled,
}

fn host_badge(flag_on: bool, spike_ok: bool) -> HostBadge {
    match gcalendar_native::taskbar_decision(flag_on, spike_ok) {
        gcalendar_native::TaskbarState::Ready => HostBadge::Docked,
        gcalendar_native::TaskbarState::FallbackToTray => HostBadge::Floating,
        gcalendar_native::TaskbarState::Disabled => HostBadge::Disabled,
    }
}

/// Task D8: parse a conflict snapshot JSON (`local_json` / `remote_json`) into
/// a one-line "summary (start)" label, mirroring Tempora's parseSnapshotSummary
/// (SettingsDrawer.svelte:44-58). Garbage falls back to a truncated raw slice.
/// Pure.
fn parse_snapshot_summary(json: &str) -> String {
    let raw = json.trim();
    if raw.is_empty() || raw == "{}" {
        return String::new();
    }
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) {
        let label = v
            .get("summary")
            .or_else(|| v.get("title"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        let time = v
            .get("startAt")
            .or_else(|| v.get("start_at"))
            .and_then(|x| x.as_str())
            .unwrap_or("");
        if label.is_empty() && time.is_empty() {
            return String::new();
        }
        if time.is_empty() {
            return label.to_string();
        }
        return format!("{label} ({time})");
    }
    // not JSON: truncated raw slice (Tempora's fallback)
    raw.chars().take(100).collect()
}

/// Task D8: parse the snooze-minutes field (Tempora clamps to 1..=120).
/// `None` = unparseable / out of range (the field keeps its stored value).
fn parse_snooze_minutes(s: &str) -> Option<u32> {
    let v = s.trim().parse::<i64>().ok()?;
    if !(1..=120).contains(&v) {
        return None;
    }
    Some(v as u32)
}

/// Task D8: parse a "HH:MM" reminder time (00:00..23:59). Pure.
fn parse_hhmm(s: &str) -> Option<(u32, u32)> {
    let (h, m) = s.trim().split_once(':')?;
    let h = h.trim().parse::<u32>().ok()?;
    let m = m.trim().parse::<u32>().ok()?;
    if h < 24 && m < 60 {
        Some((h, m))
    } else {
        None
    }
}

/// Task D8: the account the drawer's Google-Account card shows — the selected
/// one, else the primary, else the first. `None` = no account (disconnected).
fn drawer_account(app: &GCalendarApp) -> Option<&gcalendar_core::models::Account> {
    app.accounts
        .iter()
        .find(|a| app.selected_account.as_deref() == Some(a.id.as_str()))
        .or_else(|| app.accounts.iter().find(|a| a.is_primary))
        .or_else(|| app.accounts.first())
}

/// Task D8: read one settings-table key (`None` = unset / no store).
fn db_setting(app: &GCalendarApp, key: &str) -> Option<String> {
    app.db.as_ref().and_then(|d| d.setting(key).ok().flatten())
}

/// Task D8: write one settings-table key (no-op without a store).
fn db_set(app: &GCalendarApp, key: &str, value: &str) {
    if let Some(d) = app.db.as_ref() {
        let _ = d.set_setting(key, value);
    }
}

/// Task D8: locale lookup with the catalog's en fallback (the call the rest of
/// the file makes, factored for the drawer's many labels).
fn set_tr(app: &GCalendarApp, key: &str) -> String {
    gcalendar_i18n::tr(&app.locale, key).unwrap_or_default()
}

/// Task D8: the account's `lastSyncedAt` — the `last_sync:<account_id>`
/// setting the sync worker writes (RFC 3339), formatted for the locale.
fn last_synced_at(app: &GCalendarApp, account_id: &str) -> Option<String> {
    let raw = db_setting(app, &format!("last_sync:{account_id}"))?;
    let dt = DateTime::parse_from_rfc3339(&raw)
        .ok()?
        .with_timezone(&Utc);
    Some(gcalendar_i18n::format_datetime(
        &app.locale,
        &dt,
        gcalendar_i18n::DateFormat::Short,
    ))
}

/// Task D8: a conflict card's title — the event/task summary when the row is
/// still in memory, else the raw entity ("event:<id>").
fn conflict_title(app: &GCalendarApp, rec: &gcalendar_core::policy::ConflictRecord) -> String {
    let entity_id = rec.entity.split_once(':').map(|(_, id)| id).unwrap_or("");
    if let Some(ev) = app.events.iter().find(|e| e.id == entity_id) {
        return ev.summary.clone();
    }
    if let Some(task) = app.tasks.iter().find(|t| t.id == entity_id) {
        return task.title.clone();
    }
    rec.entity.clone()
}

// ----- drawer widget helpers -----

/// Task D8: an icon'd section header (Tempora `h3` 14 semibold + 16 px icon).
fn settings_section(ui: &mut egui::Ui, t: &Tokens, icon: &str, icon_color: Color32, title: &str) {
    ui.horizontal(|ui| {
        ui.label(txt(icon, 13.0, icon_color));
        ui.label(strong(title.to_string(), 13.0, t.text));
    });
    ui.add_space(8.0);
}

/// Task D8: a field label (Tempora 12 px medium text-secondary).
fn settings_field_label(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.label(txt(text, 11.5, t.text2));
}

/// Task D8: a section divider matching Tempora's `border-t` (border-grid).
fn settings_divider(ui: &mut egui::Ui, t: &Tokens) {
    ui.add_space(10.0);
    let rect = ui.available_rect_before_wrap();
    ui.painter()
        .hline(rect.x_range(), rect.min.y, Stroke::new(1.0, t.grid));
    ui.allocate_space(Vec2::new(rect.width(), 9.0));
    ui.add_space(10.0);
}

/// Task D8: a settings dropdown. Renders `current` as the trigger and the
/// `(value, label)` options in the menu; returns `Some(value)` when the user
/// picks a *different* option (the caller applies + persists — live-apply).
fn settings_dropdown(
    ui: &mut egui::Ui,
    id: &str,
    current: &str,
    options: &[(&str, &str)],
) -> Option<String> {
    let mut picked = None;
    let mut sel = current.to_string();
    egui::ComboBox::from_id_salt(id)
        .selected_text(current.to_string())
        .show_ui(ui, |ui| {
            for (value, label) in options {
                if ui
                    .selectable_value(&mut sel, value.to_string(), label.to_string())
                    .clicked()
                    && *value != current
                {
                    picked = Some(value.to_string());
                }
            }
        });
    picked
}

/// Task D8: a checkbox row; `Some(new_value)` when toggled this frame.
fn settings_checkbox(ui: &mut egui::Ui, t: &Tokens, checked: bool, label: &str) -> Option<bool> {
    let mut c = checked;
    if ui.checkbox(&mut c, txt(label, 12.0, t.text)).changed() {
        Some(c)
    } else {
        None
    }
}

/// Task D8: a rounded card (Tempora `rounded-xl border p-3.5`, bg-surface).
fn settings_card(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::default()
        .fill(t.canvas)
        .stroke(Stroke::new(1.0, t.grid))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| add(ui));
}

/// Task D8: a warning-bordered card (Tempora conflict card, warning-border).
fn settings_warning_card(ui: &mut egui::Ui, t: &Tokens, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::default()
        .fill(t.canvas)
        .stroke(Stroke::new(1.0, t.warning_border))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| add(ui));
}

/// Task D8: an accent-filled pill button (Tempora primary action). The label
/// colour is the dedicated `--on-accent` token (0.25.0 P2: #fff light /
/// #041e49 dark — the pair used to live here locally, because `Tokens`
/// carried `on_accent_container` only; the `dark` argument went with it).
fn settings_primary(ui: &mut egui::Ui, t: &Tokens, label: &str) -> bool {
    ui.add(
        egui::Button::new(txt(label, 12.0, t.on_accent))
            .fill(t.accent)
            .corner_radius(14.0),
    )
    .clicked()
}

/// Task D8: a bordered pill button (Tempora secondary action / danger outline).
fn settings_pill(
    ui: &mut egui::Ui,
    t: &Tokens,
    label: &str,
    fg: Color32,
    border: Color32,
) -> bool {
    ui.add(
        egui::Button::new(txt(label, 11.5, fg))
            .fill(t.canvas)
            .stroke(Stroke::new(1.0, border))
            .corner_radius(13.0),
    )
    .clicked()
}

// ----- drawer sections -----

/// Task D8 §①: Google Account — connected-as card (sync-state icon +
/// lastSyncedAt + Sync Now + Disconnect), or expired→Reconnect, or
/// disconnected→Connect.
fn section_google(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "✓",
        t.accent,
        &set_tr(app, "settings.section_google"),
    );
    // Snapshot the account facts first: the card's actions take &mut app.
    let acc = drawer_account(app).map(|a| {
        (
            a.id.clone(),
            a.display_name
                .clone()
                .unwrap_or_else(|| a.account_email.clone()),
            a.status,
        )
    });
    settings_card(ui, t, |ui| {
        match acc {
            Some((_, _, AccountStatus::Reauth | AccountStatus::Revoked)) => {
                // expired → Reconnect (re-runs the loopback sign-in)
                ui.horizontal(|ui| {
                    ui.label(txt(set_tr(app, "settings.expired_session"), 12.0, t.warning));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if settings_primary(ui, t, &set_tr(app, "settings.reconnect")) {
                            app.start_login(ui.ctx());
                        }
                    });
                });
            }
            Some((id, email, status)) => {
                // connected-as card
                let pending = app
                    .events
                    .iter()
                    .filter(|e| e.account_id == id && e.deleted_at.is_none() && e.external_id.is_none())
                    .count() as i64;
                let (icon, icon_color) = match status {
                    AccountStatus::Connected => {
                        if app.sync_in_flight || pending > 0 {
                            ("⟳", t.muted)
                        } else {
                            ("✓", t.success)
                        }
                    }
                    AccountStatus::Offline => ("⚠", t.warning),
                    AccountStatus::Error => ("⚠", t.danger),
                    AccountStatus::Reauth | AccountStatus::Revoked => ("⚠", t.danger),
                };
                ui.horizontal(|ui| {
                    ui.label(txt(icon, 12.0, icon_color));
                    ui.label(txt(
                        gcalendar_i18n::fmt_msg(&set_tr(app, "settings.connected_as"), &[&email]),
                        12.5,
                        t.text,
                    ));
                });
                if let Some(last) = last_synced_at(app, &id) {
                    ui.label(txt(
                        gcalendar_i18n::fmt_msg(&set_tr(app, "settings.last_synced"), &[&last]),
                        11.0,
                        t.muted,
                    ));
                }
                ui.horizontal(|ui| {
                    if settings_pill(ui, t, &set_tr(app, "sync_now"), t.text2, t.border) {
                        app.start_sync();
                    }
                    if settings_pill(
                        ui,
                        t,
                        &set_tr(app, "settings.disconnect"),
                        t.danger,
                        t.danger_border,
                    ) {
                        // Disconnect = gcal's account removal (revokes the
                        // refresh token + drops the local rows). Point the
                        // selection at the shown account so it is the one removed.
                        if app.selected_account.as_deref() != Some(id.as_str()) {
                            app.selected_account = Some(id.clone());
                        }
                        app.remove_selected_account();
                    }
                });
            }
            None => {
                // disconnected → Connect
                ui.horizontal(|ui| {
                    ui.label(txt(set_tr(app, "settings.not_connected"), 12.0, t.text2));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if settings_primary(ui, t, &set_tr(app, "settings.connect")) {
                            app.start_login(ui.ctx());
                        }
                    });
                });
            }
        }
    });
}

// ------------------------------------------------------ 0.23.0 network proxy

/// 0.23.0: the proxy field's live-commit gate (the drawer's commit-per-
/// keystroke pattern, with a validation gate the obsidian path doesn't
/// need). Empty or a parseable `http://` / `https://` URL commits to
/// `proxy_url` + the `proxy_url` settings row + the process-wide client
/// setting, so the next Google-bound client picks the route up; anything
/// else only records the inline error and keeps the last valid route.
/// Returns `true` when the draft committed. `pub(crate)`: the app-level
/// tests drive it directly (the drawer itself has no headless tests).
pub(crate) fn proxy_commit(app: &mut GCalendarApp, draft: &str) -> bool {
    if !gcalendar_google::client::proxy_url_valid(draft) {
        app.proxy_error = Some("settings.proxy_invalid");
        return false;
    }
    app.proxy_error = None;
    app.proxy_url = draft.trim().to_string();
    db_set(app, "proxy_url", &app.proxy_url);
    gcalendar_google::client::set_http_proxy(
        if app.proxy_url.is_empty() {
            None
        } else {
            Some(app.proxy_url.clone())
        },
    );
    true
}

/// 0.23.0: Network proxy — route every Google-bound request (sync, ACL,
/// revoke, OAuth sign-in) through an HTTP CONNECT proxy. The 404-from-
/// middlebox failure mode had no escape hatch before this: reqwest is built
/// without system/env proxy support, so the route was always direct.
fn section_proxy(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "⇄",
        t.accent,
        &set_tr(app, "settings.section_proxy"),
    );
    ui.add(
        egui::Label::new(txt(set_tr(app, "settings.proxy_hint"), 11.0, t.muted))
            .wrap(),
    );
    ui.add_space(6.0);
    settings_field_label(ui, t, &set_tr(app, "settings.proxy_label"));
    let mut draft = app.proxy_draft.clone();
    if ui
        .add(
            egui::TextEdit::singleline(&mut draft)
                .desired_width(260.0)
                .hint_text("http://proxy:3128"),
        )
        .changed()
    {
        app.proxy_draft = draft.clone();
        proxy_commit(app, &draft);
    }
    if let Some(err) = app.proxy_error {
        ui.add_space(4.0);
        ui.label(txt(set_tr(app, err), 11.5, t.danger));
    }
}

/// Task D8 §②: Appearance & Language — header name · language · theme ·
/// animation. Theme + animation are live (app state + install/repaint); the
/// choice is persisted so the shell/Svelte mirror can fan it out
/// (`data-motion` / `data-motion-explicit`, src/app.css:154-191).
fn section_appearance(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "◐",
        t.accent,
        &set_tr(app, "settings.section_appearance"),
    );
    // Header name — live: the topbar preview follows app.header_title.
    settings_field_label(ui, t, &set_tr(app, "settings.header_name"));
    let title_hint = set_tr(app, "app.title");
    if ui
        .add(
            egui::TextEdit::singleline(&mut app.header_title)
                .desired_width(f32::INFINITY)
                .hint_text(title_hint),
        )
        .changed()
    {
        // clamp to 32 chars (the D4 inline editor's rule) + persist
        let normalized = normalize_header_title(&app.header_title);
        if normalized != app.header_title {
            app.header_title = normalized;
        }
        db_set(app, "header_title", &app.header_title);
    }
    ui.add_space(8.0);
    // Language — live: every label re-renders in the new locale at once.
    ui.horizontal(|ui| {
        ui.set_min_width(0.5);
        ui.vertical(|ui| {
            settings_field_label(ui, t, &set_tr(app, "settings.language"));
            let cur = app.locale.clone();
            if let Some(picked) = settings_dropdown(
                ui,
                "settings_language",
                &cur,
                &[
                    ("en", "English"),
                    ("ru", "Русский"),
                    ("uk", "Українська"),
                    ("de", "Deutsch"),
                ],
            ) {
                app.locale = gcalendar_i18n::resolve_locale(Some(&picked));
                db_set(app, "ui_locale", &picked);
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            settings_field_label(ui, t, &set_tr(app, "settings.theme"));
            // The selection lives in the settings table (`theme_mode`); the
            // live application is app.dark + install(). Fan-out: the Tauri
            // shell reads `theme_mode` for its window backgrounds.
            let cur = db_setting(app, "theme_mode").unwrap_or_else(|| "system".into());
            if let Some(picked) = settings_dropdown(
                ui,
                "settings_theme",
                &cur,
                &[
                    ("system", &set_tr(app, "settings.theme.system")),
                    ("light", &set_tr(app, "settings.theme.light")),
                    ("dark", &set_tr(app, "settings.theme.dark")),
                ],
            ) {
                let mode = crate::ThemeMode::from_stored(&picked);
                let system_dark = ui.ctx().system_theme() == Some(egui::Theme::Dark);
                let dark = crate::resolve_theme(mode, system_dark);
                app.theme_mode = mode;
                app.last_system_dark = system_dark;
                app.dark = dark;
                ui.ctx().set_theme(mode.preference());
                install(ui.ctx(), dark);
                db_set(app, "theme_mode", &picked);
            }
        });
    });
    ui.add_space(8.0);
    // Animation — explicit choice (full/minimal/off). Fan-out: `animation_mode`
    // is the explicit choice; the shell maps it to data-motion(-explicit).
    settings_field_label(ui, t, &set_tr(app, "settings.animation"));
    let cur = db_setting(app, "animation_mode").unwrap_or_else(|| "full".into());
    if let Some(picked) = settings_dropdown(
        ui,
        "settings_animation",
        &cur,
        &[
            ("full", &set_tr(app, "settings.animation.full")),
            ("minimal", &set_tr(app, "settings.animation.minimal")),
            ("off", &set_tr(app, "settings.animation.off")),
        ],
    ) {
        app.animation = crate::MotionMode::from_stored(&picked);
        db_set(app, "animation_mode", &picked);
    }
    ui.add_space(8.0);
    // 0.4.2: Color presets — each preset row fills the working palette slots
    // (`color_preset` settings row, read by the event + calendar pickers).
    settings_field_label(ui, t, &set_tr(app, "settings.presets"));
    let cur = db_setting(app, "color_preset").unwrap_or_else(|| "default".into());
    let preset = ui.horizontal(|ui| {
        let mut picked = None;
        for name in palette::PRESET_NAMES {
            let label = set_tr(app, &format!("preset.{name}"));
            let cols = palette::preset_event_colors(name);
            let primary = hex_color(&cols[0], t.accent);
            let selected = cur == name;
            let resp = ui
                .add(
                    egui::Button::new(txt(label, 11.5, t.text))
                        .fill(if selected { t.accent_container } else { t.surface })
                        .stroke(Stroke::new(1.0, if selected { t.accent } else { t.border }))
                        .corner_radius(12.0),
                )
                .on_hover_text(cols[..5].join(" · "));
            let dot = egui::pos2(resp.rect.left() + 10.0, resp.rect.center().y);
            ui.painter().circle_filled(dot, 4.0, primary);
            if resp.clicked() {
                picked = Some(name.to_string());
            }
        }
        picked
    }).inner;
    if let Some(picked) = preset {
        db_set(app, "color_preset", &picked);
        app.status_line = app.build_status_line();
    }
    ui.add_space(8.0);
    // 0.11.0: User-defined custom colours — the `custom_colors` settings row
    // (JSON array of hex strings). Each swatch appends a new colour to the
    // effective palette (ids 12, 13, …) used by the grid, pickers, search
    // chips and ICS export; × removes it.
    settings_field_label(ui, t, &set_tr(app, "settings.custom_colors"));
    let customs = custom_event_colors(app);
    if customs.is_empty() {
        ui.label(txt(set_tr(app, "settings.custom_colors_empty"), 11.0, t.muted));
    }
    let mut changed = false;
    ui.horizontal_wrapped(|ui| {
        let mut removed: Option<usize> = None;
        for (idx, hex) in customs.iter().enumerate() {
            let sw = hex_color(hex, t.accent);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::click());
            ui.painter().rect_filled(rect, 5.0, sw);
            let resp = resp.on_hover_text(format!("{hex}  (click to remove)"));
            if resp.clicked() {
                removed = Some(idx);
            }
        }
        let mut srgb = [0xD5u8, 0x00, 0x00];
        let add = egui::widgets::color_picker::color_edit_button_srgb(ui, &mut srgb)
            .on_hover_text(set_tr(app, "colors.add_custom"));
        if add.changed() {
            let _ = add_custom_event_color(
                app,
                &color32_to_hex(Color32::from_rgb(srgb[0], srgb[1], srgb[2])),
            );
            changed = true;
        }
        if let Some(idx) = removed {
            let mut next = customs.clone();
            next.remove(idx);
            write_custom_event_colors(app, &next);
            changed = true;
        }
    });
    if changed {
        app.status_line = app.build_status_line();
    }
}

/// Task D8 §③: Calendar — default view · week starts · time format ·
/// showTasksInAllDay. Default view is live (app.view); the rest persist to the
/// settings table for the grid/shell wiring (the grid functions are out of this
/// slice's scope, so those three are store-only fan-outs).
fn section_calendar(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "▦",
        t.accent,
        &set_tr(app, "settings.section_calendar"),
    );
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            settings_field_label(ui, t, &set_tr(app, "settings.default_view"));
            let cur = db_setting(app, "default_view").unwrap_or_else(|| "week".into());
            if let Some(picked) = settings_dropdown(
                ui,
                "settings_default_view",
                &cur,
                &[
                    ("day", &set_tr(app, "view.day")),
                    ("week", &set_tr(app, "view.week")),
                    ("month", &set_tr(app, "view.month")),
                    ("agenda", &set_tr(app, "view.agenda")),
                ],
            ) {
                app.view = match picked.as_str() {
                    "day" => ViewMode::Day,
                    "month" => ViewMode::Month,
                    "agenda" => ViewMode::Agenda,
                    _ => ViewMode::Week,
                };
                db_set(app, "default_view", &picked);
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            settings_field_label(ui, t, &set_tr(app, "settings.week_starts"));
            let cur = db_setting(app, "week_start").unwrap_or_else(|| "1".into());
            if let Some(picked) = settings_dropdown(
                ui,
                "settings_week_start",
                &cur,
                &[
                    ("1", &set_tr(app, "settings.week_start_monday")),
                    ("0", &set_tr(app, "settings.week_start_sunday")),
                    ("6", &set_tr(app, "settings.week_start_saturday")),
                ],
            ) {
                db_set(app, "week_start", &picked);
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            settings_field_label(ui, t, &set_tr(app, "settings.time_format"));
            let cur = db_setting(app, "time_format").unwrap_or_else(|| {
                if gcalendar_i18n::prefers_24h(&app.locale) {
                    "24h".into()
                } else {
                    "12h".into()
                }
            });
            if let Some(picked) = settings_dropdown(
                ui,
                "settings_time_format",
                &cur,
                &[
                    ("24h", &set_tr(app, "settings.time_24h")),
                    ("12h", &set_tr(app, "settings.time_12h")),
                ],
            ) {
                db_set(app, "time_format", &picked);
            }
        });
    });
    ui.add_space(8.0);
    let show = db_setting(app, "show_tasks_in_allday")
        .map(|v| v == "1")
        .unwrap_or(true);
    if let Some(v) = settings_checkbox(
        ui,
        t,
        show,
        &set_tr(app, "settings.show_tasks_in_allday"),
    ) {
        db_set(app, "show_tasks_in_allday", if v { "1" } else { "0" });
    }
}

/// Task D8 §④: Windows Desktop & Notifications — autostart · shortcut ·
/// snooze · daily reminder · taskbar widget + placement · host badge · test
/// toast. Each control's comment names its native fan-out.
fn section_desktop(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "▤",
        t.accent,
        &set_tr(app, "settings.section_desktop"),
    );
    // Autostart — fan-out: the Tauri autostart plugin / HKCU Run key
    // (gcalendar_native::AUTOSTART_REG_PATH + AUTOSTART_VALUE_NAME).
    let autostart = db_setting(app, "autostart")
        .map(|v| v == "1")
        .unwrap_or(false);
    if let Some(v) = settings_checkbox(
        ui,
        t,
        autostart,
        &set_tr(app, "settings.autostart"),
    ) {
        db_set(app, "autostart", if v { "1" } else { "0" });
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            // Global shortcut — the same `shortcut:global` key the sidebar
            // hotkey row writes; fan-out: the Tauri shell live-reapplies it
            // (reapply_global_shortcut). Committed per keystroke, like the
            // sidebar row.
            settings_field_label(ui, t, &set_tr(app, "settings.global_shortcut"));
            let mut combo = db_setting(app, "shortcut:global")
                .unwrap_or_else(|| "Ctrl+Alt+Space".into());
            if ui
                .add(egui::TextEdit::singleline(&mut combo).desired_width(150.0))
                .changed()
            {
                let trimmed = combo.trim().to_string();
                let value = if trimmed.is_empty() {
                    "Ctrl+Alt+Space".into()
                } else {
                    trimmed
                };
                db_set(app, "shortcut:global", &value);
            }
        });
        ui.add_space(16.0);
        ui.vertical(|ui| {
            // Snooze minutes (1..=120, Tempora's clamp). Fan-out: the shell /
            // reminder scheduler read `snooze_minutes` (gcal's in-app snooze
            // keeps its 1→5→10→30 ladder).
            settings_field_label(ui, t, &set_tr(app, "settings.snooze_minutes"));
            let mut snooze = db_setting(app, "snooze_minutes").unwrap_or_else(|| "5".into());
            if ui
                .add(egui::TextEdit::singleline(&mut snooze).desired_width(60.0))
                .changed()
                && let Some(v) = parse_snooze_minutes(&snooze)
            {
                db_set(app, "snooze_minutes", &v.to_string());
            }
        });
    });
    ui.add_space(8.0);
    // Daily task reminder (+ time when enabled). Fan-out: the shell's
    // scheduler host reads `daily_task_reminder` / `daily_task_time`.
    let daily_on = db_setting(app, "daily_task_reminder")
        .map(|v| v == "1")
        .unwrap_or(true);
    if let Some(v) = settings_checkbox(
        ui,
        t,
        daily_on,
        &set_tr(app, "settings.daily_task_reminder"),
    ) {
        db_set(app, "daily_task_reminder", if v { "1" } else { "0" });
    }
    if daily_on {
        ui.horizontal(|ui| {
            ui.add_space(22.0);
            settings_field_label(ui, t, &set_tr(app, "settings.daily_task_time"));
            let mut time = db_setting(app, "daily_task_time").unwrap_or_else(|| "08:00".into());
            if ui
                .add(egui::TextEdit::singleline(&mut time).desired_width(60.0))
                .changed()
                && parse_hhmm(&time).is_some()
            {
                db_set(app, "daily_task_time", time.trim());
            }
        });
    }
    ui.add_space(8.0);
    ui.add_space(8.0);
    // Taskbar widget + placement + host badge.
    settings_card(ui, t, |ui| {
        // 0.5.0 "Reminders" toggle: off silences the in-app reminder toasts.
        // The persisted settings row is the source of truth (`load_settings`
        // reads it back); the checkbox mirrors a change into
        // `app.reminders_enabled` right away since no reload follows a click.
        let rem_on = db_setting(app, "reminders_enabled")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        if let Some(v) = settings_checkbox(ui, t, rem_on, &set_tr(app, "reminders.enabled")) {
            db_set(app, "reminders_enabled", if v { "1" } else { "0" });
            app.reminders_enabled = v;
        }
        ui.add_space(6.0);
        if let Some(v) = settings_checkbox(
            ui,
            t,
            app.taskbar_enabled,
            &set_tr(app, "settings.taskbar_widget"),
        ) {
            // live: the status line + the shell's registration read this flag
            app.taskbar_enabled = v;
            db_set(app, "taskbar_enabled", if v { "1" } else { "0" });
        }
        if app.taskbar_enabled {
            ui.add_space(6.0);
            settings_field_label(ui, t, &set_tr(app, "settings.taskbar_placement"));
            let cur = db_setting(app, "taskbar_placement").unwrap_or_else(|| "auto".into());
            if let Some(picked) = settings_dropdown(
                ui,
                "settings_taskbar_placement",
                &cur,
                &[
                    ("auto", &set_tr(app, "settings.placement_auto")),
                    ("left_edge", &set_tr(app, "settings.placement_left_edge")),
                    (
                        "before_notification_area",
                        &set_tr(app, "settings.placement_before_tray"),
                    ),
                    (
                        "before_start_button",
                        &set_tr(app, "settings.placement_before_start"),
                    ),
                ],
            ) {
                // fan-out: the deskband host reads `taskbar_placement`
                db_set(app, "taskbar_placement", &picked);
            }
        }
        ui.add_space(6.0);
        // 0.24.0: log-window mode — the sync-log panel floats over the main
        // frame. The persisted row is the source of truth (`load_settings`
        // reads it back); the checkbox mirrors a change into `log_window`
        // right away since no reload follows a click (taskbar pattern).
        let log_on = db_setting(app, "log_window")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(app.log_window);
        if let Some(v) = settings_checkbox(
            ui,
            t,
            log_on,
            &set_tr(app, "settings.log_window_label"),
        ) {
            app.log_window = v;
            db_set(app, "log_window", if v { "1" } else { "0" });
        }
        ui.add(
            egui::Label::new(txt(set_tr(app, "settings.log_window_hint"), 11.0, t.muted))
                .wrap(),
        );
        ui.add_space(6.0);
        // Host-status badge: docked=success / floating=warning / disabled=neutral.
        let flag_on = db_setting(app, "taskbar_enabled")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(app.taskbar_enabled);
        let spike_ok = db_setting(app, "taskbar_spike_ok")
            .map(|v| v == "1")
            .unwrap_or(false);
        let (badge_key, fg, bg, border) = match host_badge(flag_on, spike_ok) {
            HostBadge::Docked => ("settings.host_docked", t.success, t.success_bg, t.success_border),
            HostBadge::Floating => {
                ("settings.host_floating", t.warning, t.warning_bg, t.warning_border)
            }
            HostBadge::Disabled => ("settings.host_disabled", t.muted, t.surface, t.border),
        };
        ui.horizontal(|ui| {
            ui.label(txt(set_tr(app, "settings.host_status"), 11.0, t.muted));
            ui.add_space(6.0);
            egui::Frame::default()
                .fill(bg)
                .stroke(Stroke::new(1.0, border))
                .corner_radius(9.0)
                .inner_margin(egui::Margin::symmetric(8, 2))
                .show(ui, |ui| {
                    let mut label = set_tr(app, badge_key);
                    // w×h when the host publishes them (defensive: gcal's
                    // deskband host does not yet write size/reason keys).
                    if let (Some(w), Some(h)) = (
                        db_setting(app, "taskbar_host_w"),
                        db_setting(app, "taskbar_host_h"),
                    ) {
                        label.push_str(&format!(" · {w}×{h}"));
                    }
                    ui.label(txt(label, 10.5, fg));
                });
        });
        if let Some(reason) = db_setting(app, "taskbar_host_reason") {
            ui.label(txt(reason, 10.5, t.muted));
        }
    });
    ui.add_space(8.0);
    // Test toast — 2.5 s "sent" check-mark (Tempora). Fan-out: the native
    // toast path lives in the Tauri shell (B1); this button validates the
    // settings write + gives inline feedback in the eframe shell.
    ui.horizontal(|ui| {
        if settings_pill(ui, t, &set_tr(app, "settings.test_toast"), t.text, t.border) {
            app.test_toast_at = Some(std::time::Instant::now());
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(
                    SETTINGS_TOAST_SENT_MS as u64,
                ));
        }
        if let Some(at) = app.test_toast_at
            && at.elapsed().as_millis() < SETTINGS_TOAST_SENT_MS
        {
            ui.label(txt(
                format!("✓ {}", set_tr(app, "settings.test_toast_sent")),
                11.5,
                t.success,
            ));
        }
    });
}

/// Obsidian Phase 1 (ROADMAP-0.3): the read-only vault connector section —
/// enable gate (the vault shape is validated *before* the connector turns on),
/// vault-path + note-folder fields, Rescan, the inline guard error and the
/// read-only/local-only privacy hint. Everything here is display-only: no
/// control ever writes to the vault.
fn section_obsidian(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "◈",
        t.accent,
        &set_tr(app, "obsidian.section"),
    );
    // Enable checkbox — the ROADMAP acceptance gate: turning it on runs
    // `apply_obsidian`, which validates the vault shape (`.obsidian/`
    // present) and, on rejection, reverts the flag + shows the inline error
    // below. Turning it off tears the watch + snapshot down.
    if let Some(v) = settings_checkbox(
        ui,
        t,
        app.obsidian_enabled,
        &set_tr(app, "obsidian.enable"),
    ) {
        app.obsidian_enabled = v;
        app.apply_obsidian();
    }
    // Inline guard error (the acceptance criterion: inline error, connector
    // stays off) — rendered in the danger colour like the other validation
    // messages.
    if let Some(err) = app.vault_error {
        ui.add_space(4.0);
        ui.label(txt(set_tr(app, err), 11.5, t.danger));
    }
    ui.add_space(8.0);
    // Vault path — committed per keystroke (the drawer's live-apply pattern,
    // same as `shortcut:global` above). While the connector is on every edit
    // re-runs the gate + rescan; while it is off the raw value is persisted
    // and validated when the user flips the checkbox.
    settings_field_label(ui, t, &set_tr(app, "obsidian.vault_path"));
    let mut path = app.obsidian_vault_path.clone();
    if ui
        .add(egui::TextEdit::singleline(&mut path).desired_width(260.0))
        .changed()
    {
        app.obsidian_vault_path = path.clone();
        if app.obsidian_enabled {
            app.apply_obsidian();
        } else {
            db_set(app, "obsidian_vault_path", &path);
        }
    }
    ui.add_space(8.0);
    // Note folder (optional) — vault-relative subfolder holding the daily
    // notes (e.g. "Daily"); empty scans the whole vault.
    settings_field_label(ui, t, &set_tr(app, "obsidian.note_folder"));
    let mut folder = app.obsidian_note_folder.clone();
    if ui
        .add(egui::TextEdit::singleline(&mut folder).desired_width(160.0))
        .changed()
    {
        app.obsidian_note_folder = folder.clone();
        if app.obsidian_enabled {
            app.apply_obsidian();
        } else {
            db_set(app, "obsidian_note_folder", &folder);
        }
    }
    ui.add_space(8.0);
    // Rescan + connection status. The FS watcher already rescans on change
    // (debounced); the pill is the manual fallback for the rare case the
    // watch could not start.
    ui.horizontal(|ui| {
        if settings_pill(ui, t, &set_tr(app, "obsidian.rescan"), t.text, t.border) {
            app.rescan_vault();
            ui.ctx().request_repaint();
        }
        if app.obsidian_enabled && app.vault.is_some() && app.vault_error.is_none() {
            ui.label(txt(
                format!("✓ {}", set_tr(app, "obsidian.scan_ok")),
                11.5,
                t.success,
            ));
        }
    });
    ui.add_space(6.0);
    // Privacy hint (ROADMAP-0.3 acceptance: read-only + local-only).
    ui.label(txt(set_tr(app, "obsidian.read_only"), 10.5, t.muted));
}

/// Task D8 §⑤: Sync Conflicts — warning-bordered cards with local-vs-remote
/// snapshot rows + Dismiss / Restore (RotateCcw).
fn section_conflicts(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "⚠",
        t.warning,
        &set_tr(app, "settings.section_conflicts"),
    );
    let now = Utc::now();
    let open: Vec<_> = app
        .conflicts
        .iter()
        .filter(|c| c.expires_at > now)
        .cloned()
        .collect();
    if open.is_empty() {
        ui.label(txt(set_tr(app, "settings.no_conflicts"), 11.5, t.muted));
        return;
    }
    for rec in open {
        settings_warning_card(ui, t, |ui| {
            ui.horizontal(|ui| {
                ui.label(txt("⚠", 12.0, t.warning));
                ui.label(strong(conflict_title(app, &rec), 12.0, t.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(txt(
                        gcalendar_i18n::format_date(
                            &app.locale,
                            &rec.created_at.date_naive(),
                        ),
                        10.0,
                        t.muted,
                    ));
                });
            });
            ui.label(txt(conflict_reason(&app.locale, &rec.reason), 10.5, t.muted));
            ui.add_space(4.0);
            // local-vs-remote snapshot rows
            egui::Frame::default()
                .fill(t.surface)
                .corner_radius(8.0)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    let local = parse_snapshot_summary(&rec.local_json);
                    let remote = parse_snapshot_summary(&rec.remote_json);
                    ui.horizontal(|ui| {
                        ui.label(txt(
                            format!("{}:", set_tr(app, "settings.conflict_local")),
                            10.5,
                            t.accent,
                        ));
                        ui.label(txt(if local.is_empty() { "—".into() } else { local }, 10.5, t.text2));
                    });
                    ui.horizontal(|ui| {
                        ui.label(txt(
                            format!("{}:", set_tr(app, "settings.conflict_remote")),
                            10.5,
                            t.muted,
                        ));
                        ui.label(txt(if remote.is_empty() { "—".into() } else { remote }, 10.5, t.text2));
                    });
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if settings_primary(ui, t, &format!("↺ {}", set_tr(app, "conflict.restore")))
                    {
                        app.resolve_conflict(&rec.id, true);
                    }
                    ui.add_space(8.0);
                    if ui
                        .small_button(txt(set_tr(app, "conflict.dismiss"), 11.0, t.text2))
                        .clicked()
                    {
                        app.resolve_conflict(&rec.id, false);
                    }
                });
            });
        });
        ui.add_space(8.0);
    }
}

/// 0.38.0: label for one durable sync issue target — calendar id resolves to
/// the calendar summary, task-list id to the task list title; unknown targets
/// and scope-level rows (e.g. `tasks`) fall back to the raw target/scope.
fn sync_issue_target_label(
    scope: &str,
    target_id: &str,
    calendars: &[Calendar],
    task_lists: &[gcalendar_core::models::TaskList],
) -> String {
    match scope {
        "calendar" => calendars
            .iter()
            .find(|c| c.id == target_id)
            .map(|c| c.summary.clone())
            .unwrap_or_else(|| target_id.to_string()),
        "task_list" => task_lists
            .iter()
            .find(|l| l.id == target_id)
            .map(|l| l.title.clone())
            .unwrap_or_else(|| target_id.to_string()),
        other => {
            if target_id.is_empty() || target_id == other {
                other.to_string()
            } else {
                target_id.to_string()
            }
        }
    }
}

/// 0.38.0: drop one durable sync-issue row from the store + in-memory snapshot
/// (the Settings drawer's per-issue Clear action).
fn clear_sync_issue_row(
    app: &mut GCalendarApp,
    account_id: &str,
    scope: &str,
    target_id: &str,
) {
    if let Some(db) = app.db.as_ref() {
        let _ = db.clear_sync_issue(account_id, scope, target_id);
    }
    app.sync_issues.retain(|i| {
        !(i.account_id == account_id && i.scope == scope && i.target_id == target_id)
    });
    app.status_line = app.build_status_line();
}

/// 0.38.0 (0.19 backlog option): Sync issues — durable per-target pull-failure
/// cards (account · target · message · first/last seen) with a per-row Clear
/// pill that drops the durable record. Clears the sidebar ⚠ count too.
fn section_sync_issues(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "⚠",
        t.warning,
        &set_tr(app, "settings.section_sync_issues"),
    );
    if app.sync_issues.is_empty() {
        ui.label(txt(set_tr(app, "settings.no_sync_issues"), 11.5, t.muted));
        return;
    }
    let clear_label = set_tr(app, "settings.sync_issue_clear");
    let issues: Vec<(String, String, String, String, String, String)> = app
        .sync_issues
        .iter()
        .map(|i| {
            (
                i.account_id.clone(),
                i.scope.clone(),
                i.target_id.clone(),
                i.message.clone(),
                i.first_seen.clone(),
                i.last_seen.clone(),
            )
        })
        .collect();
    let locale = app.locale.clone();
    let fmt_seen = |raw: &str| {
        DateTime::parse_from_rfc3339(raw)
            .map(|d| {
                gcalendar_i18n::format_datetime(
                    &locale,
                    &d.with_timezone(&Utc),
                    gcalendar_i18n::DateFormat::Short,
                )
            })
            .unwrap_or_else(|_| raw.to_string())
    };
    for (account_id, scope, target_id, message, first_seen, last_seen) in issues {
        let account = app
            .accounts
            .iter()
            .find(|a| a.id == account_id)
            .map(|a| a.account_email.clone())
            .unwrap_or_else(|| account_id.clone());
        let target = sync_issue_target_label(&scope, &target_id, &app.calendars, &app.task_lists);
        let first = fmt_seen(&first_seen);
        let last = fmt_seen(&last_seen);
        let mut clear = false;
        settings_warning_card(ui, t, |ui| {
            ui.horizontal(|ui| {
                ui.label(txt("⚠", 12.0, t.warning));
                ui.label(strong(format!("{account} · {target}"), 12.0, t.text));
            });
            ui.label(txt(message.clone(), 10.5, t.text2));
            ui.add_space(4.0);
            ui.label(txt(format!("{first} – {last}"), 10.0, t.muted));
            ui.add_space(6.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if settings_pill(ui, t, &clear_label, t.text2, t.border) {
                    clear = true;
                }
            });
        });
        if clear {
            clear_sync_issue_row(app, &account_id, &scope, &target_id);
        }
        ui.add_space(8.0);
    }
}

/// 0.21.0: the conflicts modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
fn conflicts_area_id() -> egui::Id {
    egui::Id::unique("conflicts-modal-window")
}

/// 0.4.1: the conflicts modal — opened by the topbar ⚠ chip. Lists every
/// stored conflict (newest-first, via `conflict_summaries`) with kind +
/// both labels + both timestamps and per-row "Restore local" / "Keep
/// remote" buttons, plus a "Resolve all (keep remote)" bulk action. The
/// rows resolve through the existing `resolve_conflict` / outbox paths;
/// this window only drives them.
fn conflicts_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = egui::Id::unique("conflicts-modal");
    let open = ctx
        .data_mut(|d| d.get_persisted::<bool>(id).unwrap_or(false));
    if !open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_default();
    let spec = ModalSpec {
        id: conflicts_area_id(),
        title_key: "conflict.title",
        pos: [360.0, 200.0],
        min_width: 360.0,
        max_width: Some(480.0),
        close_on_outside: true,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
        let mut resolve_one: Option<(String, bool)> = None;
        let mut resolve_all = false;
        let open_count = app
            .conflict_summaries
            .iter()
            .filter(|s| !s.expired)
            .count();
        if open_count == 0 {
            ui.add(egui::Label::new(txt(tr("conflict.empty"), 11.5, t.muted)).wrap());
        }
        // Bulk action: drop every row keeping the remote side.
        if open_count > 0 {
            if ui
                .small_button(txt(tr("conflict.resolve_all"), 11.0, t.text2))
                .on_hover_text(tr("conflict.resolve_all"))
                .clicked()
            {
                resolve_all = true;
            }
            ui.add_space(6.0);
        }
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Pair each summary with its stored row: the buttons act
                // on the record id (the summaries carry entity ids only).
                let rows: Vec<(
                    gcalendar_core::policy::ConflictSummary,
                    gcalendar_core::policy::ConflictRecord,
                )> = app
                    .conflict_summaries
                    .iter()
                    .filter_map(|s| {
                        app.conflicts
                            .iter()
                            .find(|c| c.entity == format!("{}:{}", s.kind, s.entity_id))
                            .map(|c| (s.clone(), c.clone()))
                    })
                    .collect();
                for (s, rec) in rows {
                    settings_warning_card(ui, t, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(txt("⚠", 12.0, t.warning));
                            ui.label(strong(conflict_title(app, &rec), 12.0, t.text));
                            if s.expired {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(txt(tr("conflict.expires"), 10.0, t.muted));
                                    },
                                );
                            }
                        });
                        ui.add_space(4.0);
                        // local-vs-remote rows: label + change time per side
                        egui::Frame::default()
                            .fill(t.surface)
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::same(8))
                            .show(ui, |ui| {
                                for (label, at, key) in [
                                    (
                                        s.local_label.clone(),
                                        s.local_at,
                                        "settings.conflict_local",
                                    ),
                                    (
                                        s.remote_label.clone(),
                                        s.remote_at,
                                        "settings.conflict_remote",
                                    ),
                                ] {
                                    ui.horizontal(|ui| {
                                        ui.label(txt(
                                            format!("{}:", set_tr(app, key)),
                                            10.5,
                                            t.accent,
                                        ));
                                        ui.label(txt(
                                            if label.is_empty() { "—".into() } else { label },
                                            10.5,
                                            t.text2,
                                        ));
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(txt(
                                                    gcalendar_i18n::format_datetime(
                                                        &locale,
                                                        &at,
                                                        gcalendar_i18n::DateFormat::Short,
                                                    ),
                                                    10.0,
                                                    t.muted,
                                                ));
                                            },
                                        );
                                    });
                                }
                            });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if settings_primary(
                                        ui,
                                        t,
                                        &format!("↺ {}", tr("conflict.restore_local")),
                                    ) {
                                        resolve_one = Some((rec.id.clone(), true));
                                    }
                                    ui.add_space(8.0);
                                    if ui
                                        .small_button(
                                            txt(tr("conflict.keep_remote"), 11.0, t.text2),
                                        )
                                        .clicked()
                                    {
                                        resolve_one = Some((rec.id.clone(), false));
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(8.0);
                }
            });
        (resolve_one, resolve_all)
    });
    if result.backdrop_clicked || result.chrome_close_clicked {
        close_conflicts_modal(ctx);
    }
    let (resolve_one, resolve_all) = result.inner;
    // Mutations happen after the modal closes so `app` stays borrowed once.
    if let Some((id, restore)) = resolve_one {
        app.resolve_conflict(&id, restore);
    }
    if resolve_all {
        app.resolve_all_conflicts();
    }
}

/// 0.4.1: open the conflicts modal (topbar ⚠ chip).
fn open_conflicts_modal(ctx: &egui::Context) {
    reset_modal_anim_start(ctx, conflicts_area_id());
    ctx.data_mut(|d| d.insert_persisted(egui::Id::unique("conflicts-modal"), true));
}

/// Whether the 0.4.1 conflicts modal is open (egui-persisted flag).
pub fn conflicts_modal_open(ctx: &egui::Context) -> bool {
    ctx
        .data_mut(|d| d.get_persisted::<bool>(egui::Id::unique("conflicts-modal")))
        .unwrap_or(false)
}

/// Esc on the conflicts modal: dismiss without resolving (mirrors the ✕
/// button; no resolution action is taken on the rows).
pub fn close_conflicts_modal(ctx: &egui::Context) {
    ctx.data_mut(|d| d.insert_persisted(egui::Id::unique("conflicts-modal"), false));
}

/// Task D8 §⑥: Storage — gcal's storage-profile section (Tempora lacks it):
/// where the store lives + a way to move it (reuses the storage.* keys).
fn section_storage(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    settings_section(
        ui,
        t,
        "▣",
        t.accent,
        &set_tr(app, "settings.section_storage"),
    );
    let cur_tpl = gcalendar_i18n::tr(&app.locale, "storage.current").unwrap_or_default();
    ui.add(
        egui::Label::new(txt(
            gcalendar_i18n::fmt_msg(&cur_tpl, &[&app.data_dir_label()]),
            11.0,
            t.muted,
        ))
        .wrap(),
    );
    if ui
        .small_button(txt(set_tr(app, "storage.change"), 11.0, t.accent))
        .on_hover_text(set_tr(app, "storage.note"))
        .clicked()
    {
        app.open_storage_prompt(ui.ctx());
    }
}

// ------------------------------------------------------ 0.5.3 backup & restore

/// 0.5.3: the backup & restore modal's state (egui-persisted, like the
/// other modals): which action ("export" / "restore"), the typed path, the
/// read-only inspection shown on the restore confirm line, and the last
/// inline error (the status line carries the result).
#[derive(Clone, Default)]
struct BackupModal {
    open: bool,
    /// `false` = "Export data…", `true` = "Restore data…".
    restore: bool,
    path: String,
    /// Read-only inspection of the restore file: `Ok` = version / rows /
    /// unknown tables, `Err` = the store's message key (`backup.corrupt` /
    /// `backup.version_mismatch`). `None` = not inspected yet / no file.
    inspect: Option<Result<gcalendar_db::BackupInspect, String>>,
    error: Option<String>,
}

fn backup_modal_id() -> egui::Id {
    egui::Id::unique("backup-modal")
}

/// 0.22.0: the backup modal's Area id — the ONE source for both
/// `ModalSpec.id` and the open-path fade reset.
pub(crate) fn backup_area_id() -> egui::Id {
    egui::Id::unique("backup-modal-window")
}

pub(crate) fn open_backup_modal(ctx: &egui::Context, app: &GCalendarApp, restore: bool) {
    let id = backup_modal_id();
    reset_modal_anim_start(ctx, backup_area_id());
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<BackupModal>(id))
        .unwrap_or_default();
    modal.open = true;
    modal.restore = restore;
    modal.path = if restore {
        String::new()
    } else {
        app.default_backup_path()
    };
    modal.inspect = None;
    modal.error = None;
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// Whether the 0.5.3 backup & restore modal is open (egui-persisted flag).
pub fn backup_modal_open(ctx: &egui::Context) -> bool {
    ctx
        .data_mut(|d| d.get_persisted::<BackupModal>(backup_modal_id()))
        .is_some_and(|m| m.open)
}

/// Esc on the backup modal ≈ its Cancel pill: dismiss without writing or
/// restoring anything.
pub fn close_backup_modal(ctx: &egui::Context) {
    let id = backup_modal_id();
    if let Some(mut modal) = ctx
        .data_mut(|d| d.get_persisted::<BackupModal>(id))
        .filter(|m| m.open)
    {
        modal.open = false;
        modal.inspect = None;
        modal.error = None;
        ctx.data_mut(|d| d.insert_persisted(id, modal));
    }
}

/// 0.5.3: the backup & restore path modal (settings drawer "Export data…" /
/// "Restore data…"). A typed path (this stack has no native file dialog —
/// same pattern as the .ics import window and the storage chooser), an
/// inline hint, the restore confirm line (version / rows / unknown tables
/// from `inspect_backup`, read-only), and Confirm / Cancel. Esc closes it
/// through the app-level cascade in `main.rs`; mutations happen after the
/// window closes so `app` stays borrowed once.
fn backup_modal(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let id = backup_modal_id();
    let mut modal = ctx
        .data_mut(|d| d.get_persisted::<BackupModal>(id))
        .unwrap_or_default();
    if !modal.open {
        return;
    }
    let locale = app.locale.clone();
    let tr = |k: &str| gcalendar_i18n::tr(&locale, k).unwrap_or_else(|| k.to_string());
    let mut confirm = false;
    let mut cancel = false;
    let restore = modal.restore;
    let mut path_draft = modal.path.clone();
    let inspect = modal.inspect.clone();
    let error = modal.error.clone();
    let spec = ModalSpec {
        id: backup_area_id(),
        title_key: "backup.title",
        pos: [380.0, 160.0],
        min_width: 380.0,
        max_width: None,
        close_on_outside: false,
    };
    let result = show_modal(ctx, &locale, t, app.animation, spec, |ui| {
            ui.add(egui::Label::new(txt(tr("backup.path_label"), 11.0, t.muted)).wrap());
            if ui
                .add(
                    egui::TextEdit::singleline(&mut path_draft)
                        .hint_text("gcalendar-backup.json")
                        .desired_width(360.0),
                )
                .changed()
            {
                modal.error = None;
            }
            let hint = if restore {
                tr("backup.restore_hint")
            } else {
                tr("backup.export_hint")
            };
            ui.add(egui::Label::new(txt(hint, 11.0, t.muted)).wrap());
            if restore {
                let trimmed = path_draft.trim();
                if !trimmed.is_empty() {
                    // Read-only confirmation line: version / rows / unknown
                    // tables from the store's own validator (no mutation).
                    match inspect.as_ref() {
                        Some(Ok(info)) => {
                            let line = gcalendar_i18n::fmt_msg(
                                &tr("backup.inspect_line"),
                                &[
                                    &info.version.to_string(),
                                    &info.row_total.to_string(),
                                    &info.unknown_tables.to_string(),
                                ],
                            );
                            ui.add(egui::Label::new(txt(line, 11.0, t.text2)).wrap());
                        }
                        Some(Err(key)) => {
                            let msg = gcalendar_i18n::tr(&locale, key).unwrap_or_else(|| key.clone());
                            ui.add(egui::Label::new(txt(msg, 11.0, t.accent)).wrap());
                        }
                        None => {}
                    }
                }
            }
            if let Some(err) = &error {
                ui.add(egui::Label::new(txt(err.clone(), 11.0, t.accent)).wrap());
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let confirm_label = if restore {
                    tr("backup.confirm_restore")
                } else {
                    tr("backup.confirm")
                };
                if ui
                    .add(egui::Button::new(strong(confirm_label, 12.0, t.text)))
                    .clicked()
                {
                    confirm = true;
                }
                if ui.button(tr("backup.cancel")).clicked() {
                    cancel = true;
                }
            });
        });
    if confirm {
        let path = path_draft.trim().to_string();
        if path.is_empty() {
            modal.error = Some(tr("backup.path_label"));
        } else {
            modal.open = false;
            modal.inspect = None;
            modal.error = None;
            ctx.data_mut(|d| d.insert_persisted(id, modal.clone()));
            if restore {
                app.run_backup_restore(&path);
            } else {
                app.run_backup_export(&path);
            }
            return;
        }
    }
    if cancel || result.chrome_close_clicked {
        modal.open = false;
        modal.inspect = None;
        modal.error = None;
    } else if restore {
        // Re-inspect on every path change (read-only; a missing file keeps
        // `None`, the confirm still works and surfaces the store's error).
        // Only a non-`Ok` inspection is cached so a file that appears later
        // is picked up on the next frame.
        let trimmed = path_draft.trim();
        if trimmed.is_empty() {
            modal.inspect = None;
        } else {
            let stale_path = modal.path.trim() != trimmed;
            let missing_file = modal.inspect.is_none();
            let re_inspect = stale_path
                || missing_file
                || !matches!(modal.inspect, Some(Ok(_)));
            if re_inspect {
                modal.inspect = app.inspect_backup_file(trimmed);
            }
        }
        modal.path = path_draft;
    } else {
        modal.path = path_draft;
    }
    ctx.data_mut(|d| d.insert_persisted(id, modal));
}

/// 0.5.3: Backup & restore — the settings-drawer section (spec §5.6). Two
/// actions, each opening the path modal; the status line reports the result.
fn section_backup(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, ctx: &egui::Context) {
    settings_section(
        ui,
        t,
        "⇅",
        t.accent,
        &set_tr(app, "settings.section_backup"),
    );
    ui.horizontal(|ui| {
        if ui
            .small_button(txt(set_tr(app, "backup.export"), 11.0, t.accent))
            .on_hover_text(set_tr(app, "backup.export_hint"))
            .clicked()
        {
            open_backup_modal(ctx, app, false);
        }
        ui.add_space(6.0);
        if ui
            .small_button(txt(set_tr(app, "backup.restore"), 11.0, t.accent))
            .on_hover_text(set_tr(app, "backup.restore_hint"))
            .clicked()
        {
            open_backup_modal(ctx, app, true);
        }
    });
}

/// Task D8: draw the settings drawer (460 px right slide-over). Called from
/// [`draw`] while `app.settings_open`. Opened by the palette's Settings
/// action; closed by the X (the Esc cascade in `main.rs` owns Esc).
pub fn settings_drawer(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    // slide-in animation (gm3-drawer-right, 240 ms): width eases 0 → 460.
    let drawer_ms = motion_durations(t, app.animation)[MOTION_IDX_DRAWER];
    let anim_p = app
        .settings_anim_at
        .map(|at| {
            settings_ease(anim_progress(
                at.elapsed().as_millis() as f32,
                drawer_ms,
            ))
        })
        .unwrap_or(1.0);
    if anim_p < 1.0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(16));
    }
    let w = SETTINGS_DRAWER_WIDTH * anim_p;
    let screen = ctx.input(|i| i.viewport().monitor_size.unwrap_or(egui::Vec2::new(1920.0, 1080.0)));

    egui::Area::new(egui::Id::new("settings_drawer"))
        .fixed_pos(Pos2::new(screen.x - w, 0.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            // bg-elevated analog: gcal has no elevated token, so the drawer
            // uses `surface` (distinct from the canvas it floats over) and the
            // cards inside use `canvas`. The full-width stroke reads as the
            // border-l (top/bottom sit at the screen edges).
            egui::Frame::default()
                .fill(t.surface)
                .stroke(Stroke::new(1.0, t.border))
                .inner_margin(egui::Margin::same(0))
                .show(ui, |ui| {
                    ui.set_width(w);
                    ui.set_height(screen.y);
                    // header: title 18 semibold + X (SettingsDrawer.svelte:91-107)
                    ui.horizontal(|ui| {
                        ui.add_space(20.0);
                        ui.label(strong(set_tr(app, "settings"), 18.0, t.text));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(txt("✕", 13.0, t.text2))
                                            .frame(false)
                                            .corner_radius(16.0),
                                    )
                                    .on_hover_text(set_tr(app, "popover.close"))
                                    .clicked()
                                {
                                    app.settings_open = false;
                                }
                                ui.add_space(14.0);
                            },
                        );
                    });
                    ui.add_space(12.0);
                    settings_divider(ui, t);
                    // scrollable sections
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.add_space(4.0);
                            section_google(ui, app, t);
                            settings_divider(ui, t);
                            // 0.23.0: the network proxy sits right after the
                            // Google account — it is the route TO Google.
                            section_proxy(ui, app, t);
                            settings_divider(ui, t);
                            section_appearance(ui, app, t);
                            settings_divider(ui, t);
                            section_calendar(ui, app, t);
                            settings_divider(ui, t);
                            section_desktop(ui, app, t);
                            settings_divider(ui, t);
                            section_obsidian(ui, app, t);
                            settings_divider(ui, t);
                            section_conflicts(ui, app, t);
                            settings_divider(ui, t);
                            section_sync_issues(ui, app, t);
                            settings_divider(ui, t);
                            section_storage(ui, app, t);
                            settings_divider(ui, t);
                            section_backup(ui, app, t, ctx);
                            ui.add_space(16.0);
                        });
                });
        });
}

/// 0.24.0: the sync-log window — a top-right overlay panel INSIDE the main
/// frame (eframe's multi-window feature is not enabled, so this docks
/// instead of opening a native window; it steps left of the settings drawer
/// when that is open). "Recent" = the in-memory ring of timestamped sync
/// lines (newest at the bottom); "Issues" = the durable `sync_issues` rows
/// (account · kind · message · when, read-only). The ✕ close control
/// persists the setting back to OFF (row + field).
pub fn sync_log_panel(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    const W: f32 = 430.0;
    let screen = ctx.input(|i| {
        i.viewport()
            .monitor_size
            .unwrap_or(egui::Vec2::new(1920.0, 1080.0))
    });
    // Below the 68 px topbar; left of the drawer when it is open.
    let right_gap = if app.settings_open {
        SETTINGS_DRAWER_WIDTH + 16.0
    } else {
        16.0
    };
    egui::Area::new(egui::Id::new("sync_log_panel"))
        .fixed_pos(Pos2::new((screen.x - right_gap - W).max(8.0), 76.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::default()
                .fill(t.surface)
                .stroke(Stroke::new(1.0, t.border))
                .corner_radius(12.0)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(W);
                    // header: title + close (the close persists OFF)
                    ui.horizontal(|ui| {
                        ui.label(strong(set_tr(app, "synclog.title"), 13.0, t.text));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(txt("✕", 13.0, t.text2))
                                            .frame(false)
                                            .corner_radius(16.0),
                                    )
                                    .on_hover_text(set_tr(app, "popover.close"))
                                    .clicked()
                                {
                                    app.log_window = false;
                                    db_set(app, "log_window", "0");
                                }
                            },
                        );
                    });
                    settings_divider(ui, t);
                    // (a) Recent — scrollable monospace-ish list, newest last.
                    ui.label(txt(set_tr(app, "synclog.recent"), 11.5, t.text2));
                    ui.add_space(4.0);
                    if app.sync_log_lines.is_empty() {
                        ui.add(
                            egui::Label::new(txt(set_tr(app, "synclog.empty"), 11.0, t.muted))
                                .wrap(),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("sync_log_recent_scroll")
                            .max_height(220.0)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                for line in &app.sync_log_lines {
                                    ui.label(num(line.clone(), 10.5, t.text2));
                                }
                            });
                    }
                    settings_divider(ui, t);
                    // (b) Issues — the durable pull-failure rows (read-only):
                    // account · kind · message · when.
                    ui.label(txt(set_tr(app, "synclog.issues"), 11.5, t.text2));
                    ui.add_space(4.0);
                    if app.sync_issues.is_empty() {
                        ui.add(
                            egui::Label::new(txt(set_tr(app, "synclog.empty"), 11.0, t.muted))
                                .wrap(),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("sync_log_issues_scroll")
                            .max_height(160.0)
                            .show(ui, |ui| {
                                for issue in &app.sync_issues {
                                    let account = app
                                        .accounts
                                        .iter()
                                        .find(|a| a.id == issue.account_id)
                                        .map(|a| a.account_email.clone())
                                        .unwrap_or_else(|| issue.account_id.clone());
                                    let when = DateTime::parse_from_rfc3339(&issue.last_seen)
                                        .map(|d| {
                                            gcalendar_i18n::format_datetime(
                                                &app.locale,
                                                &d.with_timezone(&Utc),
                                                gcalendar_i18n::DateFormat::Short,
                                            )
                                        })
                                        .unwrap_or_else(|_| issue.last_seen.clone());
                                    ui.add(
                                        egui::Label::new(
                                            txt(
                                                format!(
                                                    "{account} · {} · {} · {when}",
                                                    issue.scope, issue.message
                                                ),
                                                10.5,
                                                t.text2,
                                            ),
                                        )
                                        .wrap(),
                                    );
                                }
                            });
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---- 0.20.0 appearance: exact per-tier motion durations ----

    #[test]
    fn anim_progress_scales_with_the_motion_tier() {
        for dark in [false, true] {
            let t = tokens(dark);
            assert_eq!(
                motion_durations(&t, crate::MotionMode::Full),
                [140, 180, 200, 240, 160, 160]
            );
            assert_eq!(
                motion_durations(&t, crate::MotionMode::Minimal),
                [90, 120, 120, 140, 100, 100]
            );
            assert_eq!(
                motion_durations(&t, crate::MotionMode::Off),
                [0, 0, 0, 0, 0, 0]
            );
            // P14: the OS-resolved reduced tier (the reference's
            // reduced-motion clamp table).
            assert_eq!(
                motion_durations(&t, crate::MotionMode::Reduced),
                [0, 110, 110, 120, 90, 90]
            );
        }
        // Off (0 ms) → instant completion regardless of elapsed time, even at 0 ms.
        assert_eq!(anim_progress(0.0, 0), 1.0);
        assert_eq!(undo_toast_ease_scaled(0.0, 0), 1.0);
        // Minimal uses exact durations, not a uniform 0.5× scale.
        assert_eq!(anim_progress(140.0, 140), 1.0);
        assert_eq!(anim_progress(120.0, 240), 0.5);
        assert_eq!(anim_progress(60.0, 240), 0.25);
        assert_eq!(undo_toast_ease_scaled(120.0, 120), 1.0);
        assert!(undo_toast_ease_scaled(90.0, 120) > undo_toast_ease_scaled(90.0, 180));
    }

    // ---- 0.21.0: Area-based modal framework pure helpers ----

    #[test]
    fn modal_fade_progress_follows_each_motion_tier() {
        for dark in [false, true] {
            let t = tokens(dark);
            let full = motion_durations(&t, crate::MotionMode::Full)[MOTION_IDX_MODAL];
            let minimal = motion_durations(&t, crate::MotionMode::Minimal)[MOTION_IDX_MODAL];
            let off = motion_durations(&t, crate::MotionMode::Off)[MOTION_IDX_MODAL];
            assert_eq!(full, 200);
            assert_eq!(minimal, 120);
            assert_eq!(off, 0);
            // Full: 0 ms → p=0, half duration → eased cubic 0.875, full → 1.0.
            assert_eq!(modal_eased_progress(0.0, full), 0.0);
            assert!((modal_eased_progress(100.0, full) - 0.875).abs() < 1e-6);
            assert!((modal_eased_progress(200.0, full) - 1.0).abs() < 1e-6);
            assert_eq!(modal_eased_progress(250.0, full), 1.0);
            // Minimal: 120 ms slot, half duration still eased to 0.875.
            assert!((modal_eased_progress(60.0, minimal) - 0.875).abs() < 1e-6);
            // Off: instant completion at any elapsed time.
            assert_eq!(modal_eased_progress(0.0, off), 1.0);
            assert_eq!(modal_eased_progress(999.0, off), 1.0);
        }
    }

    #[test]
    fn modal_backdrop_click_is_gated_by_close_on_outside() {
        assert!(!modal_backdrop_clicked(false, true));
        assert!(!modal_backdrop_clicked(false, false));
        assert!(modal_backdrop_clicked(true, true));
        assert!(!modal_backdrop_clicked(true, false));
    }

    #[test]
    fn modal_frame_and_scrim_fade_premultiplied() {
        for dark in [false, true] {
            let t = tokens(dark);
            let frame = gm3_frame(&t);
            assert_eq!(frame.fill, t.surface);
            assert_eq!(frame.stroke.color, t.border);
            assert_eq!(frame.stroke.width, 1.0);
            // 0.25.0 (P8): 16 px radius + the shadow_lg layer.
            assert_eq!(frame.corner_radius, egui::CornerRadius::same(16));
            assert_eq!(frame.inner_margin, egui::Margin::same(8));
            assert_eq!(frame.shadow.color, t.shadow_lg);
            assert_eq!(frame.shadow.offset, [0, 4]);
            assert_eq!(frame.shadow.blur, 12);
            assert_eq!(frame.shadow.spread, 0);

            // p = 1: exact GM3 frame/scrim (backdrop == Tokens::scrim).
            assert_eq!(modal_frame(&t, 1.0), frame);
            assert_eq!(modal_scrim(&t, 1.0), t.scrim);

            // p = 0: fully transparent frame + scrim.
            let zero_frame = modal_frame(&t, 0.0);
            assert_eq!(zero_frame.fill, Color32::TRANSPARENT);
            assert_eq!(zero_frame.stroke.color, Color32::TRANSPARENT);
            assert_eq!(zero_frame.shadow.color, Color32::TRANSPARENT);
            assert_eq!(modal_scrim(&t, 0.0), Color32::TRANSPARENT);

            // p = 0.5: every channel scales (premultiplied fade, not alpha-only).
            let scaled = |c: u8| (c as f32 * 0.5 + 0.5) as u8;
            let scrim = modal_scrim(&t, 0.5);
            assert_eq!(
                scrim.to_array(),
                t.scrim.to_array().map(scaled),
                "scrim fade must scale all four premultiplied channels"
            );
            assert_eq!(scrim.a(), scaled(t.scrim.a()));
            let half_frame = modal_frame(&t, 0.5);
            assert_eq!(half_frame.fill, t.surface.gamma_multiply(0.5));
            assert_eq!(half_frame.stroke.color, t.border.gamma_multiply(0.5));
            // 0.25.0 (P8): the frame's shadow layer is now shadow_lg.
            assert_eq!(half_frame.shadow.color, t.shadow_lg.gamma_multiply(0.5));

            // Premultiplied sanity: scrim alpha values match Tokens::scrim.
            assert_eq!(modal_scrim(&t, 1.0).a(), if dark { 148 } else { 92 });
        }
    }

    #[test]
    fn modal_chrome_close_label_exists_in_all_four_catalogs() {
        for loc in ["en", "ru", "uk", "de"] {
            let v = gcalendar_i18n::tr(loc, "popover.close")
                .unwrap_or_else(|| panic!("{loc}: popover.close missing"));
            assert!(!v.trim().is_empty(), "{loc}: popover.close empty");
            assert_ne!(v, "popover.close", "{loc}: fell back to raw key");
        }
    }

    // ---- 0.20.0 P4: task-rail checkmark draw-in reveal geometry ----

    #[test]
    fn checkmark_reveal_scales_monotonically_by_path_length() {
        let seg1 = [TASK_CHECK_START, TASK_CHECK_KNEE];
        let seg2 = [TASK_CHECK_KNEE, TASK_CHECK_END];
        let seg1_len = (TASK_CHECK_KNEE - TASK_CHECK_START).length();
        let seg2_len = (TASK_CHECK_END - TASK_CHECK_KNEE).length();
        let total = seg1_len + seg2_len;
        let len_of = |segs: &[[Vec2; 2]]| -> f32 {
            segs.iter().map(|s| (s[1] - s[0]).length()).sum()
        };

        // p = 0 → nothing revealed.
        assert!(checkmark_reveal(0.0).is_empty());

        // p = 1 → full two-segment check with exact endpoints.
        let full = checkmark_reveal(1.0);
        assert_eq!(full.len(), 2);
        assert_eq!(full[0], seg1);
        assert_eq!(full[1], seg2);

        // p = 0.5 → first segment complete, second split proportionally.
        let half = checkmark_reveal(0.5);
        assert_eq!(half.len(), 2);
        assert_eq!(half[0], seg1);
        assert_eq!(half[1][0], TASK_CHECK_KNEE);
        let frac2 = (0.5 * total - seg1_len) / seg2_len;
        let expected_end = TASK_CHECK_KNEE + (TASK_CHECK_END - TASK_CHECK_KNEE) * frac2;
        assert!((half[1][1] - expected_end).length() < 1e-6);
        assert!((len_of(&half) - 0.5 * total).abs() < 1e-5);

        // Revealed length is monotonic across progress.
        let mut prev = 0.0;
        for p in [0.0_f32, 0.1, 0.25, 0.5, 0.75, 1.0] {
            let len = len_of(&checkmark_reveal(p));
            assert!(len >= prev - 1e-6, "reveal length dropped at p={p}");
            prev = len;
        }
        assert!((prev - total).abs() < 1e-5);

        // Animation temp-data ids are keyed by task id.
        assert_ne!(
            task_checkbox_anim_id("task-a"),
            task_checkbox_anim_id("task-b")
        );
    }

    // ---- task D35: the per-event reminder editor's 5-row cap ----

    #[test]
    fn d35_event_reminder_cap_allows_up_to_five_rows() {
        let rows = vec![ReminderDraft::default(); 5];
        let saved = plan_event_reminders_save(&rows).expect("5 rows is within the cap");
        assert_eq!(saved.len(), 5);
        assert_eq!(
            saved[0].method,
            gcalendar_core::models::ReminderMethod::Popup
        );
        assert_eq!(saved[0].amount, 15);
        assert_eq!(saved[0].unit, gcalendar_core::models::ReminderUnit::Minute);
    }

    #[test]
    fn d35_event_reminder_cap_rejects_more_than_five() {
        let rows = vec![ReminderDraft::default(); 6];
        let err = plan_event_reminders_save(&rows).expect_err("6 rows exceed the cap");
        assert_eq!(err, "validation.reminders_max");
        assert_eq!(EVENT_REMINDER_MAX, 5);
    }

    #[test]
    fn d35_event_reminder_cap_empty_rows_clear_reminders() {
        // Removing every row is a valid save: the event switches to "no
        // reminders" (useDefault=false + empty overrides on the wire).
        let saved = plan_event_reminders_save(&[]).expect("0 rows is valid");
        assert!(saved.is_empty());
    }

    // ---- calendar-defaults reminder editor: per-list 5-row cap ----
    // The Google API accepts at most 5 overrides per calendar; the modal
    // caps each section (timed, all-day) at [`EVENT_REMINDER_MAX`], reusing
    // D35's bound and the existing `validation.reminders_max` key.

    #[test]
    fn calendar_defaults_reminder_cap_allows_up_to_five_rows() {
        let rows = vec![ReminderDraft::default(); EVENT_REMINDER_MAX];
        check_reminders_cap(&rows).expect("5 rows is within the cap");
    }

    #[test]
    fn calendar_defaults_reminder_cap_rejects_more_than_five() {
        let rows = vec![ReminderDraft::default(); EVENT_REMINDER_MAX + 1];
        let err = check_reminders_cap(&rows).expect_err("6 rows exceed the cap");
        assert_eq!(err, "validation.reminders_max");
        assert_eq!(EVENT_REMINDER_MAX, 5);
    }

    #[test]
    fn calendar_defaults_reminder_cap_empty_rows_pass() {
        // Removing every row is a valid save: the calendar simply keeps no
        // defaults (new events fall back to their own reminders).
        check_reminders_cap(&[]).expect("0 rows is valid");
    }

    // ---- task: quick-add popover custom reminders ----
    // The rows edited in the calendar-settings section persist into
    // `draft.calendar_settings.reminders_custom` (live-synced to the grid
    // preview) and flow into the created event's `Event.reminders` through
    // `plan_quickadd_reminders_save` — pure, unit-tested here.

    #[test]
    fn quickadd_reminders_round_trip_preserves_rows() {
        let custom = vec![
            Reminder {
                method: gcalendar_core::models::ReminderMethod::Email,
                amount: 10,
                unit: ReminderUnit::Minute,
            },
            Reminder {
                method: gcalendar_core::models::ReminderMethod::Popup,
                amount: 2,
                unit: ReminderUnit::Day,
            },
        ];
        let cs = QuickAddCalendarSettingsDraft {
            reminders_use_default: false,
            reminders_custom: custom.clone(),
            ..Default::default()
        };
        let saved = plan_quickadd_reminders_save(&cs).expect("rows within the cap");
        assert_eq!(saved, custom);
    }

    #[test]
    fn quickadd_reminders_cap_rejects_sixth_row() {
        let custom = vec![
            Reminder {
                method: gcalendar_core::models::ReminderMethod::Popup,
                amount: 15,
                unit: ReminderUnit::Minute,
            };
            EVENT_REMINDER_MAX + 1
        ];
        let cs = QuickAddCalendarSettingsDraft {
            reminders_use_default: false,
            reminders_custom: custom,
            ..Default::default()
        };
        let err = plan_quickadd_reminders_save(&cs).expect_err("6 rows exceed the cap");
        assert_eq!(err, "validation.reminders_max");
        assert_eq!(EVENT_REMINDER_MAX, 5);
    }

    #[test]
    fn quickadd_reminders_use_default_stages_no_overrides() {
        // Checking "use calendar default" must stage an empty override list
        // (the calendar defaults apply) — custom rows stay untouched in the
        // draft but never reach the wire.
        let custom = vec![Reminder {
            method: gcalendar_core::models::ReminderMethod::Email,
            amount: 30,
            unit: ReminderUnit::Hour,
        }];
        let cs = QuickAddCalendarSettingsDraft {
            reminders_use_default: true,
            reminders_custom: custom,
            ..Default::default()
        };
        let saved = plan_quickadd_reminders_save(&cs).expect("use-default mode is valid");
        assert!(saved.is_empty());
    }

    #[test]
    fn quickadd_reminders_empty_custom_list_is_valid() {
        // Unchecking "use default" with no rows means "no reminders"
        // (empty overrides on the wire) — the event keeps no reminders.
        let cs = QuickAddCalendarSettingsDraft {
            reminders_use_default: false,
            reminders_custom: vec![],
            ..Default::default()
        };
        let saved = plan_quickadd_reminders_save(&cs).expect("0 rows is valid");
        assert!(saved.is_empty());
    }

    // ---- task D11: the tasks-rail / detail-panel collapse rule ----
    // The detail panel (selection-transient) yields to the persistent tasks
    // rail whenever the open edge panels would squeeze the central grid below
    // CENTRAL_MIN_WIDTH_PX. Thresholds: sidebar(224) + detail(392) + rail(264)
    // = 880 → yields below 880 + 240 = 1120; sidebar closed → 656 → below 896.

    #[test]
    fn detail_never_yields_when_the_rail_is_closed() {
        // No rail → the detail panel keeps its space at any width.
        assert!(!detail_yields_to_tasks_rail(false, true, 900.0));
        assert!(!detail_yields_to_tasks_rail(false, false, 300.0));
        assert!(!detail_yields_to_tasks_rail(false, true, 10_000.0));
    }

    #[test]
    fn detail_yields_when_the_rail_squeezes_the_central_floor() {
        // Sidebar open: edges = 224 + 392 + 264 = 880; the floor is 240, so the
        // detail yields below 1120. At the 900px minimum the central area would
        // be a 20px sliver → the detail gives up its space.
        assert!(detail_yields_to_tasks_rail(true, true, 900.0));
        assert!(detail_yields_to_tasks_rail(true, true, 1119.9));
        assert!(!detail_yields_to_tasks_rail(true, true, 1120.0)); // exactly at the floor
        assert!(!detail_yields_to_tasks_rail(true, true, 1200.0));
    }

    #[test]
    fn detail_kept_when_sidebar_closed_at_the_min_window() {
        // Sidebar closed: edges = 392 + 264 = 656; the floor is reached at 896,
        // so the 900px minimum window (244px central) keeps the detail panel.
        assert!(!detail_yields_to_tasks_rail(true, false, 900.0));
        assert!(detail_yields_to_tasks_rail(true, false, 895.9));
        assert!(!detail_yields_to_tasks_rail(true, false, 896.0));
    }

    // The grid's y↔minute mapping and column hit-testing (the drag-to-create
    // geometry). The snapping math itself is unit-tested in gcalendar-core
    // (`grid::snap_drag_minutes`); the egui wiring is checked by hand.

    #[test]
    fn grid_min_at_maps_the_window_edges() {
        // y == grid top → `start_min`; one hour down (HOUR_PX) → +60 min
        assert_eq!(grid_min_at(100.0, 360.0, 100.0, HOUR_PX), 360.0);
        assert_eq!(grid_min_at(100.0, 360.0, 100.0 + HOUR_PX, HOUR_PX), 420.0);
        // clamped both ways: above the grid and far below it. The upper clamp
        // moved with the full-day window (task D6/N29): 23:00 → 24:00.
        assert_eq!(grid_min_at(100.0, 360.0, -50.0, HOUR_PX), 360.0);
        assert_eq!(grid_min_at(100.0, 360.0, 10_000.0, HOUR_PX), 1440.0);
        // a 15-minute slot is a quarter of an hour row
        assert_eq!(
            grid_min_at(100.0, 360.0, 100.0 + HOUR_PX / 4.0, HOUR_PX),
            375.0
        );
    }

    // ---- full 24 h grid geometry (task D6/N29): the pure helpers behind
    // the scroll-to-now and the now-line ----

    #[test]
    fn grid_min_at_covers_the_full_day_window() {
        // hour-row index math at the new 00:00–24:00 window edges
        assert_eq!(grid_min_at(0.0, 0.0, -10.0, HOUR_PX), 0.0); // above 00:00 → midnight
        assert_eq!(grid_min_at(0.0, 0.0, 0.0, HOUR_PX), 0.0);
        assert_eq!(grid_min_at(0.0, 0.0, HOUR_PX, HOUR_PX), 60.0); // one hour row down
        assert_eq!(grid_min_at(0.0, 0.0, 10_000.0, HOUR_PX), 1440.0); // below 24:00
        assert_eq!(grid_min_at(0.0, 0.0, 23.0 * HOUR_PX, HOUR_PX), 1380.0); // 23:00 row
    }

    /// 0.25.0 (P1): the density-driven hour height — 60 px comfortable /
    /// 44 px compact — and the minute math is density-independent (one hour
    /// row down is +60 min at either height).
    #[test]
    fn hour_px_is_density_driven() {
        assert_eq!(hour_px(false), HOUR_PX);
        assert_eq!(hour_px(true), 44.0);
        assert_eq!(grid_min_at(0.0, 0.0, hour_px(true), hour_px(true)), 60.0);
        assert_eq!(grid_min_at(0.0, 0.0, 23.0 * hour_px(true), hour_px(true)), 1380.0);
    }

    #[test]
    fn now_line_y_spans_the_24h_window() {
        assert_eq!(now_line_y(0.0, HOUR_PX), 0.0);
        assert_eq!(now_line_y(720.0, HOUR_PX), 12.0 * HOUR_PX); // noon = mid-grid
        assert_eq!(now_line_y(1440.0, HOUR_PX), 24.0 * HOUR_PX); // 24:00 = grid bottom
        // clamped both ways
        assert_eq!(now_line_y(-30.0, HOUR_PX), 0.0);
        assert_eq!(now_line_y(1500.0, HOUR_PX), 24.0 * HOUR_PX);
        // 14:37 → 14 h 37 m down the grid
        let y = now_line_y(14.0 * 60.0 + 37.0, HOUR_PX);
        assert!((y - (14.0 + 37.0 / 60.0) * HOUR_PX).abs() < 1e-3);
    }

    #[test]
    fn now_line_screen_y_adds_the_grid_top() {
        // the grid top already carries the scroll offset (allocated rect)
        assert_eq!(
            now_line_screen_y(100.0, 735.0, HOUR_PX),
            100.0 + now_line_y(735.0, HOUR_PX)
        );
        // a scrolled-past grid top can be negative; the line follows it
        assert_eq!(now_line_screen_y(-40.0, 60.0, HOUR_PX), -40.0 + HOUR_PX);
    }

    #[test]
    fn scroll_target_px_puts_now_minus_2h_at_the_top() {
        // 0.30.0 (P22): expressed in GRID_HEADER_H (the 20 → 36 bump moved
        // every number below with it — keep the const, not a literal).
        let h = GRID_HEADER_H;
        // viewport 500 px → content = h + 0 + 24×60 + 6, max 982 (h = 36)
        let vp = 500.0;
        // 12:00 → 10:00 at the top: header h + 10 h × 60 (≤ max)
        assert_eq!(scroll_target_px(12.0 * 60.0, 0.0, vp, HOUR_PX), h + 600.0);
        // the all-day strip shifts the target by its row height (now 24px)
        assert_eq!(
            scroll_target_px(12.0 * 60.0, ALL_DAY_H, vp, HOUR_PX),
            h + 600.0 + ALL_DAY_H
        );
        // 14:37 → desired h + 757 px ≤ max → unclamped
        let want = (h + 757.0 / 60.0 * HOUR_PX).min((h + 1440.0 + GRID_PAD_H - vp).max(0.0));
        assert!((scroll_target_px(14.0 * 60.0 + 37.0, 0.0, vp, HOUR_PX) - want).abs() < 1e-3);
        // before 02:00 → now − 2 h is above midnight → top of the grid
        assert_eq!(scroll_target_px(60.0, 0.0, vp, HOUR_PX), 0.0);
        // late at night the target sits at the bottom clamp
        assert_eq!(
            scroll_target_px(23.0 * 60.0 + 59.0, 0.0, vp, HOUR_PX),
            h + 1440.0 + GRID_PAD_H - vp
        );
        // a viewport taller than the content never scrolls
        assert_eq!(scroll_target_px(14.0 * 60.0 + 37.0, 0.0, 1600.0, HOUR_PX), 0.0);
        // 0.25.0 (P1): compact density shrinks the content — h + 24×44 + 6
        // (max at the same viewport); 12:00 → h + 10 h × 44 (≤ max →
        // unclamped; the row height really did shrink).
        assert_eq!(
            scroll_target_px(12.0 * 60.0, 0.0, vp, hour_px(true)),
            h + 10.0 * 44.0
        );
    }

    #[test]
    fn grid_day_at_clamps_to_the_columns() {
        // 52 px gutter, 7 columns of 100 px each
        assert_eq!(grid_day_at(0.0, 52.0, 100.0, 7, 52.0), 0);
        assert_eq!(grid_day_at(0.0, 52.0, 100.0, 7, 351.0), 2); // (351-52)/100 = 2.99
        assert_eq!(grid_day_at(0.0, 52.0, 100.0, 7, 152.0), 1);
        // left of the gutter / right of the last column clamp to the edges
        assert_eq!(grid_day_at(0.0, 52.0, 100.0, 7, -100.0), 0);
        assert_eq!(grid_day_at(0.0, 52.0, 100.0, 7, 10_000.0), 6);
        // a single-column (day view) grid always maps to column 0
        assert_eq!(grid_day_at(0.0, 52.0, 400.0, 1, 999.0), 0);
    }

    // ---- recurrence builder (task B6): the composer + the draft ----

    use gcalendar_core::recurrence::parse_rrule as prule;

    #[test]
    fn describe_recurrence_en_task_examples() {
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=WEEKLY;BYDAY=FR"), 0, 0),
            "weekly on Fri"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=WEEKLY;BYDAY=MO,WE;UNTIL=20261212T235959Z"), 0, 0),
            "weekly on Mon and Wed until 12 Dec 2026"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=DAILY"), 3, 2),
            "daily · 3 exceptions · 2 added dates"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=MONTHLY;BYMONTHDAY=15"), 0, 0),
            "monthly on day 15"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=DAILY;INTERVAL=2"), 0, 0),
            "every 2 days"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=5"), 0, 0),
            "every 2 weeks on Mon and Wed × 5"
        );
        // task D31: yearly + monthly Nth weekday
        assert_eq!(describe_recurrence("en", &prule("FREQ=YEARLY"), 0, 0), "yearly");
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=YEARLY;INTERVAL=2"), 0, 0),
            "every 2 years"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=MONTHLY;BYDAY=2FR"), 0, 0),
            "monthly on the 2nd Fri"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=MONTHLY;BYDAY=-1SU;COUNT=4"), 0, 0),
            "monthly on the last Sun × 4"
        );
    }

    #[test]
    fn describe_recurrence_ru_uk_de() {
        let p = prule("FREQ=WEEKLY;BYDAY=FR");
        assert_eq!(describe_recurrence("ru", &p, 0, 0), "еженедельно, по пт");
        assert_eq!(describe_recurrence("uk", &p, 0, 0), "щотижня, по пт");
        assert_eq!(describe_recurrence("de", &p, 0, 0), "wöchentlich, Fr");
        let m = prule("FREQ=MONTHLY;BYMONTHDAY=15");
        assert_eq!(describe_recurrence("de", &m, 0, 0), "monatlich am 15.");
        assert_eq!(describe_recurrence("ru", &m, 0, 0), "ежемесячно 15-го числа");
        assert_eq!(describe_recurrence("uk", &m, 0, 0), "щомісяця 15-го числа");
        let w = prule("FREQ=WEEKLY;BYDAY=MO,WE;UNTIL=20261212T235959Z");
        assert_eq!(
            describe_recurrence("de", &w, 0, 0),
            "wöchentlich, Mo und Mi bis 12. Dezember 2026"
        );
        assert_eq!(
            describe_recurrence("ru", &prule("FREQ=DAILY;INTERVAL=3"), 0, 0),
            "каждые 3 дн."
        );
        // task D31: yearly + monthly Nth weekday in all four locales
        assert_eq!(describe_recurrence("de", &prule("FREQ=YEARLY"), 0, 0), "jährlich");
        assert_eq!(describe_recurrence("ru", &prule("FREQ=YEARLY"), 0, 0), "ежегодно");
        assert_eq!(describe_recurrence("uk", &prule("FREQ=YEARLY"), 0, 0), "щорічно");
        assert_eq!(
            describe_recurrence("de", &prule("FREQ=MONTHLY;BYDAY=2FR"), 0, 0),
            "monatlich am 2. Fr"
        );
        assert_eq!(
            describe_recurrence("ru", &prule("FREQ=MONTHLY;BYDAY=2FR"), 0, 0),
            "ежемесячно: 2-й пт"
        );
        assert_eq!(
            describe_recurrence("uk", &prule("FREQ=MONTHLY;BYDAY=-1SU"), 0, 0),
            "щомісяця: останній вс"
        );
        // the exception/added templates carry no plural machinery (same
        // convention as ics.import_ok) — count 1 keeps the plural form
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=DAILY"), 1, 1),
            "daily · 1 exceptions · 1 added dates"
        );
    }

    #[test]
    fn describe_recurrence_empty_and_verbatim_extras() {
        // empty rule → nothing (the caller shows nothing)
        assert_eq!(describe_recurrence("en", &prule(""), 0, 0), "");
        assert_eq!(describe_recurrence("en", &prule("   "), 0, 0), "");
        // unknown tokens ride along verbatim — never silently dropped
        let p = prule("FREQ=WEEKLY;WKST=SU");
        assert!(p.has_unsupported());
        assert_eq!(describe_recurrence("en", &p, 0, 0), "weekly · WKST=SU");
        // task D31: YEARLY is a builder frequency now; a genuinely
        // unsupported token still rides along verbatim
        assert_eq!(describe_recurrence("en", &prule("FREQ=YEARLY"), 0, 0), "yearly");
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=MONTHLY;BYSETPOS=1"), 0, 0),
            "monthly · BYSETPOS=1"
        );
        assert_eq!(
            describe_recurrence("en", &prule("FREQ=MONTHLY;BYDAY=5MO"), 0, 0),
            "monthly · BYDAY=5MO"
        );
        // a monthly ordinal is the Nth-weekday phrase, not an extra
        let nth = prule("FREQ=MONTHLY;BYDAY=1MO");
        assert!(!nth.has_unsupported());
        assert_eq!(describe_recurrence("en", &nth, 0, 0), "monthly on the 1st Mon");
    }

    #[test]
    fn draft_to_rrule_builds_and_protects() {
        // weekly + Fri → the nlp-compatible canonical form
        let mut d = RecurrenceDraft::default();
        d.freq = RecurrenceFreq::Weekly;
        d.byday[4] = true;
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=WEEKLY;BYDAY=FR"));
        // invalid mid-typing values write nothing (the rule survives)
        d.until = "12/12/26".to_string();
        assert_eq!(d.to_rrule(), None);
        d.until = "2026-12-12".to_string();
        assert_eq!(
            d.to_rrule().as_deref(),
            Some("FREQ=WEEKLY;BYDAY=FR;UNTIL=20261212T235959Z")
        );
        // empty fields clear their part; count appends
        d.until = String::new();
        d.count = "5".to_string();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=WEEKLY;BYDAY=FR;COUNT=5"));
        // a nonsensical count protects the rule (clear it by deleting the
        // field, which writes the rule without COUNT)
        d.count = "0".to_string();
        assert_eq!(d.to_rrule(), None);
        d.count = String::new();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=WEEKLY;BYDAY=FR"));
        // monthly day-of-month
        d.freq = RecurrenceFreq::Monthly;
        d.byday = [false; 7];
        d.bymonthday = "3".to_string();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=MONTHLY;BYMONTHDAY=3"));
        d.bymonthday = "99".to_string();
        assert_eq!(d.to_rrule(), None);
        // task D31: yearly preset and the monthly Nth-weekday mode
        d.bymonthday = String::new();
        d.freq = RecurrenceFreq::Yearly;
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=YEARLY"));
        d.freq = RecurrenceFreq::Monthly;
        d.monthly_mode = MonthlyMode::NthWeekday;
        d.nth = 2;
        d.nth_weekday = 5;
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=MONTHLY;BYDAY=2FR"));
        d.nth = -1;
        d.nth_weekday = 7;
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=MONTHLY;BYDAY=-1SU"));
        // a leftover day-of-month text is ignored in Nth mode, and a
        // leftover ordinal is ignored back in day-of-month mode
        d.bymonthday = "15".to_string();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=MONTHLY;BYDAY=-1SU"));
        d.bymonthday = String::new();
        d.monthly_mode = MonthlyMode::DayOfMonth;
        d.bymonthday = "15".to_string();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=MONTHLY;BYMONTHDAY=15"));
    }

    #[test]
    fn preset_dropdown_each_entry_builds_its_rrule() {
        // task D31: preset → canonical RRULE string, pinned per entry
        let build = |cfg: &RecurrenceConfig| {
            let mut d = RecurrenceDraft::default();
            d.apply_config(cfg);
            d.to_rrule()
        };
        assert_eq!(build(&PRESET_DAILY).as_deref(), Some("FREQ=DAILY"));
        assert_eq!(build(&PRESET_WEEKLY).as_deref(), Some("FREQ=WEEKLY"));
        assert_eq!(
            build(&preset_monthly_nth(1, 5)).as_deref(),
            Some("FREQ=MONTHLY;BYDAY=1FR")
        );
        assert_eq!(build(&PRESET_YEARLY).as_deref(), Some("FREQ=YEARLY"));
        assert_eq!(
            build(&preset_weekdays()).as_deref(),
            Some("FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR")
        );
        // the dropdown shows Custom for shapes outside the presets, None
        // for an empty rule, and recognises each preset round-trip
        assert_eq!(RecurrencePreset::of_parts(&prule("")), RecurrencePreset::None);
        assert_eq!(
            RecurrencePreset::of_parts(&prule("FREQ=WEEKLY;WKST=SU")),
            RecurrencePreset::Custom
        );
        assert_eq!(
            RecurrencePreset::of_parts(&prule("FREQ=MONTHLY;BYMONTHDAY=15")),
            RecurrencePreset::Custom
        );
        // 0.4.3: every-2-weeks and monthly-on-day-1 are recognised presets
        assert_eq!(
            RecurrencePreset::of_parts(&prule("FREQ=WEEKLY;INTERVAL=2")),
            RecurrencePreset::Every2Weeks
        );
        assert_eq!(
            RecurrencePreset::of_parts(&prule("FREQ=MONTHLY;BYMONTHDAY=1")),
            RecurrencePreset::MonthlyDay1
        );
        for (cfg, want) in [
            (PRESET_DAILY, RecurrencePreset::Daily),
            (PRESET_WEEKLY, RecurrencePreset::Weekly),
            (
                RecurrenceConfig {
                    interval: 2,
                    ..PRESET_WEEKLY
                },
                RecurrencePreset::Every2Weeks,
            ),
            (preset_monthly_day(1), RecurrencePreset::MonthlyDay1),
            (preset_monthly_nth(1, 5), RecurrencePreset::MonthlyNth),
            (PRESET_YEARLY, RecurrencePreset::Yearly),
            (preset_weekdays(), RecurrencePreset::Weekdays),
        ] {
            let rule = rrule_from_builder(cfg);
            assert_eq!(RecurrencePreset::of_parts(&prule(&rule)), want, "{rule}");
        }
        // Ends: switching clears the other field; After N / On date emit
        let mut d = RecurrenceDraft::default();
        d.freq = RecurrenceFreq::Daily;
        d.ends = EndsMode::AfterN;
        d.count = "5".to_string();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=DAILY;COUNT=5"));
        d.ends = EndsMode::OnDate;
        d.count.clear();
        d.until = "2026-12-31".to_string();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=DAILY;UNTIL=20261231T235959Z"));
        d.ends = EndsMode::Never;
        d.until.clear();
        assert_eq!(d.to_rrule().as_deref(), Some("FREQ=DAILY"));
    }

    #[test]
    fn quickadd_preset_phrase_round_trips_to_its_rrule() {
        // 0.4.3 review round 1: selecting a preset fills the phrase field
        // with `phrase_for`; that phrase parses to the same canonical rule
        // the preset builds. None/Custom clear the phrase.
        let now = chrono::Utc::now();
        for (cfg, preset) in [
            (PRESET_DAILY, RecurrencePreset::Daily),
            (PRESET_WEEKLY, RecurrencePreset::Weekly),
            (
                RecurrenceConfig {
                    interval: 2,
                    ..PRESET_WEEKLY
                },
                RecurrencePreset::Every2Weeks,
            ),
            (preset_monthly_day(1), RecurrencePreset::MonthlyDay1),
            (preset_monthly_nth(1, 1), RecurrencePreset::MonthlyNth),
            (PRESET_YEARLY, RecurrencePreset::Yearly),
            (preset_weekdays(), RecurrencePreset::Weekdays),
        ] {
            let phrase = preset.phrase_for().expect("preset has a phrase");
            let parsed = gcalendar_core::recur_nlp::parse_recurrence_phrase(phrase, "en", now)
                .unwrap_or_else(|| panic!("phrase {phrase:?} must parse"));
            assert_eq!(parsed.rrule, rrule_from_builder(cfg), "{phrase}");
        }
        assert_eq!(RecurrencePreset::None.phrase_for(), None);
        assert_eq!(RecurrencePreset::Custom.phrase_for(), None);
    }

    #[test]
    fn draft_sync_from_round_trips_canonical_rules() {
        // sync_from(parse(s)) then to_rrule reproduces the canonical form
        for s in [
            "FREQ=DAILY",
            "FREQ=WEEKLY",
            "FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR",
            "FREQ=MONTHLY;BYMONTHDAY=15",
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO,WE;COUNT=5;UNTIL=20270101T235959Z",
            "FREQ=MONTHLY;INTERVAL=3;BYMONTHDAY=-1",
            "FREQ=YEARLY",
            "FREQ=MONTHLY;BYDAY=2FR",
            "FREQ=MONTHLY;BYDAY=-1SU",
            "FREQ=YEARLY;INTERVAL=2;COUNT=3",
            // task D31: the Every-N spinner goes to 99 like the reference
            // builder - an external INTERVAL above the old 4 survives
            "FREQ=MONTHLY;INTERVAL=10;BYMONTHDAY=15",
        ] {
            let mut d = RecurrenceDraft::default();
            let p = prule(s);
            assert!(!p.has_unsupported(), "{s}");
            d.sync_from(s, &p);
            assert_eq!(d.source, s);
            assert_eq!(d.to_rrule().as_deref(), Some(s), "{s}");
        }
        // a monthly Nth rule syncs into Nth mode, a day rule into day mode
        let mut d = RecurrenceDraft::default();
        d.sync_from("FREQ=MONTHLY;BYDAY=-1SU", &prule("FREQ=MONTHLY;BYDAY=-1SU"));
        assert_eq!(d.monthly_mode, MonthlyMode::NthWeekday);
        assert_eq!((d.nth, d.nth_weekday), (-1, 7));
        // any monthly Nth-weekday shape reads as the MonthlyNth preset
        assert_eq!(d.preset, RecurrencePreset::MonthlyNth);
        d.sync_from("FREQ=DAILY;COUNT=5", &prule("FREQ=DAILY;COUNT=5"));
        assert_eq!(d.ends, EndsMode::AfterN);
        assert_eq!(d.monthly_mode, MonthlyMode::DayOfMonth);
    }

    #[test]
    fn parse_builder_date_accepts_both_forms() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 12).unwrap();
        assert_eq!(parse_builder_date("2026-12-12"), Some(d));
        assert_eq!(parse_builder_date("20261212"), Some(d));
        assert_eq!(parse_builder_date(" 2026-12-12 "), Some(d));
        assert_eq!(parse_builder_date("12.12.2026"), None);
        assert_eq!(parse_builder_date("12.12.2026"), None);
        assert_eq!(parse_builder_date(""), None);
        assert_eq!(parse_builder_date("2026-13-01"), None);
    }

    // ---- task D4: topbar (68 px) pure helpers ----

    #[test]
    fn view_hint_maps_each_mode_to_its_shortcut() {
        assert_eq!(view_hint(ViewMode::Day), "D");
        assert_eq!(view_hint(ViewMode::Week), "W");
        assert_eq!(view_hint(ViewMode::Month), "M");
        assert_eq!(view_hint(ViewMode::Agenda), "A");
        assert_eq!(view_trigger_label(ViewMode::Week, "en"), "Week (W)");
    }

    #[test]
    fn header_title_text_falls_back_to_i18n_when_setting_empty() {
        assert_eq!(header_title_text("", "en"), "gcalendar");
        assert_eq!(header_title_text("   ", "en"), "gcalendar");
        assert_eq!(header_title_text("  My Cal  ", "en"), "My Cal");
        assert_eq!(
            header_title_text("", "ru"),
            gcalendar_i18n::tr("ru", "app.title").unwrap()
        );
    }

    #[test]
    fn normalize_header_title_trims_and_caps_at_32_chars() {
        assert_eq!(normalize_header_title("  Team Calendar  "), "Team Calendar");
        let long = "x".repeat(40);
        let capped = normalize_header_title(&long);
        assert_eq!(capped.chars().count(), 32);
        assert_eq!(capped, "x".repeat(32));
        assert_eq!(normalize_header_title("   "), "");
    }

    #[test]
    fn sync_button_label_formats_pending_count() {
        assert_eq!(sync_button_label(true, 0), "⟳");
        assert_eq!(sync_button_label(true, 7), "⟳");
        assert_eq!(sync_button_label(false, 3), "⟳ 3");
        assert_eq!(sync_button_label(false, 0), "✓");
        assert_eq!(sync_visual(false, 0), SyncVisual::Idle);
        assert_eq!(sync_visual(false, 2), SyncVisual::Pending);
        assert_eq!(sync_visual(true, 2), SyncVisual::Busy);
    }

    #[test]
    fn month_cell_first_of_month_label_uses_month_name() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 1).unwrap();
        assert_eq!(agenda_badge_text("en", d), "1 Dec");
        assert_eq!(agenda_badge_text("ru", d), "1 декабря");
        assert_eq!(agenda_badge_text("uk", d), "1 грудня");
        assert_eq!(agenda_badge_text("de", d), "1 Dezember");
        let d2 = NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        assert_eq!(agenda_badge_text("en", d2), "2");
    }
}

// ---- task D2: event-card rendering model (soft/solid + badges) pure helpers ----
#[cfg(test)]
mod card_tests {
    use super::*;
    use gcalendar_core::models::{Attendee, Visibility};
    use gcalendar_core::policy::ConflictRecord;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    fn card_ev(summary: &str) -> Event {
        Event {
            id: "e1".into(),
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            external_id: None,
            source_key: None,
            summary: summary.into(),
            description: None,
            location: None,
            start: dt(2026, 12, 18, 9, 0),
            end: dt(2026, 12, 18, 10, 0),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: None,
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: EventStatus::Confirmed,
            visibility: Visibility::Default,
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    fn attendee(email: &str, response: Option<&str>) -> Attendee {
        Attendee {
            email: email.into(),
            display_name: None,
            response_status: response.map(str::to_string),
            optional: false,
        }
    }

    fn conflict(entity: &str) -> ConflictRecord {
        let now = dt(2026, 12, 18, 10, 0);
        ConflictRecord {
            id: "c1".into(),
            account_id: "acc".into(),
            entity: entity.into(),
            reason: "both".into(),
            local_json: "{}".into(),
            remote_json: "{}".into(),
            created_at: now,
            expires_at: now + chrono::Duration::days(30),
        }
    }

    #[test]
    fn card_style_is_soft_by_default_and_solid_when_all_day_or_live() {
        assert_eq!(card_style(false, false), CardStyle::Soft);
        assert_eq!(card_style(true, false), CardStyle::Solid);
        assert_eq!(card_style(false, true), CardStyle::Solid);
        assert_eq!(card_style(true, true), CardStyle::Solid);
    }

    #[test]
    fn card_badges_live_is_half_open_and_soon_is_strictly_under_15_min() {
        let now = dt(2026, 12, 18, 10, 0);
        let sec = |n: i64| chrono::Duration::seconds(n);
        // now inside [start, end) -> live, never soon
        assert_eq!(
            card_badges(now - sec(3600), now + sec(3600), now),
            (true, false)
        );
        // now == start: live starts (inclusive), soon is false (0 is not > 0)
        assert_eq!(
            card_badges(now, now + sec(600), now),
            (true, false)
        );
        // now == end: live ends (exclusive), not soon either
        assert_eq!(
            card_badges(now - sec(600), now, now),
            (false, false)
        );
        // ended before now -> neither
        assert_eq!(
            card_badges(now - sec(7200), now - sec(1), now),
            (false, false)
        );
        // starts in 1 s / 14:59 -> soon; exactly 15:00 -> no chip
        assert_eq!(
            card_badges(now + sec(1), now + sec(3601), now),
            (false, true)
        );
        assert_eq!(
            card_badges(now + sec(14 * 60 + 59), now + sec(3600), now),
            (false, true)
        );
        assert_eq!(
            card_badges(now + sec(15 * 60), now + sec(3600), now),
            (false, false)
        );
        // longer lead -> no chip
        assert_eq!(
            card_badges(now + sec(3600), now + sec(7200), now),
            (false, false)
        );
    }

    #[test]
    fn card_rows_thresholds_at_35_and_75_px_of_card_height() {
        assert_eq!(card_rows(14.0), (false, false)); // 15-min min card
        assert_eq!(card_rows(21.0), (false, false)); // well under 35 px
        assert_eq!(card_rows(34.99), (false, false));
        assert_eq!(card_rows(35.0), (true, false)); // 50 min == 35 px
        assert_eq!(card_rows(42.0), (true, false)); // 1 h
        assert_eq!(card_rows(74.99), (true, false));
        assert_eq!(card_rows(75.0), (true, true)); // threshold inclusive
        assert_eq!(card_rows(2.0 * HOUR_PX), (true, true)); // 2 h
        // 2-line clamp rides the tall (location-row) threshold
        assert_eq!(card_title_lines(42.0), 1);
        assert_eq!(card_title_lines(74.99), 1);
        assert_eq!(card_title_lines(75.0), 2);
        assert_eq!(card_title_lines(126.0), 2);
    }

    #[test]
    fn card_colors_match_the_palette_pairs() {
        // Golden vector from core::palette::tests (#4986E7, light).
        let soft = card_colors("#4986E7", false, CardStyle::Soft);
        assert_eq!(soft.bg, "#E2ECFB");
        assert_eq!(soft.fg, "#264678");
        assert_eq!(soft.border, "#A0C0F3");
        assert_eq!(soft.accent, "#4986E7"); // solidBg anchor
        let solid = card_colors("#4986E7", false, CardStyle::Solid);
        assert_eq!(solid.bg, "#4986E7");
        assert_eq!(solid.fg, palette::derive_pair("#4986E7", "solid-light").text);
        assert_eq!(solid.border, soft.border);
        assert_eq!(solid.accent, solid.bg);
        // Soft and solid surfaces never coincide; solid bg == the soft accent.
        assert_ne!(soft.bg, solid.bg);
        assert_eq!(solid.bg, soft.accent);
        // Dark mode golden vector (#4986E7).
        let soft_d = card_colors("#4986E7", true, CardStyle::Soft);
        assert_eq!(soft_d.bg, "#283850");
        assert_eq!(soft_d.fg, "#BFD5F7");
        assert_eq!(soft_d.border, "#6699EB");
        let solid_d = card_colors("#4986E7", true, CardStyle::Solid);
        assert_eq!(solid_d.bg, "#4986E7");
        assert_eq!(solid_d.fg, palette::derive_pair("#4986E7", "solid-dark").text);
        // Unparsable input falls back to the palette default, never panics.
        assert_eq!(
            card_colors("nope", false, CardStyle::Soft),
            card_colors(palette::DEFAULT_BASE, false, CardStyle::Soft)
        );
    }

    #[test]
    fn card_border_is_solid_by_default_and_tentative_dashes_contrast() {
        let soft = card_colors("#4986E7", false, CardStyle::Soft);
        let solid = card_colors("#4986E7", false, CardStyle::Solid);
        assert_eq!(card_border_color(&soft, CardStyle::Soft, false), soft.border);
        assert_eq!(card_border_color(&solid, CardStyle::Solid, false), solid.border);
        // Tentative: dashed in the event solid colour on soft cards; on solid
        // cards the solidBg would vanish into the fill, so the fg is used.
        assert_eq!(card_border_color(&soft, CardStyle::Soft, true), soft.accent);
        assert_eq!(card_border_color(&solid, CardStyle::Solid, true), solid.fg);
        assert_ne!(soft.accent, soft.bg);
    }

    #[test]
    fn card_tentative_only_for_tentative_status() {
        assert!(!card_tentative(EventStatus::Confirmed));
        assert!(card_tentative(EventStatus::Tentative));
        assert!(!card_tentative(EventStatus::Cancelled));
    }

    #[test]
    fn card_declined_matches_declined_response_status_only() {
        assert!(!card_declined(None));
        assert!(card_declined(Some("declined")));
        assert!(card_declined(Some(" Declined ")));
        assert!(!card_declined(Some("accepted")));
        assert!(!card_declined(Some("tentative")));
        assert!(!card_declined(Some("needsAction")));
        assert!(!card_declined(Some("")));
    }

    #[test]
    fn self_response_status_matches_the_account_attendee_by_email() {
        let mut ev = card_ev("Sync");
        ev.attendees = vec![
            attendee("other@example.com", Some("accepted")),
            attendee("Me@Example.com", Some("declined")),
        ];
        assert_eq!(self_response_status(&ev, Some("me@example.com")), Some("declined"));
        assert_eq!(self_response_status(&ev, Some("  ME@EXAMPLE.COM  ")), Some("declined"));
        assert_eq!(self_response_status(&ev, Some("other@example.com")), Some("accepted"));
        // no match / no e-mail / empty e-mail -> no self status -> not declined
        assert_eq!(self_response_status(&ev, Some("nobody@example.com")), None);
        assert_eq!(self_response_status(&ev, None), None);
        assert_eq!(self_response_status(&ev, Some("   ")), None);
        assert!(!card_declined(self_response_status(&ev, Some("nobody@example.com"))));
        assert!(card_declined(self_response_status(&ev, Some("me@example.com"))));
        // attendee row without a response status stays undecided
        let ev2 = Event {
            attendees: vec![attendee("me@example.com", None)],
            ..card_ev("No RSVP")
        };
        assert_eq!(self_response_status(&ev2, Some("me@example.com")), None);
        // declined on someone else's row never dims my card
        let ev3 = Event {
            attendees: vec![attendee("boss@example.com", Some("declined"))],
            ..card_ev("Team review")
        };
        assert!(!card_declined(self_response_status(&ev3, Some("me@example.com"))));
    }

    #[test]
    fn event_has_conflict_matches_event_entity_ids_only() {
        let list = vec![conflict("event:e1"), conflict("task:t1")];
        assert!(event_has_conflict(&list, "e1"));
        assert!(!event_has_conflict(&list, "e2"));
        assert!(!event_has_conflict(&list, "t1")); // task conflicts are not card conflicts
        assert!(!event_has_conflict(&[], "e1"));
        // account-scoped duplicates still count as one signal
        assert!(event_has_conflict(&[conflict("event:e1"), conflict("event:e1")], "e1"));
    }

    #[test]
    fn apply_opacity_scales_alpha_and_clamps() {
        let c = Color32::from_rgb(0x49, 0x86, 0xE7);
        assert_eq!(apply_opacity(c, 1.0), c);
        assert_eq!(apply_opacity(c, 2.0), c); // clamped to 1.0
        assert_eq!(apply_opacity(c, 0.0).a(), 0);
        // 0.56 * 255 = 142.8 -> 143 (Tempora opacity: 0.56)
        assert_eq!(apply_opacity(c, CARD_DECLINED_OPACITY).a(), 143);
        // translucent chip: 56 * 0.56 = 31.36 -> 31
        assert_eq!(CARD_LIVE_CHIP.a(), 56);
        assert_eq!(apply_opacity(CARD_LIVE_CHIP, CARD_DECLINED_OPACITY).a(), 31);
    }

    #[test]
    fn badge_upper_uppercases_and_trims_labels() {
        assert_eq!(badge_upper("Live"), "LIVE");
        assert_eq!(badge_upper(" Soon "), "SOON");
        assert_eq!(badge_upper("Идёт"), "ИДЁТ");
        assert_eq!(badge_upper("Триває"), "ТРИВАЄ");
        assert_eq!(badge_upper("Gleich"), "GLEICH");
    }

    #[test]
    fn clamp_title_lines_single_and_two_line_clamps() {
        // fits on one line -> untouched
        assert_eq!(clamp_title_lines("Standup", 10, 1), vec!["Standup"]);
        assert_eq!(clamp_title_lines("Standup", 10, 2), vec!["Standup"]);
        assert_eq!(clamp_title_lines("  padded  ", 10, 1), vec!["padded"]);
        // single line overflows -> clip_text ellipsis
        assert_eq!(clamp_title_lines("Weekly sync with team", 10, 1), vec!["Weekly sy…"]);
        // two-line clamp: break at the last space in the window, ellipsize tail
        assert_eq!(
            clamp_title_lines("Weekly sync with team", 10, 2),
            vec!["Weekly", "sync with…"]
        );
        assert_eq!(
            clamp_title_lines("Weekly standup", 10, 2),
            vec!["Weekly", "standup"]
        );
        assert_eq!(
            clamp_title_lines("Project kickoff meeting", 10, 2),
            vec!["Project", "kickoff m…"]
        );
        // no space in the window -> hard char break
        assert_eq!(
            clamp_title_lines("abcdefghijklmnop", 10, 2),
            vec!["abcdefghij", "klmnop"]
        );
        // degenerate widths / empty titles never panic
        assert_eq!(clamp_title_lines("abc", 1, 2), vec!["a", "…"]);
        assert_eq!(clamp_title_lines("", 10, 2), vec![""]);
        assert_eq!(clamp_title_lines("Hello", 0, 1), vec!["…"]);
        assert_eq!(clamp_title_lines("Hello", 10, 0), vec!["Hello"]);
        // every produced line respects the char budget
        for line in clamp_title_lines("A very long event title that keeps going", 8, 2) {
            assert!(line.chars().count() <= 8, "{line}");
        }
    }

    #[test]
    fn card_badge_keys_exist_in_every_catalog() {
        for loc in ["en", "ru", "uk", "de"] {
            let live = gcalendar_i18n::tr(loc, "card.live").expect("card.live");
            let soon = gcalendar_i18n::tr(loc, "card.soon").expect("card.soon");
            assert!(!badge_upper(&live).is_empty(), "{loc}: empty card.live");
            assert!(!badge_upper(&soon).is_empty(), "{loc}: empty card.soon");
            assert_ne!(live, "card.live", "{loc}: card.live fell back to the key");
            assert_ne!(soon, "card.soon", "{loc}: card.soon fell back to the key");
        }
        // the badge labels render uppercase on the card
        assert_eq!(badge_upper(&gcalendar_i18n::tr("en", "card.live").unwrap()), "LIVE");
        assert_eq!(badge_upper(&gcalendar_i18n::tr("en", "card.soon").unwrap()), "SOON");
        assert_eq!(badge_upper(&gcalendar_i18n::tr("ru", "card.live").unwrap()), "ИДЁТ");
        assert_eq!(badge_upper(&gcalendar_i18n::tr("uk", "card.live").unwrap()), "ТРИВАЄ");
        assert_eq!(badge_upper(&gcalendar_i18n::tr("de", "card.live").unwrap()), "JETZT");
        assert_eq!(badge_upper(&gcalendar_i18n::tr("de", "card.soon").unwrap()), "GLEICH");
    }

    // ---- N27 agenda scope: the pure window + empty-detection helpers ----

    #[test]
    fn agenda_scope_span_21d_is_the_existing_window() {
        // TwentyOneDays = anchor .. anchor + days − 1 (unchanged behaviour).
        let anchor = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let (first, last) = agenda_scope_span(anchor, 21, AgendaScope::TwentyOneDays);
        assert_eq!(first, anchor);
        assert_eq!(last, anchor + chrono::Duration::days(20));
        // days <= 1 clamps the last day to the anchor (the existing `.max(0)` rule)
        let (_, last1) = agenda_scope_span(anchor, 1, AgendaScope::TwentyOneDays);
        assert_eq!(last1, anchor);
        let (_, last0) = agenda_scope_span(anchor, 0, AgendaScope::TwentyOneDays);
        assert_eq!(last0, anchor);
    }

    #[test]
    fn agenda_scope_span_all_is_plus_minus_five_years() {
        // All = anchor ± 5 years, keeping the anchor's month/day.
        let anchor = NaiveDate::from_ymd_opt(2026, 12, 18).unwrap();
        let (first, last) = agenda_scope_span(anchor, 21, AgendaScope::All);
        assert_eq!(first, NaiveDate::from_ymd_opt(2021, 12, 18).unwrap());
        assert_eq!(last, NaiveDate::from_ymd_opt(2031, 12, 18).unwrap());
        // Feb 29 in a leap year: the shifted years (2023/2033) are not leap,
        // so both ends fall back to the anchor itself.
        let leap = NaiveDate::from_ymd_opt(2028, 2, 29).unwrap();
        let (f, l) = agenda_scope_span(leap, 21, AgendaScope::All);
        assert_eq!(f, leap);
        assert_eq!(l, leap);
    }

    #[test]
    fn agenda_has_no_events_detects_the_empty_scope() {
        // an empty scope window → the empty-state card renders
        assert!(agenda_has_no_events(&[]));
        // a single occurrence (a real demo event) → not empty
        let evs = data::demo_events();
        assert!(!evs.is_empty(), "demo_events must be non-empty");
        let occ: Vec<(Event, DateTime<Utc>)> =
            vec![(evs[0].clone(), DateTime::<Utc>::MIN_UTC)];
        assert!(!agenda_has_no_events(&occ));
    }

    #[test]
    fn d27_grid_empty_message_key_pairs_day_with_free_today() {
        // D27: the day view (1 column) gets the friendly "free today" line,
        // the week view (7 columns) the generic "no events".
        assert_eq!(grid_empty_message_key(1), "common.free_today");
        assert_eq!(grid_empty_message_key(7), "common.no_events");
        // the keys resolve in every catalog (parity is covered by the i18n
        // crate tests; this pins the wiring)
        for loc in ["en", "ru", "uk", "de"] {
            for key in [grid_empty_message_key(1), grid_empty_message_key(7)] {
                let v = gcalendar_i18n::tr(loc, key).unwrap_or_else(|| panic!("{loc} missing {key}"));
                assert!(!v.trim().is_empty(), "{loc} empty value for {key}");
                assert_ne!(v, key, "{loc} fell back to the raw key {key}");
            }
        }
    }

    #[test]
    fn agenda_scope_seg_index_maps_the_two_segments() {
        // D13: the segmented control's sliding pill indexes the segments
        // 0 = 21d, 1 = All.
        assert_eq!(agenda_scope_seg_index(AgendaScope::TwentyOneDays), 0);
        assert_eq!(agenda_scope_seg_index(AgendaScope::All), 1);
    }

    #[test]
    fn settings_drawer_keys_exist_in_every_catalog() {
        for loc in ["en", "ru", "uk", "de"] {
            let keys = [
                "settings.section_google",
                // 0.23.0: the network-proxy section (right after Google).
                "settings.section_proxy",
                "settings.proxy_label",
                "settings.proxy_hint",
                "settings.proxy_invalid",
                "settings.section_appearance",
                "settings.section_calendar",
                "settings.section_desktop",
                // 0.24.0: the log-window toggle + hint (Desktop section).
                "settings.log_window_label",
                "settings.log_window_hint",
                // Obsidian Phase 1: the vault connector is a drawer section too.
                "obsidian.section",
                "settings.section_conflicts",
                // 0.38.0: durable sync-issues section (0.19 backlog option).
                "settings.section_sync_issues",
                "settings.no_sync_issues",
                "settings.sync_issue_clear",
                "settings.section_storage",
                // 0.5.3: backup & restore section + path modal keys.
                "settings.section_backup",
                "backup.export",
                "backup.restore",
                "backup.title",
                "backup.path_label",
                "backup.confirm",
                "backup.confirm_restore",
                "backup.cancel",
                "backup.export_ok",
                "backup.restore_ok",
                "backup.inspect_line",
                "backup.corrupt",
                "backup.version_mismatch",
            ];
            for key in &keys {
                let v = gcalendar_i18n::tr(loc, key).expect(*key);
                assert!(!v.is_empty(), "{loc}: {key} is empty");
                assert_ne!(&v, key, "{loc}: {key} fell back to the key");
            }
        }
    }

    // ---- Obsidian Phase 1: the agenda merge's pure pieces ----

    #[test]
    fn classify_note_line_recognises_the_daily_note_shapes() {
        // headings (1–6 `#` + whitespace + content)
        assert_eq!(classify_note_line("# Title"), NoteLineClass::Heading(1));
        assert_eq!(
            classify_note_line("## 14:00 Standup"),
            NoteLineClass::Heading(2)
        );
        assert_eq!(classify_note_line("###### deep"), NoteLineClass::Heading(6));
        // 7 hashes is not a heading; no space after the hashes is not either
        assert_eq!(classify_note_line("####### too deep"), NoteLineClass::Plain);
        assert_eq!(classify_note_line("#nospace"), NoteLineClass::Plain);
        // tasks: `- [ ]` open, `- [x]` / `- [X]` done, other bullets fall back
        assert_eq!(classify_note_line("- [ ] buy milk"), NoteLineClass::Task { done: false });
        assert_eq!(classify_note_line("- [x] done thing"), NoteLineClass::Task { done: true });
        assert_eq!(classify_note_line("* [X] upper X"), NoteLineClass::Task { done: true });
        assert_eq!(classify_note_line("+ [ ] plus bullet"), NoteLineClass::Task { done: false });
        assert_eq!(classify_note_line("- plain bullet"), NoteLineClass::Bullet);
        assert_eq!(classify_note_line("- * [x] nested-looking"), NoteLineClass::Bullet);
        // a marker with no text after it is not a task
        assert_eq!(
            classify_note_line("- [ ]"),
            NoteLineClass::Bullet
        );
        // quotes + plain
        assert_eq!(classify_note_line("> quoted"), NoteLineClass::Quote);
        assert_eq!(classify_note_line("just text"), NoteLineClass::Plain);
    }

    #[test]
    fn agenda_rows_sort_by_local_date_then_time() {
        let tz = None; // UTC — the sort key resolves through the display zone
        let at = |day: u32, h: u32, m: u32| -> DateTime<Utc> {
            DateTime::<Utc>::from_timestamp(
                (day as i64 - 1) * 86400 + h as i64 * 3600 + m as i64 * 60,
                0,
            )
            .unwrap()
        };
        let ev = data::demo_events()[0].clone();
        let d2 = NaiveDate::from_ymd_opt(1970, 1, 2).unwrap();
        let vault = |title: &str, start: Option<NaiveTime>| AgendaRow::Vault(
            gcalendar_obsidian::VaultEvent {
                date: d2,
                title: title.into(),
                start,
                source: "a.md".into(),
            },
        );
        let mut rows = vec![
            AgendaRow::Google(ev.clone(), at(2, 14, 0)),
            vault("timed", NaiveTime::from_hms_opt(9, 0, 0)),
            vault("untimed", None),
            AgendaRow::Google(ev, at(2, 9, 30)),
        ];
        rows.sort_by(|a, b| a.sort_key(tz).cmp(&b.sort_key(tz)));
        // an untimed vault event sorts first within its day …
        assert_eq!(rows[0].sort_key(tz).1, NaiveTime::MIN);
        // … then the 09:00 vault event, the 09:30 Google event, the 14:00 one
        assert_eq!(rows[1].sort_key(tz).1, NaiveTime::from_hms_opt(9, 0, 0).unwrap());
        assert_eq!(rows[2].sort_key(tz).1, NaiveTime::from_hms_opt(9, 30, 0).unwrap());
        assert_eq!(rows[3].sort_key(tz).1, NaiveTime::from_hms_opt(14, 0, 0).unwrap());
    }
}

#[cfg(test)]
mod calendar_delete_dialog_tests {
    use super::*;

    fn cal(id: &str, is_primary: bool) -> Calendar {
        Calendar {
            id: id.into(),
            account_id: "acc".into(),
            external_id: None,
            summary: format!("cal {id}"),
            description: None,
            time_zone: None,
            color_id: None,
            is_primary,
            is_selected: true,
            provenance: gcalendar_core::models::Provenance::Google,
            sync_token: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn delete_count_key_follows_locale_plural_categories() {
        assert_eq!(delete_events_count_key("en", 1), "calendars.delete_events_count.one");
        assert_eq!(delete_events_count_key("en", 0), "calendars.delete_events_count.other");
        assert_eq!(delete_events_count_key("en", 2), "calendars.delete_events_count.other");
        assert_eq!(delete_events_count_key("de", 1), "calendars.delete_events_count.one");
        assert_eq!(delete_events_count_key("de", 3), "calendars.delete_events_count.other");
        assert_eq!(delete_events_count_key("ru", 1), "calendars.delete_events_count.one");
        assert_eq!(delete_events_count_key("ru", 2), "calendars.delete_events_count.few");
        assert_eq!(delete_events_count_key("ru", 5), "calendars.delete_events_count.many");
        assert_eq!(delete_events_count_key("ru", 21), "calendars.delete_events_count.one");
        assert_eq!(delete_events_count_key("uk", 21), "calendars.delete_events_count.one");
        assert_eq!(delete_events_count_key("uk", 2), "calendars.delete_events_count.few");
        assert_eq!(delete_events_count_key("uk", 5), "calendars.delete_events_count.many");
    }

    #[test]
    fn delete_dialog_keys_exist_and_render_in_every_locale() {
        for loc in ["en", "ru", "uk", "de"] {
            for n in [0usize, 1, 2, 5, 21] {
                let key = delete_events_count_key(loc, n);
                let tpl = gcalendar_i18n::tr(loc, key).unwrap_or_else(|| panic!("{loc} missing {key}"));
                let line = gcalendar_i18n::fmt_msg(&tpl, &[&n.to_string()]);
                assert!(line.contains(&n.to_string()), "{loc}/{n}: {line}");
                assert!(!line.contains("{}"), "{loc}/{n}: unfilled placeholder: {line}");
            }
            for key in [
                "calendars.delete_title",
                "calendars.delete_confirm",
                "calendars.delete_pending",
                "calendars.delete_primary_blocked",
                "calendars.delete_action",
                "calendars.delete_cancel",
            ] {
                let v = gcalendar_i18n::tr(loc, key).unwrap_or_else(|| panic!("{loc} missing {key}"));
                assert_ne!(v, key);
            }
        }
    }

    #[test]
    fn delete_modal_close_drops_target_and_error() {
        let mut m = CalendarDeleteModal {
            open: true,
            calendar_id: Some("cal-x".into()),
            calendar_name: "Team".into(),
            error: Some("store busy".into()),
        };
        m.close();
        assert!(!m.open);
        assert!(m.calendar_id.is_none());
        assert!(m.calendar_name.is_empty());
        assert!(m.error.is_none());
    }

    #[test]
    fn close_calendar_delete_modal_mirrors_cancel() {
        let ctx = egui::Context::default();
        let id = calendar_delete_modal_id();
        // Nothing open: no-op.
        close_calendar_delete_modal(&ctx);
        assert!(ctx
            .data_mut(|d| d.get_persisted::<CalendarDeleteModal>(id))
            .is_none());
        // Open dialog: Esc ≈ Cancel drops target + error and clears the flag.
        open_calendar_delete_modal(&ctx, &cal("team", false));
let (_, _, open, _, _, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(open);
        close_calendar_delete_modal(&ctx);
        let got = ctx
            .data_mut(|d| d.get_persisted::<CalendarDeleteModal>(id))
            .expect("state kept but closed");
        assert!(!got.open);
        assert!(got.calendar_id.is_none());
        assert!(got.calendar_name.is_empty());
        assert!(got.error.is_none());
let (_, _, open, _, _, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(!open);
    }

    // ---- 0.13.0: safe deletes — template + recurring-series confirm ----

    fn tmpl(id: &str, name: &str) -> gcalendar_core::templates::EventTemplate {
        gcalendar_core::templates::EventTemplate {
            id: id.into(),
            name: name.into(),
            title: "Standup".into(),
            description: String::new(),
            location: String::new(),
            duration_minutes: 30,
            color_id: None,
            calendar_id: None,
            recurrence: None,
            reminders_json: None,
        }
    }

    fn recurring_event(id: &str, rrule: Option<&str>) -> Event {
        Event {
            id: id.into(),
            account_id: "acc".into(),
            calendar_id: "cal".into(),
            external_id: None,
            source_key: None,
            summary: "Weekly sync".into(),
            description: None,
            location: None,
            start: "2026-12-22T09:00:00Z".parse().unwrap(),
            end: "2026-12-22T09:30:00Z".parse().unwrap(),
            all_day: false,
            start_timezone: None,
            end_timezone: None,
            rrule: rrule.map(str::to_string),
            exdates: vec![],
            rdates: vec![],
            recurring_event_id: None,
            original_start_time: None,
            reminders: vec![],
            attendees: vec![],
            organizer: None,
            conferences: vec![],
            status: EventStatus::Confirmed,
            visibility: Default::default(),
            color_id: None,
            etag: None,
            deleted_at: None,
        }
    }

    #[test]
    fn safe_delete_keys_exist_and_render_in_every_locale() {
        for loc in ["en", "ru", "uk", "de"] {
            for key in [
                "templates.delete_title",
                "templates.delete_confirm",
                "templates.saved",
                "templates.save_event",
                "events.delete_series_title",
                "events.delete_series_confirm",
                "events.delete_series_action",
            ] {
                let v = gcalendar_i18n::tr(loc, key).unwrap_or_else(|| panic!("{loc} missing {key}"));
                assert_ne!(v, key);
            }
            for key in ["templates.delete_confirm", "events.delete_series_confirm"] {
                let tpl = gcalendar_i18n::tr(loc, key).unwrap();
                let line = gcalendar_i18n::fmt_msg(&tpl, &["Weekly sync"]);
                assert!(line.contains("Weekly sync"), "{loc}/{key}: {line}");
                assert!(!line.contains("{}"), "{loc}/{key}: unfilled placeholder: {line}");
            }
        }
    }

    #[test]
    fn template_delete_modal_close_drops_target() {
        let mut m = TemplateDeleteModal {
            open: true,
            template_id: Some("et-1".into()),
            template_name: "Standup".into(),
        };
        m.close();
        assert!(!m.open);
        assert!(m.template_id.is_none());
        assert!(m.template_name.is_empty());
    }

    #[test]
    fn open_template_delete_modal_stamps_target_and_esc_closes() {
        let ctx = egui::Context::default();
        let id = template_delete_modal_id();
        // Nothing open: close is a no-op.
        close_template_delete_modal(&ctx);
        assert!(ctx
            .data_mut(|d| d.get_persisted::<TemplateDeleteModal>(id))
            .is_none());
        open_template_delete_modal(&ctx, &tmpl("et-1", "Standup"));
        let got = ctx
            .data_mut(|d| d.get_persisted::<TemplateDeleteModal>(id))
            .expect("modal persisted");
        assert!(got.open);
        assert_eq!(got.template_id.as_deref(), Some("et-1"));
        assert_eq!(got.template_name, "Standup");
        let (_, _, _, _, _, tpl_open, _, _, _) = persisted_modals_open(&ctx);
        assert!(tpl_open);
        close_template_delete_modal(&ctx);
        let got = ctx
            .data_mut(|d| d.get_persisted::<TemplateDeleteModal>(id))
            .expect("state kept but closed");
        assert!(!got.open);
        assert!(got.template_id.is_none());
        assert!(got.template_name.is_empty());
        let (_, _, _, _, _, tpl_open, _, _, _) = persisted_modals_open(&ctx);
        assert!(!tpl_open);
    }

    fn anim_start_for(ctx: &egui::Context, area_id: egui::Id) -> Option<std::time::Instant> {
        ctx.data(|d| {
            d.get_temp::<Option<std::time::Instant>>(area_id.with("modal_anim_start"))
        })
        .flatten()
    }

    #[test]
    fn modal_open_paths_reset_fade_anim_start() {
        let ctx = egui::Context::default();
        open_conflicts_modal(&ctx);
        assert!(
            anim_start_for(&ctx, conflicts_area_id()).is_some(),
            "conflicts open path must reset the modal fade start instant"
        );
        open_template_delete_modal(&ctx, &tmpl("et-1", "Standup"));
        assert!(
            anim_start_for(&ctx, template_delete_area_id()).is_some(),
            "template delete open path must reset the modal fade start instant"
        );

        // ---- 0.22.0 bulk conversions (ctx-only open paths) ----
        open_migration_modal(&ctx);
        assert!(
            anim_start_for(&ctx, migration_area_id()).is_some(),
            "migration open path must reset the modal fade start instant"
        );

        open_calendar_delete_modal(&ctx, &cal("team", false));
        assert!(
            anim_start_for(&ctx, calendar_delete_area_id()).is_some(),
            "calendar delete open path must reset the modal fade start instant"
        );

        let ev = recurring_event("ev-r", Some("RRULE:FREQ=WEEKLY"));
        open_make_one_off_modal(&ctx, &ev);
        assert!(
            anim_start_for(&ctx, make_one_off_area_id()).is_some(),
            "make-one-off open path must reset the modal fade start instant"
        );

        open_recurring_delete_modal(&ctx, &ev);
        assert!(
            anim_start_for(&ctx, recurring_delete_area_id()).is_some(),
            "recurring delete open path must reset the modal fade start instant"
        );

        open_reminder_editor_modal(&ctx, "cal-x".into(), "Team".into());
        assert!(
            anim_start_for(&ctx, reminder_editor_area_id()).is_some(),
            "reminder editor open path must reset the modal fade start instant"
        );

        open_calendar_form_modal(&ctx, None);
        assert!(
            anim_start_for(&ctx, calendar_form_area_id()).is_some(),
            "calendar form open path must reset the modal fade start instant"
        );

        open_share_modal_for_capture(&ctx, &cal("team", false), "u@e.c");
        assert!(
            anim_start_for(&ctx, calendar_share_area_id()).is_some(),
            "calendar share capture open path must reset the modal fade start instant"
        );
    }

    #[test]
    fn open_recurring_delete_modal_stamps_target_and_esc_closes() {
        let ctx = egui::Context::default();
        let id = recurring_delete_modal_id();
        close_recurring_delete_modal(&ctx);
        assert!(ctx
            .data_mut(|d| d.get_persisted::<RecurringDeleteModal>(id))
            .is_none());
        open_recurring_delete_modal(&ctx, &recurring_event("ev-r", Some("RRULE:FREQ=WEEKLY")));
        let got = ctx
            .data_mut(|d| d.get_persisted::<RecurringDeleteModal>(id))
            .expect("modal persisted");
        assert!(got.open);
        assert_eq!(got.event_id.as_deref(), Some("ev-r"));
        assert_eq!(got.event_title, "Weekly sync");
        let (_, _, _, _, _, _, rec_open, _, _) = persisted_modals_open(&ctx);
        assert!(rec_open);
        close_recurring_delete_modal(&ctx);
        let got = ctx
            .data_mut(|d| d.get_persisted::<RecurringDeleteModal>(id))
            .expect("state kept but closed");
        assert!(!got.open);
        assert!(got.event_id.is_none());
        assert!(got.event_title.is_empty());
        let (_, _, _, _, _, _, rec_open, _, _) = persisted_modals_open(&ctx);
        assert!(!rec_open);
    }

    #[test]
    fn recurring_detection_routes_only_series_to_the_confirm() {
        // The Trash glyph routes recurring events to the confirm dialog and
        // single events to the immediate delete — the predicate is rrule.
        assert!(recurring_event("r", Some("RRULE:FREQ=WEEKLY")).is_recurring());
        assert!(!recurring_event("s", None).is_recurring());
        assert!(!recurring_event("b", Some("   ")).is_recurring());
    }

    #[test]
    fn open_refuses_primary_and_stamps_non_primary() {
        let ctx = egui::Context::default();
        // Primary: the open path refuses, nothing persisted.
        open_calendar_delete_modal(&ctx, &cal("primary", true));
        let got = ctx.data_mut(|d| d.get_persisted::<CalendarDeleteModal>(calendar_delete_modal_id()));
        assert!(got.is_none_or(|m| !m.open), "primary must never open the dialog");
        // Non-primary: the modal opens stamped with the target, no error.
        open_calendar_delete_modal(&ctx, &cal("team", false));
        let got = ctx
            .data_mut(|d| d.get_persisted::<CalendarDeleteModal>(calendar_delete_modal_id()))
            .expect("modal persisted");
        assert!(got.open);
        assert_eq!(got.calendar_id.as_deref(), Some("team"));
        assert_eq!(got.calendar_name, "cal team");
        assert!(got.error.is_none());
    }

    #[test]
    fn open_calendar_form_modal_stamps_create_and_edit() {
        let ctx = egui::Context::default();
        let id = calendar_form_modal_id();
        // Create mode: no target, empty drafts, local badge.
        open_calendar_form_modal(&ctx, None);
        let got = ctx
            .data_mut(|d| d.get_persisted::<CalendarFormModal>(id))
            .expect("modal persisted");
        assert!(got.open);
        assert!(got.calendar_id.is_none());
        assert!(!got.google_backed);
        assert!(got.name.is_empty());
        assert!(got.description.is_empty());
        assert_eq!(got.color_id, None);
        assert!(got.time_zone.is_empty());
        assert!(got.error.is_none());
        // Edit mode: stamped from the stored calendar.
        let mut c = cal("team", false);
        c.description = Some("team work".into());
        c.color_id = Some(4);
        c.time_zone = Some("Europe/Kyiv".into());
        open_calendar_form_modal(&ctx, Some(&c));
        let got = ctx
            .data_mut(|d| d.get_persisted::<CalendarFormModal>(id))
            .expect("modal persisted");
        assert!(got.open);
        assert_eq!(got.calendar_id.as_deref(), Some("team"));
        assert!(got.google_backed, "external_id present → Google badge");
        assert_eq!(got.name, "cal team");
        assert_eq!(got.description, "team work");
        assert_eq!(got.color_id, Some(4));
        assert_eq!(got.time_zone, "Europe/Kyiv");
        // The form slot reports open through the persisted-modals helper.
let (_, _, _, form_open, _, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(form_open);
    }

    #[test]
    fn close_calendar_form_modal_mirrors_cancel() {
        let ctx = egui::Context::default();
        let id = calendar_form_modal_id();
        // Nothing open: no-op.
        close_calendar_form_modal(&ctx);
        assert!(ctx
            .data_mut(|d| d.get_persisted::<CalendarFormModal>(id))
            .is_none());
        // Open modal: Esc ≈ Cancel drops target + drafts and clears the flag.
        open_calendar_form_modal(&ctx, Some(&cal("team", false)));
let (_, _, _, open, _, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(open);
        close_calendar_form_modal(&ctx);
        let got = ctx
            .data_mut(|d| d.get_persisted::<CalendarFormModal>(id))
            .expect("state kept but closed");
        assert!(!got.open);
        assert!(got.calendar_id.is_none());
        assert!(got.name.is_empty());
        assert!(got.description.is_empty());
        assert_eq!(got.color_id, None);
        assert!(got.time_zone.is_empty());
        assert!(got.error.is_none());
let (_, _, _, open, _, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(!open);
    }

    // ---- task: Calendar ACL / sharing — the Share modal ----

    fn acl_rule(scope_value: &str, role: &str) -> gcalendar_google::CalendarAclRule {
        serde_json::from_value(serde_json::json!({
            "id": format!("user:{scope_value}"),
            "scope": { "type": "user", "value": scope_value },
            "role": role
        }))
        .unwrap()
    }

    #[test]
    fn share_modal_close_mirrors_cancel() {
        let ctx = egui::Context::default();
        let id = calendar_share_modal_id();
        // Nothing open: no-op.
        close_calendar_share_modal(&ctx);
        assert!(ctx
            .data_mut(|d| d.get_persisted::<CalendarShareModal>(id))
            .is_none());
        // Open modal: Esc ≈ Cancel drops target + drafts and clears the flag.
        ctx.data_mut(|d| {
            d.insert_persisted(
                id,
                CalendarShareModal {
                    open: true,
                    calendar_id: Some("cal-x".into()),
                    calendar_name: "Team".into(),
                    account_id: "acc".into(),
                    account_email: "u@e.c".into(),
                    google_calendar_id: "g-cal-x".into(),
                    entries: vec![acl_rule("a@b.c", "reader")],
                    invite_email: "draft@example.com".into(),
                    invite_role: gcalendar_google::AclRole::Writer,
                    job: Default::default(),
                    error: Some("boom".into()),
                },
            )
        });
let (_, _, _, _, share_open, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(share_open);
        close_calendar_share_modal(&ctx);
        let got = ctx
            .data_mut(|d| d.get_persisted::<CalendarShareModal>(id))
            .expect("state kept but closed");
        assert!(!got.open);
        assert!(got.calendar_id.is_none());
        assert!(got.calendar_name.is_empty());
        assert!(got.entries.is_empty());
        assert!(got.invite_email.is_empty());
        assert_eq!(got.invite_role, gcalendar_google::AclRole::Reader);
        assert!(got.error.is_none());
let (_, _, _, _, share_open, _, _, _, _) = persisted_modals_open(&ctx);
        assert!(!share_open);
    }

    #[test]
    fn shareable_rule_matches_the_d33_google_backed_badge() {
        // Google-backed (external id or Google provenance) → shareable.
        let mut c = cal("team", false);
        assert!(calendar_shareable(&c), "cal() is Google provenance");
        c.external_id = Some("g-team".into());
        assert!(calendar_shareable(&c));
        // Local calendar: no Google backend → not shareable.
        let mut local = cal("cal-local-1", false);
        local.provenance = Provenance::Local;
        local.external_id = None;
        assert!(!calendar_shareable(&local));
    }

    #[test]
    fn invite_email_validation_catches_obvious_typos() {
        assert!(valid_invite_email("alice@example.com"));
        assert!(!valid_invite_email(""));
        assert!(!valid_invite_email("alice"));
        assert!(!valid_invite_email("alice example.com"));
        assert!(!valid_invite_email("alice@example com"));
    }

    #[test]
    fn upsert_acl_entry_replaces_same_scope_else_appends() {
        let mut entries = vec![acl_rule("a@b.c", "reader")];
        // Same scope (user a@b.c): the re-share replaces in place.
        let updated = acl_rule("a@b.c", "writer");
        upsert_acl_entry(&mut entries, updated);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].role, "writer");
        // A different scope appends.
        upsert_acl_entry(&mut entries, acl_rule("c@d.e", "owner"));
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].scope.value.as_deref(), Some("c@d.e"));
    }

    // ---- Quick-join: meeting URL detection from description/location ----
    // first_meeting_url_from_text scans description first, then location, for
    // https?:// URLs and classifies them with the shared provider classifier
    // (crates/core/src/providers.rs). The returned URL string has the scheme
    // stripped (everything after "://", trimmed at the first delimiter).

    fn jq_opt(s: &str) -> Option<String> {
        Some(s.to_string())
    }

    #[test]
    fn quickjoin_detects_zoom_meet_teams_urls() {
        let (p, u) = first_meeting_url_from_text(
            &jq_opt("Join https://zoom.us/j/123456789 now"),
            &None,
        );
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::Zoom
        ));
        assert_eq!(u, "zoom.us/j/123456789");

        let (p, u) =
            first_meeting_url_from_text(&jq_opt("https://meet.google.com/abc-defg-hij"), &None);
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::GoogleMeet
        ));
        assert_eq!(u, "meet.google.com/abc-defg-hij");

        let (p, u) = first_meeting_url_from_text(
            &jq_opt("https://teams.microsoft.com/l/meetup-join/19meeting"),
            &None,
        );
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::MicrosoftTeams
        ));
        assert_eq!(u, "teams.microsoft.com/l/meetup-join/19meeting");
    }

    #[test]
    fn quickjoin_ignores_lookalike_hosts_and_ordinary_text() {
        // Lookalike attack: the host is evil.example, NOT zoom.us — the
        // classifier's on_domain requires an exact or ".zoom.us" suffix match.
        let (p, u) = first_meeting_url_from_text(
            &jq_opt("https://zoom.us.evil.example/phish"),
            &None,
        );
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::Other
        ));
        assert!(u.is_empty());

        // Ordinary text with no URL → Other.
        let (p, u) = first_meeting_url_from_text(&jq_opt("Let's discuss at the office."), &None);
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::Other
        ));
        assert!(u.is_empty());
    }

    #[test]
    fn quickjoin_description_wins_over_location() {
        let (p, u) = first_meeting_url_from_text(
            &jq_opt("https://meet.google.com/aaa-bbbb-ccc"),
            &jq_opt("https://zoom.us/j/999"),
        );
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::GoogleMeet
        ));
        assert_eq!(u, "meet.google.com/aaa-bbbb-ccc");
    }

    #[test]
    fn quickjoin_falls_back_to_location_when_description_empty() {
        let (p, u) = first_meeting_url_from_text(&None, &jq_opt("Room link: https://zoom.us/j/555"));
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::Zoom
        ));
        assert_eq!(u, "zoom.us/j/555");

        // Whitespace-only description + empty location → nothing found.
        let (p2, u2) = first_meeting_url_from_text(&jq_opt("   "), &jq_opt(""));
        assert!(matches!(
            p2,
            gcalendar_core::providers::MeetingProvider::Other
        ));
        assert!(u2.is_empty());
    }

    #[test]
    fn quickjoin_first_match_wins_and_stops_at_delimiters() {
        // Multiple meeting URLs: the first one wins.
        let (p, u) = first_meeting_url_from_text(
            &jq_opt("Agenda https://zoom.us/j/1 then backup https://meet.google.com/xyz"),
            &None,
        );
        assert!(matches!(
            p,
            gcalendar_core::providers::MeetingProvider::Zoom
        ));
        assert_eq!(u, "zoom.us/j/1");

        // http:// scheme also detected; extraction stops at punctuation.
        let (p2, u2) = first_meeting_url_from_text(&jq_opt("see http://zoom.us/j/2, ok"), &None);
        assert!(matches!(
            p2,
            gcalendar_core::providers::MeetingProvider::Zoom
        ));
        assert_eq!(u2, "zoom.us/j/2");

        // No inputs at all → Other.
        let (p3, u3) = first_meeting_url_from_text(&None, &None);
        assert!(matches!(
            p3,
            gcalendar_core::providers::MeetingProvider::Other
        ));
        assert!(u3.is_empty());
    }

    // ---- drag-to-create: an empty title stores the span, never discards it ----

    #[test]
    fn default_quickadd_title_is_localized_per_mode() {
        assert_eq!(
            default_quickadd_title(&QuickAddMode::TimeRange, "en"),
            "New event"
        );
        assert_eq!(default_quickadd_title(&QuickAddMode::Task, "en"), "New task");
        assert_eq!(
            default_quickadd_title(&QuickAddMode::Task, "ru"),
            "Новая задача"
        );
        assert_eq!(
            default_quickadd_title(&QuickAddMode::AllDay, "uk"),
            "Нова подія"
        );
        assert_eq!(
            default_quickadd_title(&QuickAddMode::TimeRange, "de"),
            "Neuer Termin"
        );
        // Every launch locale returns a non-empty title (a regression here
        // would re-introduce the "dragged span is lost" failure).
        for loc in ["en", "ru", "uk"] {
            assert!(!default_quickadd_title(&QuickAddMode::TimeRange, loc).is_empty());
        }
    }

    // ---- 0.35.0 (P35): free-busy clip helper ----

    fn kyiv_day(y: i32, mo: u32, d: u32) -> (DateTime<Utc>, DateTime<Utc>) {
        // Kyiv is UTC+2 in winter: local midnight is 22:00Z the prior day.
        let start = Utc.with_ymd_and_hms(y, mo, d, 0, 0, 0).unwrap() - chrono::Duration::hours(2);
        let end = Utc.with_ymd_and_hms(y, mo, d + 1, 0, 0, 0).unwrap() - chrono::Duration::hours(2);
        (start, end)
    }

    #[test]
    fn busy_block_minutes_clips_to_day_and_window() {
        let (day_start, day_end) = kyiv_day(2026, 12, 16);
        // 09:30–11:00 local = minutes 570..660 from midnight.
        let s = Utc.with_ymd_and_hms(2026, 12, 16, 7, 30, 0).unwrap();
        let e = Utc.with_ymd_and_hms(2026, 12, 16, 9, 0, 0).unwrap();
        assert_eq!(
            busy_block_minutes(s, e, day_start, day_end, 540, 1140),
            Some((570.0, 660.0))
        );
        // window clip: 07:30–15:00 in a 09:00–19:00 visible window → 570..900
        let e2 = Utc.with_ymd_and_hms(2026, 12, 16, 13, 0, 0).unwrap();
        assert_eq!(
            busy_block_minutes(s, e2, day_start, day_end, 540, 1140),
            Some((570.0, 900.0))
        );
        // outside the visible window → None: 22:00–23:00 local (1320..1380 min)
        // against the 540..1140 window
        let outside = Utc.with_ymd_and_hms(2026, 12, 16, 20, 0, 0).unwrap();
        let outside_e = Utc.with_ymd_and_hms(2026, 12, 16, 21, 0, 0).unwrap();
        assert_eq!(
            busy_block_minutes(outside, outside_e, day_start, day_end, 540, 1140),
            None
        );
    }

    #[test]
    fn busy_block_minutes_clips_midnight_crossing_and_edges() {
        let (day_start, day_end) = kyiv_day(2026, 12, 16);
        // busy spans from the prior evening into this morning: Dec 15 20:00Z (22:00 local
        // Dec 15) → Dec 16 05:00Z (07:00 local Dec 16) → clipped to 0..420.
        let s = Utc.with_ymd_and_hms(2026, 12, 15, 20, 0, 0).unwrap();
        let e = Utc.with_ymd_and_hms(2026, 12, 16, 5, 0, 0).unwrap();
        assert_eq!(
            busy_block_minutes(s, e, day_start, day_end, 0, 1440),
            Some((0.0, 420.0))
        );
        // full-day busy covers the visible window
        assert_eq!(
            busy_block_minutes(day_start, day_end, day_start, day_end, 540, 1140),
            Some((540.0, 1140.0))
        );
        // zero-length range → None
        assert_eq!(
            busy_block_minutes(s, s, day_start, day_end, 0, 1440),
            None
        );
        // busy entirely before the column → None
        let past = Utc.with_ymd_and_hms(2026, 12, 15, 20, 0, 0).unwrap();
        let past_e = Utc.with_ymd_and_hms(2026, 12, 15, 21, 0, 0).unwrap();
        assert_eq!(
            busy_block_minutes(past, past_e, day_start, day_end, 0, 1440),
            None
        );
        // end clipped at day boundary: Dec 16 21:00Z (= 23:00 local) → Dec 16 23:30Z
        // (= next day 01:30) → clips to 1380..1440.
        let tail = Utc.with_ymd_and_hms(2026, 12, 16, 21, 0, 0).unwrap();
        let tail_e = Utc.with_ymd_and_hms(2026, 12, 16, 23, 30, 0).unwrap();
        assert_eq!(
            busy_block_minutes(tail, tail_e, day_start, day_end, 0, 1440),
            Some((1380.0, 1440.0))
        );
    }
    #[test]
    fn calendar_drop_target_hits_rows_and_ignores_outside() {
        let rects = vec![
            (
                "cal-a".to_string(),
                Rect::from_min_size(Pos2::new(0.0, 0.0), Vec2::new(200.0, 30.0)),
            ),
            (
                "cal-b".to_string(),
                Rect::from_min_size(Pos2::new(0.0, 30.0), Vec2::new(200.0, 30.0)),
            ),
        ];
        assert_eq!(
            calendar_drop_target(Pos2::new(10.0, 10.0), &rects).as_deref(),
            Some("cal-a")
        );
        assert_eq!(
            calendar_drop_target(Pos2::new(10.0, 45.0), &rects).as_deref(),
            Some("cal-b")
        );
        assert_eq!(calendar_drop_target(Pos2::new(-1.0, 10.0), &rects), None);
        assert_eq!(calendar_drop_target(Pos2::new(10.0, 70.0), &rects), None);
        assert_eq!(calendar_drop_target(Pos2::new(10.0, 10.0), &[]), None);
    }

    #[test]
    fn restore_event_calendar_only_restores_calendar_id() {
        let mut events = crate::data::demo_events();
        let idx = 0;
        let prev = events[idx].clone();
        events[idx].calendar_id = "cal-target".into();
        events[idx].summary = prev.summary.clone();
        let restored = restore_event_calendar_in(&mut events, &prev).unwrap();
        assert_eq!(restored.calendar_id, prev.calendar_id);
        assert_eq!(restored.id, prev.id);
        assert_eq!(restored.start, prev.start);
        assert_eq!(restored.end, prev.end);
        // vanished event → None, snapshot untouched
        let mut missing = Vec::new();
        assert!(restore_event_calendar_in(&mut missing, &prev).is_none());
    }

    #[test]
    fn task_delete_revert_reinserts_with_tombstone_cleared() {
        let mut deleted = crate::data::demo_tasks()[0].clone();
        deleted.deleted_at = Some(Utc::now());
        let mut tasks: Vec<Task> = vec![];
        let restored = restore_deleted_task_in(&mut tasks, &deleted);
        assert_eq!(tasks.len(), 1);
        assert!(restored.deleted_at.is_none());
        assert!(tasks[0].deleted_at.is_none());
        // stale row replaced, not duplicated
        tasks[0].title = "stale".into();
        let again = restore_deleted_task_in(&mut tasks, &deleted);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].title, deleted.title);
        assert!(again.deleted_at.is_none());
    }

    #[test]
    fn task_delete_undo_cancels_only_matching_task_delete_op() {
        let ops: Vec<(i64, String, String, String)> = vec![
            (1, "task".into(), "gt-9".into(), "delete".into()),
            (2, "task".into(), "gt-9".into(), "update".into()),
            (3, "task".into(), "gt-8".into(), "delete".into()),
            (4, "event".into(), "gt-9".into(), "delete".into()),
        ];
        assert_eq!(cancel_task_delete_op_seqs(&ops, "gt-9"), vec![1]);
        assert!(cancel_task_delete_op_seqs(&ops, "local-t").is_empty());
    }

    #[test]
    fn orphan_task_edit_temp_is_purged_when_task_vanishes() {
        let ctx = egui::Context::default();
        let draft_for = |id: &str, title: &str| TaskEditDraft {
            task_id: id.to_string(),
            title: title.to_string(),
            notes: String::new(),
            due: String::new(),
        };
        let open_for = |id: &str| egui::Id::unique(("task_edit_open", id));
        let draft_id_for = |id: &str| egui::Id::unique(("task_edit_draft", id));
        ctx.data_mut(|d| {
            d.insert_temp(open_for("task-live"), true);
            d.insert_temp(draft_id_for("task-live"), draft_for("task-live", "Live"));
            d.insert_temp(open_for("task-gone"), true);
            d.insert_temp(draft_id_for("task-gone"), draft_for("task-gone", "Gone"));
        });
        let mut live = crate::data::demo_tasks()[0].clone();
        live.id = "task-live".into();
        purge_orphan_task_edit_temps(&ctx, &[live]);
        // orphan draft/open removed
        assert!(ctx.data(|d| d.get_temp::<TaskEditDraft>(draft_id_for("task-gone"))).is_none());
        assert!(!ctx.data(|d| d.get_temp::<bool>(open_for("task-gone")).unwrap_or(false)));
        // live draft/open kept
        assert!(ctx.data(|d| d.get_temp::<TaskEditDraft>(draft_id_for("task-live"))).is_some());
        assert!(ctx.data(|d| d.get_temp::<bool>(open_for("task-live")).unwrap_or(false)));
    }

    #[test]
    fn sync_issue_target_label_resolves_calendar_and_task_list_names() {
        let calendars = crate::data::demo_calendars();
        let task_lists = crate::data::demo_task_lists();
        assert_eq!(
            sync_issue_target_label("calendar", &calendars[0].id, &calendars, &task_lists),
            calendars[0].summary
        );
        assert_eq!(
            sync_issue_target_label("calendar", "gone-cal", &calendars, &task_lists),
            "gone-cal"
        );
        assert_eq!(
            sync_issue_target_label("task_list", &task_lists[0].id, &calendars, &task_lists),
            task_lists[0].title
        );
        assert_eq!(
            sync_issue_target_label("task_list", "gone-list", &calendars, &task_lists),
            "gone-list"
        );
        assert_eq!(
            sync_issue_target_label("tasks", "tasks", &calendars, &task_lists),
            "tasks"
        );
    }

}
