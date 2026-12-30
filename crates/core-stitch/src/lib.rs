use platform_api::{PhysicalRect, RgbaImage};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StitchConfig {
    /// Minimum normalized cross-correlation score to accept a vertical alignment (0.0..1.0).
    pub min_ncc_score: f32,
    /// Row MAD below this threshold between consecutive frames is treated as a sticky header/footer.
    pub sticky_mad_threshold: f32,
    /// Maximum vertical height (physical pixels) to prevent unbounded RAM usage.
    pub max_total_height: u32,
    /// Minimum vertical displacement in physical pixels to append new content.
    pub min_scroll_delta_px: u32,
}

impl Default for StitchConfig {
    fn default() -> Self {
        Self {
            min_ncc_score: 0.80,
            sticky_mad_threshold: 2.5,
            max_total_height: 24_000,
            min_scroll_delta_px: 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum StitchEvent {
    NoMovement,
    Appended {
        delta_y: u32,
        total_height: u32,
        confidence: f32,
    },
    IgnoredLowConfidence {
        best_score: f32,
    },
    ReachedLimit,
}

/// Real-time vertical scrolling capture stitcher with automatic sticky header/footer exclusion.
pub struct ScrollStitcher {
    config: StitchConfig,
    width: u32,
    frame_height: u32,
    scale_factor: u32,
    /// Locked sticky header height (rows at top that remain stationary).
    sticky_top: u32,
    /// Locked sticky footer height (rows at bottom that remain stationary).
    sticky_bottom: u32,
    sticky_detected: bool,
    /// Top header pixels from the first frame.
    header_pixels: Vec<u8>,
    /// Stitched scrollable body pixels (everything between sticky_top and height - sticky_bottom).
    body_pixels: Vec<u8>,
    body_height: u32,
    /// Latest full frame (used as reference for next frame & final footer).
    last_frame: RgbaImage,
}

impl ScrollStitcher {
    pub fn new(first_frame: RgbaImage, config: StitchConfig) -> Self {
        let width = first_frame.width;
        let frame_height = first_frame.height;
        let scale_factor = first_frame.scale_factor;
        let body_pixels = first_frame.pixels.clone();
        Self {
            config,
            width,
            frame_height,
            scale_factor,
            sticky_top: 0,
            sticky_bottom: 0,
            sticky_detected: false,
            header_pixels: Vec::new(),
            body_pixels,
            body_height: frame_height,
            last_frame: first_frame,
        }
    }

    pub fn current_height(&self) -> u32 {
        let header_h = self.sticky_top;
        let footer_h = self.sticky_bottom;
        header_h + self.body_height + footer_h
    }

    pub fn sticky_insets(&self) -> (u32, u32) {
        (self.sticky_top, self.sticky_bottom)
    }

    /// Pushes the next captured frame from the scrolling region and stitches any new content.
    pub fn push_frame(&mut self, frame: &RgbaImage) -> StitchEvent {
        if frame.width != self.width || frame.height != self.frame_height {
            return StitchEvent::IgnoredLowConfidence { best_score: 0.0 };
        }
        if self.current_height() >= self.config.max_total_height {
            return StitchEvent::ReachedLimit;
        }

        // Fast global check: did anything move at all?
        let global_mad = frame_mad(&self.last_frame, frame, 0, self.frame_height);
        if global_mad < self.config.sticky_mad_threshold {
            return StitchEvent::NoMovement;
        }

        // Detect sticky header and sticky footer on the first real scroll transition.
        if !self.sticky_detected {
            let (top, bottom) = detect_sticky_bars(
                &self.last_frame,
                frame,
                self.config.sticky_mad_threshold,
            );
            // Only lock sticky bars if they leave a usable scrollable ROI (>= 25% of height).
            if top + bottom + (self.frame_height / 4).max(16) < self.frame_height {
                self.sticky_top = top;
                self.sticky_bottom = bottom;
                let row_bytes = (self.width as usize) * 4;
                self.header_pixels =
                    self.last_frame.pixels[0..(top as usize) * row_bytes].to_vec();
                let body_start = (top as usize) * row_bytes;
                let body_end = ((self.frame_height - bottom) as usize) * row_bytes;
                self.body_pixels = self.last_frame.pixels[body_start..body_end].to_vec();
                self.body_height = self.frame_height - top - bottom;
            }
            self.sticky_detected = true;
        }

        let roi_top = self.sticky_top;
        let roi_bottom = self.frame_height.saturating_sub(self.sticky_bottom);
        let roi_h = roi_bottom.saturating_sub(roi_top);
        if roi_h < 16 {
            return StitchEvent::IgnoredLowConfidence { best_score: 0.0 };
        }

        // Estimate vertical scroll displacement `dy` (content moved UP by `dy` pixels).
        let Some((dy, score)) = estimate_vertical_shift(
            &self.last_frame,
            frame,
            roi_top,
            roi_bottom,
            self.config.min_scroll_delta_px,
        ) else {
            return StitchEvent::IgnoredLowConfidence { best_score: 0.0 };
        };

        if score < self.config.min_ncc_score {
            return StitchEvent::IgnoredLowConfidence { best_score: score };
        }

        if dy < self.config.min_scroll_delta_px {
            return StitchEvent::NoMovement;
        }

        let remaining_cap = self.config.max_total_height.saturating_sub(self.current_height());
        let append_rows = dy.min(roi_h).min(remaining_cap);
        if append_rows == 0 {
            return StitchEvent::ReachedLimit;
        }

        let row_bytes = (self.width as usize) * 4;
        let src_start_row = roi_bottom - append_rows;
        let start_byte = (src_start_row as usize) * row_bytes;
        let end_byte = (roi_bottom as usize) * row_bytes;
        self.body_pixels
            .extend_from_slice(&frame.pixels[start_byte..end_byte]);
        self.body_height += append_rows;
        self.last_frame = frame.clone();

        StitchEvent::Appended {
            delta_y: append_rows,
            total_height: self.current_height(),
            confidence: score,
        }
    }

    /// Produces a snapshot of the stitched image so far (including header + body + latest footer).
    pub fn snapshot(&self) -> RgbaImage {
        let row_bytes = (self.width as usize) * 4;
        let total_height = self.current_height();
        let mut out = Vec::with_capacity((total_height as usize) * row_bytes);

        if self.sticky_top > 0 {
            out.extend_from_slice(&self.header_pixels);
        }
        out.extend_from_slice(&self.body_pixels);
        if self.sticky_bottom > 0 {
            let footer_start = ((self.frame_height - self.sticky_bottom) as usize) * row_bytes;
            out.extend_from_slice(&self.last_frame.pixels[footer_start..]);
        }

        RgbaImage {
            width: self.width,
            height: total_height,
            scale_factor: self.scale_factor,
            pixels: out,
        }
    }

    pub fn finish(self) -> RgbaImage {
        self.snapshot()
    }
}

fn row_mad(a: &RgbaImage, b: &RgbaImage, y: u32, step_x: usize) -> f32 {
    let stride = (a.width as usize) * 4;
    let base = (y as usize) * stride;
    let mut sum = 0u64;
    let mut count = 0u64;
    let mut x = 0usize;
    while x < a.width as usize {
        let idx = base + x * 4;
        sum += (a.pixels[idx] as i32 - b.pixels[idx] as i32).unsigned_abs() as u64;
        sum += (a.pixels[idx + 1] as i32 - b.pixels[idx + 1] as i32).unsigned_abs() as u64;
        sum += (a.pixels[idx + 2] as i32 - b.pixels[idx + 2] as i32).unsigned_abs() as u64;
        count += 3;
        x += step_x;
    }
    if count == 0 {
        0.0
    } else {
        sum as f32 / count as f32
    }
}

fn frame_mad(a: &RgbaImage, b: &RgbaImage, y_start: u32, y_end: u32) -> f32 {
    let step_x = ((a.width / 160).max(1)) as usize;
    let step_y = ((y_end - y_start) / 96).max(1);
    let mut sum = 0.0f32;
    let mut rows = 0u32;
    let mut y = y_start;
    while y < y_end {
        sum += row_mad(a, b, y, step_x);
        rows += 1;
        y += step_y;
    }
    if rows == 0 {
        0.0
    } else {
        sum / rows as f32
    }
}

fn row_horizontal_variance(img: &RgbaImage, y: u32, step_x: usize) -> f32 {
    let stride = (img.width as usize) * 4;
    let base = (y as usize) * stride;
    let mut sum = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut n = 0.0f64;
    let mut x = 0usize;
    while x < img.width as usize {
        let idx = base + x * 4;
        let luma = 0.299 * img.pixels[idx] as f64
            + 0.587 * img.pixels[idx + 1] as f64
            + 0.114 * img.pixels[idx + 2] as f64;
        sum += luma;
        sum_sq += luma * luma;
        n += 1.0;
        x += step_x;
    }
    if n < 2.0 {
        return 0.0;
    }
    let mean = sum / n;
    (sum_sq / n - mean * mean).max(0.0) as f32
}

fn row_median_color(img: &RgbaImage, y: u32) -> [u8; 4] {
    let mut rs = [0u8; 7];
    let mut gs = [0u8; 7];
    let mut bs = [0u8; 7];
    for i in 0..7 {
        let x = ((img.width as usize * (i + 1)) / 8).min((img.width - 1) as usize) as u32;
        let px = img.get_pixel(x, y);
        rs[i] = px[0];
        gs[i] = px[1];
        bs[i] = px[2];
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    [rs[3], gs[3], bs[3], 255]
}

fn detect_sticky_bars(prev: &RgbaImage, curr: &RgbaImage, threshold: f32) -> (u32, u32) {
    let step_x = ((prev.width / 200).max(1)) as usize;
    let max_bar = prev.height / 3;

    let mut top = 0u32;
    while top < max_bar && row_mad(prev, curr, top, step_x) <= threshold {
        top += 1;
    }
    if top > 0 && top < prev.height {
        let next_bg = row_median_color(prev, top);
        let mut trimmed = top;
        while trimmed > 0 && row_horizontal_variance(prev, trimmed - 1, step_x) < 1.0 {
            let row_bg = row_median_color(prev, trimmed - 1);
            let diff = (row_bg[0] as i32 - next_bg[0] as i32).abs()
                + (row_bg[1] as i32 - next_bg[1] as i32).abs()
                + (row_bg[2] as i32 - next_bg[2] as i32).abs();
            if diff <= 12 {
                trimmed -= 1;
            } else {
                break;
            }
        }
        top = trimmed;
    }

    let mut bottom = 0u32;
    while bottom < max_bar
        && row_mad(prev, curr, prev.height - 1 - bottom, step_x) <= threshold
    {
        bottom += 1;
    }
    if bottom > 0 && bottom < prev.height {
        let body_row = prev.height - 1 - bottom;
        let adj_bg = row_median_color(prev, body_row);
        let mut trimmed = bottom;
        while trimmed > 0 && row_horizontal_variance(prev, prev.height - trimmed, step_x) < 1.0 {
            let row_bg = row_median_color(prev, prev.height - trimmed);
            let diff = (row_bg[0] as i32 - adj_bg[0] as i32).abs()
                + (row_bg[1] as i32 - adj_bg[1] as i32).abs()
                + (row_bg[2] as i32 - adj_bg[2] as i32).abs();
            if diff <= 12 {
                trimmed -= 1;
            } else {
                break;
            }
        }
        bottom = trimmed;
    }

    (top, bottom)
}

/// Extracts subsampled luma rows for fast coarse-to-fine NCC matching.
fn extract_luma_roi(img: &RgbaImage, roi_top: u32, roi_bottom: u32, step_x: usize) -> (Vec<f32>, usize, usize) {
    let h = (roi_bottom - roi_top) as usize;
    let w = (img.width as usize).div_ceil(step_x);
    let mut buf = Vec::with_capacity(w * h);
    let stride = (img.width as usize) * 4;
    for y in roi_top..roi_bottom {
        let row_base = (y as usize) * stride;
        let mut x = 0usize;
        while x < img.width as usize {
            let idx = row_base + x * 4;
            let luma = 0.299 * img.pixels[idx] as f32
                + 0.587 * img.pixels[idx + 1] as f32
                + 0.114 * img.pixels[idx + 2] as f32;
            buf.push(luma);
            x += step_x;
        }
    }
    (buf, w, h)
}

/// Computes normalized cross-correlation (and exact-match fallback for flat regions)
/// between a template band in `prev` (rows `[prev_y .. prev_y + band_h]`) and `curr` (`[curr_y .. curr_y + band_h]`).
fn band_similarity(
    prev: &[f32],
    curr: &[f32],
    w: usize,
    prev_y: usize,
    curr_y: usize,
    band_h: usize,
    step_y: usize,
) -> f32 {
    let mut sum_a = 0.0f64;
    let mut sum_b = 0.0f64;
    let mut sum_aa = 0.0f64;
    let mut sum_bb = 0.0f64;
    let mut sum_ab = 0.0f64;
    let mut mad_sum = 0.0f64;
    let mut n = 0.0f64;

    let mut dy = 0usize;
    while dy < band_h {
        let off_a = (prev_y + dy) * w;
        let off_b = (curr_y + dy) * w;
        for x in 0..w {
            let a = prev[off_a + x] as f64;
            let b = curr[off_b + x] as f64;
            sum_a += a;
            sum_b += b;
            sum_aa += a * a;
            sum_bb += b * b;
            sum_ab += a * b;
            mad_sum += (a - b).abs();
            n += 1.0;
        }
        dy += step_y;
    }

    if n < 1.0 {
        return 0.0;
    }

    let mean_a = sum_a / n;
    let mean_b = sum_b / n;
    let var_a = (sum_aa / n - mean_a * mean_a).max(0.0);
    let var_b = (sum_bb / n - mean_b * mean_b).max(0.0);
    let mad = mad_sum / n;

    // Combine NCC (structural alignment) with MAD penalty (brightness accuracy)
    let denom = (var_a * var_b).sqrt();
    let mad_score = (1.0 - mad / 32.0).clamp(0.0, 1.0);
    if denom < 1e-3 {
        // Low-variance flat region: rely on MAD but cap score so textured shifts win
        return (mad_score * 0.75) as f32;
    }
    let cov = sum_ab / n - mean_a * mean_b;
    let ncc = (cov / denom).clamp(-1.0, 1.0);
    (0.75 * ncc + 0.25 * mad_score) as f32
}

fn estimate_vertical_shift(
    prev: &RgbaImage,
    curr: &RgbaImage,
    roi_top: u32,
    roi_bottom: u32,
    min_dy: u32,
) -> Option<(u32, f32)> {
    let step_x = ((prev.width / 180).max(1)) as usize;
    let (prev_luma, w, h) = extract_luma_roi(prev, roi_top, roi_bottom, step_x);
    let (curr_luma, _, _) = extract_luma_roi(curr, roi_top, roi_bottom, step_x);

    if h < 20 {
        return None;
    }

    // Max displacement keeps at least 15% overlap (or 16px) to verify alignment reliably.
    let min_overlap = (h / 7).max(16).min(h - 1);
    let max_dy = h.saturating_sub(min_overlap);
    let min_dy = (min_dy as usize).min(max_dy);
    if max_dy < min_dy {
        return None;
    }

    // Coarse search (step 3 rows, subsampled vertically)
    let coarse_step = 3usize;
    let mut best_dy = min_dy;
    let mut best_score = -1.0f32;

    let mut dy = min_dy;
    while dy <= max_dy {
        let overlap = h - dy;
        let band_h = overlap.min(h / 2).max(12);
        // Compare bottom part of overlap in prev (rows `dy..dy+band_h`) with top of curr (`0..band_h`)
        let score = band_similarity(&prev_luma, &curr_luma, w, dy, 0, band_h, 2);
        if score > best_score {
            best_score = score;
            best_dy = dy;
        }
        dy += coarse_step;
    }

    // Fine search (+/- 4 pixels at exact 1px resolution across full overlap)
    let fine_lo = best_dy.saturating_sub(4).max(min_dy);
    let fine_hi = (best_dy + 4).min(max_dy);
    let mut refined_dy = best_dy;
    let mut refined_score = -1.0f32;
    for candidate in fine_lo..=fine_hi {
        let overlap = h - candidate;
        let band_h = overlap.min(240);
        let score = band_similarity(&prev_luma, &curr_luma, w, candidate, 0, band_h, 1);
        if score > refined_score {
            refined_score = score;
            refined_dy = candidate;
        }
    }

    Some((refined_dy as u32, refined_score))
}

/// Helper for cropping a physical rect cleanly when building manual test fixtures.
pub fn crop_frame(canvas: &RgbaImage, rect: PhysicalRect) -> RgbaImage {
    canvas.crop(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_long_page(width: u32, total_h: u32) -> RgbaImage {
        let mut img = RgbaImage::from_solid(width, total_h, [248, 249, 252, 255]);
        // Draw unique textured horizontal content bands every 24 pixels so every vertical offset is distinct
        for y in 0..total_h {
            let band = y / 24;
            for x in 12..(width - 12) {
                let hash = ((x.wrapping_mul(31) ^ y.wrapping_mul(17) ^ band.wrapping_mul(97)) % 255) as u8;
                if (x + band * 13) % 19 < 7 && (y % 24) > 5 && (y % 24) < 19 {
                    img.set_pixel(x, y, [hash / 2, (hash / 3).wrapping_add(40), 180 - hash / 3, 255]);
                }
            }
        }
        img
    }

    fn render_viewport_with_sticky_bars(
        page: &RgbaImage,
        scroll_y: u32,
        viewport_h: u32,
        header_h: u32,
        footer_h: u32,
    ) -> RgbaImage {
        let mut frame = RgbaImage::from_solid(page.width, viewport_h, [255, 255, 255, 255]);
        // Sticky header (dark navy)
        for y in 0..header_h {
            for x in 0..page.width {
                frame.set_pixel(x, y, [24, 30, 44, 255]);
            }
        }
        // Scrollable content body
        let body_h = viewport_h - header_h - footer_h;
        for dy in 0..body_h {
            for x in 0..page.width {
                frame.set_pixel(x, header_h + dy, page.get_pixel(x, scroll_y + dy));
            }
        }
        // Sticky footer (slate bar)
        for y in (viewport_h - footer_h)..viewport_h {
            for x in 0..page.width {
                frame.set_pixel(x, y, [230, 233, 240, 255]);
            }
        }
        frame
    }

    #[test]
    fn stitches_scrolling_page_and_strips_sticky_header_and_footer() {
        let width = 240;
        let viewport_h = 200;
        let header_h = 30;
        let footer_h = 24;
        let body_h = viewport_h - header_h - footer_h; // 146

        let page = make_synthetic_long_page(width, 600);
        let f0 = render_viewport_with_sticky_bars(&page, 0, viewport_h, header_h, footer_h);
        let f1 = render_viewport_with_sticky_bars(&page, 70, viewport_h, header_h, footer_h);
        let f2 = render_viewport_with_sticky_bars(&page, 145, viewport_h, header_h, footer_h);
        let f3 = render_viewport_with_sticky_bars(&page, 210, viewport_h, header_h, footer_h);

        let mut stitcher = ScrollStitcher::new(f0.clone(), StitchConfig::default());

        // Duplicate frame should yield NoMovement
        assert_eq!(stitcher.push_frame(&f0), StitchEvent::NoMovement);

        let e1 = stitcher.push_frame(&f1);
        let e2 = stitcher.push_frame(&f2);
        let e3 = stitcher.push_frame(&f3);

        assert!(matches!(e1, StitchEvent::Appended { delta_y: 70, .. }), "got {:?}", e1);
        assert!(matches!(e2, StitchEvent::Appended { delta_y: 75, .. }), "got {:?}", e2);
        assert!(matches!(e3, StitchEvent::Appended { delta_y: 65, .. }), "got {:?}", e3);

        assert_eq!(stitcher.sticky_insets(), (header_h, footer_h));

        let stitched = stitcher.finish();
        let expected_h = header_h + body_h + 210 + footer_h;
        assert_eq!(stitched.height, expected_h);

        // Verify header is preserved once at top, footer once at bottom, and body matches original page!
        assert_eq!(stitched.get_pixel(10, 5), [24, 30, 44, 255]);
        assert_eq!(stitched.get_pixel(10, stitched.height - 5), [230, 233, 240, 255]);
        for y in 0..(body_h + 210) {
            assert_eq!(
                stitched.get_pixel(50, header_h + y),
                page.get_pixel(50, y),
                "mismatch at body row {}",
                y
            );
        }
    }
}
