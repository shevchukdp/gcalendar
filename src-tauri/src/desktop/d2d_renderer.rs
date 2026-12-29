#![cfg(windows)]

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
    D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, D2D1_ELLIPSE, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_ROUNDED_RECT, D2D1CreateFactory, ID2D1Factory1,
    ID2D1HwndRenderTarget,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_FEATURE, DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_NORMAL,
    DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_RANGE, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP, DWriteCreateFactory, IDWriteFactory, IDWriteInlineObject,
    IDWriteTextFormat, IDWriteTextLayout, IDWriteTypography,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::core::{PCWSTR, w};

use crate::models::TaskbarRenderModel;

#[derive(Debug, Clone, Copy)]
pub enum D2dRenderSurface {
    TaskbarSlot { is_dark: bool, hovered: bool },
    FloatingPill { is_dark: bool, hovered: bool },
}

pub struct D2dRenderer {
    d2d_factory: ID2D1Factory1,
    dwrite_factory: IDWriteFactory,
    render_target: Option<ID2D1HwndRenderTarget>,
    primary_format: IDWriteTextFormat,
    secondary_format: IDWriteTextFormat,
    ellipsis_sign: Option<IDWriteInlineObject>,
    typography: Option<IDWriteTypography>,
}

impl D2dRenderer {
    pub fn new() -> Result<Self, String> {
        unsafe {
            let d2d_factory: ID2D1Factory1 =
                D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
                    .map_err(|e| format!("D2D1CreateFactory failed: {e}"))?;

            let dwrite_factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?;

            let primary_format = dwrite_factory
                .CreateTextFormat(
                    w!("Segoe UI Variable Text"),
                    None,
                    DWRITE_FONT_WEIGHT_SEMI_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    12.5,
                    w!(""),
                )
                .map_err(|e| format!("CreateTextFormat primary failed: {e}"))?;

            let secondary_format = dwrite_factory
                .CreateTextFormat(
                    w!("Segoe UI Variable Text"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    10.5,
                    w!(""),
                )
                .map_err(|e| format!("CreateTextFormat secondary failed: {e}"))?;

            let ellipsis_sign = dwrite_factory
                .CreateEllipsisTrimmingSign(&primary_format)
                .ok();

            let trimming = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            for fmt in [&primary_format, &secondary_format] {
                let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
                let _ = fmt.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING);
                let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
                let _ = fmt.SetTrimming(&trimming, ellipsis_sign.as_ref());
            }

            let typography = dwrite_factory.CreateTypography().ok();
            if let Some(ref typo) = typography {
                let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE {
                    nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES,
                    parameter: 1,
                });
            }

            Ok(Self {
                d2d_factory,
                dwrite_factory,
                render_target: None,
                primary_format,
                secondary_format,
                ellipsis_sign,
                typography,
            })
        }
    }

    pub fn invalidate_target(&mut self) {
        self.render_target = None;
    }

    fn ensure_target(
        &mut self,
        hwnd: HWND,
        pixel_w: u32,
        pixel_h: u32,
        dpi: u32,
    ) -> Result<ID2D1HwndRenderTarget, String> {
        let safe_w = pixel_w.max(1);
        let safe_h = pixel_h.max(1);
        let dpi_f = (dpi.max(96)) as f32;

        if let Some(ref rt) = self.render_target {
            unsafe {
                if rt.GetHwnd() == hwnd {
                    let _ = rt.Resize(&D2D_SIZE_U {
                        width: safe_w,
                        height: safe_h,
                    });
                    rt.SetDpi(dpi_f, dpi_f);
                    return Ok(rt.clone());
                }
            }
            self.render_target = None;
        }

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: dpi_f,
            dpiY: dpi_f,
            ..Default::default()
        };
        let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U {
                width: safe_w,
                height: safe_h,
            },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };

        let rt = unsafe {
            self.d2d_factory
                .CreateHwndRenderTarget(&rt_props, &hwnd_props)
                .map_err(|e| format!("CreateHwndRenderTarget failed: {e}"))?
        };
        self.render_target = Some(rt.clone());
        Ok(rt)
    }

    fn create_layout(
        &self,
        text: &str,
        format: &IDWriteTextFormat,
        max_w: f32,
        max_h: f32,
    ) -> Option<IDWriteTextLayout> {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let len = utf16.len() as u32;
        let layout = unsafe {
            self.dwrite_factory
                .CreateTextLayout(&utf16, format, max_w.max(8.0), max_h.max(8.0))
                .ok()?
        };
        if let (Some(typo), true) = (&self.typography, len > 0) {
            unsafe {
                let _ = layout.SetTypography(
                    typo,
                    DWRITE_TEXT_RANGE {
                        startPosition: 0,
                        length: len,
                    },
                );
            }
        }
        let trimming = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        unsafe {
            let _ = layout.SetTrimming(&trimming, self.ellipsis_sign.as_ref());
        }
        Some(layout)
    }

    pub fn paint(
        &mut self,
        hwnd: HWND,
        pixel_w: u32,
        pixel_h: u32,
        dpi: u32,
        model: &TaskbarRenderModel,
        surface: D2dRenderSurface,
    ) {
        let Ok(rt) = self.ensure_target(hwnd, pixel_w, pixel_h, dpi) else {
            return;
        };

        let scale = (dpi.max(96) as f32) / 96.0;
        let dip_w = (pixel_w.max(1) as f32) / scale;
        let dip_h = (pixel_h.max(1) as f32) / scale;

        let (is_dark, hovered, is_floating) = match surface {
            D2dRenderSurface::TaskbarSlot { is_dark, hovered } => (is_dark, hovered, false),
            D2dRenderSurface::FloatingPill { is_dark, hovered } => (is_dark, hovered, true),
        };

        let bg_color = match (is_floating, is_dark) {
            (false, true) => rgb(0x1C, 0x1C, 0x1C),
            (false, false) => rgb(0xF3, 0xF3, 0xF3),
            (true, true) => rgb(0x28, 0x2A, 0x2C),
            (true, false) => rgb(0xFF, 0xFF, 0xFF),
        };
        let card_color = match (is_floating, is_dark, hovered) {
            (false, true, true) => rgb(0x2D, 0x2E, 0x30),
            (false, true, false) => rgb(0x23, 0x24, 0x26),
            (false, false, true) => rgb(0xE6, 0xE8, 0xEC),
            (false, false, false) => rgb(0xEA, 0xED, 0xF2),
            (true, true, true) => rgb(0x33, 0x36, 0x39),
            (true, true, false) => rgb(0x28, 0x2A, 0x2C),
            (true, false, true) => rgb(0xF1, 0xF3, 0xF4),
            (true, false, false) => rgb(0xFF, 0xFF, 0xFF),
        };
        let border_color = if is_dark {
            rgb(0x3C, 0x40, 0x43)
        } else {
            rgb(0xDA, 0xDC, 0xE0)
        };
        let text_primary = if is_dark {
            rgb(0xE3, 0xE3, 0xE3)
        } else {
            rgb(0x1F, 0x1F, 0x1F)
        };
        let text_secondary = if is_dark {
            rgb(0xC4, 0xC7, 0xC5)
        } else {
            rgb(0x44, 0x47, 0x46)
        };
        let dot_color = if model.is_live {
            if is_dark {
                rgb(0xF2, 0x8B, 0x82)
            } else {
                rgb(0xEA, 0x43, 0x35)
            }
        } else if model.is_urgent {
            if is_dark {
                rgb(0xFB, 0xBC, 0x04)
            } else {
                rgb(0xE3, 0x74, 0x00)
            }
        } else {
            parse_hex_color(&model.accent_hex)
        };

        unsafe {
            rt.BeginDraw();
            let _ = rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            rt.Clear(Some(&bg_color));

            let pad = if is_floating { 1.0 } else { 3.0 };
            let radius = if is_floating { 12.0 } else { 7.0 };
            let pill_rect = D2D_RECT_F {
                left: pad,
                top: pad,
                right: (dip_w - pad).max(pad + 4.0),
                bottom: (dip_h - pad).max(pad + 4.0),
            };
            let rounded = D2D1_ROUNDED_RECT {
                rect: pill_rect,
                radiusX: radius,
                radiusY: radius,
            };

            if let Ok(card_brush) = rt.CreateSolidColorBrush(&card_color, None) {
                rt.FillRoundedRectangle(&rounded, &card_brush);
            }
            if is_floating {
                if let Ok(border_brush) = rt.CreateSolidColorBrush(&border_color, None) {
                    rt.DrawRoundedRectangle(&rounded, &border_brush, 1.0, None);
                }
            }

            // Status indicator dot
            let dot_x = pad + 12.0;
            let dot_y = dip_h * 0.5;
            if model.is_live || model.is_urgent {
                let halo_color = D2D1_COLOR_F {
                    r: dot_color.r,
                    g: dot_color.g,
                    b: dot_color.b,
                    a: 0.24,
                };
                if let Ok(halo_brush) = rt.CreateSolidColorBrush(&halo_color, None) {
                    let mut halo = D2D1_ELLIPSE::default();
                    halo.point.X = dot_x;
                    halo.point.Y = dot_y;
                    halo.radiusX = 7.0;
                    halo.radiusY = 7.0;
                    rt.FillEllipse(&halo, &halo_brush);
                }
            }
            if let Ok(dot_brush) = rt.CreateSolidColorBrush(&dot_color, None) {
                let mut dot = D2D1_ELLIPSE::default();
                dot.point.X = dot_x;
                dot.point.Y = dot_y;
                dot.radiusX = 4.0;
                dot.radiusY = 4.0;
                rt.FillEllipse(&dot, &dot_brush);
            }

            // Text layout
            let text_left = dot_x + 11.0;
            let text_right = (dip_w - pad - 10.0).max(text_left + 12.0);
            let avail_w = text_right - text_left;
            let two_line = dip_h >= 38.0 && !model.secondary_text.is_empty() && avail_w >= 90.0;

            if two_line {
                let primary_h = 18.0;
                let secondary_h = 14.0;
                let top_y = ((dip_h - (primary_h + secondary_h)) * 0.5).max(3.0);

                if let (Some(p_layout), Ok(p_brush)) = (
                    self.create_layout(&model.primary_text, &self.primary_format, avail_w, primary_h),
                    rt.CreateSolidColorBrush(&text_primary, None),
                ) {
                    let mut origin = D2D1_ELLIPSE::default().point;
                    origin.X = text_left;
                    origin.Y = top_y;
                    rt.DrawTextLayout(
                        origin,
                        &p_layout,
                        &p_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }

                if let (Some(s_layout), Ok(s_brush)) = (
                    self.create_layout(
                        &model.secondary_text,
                        &self.secondary_format,
                        avail_w,
                        secondary_h,
                    ),
                    rt.CreateSolidColorBrush(&text_secondary, None),
                ) {
                    let mut origin = D2D1_ELLIPSE::default().point;
                    origin.X = text_left;
                    origin.Y = top_y + primary_h - 1.0;
                    rt.DrawTextLayout(
                        origin,
                        &s_layout,
                        &s_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            } else {
                let line_h = (dip_h - 6.0).max(16.0);
                let top_y = (dip_h - line_h) * 0.5;
                if let (Some(p_layout), Ok(p_brush)) = (
                    self.create_layout(&model.primary_text, &self.primary_format, avail_w, line_h),
                    rt.CreateSolidColorBrush(&text_primary, None),
                ) {
                    let mut origin = D2D1_ELLIPSE::default().point;
                    origin.X = text_left;
                    origin.Y = top_y;
                    rt.DrawTextLayout(
                        origin,
                        &p_layout,
                        &p_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                    );
                }
            }

            if rt.EndDraw(None, None).is_err() {
                self.invalidate_target();
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    }
}

pub fn utf16_z(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn with_pcwstr<F, R>(text: &str, f: F) -> R
where
    F: FnOnce(PCWSTR) -> R,
{
    let buf = utf16_z(text);
    f(PCWSTR(buf.as_ptr()))
}

fn rgb(r: u8, g: u8, b: u8) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: 1.0,
    }
}

fn parse_hex_color(hex: &str) -> D2D1_COLOR_F {
    let cleaned = hex.trim().trim_start_matches('#');
    if cleaned.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&cleaned[0..2], 16),
            u8::from_str_radix(&cleaned[2..4], 16),
            u8::from_str_radix(&cleaned[4..6], 16),
        ) {
            return rgb(r, g, b);
        }
    }
    rgb(0x1A, 0x73, 0xE8)
}
