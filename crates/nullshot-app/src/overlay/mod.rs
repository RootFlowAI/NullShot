mod paint;
mod state;

use paint::*;

use crate::config::{CustomWatermarkPreset, ImageExportFormat, OcrCopyAction, expand_filename};
use crate::i18n::{
    Lang, beautify_bg_label, current_lang, t, watermark_preset_desc, watermark_preset_name,
};
use crate::icons::{IconKind, draw_icon, tool_icon_button, tool_labeled_button};
use crate::theme::{Appearance, MacBtnStyle, Palette, mac_button, mac_slider, mac_toggle, overlay_palette};
use core_engine::{
    Annotation, BeautifyBackground, BeautifyFrameStyle, BeautifySettings, CaptureSession, ToolKind,
};
use core_redact::{
    RedactionMode, RedactionOptions, RedactionRegion, RedactionRuleSet, SensitiveCategory,
    SensitiveMatch, detect_chat_avatars_and_nicknames, detect_sensitive_blocks_with_rules,
    expand_over_clipped_ink_pixels, expand_with_ocr_guard, render_redaction_patch_with_exclusions,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SideCardMode {
    Ocr,
    QrCode,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum DragMode {
    None,
    Selecting { anchor: Pos2 },
    MovingSelection { offset: Vec2 },
    PanningEditor { last_pos: Pos2 },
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
    pub rules: RedactionRuleSet,
    pub auto_redact_chat_identity: bool,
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
            rules: RedactionRuleSet::default(),
            auto_redact_chat_identity: true,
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
    CopiedText {
        message: String,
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
        full_ocr: bool,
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
    pub all_displays: Vec<DisplayInfo>,
    pub windows: Vec<WindowInfo>,
    /// `None` during Stage 1 (Live Transparent Selection, 0 MB image RAM).
    /// `Some(...)` ONLY after the user clicks a window or finishes dragging a region!
    pub session: Option<CaptureSession>,
    pub is_standalone_image: bool,
    /// Standalone editor viewport zoom (relative to 1:1 logical pixels; 0.0 = auto-init on first frame).
    editor_zoom: f32,
    /// Standalone editor pan offset in logical UI points relative to stage center.
    editor_pan: Vec2,
    /// Standalone editor crop bounds in physical image pixels (zoom/pan invariant!).
    standalone_crop: Option<PhysicalRect>,
    pub intent: CaptureIntent,
    /// Selection / crop rectangle in display-local logical coordinates.
    pub selection: Option<Rect>,
    /// Original on-screen frame of `session.base_image` (moves together with `selection` on drag,
    /// stays fixed during handle resize so handles perform clean non-destructive cropping without
    /// stretching or re-capturing live desktop pixels).
    capture_origin_rect: Option<Rect>,
    hovered_target: Option<SnapTarget>,
    last_snap_win_id: Option<u32>,
    cached_visual_win_id: Option<u32>,
    cached_visual_panes: Vec<Rect>,
    animated_snap_rect: Option<Rect>,
    last_ax_probe: Instant,
    last_ax_pos: Option<Pos2>,
    cached_ax_rects: Vec<Rect>,
    ax_rx: Option<mpsc::Receiver<Vec<(f32, f32, f32, f32)>>>,
    ax_in_flight: bool,
    pub active_tool: ToolKind,
    pub stroke_color: [u8; 4],
    pub stroke_width: f32,
    pub redact_settings: RedactionUiSettings,
    pub pending_text: String,
    pub pending_text_pos: Option<(f32, f32)>,
    editing_text_index: Option<usize>,
    pub freehand_pts: Vec<(f32, f32)>,
    pub live_drag_end: Option<(f32, f32)>,
    drag_mode: DragMode,
    selection_press: Option<Pos2>,
    /// Immutable GPU texture of ONLY the captured small region (uploaded once per capture).
    texture: Option<TextureHandle>,
    /// Per-redaction tiny GPU patch textures keyed by CSPRNG nonce (< 0.1ms each).
    redaction_patches: HashMap<[u8; 32], (PhysicalRect, TextureHandle)>,
    toolbar_drag_offset: Vec2,
    locked_toolbar_base: Option<Pos2>,
    capture_gen: u64,
    cached_full_ocr: bool,
    speculative_ocr_in_flight: bool,
    pending_full_ocr_ui: Option<bool>,
    cached_fast_blocks: Vec<OcrTextBlock>,
    ocr_rx: Option<mpsc::Receiver<AsyncOcrResult>>,
    pub busy_status: Option<String>,
    pub show_ocr_panel: bool,
    pub(super) side_card_mode: SideCardMode,
    pub(super) qr_count: usize,
    pub ocr_text_joined: String,
    pub ocr_copy_action: OcrCopyAction,
    pending_copied_text_exit: Option<String>,
    ocr_panel_drag_offset: Vec2,
    ocr_panel_rect: Option<Rect>,
    ocr_copied_at: Option<Instant>,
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
    pub custom_watermark_presets: Vec<CustomWatermarkPreset>,
    pub show_watermark_panel: bool,
    wm_panel_drag_offset: Vec2,
    wm_preview_tex: Option<(TextureHandle, u32, u32)>,
    wm_preview_hash: u64,
    wm_logo_pick_rx: Option<mpsc::Receiver<(Option<std::path::PathBuf>, bool)>>,
    pub beautify: BeautifySettings,
    pub show_beautify_panel: bool,
    beautify_preview_tex: Option<(TextureHandle, u32, u32, f32)>,
    beautify_preview_hash: u64,
    pub export_format: ImageExportFormat,
    pub jpeg_quality: u8,
    pub filename_template: String,
    pub selected_annotation: Option<usize>,
    /// Pre-focus display snapshot captured BEFORE NullShot activates, preserving open dropdowns,
    /// context menus, and hover popovers in other apps (None for live Recording / ScrollCapture).
    frozen_backdrop: Option<RgbaImage>,
    frozen_backdrop_tex: Option<TextureHandle>,
    /// Pre-captured backdrops for all other connected displays so moving cursor across monitors is instant!
    display_backdrops: HashMap<u32, RgbaImage>,
    last_display_poll: Instant,
    /// Background lightweight display snapshot used ONLY for the 11x11 pixel magnifier & eyedropper.
    loupe_snapshot: Option<RgbaImage>,
    loupe_rx: Option<mpsc::Receiver<RgbaImage>>,
    loupe_rgb_mode: bool,
    window_enhanced: bool,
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
        .with_taskbar(false)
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
        if let Some(rx) = &state.wm_logo_pick_rx {
            match rx.try_recv() {
                Ok((Some(path), switch_style)) => {
                    state.wm_logo_pick_rx = None;
                    state.watermark.logo_path = Some(path);
                    if switch_style {
                        state.watermark.style = WatermarkStyle::ImageWatermark;
                    }
                    state.watermark.visible_enabled = true;
                    state.wm_preview_hash = 0;
                    vp_ctx.request_repaint();
                }
                Ok((None, _)) | Err(mpsc::TryRecvError::Disconnected) => {
                    state.wm_logo_pick_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    vp_ctx.request_repaint_after(Duration::from_millis(80));
                }
            }
        }
        if !state.window_enhanced {
            platform.enhance_overlay_windows_for_display(state.display.id);
            state.start_background_loupe_snapshot(platform, &vp_ctx);
            state.window_enhanced = true;
            vp_ctx.request_repaint();
        }
        // Seamless multi-monitor follow: if user moves mouse onto another display during Stage 1,
        // automatically glide the overlay & pre-frozen backdrop onto that display with zero re-trigger!
        if state.all_displays.len() > 1
            && state.session.is_none()
            && !state.record_setup_mode
            && state.drag_mode == DragMode::None
            && !state.is_standalone_image
            && state.last_display_poll.elapsed() >= Duration::from_millis(60)
        {
            state.last_display_poll = Instant::now();
            if let Some(cur_id) = platform.cursor_display_id() {
                if cur_id != state.display.id {
                    if let Some(next_disp) = state.all_displays.iter().find(|d| d.id == cur_id).cloned() {
                        if let Some(cur_bg) = state.frozen_backdrop.take() {
                            state.display_backdrops.insert(state.display.id, cur_bg);
                        }
                        state.frozen_backdrop = state.display_backdrops.remove(&next_disp.id);
                        state.frozen_backdrop_tex = None;
                        state.loupe_snapshot = None;
                        state.loupe_rx = None;
                        state.hovered_target = None;
                        state.last_snap_win_id = None;
                        state.cached_visual_win_id = None;
                        state.cached_visual_panes.clear();
                        state.animated_snap_rect = None;
                        state.cached_ax_rects.clear();
                        state.last_ax_pos = None;
                        state.display = next_disp.clone();
                        vp_ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(
                            next_disp.logical_x,
                            next_disp.logical_y,
                        )));
                        vp_ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(
                            next_disp.logical_width,
                            next_disp.logical_height,
                        )));
                        platform.enhance_overlay_windows_for_display(next_disp.id);
                        vp_ctx.request_repaint();
                    }
                }
            }
            // Keep lightweight polling alive only while multi-monitor Stage 1 is active
            vp_ctx.request_repaint_after(Duration::from_millis(75));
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
        if let Some(msg) = state.pending_copied_text_exit.take() {
            outcome = OverlayOutcome::CopiedText { message: msg };
            return;
        }

        let stage_rect = CaptureOverlayState::standalone_stage_rect(viewport_rect);
        if state.is_standalone_image {
            state.init_standalone_view_if_needed(viewport_rect);
        }

        // 2. Process keyboard shortcuts BEFORE painting
        let typing_text = state.pending_text_pos.is_some();
        if !typing_text {
            if state.is_standalone_image {
                let stage = stage_rect;
                let (zoom_in, zoom_out, fit_all_key, actual_key, fit_w_key, pg_dn, pg_up, home_k, end_k, zoom_delta, scroll_delta, cmd_or_ctrl, hover_pt) =
                    vp_ctx.input(|i| {
                        let cmd = i.modifiers.command || i.modifiers.ctrl;
                        (
                            cmd && (i.key_pressed(egui::Key::Plus) || i.key_pressed(egui::Key::Equals)),
                            cmd && i.key_pressed(egui::Key::Minus),
                            cmd && i.key_pressed(egui::Key::Num0),
                            cmd && i.key_pressed(egui::Key::Num1),
                            cmd && i.key_pressed(egui::Key::Num2),
                            i.key_pressed(egui::Key::PageDown),
                            i.key_pressed(egui::Key::PageUp),
                            i.key_pressed(egui::Key::Home),
                            i.key_pressed(egui::Key::End),
                            i.zoom_delta(),
                            i.smooth_scroll_delta,
                            cmd,
                            i.pointer.hover_pos(),
                        )
                    });

                let anchor = hover_pt.unwrap_or_else(|| stage.center());
                if zoom_in {
                    state.standalone_set_zoom_at(state.editor_zoom * 1.25, stage.center(), viewport_rect);
                } else if zoom_out {
                    state.standalone_set_zoom_at(state.editor_zoom / 1.25, stage.center(), viewport_rect);
                } else if fit_all_key {
                    state.editor_zoom = state.standalone_fit_all_zoom(stage);
                    state.editor_pan = Vec2::ZERO;
                    state.clamp_standalone_pan(viewport_rect);
                    state.sync_standalone_selection(viewport_rect);
                } else if actual_key {
                    state.standalone_set_zoom_at(1.0, stage.center(), viewport_rect);
                } else if fit_w_key {
                    state.editor_zoom = state.standalone_fit_width_zoom(stage);
                    let disp_h = state.standalone_natural_size().y * state.editor_zoom;
                    state.editor_pan = Vec2::new(0.0, (stage.top() + 14.0 + disp_h * 0.5) - stage.center().y);
                    state.clamp_standalone_pan(viewport_rect);
                    state.sync_standalone_selection(viewport_rect);
                }

                if pg_dn {
                    state.editor_pan.y -= stage.height() * 0.82;
                    state.clamp_standalone_pan(viewport_rect);
                    state.sync_standalone_selection(viewport_rect);
                } else if pg_up {
                    state.editor_pan.y += stage.height() * 0.82;
                    state.clamp_standalone_pan(viewport_rect);
                    state.sync_standalone_selection(viewport_rect);
                } else if home_k {
                    state.editor_pan.y = 1.0e6;
                    state.clamp_standalone_pan(viewport_rect);
                    state.sync_standalone_selection(viewport_rect);
                } else if end_k {
                    state.editor_pan.y = -1.0e6;
                    state.clamp_standalone_pan(viewport_rect);
                    state.sync_standalone_selection(viewport_rect);
                }

                // Trackpad pinch-to-zoom OR wheel scroll / ⌘+scroll zoom when hovering stage (and not inside OCR card)
                let over_ocr = state
                    .ocr_panel_rect
                    .is_some_and(|r| hover_pt.is_some_and(|pt| r.contains(pt)));
                let over_stage = hover_pt.is_none_or(|pt| stage.contains(pt));
                if over_stage && !over_ocr {
                    if (zoom_delta - 1.0).abs() > 0.001 {
                        state.standalone_set_zoom_at(state.editor_zoom * zoom_delta, anchor, viewport_rect);
                    } else if scroll_delta.length_sq() > 0.01 {
                        if cmd_or_ctrl {
                            let factor = (1.0 + scroll_delta.y * 0.004).clamp(0.75, 1.35);
                            state.standalone_set_zoom_at(state.editor_zoom * factor, anchor, viewport_rect);
                        } else {
                            state.editor_pan += scroll_delta;
                            state.clamp_standalone_pan(viewport_rect);
                            state.sync_standalone_selection(viewport_rect);
                        }
                    }
                }
            }

            if state.wm_logo_pick_rx.is_none()
                && vp_ctx.input(|i| i.key_pressed(egui::Key::Escape) || i.viewport().close_requested())
            {
                if state.selected_annotation.is_some() {
                    state.selected_annotation = None;
                } else {
                    outcome = OverlayOutcome::Cancelled;
                    return;
                }
            }
            // Right-click exits screenshot overlay cleanly (just like WeChat / Snipaste)
            if state.wm_logo_pick_rx.is_none()
                && !state.is_standalone_image
                && !vp_ctx.egui_wants_keyboard_input()
                && vp_ctx.input(|i| i.pointer.secondary_clicked())
            {
                outcome = OverlayOutcome::Cancelled;
                return;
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
                } else {
                    // Arrow keys nudge selected annotation by 1px (Shift+Arrow = 10px) for pixel-exact alignment
                    let (nx, ny, shift) = vp_ctx.input(|i| {
                        let dx = (i.key_pressed(egui::Key::ArrowRight) as i32)
                            - (i.key_pressed(egui::Key::ArrowLeft) as i32);
                        let dy = (i.key_pressed(egui::Key::ArrowDown) as i32)
                            - (i.key_pressed(egui::Key::ArrowUp) as i32);
                        (dx, dy, i.modifiers.shift)
                    });
                    if nx != 0 || ny != 0 {
                        if let Some(session) = &mut state.session {
                            let step = (if shift { 10.0 } else { 1.0 }) * session.base_image.scale().max(1.0);
                            if let Some(ann) = session.annotations.get_mut(sel_idx) {
                                ann.translate(nx as f32 * step, ny as f32 * step);
                                if let Annotation::Redaction(r) = ann {
                                    state.redaction_patches.remove(&r.nonce);
                                }
                            }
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
            let (redo, undo, copy) = vp_ctx.input_mut(|i| {
                let cmd = egui::Modifiers::COMMAND;
                (
                    i.consume_key(cmd | egui::Modifiers::SHIFT, egui::Key::Z)
                        || i.consume_key(cmd, egui::Key::Y),
                    i.consume_key(cmd, egui::Key::Z),
                    i.events.contains(&egui::Event::Copy) || i.consume_key(cmd, egui::Key::C),
                )
            });
            if undo || redo {
                if let Some(session) = &mut state.session {
                    state.selected_annotation = None;
                    if redo {
                        session.redo();
                    } else {
                        session.undo();
                    }
                }
            }
            if state.session.is_some()
                && (vp_ctx.input(|i| i.key_pressed(egui::Key::Enter)) || copy)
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
        //    in a single synchronized frame (ZERO drag damping or 1-frame lag!).
        let interact_resp = ui.interact(
            viewport_rect,
            ui.scope_id().with("nullshot_canvas_interact"),
            Sense::click_and_drag(),
        );
        let pointer_pos = vp_ctx.input(|i| {
            i.pointer
                .latest_pos()
                .or(i.pointer.hover_pos())
                .or(i.pointer.interact_pos())
        });
        // A fast drag can end before egui emits drag_started. Preserve the
        // canvas press across frames until the corresponding release.
        let press_origin = vp_ctx.input(|i| i.pointer.press_origin().or_else(|| {
            i.events.iter().rev().find_map(|event| match event {
                egui::Event::PointerButton { pos, pressed: true, button: egui::PointerButton::Primary, .. } => Some(*pos),
                _ => None,
            })
        }));
        let selecting = state.session.is_none() && !state.record_setup_mode
            && state.drag_mode == DragMode::None && !state.is_standalone_image;
        if vp_ctx.input(|i| i.pointer.primary_pressed()) {
            state.selection_press = press_origin.filter(|pos| selecting
                && vp_ctx.layer_id_at(*pos) == Some(ui.layer_id()));
        }
        let released = vp_ctx.input(|i| i.pointer.primary_released());
        let press_origin = if released { state.selection_press.take().or(press_origin) } else { press_origin };
        let quick_selection = selecting && released
            && press_origin.zip(pointer_pos).is_some_and(|(a, b)| a.distance(b) >= 8.0);

        if state.session.is_none()
            && !state.record_setup_mode
            && state.drag_mode == DragMode::None
            && !state.is_standalone_image
        {
            if let Some(pos) = pointer_pos {
                state.update_hover_snap(platform, &vp_ctx, pos, win_origin, viewport_rect);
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
        let canvas_has_pointer = quick_selection || interact_resp.hovered()
            || interact_resp.dragged()
            || interact_resp.drag_stopped()
            || interact_resp.clicked()
            || interact_resp.double_clicked();
        if canvas_has_pointer {
            if interact_resp.drag_started() || quick_selection {
                if let Some(raw_pos) = interact_resp.interact_pointer_pos().or(pointer_pos) {
                    // Use exact press_origin so drag starts at the true mouse-down pixel with zero sticky deadzone!
                    let pos = press_origin.unwrap_or(raw_pos);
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
                                state.selection = Some(Rect::from_two_pos(pos, raw_pos));
                            }
                        }
                    } else if let (Some(sel), Some(img_rect)) = (state.selection, pre_img_rect) {
                        let space_held = vp_ctx.input(|i| i.key_down(egui::Key::Space));
                        let middle_btn = vp_ctx.input(|i| i.pointer.middle_down());
                        let mut hit_handle = None;
                        if !space_held && !middle_btn {
                            for (h, hpos) in handle_positions(sel) {
                                if pos.distance(hpos) <= 9.0
                                    && (!state.is_standalone_image || stage_rect.expand(12.0).contains(hpos))
                                {
                                    hit_handle = Some(h);
                                    break;
                                }
                            }
                        }
                        if state.is_standalone_image && (space_held || middle_btn) {
                            state.drag_mode = DragMode::PanningEditor { last_pos: pos };
                        } else if let Some(handle) = hit_handle {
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
                                    if state.is_standalone_image {
                                        state.drag_mode = DragMode::PanningEditor { last_pos: pos };
                                    } else {
                                        state.drag_mode = DragMode::MovingSelection {
                                            offset: pos - sel.min,
                                        };
                                    }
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
                        } else if state.is_standalone_image && stage_rect.contains(pos) {
                            state.drag_mode = DragMode::PanningEditor { last_pos: pos };
                        } else if !state.is_standalone_image {
                            state.session = None;
                            state.capture_origin_rect = None;
                            state.texture = None;
                            state.redaction_patches.clear();
                            state.drag_mode = DragMode::Selecting { anchor: pos };
                            state.selection = Some(Rect::from_two_pos(pos, raw_pos));
                            state.toolbar_drag_offset = Vec2::ZERO;
                        }
                    } else {
                        state.drag_mode = DragMode::Selecting { anchor: pos };
                        state.selection = Some(Rect::from_two_pos(pos, raw_pos));
                        state.toolbar_drag_offset = Vec2::ZERO;
                    }
                }
            }
            if interact_resp.dragged() || interact_resp.drag_stopped() || quick_selection {
                // Keep active drag pinned at full native display refresh rate (60/120Hz, zero damping!)
                if state.drag_mode != DragMode::None {
                    vp_ctx.request_repaint();
                }
                if let Some(pos) = pointer_pos {
                    match state.drag_mode {
                        DragMode::Selecting { anchor } => {
                            state.selection = Some(Rect::from_two_pos(anchor, pos).intersect(viewport_rect));
                        }
                        DragMode::PanningEditor { last_pos } => {
                            let delta = pos - last_pos;
                            state.editor_pan += delta;
                            state.clamp_standalone_pan(viewport_rect);
                            state.sync_standalone_selection(viewport_rect);
                            state.drag_mode = DragMode::PanningEditor { last_pos: pos };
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
                                state.locked_toolbar_base = None;
                            }
                        }
                        DragMode::Resizing { handle } => {
                            if state.is_standalone_image {
                                if let (Some(img_rect), Some(session)) = (pre_img_rect, &state.session) {
                                    let (cur_x, cur_y) = state.ui_to_img(pos, img_rect);
                                    let max_w = session.base_image.width as i32;
                                    let max_h = session.base_image.height as i32;
                                    let cur_crop = state
                                        .standalone_crop
                                        .unwrap_or_else(|| PhysicalRect::new(0, 0, session.base_image.width, session.base_image.height));
                                    let mut x0 = cur_crop.x;
                                    let mut y0 = cur_crop.y;
                                    let mut x1 = cur_crop.right();
                                    let mut y1 = cur_crop.bottom();
                                    let ix = (cur_x.round() as i32).clamp(0, max_w);
                                    let iy = (cur_y.round() as i32).clamp(0, max_h);
                                    match handle {
                                        ResizeHandle::TopLeft => {
                                            x0 = ix.min(x1 - 24);
                                            y0 = iy.min(y1 - 24);
                                        }
                                        ResizeHandle::Top => {
                                            y0 = iy.min(y1 - 24);
                                        }
                                        ResizeHandle::TopRight => {
                                            x1 = ix.max(x0 + 24);
                                            y0 = iy.min(y1 - 24);
                                        }
                                        ResizeHandle::Left => {
                                            x0 = ix.min(x1 - 24);
                                        }
                                        ResizeHandle::Right => {
                                            x1 = ix.max(x0 + 24);
                                        }
                                        ResizeHandle::BottomLeft => {
                                            x0 = ix.min(x1 - 24);
                                            y1 = iy.max(y0 + 24);
                                        }
                                        ResizeHandle::Bottom => {
                                            y1 = iy.max(y0 + 24);
                                        }
                                        ResizeHandle::BottomRight => {
                                            x1 = ix.max(x0 + 24);
                                            y1 = iy.max(y0 + 24);
                                        }
                                    }
                                    state.standalone_crop = Some(PhysicalRect::new(
                                        x0,
                                        y0,
                                        (x1 - x0).max(24) as u32,
                                        (y1 - y0).max(24) as u32,
                                    ));
                                    state.sync_standalone_selection(viewport_rect);
                                }
                            } else if let Some(mut sel) = state.selection {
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
                                state.locked_toolbar_base = None;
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
            }
            if interact_resp.drag_stopped() || quick_selection {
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
                    | DragMode::PanningEditor { .. }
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
                                    // Re-synthesize overlapping patches against the updated joint exclusion mask
                                    state.redaction_patches.clear();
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
                                ToolKind::Spotlight => {
                                    if phys_rect.width >= 8 && phys_rect.height >= 8 {
                                        session.push_annotation(Annotation::Spotlight { rect: phys_rect });
                                    }
                                }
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
            } else if interact_resp.double_clicked() {
                // Double-click any placed text annotation to edit its text in place!
                if let (Some(pos), Some(img_rect)) = (interact_resp.interact_pointer_pos(), pre_img_rect) {
                    if img_rect.contains(pos) && (!state.is_standalone_image || stage_rect.contains(pos)) {
                        let img_pt = state.ui_to_img(pos, img_rect);
                        let tol = state
                            .session
                            .as_ref()
                            .map(|s| 14.0 * s.base_image.scale().max(1.0))
                            .unwrap_or(18.0);
                        if let Some((idx, tx, ty, content)) = state.session.as_ref().and_then(|s| {
                            s.hit_test_annotation(img_pt.0, img_pt.1, tol).and_then(|i| {
                                match s.annotations.get(i) {
                                    Some(Annotation::Text { x, y, content, .. }) => {
                                        Some((i, *x, *y, content.clone()))
                                    }
                                    _ => None,
                                }
                            })
                        }) {
                            state.selected_annotation = Some(idx);
                            state.editing_text_index = Some(idx);
                            state.pending_text_pos = Some((tx, ty));
                            state.pending_text = content;
                        }
                    }
                }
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
                        if img_rect.contains(pos) && (!state.is_standalone_image || stage_rect.contains(pos)) {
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
                                    state.editing_text_index = None;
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
            let all_redact_rects: Vec<PhysicalRect> = session
                .annotations
                .iter()
                .filter_map(|ann| match ann {
                    Annotation::Redaction(r) => Some(
                        r.rect
                            .expanded(r.options.safe_padding_px)
                            .clamp_to(session.base_image.width, session.base_image.height),
                    ),
                    _ => None,
                })
                .collect();
            for ann in &session.annotations {
                if let Annotation::Redaction(region) = ann {
                    if !state.redaction_patches.contains_key(&region.nonce) {
                        if let Some((patch_rect, patch_img)) =
                            render_redaction_patch_with_exclusions(
                                &session.base_image,
                                region,
                                &all_redact_rects,
                                false,
                            )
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

        // Live WYSIWYG Beautifier preview texture (downscaled to <= 920px wide for instant <5ms slider updates;
        // actual Copy/Save ALWAYS renders at 100% full native Retina resolution!)
        let pre_img_rect_for_b = state.active_image_rect(viewport_rect);
        let crop_for_b = pre_img_rect_for_b.map(|r| state.current_crop_physical(r));
        if state.beautify.enabled && state.active_tool == ToolKind::Select && state.drag_mode == DragMode::None {
            if let (Some(crop), Some(session)) = (crop_for_b, &mut state.session) {
                let mut bh = DefaultHasher::new();
                if let Ok(js) = serde_json::to_string(&state.beautify) {
                    js.hash(&mut bh);
                }
                crop.x.hash(&mut bh);
                crop.y.hash(&mut bh);
                crop.width.hash(&mut bh);
                crop.height.hash(&mut bh);
                session.annotations.len().hash(&mut bh);
                state.wm_preview_hash.hash(&mut bh);
                state.capture_gen.hash(&mut bh);
                let cur_bh = bh.finish();
                if cur_bh != state.beautify_preview_hash || state.beautify_preview_tex.is_none() {
                    session.set_crop(crop);
                    // Render flattened base (with annotations + redactions + visible watermark, without blind DCT or beautify yet)
                    let saved_b = session.beautify.enabled;
                    let saved_blind = session.watermark.blind_enabled;
                    session.beautify.enabled = false;
                    session.watermark.blind_enabled = false;
                    let flat = session.render_flattened(false);
                    session.beautify.enabled = saved_b;
                    session.watermark.blind_enabled = saved_blind;

                    // Keep 1:1 native Retina resolution up to 2200px wide so live preview text is 100% razor-sharp!
                    let (work, work_scale) = if flat.width > 2200 {
                        let ratio = 2200.0 / flat.width as f32;
                        let nw = 2200u32;
                        let nh = ((flat.height as f32 * ratio).round() as u32).max(1);
                        let mut dst = vec![0u8; (nw as usize) * (nh as usize) * 4];
                        for y in 0..nh {
                            let sy = ((y as f32 / ratio) as u32).min(flat.height - 1);
                            for x in 0..nw {
                                let sx = ((x as f32 / ratio) as u32).min(flat.width - 1);
                                let p = flat.get_pixel(sx, sy);
                                let i = ((y as usize) * (nw as usize) + (x as usize)) * 4;
                                dst[i..i + 4].copy_from_slice(&p);
                            }
                        }
                        let eff_scale = (flat.scale() * ratio).max(0.5);
                        (RgbaImage::new(nw, nh, dst).with_scale(eff_scale), eff_scale)
                    } else {
                        let sc = flat.scale().max(1.0);
                        (flat, sc)
                    };
                    let preview_b = core_engine::apply_beautifier(&work, &state.beautify);
                    let color_img = ColorImage::from_rgba_unmultiplied(
                        [preview_b.width as usize, preview_b.height as usize],
                        &preview_b.pixels,
                    );
                    let tex = vp_ctx.load_texture(
                        "nullshot_beautify_live_preview",
                        color_img,
                        TextureOptions::LINEAR,
                    );
                    state.beautify_preview_tex =
                        Some((tex, preview_b.width, preview_b.height, work_scale));
                    state.beautify_preview_hash = cur_bh;
                }
            }
        } else if !state.beautify.enabled {
            state.beautify_preview_tex = None;
            state.beautify_preview_hash = 0;
        }

        // 5. Paint EVERYTHING in one synchronized pass from finalized `img_rect_opt` and `state.selection`
        if !state.is_standalone_image {
            if let Some(backdrop) = &state.frozen_backdrop {
                if state.frozen_backdrop_tex.is_none() {
                    let color_img = ColorImage::from_rgba_unmultiplied(
                        [backdrop.width as usize, backdrop.height as usize],
                        &backdrop.pixels,
                    );
                    state.frozen_backdrop_tex = Some(vp_ctx.load_texture(
                        "nullshot_frozen_backdrop_tex",
                        color_img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
        }
        let stage_clip = if state.is_standalone_image {
            stage_rect
        } else {
            viewport_rect
        };
        let is_live_recording_select =
            matches!(state.intent, CaptureIntent::Record(_)) || state.record_setup_mode;

        if state.is_standalone_image {
            ui.painter()
                .rect_filled(viewport_rect, 0.0, Color32::from_rgba_unmultiplied(16, 18, 24, 242));
        } else if (cfg!(target_os = "windows") || !is_live_recording_select) && state.frozen_backdrop_tex.is_some() {
            if let Some(btex) = &state.frozen_backdrop_tex {
                let display_rect = Rect::from_min_size(
                    Pos2::new(
                        state.display.logical_x - win_origin.x,
                        state.display.logical_y - win_origin.y,
                    ),
                    Vec2::new(state.display.logical_width, state.display.logical_height),
                );
                ui.painter().image(
                    btex.id(),
                    display_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
        } else {
            // Transparent hit-test fill so live video / moving apps shine through smoothly at 60-120fps!
            ui.painter()
                .rect_filled(viewport_rect, 0.0, Color32::from_rgba_unmultiplied(0, 0, 0, 1));
        }

        let img_rect_opt = state.active_image_rect(viewport_rect);

        // Determine live Beautify mode BEFORE toolbar & preview layout so BOTH Beautify Shell
        // and FooterFrame EXIF bars are mathematically guaranteed to stay strictly visible &
        // NEVER covered by the editing toolbar, scrim, or watermark popover!
        let showing_live_beautify = state.beautify.enabled
            && state.active_tool == ToolKind::Select
            && state.drag_mode == DragMode::None
            && state.beautify_preview_tex.is_some();

        let wm_footer_extra_h: f32 = if !showing_live_beautify && !state.record_setup_mode {
            if let (Some(img_rect), Some(session), Some((_, _, wm_h))) =
                (img_rect_opt, &state.session, &state.wm_preview_tex)
            {
                let base_h = session.base_image.height.max(1) as f32;
                let extra_ratio = (*wm_h as f32 / base_h).max(1.0);
                img_rect.height() * (extra_ratio - 1.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        // Compute the pinned toolbar position FIRST so live Beautify & EXIF Footer previews
        // stay strictly ABOVE the editing toolbar (NEVER covering or being covered by it!).
        let active_toolbar_pos: Option<Pos2> = if let (Some(sel), Some(_)) = (state.selection, &state.session) {
            if !state.record_setup_mode {
                let toolbar_w = if state.is_standalone_image { 740.0 } else { 890.0 };
                let mut base_pos = if state.is_standalone_image {
                    // Rock-solid bottom-left anchor matching bottom-right zoom bar baseline (NEVER shifts on tool click!)
                    Pos2::new(20.0, (viewport_rect.bottom() - 56.0).max(60.0))
                } else {
                    *state.locked_toolbar_base.get_or_insert_with(|| {
                        let bx = (sel.right() - toolbar_w)
                            .clamp(14.0, (viewport_rect.width() - toolbar_w - 14.0).max(14.0));
                        let below_y = sel.bottom() + 12.0;
                        // Stay predictably below selection or cleanly docked at bottom of viewport (never teleport top/bottom!)
                        let by = if below_y + 46.0 <= viewport_rect.bottom() - 8.0 {
                            below_y
                        } else {
                            (viewport_rect.bottom() - 56.0).max(14.0)
                        };
                        Pos2::new(bx, by)
                    })
                };
                // When EXIF FooterFrame extends below `sel`, smoothly push the non-standalone toolbar
                // beneath the EXIF bar if room exists (or dock cleanly at bottom so preview can lift above it).
                if !state.is_standalone_image && wm_footer_extra_h > 0.5 {
                    let footer_below_y = sel.bottom() + wm_footer_extra_h + 12.0;
                    if base_pos.y < footer_below_y {
                        if footer_below_y + 46.0 <= viewport_rect.bottom() - 8.0 {
                            base_pos.y = footer_below_y;
                        } else {
                            base_pos.y = (viewport_rect.bottom() - 56.0).max(14.0);
                        }
                    }
                }
                Some(Pos2::new(
                    (base_pos.x + state.toolbar_drag_offset.x).clamp(8.0, (viewport_rect.width() - 260.0).max(8.0)),
                    (base_pos.y + state.toolbar_drag_offset.y).clamp(8.0, (viewport_rect.height() - 52.0).max(8.0)),
                ))
            } else {
                None
            }
        } else {
            None
        };

        let live_beautify_rect: Option<Rect> = if showing_live_beautify {
            if let (Some(sel), Some((_, bw, bh, bscale))) = (state.selection, &state.beautify_preview_tex) {
                let nat_w = (*bw as f32) / (*bscale).max(0.5);
                let nat_h = (*bh as f32) / (*bscale).max(0.5);
                let max_w = (stage_clip.width() - 32.0).max(120.0);
                // Strictly stay above the pinned editing toolbar (`bar_pos.y - 12px`) so Beautify
                // frame can NEVER overlap or cover the toolbar!
                let top_limit = stage_clip.top() + 14.0;
                let bottom_limit = active_toolbar_pos
                    .map(|bp| (bp.y - 12.0).min(stage_clip.bottom() - 12.0))
                    .unwrap_or(stage_clip.bottom() - 72.0)
                    .max(top_limit + 120.0);
                let max_h = (bottom_limit - top_limit).max(120.0);
                let fit = (max_w / nat_w.max(1.0)).min(max_h / nat_h.max(1.0)).min(1.0);
                let draw_sz = Vec2::new((nat_w * fit).round(), (nat_h * fit).round());
                let min_cx = stage_clip.left() + draw_sz.x * 0.5 + 16.0;
                let max_cx = (stage_clip.right() - draw_sz.x * 0.5 - 16.0).max(min_cx);
                let min_cy = top_limit + draw_sz.y * 0.5;
                let max_cy = (bottom_limit - draw_sz.y * 0.5).max(min_cy);
                let pref_center = if state.is_standalone_image {
                    Pos2::new(stage_clip.center().x, (top_limit + bottom_limit) * 0.5)
                } else {
                    sel.center()
                };
                let center = Pos2::new(
                    pref_center.x.clamp(min_cx, max_cx),
                    pref_center.y.clamp(min_cy, max_cy),
                );
                let min_pt = Pos2::new(
                    (center.x - draw_sz.x * 0.5).round(),
                    (center.y - draw_sz.y * 0.5).round(),
                );
                Some(Rect::from_min_size(min_pt, draw_sz))
            } else {
                None
            }
        } else {
            None
        };

        // Compute EXIF-footer-aware preview rect so the bottom EXIF bar (Light or Dark) is NEVER
        // clipped off-screen, darkened by the outer scrim, or hidden behind the editing toolbar!
        let mut live_wm_footer_box: Option<Rect> = None;
        let mut wm_footer_shifted_or_scaled = false;

        if !showing_live_beautify {
        if let (Some(img_rect), Some(sel), Some(tex), Some(session)) =
            (img_rect_opt, state.selection, &state.texture, &state.session)
        {
            let vis_sel = sel.intersect(stage_clip);
            let mut effective_img_rect = img_rect;
            let mut effective_redact_clip = vis_sel;
            if !state.record_setup_mode {
            if let Some((wm_tex, wm_w, wm_h)) = &state.wm_preview_tex {
                // WYSIWYG live watermark preview (if FooterFrame extends height, keep the full EXIF bar
                // strictly ABOVE the editing toolbar so light/dark footer bars are always 100% visible!)
                let base_h = session.base_image.height.max(1) as f32;
                let extra_ratio = (*wm_h as f32 / base_h).max(1.0);
                let extra_ui_h = img_rect.height() * (extra_ratio - 1.0);
                let mut draw_rect = Rect::from_min_size(
                    img_rect.min,
                    Vec2::new(img_rect.width(), img_rect.height() + extra_ui_h),
                );
                let mut clip_rect = Rect::from_min_max(
                    sel.min,
                    Pos2::new(sel.max.x, sel.max.y + extra_ui_h),
                );
                if extra_ui_h > 0.5 {
                    let top_limit = stage_clip.top() + 8.0;
                    let bottom_limit = active_toolbar_pos
                        .map(|bp| (bp.y - 10.0).min(stage_clip.bottom() - 4.0))
                        .unwrap_or(stage_clip.bottom() - 60.0)
                        .max(top_limit + 100.0);
                    if clip_rect.max.y > bottom_limit {
                        wm_footer_shifted_or_scaled = true;
                        let total_h = clip_rect.height();
                        let avail_h = (bottom_limit - top_limit).max(100.0);
                        if total_h <= avail_h {
                            // Pure vertical lift — keeps 1:1 native Retina sharpness!
                            let dy = clip_rect.max.y - bottom_limit;
                            draw_rect = draw_rect.translate(Vec2::new(0.0, -dy));
                            clip_rect = clip_rect.translate(Vec2::new(0.0, -dy));
                            effective_img_rect = img_rect.translate(Vec2::new(0.0, -dy));
                        } else {
                            // Uniform aspect-preserving fit above toolbar (for fullscreen / tall scroll captures)
                            let fit = (avail_h / total_h.max(1.0))
                                .min(((stage_clip.width() - 24.0).max(120.0)) / clip_rect.width().max(1.0))
                                .min(1.0);
                            let new_w = (clip_rect.width() * fit).round();
                            let new_h = (total_h * fit).round();
                            let cx = clip_rect
                                .center()
                                .x
                                .clamp(stage_clip.left() + new_w * 0.5 + 12.0, (stage_clip.right() - new_w * 0.5 - 12.0).max(stage_clip.left() + new_w * 0.5 + 12.0));
                            let new_min = Pos2::new((cx - new_w * 0.5).round(), (bottom_limit - new_h).max(top_limit).round());
                            let new_clip = Rect::from_min_size(new_min, Vec2::new(new_w, new_h));
                            let rel_min = (draw_rect.min - clip_rect.min) * fit;
                            draw_rect = Rect::from_min_size(new_clip.min + rel_min, draw_rect.size() * fit);
                            let img_rel_min = (img_rect.min - clip_rect.min) * fit;
                            effective_img_rect = Rect::from_min_size(new_clip.min + img_rel_min, img_rect.size() * fit);
                            clip_rect = new_clip;
                        }
                    }
                    clip_rect = clip_rect.intersect(stage_clip);
                    live_wm_footer_box = Some(clip_rect);
                    effective_redact_clip = Rect::from_min_max(
                        clip_rect.min,
                        Pos2::new(clip_rect.max.x, (clip_rect.max.y - (extra_ui_h * (draw_rect.height() / (img_rect.height() + extra_ui_h).max(1.0)))).max(clip_rect.min.y)),
                    );
                } else {
                    clip_rect = clip_rect.intersect(stage_clip);
                }
                let _ = wm_w;
                if clip_rect.is_positive() {
                    ui.painter().with_clip_rect(clip_rect).image(
                        wm_tex.id(),
                        draw_rect,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            } else if vis_sel.is_positive() {
                let clipped_painter = ui.painter().with_clip_rect(vis_sel);
                clipped_painter.image(
                    tex.id(),
                    img_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            }
            if effective_redact_clip.is_positive() {
                let clipped_painter = ui.painter().with_clip_rect(effective_redact_clip);
                for ann in &session.annotations {
                    if let Annotation::Redaction(region) = ann {
                        if let Some((patch_rect, ptex)) = state.redaction_patches.get(&region.nonce) {
                            let p0 = state.img_to_ui(patch_rect.x as f32, patch_rect.y as f32, effective_img_rect);
                            let p1 = state.img_to_ui(patch_rect.right() as f32, patch_rect.bottom() as f32, effective_img_rect);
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
        }
        }

        // Soft translucent scrim ONLY outside the active/hovered region (live desktop shines through inside!)
        // During Stage 1 hover, glide the highlight frame smoothly toward the snapped element/window!
        let active_box = if let Some(b_rect) = live_beautify_rect {
            Some(b_rect)
        } else if let Some(wm_box) = live_wm_footer_box {
            state.animated_snap_rect = Some(wm_box);
            Some(wm_box)
        } else if let Some(sel) = state.selection {
            state.animated_snap_rect = Some(sel);
            Some(sel)
        } else if let Some(target) = &state.hovered_target {
            let target_r = target.rect;
            let disp_r = match state.animated_snap_rect {
                Some(cur) => {
                    let k = 0.36f32;
                    let nr = Rect::from_min_max(
                        Pos2::new(
                            cur.min.x + (target_r.min.x - cur.min.x) * k,
                            cur.min.y + (target_r.min.y - cur.min.y) * k,
                        ),
                        Pos2::new(
                            cur.max.x + (target_r.max.x - cur.max.x) * k,
                            cur.max.y + (target_r.max.y - cur.max.y) * k,
                        ),
                    );
                    let diff = (nr.min.x - target_r.min.x)
                        .abs()
                        .max((nr.min.y - target_r.min.y).abs())
                        .max((nr.max.x - target_r.max.x).abs())
                        .max((nr.max.y - target_r.max.y).abs());
                    if diff > 0.6 {
                        vp_ctx.request_repaint();
                        nr
                    } else {
                        target_r
                    }
                }
                None => target_r,
            };
            state.animated_snap_rect = Some(disp_r);
            Some(disp_r)
        } else {
            state.animated_snap_rect = None;
            None
        };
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

            // Crisp selection outline & handles (hidden when live Beautify Shell is showing so no raw frame leaks!)
            if !showing_live_beautify {
                let outline_painter = ui.painter().with_clip_rect(stage_clip.expand(8.0));
                outline_painter.rect_stroke(
                    sel,
                    0.0,
                    Stroke::new(1.6, overlay_palette::APPLE_BLUE),
                    StrokeKind::Outside,
                );

                // Clean white-centered blue-ring selection handles once captured OR in Pre-Record Setup mode
                // (hidden while FooterFrame preview is lifted/scaled above toolbar so handles never float misleadingly)
                if (state.session.is_some() || state.record_setup_mode) && !wm_footer_shifted_or_scaled {
                    for (_, hpos) in handle_positions(sel) {
                        if !state.is_standalone_image || stage_clip.expand(8.0).contains(hpos) {
                            outline_painter.circle_filled(hpos, 4.3, Color32::WHITE);
                            outline_painter.circle_stroke(hpos, 4.3, Stroke::new(1.8, overlay_palette::APPLE_BLUE));
                        }
                    }
                }
            }

            // Sleek frosted dimension (+ snapped app name) pill above selection (standalone editor shows dimensions in top zoom bar!)
            if !state.is_standalone_image {
            let scale = state.display.scale_factor.max(1.0);
            let (pw, ph) = if let Some(img_rect) = img_rect_opt {
                let c = state.current_crop_physical(img_rect);
                (c.width, c.height)
            } else {
                ((sel.width() * scale).round() as u32, (sel.height() * scale).round() as u32)
            };
            let dim_label = if state.session.is_none() {
                if let Some(t_hit) = &state.hovered_target {
                    if !t_hit.label.is_empty() && state.selection.is_none() {
                        format!("{} · {} × {}", t_hit.label, pw, ph)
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
            }
        } else {
            ui.painter().rect_filled(viewport_rect, 0.0, scrim);
        }

        // High-contrast dual-layer crosshair guides during Live Selection (crisp on BOTH pure white & pure black!)
        if state.session.is_none() && !state.record_setup_mode {
            if let Some(pos) = pointer_pos {
                let cx = pos.x.floor() + 0.5;
                let cy = pos.y.floor() + 0.5;
                let shadow_stroke = Stroke::new(2.2, Color32::from_rgba_unmultiplied(0, 0, 0, 145));
                let core_stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 235));
                let h_line = [
                    Pos2::new(viewport_rect.left(), cy),
                    Pos2::new(viewport_rect.right(), cy),
                ];
                let v_line = [
                    Pos2::new(cx, viewport_rect.top()),
                    Pos2::new(cx, viewport_rect.bottom()),
                ];
                ui.painter().line_segment(h_line, shadow_stroke);
                ui.painter().line_segment(v_line, shadow_stroke);
                ui.painter().line_segment(h_line, core_stroke);
                ui.painter().line_segment(v_line, core_stroke);

                // Crisp precision center reticle accent right at cursor intersection
                let arm = 12.0;
                let accent = Stroke::new(1.5, overlay_palette::APPLE_BLUE);
                ui.painter().line_segment([Pos2::new(cx - arm, cy), Pos2::new(cx + arm, cy)], accent);
                ui.painter().line_segment([Pos2::new(cx, cy - arm), Pos2::new(cx, cy + arm)], accent);
            }
        }

        // Committed vector annotations OR single clean Beautify preview (NEVER double-stacked!)
        if let (Some(draw_rect), Some((btex, _, _, _))) = (live_beautify_rect, &state.beautify_preview_tex) {
            ui.painter().rect_filled(
                draw_rect.expand(1.0),
                CornerRadius::same(10),
                Color32::from_rgba_unmultiplied(0, 0, 0, 90),
            );
            ui.painter().image(
                btex.id(),
                draw_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.painter().rect_stroke(
                draw_rect,
                CornerRadius::same(0),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 40)),
                StrokeKind::Outside,
            );
        } else if let (Some(img_rect), Some(sel), Some(session)) = (img_rect_opt, state.selection, &state.session) {
            let ann_clip = sel.intersect(stage_clip);
            if ann_clip.is_positive() {
                let clipped_painter = ui.painter().with_clip_rect(ann_clip);
                // Spotlight dark veil around focus boxes (painted BEFORE arrows/text/step tags so labels stay bright!)
                let spot_rects: Vec<Rect> = session
                    .annotations
                    .iter()
                    .filter_map(|ann| match ann {
                        Annotation::Spotlight { rect } if !rect.is_empty() => {
                            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, img_rect);
                            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, img_rect);
                            Some(Rect::from_two_pos(p0, p1))
                        }
                        _ => None,
                    })
                    .collect();
                if !spot_rects.is_empty() {
                    let veil = Color32::from_rgba_unmultiplied(0, 0, 0, 138);
                    if spot_rects.len() == 1 {
                        let sr = spot_rects[0].intersect(ann_clip);
                        clipped_painter.rect_filled(Rect::from_min_max(ann_clip.min, Pos2::new(ann_clip.right(), sr.top())), 0.0, veil);
                        clipped_painter.rect_filled(Rect::from_min_max(Pos2::new(ann_clip.left(), sr.bottom()), ann_clip.max), 0.0, veil);
                        clipped_painter.rect_filled(Rect::from_min_max(Pos2::new(ann_clip.left(), sr.top()), Pos2::new(sr.left(), sr.bottom())), 0.0, veil);
                        clipped_painter.rect_filled(Rect::from_min_max(Pos2::new(sr.right(), sr.top()), Pos2::new(ann_clip.right(), sr.bottom())), 0.0, veil);
                    } else {
                        let mut ys = vec![ann_clip.top(), ann_clip.bottom()];
                        for r in &spot_rects {
                            ys.push(r.top().clamp(ann_clip.top(), ann_clip.bottom()));
                            ys.push(r.bottom().clamp(ann_clip.top(), ann_clip.bottom()));
                        }
                        ys.sort_by(|a, b| a.total_cmp(b));
                        ys.dedup_by(|a, b| (*a - *b).abs() < 0.5);
                        for band in ys.windows(2) {
                            let (y0, y1) = (band[0], band[1]);
                            let ym = (y0 + y1) * 0.5;
                            let mut spans: Vec<(f32, f32)> = spot_rects
                                .iter()
                                .filter(|r| r.top() <= ym && r.bottom() >= ym)
                                .map(|r| (r.left().max(ann_clip.left()), r.right().min(ann_clip.right())))
                                .filter(|(a, b)| b > a)
                                .collect();
                            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
                            let mut cur = ann_clip.left();
                            for (a, b) in spans {
                                if a > cur {
                                    clipped_painter.rect_filled(Rect::from_min_max(Pos2::new(cur, y0), Pos2::new(a, y1)), 0.0, veil);
                                }
                                cur = cur.max(b);
                            }
                            if cur < ann_clip.right() {
                                clipped_painter.rect_filled(Rect::from_min_max(Pos2::new(cur, y0), Pos2::new(ann_clip.right(), y1)), 0.0, veil);
                            }
                        }
                    }
                    for sr in &spot_rects {
                        clipped_painter.rect_stroke(
                            *sr,
                            0.0,
                            Stroke::new(1.5, Color32::from_rgba_unmultiplied(255, 255, 255, 210)),
                            StrokeKind::Outside,
                        );
                    }
                }
                for (idx, ann) in session.annotations.iter().enumerate() {
                    if state.editing_text_index == Some(idx) {
                        continue;
                    }
                    paint_vector_annotation(&clipped_painter, ann, state, img_rect);
                }
            }
        }

        // Standalone Editor Top Floating Zoom/Navigation Bar + Interactive Right-Edge Vertical Scrollbar
        if state.is_standalone_image {
            let dims_opt = state
                .session
                .as_ref()
                .map(|s| (s.base_image.width, s.base_image.height));
            if let (Some(img_rect), Some((base_w, base_h))) = (img_rect_opt, dims_opt) {
                let disp_h = img_rect.height();
                if !showing_live_beautify && disp_h > stage_rect.height() + 4.0 {
                    let track_x = viewport_rect.right() - 16.0;
                    let track_r = Rect::from_min_max(
                        Pos2::new(track_x, stage_rect.top() + 4.0),
                        Pos2::new(track_x + 8.0, stage_rect.bottom() - 4.0),
                    );
                    let max_pan_y = (disp_h - stage_rect.height()) * 0.5 + 18.0;
                    // progress 0.0 = top of image, 1.0 = bottom of image
                    let progress = ((max_pan_y - state.editor_pan.y) / (max_pan_y * 2.0).max(1.0)).clamp(0.0, 1.0);
                    let thumb_h = ((stage_rect.height() / disp_h) * track_r.height()).clamp(36.0, track_r.height() * 0.85);
                    let thumb_top = track_r.top() + progress * (track_r.height() - thumb_h);
                    let thumb_r = Rect::from_min_size(
                        Pos2::new(track_r.left(), thumb_top),
                        Vec2::new(track_r.width(), thumb_h),
                    );

                    ui.painter().rect_filled(
                        track_r,
                        CornerRadius::same(4),
                        Color32::from_rgba_unmultiplied(255, 255, 255, 24),
                    );
                    let sb_resp = ui.interact(
                        track_r.expand2(Vec2::new(6.0, 0.0)),
                        ui.scope_id().with("nullshot_editor_scrollbar"),
                        Sense::click_and_drag(),
                    );
                    if sb_resp.dragged() || sb_resp.clicked() {
                        if let Some(pt) = sb_resp.interact_pointer_pos() {
                            let p_norm = ((pt.y - track_r.top() - thumb_h * 0.5)
                                / (track_r.height() - thumb_h).max(1.0))
                                .clamp(0.0, 1.0);
                            state.editor_pan.y = max_pan_y - p_norm * (max_pan_y * 2.0);
                            state.clamp_standalone_pan(viewport_rect);
                            state.sync_standalone_selection(viewport_rect);
                        }
                    }
                    ui.painter().rect_filled(
                        thumb_r,
                        CornerRadius::same(4),
                        if sb_resp.hovered() || sb_resp.dragged() {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 195)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 125)
                        },
                    );
                }

                // Bottom-right compact Zoom & Viewport Bar (pairs cleanly with bottom-left editing toolbar; zero top-notch clutter!)
                let crop_now = state.current_crop_physical(img_rect);
                let is_cropped = crop_now.x != 0
                    || crop_now.y != 0
                    || crop_now.width != base_w
                    || crop_now.height != base_h;
                let zoom_pct = (state.editor_zoom * 100.0).round() as i32;
                egui::Area::new(egui::Id::unique("nullshot_standalone_top_bar"))
                    .anchor(egui::Align2::RIGHT_BOTTOM, Vec2::new(-20.0, -18.0))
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
                            .inner_margin(egui::Margin::symmetric(10, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    ui.label(
                                        egui::RichText::new(format!("{} × {}", crop_now.width, crop_now.height))
                                            .monospace()
                                            .size(11.5)
                                            .color(p.text_secondary),
                                    )
                                    .on_hover_text(t("滚轮上下翻页 · ⌘滚轮缩放 · 空格拖拽画布", "Scroll to pan · ⌘+Scroll to zoom · Space to drag"));
                                    toolbar_divider(ui, &p);
                                    if sub_pill_chip(ui, "−", false, &p) {
                                        state.standalone_set_zoom_at(
                                            state.editor_zoom / 1.25,
                                            stage_rect.center(),
                                            viewport_rect,
                                        );
                                    }
                                    if sub_pill_chip(ui, &format!("{zoom_pct}%"), (state.editor_zoom - 1.0).abs() < 0.02, &p) {
                                        state.standalone_set_zoom_at(1.0, stage_rect.center(), viewport_rect);
                                    }
                                    if sub_pill_chip(ui, "+", false, &p) {
                                        state.standalone_set_zoom_at(
                                            state.editor_zoom * 1.25,
                                            stage_rect.center(),
                                            viewport_rect,
                                        );
                                    }
                                    toolbar_divider(ui, &p);
                                    if sub_pill_chip(ui, t("适应宽度", "Fit Width"), false, &p) {
                                        state.editor_zoom = state.standalone_fit_width_zoom(stage_rect);
                                        let disp_h = state.standalone_natural_size().y * state.editor_zoom;
                                        state.editor_pan = Vec2::new(
                                            0.0,
                                            (stage_rect.top() + 14.0 + disp_h * 0.5) - stage_rect.center().y,
                                        );
                                        state.clamp_standalone_pan(viewport_rect);
                                        state.sync_standalone_selection(viewport_rect);
                                    }
                                    if sub_pill_chip(ui, t("全览", "Fit All"), false, &p) {
                                        state.editor_zoom = state.standalone_fit_all_zoom(stage_rect);
                                        state.editor_pan = Vec2::ZERO;
                                        state.clamp_standalone_pan(viewport_rect);
                                        state.sync_standalone_selection(viewport_rect);
                                    }
                                    if is_cropped && sub_pill_chip(ui, t("重置裁剪", "Reset Crop"), false, &p) {
                                        state.standalone_crop = Some(PhysicalRect::new(
                                            0,
                                            0,
                                            base_w,
                                            base_h,
                                        ));
                                        state.sync_standalone_selection(viewport_rect);
                                    }
                                });
                            });
                    });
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
                        ToolKind::Line => {
                            ui.painter().line_segment([p0, p1], Stroke::new(state.stroke_width, c));
                        }
                        ToolKind::Arrow => {
                            paint_polished_arrow(ui.painter(), p0, p1, c, state.stroke_width);
                        }
                        ToolKind::Spotlight => {
                            ui.painter().rect_stroke(
                                live_r,
                                0.0,
                                Stroke::new(1.6, Color32::from_rgba_unmultiplied(255, 255, 255, 230)),
                                StrokeKind::Outside,
                            );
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
                                if mac_button(ui, t("确认", "Done"), MacBtnStyle::Primary, &p).clicked()
                                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                                {
                                    let txt = state.pending_text.trim().to_string();
                                    if let Some(edit_idx) = state.editing_text_index.take() {
                                        if let Some(session) = &mut state.session {
                                            if txt.is_empty() {
                                                session.remove_annotation(edit_idx);
                                                state.selected_annotation = None;
                                            } else if let Some(Annotation::Text { content, .. }) =
                                                session.annotations.get_mut(edit_idx)
                                            {
                                                *content = txt;
                                            }
                                        }
                                    } else if !txt.is_empty() {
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
                                if mac_button(ui, "×", MacBtnStyle::Ghost, &p).clicked()
                                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                                {
                                    state.editing_text_index = None;
                                    state.pending_text_pos = None;
                                }
                            });
                        });
                });
        }

        // ── Unified Pre-Record Floating Frosted Pill Toolbar (1:1 identical visual language to Screenshot Toolbar!) ──
        if state.record_setup_mode {
            if let Some(sel) = state.selection {
                let bar_w = 454.0f32;
                let bar_h = 37.0f32;
                let raw_x = (sel.left() + state.toolbar_drag_offset.x)
                    .clamp(14.0, (viewport_rect.right() - bar_w - 14.0).max(14.0));
                let below_y = sel.bottom() + 10.0;
                let base_y = if below_y + bar_h + 10.0 <= viewport_rect.bottom() {
                    below_y
                } else if sel.top() - bar_h - 10.0 >= 44.0 {
                    sel.top() - bar_h - 10.0
                } else {
                    (sel.bottom() - bar_h - 12.0).max(44.0)
                };
                let bar_pos = Pos2::new(
                    raw_x,
                    (base_y + state.toolbar_drag_offset.y)
                        .clamp(44.0, (viewport_rect.bottom() - bar_h - 10.0).max(44.0)),
                );

                let mut mic_btn_x = bar_pos.x + 150.0;
                let mut cam_btn_x = bar_pos.x + 194.0;
                let mut mouse_btn_x = bar_pos.x + 238.0;

                let bar_resp = egui::Area::new(egui::Id::unique("nullshot_prerecord_card"))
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
                                    ui.spacing_mut().item_spacing.x = 4.0;

                                    // Drag grip (same as screenshot toolbar)
                                    let (grip_r, grip_resp) =
                                        ui.allocate_exact_size(Vec2::new(15.0, 29.0), Sense::drag());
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

                                    // Unified flat capsule MP4 | GIF segmented switch
                                    egui::Frame::new()
                                        .fill(p.track_bg)
                                        .corner_radius(CornerRadius::same(7))
                                        .inner_margin(egui::Margin::same(2))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = 2.0;
                                                for (label, fmt) in [
                                                    ("MP4", RecordingFormat::Mp4),
                                                    ("GIF", RecordingFormat::Gif),
                                                ] {
                                                    let selected = state.record_setup.format == fmt;
                                                    let (r, resp) = ui.allocate_exact_size(
                                                        Vec2::new(42.0, 23.0),
                                                        Sense::click(),
                                                    );
                                                    if selected {
                                                        ui.painter().rect_filled(
                                                            r,
                                                            CornerRadius::same(5),
                                                            p.segment_active,
                                                        );
                                                        ui.painter().rect_stroke(
                                                            r,
                                                            CornerRadius::same(5),
                                                            Stroke::new(0.6, p.border),
                                                            StrokeKind::Inside,
                                                        );
                                                    } else if resp.hovered() {
                                                        ui.painter().rect_filled(
                                                            r,
                                                            CornerRadius::same(5),
                                                            p.pill_hover,
                                                        );
                                                    }
                                                    ui.painter().text(
                                                        r.center(),
                                                        egui::Align2::CENTER_CENTER,
                                                        label,
                                                        FontId::proportional(11.5),
                                                        if selected { p.text_primary } else { p.text_secondary },
                                                    );
                                                    if resp.clicked() {
                                                        state.record_setup.format = fmt;
                                                        state.record_format_choice = fmt;
                                                        if fmt == RecordingFormat::Gif
                                                            && matches!(
                                                                state.record_setup_menu,
                                                                RecordSetupMenu::Microphone | RecordSetupMenu::Camera
                                                            )
                                                        {
                                                            state.record_setup_menu = RecordSetupMenu::None;
                                                        }
                                                    }
                                                }
                                            });
                                        });

                                    toolbar_divider(ui, &p);

                                    let is_mp4 = state.record_setup.format == RecordingFormat::Mp4;

                                    // Control 1: System Audio (Speaker)
                                    let spk_on = is_mp4 && state.record_setup.capture_system_audio;
                                    if record_bar_icon_button(
                                        ui,
                                        IconKind::Speaker,
                                        spk_on,
                                        is_mp4,
                                        false,
                                        false,
                                        &p,
                                        if is_mp4 {
                                            t("系统音频（扬声器）", "System Audio")
                                        } else {
                                            t("GIF 格式不支持音频，请切换到 MP4", "GIF does not support audio")
                                        },
                                    )
                                    .clicked()
                                        && is_mp4
                                    {
                                        state.record_setup.capture_system_audio =
                                            !state.record_setup.capture_system_audio;
                                    }

                                    // Control 2: Microphone + device menu
                                    let mic_on = is_mp4 && state.record_setup.capture_microphone;
                                    let mic_resp = record_bar_icon_button(
                                        ui,
                                        IconKind::Mic,
                                        mic_on,
                                        is_mp4,
                                        true,
                                        state.record_setup_menu == RecordSetupMenu::Microphone,
                                        &p,
                                        t("左键开关麦克风；点右侧箭头选设备", "Toggle mic; click chevron for device"),
                                    );
                                    mic_btn_x = mic_resp.rect.left();
                                    if mic_resp.clicked() && is_mp4 {
                                        let clicked_chevron = mic_resp
                                            .interact_pointer_pos()
                                            .is_some_and(|pt| pt.x > mic_resp.rect.right() - 15.0);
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

                                    // Control 3: Camera PiP + device menu
                                    let camera_available = is_mp4 && !cfg!(target_os = "windows");
                                    let cam_on = camera_available && state.record_setup.capture_camera;
                                    let cam_resp = record_bar_icon_button(
                                        ui,
                                        IconKind::Camera,
                                        cam_on,
                                        camera_available,
                                        true,
                                        state.record_setup_menu == RecordSetupMenu::Camera,
                                        &p,
                                        if cfg!(target_os = "windows") {
                                            t("Windows 暂不支持摄像头画中画", "Camera PiP unavailable on Windows")
                                        } else {
                                            t("左键开关摄像头画中画；点右侧箭头配置", "Toggle camera PiP; click chevron for options")
                                        },
                                    );
                                    cam_btn_x = cam_resp.rect.left();
                                    if cam_resp.clicked() && camera_available {
                                        let clicked_chevron = cam_resp
                                            .interact_pointer_pos()
                                            .is_some_and(|pt| pt.x > cam_resp.rect.right() - 15.0);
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

                                    // Control 4: Cursor / Click Ripples / Keystrokes / Countdown menu
                                    let mouse_on = state.record_setup.show_cursor
                                        || state.record_setup.show_mouse_clicks
                                        || (!cfg!(target_os = "windows") && state.record_setup.show_keystrokes);
                                    let ms_resp = record_bar_icon_button(
                                        ui,
                                        IconKind::CursorClick,
                                        mouse_on,
                                        true,
                                        true,
                                        state.record_setup_menu == RecordSetupMenu::Mouse,
                                        &p,
                                        t("鼠标指针、点击光圈、按键提示与倒计时", "Cursor, ripples, keystrokes & countdown"),
                                    );
                                    mouse_btn_x = ms_resp.rect.left();
                                    if ms_resp.clicked() {
                                        state.record_setup_menu =
                                            if state.record_setup_menu == RecordSetupMenu::Mouse {
                                                RecordSetupMenu::None
                                            } else {
                                                RecordSetupMenu::Mouse
                                            };
                                    }

                                    toolbar_divider(ui, &p);

                                    // Primary Start Recording pill button (matches 29px toolbar height cleanly!)
                                    let (start_r, start_resp) =
                                        ui.allocate_exact_size(Vec2::new(92.0, 29.0), Sense::click());
                                    let start_bg = if start_resp.hovered() {
                                        Color32::from_rgb(218, 52, 42)
                                    } else {
                                        overlay_palette::APPLE_RED
                                    };
                                    ui.painter().rect_filled(start_r, CornerRadius::same(7), start_bg);
                                    ui.painter().circle_filled(
                                        Pos2::new(start_r.left() + 14.0, start_r.center().y),
                                        4.0,
                                        Color32::WHITE,
                                    );
                                    ui.painter().text(
                                        Pos2::new(start_r.left() + 24.0, start_r.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        t("开始录制", "Record"),
                                        FontId::proportional(12.0),
                                        Color32::WHITE,
                                    );
                                    if start_resp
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

                                    // Cancel button (same icon as screenshot toolbar)
                                    if tool_icon_button(ui, IconKind::Cancel, false, true, &p, t("取消 (Esc)", "Cancel (Esc)")).clicked() {
                                        outcome = OverlayOutcome::Cancelled;
                                    }
                                });
                            });
                    });

                let actual_bar = bar_resp.response.rect;

                // Dropdown popover for 麦克风 / 摄像头 / 鼠标设置 (opens cleanly below or above pill)
                if state.record_setup_menu != RecordSetupMenu::None {
                    let pop_w = 240.0;
                    let est_pop_h = match state.record_setup_menu {
                        RecordSetupMenu::Camera => 205.0,
                        RecordSetupMenu::Mouse => 155.0,
                        _ => 118.0,
                    };
                    let anchor_x = match state.record_setup_menu {
                        RecordSetupMenu::Microphone => mic_btn_x,
                        RecordSetupMenu::Camera => cam_btn_x,
                        RecordSetupMenu::Mouse => mouse_btn_x,
                        RecordSetupMenu::None => actual_bar.left(),
                    };
                    let pop_x = anchor_x.clamp(14.0, (viewport_rect.right() - pop_w - 14.0).max(14.0));
                    let pop_y = if actual_bar.bottom() + 6.0 + est_pop_h <= viewport_rect.bottom() - 8.0 {
                        actual_bar.bottom() + 6.0
                    } else {
                        (actual_bar.top() - est_pop_h - 6.0).max(44.0)
                    };
                    let pop_pos = Pos2::new(pop_x, pop_y);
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
                                                    if cfg!(target_os = "windows") {
                                                        ui.label(egui::RichText::new(t("暂不支持", "Unavailable")).size(11.5).color(p.text_muted));
                                                    } else {
                                                        mac_toggle(ui, &mut state.record_setup.show_keystrokes, &p);
                                                    }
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

        // ── Adaptive Frosted Pill Toolbar (PINNED rock-solid once editing starts — NEVER jumps!) ────
        if let (Some(sel), Some(_), Some(bar_pos)) = (state.selection, &state.session, active_toolbar_pos) {
            if !state.record_setup_mode {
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
                                    (IconKind::Text, ToolKind::Text, t("文字标注（双击可改字）", "Text (double-click to edit)")),
                                    (IconKind::StepTag, ToolKind::StepTag, t("序号标签", "Step Number")),
                                    (IconKind::Spotlight, ToolKind::Spotlight, t("聚光灯（压暗周围高亮重点）", "Spotlight (highlight focus area)")),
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
                                        state.show_beautify_panel = false;
                                        state.show_watermark_panel = false;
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
                                    t("防 AI 马赛克打码（无法被 AI 还原）", "Anti-AI Mosaic (cannot be reversed)"),
                                )
                                .clicked()
                                {
                                    if state.active_tool == ToolKind::FakeMosaic {
                                        state.active_tool = ToolKind::Select;
                                    } else {
                                        state.active_tool = ToolKind::FakeMosaic;
                                        state.redact_settings.mode = RedactionMode::FakeMosaic;
                                        state.show_beautify_panel = false;
                                        state.show_watermark_panel = false;
                                    }
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::SmartErase,
                                    state.active_tool == ToolKind::SmartErase,
                                    true,
                                    &p,
                                    t("背景无痕擦除（用周围底色覆盖）", "Smart Erase (covers with background color)"),
                                )
                                .clicked()
                                {
                                    if state.active_tool == ToolKind::SmartErase {
                                        state.active_tool = ToolKind::Select;
                                    } else {
                                        state.active_tool = ToolKind::SmartErase;
                                        state.redact_settings.mode = RedactionMode::SmartErase;
                                        state.show_beautify_panel = false;
                                        state.show_watermark_panel = false;
                                    }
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
                                    t("斜纹 / 纯色遮挡", "Striped / Solid Mask"),
                                )
                                .clicked()
                                {
                                    if matches!(
                                        state.active_tool,
                                        ToolKind::SolidRedact | ToolKind::SemanticMask | ToolKind::FrostedNoise
                                    ) {
                                        state.active_tool = ToolKind::Select;
                                    } else {
                                        state.active_tool = ToolKind::SemanticMask;
                                        state.redact_settings.mode = RedactionMode::SemanticMask;
                                        state.show_beautify_panel = false;
                                        state.show_watermark_panel = false;
                                    }
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::AutoShield,
                                    state.busy_status.is_some(),
                                    state.busy_status.is_none(),
                                    &p,
                                    t(
                                        "一键智能防 AI 打码（自动隐藏聊天头像/昵称 + Key/手机/邮箱/IP）",
                                        "One-Click Smart Auto-Redact (Chat Avatars/Nicknames + Keys, Phones, Emails, IPs)",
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
                                        state.wm_panel_drag_offset = Vec2::ZERO;
                                        state.show_beautify_panel = false;
                                    }
                                }
                                if tool_icon_button(
                                    ui,
                                    IconKind::Beautify,
                                    state.beautify.enabled,
                                    true,
                                    &p,
                                    if state.beautify.enabled {
                                        t(
                                            "美化外壳已开启（再次点击直接关闭）",
                                            "Beautify Frame ON (click again to turn off)",
                                        )
                                    } else {
                                        t(
                                            "开启美化外壳（高级渐变背景 + 玻璃外框 + 阴影）",
                                            "Enable Beautify Frame (Studio Backdrop + Glass Bezel + Shadow)",
                                        )
                                    },
                                )
                                .clicked()
                                {
                                    // Direct 1-click ON / 1-click OFF right from the toolbar!
                                    if state.beautify.enabled {
                                        state.beautify.enabled = false;
                                        state.show_beautify_panel = false;
                                    } else {
                                        state.active_tool = ToolKind::Select;
                                        state.selected_annotation = None;
                                        state.beautify.enabled = true;
                                        state.show_beautify_panel = true;
                                        state.show_watermark_panel = false;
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
                                let qr_active = state.show_ocr_panel && state.side_card_mode == SideCardMode::QrCode;
                                if tool_icon_button(ui, IconKind::QrCode, qr_active, true, &p, t("二维码 / 条码识别", "Scan QR / Barcode")).clicked() {
                                    if qr_active {
                                        state.show_ocr_panel = false;
                                    } else if let Some(session) = &state.session {
                                        let scan_img = img_rect_opt
                                            .map(|ir| session.base_image.crop(state.current_crop_physical(ir)))
                                            .filter(|im| im.width >= 8 && im.height >= 8)
                                            .unwrap_or_else(|| session.base_image.clone());
                                        state.side_card_mode = SideCardMode::QrCode;
                                        state.ocr_copied_at = None;
                                        match platform.detect_barcodes(&scan_img) {
                                            Ok(codes) if !codes.is_empty() => {
                                                let joined = codes
                                                    .iter()
                                                    .map(|c| c.payload.as_str())
                                                    .collect::<Vec<_>>()
                                                    .join("\n");
                                                state.qr_count = codes.len();
                                                state.barcode_summary = Some(joined.clone());
                                                state.ocr_text_joined = joined;
                                                state.show_ocr_panel = true;
                                                state.toast = None;
                                            }
                                            _ => {
                                                state.qr_count = 0;
                                                state.barcode_summary = None;
                                                state.ocr_text_joined.clear();
                                                state.show_ocr_panel = true;
                                                state.toast = None;
                                            }
                                        }
                                    }
                                }

                                toolbar_divider(ui, &p);

                                // Group 3: Prominent 滚动 / 录屏 / 提取文本 right inside the toolbar
                                let ocr_active = state.show_ocr_panel && state.side_card_mode == SideCardMode::Ocr;
                                if tool_labeled_button(
                                    ui,
                                    IconKind::Ocr,
                                    t("提取文本", "OCR"),
                                    ocr_active,
                                    None,
                                    &p,
                                    if cfg!(target_os = "macos") {
                                        t("离线 OCR 文本提取 (Apple Vision)", "Offline OCR Text Extraction (Apple Vision)")
                                    } else {
                                        t("离线 OCR 文本提取 (Windows OCR)", "Offline OCR Text Extraction (Windows OCR)")
                                    },
                                )
                                .clicked()
                                {
                                    if ocr_active {
                                        state.show_ocr_panel = false;
                                    } else {
                                        state.side_card_mode = SideCardMode::Ocr;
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
                                if tool_icon_button(ui, IconKind::Undo, false, can_undo, &p, if cfg!(target_os = "windows") { t("撤销 (Ctrl+Z)", "Undo (Ctrl+Z)") } else { t("撤销 (⌘Z)", "Undo (⌘Z)") }).clicked() {
                                    if let Some(session) = &mut state.session {
                                        session.undo();
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Redo, false, can_redo, &p, if cfg!(target_os = "windows") { t("重做 (Ctrl+Y)", "Redo (Ctrl+Y)") } else { t("重做 (⌘⇧Z)", "Redo (⌘⇧Z)") }).clicked() {
                                    if let Some(session) = &mut state.session {
                                        session.redo();
                                    }
                                }
                                if tool_icon_button(ui, IconKind::Save, false, true, &p, t("保存图片", "Save Image")).clicked() {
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
                                if tool_icon_button(ui, IconKind::Confirm, false, true, &p, t("复制图片 (Enter)", "Copy Image (Enter)")).clicked() {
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
                                                            t("已复制图片", "Copied image"),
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
                });

            // Independent Adaptive Frosted Sub-Option Pill (anchored cleanly above or below bar_pos — NEVER shifts bar_pos!)
            let show_sub_pill = !state.show_beautify_panel
                && !state.show_watermark_panel
                && (CaptureOverlayState::is_redaction_tool(state.active_tool)
                    || state.active_tool != ToolKind::Select);
            if show_sub_pill {
                let sub_y = if !state.is_standalone_image
                    && bar_pos.y + 44.0 + 38.0 <= viewport_rect.bottom() - 8.0
                {
                    bar_pos.y + 44.0
                } else {
                    (bar_pos.y - 40.0).max(8.0)
                };
                egui::Area::new(egui::Id::unique("nullshot_sub_toolbar"))
                    .fixed_pos(Pos2::new(bar_pos.x, sub_y))
                    .order(egui::Order::Foreground)
                    .show(&vp_ctx, |ui| {
                        if CaptureOverlayState::is_redaction_tool(state.active_tool) {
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
                                            (t("马赛克", "Mosaic"), ToolKind::FakeMosaic, RedactionMode::FakeMosaic),
                                            (t("背景擦除", "Erase"), ToolKind::SmartErase, RedactionMode::SmartErase),
                                            (t("磨砂", "Frosted"), ToolKind::FrostedNoise, RedactionMode::FrostedNoise),
                                            (t("斜纹遮挡", "Striped"), ToolKind::SemanticMask, RedactionMode::SemanticMask),
                                            (t("纯色块", "Solid"), ToolKind::SolidRedact, RedactionMode::SolidBlock),
                                        ] {
                                            let active = state.active_tool == tool;
                                            if sub_pill_chip(ui, lbl, active, &p) {
                                                state.active_tool = tool;
                                                state.redact_settings.mode = mode;
                                            }
                                        }

                                        toolbar_divider(ui, &p);

                                        ui.label(egui::RichText::new(t("贴合文字", "Snap Text")).size(11.5).color(p.text_secondary));
                                        mac_toggle(ui, &mut state.redact_settings.snap_to_ocr, &p);

                                        ui.add_space(4.0);
                                        ui.label(egui::RichText::new(t("隐藏字长", "Hide Length")).size(11.5).color(p.text_secondary));
                                        let mut jitter_on = state.redact_settings.length_jitter_px > 0;
                                        if mac_toggle(ui, &mut jitter_on, &p).changed() {
                                            state.redact_settings.length_jitter_px = if jitter_on { 48 } else { 0 };
                                        }
                                    });
                                });
                        } else {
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
                let sel_painter = ui.painter().with_clip_rect(stage_clip.expand(6.0));
                sel_painter.rect_stroke(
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
                    sel_painter.circle_filled(hp, 4.5, Color32::WHITE);
                    sel_painter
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

        // Compact Frosted Beautifier Popover (anchored cleanly BELOW toolbar when room, else clear to side/above — NEVER overlaps toolbar!)
        if state.show_beautify_panel && state.beautify.enabled {
            if let Some(bar_pos) = active_toolbar_pos {
                let panel_w = 336.0;
                let panel_h = 186.0;
                let default_x = (bar_pos.x + 280.0 - panel_w * 0.5)
                    .clamp(14.0, (viewport_rect.right() - panel_w - 14.0).max(14.0));
                let (px, py) = if !state.is_standalone_image
                    && bar_pos.y + 46.0 + panel_h + 10.0 <= viewport_rect.bottom()
                {
                    (default_x, bar_pos.y + 46.0)
                } else if let Some(br) = live_beautify_rect {
                    if br.right() + panel_w + 20.0 <= viewport_rect.right() {
                        (br.right() + 12.0, (bar_pos.y - panel_h - 10.0).max(14.0))
                    } else if br.left() - panel_w - 20.0 >= 14.0 {
                        (br.left() - panel_w - 12.0, (bar_pos.y - panel_h - 10.0).max(14.0))
                    } else {
                        (default_x, (bar_pos.y - panel_h - 10.0).max(14.0))
                    }
                } else {
                    (default_x, (bar_pos.y - panel_h - 10.0).max(14.0))
                };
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
                                let inner_w = panel_w - 24.0;
                                ui.set_width(inner_w);
                                // Frame style switcher: macOS Window | Glass Bezel | Clean Card | Shadow Only
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 26.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        for (style, lbl) in [
                                            (BeautifyFrameStyle::MacWindow, t("macOS 窗口", "macOS")),
                                            (BeautifyFrameStyle::GlassBezel, t("悬浮玻璃", "Glass")),
                                            (BeautifyFrameStyle::CleanCard, t("极简卡片", "Card")),
                                            (BeautifyFrameStyle::None, t("纯阴影", "Shadow")),
                                        ] {
                                            if sub_pill_chip(ui, lbl, state.beautify.frame_style == style, &p) {
                                                state.beautify.frame_style = style;
                                                state.beautify.enabled = true;
                                            }
                                        }
                                    },
                                );
                                ui.add_space(8.0);
                                // Visual studio wallpaper swatches (preview real silk-mesh palette colors at a glance!)
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 30.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let sw_w = ((inner_w - 8.0 * 5.0) / 6.0).floor().max(32.0);
                                        for bg in BeautifyBackground::ALL {
                                            let active = state.beautify.background == bg;
                                            let (c0, c1, c2) = bg.gradient_stops();
                                            let (r, resp) = ui.allocate_exact_size(
                                                Vec2::new(sw_w, 26.0),
                                                Sense::click(),
                                            );
                                            let base_col = Color32::from_rgb(c0[0], c0[1], c0[2]);
                                            let mid_col = Color32::from_rgb(c1[0], c1[1], c1[2]);
                                            let glow_col = Color32::from_rgba_unmultiplied(c2[0], c2[1], c2[2], 210);
                                            ui.painter().rect_filled(r, CornerRadius::same(7), base_col);
                                            ui.painter().rect_filled(
                                                Rect::from_min_max(
                                                    Pos2::new(r.left() + r.width() * 0.35, r.top()),
                                                    r.max,
                                                ),
                                                CornerRadius::same(7),
                                                Color32::from_rgba_unmultiplied(mid_col.r(), mid_col.g(), mid_col.b(), 210),
                                            );
                                            ui.painter().circle_filled(
                                                Pos2::new(r.right() - 7.0, r.top() + 7.0),
                                                9.0,
                                                glow_col,
                                            );
                                            ui.painter().rect_stroke(
                                                r,
                                                CornerRadius::same(7),
                                                if active {
                                                    Stroke::new(2.0, overlay_palette::APPLE_BLUE)
                                                } else if resp.hovered() {
                                                    Stroke::new(1.2, Color32::from_rgba_unmultiplied(255, 255, 255, 160))
                                                } else {
                                                    Stroke::new(0.8, p.border)
                                                },
                                                StrokeKind::Inside,
                                            );
                                            if resp.on_hover_text(beautify_bg_label(bg)).clicked() {
                                                state.beautify.background = bg;
                                                state.beautify.enabled = true;
                                            }
                                        }
                                    },
                                );
                                ui.add_space(8.0);
                                // Auto-Inset breathing padding toggle (makes tight crops look like pro studio mockups!)
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 22.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        mac_toggle(ui, &mut state.beautify.auto_inset, &p);
                                        let lw = ui.available_width().max(80.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(lw, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(t("自动内补白（呼吸感）", "Auto Breathing Inset"))
                                                        .size(11.5)
                                                        .color(p.text_secondary),
                                                );
                                            },
                                        );
                                    },
                                );
                                ui.add_space(5.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 22.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut pad = (state.beautify.padding_px as i32).clamp(1, 64);
                                        mac_slider(ui, &mut pad, 1, 64, " px", &p);
                                        state.beautify.padding_px = pad.clamp(1, 64) as u32;
                                        let lw = ui.available_width().max(60.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(lw, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(egui::RichText::new(t("留白", "Padding")).size(11.5).color(p.text_secondary));
                                            },
                                        );
                                    },
                                );
                                ui.add_space(4.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 22.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut rad = (state.beautify.corner_radius as i32).clamp(0, 16);
                                        mac_slider(ui, &mut rad, 0, 16, " px", &p);
                                        state.beautify.corner_radius = rad.clamp(0, 16) as u32;
                                        let lw = ui.available_width().max(60.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(lw, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(egui::RichText::new(t("圆角", "Radius")).size(11.5).color(p.text_secondary));
                                            },
                                        );
                                    },
                                );
                                ui.add_space(4.0);
                                ui.allocate_ui_with_layout(
                                    Vec2::new(inner_w, 22.0),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut sh = (state.beautify.shadow_strength * 100.0).round() as i32;
                                        mac_slider(ui, &mut sh, 0, 100, "%", &p);
                                        state.beautify.shadow_strength = (sh.clamp(0, 100) as f32) / 100.0;
                                        let lw = ui.available_width().max(60.0);
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(lw, 22.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.label(egui::RichText::new(t("阴影", "Shadow")).size(11.5).color(p.text_secondary));
                                            },
                                        );
                                    },
                                );
                            });
                    });
            }
        }

        // Compact Frosted Watermark Popover — smart non-overlapping placement (below toolbar, or docked beside
        // screenshot, or top-right for fullscreen EXIF FooterFrame) + draggable header so it NEVER hides the EXIF bar!
        if state.show_watermark_panel {
            if let Some(bar_pos) = active_toolbar_pos {
                let panel_w = 404.0;
                let panel_h = 276.0;
                let avoid_rect = live_beautify_rect
                    .or(live_wm_footer_box)
                    .or(state.selection)
                    .unwrap_or(stage_clip);
                let (base_px, base_py) = if !state.is_standalone_image
                    && bar_pos.y + 48.0 + panel_h <= viewport_rect.bottom() - 8.0
                {
                    // 1. Plenty of room cleanly BELOW the toolbar (0% occlusion)
                    (
                        (bar_pos.x + 260.0 - panel_w * 0.5)
                            .clamp(14.0, (viewport_rect.right() - panel_w - 14.0).max(14.0)),
                        bar_pos.y + 48.0,
                    )
                } else if avoid_rect.right() + 14.0 + panel_w <= viewport_rect.right() - 10.0 {
                    // 2. Dock cleanly to the RIGHT of the screenshot & EXIF bar (0% occlusion)
                    (
                        avoid_rect.right() + 14.0,
                        (avoid_rect.bottom() - panel_h)
                            .clamp(48.0, (bar_pos.y - panel_h - 10.0).max(48.0)),
                    )
                } else if avoid_rect.left() - 14.0 - panel_w >= viewport_rect.left() + 10.0 {
                    // 3. Dock cleanly to the LEFT of the screenshot & EXIF bar (0% occlusion)
                    (
                        avoid_rect.left() - 14.0 - panel_w,
                        (avoid_rect.bottom() - panel_h)
                            .clamp(48.0, (bar_pos.y - panel_h - 10.0).max(48.0)),
                    )
                } else if state.watermark.style == WatermarkStyle::FooterFrame || wm_footer_extra_h > 0.5 {
                    // 4a. Fullscreen / ultra-wide with EXIF FooterFrame: dock at TOP-RIGHT so the bottom EXIF bar stays 100% clear!
                    (
                        (viewport_rect.right() - panel_w - 16.0).max(14.0),
                        (stage_clip.top() + 16.0).max(48.0),
                    )
                } else {
                    // 4b. Fullscreen non-footer styles: dock above toolbar
                    (
                        (bar_pos.x + 260.0 - panel_w * 0.5)
                            .clamp(14.0, (viewport_rect.right() - panel_w - 14.0).max(14.0)),
                        (bar_pos.y - panel_h - 10.0).max(48.0),
                    )
                };
                let px = (base_px + state.wm_panel_drag_offset.x)
                    .clamp(10.0, (viewport_rect.right() - panel_w - 10.0).max(10.0));
                let py = (base_py + state.wm_panel_drag_offset.y)
                    .clamp(44.0, (viewport_rect.bottom() - panel_h - 10.0).max(44.0));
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
                                let hdr_resp = ui.horizontal(|ui| {
                                    ui.label(
                                        egui::RichText::new(t("抗 AI 水印与隐形溯源", "Anti-AI Watermark & Trace"))
                                            .size(12.5)
                                            .strong()
                                            .color(p.text_primary),
                                    );
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if mac_button(ui, t("收起", "Close"), MacBtnStyle::Ghost, &p).clicked() {
                                            state.show_watermark_panel = false;
                                        }
                                    });
                                });
                                let drag_zone = ui.interact(
                                    hdr_resp.response.rect.shrink2(Vec2::new(42.0, 0.0)),
                                    ui.scope_id().with("wm_popover_hdr_drag"),
                                    Sense::drag(),
                                );
                                if drag_zone.dragged() {
                                    state.wm_panel_drag_offset += drag_zone.drag_delta();
                                }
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
                                if !state.custom_watermark_presets.is_empty() {
                                    ui.add_space(5.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
                                        ui.label(
                                            egui::RichText::new(t("我的预设", "My Presets"))
                                                .size(10.5)
                                                .color(p.text_muted),
                                        );
                                        for cp in &state.custom_watermark_presets {
                                            let active = state.watermark.active_preset_id == cp.id;
                                            let btn = egui::Button::new(
                                                egui::RichText::new(&cp.name)
                                                    .size(11.0)
                                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                                            )
                                            .fill(if active { p.green } else { p.track_bg })
                                            .corner_radius(CornerRadius::same(6));
                                            if ui.add(btn).clicked() {
                                                state.watermark = cp.settings.clone();
                                                state.watermark.active_preset_id = cp.id.clone();
                                                state.toast = Some(format!(
                                                    "{}: {}",
                                                    t("已切换自定义水印", "Applied custom preset"),
                                                    cp.name
                                                ));
                                            }
                                        }
                                    });
                                }
                                ui.add_space(7.0);

                                // Visible & Blind dual switches
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("明水印", "Visible")).size(11.5).color(p.text_secondary));
                                    if mac_toggle(ui, &mut state.watermark.visible_enabled, &p).changed() {
                                        state.watermark.auto_visible_on_capture = state.watermark.visible_enabled;
                                    }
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
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 5.0);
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
                                        if sub_pill_chip(
                                            ui,
                                            if is_dark { t("深色栏", "Dark") } else { t("浅色栏", "Light") },
                                            false,
                                            &p,
                                        ) {
                                            state.watermark.footer_theme = if is_dark {
                                                FooterTheme::Light
                                            } else {
                                                FooterTheme::Dark
                                            };
                                        }
                                    } else if state.watermark.style == WatermarkStyle::ImageWatermark {
                                        let is_tiled = state.watermark.image_layout == ImageWatermarkLayout::Tiled;
                                        if sub_pill_chip(
                                            ui,
                                            if is_tiled { t("平铺", "Tiled") } else { t("单图", "Single") },
                                            false,
                                            &p,
                                        ) {
                                            state.watermark.image_layout = if is_tiled {
                                                ImageWatermarkLayout::Single
                                            } else {
                                                ImageWatermarkLayout::Tiled
                                            };
                                        }
                                    }
                                });
                                ui.add_space(6.0);

                                // Inline text template (hidden for pure PNG mode)
                                if state.watermark.style != WatermarkStyle::ImageWatermark {
                                    ui.horizontal(|ui| {
                                        ui.label(egui::RichText::new(t("文案", "Text")).size(11.5).color(p.text_secondary));
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.watermark.text_template)
                                                .desired_width(292.0)
                                                .hint_text(t(
                                                    "支持 {{user}} {{date}} {{time}} {{id}}",
                                                    "Vars: {{user}} {{date}} {{time}} {{id}}",
                                                )),
                                        );
                                    });
                                    ui.add_space(5.0);
                                }

                                // Unified Size row (available for ALL styles: PNG scale for PNG/Logo modes, font size for text modes!)
                                let uses_png_scale = state.watermark.style == WatermarkStyle::ImageWatermark
                                    || (matches!(
                                        state.watermark.style,
                                        WatermarkStyle::CornerStamp | WatermarkStyle::FooterFrame
                                    ) && state.watermark.logo_path.is_some());
                                ui.horizontal(|ui| {
                                    if uses_png_scale {
                                        ui.label(
                                            egui::RichText::new(if state.watermark.style == WatermarkStyle::ImageWatermark {
                                                t("大小", "Scale")
                                            } else {
                                                t("图标大小", "Logo Size")
                                            })
                                            .size(11.5)
                                            .color(p.text_secondary),
                                        );
                                        let mut sc = (state.watermark.logo_scale * 100.0).round() as i32;
                                        mac_slider(ui, &mut sc, 25, 250, "%", &p);
                                        state.watermark.logo_scale = sc as f32 / 100.0;
                                    } else {
                                        ui.label(egui::RichText::new(t("字号", "Size")).size(11.5).color(p.text_secondary));
                                        let mut fs = state.watermark.font_size.round() as i32;
                                        mac_slider(ui, &mut fs, 12, 48, " px", &p);
                                        state.watermark.font_size = fs as f32;
                                    }
                                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        if mac_button(ui, t("上传 PNG…", "Upload PNG…"), MacBtnStyle::Secondary, &p).clicked()
                                            && state.wm_logo_pick_rx.is_none()
                                        {
                                            let switch_to_png = state.watermark.style == WatermarkStyle::AntiAiTiled;
                                            let (tx, rx) = mpsc::channel();
                                            let ctx_c = vp_ctx.clone();
                                            state.wm_logo_pick_rx = Some(rx);
                                            platform.pick_image_file_above_overlay(
                                                t("选择 PNG 水印图片", "Select PNG Watermark Image"),
                                                Box::new(move |picked| {
                                                    let _ = tx.send((picked, switch_to_png));
                                                    ctx_c.request_repaint();
                                                }),
                                            );
                                        }
                                    });
                                });
                                ui.add_space(5.0);
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(t("透明度", "Opacity")).size(11.5).color(p.text_secondary));
                                    let mut pct = (state.watermark.opacity * 100.0).round() as i32;
                                    mac_slider(ui, &mut pct, 8, 100, "%", &p);
                                    state.watermark.opacity = pct as f32 / 100.0;
                                });
                            });
                    });
            }
        }

        // Unified OCR & QR/Barcode Frosted Side-Card — docked cleanly next to the right edge of the screenshot!
        if state.show_ocr_panel {
            let is_qr_mode = state.side_card_mode == SideCardMode::QrCode;
            let line_count = state.session.as_ref().map_or(0, |s| s.ocr_blocks.len());
            let card_w = 340.0f32;
            let visible_anchor = state
                .selection
                .map(|s| s.intersect(stage_clip))
                .filter(|r| r.is_positive())
                .or(state.selection)
                .unwrap_or(stage_clip);
            let max_card_h = (viewport_rect.height() - 156.0).clamp(240.0, 520.0);
            let card_h = if is_qr_mode {
                visible_anchor.height().clamp(210.0, 320.0)
            } else {
                visible_anchor.height().clamp(260.0, max_card_h)
            };

            // Preferred: right beside screenshot right edge; fallback: left edge or right edge of screen
            let margin = 14.0;
            let base_x = if visible_anchor.right() + margin + card_w <= viewport_rect.right() - margin {
                visible_anchor.right() + margin
            } else if visible_anchor.left() - margin - card_w >= viewport_rect.left() + margin {
                visible_anchor.left() - margin - card_w
            } else {
                (viewport_rect.right() - card_w - 22.0).max(margin)
            };
            let base_y = visible_anchor
                .top()
                .clamp(48.0, (viewport_rect.bottom() - card_h - 104.0).max(48.0));
            let card_pos = Pos2::new(
                (base_x + state.ocr_panel_drag_offset.x)
                    .clamp(12.0, (viewport_rect.right() - card_w - 12.0).max(12.0)),
                (base_y + state.ocr_panel_drag_offset.y)
                    .clamp(44.0, (viewport_rect.bottom() - card_h - 16.0).max(44.0)),
            );

            let area_resp = egui::Area::new(egui::Id::unique("nullshot_ocr_side_card"))
                .fixed_pos(card_pos)
                .order(egui::Order::Foreground)
                .show(&vp_ctx, |ui| {
                    egui::Frame::new()
                        .fill(p.pill_bg)
                        .corner_radius(CornerRadius::same(13))
                        .stroke(Stroke::new(0.9, p.pill_border))
                        .shadow(Shadow {
                            offset: [0, 10],
                            blur: 28,
                            spread: 0,
                            color: Color32::from_rgba_unmultiplied(0, 0, 0, 56),
                        })
                        .inner_margin(egui::Margin::symmetric(14, 12))
                        .show(ui, |ui| {
                            ui.set_width(card_w - 28.0);

                            // 1. Sleek Draggable Header (Icon + Title + Count Badge + Circular Close)
                            let hdr_resp = ui.horizontal(|ui| {
                                let (ic_r, _) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::hover());
                                draw_icon(
                                    ui.painter(),
                                    ic_r,
                                    if is_qr_mode { IconKind::QrCode } else { IconKind::Ocr },
                                    p.accent,
                                );
                                ui.add_space(2.0);
                                ui.label(
                                    egui::RichText::new(if is_qr_mode {
                                        t("二维码 / 条码识别", "QR / Barcode")
                                    } else {
                                        t("提取文本", "Extracted Text")
                                    })
                                    .size(13.5)
                                    .strong()
                                    .color(p.text_primary),
                                );
                                let count_txt = if is_qr_mode {
                                    match current_lang() {
                                        Lang::Zh => format!("{} 个", state.qr_count),
                                        Lang::En => format!("{} found", state.qr_count),
                                    }
                                } else {
                                    match current_lang() {
                                        Lang::Zh => format!("{line_count} 行"),
                                        Lang::En => format!("{line_count} lines"),
                                    }
                                };
                                egui::Frame::new()
                                    .fill(p.track_bg)
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            egui::RichText::new(count_txt)
                                                .size(10.5)
                                                .color(p.text_secondary),
                                        );
                                    });

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let (cls_r, cls_resp) =
                                        ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                                    if cls_resp.hovered() {
                                        ui.painter().circle_filled(cls_r.center(), 11.0, p.row_hover);
                                    }
                                    ui.painter().text(
                                        cls_r.center(),
                                        egui::Align2::CENTER_CENTER,
                                        "×",
                                        FontId::proportional(14.5),
                                        if cls_resp.hovered() {
                                            p.text_primary
                                        } else {
                                            p.text_muted
                                        },
                                    );
                                    if cls_resp.on_hover_text(t("关闭", "Close")).clicked() {
                                        state.show_ocr_panel = false;
                                    }
                                });
                            });
                            let drag_zone = ui.interact(
                                hdr_resp.response.rect.shrink2(Vec2::new(26.0, 0.0)),
                                ui.scope_id().with("ocr_card_hdr_drag"),
                                Sense::drag(),
                            );
                            if drag_zone.dragged() {
                                state.ocr_panel_drag_offset += drag_zone.drag_delta();
                            }

                            ui.add_space(8.0);
                            let sep_y = ui.cursor().min.y;
                            ui.painter().line_segment(
                                [
                                    Pos2::new(ui.min_rect().left(), sep_y),
                                    Pos2::new(ui.min_rect().right(), sep_y),
                                ],
                                Stroke::new(0.7, p.border),
                            );
                            ui.add_space(8.0);

                            // 2. Clean Recessed Text Canvas (Selectable, Editable, Smooth Scrolling, Zero Ugly Border)
                            let body_h = (card_h - 102.0).max(96.0);
                            egui::Frame::new()
                                .fill(p.track_bg)
                                .corner_radius(CornerRadius::same(9))
                                .stroke(Stroke::new(0.7, p.border))
                                .inner_margin(egui::Margin::symmetric(10, 8))
                                .show(ui, |ui| {
                                    ui.set_min_height(body_h);
                                    if state.ocr_text_joined.is_empty() {
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(ui.available_width(), body_h),
                                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(if is_qr_mode {
                                                        t("选区内未检测到二维码 / 条码", "No QR / barcode found in selection")
                                                    } else {
                                                        t("选区内未识别到文字", "No text detected in selection")
                                                    })
                                                    .size(12.5)
                                                    .color(p.text_muted),
                                                );
                                            },
                                        );
                                    } else {
                                        egui::ScrollArea::vertical()
                                            .auto_shrink([false, false])
                                            .max_height(body_h)
                                            .show(ui, |ui| {
                                                ui.add(
                                                    egui::TextEdit::multiline(&mut state.ocr_text_joined)
                                                        .frame(egui::Frame::NONE)
                                                        .font(FontId::proportional(13.0))
                                                        .text_color(p.text_primary)
                                                        .desired_width(f32::INFINITY),
                                                );
                                            });
                                    }
                                });

                            ui.add_space(10.0);

                            // 3. Refined Footer Actions (Apple Vision caption + Join Lines [OCR] + Primary Copy Button)
                            let just_copied = state
                                .ocr_copied_at
                                .is_some_and(|t0| t0.elapsed() < Duration::from_secs(2));
                            if just_copied {
                                vp_ctx.request_repaint_after(Duration::from_millis(250));
                            }
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(if cfg!(target_os = "macos") {
                                        t("Apple Vision · 本地离线", "Apple Vision · Offline")
                                    } else {
                                        t("Windows OCR · 本地离线", "Windows OCR · Offline")
                                    })
                                        .size(10.5)
                                        .color(p.text_muted),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let copy_bg = if just_copied {
                                        overlay_palette::APPLE_GREEN
                                    } else {
                                        p.accent
                                    };
                                    let copy_lbl = if just_copied {
                                        t("已复制 ✓", "Copied ✓")
                                    } else if is_qr_mode {
                                        t("复制内容", "Copy")
                                    } else {
                                        t("复制全部", "Copy All")
                                    };
                                    let copy_btn = egui::Button::new(
                                        egui::RichText::new(copy_lbl)
                                            .size(12.0)
                                            .strong()
                                            .color(Color32::WHITE),
                                    )
                                    .fill(copy_bg)
                                    .corner_radius(CornerRadius::same(7))
                                    .min_size(Vec2::new(78.0, 27.0));
                                    if ui
                                        .add_enabled(!state.ocr_text_joined.is_empty(), copy_btn)
                                        .clicked()
                                    {
                                        if platform.copy_text_to_clipboard(&state.ocr_text_joined).is_ok() {
                                            let msg = if is_qr_mode {
                                                t("已复制二维码内容", "Copied QR payload").to_string()
                                            } else {
                                                t("已复制全部 OCR 文本", "Copied all OCR text").to_string()
                                            };
                                            match state.ocr_copy_action {
                                                OcrCopyAction::KeepOpen => {
                                                    state.ocr_copied_at = Some(Instant::now());
                                                    state.toast = Some(msg);
                                                }
                                                OcrCopyAction::CloseOcrPanel => {
                                                    state.show_ocr_panel = false;
                                                    state.toast = Some(msg);
                                                }
                                                OcrCopyAction::ExitCapture => {
                                                    state.show_ocr_panel = false;
                                                    outcome = OverlayOutcome::CopiedText { message: msg };
                                                }
                                            }
                                        }
                                    }

                                    if !is_qr_mode {
                                        let join_btn = egui::Button::new(
                                            egui::RichText::new(t("合并换行", "Join Lines"))
                                                .size(11.5)
                                                .color(p.text_secondary),
                                        )
                                        .fill(p.track_bg)
                                        .stroke(Stroke::new(0.7, p.border))
                                        .corner_radius(CornerRadius::same(7))
                                        .min_size(Vec2::new(66.0, 27.0));
                                        if ui
                                            .add_enabled(state.ocr_text_joined.contains('\n'), join_btn)
                                            .on_hover_text(t("将多行识别结果合并为连续段落", "Merge line breaks into a single paragraph"))
                                            .clicked()
                                        {
                                            let joined = state
                                                .ocr_text_joined
                                                .lines()
                                                .map(str::trim)
                                                .filter(|l| !l.is_empty())
                                                .collect::<Vec<_>>()
                                                .join(" ");
                                            state.ocr_text_joined = joined;
                                        }
                                    }
                                });
                            });
                        });
                });
            state.ocr_panel_rect = Some(area_resp.response.rect);
        } else {
            state.ocr_panel_rect = None;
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
            let banner_y = if state.session.is_none() {
                94.0
            } else if state.is_standalone_image {
                64.0
            } else {
                54.0
            };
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

