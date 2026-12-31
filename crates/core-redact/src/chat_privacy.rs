use crate::detector::{SensitiveCategory, SensitiveMatch};
use platform_api::{OcrTextBlock, PhysicalRect, RgbaImage};
use std::collections::HashMap;

#[inline]
fn rgb_at(img: &RgbaImage, x: i32, y: i32) -> [i32; 3] {
    let cx = x.clamp(0, img.width.saturating_sub(1) as i32) as usize;
    let cy = y.clamp(0, img.height.saturating_sub(1) as i32) as usize;
    let idx = (cy * img.width as usize + cx) * 4;
    if idx + 2 < img.pixels.len() {
        [
            img.pixels[idx] as i32,
            img.pixels[idx + 1] as i32,
            img.pixels[idx + 2] as i32,
        ]
    } else {
        [0, 0, 0]
    }
}

#[inline]
fn rgb_dist(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

#[inline]
fn rgb_chroma(c: [i32; 3]) -> i32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

/// Estimates dominant uniform chat canvas background RGB along the left & right gutters.
/// Returns `None` if the image does not have a predominantly uniform canvas background
/// (e.g. a busy photograph or full-bleed grid).
fn estimate_chat_bg(img: &RgbaImage) -> Option<[i32; 3]> {
    if img.width < 180 || img.height < 120 {
        return None;
    }
    let w = img.width as i32;
    let h = img.height as i32;
    let xs = [
        (w as f32 * 0.012).round() as i32,
        (w as f32 * 0.025).round() as i32,
        (w as f32 * 0.14).round() as i32,
        (w as f32 * 0.86).round() as i32,
        (w as f32 * 0.96).round() as i32,
        (w as f32 * 0.985).round() as i32,
    ];
    let rows = 84usize;
    let mut buckets: HashMap<(u8, u8, u8), (usize, i64, i64, i64)> = HashMap::new();
    let mut total = 0usize;

    for r in 0..rows {
        let y = ((r as i64 * (h as i64 - 1)) / (rows as i64 - 1).max(1)) as i32;
        for &x in &xs {
            let c = rgb_at(img, x, y);
            let key = ((c[0] >> 3) as u8, (c[1] >> 3) as u8, (c[2] >> 3) as u8);
            let entry = buckets.entry(key).or_insert((0, 0, 0, 0));
            entry.0 += 1;
            entry.1 += c[0] as i64;
            entry.2 += c[1] as i64;
            entry.3 += c[2] as i64;
            total += 1;
        }
    }

    let (best_key, best_val) = buckets.into_iter().max_by_key(|(_, v)| v.0)?;
    let _ = best_key;
    // Require a reasonably clean chat canvas (>= 38% gutter pixels matching dominant color)
    if best_val.0 * 100 < total * 38 {
        return None;
    }
    let cnt = best_val.0 as i64;
    Some([
        (best_val.1 / cnt) as i32,
        (best_val.2 / cnt) as i32,
        (best_val.3 / cnt) as i32,
    ])
}

#[derive(Debug, Clone)]
struct AvatarCandidate {
    rect: PhysicalRect,
    fill_ratio: f32,
    visual_richness: f32,
}

/// Checks whether a strip of pixels adjacent to `rect` on its inner side is predominantly `bg`
/// (proving the avatar is cleanly isolated from chat bubbles/nicknames).
fn has_clean_inner_gap(img: &RgbaImage, rect: PhysicalRect, bg: [i32; 3], is_left: bool) -> bool {
    let gap_w = ((rect.width as f32 * 0.14).round() as i32).clamp(3, 12);
    let x_start = if is_left {
        rect.right() + 2
    } else {
        rect.x - gap_w - 2
    };
    let x_end = x_start + gap_w;
    if x_start < 0 || x_end >= img.width as i32 {
        return false;
    }
    let mut total = 0usize;
    let mut bg_hits = 0usize;
    let step_y = (rect.height / 14).max(1) as i32;
    let mut y = rect.y + 2;
    while y < rect.bottom() - 2 {
        let mut x = x_start;
        while x < x_end {
            total += 1;
            if rgb_dist(rgb_at(img, x, y), bg) <= 22 {
                bg_hits += 1;
            }
            x += 2;
        }
        y += step_y;
    }
    total > 0 && bg_hits * 100 >= total * 76
}

/// Checks whether there is actual chat content (an OCR text block or non-background bubble/image)
/// on the inner side of the candidate avatar at the same vertical band.
fn has_adjacent_chat_content(
    img: &RgbaImage,
    ocr_blocks: &[OcrTextBlock],
    rect: PhysicalRect,
    bg: [i32; 3],
    is_left: bool,
) -> bool {
    let av_w = rect.width as i32;
    let av_h = rect.height as i32;
    let y_min = rect.y - av_h / 3;
    let y_max = rect.bottom() + av_h;

    let (x_min, x_max) = if is_left {
        (rect.right() + 2, (rect.right() + av_w * 4).min(img.width as i32 - 1))
    } else {
        ((rect.x - av_w * 4).max(0), rect.x - 2)
    };
    if x_max <= x_min {
        return false;
    }

    // 1) OCR block adjacent to avatar
    for b in ocr_blocks {
        let by_mid = b.rect.y + (b.rect.height as i32) / 2;
        if by_mid >= y_min && by_mid <= y_max {
            let horiz_ok = if is_left {
                b.rect.x >= rect.right() - 2 && b.rect.x <= x_max
            } else {
                b.rect.right() <= rect.x + 2 && b.rect.right() >= x_min
            };
            if horiz_ok {
                return true;
            }
        }
    }

    // 2) Visual bubble/image content in the adjacent column (handles image-only/sticker messages!)
    let mut non_bg = 0usize;
    let mut total = 0usize;
    let sx = ((x_max - x_min) / 14).max(2);
    let sy = ((y_max - y_min) / 14).max(2);
    let mut y = y_min.max(0);
    while y < y_max.min(img.height as i32) {
        let mut x = x_min;
        while x < x_max {
            total += 1;
            if rgb_dist(rgb_at(img, x, y), bg) >= 14 {
                non_bg += 1;
            }
            x += sx;
        }
        y += sy;
    }
    total > 0 && non_bg * 100 >= total * 12
}

/// Computes visual richness (color spread + chroma) of a candidate avatar rectangle.
/// Photos, illustrations, and colored initial badges score high; plain gray monochrome UI glyphs score low.
fn compute_visual_richness(img: &RgbaImage, rect: PhysicalRect, bg: [i32; 3]) -> f32 {
    let mut sum_r = 0f64;
    let mut sum_g = 0f64;
    let mut sum_b = 0f64;
    let mut sum_r2 = 0f64;
    let mut sum_g2 = 0f64;
    let mut sum_b2 = 0f64;
    let mut max_chroma = 0i32;
    let mut strong_contrast = 0usize;
    let mut n = 0usize;

    let step = (rect.width.min(rect.height) / 16).max(1) as i32;
    let mut y = rect.y + 1;
    while y < rect.bottom() - 1 {
        let mut x = rect.x + 1;
        while x < rect.right() - 1 {
            let c = rgb_at(img, x, y);
            let r = c[0] as f64;
            let g = c[1] as f64;
            let b = c[2] as f64;
            sum_r += r;
            sum_g += g;
            sum_b += b;
            sum_r2 += r * r;
            sum_g2 += g * g;
            sum_b2 += b * b;
            let ch = rgb_chroma(c);
            if ch > max_chroma {
                max_chroma = ch;
            }
            if rgb_dist(c, bg) >= 36 {
                strong_contrast += 1;
            }
            n += 1;
            x += step;
        }
        y += step;
    }
    if n == 0 {
        return 0.0;
    }
    let nf = n as f64;
    let var = ((sum_r2 / nf - (sum_r / nf).powi(2)).max(0.0)
        + (sum_g2 / nf - (sum_g / nf).powi(2)).max(0.0)
        + (sum_b2 / nf - (sum_b / nf).powi(2)).max(0.0))
        / 3.0;
    let std_dev = var.sqrt() as f32;
    let contrast_ratio = strong_contrast as f32 / n as f32;
    std_dev + (max_chroma as f32) * 0.35 + contrast_ratio * 24.0
}

/// Scans a left or right vertical gutter for isolated square/circular avatar blobs using
/// connected components on a downsampled foreground mask.
fn scan_gutter_avatars(
    img: &RgbaImage,
    ocr_blocks: &[OcrTextBlock],
    bg: [i32; 3],
    is_left: bool,
) -> Vec<AvatarCandidate> {
    let w = img.width as i32;
    let h = img.height as i32;
    let scale = img.scale().max(1.0);

    // Downsample step keeps scanning < 3ms even for 1200x10000px scrolling screenshots
    let step: i32 = if img.width >= 900 { 2 } else { 1 };

    // Avatar size bounds: works for 1x, 2x Retina, and resized JPEGs alike!
    let min_av = ((img.width as f32 * 0.032).max(24.0 * scale).min(48.0)).round() as i32;
    let max_av = ((img.width as f32 * 0.14).max(76.0 * scale).min(170.0)).round() as i32;

    // Gutter spans outer ~24% of width (avatars sit near outer margin with clean gap before bubbles)
    let gutter_px = ((img.width as f32 * 0.24).min(max_av as f32 * 2.4)).round() as i32;
    let gx_origin = if is_left { 0 } else { (w - gutter_px).max(0) };
    let gw = ((gutter_px + step - 1) / step).max(1) as usize;
    let gh = ((h + step - 1) / step).max(1) as usize;

    let mut fg = vec![false; gw * gh];
    for gy in 0..gh {
        let py = (gy as i32 * step).min(h - 1);
        for gx in 0..gw {
            let px = (gx_origin + gx as i32 * step).min(w - 1);
            if rgb_dist(rgb_at(img, px, py), bg) >= 18 {
                fg[gy * gw + gx] = true;
            }
        }
    }

    // Light 1-cell horizontal+vertical bridging inside components (only merges 1-step gaps within an avatar
    // without crossing the much wider 6-16pt gap to chat bubbles)
    let mut visited = vec![false; gw * gh];
    let mut stack: Vec<(usize, usize)> = Vec::with_capacity(256);
    let mut out = Vec::new();

    for sy in 0..gh {
        for sx in 0..gw {
            let start_idx = sy * gw + sx;
            if !fg[start_idx] || visited[start_idx] {
                continue;
            }
            visited[start_idx] = true;
            stack.clear();
            stack.push((sx, sy));

            let mut min_x = sx;
            let mut max_x = sx;
            let mut min_y = sy;
            let mut max_y = sy;
            let mut count = 0usize;

            while let Some((cx, cy)) = stack.pop() {
                count += 1;
                if cx < min_x {
                    min_x = cx;
                }
                if cx > max_x {
                    max_x = cx;
                }
                if cy < min_y {
                    min_y = cy;
                }
                if cy > max_y {
                    max_y = cy;
                }
                // 8-connectivity
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(gw - 1);
                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(gh - 1);
                for ny in y0..=y1 {
                    for nx in x0..=x1 {
                        let ni = ny * gw + nx;
                        if fg[ni] && !visited[ni] {
                            visited[ni] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }

            // Reject blobs that leak across the inner gutter boundary (wide banners/bubbles/photos)
            let leaks_inner = if is_left {
                max_x + 2 >= gw
            } else {
                min_x <= 1
            };
            if leaks_inner {
                continue;
            }

            let bw = ((max_x - min_x + 1) as i32) * step;
            let bh = ((max_y - min_y + 1) as i32) * step;
            if bw < min_av || bw > max_av || bh < min_av || bh > max_av {
                continue;
            }

            let aspect = bw as f32 / bh.max(1) as f32;
            if !(0.68..=1.42).contains(&aspect) {
                continue;
            }

            let box_cells = ((max_x - min_x + 1) * (max_y - min_y + 1)).max(1);
            let fill_ratio = count as f32 / box_cells as f32;
            if fill_ratio < 0.36 {
                continue;
            }

            let rect = PhysicalRect::new(
                gx_origin + (min_x as i32) * step,
                (min_y as i32) * step,
                bw as u32,
                bh as u32,
            )
            .clamp_to(img.width, img.height);

            // Must have a clean background gap separating avatar from the message/nickname column
            if !has_clean_inner_gap(img, rect, bg, is_left) {
                continue;
            }

            let richness = compute_visual_richness(img, rect, bg);
            if richness < 16.0 {
                continue;
            }

            // Skip if an OCR text block covers almost the entire box with plain monochrome text
            let is_plain_text = ocr_blocks.iter().any(|b| {
                let inter = b.rect.intersect(rect);
                let inter_area = inter.width as u64 * inter.height as u64;
                let rect_area = (rect.width as u64 * rect.height as u64).max(1);
                inter_area * 100 >= rect_area * 55 && richness < 34.0
            });
            if is_plain_text {
                continue;
            }

            if !has_adjacent_chat_content(img, ocr_blocks, rect, bg, is_left) {
                continue;
            }

            out.push(AvatarCandidate {
                rect,
                fill_ratio,
                visual_richness: richness,
            });
        }
    }

    out
}

/// Clusters candidates along the dominant avatar X column, normalizes each avatar to canonical square size
/// (preventing light/white corners from peeking out!), and rescues partial light-bg avatars in that column.
fn refine_avatar_column(
    img: &RgbaImage,
    ocr_blocks: &[OcrTextBlock],
    bg: [i32; 3],
    candidates: Vec<AvatarCandidate>,
    is_left: bool,
) -> Vec<(PhysicalRect, bool)> {
    if candidates.is_empty() {
        return Vec::new();
    }

    // Group by center_x alignment
    let mut best_cluster: Vec<AvatarCandidate> = Vec::new();
    for seed in &candidates {
        let seed_cx = seed.rect.x as f32 + seed.rect.width as f32 * 0.5;
        let seed_sz = (seed.rect.width.max(seed.rect.height)) as f32;
        let tol_x = (seed_sz * 0.35).max(10.0);

        let cluster: Vec<AvatarCandidate> = candidates
            .iter()
            .filter(|c| {
                let cx = c.rect.x as f32 + c.rect.width as f32 * 0.5;
                let sz = (c.rect.width.max(c.rect.height)) as f32;
                (cx - seed_cx).abs() <= tol_x && (sz - seed_sz).abs() <= seed_sz * 0.38
            })
            .cloned()
            .collect();

        if cluster.len() > best_cluster.len() {
            best_cluster = cluster;
        }
    }

    if best_cluster.len() == 1 {
        let c = &best_cluster[0];
        let aspect = c.rect.width as f32 / c.rect.height.max(1) as f32;
        // Single-message crop: require strong square avatar confidence to avoid false positives
        if (0.80..=1.25).contains(&aspect) && c.fill_ratio >= 0.55 && c.visual_richness >= 26.0 {
            return vec![(c.rect, is_left)];
        }
        return Vec::new();
    }

    // Multi-message chat column (>= 2 aligned avatars!): compute canonical column X and avatar square size!
    let mut xs: Vec<i32> = best_cluster.iter().map(|c| c.rect.x).collect();
    let mut rights: Vec<i32> = best_cluster.iter().map(|c| c.rect.right()).collect();
    let mut sizes: Vec<u32> = best_cluster
        .iter()
        .map(|c| c.rect.width.max(c.rect.height))
        .collect();
    xs.sort_unstable();
    rights.sort_unstable();
    sizes.sort_unstable();

    let mid = xs.len() / 2;
    let col_x = xs[mid];
    let col_right = rights[mid];
    let col_size = sizes[mid].max((col_right - col_x).max(20) as u32);
    let col_x_norm = if is_left {
        col_x
    } else {
        (col_right - col_size as i32).max(0)
    };

    // Normalize every detected avatar to cover the full canonical avatar square (so white/light sky corners
    // like a balloons avatar never leave an unmasked slice!)
    let mut avatars: Vec<PhysicalRect> = Vec::new();
    best_cluster.sort_by_key(|c| c.rect.y);
    for c in &best_cluster {
        let cy = c.rect.y + (c.rect.height as i32) / 2;
        let norm_y = (cy - (col_size as i32) / 2).min(c.rect.y);
        let norm = PhysicalRect::new(col_x_norm, norm_y, col_size, col_size)
            .union(&c.rect)
            .clamp_to(img.width, img.height);
        // Merge overlapping vertically (e.g. if one avatar had two disconnected islands)
        if let Some(last) = avatars.last_mut() {
            if norm.y <= last.bottom() + 4 && (norm.bottom() - last.y) <= (col_size as i32 * 5) / 4 {
                *last = last.union(&norm);
                continue;
            }
        }
        avatars.push(norm);
    }

    // Column Consensus Rescue: scan down the exact known column [col_x_norm .. col_x_norm + col_size]
    // to catch any pale/fragmented avatar whose outer pixels happened to match `bg`!
    let step_y = (col_size / 8).max(2) as i32;
    let h = img.height as i32;
    let mut y = 0i32;
    while y + (col_size as i32) <= h {
        // Skip rows already covered by a detected avatar
        let already = avatars
            .iter()
            .any(|a| y < a.bottom() + (col_size as i32 / 3) && (y + col_size as i32) > a.y - (col_size as i32 / 3));
        if already {
            y += step_y;
            continue;
        }
        // Check if this exact vertical slice inside the avatar column has meaningful non-bg content
        let mut fg_hits = 0usize;
        let mut total = 0usize;
        let probe_rect = PhysicalRect::new(col_x_norm, y, col_size, col_size);
        let mut py = probe_rect.y + 2;
        while py < probe_rect.bottom() - 2 {
            let mut px = probe_rect.x + 2;
            while px < probe_rect.right() - 2 {
                total += 1;
                if rgb_dist(rgb_at(img, px, py), bg) >= 18 {
                    fg_hits += 1;
                }
                px += 4;
            }
            py += 4;
        }
        if total > 0
            && fg_hits * 100 >= total * 22
            && has_clean_inner_gap(img, probe_rect, bg, is_left)
            && has_adjacent_chat_content(img, ocr_blocks, probe_rect, bg, is_left)
            && compute_visual_richness(img, probe_rect, bg) >= 18.0
        {
            // Refine top Y to first non-bg row in this window
            let mut refined_y = y;
            'find_top: for ry in y..(y + col_size as i32) {
                let mut row_fg = 0;
                let mut px = col_x_norm + 2;
                while px < col_x_norm + col_size as i32 - 2 {
                    if rgb_dist(rgb_at(img, px, ry), bg) >= 18 {
                        row_fg += 1;
                    }
                    px += 3;
                }
                if row_fg >= 2 {
                    refined_y = ry;
                    break 'find_top;
                }
            }
            let rescued = PhysicalRect::new(col_x_norm, refined_y, col_size, col_size)
                .clamp_to(img.width, img.height);
            avatars.push(rescued);
            y = rescued.bottom() + (col_size as i32 / 2);
            continue;
        }
        y += step_y;
    }

    avatars.sort_by_key(|a| a.y);
    avatars.into_iter().map(|r| (r, is_left)).collect()
}

/// Checks whether the pixels immediately surrounding a candidate nickname block match the bare
/// chat canvas background `bg` (proving it sits OUTSIDE any message bubble — i.e., a group chat nickname,
/// NOT the first line of a 1-on-1 message bubble!).
fn sits_on_chat_background(img: &RgbaImage, rect: PhysicalRect, bg: [i32; 3]) -> bool {
    let mut hits = 0usize;
    let mut total = 0usize;

    // Sample just above and just below/right of the nickname text box
    let y_above = (rect.y - 4).max(0);
    let y_mid = rect.y + (rect.height as i32) / 2;
    let x_left = (rect.x - 5).max(0);
    let x_right = (rect.right() + 6).min(img.width as i32 - 1);

    let step_x = (rect.width / 8).max(3) as i32;
    let mut x = rect.x;
    while x <= rect.right() {
        total += 1;
        if rgb_dist(rgb_at(img, x, y_above), bg) <= 18 {
            hits += 1;
        }
        x += step_x;
    }
    // Check left and right flanks of the text line
    for &(px, py) in &[
        (x_left, y_mid),
        (x_left, y_above),
        (x_right, y_mid),
        (x_right, y_above),
    ] {
        total += 1;
        if rgb_dist(rgb_at(img, px, py), bg) <= 18 {
            hits += 1;
        }
    }
    total > 0 && hits * 100 >= total * 72
}

/// Checks if there is a message bubble / image / text starting right BELOW a candidate nickname block.
fn has_message_below(
    img: &RgbaImage,
    ocr_blocks: &[OcrTextBlock],
    nick_rect: PhysicalRect,
    av_rect: PhysicalRect,
    bg: [i32; 3],
    is_left: bool,
) -> bool {
    let search_top = nick_rect.bottom() + 2;
    let search_bot = (av_rect.bottom() + (av_rect.height as i32 * 2)).min(img.height as i32 - 1);
    if search_bot <= search_top + 4 {
        return false;
    }

    // 1) Another OCR text line right below the nickname
    for b in ocr_blocks {
        if b.rect.y >= nick_rect.bottom() - 2 && b.rect.y <= search_bot {
            let aligned = if is_left {
                (b.rect.x - nick_rect.x).abs() <= (av_rect.width as i32 * 2)
            } else {
                (b.rect.right() - nick_rect.right()).abs() <= (av_rect.width as i32 * 2)
            };
            if aligned {
                return true;
            }
        }
    }

    // 2) Or bubble/image/sticker pixels directly below the nickname
    let (x0, x1) = if is_left {
        (
            av_rect.right() + 6,
            (av_rect.right() + (av_rect.width as i32 * 3)).min(img.width as i32 - 1),
        )
    } else {
        (
            (av_rect.x - (av_rect.width as i32 * 3)).max(0),
            av_rect.x - 6,
        )
    };
    if x1 <= x0 {
        return false;
    }
    let mut non_bg = 0usize;
    let mut total = 0usize;
    let mut y = search_top;
    while y < search_bot {
        let mut x = x0;
        while x < x1 {
            total += 1;
            if rgb_dist(rgb_at(img, x, y), bg) >= 12 {
                non_bg += 1;
            }
            x += 4;
        }
        y += 4;
    }
    total > 0 && non_bg * 100 >= total * 18
}

/// Pixel-based fallback to locate a nickname strip (e.g., 1-emoji or tiny nickname missed by OCR)
/// right next to the top of `av` when we already know this chat displays nicknames above bubbles.
fn find_pixel_nickname_fallback(
    img: &RgbaImage,
    av: PhysicalRect,
    bg: [i32; 3],
    is_left: bool,
) -> Option<PhysicalRect> {
    let av_w = av.width as i32;
    let av_h = av.height as i32;
    let y0 = (av.y - 2).max(0);
    let y1 = (av.y + ((av_h as f32 * 0.44).round() as i32)).min(img.height as i32 - 1);
    let (x0, x1) = if is_left {
        (av.right() + 4, (av.right() + av_w * 5).min(img.width as i32 - 1))
    } else {
        ((av.x - av_w * 5).max(0), av.x - 4)
    };
    if x1 <= x0 + 6 || y1 <= y0 + 4 {
        return None;
    }
    // Check there is a clean bg separator row near y1 so we don't bleed into a 1-on-1 bubble!
    let mut sep_bg = 0usize;
    let mut sep_tot = 0usize;
    let mut x = x0;
    while x < x1 {
        sep_tot += 1;
        if rgb_dist(rgb_at(img, x, y1), bg) <= 18 {
            sep_bg += 1;
        }
        x += 3;
    }
    if sep_tot == 0 || sep_bg * 100 < sep_tot * 85 {
        return None;
    }

    let mut min_x = x1;
    let mut max_x = x0;
    let mut min_y = y1;
    let mut max_y = y0;
    let mut fg_cnt = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            if rgb_dist(rgb_at(img, x, y), bg) >= 22 {
                fg_cnt += 1;
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
            }
        }
    }
    if fg_cnt < 12 || max_x <= min_x + 4 || max_y <= min_y + 3 {
        return None;
    }
    Some(PhysicalRect::new(
        min_x,
        min_y,
        (max_x - min_x + 1) as u32,
        (max_y - min_y + 1) as u32,
    ))
}

/// Expands an OCR-detected nickname box pixel-accurately along the exact nickname row
/// above the message bubble so leading/trailing emojis (e.g. `🌸LZ🍯`), role badges, and
/// WeCom org tags (e.g. `@微信`, `@公司名`) are 100% covered without leaking into the bubble
/// below or swallowing a far-right timestamp!
fn expand_nickname_rect_by_pixels(
    img: &RgbaImage,
    av: PhysicalRect,
    seed: PhysicalRect,
    bg: [i32; 3],
    is_left: bool,
) -> PhysicalRect {
    let av_w = av.width as i32;
    let av_h = av.height as i32;
    let w = img.width as i32;
    let h = img.height as i32;

    let (strip_x0, strip_x1) = if is_left {
        (
            (av.right() + 3).clamp(0, w - 1),
            (av.right() + av_w * 9).min(w - 4),
        )
    } else {
        (
            (av.x - av_w * 9).max(4),
            (av.x - 3).clamp(0, w - 1),
        )
    };
    if strip_x1 <= strip_x0 + 4 {
        return seed;
    }

    let y_min = (seed.y.min(av.y - 3)).max(0);
    // Find the clean background gap row separating the nickname line from the message bubble below
    let max_probe_y = (av.y + ((av_h as f32 * 0.62).round() as i32)).min(h - 1);
    let mut y_max = (seed.bottom() + 4).min(max_probe_y);
    let probe_x0 = seed.x.max(strip_x0);
    let probe_x1 = (seed.right() + av_w * 2).min(strip_x1);
    for y in seed.bottom()..=max_probe_y {
        let mut bg_cnt = 0usize;
        let mut tot = 0usize;
        let mut x = probe_x0;
        while x <= probe_x1 {
            tot += 1;
            if rgb_dist(rgb_at(img, x, y), bg) <= 18 {
                bg_cnt += 1;
            }
            x += 3;
        }
        if tot > 0 && bg_cnt * 100 >= tot * 90 {
            y_max = y;
            break;
        }
    }
    if y_max <= y_min + 2 {
        return seed;
    }

    // Build per-column foreground presence along the nickname band [strip_x0..=strip_x1]
    let span = (strip_x1 - strip_x0 + 1) as usize;
    let mut col_fg = vec![false; span];
    for (ci, has_fg) in col_fg.iter_mut().enumerate() {
        let x = strip_x0 + ci as i32;
        for y in y_min..=y_max {
            if rgb_dist(rgb_at(img, x, y), bg) >= 20 {
                *has_fg = true;
                break;
            }
        }
    }

    // Bridge small inter-character / emoji / space / parenthetical remark gaps (up to 95% of avatar width),
    // while STILL stopping cleanly before far-right timestamps (>= 3x avatar width away).
    let max_gap = ((av_w as f32 * 0.95).round() as i32).max(20);
    let seed_l = (seed.x - strip_x0).clamp(0, span as i32 - 1);
    let seed_r = (seed.right() - strip_x0).clamp(seed_l, span as i32 - 1);

    let mut exp_l = seed_l;
    let mut gap = 0i32;
    let mut i = seed_l - 1;
    while i >= 0 {
        if col_fg[i as usize] {
            exp_l = i;
            gap = 0;
        } else {
            gap += 1;
            if gap > max_gap {
                break;
            }
        }
        i -= 1;
    }

    let mut exp_r = seed_r;
    gap = 0;
    let mut j = seed_r + 1;
    while j < span as i32 {
        if col_fg[j as usize] {
            exp_r = j;
            gap = 0;
        } else {
            gap += 1;
            if gap > max_gap {
                break;
            }
        }
        j += 1;
    }

    let abs_x0 = (strip_x0 + exp_l).min(seed.x);
    let abs_x1 = (strip_x0 + exp_r).max(seed.right());

    // Tighten vertical bounds across the expanded horizontal run so tall emojis (🌸/🍯) never peek out
    let mut tight_y0 = seed.y;
    let mut tight_y1 = seed.bottom();
    for y in y_min..=y_max {
        let mut hit = false;
        let mut x = abs_x0;
        while x <= abs_x1 {
            if rgb_dist(rgb_at(img, x, y), bg) >= 20 {
                hit = true;
                break;
            }
            x += 2;
        }
        if hit {
            if y < tight_y0 {
                tight_y0 = y;
            }
            if y + 1 > tight_y1 {
                tight_y1 = y + 1;
            }
        }
    }

    PhysicalRect::new(
        abs_x0,
        tight_y0,
        (abs_x1 - abs_x0 + 1).max(seed.width as i32) as u32,
        (tight_y1 - tight_y0).max(seed.height as i32) as u32,
    )
    .clamp_to(img.width, img.height)
}

/// Detects `@Nickname` mentions inside chat message bubbles (e.g. WeCom/WeChat `@AI老炮`, `@张三`)
/// ONLY after chat avatars have been confirmed, using word-precise OCR spans so the rest of the
/// message stays completely readable.
fn detect_in_chat_mentions(
    img: &RgbaImage,
    ocr_blocks: &[OcrTextBlock],
    nick_pad: i32,
) -> Vec<SensitiveMatch> {
    let mut out = Vec::new();
    for block in ocr_blocks {
        let text = &block.text;
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let mut idx = 0usize;
        while idx < chars.len() {
            let (byte_pos, ch) = chars[idx];
            if ch == '@' || ch == '＠' {
                // Must be at start of line or preceded by whitespace / CJK punctuation (NOT an email like a@b.com!)
                let prev_ok = if idx == 0 {
                    true
                } else {
                    let prev = chars[idx - 1].1;
                    prev.is_whitespace() || matches!(prev, '，' | '。' | '：' | ':' | '、' | '(' | '（' | '[' | '【')
                };
                if prev_ok && idx + 1 < chars.len() {
                    let mut end_idx = idx + 1;
                    let mut token_chars = 0usize;
                    while end_idx < chars.len() && token_chars < 18 {
                        let c = chars[end_idx].1;
                        if c.is_whitespace()
                            || matches!(
                                c,
                                ',' | '，' | '。' | '!' | '！' | '?' | '？' | ';' | '；' | ':' | '：' | ')' | '）' | ']' | '】'
                            )
                        {
                            break;
                        }
                        end_idx += 1;
                        token_chars += 1;
                    }
                    if token_chars >= 1 {
                        let end_byte = if end_idx < chars.len() {
                            chars[end_idx].0
                        } else {
                            text.len()
                        };
                        let mention = &text[byte_pos..end_byte];
                        // Skip pure domain/platform tags like "@微信" (already handled on nickname row) or emails
                        let is_email_like = mention.contains('.');
                        if !is_email_like {
                            let sub = crate::detector::resolve_sub_rect(block, &(byte_pos..end_byte));
                            let padded = PhysicalRect::new(
                                sub.x.saturating_sub(nick_pad + 3),
                                sub.y.saturating_sub(nick_pad + 2),
                                sub.width + ((nick_pad + 3) * 2) as u32,
                                sub.height + ((nick_pad + 2) * 2) as u32,
                            )
                            .clamp_to(img.width, img.height);
                            out.push(SensitiveMatch {
                                category: SensitiveCategory::ChatNickname,
                                snippet: mention.to_string(),
                                rect: padded,
                            });
                        }
                        idx = end_idx;
                        continue;
                    }
                }
            }
            idx += 1;
        }
    }
    out
}

/// Automatically detects chat avatars and their paired nicknames (WeChat, 企业微信, QQ, Feishu,
/// Slack, Telegram, Discord — light mode, dark mode, standard or long scrolling screenshots).
pub fn detect_chat_avatars_and_nicknames(
    img: &RgbaImage,
    ocr_blocks: &[OcrTextBlock],
    safe_padding_px: i32,
) -> Vec<SensitiveMatch> {
    let Some(bg) = estimate_chat_bg(img) else {
        return Vec::new();
    };

    let left_raw = scan_gutter_avatars(img, ocr_blocks, bg, true);
    let right_raw = scan_gutter_avatars(img, ocr_blocks, bg, false);

    let mut avatars = refine_avatar_column(img, ocr_blocks, bg, left_raw, true);
    avatars.extend(refine_avatar_column(img, ocr_blocks, bg, right_raw, false));
    if avatars.is_empty() {
        return Vec::new();
    }

    let mut matches: Vec<SensitiveMatch> = Vec::new();
    let av_pad = (safe_padding_px + 2).clamp(2, 8);
    let nick_pad = (safe_padding_px + 1).clamp(3, 8);

    // 1) Emit avatar matches
    for &(av, _) in &avatars {
        matches.push(SensitiveMatch {
            category: SensitiveCategory::ChatAvatar,
            snippet: "avatar".into(),
            rect: av.expanded(av_pad).clamp_to(img.width, img.height),
        });
    }

    // 2) Match OCR nicknames paired directly to the top edge of each avatar
    let mut matched_nick_for_avatar = vec![false; avatars.len()];
    let mut ocr_nick_count = 0usize;

    for (idx, &(av, is_left)) in avatars.iter().enumerate() {
        let av_w = av.width as i32;
        let av_h = av.height as i32;
        let top_band_min = av.y - (av_h / 4).max(4);
        let top_band_max = av.y + ((av_h as f32 * 0.56).round() as i32);

        let mut nick_blocks: Vec<&OcrTextBlock> = ocr_blocks
            .iter()
            .filter(|b| {
                let text = b.text.trim();
                if text.is_empty() || text.chars().count() > 40 {
                    return false;
                }
                let by_mid = b.rect.y + (b.rect.height as i32) / 2;
                if by_mid < top_band_min || by_mid > top_band_max {
                    return false;
                }
                if b.rect.height > ((av_h as f32 * 0.72).round() as u32).max(16) {
                    return false;
                }
                let horiz_ok = if is_left {
                    b.rect.x >= av.right() - 2 && b.rect.x <= av.right() + av_w * 2
                } else {
                    b.rect.right() <= av.x + 2 && b.rect.right() >= av.x - av_w * 2
                };
                if !horiz_ok {
                    return false;
                }
                // Crucial 1-on-1 vs Group Chat distinction:
                // Nickname sits directly on bare chat background (outside bubble) AND/OR has a message bubble below it!
                sits_on_chat_background(img, b.rect, bg)
                    && has_message_below(img, ocr_blocks, b.rect, av, bg, is_left)
            })
            .collect();

        // Pick closest horizontal nickname block to avatar (plus immediate adjacent badge like WeCom "@微信" if touching)
        if !nick_blocks.is_empty() {
            if is_left {
                nick_blocks.sort_by_key(|b| b.rect.x);
            } else {
                nick_blocks.sort_by_key(|b| std::cmp::Reverse(b.rect.right()));
            }
            let primary = nick_blocks[0];
            let mut combined = primary.rect;
            // Include a small adjacent org/role tag right next to nickname (e.g. "LZ @微信"), but not far-right timestamps
            for extra in nick_blocks.iter().skip(1) {
                let gap = if is_left {
                    extra.rect.x - combined.right()
                } else {
                    combined.x - extra.rect.right()
                };
                if gap >= -4 && gap <= av_w && extra.rect.width <= (av.width * 3) {
                    combined = combined.union(&extra.rect);
                }
            }
            // Expand across ALL foreground pixels on the nickname line (catches leading emojis like 🌸,
            // middle/trailing emojis like 🍯, and green WeCom tags like @微信 that OCR skipped!)
            let expanded = expand_nickname_rect_by_pixels(img, av, combined, bg, is_left);
            matches.push(SensitiveMatch {
                category: SensitiveCategory::ChatNickname,
                snippet: primary.text.clone(),
                rect: expanded.expanded(nick_pad).clamp_to(img.width, img.height),
            });
            matched_nick_for_avatar[idx] = true;
            ocr_nick_count += 1;
        }
    }

    // 3) Pixel fallback for any avatar in a group chat whose 1-char/emoji nickname was skipped by OCR
    if ocr_nick_count > 0 {
        for (idx, &(av, is_left)) in avatars.iter().enumerate() {
            if matched_nick_for_avatar[idx] {
                continue;
            }
            if let Some(nick_rect) = find_pixel_nickname_fallback(img, av, bg, is_left) {
                let expanded = expand_nickname_rect_by_pixels(img, av, nick_rect, bg, is_left);
                matches.push(SensitiveMatch {
                    category: SensitiveCategory::ChatNickname,
                    snippet: "nickname".into(),
                    rect: expanded.expanded(nick_pad).clamp_to(img.width, img.height),
                });
            }
        }
    }

    // 4) Also mask `@Nickname` mention chips inside chat messages (e.g. `@AI老炮` in WeCom/WeChat)
    matches.extend(detect_in_chat_mentions(img, ocr_blocks, nick_pad));

    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fill_rect(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, rgba: [u8; 4]) {
        for y in y0.min(img.height)..y1.min(img.height) {
            for x in x0.min(img.width)..x1.min(img.width) {
                let i = (y as usize * img.width as usize + x as usize) * 4;
                img.pixels[i..i + 4].copy_from_slice(&rgba);
            }
        }
    }

    fn paint_colorful_avatar(img: &mut RgbaImage, x: u32, y: u32, size: u32, seed: u8) {
        for dy in 0..size {
            for dx in 0..size {
                let px = x + dx;
                let py = y + dy;
                if px < img.width && py < img.height {
                    let i = (py as usize * img.width as usize + px as usize) * 4;
                    img.pixels[i] = ((dx * 3 + seed as u32 * 37) % 210 + 30) as u8;
                    img.pixels[i + 1] = ((dy * 4 + seed as u32 * 61) % 200 + 30) as u8;
                    img.pixels[i + 2] = (((dx + dy) * 2 + seed as u32 * 89) % 210 + 25) as u8;
                    img.pixels[i + 3] = 255;
                }
            }
        }
    }

    fn make_ocr(text: &str, x: i32, y: i32, w: u32, h: u32) -> OcrTextBlock {
        OcrTextBlock {
            text: text.into(),
            confidence: 0.99,
            rect: PhysicalRect::new(x, y, w, h),
            spans: Vec::new(),
        }
    }

    #[test]
    fn detects_group_chat_avatars_and_nicknames_without_touching_bubbles() {
        // Synthetic 2x Retina WeChat group chat (1000 x 900 px)
        let mut img = RgbaImage::from_solid(1000, 900, [247, 247, 247, 255]);
        img.scale_factor = 200;

        // 3 incoming group messages on the left
        let rows = [(80u32, "安生", "吃上了，真好吃"), (280, "7-1003", "这夜宵有点夯"), (480, "幻彩&泳影", "没抢到最佳，错过")];
        let mut ocr = Vec::new();
        for (idx, (y, nick, msg)) in rows.iter().enumerate() {
            // Avatar at x=36, size=76x76
            paint_colorful_avatar(&mut img, 36, *y, 76, idx as u8 + 1);
            // Nickname sits on bare chat background [247,247,247] at x=136, y=y+4
            ocr.push(make_ocr(nick, 136, *y as i32 + 4, 110, 24));
            // Message bubble starts below nickname at x=136, y=y+42
            fill_rect(&mut img, 136, y + 42, 420, y + 112, [235, 235, 235, 255]);
            ocr.push(make_ocr(msg, 152, *y as i32 + 60, 220, 32));
        }

        // Timestamp in the center — MUST NOT be redacted
        ocr.push(make_ocr("21:16", 460, 230, 80, 24));
        // Thin scrollbar on right edge — MUST NOT be redacted
        fill_rect(&mut img, 982, 600, 994, 860, [160, 160, 160, 255]);

        let hits = detect_chat_avatars_and_nicknames(&img, &ocr, 3);
        let avatars: Vec<_> = hits
            .iter()
            .filter(|h| h.category == SensitiveCategory::ChatAvatar)
            .collect();
        let nicks: Vec<_> = hits
            .iter()
            .filter(|h| h.category == SensitiveCategory::ChatNickname)
            .collect();

        assert_eq!(avatars.len(), 3, "Expected 3 avatars, got: {avatars:?}");
        assert_eq!(nicks.len(), 3, "Expected 3 nicknames, got: {nicks:?}");
        assert!(nicks.iter().any(|n| n.snippet == "安生"));
        assert!(nicks.iter().any(|n| n.snippet == "7-1003"));
        assert!(nicks.iter().any(|n| n.snippet == "幻彩&泳影"));
        assert!(!nicks.iter().any(|n| n.snippet.contains("真好吃") || n.snippet == "21:16"));
    }

    #[test]
    fn direct_one_on_one_chat_redacts_avatars_but_not_message_text() {
        let mut img = RgbaImage::from_solid(1000, 700, [245, 245, 245, 255]);
        img.scale_factor = 200;

        let mut ocr = Vec::new();
        // 2 incoming 1-on-1 messages: white bubble starts right at avatar top (no nickname above!)
        for (idx, y) in [80u32, 260u32].iter().enumerate() {
            paint_colorful_avatar(&mut img, 36, *y, 76, idx as u8 + 5);
            fill_rect(&mut img, 134, *y, 440, y + 82, [255, 255, 255, 255]);
            ocr.push(make_ocr("今晚一起吃饭吗", 150, *y as i32 + 20, 220, 32));
        }

        let hits = detect_chat_avatars_and_nicknames(&img, &ocr, 2);
        let avatars = hits
            .iter()
            .filter(|h| h.category == SensitiveCategory::ChatAvatar)
            .count();
        let nicks = hits
            .iter()
            .filter(|h| h.category == SensitiveCategory::ChatNickname)
            .count();

        assert_eq!(avatars, 2, "Should redact both 1-on-1 avatars");
        assert_eq!(nicks, 0, "Must NOT redact 1-on-1 message bubble text as nickname!");
    }

    #[test]
    fn expands_nickname_over_leading_emoji_wecom_tag_and_redacts_in_chat_mention() {
        let mut img = RgbaImage::from_solid(1000, 700, [252, 252, 252, 255]);
        img.scale_factor = 200;

        // 2 avatars so column consensus activates
        paint_colorful_avatar(&mut img, 36, 80, 76, 1);
        paint_colorful_avatar(&mut img, 36, 280, 76, 2);

        // Message 1: nickname + "@AI老炮 可以先帮授信吗" inside bubble
        fill_rect(&mut img, 140, 84, 240, 108, [120, 120, 120, 255]);
        fill_rect(&mut img, 140, 126, 620, 196, [238, 238, 238, 255]);

        // Message 2: leading pink emoji 🌸 at x=140..168 (skipped by OCR!), OCR text "LZ" at x=172..220,
        // trailing green "@微信" at x=228..308 (skipped by OCR!)
        fill_rect(&mut img, 140, 282, 168, 308, [242, 120, 170, 255]); // 🌸
        fill_rect(&mut img, 172, 284, 220, 306, [110, 110, 110, 255]); // LZ
        fill_rect(&mut img, 228, 284, 308, 306, [40, 185, 95, 255]); // @微信
        fill_rect(&mut img, 140, 326, 460, 396, [238, 238, 238, 255]);

        let ocr = vec![
            make_ocr("Alice", 140, 84, 100, 24),
            make_ocr("@AI老炮 可以先帮授信吗", 156, 144, 420, 32),
            make_ocr("LZ", 172, 284, 48, 22),
            make_ocr("本月你们不能开票了", 156, 344, 260, 32),
        ];

        let hits = detect_chat_avatars_and_nicknames(&img, &ocr, 3);
        // Message 2 nickname MUST expand leftward to cover 🌸 (<= 140) and rightward to cover @微信 (>= 308)!
        let lz_hit = hits
            .iter()
            .find(|h| h.category == SensitiveCategory::ChatNickname && h.snippet == "LZ")
            .expect("should detect LZ nickname");
        assert!(
            lz_hit.rect.x <= 140 && lz_hit.rect.right() >= 308,
            "Expected LZ nickname to expand over leading 🌸 (140) and trailing @微信 (308), got: {:?}",
            lz_hit.rect
        );
        // In-chat "@AI老炮" mention MUST be detected separately without covering the whole message!
        let mention_hit = hits
            .iter()
            .find(|h| h.category == SensitiveCategory::ChatNickname && h.snippet == "@AI老炮")
            .expect("should detect @AI老炮 in-chat mention");
        assert!(
            mention_hit.rect.width < 260,
            "Mention redaction should only cover @AI老炮, not the full message: {:?}",
            mention_hit.rect
        );
    }

    #[test]
    fn plain_code_editor_screenshot_produces_zero_false_positives() {
        let mut img = RgbaImage::from_solid(1200, 800, [30, 30, 34, 255]);
        img.scale_factor = 200;
        let ocr = vec![
            make_ocr("fn main() {", 80, 60, 180, 24),
            make_ocr("    println!(\"hello\");", 80, 100, 320, 24),
            make_ocr("}", 80, 140, 20, 24),
        ];
        let hits = detect_chat_avatars_and_nicknames(&img, &ocr, 2);
        assert!(hits.is_empty(), "Expected 0 hits on code editor, got: {hits:?}");
    }
}
