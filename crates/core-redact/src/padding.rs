use platform_api::{OcrTextBlock, PhysicalRect};

/// Expands a user-drawn redaction box so that any intersecting OCR text block is
/// completely swallowed + padded by `safe_padding_px`. This defeats AI ascender/descender
/// edge-reconstruction attacks when users draw a box slightly too tight.
pub fn expand_with_ocr_guard(
    user_rect: PhysicalRect,
    ocr_blocks: &[OcrTextBlock],
    safe_padding_px: i32,
) -> PhysicalRect {
    let mut guarded = user_rect;
    for block in ocr_blocks {
        if guarded.intersects(&block.rect) {
            guarded = guarded.union(&block.rect);
        }
    }
    guarded.expanded(safe_padding_px)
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
        }];
        // User drew slightly too short vertically (missing ascenders/descenders)
        let drawn = PhysicalRect::new(105, 54, 110, 12);
        let guarded = expand_with_ocr_guard(drawn, &ocr, 4);
        assert_eq!(guarded, PhysicalRect::new(96, 46, 128, 28));
    }
}
