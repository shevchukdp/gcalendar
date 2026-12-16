//! GM3 “Operate” surface: tokens, header, sidebar, the four views, the
//! slide-over detail/editor, Quick Add and the command palette.

use chrono::{DateTime, Datelike, NaiveDate, TimeZone, Timelike, Utc};
use eframe::egui::{self, Color32, FontId, Frame, Pos2, Rect, RichText, Sense, Stroke, Vec2};

use gcalendar_core::models::{AccountStatus, Event, ReminderUnit, TaskStatus};
use gcalendar_core::policy::detect_overlap;

use crate::data;
use crate::{QuickAddMode, GCalendarApp, ViewMode};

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
const D_ON_ACCENT_C: Color32 = Color32::from_rgb(0xD3, 0xE3, 0xFD);
const D_NOW: Color32 = Color32::from_rgb(0xF2, 0x8B, 0x82);

/// The Google Calendar 11-colour event palette, slots 1..=11.
pub const GOOGLE_PALETTE: [Color32; 11] = [
    Color32::from_rgb(0xD5, 0x00, 0x00), // 1 Tomato
    Color32::from_rgb(0xE6, 0x7C, 0x73), // 2 Flamingo
    Color32::from_rgb(0xF4, 0x51, 0x1E), // 3 Tangerine
    Color32::from_rgb(0xF6, 0xBF, 0x26), // 4 Banana
    Color32::from_rgb(0x33, 0xB6, 0x79), // 5 Sage
    Color32::from_rgb(0x0B, 0x80, 0x43), // 6 Basil
    Color32::from_rgb(0x03, 0x9B, 0xE5), // 7 Peacock
    Color32::from_rgb(0x3F, 0x51, 0xB5), // 8 Blueberry
    Color32::from_rgb(0x79, 0x86, 0xCB), // 9 Lavender
    Color32::from_rgb(0x8E, 0x24, 0xAA), // 10 Grape
    Color32::from_rgb(0x61, 0x61, 0x61), // 11 Graphite
];

const FIRST_HOUR: u32 = 6;
const LAST_HOUR: u32 = 22;
const HOUR_PX: f32 = 42.0;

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
    pub on_accent_container: Color32,
    pub now: Color32,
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
            on_accent_container: D_ON_ACCENT_C,
            now: D_NOW,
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
            on_accent_container: L_ON_ACCENT_C,
            now: L_NOW,
        }
    }
}

/// Installs the GM3 look; also used when the theme is toggled at runtime.
pub fn install(ctx: &egui::Context, dark: bool) {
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
    style.spacing.item_spacing = Vec2::new(8.0, 5.0);
    ctx.set_style(style);
    // Pixels-per-point is left to eframe: forcing 1.0 would ignore Windows
    // display scaling (125 % / 150 %) and render the UI physically tiny.
    install_fonts(ctx);
}

/// DESIGN.md typography. The web shell uses the `Plus Jakarta Sans → Inter →
/// Segoe UI Variable Text → Segoe UI` stack (see `src/app.css`); egui keeps its
/// bundled offline fonts, where `Monospace` (Hack) gives the tabular figures the
/// time gutters and numerals need.
fn install_fonts(ctx: &egui::Context) {
    ctx.set_fonts(egui::FontDefinitions::default());
}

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

pub fn draw(ctx: &egui::Context, app: &mut GCalendarApp) {
    let t = tokens(app.dark);
    egui::TopBottomPanel::top("header").exact_height(44.0).show(ctx, |ui| header(ui, app, &t));
    if app.sidebar_open {
        egui::SidePanel::left("sidebar").exact_width(230.0).show(ctx, |ui| sidebar(ui, app, &t));
    }
    let detail_id = app.selected.clone();
    egui::CentralPanel::default().show(ctx, |ui| match app.view {
        ViewMode::Day => {
            let days = [app.anchor];
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| time_grid(ui, app, &t, &days));
        }
        ViewMode::Week => {
            let days = week_days(app.anchor);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| time_grid(ui, app, &t, &days));
        }
        ViewMode::Month => {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| month_view(ui, app, &t));
        }
        ViewMode::Agenda => agenda_view(ui, app, &t),
    });
    egui::TopBottomPanel::bottom("status").exact_height(20.0).show(ctx, |ui| {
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

    if let Some(id) = detail_id
        && let Some(ev) = app.events.iter().find(|e| e.id == id).cloned()
    {
        // The panel can outgrow the window (5 reminders + attendees + conference
        // + editor), so it scrolls instead of clipping its bottom.
        egui::SidePanel::right("detail").exact_width(268.0).show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| detail(ui, app, &t, &ev));
        });
    }
    if app.palette_open {
        palette(ctx, app, &t);
    }
    if app.quickadd_open {
        quick_add(ctx, app, &t);
    }
    if app.storage_prompt {
        storage_chooser(ctx, app, &t);
    }
    if !app.notifications.is_empty() {
        reminder_toasts(ctx, app, &t);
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

/// First-run / "Change…" modal: pick where the SQLite store lives (spec §5.4).
/// Nothing is written until the user confirms, so a fresh install stays clean
/// until the choice is made.
fn storage_chooser(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    let mut confirm = false;
    let mut cancel = false;
    egui::Window::new(
        gcalendar_i18n::tr(&app.locale, "storage.title").unwrap_or_default(),
    )
    .default_pos([320.0, 180.0])
    .collapsible(false)
    .resizable(false)
    .show(ctx, |ui| {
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
    } else if cancel && app.data_dir.is_none() {
        // No store chosen: keep running on the in-memory demo snapshot but stop
        // asking on every frame.
        app.storage_prompt = false;
        app.status_line = app.build_status_line();
    }
}

// ------------------------------------------------------------------ header

fn header(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    ui.horizontal(|ui| {
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "app.title").unwrap_or_default(), 16.0, t.accent));
        ui.separator();
        for (mode, key) in [
            (ViewMode::Day, "view.day"),
            (ViewMode::Week, "view.week"),
            (ViewMode::Month, "view.month"),
            (ViewMode::Agenda, "view.agenda"),
        ] {
            let name = gcalendar_i18n::tr(&app.locale, key).unwrap_or_default();
            if ui.selectable_label(app.view == mode, name).clicked() {
                app.view = mode;
            }
        }
        ui.separator();
        if ui.button(txt(gcalendar_i18n::tr(&app.locale, "today").unwrap_or_default(), 12.0, t.accent)).clicked() {
            // Today in the display timezone, same rule as the `T` shortcut.
            app.anchor =
                gcalendar_core::policy::local_date(app.display_tz.as_deref(), &Utc::now());
        }
        if ui
            .button("‹")
            .on_hover_text(gcalendar_i18n::tr(&app.locale, "nav.prev").unwrap_or_default())
            .clicked()
        {
            app.shift(-1);
        }
        if ui
            .button("›")
            .on_hover_text(gcalendar_i18n::tr(&app.locale, "nav.next").unwrap_or_default())
            .clicked()
        {
            app.shift(1);
        }
        ui.add(
            egui::Label::new(txt(period_title(app), 12.0, t.text2)).truncate(),
        );
        ui.separator();
        // Narrow windows shrink the search box instead of clipping the buttons.
        let search_w = (ui.available_width() * 0.22).clamp(90.0, 170.0);
        let resp = ui.add(
            egui::TextEdit::singleline(&mut app.palette_query)
                .hint_text(gcalendar_i18n::tr(&app.locale, "search").unwrap_or_default())
                .desired_width(search_w),
        );
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            app.palette_open = true;
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button(txt(gcalendar_i18n::tr(&app.locale, "sync_now").unwrap_or_default(), 11.0, t.accent)).clicked() {
                app.start_sync();
            }
            if ui
                .small_button(if app.dark { "◐" } else { "◑" })
                .on_hover_text(gcalendar_i18n::tr(&app.locale, "panel.theme").unwrap_or_default())
                .clicked()
            {
                app.dark = !app.dark;
                install(&ui.ctx().clone(), app.dark);
            }
            if ui
                .small_button("☰")
                .on_hover_text(gcalendar_i18n::tr(&app.locale, "panel.sidebar").unwrap_or_default())
                .clicked()
            {
                app.sidebar_open = !app.sidebar_open;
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
        return fmt_day_year(&app.locale, fd);
    }
    format!("{} – {}", fmt_day_year(&app.locale, fd), fmt_day_year(&app.locale, td))
}

fn fmt_day(tag: &str, d: NaiveDate) -> String {
    let dt = Utc.from_utc_datetime(&d.and_hms_opt(0, 0, 0).unwrap());
    gcalendar_i18n::format_datetime(tag, &dt, gcalendar_i18n::DateFormat::Short)
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Day + short year for the period header (week ranges can span two years).
/// The short date form already carries the year, so no extra suffix is added.
fn fmt_day_year(tag: &str, d: NaiveDate) -> String {
    fmt_day(tag, d)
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
        ViewMode::Agenda => (
            app.anchor,
            app.anchor + chrono::Duration::days((app.agenda_days - 1).max(0)),
        ),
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

fn sidebar(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(3.0);
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "accounts").unwrap_or_default(), 12.0, t.text));
        if ui
            .selectable_label(app.selected_account.is_none(), gcalendar_i18n::tr(&app.locale, "all_accounts").unwrap_or_default())
            .clicked()
        {
            app.selected_account = None;
        }
        for a in &app.accounts {
            let id = Some(a.id.clone());
            let title = a.display_name.clone().unwrap_or_else(|| a.account_email.clone());
            let row = ui.horizontal(|ui| {
                ui.label(txt(if a.is_primary { "●" } else { "○" }, 10.0, t.accent));
                ui.selectable_label(app.selected_account == id, title).clicked()
            });
            if row.inner && app.selected_account != id {
                app.selected_account = id;
            }
        }
        // account actions share the catalog with the tray (§5.7); wrap so a
        // narrow sidebar or expanded pseudo-locale never widens the panel
        ui.horizontal_wrapped(|ui| {
            if ui
                .button(gcalendar_i18n::tr(&app.locale, "add_account").unwrap_or_default())
                .clicked()
            {
                app.start_login();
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
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "panel.calendars").unwrap_or_default(), 12.0, t.text));
        let idx: Vec<usize> = app.calendars.iter().enumerate().map(|(i, _)| i).collect();        for i in idx {
            let acc = app.selected_account.clone();
            let c = &app.calendars[i];
            if let Some(a) = &acc
                && c.account_id != *a
            {
                continue;
            }
            let dot = palette_color(Some((i % 11 + 1) as u8), t);
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(10.0, 10.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 3.5, dot);
                let mut sel = app.calendars[i].is_selected;
                if ui.checkbox(&mut sel, txt(app.calendars[i].summary.clone(), 12.0, t.text)).clicked() {
                    app.calendars[i].is_selected = sel;
                    // visibility is a stored preference, not a session flag
                    app.persist_calendar_selection();
                }
            });
        }

        if app.tasks_open {
            ui.add_space(5.0);
            ui.label(strong(gcalendar_i18n::tr(&app.locale, "tasks").unwrap_or_default(), 12.0, t.text));
            let lists: Vec<(String, String)> = app
                .task_lists
                .iter()
                .filter(|l| app.selected_account.as_ref().map_or(true, |a| &l.account_id == a))
                .map(|l| (l.id.clone(), l.title.clone()))
                .collect();
            for (lid, title) in lists {
                ui.label(txt(title, 11.0, t.muted));
                let items: Vec<_> = app.tasks.iter().filter(|x| x.task_list_id == lid).cloned().collect();
                for task in items {
                    let mut done = task.status == TaskStatus::Completed;
                    let color = if done { t.muted } else { t.text2 };
                    if ui.checkbox(&mut done, txt(task.title, 11.0, color)).clicked() {
                        if let Some(i) = app.tasks.iter().position(|x| x.id == task.id) {
                            app.tasks[i].status =
                                if done { TaskStatus::Completed } else { TaskStatus::NeedsAction };
                            // durable: store + outbox, never memory only (FR-6)
                            let updated = app.tasks[i].clone();
                            app.persist_task_update(&updated);
                        }
                    }
                }
            }
        }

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
            app.open_storage_prompt();
        }
    });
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

fn time_grid(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, days: &[NaiveDate]) {
    let tz = app.display_tz.clone();
    let tz_ref = tz.as_deref();
    let (from, to) = range(app);
    let occ = app.occurrences(from, to);
    let n = days.len().max(1);
    let gutter = 52.0f32;
    let header_h = 20.0;
    let start_min = FIRST_HOUR * 60;
    let end_min = (LAST_HOUR + 1) * 60;
    let grid_h = (end_min - start_min) as f32 / 60.0 * HOUR_PX;

    // All-day strip (only when needed): first chip per day + "+N" overflow.
    let mut all_day_lines: Vec<Option<String>> = vec![None; n];
    for (i, d) in days.iter().enumerate() {
        let mut labels: Vec<String> = Vec::new();
        for (ev, st) in &occ {
            if !ev.all_day {
                continue;
            }
            let sd = gcalendar_core::policy::local_date(tz_ref, st);
            let end_raw = ev.end - chrono::Duration::seconds(1);
            let ed = gcalendar_core::policy::local_date(tz_ref, &end_raw.max(*st));
            if *d >= sd && *d <= ed {
                labels.push(ev.summary.clone());
            }
        }
        if let Some(first) = labels.first() {
            let extra = if labels.len() > 1 {
                format!(" +{}", labels.len() - 1)
            } else {
                String::new()
            };
            all_day_lines[i] = Some(format!("{first}{extra}"));
        }
    }
    let has_all_day = all_day_lines.iter().any(Option::is_some);
    let all_day_h = if has_all_day { 20.0 } else { 0.0 };

    let width = ui.available_width().max(320.0);
    let total = Vec2::new(width, header_h + all_day_h + grid_h + 6.0);
    let (rect, _) = ui.allocate_exact_size(total, Sense::click());
    let p = ui.painter().clone();
    let col_w = ((rect.width() - gutter) / n as f32).max(38.0);
    let now = Utc::now();
    let today = gcalendar_core::policy::local_date(tz_ref, &now);

    for (i, d) in days.iter().enumerate() {
        let x = rect.left() + gutter + i as f32 * col_w + col_w / 2.0;
        let is_today = *d == today;
        p.text(
            Pos2::new(x, rect.top() + 5.0),
            egui::Align2::CENTER_TOP,
            format!("{} {}", gcalendar_i18n::weekday_name(&app.locale, d), d.day()),
            FontId::monospace(11.0),
            if is_today { t.accent } else { t.muted },
        );
    }

    let strip_top = rect.top() + header_h;
    if has_all_day {
        let strip =
            Rect::from_min_size(Pos2::new(rect.left(), strip_top), Vec2::new(rect.width(), all_day_h));
        p.rect_filled(strip, 0.0, t.surface);
        p.line(
            vec![Pos2::new(rect.left(), strip.bottom()), Pos2::new(rect.right(), strip.bottom())],
            Stroke::new(1.0_f32, t.grid),
        );
        for (i, line) in all_day_lines.iter().enumerate() {
            let Some(text) = line else { continue };
            let x0 = rect.left() + gutter + i as f32 * col_w + 3.0;
            let chip = Rect::from_min_size(
                Pos2::new(x0, strip_top + 3.0),
                Vec2::new((col_w - 6.0).max(20.0), 14.0),
            );
            p.rect_filled(chip, 3.0, t.accent_container);
            let max_chars = ((chip.width() - 6.0) / 5.4).max(3.0) as usize;
            p.text(
                Pos2::new(chip.left() + 3.0, chip.center().y),
                egui::Align2::LEFT_CENTER,
                clip_text(text, max_chars),
                FontId::proportional(10.0),
                t.on_accent_container,
            );
        }
    }

    let top = strip_top + all_day_h;
    let grid = Rect::from_min_size(Pos2::new(rect.left(), top), Vec2::new(rect.width(), grid_h));
    p.rect_filled(grid, 0.0, t.canvas);

    for h in 0..=(LAST_HOUR - FIRST_HOUR) {
        let y = top + h as f32 * HOUR_PX;
        p.line(vec![Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0_f32, t.grid));
        p.text(
            Pos2::new(rect.left() + gutter - 5.0, y + 2.0),
            egui::Align2::RIGHT_TOP,
            hour_label(app, FIRST_HOUR + h),
            FontId::monospace(10.0),
            t.muted,
        );
    }
    for i in 0..=n {
        let x = rect.left() + gutter + i as f32 * col_w;
        p.line(vec![Pos2::new(x, top), Pos2::new(x, grid.bottom())], Stroke::new(1.0_f32, t.grid));
    }

    // "Now" line in the display zone.
    let now_local = gcalendar_core::policy::local_naive(tz_ref, &now);
    let mins = now_local.hour() * 60 + now_local.minute();
    if (start_min..=end_min).contains(&mins) {
        let y = top + (mins - start_min) as f32 / 60.0 * HOUR_PX;
        p.line(vec![Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.5_f32, t.now));
    }

    for (i, d) in days.iter().enumerate() {
        let x0 = rect.left() + gutter + i as f32 * col_w + 2.0;
        // Only occurrences that intersect the visible 06:00–23:00 grid; the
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
        let lane_input: Vec<(Event, DateTime<Utc>)> =
            visible.iter().map(|(ev, st, _, _)| (ev.clone(), *st)).collect();
        let lanes = assign_lanes(&lane_input);
        let lane_count = lanes.iter().copied().max().map(|m| m + 1).unwrap_or(1).max(1);
        for (idx, (ev, st, sm, en)) in visible.iter().enumerate() {
            let y0 = top + (sm - start_min as f32) / 60.0 * HOUR_PX;
            let y1 = top + (en - start_min as f32) / 60.0 * HOUR_PX;
            let lane_w = (col_w - 4.0) / lane_count as f32;
            let card = Rect::from_min_size(
                Pos2::new(x0 + lanes[idx] as f32 * lane_w, y0),
                Vec2::new(
                    (lane_w - 2.0).max(24.0),
                    (y1 - y0).clamp(14.0, (grid.bottom() - y0).max(14.0)),
                ),
            );
            let id = ui.id().with(("card", i, idx, ev.id.as_str()));
            draw_card(ui, app, t, card, ev, st, id);
        }
    }
}

fn draw_card(
    ui: &mut egui::Ui,
    app: &mut GCalendarApp,
    t: &Tokens,
    card: Rect,
    ev: &Event,
    st: &DateTime<Utc>,
    id: egui::Id,
) -> () {
    // Narrow columns (week view at the minimum window width) drop the time
    // prefix so the title stays readable instead of collapsing to "9:00 S…".
    let label = if card.width() < 74.0 {
        ev.summary.clone()
    } else {
        format!("{} {}", app.hm(st), ev.summary)
    };
    let max_chars = ((card.width() - 8.0) / 5.3).max(4.0) as usize;
    let p = ui.painter();
    let fill = palette_color(ev.color_id, t);
    let soft = if app.dark { fill.linear_multiply(0.35) } else { fill.linear_multiply(0.92) };
    p.rect_filled(card, 4.0, soft);
    p.rect_stroke(card, 4.0, Stroke::new(1.0_f32, fill), egui::StrokeKind::Inside);
    // Readable on every palette colour: dark text on light fills, white on dark.
    let fg = if app.dark {
        t.text
    } else {
        on_palette(fill, t)
    };
    p.text(
        Pos2::new(card.left() + 4.0, card.top() + 3.0),
        egui::Align2::LEFT_TOP,
        clip_text(&label, max_chars),
        // Monospace: the software rasterizer samples the proportional atlas
        // unreliably, and tabular figures suit a time grid anyway.
        FontId::monospace(10.0),
        fg,
    );
    let resp = ui.interact(card, id, Sense::click());
    if resp.clicked() {
        app.selected = Some(ev.id.clone());
        app.editor_open = true;
    }
}

/// Side-by-side lanes for overlapping cards (the stacked/cascading layout).
fn assign_lanes(items: &[(Event, DateTime<Utc>)]) -> Vec<usize> {
    let intervals: Vec<(DateTime<Utc>, DateTime<Utc>)> =
        items.iter().map(|(e, st)| (*st, e.end.max(*st))).collect();
    let mut lanes = vec![0usize; items.len()];
    for (i, j) in detect_overlap(&intervals) {
        if i < lanes.len() && j < lanes.len() && lanes[i] == lanes[j] {
            lanes[j] = lanes[i] + 1;
        }
    }
    lanes
}

fn short_weekday(tag: &str, d: &NaiveDate) -> String {
    gcalendar_i18n::weekday_name(tag, d).to_string()
}

// ------------------------------------------------------------------- month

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
            for i in 0..7i64 {
                let d = base + chrono::Duration::days(i);
                ui.add(egui::Label::new(txt(short_weekday(&app.locale, &d), 10.0, t.muted)).truncate());
            }
            ui.end_row();
            for i in 0..cells {
                let d = base + chrono::Duration::days(i);
                let in_month = d.month() == first.month();
                let is_today = d == today;
                let mut lines: Vec<String> = Vec::new();
                if let Some(items) = occ_map.get(&d) {
                    for (e, st) in items.iter().take(3) {
                        let prefix = if e.all_day {
                            String::new()
                        } else {
                            format!("{} ", app.hm(st))
                        };
                        lines.push(format!("{prefix}{}", e.summary));
                    }
                    if items.len() > 3 {
                        lines.push(format!("+{}", items.len() - 3));
                    }
                }
                let frame = Frame::NONE
                    .fill(if is_today { t.hover } else { t.canvas })
                    .stroke(Stroke::new(1.0_f32, t.grid))
                    .inner_margin(4.0)
                    .corner_radius(4.0);
                let id = ui.id().with(("month", i));
                let ir = frame.show(ui, |ui| {
                    ui.set_min_width(col_w - 8.0);
                    ui.set_max_width(col_w - 8.0);
                    ui.label(num(
                        d.day().to_string(),
                        if is_today { 13.0 } else { 11.0 },
                        if is_today {
                            t.accent
                        } else if in_month {
                            t.text
                        } else {
                            t.muted
                        },
                    ));
                    for line in lines {
                        let color = if in_month { t.text2 } else { t.muted };
                        ui.add(egui::Label::new(num(line, 10.0, color)).truncate());
                    }
                });
                let resp = ui.interact(ir.response.rect, id, Sense::click());
                if resp.clicked() {
                    app.anchor = d;
                    app.view = ViewMode::Day;
                }
                if (i + 1) % 7 == 0 {
                    ui.end_row();
                }
            }
        });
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

fn agenda_view(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens) {
    let (from, to) = range(app);
    let occ = app.occurrences(from, to);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "events").unwrap_or_default(), 12.0, t.accent));
        if occ.is_empty() {
            ui.label(txt(gcalendar_i18n::tr(&app.locale, "no_events").unwrap_or_default(), 13.0, t.muted));
        }
        let mut last: Option<NaiveDate> = None;
        for (ev, st) in occ {
            let d = gcalendar_core::policy::local_date(app.display_tz.as_deref(), &st);
            if last != Some(d) {
                ui.label(strong(fmt_day(&app.locale, d), 12.0, t.accent));
                last = Some(d);
            }
            let fill = palette_color(ev.color_id, t);
            let (rect, resp) =
                ui.allocate_at_least(Vec2::new(ui.available_width(), 18.0), Sense::click());
            if resp.clicked() {
                app.selected = Some(ev.id.clone());
                app.editor_open = true;
            }
            let p = ui.painter();
            p.circle_filled(Pos2::new(rect.left() + 5.0, rect.center().y), 3.0, fill);
            p.text(
                Pos2::new(rect.left() + 14.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                format!("{}  {} · {}", app.hm(&st), ev.summary, duration_label(app, &ev)),
                FontId::proportional(12.0),
                t.text,
            );
        }
        ui.add_space(6.0);
        ui.label(strong(gcalendar_i18n::tr(&app.locale, "tasks").unwrap_or_default(), 12.0, t.accent));
        for task in app
            .tasks
            .iter()
            .filter(|x| x.status == TaskStatus::NeedsAction)
            .filter(|x| app.selected_account.as_ref().map_or(true, |a| &x.account_id == a))
            .filter(|x| x.due.map_or(false, |du| du >= from && du <= to))
        {
            ui.label(txt(format!("☐ {}", task.title), 12.0, t.text2));
        }
    });
}

fn duration_label(app: &GCalendarApp, ev: &Event) -> String {
    let m = ev.end.signed_duration_since(ev.start).num_minutes().max(0);
    let unit = gcalendar_i18n::tr(&app.locale, "minutes_short").unwrap_or_default();
    format!("{m} {unit}")
}

// ------------------------------------------------------------------ detail

fn detail(ui: &mut egui::Ui, app: &mut GCalendarApp, t: &Tokens, ev: &Event) {
    ui.add_space(3.0);
    ui.label(strong(ev.summary.clone(), 14.0, t.text));
    if ev.all_day {
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "quickadd.all_day").unwrap_or_default(), 12.0, t.muted));
    } else {
        ui.label(txt(format!("{} – {}", app.hm(&ev.start), app.hm(&ev.end)), 12.0, t.text2));
    }
    if let Some(c) = app.calendars.iter().find(|c| c.id == ev.calendar_id) {
        ui.label(txt(format!("{} · {}", c.summary, c.time_zone.clone().unwrap_or_default()), 11.0, t.muted));
    }
    if let Some(rr) = &ev.rrule {
        ui.monospace(rr);
        ui.label(txt(gcalendar_i18n::tr(&app.locale, "rrule.scope").unwrap_or_default(), 11.0, t.muted));
    }
    for (ri, r) in ev.reminders.iter().enumerate() {
        ui.horizontal(|ui| {
            ui.label(txt(
                format!(
                    "{} {} · {}",
                    r.amount,
                    unit_name(app, r.unit),
                    gcalendar_i18n::tr(
                        &app.locale,
                        if r.method == gcalendar_core::models::ReminderMethod::Email {
                            "reminder.email"
                        } else {
                            "reminder.popup"
                        }
                    )
                    .unwrap_or_default()
                ),
                11.0,
                t.muted,
            ));
            if ui
                .small_button(txt(gcalendar_i18n::tr(&app.locale, "snooze").unwrap_or_default(), 11.0, t.accent))
                .clicked()
            {
                // one ladder step per press: 1 → 5 → 10 → 30 minutes, stored
                // per dedupe key so the ladder survives a restart (FR-8).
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
    for a in &ev.attendees {
        let status = a
            .response_status
            .as_deref()
            .map(|s| response_status_label(&app.locale, s))
            .unwrap_or_default();
        let name = a.display_name.clone().unwrap_or_else(|| a.email.clone());
        ui.label(txt(
            if status.is_empty() { format!("• {name}") } else { format!("• {name} · {status}") },
            11.0,
            t.text2,
        ));
    }
    for c in &ev.conferences {
        ui.horizontal(|ui| {
            ui.label(txt(c.name.clone(), 11.0, t.muted));
            if ui
                .small_button(txt(gcalendar_i18n::tr(&app.locale, "join").unwrap_or_default(), 11.0, t.accent))
                .clicked()
            {
                // only https conference links are opened (no javascript:/file:)
                if crate::open_https(&c.entry_point) {
                    app.status_line =
                        gcalendar_i18n::fmt_msg(&gcalendar_i18n::tr(&app.locale, "sync.done").unwrap_or_default(), &[&c.name, ""]);
                }
            }
        });
    }
    if let Some(loc) = &ev.location {
        ui.label(txt(format!("{}: {}", gcalendar_i18n::tr(&app.locale, "location").unwrap_or_default(), loc), 11.0, t.text2));
        if let Some(u) = ev.maps_url() {
            ui.add(egui::Label::new(egui::RichText::new(u.as_str()).monospace()).wrap());
            if ui
                .small_button(txt(gcalendar_i18n::tr(&app.locale, "open_map").unwrap_or_default(), 11.0, t.accent))
                .clicked()
            {
                crate::open_browser(&u);
            }
        }
    }
    ui.separator();
    if let Some(i) = app.events.iter().position(|e| e.id == ev.id) {
        let mut summary = app.events[i].summary.clone();
        if ui
            .add(
                egui::TextEdit::singleline(&mut summary)
                    .hint_text(gcalendar_i18n::tr(&app.locale, "editor.summary").unwrap_or_default()),
            )
            .changed()
        {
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
        ui.horizontal(|ui| {
            for n in 1..=11u8 {
                let label = if color == n { "●" } else { "○" };
                if ui
                    .selectable_label(color == n, label)
                    .on_hover_text(color_name(&app.locale, n))
                    .clicked()
                {
                    color = n;
                    app.events[i].color_id = Some(n);
                    let updated = app.events[i].clone();
                    app.persist_event_update(&updated);
                }
            }
        });
    }
    let motion = match app.animation {
        crate::MotionMode::Full => "motion.full",
        crate::MotionMode::Minimal => "motion.minimal",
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
}

/// Google palette colour name for the swatch hover/accessible label.
fn color_name(locale: &str, n: u8) -> String {
    gcalendar_i18n::tr(locale, &format!("color.{n}"))
        .unwrap_or_else(|| n.to_string())
}

/// Text colour that stays readable on a saturated Google palette fill: dark
/// text on the light colours, white on the dark ones.
fn on_palette(fill: Color32, _t: &Tokens) -> Color32 {
    let lum = 0.299 * fill.r() as f32 + 0.587 * fill.g() as f32 + 0.114 * fill.b() as f32;
    if lum > 150.0 {
        Color32::from_rgb(0x1F, 0x1F, 0x1F)
    } else {
        Color32::from_rgb(0xFF, 0xFF, 0xFF)
    }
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

/// Attendee response status → localized label (Google sends `needsAction`,
/// `accepted`, `declined`, `tentative`).
fn response_status_label(locale: &str, status: &str) -> String {
    let key = match status.trim().to_ascii_lowercase().as_str() {
        "accepted" => "response.accepted",
        "declined" => "response.declined",
        "tentative" => "response.tentative",
        "needsaction" | "" => "response.needs_action",
        _ => return status.to_string(),
    };
    gcalendar_i18n::tr(locale, key).unwrap_or_else(|| status.to_string())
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

fn palette(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    egui::Window::new(gcalendar_i18n::tr(&app.locale, "search").unwrap_or_default())
        .default_pos([300.0, 60.0])
        .show(ctx, |ui| {
            let q = app.palette_query.to_lowercase();
            // FR-15: the palette must not leak another account's data.
            let hits: Vec<(String, String)> = app
                .events
                .iter()
                .filter(|e| e.deleted_at.is_none())
                .filter(|e| {
                    app.selected_account
                        .as_ref()
                        .map_or(true, |sel| &e.account_id == sel)
                })
                .filter(|e| q.is_empty() || e.summary.to_lowercase().contains(&q))
                .map(|e| (e.id.clone(), e.summary.clone()))
                .collect();
            for (id, text) in hits.into_iter().take(9) {
                if ui.button(txt(text, 12.0, t.text)).clicked() {
                    app.selected = Some(id);
                    app.editor_open = true;
                    app.palette_open = false;
                }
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
        });
}

fn quick_add(ctx: &egui::Context, app: &mut GCalendarApp, t: &Tokens) {
    egui::Window::new(gcalendar_i18n::tr(&app.locale, "quickadd").unwrap_or_default())
        .default_pos([380.0, 120.0])
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (mode, key) in [
                    (QuickAddMode::TimeRange, "quickadd.time"),
                    (QuickAddMode::AllDay, "quickadd.all_day"),
                    (QuickAddMode::Task, "quickadd.task"),
                ] {
                    if ui
                        .selectable_label(
                            app.quickadd_mode == mode,
                            gcalendar_i18n::tr(&app.locale, key).unwrap_or_default(),
                        )
                        .clicked()
                    {
                        app.quickadd_mode = mode;
                    }
                }
            });
            ui.horizontal(|ui| {
                for a in &app.accounts {
                    if ui
                        .selectable_label(
                            app.quickadd_account.as_deref() == Some(a.id.as_str()),
                            a.display_name.clone().unwrap_or_default(),
                        )
                        .clicked()
                    {
                        app.quickadd_account = Some(a.id.clone());
                    }
                }
            });
            ui.add(
                egui::TextEdit::singleline(&mut app.quickadd_text)
                    .hint_text(gcalendar_i18n::tr(&app.locale, "native.placeholder").unwrap_or_default()),
            );
            if ui
                .button(txt(gcalendar_i18n::tr(&app.locale, "quickadd.enter").unwrap_or_default(), 12.0, t.accent))
                .clicked()
            {
                submit_quick_add(app);
            }
            ui.label(txt(
                gcalendar_i18n::fmt_msg(
                    &gcalendar_i18n::tr(&app.locale, "sync.pending").unwrap_or_default(),
                    &[&app.events.iter().filter(|e| e.deleted_at.is_none() && e.external_id.is_none()).count().to_string()],
                ),
                11.0,
                t.muted,
            ));
        });
}

fn submit_quick_add(app: &mut GCalendarApp) {
    let text = app.quickadd_text.trim().to_string();
    if text.is_empty() {
        app.quickadd_open = false;
        return;
    }
    let acc = app
        .quickadd_account
        .clone()
        .or_else(|| app.selected_account.clone())
        .or_else(|| app.default_account_id.clone())
        .unwrap_or_else(|| data::WORK.to_string());
    let now = Utc::now();
    let calendar = app
        .calendars
        .iter()
        .find(|c| c.account_id == acc)
        .map(|c| c.id.clone())
        .unwrap_or_else(|| "cal-local".to_string());
    let id = format!("local-{}", now.timestamp_millis());
    let mut e = Event {
        id: id.clone(),
        account_id: acc.clone(),
        calendar_id: calendar,
        external_id: None,
        source_key: None,
        summary: text.clone(),
        description: None,
        location: None,
        start: now,
        end: now + chrono::Duration::minutes(app.snap(30)),
        all_day: false,
        start_timezone: app.display_tz.clone(),
        end_timezone: app.display_tz.clone(),
        rrule: None,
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
                notes: None,
                status: TaskStatus::NeedsAction,
                due: Some(now),
                parent_task_id: None,
                position: None,
                etag: None,
                deleted_at: None,
            };
            app.persist_task(&task);
            app.tasks.push(task);
        }
        mode => {
            if mode == QuickAddMode::AllDay {
                e.all_day = true;
                // Anchor on midnight of *today in the display zone*, so an
                // all-day entry never lands on the wrong day near midnight.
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
            app.persist_event(&e);
            app.events.push(e);
            app.selected = Some(id);
        }
    }
    app.quickadd_text.clear();
    app.quickadd_open = false;
    app.status_line = app.build_status_line();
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
