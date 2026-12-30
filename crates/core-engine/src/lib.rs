pub mod export;
pub mod raster;

use core_redact::{RedactionRegion, apply_redaction};
use core_watermark::{
    RegionWatermark, WatermarkContext, WatermarkSettings, apply_full_watermark,
};
use platform_api::{BarcodeResult, OcrTextBlock, PhysicalRect, RgbaImage};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use export::{
    export_clean_jpeg, export_clean_png, export_gif_animation, export_gif_animation_timed,
};

#[derive(Debug, Error)]
pub enum EngineError {
    #[error("encode error: {0}")]
    Encode(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type EngineResult<T> = Result<T, EngineError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToolKind {
    Select,
    Rect,
    Ellipse,
    Line,
    Arrow,
    Freehand,
    Text,
    StepTag,
    FakeMosaic,
    SmartErase,
    SolidRedact,
    FrostedNoise,
    SemanticMask,
    RegionWatermark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Annotation {
    Rect {
        rect: PhysicalRect,
        color: [u8; 4],
        stroke_width: f32,
        filled: bool,
    },
    Ellipse {
        rect: PhysicalRect,
        color: [u8; 4],
        stroke_width: f32,
        filled: bool,
    },
    Line {
        start: (f32, f32),
        end: (f32, f32),
        color: [u8; 4],
        stroke_width: f32,
    },
    Arrow {
        start: (f32, f32),
        end: (f32, f32),
        color: [u8; 4],
        stroke_width: f32,
    },
    Freehand {
        points: Vec<(f32, f32)>,
        color: [u8; 4],
        stroke_width: f32,
    },
    Text {
        x: f32,
        y: f32,
        content: String,
        color: [u8; 4],
        font_size: f32,
    },
    StepTag {
        cx: f32,
        cy: f32,
        number: u32,
        bg_color: [u8; 4],
        text_color: [u8; 4],
        radius: f32,
    },
    Redaction(RedactionRegion),
    WatermarkRegion(RegionWatermark),
}

/// Complete editing session for a captured frame.
/// Keeps non-destructive undo/redo history in memory while open,
/// and produces an irreversibly flattened, metadata-stripped buffer on export.
pub struct CaptureSession {
    pub base_image: RgbaImage,
    pub crop_rect: PhysicalRect,
    pub annotations: Vec<Annotation>,
    redo_stack: Vec<Annotation>,
    pub ocr_blocks: Vec<OcrTextBlock>,
    pub barcodes: Vec<BarcodeResult>,
    pub watermark: WatermarkSettings,
    pub watermark_ctx: WatermarkContext,
}

impl CaptureSession {
    pub fn new(base_image: RgbaImage) -> Self {
        let crop_rect = PhysicalRect::new(0, 0, base_image.width, base_image.height);
        let watermark_ctx = WatermarkContext::new(
            "NullShot",
            base_image.width,
            base_image.height,
            base_image.scale(),
        );
        Self {
            base_image,
            crop_rect,
            annotations: Vec::new(),
            redo_stack: Vec::new(),
            ocr_blocks: Vec::new(),
            barcodes: Vec::new(),
            watermark: WatermarkSettings::default(),
            watermark_ctx,
        }
    }

    pub fn set_crop(&mut self, rect: PhysicalRect) {
        self.crop_rect = rect.clamp_to(self.base_image.width, self.base_image.height);
    }

    pub fn push_annotation(&mut self, ann: Annotation) {
        self.annotations.push(ann);
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> bool {
        if let Some(last) = self.annotations.pop() {
            self.redo_stack.push(last);
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if let Some(item) = self.redo_stack.pop() {
            self.annotations.push(item);
            true
        } else {
            false
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.annotations.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn next_step_number(&self) -> u32 {
        self.annotations
            .iter()
            .filter_map(|a| match a {
                Annotation::StepTag { number, .. } => Some(*number),
                _ => None,
            })
            .max()
            .unwrap_or(0)
            + 1
    }

    /// Renders an irreversibly flattened output image cropped to `crop_rect`.
    /// Strict security pipeline order:
    /// 1. Destroy all redacted pixel regions irreversibly (zero mutual information)
    /// 2. Rasterize vector annotations
    /// 3. Crop to active selection
    /// 4. Render visible watermark (Anti-AI Tiled / Corner+Logo / Footer EXIF Bar / Region Stamps)
    /// 5. Embed invisible 2D-DCT blind forensic watermark LAST so nothing corrupts its DCT payload
    pub fn render_flattened(&self, fresh_export_entropy: bool) -> RgbaImage {
        let mut full = self.base_image.clone();

        // Pass 1: Destroy all redacted pixel regions irreversibly
        for ann in &self.annotations {
            if let Annotation::Redaction(region) = ann {
                apply_redaction(&mut full, region, fresh_export_entropy);
            }
        }

        // Pass 2: Rasterize vector annotations
        for ann in &self.annotations {
            if !matches!(
                ann,
                Annotation::Redaction(_) | Annotation::WatermarkRegion(_)
            ) {
                raster::draw_annotation(&mut full, ann);
            }
        }

        // Pass 3: Crop to active selection and translate regional watermark boxes into cropped space
        let (cropped, offset_x, offset_y) = if self.crop_rect.is_empty() {
            (full, 0i32, 0i32)
        } else {
            let clamped = self.crop_rect.clamp_to(full.width, full.height);
            (full.crop(clamped), clamped.x, clamped.y)
        };

        let region_watermarks: Vec<RegionWatermark> = self
            .annotations
            .iter()
            .filter_map(|ann| match ann {
                Annotation::WatermarkRegion(rw) => {
                    let shifted = PhysicalRect::new(
                        rw.rect.x - offset_x,
                        rw.rect.y - offset_y,
                        rw.rect.width,
                        rw.rect.height,
                    )
                    .clamp_to(cropped.width, cropped.height);
                    if shifted.width >= 8 && shifted.height >= 8 {
                        Some(RegionWatermark {
                            rect: shifted,
                            text_override: rw.text_override.clone(),
                            opacity: rw.opacity,
                            angle_deg: rw.angle_deg,
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            })
            .collect();

        // Pass 4 + 5: Visible Watermark + Invisible 2D-DCT Blind Watermark
        if self.watermark.visible_enabled
            || self.watermark.blind_enabled
            || !region_watermarks.is_empty()
        {
            let mut ctx = self.watermark_ctx.clone();
            ctx.image_width = cropped.width;
            ctx.image_height = cropped.height;
            ctx.scale_factor = cropped.scale();
            apply_full_watermark(&cropped, &self.watermark, &ctx, &region_watermarks)
        } else {
            cropped
        }
    }

    /// Renders ONLY the redactions onto a cloned image (for fast GPU preview texture updates).
    pub fn render_redactions_preview(&self) -> RgbaImage {
        let mut full = self.base_image.clone();
        for ann in &self.annotations {
            if let Annotation::Redaction(region) = ann {
                apply_redaction(&mut full, region, false);
            }
        }
        full
    }

    pub fn export_clean_png(&self) -> EngineResult<Vec<u8>> {
        let flattened = self.render_flattened(true);
        export_clean_png(&flattened)
    }

    pub fn export_clean_jpeg(&self, quality: u8) -> EngineResult<Vec<u8>> {
        let flattened = self.render_flattened(true);
        export_clean_jpeg(&flattened, quality)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_redact::{RedactionMode, RedactionOptions};

    #[test]
    fn clean_png_has_no_metadata_chunks_and_destroys_secret_pixels() {
        let mut img = RgbaImage::from_solid(120, 80, [255, 255, 255, 255]);
        for y in 20..40 {
            for x in 20..80 {
                img.set_pixel(x, y, [220, 10, 10, 255]);
            }
        }

        let mut session = CaptureSession::new(img);
        session.set_crop(PhysicalRect::new(10, 10, 100, 60));
        session.push_annotation(Annotation::Redaction(RedactionRegion::new(
            PhysicalRect::new(20, 20, 60, 20),
            RedactionOptions {
                mode: RedactionMode::SolidBlock,
                fill_color: [0, 0, 0, 255],
                safe_padding_px: 2,
                ..Default::default()
            },
        )));
        session.push_annotation(Annotation::StepTag {
            cx: 85.0,
            cy: 45.0,
            number: 1,
            bg_color: [239, 68, 68, 255],
            text_color: [255, 255, 255, 255],
            radius: 12.0,
        });

        let png_bytes = session.export_clean_png().unwrap();

        // Parse PNG chunks to ensure ZERO metadata leakage (no tEXt, iTXt, zTXt, eXIf)
        let mut pos = 8usize; // skip PNG signature
        while pos + 8 <= png_bytes.len() {
            let len = u32::from_be_bytes(png_bytes[pos..pos + 4].try_into().unwrap()) as usize;
            let chunk_type = &png_bytes[pos + 4..pos + 8];
            assert!(
                !matches!(chunk_type, b"tEXt" | b"iTXt" | b"zTXt" | b"eXIf"),
                "Found forbidden metadata chunk {:?}",
                std::str::from_utf8(chunk_type)
            );
            pos += 12 + len;
        }

        // Verify cropped output dimensions and destroyed red pixels
        let decoded = image::load_from_memory(&png_bytes).unwrap().to_rgba8();
        assert_eq!(decoded.dimensions(), (100, 60));
        // (20,20) in base image is (10,10) in cropped image -> must be solid black
        assert_eq!(decoded.get_pixel(25, 20).0, [0, 0, 0, 255]);
    }
}
