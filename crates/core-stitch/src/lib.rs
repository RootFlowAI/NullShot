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

/// Real-time vertical scrolling capture stitcher with automatic sticky header/footer exclusion,
/// left/right stationary sidebar masking, and hover-tooltip immunity.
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
    /// Mid-viewport splice offset (`cut_y - sticky_top`), kept near `roi_h / 2` so appended strips
    /// are sliced strictly from the clean center of the viewport — completely avoiding floating
    /// "scroll to bottom (↓)" / "back to top (↑)" overlay buttons!
    splice_upper_h: u32,
    /// Top header pixels from the first frame.
    header_pixels: Vec<u8>,
    /// Stitched scrollable body pixels covering `P[0 .. total_scroll + splice_upper_h]`.
    /// On `snapshot()` / `finish()`, the remaining bottom tail `last_frame[cut_y .. roi_bottom]`
    /// is appended cleanly once.
    body_pixels: Vec<u8>,
    body_height: u32,
    /// Latest full frame (used as reference for next frame & final bottom tail / footer).
    last_frame: RgbaImage,
}

impl ScrollStitcher {
    pub fn new(first_frame: RgbaImage, config: StitchConfig) -> Self {
        let width = first_frame.width;
        let frame_height = first_frame.height;
        let scale_factor = first_frame.scale_factor;
        let splice_upper_h = frame_height / 2;
        let row_bytes = (width as usize) * 4;
        let body_pixels = first_frame.pixels[0..(splice_upper_h as usize) * row_bytes].to_vec();
        Self {
            config,
            width,
            frame_height,
            scale_factor,
            sticky_top: 0,
            sticky_bottom: 0,
            sticky_detected: false,
            splice_upper_h,
            header_pixels: Vec::new(),
            body_pixels,
            body_height: splice_upper_h,
            last_frame: first_frame,
        }
    }

    pub fn current_height(&self) -> u32 {
        let roi_h = self
            .frame_height
            .saturating_sub(self.sticky_top + self.sticky_bottom);
        let tail_h = roi_h.saturating_sub(self.splice_upper_h);
        (self.sticky_top + self.body_height + tail_h + self.sticky_bottom)
            .min(self.config.max_total_height.max(self.frame_height))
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
        if global_mad < self.config.sticky_mad_threshold * 0.6 {
            return StitchEvent::NoMovement;
        }

        // Determine candidate sticky insets BEFORE locking.
        // Crucially, NEVER lock `sticky_detected = true` on a transient hover tooltip / cursor blink
        // before an actual vertical scroll (`dy >= min_scroll_delta_px`) is verified!
        let min_usable_roi = (self.frame_height / 5).max(32).min(self.frame_height);
        let (cand_top, cand_bottom) = if !self.sticky_detected {
            let (t, b) = detect_sticky_bars(
                &self.last_frame,
                frame,
                self.config.sticky_mad_threshold,
            );
            if t + b + min_usable_roi <= self.frame_height {
                (t, b)
            } else {
                // Most of the viewport didn't move (e.g. only a tiny tooltip/button hovered).
                // Keep full ROI for shift verification, and do NOT lock sticky bars yet!
                (0, 0)
            }
        } else {
            (self.sticky_top, self.sticky_bottom)
        };

        let mut roi_top = cand_top;
        let mut roi_bottom = self.frame_height.saturating_sub(cand_bottom);
        let mut roi_h = roi_bottom.saturating_sub(roi_top);
        if roi_h < 16 {
            return StitchEvent::IgnoredLowConfidence { best_score: 0.0 };
        }

        // If sticky bars were already locked with `sticky_bottom == 0`, detect any late-appearing
        // textured sticky pagination/toolbar footer and exclude it BEFORE estimating shift so it
        // never corrupts the seam check or gets stamped repeatedly into the body!
        let mut newly_promoted_footer = 0u32;
        if self.sticky_detected && self.sticky_bottom == 0 {
            let (_, det_b) = detect_sticky_bars(
                &self.last_frame,
                frame,
                self.config.sticky_mad_threshold,
            );
            if det_b >= 12
                && self.sticky_top + det_b + min_usable_roi <= self.frame_height
                && has_textured_footer(frame, det_b)
            {
                newly_promoted_footer = det_b;
                roi_bottom = self.frame_height.saturating_sub(newly_promoted_footer);
                roi_h = roi_bottom.saturating_sub(roi_top);
            }
        }

        // Estimate vertical scroll displacement `dy` (content moved UP by `dy` pixels)
        // focusing strictly on horizontally active scrolling columns (excluding stationary sidebars!).
        let Some((dy, score)) = estimate_vertical_shift(
            &self.last_frame,
            frame,
            roi_top,
            roi_bottom,
        ) else {
            return StitchEvent::IgnoredLowConfidence { best_score: 0.0 };
        };

        if score < self.config.min_ncc_score {
            return StitchEvent::IgnoredLowConfidence { best_score: score };
        }

        if dy < self.config.min_scroll_delta_px {
            return StitchEvent::NoMovement;
        }

        // Genuine scroll verified! Now commit sticky insets if this is the first real scroll.
        if !self.sticky_detected {
            let row_bytes = (self.width as usize) * 4;
            if cand_top + cand_bottom + min_usable_roi <= self.frame_height {
                self.sticky_top = cand_top;
                self.sticky_bottom = cand_bottom;
                // A mostly blank content row can pass the trimmed MAD check.
                // Keep it in the body if it followed the scroll exactly.
                let row = |y: u32| y as usize * row_bytes..(y + 1) as usize * row_bytes;
                while self.sticky_bottom > 0 {
                    let y = self.frame_height - self.sticky_bottom;
                    if self.last_frame.pixels[row(y)] == frame.pixels[row(y)]
                        || self.last_frame.pixels[row(y)] != frame.pixels[row(y - dy)]
                    {
                        break;
                    }
                    self.sticky_bottom -= 1;
                }
                self.header_pixels =
                    self.last_frame.pixels[0..(cand_top as usize) * row_bytes].to_vec();
            }
            roi_top = self.sticky_top;
            roi_bottom = self.frame_height.saturating_sub(self.sticky_bottom);
            roi_h = roi_bottom.saturating_sub(roi_top);
            self.splice_upper_h = (roi_h / 2).max(1);
            let body_start = (roi_top as usize) * row_bytes;
            let body_end = ((roi_top + self.splice_upper_h) as usize) * row_bytes;
            self.body_pixels = self.last_frame.pixels[body_start..body_end].to_vec();
            self.body_height = self.splice_upper_h;
            self.sticky_detected = true;
        } else if newly_promoted_footer > 0 {
            let row_bytes = (self.width as usize) * 4;
            self.sticky_bottom = newly_promoted_footer;
            roi_bottom = self.frame_height.saturating_sub(self.sticky_bottom);
            roi_h = roi_bottom.saturating_sub(roi_top);
            let new_upper = (roi_h / 2).max(1);
            if new_upper < self.splice_upper_h {
                let trim_rows = (self.splice_upper_h - new_upper).min(self.body_height.saturating_sub(1));
                self.body_height -= trim_rows;
                self.body_pixels.truncate((self.body_height as usize) * row_bytes);
                self.splice_upper_h = new_upper;
            }
        }

        // The seam depends on the full displacement, even when the last scroll
        // crosses the height limit. Crop the assembled body before the footer.
        let previous_height = self.current_height();
        let append_rows = dy.min(roi_h);

        // Mid-viewport splice: extract the exact newly revealed `append_rows` ending at `cut_y`
        // (dead center of the scrollable ROI, completely clear of floating bottom `↓` and top `↑` buttons!).
        let row_bytes = (self.width as usize) * 4;
        let upper_h = self.splice_upper_h;
        let cut_y = roi_top + upper_h;
        if append_rows <= upper_h {
            let src_start_row = cut_y - append_rows;
            let start_byte = (src_start_row as usize) * row_bytes;
            let end_byte = (cut_y as usize) * row_bytes;
            self.body_pixels
                .extend_from_slice(&frame.pixels[start_byte..end_byte]);
        } else {
            // Very large scroll jump exceeding `upper_h`: first bridge from `last_frame[cut_y .. cut_y + head]`,
            // then append `frame[roi_top .. cut_y]` — still mathematically 100% exact!
            let head = (append_rows - upper_h).min(roi_bottom.saturating_sub(cut_y));
            if head > 0 {
                let h_start = (cut_y as usize) * row_bytes;
                let h_end = ((cut_y + head) as usize) * row_bytes;
                self.body_pixels
                    .extend_from_slice(&self.last_frame.pixels[h_start..h_end]);
            }
            let tail_rows = append_rows - head;
            let t_start = (cut_y.saturating_sub(tail_rows) as usize) * row_bytes;
            let t_end = (cut_y as usize) * row_bytes;
            self.body_pixels
                .extend_from_slice(&frame.pixels[t_start..t_end]);
        }
        self.body_height += append_rows;
        self.last_frame = frame.clone();

        StitchEvent::Appended {
            delta_y: self.current_height() - previous_height,
            total_height: self.current_height(),
            confidence: score,
        }
    }

    /// Produces a snapshot of the stitched image so far (header + body + latest bottom tail + footer).
    pub fn snapshot(&self) -> RgbaImage {
        let row_bytes = (self.width as usize) * 4;
        let roi_top = self.sticky_top;
        let roi_bottom = self.frame_height.saturating_sub(self.sticky_bottom);
        let cut_y = (roi_top + self.splice_upper_h).min(roi_bottom);
        let total_height = self.current_height();
        let mut out = Vec::with_capacity((total_height as usize) * row_bytes);

        if self.sticky_top > 0 {
            out.extend_from_slice(&self.header_pixels);
        }
        let body_end = (total_height - self.sticky_bottom) as usize * row_bytes;
        let body_bytes = self.body_pixels.len().min(body_end - out.len());
        out.extend_from_slice(&self.body_pixels[..body_bytes]);
        if out.len() < body_end {
            let tail_start = (cut_y as usize) * row_bytes;
            let tail_end = tail_start + (body_end - out.len());
            out.extend_from_slice(&self.last_frame.pixels[tail_start..tail_end]);
        }
        if self.sticky_bottom > 0 {
            let footer_start = (roi_bottom as usize) * row_bytes;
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

/// Trimmed row MAD that discards the top 9% most-changed columns on the row.
/// This makes sticky header/footer detection immune to compact mouse hover tooltips (e.g. "SunBrowser"),
/// cursors, thin scrollbars, or live status badges covering a small portion of a stationary bar,
/// while still reacting accurately even on sparse scrolling text lines.
fn row_trimmed_mad(a: &RgbaImage, b: &RgbaImage, y: u32, step_x: usize) -> f32 {
    let stride = (a.width as usize) * 4;
    let base = (y as usize) * stride;
    let est_cols = (a.width as usize).div_ceil(step_x);
    let mut diffs = Vec::with_capacity(est_cols);
    let mut x = 0usize;
    while x < a.width as usize {
        let idx = base + x * 4;
        let d = (a.pixels[idx] as i32 - b.pixels[idx] as i32).unsigned_abs()
            + (a.pixels[idx + 1] as i32 - b.pixels[idx + 1] as i32).unsigned_abs()
            + (a.pixels[idx + 2] as i32 - b.pixels[idx + 2] as i32).unsigned_abs();
        diffs.push(d as u16);
        x += step_x;
    }
    if diffs.is_empty() {
        return 0.0;
    }
    diffs.sort_unstable();
    let keep = ((diffs.len() * 91) / 100).max(1);
    let sum: u64 = diffs[..keep].iter().map(|&v| v as u64).sum();
    (sum as f32) / (keep as f32 * 3.0)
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

fn has_textured_footer(img: &RgbaImage, footer_h: u32) -> bool {
    let step_x = ((img.width / 160).max(1)) as usize;
    let start = img.height.saturating_sub(footer_h);
    let step_y = (footer_h / 16).max(1);
    let mut y = start;
    while y < img.height {
        if row_horizontal_variance(img, y, step_x) >= 4.0 {
            return true;
        }
        y += step_y;
    }
    false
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
    // Allow tall SaaS dashboard headers (up to 60% of viewport) and sticky pagination footers (up to 40%)
    let max_top = (prev.height * 60) / 100;
    let max_bottom = (prev.height * 40) / 100;

    let mut top = 0u32;
    while top < max_top && row_trimmed_mad(prev, curr, top, step_x) <= threshold {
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
    while bottom < max_bottom
        && row_trimmed_mad(prev, curr, prev.height - 1 - bottom, step_x) <= threshold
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

/// Extracts subsampled luma rows for fast coarse-to-fine NCC matching, restricting columns
/// to the active scrolling horizontal columns whenever a stationary left/right sidebar is present.
fn extract_active_luma_roi(
    prev: &RgbaImage,
    curr: &RgbaImage,
    roi_top: u32,
    roi_bottom: u32,
    step_x: usize,
) -> (Vec<f32>, Vec<f32>, usize, usize) {
    let h = (roi_bottom - roi_top) as usize;
    let total_cols = (prev.width as usize).div_ceil(step_x);
    let stride = (prev.width as usize) * 4;

    // Identify columns that actually changed vertically inside the ROI so stationary
    // left/right sidebars (e.g. dashboard nav panels) do not bias shift estimation toward dy = 0!
    let sample_step_y = (h / 48).max(1);
    let mut active_x: Vec<usize> = Vec::with_capacity(total_cols);
    let mut col_x = 0usize;
    while col_x < prev.width as usize {
        let mut diff_sum = 0u64;
        let mut samples = 0u64;
        let mut dy = 0usize;
        while dy < h {
            let idx = ((roi_top as usize + dy) * stride) + col_x * 4;
            let d = (prev.pixels[idx] as i32 - curr.pixels[idx] as i32).unsigned_abs()
                + (prev.pixels[idx + 1] as i32 - curr.pixels[idx + 1] as i32).unsigned_abs()
                + (prev.pixels[idx + 2] as i32 - curr.pixels[idx + 2] as i32).unsigned_abs();
            diff_sum += d as u64;
            samples += 3;
            dy += sample_step_y;
        }
        let col_mad = if samples > 0 {
            diff_sum as f32 / samples as f32
        } else {
            0.0
        };
        if col_mad > 1.2 {
            active_x.push(col_x);
        }
        col_x += step_x;
    }

    // Use the active scrolling columns when they represent a clear scrolling pane (>= 15% of width);
    // otherwise fall back to full width (e.g. very subtle or uniform motion).
    let use_cols: Vec<usize> = if active_x.len() * 100 >= total_cols * 15
        && active_x.len() * 100 <= total_cols * 95
    {
        active_x
    } else {
        (0..prev.width as usize).step_by(step_x).collect()
    };

    let w = use_cols.len();
    let mut prev_buf = Vec::with_capacity(w * h);
    let mut curr_buf = Vec::with_capacity(w * h);
    for y in roi_top..roi_bottom {
        let row_base = (y as usize) * stride;
        for &x in &use_cols {
            let idx = row_base + x * 4;
            let lp = 0.299 * prev.pixels[idx] as f32
                + 0.587 * prev.pixels[idx + 1] as f32
                + 0.114 * prev.pixels[idx + 2] as f32;
            let lc = 0.299 * curr.pixels[idx] as f32
                + 0.587 * curr.pixels[idx + 1] as f32
                + 0.114 * curr.pixels[idx + 2] as f32;
            prev_buf.push(lp);
            curr_buf.push(lc);
        }
    }
    (prev_buf, curr_buf, w, h)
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

/// Checks continuity right across the mid-viewport overlap band (clear of top/bottom floating
/// buttons like scroll-to-bottom `↓` or back-to-top `↑`!).
fn seam_is_consistent(
    prev: &[f32],
    curr: &[f32],
    w: usize,
    h: usize,
    dy: usize,
) -> bool {
    let overlap = h.saturating_sub(dy);
    if overlap < 8 {
        return false;
    }
    let seam_h = overlap.min(48).max(8);
    let mid_off = (overlap - seam_h) / 2;
    let prev_y = dy + mid_off;
    let curr_y = mid_off;

    let mut mad_sum = 0.0f64;
    let mut n = 0.0f64;
    for r in 0..seam_h {
        let oa = (prev_y + r) * w;
        let ob = (curr_y + r) * w;
        for x in 0..w {
            mad_sum += (prev[oa + x] as f64 - curr[ob + x] as f64).abs();
            n += 1.0;
        }
    }
    let seam_mad = if n > 0.0 { mad_sum / n } else { 255.0 };
    if seam_mad <= 4.0 {
        return true;
    }
    let seam_score = band_similarity(prev, curr, w, prev_y, curr_y, seam_h, 1);
    seam_score >= 0.70
}

fn estimate_vertical_shift(
    prev: &RgbaImage,
    curr: &RgbaImage,
    roi_top: u32,
    roi_bottom: u32,
) -> Option<(u32, f32)> {
    let step_x = ((prev.width / 180).max(1)) as usize;
    let (prev_luma, curr_luma, w, h) =
        extract_active_luma_roi(prev, curr, roi_top, roi_bottom, step_x);

    if h < 20 || w < 4 {
        return None;
    }

    // Max displacement keeps at least 15% overlap (or 16px) to verify alignment reliably.
    let min_overlap = (h / 7).max(16).min(h - 1);
    let max_dy = h.saturating_sub(min_overlap);
    let mut best_dy = 0;
    let mut best_score = -1.0f32;

    for dy in 0..=max_dy {
        let overlap = h - dy;
        let step = overlap.div_ceil(64);
        let score = band_similarity(&prev_luma, &curr_luma, w, dy, 0, overlap, step);
        if score > best_score {
            best_score = score;
            best_dy = dy;
        }
    }

    // Fine search (+/- 4 pixels at exact 1px resolution across full overlap)
    let fine_lo = best_dy.saturating_sub(4);
    let fine_hi = (best_dy + 4).min(max_dy);
    let mut refined_dy = best_dy;
    let mut refined_score = -1.0f32;
    for candidate in fine_lo..=fine_hi {
        let overlap = h - candidate;
        let score = band_similarity(&prev_luma, &curr_luma, w, candidate, 0, overlap, 1);
        if score > refined_score {
            refined_score = score;
            refined_dy = candidate;
        }
    }

    if refined_dy > 0 && !seam_is_consistent(&prev_luma, &curr_luma, w, h, refined_dy) {
        return Some((refined_dy as u32, (refined_score * 0.6).min(0.65)));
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
    fn height_limit_preserves_contiguous_rows_and_footer() {
        let page = make_synthetic_long_page(240, 400);
        let view = |offset, height| render_viewport_with_sticky_bars(&page, offset, height, 30, 24);
        let config = StitchConfig { max_total_height: 275, ..StitchConfig::default() };
        let mut stitcher = ScrollStitcher::new(view(0, 200), config);
        stitcher.push_frame(&view(65, 200));
        let event = stitcher.push_frame(&view(130, 200));
        assert!(matches!(event, StitchEvent::Appended { delta_y: 10, total_height: 275, .. }));
        assert_eq!(stitcher.push_frame(&view(195, 200)), StitchEvent::ReachedLimit);
        assert!(stitcher.snapshot().pixels == view(0, 275).pixels);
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

    #[test]
    fn stitches_saas_dashboard_with_tall_header_left_sidebar_sticky_footer_and_hover_tooltip() {
        // Reproduces New-API-style SaaS dashboard:
        // - 45% tall stationary top header (navbar + KPI cards + filter toolbar, exceeding 33%!)
        // - 20% stationary left navigation sidebar
        // - 48px sticky bottom pagination footer with distinct accent badge
        // - Transient hover tooltip ("SunBrowser") over the footer BEFORE and DURING initial scroll!
        let width = 400u32;
        let viewport_h = 300u32;
        let header_h = 135u32; // 45% of viewport height!
        let footer_h = 44u32;
        let sidebar_w = 80u32; // 20% stationary left sidebar!
        let body_h = viewport_h - header_h - footer_h; // 121px scrollable middle pane

        let page = make_synthetic_long_page(width, 900);
        let render_dash = |scroll_y: u32, with_tooltip: bool| -> RgbaImage {
            let mut frame = RgbaImage::from_solid(width, viewport_h, [250, 251, 254, 255]);
            // Stationary top dashboard header (distinct structured pattern ending with a bottom divider)
            for y in 0..header_h {
                for x in 0..width {
                    let v = if y < 24 {
                        236
                    } else if y == header_h - 1 || y % 36 < 2 {
                        215
                    } else {
                        246
                    };
                    frame.set_pixel(x, y, [v, v + 1, v + 3, 255]);
                }
            }
            // Scrollable right-side card grid
            for dy in 0..body_h {
                for x in sidebar_w..width {
                    frame.set_pixel(x, header_h + dy, page.get_pixel(x, scroll_y + dy));
                }
            }
            // Stationary left sidebar
            for y in header_h..(viewport_h - footer_h) {
                for x in 0..sidebar_w {
                    let accent = if (y / 18) % 2 == 0 && x > 10 && x < 60 { 224 } else { 244 };
                    frame.set_pixel(x, y, [accent, accent + 2, 248, 255]);
                }
            }
            // Sticky bottom pagination bar with distinctive blue page-1 circle marker [16, 120, 240]
            for y in (viewport_h - footer_h)..viewport_h {
                for x in 0..width {
                    let col = if y == viewport_h - footer_h {
                        [210, 214, 224, 255]
                    } else if x >= 330 && x <= 350 && y >= viewport_h - 30 && y <= viewport_h - 14 {
                        [16, 120, 240, 255]
                    } else {
                        [242, 244, 248, 255]
                    };
                    frame.set_pixel(x, y, col);
                }
            }
            // Hover tooltip (~6.5% width, like "SunBrowser") floating over the sticky bottom bar
            if with_tooltip {
                for y in (viewport_h - footer_h + 4)..(viewport_h - 10) {
                    for x in 286..312 {
                        frame.set_pixel(x, y, [40, 42, 48, 255]);
                    }
                }
            }
            frame
        };

        let f0 = render_dash(0, false);
        // Frame 1: user hasn't scrolled yet, ONLY hovered mouse -> tooltip appears!
        let f_hover_only = render_dash(0, true);
        // Slow manual scrolling frames (14px lands inside textured band so row 0 changes cleanly)
        let f1 = render_dash(14, true);
        let f2 = render_dash(38, false);
        let f3 = render_dash(66, false);
        let f4 = render_dash(100, false);
        let f5 = render_dash(138, false);

        let mut stitcher = ScrollStitcher::new(f0, StitchConfig::default());

        // Hover-only frame BEFORE scrolling MUST NOT lock broken sticky_insets=(0,0) or append!
        let ev_hover = stitcher.push_frame(&f_hover_only);
        assert!(
            matches!(ev_hover, StitchEvent::NoMovement | StitchEvent::IgnoredLowConfidence { .. }),
            "hover-only frame must not append, got {:?}",
            ev_hover
        );

        let e1 = stitcher.push_frame(&f1);
        let e2 = stitcher.push_frame(&f2);
        let e3 = stitcher.push_frame(&f3);
        let e4 = stitcher.push_frame(&f4);
        let e5 = stitcher.push_frame(&f5);

        assert!(matches!(e1, StitchEvent::Appended { delta_y: 14, .. }), "e1={:?}", e1);
        assert!(matches!(e2, StitchEvent::Appended { delta_y: 24, .. }), "e2={:?}", e2);
        assert!(matches!(e3, StitchEvent::Appended { delta_y: 28, .. }), "e3={:?}", e3);
        assert!(matches!(e4, StitchEvent::Appended { delta_y: 34, .. }), "e4={:?}", e4);
        assert!(matches!(e5, StitchEvent::Appended { delta_y: 38, .. }), "e5={:?}", e5);

        let (st, sb) = stitcher.sticky_insets();
        assert_eq!(st, header_h, "tall 45% dashboard header must be detected");
        assert_eq!(sb, footer_h, "sticky bottom pagination bar must be detected despite hover tooltip");

        let stitched = stitcher.finish();
        assert_eq!(stitched.height, header_h + body_h + 138 + footer_h);

        // Verify the blue pagination marker [16, 120, 240] NEVER appears inside the stitched body!
        for y in header_h..(stitched.height - footer_h) {
            assert_ne!(
                stitched.get_pixel(340, y),
                [16, 120, 240, 255],
                "sticky pagination footer leaked into stitched body at row {}",
                y
            );
        }
        // Verify the blue pagination marker DOES appear cleanly once at the very bottom!
        assert_eq!(stitched.get_pixel(340, stitched.height - 22), [16, 120, 240, 255]);
    }

    #[test]
    fn late_appearing_sticky_footer_is_auto_promoted_and_not_repeated() {
        // Simulates a web app where a sticky bottom bar only appears / stabilizes after frame 1
        // (or a wide popup occluded the footer during the initial scroll frame).
        let width = 320u32;
        let viewport_h = 240u32;
        let header_h = 32u32;
        let footer_h = 36u32;
        let page = make_synthetic_long_page(width, 900);

        let render = |scroll_y: u32, with_sticky_footer: bool| -> RgbaImage {
            let mut frame = RgbaImage::from_solid(width, viewport_h, [252, 253, 255, 255]);
            for y in 0..header_h {
                for x in 0..width {
                    frame.set_pixel(x, y, [26, 30, 42, 255]);
                }
            }
            for dy in 0..(viewport_h - header_h) {
                for x in 0..width {
                    frame.set_pixel(x, header_h + dy, page.get_pixel(x, scroll_y + dy));
                }
            }
            if with_sticky_footer {
                for y in (viewport_h - footer_h)..viewport_h {
                    for x in 0..width {
                        let col = if y == viewport_h - footer_h {
                            [200, 206, 218, 255]
                        } else if x >= 240 && x <= 268 && y >= viewport_h - 24 && y <= viewport_h - 10 {
                            [18, 125, 245, 255]
                        } else {
                            [238, 241, 247, 255]
                        };
                        frame.set_pixel(x, y, col);
                    }
                }
            }
            frame
        };

        let f0 = render(0, false);
        let f1 = render(36, true); // Footer first appears here -> sticky_bottom starts at 0
        let f2 = render(72, true); // Stationary hit #1
        let f3 = render(108, true); // Stationary hit #2 -> auto-promotes sticky_bottom!
        let f4 = render(144, true);

        let mut stitcher = ScrollStitcher::new(f0, StitchConfig::default());
        assert!(matches!(stitcher.push_frame(&f1), StitchEvent::Appended { .. }));
        assert!(matches!(stitcher.push_frame(&f2), StitchEvent::Appended { .. }));
        assert!(matches!(stitcher.push_frame(&f3), StitchEvent::Appended { .. }));
        assert!(matches!(stitcher.push_frame(&f4), StitchEvent::Appended { .. }));

        let (_st, sb) = stitcher.sticky_insets();
        assert_eq!(sb, footer_h, "late-appearing sticky footer must be auto-promoted");
    }

    #[test]
    fn mid_viewport_splice_eliminates_floating_scroll_to_bottom_button() {
        // Reproduces dark-mode chat apps (Antigravity / ChatGPT / WeChat / Slack) with a floating
        // circular `↓` ("scroll to bottom") button hovering near the bottom-center of the viewport!
        let width = 360u32;
        let viewport_h = 280u32;
        let page = make_synthetic_long_page(width, 900);
        let btn_color = [255u8, 40, 180, 255]; // unmistakable bright magenta marker for floating `↓`

        let render_chat = |scroll_y: u32, show_down_btn: bool| -> RgbaImage {
            let mut frame = RgbaImage::from_solid(width, viewport_h, [20, 22, 26, 255]);
            for y in 0..viewport_h {
                for x in 0..width {
                    frame.set_pixel(x, y, page.get_pixel(x, scroll_y + y));
                }
            }
            if show_down_btn {
                // Floating `↓` circle hovering at bottom-center (y = 236..260, x = 168..192)
                for y in 236..260 {
                    for x in 168..192 {
                        frame.set_pixel(x, y, btn_color);
                    }
                }
            }
            frame
        };

        let f0 = render_chat(0, true);
        let f1 = render_chat(55, true);
        let f2 = render_chat(115, true);
        let f3 = render_chat(170, true);
        let f4 = render_chat(225, true);
        let f5 = render_chat(280, false); // reached bottom -> floating `↓` hides!

        let mut stitcher = ScrollStitcher::new(f0, StitchConfig::default());
        for f in [&f1, &f2, &f3, &f4, &f5] {
            assert!(matches!(stitcher.push_frame(f), StitchEvent::Appended { .. }));
        }

        let stitched = stitcher.finish();
        assert_eq!(stitched.height, viewport_h + 280);

        // NOT A SINGLE pixel of the floating `↓` button should survive anywhere in the stitched image!
        for y in 0..stitched.height {
            assert_ne!(
                stitched.get_pixel(180, y),
                btn_color,
                "floating scroll-to-bottom button leaked at row {}",
                y
            );
            assert_eq!(
                stitched.get_pixel(180, y),
                page.get_pixel(180, y),
                "content under floating button was not cleanly recovered at row {}",
                y
            );
        }
    }
}
