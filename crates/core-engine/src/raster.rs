use crate::Annotation;
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use platform_api::{PhysicalRect, RgbaImage};
use std::sync::OnceLock;

#[inline]
fn blend_pixel(img: &mut RgbaImage, x: i32, y: i32, color: [u8; 4], coverage: f32) {
    if x < 0 || y < 0 || x >= img.width as i32 || y >= img.height as i32 {
        return;
    }
    let alpha = (color[3] as f32 / 255.0) * coverage.clamp(0.0, 1.0);
    if alpha <= 0.001 {
        return;
    }
    let dst = img.get_pixel(x as u32, y as u32);
    let inv = 1.0 - alpha;
    let r = (color[0] as f32 * alpha + dst[0] as f32 * inv).round() as u8;
    let g = (color[1] as f32 * alpha + dst[1] as f32 * inv).round() as u8;
    let b = (color[2] as f32 * alpha + dst[2] as f32 * inv).round() as u8;
    img.set_pixel(x as u32, y as u32, [r, g, b, 255]);
}

pub fn draw_annotation(img: &mut RgbaImage, ann: &Annotation) {
    match ann {
        Annotation::Rect {
            rect,
            color,
            stroke_width,
            filled,
        } => draw_rect(img, *rect, *color, *stroke_width, *filled),
        Annotation::Ellipse {
            rect,
            color,
            stroke_width,
            filled,
        } => draw_ellipse(img, *rect, *color, *stroke_width, *filled),
        Annotation::Line {
            start,
            end,
            color,
            stroke_width,
        } => draw_thick_line(img, *start, *end, *color, *stroke_width),
        Annotation::Arrow {
            start,
            end,
            color,
            stroke_width,
        } => draw_arrow(img, *start, *end, *color, *stroke_width),
        Annotation::Freehand {
            points,
            color,
            stroke_width,
        } => {
            if points.len() == 1 {
                draw_filled_circle(img, points[0].0, points[0].1, stroke_width * 0.5, *color);
            } else {
                for seg in points.windows(2) {
                    draw_thick_line(img, seg[0], seg[1], *color, *stroke_width);
                }
            }
        }
        Annotation::Highlighter {
            points,
            color,
            stroke_width,
        } => {
            draw_highlighter_stroke(img, points, *color, *stroke_width);
        }
        Annotation::Text {
            x,
            y,
            content,
            color,
            font_size,
        } => draw_text(img, *x, *y, content, *color, *font_size),
        Annotation::StepTag {
            cx,
            cy,
            number,
            bg_color,
            text_color,
            radius,
        } => {
            // Subtle drop shadow + crisp white ring + solid fill + true glyph-centered number
            draw_filled_circle(img, *cx, *cy + radius * 0.14, *radius + 2.2, [0, 0, 0, 72]);
            draw_filled_circle(img, *cx, *cy, *radius + 2.0, [255, 255, 255, 245]);
            draw_filled_circle(img, *cx, *cy, *radius, *bg_color);
            let label = number.to_string();
            let font_size = if label.len() >= 2 {
                radius * 1.15
            } else {
                radius * 1.38
            };
            draw_text_centered(img, *cx, *cy, &label, *text_color, font_size);
        }
        Annotation::Redaction(_) | Annotation::WatermarkRegion(_) | Annotation::Spotlight { .. } => {}
    }
}

/// Dims all pixels outside `spotlights` with a smooth dark veil and draws a crisp bright rim around each spotlight.
pub fn apply_spotlights(img: &mut RgbaImage, spotlights: &[PhysicalRect]) {
    if spotlights.is_empty() {
        return;
    }
    let w = img.width as i32;
    let h = img.height as i32;
    for y in 0..h {
        for x in 0..w {
            let inside = spotlights
                .iter()
                .any(|r| x >= r.x && x < r.right() && y >= r.y && y < r.bottom());
            if !inside {
                let px = img.get_pixel(x as u32, y as u32);
                img.set_pixel(
                    x as u32,
                    y as u32,
                    [
                        ((px[0] as u32 * 46) / 100) as u8,
                        ((px[1] as u32 * 46) / 100) as u8,
                        ((px[2] as u32 * 46) / 100) as u8,
                        255,
                    ],
                );
            }
        }
    }
    for &r in spotlights {
        draw_rect(img, r, [255, 255, 255, 210], 2.0, false);
    }
}

fn draw_highlighter_stroke(
    img: &mut RgbaImage,
    points: &[(f32, f32)],
    color: [u8; 4],
    stroke_width: f32,
) {
    if points.is_empty() {
        return;
    }
    let half = (stroke_width * 0.5).max(4.0);
    let pad = half.ceil() as i32 + 2;
    let mut min_x = f32::MAX;
    let mut min_y = f32::MAX;
    let mut max_x = f32::MIN;
    let mut max_y = f32::MIN;
    for &(px, py) in points {
        min_x = min_x.min(px);
        min_y = min_y.min(py);
        max_x = max_x.max(px);
        max_y = max_y.max(py);
    }
    let x0 = (min_x.floor() as i32 - pad).max(0);
    let y0 = (min_y.floor() as i32 - pad).max(0);
    let x1 = (max_x.ceil() as i32 + pad).min(img.width as i32 - 1);
    let y1 = (max_y.ceil() as i32 + pad).min(img.height as i32 - 1);
    let tint_alpha = (color[3] as f32 / 255.0).clamp(0.15, 0.55);

    // Single-pass distance-field highlighter so overlapping segments NEVER double-darken!
    for y in y0..=y1 {
        let py = y as f32 + 0.5;
        for x in x0..=x1 {
            let px = x as f32 + 0.5;
            let mut min_d = f32::MAX;
            if points.len() == 1 {
                min_d = (px - points[0].0).hypot(py - points[0].1);
            } else {
                for seg in points.windows(2) {
                    let dx = seg[1].0 - seg[0].0;
                    let dy = seg[1].1 - seg[0].1;
                    let lsq = dx * dx + dy * dy;
                    let t = if lsq < 1e-4 {
                        0.0
                    } else {
                        (((px - seg[0].0) * dx + (py - seg[0].1) * dy) / lsq).clamp(0.0, 1.0)
                    };
                    let cx = seg[0].0 + t * dx;
                    let cy = seg[0].1 + t * dy;
                    min_d = min_d.min((px - cx).hypot(py - cy));
                }
            }
            let cov = (half + 0.5 - min_d).clamp(0.0, 1.0);
            if cov > 0.001 {
                // Multiply-tinted highlight preserves crisp black text underneath!
                let dst = img.get_pixel(x as u32, y as u32);
                let a = tint_alpha * cov;
                let mr = (dst[0] as f32 * color[0] as f32) / 255.0;
                let mg = (dst[1] as f32 * color[1] as f32) / 255.0;
                let mb = (dst[2] as f32 * color[2] as f32) / 255.0;
                let r = (dst[0] as f32 * (1.0 - a) + (mr * 0.72 + color[0] as f32 * 0.28) * a).round() as u8;
                let g = (dst[1] as f32 * (1.0 - a) + (mg * 0.72 + color[1] as f32 * 0.28) * a).round() as u8;
                let b = (dst[2] as f32 * (1.0 - a) + (mb * 0.72 + color[2] as f32 * 0.28) * a).round() as u8;
                img.set_pixel(x as u32, y as u32, [r, g, b, 255]);
            }
        }
    }
}

fn draw_rect(
    img: &mut RgbaImage,
    rect: PhysicalRect,
    color: [u8; 4],
    stroke_width: f32,
    filled: bool,
) {
    if rect.is_empty() {
        return;
    }
    if filled {
        let clamped = rect.clamp_to(img.width, img.height);
        for y in clamped.y..clamped.bottom() {
            for x in clamped.x..clamped.right() {
                blend_pixel(img, x, y, color, 1.0);
            }
        }
        return;
    }
    let t = stroke_width.round().max(1.0) as i32;
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right();
    let y1 = rect.bottom();
    for y in y0..y1 {
        for x in x0..x1 {
            let on_edge = x < x0 + t || x >= x1 - t || y < y0 + t || y >= y1 - t;
            if on_edge {
                blend_pixel(img, x, y, color, 1.0);
            }
        }
    }
}

fn draw_ellipse(
    img: &mut RgbaImage,
    rect: PhysicalRect,
    color: [u8; 4],
    stroke_width: f32,
    filled: bool,
) {
    if rect.width < 2 || rect.height < 2 {
        return;
    }
    let rx = rect.width as f32 * 0.5;
    let ry = rect.height as f32 * 0.5;
    let cx = rect.x as f32 + rx;
    let cy = rect.y as f32 + ry;
    let pad = stroke_width.ceil() as i32 + 2;

    for y in (rect.y - pad)..(rect.bottom() + pad) {
        for x in (rect.x - pad)..(rect.right() + pad) {
            let dx = (x as f32 + 0.5 - cx) / rx;
            let dy = (y as f32 + 0.5 - cy) / ry;
            let dist_norm = (dx * dx + dy * dy).sqrt();
            // Convert normalized distance to approximate pixel distance from boundary
            let avg_r = 0.5 * (rx + ry);
            let px_dist = (dist_norm - 1.0) * avg_r;
            if filled {
                let cov = (0.5 - px_dist).clamp(0.0, 1.0);
                blend_pixel(img, x, y, color, cov);
            } else {
                let half = stroke_width * 0.5;
                let cov = (half + 0.5 - px_dist.abs()).clamp(0.0, 1.0);
                blend_pixel(img, x, y, color, cov);
            }
        }
    }
}

fn draw_filled_circle(img: &mut RgbaImage, cx: f32, cy: f32, radius: f32, color: [u8; 4]) {
    let min_x = (cx - radius - 1.0).floor() as i32;
    let max_x = (cx + radius + 1.0).ceil() as i32;
    let min_y = (cy - radius - 1.0).floor() as i32;
    let max_y = (cy + radius + 1.0).ceil() as i32;
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let d = ((x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy)) - radius;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            blend_pixel(img, x, y, color, cov);
        }
    }
}

fn draw_thick_line(
    img: &mut RgbaImage,
    start: (f32, f32),
    end: (f32, f32),
    color: [u8; 4],
    stroke_width: f32,
) {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len_sq = dx * dx + dy * dy;
    let half = (stroke_width * 0.5).max(0.75);
    let pad = half.ceil() as i32 + 2;

    let min_x = start.0.min(end.0).floor() as i32 - pad;
    let max_x = start.0.max(end.0).ceil() as i32 + pad;
    let min_y = start.1.min(end.1).floor() as i32 - pad;
    let max_y = start.1.max(end.1).ceil() as i32 + pad;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if len_sq < 1e-4 {
                0.0
            } else {
                (((px - start.0) * dx + (py - start.1) * dy) / len_sq).clamp(0.0, 1.0)
            };
            let cx = start.0 + t * dx;
            let cy = start.1 + t * dy;
            let d = (px - cx).hypot(py - cy) - half;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            blend_pixel(img, x, y, color, cov);
        }
    }
}

fn draw_tapered_shaft(
    img: &mut RgbaImage,
    start: (f32, f32),
    end: (f32, f32),
    r0: f32,
    r1: f32,
    color: [u8; 4],
) {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len_sq = dx * dx + dy * dy;
    let pad = r0.max(r1).ceil() as i32 + 2;

    let min_x = start.0.min(end.0).floor() as i32 - pad;
    let max_x = start.0.max(end.0).ceil() as i32 + pad;
    let min_y = start.1.min(end.1).floor() as i32 - pad;
    let max_y = start.1.max(end.1).ceil() as i32 + pad;

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let t = if len_sq < 1e-4 {
                0.0
            } else {
                (((px - start.0) * dx + (py - start.1) * dy) / len_sq).clamp(0.0, 1.0)
            };
            let cx = start.0 + t * dx;
            let cy = start.1 + t * dy;
            let r = r0 + (r1 - r0) * t;
            let d = (px - cx).hypot(py - cy) - r;
            let cov = (0.5 - d).clamp(0.0, 1.0);
            blend_pixel(img, x, y, color, cov);
        }
    }
}

fn draw_arrow(
    img: &mut RgbaImage,
    start: (f32, f32),
    end: (f32, f32),
    color: [u8; 4],
    stroke_width: f32,
) {
    let dx = end.0 - start.0;
    let dy = end.1 - start.1;
    let len = dx.hypot(dy);
    if len < 2.0 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (stroke_width * 4.4).max(17.0).min(len * 0.58);
    let head_w = head_len * 0.48;
    let notch_depth = head_len * 0.78;

    let neck = (end.0 - ux * notch_depth, end.1 - uy * notch_depth);
    let base_x = end.0 - ux * head_len;
    let base_y = end.1 - uy * head_len;
    let wing1 = (base_x - uy * head_w, base_y + ux * head_w);
    let wing2 = (base_x + uy * head_w, base_y - ux * head_w);

    let r0 = (stroke_width * 0.28).max(1.0);
    let r1 = (stroke_width * 0.62).max(2.0);

    // Soft drop shadow for clean contrast on both light and dark UIs
    let sh = (0.0, (stroke_width * 0.35).clamp(1.0, 3.0));
    let shadow_col = [0, 0, 0, 68];
    draw_tapered_shaft(
        img,
        (start.0 + sh.0, start.1 + sh.1),
        (neck.0 + sh.0, neck.1 + sh.1),
        r0 + 0.8,
        r1 + 0.8,
        shadow_col,
    );
    draw_filled_triangle_aa(
        img,
        (end.0 + sh.0, end.1 + sh.1),
        (wing1.0 + sh.0, wing1.1 + sh.1),
        (neck.0 + sh.0, neck.1 + sh.1),
        shadow_col,
    );
    draw_filled_triangle_aa(
        img,
        (end.0 + sh.0, end.1 + sh.1),
        (neck.0 + sh.0, neck.1 + sh.1),
        (wing2.0 + sh.0, wing2.1 + sh.1),
        shadow_col,
    );

    // Crisp tapered shaft + sleek notched arrowhead (two AA triangles)
    draw_tapered_shaft(img, start, neck, r0, r1, color);
    draw_filled_triangle_aa(img, end, wing1, neck, color);
    draw_filled_triangle_aa(img, end, neck, wing2, color);
}

fn draw_filled_triangle_aa(
    img: &mut RgbaImage,
    a: (f32, f32),
    b: (f32, f32),
    c: (f32, f32),
    color: [u8; 4],
) {
    let min_x = a.0.min(b.0).min(c.0).floor() as i32 - 2;
    let max_x = a.0.max(b.0).max(c.0).ceil() as i32 + 2;
    let min_y = a.1.min(b.1).min(c.1).floor() as i32 - 2;
    let max_y = a.1.max(b.1).max(c.1).ceil() as i32 + 2;

    let edge = |p0: (f32, f32), p1: (f32, f32), p: (f32, f32)| -> f32 {
        (p.0 - p0.0) * (p1.1 - p0.1) - (p.1 - p0.1) * (p1.0 - p0.0)
    };
    let area = edge(a, b, c);
    if area.abs() < 1e-4 {
        return;
    }
    let sign = area.signum();
    let len_bc = (c.0 - b.0).hypot(c.1 - b.1).max(1e-4);
    let len_ca = (a.0 - c.0).hypot(a.1 - c.1).max(1e-4);
    let len_ab = (b.0 - a.0).hypot(b.1 - a.1).max(1e-4);

    for y in min_y..=max_y {
        for x in min_x..=max_x {
            let p = (x as f32 + 0.5, y as f32 + 0.5);
            let d0 = (edge(b, c, p) * sign) / len_bc;
            let d1 = (edge(c, a, p) * sign) / len_ca;
            let d2 = (edge(a, b, p) * sign) / len_ab;
            let min_d = d0.min(d1).min(d2);
            let cov = (min_d + 0.5).clamp(0.0, 1.0);
            if cov > 0.001 {
                blend_pixel(img, x, y, color, cov);
            }
        }
    }
}

fn system_font_bytes() -> Option<&'static [u8]> {
    static FONT_DATA: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    FONT_DATA
        .get_or_init(|| {
            let candidates = [
                "/System/Library/Fonts/PingFang.ttc",
                "/System/Library/Fonts/Supplemental/Arial Unicode.ttf",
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

fn draw_text_centered(
    img: &mut RgbaImage,
    cx: f32,
    cy: f32,
    content: &str,
    color: [u8; 4],
    font_size: f32,
) {
    let Some(bytes) = system_font_bytes() else {
        return;
    };
    let Ok(font) = FontRef::try_from_slice(bytes) else {
        return;
    };
    let scale = PxScale::from(font_size.max(10.0));
    let scaled = font.as_scaled(scale);

    let mut pen_x = 0.0f32;
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    let mut glyphs = Vec::new();
    for ch in content.chars() {
        let gid = scaled.glyph_id(ch);
        let g = gid.with_scale_and_position(scale, ab_glyph::point(pen_x, 0.0));
        if let Some(outlined) = font.outline_glyph(g) {
            let b = outlined.px_bounds();
            min_x = min_x.min(b.min.x);
            max_x = max_x.max(b.max.x);
            min_y = min_y.min(b.min.y);
            max_y = max_y.max(b.max.y);
            glyphs.push(outlined);
        }
        pen_x += scaled.h_advance(gid);
    }
    if glyphs.is_empty() {
        return;
    }
    let ox = cx - (min_x + max_x) * 0.5;
    let oy = cy - (min_y + max_y) * 0.5;
    for outlined in glyphs {
        let b = outlined.px_bounds();
        let bx = (b.min.x + ox).round() as i32;
        let by = (b.min.y + oy).round() as i32;
        outlined.draw(|gx, gy, cov| {
            blend_pixel(img, bx + gx as i32, by + gy as i32, color, cov);
        });
    }
}

fn draw_text(
    img: &mut RgbaImage,
    x: f32,
    y: f32,
    content: &str,
    color: [u8; 4],
    font_size: f32,
) {
    let Some(bytes) = system_font_bytes() else {
        return;
    };
    let Ok(font) = FontRef::try_from_slice(bytes) else {
        return;
    };
    let scale = PxScale::from(font_size.max(10.0));
    let scaled = font.as_scaled(scale);

    let mut pen_x = x;
    let mut pen_y = y + scaled.ascent();

    for ch in content.chars() {
        if ch == '\n' {
            pen_x = x;
            pen_y += scaled.height() * 1.2;
            continue;
        }
        let glyph_id = scaled.glyph_id(ch);
        let glyph = glyph_id.with_scale_and_position(scale, ab_glyph::point(pen_x, pen_y));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, cov| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                blend_pixel(img, px, py, color, cov);
            });
        }
        pen_x += scaled.h_advance(glyph_id);
    }
}
