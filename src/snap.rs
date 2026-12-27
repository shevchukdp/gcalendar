//! Minimal software rasterizer for `--screenshot <file.png>`.
//!
//! The eframe/GL frame is replayed into a fresh `egui::Context`, the shapes are
//! tessellated with the same tessellator the GPU backend uses, and the triangles
//! are filled here (nearest-neighbour sampling of the font atlas, premultiplied
//! source-over blend). No GL context is required, so the capture is byte-stable.

use std::collections::HashMap;

use eframe::egui::{self, Color32, Pos2, Rect, TextureId};

use crate::ui;
use crate::GCalendarApp;

struct Tex {
    px: Vec<Color32>,
    w: usize,
    h: usize,
}

/// Rasterize the current UI into RGBA8 bytes of `size` (points, 1 pt = 1 px),
/// handing the fresh context to `setup` before the single pass runs. The
/// documentation-screenshot harness (`feature_shots` in main.rs) uses it to
/// seed egui-persisted modal state — the Share-calendar modal lives in the
/// context's persisted data, which a plain [`capture`] cannot reach.
pub fn capture_with_setup(
    app: &mut GCalendarApp,
    size: [f32; 2],
    setup: &dyn Fn(&egui::Context),
) -> Vec<u8> {
    let ctx = egui::Context::default();
    ui::install(&ctx, app.dark);
    setup(&ctx);

    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(Rect::from_min_size(Pos2::ZERO, egui::Vec2::new(size[0], size[1])));
    raw.time = Some(0.0);
    // The capture window IS the monitor for this frame: widgets anchored to
    // `viewport().monitor_size` (the settings drawer) land inside the shot
    // instead of the 1920×1080 unknown-monitor fallback.
    raw.viewports
        .entry(raw.viewport_id)
        .or_default()
        .monitor_size = Some(egui::Vec2::new(size[0], size[1]));

    // 0.26.0: the panel-motion family animates from wall-clock `Instant`s; a
    // one-shot capture must never land mid-slide (a shot that seeds
    // `tasks_rail_open = false` / a selection would otherwise catch the rail
    // mid-collapse and the detail panel mid-slide). Settle every surface at
    // its current state — the shots document resting UI, not transitions.
    // (The eframe `--screenshot` path renders SCREENSHOT_FRAMES frames, so its
    // animations settle on their own and needs no such step.)
    app.sidebar_anim.settle(app.sidebar_open);
    app.rail_anim.settle(app.tasks_rail_open);
    app.detail_anim.settle(app.selected.is_some());
    app.view_anim.settle(true);

    let mut out = ctx.run_ui(raw, |ui| ui::draw(ui, app));
    let ppp = out.pixels_per_point.max(0.1);
    let w = (size[0] * ppp).round() as usize;
    let h = (size[1] * ppp).round() as usize;
    if w == 0 || h == 0 {
        return Vec::new();
    }

    // egui 0.38: every texture — the font atlas included — arrives as an
    // `ImageData::Color` (0.31's `ImageData::Font` coverage buffer is gone;
    // the atlas stores glyphs as premultiplied white, exactly the format the
    // blend in `draw_tri` expects), and one texture may carry several deltas
    // per frame: a full upload first, then glyph patches (`ImageDelta::pos`).
    let mut texes: HashMap<TextureId, Tex> = HashMap::new();
    for (id, deltas) in &out.textures_delta.set {
        for delta in deltas {
            // `ImageData` has the single `Color` variant in 0.38 — an
            // irrefutable binding, no unreachable branch.
            let egui::ImageData::Color(img) = &delta.image;
            match delta.pos {
                None => {
                    let (px, res) = (img.pixels().to_vec(), img.resolution());
                    texes.insert(*id, Tex { px, w: res[0].max(1), h: res[1].max(1) });
                }
                Some(pos) => {
                    // A patch of an existing texture: blit it into place.
                    if let Some(t) = texes.get_mut(id) {
                        let pw = img.resolution()[0].max(1);
                        for (y, row) in img.pixels().chunks(pw).enumerate() {
                            for (x, c) in row.iter().enumerate() {
                                let (tx, ty) = (pos[0] + x, pos[1] + y);
                                if tx < t.w && ty < t.h {
                                    t.px[ty * t.w + tx] = *c;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // `TexturesDelta` debug-asserts on drop while deltas are unapplied.
    out.textures_delta.clear();

    let canvas = if app.dark {
        Color32::from_rgb(0x13, 0x13, 0x14)
    } else {
        Color32::from_rgb(0xFF, 0xFF, 0xFF)
    };
    if std::env::var("GCAL_SNAP_DEBUG").is_ok() {
        for (id, t) in &texes {
            eprintln!("tex {id:?} {}x{} first_px={:?}", t.w, t.h, t.px.first());
            if let Ok(path) = std::env::var("GCAL_SNAP_ATLAS") {
                let rgba: Vec<u8> = t
                    .px
                    .iter()
                    .flat_map(|c| [c.r(), c.g(), c.b(), c.a()])
                    .collect();
                if let Some(png) = encode_png(t.w, t.h, &rgba) {
                    let _ = std::fs::write(&path, png);
                }
            }
        }
    }
    let mut buf = vec![canvas; w * h];

    for cp in ctx.tessellate(out.shapes, ppp) {
        if let egui::epaint::Primitive::Mesh(mesh) = &cp.primitive {
            let clip = clamp(&cp.clip_rect, w, h);
            let tex = texes.get(&mesh.texture_id);
            if std::env::var("GCAL_SNAP_DEBUG").is_ok() {
                let zero = mesh
                    .vertices
                    .iter()
                    .filter(|v| v.uv.x == 0.0 && v.uv.y == 0.0)
                    .count();
                eprintln!(
                    "mesh tex={:?} verts={} zero_uv={} col={:?} clip={:?}",
                    mesh.texture_id,
                    mesh.vertices.len(),
                    zero,
                    mesh.vertices[0].color,
                    cp.clip_rect,
                );
            }
            for tri in mesh.indices.chunks_exact(3) {
                let a = mesh.vertices[tri[0] as usize];
                let b = mesh.vertices[tri[1] as usize];
                let c = mesh.vertices[tri[2] as usize];
                draw_tri(&a, &b, &c, tex, clip, w, h, ppp, &mut buf);
            }
        }
    }

    let mut rgba = Vec::with_capacity(buf.len() * 4);
    for c in &buf {
        rgba.extend_from_slice(&c.to_array());
    }
    rgba
}

/// Rasterize the current UI into RGBA8 bytes of `size` (points, 1 pt = 1 px).
pub fn capture(app: &mut GCalendarApp, size: [f32; 2]) -> Vec<u8> {
    capture_with_setup(app, size, &|_| {})
}

fn clamp(r: &Rect, w: usize, h: usize) -> (i32, i32, i32, i32) {
    if !r.is_finite() {
        return (0, 0, 0, 0);
    }
    let x0 = r.min.x.max(0.0).min(w as f32) as i32;
    let y0 = r.min.y.max(0.0).min(h as f32) as i32;
    let x1 = r.max.x.max(0.0).min(w as f32) as i32;
    let y1 = r.max.y.max(0.0).min(h as f32) as i32;
    (x0, y0, x1.max(x0), y1.max(y0))
}

fn sample(tex: Option<&Tex>, uv: Pos2) -> Color32 {
    // WHITE_UV: flat-filled shapes use uv (0,0), which the atlas keeps opaque white.
    if uv.x == 0.0 && uv.y == 0.0 {
        return Color32::from_rgb(255, 255, 255);
    }
    match tex {
        Some(t) => {
            let x = ((uv.x * t.w as f32) as usize).min(t.w - 1);
            let y = ((uv.y * t.h as f32) as usize).min(t.h - 1);
            t.px[y * t.w + x]
        }
        None => Color32::from_rgb(255, 255, 255),
    }
}

fn draw_tri(
    a: &egui::epaint::Vertex,
    b: &egui::epaint::Vertex,
    c: &egui::epaint::Vertex,
    tex: Option<&Tex>,
    clip: (i32, i32, i32, i32),
    w: usize,
    _h: usize,
    ppp: f32,
    buf: &mut [Color32],
) {
    let pa = (a.pos.x * ppp, a.pos.y * ppp);
    let pb = (b.pos.x * ppp, b.pos.y * ppp);
    let pc = (c.pos.x * ppp, c.pos.y * ppp);

    let den = (pb.1 - pc.1) * (pa.0 - pc.0) + (pc.0 - pb.0) * (pa.1 - pc.1);
    if den.abs() < 1e-6 {
        return;
    }

    let min_x = pa.0.min(pb.0).min(pc.0).floor().max(clip.0 as f32) as i32;
    let max_x = pa.0.max(pb.0).max(pc.0).ceil().min(clip.2 as f32) as i32;
    let min_y = pa.1.min(pb.1).min(pc.1).floor().max(clip.1 as f32) as i32;
    let max_y = pa.1.max(pb.1).max(pc.1).ceil().min(clip.3 as f32) as i32;

    let col = a.color;
    for y in min_y..max_y {
        for x in min_x..max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let l1 = ((pb.1 - pc.1) * (px - pc.0) + (pc.0 - pb.0) * (py - pc.1)) / den;
            let l2 = ((pc.1 - pa.1) * (px - pc.0) + (pa.0 - pc.0) * (py - pc.1)) / den;
            let l3 = 1.0 - l1 - l2;
            if l1 < -1e-4 || l2 < -1e-4 || l3 < -1e-4 {
                continue;
            }
            let uv = Pos2::new(
                l1 * a.uv.x + l2 * b.uv.x + l3 * c.uv.x,
                l1 * a.uv.y + l2 * b.uv.y + l3 * c.uv.y,
            );
            let t = sample(tex, uv);
            // componentwise multiply, then premultiplied source-over
            let ta = t.a() as f32 / 255.0;
            let ca = col.a() as f32 / 255.0;
            let a = ta * ca;
            let r = t.r() as f32 / 255.0 * col.r() as f32 / 255.0 * ca;
            let g = t.g() as f32 / 255.0 * col.g() as f32 / 255.0 * ca;
            let bl = t.b() as f32 / 255.0 * col.b() as f32 / 255.0 * ca;
            let dst = buf[(y as usize) * w + x as usize];
            let inv = 1.0 - a;
            let mix = |s: f32, d: u8| ((s + d as f32 / 255.0 * inv) * 255.0 + 0.5) as u8;
            buf[(y as usize) * w + x as usize] = Color32::from_rgba_premultiplied(
                mix(r, dst.r()),
                mix(g, dst.g()),
                mix(bl, dst.b()),
                (a * 255.0 + 0.5) as u8,
            );
        }
    }
}

/// Encode RGBA8 bytes as PNG.
pub fn encode_png(w: usize, h: usize, rgba: &[u8]) -> Option<Vec<u8>> {
    let mut out: Vec<u8> = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, w as u32, h as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().ok()?;
        writer.write_image_data(rgba).ok()?;
    }
    Some(out)
}
