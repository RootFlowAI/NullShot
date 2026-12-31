use platform_api::{OcrTextBlock, PhysicalRect, RgbaImage};
use std::collections::HashMap;

/// Surgically guards a user-drawn redaction box against ascender/descender edge leaks
/// WITHOUT cascading into neighboring lines above/below or blowing up a partial selection
/// horizontally across an entire text line.
///
/// Rules:
/// 1. Never cascades (always tests overlap against the original `user_rect`, never the mutated box).
/// 2. Only considers OCR blocks with substantial vertical overlap (>= 35% of the block height
///    OR >= 35% of `user_rect` height) AND real horizontal overlap.
/// 3. Vertically snaps top/bottom to cover clipped ascenders/descenders (`g/y/p/t/l`) plus a
///    small descender safety margin (`2px` per side), bounded to `max_vertical_snap` px.
/// 4. Horizontally preserves the user's exact `[x, right]` range unless the user already covered
///    >= 75% of that OCR block's width (in which case it cleanly snaps the remaining clipped edge).
pub fn expand_with_ocr_guard(
    user_rect: PhysicalRect,
    ocr_blocks: &[OcrTextBlock],
    safe_padding_px: i32,
) -> PhysicalRect {
    if user_rect.is_empty() {
        return user_rect;
    }

    let mut x1 = user_rect.x;
    let mut y1 = user_rect.y;
    let mut x2 = user_rect.right();
    let mut y2 = user_rect.bottom();

    // Limit vertical snap per side so a mis-grouped tall OCR block can never swallow above/below lines.
    let max_v_expand = (user_rect.height as i32).clamp(10, 28);

    for block in ocr_blocks {
        if !user_rect.intersects(&block.rect) {
            continue;
        }
        let ix1 = user_rect.x.max(block.rect.x);
        let ix2 = user_rect.right().min(block.rect.right());
        let iy1 = user_rect.y.max(block.rect.y);
        let iy2 = user_rect.bottom().min(block.rect.bottom());
        let iw = (ix2 - ix1).max(0) as u32;
        let ih = (iy2 - iy1).max(0) as u32;
        if iw == 0 || ih == 0 {
            continue;
        }

        let v_cov_block = ih as f32 / block.rect.height.max(1) as f32;
        let v_cov_user = ih as f32 / user_rect.height.max(1) as f32;
        // Reject adjacent lines above/below that merely grazed the edge of user_rect
        if v_cov_block < 0.35 && v_cov_user < 0.35 {
            continue;
        }

        // Safely snap top/bottom to cover ascenders/descenders (+2px Vision baseline cushion),
        // clamped to max_v_expand
        let snapped_top = (block.rect.y - 2).max(user_rect.y - max_v_expand);
        let snapped_bot = (block.rect.bottom() + 2).min(user_rect.bottom() + max_v_expand);
        y1 = y1.min(snapped_top);
        y2 = y2.max(snapped_bot);

        // Only snap horizontally if user already intended to cover nearly the entire OCR block
        let h_cov_block = iw as f32 / block.rect.width.max(1) as f32;
        if h_cov_block >= 0.75 {
            x1 = x1.min(block.rect.x);
            x2 = x2.max(block.rect.right());
        }
    }

    let snapped = PhysicalRect::new(x1, y1, (x2 - x1).max(0) as u32, (y2 - y1).max(0) as u32);
    snapped.expanded(safe_padding_px)
}

#[inline]
fn px_rgb(img: &RgbaImage, x: i32, y: i32) -> [i32; 3] {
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
fn px_dist(a: [i32; 3], b: [i32; 3]) -> i32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

/// Pixel-level ink edge guard: inspects the actual pixels just outside the top, bottom, left,
/// and right edges of `rect` on uniform text surfaces (chat bubbles, docs, code, terminals).
/// Whenever clipped letter descenders/ascenders/strokes peek out past the edge (even by 2-4px
/// that OCR bounding boxes miss!), walks outward until hitting clean background rows/columns
/// and adds a 2px safety cushion — while immediately stopping at solid bubble borders or noisy photos.
pub fn expand_over_clipped_ink_pixels(img: &RgbaImage, rect: PhysicalRect) -> PhysicalRect {
    if rect.is_empty() || img.width < 16 || img.height < 16 {
        return rect;
    }
    let rect = rect.clamp_to(img.width, img.height);
    if rect.width < 4 || rect.height < 4 {
        return rect;
    }

    let w = img.width as i32;
    let h = img.height as i32;

    // 1. Estimate local background surface color from a tight ring 3..7px outside `rect`
    let mut buckets: HashMap<(u8, u8, u8), (usize, i64, i64, i64)> = HashMap::new();
    let mut ring_total = 0usize;
    let mut sample = |x: i32, y: i32| {
        if x >= 0 && x < w && y >= 0 && y < h {
            let c = px_rgb(img, x, y);
            let key = ((c[0] >> 3) as u8, (c[1] >> 3) as u8, (c[2] >> 3) as u8);
            let e = buckets.entry(key).or_insert((0, 0, 0, 0));
            e.0 += 1;
            e.1 += c[0] as i64;
            e.2 += c[1] as i64;
            e.3 += c[2] as i64;
            ring_total += 1;
        }
    };

    let sx = (rect.width / 24).max(1) as i32;
    for d in [3, 6] {
        let mut x = rect.x;
        while x <= rect.right() {
            sample(x, rect.y - d);
            sample(x, rect.bottom() + d - 1);
            x += sx;
        }
    }
    let sy = (rect.height / 12).max(1) as i32;
    for d in [3, 6] {
        let mut y = rect.y;
        while y <= rect.bottom() {
            sample(rect.x - d, y);
            sample(rect.right() + d - 1, y);
            y += sy;
        }
    }

    let Some((_, best)) = buckets.into_iter().max_by_key(|(_, v)| v.0) else {
        return rect;
    };
    // Only run ink-edge expansion on uniform text/UI surfaces (>= 52% ring matches mode color),
    // never on noisy photographs or rich gradients!
    if ring_total == 0 || best.0 * 100 < ring_total * 52 {
        return rect;
    }
    let bg = [
        (best.1 / best.0 as i64) as i32,
        (best.2 / best.0 as i64) as i32,
        (best.3 / best.0 as i64) as i32,
    ];

    let ink_thresh = 26;
    let max_v_walk = ((rect.height as i32) / 2).clamp(10, 22);
    let max_h_walk = 14i32;

    let mut x1 = rect.x;
    let mut y1 = rect.y;
    let mut x2 = rect.right();
    let mut y2 = rect.bottom();

    // Helper: returns fraction (0..=100) of pixels in horizontal row `y` (within [x1, x2)) that look like ink.
    // Returns None if row is out of bounds.
    let row_ink_pct = |y: i32, lx0: i32, lx1: i32| -> Option<(usize, usize)> {
        if y < 0 || y >= h || lx1 <= lx0 {
            return None;
        }
        let mut ink = 0usize;
        let mut tot = 0usize;
        let mut x = lx0;
        while x < lx1 {
            tot += 1;
            if px_dist(px_rgb(img, x, y), bg) >= ink_thresh {
                ink += 1;
            }
            x += 1;
        }
        Some((ink, tot.max(1)))
    };

    // 2. Walk BOTTOM edge downward if clipped letter bottoms/descenders peek out!
    //    Stop immediately if row is clean (0 ink) OR >= 78% non-bg (hit solid bubble border/edge).
    let mut bot_expanded = false;
    let mut clean_streak = 0usize;
    let mut walked = 0i32;
    while walked < max_v_walk && y2 < h {
        let Some((ink, tot)) = row_ink_pct(y2, x1, x2) else {
            break;
        };
        if ink * 100 >= tot * 78 {
            // Solid background/border transition — stop BEFORE crossing out of bubble!
            break;
        }
        if ink > 0 {
            y2 += 1;
            walked += 1;
            clean_streak = 0;
            bot_expanded = true;
        } else {
            clean_streak += 1;
            if clean_streak >= 1 {
                break;
            }
        }
    }
    if bot_expanded {
        // Add up to +2px safety cushion only if those rows stay inside the same surface (not bubble border)
        for _ in 0..2 {
            if let Some((ink, tot)) = row_ink_pct(y2, x1, x2) {
                if ink * 100 < tot * 78 {
                    y2 = (y2 + 1).min(h);
                }
            }
        }
    }

    // 3. Walk TOP edge upward if clipped ascenders/stroke tops peek out!
    let mut top_expanded = false;
    walked = 0;
    while walked < max_v_walk && y1 > 0 {
        let Some((ink, tot)) = row_ink_pct(y1 - 1, x1, x2) else {
            break;
        };
        if ink * 100 >= tot * 78 {
            break;
        }
        if ink > 0 {
            y1 -= 1;
            walked += 1;
            top_expanded = true;
        } else {
            break;
        }
    }
    if top_expanded {
        for _ in 0..2 {
            if y1 > 0 {
                if let Some((ink, tot)) = row_ink_pct(y1 - 1, x1, x2) {
                    if ink * 100 < tot * 78 {
                        y1 -= 1;
                    }
                }
            }
        }
    }

    // 4. Walk LEFT and RIGHT edges slightly (up to 14px) if the user sliced straight through a glyph!
    let col_ink_pct = |x: i32, ly0: i32, ly1: i32| -> Option<(usize, usize)> {
        if x < 0 || x >= w || ly1 <= ly0 {
            return None;
        }
        let mut ink = 0usize;
        let mut tot = 0usize;
        let mut y = ly0;
        while y < ly1 {
            tot += 1;
            if px_dist(px_rgb(img, x, y), bg) >= ink_thresh {
                ink += 1;
            }
            y += 1;
        }
        Some((ink, tot.max(1)))
    };

    let mut left_exp = false;
    walked = 0;
    while walked < max_h_walk && x1 > 0 {
        let Some((ink, tot)) = col_ink_pct(x1 - 1, y1, y2) else {
            break;
        };
        if ink * 100 >= tot * 78 {
            break;
        }
        if ink > 0 {
            x1 -= 1;
            walked += 1;
            left_exp = true;
        } else {
            break;
        }
    }
    if left_exp && x1 > 0 {
        if let Some((ink, tot)) = col_ink_pct(x1 - 1, y1, y2) {
            if ink * 100 < tot * 78 {
                x1 -= 1;
            }
        }
    }

    let mut right_exp = false;
    walked = 0;
    while walked < max_h_walk && x2 < w {
        let Some((ink, tot)) = col_ink_pct(x2, y1, y2) else {
            break;
        };
        if ink * 100 >= tot * 78 {
            break;
        }
        if ink > 0 {
            x2 += 1;
            walked += 1;
            right_exp = true;
        } else {
            break;
        }
    }
    if right_exp && x2 < w {
        if let Some((ink, tot)) = col_ink_pct(x2, y1, y2) {
            if ink * 100 < tot * 78 {
                x2 += 1;
            }
        }
    }

    PhysicalRect::new(x1, y1, (x2 - x1).max(1) as u32, (y2 - y1).max(1) as u32)
        .clamp_to(img.width, img.height)
}

pub fn sanitize_redaction_rect(
    rect: PhysicalRect,
    img_width: u32,
    img_height: u32,
    safe_padding_px: i32,
) -> PhysicalRect {
    rect.expanded(safe_padding_px).clamp_to(img_width, img_height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snaps_tight_box_to_full_text_line_with_padding() {
        let ocr = vec![OcrTextBlock {
            text: "sk-secret-key".into(),
            rect: PhysicalRect::new(100, 50, 120, 20),
            confidence: 0.99,
            spans: Vec::new(),
        }];
        // User drew slightly too tight vertically & covered >75% horizontally
        let drawn = PhysicalRect::new(105, 54, 110, 12);
        let guarded = expand_with_ocr_guard(drawn, &ocr, 4);
        assert_eq!(guarded, PhysicalRect::new(96, 44, 128, 32));
    }

    #[test]
    fn pixel_ink_guard_absorbs_clipped_descenders_without_crossing_bubble_border() {
        // White chat canvas with light-gray bubble [238,238,238] containing dark text strokes [25,25,25]
        let mut img = RgbaImage::from_solid(300, 120, [252, 252, 252, 255]);
        for y in 20..90 {
            for x in 20..280 {
                let i = (y * 300 + x) * 4;
                img.pixels[i..i + 4].copy_from_slice(&[238, 238, 238, 255]);
            }
        }
        // Paint text glyph bars from y=40..68 (3px descender at y=65..68!)
        for gx in [50usize, 80, 115, 160, 200] {
            for y in 40..68 {
                for x in gx..(gx + 10) {
                    let i = (y * 300 + x) * 4;
                    img.pixels[i..i + 4].copy_from_slice(&[25, 25, 25, 255]);
                }
            }
        }
        // User drew a mosaic box stopping 4px too high (y=42..64), leaving 2px tops & 4px bottoms peeking!
        let drawn = PhysicalRect::new(44, 42, 180, 22);
        let guarded = expand_over_clipped_ink_pixels(&img, drawn);
        assert!(
            guarded.y <= 40 && guarded.bottom() >= 68,
            "Pixel ink guard must cover clipped tops (40) and descenders (68), got: {guarded:?}"
        );
        assert!(
            guarded.bottom() < 90,
            "Pixel ink guard must stay cleanly inside bubble border (<90), got: {guarded:?}"
        );
    }

    #[test]
    fn partial_small_box_does_not_swallow_adjacent_lines_or_full_width() {
        let ocr = vec![
            OcrTextBlock {
                text: "Line above should NEVER be touched".into(),
                rect: PhysicalRect::new(20, 20, 400, 22),
                confidence: 0.99,
                spans: Vec::new(),
            },
            OcrTextBlock {
                text: "Prefix SECRET_123 Suffix on a very long line".into(),
                rect: PhysicalRect::new(20, 44, 500, 22),
                confidence: 0.99,
                spans: Vec::new(),
            },
            OcrTextBlock {
                text: "Line below should NEVER be touched".into(),
                rect: PhysicalRect::new(20, 68, 400, 22),
                confidence: 0.99,
                spans: Vec::new(),
            },
        ];
        // User boxes ONLY a small word in the middle of line 2 (grazing 2px into line 1 & line 3)
        let drawn = PhysicalRect::new(100, 40, 80, 30);
        let guarded = expand_with_ocr_guard(drawn, &ocr, 0);

        // Must NOT expand horizontally to the full 500px line!
        assert_eq!(guarded.x, 100);
        assert_eq!(guarded.width, 80);
        // Must NOT swallow line 1 (y=20) or line 3 (bottom=90)!
        assert!(guarded.y >= 40, "swallowed line above: {:?}", guarded);
        assert!(guarded.bottom() <= 70, "swallowed line below: {:?}", guarded);
    }
}
