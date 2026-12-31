use platform_api::{OcrTextBlock, PhysicalRect};

/// Surgically guards a user-drawn redaction box against ascender/descender edge leaks
/// WITHOUT cascading into neighboring lines above/below or blowing up a partial selection
/// horizontally across an entire text line.
///
/// Rules:
/// 1. Never cascades (always tests overlap against the original `user_rect`, never the mutated box).
/// 2. Only considers OCR blocks with substantial vertical overlap (>= 40% of the block height
///    OR >= 40% of `user_rect` height) AND real horizontal overlap.
/// 3. Vertically snaps top/bottom to cover clipped ascenders/descenders (`g/y/p/t/l`),
///    bounded to at most `max_vertical_snap` px so giant multi-line blocks cannot hijack the box.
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
    let max_v_expand = (user_rect.height as i32).clamp(8, 24);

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
        if v_cov_block < 0.40 && v_cov_user < 0.40 {
            continue;
        }

        // Safely snap top/bottom to cover ascenders/descenders, clamped to max_v_expand
        let snapped_top = block.rect.y.max(user_rect.y - max_v_expand);
        let snapped_bot = block.rect.bottom().min(user_rect.bottom() + max_v_expand);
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
        assert_eq!(guarded, PhysicalRect::new(96, 46, 128, 28));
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
