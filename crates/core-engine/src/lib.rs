pub mod export;
pub mod raster;

use core_redact::{RedactionRegion, apply_redactions};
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
    Highlighter,
    Text,
    StepTag,
    Spotlight,
    FakeMosaic,
    SmartErase,
    SolidRedact,
    FrostedNoise,
    SemanticMask,
    RegionWatermark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BeautifyBackground {
    OceanBlue,
    SunsetGlow,
    EmeraldMint,
    LavenderMist,
    PureWhite,
    CarbonDark,
}

impl BeautifyBackground {
    pub const ALL: [BeautifyBackground; 6] = [
        BeautifyBackground::OceanBlue,
        BeautifyBackground::SunsetGlow,
        BeautifyBackground::EmeraldMint,
        BeautifyBackground::LavenderMist,
        BeautifyBackground::PureWhite,
        BeautifyBackground::CarbonDark,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::OceanBlue => "深海蓝",
            Self::SunsetGlow => "落日橙",
            Self::EmeraldMint => "薄荷绿",
            Self::LavenderMist => "暮光紫",
            Self::PureWhite => "极简白",
            Self::CarbonDark => "炭黑灰",
        }
    }

    pub fn gradient_stops(self) -> ([u8; 3], [u8; 3], [u8; 3]) {
        match self {
            // Anchor, mid, and luminous accent stops (used for UI swatches & mesh base)
            Self::OceanBlue => ([18, 28, 72], [58, 96, 224], [148, 92, 246]),
            Self::SunsetGlow => ([72, 26, 76], [232, 92, 126], [252, 178, 112]),
            Self::EmeraldMint => ([12, 42, 54], [20, 148, 134], [128, 224, 192]),
            Self::LavenderMist => ([158, 148, 246], [236, 168, 218], [148, 214, 248]),
            Self::PureWhite => ([234, 238, 246], [246, 248, 252], [255, 255, 255]),
            Self::CarbonDark => ([14, 16, 22], [32, 36, 48], [76, 84, 108]),
        }
    }

    /// 4 organic silk-mesh light blobs `(cx, cy, rx, ry, rgb, weight)` for Apple Sonoma / Shots.so depth.
    pub fn mesh_blobs(self) -> [(f32, f32, f32, f32, [u8; 3], f32); 4] {
        match self {
            // 极光蓝紫 (Sonoma Indigo + Cobalt + Violet Silk + Cyan Aura)
            Self::OceanBlue => [
                (0.18, 0.22, 0.55, 0.55, [48, 112, 246], 0.85),
                (0.84, 0.18, 0.52, 0.50, [164, 86, 248], 0.78),
                (0.76, 0.84, 0.58, 0.52, [42, 188, 242], 0.72),
                (0.14, 0.86, 0.48, 0.48, [30, 48, 128], 0.65),
            ],
            // 加州落日 (Plum Dusk + Coral Rose + Tangerine + Warm Gold)
            Self::SunsetGlow => [
                (0.16, 0.20, 0.56, 0.52, [242, 92, 134], 0.85),
                (0.82, 0.24, 0.54, 0.52, [252, 166, 98], 0.84),
                (0.74, 0.86, 0.56, 0.50, [172, 74, 188], 0.72),
                (0.20, 0.84, 0.48, 0.48, [96, 36, 98], 0.65),
            ],
            // 翡翠晨雾 (Deep Fjord + Emerald Aurora + Mint Glow + Aqua)
            Self::EmeraldMint => [
                (0.20, 0.20, 0.56, 0.54, [24, 162, 146], 0.84),
                (0.84, 0.22, 0.54, 0.52, [118, 224, 186], 0.76),
                (0.78, 0.84, 0.56, 0.52, [34, 138, 196], 0.70),
                (0.16, 0.82, 0.48, 0.48, [14, 54, 68], 0.68),
            ],
            // 糖果霓虹 (Pastel Iris + Peach Rose + Sky Mist + Pearl)
            Self::LavenderMist => [
                (0.18, 0.22, 0.58, 0.54, [168, 148, 250], 0.82),
                (0.82, 0.20, 0.56, 0.52, [248, 174, 210], 0.80),
                (0.78, 0.84, 0.58, 0.52, [138, 214, 252], 0.78),
                (0.22, 0.84, 0.54, 0.50, [252, 212, 184], 0.72),
            ],
            // 柔光画廊 (Architectural Pearl + Cool Silver + Warm Ivory)
            Self::PureWhite => [
                (0.20, 0.16, 0.65, 0.58, [255, 255, 255], 0.85),
                (0.84, 0.24, 0.60, 0.55, [224, 232, 246], 0.68),
                (0.72, 0.86, 0.62, 0.56, [246, 238, 242], 0.55),
                (0.18, 0.82, 0.58, 0.54, [230, 236, 244], 0.60),
            ],
            // 暗夜曜石 (Matte Obsidian + Titanium Keylight + Subtle Slate Glow)
            Self::CarbonDark => [
                (0.50, 0.12, 0.68, 0.48, [72, 82, 108], 0.68),
                (0.86, 0.30, 0.52, 0.50, [52, 58, 82], 0.58),
                (0.16, 0.78, 0.55, 0.52, [24, 28, 38], 0.65),
                (0.82, 0.84, 0.50, 0.50, [44, 48, 66], 0.52),
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BeautifyFrameStyle {
    /// Iconic native macOS frosted/matched window titlebar with crisp traffic-light controls.
    MacWindow,
    /// Shots.so / Raycast signature translucent frosted-glass outer bezel with specular rim.
    GlassBezel,
    /// Pure elevated card with subtle hairline rim.
    CleanCard,
    /// Borderless rounded screenshot with pure studio drop shadow only.
    None,
}

impl Default for BeautifyFrameStyle {
    fn default() -> Self {
        Self::MacWindow
    }
}

impl BeautifyFrameStyle {
    pub const ALL: [BeautifyFrameStyle; 4] = [
        BeautifyFrameStyle::MacWindow,
        BeautifyFrameStyle::GlassBezel,
        BeautifyFrameStyle::CleanCard,
        BeautifyFrameStyle::None,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeautifySettings {
    pub enabled: bool,
    pub frame_style: BeautifyFrameStyle,
    /// Auto-samples the screenshot's own edge color and adds clean breathing inset padding inside the card.
    pub auto_inset: bool,
    pub padding_px: u32,
    pub corner_radius: u32,
    pub shadow_strength: f32,
    pub glass_frame: bool,
    pub background: BeautifyBackground,
}

impl Default for BeautifySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            frame_style: BeautifyFrameStyle::MacWindow,
            auto_inset: true,
            padding_px: 28,
            corner_radius: 10,
            shadow_strength: 0.48,
            glass_frame: true,
            background: BeautifyBackground::OceanBlue,
        }
    }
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
    Highlighter {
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
    Spotlight {
        rect: PhysicalRect,
    },
    Redaction(RedactionRegion),
    WatermarkRegion(RegionWatermark),
}

impl Annotation {
    pub fn bounding_rect(&self) -> PhysicalRect {
        match self {
            Annotation::Rect { rect, .. }
            | Annotation::Ellipse { rect, .. }
            | Annotation::Spotlight { rect } => *rect,
            Annotation::Line { start, end, .. } | Annotation::Arrow { start, end, .. } => {
                let x0 = start.0.min(end.0).floor() as i32;
                let y0 = start.1.min(end.1).floor() as i32;
                let x1 = start.0.max(end.0).ceil() as i32;
                let y1 = start.1.max(end.1).ceil() as i32;
                PhysicalRect::new(x0, y0, (x1 - x0).max(4) as u32, (y1 - y0).max(4) as u32)
            }
            Annotation::Freehand { points, .. } | Annotation::Highlighter { points, .. } => {
                if points.is_empty() {
                    return PhysicalRect::default();
                }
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
                PhysicalRect::new(
                    min_x.floor() as i32,
                    min_y.floor() as i32,
                    (max_x - min_x).ceil().max(8.0) as u32,
                    (max_y - min_y).ceil().max(8.0) as u32,
                )
            }
            Annotation::Text {
                x,
                y,
                content,
                font_size,
                ..
            } => {
                let lines: Vec<&str> = content.lines().collect();
                let line_cnt = lines.len().max(1) as f32;
                let max_chars = lines
                    .iter()
                    .map(|l| {
                        l.chars()
                            .map(|c| if c.is_ascii() { 0.62 } else { 1.05 })
                            .sum::<f32>()
                    })
                    .fold(2.0f32, f32::max);
                let w = (max_chars * font_size + 12.0).ceil().max(32.0) as u32;
                let h = (line_cnt * font_size * 1.25 + 6.0).ceil().max(24.0) as u32;
                PhysicalRect::new(x.floor() as i32, y.floor() as i32, w, h)
            }
            Annotation::StepTag { cx, cy, radius, .. } => {
                let d = (radius * 2.2).ceil() as u32;
                PhysicalRect::new((cx - radius * 1.1).floor() as i32, (cy - radius * 1.1).floor() as i32, d, d)
            }
            Annotation::Redaction(r) => r.rect,
            Annotation::WatermarkRegion(rw) => rw.rect,
        }
    }

    pub fn hit_test(&self, px: f32, py: f32, tol: f32) -> bool {
        match self {
            Annotation::Line { start, end, stroke_width, .. }
            | Annotation::Arrow { start, end, stroke_width, .. } => {
                point_to_segment_dist((px, py), *start, *end) <= (stroke_width * 0.6 + tol)
            }
            Annotation::Freehand { points, stroke_width, .. }
            | Annotation::Highlighter { points, stroke_width, .. } => {
                let th = stroke_width * 0.6 + tol;
                if points.len() == 1 {
                    (px - points[0].0).hypot(py - points[0].1) <= th
                } else {
                    points
                        .windows(2)
                        .any(|w| point_to_segment_dist((px, py), w[0], w[1]) <= th)
                }
            }
            Annotation::StepTag { cx, cy, radius, .. } => {
                (px - cx).hypot(py - cy) <= radius + tol
            }
            _ => {
                let r = self.bounding_rect().expanded(tol.ceil() as i32);
                px >= r.x as f32
                    && px <= r.right() as f32
                    && py >= r.y as f32
                    && py <= r.bottom() as f32
            }
        }
    }

    pub fn translate(&mut self, dx: f32, dy: f32) {
        let idx = dx.round() as i32;
        let idy = dy.round() as i32;
        match self {
            Annotation::Rect { rect, .. }
            | Annotation::Ellipse { rect, .. }
            | Annotation::Spotlight { rect } => {
                rect.x += idx;
                rect.y += idy;
            }
            Annotation::Line { start, end, .. } | Annotation::Arrow { start, end, .. } => {
                start.0 += dx;
                start.1 += dy;
                end.0 += dx;
                end.1 += dy;
            }
            Annotation::Freehand { points, .. } | Annotation::Highlighter { points, .. } => {
                for p in points {
                    p.0 += dx;
                    p.1 += dy;
                }
            }
            Annotation::Text { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            Annotation::StepTag { cx, cy, .. } => {
                *cx += dx;
                *cy += dy;
            }
            Annotation::Redaction(r) => {
                r.rect.x += idx;
                r.rect.y += idy;
            }
            Annotation::WatermarkRegion(rw) => {
                rw.rect.x += idx;
                rw.rect.y += idy;
            }
        }
    }

    pub fn resize_to(&mut self, new_rect: PhysicalRect) {
        if new_rect.width < 4 || new_rect.height < 4 {
            return;
        }
        let old = self.bounding_rect();
        match self {
            Annotation::Rect { rect, .. }
            | Annotation::Ellipse { rect, .. }
            | Annotation::Spotlight { rect } => {
                *rect = new_rect;
            }
            Annotation::Redaction(r) => {
                r.rect = new_rect;
            }
            Annotation::WatermarkRegion(rw) => {
                rw.rect = new_rect;
            }
            Annotation::Line { start, end, .. } | Annotation::Arrow { start, end, .. } => {
                let sx = new_rect.width as f32 / (old.width.max(1) as f32);
                let sy = new_rect.height as f32 / (old.height.max(1) as f32);
                start.0 = new_rect.x as f32 + (start.0 - old.x as f32) * sx;
                start.1 = new_rect.y as f32 + (start.1 - old.y as f32) * sy;
                end.0 = new_rect.x as f32 + (end.0 - old.x as f32) * sx;
                end.1 = new_rect.y as f32 + (end.1 - old.y as f32) * sy;
            }
            Annotation::Freehand { points, .. } | Annotation::Highlighter { points, .. } => {
                let sx = new_rect.width as f32 / (old.width.max(1) as f32);
                let sy = new_rect.height as f32 / (old.height.max(1) as f32);
                for p in points {
                    p.0 = new_rect.x as f32 + (p.0 - old.x as f32) * sx;
                    p.1 = new_rect.y as f32 + (p.1 - old.y as f32) * sy;
                }
            }
            Annotation::StepTag { cx, cy, radius, .. } => {
                *cx = new_rect.x as f32 + new_rect.width as f32 * 0.5;
                *cy = new_rect.y as f32 + new_rect.height as f32 * 0.5;
                *radius = (new_rect.width.min(new_rect.height) as f32 * 0.45).clamp(12.0, 48.0);
            }
            Annotation::Text { x, y, font_size, .. } => {
                let ratio = (new_rect.height as f32 / old.height.max(1) as f32).clamp(0.4, 3.0);
                *x = new_rect.x as f32;
                *y = new_rect.y as f32;
                *font_size = (*font_size * ratio).clamp(14.0, 120.0);
            }
        }
    }
}

fn point_to_segment_dist(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    let t = if len_sq < 1e-4 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / len_sq).clamp(0.0, 1.0)
    };
    let cx = a.0 + t * dx;
    let cy = a.1 + t * dy;
    (p.0 - cx).hypot(p.1 - cy)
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
    pub beautify: BeautifySettings,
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
            beautify: BeautifySettings::default(),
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

    /// Finds the topmost annotation intersecting `(px, py)` in base-image physical pixels.
    pub fn hit_test_annotation(&self, px: f32, py: f32, tol: f32) -> Option<usize> {
        for i in (0..self.annotations.len()).rev() {
            if self.annotations[i].hit_test(px, py, tol) {
                return Some(i);
            }
        }
        None
    }

    /// Removes a specific annotation by index and pushes it to the redo stack.
    /// If a StepTag is removed, remaining StepTags are cleanly renumbered (1, 2, 3...).
    pub fn remove_annotation(&mut self, idx: usize) -> Option<Annotation> {
        if idx < self.annotations.len() {
            let removed = self.annotations.remove(idx);
            let was_step = matches!(removed, Annotation::StepTag { .. });
            self.redo_stack.push(removed.clone());
            if was_step {
                self.renumber_step_tags();
            }
            Some(removed)
        } else {
            None
        }
    }

    pub fn renumber_step_tags(&mut self) {
        let mut next = 1u32;
        for ann in &mut self.annotations {
            if let Annotation::StepTag { number, .. } = ann {
                *number = next;
                next += 1;
            }
        }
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

        // Pass 1: Destroy all redacted pixel regions irreversibly using joint exclusion mask
        // so stacked/overlapping partial boxes NEVER sample pixels from sibling redacted boxes!
        let redactions: Vec<RedactionRegion> = self
            .annotations
            .iter()
            .filter_map(|ann| match ann {
                Annotation::Redaction(r) => Some(r.clone()),
                _ => None,
            })
            .collect();
        apply_redactions(&mut full, &redactions, fresh_export_entropy);

        // Pass 1.5: Spotlight veil (dims everything outside spotlight rects while keeping focus bright!)
        let spotlights: Vec<PhysicalRect> = self
            .annotations
            .iter()
            .filter_map(|ann| match ann {
                Annotation::Spotlight { rect } if !rect.is_empty() => Some(*rect),
                _ => None,
            })
            .collect();
        if !spotlights.is_empty() {
            raster::apply_spotlights(&mut full, &spotlights);
        }

        // Pass 2: Rasterize vector annotations
        for ann in &self.annotations {
            if !matches!(
                ann,
                Annotation::Redaction(_)
                    | Annotation::WatermarkRegion(_)
                    | Annotation::Spotlight { .. }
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

        // Pass 4 + 5: Visible Watermark (+ Optional Beautifier Frame) + Invisible 2D-DCT Blind Watermark
        let mut stage = if self.watermark.visible_enabled || !region_watermarks.is_empty() {
            let mut vis_only = self.watermark.clone();
            vis_only.blind_enabled = false;
            let mut ctx = self.watermark_ctx.clone();
            ctx.image_width = cropped.width;
            ctx.image_height = cropped.height;
            ctx.scale_factor = cropped.scale();
            apply_full_watermark(&cropped, &vis_only, &ctx, &region_watermarks)
        } else {
            cropped
        };

        if self.beautify.enabled {
            stage = apply_beautifier(&stage, &self.beautify);
        }

        if self.watermark.blind_enabled {
            let mut blind_only = self.watermark.clone();
            blind_only.visible_enabled = false;
            let mut ctx = self.watermark_ctx.clone();
            ctx.image_width = stage.width;
            ctx.image_height = stage.height;
            ctx.scale_factor = stage.scale();
            apply_full_watermark(&stage, &blind_only, &ctx, &[])
        } else {
            stage
        }
    }

    /// Renders ONLY the redactions onto a cloned image (for fast GPU preview texture updates).
    pub fn render_redactions_preview(&self) -> RgbaImage {
        let mut full = self.base_image.clone();
        let redactions: Vec<RedactionRegion> = self
            .annotations
            .iter()
            .filter_map(|ann| match ann {
                Annotation::Redaction(r) => Some(r.clone()),
                _ => None,
            })
            .collect();
        apply_redactions(&mut full, &redactions, false);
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

/// Samples the dominant edge color of `src` (median of border pixels) so auto-inset and macOS
/// titlebar seamlessly match light or dark screenshots.
fn sample_image_edge_color(src: &RgbaImage) -> [u8; 3] {
    let w = src.width;
    let h = src.height;
    if w == 0 || h == 0 {
        return [24, 26, 32];
    }
    let step_x = (w / 48).max(1);
    let step_y = (h / 48).max(1);
    let mut rs = Vec::with_capacity(200);
    let mut gs = Vec::with_capacity(200);
    let mut bs = Vec::with_capacity(200);
    let mut push_px = |x: u32, y: u32| {
        let p = src.get_pixel(x.min(w - 1), y.min(h - 1));
        rs.push(p[0]);
        gs.push(p[1]);
        bs.push(p[2]);
    };
    let mut x = 0;
    while x < w {
        push_px(x, 0);
        push_px(x, h - 1);
        x += step_x;
    }
    let mut y = 0;
    while y < h {
        push_px(0, y);
        push_px(w - 1, y);
        y += step_y;
    }
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = rs.len() / 2;
    [rs[mid], gs[mid], bs[mid]]
}

/// Wraps a screenshot inside a CleanShot X / Xnapper / Shots.so-grade studio composition:
/// - 4-lobe organic silk mesh wallpaper with soft wave modulation & micro-dither
/// - Automatic edge-matched inner breathing inset (`auto_inset`) so tight crops look balanced
/// - Choice of iconic frame styles: Native macOS Window (auto-tinted titlebar + traffic lights),
///   Frosted Glass Bezel, Clean Card, or Shadow-Only
/// - Two-layer physical studio drop shadow (contact + ambient elevation)
pub fn apply_beautifier(src: &RgbaImage, cfg: &BeautifySettings) -> RgbaImage {
    let scale = src.scale().max(1.0);
    let pad = ((cfg.padding_px as f32) * scale).round().clamp(1.0, 200.0) as u32;
    let edge_rgb = sample_image_edge_color(src);
    let is_dark_card =
        (edge_rgb[0] as u32 * 299 + edge_rgb[1] as u32 * 587 + edge_rgb[2] as u32 * 114) < 128_000;

    let inset_u = if cfg.auto_inset {
        (12.0 * scale).round().clamp(6.0, 28.0) as u32
    } else {
        0
    };
    let titlebar_u = if cfg.frame_style == BeautifyFrameStyle::MacWindow {
        (28.0 * scale).round().clamp(20.0, 64.0) as u32
    } else {
        0
    };
    let bezel_f = if cfg.frame_style == BeautifyFrameStyle::GlassBezel {
        (7.0 * scale).round().clamp(4.0, 18.0)
    } else {
        0.0
    };
    let bezel_u = bezel_f as u32;

    let card_w = src.width + inset_u * 2;
    let card_h = src.height + inset_u * 2 + titlebar_u;
    let rad = ((cfg.corner_radius as f32) * scale)
        .round()
        .min((card_w.min(card_h) as f32) * 0.25);
    let outer_rad = rad + bezel_f * 0.85;

    let out_w = card_w + (pad + bezel_u) * 2;
    let out_h = card_h + (pad + bezel_u) * 2;
    let mut pixels = vec![0u8; (out_w as usize) * (out_h as usize) * 4];

    let (c0, _, _) = cfg.background.gradient_stops();
    let blobs = cfg.background.mesh_blobs();
    let is_light_bg = matches!(
        cfg.background,
        BeautifyBackground::PureWhite | BeautifyBackground::LavenderMist
    );
    let shadow_alpha = cfg.shadow_strength.clamp(0.0, 1.0);

    // Two-layer studio shadow scaled smoothly down to 1px padding so tiny margins stay clean!
    let amb_blur = (pad as f32 * 0.45).clamp(1.5, 64.0);
    let amb_dy = (pad as f32 * 0.18).clamp(0.5, 24.0);
    let con_blur = (pad as f32 * 0.14).clamp(1.0, 14.0);
    let con_dy = (pad as f32 * 0.06).clamp(0.5, 6.0);

    let card_ox = pad + bezel_u;
    let card_oy = pad + bezel_u;
    let img_ox = card_ox + inset_u;
    let img_oy = card_oy + titlebar_u + inset_u;

    let cw_f = card_w as f32;
    let ch_f = card_h as f32;
    let half_w = cw_f * 0.5;
    let half_h = ch_f * 0.5;
    let outer_hw = half_w + bezel_f;
    let outer_hh = half_h + bezel_f;
    let cx = card_ox as f32 + half_w;
    let cy = card_oy as f32 + half_h;

    // Auto-tinted macOS window titlebar color (slightly elevated from screenshot's edge tone)
    let tb_rgb: [f32; 3] = if is_dark_card {
        [
            (edge_rgb[0] as f32 + 12.0).clamp(24.0, 56.0),
            (edge_rgb[1] as f32 + 13.0).clamp(26.0, 58.0),
            (edge_rgb[2] as f32 + 16.0).clamp(32.0, 66.0),
        ]
    } else {
        [
            (edge_rgb[0] as f32 * 0.96 + 8.0).clamp(234.0, 248.0),
            (edge_rgb[1] as f32 * 0.96 + 8.0).clamp(236.0, 249.0),
            (edge_rgb[2] as f32 * 0.96 + 9.0).clamp(239.0, 251.0),
        ]
    };

    // Traffic light dot geometry (macOS standard proportions)
    let dot_r = (5.4 * scale).clamp(3.5, 13.0);
    let dot_cy = card_oy as f32 + (titlebar_u as f32) * 0.5;
    let dot_x0 = card_ox as f32 + (16.0 * scale);
    let dot_step = 18.0 * scale;
    let dots: [(f32, [f32; 3], [f32; 3]); 3] = [
        (dot_x0, [255.0, 95.0, 86.0], [224.0, 68.0, 62.0]),
        (dot_x0 + dot_step, [255.0, 189.0, 46.0], [222.0, 161.0, 35.0]),
        (dot_x0 + dot_step * 2.0, [39.0, 201.0, 63.0], [26.0, 170.0, 41.0]),
    ];

    let sdf_round_box = |px: f32, py: f32, bcx: f32, bcy: f32, hw: f32, hh: f32, r: f32| -> f32 {
        let rr = r.min(hw.min(hh));
        let qx = (px - bcx).abs() - (hw - rr);
        let qy = (py - bcy).abs() - (hh - rr);
        let outside = qx.max(0.0).hypot(qy.max(0.0));
        let inside = qx.max(qy).min(0.0);
        outside + inside - rr
    };

    for y in 0..out_h {
        let fy = y as f32 / (out_h.max(1) as f32);
        let row_off = (y as usize) * (out_w as usize) * 4;
        for x in 0..out_w {
            let fx = x as f32 / (out_w.max(1) as f32);
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;

            // 1. Organic 4-lobe silk mesh wallpaper (Sonoma / Xnapper aesthetic)
            let wave = ((fx * 3.1 + fy * 2.2).sin() * 0.035) + ((fx * 2.0 - fy * 3.4).cos() * 0.025);
            let wx = fx + wave;
            let wy = fy - wave * 0.8;

            let mut acc_r = c0[0] as f32 * 0.42;
            let mut acc_g = c0[1] as f32 * 0.42;
            let mut acc_b = c0[2] as f32 * 0.42;
            let mut acc_w = 0.42f32;
            for &(bx, by, rx, ry, col, wt) in &blobs {
                let dx = (wx - bx) / rx;
                let dy = (wy - by) / ry;
                let g = (-(dx * dx + dy * dy) * 1.35).exp() * wt;
                acc_r += col[0] as f32 * g;
                acc_g += col[1] as f32 * g;
                acc_b += col[2] as f32 * g;
                acc_w += g;
            }
            let mut br = acc_r / acc_w;
            let mut bg = acc_g / acc_w;
            let mut bb = acc_b / acc_w;

            // Subtle silk ribbon sheen across diagonal
            let ribbon = (-( (fx * 0.85 - fy * 0.65 - 0.12).powi(2) * 14.0 )).exp()
                * if is_light_bg { 0.05 } else { 0.08 };
            br = br * (1.0 - ribbon) + 255.0 * ribbon;
            bg = bg * (1.0 - ribbon) + 255.0 * ribbon;
            bb = bb * (1.0 - ribbon) + 255.0 * ribbon;

            let d_outer = sdf_round_box(px, py, cx, cy, outer_hw, outer_hh, outer_rad);
            let d_card = sdf_round_box(px, py, cx, cy, half_w, half_h, rad);

            // 2. Two-layer studio drop shadow outside the outer frame (continuous right up to edge!)
            if shadow_alpha > 0.01 && d_outer > -1.0 {
                let sd_amb = sdf_round_box(px, py, cx, cy + amb_dy, outer_hw * 0.985, outer_hh * 0.985, outer_rad);
                let mut total_sh = 0.0f32;
                if sd_amb < amb_blur * 2.4 {
                    let norm = (sd_amb.max(0.0) / amb_blur).clamp(0.0, 2.5);
                    total_sh += (-norm * norm * 2.0).exp() * shadow_alpha * 0.74;
                }
                let sd_con = sdf_round_box(px, py, cx, cy + con_dy, outer_hw, outer_hh, outer_rad);
                if sd_con < con_blur * 2.2 {
                    let norm = (sd_con.max(0.0) / con_blur).clamp(0.0, 2.5);
                    total_sh += (-norm * norm * 2.8).exp() * shadow_alpha * 0.46;
                }
                let sh_clamp = total_sh.clamp(0.0, 0.88);
                let inv = 1.0 - sh_clamp;
                br = br * inv + 4.0 * sh_clamp * (1.0 - inv);
                bg = bg * inv + 6.0 * sh_clamp * (1.0 - inv);
                bb = bb * inv + 14.0 * sh_clamp * (1.0 - inv);
            }

            // 3. Optional Shots.so translucent frosted glass outer bezel
            if cfg.frame_style == BeautifyFrameStyle::GlassBezel {
                let outer_cov = (0.5 - d_outer).clamp(0.0, 1.0);
                if outer_cov > 0.001 {
                    let glass_tint = if is_light_bg { 0.56 } else { 0.20 };
                    let top_spec = (1.0 - ((py - (cy - outer_hh)) / (outer_hh * 2.0)).clamp(0.0, 1.0)) * 0.14;
                    let a = (glass_tint + top_spec) * outer_cov;
                    br = br * (1.0 - a) + 255.0 * a;
                    bg = bg * (1.0 - a) + 255.0 * a;
                    bb = bb * (1.0 - a) + 255.0 * a;
                }
                if d_outer.abs() <= 0.9 {
                    let rim = (1.0 - d_outer.abs() / 0.9) * if is_light_bg { 0.65 } else { 0.42 };
                    br = br * (1.0 - rim) + 255.0 * rim;
                    bg = bg * (1.0 - rim) + 255.0 * rim;
                    bb = bb * (1.0 - rim) + 255.0 * rim;
                }
            }

            // 4. Composite inner rounded card (titlebar + auto-inset + 100% bit-exact screenshot pixels)
            let mut is_pure_src_pixel = false;
            let card_cov = (0.5 - d_card).clamp(0.0, 1.0);
            if card_cov > 0.001 && x >= card_ox && x < card_ox + card_w && y >= card_oy && y < card_oy + card_h {
                let (mut sr, mut sg, mut sb) = if titlebar_u > 0 && y < card_oy + titlebar_u {
                    // Native macOS titlebar gradient + 1px bottom hairline + traffic lights
                    let ty = (y - card_oy) as f32 / (titlebar_u as f32);
                    let lift = (1.0 - ty) * if is_dark_card { 5.0 } else { 4.0 };
                    let mut tr = (tb_rgb[0] + lift).min(255.0);
                    let mut tg = (tb_rgb[1] + lift).min(255.0);
                    let mut tb = (tb_rgb[2] + lift).min(255.0);
                    if y + 1 == card_oy + titlebar_u {
                        let sep = if is_dark_card { 0.10 } else { 0.08 };
                        let sc = if is_dark_card { 255.0 } else { 0.0 };
                        tr = tr * (1.0 - sep) + sc * sep;
                        tg = tg * (1.0 - sep) + sc * sep;
                        tb = tb * (1.0 - sep) + sc * sep;
                    }
                    // Anti-aliased macOS red/yellow/green window dots
                    for &(dx_c, fill, stroke) in &dots {
                        let dist = (px - dx_c).hypot(py - dot_cy) - dot_r;
                        let cov = (0.5 - dist).clamp(0.0, 1.0);
                        if cov > 0.001 {
                            let is_rim = dist > -1.0 * scale.min(1.5);
                            let col = if is_rim { stroke } else { fill };
                            tr = tr * (1.0 - cov) + col[0] * cov;
                            tg = tg * (1.0 - cov) + col[1] * cov;
                            tb = tb * (1.0 - cov) + col[2] * cov;
                        }
                    }
                    (tr, tg, tb)
                } else if x >= img_ox && x < img_ox + src.width && y >= img_oy && y < img_oy + src.height {
                    let sp = src.get_pixel(x - img_ox, y - img_oy);
                    if card_cov >= 0.999 && d_card.abs() > 0.85 {
                        is_pure_src_pixel = true;
                        let idx = row_off + (x as usize) * 4;
                        pixels[idx] = sp[0];
                        pixels[idx + 1] = sp[1];
                        pixels[idx + 2] = sp[2];
                        pixels[idx + 3] = 255;
                    }
                    (sp[0] as f32, sp[1] as f32, sp[2] as f32)
                } else {
                    // Auto-matched breathing inset color around screenshot
                    (edge_rgb[0] as f32, edge_rgb[1] as f32, edge_rgb[2] as f32)
                };

                if is_pure_src_pixel {
                    continue;
                }

                // Subtle top specular highlight along card top edge for macOS glass realism
                if cfg.frame_style != BeautifyFrameStyle::None && y == card_oy {
                    let spec = if is_dark_card { 0.18 } else { 0.45 };
                    sr = sr * (1.0 - spec) + 255.0 * spec;
                    sg = sg * (1.0 - spec) + 255.0 * spec;
                    sb = sb * (1.0 - spec) + 255.0 * spec;
                }

                let inv = 1.0 - card_cov;
                br = sr * card_cov + br * inv;
                bg = sg * card_cov + bg * inv;
                bb = sb * card_cov + bb * inv;
            }

            // Crisp 1px border around card (for MacWindow / CleanCard / GlassBezel)
            if cfg.frame_style != BeautifyFrameStyle::None && d_card.abs() <= 0.85 {
                let rim = (1.0 - d_card.abs() / 0.85) * if is_dark_card { 0.24 } else { 0.16 };
                let rim_col = if is_dark_card { 255.0 } else { 20.0 };
                br = br * (1.0 - rim) + rim_col * rim;
                bg = bg * (1.0 - rim) + rim_col * rim;
                bb = bb * (1.0 - rim) + rim_col * rim;
            }

            // Micro-dither (0.5 LSB) to eliminate 8-bit gradient banding
            let dither = ((((x.wrapping_mul(73856093)) ^ (y.wrapping_mul(19349663))) & 0xFF) as f32 / 255.0 - 0.5) * 0.8;
            let idx = row_off + (x as usize) * 4;
            pixels[idx] = (br + dither).round().clamp(0.0, 255.0) as u8;
            pixels[idx + 1] = (bg + dither).round().clamp(0.0, 255.0) as u8;
            pixels[idx + 2] = (bb + dither).round().clamp(0.0, 255.0) as u8;
            pixels[idx + 3] = 255;
        }
    }

    RgbaImage {
        width: out_w,
        height: out_h,
        scale_factor: src.scale_factor,
        pixels,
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

    #[test]
    fn beautifier_and_editable_highlighter_work_cleanly() {
        let base = RgbaImage::from_solid(120, 80, [250, 250, 252, 255]);
        let mut sess = CaptureSession::new(base);
        sess.push_annotation(Annotation::Highlighter {
            points: vec![(15.0, 40.0), (95.0, 40.0)],
            color: [250, 204, 21, 110],
            stroke_width: 18.0,
        });
        assert_eq!(sess.hit_test_annotation(50.0, 40.0, 4.0), Some(0));
        sess.annotations[0].translate(0.0, 10.0);
        assert_eq!(sess.hit_test_annotation(50.0, 50.0, 4.0), Some(0));
        sess.beautify = BeautifySettings {
            enabled: true,
            frame_style: BeautifyFrameStyle::CleanCard,
            auto_inset: false,
            padding_px: 24,
            corner_radius: 12,
            shadow_strength: 0.4,
            glass_frame: false,
            background: BeautifyBackground::OceanBlue,
        };
        let out = sess.render_flattened(false);
        assert_eq!(out.width, 120 + 48);
        assert_eq!(out.height, 80 + 48);
        // Corner backdrop pixel should have blue gradient tint (not white)
        let corner = out.get_pixel(4, 4);
        assert!(corner[2] > corner[0], "expected ocean blue backdrop, got {:?}", corner);
        // Pixel immediately below bottom edge of card must be shadowed (no bright un-shadowed gap!)
        let top_above = out.get_pixel(out.width / 2, 18);
        let bottom_below = out.get_pixel(out.width / 2, 24 + 80 + 3);
        let luma = |p: [u8; 4]| p[0] as u32 + p[1] as u32 + p[2] as u32;
        assert!(
            luma(bottom_below) < luma(top_above),
            "expected continuous shadow under card bottom edge: top={top_above:?}, bottom={bottom_below:?}"
        );
    }
}
