use crate::config::{ImageExportFormat, expand_filename};
use crate::i18n::{
    Lang, beautify_bg_label, current_lang, t, watermark_preset_desc, watermark_preset_name,
};
use crate::icons::{IconKind, draw_icon, tool_icon_button, tool_labeled_button};
use crate::theme::{Appearance, Palette, mac_slider, mac_toggle, overlay_palette};
use core_engine::{Annotation, BeautifyBackground, BeautifySettings, CaptureSession, ToolKind};
use core_redact::{
    RedactionMode, RedactionOptions, RedactionRegion, SensitiveMatch, detect_sensitive_blocks,
    expand_with_ocr_guard, render_redaction_patch,
};
use core_watermark::{
    FooterTheme, ImageWatermarkLayout, RegionWatermark, WatermarkContext, WatermarkSettings,
    WatermarkStyle, apply_visible_watermark, builtin_presets,
};
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Shadow, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportId,
};
use platform_api::{
    DisplayInfo, LiveRedactionZone, MediaDeviceInfo, OcrTextBlock, PhysicalRect, PlatformBackend,
    RecordingFormat, RgbaImage, WindowInfo,
};
use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::{Duration, Instant};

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
    MovingAnnotation { index: usize, last_img: (f32, f32) },
    ResizingAnnotation { index: usize, handle: ResizeHandle, orig_rect: PhysicalRect },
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

#[derive(Debug, Clone)]
pub struct RecordSetupSettings {
    pub format: RecordingFormat,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub microphone_device_id: Option<String>,
    pub capture_camera: bool,
    pub camera_device_id: Option<String>,
    pub camera_pip_scale: f32,
    pub show_cursor: bool,
    pub show_mouse_clicks: bool,
    pub show_keystrokes: bool,
    pub countdown_secs: u8,
}

impl Default for RecordSetupSettings {
    fn default() -> Self {
        Self {
            format: RecordingFormat::Mp4,
            capture_system_audio: false,
            capture_microphone: false,
            microphone_device_id: None,
            capture_camera: false,
            camera_device_id: None,
            camera_pip_scale: 0.24,
            show_cursor: true,
            show_mouse_clicks: false,
            show_keystrokes: false,
            countdown_secs: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecordSetupMenu {
    None,
    Microphone,
    Camera,
    Mouse,
}

pub enum OverlayOutcome {
    Active,
    Cancelled,
    CopiedToClipboard {
        message: String,
        image: RgbaImage,
    },
    SavedToFile {
        path: String,
        image: RgbaImage,
    },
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
        settings: RecordSetupSettings,
        live_redactions: Vec<LiveRedactionZone>,
        watermark_override: Option<WatermarkSettings>,
    },
}

enum AsyncOcrResult {
    AutoRedact {
        capture_gen: u64,
        blocks: Vec<OcrTextBlock>,
        hits: Vec<SensitiveMatch>,
        elapsed_ms: u128,
    },
    FullOcr {
        capture_gen: u64,
        blocks: Vec<OcrTextBlock>,
        speculative: bool,
        auto_copy: bool,
    },
}

#[derive(Debug, Clone)]
struct SnapTarget {
    rect: Rect,
    label: String,
}

pub struct CaptureOverlayState {
    pub viewport_id: ViewportId,
    pub display: DisplayInfo,
    pub windows: Vec<WindowInfo>,
    /// `None` during Stage 1 (Live Transparent Selection, 0 MB image RAM).
    /// `Some(...)` ONLY after the user clicks a window or finishes dragging a region!
    pub session: Option<CaptureSession>,
    pub is_standalone_image: bool,
    pub intent: CaptureIntent,
    /// Selection / crop rectangle in display-local logical coordinates.
    pub selection: Option<Rect>,
    /// Original on-screen frame of `session.base_image` (moves together with `selection` on drag,
    /// stays fixed during handle resize so handles perform clean non-destructive cropping without
    /// stretching or re-capturing live desktop pixels).
    capture_origin_rect: Option<Rect>,
    hovered_target: Option<SnapTarget>,
    last_ax_probe: Instant,
    last_ax_pos: Option<Pos2>,
    cached_ax_rect: Option<Rect>,
    pub active_tool: ToolKind,
    pub stroke_color: [u8; 4],
    pub stroke_width: f32,
    pub redact_settings: RedactionUiSettings,
    pub pending_text: String,
    pub pending_text_pos: Option<(f32, f32)>,
    pub freehand_pts: Vec<(f32, f32)>,
    pub live_drag_end: Option<(f32, f32)>,
    drag_mode: DragMode,
    /// Immutable GPU texture of ONLY the captured small region (uploaded once per capture).
    texture: Option<TextureHandle>,
    /// Per-redaction tiny GPU patch textures keyed by CSPRNG nonce (< 0.1ms each).
    redaction_patches: HashMap<[u8; 32], (PhysicalRect, TextureHandle)>,
    toolbar_drag_offset: Vec2,
    capture_gen: u64,
    cached_full_ocr: bool,
    speculative_ocr_in_flight: bool,
    pending_full_ocr_ui: Option<bool>,
    cached_fast_blocks: Vec<OcrTextBlock>,
    ocr_rx: Option<mpsc::Receiver<AsyncOcrResult>>,
    pub busy_status: Option<String>,
    pub show_ocr_panel: bool,
    pub ocr_text_joined: String,
    pub barcode_summary: Option<String>,
    pub toast: Option<String>,
    pub record_format_choice: RecordingFormat,
    pub record_setup: RecordSetupSettings,
    pub record_setup_mode: bool,
    record_setup_menu: RecordSetupMenu,
    available_mics: Vec<MediaDeviceInfo>,
    available_cameras: Vec<MediaDeviceInfo>,
    devices_loaded: bool,
    pub save_dir: std::path::PathBuf,
    pub watermark: WatermarkSettings,
    pub show_watermark_panel: bool,
    wm_preview_tex: Option<(TextureHandle, u32, u32)>,
    wm_preview_hash: u64,
    pub beautify: BeautifySettings,
    pub show_beautify_panel: bool,
    pub export_format: ImageExportFormat,
    pub jpeg_quality: u8,
    pub filename_template: String,
    pub selected_annotation: Option<usize>,
    /// Background lightweight display snapshot used ONLY for the 11x11 pixel magnifier & eyedropper.
    loupe_snapshot: Option<RgbaImage>,
    loupe_rx: Option<mpsc::Receiver<RgbaImage>>,
    loupe_rgb_mode: bool,
    window_enhanced: bool,
}

impl CaptureOverlayState {
    /// Opens an instant 100% live transparent selection overlay (ZERO full-screen capture up front!).
    #[allow(clippy::too_many_arguments)]
    pub fn new_live_selector(
        session_seq: u64,
        display: DisplayInfo,
        windows: Vec<WindowInfo>,
        intent: CaptureIntent,
        default_redact: RedactionUiSettings,
        default_watermark: WatermarkSettings,
        default_beautify: BeautifySettings,
        mut default_record: RecordSetupSettings,
        save_dir: std::path::PathBuf,
        export_format: ImageExportFormat,
        jpeg_quality: u8,
        filename_template: String,
    ) -> Self {
        let record_format_choice = match intent {
            CaptureIntent::Record(fmt) => {
                default_record.format = fmt;
                fmt
            }
            _ => default_record.format,
        };
        let mut watermark = default_watermark;
        watermark.visible_enabled = watermark.auto_visible_on_capture;
        Self {
            viewport_id: ViewportId::from_hash_of(format!("nullshot_capture_overlay_{session_seq}")),
            display,
            windows,
            session: None,
            is_standalone_image: false,
            intent,
            selection: None,
            capture_origin_rect: None,
            hovered_target: None,
            last_ax_probe: Instant::now() - Duration::from_secs(1),
            last_ax_pos: None,
            cached_ax_rect: None,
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
            capture_gen: 0,
            cached_full_ocr: false,
            speculative_ocr_in_flight: false,
            pending_full_ocr_ui: None,
            cached_fast_blocks: Vec::new(),
            ocr_rx: None,
            busy_status: None,
            show_ocr_panel: false,
            ocr_text_joined: String::new(),
            barcode_summary: None,
            toast: None,
            record_format_choice,
            record_setup: default_record,
            record_setup_mode: false,
            record_setup_menu: RecordSetupMenu::None,
            available_mics: Vec::new(),
            available_cameras: Vec::new(),
            devices_loaded: false,
            save_dir,
            watermark,
            show_watermark_panel: false,
            wm_preview_tex: None,
            wm_preview_hash: 0,
            beautify: default_beautify,
            show_beautify_panel: false,
            export_format,
            jpeg_quality,
            filename_template,
            selected_annotation: None,
            loupe_snapshot: None,
            loupe_rx: None,
            loupe_rgb_mode: false,
            window_enhanced: false,
        }
    }

    pub fn start_background_loupe_snapshot(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        ctx: &egui::Context,
    ) {
        if self.is_standalone_image || self.loupe_snapshot.is_some() || self.loupe_rx.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.loupe_rx = Some(rx);
        let plat = platform.clone();
        let disp_id = self.display.id;
        let ctx_c = ctx.clone();
        thread::spawn(move || {
            if let Ok(img) = plat.capture_display(disp_id) {
                let _ = tx.send(img);
                ctx_c.request_repaint();
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_stitched_editor(
        session_seq: u64,
        display: DisplayInfo,
        stitched_image: RgbaImage,
        default_redact: RedactionUiSettings,
        default_watermark: WatermarkSettings,
        default_beautify: BeautifySettings,
        default_record: RecordSetupSettings,
        save_dir: std::path::PathBuf,
        export_format: ImageExportFormat,
        jpeg_quality: u8,
        filename_template: String,
    ) -> Self {
        let mut s = Self::new_live_selector(
            session_seq,
            display,
            Vec::new(),
            CaptureIntent::Standard,
            default_redact,
            default_watermark,
            default_beautify,
            default_record,
            save_dir,
            export_format,
            jpeg_quality,
            filename_template,
        );
        let mut session = CaptureSession::new(stitched_image);
        session.watermark = s.watermark.clone();
        session.beautify = s.beautify.clone();
        s.session = Some(session);
        s.is_standalone_image = true;
        s.toast = Some(
            t(
                "图片已载入编辑器，可标注 / 防 AI 打码 / 美化 / 水印 / 复制或保存",
                "Image loaded in editor — annotate, redact, beautify, watermark, copy or save",
            )
            .into(),
        );
        s
    }

    /// Captures ONLY the exact selected region (`sel` in viewport-local logical points),
    /// compensating for the actual OS window origin (`win_origin`) so coordinates are 0.0px exact
    /// even across notched MacBook Pro displays and multi-monitor setups.
    fn capture_selected_region(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        sel: Rect,
        win_origin: Pos2,
    ) -> bool {
        if sel.width() < 4.0 || sel.height() < 4.0 {
            return false;
        }
        let disp_x = (win_origin.x - self.display.logical_x) + sel.left();
        let disp_y = (win_origin.y - self.display.logical_y) + sel.top();
        match platform.capture_region(
            self.display.id,
            disp_x,
            disp_y,
            sel.width(),
            sel.height(),
        ) {
            Ok(img) => {
                let win_label = self
                    .hovered_target
                    .as_ref()
                    .map(|t| t.label.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "NullShot".into());
                let mut session = CaptureSession::new(img);
                session.watermark = self.watermark.clone();
                session.beautify = self.beautify.clone();
                session.watermark_ctx = WatermarkContext::new(
                    win_label,
                    session.base_image.width,
                    session.base_image.height,
                    session.base_image.scale(),
                );
                self.session = Some(session);
                self.capture_origin_rect = Some(sel);
                self.selection = Some(sel);
                self.texture = None;
                self.wm_preview_tex = None;
                self.wm_preview_hash = 0;
                self.redaction_patches.clear();
                self.capture_gen = self.capture_gen.wrapping_add(1);
                self.cached_full_ocr = false;
                self.speculative_ocr_in_flight = false;
                self.pending_full_ocr_ui = None;
                self.cached_fast_blocks.clear();
                self.ocr_rx = None;
                self.busy_status = None;
                self.show_ocr_panel = false;
                self.ocr_text_joined.clear();
                true
            }
            Err(e) => {
                self.toast = Some(format!("{}: {e}", t("区域抓图失败", "Region capture failed")));
                false
            }
        }
    }

    /// On-screen UI rect of the full locked `session.base_image` (used for 1:1 coordinate mapping).
    fn active_image_rect(&self, viewport_rect: Rect) -> Option<Rect> {
        let session = self.session.as_ref()?;
        if !self.is_standalone_image {
            return self.capture_origin_rect.or(self.selection);
        }
        let margin = 48.0;
        let avail_w = (viewport_rect.width() - margin * 2.0).max(100.0);
        let avail_h = (viewport_rect.height() - margin * 2.0 - 78.0).max(100.0);
        let img_w = session.base_image.width as f32;
        let img_h = session.base_image.height as f32;
        let fit = (avail_w / img_w).min(avail_h / img_h).min(1.0);
        let w = img_w * fit;
        let h = img_h * fit;
        Some(Rect::from_center_size(
            Pos2::new(viewport_rect.center().x, viewport_rect.center().y - 26.0),
            Vec2::new(w, h),
        ))
    }

    fn current_crop_physical(&self, img_rect: Rect) -> PhysicalRect {
        let Some(session) = &self.session else {
            return PhysicalRect::default();
        };
        let Some(sel) = self.selection else {
            return PhysicalRect::new(0, 0, session.base_image.width, session.base_image.height);
        };
        let (x0, y0) = self.ui_to_img(sel.min, img_rect);
        let (x1, y1) = self.ui_to_img(sel.max, img_rect);
        let rx = x0.min(x1).round() as i32;
        let ry = y0.min(y1).round() as i32;
        let rw = (x1 - x0).abs().round().max(1.0) as u32;
        let rh = (y1 - y0).abs().round().max(1.0) as u32;
        PhysicalRect::new(rx, ry, rw, rh)
            .clamp_to(session.base_image.width, session.base_image.height)
    }

    fn ui_to_img(&self, pos: Pos2, img_rect: Rect) -> (f32, f32) {
        let Some(session) = &self.session else {
            return (0.0, 0.0);
        };
        let u = ((pos.x - img_rect.left()) / img_rect.width().max(1.0)).clamp(0.0, 1.0);
        let v = ((pos.y - img_rect.top()) / img_rect.height().max(1.0)).clamp(0.0, 1.0);
        (
            u * session.base_image.width as f32,
            v * session.base_image.height as f32,
        )
    }

    fn img_to_ui(&self, x: f32, y: f32, img_rect: Rect) -> Pos2 {
        let Some(session) = &self.session else {
            return img_rect.min;
        };
        let u = x / session.base_image.width.max(1) as f32;
        let v = y / session.base_image.height.max(1) as f32;
        Pos2::new(
            img_rect.left() + u * img_rect.width(),
            img_rect.top() + v * img_rect.height(),
        )
    }

    fn update_hover_snap(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        pos: Pos2,
        win_origin: Pos2,
        viewport_rect: Rect,
    ) {
        let global_x = win_origin.x + pos.x;
        let global_y = win_origin.y + pos.y;

        // 1. Find top-most OS window under cursor
        let win_match = self
            .windows
            .iter()
            .find(|w| {
                global_x >= w.logical_x
                    && global_x <= w.logical_x + w.logical_width
                    && global_y >= w.logical_y
                    && global_y <= w.logical_y + w.logical_height
            })
            .map(|w| {
                let r = Rect::from_min_size(
                    Pos2::new(w.logical_x - win_origin.x, w.logical_y - win_origin.y),
                    Vec2::new(w.logical_width, w.logical_height),
                )
                .intersect(viewport_rect);
                let label = if !w.app_name.is_empty() {
                    w.app_name.clone()
                } else {
                    w.title.clone()
                };
                SnapTarget { rect: r, label }
            });

        // 2. Throttled UI-element probe via Accessibility API (every 45ms when cursor moved)
        let moved = self.last_ax_pos.is_none_or(|p| p.distance(pos) > 4.0);
        if moved && self.last_ax_probe.elapsed() >= Duration::from_millis(45) {
            self.last_ax_probe = Instant::now();
            self.last_ax_pos = Some(pos);
            self.cached_ax_rect = platform
                .element_rect_at(global_x, global_y)
                .map(|(x, y, w, h)| {
                    Rect::from_min_size(
                        Pos2::new(x - win_origin.x, y - win_origin.y),
                        Vec2::new(w, h),
                    )
                    .intersect(viewport_rect)
                })
                .filter(|r| r.width() >= 36.0 && r.height() >= 24.0);
        }

        // Prefer a sensible UI element inside the hovered window if it's cleanly smaller than the whole window
        if let Some(ax_r) = self.cached_ax_rect {
            if let Some(win) = &win_match {
                let ax_area = ax_r.width() * ax_r.height();
                let win_area = (win.rect.width() * win.rect.height()).max(1.0);
                if ax_area > 1200.0 && ax_area < win_area * 0.92 {
                    self.hovered_target = Some(SnapTarget {
                        rect: ax_r,
                        label: win.label.clone(),
                    });
                    return;
                }
            }
        }

        self.hovered_target = win_match;
    }

    /// Formats OCR blocks (filtered to active crop if resized) into clean top-to-bottom text.
    fn format_ocr_text_for_crop(&self, viewport_rect: Rect) -> (String, usize) {
        let Some(session) = &self.session else {
            return (String::new(), 0);
        };
        let crop = self
            .active_image_rect(viewport_rect)
            .map(|r| self.current_crop_physical(r));

        let mut lines: Vec<&OcrTextBlock> = session
            .ocr_blocks
            .iter()
            .filter(|b| {
                if let Some(c) = crop {
                    let cx = b.rect.x + (b.rect.width as i32) / 2;
                    let cy = b.rect.y + (b.rect.height as i32) / 2;
                    cx >= c.x && cx <= c.right() && cy >= c.y && cy <= c.bottom()
                } else {
                    true
                }
            })
            .collect();
        lines.sort_by_key(|b| (b.rect.y / 12, b.rect.x));
        let count = lines.len();
        let joined = lines
            .into_iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        (joined, count)
    }

    /// Quietly runs Apple Vision OCR on the Neural Engine right after selection finishes,
    /// while the user moves their mouse toward the toolbar -> 0 ms instant OCR & Auto-Redact!
    fn start_speculative_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let px_count = (session.base_image.width as u64) * (session.base_image.height as u64);
        if self.cached_full_ocr || self.ocr_rx.is_some() || px_count == 0 || px_count > 6_000_000 {
            return;
        }
        let img = session.base_image.clone();
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let capture_gen = self.capture_gen;
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.speculative_ocr_in_flight = true;

        thread::spawn(move || {
            let blocks = platform_c.recognize_text(&img).unwrap_or_default();
            let _ = tx.send(AsyncOcrResult::FullOcr {
                capture_gen,
                blocks,
                speculative: true,
                auto_copy: false,
            });
            ctx_c.request_repaint();
        });
    }

    fn trigger_async_full_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        viewport_rect: Rect,
        auto_copy: bool,
    ) {
        if self.session.is_none() {
            return;
        }
        // 0 ms instant cache hit (including speculative pre-scan that finished while moving mouse!)
        if self.cached_full_ocr {
            let (joined, count) = self.format_ocr_text_for_crop(viewport_rect);
            self.ocr_text_joined = joined;
            self.show_ocr_panel = true;
            if auto_copy && !self.ocr_text_joined.is_empty() {
                let _ = platform.copy_text_to_clipboard(&self.ocr_text_joined);
                self.toast = Some(match current_lang() {
                    Lang::Zh => format!("OCR 已提取 {count} 行并复制到剪贴板"),
                    Lang::En => format!("Extracted {count} lines & copied to clipboard"),
                });
            } else if self.ocr_text_joined.is_empty() {
                self.toast = Some(t("选区内未识别到文字", "No text detected in selection").into());
            } else {
                self.toast = Some(match current_lang() {
                    Lang::Zh => format!("OCR 已提取 {count} 行文字"),
                    Lang::En => format!("Extracted {count} lines of text"),
                });
            }
            return;
        }
        // If speculative OCR is already running on ANE, attach to it instead of launching a 2nd job!
        if self.speculative_ocr_in_flight && self.ocr_rx.is_some() {
            self.pending_full_ocr_ui = Some(auto_copy);
            self.busy_status = Some(t("正在离线提取文字…", "Extracting text offline…").into());
            self.toast = None;
            return;
        }
        if self.ocr_rx.is_some() {
            return;
        }
        let Some(session) = &self.session else {
            return;
        };
        let img = session.base_image.clone();
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let capture_gen = self.capture_gen;
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.busy_status = Some(t("正在离线提取文字…", "Extracting text offline…").into());
        self.toast = None;

        thread::spawn(move || {
            let blocks = platform_c.recognize_text(&img).unwrap_or_default();
            let _ = tx.send(AsyncOcrResult::FullOcr {
                capture_gen,
                blocks,
                speculative: false,
                auto_copy,
            });
            ctx_c.request_repaint();
        });
    }

    fn trigger_async_auto_redact(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
    ) {
        let Some(session) = &self.session else {
            return;
        };
        let pad = self.redact_settings.safe_padding_px;

        if self.cached_full_ocr && !session.ocr_blocks.is_empty() {
            let hits = detect_sensitive_blocks(&session.ocr_blocks, pad);
            self.apply_sensitive_hits(hits, 0);
            return;
        }
        if !self.cached_fast_blocks.is_empty() {
            let hits = detect_sensitive_blocks(&self.cached_fast_blocks, pad);
            self.apply_sensitive_hits(hits, 0);
            return;
        }
        if self.ocr_rx.is_some() && !self.speculative_ocr_in_flight {
            return;
        }

        let img = session.base_image.clone();
        let platform_c = platform.clone();
        let ctx_c = vp_ctx.clone();
        let capture_gen = self.capture_gen;
        let (tx, rx) = mpsc::channel();
        self.ocr_rx = Some(rx);
        self.speculative_ocr_in_flight = false;
        self.busy_status = Some(t("正在极速扫描敏感信息…", "Scanning for sensitive data…").into());
        self.toast = None;

        thread::spawn(move || {
            let t0 = Instant::now();
            let blocks = platform_c.recognize_text_fast(&img).unwrap_or_default();
            let hits = detect_sensitive_blocks(&blocks, pad);
            let elapsed_ms = t0.elapsed().as_millis();
            let _ = tx.send(AsyncOcrResult::AutoRedact {
                capture_gen,
                blocks,
                hits,
                elapsed_ms,
            });
            ctx_c.request_repaint();
        });
    }

    fn apply_sensitive_hits(&mut self, hits: Vec<SensitiveMatch>, _elapsed_ms: u128) {
        let Some(session) = &mut self.session else {
            return;
        };
        if hits.is_empty() {
            self.toast = Some(t("未检测到敏感信息", "No sensitive information detected").into());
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
            session.push_annotation(Annotation::Redaction(RedactionRegion::new(
                hit.rect,
                opts.clone(),
            )));
        }
        let breakdown = by_cat
            .into_iter()
            .map(|(k, v)| format!("{v} {k}"))
            .collect::<Vec<_>>()
            .join(" · ");
        self.toast = Some(match current_lang() {
            Lang::Zh => format!("已销毁 {count} 处敏感信息（{breakdown}，⌘Z 可撤销）"),
            Lang::En => format!("Redacted {count} sensitive items ({breakdown}, ⌘Z to undo)"),
        });
    }

    fn poll_async_ocr(
        &mut self,
        platform: &Arc<dyn PlatformBackend>,
        vp_ctx: &egui::Context,
        viewport_rect: Rect,
    ) {
        let Some(rx) = &self.ocr_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(AsyncOcrResult::AutoRedact {
                capture_gen,
                blocks,
                hits,
                elapsed_ms,
            }) => {
                self.ocr_rx = None;
                self.speculative_ocr_in_flight = false;
                self.busy_status = None;
                if capture_gen == self.capture_gen {
                    self.cached_fast_blocks = blocks;
                    self.apply_sensitive_hits(hits, elapsed_ms);
                }
            }
            Ok(AsyncOcrResult::FullOcr {
                capture_gen,
                blocks,
                speculative,
                auto_copy,
            }) => {
                self.ocr_rx = None;
                self.speculative_ocr_in_flight = false;
                self.busy_status = None;
                if capture_gen != self.capture_gen {
                    return;
                }
                self.cached_full_ocr = true;
                if let Some(session) = &mut self.session {
                    session.ocr_blocks = blocks;
                }
                let pending_ui = self.pending_full_ocr_ui.take();
                let should_show = !speculative || pending_ui.is_some();
                if should_show {
                    let do_copy = auto_copy || pending_ui == Some(true);
                    let (joined, count) = self.format_ocr_text_for_crop(viewport_rect);
                    self.ocr_text_joined = joined;
                    self.show_ocr_panel = true;
                    if do_copy && !self.ocr_text_joined.is_empty() {
                        let _ = platform.copy_text_to_clipboard(&self.ocr_text_joined);
                        self.toast = Some(match current_lang() {
                            Lang::Zh => format!("OCR 已提取 {count} 行并复制到剪贴板"),
                            Lang::En => format!("Extracted {count} lines & copied to clipboard"),
                        });
                    } else if self.ocr_text_joined.is_empty() {
                        self.toast = Some(t("选区内未识别到文字", "No text detected in selection").into());
                    } else {
                        self.toast = Some(match current_lang() {
                            Lang::Zh => format!("OCR 已提取 {count} 行文字"),
                            Lang::En => format!("Extracted {count} lines of text"),
                        });
                    }
                }
            }
            Err(mpsc::TryRecvError::Empty) => {
                vp_ctx.request_repaint_after(Duration::from_millis(40));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.ocr_rx = None;
                self.speculative_ocr_in_flight = false;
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
        let Some(session) = &self.session else {
            return phys_rect;
        };
        if !session.ocr_blocks.is_empty() {
            return expand_with_ocr_guard(phys_rect, &session.ocr_blocks, 0);
        }
        if !self.cached_fast_blocks.is_empty() {
            return expand_with_ocr_guard(phys_rect, &self.cached_fast_blocks, 0);
        }
        let roi = phys_rect
            .expanded(24)
            .clamp_to(session.base_image.width, session.base_image.height);
        let sub = session.base_image.crop(roi);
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

    fn collect_live_redactions(&self) -> Vec<LiveRedactionZone> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        let mut zones = Vec::new();
        for ann in &session.annotations {
            if let Annotation::Redaction(reg) = ann {
                let rel = reg
                    .rect
                    .expanded(reg.options.safe_padding_px)
                    .clamp_to(session.base_image.width, session.base_image.height);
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
        .with_resizable(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(Pos2::new(state.display.logical_x, state.display.logical_y))
        .with_inner_size(Vec2::new(
            state.display.logical_width,
            state.display.logical_height,
        ));

    ctx.show_viewport_immediate(state.viewport_id, builder, |ui, _class| {
        let vp_ctx = ui.ctx().clone();
        if !state.window_enhanced {
            platform.enhance_overlay_windows_for_display(state.display.id);
            state.start_background_loupe_snapshot(platform, &vp_ctx);
            state.window_enhanced = true;
            vp_ctx.request_repaint();
        }
        // Poll async background loupe snapshot if ready
        if let Some(rx) = &state.loupe_rx {
            if let Ok(img) = rx.try_recv() {
                state.loupe_snapshot = Some(img);
                state.loupe_rx = None;
            }
        }
        if let Some(session) = &mut state.session {
            session.beautify = state.beautify.clone();
            session.watermark = state.watermark.clone();
        }
        let viewport_rect = ui.max_rect();
        // Exact OS-reported window origin in logical screen points (eliminates any menu-bar/notch offset!)
        let win_origin = vp_ctx
            .input(|i| i.viewport().inner_rect.or(i.viewport().outer_rect))
            .map(|r| r.min)
            .unwrap_or(Pos2::new(state.display.logical_x, state.display.logical_y));

        // 1. Poll non-blocking background OCR / Auto-Redact worker
        state.poll_async_ocr(platform, &vp_ctx, viewport_rect);

        if state.is_standalone_image && state.selection.is_none() {
            state.selection = state.active_image_rect(viewport_rect);
        }

        // 2. Process keyboard shortcuts BEFORE painting
        let typing_text = state.pending_text_pos.is_some();
        if !typing_text {
            if vp_ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested()) {
                if state.selected_annotation.is_some() {
                    state.selected_annotation = None;
                } else {
                    outcome = OverlayOutcome::Cancelled;
                    return;
                }
            }
            // Delete/Backspace removes the currently selected annotation!
            if let Some(sel_idx) = state.selected_annotation {
                if vp_ctx.input(|i| i.key_pressed(egui::Key::Backspace) || i.key_pressed(egui::Key::Delete)) {
                    if let Some(session) = &mut state.session {
                        if let Some(removed) = session.remove_annotation(sel_idx) {
                            if let Annotation::Redaction(r) = removed {
                                state.redaction_patches.remove(&r.nonce);
                            }
                            state.selected_annotation = None;
                            state.toast = Some(
                                t("已删除选中标注（⌘Z 可撤销）", "Annotation deleted (⌘Z to undo)").into(),
                            );
                        }
                    }
                }
            }
            // Eyedropper shortcuts during live selection: R toggles HEX/RGB, C copies color under cursor!
            if state.session.is_none() && !state.record_setup_mode {
                if vp_ctx.input(|i| i.key_pressed(egui::Key::C) && !i.modifiers.command && !i.modifiers.ctrl) {
                    if let Some(pos) = vp_ctx.input(|i| i.pointer.hover_pos()) {
                        if let Some(rgba) = sample_loupe_pixel(state, pos, win_origin, None) {
                            let txt = if state.loupe_rgb_mode {
                                format!("rgb({}, {}, {})", rgba[0], rgba[1], rgba[2])
                            } else {
                                format!("#{:02X}{:02X}{:02X}", rgba[0], rgba[1], rgba[2])
                            };
                            if platform.copy_text_to_clipboard(&txt).is_ok() {
                                state.toast = Some(format!("{} {txt}", t("已复制色值", "Copied color")));
                            }
                        }
                    }
                }
                if vp_ctx.input(|i| i.key_pressed(egui::Key::R) && !i.modifiers.command && !i.modifiers.ctrl) {
                    state.loupe_rgb_mode = !state.loupe_rgb_mode;
                }
            }
            let cmd_mod = vp_ctx.input(|i| i.modifiers.command || i.modifiers.ctrl);
            let shift_mod = vp_ctx.input(|i| i.modifiers.shift);
            if cmd_mod && vp_ctx.input(|i| i.key_pressed(egui::Key::Z)) {
                if let Some(session) = &mut state.session {
                    state.selected_annotation = None;
                    if shift_mod {
                        session.redo();
                    } else {
                        session.undo();
                    }
                }
            }
            if state.session.is_some()
                && (vp_ctx.input(|i| i.key_pressed(egui::Key::Enter))
                    || (cmd_mod && vp_ctx.input(|i| i.key_pressed(egui::Key::C))))
            {
                if let Some(img_rect) = state.active_image_rect(viewport_rect) {
                    let crop = state.current_crop_physical(img_rect);
                    if let Some(session) = &mut state.session {
                        session.set_crop(crop);
                        let flat = session.render_flattened(true);
                        if let Ok(png) = core_engine::export_clean_png(&flat) {
                            if platform.copy_image_to_clipboard(&png).is_ok() {
                                outcome = OverlayOutcome::CopiedToClipboard {
                                    message: format!(
                                        "{} ({}×{} px)",
                                        t("已复制无痕净图", "Copied clean PNG"),
                                        flat.width, flat.height
                                    ),
                                    image: flat,
                                };
                                return;
                            }
                        }
                    }
                }
            }
        }

        // 3. Process ALL pointer hover / click / drag / resize / draw input FIRST so image,
        //    redactions, annotations, and selection border are painted from the EXACT SAME state
        //    in a single synchronized frame (ZERO 1-frame drag lag or content drifting!).
        let interact_resp = ui.interact(
            viewport_rect,
            ui.scope_id().with("nullshot_canvas_interact"),
            Sense::click_and_drag(),
        );
        let pointer_pos = vp_ctx.input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()));

        if state.session.is_none()
            && !state.record_setup_mode
            && state.drag_mode == DragMode::None
            && !state.is_standalone_image
        {
            if let Some(pos) = pointer_pos {
                state.update_hover_snap(platform, pos, win_origin, viewport_rect);
            }
        }

        // Enter shortcut inside Pre-Record Setup Card starts recording immediately!
        if state.record_setup_mode && vp_ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(sel) = state.selection {
                let disp_x = (win_origin.x - state.display.logical_x) + sel.left();
                let disp_y = (win_origin.y - state.display.logical_y) + sel.top();
                outcome = OverlayOutcome::StartRecord {
                    display_id: state.display.id,
                    logical_x: disp_x,
                    logical_y: disp_y,
                    logical_w: sel.width(),
                    logical_h: sel.height(),
                    settings: state.record_setup.clone(),
                    live_redactions: state.collect_live_redactions(),
                    watermark_override: if state.watermark.visible_enabled {
                        Some(state.watermark.clone())
                    } else {
                        None
                    },
                };
                return;
            }
        }

        let pre_img_rect = state.active_image_rect(viewport_rect);
        let canvas_has_pointer = interact_resp.hovered()
            || interact_resp.dragged()
            || interact_resp.drag_stopped()
            || interact_resp.clicked();
        if canvas_has_pointer {
            if interact_resp.drag_started() {
                if let Some(pos) = interact_resp.interact_pointer_pos() {
                    if state.record_setup_mode {
                        if let Some(sel) = state.selection {
                            let mut hit_handle = None;
                            for (h, hpos) in handle_positions(sel) {
                                if pos.distance(hpos) <= 10.0 {
                                    hit_handle = Some(h);
                                    break;
                                }
                            }
                            if let Some(handle) = hit_handle {
                                state.drag_mode = DragMode::Resizing { handle };
                            } else if sel.contains(pos) {
                                state.drag_mode = DragMode::MovingSelection {
                                    offset: pos - sel.min,
                                };
                            } else {
                                state.record_setup_mode = false;
                                state.record_setup_menu = RecordSetupMenu::None;
                                state.drag_mode = DragMode::Selecting { anchor: pos };
                                state.selection = Some(Rect::from_two_pos(pos, pos));
                            }
                        }
                    } else if let (Some(sel), Some(img_rect)) = (state.selection, pre_img_rect) {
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
                            let img_pt = state.ui_to_img(pos, img_rect);
                            // Check if user grabbed a corner resize handle on the currently selected annotation
                            let mut grabbed_ann = false;
                            if let Some(sel_idx) = state.selected_annotation {
                                if let Some(ann_rect) = state
                                    .session
                                    .as_ref()
                                    .and_then(|s| s.annotations.get(sel_idx))
                                    .map(|a| a.bounding_rect())
                                {
                                    let p0 = state.img_to_ui(ann_rect.x as f32, ann_rect.y as f32, img_rect);
                                    let p1 = state.img_to_ui(
                                        ann_rect.right() as f32,
                                        ann_rect.bottom() as f32,
                                        img_rect,
                                    );
                                    let ui_ann_r = Rect::from_two_pos(p0, p1);
                                    for (h, hpos) in [
                                        (ResizeHandle::TopLeft, ui_ann_r.left_top()),
                                        (ResizeHandle::TopRight, ui_ann_r.right_top()),
                                        (ResizeHandle::BottomLeft, ui_ann_r.left_bottom()),
                                        (ResizeHandle::BottomRight, ui_ann_r.right_bottom()),
                                    ] {
                                        if pos.distance(hpos) <= 9.0 {
                                            state.drag_mode = DragMode::ResizingAnnotation {
                                                index: sel_idx,
                                                handle: h,
                                                orig_rect: ann_rect,
                                            };
                                            grabbed_ann = true;
                                            break;
                                        }
                                    }
                                }
                            }
                            if !grabbed_ann {
                                let tol = state
                                    .session
                                    .as_ref()
                                    .map(|s| 10.0 * s.base_image.scale().max(1.0))
                                    .unwrap_or(14.0);
                                if let Some(hit_idx) = state
                                    .session
                                    .as_ref()
                                    .and_then(|s| s.hit_test_annotation(img_pt.0, img_pt.1, tol))
                                {
                                    state.selected_annotation = Some(hit_idx);
                                    state.drag_mode = DragMode::MovingAnnotation {
                                        index: hit_idx,
                                        last_img: img_pt,
                                    };
                                } else {
                                    state.selected_annotation = None;
                                    state.drag_mode = DragMode::MovingSelection {
                                        offset: pos - sel.min,
                                    };
                                }
                            }
                        } else if state.active_tool != ToolKind::Select && sel.contains(pos) {
                            state.selected_annotation = None;
                            let img_pt = state.ui_to_img(pos, img_rect);
                            if matches!(state.active_tool, ToolKind::Freehand | ToolKind::Highlighter) {
                                state.freehand_pts = vec![img_pt];
                            }
                            state.live_drag_end = Some(img_pt);
                            state.drag_mode = DragMode::Drawing { start_img: img_pt };
                        } else if !state.is_standalone_image {
                            state.session = None;
                            state.capture_origin_rect = None;
                            state.texture = None;
                            state.redaction_patches.clear();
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
                            state.selection = Some(Rect::from_two_pos(anchor, pos).intersect(viewport_rect));
                        }
                        DragMode::MovingSelection { offset } => {
                            if let Some(sel) = state.selection {
                                let size = sel.size();
                                let nx = (pos.x - offset.x).clamp(viewport_rect.left(), viewport_rect.right() - size.x);
                                let ny = (pos.y - offset.y).clamp(viewport_rect.top(), viewport_rect.bottom() - size.y);
                                let delta = Pos2::new(nx, ny) - sel.min;
                                state.selection = Some(sel.translate(delta));
                                if let Some(orig) = state.capture_origin_rect {
                                    state.capture_origin_rect = Some(orig.translate(delta));
                                }
                            }
                        }
                        DragMode::Resizing { handle } => {
                            if let Some(mut sel) = state.selection {
                                let bounds = if state.record_setup_mode {
                                    viewport_rect
                                } else {
                                    state.capture_origin_rect.unwrap_or(viewport_rect)
                                };
                                match handle {
                                    ResizeHandle::TopLeft => {
                                        sel.min.x = pos.x.clamp(bounds.left(), sel.max.x - 16.0);
                                        sel.min.y = pos.y.clamp(bounds.top(), sel.max.y - 16.0);
                                    }
                                    ResizeHandle::Top => {
                                        sel.min.y = pos.y.clamp(bounds.top(), sel.max.y - 16.0);
                                    }
                                    ResizeHandle::TopRight => {
                                        sel.max.x = pos.x.clamp(sel.min.x + 16.0, bounds.right());
                                        sel.min.y = pos.y.clamp(bounds.top(), sel.max.y - 16.0);
                                    }
                                    ResizeHandle::Left => {
                                        sel.min.x = pos.x.clamp(bounds.left(), sel.max.x - 16.0);
                                    }
                                    ResizeHandle::Right => {
                                        sel.max.x = pos.x.clamp(sel.min.x + 16.0, bounds.right());
                                    }
                                    ResizeHandle::BottomLeft => {
                                        sel.min.x = pos.x.clamp(bounds.left(), sel.max.x - 16.0);
                                        sel.max.y = pos.y.clamp(sel.min.y + 16.0, bounds.bottom());
                                    }
                                    ResizeHandle::Bottom => {
                                        sel.max.y = pos.y.clamp(sel.min.y + 16.0, bounds.bottom());
                                    }
                                    ResizeHandle::BottomRight => {
                                        sel.max.x = pos.x.clamp(sel.min.x + 16.0, bounds.right());
                                        sel.max.y = pos.y.clamp(sel.min.y + 16.0, bounds.bottom());
                                    }
                                }
                                state.selection = Some(sel);
                            }
                        }
                        DragMode::Drawing { .. } => {
                            if let Some(img_rect) = pre_img_rect {
                                let img_pt = state.ui_to_img(pos, img_rect);
                                if matches!(state.active_tool, ToolKind::Freehand | ToolKind::Highlighter) {
                                    state.freehand_pts.push(img_pt);
                                }
                                state.live_drag_end = Some(img_pt);
                            }
                        }
                        DragMode::MovingAnnotation { index, last_img } => {
                            if let Some(img_rect) = pre_img_rect {
                                let cur_img = state.ui_to_img(pos, img_rect);
                                let dx = cur_img.0 - last_img.0;
                                let dy = cur_img.1 - last_img.1;
                                if let Some(session) = &mut state.session {
                                    if let Some(ann) = session.annotations.get_mut(index) {
                                        ann.translate(dx, dy);
                                        if let Annotation::Redaction(r) = ann {
                                            state.redaction_patches.remove(&r.nonce);
                                        }
                                    }
                                }
                                state.drag_mode = DragMode::MovingAnnotation {
                                    index,
                                    last_img: cur_img,
                                };
                            }
                        }
                        DragMode::ResizingAnnotation { index, handle, orig_rect } => {
                            if let Some(img_rect) = pre_img_rect {
                                let cur = state.ui_to_img(pos, img_rect);
                                let mut x0 = orig_rect.x;
                                let mut y0 = orig_rect.y;
                                let mut x1 = orig_rect.right();
                                let mut y1 = orig_rect.bottom();
                                match handle {
                                    ResizeHandle::TopLeft => {
                                        x0 = (cur.0.round() as i32).min(x1 - 8);
                                        y0 = (cur.1.round() as i32).min(y1 - 8);
                                    }
                                    ResizeHandle::TopRight => {
                                        x1 = (cur.0.round() as i32).max(x0 + 8);
                                        y0 = (cur.1.round() as i32).min(y1 - 8);
                                    }
                                    ResizeHandle::BottomLeft => {
                                        x0 = (cur.0.round() as i32).min(x1 - 8);
                                        y1 = (cur.1.round() as i32).max(y0 + 8);
                                    }
                                    ResizeHandle::BottomRight => {
                                        x1 = (cur.0.round() as i32).max(x0 + 8);
                                        y1 = (cur.1.round() as i32).max(y0 + 8);
                                    }
                                    _ => {}
                                }
                                let nr = PhysicalRect::new(x0, y0, (x1 - x0).max(8) as u32, (y1 - y0).max(8) as u32);
                                if let Some(session) = &mut state.session {
                                    if let Some(ann) = session.annotations.get_mut(index) {
                                        ann.resize_to(nr);
                                        if let Annotation::Redaction(r) = ann {
                                            state.redaction_patches.remove(&r.nonce);
                                        }
                                    }
                                }
                            }
                        }
                        DragMode::None => {}
                    }
                }
            } else if interact_resp.drag_stopped() {
                match state.drag_mode {
                    DragMode::Selecting { .. } => {
                        let chosen = state
                            .selection
                            .filter(|s| s.width() >= 8.0 && s.height() >= 8.0)
                            .or_else(|| state.hovered_target.as_ref().map(|t| t.rect));
                        state.selection = chosen;

                        if let Some(sel) = chosen {
                            let disp_x = (win_origin.x - state.display.logical_x) + sel.left();
                            let disp_y = (win_origin.y - state.display.logical_y) + sel.top();
                            match state.intent {
                                CaptureIntent::ScrollCapture => {
                                    outcome = OverlayOutcome::StartScroll {
                                        display_id: state.display.id,
                                        logical_x: disp_x,
                                        logical_y: disp_y,
                                        logical_w: sel.width(),
                                        logical_h: sel.height(),
                                        auto_scroll: false,
                                    };
                                    return;
                                }
                                CaptureIntent::Record(fmt) => {
                                    state.record_setup.format = fmt;
                                    state.record_format_choice = fmt;
                                    state.record_setup_mode = true;
                                    state.record_setup_menu = RecordSetupMenu::None;
                                    if !state.devices_loaded {
                                        state.available_mics = platform.microphones();
                                        state.available_cameras = platform.cameras();
                                        state.devices_loaded = true;
                                    }
                                }
                                CaptureIntent::QuickOcr => {
                                    if state.capture_selected_region(platform, sel, win_origin) {
                                        state.trigger_async_full_ocr(platform, &vp_ctx, viewport_rect, true);
                                    }
                                    state.intent = CaptureIntent::Standard;
                                }
                                CaptureIntent::Standard => {
                                    if state.capture_selected_region(platform, sel, win_origin) {
                                        state.start_speculative_ocr(platform, &vp_ctx);
                                    }
                                }
                            }
                        }
                    }
                    DragMode::MovingSelection { .. }
                    | DragMode::Resizing { .. }
                    | DragMode::MovingAnnotation { .. }
                    | DragMode::ResizingAnnotation { .. } => {}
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
                                if let Some(session) = &mut state.session {
                                    session.push_annotation(Annotation::Redaction(
                                        RedactionRegion::new(final_rect, opts),
                                    ));
                                }
                            }
                        } else if state.active_tool == ToolKind::RegionWatermark {
                            if w >= 16 && h >= 16 {
                                if let Some(session) = &mut state.session {
                                    session.push_annotation(Annotation::WatermarkRegion(
                                        RegionWatermark {
                                            rect: phys_rect,
                                            text_override: state.watermark.text_template.clone(),
                                            opacity: state.watermark.opacity.max(0.18),
                                            angle_deg: state.watermark.angle_deg,
                                        },
                                    ));
                                }
                            }
                        } else if let Some(session) = &mut state.session {
                            let scale = session.base_image.scale().max(1.0);
                            let sw = state.stroke_width * scale;
                            match state.active_tool {
                                ToolKind::Rect => session.push_annotation(Annotation::Rect {
                                    rect: phys_rect,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                    filled: false,
                                }),
                                ToolKind::Ellipse => session.push_annotation(Annotation::Ellipse {
                                    rect: phys_rect,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                    filled: false,
                                }),
                                ToolKind::Line => session.push_annotation(Annotation::Line {
                                    start: start_img,
                                    end: end_img,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                }),
                                ToolKind::Arrow => session.push_annotation(Annotation::Arrow {
                                    start: start_img,
                                    end: end_img,
                                    color: state.stroke_color,
                                    stroke_width: sw,
                                }),
                                ToolKind::Freehand => {
                                    let pts = std::mem::take(&mut state.freehand_pts);
                                    if !pts.is_empty() {
                                        session.push_annotation(Annotation::Freehand {
                                            points: pts,
                                            color: state.stroke_color,
                                            stroke_width: sw,
                                        });
                                    }
                                }
                                ToolKind::Highlighter => {
                                    let pts = std::mem::take(&mut state.freehand_pts);
                                    if !pts.is_empty() {
                                        let mut hc = state.stroke_color;
                                        hc[3] = 110; // crisp translucent highlighter
                                        session.push_annotation(Annotation::Highlighter {
                                            points: pts,
                                            color: hc,
                                            stroke_width: (sw * 4.5).max(18.0 * scale),
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                        state.live_drag_end = None;
                    }
                    DragMode::None => {}
                }
                state.drag_mode = DragMode::None;
            } else if interact_resp.clicked() {
                if let Some(pos) = interact_resp.interact_pointer_pos() {
                    if state.session.is_none() {
                        if let Some(target) = state.hovered_target.clone() {
                            let sel = target.rect;
                            state.selection = Some(sel);
                            let disp_x = (win_origin.x - state.display.logical_x) + sel.left();
                            let disp_y = (win_origin.y - state.display.logical_y) + sel.top();
                            match state.intent {
                                CaptureIntent::ScrollCapture => {
                                    outcome = OverlayOutcome::StartScroll {
                                        display_id: state.display.id,
                                        logical_x: disp_x,
                                        logical_y: disp_y,
                                        logical_w: sel.width(),
                                        logical_h: sel.height(),
                                        auto_scroll: false,
                                    };
                                    return;
                                }
                                CaptureIntent::Record(fmt) => {
                                    state.record_setup.format = fmt;
                                    state.record_format_choice = fmt;
                                    state.record_setup_mode = true;
                                    state.record_setup_menu = RecordSetupMenu::None;
                                    if !state.devices_loaded {
                                        state.available_mics = platform.microphones();
                                        state.available_cameras = platform.cameras();
                                        state.devices_loaded = true;
                                    }
                                }
                                CaptureIntent::QuickOcr => {
                                    if state.capture_selected_region(platform, sel, win_origin) {
                                        state.trigger_async_full_ocr(platform, &vp_ctx, viewport_rect, true);
                                    }
                                    state.intent = CaptureIntent::Standard;
                                }
                                CaptureIntent::Standard => {
                                    if state.capture_selected_region(platform, sel, win_origin) {
                                        state.start_speculative_ocr(platform, &vp_ctx);
                                    }
                                }
                            }
                        }
                    } else if let Some(img_rect) = pre_img_rect {
                        if img_rect.contains(pos) {
                            let img_pt = state.ui_to_img(pos, img_rect);
                            match state.active_tool {
                                ToolKind::StepTag => {
                                    if let Some(session) = &mut state.session {
                                        let n = session.next_step_number();
                                        let scale = session.base_image.scale().max(1.0);
                                        session.push_annotation(Annotation::StepTag {
                                            cx: img_pt.0,
                                            cy: img_pt.1,
                                            number: n,
                                            bg_color: state.stroke_color,
                                            text_color: [255, 255, 255, 255],
                                            radius: 13.0 * scale,
                                        });
                                    }
                                }
                                ToolKind::Text => {
                                    state.pending_text_pos = Some(img_pt);
                                    state.pending_text.clear();
                                }
                                ToolKind::Select => {
                                    let tol = state
                                        .session
                                        .as_ref()
                                        .map(|s| 10.0 * s.base_image.scale().max(1.0))
                                        .unwrap_or(14.0);
                                    state.selected_annotation = state
                                        .session
                                        .as_ref()
                                        .and_then(|s| s.hit_test_annotation(img_pt.0, img_pt.1, tol));
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }

        // 4. Upload captured region & new redaction patch textures AFTER input processing
        if let Some(session) = &state.session {
            if state.texture.is_none() {
                let base = &session.base_image;
                let color_img = ColorImage::from_rgba_unmultiplied(
                    [base.width as usize, base.height as usize],
                    &base.pixels,
                );
                state.texture = Some(vp_ctx.load_texture(
                    "nullshot_region_base_tex",
                    color_img,
                    TextureOptions::LINEAR,
                ));
            }
            for ann in &session.annotations {
                if let Annotation::Redaction(region) = ann {
                    if !state.redaction_patches.contains_key(&region.nonce) {
                        if let Some((patch_rect, patch_img)) =
                            render_redaction_patch(&session.base_image, region, false)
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
        }

        // Keep session.watermark always synced & update live GPU visible-watermark preview texture ONLY when changed
        if let Some(session) = &mut state.session {
            session.watermark = state.watermark.clone();
            let region_wms: Vec<RegionWatermark> = session
                .annotations
                .iter()
                .filter_map(|ann| match ann {
                    Annotation::WatermarkRegion(rw) => Some(rw.clone()),
                    _ => None,
                })
                .collect();
            let needs_preview = state.watermark.visible_enabled || !region_wms.is_empty();
            if needs_preview {
                let mut h = DefaultHasher::new();
                if let Ok(js) = serde_json::to_string(&state.watermark) {
                    js.hash(&mut h);
                }
                if let Ok(rjs) = serde_json::to_string(&region_wms) {
                    rjs.hash(&mut h);
                }
                session.base_image.width.hash(&mut h);
                session.base_image.height.hash(&mut h);
                session.watermark_ctx.trace_id.hash(&mut h);
                let cur_hash = h.finish();
                if cur_hash != state.wm_preview_hash || state.wm_preview_tex.is_none() {
                    let mut ctx_wm = session.watermark_ctx.clone();
                    ctx_wm.image_width = session.base_image.width;
                    ctx_wm.image_height = session.base_image.height;
                    ctx_wm.scale_factor = session.base_image.scale();
                    // Render live WYSIWYG watermark preview over base image (no blind DCT during interactive drag!)
                    let preview_img = apply_visible_watermark(
                        &session.base_image,
                        &state.watermark,
                        &ctx_wm,
                        &region_wms,
                    );
                    let color_img = ColorImage::from_rgba_unmultiplied(
                        [preview_img.width as usize, preview_img.height as usize],
                        &preview_img.pixels,
                    );
                    let tex = vp_ctx.load_texture(
                        "nullshot_wm_live_preview",
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    state.wm_preview_tex = Some((tex, preview_img.width, preview_img.height));
                    state.wm_preview_hash = cur_hash;
                }
            } else {
                state.wm_preview_tex = None;
                state.wm_preview_hash = 0;
            }
        }

        // 5. Paint EVERYTHING in one synchronized pass from finalized `img_rect_opt` and `state.selection`
        if state.is_standalone_image {
            ui.painter()
                .rect_filled(viewport_rect, 0.0, Color32::from_rgba_unmultiplied(14, 16, 22, 232));
        } else {
            ui.painter()
                .rect_filled(viewport_rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 1));
        }

        let img_rect_opt = state.active_image_rect(viewport_rect);
        if let (Some(img_rect), Some(sel), Some(tex), Some(session)) =
            (img_rect_opt, state.selection, &state.texture, &state.session)
        {
            if let Some((wm_tex, wm_w, wm_h)) = &state.wm_preview_tex {
                // WYSIWYG live watermark preview (if FooterFrame extends height, show bottom EXIF bar cleanly below sel!)
                let base_h = session.base_image.height.max(1) as f32;
                let extra_ratio = (*wm_h as f32 / base_h).max(1.0);
                let extra_ui_h = img_rect.height() * (extra_ratio - 1.0);
                let draw_rect = Rect::from_min_size(
                    img_rect.min,
                    Vec2::new(img_rect.width(), img_rect.height() + extra_ui_h),
                );
                let clip_rect = Rect::from_min_max(
                    sel.min,
                    Pos2::new(sel.max.x, (sel.max.y + extra_ui_h).min(viewport_rect.bottom())),
                );
                let _ = wm_w;
                ui.painter().with_clip_rect(clip_rect).image(
                    wm_tex.id(),
                    draw_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            } else {
                let clipped_painter = ui.painter().with_clip_rect(sel);
                clipped_painter.image(
                    tex.id(),
                    img_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            let clipped_painter = ui.painter().with_clip_rect(sel);
            for ann in &session.annotations {
                if let Annotation::Redaction(region) = ann {
                    if let Some((patch_rect, ptex)) = state.redaction_patches.get(&region.nonce) {
                        let p0 = state.img_to_ui(patch_rect.x as f32, patch_rect.y as f32, img_rect);
                        let p1 = state.img_to_ui(patch_rect.right() as f32, patch_rect.bottom() as f32, img_rect);
                        clipped_painter.image(
                            ptex.id(),
                            Rect::from_two_pos(p0, p1),
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                    }
                }
            }
        }

        // Soft translucent scrim ONLY outside the active/hovered region (live desktop shines through inside!)
        let active_box = state
            .selection
            .or_else(|| state.hovered_target.as_ref().map(|t| t.rect));
        let scrim = if state.session.is_some() {
            Color32::from_rgba_unmultiplied(8, 10, 15, 112)
        } else {
            Color32::from_rgba_unmultiplied(8, 10, 15, 72)
        };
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
                Stroke::new(1.6, overlay_palette::APPLE_BLUE),
                StrokeKind::Outside,
            );

            // Clean white-centered blue-ring selection handles once captured OR in Pre-Record Setup mode
            if state.session.is_some() || state.record_setup_mode {
                for (_, hpos) in handle_positions(sel) {
                    ui.painter().circle_filled(hpos, 4.3, Color32::WHITE);
                    ui.painter().circle_stroke(hpos, 4.3, Stroke::new(1.8, overlay_palette::APPLE_BLUE));
                }
            }

            // Sleek frosted dimension (+ snapped app name) pill above selection
            let scale = state.display.scale_factor.max(1.0);
            let (pw, ph) = if let Some(img_rect) = img_rect_opt {
                let c = state.current_crop_physical(img_rect);
                (c.width, c.height)
            } else {
                ((sel.width() * scale).round() as u32, (sel.height() * scale).round() as u32)
            };
            let dim_label = if state.session.is_none() {
                if let Some(t) = &state.hovered_target {
                    if !t.label.is_empty() && state.selection.is_none() {
                        format!("{} · {} × {}", t.label, pw, ph)
                    } else {
                        format!("{pw} × {ph}")
                    }
                } else {
                    format!("{pw} × {ph}")
                }
            } else {
                format!("{pw} × {ph}")
            };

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

        // Crosshair guides during Live Transparent Selection
        if state.session.is_none() {
            if let Some(pos) = pointer_pos {
                let guide_stroke = Stroke::new(0.75, Color32::from_rgba_unmultiplied(255, 255, 255, 110));
                ui.painter().line_segment(
                    [Pos2::new(viewport_rect.left(), pos.y), Pos2::new(viewport_rect.right(), pos.y)],
                    guide_stroke,
                );
                ui.painter().line_segment(
                    [Pos2::new(pos.x, viewport_rect.top()), Pos2::new(pos.x, viewport_rect.bottom())],
                    guide_stroke,
                );
            }
        }

        // Committed vector annotations inside captured region (clipped to active crop)
        if let (Some(img_rect), Some(sel), Some(session)) = (img_rect_opt, state.selection, &state.session) {
            let clipped_painter = ui.painter().with_clip_rect(sel);
            for ann in &session.annotations {
                paint_vector_annotation(&clipped_painter, ann, state, img_rect);
            }
        }

        // Live in-progress drawing / redaction drag preview
        if let (DragMode::Drawing { start_img }, Some(img_rect)) = (state.drag_mode, img_rect_opt) {
            if let Some(end_img) = state.live_drag_end {
                let p0 = state.img_to_ui(start_img.0, start_img.1, img_rect);
                let p1 = state.img_to_ui(end_img.0, end_img.1, img_rect);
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
                } else if state.active_tool == ToolKind::RegionWatermark {
                    ui.painter().rect_filled(
                        live_r,
                        2.0,
                        Color32::from_rgba_unmultiplied(124, 58, 237, 45),
                    );
                    ui.painter().rect_stroke(
                        live_r,
                        2.0,
                        Stroke::new(1.5, Color32::from_rgb(139, 92, 246)),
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
                                .map(|(x, y)| state.img_to_ui(*x, *y, img_rect))
                                .collect();
                            if pts.len() >= 2 {
                                ui.painter().add(egui::Shape::line(pts, Stroke::new(state.stroke_width, c)));
                            }
                        }
                        ToolKind::Highlighter => {
                            let pts: Vec<Pos2> = state
                                .freehand_pts
                                .iter()
                                .map(|(x, y)| state.img_to_ui(*x, *y, img_rect))
                                .collect();
                            if pts.len() >= 2 {
                                let hc = Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 105);
                                ui.painter().add(egui::Shape::line(pts, Stroke::new((state.stroke_width * 4.5).max(16.0), hc)));
                            }
                        }
                        _ => {}
                    }
                }
            }
        }

        // Top-center Quick Mode Switcher Pill during Live Selection (hidden once Pre-Record Setup Card is open)
        if state.session.is_none() && !state.record_setup_mode && !state.is_standalone_image {
            let mode_w = 340.0;
            let mode_pos = Pos2::new((viewport_rect.center().x - mode_w * 0.5).max(12.0), 44.0);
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
                                    t("截图", "Capture"),
                                    state.intent == CaptureIntent::Standard,
                                    None,
                                    &p,
                                    t("单击吸附窗口或拖拽框选区域截图", "Click to snap a window or drag to select region"),
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::Standard;
                                }
                                if tool_labeled_button(
                                    ui,
                                    IconKind::ScrollCapture,
                                    t("滚动截图", "Scroll"),
                                    state.intent == CaptureIntent::ScrollCapture,
                                    None,
                                    &p,
                                    t("框选区域后直接开始实时滚动长图拼接", "Select a region to start scrolling capture"),
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::ScrollCapture;
                                }
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Record,
                                    t("录屏", "Record"),
                                    matches!(state.intent, CaptureIntent::Record(_)),
                                    Some(overlay_palette::APPLE_RED),
                                    &p,
                                    t("框选区域后直接开始硬件加速录屏", "Select a region to start screen recording"),
                                )
                                .clicked()
                                {
                                    state.intent = CaptureIntent::Record(state.record_format_choice);
                                }
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Ocr,
                                    t("提取文本", "OCR"),
                                    state.intent == CaptureIntent::QuickOcr,
                                    None,
                                    &p,
                                    t("框选区域后立即离线 OCR 并复制", "Select a region to extract & copy text offline"),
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
        if let (Some(text_pt), Some(img_rect)) = (state.pending_text_pos, img_rect_opt) {
            let ui_pt = state.img_to_ui(text_pt.0, text_pt.1, img_rect);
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
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 50),
                        })
                        .inner_margin(8.0)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let resp = ui.add(
                                    egui::TextEdit::singleline(&mut state.pending_text)
                                        .hint_text(t("输入标注文字，回车确认", "Type annotation text, press Enter"))
                                        .desired_width(190.0),
                                );
                                resp.request_focus();
                                if ui.button(t("确认", "Done")).clicked()
                                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    let txt = state.pending_text.trim().to_string();
                                    if !txt.is_empty() {
                                        if let Some(session) = &mut state.session {
                                            let scale = session.base_image.scale().max(1.0);
                                            session.push_annotation(Annotation::Text {
                                                x: text_pt.0,
                                                y: text_pt.1,
                                                content: txt,
                                                color: state.stroke_color,
                                                font_size: 18.0 * scale,
                                            });
                                        }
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

        // ── Pre-Record Setup Card (matches native screenshot/recording UX: Start button, MP4/GIF, Speaker/Mic/Camera/Mouse!) ──
        if state.record_setup_mode {
            if let Some(sel) = state.selection {
                let card_w = 326.0;
                let card_h = 164.0;
                let fits_inside = sel.width() >= card_w + 18.0 && sel.height() >= card_h + 18.0;
                let card_pos = if fits_inside {
                    Pos2::new(
                        sel.center().x - card_w * 0.5,
                        sel.center().y - card_h * 0.5,
                    )
                } else {
                    let cx = (sel.center().x - card_w * 0.5)
                        .clamp(16.0, (viewport_rect.right() - card_w - 16.0).max(16.0));
                    let below = sel.bottom() + 14.0;
                    let cy = if below + card_h + 16.0 <= viewport_rect.bottom() {
                        below
                    } else if sel.top() - card_h - 14.0 >= 46.0 {
                        sel.top() - card_h - 14.0
                    } else {
                        (viewport_rect.center().y - card_h * 0.5).max(46.0)
                    };
                    Pos2::new(cx, cy)
                };

                egui::Area::new(egui::Id::unique("nullshot_prerecord_card"))
                    .fixed_pos(card_pos)
                    .order(egui::Order::Foreground)
                    .show(&vp_ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.pill_bg)
                            .corner_radius(CornerRadius::same(13))
                            .stroke(Stroke::new(0.8, p.pill_border))
                            .shadow(Shadow {
                                offset: [0, 10],
                                blur: 32,
                                spread: 0,
                                color: Color32::from_rgba_unmultiplied(0, 0, 0, 56),
                            })
                            .inner_margin(egui::Margin::symmetric(16, 14))
                            .show(ui, |ui| {
                                ui.set_width(card_w - 32.0);

                                // 1. Prominent Full-Width "开始录制" Primary Button
                                let start_btn = egui::Button::new(
                                    egui::RichText::new(t("开始录制", "Start Recording"))
                                        .size(14.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(16, 68, 214))
                                .corner_radius(CornerRadius::same(8))
                                .min_size(Vec2::new(card_w - 32.0, 38.0));
                                if ui
                                    .add(start_btn)
                                    .on_hover_text(t("开始录制当前选区 (Enter)", "Start recording selected area (Enter)"))
                                    .clicked()
                                {
                                    let disp_x = (win_origin.x - state.display.logical_x) + sel.left();
                                    let disp_y = (win_origin.y - state.display.logical_y) + sel.top();
                                    outcome = OverlayOutcome::StartRecord {
                                        display_id: state.display.id,
                                        logical_x: disp_x,
                                        logical_y: disp_y,
                                        logical_w: sel.width(),
                                        logical_h: sel.height(),
                                        settings: state.record_setup.clone(),
                                        live_redactions: state.collect_live_redactions(),
                                        watermark_override: if state.watermark.visible_enabled {
                                            Some(state.watermark.clone())
                                        } else {
                                            None
                                        },
                                    };
                                }

                                ui.add_space(12.0);

                                // 2. Format Radio Row: 选择格式   ● MP4   ○ GIF
                                ui.horizontal(|ui| {
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(t("选择格式", "Format"))
                                            .size(12.5)
                                            .color(p.text_secondary),
                                    );
                                    ui.add_space(14.0);
                                    for (label, fmt) in [
                                        ("MP4", RecordingFormat::Mp4),
                                        ("GIF", RecordingFormat::Gif),
                                    ] {
                                        let selected = state.record_setup.format == fmt;
                                        let (r, resp) = ui.allocate_exact_size(Vec2::new(66.0, 22.0), Sense::click());
                                        let c = Pos2::new(r.left() + 8.0, r.center().y);
                                        if selected {
                                            ui.painter().circle_filled(c, 7.2, Color32::from_rgb(16, 68, 214));
                                            ui.painter().circle_filled(c, 2.8, Color32::WHITE);
                                        } else {
                                            ui.painter().circle_stroke(c, 6.8, Stroke::new(1.3, p.text_muted));
                                        }
                                        ui.painter().text(
                                            Pos2::new(r.left() + 21.0, r.center().y),
                                            egui::Align2::LEFT_CENTER,
                                            label,
                                            FontId::proportional(12.5),
                                            if selected { p.text_primary } else { p.text_secondary },
                                        );
                                        if resp.clicked() {
                                            state.record_setup.format = fmt;
                                            state.record_format_choice = fmt;
                                        }
                                    }
                                });

                                ui.add_space(11.0);
                                let sep_y = ui.cursor().min.y;
                                ui.painter().line_segment(
                                    [Pos2::new(ui.min_rect().left(), sep_y), Pos2::new(ui.min_rect().right(), sep_y)],
                                    Stroke::new(0.6, p.border),
                                );
                                ui.add_space(10.0);

                                // 3. Bottom 4 Media & Mouse Controls: 扬声器 / 麦克风⌄ / 摄像头⌄ / 鼠标设置⌄
                                let is_mp4 = state.record_setup.format == RecordingFormat::Mp4;
                                let col_w = (card_w - 32.0) / 4.0;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;

                                    // Control 1: 扬声器 (System Audio)
                                    let spk_on = is_mp4 && state.record_setup.capture_system_audio;
                                    let (spk_r, spk_resp) = ui.allocate_exact_size(Vec2::new(col_w, 46.0), Sense::click());
                                    draw_record_toggle_tile(
                                        ui.painter(),
                                        spk_r,
                                        IconKind::Speaker,
                                        t("扬声器", "Audio"),
                                        spk_on,
                                        false,
                                        spk_resp.hovered(),
                                        &p,
                                    );
                                    if spk_resp
                                        .on_hover_text(if is_mp4 {
                                            t("开关系统音频录制（扬声器）", "Toggle system audio recording")
                                        } else {
                                            t("GIF 格式不支持音频，请切换到 MP4", "GIF does not support audio; switch to MP4")
                                        })
                                        .clicked()
                                        && is_mp4
                                    {
                                        state.record_setup.capture_system_audio =
                                            !state.record_setup.capture_system_audio;
                                    }

                                    // Control 2: 麦克风 ⌄
                                    let mic_on = is_mp4 && state.record_setup.capture_microphone;
                                    let (mic_r, mic_resp) = ui.allocate_exact_size(Vec2::new(col_w, 46.0), Sense::click());
                                    draw_record_toggle_tile(
                                        ui.painter(),
                                        mic_r,
                                        IconKind::Mic,
                                        t("麦克风", "Mic"),
                                        mic_on,
                                        true,
                                        mic_resp.hovered() || state.record_setup_menu == RecordSetupMenu::Microphone,
                                        &p,
                                    );
                                    let mic_resp = mic_resp.on_hover_text(t(
                                        "左键开关麦克风；点击右侧下拉箭头选择设备",
                                        "Click to toggle mic; click chevron to choose device",
                                    ));
                                    if mic_resp.clicked() && is_mp4 {
                                        let clicked_chevron = mic_resp
                                            .interact_pointer_pos()
                                            .is_some_and(|pt| pt.x > mic_r.center().x + 10.0);
                                        if clicked_chevron {
                                            state.record_setup_menu =
                                                if state.record_setup_menu == RecordSetupMenu::Microphone {
                                                    RecordSetupMenu::None
                                                } else {
                                                    RecordSetupMenu::Microphone
                                                };
                                        } else {
                                            state.record_setup.capture_microphone =
                                                !state.record_setup.capture_microphone;
                                            if state.record_setup.capture_microphone {
                                                platform.request_microphone_permission();
                                            }
                                        }
                                    }

                                    // Control 3: 摄像头 ⌄
                                    let cam_on = is_mp4 && state.record_setup.capture_camera;
                                    let (cam_r, cam_resp) = ui.allocate_exact_size(Vec2::new(col_w, 46.0), Sense::click());
                                    draw_record_toggle_tile(
                                        ui.painter(),
                                        cam_r,
                                        IconKind::Camera,
                                        t("摄像头", "Camera"),
                                        cam_on,
                                        true,
                                        cam_resp.hovered() || state.record_setup_menu == RecordSetupMenu::Camera,
                                        &p,
                                    );
                                    let cam_resp = cam_resp.on_hover_text(t(
                                        "左键开关圆形摄像头画中画；点击右侧箭头选择摄像头",
                                        "Click to toggle camera PiP; click chevron to choose camera",
                                    ));
                                    if cam_resp.clicked() && is_mp4 {
                                        let clicked_chevron = cam_resp
                                            .interact_pointer_pos()
                                            .is_some_and(|pt| pt.x > cam_r.center().x + 10.0);
                                        if clicked_chevron {
                                            state.record_setup_menu =
                                                if state.record_setup_menu == RecordSetupMenu::Camera {
                                                    RecordSetupMenu::None
                                                } else {
                                                    RecordSetupMenu::Camera
                                                };
                                        } else {
                                            state.record_setup.capture_camera =
                                                !state.record_setup.capture_camera;
                                            if state.record_setup.capture_camera {
                                                platform.request_camera_permission();
                                            }
                                        }
                                    }

                                    // Control 4: 鼠标设置 ⌄
                                    let mouse_on = state.record_setup.show_cursor
                                        || state.record_setup.show_mouse_clicks;
                                    let (ms_r, ms_resp) = ui.allocate_exact_size(Vec2::new(col_w, 46.0), Sense::click());
                                    draw_record_toggle_tile(
                                        ui.painter(),
                                        ms_r,
                                        IconKind::CursorClick,
                                        t("鼠标设置", "Mouse"),
                                        mouse_on,
                                        true,
                                        ms_resp.hovered() || state.record_setup_menu == RecordSetupMenu::Mouse,
                                        &p,
                                    );
                                    if ms_resp
                                        .on_hover_text(t(
                                            "配置录制时是否显示鼠标指针与点击光圈",
                                            "Configure cursor, click ripples, keystrokes & countdown",
                                        ))
                                        .clicked()
                                    {
                                        state.record_setup_menu =
                                            if state.record_setup_menu == RecordSetupMenu::Mouse {
                                                RecordSetupMenu::None
                                            } else {
                                                RecordSetupMenu::Mouse
                                            };
                                    }
                                });
                            });
                    });

                // Dropdown popover for 麦克风 / 摄像头 / 鼠标设置
                if state.record_setup_menu != RecordSetupMenu::None {
                    let pop_w = 232.0;
                    let col_offset = match state.record_setup_menu {
                        RecordSetupMenu::Microphone => 56.0,
                        RecordSetupMenu::Camera => 110.0,
                        RecordSetupMenu::Mouse => card_w - pop_w,
                        RecordSetupMenu::None => 0.0,
                    };
                    let pop_pos = Pos2::new(
                        (card_pos.x + col_offset).clamp(14.0, (viewport_rect.right() - pop_w - 14.0).max(14.0)),
                        (card_pos.y + card_h + 6.0).min(viewport_rect.bottom() - 130.0),
                    );
                    egui::Area::new(egui::Id::unique("nullshot_prerecord_menu"))
                        .fixed_pos(pop_pos)
                        .order(egui::Order::Tooltip)
                        .show(&vp_ctx, |ui| {
                            egui::Frame::new()
                                .fill(p.pill_bg)
                                .corner_radius(CornerRadius::same(10))
                                .stroke(Stroke::new(0.8, p.pill_border))
                                .shadow(Shadow {
                                    offset: [0, 8],
                                    blur: 22,
                                    spread: 0,
                                    color: Color32::from_rgba_unmultiplied(0, 0, 0, 50),
                                })
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_width(pop_w - 20.0);
                                    match state.record_setup_menu {
                                        RecordSetupMenu::Microphone => {
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("启用麦克风", "Enable Microphone")).size(12.0).color(p.text_primary));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if mac_toggle(ui, &mut state.record_setup.capture_microphone, &p).changed()
                                                        && state.record_setup.capture_microphone
                                                    {
                                                        platform.request_microphone_permission();
                                                    }
                                                });
                                            });
                                            ui.separator();
                                            if state.available_mics.is_empty() {
                                                ui.label(egui::RichText::new(t("未检测到麦克风设备", "No microphone detected")).size(11.5).color(p.text_muted));
                                            } else {
                                                for dev in &state.available_mics {
                                                    let selected = state.record_setup.microphone_device_id.as_deref()
                                                        == Some(dev.id.as_str())
                                                        || (state.record_setup.microphone_device_id.is_none() && dev.is_default);
                                                    let label = if selected {
                                                        format!("✓ {}", dev.name)
                                                    } else {
                                                        format!("   {}", dev.name)
                                                    };
                                                    if ui.selectable_label(selected, label).clicked() {
                                                        state.record_setup.microphone_device_id = Some(dev.id.clone());
                                                        state.record_setup.capture_microphone = true;
                                                        platform.request_microphone_permission();
                                                        state.record_setup_menu = RecordSetupMenu::None;
                                                    }
                                                }
                                            }
                                        }
                                        RecordSetupMenu::Camera => {
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("启用圆形画中画摄像头", "Enable Camera PiP")).size(12.0).color(p.text_primary));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    if mac_toggle(ui, &mut state.record_setup.capture_camera, &p).changed()
                                                        && state.record_setup.capture_camera
                                                    {
                                                        platform.request_camera_permission();
                                                    }
                                                });
                                            });
                                            ui.separator();
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("大小", "Size")).size(11.5).color(p.text_secondary));
                                                for (lbl, val) in [(t("小", "S"), 0.17f32), (t("中", "M"), 0.24f32), (t("大", "L"), 0.35f32)] {
                                                    let on = (state.record_setup.camera_pip_scale - val).abs() < 0.03;
                                                    let b = egui::Button::new(
                                                        egui::RichText::new(lbl)
                                                            .size(11.0)
                                                            .color(if on { Color32::WHITE } else { p.text_primary }),
                                                    )
                                                    .fill(if on { p.accent } else { p.track_bg })
                                                    .corner_radius(CornerRadius::same(5));
                                                    if ui.add(b).clicked() {
                                                        state.record_setup.camera_pip_scale = val;
                                                    }
                                                }
                                            });
                                            ui.add_space(3.0);
                                            ui.horizontal(|ui| {
                                                let mut pct = (state.record_setup.camera_pip_scale * 100.0).round() as i32;
                                                mac_slider(ui, &mut pct, 14, 48, "%", &p);
                                                state.record_setup.camera_pip_scale = pct as f32 / 100.0;
                                            });
                                            ui.label(
                                                egui::RichText::new(t(
                                                    "录制中也可在圆圈上滚轮缩放 / 拖动位置",
                                                    "Scroll to resize or drag the bubble while recording",
                                                ))
                                                .size(10.0)
                                                .color(p.text_muted),
                                            );
                                            ui.separator();
                                            if state.available_cameras.is_empty() {
                                                ui.label(egui::RichText::new(t("未检测到摄像头设备", "No camera detected")).size(11.5).color(p.text_muted));
                                            } else {
                                                for dev in &state.available_cameras {
                                                    let selected = state.record_setup.camera_device_id.as_deref()
                                                        == Some(dev.id.as_str())
                                                        || (state.record_setup.camera_device_id.is_none() && dev.is_default);
                                                    let label = if selected {
                                                        format!("✓ {}", dev.name)
                                                    } else {
                                                        format!("   {}", dev.name)
                                                    };
                                                    if ui.selectable_label(selected, label).clicked() {
                                                        state.record_setup.camera_device_id = Some(dev.id.clone());
                                                        state.record_setup.capture_camera = true;
                                                        platform.request_camera_permission();
                                                        state.record_setup_menu = RecordSetupMenu::None;
                                                    }
                                                }
                                            }
                                        }
                                        RecordSetupMenu::Mouse => {
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("显示鼠标指针", "Show Cursor")).size(12.0).color(p.text_primary));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    mac_toggle(ui, &mut state.record_setup.show_cursor, &p);
                                                });
                                            });
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("显示点击光圈动画", "Show Click Ripples")).size(12.0).color(p.text_primary));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    mac_toggle(ui, &mut state.record_setup.show_mouse_clicks, &p);
                                                });
                                            });
                                            ui.add_space(6.0);
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("显示按键提示 (HUD)", "Show Keystrokes (HUD)")).size(12.0).color(p.text_primary));
                                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                    mac_toggle(ui, &mut state.record_setup.show_keystrokes, &p);
                                                });
                                            });
                                            ui.separator();
                                            ui.horizontal(|ui| {
                                                ui.label(egui::RichText::new(t("录前倒计时", "Countdown")).size(11.5).color(p.text_secondary));
                                                for (lbl, secs) in [(t("无", "Off"), 0u8), ("3s", 3), ("5s", 5)] {
                                                    let on = state.record_setup.countdown_secs == secs;
                                                    let b = egui::Button::new(
                                                        egui::RichText::new(lbl)
                                                            .size(11.0)
                                                            .color(if on { Color32::WHITE } else { p.text_primary }),
                                                    )
                                                    .fill(if on { p.accent } else { p.track_bg })
                                                    .corner_radius(CornerRadius::same(5));
                                                    if ui.add(b).clicked() {
                                                        state.record_setup.countdown_secs = secs;
                                                    }
                                                }
                                            });
                                        }
                                        RecordSetupMenu::None => {}
                                    }
                                });
                        });
                }
            }
        }

        // ── Adaptive Frosted Pill Toolbar (shown once region is captured, hidden during Pre-Record Setup) ────
        if let (Some(sel), Some(_)) = (state.selection, &state.session) {
            if !state.record_setup_mode {
            let toolbar_w = 890.0;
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

            let can_undo = state.session.as_ref().is_some_and(|s| s.can_undo());
            let can_redo = state.session.as_ref().is_some_and(|s| s.can_redo());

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
                                let _ = grip_resp.on_hover_text(t("拖拽移动工具栏", "Drag to move toolbar"));

                                // Group 1: Annotations
                                for (icon, tool, tip) in [
                                    (IconKind::Rect, ToolKind::Rect, t("矩形框", "Rectangle")),
                                    (IconKind::Ellipse, ToolKind::Ellipse, t("圆形 / 椭圆", "Ellipse")),
                                    (IconKind::Line, ToolKind::Line, t("直线", "Line")),
                                    (IconKind::Arrow, ToolKind::Arrow, t("箭头", "Arrow")),
                                    (IconKind::Brush, ToolKind::Freehand, t("画笔", "Pen")),
                                    (IconKind::Highlighter, ToolKind::Highlighter, t("荧光笔（半透明高亮）", "Highlighter")),
                                    (IconKind::Text, ToolKind::Text, t("文字标注", "Text")),
                                    (IconKind::StepTag, ToolKind::StepTag, t("序号标签", "Step Number")),
                                ] {
                                    if tool_icon_button(ui, icon, state.active_tool == tool, true, &p, tip).clicked() {
                                        state.active_tool = if state.active_tool == tool {
                                            ToolKind::Select
                                        } else {
                                            if tool == ToolKind::Highlighter && state.stroke_color == [239, 68, 68, 255] {
                                                state.stroke_color = [250, 204, 21, 255];
                                            }
                                            tool
                                        };
                                        state.selected_annotation = None;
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
                                    t("防 AI 伪马赛克（零互信息随机色块）", "Anti-AI Fake Mosaic (zero mutual information)"),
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
                                    t("防 AI 无痕擦除（外围背景色重构）", "Anti-AI Smart Erase (edge background fill)"),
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
                                    t("防 AI 硬遮盖 / 语义斜纹", "Anti-AI Solid / Hatched Mask"),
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
                                    t(
                                        "一键极速扫描敏感信息并自动防 AI 打码 (Key/手机/邮箱/IP)",
                                        "One-Click Auto-Redact Sensitive Info (Keys, Phones, Emails, IPs)",
                                    ),
                                )
                                .clicked()
                                {
                                    state.trigger_async_auto_redact(platform, &vp_ctx);
                                }
                                let wm_active = state.show_watermark_panel
                                    || state.watermark.visible_enabled
                                    || state.watermark.blind_enabled
                                    || state.active_tool == ToolKind::RegionWatermark;
                                if tool_icon_button(
                                    ui,
                                    IconKind::Watermark,
                                    wm_active,
                                    true,
                                    &p,
                                    t(
                                        "抗 AI 明暗双水印 / 局部盖印 / EXIF 底栏 / 隐形溯源",
                                        "Anti-AI Visible & Invisible Watermark",
                                    ),
                                )
                                .clicked()
                                {
                                    state.show_watermark_panel = !state.show_watermark_panel;
                                    if state.show_watermark_panel {
                                        state.show_beautify_panel = false;
                                    }
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::Beautify,
                                    state.show_beautify_panel || state.beautify.enabled,
                                    true,
                                    &p,
                                    t(
                                        "一键美化外壳（渐变背景 + 圆角 + 柔和阴影）",
                                        "Beautify Frame (Gradient Backdrop + Rounded Corners + Shadow)",
                                    ),
                                )
                                .clicked()
                                {
                                    state.show_beautify_panel = !state.show_beautify_panel;
                                    if state.show_beautify_panel {
                                        state.show_watermark_panel = false;
                                        state.beautify.enabled = true;
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Pin, false, true, &p, t("贴图到屏幕置顶 (Pin)", "Pin on Screen")).clicked() {
                                    if let Some(img_rect) = img_rect_opt {
                                        let crop = state.current_crop_physical(img_rect);
                                        if let Some(session) = &mut state.session {
                                            session.set_crop(crop);
                                            let flat = session.render_flattened(true);
                                            outcome = OverlayOutcome::PinImage {
                                                image: flat,
                                                pos: Pos2::new(
                                                    state.display.logical_x + sel.left(),
                                                    state.display.logical_y + sel.top(),
                                                ),
                                            };
                                        }
                                    }
                                }
                                if tool_icon_button(ui, IconKind::QrCode, false, true, &p, t("二维码 / 条码识别", "Scan QR / Barcode")).clicked() {
                                    if let Some(session) = &state.session {
                                        match platform.detect_barcodes(&session.base_image) {
                                            Ok(codes) if !codes.is_empty() => {
                                                let joined = codes
                                                    .iter()
                                                    .map(|c| c.payload.as_str())
                                                    .collect::<Vec<_>>()
                                                    .join("\n");
                                                let _ = platform.copy_text_to_clipboard(&joined);
                                                state.barcode_summary = Some(joined);
                                                state.toast = Some(
                                                    t("已识别二维码并复制到剪贴板", "QR code decoded & copied to clipboard").into(),
                                                );
                                            }
                                            _ => {
                                                state.toast = Some(
                                                    t("选区内未检测到二维码", "No QR / barcode found in selection").into(),
                                                );
                                            }
                                        }
                                    }
                                }

                                toolbar_divider(ui, &p);

                                // Group 3: Prominent 滚动 / 录屏 / 提取文本 right inside the toolbar
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Ocr,
                                    t("提取文本", "OCR"),
                                    state.show_ocr_panel,
                                    None,
                                    &p,
                                    t("离线 OCR 文本提取 (Apple Vision)", "Offline OCR Text Extraction (Apple Vision)"),
                                )
                                .clicked()
                                {
                                    if state.show_ocr_panel {
                                        state.show_ocr_panel = false;
                                    } else {
                                        state.trigger_async_full_ocr(platform, &vp_ctx, viewport_rect, false);
                                    }
                                }
                                if !state.is_standalone_image {
                                    if tool_labeled_button(
                                        ui,
                                        IconKind::ScrollCapture,
                                        t("滚动", "Scroll"),
                                        false,
                                        None,
                                        &p,
                                        t("从当前选区开始实时滚动长截图", "Start scrolling capture from selection"),
                                    )
                                    .clicked()
                                    {
                                        let disp_x = (win_origin.x - state.display.logical_x) + sel.left();
                                        let disp_y = (win_origin.y - state.display.logical_y) + sel.top();
                                        outcome = OverlayOutcome::StartScroll {
                                            display_id: state.display.id,
                                            logical_x: disp_x,
                                            logical_y: disp_y,
                                            logical_w: sel.width(),
                                            logical_h: sel.height(),
                                            auto_scroll: false,
                                        };
                                    }
                                    if tool_labeled_button(
                                        ui,
                                        IconKind::Record,
                                        t("录屏", "Record"),
                                        false,
                                        Some(overlay_palette::APPLE_RED),
                                        &p,
                                        t(
                                            "进入录屏准备面板（可配置 MP4/GIF、扬声器、麦克风、摄像头与鼠标）",
                                            "Open recording setup (MP4/GIF, Audio, Mic, Camera, Mouse)",
                                        ),
                                    )
                                    .clicked()
                                    {
                                        state.record_setup_mode = true;
                                        state.record_setup_menu = RecordSetupMenu::None;
                                        state.show_watermark_panel = false;
                                        state.show_ocr_panel = false;
                                        if !state.devices_loaded {
                                            state.available_mics = platform.microphones();
                                            state.available_cameras = platform.cameras();
                                            state.devices_loaded = true;
                                        }
                                    }
                                }

                                toolbar_divider(ui, &p);

                                // Group 4: Undo, Redo, Save, Cancel, Confirm
                                if tool_icon_button(ui, IconKind::Undo, false, can_undo, &p, t("撤销 (⌘Z)", "Undo (⌘Z)")).clicked() {
                                    if let Some(session) = &mut state.session {
                                        session.undo();
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Redo, false, can_redo, &p, t("重做 (⌘⇧Z)", "Redo (⌘⇧Z)")).clicked() {
                                    if let Some(session) = &mut state.session {
                                        session.redo();
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Save, false, true, &p, t("保存无痕净图", "Save Clean Image")).clicked() {
                                    if let Some(img_rect) = img_rect_opt {
                                        let crop = state.current_crop_physical(img_rect);
                                        if let Some(session) = &mut state.session {
                                            session.set_crop(crop);
                                            let flat = session.render_flattened(true);
                                            let (ext, bytes_res) = match state.export_format {
                                                ImageExportFormat::Png => {
                                                    ("png", core_engine::export_clean_png(&flat))
                                                }
                                                ImageExportFormat::Jpeg => (
                                                    "jpg",
                                                    core_engine::export_clean_jpeg(
                                                        &flat,
                                                        state.jpeg_quality,
                                                    ),
                                                ),
                                            };
                                            if let Ok(bytes) = bytes_res {
                                                let default_name =
                                                    expand_filename(&state.filename_template, ext);
                                                let _ = std::fs::create_dir_all(&state.save_dir);
                                                let save_path = state.save_dir.join(&default_name);
                                                if std::fs::write(&save_path, bytes).is_ok() {
                                                    outcome = OverlayOutcome::SavedToFile {
                                                        path: save_path.display().to_string(),
                                                        image: flat,
                                                    };
                                                }
                                            }
                                        }
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Cancel, false, true, &p, t("取消 (Esc)", "Cancel (Esc)")).clicked() {
                                    outcome = OverlayOutcome::Cancelled;
                                }
                                if tool_icon_button(ui, IconKind::Confirm, false, true, &p, t("复制无痕净图 (Enter)", "Copy Clean Image (Enter)")).clicked() {
                                    if let Some(img_rect) = img_rect_opt {
                                        let crop = state.current_crop_physical(img_rect);
                                        if let Some(session) = &mut state.session {
                                            session.set_crop(crop);
                                            let flat = session.render_flattened(true);
                                            if let Ok(png) = core_engine::export_clean_png(&flat) {
                                                if platform.copy_image_to_clipboard(&png).is_ok() {
                                                    outcome = OverlayOutcome::CopiedToClipboard {
                                                        message: format!(
                                                            "{} ({}×{} px)",
                                                            t("已复制无痕净图", "Copied clean PNG"),
                                                            flat.width, flat.height
                                                        ),
                                                        image: flat,
                                                    };
                                                }
                                            }
                                        }
                                    }
                                }
                            });
                        });

                    // Matching Adaptive Frosted Sub-Pill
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
                                        (t("伪马赛克", "Fake Mosaic"), ToolKind::FakeMosaic, RedactionMode::FakeMosaic),
                                        (t("无痕擦除", "Smart Erase"), ToolKind::SmartErase, RedactionMode::SmartErase),
                                        (t("伪磨砂", "Frosted"), ToolKind::FrostedNoise, RedactionMode::FrostedNoise),
                                        (t("语义斜纹", "Hatched"), ToolKind::SemanticMask, RedactionMode::SemanticMask),
                                        (t("纯色", "Solid"), ToolKind::SolidRedact, RedactionMode::SolidBlock),
                                    ] {
                                        let active = state.active_tool == tool;
                                        if sub_pill_chip(ui, lbl, active, &p) {
                                            state.active_tool = tool;
                                            state.redact_settings.mode = mode;
                                        }
                                    }

                                    toolbar_divider(ui, &p);

                                    ui.label(egui::RichText::new(t("防漏字", "Snap")).size(11.5).color(p.text_secondary));
                                    mac_toggle(ui, &mut state.redact_settings.snap_to_ocr, &p);

                                    ui.add_space(4.0);
                                    ui.label(egui::RichText::new(t("长度扰动", "Jitter")).size(11.5).color(p.text_secondary));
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
        }

        // Selected annotation bounding box + 4 corner resize handles (when ToolKind::Select)
        if let (Some(sel_idx), Some(img_rect), Some(session)) =
            (state.selected_annotation, img_rect_opt, &state.session)
        {
            if let Some(ann) = session.annotations.get(sel_idx) {
                let ar = ann.bounding_rect();
                let p0 = state.img_to_ui(ar.x as f32, ar.y as f32, img_rect);
                let p1 = state.img_to_ui(ar.right() as f32, ar.bottom() as f32, img_rect);
                let ui_r = Rect::from_two_pos(p0, p1).expand(3.0);
                ui.painter().rect_stroke(
                    ui_r,
                    CornerRadius::same(3),
                    Stroke::new(1.5, overlay_palette::APPLE_BLUE),
                    StrokeKind::Outside,
                );
                for hp in [
                    ui_r.left_top(),
                    ui_r.right_top(),
                    ui_r.left_bottom(),
                    ui_r.right_bottom(),
                ] {
                    ui.painter().circle_filled(hp, 4.5, Color32::WHITE);
                    ui.painter()
                        .circle_stroke(hp, 4.5, Stroke::new(1.5, overlay_palette::APPLE_BLUE));
                }
            }
        }

        // Pixel Magnifier Loupe & Eyedropper (HEX / RGB + C to copy) during live selection!
        if state.session.is_none() && !state.record_setup_mode {
            if let Some(pos) = pointer_pos {
                draw_pixel_loupe(ui.painter(), state, pos, win_origin, viewport_rect);
            }
        }

        // Compact Frosted Beautifier Popover (Gradient Backdrop + Padding + Rounded Corners + Shadow)
        if state.show_beautify_panel {
            if let Some(sel) = state.selection {
                let panel_w = 340.0;
                let px = (sel.center().x - panel_w * 0.5)
                    .clamp(14.0, (viewport_rect.right() - panel_w - 14.0).max(14.0));
                let py = (sel.bottom() + 60.0)
                    .min(viewport_rect.bottom() - 210.0)
                    .max(60.0);
                egui::Area::new(egui::Id::unique("nullshot_beautify_popover"))
                    .fixed_pos(Pos2::new(px, py))
                    .order(egui::Order::Foreground)
                    .show(&vp_ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.pill_bg)
                            .corner_radius(CornerRadius::same(12))
                            .stroke(Stroke::new(0.8, p.pill_border))
                            .shadow(Shadow {
                                offset: [0, 8],
                                blur: 24,
                                spread: 0,
                                color: Color32::from_rgba_unmultiplied(0, 0, 0, 48),
                            })
                            .inner_margin(egui::Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(panel_w - 24.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(t("截图美化外壳", "Beautify Frame"))
                                            .size(12.5)
                                            .strong()
                                            .color(p.text_primary),
                                    );
                                    mac_toggle(ui, &mut state.beautify.enabled, &p);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button(t("收起", "Close")).clicked() {
                                            state.show_beautify_panel = false;
                                        }
                                    });
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                                    for bg in BeautifyBackground::ALL {
                                        let active = state.beautify.background == bg;
                                        if sub_pill_chip(ui, beautify_bg_label(bg), active, &p) {
                                            state.beautify.background = bg;
                                            state.beautify.enabled = true;
                                        }
                                    }
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("留白", "Padding")).size(11.5).color(p.text_secondary));
                                    let mut pad = state.beautify.padding_px as i32;
                                    mac_slider(ui, &mut pad, 16, 120, " px", &p);
                                    state.beautify.padding_px = pad.max(16) as u32;
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("圆角", "Radius")).size(11.5).color(p.text_secondary));
                                    let mut rad = state.beautify.corner_radius as i32;
                                    mac_slider(ui, &mut rad, 0, 32, " px", &p);
                                    state.beautify.corner_radius = rad.max(0) as u32;
                                });
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("阴影", "Shadow")).size(11.5).color(p.text_secondary));
                                    let mut sh = (state.beautify.shadow_strength * 100.0).round() as i32;
                                    mac_slider(ui, &mut sh, 0, 80, "%", &p);
                                    state.beautify.shadow_strength = sh as f32 / 100.0;
                                });
                            });
                    });
            }
        }

        // Compact Frosted Watermark Popover inside Capture Overlay
        if state.show_watermark_panel {
            if let Some(sel) = state.selection {
                let panel_w = 372.0;
                let px = (sel.center().x - panel_w * 0.5)
                    .clamp(14.0, (viewport_rect.right() - panel_w - 14.0).max(14.0));
                let py = (sel.bottom() + 60.0).min(viewport_rect.bottom() - 256.0).max(60.0);
                egui::Area::new(egui::Id::unique("nullshot_wm_popover"))
                    .fixed_pos(Pos2::new(px, py))
                    .order(egui::Order::Foreground)
                    .show(&vp_ctx, |ui| {
                        egui::Frame::new()
                            .fill(p.pill_bg)
                            .corner_radius(CornerRadius::same(12))
                            .stroke(Stroke::new(0.8, p.pill_border))
                            .shadow(Shadow {
                                offset: [0, 8],
                                blur: 24,
                                spread: 0,
                                color: Color32::from_rgba_unmultiplied(0, 0, 0, 48),
                            })
                            .inner_margin(egui::Margin::symmetric(12, 10))
                            .show(ui, |ui| {
                                ui.set_width(panel_w - 24.0);
                                ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(t("抗 AI 水印与隐形溯源", "Anti-AI Watermark & Trace"))
                                            .size(12.5)
                                            .strong()
                                            .color(p.text_primary),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if ui.small_button(t("收起", "Close")).clicked() {
                                            state.show_watermark_panel = false;
                                        }
                                    });
                                });
                                ui.add_space(6.0);

                                // Quick 6 presets
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                                    for preset in builtin_presets() {
                                        let active = state.watermark.active_preset_id == preset.id
                                            && (state.watermark.visible_enabled == preset.visible_enabled
                                                && state.watermark.blind_enabled == preset.blind_enabled);
                                        let pname = watermark_preset_name(&preset.id, &preset.name);
                                        let pdesc = watermark_preset_desc(&preset.id, &preset.description);
                                        let btn = egui::Button::new(
                                            egui::RichText::new(pname)
                                                .size(11.0)
                                                .color(if active { Color32::WHITE } else { p.text_primary }),
                                        )
                                        .fill(if active { p.accent } else { p.track_bg })
                                        .corner_radius(CornerRadius::same(6));
                                        if ui.add(btn).on_hover_text(pdesc).clicked() {
                                            state.watermark.apply_preset(&preset);
                                            state.toast = Some(format!(
                                                "{}: {}",
                                                t("已应用水印预设", "Applied watermark preset"),
                                                pname
                                            ));
                                        }
                                    }
                                });
                                ui.add_space(7.0);

                                // Visible & Blind dual switches
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("明水印", "Visible")).size(11.5).color(p.text_secondary));
                                    mac_toggle(ui, &mut state.watermark.visible_enabled, &p);
                                    ui.add_space(10.0);
                                    ui.label(egui::RichText::new(t("暗水印(防泄密)", "Blind Trace")).size(11.5).color(p.text_secondary));
                                    mac_toggle(ui, &mut state.watermark.blind_enabled, &p);
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        let is_reg = state.active_tool == ToolKind::RegionWatermark;
                                        let btn = egui::Button::new(
                                            egui::RichText::new(if is_reg {
                                                t("框选盖印中", "Stamping…")
                                            } else {
                                                t("框选区域盖印", "Region Stamp")
                                            })
                                            .size(11.0)
                                            .color(if is_reg { Color32::WHITE } else { p.text_primary }),
                                        )
                                        .fill(if is_reg { Color32::from_rgb(124, 58, 237) } else { p.track_bg })
                                        .corner_radius(CornerRadius::same(6));
                                        if ui
                                            .add(btn)
                                            .on_hover_text(t(
                                                "直接在截图上拖框，只在局部区域（如证件/合同）盖印",
                                                "Drag on the image to stamp a local region only",
                                            ))
                                            .clicked()
                                        {
                                            state.active_tool = if is_reg {
                                                ToolKind::Select
                                            } else {
                                                ToolKind::RegionWatermark
                                            };
                                            if state.active_tool == ToolKind::RegionWatermark {
                                                state.toast = Some(
                                                    t(
                                                        "在截图上拖拽框选即可局部盖印（⌘Z 可撤销）",
                                                        "Drag a rectangle on the image to stamp locally (⌘Z to undo)",
                                                    )
                                                    .into(),
                                                );
                                            }
                                        }
                                    });
                                });
                                ui.add_space(7.0);

                                // Style selector
                                ui.horizontal(|ui| {
                                    for (label, style) in [
                                        (t("文字平铺", "Tiled"), WatermarkStyle::AntiAiTiled),
                                        (t("PNG 图片", "PNG"), WatermarkStyle::ImageWatermark),
                                        (t("角标", "Corner"), WatermarkStyle::CornerStamp),
                                        (t("EXIF 底栏", "EXIF Bar"), WatermarkStyle::FooterFrame),
                                    ] {
                                        let on = state.watermark.style == style;
                                        let b = egui::Button::new(
                                            egui::RichText::new(label)
                                                .size(11.0)
                                                .color(if on { Color32::WHITE } else { p.text_secondary }),
                                        )
                                        .fill(if on { p.accent } else { p.track_bg })
                                        .corner_radius(CornerRadius::same(6));
                                        if ui.add(b).clicked() {
                                            state.watermark.style = style;
                                            state.watermark.visible_enabled = true;
                                        }
                                    }
                                    if state.watermark.style == WatermarkStyle::FooterFrame {
                                        let is_dark = state.watermark.footer_theme == FooterTheme::Dark;
                                        if ui
                                            .small_button(if is_dark {
                                                t("深色栏", "Dark")
                                            } else {
                                                t("浅色栏", "Light")
                                            })
                                            .clicked()
                                        {
                                            state.watermark.footer_theme = if is_dark {
                                                FooterTheme::Light
                                            } else {
                                                FooterTheme::Dark
                                            };
                                        }
                                    } else if state.watermark.style == WatermarkStyle::ImageWatermark {
                                        let is_tiled = state.watermark.image_layout == ImageWatermarkLayout::Tiled;
                                        if ui
                                            .small_button(if is_tiled {
                                                t("平铺", "Tiled")
                                            } else {
                                                t("单图", "Single")
                                            })
                                            .clicked()
                                        {
                                            state.watermark.image_layout = if is_tiled {
                                                ImageWatermarkLayout::Single
                                            } else {
                                                ImageWatermarkLayout::Tiled
                                            };
                                        }
                                    }
                                });
                                ui.add_space(6.0);

                                // Inline text template OR PNG image scale row
                                if state.watermark.style == WatermarkStyle::ImageWatermark {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(t("大小", "Scale")).size(11.5).color(p.text_secondary));
                                        let mut sc = (state.watermark.logo_scale * 100.0).round() as i32;
                                        mac_slider(ui, &mut sc, 25, 250, "%", &p);
                                        state.watermark.logo_scale = sc as f32 / 100.0;
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            if ui.small_button(t("上传 PNG…", "Upload PNG…")).clicked() {
                                                if let Some(path) = rfd::FileDialog::new()
                                                    .set_title(t("选择 PNG 水印图片", "Select PNG Watermark Image"))
                                                    .add_filter(t("PNG / 图片", "PNG / Image"), &["png", "jpg", "jpeg"])
                                                    .pick_file()
                                                {
                                                    state.watermark.logo_path = Some(path);
                                                    state.watermark.visible_enabled = true;
                                                }
                                            }
                                        });
                                    });
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(t("文案", "Text")).size(11.5).color(p.text_secondary));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.watermark.text_template)
                                                .desired_width(292.0)
                                                .hint_text(t(
                                                    "支持 {{user}} {{date}} {{time}} {{window}} {{id}}",
                                                    "Vars: {{user}} {{date}} {{time}} {{window}} {{id}}",
                                                )),
                                        );
                                    });
                                }
                                ui.add_space(5.0);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("透明度", "Opacity")).size(11.5).color(p.text_secondary));
                                    let mut pct = (state.watermark.opacity * 100.0).round() as i32;
                                    mac_slider(ui, &mut pct, 8, 100, "%", &p);
                                    state.watermark.opacity = pct as f32 / 100.0;
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if state.watermark.style != WatermarkStyle::ImageWatermark
                                            && ui.small_button(t("上传 PNG…", "Upload PNG…")).clicked()
                                        {
                                            if let Some(path) = rfd::FileDialog::new()
                                                .set_title(t("选择 PNG 水印图片", "Select PNG Watermark Image"))
                                                .add_filter(t("PNG / 图片", "PNG / Image"), &["png", "jpg", "jpeg"])
                                                .pick_file()
                                            {
                                                state.watermark.logo_path = Some(path);
                                                state.watermark.style = WatermarkStyle::ImageWatermark;
                                                state.watermark.visible_enabled = true;
                                            }
                                        }
                                    });
                                });
                            });
                    });
            }
        }

        // OCR Floating Result Drawer
        if state.show_ocr_panel {
            let line_count = state.session.as_ref().map_or(0, |s| s.ocr_blocks.len());
            egui::Window::new(t("离线 OCR 文本提取", "Offline OCR Text"))
                .default_pos(Pos2::new(28.0, 48.0))
                .default_size(Vec2::new(360.0, 280.0))
                .collapsible(false)
                .show(&vp_ctx, |ui| {
                    ui.horizontal(|ui| {
                        let ocr_sub = match current_lang() {
                            Lang::Zh => format!("Apple Vision · 共 {line_count} 行"),
                            Lang::En => format!("Apple Vision · {line_count} lines"),
                        };
                        ui.label(egui::RichText::new(ocr_sub).size(12.0).color(p.text_secondary));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(t("关闭", "Close")).clicked() {
                                state.show_ocr_panel = false;
                            }
                            if ui.button(t("复制全部", "Copy All")).clicked() {
                                let _ = platform.copy_text_to_clipboard(&state.ocr_text_joined);
                                state.toast = Some(t("已复制全部 OCR 文本", "Copied all OCR text").into());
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

        // Non-blocking Busy / Toast pill at top-center
        let banner_msg = state.busy_status.as_deref().or(state.toast.as_deref());
        if let Some(msg) = banner_msg {
            let is_busy = state.busy_status.is_some();
            let galley = ui.painter().layout_no_wrap(
                msg.to_string(),
                FontId::proportional(12.0),
                Color32::from_rgb(236, 240, 248),
            );
            let extra_w = if is_busy { 22.0 } else { 0.0 };
            let banner_y = if state.session.is_none() { 94.0 } else { 54.0 };
            let banner = Rect::from_center_size(
                Pos2::new(viewport_rect.center().x, banner_y),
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

fn draw_record_toggle_tile(
    painter: &egui::Painter,
    rect: Rect,
    icon: IconKind,
    label: &str,
    enabled: bool,
    has_dropdown: bool,
    hovered: bool,
    p: &Palette,
) {
    if hovered {
        painter.rect_filled(rect.shrink2(Vec2::new(2.0, 0.0)), CornerRadius::same(8), p.row_hover);
    }
    let icon_col = if enabled {
        Color32::from_rgb(16, 68, 214)
    } else {
        p.text_muted
    };
    let icon_rect = Rect::from_center_size(Pos2::new(rect.center().x, rect.top() + 14.0), Vec2::splat(22.0));
    draw_icon(painter, icon_rect, icon, icon_col);

    // Signature red diagonal slash when OFF (matches reference design!)
    if !enabled {
        let slash = Stroke::new(1.7, Color32::from_rgb(220, 53, 69));
        painter.line_segment(
            [
                Pos2::new(icon_rect.left() + 3.5, icon_rect.top() + 3.5),
                Pos2::new(icon_rect.right() - 3.5, icon_rect.bottom() - 3.5),
            ],
            slash,
        );
    }

    // Small downward chevron next to icon when device/options menu is available
    if has_dropdown {
        let cx = icon_rect.right() + 5.5;
        let cy = icon_rect.center().y + 1.0;
        let cs = Stroke::new(1.2, p.text_muted);
        painter.line_segment([Pos2::new(cx - 2.8, cy - 1.5), Pos2::new(cx, cy + 1.5)], cs);
        painter.line_segment([Pos2::new(cx, cy + 1.5), Pos2::new(cx + 2.8, cy - 1.5)], cs);
    }

    painter.text(
        Pos2::new(rect.center().x, rect.bottom() - 9.0),
        egui::Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.0),
        if enabled { p.text_primary } else { p.text_secondary },
    );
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
    img_rect: Rect,
) {
    let Some(session) = &state.session else {
        return;
    };
    let scale_x = img_rect.width() / session.base_image.width.max(1) as f32;
    match ann {
        Annotation::Rect { rect, color, stroke_width, filled } => {
            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, img_rect);
            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, img_rect);
            let r = Rect::from_two_pos(p0, p1);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if *filled {
                painter.rect_filled(r, 0.0, c);
            } else {
                painter.rect_stroke(r, 0.0, Stroke::new((stroke_width * scale_x).max(1.2), c), StrokeKind::Middle);
            }
        }
        Annotation::Ellipse { rect, color, stroke_width, filled } => {
            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, img_rect);
            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, img_rect);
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
            let p0 = state.img_to_ui(start.0, start.1, img_rect);
            let p1 = state.img_to_ui(end.0, end.1, img_rect);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            painter.line_segment([p0, p1], Stroke::new((stroke_width * scale_x).max(1.2), c));
        }
        Annotation::Arrow { start, end, color, stroke_width } => {
            let p0 = state.img_to_ui(start.0, start.1, img_rect);
            let p1 = state.img_to_ui(end.0, end.1, img_rect);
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
                .map(|(x, y)| state.img_to_ui(*x, *y, img_rect))
                .collect();
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new((stroke_width * scale_x).max(1.2), c)));
            }
        }
        Annotation::Highlighter { points, color, stroke_width } => {
            let pts: Vec<Pos2> = points
                .iter()
                .map(|(x, y)| state.img_to_ui(*x, *y, img_rect))
                .collect();
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3].min(115));
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new((stroke_width * scale_x).max(10.0), c)));
            }
        }
        Annotation::Text { x, y, content, color, font_size } => {
            let p = state.img_to_ui(*x, *y, img_rect);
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
            let center = state.img_to_ui(*cx, *cy, img_rect);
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
        Annotation::Redaction(_) | Annotation::WatermarkRegion(_) => {}
    }
}

fn sample_loupe_pixel(
    state: &CaptureOverlayState,
    pos: Pos2,
    win_origin: Pos2,
    img_rect: Option<Rect>,
) -> Option<[u8; 4]> {
    if let (Some(sess), Some(ir)) = (&state.session, img_rect) {
        if !ir.contains(pos) {
            return None;
        }
        let (ix, iy) = state.ui_to_img(pos, ir);
        let px = (ix.floor() as i32).clamp(0, sess.base_image.width as i32 - 1) as u32;
        let py = (iy.floor() as i32).clamp(0, sess.base_image.height as i32 - 1) as u32;
        return Some(sess.base_image.get_pixel(px, py));
    }
    let snap = state.loupe_snapshot.as_ref()?;
    let disp_x = (win_origin.x - state.display.logical_x) + pos.x;
    let disp_y = (win_origin.y - state.display.logical_y) + pos.y;
    let scale = snap.scale().max(state.display.scale_factor).max(1.0);
    let px = ((disp_x * scale).floor() as i32).clamp(0, snap.width as i32 - 1) as u32;
    let py = ((disp_y * scale).floor() as i32).clamp(0, snap.height as i32 - 1) as u32;
    Some(snap.get_pixel(px, py))
}

fn draw_pixel_loupe(
    painter: &egui::Painter,
    state: &CaptureOverlayState,
    pos: Pos2,
    win_origin: Pos2,
    viewport_rect: Rect,
) {
    let Some(snap) = state.loupe_snapshot.as_ref() else {
        return;
    };
    let disp_x = (win_origin.x - state.display.logical_x) + pos.x;
    let disp_y = (win_origin.y - state.display.logical_y) + pos.y;
    let scale = snap.scale().max(state.display.scale_factor).max(1.0);
    let cx = ((disp_x * scale).floor() as i32).clamp(0, snap.width as i32 - 1);
    let cy = ((disp_y * scale).floor() as i32).clamp(0, snap.height as i32 - 1);

    let grid = 11i32;
    let half = grid / 2;
    let cell = 11.0f32;
    let grid_px = grid as f32 * cell;
    let box_w = grid_px + 12.0;
    let box_h = grid_px + 54.0;

    // Smart placement near cursor (auto-flips near right/bottom screen edges)
    let mut bx = pos.x + 22.0;
    let mut by = pos.y + 22.0;
    if bx + box_w + 10.0 > viewport_rect.right() {
        bx = pos.x - box_w - 22.0;
    }
    if by + box_h + 10.0 > viewport_rect.bottom() {
        by = pos.y - box_h - 22.0;
    }
    let card = Rect::from_min_size(Pos2::new(bx.max(8.0), by.max(8.0)), Vec2::new(box_w, box_h));

    painter.rect_filled(
        card,
        CornerRadius::same(10),
        Color32::from_rgba_unmultiplied(16, 18, 24, 236),
    );
    painter.rect_stroke(
        card,
        CornerRadius::same(10),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 38)),
        StrokeKind::Inside,
    );

    let grid_origin = Pos2::new(card.left() + 6.0, card.top() + 6.0);
    for dy in -half..=half {
        for dx in -half..=half {
            let sx = (cx + dx).clamp(0, snap.width as i32 - 1) as u32;
            let sy = (cy + dy).clamp(0, snap.height as i32 - 1) as u32;
            let rgba = snap.get_pixel(sx, sy);
            let r = Rect::from_min_size(
                Pos2::new(
                    grid_origin.x + (dx + half) as f32 * cell,
                    grid_origin.y + (dy + half) as f32 * cell,
                ),
                Vec2::splat(cell),
            );
            painter.rect_filled(r, 0.0, Color32::from_rgb(rgba[0], rgba[1], rgba[2]));
        }
    }

    // Center pixel crosshair box
    let center_r = Rect::from_min_size(
        Pos2::new(
            grid_origin.x + half as f32 * cell,
            grid_origin.y + half as f32 * cell,
        ),
        Vec2::splat(cell),
    );
    painter.rect_stroke(center_r, 0.0, Stroke::new(1.5, overlay_palette::APPLE_BLUE), StrokeKind::Outside);
    painter.rect_stroke(center_r.shrink(0.8), 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside);

    let grid_rect = Rect::from_min_size(grid_origin, Vec2::splat(grid_px));
    painter.rect_stroke(
        grid_rect,
        CornerRadius::same(3),
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
        StrokeKind::Inside,
    );

    let center_rgba = snap.get_pixel(cx as u32, cy as u32);
    let info_y = grid_rect.bottom() + 6.0;
    let swatch_r = Rect::from_min_size(Pos2::new(card.left() + 8.0, info_y + 1.0), Vec2::splat(13.0));
    painter.rect_filled(
        swatch_r,
        CornerRadius::same(3),
        Color32::from_rgb(center_rgba[0], center_rgba[1], center_rgba[2]),
    );
    painter.rect_stroke(
        swatch_r,
        CornerRadius::same(3),
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 90)),
        StrokeKind::Inside,
    );

    let color_str = if state.loupe_rgb_mode {
        format!("{},{},{}", center_rgba[0], center_rgba[1], center_rgba[2])
    } else {
        format!("#{:02X}{:02X}{:02X}", center_rgba[0], center_rgba[1], center_rgba[2])
    };
    painter.text(
        Pos2::new(swatch_r.right() + 6.0, swatch_r.center().y),
        egui::Align2::LEFT_CENTER,
        color_str,
        FontId::monospace(11.0),
        Color32::WHITE,
    );
    painter.text(
        Pos2::new(card.left() + 8.0, info_y + 20.0),
        egui::Align2::LEFT_TOP,
        format!(
            "({},{})  {}",
            disp_x.round() as i32,
            disp_y.round() as i32,
            t("C复制 · R切换", "C Copy · R Mode")
        ),
        FontId::proportional(9.5),
        Color32::from_rgb(168, 176, 192),
    );
}
