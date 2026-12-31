use crate::template::expand_template;
use crate::{
    FooterTheme, ImageWatermarkLayout, RegionWatermark, WatermarkAnchor, WatermarkBadgeStyle,
    WatermarkContext, WatermarkSettings, WatermarkStyle,
};
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use platform_api::{PhysicalRect, RgbaImage};
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::SystemTime;

fn system_font_bytes() -> Option<&'static [u8]> {
    static FONT_DATA: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    FONT_DATA
        .get_or_init(|| {
            let candidates = [
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
                "/System/Library/Fonts/Hiragino Sans GB.ttc",
                "/System/Library/Fonts/Helvetica.ttc",
                "/System/Library/Fonts/SFNS.ttf",
                "C:\\Windows\\Fonts\\msyh.ttc",
                "C:\\Windows\\Fonts\\segoeui.ttf",
            ];
            for path in candidates {
                if let Ok(bytes) = std::fs::read(path) {
                    if FontRef::try_from_slice(&bytes).is_ok() {
                        return Some(bytes);
                    }
                }
            }
            None
        })
        .as_deref()
}

/// Cached logo loader keyed by `(PathBuf, modified_time)` so 120fps preview never re-decodes PNGs.
fn load_logo_cached(path: &Path) -> Option<RgbaImage> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, (Option<SystemTime>, RgbaImage)>>> =
        OnceLock::new();
    let mtime = std::fs::metadata(path).ok().and_then(|m| m.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    {
        let guard = cache.lock().ok()?;
        if let Some((cached_mtime, img)) = guard.get(path) {
            if *cached_mtime == mtime {
                return Some(img.clone());
            }
        }
    }

    let dyn_img = image::open(path).ok()?.to_rgba8();
    let (w, h) = dyn_img.dimensions();
    if w == 0 || h == 0 {
        return None;
    }
    let rgba = RgbaImage::new(w, h, dyn_img.into_raw());
    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 8 {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), (mtime, rgba.clone()));
    }
    Some(rgba)
}

#[inline]
fn alpha_blend_over(dst: &mut RgbaImage, x: i32, y: i32, src: [u8; 4], alpha_mul: f32) {
    if x < 0 || y < 0 || x >= dst.width as i32 || y >= dst.height as i32 {
        return;
    }
    let sa = (src[3] as f32 / 255.0) * alpha_mul.clamp(0.0, 1.0);
    if sa <= 0.002 {
        return;
    }
    let d = dst.get_pixel(x as u32, y as u32);
    let da = d[3] as f32 / 255.0;
    let out_a = sa + da * (1.0 - sa);
    if out_a <= 0.001 {
        return;
    }
    let inv = da * (1.0 - sa);
    let r = ((src[0] as f32 * sa + d[0] as f32 * inv) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let g = ((src[1] as f32 * sa + d[1] as f32 * inv) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let b = ((src[2] as f32 * sa + d[2] as f32 * inv) / out_a)
        .round()
        .clamp(0.0, 255.0) as u8;
    let a = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
    dst.set_pixel(x as u32, y as u32, [r, g, b, a]);
}

/// Renders text into a tightly cropped transparent RGBA stamp (with optional 1px soft contrast halo).
fn rasterize_text_stamp(
    text: &str,
    font_size: f32,
    color: [u8; 4],
    halo_color: Option<[u8; 4]>,
) -> RgbaImage {
    let Some(bytes) = system_font_bytes() else {
        return RgbaImage::from_solid(1, 1, [0, 0, 0, 0]);
    };
    let Ok(font) = FontRef::try_from_slice(bytes) else {
        return RgbaImage::from_solid(1, 1, [0, 0, 0, 0]);
    };

    let scale = PxScale::from(font_size.max(10.0));
    let scaled = font.as_scaled(scale);
    let line_h = scaled.height() * 1.25;
    let pad = 6i32;

    // First pass: measure bounds
    let mut pen_x = 0.0f32;
    let mut pen_y = scaled.ascent();
    let mut max_w = 0.0f32;
    let mut max_h = scaled.height();
    for ch in text.chars() {
        if ch == '\n' {
            max_w = max_w.max(pen_x);
            pen_x = 0.0;
            pen_y += line_h;
            max_h = max_h.max(pen_y - scaled.descent());
            continue;
        }
        let gid = scaled.glyph_id(ch);
        pen_x += scaled.h_advance(gid);
        max_w = max_w.max(pen_x);
    }

    let w = (max_w.ceil() as i32 + pad * 2).max(2) as u32;
    let h = (max_h.ceil() as i32 + pad * 2).max(2) as u32;
    let mut stamp = RgbaImage::from_solid(w, h, [0, 0, 0, 0]);

    let draw_pass = |target: &mut RgbaImage, ox: f32, oy: f32, col: [u8; 4]| {
        let mut px_cur = pad as f32 + ox;
        let mut py_cur = pad as f32 + scaled.ascent() + oy;
        for ch in text.chars() {
            if ch == '\n' {
                px_cur = pad as f32 + ox;
                py_cur += line_h;
                continue;
            }
            let gid = scaled.glyph_id(ch);
            let glyph = gid.with_scale_and_position(scale, ab_glyph::point(px_cur, py_cur));
            if let Some(outlined) = font.outline_glyph(glyph) {
                let bounds = outlined.px_bounds();
                outlined.draw(|gx, gy, cov| {
                    let x = bounds.min.x as i32 + gx as i32;
                    let y = bounds.min.y as i32 + gy as i32;
                    alpha_blend_over(target, x, y, col, cov);
                });
            }
            px_cur += scaled.h_advance(gid);
        }
    };

    if let Some(halo) = halo_color {
        for (ox, oy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            draw_pass(&mut stamp, ox, oy, halo);
        }
    }
    draw_pass(&mut stamp, 0.0, 0.0, color);
    stamp
}

/// Resizes an RGBA logo cleanly with bilinear interpolation to fit `target_h`.
fn resize_logo_to_height(logo: &RgbaImage, target_h: u32) -> RgbaImage {
    let target_h = target_h.clamp(12, 512);
    let aspect = logo.width as f32 / logo.height.max(1) as f32;
    let target_w = ((target_h as f32 * aspect).round() as u32).clamp(12, 1024);
    if target_w == logo.width && target_h == logo.height {
        return logo.clone();
    }
    let mut out = RgbaImage::from_solid(target_w, target_h, [0, 0, 0, 0]);
    let sx_scale = logo.width as f32 / target_w as f32;
    let sy_scale = logo.height as f32 / target_h as f32;
    for y in 0..target_h {
        let fy = (y as f32 + 0.5) * sy_scale - 0.5;
        let y0 = (fy.floor() as i32).clamp(0, logo.height as i32 - 1) as u32;
        let y1 = (y0 + 1).min(logo.height - 1);
        let wy = (fy - y0 as f32).clamp(0.0, 1.0);
        for x in 0..target_w {
            let fx = (x as f32 + 0.5) * sx_scale - 0.5;
            let x0 = (fx.floor() as i32).clamp(0, logo.width as i32 - 1) as u32;
            let x1 = (x0 + 1).min(logo.width - 1);
            let wx = (fx - x0 as f32).clamp(0.0, 1.0);

            let p00 = logo.get_pixel(x0, y0);
            let p10 = logo.get_pixel(x1, y0);
            let p01 = logo.get_pixel(x0, y1);
            let p11 = logo.get_pixel(x1, y1);

            let mut res = [0u8; 4];
            for ch in 0..4 {
                let top = p00[ch] as f32 * (1.0 - wx) + p10[ch] as f32 * wx;
                let bot = p01[ch] as f32 * (1.0 - wx) + p11[ch] as f32 * wx;
                res[ch] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
            out.set_pixel(x, y, res);
        }
    }
    out
}

/// Blits `stamp` onto `dst` centered at `(cx, cy)` rotated by `angle_deg` with bilinear sampling,
/// optional `clip_rect`, and optional subtle anti-AI chroma micro-perturbation.
fn blit_stamp_rotated(
    dst: &mut RgbaImage,
    stamp: &RgbaImage,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    scale: f32,
    opacity: f32,
    clip: Option<PhysicalRect>,
    chroma_jitter_seed: Option<u64>,
) {
    let sw = stamp.width as f32;
    let sh = stamp.height as f32;
    let rad = angle_deg.to_radians();
    let cos_a = rad.cos();
    let sin_a = rad.sin();

    let half_w = (sw * scale) * 0.5;
    let half_h = (sh * scale) * 0.5;
    let bound_w = half_w * cos_a.abs() + half_h * sin_a.abs();
    let bound_h = half_w * sin_a.abs() + half_h * cos_a.abs();

    let mut min_x = (cx - bound_w).floor() as i32;
    let mut max_x = (cx + bound_w).ceil() as i32;
    let mut min_y = (cy - bound_h).floor() as i32;
    let mut max_y = (cy + bound_h).ceil() as i32;

    if let Some(c) = clip {
        min_x = min_x.max(c.x);
        min_y = min_y.max(c.y);
        max_x = max_x.min(c.right() - 1);
        max_y = max_y.min(c.bottom() - 1);
    }
    min_x = min_x.max(0);
    min_y = min_y.max(0);
    max_x = max_x.min(dst.width as i32 - 1);
    max_y = max_y.min(dst.height as i32 - 1);

    let inv_scale = 1.0 / scale.max(0.1);
    let scx = sw * 0.5;
    let scy = sh * 0.5;

    for y in min_y..=max_y {
        let dy = y as f32 - cy;
        for x in min_x..=max_x {
            let dx = x as f32 - cx;
            // Inverse rotate into stamp space
            let sx = (dx * cos_a + dy * sin_a) * inv_scale + scx;
            let sy = (-dx * sin_a + dy * cos_a) * inv_scale + scy;
            if sx < 0.0 || sy < 0.0 || sx >= sw - 1.0 || sy >= sh - 1.0 {
                continue;
            }
            let x0 = sx as u32;
            let y0 = sy as u32;
            let wx = sx - x0 as f32;
            let wy = sy - y0 as f32;
            let p00 = stamp.get_pixel(x0, y0);
            let p10 = stamp.get_pixel(x0 + 1, y0);
            let p01 = stamp.get_pixel(x0, y0 + 1);
            let p11 = stamp.get_pixel(x0 + 1, y0 + 1);

            let a_top = p00[3] as f32 * (1.0 - wx) + p10[3] as f32 * wx;
            let a_bot = p01[3] as f32 * (1.0 - wx) + p11[3] as f32 * wx;
            let a = a_top * (1.0 - wy) + a_bot * wy;
            if a <= 1.0 {
                continue;
            }

            let mut col = [0u8; 4];
            for ch in 0..3 {
                let top = p00[ch] as f32 * (1.0 - wx) + p10[ch] as f32 * wx;
                let bot = p01[ch] as f32 * (1.0 - wx) + p11[ch] as f32 * wx;
                col[ch] = (top * (1.0 - wy) + bot * wy).round().clamp(0.0, 255.0) as u8;
            }
            if let Some(seed) = chroma_jitter_seed {
                // Tiny non-periodic pixel perturbation inside watermark strokes breaks AI inpainting priors
                let h = seed
                    .wrapping_mul(0x9e3779b97f4a7c15)
                    ^ ((x as u64).wrapping_mul(0xbf58476d1ce4e5b9))
                    ^ ((y as u64).wrapping_mul(0x94d049bb133111eb));
                let jitter = ((h >> 56) as i32 % 9) - 4;
                col[0] = (col[0] as i32 + jitter).clamp(0, 255) as u8;
                col[1] = (col[1] as i32 - jitter / 2).clamp(0, 255) as u8;
                col[2] = (col[2] as i32 + jitter / 2).clamp(0, 255) as u8;
            }
            col[3] = a.round().clamp(0.0, 255.0) as u8;
            alpha_blend_over(dst, x, y, col, opacity);
        }
    }
}

fn sample_region_luma(img: &RgbaImage, cx: i32, cy: i32, half_w: i32, half_h: i32) -> f32 {
    let x0 = (cx - half_w).clamp(0, img.width.saturating_sub(1) as i32) as u32;
    let x1 = (cx + half_w).clamp(0, img.width.saturating_sub(1) as i32) as u32;
    let y0 = (cy - half_h).clamp(0, img.height.saturating_sub(1) as i32) as u32;
    let y1 = (cy + half_h).clamp(0, img.height.saturating_sub(1) as i32) as u32;
    let step_x = ((x1 - x0) / 8).max(1);
    let step_y = ((y1 - y0) / 6).max(1);
    let mut sum = 0.0f32;
    let mut n = 0u32;
    let mut y = y0;
    while y <= y1 {
        let mut x = x0;
        while x <= x1 {
            let p = img.get_pixel(x, y);
            sum += 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
            n += 1;
            x += step_x;
        }
        y += step_y;
    }
    if n == 0 { 220.0 } else { sum / n as f32 }
}

fn draw_rounded_rect_filled(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    radius: f32,
    fill: [u8; 4],
    border: Option<[u8; 4]>,
) {
    let r = radius.min(w as f32 * 0.5).min(h as f32 * 0.5);
    let x1 = x0 + w;
    let y1 = y0 + h;
    for y in y0..y1 {
        for x in x0..x1 {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let rx = (x0 as f32 + r).max(px.min(x1 as f32 - r));
            let ry = (y0 as f32 + r).max(py.min(y1 as f32 - r));
            let dist = ((px - rx).powi(2) + (py - ry).powi(2)).sqrt() - r;
            if dist <= 0.5 {
                let cov = (0.5 - dist).clamp(0.0, 1.0);
                alpha_blend_over(img, x, y, fill, cov);
                if let Some(bc) = border {
                    if dist >= -1.2 {
                        let bcov = (1.0 - (dist + 0.2).abs()).clamp(0.0, 1.0);
                        alpha_blend_over(img, x, y, bc, bcov);
                    }
                }
            }
        }
    }
}

fn seed_from_trace(trace_id: &str) -> [u8; 32] {
    let mut seed = [0u8; 32];
    let mut h: u64 = 0x517cc1b727220a95;
    for &b in trace_id.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    for (i, ch) in seed.chunks_exact_mut(8).enumerate() {
        h ^= (i as u64).wrapping_mul(0x9e3779b97f4a7c15);
        h = h.wrapping_mul(0xbf58476d1ce4e5b9);
        ch.copy_from_slice(&h.to_le_bytes());
    }
    seed
}

fn render_tiled_into(
    target: &mut RgbaImage,
    luma_source: Option<&RgbaImage>,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
    clip: Option<PhysicalRect>,
) {
    let text = expand_template(&settings.text_template, ctx);
    if text.trim().is_empty() {
        return;
    }
    let scale = ctx.scale_factor.max(1.0);
    let font_px = (settings.font_size * scale).clamp(12.0, 140.0);

    let dark_stamp = rasterize_text_stamp(
        &text,
        font_px,
        [18, 22, 32, 255],
        Some([255, 255, 255, 85]),
    );
    let light_stamp = rasterize_text_stamp(
        &text,
        font_px,
        [246, 249, 255, 255],
        Some([12, 16, 24, 95]),
    );
    let custom_stamp = rasterize_text_stamp(&text, font_px, settings.color, None);

    let spacing_mul = settings.tile_spacing.clamp(0.55, 2.2);
    let step_x = ((dark_stamp.width as f32 * 1.32) * spacing_mul).max(font_px * 3.8);
    let step_y = ((dark_stamp.height as f32 * 2.55) * spacing_mul).max(font_px * 3.2);

    let region = clip.unwrap_or_else(|| PhysicalRect::new(0, 0, target.width, target.height));
    let mut rng = ChaCha8Rng::from_seed(seed_from_trace(&ctx.trace_id));

    let cols = ((region.width as f32 / step_x).ceil() as i32) + 2;
    let rows = ((region.height as f32 / step_y).ceil() as i32) + 2;

    for row in -1..=rows {
        let row_stagger = if row % 2 != 0 { step_x * 0.5 } else { 0.0 };
        for col in -1..=cols {
            let mut cx = region.x as f32 + col as f32 * step_x + row_stagger;
            let mut cy = region.y as f32 + row as f32 * step_y;
            let mut angle = settings.angle_deg;
            let mut stamp_scale = 1.0f32;
            let mut op = settings.opacity.clamp(0.04, 0.92);
            let mut chroma_seed = None;

            if settings.anti_ai_jitter {
                cx += rng.random_range(-step_x * 0.12..=step_x * 0.12);
                cy += rng.random_range(-step_y * 0.12..=step_y * 0.12);
                angle += rng.random_range(-4.5..=4.5);
                stamp_scale = rng.random_range(0.92..=1.08);
                op = (op * rng.random_range(0.84..=1.16)).clamp(0.05, 0.92);
                chroma_seed = Some(rng.random::<u64>());
            }

            let chosen_stamp = if settings.adaptive_contrast {
                if let Some(src) = luma_source {
                    let luma = sample_region_luma(
                        src,
                        cx.round() as i32,
                        cy.round() as i32,
                        (dark_stamp.width / 3) as i32,
                        (dark_stamp.height / 2) as i32,
                    );
                    if luma > 132.0 {
                        &dark_stamp
                    } else {
                        &light_stamp
                    }
                } else {
                    // Overlay layer without background image: dual-contrast haloed neutral ink
                    &light_stamp
                }
            } else {
                &custom_stamp
            };

            blit_stamp_rotated(
                target,
                chosen_stamp,
                cx,
                cy,
                angle,
                stamp_scale,
                op,
                clip,
                chroma_seed,
            );
        }
    }
}

fn render_corner_into(
    target: &mut RgbaImage,
    luma_source: Option<&RgbaImage>,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
) {
    let text = expand_template(&settings.text_template, ctx);
    let scale = ctx.scale_factor.max(1.0);
    let font_px = (settings.font_size * scale * 0.88).clamp(12.0, 96.0);

    let logo_opt = settings
        .logo_path
        .as_deref()
        .and_then(load_logo_cached)
        .map(|l| {
            let h = (font_px * 1.45 * settings.logo_scale.clamp(0.25, 3.0))
                .round()
                .clamp(14.0, (target.height as f32 * 0.45).max(24.0)) as u32;
            resize_logo_to_height(&l, h)
        });

    if text.trim().is_empty() && logo_opt.is_none() {
        return;
    }

    let pad_x = (14.0 * scale).round() as i32;
    let pad_y = (8.0 * scale).round() as i32;
    let gap = (10.0 * scale).round() as i32;
    let margin = (20.0 * scale).round() as i32;

    // Estimate stamp color based on background under anchor
    let dark_mode_pill = if let Some(src) = luma_source {
        let sample_x = match settings.anchor {
            WatermarkAnchor::TopLeft | WatermarkAnchor::MiddleLeft | WatermarkAnchor::BottomLeft => margin + 80,
            WatermarkAnchor::TopCenter | WatermarkAnchor::Center | WatermarkAnchor::BottomCenter => (target.width / 2) as i32,
            WatermarkAnchor::TopRight | WatermarkAnchor::MiddleRight | WatermarkAnchor::BottomRight => target.width as i32 - margin - 80,
        };
        let sample_y = match settings.anchor {
            WatermarkAnchor::TopLeft | WatermarkAnchor::TopCenter | WatermarkAnchor::TopRight => margin + 24,
            WatermarkAnchor::MiddleLeft | WatermarkAnchor::Center | WatermarkAnchor::MiddleRight => (target.height / 2) as i32,
            WatermarkAnchor::BottomLeft | WatermarkAnchor::BottomCenter | WatermarkAnchor::BottomRight => target.height as i32 - margin - 24,
        };
        sample_region_luma(src, sample_x, sample_y, 70, 22) > 135.0
    } else {
        true
    };

    let text_col = if settings.adaptive_contrast {
        match settings.badge_style {
            WatermarkBadgeStyle::FrostedPill => {
                if dark_mode_pill {
                    [246, 249, 255, 255]
                } else {
                    [20, 24, 34, 255]
                }
            }
            WatermarkBadgeStyle::Minimal => {
                if dark_mode_pill {
                    [20, 24, 34, 255]
                } else {
                    [246, 249, 255, 255]
                }
            }
        }
    } else {
        settings.color
    };

    let halo = if settings.badge_style == WatermarkBadgeStyle::Minimal && settings.adaptive_contrast {
        Some(if dark_mode_pill {
            [255, 255, 255, 110]
        } else {
            [10, 14, 22, 120]
        })
    } else {
        None
    };

    let text_stamp = if text.trim().is_empty() {
        None
    } else {
        Some(rasterize_text_stamp(&text, font_px, text_col, halo))
    };

    let logo_w = logo_opt.as_ref().map(|l| l.width as i32).unwrap_or(0);
    let logo_h = logo_opt.as_ref().map(|l| l.height as i32).unwrap_or(0);
    let txt_w = text_stamp.as_ref().map(|t| t.width as i32).unwrap_or(0);
    let txt_h = text_stamp.as_ref().map(|t| t.height as i32).unwrap_or(0);

    let inner_w = logo_w + txt_w + if logo_w > 0 && txt_w > 0 { gap } else { 0 };
    let inner_h = logo_h.max(txt_h);
    let box_w = inner_w + pad_x * 2;
    let box_h = inner_h + pad_y * 2;

    let x0 = match settings.anchor {
        WatermarkAnchor::TopLeft | WatermarkAnchor::MiddleLeft | WatermarkAnchor::BottomLeft => margin,
        WatermarkAnchor::TopCenter | WatermarkAnchor::Center | WatermarkAnchor::BottomCenter => {
            ((target.width as i32) - box_w) / 2
        }
        WatermarkAnchor::TopRight | WatermarkAnchor::MiddleRight | WatermarkAnchor::BottomRight => {
            (target.width as i32) - box_w - margin
        }
    }
    .clamp(4, (target.width as i32 - box_w - 4).max(4));

    let y0 = match settings.anchor {
        WatermarkAnchor::TopLeft | WatermarkAnchor::TopCenter | WatermarkAnchor::TopRight => margin,
        WatermarkAnchor::MiddleLeft | WatermarkAnchor::Center | WatermarkAnchor::MiddleRight => {
            ((target.height as i32) - box_h) / 2
        }
        WatermarkAnchor::BottomLeft | WatermarkAnchor::BottomCenter | WatermarkAnchor::BottomRight => {
            (target.height as i32) - box_h - margin
        }
    }
    .clamp(4, (target.height as i32 - box_h - 4).max(4));

    let op = settings.opacity.clamp(0.15, 1.0);

    if settings.badge_style == WatermarkBadgeStyle::FrostedPill {
        let (fill, border) = if dark_mode_pill {
            (
                [18, 22, 30, (205.0 * op) as u8],
                [255, 255, 255, (42.0 * op) as u8],
            )
        } else {
            (
                [248, 250, 254, (220.0 * op) as u8],
                [18, 22, 30, (36.0 * op) as u8],
            )
        };
        draw_rounded_rect_filled(
            target,
            x0,
            y0,
            box_w,
            box_h,
            (box_h as f32 * 0.42).min(18.0 * scale),
            fill,
            Some(border),
        );
    }

    let mut cur_x = x0 + pad_x;
    if let Some(logo) = &logo_opt {
        let ly = y0 + (box_h - logo.height as i32) / 2;
        for py in 0..logo.height {
            for px in 0..logo.width {
                alpha_blend_over(
                    target,
                    cur_x + px as i32,
                    ly + py as i32,
                    logo.get_pixel(px, py),
                    op,
                );
            }
        }
        cur_x += logo.width as i32 + gap;
    }

    if let Some(ts) = &text_stamp {
        let ty = y0 + (box_h - ts.height as i32) / 2;
        for py in 0..ts.height {
            for px in 0..ts.width {
                alpha_blend_over(
                    target,
                    cur_x + px as i32,
                    ty + py as i32,
                    ts.get_pixel(px, py),
                    op,
                );
            }
        }
    }
}

/// Extends canvas at the bottom with a sleek Camera-EXIF / Editorial signature bar (zero content occlusion!).
fn render_footer_frame(
    img: &RgbaImage,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
) -> RgbaImage {
    let scale = ctx.scale_factor.max(1.0);
    let logo_loaded = settings.logo_path.as_deref().and_then(load_logo_cached);
    let base_bar_h = (settings.font_size * 2.55).clamp(44.0, 96.0) * scale;
    let desired_logo_h = if logo_loaded.is_some() {
        (28.0 * scale * settings.logo_scale.clamp(0.25, 3.0)).round()
    } else {
        0.0
    };
    let bar_h = base_bar_h
        .max(desired_logo_h + 20.0 * scale)
        .clamp(44.0 * scale, 180.0 * scale)
        .round() as u32;
    let new_h = img.height + bar_h;
    let (bg, sep, primary_fg, secondary_fg) = match settings.footer_theme {
        FooterTheme::Light => (
            [250, 251, 253, 255],
            [226, 230, 238, 255],
            [22, 26, 36, 255],
            [110, 118, 132, 255],
        ),
        FooterTheme::Dark => (
            [20, 22, 28, 255],
            [46, 50, 62, 255],
            [242, 245, 252, 255],
            [148, 156, 174, 255],
        ),
    };

    let mut out = RgbaImage::from_solid(img.width, new_h, bg);
    out.scale_factor = img.scale_factor;

    // Copy original screenshot verbatim to top
    let copy_bytes = (img.width as usize) * (img.height as usize) * 4;
    out.pixels[..copy_bytes].copy_from_slice(&img.pixels[..copy_bytes]);

    // 1px crisp hairline divider
    let sep_h = (scale.round() as u32).max(1);
    for y in img.height..(img.height + sep_h).min(new_h) {
        for x in 0..img.width {
            out.set_pixel(x, y, sep);
        }
    }

    let pad_x = (22.0 * scale).round() as i32;
    let mut left_x = pad_x;
    let bar_top = img.height as i32;
    let bar_h_i = bar_h as i32;

    // Left: optional PNG Logo (scales cleanly with logo_scale!)
    if let Some(logo) = logo_loaded {
        let max_logo_h = bar_h.saturating_sub((12.0 * scale).round() as u32).max(16);
        let target_h = (desired_logo_h as u32).clamp(16, max_logo_h);
        let resized = resize_logo_to_height(&logo, target_h);
        let ly = bar_top + (bar_h_i - resized.height as i32) / 2;
        for py in 0..resized.height {
            for px in 0..resized.width {
                alpha_blend_over(
                    &mut out,
                    left_x + px as i32,
                    ly + py as i32,
                    resized.get_pixel(px, py),
                    1.0,
                );
            }
        }
        left_x += resized.width as i32 + (12.0 * scale).round() as i32;
    }

    // Left: Primary signature text
    let left_text = expand_template(&settings.text_template, ctx);
    let main_font = (settings.font_size * 0.85 * scale).clamp(13.0, 48.0);
    if !left_text.trim().is_empty() {
        let ts = rasterize_text_stamp(&left_text, main_font, primary_fg, None);
        let ty = bar_top + (bar_h_i - ts.height as i32) / 2;
        for py in 0..ts.height {
            for px in 0..ts.width {
                alpha_blend_over(&mut out, left_x + px as i32, ty + py as i32, ts.get_pixel(px, py), 1.0);
            }
        }
        left_x += ts.width as i32 + (16.0 * scale).round() as i32;
    }

    // Right: EXIF metadata string (window · date time · W×H)
    let right_text = expand_template(&settings.footer_meta_template, ctx);
    let meta_font = (settings.font_size * 0.68 * scale).clamp(11.0, 36.0);
    if !right_text.trim().is_empty() {
        let ms = rasterize_text_stamp(&right_text, meta_font, secondary_fg, None);
        let rx = (out.width as i32) - pad_x - ms.width as i32;
        if rx > left_x {
            let ry = bar_top + (bar_h_i - ms.height as i32) / 2;
            for py in 0..ms.height {
                for px in 0..ms.width {
                    alpha_blend_over(&mut out, rx + px as i32, ry + py as i32, ms.get_pixel(px, py), 1.0);
                }
            }
        }
    }

    out
}

/// Renders a pure PNG image watermark (either Single anchor stamp or Anti-AI diagonal Tiled array).
fn render_image_watermark_into(
    target: &mut RgbaImage,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
    clip: Option<PhysicalRect>,
) {
    let Some(raw_logo) = settings.logo_path.as_deref().and_then(load_logo_cached) else {
        return;
    };

    let scale = ctx.scale_factor.max(1.0);
    let base_dim = (target.width.min(target.height) as f32).max(120.0);
    let desired_h = match settings.image_layout {
        ImageWatermarkLayout::Single => {
            (base_dim * 0.16 * settings.logo_scale.clamp(0.2, 3.0))
                .round()
                .clamp(20.0, (target.height as f32 * 0.85).max(24.0)) as u32
        }
        ImageWatermarkLayout::Tiled => {
            ((54.0 * scale) * settings.logo_scale.clamp(0.25, 2.5))
                .round()
                .clamp(20.0, 320.0) as u32
        }
    };
    let stamp = resize_logo_to_height(&raw_logo, desired_h);
    let op = settings.opacity.clamp(0.05, 1.0);

    match settings.image_layout {
        ImageWatermarkLayout::Single => {
            let region = clip.unwrap_or_else(|| PhysicalRect::new(0, 0, target.width, target.height));
            let margin = (22.0 * scale).round();
            let hw = stamp.width as f32 * 0.5;
            let hh = stamp.height as f32 * 0.5;

            let cx = if clip.is_some() {
                region.x as f32 + region.width as f32 * 0.5
            } else {
                match settings.anchor {
                    WatermarkAnchor::TopLeft
                    | WatermarkAnchor::MiddleLeft
                    | WatermarkAnchor::BottomLeft => region.x as f32 + margin + hw,
                    WatermarkAnchor::TopCenter
                    | WatermarkAnchor::Center
                    | WatermarkAnchor::BottomCenter => region.x as f32 + region.width as f32 * 0.5,
                    WatermarkAnchor::TopRight
                    | WatermarkAnchor::MiddleRight
                    | WatermarkAnchor::BottomRight => {
                        region.right() as f32 - margin - hw
                    }
                }
            };
            let cy = if clip.is_some() {
                region.y as f32 + region.height as f32 * 0.5
            } else {
                match settings.anchor {
                    WatermarkAnchor::TopLeft
                    | WatermarkAnchor::TopCenter
                    | WatermarkAnchor::TopRight => region.y as f32 + margin + hh,
                    WatermarkAnchor::MiddleLeft
                    | WatermarkAnchor::Center
                    | WatermarkAnchor::MiddleRight => region.y as f32 + region.height as f32 * 0.5,
                    WatermarkAnchor::BottomLeft
                    | WatermarkAnchor::BottomCenter
                    | WatermarkAnchor::BottomRight => {
                        region.bottom() as f32 - margin - hh
                    }
                }
            };

            blit_stamp_rotated(
                target,
                &stamp,
                cx,
                cy,
                settings.angle_deg,
                1.0,
                op,
                clip,
                None,
            );
        }
        ImageWatermarkLayout::Tiled => {
            let spacing_mul = settings.tile_spacing.clamp(0.55, 2.2);
            let step_x = ((stamp.width as f32 * 1.48) * spacing_mul).max(48.0 * scale);
            let step_y = ((stamp.height as f32 * 1.78) * spacing_mul).max(48.0 * scale);
            let region = clip.unwrap_or_else(|| PhysicalRect::new(0, 0, target.width, target.height));
            let mut rng = ChaCha8Rng::from_seed(seed_from_trace(&ctx.trace_id));

            let cols = ((region.width as f32 / step_x).ceil() as i32) + 2;
            let rows = ((region.height as f32 / step_y).ceil() as i32) + 2;

            for row in -1..=rows {
                let row_stagger = if row % 2 != 0 { step_x * 0.5 } else { 0.0 };
                for col in -1..=cols {
                    let mut cx = region.x as f32 + col as f32 * step_x + row_stagger;
                    let mut cy = region.y as f32 + row as f32 * step_y;
                    let mut angle = settings.angle_deg;
                    let mut s_scale = 1.0f32;
                    let mut tile_op = op;
                    let mut chroma_seed = None;

                    if settings.anti_ai_jitter {
                        cx += rng.random_range(-step_x * 0.12..=step_x * 0.12);
                        cy += rng.random_range(-step_y * 0.12..=step_y * 0.12);
                        angle += rng.random_range(-4.5..=4.5);
                        s_scale = rng.random_range(0.92..=1.08);
                        tile_op = (op * rng.random_range(0.84..=1.16)).clamp(0.05, 1.0);
                        chroma_seed = Some(rng.random::<u64>());
                    }

                    blit_stamp_rotated(
                        target,
                        &stamp,
                        cx,
                        cy,
                        angle,
                        s_scale,
                        tile_op,
                        clip,
                        chroma_seed,
                    );
                }
            }
        }
    }
}

/// Applies visible watermark(s) onto `img`, returning the watermarked output image.
/// Note: `FooterFrame` extends the canvas height cleanly below the image; all other modes preserve dimensions.
pub fn apply_visible_watermark(
    img: &RgbaImage,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
    regions: &[RegionWatermark],
) -> RgbaImage {
    let mut out = if settings.visible_enabled && settings.style == WatermarkStyle::FooterFrame {
        render_footer_frame(img, settings, ctx)
    } else {
        img.clone()
    };

    // Global visible watermark mode
    if settings.visible_enabled {
        match settings.style {
            WatermarkStyle::AntiAiTiled => {
                render_tiled_into(&mut out, Some(img), settings, ctx, None);
            }
            WatermarkStyle::ImageWatermark => {
                render_image_watermark_into(&mut out, settings, ctx, None);
            }
            WatermarkStyle::CornerStamp => {
                render_corner_into(&mut out, Some(img), settings, ctx);
            }
            WatermarkStyle::FooterFrame => {}
            WatermarkStyle::RegionStamp => {
                // If user enabled RegionStamp mode without drawing manual regions yet, stamp center-diagonal inside whole image
                if regions.is_empty() {
                    let inset_x = (img.width as f32 * 0.12) as i32;
                    let inset_y = (img.height as f32 * 0.12) as i32;
                    let box_r = PhysicalRect::new(
                        inset_x,
                        inset_y,
                        img.width.saturating_sub(inset_x as u32 * 2).max(16),
                        img.height.saturating_sub(inset_y as u32 * 2).max(16),
                    );
                    render_tiled_into(&mut out, Some(img), settings, ctx, Some(box_r));
                }
            }
        }
    }

    // Per-region manual stamp boxes (e.g. drawn directly over ID cards / contracts; supports both text & PNG seal!)
    for reg in regions {
        let mut reg_settings = settings.clone();
        if !reg.text_override.trim().is_empty() {
            reg_settings.text_template = reg.text_override.clone();
        }
        reg_settings.opacity = reg.opacity;
        reg_settings.angle_deg = reg.angle_deg;
        if settings.style == WatermarkStyle::ImageWatermark && settings.logo_path.is_some() {
            render_image_watermark_into(&mut out, &reg_settings, ctx, Some(reg.rect));
        } else {
            render_tiled_into(&mut out, Some(img), &reg_settings, ctx, Some(reg.rect));
        }
    }

    out
}

/// Renders a standalone transparent RGBA watermark overlay layer for live 60fps video recording
/// (MP4 Hardware H.264 & GIF) or GPU preview without copying the underlying framebuffer!
pub fn render_recording_watermark_overlay(
    width: u32,
    height: u32,
    scale_factor: f32,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
) -> RgbaImage {
    let mut overlay = RgbaImage::from_solid(width, height, [0, 0, 0, 0]);
    overlay.scale_factor = (scale_factor.max(1.0) * 100.0).round() as u32;
    match settings.style {
        WatermarkStyle::AntiAiTiled | WatermarkStyle::RegionStamp => {
            render_tiled_into(&mut overlay, None, settings, ctx, None);
        }
        WatermarkStyle::ImageWatermark => {
            render_image_watermark_into(&mut overlay, settings, ctx, None);
        }
        WatermarkStyle::CornerStamp | WatermarkStyle::FooterFrame => {
            // In live video recordings (fixed frame dimensions), FooterFrame degrades gracefully to a BottomRight corner pill
            let mut corner_cfg = settings.clone();
            if corner_cfg.style == WatermarkStyle::FooterFrame {
                corner_cfg.anchor = WatermarkAnchor::BottomRight;
                corner_cfg.badge_style = WatermarkBadgeStyle::FrostedPill;
                corner_cfg.opacity = 0.85;
            }
            render_corner_into(&mut overlay, None, &corner_cfg, ctx);
        }
    }
    overlay
}
