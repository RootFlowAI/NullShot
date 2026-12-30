use platform_api::{PhysicalRect, RgbaImage};
use rand::Rng;
use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;
use serde::{Deserialize, Serialize};

/// All modes are strictly ZERO-MUTUAL-INFORMATION with respect to the interior pixels
/// of the redacted region: interior pixel bytes are NEVER read, averaged, blurred, or sampled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RedactionMode {
    /// Irreversible solid color fill. Zero interior leakage.
    SolidBlock,
    /// Samples ONLY a 3px exterior border ring around the region to synthesize a matching
    /// background fill (linear edge interpolation). Interior pixels are never inspected.
    SmartErase,
    /// Looks like classic mosaic visually, but every block color is synthesized purely from
    /// CSPRNG (`ChaCha20Rng`) + exterior border palette. Zero correlation with original pixels.
    FakeMosaic,
    /// Looks like frosted glass / noise, generated purely from exterior palette + CSPRNG noise.
    FrostedNoise,
    /// Erases background + renders a uniform security hatch/redaction bar with optional
    /// right-edge length jitter so even character count cannot be inferred by AI.
    SemanticMask,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionOptions {
    pub mode: RedactionMode,
    /// Block size in physical pixels for `FakeMosaic` (default 14).
    pub block_size: u32,
    /// Fill color for `SolidBlock` or accent color for `SemanticMask`.
    pub fill_color: [u8; 4],
    /// Extra safety margin (physical px) expanded around drawn box to prevent ascender/descender leaks.
    pub safe_padding_px: i32,
    /// Optional random width extension (physical px) on the right edge to defeat length-inference attacks.
    pub max_length_jitter_px: u32,
}

impl Default for RedactionOptions {
    fn default() -> Self {
        Self {
            mode: RedactionMode::FakeMosaic,
            block_size: 14,
            fill_color: [18, 20, 24, 255],
            safe_padding_px: 4,
            max_length_jitter_px: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactionRegion {
    pub rect: PhysicalRect,
    pub options: RedactionOptions,
    /// Per-region 256-bit cryptographic nonce generated at creation time from OS CSPRNG.
    /// Keeps interactive preview flicker-free while maintaining zero dependence on interior pixels.
    pub nonce: [u8; 32],
}

impl RedactionRegion {
    pub fn new(rect: PhysicalRect, options: RedactionOptions) -> Self {
        let mut nonce = [0u8; 32];
        rand::rng().fill(&mut nonce);
        Self {
            rect,
            options,
            nonce,
        }
    }

    pub fn with_nonce(rect: PhysicalRect, options: RedactionOptions, nonce: [u8; 32]) -> Self {
        Self {
            rect,
            options,
            nonce,
        }
    }
}

/// Samples ONLY pixels strictly OUTSIDE `rect` (within a `ring` pixel exterior halo).
/// Guarantees zero reads from inside `rect`.
fn sample_exterior_palette(image: &RgbaImage, rect: PhysicalRect, ring: i32) -> ExteriorColors {
    let x0 = rect.x;
    let y0 = rect.y;
    let x1 = rect.right();
    let y1 = rect.bottom();

    let mut top = Vec::new();
    let mut bottom = Vec::new();
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut all = Vec::new();

    let w = image.width as i32;
    let h = image.height as i32;

    // Top ring: y in [y0 - ring, y0)
    for y in (y0 - ring).max(0)..y0.min(h) {
        for x in x0.max(0)..x1.min(w) {
            let px = image.get_pixel(x as u32, y as u32);
            top.push(px);
            all.push(px);
        }
    }
    // Bottom ring: y in [y1, y1 + ring)
    for y in y1.max(0)..(y1 + ring).min(h) {
        for x in x0.max(0)..x1.min(w) {
            let px = image.get_pixel(x as u32, y as u32);
            bottom.push(px);
            all.push(px);
        }
    }
    // Left ring: x in [x0 - ring, x0)
    for y in y0.max(0)..y1.min(h) {
        for x in (x0 - ring).max(0)..x0.min(w) {
            let px = image.get_pixel(x as u32, y as u32);
            left.push(px);
            all.push(px);
        }
    }
    // Right ring: x in [x1, x1 + ring)
    for y in y0.max(0)..y1.min(h) {
        for x in x1.max(0)..(x1 + ring).min(w) {
            let px = image.get_pixel(x as u32, y as u32);
            right.push(px);
            all.push(px);
        }
    }

    let fallback = [245, 246, 248, 255];
    let median = median_rgba(&all).unwrap_or(fallback);
    ExteriorColors {
        median,
        top: median_rgba(&top).unwrap_or(median),
        bottom: median_rgba(&bottom).unwrap_or(median),
        left: median_rgba(&left).unwrap_or(median),
        right: median_rgba(&right).unwrap_or(median),
        samples: all,
    }
}

struct ExteriorColors {
    median: [u8; 4],
    top: [u8; 4],
    bottom: [u8; 4],
    left: [u8; 4],
    right: [u8; 4],
    samples: Vec<[u8; 4]>,
}

fn median_rgba(colors: &[[u8; 4]]) -> Option<[u8; 4]> {
    if colors.is_empty() {
        return None;
    }
    let mut r: Vec<u8> = colors.iter().map(|c| c[0]).collect();
    let mut g: Vec<u8> = colors.iter().map(|c| c[1]).collect();
    let mut b: Vec<u8> = colors.iter().map(|c| c[2]).collect();
    r.sort_unstable();
    g.sort_unstable();
    b.sort_unstable();
    let mid = colors.len() / 2;
    Some([r[mid], g[mid], b[mid], 255])
}

/// Applies a single zero-mutual-information redaction region in-place.
/// If `fresh_export_entropy` is true, mixes fresh OS CSPRNG entropy for final irreversible export.
pub fn apply_redaction(image: &mut RgbaImage, region: &RedactionRegion, fresh_export_entropy: bool) {
    let mut rng = if fresh_export_entropy {
        ChaCha20Rng::from_os_rng()
    } else {
        ChaCha20Rng::from_seed(region.nonce)
    };

    let mut effective_rect = region.rect.expanded(region.options.safe_padding_px);
    if region.options.max_length_jitter_px > 0 {
        let jitter = rng.random_range(0..=region.options.max_length_jitter_px);
        effective_rect.width = effective_rect.width.saturating_add(jitter);
    }
    let rect = effective_rect.clamp_to(image.width, image.height);
    if rect.is_empty() {
        return;
    }

    match region.options.mode {
        RedactionMode::SolidBlock => {
            let color = region.options.fill_color;
            for y in rect.y as u32..rect.bottom() as u32 {
                for x in rect.x as u32..rect.right() as u32 {
                    image.set_pixel(x, y, color);
                }
            }
        }
        RedactionMode::SmartErase => {
            // Strictly exterior-only sampling; smooth bilinear blend of outer edges.
            let ext = sample_exterior_palette(image, rect, 3);
            let w_f = (rect.width.saturating_sub(1)).max(1) as f32;
            let h_f = (rect.height.saturating_sub(1)).max(1) as f32;

            for dy in 0..rect.height {
                let ty = dy as f32 / h_f;
                let y = rect.y as u32 + dy;
                for dx in 0..rect.width {
                    let tx = dx as f32 / w_f;
                    let x = rect.x as u32 + dx;
                    let mut out = [0u8; 4];
                    for c in 0..3 {
                        let v_edge = ext.top[c] as f32 * (1.0 - ty) + ext.bottom[c] as f32 * ty;
                        let h_edge = ext.left[c] as f32 * (1.0 - tx) + ext.right[c] as f32 * tx;
                        let blended = 0.5 * v_edge + 0.5 * h_edge;
                        out[c] = blended.round().clamp(0.0, 255.0) as u8;
                    }
                    out[3] = 255;
                    image.set_pixel(x, y, out);
                }
            }
        }
        RedactionMode::FakeMosaic => {
            // Zero-information synthetic mosaic: block colors come exclusively from
            // exterior background palette + CSPRNG perturbation. Never touches interior pixels.
            let ext = sample_exterior_palette(image, rect, 4);
            let block = region.options.block_size.max(6);
            let base = ext.median;

            let mut by = rect.y as u32;
            let max_y = rect.bottom() as u32;
            let max_x = rect.right() as u32;

            while by < max_y {
                let tile_h = (max_y - by).min(block);
                let mut bx = rect.x as u32;
                while bx < max_x {
                    let tile_w = (max_x - bx).min(block);
                    // Synthesize decoy mosaic color from exterior median + CSPRNG luminance/chroma shift
                    let seed_color = if !ext.samples.is_empty() && rng.random_bool(0.35) {
                        ext.samples[rng.random_range(0..ext.samples.len())]
                    } else {
                        base
                    };
                    let luma_shift: i16 = rng.random_range(-52..=52);
                    let r_jit: i16 = rng.random_range(-16..=16);
                    let g_jit: i16 = rng.random_range(-16..=16);
                    let b_jit: i16 = rng.random_range(-16..=16);
                    let tile_color = [
                        (seed_color[0] as i16 + luma_shift + r_jit).clamp(0, 255) as u8,
                        (seed_color[1] as i16 + luma_shift + g_jit).clamp(0, 255) as u8,
                        (seed_color[2] as i16 + luma_shift + b_jit).clamp(0, 255) as u8,
                        255,
                    ];

                    for y in by..by + tile_h {
                        for x in bx..bx + tile_w {
                            image.set_pixel(x, y, tile_color);
                        }
                    }
                    bx += tile_w;
                }
                by += tile_h;
            }
        }
        RedactionMode::FrostedNoise => {
            // Coarse random color field + fine grain synthesized solely from exterior palette + CSPRNG.
            let ext = sample_exterior_palette(image, rect, 4);
            let coarse_step = 8usize;
            let cw = (rect.width as usize).div_ceil(coarse_step) + 1;
            let ch = (rect.height as usize).div_ceil(coarse_step) + 1;
            let mut grid = vec![[0i16; 3]; cw * ch];

            for cell in &mut grid {
                let lum: i16 = rng.random_range(-34..=34);
                cell[0] = (ext.median[0] as i16 + lum + rng.random_range(-10..=10)).clamp(0, 255);
                cell[1] = (ext.median[1] as i16 + lum + rng.random_range(-10..=10)).clamp(0, 255);
                cell[2] = (ext.median[2] as i16 + lum + rng.random_range(-10..=10)).clamp(0, 255);
            }

            for dy in 0..rect.height as usize {
                let gy = dy / coarse_step;
                let fy = (dy % coarse_step) as f32 / coarse_step as f32;
                let y = rect.y as u32 + dy as u32;
                for dx in 0..rect.width as usize {
                    let gx = dx / coarse_step;
                    let fx = (dx % coarse_step) as f32 / coarse_step as f32;
                    let x = rect.x as u32 + dx as u32;

                    let c00 = grid[gy * cw + gx];
                    let c10 = grid[gy * cw + gx + 1];
                    let c01 = grid[(gy + 1) * cw + gx];
                    let c11 = grid[(gy + 1) * cw + gx + 1];

                    let grain: i16 = rng.random_range(-9..=9);
                    let mut px = [0u8; 4];
                    for c in 0..3 {
                        let top = c00[c] as f32 * (1.0 - fx) + c10[c] as f32 * fx;
                        let bot = c01[c] as f32 * (1.0 - fx) + c11[c] as f32 * fx;
                        let val = (top * (1.0 - fy) + bot * fy).round() as i16 + grain;
                        px[c] = val.clamp(0, 255) as u8;
                    }
                    px[3] = 255;
                    image.set_pixel(x, y, px);
                }
            }
        }
        RedactionMode::SemanticMask => {
            // High-security dark pill with crisp diagonal security hatching & subtle border.
            let bg = region.options.fill_color;
            let stripe = [
                bg[0].saturating_add(26),
                bg[1].saturating_add(28),
                bg[2].saturating_add(34),
                255,
            ];
            let border = [
                bg[0].saturating_add(55),
                bg[1].saturating_add(58),
                bg[2].saturating_add(66),
                255,
            ];
            for dy in 0..rect.height {
                let y = rect.y as u32 + dy;
                for dx in 0..rect.width {
                    let x = rect.x as u32 + dx;
                    let is_border =
                        dx == 0 || dy == 0 || dx + 1 == rect.width || dy + 1 == rect.height;
                    let color = if is_border {
                        border
                    } else if ((dx + dy) / 6) % 2 == 0 {
                        bg
                    } else {
                        stripe
                    };
                    image.set_pixel(x, y, color);
                }
            }
        }
    }
}

pub fn apply_redactions(
    image: &mut RgbaImage,
    regions: &[RedactionRegion],
    fresh_export_entropy: bool,
) {
    for region in regions {
        apply_redaction(image, region, fresh_export_entropy);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mathematically verifies ZERO mutual information:
    /// Two images with completely different secret pixels inside the redaction box
    /// (but identical exterior border) MUST produce bit-for-bit identical redacted output
    /// under the same CSPRNG nonce across EVERY redaction mode!
    #[test]
    fn proves_zero_mutual_information_across_all_modes() {
        let modes = [
            RedactionMode::SolidBlock,
            RedactionMode::SmartErase,
            RedactionMode::FakeMosaic,
            RedactionMode::FrostedNoise,
            RedactionMode::SemanticMask,
        ];

        for mode in modes {
            let mut img_secret_a = RgbaImage::from_solid(120, 80, [240, 244, 248, 255]);
            let mut img_secret_b = RgbaImage::from_solid(120, 80, [240, 244, 248, 255]);

            // Write wildly different secret patterns inside [20..100, 20..60]
            for y in 20..60 {
                for x in 20..100 {
                    img_secret_a.set_pixel(x, y, [10, 20, 30, 255]);
                    img_secret_b.set_pixel(x, y, [(x * 7) as u8, (y * 11) as u8, 250, 255]);
                }
            }

            let opts = RedactionOptions {
                mode,
                block_size: 12,
                fill_color: [16, 18, 22, 255],
                safe_padding_px: 0,
                max_length_jitter_px: 12,
            };
            let nonce = [42u8; 32];
            let region = RedactionRegion::with_nonce(PhysicalRect::new(20, 20, 80, 40), opts, nonce);

            apply_redaction(&mut img_secret_a, &region, false);
            apply_redaction(&mut img_secret_b, &region, false);

            assert_eq!(
                img_secret_a.pixels, img_secret_b.pixels,
                "Mode {:?} leaked interior pixel information!",
                mode
            );
        }
    }

    #[test]
    fn smart_erase_matches_exterior_background() {
        let bg = [250, 250, 250, 255];
        let mut img = RgbaImage::from_solid(80, 40, bg);
        for y in 10..30 {
            for x in 10..70 {
                img.set_pixel(x, y, [0, 0, 0, 255]); // black secret text
            }
        }
        let region = RedactionRegion::new(
            PhysicalRect::new(10, 10, 60, 20),
            RedactionOptions {
                mode: RedactionMode::SmartErase,
                safe_padding_px: 2,
                ..Default::default()
            },
        );
        apply_redaction(&mut img, &region, false);
        assert_eq!(img.get_pixel(40, 20), bg);
    }
}
