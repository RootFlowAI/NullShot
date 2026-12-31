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
            // Refined Apple / CleanShot X studio palettes (deep anchor, mid tone, soft radial glow)
            Self::OceanBlue => ([20, 34, 72], [44, 102, 206], [122, 168, 248]),
            Self::SunsetGlow => ([68, 32, 78], [218, 98, 128], [248, 184, 134]),
            Self::EmeraldMint => ([16, 46, 54], [26, 128, 122], [122, 210, 188]),
            Self::LavenderMist => ([108, 118, 222], [166, 136, 230], [238, 202, 226]),
            Self::PureWhite => ([232, 236, 244], [244, 246, 250], [254, 254, 255]),
            Self::CarbonDark => ([16, 18, 24], [32, 36, 46], [62, 68, 86]),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeautifySettings {
    pub enabled: bool,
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
            padding_px: 44,
            corner_radius: 12,
            shadow_strength: 0.45,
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

        // Pass 1: Destroy all redacted pixel regions irreversibly
        for ann in &self.annotations {
            if let Annotation::Redaction(region) = ann {
                apply_redaction(&mut full, region, fresh_export_entropy);
            }
        }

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

/// Wraps a screenshot inside a studio-grade mesh gradient backdrop with optional frosted glass bezel,
/// crisp anti-aliased rounded corners, and a realistic 2-layer elevation drop shadow (contact + ambient).
pub fn apply_beautifier(src: &RgbaImage, cfg: &BeautifySettings) -> RgbaImage {
    let scale = src.scale().max(1.0);
    let pad = ((cfg.padding_px as f32) * scale).round().clamp(16.0, 260.0) as u32;
    let bezel = if cfg.glass_frame {
        (7.0 * scale).round().clamp(4.0, 18.0)
    } else {
        0.0
    };
    let bezel_u = bezel as u32;
    let rad = ((cfg.corner_radius as f32) * scale)
        .round()
        .min((src.width.min(src.height) as f32) * 0.22);
    let outer_rad = rad + bezel * 0.85;

    let out_w = src.width + (pad + bezel_u) * 2;
    let out_h = src.height + (pad + bezel_u) * 2;
    let mut pixels = vec![0u8; (out_w as usize) * (out_h as usize) * 4];

    let (c0, c1, c2) = cfg.background.gradient_stops();
    let is_light_bg = matches!(cfg.background, BeautifyBackground::PureWhite | BeautifyBackground::LavenderMist);
    let shadow_alpha = cfg.shadow_strength.clamp(0.0, 0.85);

    // Two-layer studio shadow: tight contact shadow + wide soft ambient elevation shadow
    let amb_blur = (pad as f32 * 0.62).clamp(14.0, 72.0);
    let amb_dy = (pad as f32 * 0.26).clamp(5.0, 30.0);
    let con_blur = (pad as f32 * 0.16).clamp(4.0, 16.0);
    let con_dy = (pad as f32 * 0.06).clamp(2.0, 8.0);

    let img_ox = pad + bezel_u;
    let img_oy = pad + bezel_u;
    let sw = src.width as f32;
    let sh = src.height as f32;
    let half_w = sw * 0.5;
    let half_h = sh * 0.5;
    let outer_hw = half_w + bezel;
    let outer_hh = half_h + bezel;
    let cx = img_ox as f32 + half_w;
    let cy = img_oy as f32 + half_h;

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

            // Smooth studio mesh gradient: diagonal base + soft top-right radial glow + subtle corner vignette
            let diag = (fx * 0.62 + (1.0 - fy) * 0.38).clamp(0.0, 1.0);
            let mut br = c0[0] as f32 * (1.0 - diag) + c1[0] as f32 * diag;
            let mut bg = c0[1] as f32 * (1.0 - diag) + c1[1] as f32 * diag;
            let mut bb = c0[2] as f32 * (1.0 - diag) + c1[2] as f32 * diag;

            let gx = fx - 0.78;
            let gy = fy - 0.16;
            let glow = (-(gx * gx * 2.1 + gy * gy * 2.6)).exp() * 0.58;
            br = br * (1.0 - glow) + c2[0] as f32 * glow;
            bg = bg * (1.0 - glow) + c2[1] as f32 * glow;
            bb = bb * (1.0 - glow) + c2[2] as f32 * glow;

            // Subtle vignette at outer corners for studio depth
            let vx = (fx - 0.5) * 2.0;
            let vy = (fy - 0.5) * 2.0;
            let vig = (1.0 - (vx * vx + vy * vy) * if is_light_bg { 0.03 } else { 0.12 }).clamp(0.82, 1.0);
            br *= vig;
            bg *= vig;
            bb *= vig;

            let d_outer = sdf_round_box(px, py, cx, cy, outer_hw, outer_hh, outer_rad);
            let d_card = sdf_round_box(px, py, cx, cy, half_w, half_h, rad);

            // Realistic 2-layer drop shadow everywhere outside the outer frame (ZERO un-shadowed gap!)
            if shadow_alpha > 0.01 && d_outer > -1.0 {
                let sd_amb = sdf_round_box(px, py, cx, cy + amb_dy, outer_hw * 0.985, outer_hh * 0.985, outer_rad);
                let mut total_sh = 0.0f32;
                if sd_amb < amb_blur * 2.4 {
                    let norm = (sd_amb.max(0.0) / amb_blur).clamp(0.0, 2.5);
                    total_sh += (-norm * norm * 2.1).exp() * shadow_alpha * 0.72;
                }
                let sd_con = sdf_round_box(px, py, cx, cy + con_dy, outer_hw, outer_hh, outer_rad);
                if sd_con < con_blur * 2.2 {
                    let norm = (sd_con.max(0.0) / con_blur).clamp(0.0, 2.5);
                    total_sh += (-norm * norm * 2.8).exp() * shadow_alpha * 0.45;
                }
                let sh_clamp = total_sh.clamp(0.0, 0.86);
                let inv = 1.0 - sh_clamp;
                // Slightly cool-tinted shadow for natural Apple look
                br = br * inv + 6.0 * sh_clamp * (1.0 - inv);
                bg = bg * inv + 9.0 * sh_clamp * (1.0 - inv);
                bb = bb * inv + 16.0 * sh_clamp * (1.0 - inv);
            }

            // Optional frosted glass outer bezel ring around the screenshot
            if cfg.glass_frame {
                let outer_cov = (0.5 - d_outer).clamp(0.0, 1.0);
                if outer_cov > 0.001 {
                    let glass_tint = if is_light_bg { 0.48 } else { 0.17 };
                    let top_spec =
                        (1.0 - ((py - (cy - outer_hh)) / (outer_hh * 2.0)).clamp(0.0, 1.0)) * 0.09;
                    let a = (glass_tint + top_spec) * outer_cov;
                    br = br * (1.0 - a) + 255.0 * a;
                    bg = bg * (1.0 - a) + 255.0 * a;
                    bb = bb * (1.0 - a) + 255.0 * a;
                }
                // Crisp 1px outer glass specular edge
                if d_outer.abs() <= 0.9 {
                    let rim_strength = if is_light_bg { 0.55 } else { 0.34 };
                    let rim = (1.0 - d_outer.abs() / 0.9) * rim_strength;
                    br = br * (1.0 - rim) + 255.0 * rim;
                    bg = bg * (1.0 - rim) + 255.0 * rim;
                    bb = bb * (1.0 - rim) + 255.0 * rim;
                }
            }

            // Composite crisp anti-aliased rounded screenshot inside the card
            let card_cov = (0.5 - d_card).clamp(0.0, 1.0);
            if card_cov > 0.001 && x >= img_ox && x < img_ox + src.width && y >= img_oy && y < img_oy + src.height {
                let sp = src.get_pixel(x - img_ox, y - img_oy);
                let inv = 1.0 - card_cov;
                br = sp[0] as f32 * card_cov + br * inv;
                bg = sp[1] as f32 * card_cov + bg * inv;
                bb = sp[2] as f32 * card_cov + bb * inv;
            }

            // Crisp 1px inner hairline border around the screenshot itself
            if d_card.abs() <= 0.85 {
                let rim = (1.0 - d_card.abs() / 0.85) * if cfg.glass_frame { 0.22 } else { 0.26 };
                let rim_col = if is_light_bg { 140.0 } else { 255.0 };
                br = br * (1.0 - rim) + rim_col * rim;
                bg = bg * (1.0 - rim) + rim_col * rim;
                bb = bb * (1.0 - rim) + rim_col * rim;
            }

            // Micro-dither (0.5 LSB) to eliminate 8-bit gradient banding completely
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
