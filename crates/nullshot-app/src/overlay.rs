use crate::icons::{IconKind, draw_icon, tool_icon_button, tool_labeled_button};
use crate::theme::{Appearance, Palette, mac_toggle, overlay_palette};
use core_engine::{Annotation, CaptureSession, ToolKind};
use core_redact::{
    RedactionMode, RedactionOptions, RedactionRegion, SensitiveMatch, detect_sensitive_blocks,
    expand_with_ocr_guard, render_redaction_patch,
};
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Shadow, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportId,
};
use platform_api::{
    DisplayInfo, LiveRedactionZone, OcrTextBlock, PhysicalRect, PlatformBackend, RecordingFormat,
    RgbaImage, WindowInfo,
};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureIntent {
    Standard,
    QuickOcr,
    ScrollCapture,
    Record(RecordingFormat),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    None,
    Selecting { anchor: Pos2 },
    MovingSelection { offset: Vec2 },
    Resizing { handle: ResizeHandle },
    Drawing { start_img: (f32, f32) },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResizeHandle {
    TopLeft,
    Top,
    TopRight,
    Left,
    Right,
    BottomLeft,
    Bottom,
    BottomRight,
}

#[derive(Debug, Clone)]
pub struct RedactionUiSettings {
    pub mode: RedactionMode,
    pub block_size: u32,
    pub safe_padding_px: i32,
    pub snap_to_ocr: bool,
    pub length_jitter_px: u32,
    pub solid_color: [u8; 4],
}

impl Default for RedactionUiSettings {
    fn default() -> Self {
        Self {
            mode: RedactionMode::FakeMosaic,
            block_size: 14,
            safe_padding_px: 2,
            snap_to_ocr: false,
            length_jitter_px: 0,
            solid_color: [16, 18, 24, 255],
        }
    }
}

pub enum OverlayOutcome {
    Active,
    Cancelled,
    CopiedToClipboard(String),
    SavedToFile(String),
    PinImage {
        image: RgbaImage,
        pos: Pos2,
    },
    StartScroll {
        display_id: u32,
        logical_x: f32,
        logical_y: f32,
        logical_w: f32,
        logical_h: f32,
        auto_scroll: bool,
    },
    StartRecord {
        display_id: u32,
        logical_x: f32,
        logical_y: f32,
        logical_w: f32,
        logical_h: f32,
        format: RecordingFormat,
        live_redactions: Vec<LiveRedactionZone>,
    },
}

enum AsyncOcrResult {
    AutoRedact {
        crop_rect: PhysicalRect,
        blocks: Vec<OcrTextBlock>,
        hits: Vec<SensitiveMatch>,
        elapsed_ms: u128,
    },
    FullOcr {
        crop_rect: PhysicalRect,
        blocks: Vec<OcrTextBlock>,
        joined_text: String,
        auto_copy: bool,
    },
}

pub struct CaptureOverlayState {
    pub viewport_id: ViewportId,
    pub display: DisplayInfo,
    pub windows: Vec<WindowInfo>,
    pub session: CaptureSession,
    pub is_standalone_image: bool,
    pub intent: CaptureIntent,
    pub selection: Option<Rect>,
    pub hovered_window: Option<Rect>,
    pub active_tool: ToolKind,
    pub stroke_color: [u8; 4],
    pub stroke_width: f32,
    pub redact_settings: RedactionUiSettings,
    pub pending_text: String,
    pub pending_text_pos: Option<(f32, f32)>,
    pub freehand_pts: Vec<(f32, f32)>,
    pub live_drag_end: Option<(f32, f32)>,
    drag_mode: DragMode,
    /// Immutable base screenshot GPU texture uploaded ONCE (never cloned or re-uploaded on redaction).
    texture: Option<TextureHandle>,
    /// Per-redaction tiny GPU patch textures keyed by CSPRNG nonce (O(patch_area), < 0.1ms).
    redaction_patches: HashMap<[u8; 32], (PhysicalRect, TextureHandle)>,
    /// Manual drag offset applied to the floating pill toolbar via its grip dots.
    toolbar_drag_offset: Vec2,
    /// Cached OCR selection bounds so repeated clicks on the same selection are 0ms.
    cached_full_ocr_rect: Option<PhysicalRect>,
    cached_fast_ocr_rect: Option<PhysicalRect>,
    cached_fast_blocks: Vec<OcrTextBlock>,
    /// Non-blocking background OCR / Auto-Redact worker channel (zero UI main-thread freeze!).
    ocr_rx: Option<mpsc::Receiver<AsyncOcrResult>>,
    pub busy_status: Option<String>,
    pub show_ocr_panel: bool,
    pub ocr_text_joined: String,
    pub barcode_summary: Option<String>,
    pub toast: Option<String>,
    pub record_format_choice: RecordingFormat,
    pub save_dir: std::path::PathBuf,
}

impl CaptureOverlayState {
    pub fn new_display_capture(
        session_seq: u64,
        display: DisplayInfo,
        windows: Vec<WindowInfo>,
        image: RgbaImage,
        intent: CaptureIntent,
        default_redact: RedactionUiSettings,
        save_dir: std::path::PathBuf,
    ) -> Self {
        let record_format_choice = match intent {
            CaptureIntent::Record(fmt) => fmt,
            _ => RecordingFormat::Mp4,
        };
        Self {
            viewport_id: ViewportId::from_hash_of(format!("nullshot_capture_overlay_{session_seq}")),
            display,
            windows,
            session: CaptureSession::new(image),
            is_standalone_image: false,
            intent,
            selection: None,
            hovered_window: None,
            active_tool: ToolKind::Select,
            stroke_color: [239, 68, 68, 255],
            stroke_width: 3.5,
            redact_settings: default_redact,
            pending_text: String::new(),
            pending_text_pos: None,
            freehand_pts: Vec::new(),
            live_drag_end: None,
            drag_mode: DragMode::None,
            texture: None,
            redaction_patches: HashMap::new(),
            toolbar_drag_offset: Vec2::ZERO,
            cached_full_ocr_rect: None,
            cached_fast_ocr_rect: None,
            cached_fast_blocks: Vec::new(),
            ocr_rx: None,
            busy_status: None,
            show_ocr_panel: false,
            ocr_text_joined: String::new(),
            barcode_summary: None,
            toast: None,
            record_format_choice,
            save_dir,
        }
    }

    pub fn new_stitched_editor(
        session_seq: u64,
        display: DisplayInfo,
        stitched_image: RgbaImage,
        default_redact: RedactionUiSettings,
        save_dir: std::path::PathBuf,
    ) -> Self {
        let mut s = Self::new_display_capture(
            session_seq,
            display,
            Vec::new(),
            stitched_image,
            CaptureIntent::Standard,
            default_redact,
            save_dir,
        );
        s.is_standalone_image = true;
        s.toast = Some("长图拼接完成，可继续标注 / 防 AI 打码 / 复制或保存".into());
        s
    }

    fn canvas_rect(&self, viewport_rect: Rect) -> Rect {
        if !self.is_standalone_image {
            return viewport_rect;
        }
        let margin = 48.0;
        let avail_w = (viewport_rect.width() - margin * 2.0).max(100.0);
        let avail_h = (viewport_rect.height() - margin * 2.0 - 78.0).max(100.0);
        let img_w = self.session.base_image.width as f32;
        let img_h = self.session.base_image.height as f32;
        let fit = (avail_w / img_w).min(avail_h / img_h).min(1.0);
        let w = img_w * fit;
        let h = img_h * fit;
        Rect::from_center_size(
            Pos2::new(viewport_rect.center().x, viewport_rect.center().y - 26.0),
            Vec2::new(w, h),
        )
    }

    fn ui_to_img(&self, pos: Pos2, canvas: Rect) -> (f32, f32) {
        let u = ((pos.x - canvas.left()) / canvas.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - canvas.top()) / canvas.height().max(1.0)).clamp(0.0, 1.0);
        (
            u * self.session.base_image.width as f32,
            v * self.session.base_image.height as f32,
        )
    }

    fn img_to_ui(&self, x: f32, y: f32, canvas: Rect) -> Pos2 {
        let u = x / self.session.base_image.width.max(1) as f32;
        let v = y / self.session.base_image.height.max(1) as f32;
        Pos2::new(
            canvas.left() + u * canvas.width(),
            canvas.top() + v * canvas.height(),
        )
    }

    fn ui_rect_to_physical(&self, r: Rect, canvas: Rect) -> PhysicalRect {
        let (x0, y0) = self.ui_to_img(r.min, canvas);
        let (x1, y1) = self.ui_to_img(r.max, canvas);
        let rx = x0.min(x1).round() as i32;
        let ry = y0.min(y1).round() as i32;
        let rw = (x1 - x0).abs().round().max(1.0) as u32;
        let rh = (y1 - y0).abs().round().max(1.0) as u32;
        PhysicalRect::new(rx, ry, rw, rh)
            .clamp_to(self.session.base_image.width, self.session.base_image.height)
    }

    fn selection_crop_rect(&self, canvas: Rect) -> PhysicalRect {
        self.selection
            .map(|r| self.ui_rect_to_physical(r, canvas))
            .unwrap_or_else(|| {
                PhysicalRect::new(
                    0,
                    0,
                    self.session.base_image.width,
                    self.session.base_image.height,
                )
            })
    }

    fn invalidate_ocr_cache(&mut self) {
        self.cached_full_ocr_rect = None;
        self.cached_fast_ocr_rect = None;
        self.cached_fast_blocks.clear();
        self.session.ocr_blocks.clear();
    }

    /// Launches non-blocking background Accurate OCR (Chinese + English) for text extraction.
    fn trigger_async_full_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        canvas: Rect,
        auto_copy: bool,
    ) {
        let crop_rect = self.selection_crop_rect(canvas);
        if self.cached_full_ocr_rect == Some(crop_rect) && !self.session.ocr_blocks.is_empty() {
            self.show_ocr_panel = true;
            if auto_copy && !self.ocr_text_joined.is_empty() {
                let _ = platform.copy_text_to_clipboard(&self.ocr_text_joined);
                self.toast = Some("OCR 文本已复制到剪贴板".into());
            }
            return;
        }
        if self.ocr_rx.is_some() {
            return;
        }
        let sub = self.session.base_image.crop(crop_rect);
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.busy_status = Some("正在离线提取文字…".into());
        self.toast = None;

        thread::spawn(move || {
            let mut blocks = platform_c.recognize_text(&sub).unwrap_or_default();
            for b in &mut blocks {
                b.rect.x += crop_rect.x;
                b.rect.y += crop_rect.y;
            }
            let joined_text = blocks
                .iter()
                .map(|b| b.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            let _ = tx.send(AsyncOcrResult::FullOcr {
                crop_rect,
                blocks,
                joined_text,
                auto_copy,
            });
            ctx_c.request_repaint();
        });
    }

    /// Launches non-blocking background FAST Vision OCR + sensitive detector (zero UI beachball!).
    fn trigger_async_auto_redact(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        canvas: Rect,
    ) {
        let crop_rect = self.selection_crop_rect(canvas);
        let pad = self.redact_settings.safe_padding_px;

        // 0ms cache hit if this selection was already scanned!
        if self.cached_fast_ocr_rect == Some(crop_rect) && !self.cached_fast_blocks.is_empty() {
            let hits = detect_sensitive_blocks(&self.cached_fast_blocks, pad);
            self.apply_sensitive_hits(hits, 0);
            return;
        }
        if self.cached_full_ocr_rect == Some(crop_rect) && !self.session.ocr_blocks.is_empty() {
            let hits = detect_sensitive_blocks(&self.session.ocr_blocks, pad);
            self.apply_sensitive_hits(hits, 0);
            return;
        }
        if self.ocr_rx.is_some() {
            return;
        }

        let sub = self.session.base_image.crop(crop_rect);
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.busy_status = Some("正在极速扫描敏感信息…".into());
        self.toast = None;

        thread::spawn(move || {
            let t0 = std::time::Instant::now();
            let mut blocks = platform_c.recognize_text_fast(&sub).unwrap_or_default();
            for b in &mut blocks {
                b.rect.x += crop_rect.x;
                b.rect.y += crop_rect.y;
            }
            let hits = detect_sensitive_blocks(&blocks, pad);
            let elapsed_ms = t0.elapsed().as_millis();
            let _ = tx.send(AsyncOcrResult::AutoRedact {
                crop_rect,
                blocks,
                hits,
                elapsed_ms,
            });
            ctx_c.request_repaint();
        });
    }

    fn apply_sensitive_hits(&mut self, hits: Vec<SensitiveMatch>, elapsed_ms: u128) {
        if hits.is_empty() {
            self.toast = Some(if elapsed_ms > 0 {
                format!("未检测到敏感信息（{} ms）", elapsed_ms)
            } else {
                "未在选区内检测到敏感信息 (API Key / 手机号 / 邮箱 / IP)".into()
            });
            return;
        }
        let count = hits.len();
        let mut by_cat: BTreeMap<&'static str, usize> = BTreeMap::new();
        let opts = RedactionOptions {
            mode: self.redact_settings.mode,
            block_size: self.redact_settings.block_size,
            fill_color: self.redact_settings.solid_color,
            safe_padding_px: 0,
            max_length_jitter_px: self.redact_settings.length_jitter_px,
        };
        for hit in hits {
            *by_cat.entry(hit.category.label()).or_insert(0) += 1;
            self.session
                .push_annotation(Annotation::Redaction(RedactionRegion::new(
                    hit.rect,
                    opts.clone(),
                )));
        }
        let breakdown = by_cat
            .into_iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(" · ");
        self.toast = Some(if elapsed_ms > 0 {
            format!("已销毁 {count} 处敏感信息（{breakdown} · {elapsed_ms} ms，⌘Z 可撤销）")
        } else {
            format!("已销毁 {count} 处敏感信息（{breakdown}，⌘Z 可撤销）")
        });
    }

    fn poll_async_ocr(&mut self, platform: &Arc<dyn PlatformBackend>, vp_ctx: &egui::Context) {
        let Some(rx) = &self.ocr_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(AsyncOcrResult::AutoRedact {
                crop_rect,
                blocks,
                hits,
                elapsed_ms,
            }) => {
                self.ocr_rx = None;
                self.busy_status = None;
                self.cached_fast_ocr_rect = Some(crop_rect);
                self.cached_fast_blocks = blocks;
                self.apply_sensitive_hits(hits, elapsed_ms);
            }
            Ok(AsyncOcrResult::FullOcr {
                crop_rect,
                blocks,
                joined_text,
                auto_copy,
            }) => {
                self.ocr_rx = None;
                self.busy_status = None;
                self.cached_full_ocr_rect = Some(crop_rect);
                self.session.ocr_blocks = blocks;
                self.ocr_text_joined = joined_text;
                self.show_ocr_panel = true;
                if auto_copy && !self.ocr_text_joined.is_empty() {
                    let _ = platform.copy_text_to_clipboard(&self.ocr_text_joined);
                    self.toast = Some("OCR 文本已自动复制到剪贴板".into());
                } else if self.ocr_text_joined.is_empty() {
                    self.toast = Some("选区内未识别到文字".into());
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                vp_ctx.request_repaint_after(Duration::from_millis(60));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.ocr_rx = None;
                self.busy_status = None;
            }
        }
    }

    fn is_redaction_tool(tool: ToolKind) -> bool {
        matches!(
            tool,
            ToolKind::FakeMosaic
                | ToolKind::SmartErase
                | ToolKind::SolidRedact
                | ToolKind::FrostedNoise
                | ToolKind::SemanticMask
        )
    }

    fn current_redaction_options(&self) -> RedactionOptions {
        let mode = match self.active_tool {
            ToolKind::FakeMosaic => RedactionMode::FakeMosaic,
            ToolKind::SmartErase => RedactionMode::SmartErase,
            ToolKind::SolidRedact => RedactionMode::SolidBlock,
            ToolKind::FrostedNoise => RedactionMode::FrostedNoise,
            ToolKind::SemanticMask => RedactionMode::SemanticMask,
            _ => self.redact_settings.mode,
        };
        RedactionOptions {
            mode,
            block_size: self.redact_settings.block_size,
            fill_color: self.redact_settings.solid_color,
            safe_padding_px: self.redact_settings.safe_padding_px,
            max_length_jitter_px: self.redact_settings.length_jitter_px,
        }
    }

    fn local_ocr_guard(
        &self,
        platform: &Arc<dyn PlatformBackend>,
        phys_rect: PhysicalRect,
    ) -> PhysicalRect {
        if !self.session.ocr_blocks.is_empty() {
            return expand_with_ocr_guard(phys_rect, &self.session.ocr_blocks, 0);
        }
        if !self.cached_fast_blocks.is_empty() {
            return expand_with_ocr_guard(phys_rect, &self.cached_fast_blocks, 0);
        }
        let roi = phys_rect
            .expanded(24)
            .clamp_to(self.session.base_image.width, self.session.base_image.height);
        let sub = self.session.base_image.crop(roi);
        if let Ok(mut local_blocks) = platform.recognize_text_fast(&sub) {
            for b in &mut local_blocks {
                b.rect.x += roi.x;
                b.rect.y += roi.y;
            }
            expand_with_ocr_guard(phys_rect, &local_blocks, 0)
        } else {
            phys_rect
        }
    }

    fn collect_live_redactions(&self, sel_phys: PhysicalRect) -> Vec<LiveRedactionZone> {
        let mut zones = Vec::new();
        for ann in &self.session.annotations {
            if let Annotation::Redaction(reg) = ann {
                let expanded = reg.rect.expanded(reg.options.safe_padding_px);
                if expanded.intersects(&sel_phys) {
                    let rel = PhysicalRect::new(
                        expanded.x - sel_phys.x,
                        expanded.y - sel_phys.y,
                        expanded.width,
                        expanded.height,
                    )
                    .clamp_to(sel_phys.width, sel_phys.height);
                    if !rel.is_empty() {
                        zones.push(LiveRedactionZone {
                            rect: rel,
                            rgba: reg.options.fill_color,
                            fake_mosaic: matches!(
                                reg.options.mode,
                                RedactionMode::FakeMosaic | RedactionMode::FrostedNoise
                            ),
                        });
                    }
                }
            }
        }
        zones
    }
}

fn handle_positions(r: Rect) -> [(ResizeHandle, Pos2); 8] {
    [
        (ResizeHandle::TopLeft, r.left_top()),
        (ResizeHandle::Top, Pos2::new(r.center().x, r.top())),
        (ResizeHandle::TopRight, r.right_top()),
        (ResizeHandle::Left, Pos2::new(r.left(), r.center().y)),
        (ResizeHandle::Right, Pos2::new(r.right(), r.center().y)),
        (ResizeHandle::BottomLeft, r.left_bottom()),
        (ResizeHandle::Bottom, Pos2::new(r.center().x, r.bottom())),
        (ResizeHandle::BottomRight, r.right_bottom()),
    ]
}

pub fn show_capture_overlay(
    ctx: &egui::Context,
    state: &mut CaptureOverlayState,
    platform: &Arc<dyn PlatformBackend>,
    appearance: Appearance,
) -> OverlayOutcome {
    let mut outcome = OverlayOutcome::Active;
    let p = Palette::for_appearance(appearance);

    let builder = ViewportBuilder::default()
        .with_title("NullShot Capture")
        .with_decorations(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(Pos2::new(state.display.logical_x, state.display.logical_y))
        .with_inner_size(Vec2::new(
            state.display.logical_width,
            state.display.logical_height,
        ));

    ctx.show_viewport_immediate(state.viewport_id, builder, |ui, _class| {
        let vp_ctx = ui.ctx().clone();
        let viewport_rect = ui.max_rect();
        let canvas = state.canvas_rect(viewport_rect);

        // Poll non-blocking background OCR / Auto-Redact worker
        state.poll_async_ocr(platform, &vp_ctx);

        if state.is_standalone_image && state.selection.is_none() {
            state.selection = Some(canvas);
        }

        // Upload base screenshot texture ONCE (never cloned or re-uploaded on redaction!)
        if state.texture.is_none() {
            let base = &state.session.base_image;
            let color_img = ColorImage::from_rgba_unmultiplied(
                [base.width as usize, base.height as usize],
                &base.pixels,
            );
            state.texture = Some(vp_ctx.load_texture(
                "nullshot_capture_base_tex",
                color_img,
                TextureOptions::LINEAR,
            ));
        }

        // Lazily synthesize tiny GPU patch textures ONLY for newly added redactions (< 0.1ms each)
        for ann in &state.session.annotations {
            if let Annotation::Redaction(region) = ann {
                if !state.redaction_patches.contains_key(&region.nonce) {
                    if let Some((patch_rect, patch_img)) =
                        render_redaction_patch(&state.session.base_image, region, false)
                    {
                        let color_img = ColorImage::from_rgba_unmultiplied(
                            [patch_img.width as usize, patch_img.height as usize],
                            &patch_img.pixels,
                        );
                        let tex = vp_ctx.load_texture(
                            format!(
                                "nullshot_redact_{:02x}{:02x}",
                                region.nonce[0], region.nonce[1]
                            ),
                            color_img,
                            TextureOptions::NEAREST,
                        );
                        state.redaction_patches.insert(region.nonce, (patch_rect, tex));
                    }
                }
            }
        }

        // Keyboard shortcuts inside overlay
        let typing_text = state.pending_text_pos.is_some();
        if !typing_text {
            if vp_ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                outcome = OverlayOutcome::Cancelled;
                return;
            }
            let cmd_mod = vp_ctx.input(|i| i.modifiers.command || i.modifiers.ctrl);
            let shift_mod = vp_ctx.input(|i| i.modifiers.shift);
            if cmd_mod && vp_ctx.input(|i| i.key_pressed(egui::Key::Z)) {
                if shift_mod {
                    state.session.redo();
                } else {
                    state.session.undo();
                }
            }
            if state.selection.is_some()
                && (vp_ctx.input(|i| i.key_pressed(egui::Key::Enter))
                    || (cmd_mod && vp_ctx.input(|i| i.key_pressed(egui::Key::C))))
            {
                if let Some(sel) = state.selection {
                    state.session.set_crop(state.ui_rect_to_physical(sel, canvas));
                    if let Ok(png) = state.session.export_clean_png() {
                        if platform.copy_image_to_clipboard(&png).is_ok() {
                            outcome = OverlayOutcome::CopiedToClipboard(format!(
                                "已复制无痕净图 ({}×{} px)",
                                state.session.crop_rect.width, state.session.crop_rect.height
                            ));
                            return;
                        }
                    }
                }
            }
        }

        // Backdrop
        if state.is_standalone_image {
            ui.painter()
                .rect_filled(viewport_rect, 0.0, Color32::from_rgba_unmultiplied(14, 16, 22, 236));
        }
        if let Some(tex) = &state.texture {
            ui.painter().image(
                tex.id(),
                canvas,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        }

        // Paint active redaction patches directly on GPU over base texture (instant Undo/Redo, 120fps)
        for ann in &state.session.annotations {
            if let Annotation::Redaction(region) = ann {
                if let Some((patch_rect, tex)) = state.redaction_patches.get(&region.nonce) {
                    let p0 = state.img_to_ui(patch_rect.x as f32, patch_rect.y as f32, canvas);
                    let p1 = state.img_to_ui(patch_rect.right() as f32, patch_rect.bottom() as f32, canvas);
                    ui.painter().image(
                        tex.id(),
                        Rect::from_two_pos(p0, p1),
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
        }

        // Canvas pointer interaction
        let interact_resp = ui.interact(
            viewport_rect,
            ui.scope_id().with("nullshot_canvas_interact"),
            Sense::click_and_drag(),
        );
        let pointer_pos = vp_ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));

        if state.selection.is_none() && !state.is_standalone_image {
            if let Some(pos) = pointer_pos {
                let global_x = state.display.logical_x + pos.x;
                let global_y = state.display.logical_y + pos.y;
                state.hovered_window = state
                    .windows
                    .iter()
                    .find(|w| {
                        global_x >= w.logical_x
                            && global_x <= w.logical_x + w.logical_width
                            && global_y >= w.logical_y
                            && global_y <= w.logical_y + w.logical_height
                    })
                    .map(|w| {
                        Rect::from_min_size(
                            Pos2::new(
                                w.logical_x - state.display.logical_x,
                                w.logical_y - state.display.logical_y,
                            ),
                            Vec2::new(w.logical_width, w.logical_height),
                        )
                        .intersect(canvas)
                    });
            }
        }

        let canvas_has_pointer = interact_resp.hovered()
            || interact_resp.dragged()
            || interact_resp.drag_stopped()
            || interact_resp.clicked();
        if canvas_has_pointer {
            if interact_resp.drag_started() {
                if let Some(pos) = interact_resp.interact_pointer_pos() {
                    if let Some(sel) = state.selection {
                        let mut hit_handle = None;
                        for (h, hpos) in handle_positions(sel) {
                            if pos.distance(hpos) <= 9.0 {
                                hit_handle = Some(h);
                                break;
                            }
                        }
                        if let Some(handle) = hit_handle {
                            state.drag_mode = DragMode::Resizing { handle };
                        } else if state.active_tool == ToolKind::Select && sel.contains(pos) {
                            state.drag_mode = DragMode::MovingSelection {
                                offset: pos - sel.min,
                            };
                        } else if state.active_tool != ToolKind::Select && sel.contains(pos) {
                            let img_pt = state.ui_to_img(pos, canvas);
                            if state.active_tool == ToolKind::Freehand {
                                state.freehand_pts = vec![img_pt];
                            }
                            state.live_drag_end = Some(img_pt);
                            state.drag_mode = DragMode::Drawing { start_img: img_pt };
                        } else if !state.is_standalone_image {
                            state.drag_mode = DragMode::Selecting { anchor: pos };
                            state.selection = Some(Rect::from_two_pos(pos, pos));
                            state.toolbar_drag_offset = Vec2::ZERO;
                        }
                    } else {
                        state.drag_mode = DragMode::Selecting { anchor: pos };
                        state.selection = Some(Rect::from_two_pos(pos, pos));
                        state.toolbar_drag_offset = Vec2::ZERO;
                    }
                }
            } else if interact_resp.dragged() {
                if let Some(pos) = pointer_pos {
                    match state.drag_mode {
                        DragMode::Selecting { anchor } => {
                            state.selection = Some(Rect::from_two_pos(anchor, pos).intersect(canvas));
                        }
                        DragMode::MovingSelection { offset } => {
                            if let Some(sel) = state.selection {
                                let size = sel.size();
                                let nx = (pos.x - offset.x).clamp(canvas.left(), canvas.right() - size.x);
                                let ny = (pos.y - offset.y).clamp(canvas.top(), canvas.bottom() - size.y);
                                state.selection = Some(Rect::from_min_size(Pos2::new(nx, ny), size));
                                state.invalidate_ocr_cache();
                            }
                        }
                        DragMode::Resizing { handle } => {
                            if let Some(mut sel) = state.selection {
                                match handle {
                                    ResizeHandle::TopLeft => {
                                        sel.min.x = pos.x.min(sel.max.x - 16.0);
                                        sel.min.y = pos.y.min(sel.max.y - 16.0);
                                    }
                                    ResizeHandle::Top => sel.min.y = pos.y.min(sel.max.y - 16.0),
                                    ResizeHandle::TopRight => {
                                        sel.max.x = pos.x.max(sel.min.x + 16.0);
                                        sel.min.y = pos.y.min(sel.max.y - 16.0);
                                    }
                                    ResizeHandle::Left => sel.min.x = pos.x.min(sel.max.x - 16.0),
                                    ResizeHandle::Right => sel.max.x = pos.x.max(sel.min.x + 16.0),
                                    ResizeHandle::BottomLeft => {
                                        sel.min.x = pos.x.min(sel.max.x - 16.0);
                                        sel.max.y = pos.y.max(sel.min.y + 16.0);
                                    }
                                    ResizeHandle::Bottom => sel.max.y = pos.y.max(sel.min.y + 16.0),
                                    ResizeHandle::BottomRight => {
                                        sel.max.x = pos.x.max(sel.min.x + 16.0);
                                        sel.max.y = pos.y.max(sel.min.y + 16.0);
                                    }
                                }
                                state.selection = Some(sel.intersect(canvas));
                                state.invalidate_ocr_cache();
                            }
                        }
                        DragMode::Drawing { .. } => {
                            let img_pt = state.ui_to_img(pos, canvas);
                            if state.active_tool == ToolKind::Freehand {
                                state.freehand_pts.push(img_pt);
                            }
                            state.live_drag_end = Some(img_pt);
                        }
                        DragMode::None => {}
                    }
                }
            } else if interact_resp.drag_stopped() {
                match state.drag_mode {
                    DragMode::Selecting { .. } => {
                        if let Some(sel) = state.selection {
                            if sel.width() < 8.0 || sel.height() < 8.0 {
                                state.selection = state.hovered_window;
                            }
                            if let Some(sel) = state.selection {
                                match state.intent {
                                    CaptureIntent::QuickOcr => {
                                        state.trigger_async_full_ocr(platform, &vp_ctx, canvas, true);
                                        state.intent = CaptureIntent::Standard;
                                    }
                                    CaptureIntent::ScrollCapture => {
                                        outcome = OverlayOutcome::StartScroll {
                                            display_id: state.display.id,
                                            logical_x: state.display.logical_x + sel.left(),
                                            logical_y: state.display.logical_y + sel.top(),
                                            logical_w: sel.width(),
                                            logical_h: sel.height(),
                                            auto_scroll: false,
                                        };
                                        return;
                                    }
                                    CaptureIntent::Record(fmt) => {
                                        let sel_phys = state.ui_rect_to_physical(sel, canvas);
                                        outcome = OverlayOutcome::StartRecord {
                                            display_id: state.display.id,
                                            logical_x: state.display.logical_x + sel.left(),
                                            logical_y: state.display.logical_y + sel.top(),
                                            logical_w: sel.width(),
                                            logical_h: sel.height(),
                                            format: fmt,
                                            live_redactions: state.collect_live_redactions(sel_phys),
                                        };
                                        return;
                                    }
                                    CaptureIntent::Standard => {}
                                }
                            }
                        }
                    }
                    DragMode::Drawing { start_img } => {
                        let end_img = state.live_drag_end.unwrap_or(start_img);
                        let min_x = start_img.0.min(end_img.0).round() as i32;
                        let min_y = start_img.1.min(end_img.1).round() as i32;
                        let w = (end_img.0 - start_img.0).abs().round().max(1.0) as u32;
                        let h = (end_img.1 - start_img.1).abs().round().max(1.0) as u32;
                        let phys_rect = PhysicalRect::new(min_x, min_y, w, h);

                        if CaptureOverlayState::is_redaction_tool(state.active_tool) {
                            if w >= 4 && h >= 4 {
                                let final_rect = if state.redact_settings.snap_to_ocr {
                                    state.local_ocr_guard(platform, phys_rect)
                                } else {
                                    phys_rect
                                };
                                let opts = state.current_redaction_options();
                                state.session.push_annotation(Annotation::Redaction(
                                    RedactionRegion::new(final_rect, opts),
                                ));
                            }
                        } else {
                            let scale = state.session.base_image.scale().max(1.0);
                            let sw = state.stroke_width * scale;
                            match state.active_tool {
                                ToolKind::Rect => state.session.push_annotation(Annotation::Rect {
                                    rect: phys_rect,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                    filled: false,
                                }),
                                ToolKind::Ellipse => state.session.push_annotation(Annotation::Ellipse {
                                    rect: phys_rect,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                    filled: false,
                                }),
                                ToolKind::Line => state.session.push_annotation(Annotation::Line {
                                    start: start_img,
                                    end: end_img,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                }),
                                ToolKind::Arrow => state.session.push_annotation(Annotation::Arrow {
                                    start: start_img,
                                    end: end_img,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                }),
                                ToolKind::Freehand => {
                                    let pts = std::mem::take(&mut state.freehand_pts);
                                    if !pts.is_empty() {
                                        state.session.push_annotation(Annotation::Freehand {
                                            points: pts,
                                            color: state.stroke_color,
                                            stroke_width: sw,
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                        state.live_drag_end = None;
                    }
                    _ => {}
                }
                state.drag_mode = DragMode::None;
            } else if interact_resp.clicked() {
                if let Some(pos) = interact_resp.interact_pointer_pos() {
                    if state.selection.is_none() {
                        if let Some(win_r) = state.hovered_window {
                            state.selection = Some(win_r);
                            if state.intent == CaptureIntent::QuickOcr {
                                state.trigger_async_full_ocr(platform, &vp_ctx, canvas, true);
                                state.intent = CaptureIntent::Standard;
                            }
                        }
                    } else if let Some(sel) = state.selection {
                        if sel.contains(pos) {
                            let img_pt = state.ui_to_img(pos, canvas);
                            match state.active_tool {
                                ToolKind::StepTag => {
                                    let n = state.session.next_step_number();
                                    let scale = state.session.base_image.scale().max(1.0);
                                    state.session.push_annotation(Annotation::StepTag {
                                        cx: img_pt.0,
                                        cy: img_pt.1,
                                        number: n,
                                        bg_color: state.stroke_color,
                                        text_color: [255, 255, 255, 255],
                                        radius: 13.0 * scale,
                                    });
                                }
                                ToolKind::Text => {
                                    state.pending_text_pos = Some(img_pt);
                                    state.pending_text.clear();
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        // Dark scrim outside selection
        let active_box = state.selection.or(state.hovered_window);
        let scrim = Color32::from_rgba_unmultiplied(8, 10, 15, 112);
        if let Some(sel) = active_box {
            if !state.is_standalone_image {
                ui.painter().rect_filled(
                    Rect::from_min_max(viewport_rect.min, Pos2::new(viewport_rect.right(), sel.top())),
                    0.0,
                    scrim,
                );
                ui.painter().rect_filled(
                    Rect::from_min_max(Pos2::new(viewport_rect.left(), sel.bottom()), viewport_rect.max),
                    0.0,
                    scrim,
                );
                ui.painter().rect_filled(
                    Rect::from_min_max(Pos2::new(viewport_rect.left(), sel.top()), Pos2::new(sel.left(), sel.bottom())),
                    0.0,
                    scrim,
                );
                ui.painter().rect_filled(
                    Rect::from_min_max(Pos2::new(sel.right(), sel.top()), Pos2::new(viewport_rect.right(), sel.bottom())),
                    0.0,
                    scrim,
                );
            }

            // Crisp selection outline
            ui.painter().rect_stroke(
                sel,
                0.0,
                Stroke::new(1.6, Color32::from_rgb(59, 130, 246)),
                StrokeKind::Outside,
            );

            // Clean white-centered blue-ring selection handles (matching reference)
            if state.selection.is_some() {
                for (_, hpos) in handle_positions(sel) {
                    ui.painter().circle_filled(hpos, 4.3, Color32::WHITE);
                    ui.painter().circle_stroke(hpos, 4.3, Stroke::new(1.8, Color32::from_rgb(59, 130, 246)));
                }
            }

            // Sleek frosted dimension pill above selection
            let phys = state.ui_rect_to_physical(sel, canvas);
            let dim_label = format!("{} × {}", phys.width, phys.height);
            let galley = ui.painter().layout_no_wrap(dim_label, FontId::monospace(11.0), Color32::WHITE);
            let badge_size = galley.size() + Vec2::new(14.0, 7.0);
            let badge_pos = Pos2::new(sel.left(), (sel.top() - badge_size.y - 8.0).max(8.0));
            let badge_rect = Rect::from_min_size(badge_pos, badge_size);
            ui.painter().rect_filled(
                badge_rect,
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(15, 18, 26, 218),
            );
            ui.painter().rect_stroke(
                badge_rect,
                CornerRadius::same(6),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
                StrokeKind::Inside,
            );
            ui.painter().galley(badge_rect.center() - galley.size() * 0.5, galley, Color32::WHITE);
        } else {
            ui.painter().rect_filled(viewport_rect, 0.0, scrim);
        }

        // Committed vector annotations
        for ann in &state.session.annotations {
            paint_vector_annotation(ui.painter(), ann, state, canvas);
        }

        // Live in-progress drawing / redaction drag preview
        if let DragMode::Drawing { start_img } = state.drag_mode {
            if let Some(end_img) = state.live_drag_end {
                let p0 = state.img_to_ui(start_img.0, start_img.1, canvas);
                let p1 = state.img_to_ui(end_img.0, end_img.1, canvas);
                let live_r = Rect::from_two_pos(p0, p1);
                let c = Color32::from_rgba_unmultiplied(
                    state.stroke_color[0],
                    state.stroke_color[1],
                    state.stroke_color[2],
                    state.stroke_color[3],
                );
                if CaptureOverlayState::is_redaction_tool(state.active_tool) {
                    ui.painter().rect_filled(
                        live_r,
                        2.0,
                        Color32::from_rgba_unmultiplied(16, 22, 32, 130),
                    );
                    ui.painter().rect_stroke(
                        live_r,
                        2.0,
                        Stroke::new(1.4, overlay_palette::APPLE_GREEN),
                        StrokeKind::Outside,
                    );
                } else {
                    match state.active_tool {
                        ToolKind::Rect => {
                            ui.painter().rect_stroke(live_r, 0.0, Stroke::new(state.stroke_width, c), StrokeKind::Middle);
                        }
                        ToolKind::Ellipse => {
                            let shape = egui::Shape::ellipse_stroke(
                                live_r.center(),
                                live_r.size() * 0.5,
                                Stroke::new(state.stroke_width, c),
                            );
                            ui.painter().add(shape);
                        }
                        ToolKind::Line | ToolKind::Arrow => {
                            ui.painter().line_segment([p0, p1], Stroke::new(state.stroke_width, c));
                        }
                        ToolKind::Freehand => {
                            let pts: Vec<Pos2> = state
                                .freehand_pts
                                .iter()
                                .map(|(x, y)| state.img_to_ui(*x, *y, canvas))
                                .collect();
                            if pts.len() >= 2 {
                                ui.painter().add(egui::Shape::line(pts, Stroke::new(state.stroke_width, c)));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // Sleek Glass Magnifier before selection
        if state.selection.is_none() {
            if let Some(pos) = pointer_pos {
                draw_magnifier(ui.painter(), &vp_ctx, pos, state, canvas, platform);
            }
        }

        // Top-center Quick Mode Switcher Pill (before selection is locked, lets you pick
        // 截图 / 滚动截图 / 录屏 / 提取文本 right inside the capture overlay!)
        if state.selection.is_none() && !state.is_standalone_image {
            let mode_w = 340.0;
            let mode_pos = Pos2::new((viewport_rect.center().x - mode_w * 0.5).max(12.0), 22.0);
            egui::Area::new(egui::Id::unique("nullshot_top_mode_bar"))
                .fixed_pos(mode_pos)
                .order(egui::Order::Foreground)
                .show(&vp_ctx, |ui| {
                    egui::Frame::new()
                        .fill(p.pill_bg)
                        .corner_radius(CornerRadius::same(11))
                        .stroke(Stroke::new(0.8, p.pill_border))
                        .shadow(Shadow {
                            offset: [0, 5],
                            blur: 20,
                            spread: 0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 40),
                        })
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Rect,
                                    "截图",
                                    state.intent == CaptureIntent::Standard,
                                    None,
                                    &p,
                                    "框选区域或点击吸附窗口截图",
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::Standard;
                                }
                                if tool_labeled_button(
                                    ui,
                                    IconKind::ScrollCapture,
                                    "滚动截图",
                                    state.intent == CaptureIntent::ScrollCapture,
                                    None,
                                    &p,
                                    "框选区域后进入实时滚动长图拼接",
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::ScrollCapture;
                                }
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Record,
                                    "录屏",
                                    matches!(state.intent, CaptureIntent::Record(_)),
                                    Some(overlay_palette::APPLE_RED),
                                    &p,
                                    "框选区域后开始硬件加速录屏",
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::Record(state.record_format_choice);
                                }
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Ocr,
                                    "提取文本",
                                    state.intent == CaptureIntent::QuickOcr,
                                    None,
                                    &p,
                                    "框选区域后立即离线 OCR 并复制",
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::QuickOcr;
                                }
                            });
                        });
                });
        }

        // Inline Text Popover
        if let Some(text_pt) = state.pending_text_pos {
            let ui_pt = state.img_to_ui(text_pt.0, text_pt.1, canvas);
            egui::Area::new(egui::Id::unique("nullshot_inline_text"))
                .fixed_pos(ui_pt)
                .order(egui::Order::Foreground)
                .show(&vp_ctx, |ui| {
                    egui::Frame::new()
                        .fill(p.pill_bg)
                        .corner_radius(CornerRadius::same(10))
                        .stroke(Stroke::new(1.2, p.accent))
                        .shadow(Shadow {
                            offset: [0, 6],
                            blur: 18,
                            spread: 0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 90),
                        })
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut state.pending_text)
                                        .hint_text("输入标注文字，回车确认")
                                        .desired_width(190.0),
                                );
                                resp.request_focus();
                                if ui.button("确认").clicked()
                                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    let txt = state.pending_text.trim().to_string();
                                    if !txt.is_empty() {
                                        let scale = state.session.base_image.scale().max(1.0);
                                        state.session.push_annotation(Annotation::Text {
                                            x: text_pt.0,
                                            y: text_pt.1,
                                            content: txt,
                                            color: state.stroke_color,
                                            font_size: 18.0 * scale,
                                        });
                                    }
                                    state.pending_text_pos = None;
                                }
                                if ui.button("×").clicked()
                                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                {
                                    state.pending_text_pos = None;
                                }
                            });
                        });
                });
        }

        // ── Adaptive Frosted Pill Toolbar (follows macOS Light/Dark + prominent 滚动/录屏/文本!) ──
        if let Some(sel) = state.selection {
            let toolbar_w = 830.0;
            let base_x = (sel.right() - toolbar_w)
                .clamp(14.0, (viewport_rect.width() - toolbar_w - 14.0).max(14.0));
            let below_y = sel.bottom() + 12.0;
            let base_y = if below_y + 96.0 < viewport_rect.bottom() {
                below_y
            } else if sel.top() - 58.0 > 14.0 {
                sel.top() - 54.0
            } else {
                (viewport_rect.bottom() - 98.0).max(14.0)
            };
            let bar_pos = Pos2::new(
                (base_x + state.toolbar_drag_offset.x).clamp(8.0, (viewport_rect.width() - 260.0).max(8.0)),
                (base_y + state.toolbar_drag_offset.y).clamp(8.0, (viewport_rect.height() - 60.0).max(8.0)),
            );

            egui::Area::new(egui::Id::unique("nullshot_pill_toolbar"))
                .fixed_pos(bar_pos)
                .order(egui::Order::Foreground)
                .show(&vp_ctx, |ui| {
                    egui::Frame::new()
                        .fill(p.pill_bg)
                        .corner_radius(CornerRadius::same(11))
                        .stroke(Stroke::new(0.8, p.pill_border))
                        .shadow(Shadow {
                            offset: [0, 5],
                            blur: 20,
                            spread: 0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 40),
                        })
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;

                                // Draggable 6-dot grip handle
                                let (grip_r, grip_resp) = ui.allocate_exact_size(Vec2::new(15.0, 29.0), Sense::drag());
                                if grip_resp.dragged() {
                                    state.toolbar_drag_offset += grip_resp.drag_delta();
                                }
                                draw_icon(
                                    ui.painter(),
                                    grip_r,
                                    IconKind::DragGrip,
                                    if grip_resp.hovered() || grip_resp.dragged() {
                                        p.pill_icon
                                    } else {
                                        p.text_muted
                                    },
                                );
                                let _ = grip_resp.on_hover_text("拖拽移动工具栏");

                                // Group 1: Annotations
                                for (icon, tool, tip) in [
                                    (IconKind::Rect, ToolKind::Rect, "矩形框"),
                                    (IconKind::Ellipse, ToolKind::Ellipse, "圆形 / 椭圆"),
                                    (IconKind::Line, ToolKind::Line, "直线"),
                                    (IconKind::Arrow, ToolKind::Arrow, "箭头"),
                                    (IconKind::Brush, ToolKind::Freehand, "画笔"),
                                    (IconKind::Text, ToolKind::Text, "文字标注"),
                                    (IconKind::StepTag, ToolKind::StepTag, "序号标签"),
                                ] {
                                    if tool_icon_button(ui, icon, state.active_tool == tool, true, &p, tip).clicked() {
                                        state.active_tool = if state.active_tool == tool {
                                            ToolKind::Select
                                        } else {
                                            tool
                                        };
                                    }
                                }

                                toolbar_divider(ui, &p);

                                // Group 2: Anti-AI Redaction + Pin + QR
                                if tool_icon_button(
                                    ui,
                                    IconKind::FakeMosaic,
                                    state.active_tool == ToolKind::FakeMosaic,
                                    true,
                                    &p,
                                    "防 AI 伪马赛克（零互信息随机色块）",
                                )
                                .clicked()
                                {
                                    state.active_tool = ToolKind::FakeMosaic;
                                    state.redact_settings.mode = RedactionMode::FakeMosaic;
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::SmartErase,
                                    state.active_tool == ToolKind::SmartErase,
                                    true,
                                    &p,
                                    "防 AI 无痕擦除（外围背景色重构）",
                                )
                                .clicked()
                                {
                                    state.active_tool = ToolKind::SmartErase;
                                    state.redact_settings.mode = RedactionMode::SmartErase;
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::SolidHatch,
                                    matches!(
                                        state.active_tool,
                                        ToolKind::SolidRedact | ToolKind::SemanticMask | ToolKind::FrostedNoise
                                    ),
                                    true,
                                    &p,
                                    "防 AI 硬遮盖 / 语义斜纹",
                                )
                                .clicked()
                                {
                                    state.active_tool = ToolKind::SemanticMask;
                                    state.redact_settings.mode = RedactionMode::SemanticMask;
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::AutoShield,
                                    state.busy_status.is_some(),
                                    state.busy_status.is_none(),
                                    &p,
                                    "一键极速扫描敏感信息并自动防 AI 打码 (Key/手机/邮箱/IP)",
                                )
                                .clicked()
                                {
                                    state.trigger_async_auto_redact(platform, &vp_ctx, canvas);
                                }
                                if tool_icon_button(ui, IconKind::Pin, false, true, &p, "贴图到屏幕置顶 (Pin)").clicked() {
                                    state.session.set_crop(state.ui_rect_to_physical(sel, canvas));
                                    let flat = state.session.render_flattened(true);
                                    outcome = OverlayOutcome::PinImage {
                                        image: flat,
                                        pos: Pos2::new(
                                            state.display.logical_x + sel.left(),
                                            state.display.logical_y + sel.top(),
                                        ),
                                    };
                                }
                                if tool_icon_button(ui, IconKind::QrCode, false, true, &p, "二维码 / 条码识别").clicked() {
                                    let sub = state.session.base_image.crop(state.ui_rect_to_physical(sel, canvas));
                                    match platform.detect_barcodes(&sub) {
                                        Ok(codes) if !codes.is_empty() => {
                                            let joined = codes
                                                .iter()
                                                .map(|c| c.payload.as_str())
                                                .collect::<Vec<_>>()
                                                .join("\n");
                                            let _ = platform.copy_text_to_clipboard(&joined);
                                            state.barcode_summary = Some(joined);
                                            state.toast = Some("已识别二维码并复制到剪贴板".into());
                                        }
                                        _ => {
                                            state.toast = Some("选区内未检测到二维码".into());
                                        }
                                    }
                                }

                                toolbar_divider(ui, &p);

                                // Group 3: Prominent directly-integrated 滚动截图 / 录屏 / 提取文本!
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Ocr,
                                    "提取文本",
                                    state.show_ocr_panel,
                                    None,
                                    &p,
                                    "离线 OCR 文本提取 (Apple Vision)",
                                )
                                .clicked()
                                {
                                    if state.show_ocr_panel {
                                        state.show_ocr_panel = false;
                                    } else {
                                        state.trigger_async_full_ocr(platform, &vp_ctx, canvas, false);
                                    }
                                }
                                if !state.is_standalone_image {
                                    if tool_labeled_button(
                                        ui,
                                        IconKind::ScrollCapture,
                                        "滚动",
                                        false,
                                        None,
                                        &p,
                                        "从当前选区开始实时滚动长截图",
                                    )
                                    .clicked()
                                    {
                                        outcome = OverlayOutcome::StartScroll {
                                            display_id: state.display.id,
                                            logical_x: state.display.logical_x + sel.left(),
                                            logical_y: state.display.logical_y + sel.top(),
                                            logical_w: sel.width(),
                                            logical_h: sel.height(),
                                            auto_scroll: false,
                                        };
                                    }
                                    if tool_labeled_button(
                                        ui,
                                        IconKind::Record,
                                        "录屏",
                                        false,
                                        Some(overlay_palette::APPLE_RED),
                                        &p,
                                        "录制当前选区（已画打码框将实时烧录为视频防 AI 遮挡）",
                                    )
                                    .clicked()
                                    {
                                        let sel_phys = state.ui_rect_to_physical(sel, canvas);
                                        outcome = OverlayOutcome::StartRecord {
                                            display_id: state.display.id,
                                            logical_x: state.display.logical_x + sel.left(),
                                            logical_y: state.display.logical_y + sel.top(),
                                            logical_w: sel.width(),
                                            logical_h: sel.height(),
                                            format: state.record_format_choice,
                                            live_redactions: state.collect_live_redactions(sel_phys),
                                        };
                                    }
                                }

                                toolbar_divider(ui, &p);

                                // Group 4: Undo, Redo, Save, Cancel, Confirm
                                if tool_icon_button(ui, IconKind::Undo, false, state.session.can_undo(), &p, "撤销 (⌘Z)").clicked() {
                                    state.session.undo();
                                }
                                if tool_icon_button(ui, IconKind::Redo, false, state.session.can_redo(), &p, "重做 (⌘⇧Z)").clicked() {
                                    state.session.redo();
                                }
                                if tool_icon_button(ui, IconKind::Save, false, true, &p, "保存无痕净图 (PNG)").clicked() {
                                    state.session.set_crop(state.ui_rect_to_physical(sel, canvas));
                                    if let Ok(png) = state.session.export_clean_png() {
                                        let default_name = format!(
                                            "NullShot_{}.png",
                                            chrono::Local::now().format("%Y%m%d_%H%M%S")
                                        );
                                        let _ = std::fs::create_dir_all(&state.save_dir);
                                        let save_path = state.save_dir.join(&default_name);
                                        if std::fs::write(&save_path, png).is_ok() {
                                            outcome = OverlayOutcome::SavedToFile(
                                                save_path.display().to_string(),
                                            );
                                        }
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Cancel, false, true, &p, "取消 (Esc)").clicked() {
                                    outcome = OverlayOutcome::Cancelled;
                                }
                                if tool_icon_button(ui, IconKind::Confirm, false, true, &p, "复制无痕净图 (Enter)").clicked() {
                                    state.session.set_crop(state.ui_rect_to_physical(sel, canvas));
                                    if let Ok(png) = state.session.export_clean_png() {
                                        if platform.copy_image_to_clipboard(&png).is_ok() {
                                            outcome = OverlayOutcome::CopiedToClipboard(format!(
                                                "已复制无痕净图 ({}×{} px)",
                                                state.session.crop_rect.width,
                                                state.session.crop_rect.height
                                            ));
                                        }
                                    }
                                }
                            });
                        });

                    // Matching Adaptive Frosted Sub-Pill (follows system Light / Dark!)
                    if CaptureOverlayState::is_redaction_tool(state.active_tool) {
                        ui.add_space(5.0);
                        egui::Frame::new()
                            .fill(p.pill_bg)
                            .corner_radius(CornerRadius::same(10))
                            .stroke(Stroke::new(0.8, p.pill_border))
                            .shadow(Shadow {
                                offset: [0, 4],
                                blur: 16,
                                spread: 0,
                                color: Color32::from_rgba_unmultiplied(0, 0, 0, 32),
                            })
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    for (lbl, tool, mode) in [
                                        ("伪马赛克", ToolKind::FakeMosaic, RedactionMode::FakeMosaic),
                                        ("无痕擦除", ToolKind::SmartErase, RedactionMode::SmartErase),
                                        ("伪磨砂", ToolKind::FrostedNoise, RedactionMode::FrostedNoise),
                                        ("语义斜纹", ToolKind::SemanticMask, RedactionMode::SemanticMask),
                                        ("纯色", ToolKind::SolidRedact, RedactionMode::SolidBlock),
                                    ] {
                                        let active = state.active_tool == tool;
                                        if sub_pill_chip(ui, lbl, active, &p) {
                                            state.active_tool = tool;
                                            state.redact_settings.mode = mode;
                                        }
                                    }

                                    toolbar_divider(ui, &p);

                                    ui.label(egui::RichText::new("防漏字").size(11.5).color(p.text_secondary));
                                    mac_toggle(ui, &mut state.redact_settings.snap_to_ocr, &p);

                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new("长度扰动").size(11.5).color(p.text_secondary));
                                    let mut jitter_on = state.redact_settings.length_jitter_px > 0;
                                    if mac_toggle(ui, &mut jitter_on, &p).changed() {
                                        state.redact_settings.length_jitter_px = if jitter_on { 16 } else { 0 };
                                    }
                                });
                            });
                    } else if state.active_tool != ToolKind::Select {
                        ui.add_space(5.0);
                        egui::Frame::new()
                            .fill(p.pill_bg)
                            .corner_radius(CornerRadius::same(10))
                            .stroke(Stroke::new(0.8, p.pill_border))
                            .shadow(Shadow {
                                offset: [0, 4],
                                blur: 14,
                                spread: 0,
                                color: Color32::from_rgba_unmultiplied(0, 0, 0, 32),
                            })
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    for swatch in [
                                        [239, 68, 68, 255],
                                        [245, 158, 11, 255],
                                        [40, 184, 88, 255],
                                        [0, 122, 255, 255],
                                        [139, 92, 246, 255],
                                        [28, 28, 30, 255],
                                    ] {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                                        let c = Color32::from_rgb(swatch[0], swatch[1], swatch[2]);
                                        ui.painter().circle_filled(r.center(), 6.5, c);
                                        if state.stroke_color == swatch {
                                            ui.painter().circle_stroke(
                                                r.center(),
                                                8.3,
                                                Stroke::new(1.5, p.accent),
                                            );
                                        }
                                        if resp.clicked() {
                                            state.stroke_color = swatch;
                                        }
                                    }

                                    toolbar_divider(ui, &p);

                                    for (radius, w) in [(2.4, 2.0), (4.0, 3.5), (5.8, 6.5)] {
                                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                                        let active = (state.stroke_width - w).abs() < 0.2;
                                        if active {
                                            ui.painter().rect_filled(
                                                r,
                                                CornerRadius::same(6),
                                                Color32::from_rgba_unmultiplied(0, 122, 255, 24),
                                            );
                                        }
                                        ui.painter().circle_filled(
                                            r.center(),
                                            radius,
                                            if active { p.accent } else { p.pill_icon },
                                        );
                                        if resp.clicked() {
                                            state.stroke_width = w;
                                        }
                                    }
                                });
                            });
                    }
                });
        }

        // OCR Floating Result Drawer
        if state.show_ocr_panel {
            egui::Window::new("离线 OCR 文本提取")
                .default_pos(Pos2::new(28.0, 48.0))
                .default_size(Vec2::new(360.0, 280.0))
                .collapsible(false)
                .show(&vp_ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Apple Vision · 共 {} 行", state.session.ocr_blocks.len()))
                                .size(12.0)
                                .color(overlay_palette::TEXT_LIGHT_SECONDARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("关闭").clicked() {
                                state.show_ocr_panel = false;
                            }
                            if ui.button("复制全部").clicked() {
                                let _ = platform.copy_text_to_clipboard(&state.ocr_text_joined);
                                state.toast = Some("已复制全部 OCR 文本".into());
                            }
                        });
                    });
                    ui.separator();
                    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut state.ocr_text_joined)
                                .desired_width(f32::INFINITY)
                                .desired_rows(10),
                        );
                    });
                });
        }

        // Sleek floating Busy / Toast pill at top-center (non-blocking feedback!)
        let banner_msg = state.busy_status.as_deref().or(state.toast.as_deref());
        if let Some(msg) = banner_msg {
            let is_busy = state.busy_status.is_some();
            let galley = ui.painter().layout_no_wrap(
                msg.to_string(),
                FontId::proportional(12.0),
                Color32::from_rgb(236, 240, 248),
            );
            let extra_w = if is_busy { 22.0 } else { 0.0 };
            let banner = Rect::from_center_size(
                Pos2::new(viewport_rect.center().x, 34.0),
                galley.size() + Vec2::new(28.0 + extra_w, 14.0),
            );
            ui.painter().rect_filled(
                banner,
                CornerRadius::same(16),
                Color32::from_rgba_unmultiplied(16, 20, 28, 232),
            );
            ui.painter().rect_stroke(
                banner,
                CornerRadius::same(16),
                Stroke::new(
                    1.0,
                    if is_busy {
                        Color32::from_rgba_unmultiplied(0, 122, 255, 160)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                    },
                ),
                StrokeKind::Inside,
            );
            if is_busy {
                let t = vp_ctx.input(|i| i.time) as f32;
                let pulse = (t * 6.0).sin() * 0.5 + 0.5;
                let dot_alpha = (110.0 + pulse * 145.0) as u8;
                ui.painter().circle_filled(
                    Pos2::new(banner.left() + 16.0, banner.center().y),
                    3.8,
                    Color32::from_rgba_unmultiplied(56, 189, 248, dot_alpha),
                );
                ui.painter().galley(
                    Pos2::new(banner.left() + 26.0, banner.center().y - galley.size().y * 0.5),
                    galley,
                    Color32::WHITE,
                );
            } else {
                ui.painter()
                    .galley(banner.center() - galley.size() * 0.5, galley, Color32::WHITE);
            }
        }
    });

    outcome
}

fn sub_pill_chip(ui: &mut egui::Ui, label: &str, active: bool, p: &Palette) -> bool {
    let fg = if active { p.accent } else { p.pill_icon };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(11.5), fg);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(14.0, 8.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(0, 122, 255, 26),
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 90)),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.pill_hover);
    }
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp.clicked()
}

fn toolbar_divider(ui: &mut egui::Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 22.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(r.center().x, r.top() + 3.0), Pos2::new(r.center().x, r.bottom() - 3.0)],
        Stroke::new(1.0, p.pill_divider),
    );
}

fn paint_vector_annotation(
    painter: &egui::Painter,
    ann: &Annotation,
    state: &CaptureOverlayState,
    canvas: Rect,
) {
    let scale_x = canvas.width() / state.session.base_image.width.max(1) as f32;
    match ann {
        Annotation::Rect { rect, color, stroke_width, filled } => {
            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, canvas);
            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, canvas);
            let r = Rect::from_two_pos(p0, p1);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if *filled {
                painter.rect_filled(r, 0.0, c);
            } else {
                painter.rect_stroke(r, 0.0, Stroke::new((stroke_width * scale_x).max(1.2), c), StrokeKind::Middle);
            }
        }
        Annotation::Ellipse { rect, color, stroke_width, filled } => {
            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, canvas);
            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, canvas);
            let r = Rect::from_two_pos(p0, p1);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if *filled {
                painter.add(egui::Shape::ellipse_filled(r.center(), r.size() * 0.5, c));
            } else {
                painter.add(egui::Shape::ellipse_stroke(
                    r.center(),
                    r.size() * 0.5,
                    Stroke::new((stroke_width * scale_x).max(1.2), c),
                ));
            }
        }
        Annotation::Line { start, end, color, stroke_width } => {
            let p0 = state.img_to_ui(start.0, start.1, canvas);
            let p1 = state.img_to_ui(end.0, end.1, canvas);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            painter.line_segment([p0, p1], Stroke::new((stroke_width * scale_x).max(1.2), c));
        }
        Annotation::Arrow { start, end, color, stroke_width } => {
            let p0 = state.img_to_ui(start.0, start.1, canvas);
            let p1 = state.img_to_ui(end.0, end.1, canvas);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            let sw = (stroke_width * scale_x).max(1.5);
            painter.line_segment([p0, p1], Stroke::new(sw, c));
            let dir = p1 - p0;
            let len = dir.length();
            if len > 4.0 {
                let u = dir / len;
                let perp = Vec2::new(-u.y, u.x);
                let head = (sw * 4.0).clamp(10.0, 22.0);
                let base = p1 - u * head;
                painter.add(egui::Shape::convex_polygon(
                    vec![p1, base + perp * (head * 0.52), base - perp * (head * 0.52)],
                    c,
                    Stroke::NONE,
                ));
            }
        }
        Annotation::Freehand { points, color, stroke_width } => {
            let pts: Vec<Pos2> = points
                .iter()
                .map(|(x, y)| state.img_to_ui(*x, *y, canvas))
                .collect();
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new((stroke_width * scale_x).max(1.2), c)));
            }
        }
        Annotation::Text { x, y, content, color, font_size } => {
            let p = state.img_to_ui(*x, *y, canvas);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            painter.text(
                p,
                egui::Align2::LEFT_TOP,
                content,
                FontId::proportional((font_size * scale_x).max(10.0)),
                c,
            );
        }
        Annotation::StepTag { cx, cy, number, bg_color, text_color, radius } => {
            let center = state.img_to_ui(*cx, *cy, canvas);
            let r = (radius * scale_x).max(8.0);
            let bg = Color32::from_rgb(bg_color[0], bg_color[1], bg_color[2]);
            let fg = Color32::from_rgb(text_color[0], text_color[1], text_color[2]);
            painter.circle_filled(center, r, bg);
            painter.circle_stroke(center, r, Stroke::new(1.5, Color32::WHITE));
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                number.to_string(),
                FontId::proportional(r * 1.2),
                fg,
            );
        }
        Annotation::Redaction(_) => {}
    }
}

fn draw_magnifier(
    painter: &egui::Painter,
    ctx: &egui::Context,
    pointer: Pos2,
    state: &CaptureOverlayState,
    canvas: Rect,
    platform: &Arc<dyn PlatformBackend>,
) {
    let (ix, iy) = state.ui_to_img(pointer, canvas);
    let px = (ix.round() as i32).clamp(0, state.session.base_image.width as i32 - 1);
    let py = (iy.round() as i32).clamp(0, state.session.base_image.height as i32 - 1);
    let center_rgba = state.session.base_image.get_pixel(px as u32, py as u32);
    let swatch = Color32::from_rgb(center_rgba[0], center_rgba[1], center_rgba[2]);
    let hex = format!("#{:02X}{:02X}{:02X}", center_rgba[0], center_rgba[1], center_rgba[2]);

    if ctx.input(|i| i.key_pressed(egui::Key::C)) {
        let _ = platform.copy_text_to_clipboard(&hex);
    }

    let box_size = Vec2::new(118.0, 146.0);
    let origin = Pos2::new(
        if pointer.x + 136.0 < canvas.right() {
            pointer.x + 18.0
        } else {
            pointer.x - 136.0
        },
        if pointer.y + 162.0 < canvas.bottom() {
            pointer.y + 18.0
        } else {
            pointer.y - 162.0
        },
    );
    let panel = Rect::from_min_size(origin, box_size);
    painter.rect_filled(panel, CornerRadius::same(10), Color32::from_rgba_unmultiplied(15, 18, 26, 238));
    painter.rect_stroke(
        panel,
        CornerRadius::same(10),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 32)),
        StrokeKind::Inside,
    );

    let grid_top = panel.min + Vec2::new(9.0, 9.0);
    let cell = 11.0;
    for dy in -4..=4 {
        for dx in -4..=4 {
            let sx = (px + dx).clamp(0, state.session.base_image.width as i32 - 1) as u32;
            let sy = (py + dy).clamp(0, state.session.base_image.height as i32 - 1) as u32;
            let c = state.session.base_image.get_pixel(sx, sy);
            let r = Rect::from_min_size(
                grid_top + Vec2::new((dx + 4) as f32 * cell, (dy + 4) as f32 * cell),
                Vec2::splat(cell),
            );
            painter.rect_filled(r, 0.0, Color32::from_rgb(c[0], c[1], c[2]));
        }
    }
    let center_cell = Rect::from_min_size(grid_top + Vec2::new(4.0 * cell, 4.0 * cell), Vec2::splat(cell));
    painter.rect_stroke(center_cell, 0.0, Stroke::new(1.5, overlay_palette::APPLE_BLUE), StrokeKind::Middle);

    // Color swatch dot + HEX + coordinates
    let row_y = panel.bottom() - 25.0;
    painter.circle_filled(Pos2::new(panel.left() + 18.0, row_y), 4.5, swatch);
    painter.circle_stroke(Pos2::new(panel.left() + 18.0, row_y), 4.5, Stroke::new(1.0, Color32::WHITE));
    painter.text(
        Pos2::new(panel.left() + 28.0, row_y),
        egui::Align2::LEFT_CENTER,
        format!("{hex} · C"),
        FontId::monospace(10.5),
        Color32::from_rgb(236, 240, 248),
    );
    painter.text(
        Pos2::new(panel.center().x, panel.bottom() - 10.0),
        egui::Align2::CENTER_CENTER,
        format!("{px}, {py}"),
        FontId::monospace(9.5),
        overlay_palette::TEXT_LIGHT_SECONDARY,
    );
}
