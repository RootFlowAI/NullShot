use crate::config::{
    AppConfig, default_downloads_dir, display_short_path, open_folder_in_file_manager,
    reveal_file_in_file_manager,
};
use crate::icons::{IconKind, draw_icon};
use crate::overlay::{
    CaptureIntent, CaptureOverlayState, OverlayOutcome, RecordSetupSettings, RedactionUiSettings,
    show_capture_overlay,
};
use crate::pin_window::{PinWindow, show_pin_window};
use crate::recorder_hud::{ActiveRecordingHud, RecordHudAction, show_recording_hud};
use crate::scroll_capture::{ActiveScrollSession, ScrollHudAction, show_scroll_hud};
use crate::theme::{
    Appearance, AppearancePreference, Palette, apply_global_style, inset_divider, inset_group,
    mac_slider, mac_toggle, resolve_appearance, segmented_control, setting_row,
};
use crate::tray_hotkeys::{
    AppCommand, HotkeyCaptureEvent, HotkeyConfig, HotkeySlot, TrayAndHotkeys, poll_hotkey_capture,
};
use core_redact::{RedactionMode, RedactionOptions, RedactionRegion, render_redaction_patch};
use core_watermark::{
    BlindWatermarkResult, FooterTheme, ImageWatermarkLayout, MAX_BLIND_PAYLOAD_BYTES,
    WatermarkAnchor, WatermarkBadgeStyle, WatermarkContext, WatermarkSettings, WatermarkStyle,
    apply_visible_watermark, builtin_presets, expand_template, extract_blind_watermark_from_file,
    render_recording_watermark_overlay,
};
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2, ViewportCommand,
};
use platform_api::{PhysicalRect, PlatformBackend, RecordingConfig, RecordingFormat, RgbaImage};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tracing::info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Redaction,
    Watermark,
    Recording,
    General,
}

struct ForensicDecodeMsg {
    file_name: String,
    result: Result<Option<BlindWatermarkResult>, String>,
    elapsed_ms: u128,
}

pub struct NullShotApp {
    platform: Arc<dyn PlatformBackend>,
    tray_hotkeys: TrayAndHotkeys,
    appearance_pref: AppearancePreference,
    appearance: Appearance,
    active_tab: NavTab,
    hub_visible: bool,
    quitting: bool,
    close_to_tray: bool,
    hotkeys: HotkeyConfig,
    recording_hotkey: Option<HotkeySlot>,
    overlay: Option<CaptureOverlayState>,
    pins: Vec<PinWindow>,
    next_pin_id: u64,
    next_session_seq: u64,
    cleanup_frames: u8,
    scroll_session: Option<ActiveScrollSession>,
    recording_hud: Option<ActiveRecordingHud>,
    default_redact: RedactionUiSettings,
    watermark: WatermarkSettings,
    record_fps: u32,
    record_setup: RecordSetupSettings,
    save_dir: PathBuf,
    last_message: String,
    recent_outputs: Vec<String>,
    /// Live miniature visual preview of the currently selected Anti-AI redaction mode.
    preview_cache_key: Option<(RedactionMode, u32)>,
    preview_tex: Option<TextureHandle>,
    /// Live miniature preview of the watermark settings in the Watermark tab.
    wm_preview_hash: u64,
    wm_preview_tex: Option<(TextureHandle, u32, u32)>,
    /// Non-blocking background blind-watermark forensic decoder state.
    forensic_rx: Option<mpsc::Receiver<ForensicDecodeMsg>>,
    forensic_busy: bool,
    forensic_last_file: Option<String>,
    forensic_last_ms: u128,
    forensic_result: Option<Result<Option<BlindWatermarkResult>, String>>,
}

impl NullShotApp {
    pub fn new(cc: &eframe::CreationContext<'_>, platform: Arc<dyn PlatformBackend>) -> Self {
        let cfg = AppConfig::load();
        let appearance_pref = cfg.appearance_enum();
        let appearance = resolve_appearance(appearance_pref, &cc.egui_ctx);
        apply_global_style(&cc.egui_ctx, appearance);
        let tray_hotkeys = TrayAndHotkeys::init(cc.egui_ctx.clone(), &cfg.hotkeys);

        // Handle macOS Dock icon click / `open NullShot.app` reopen while hidden in menu bar!
        let reopen_tx = tray_hotkeys.tx.clone();
        let reopen_ctx = cc.egui_ctx.clone();
        platform.register_reopen_handler(Box::new(move || {
            let _ = reopen_tx.send(AppCommand::ShowHub);
            reopen_ctx.request_repaint();
        }));

        // Silent background pre-warm of Apple Vision Neural Engine (both Stage-1 detector AND Stage-2
        // CJK+EN Accurate recognizer + Fast EN recognizer). Must contain real rendered text, otherwise
        // Stage 1 exits early on blank images and never compiles the Stage 2 ANE recognizer!
        let warm_platform = platform.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            let base = RgbaImage::from_solid(180, 48, [252, 252, 254, 255]);
            let mut prep = core_engine::CaptureSession::new(base);
            prep.push_annotation(core_engine::Annotation::Text {
                x: 10.0,
                y: 8.0,
                content: "NullShot 123".into(),
                color: [18, 22, 30, 255],
                font_size: 24.0,
            });
            let warm_img = prep.render_flattened(false);
            let _ = warm_platform.recognize_text(&warm_img);
            let _ = warm_platform.recognize_text_fast(&warm_img);
        });

        let default_redact = cfg.to_redact_settings();
        Self {
            platform,
            tray_hotkeys,
            appearance_pref,
            appearance,
            active_tab: NavTab::Redaction,
            hub_visible: true,
            quitting: false,
            close_to_tray: cfg.close_to_tray,
            hotkeys: cfg.hotkeys,
            recording_hotkey: None,
            overlay: None,
            pins: Vec::new(),
            next_pin_id: 1,
            next_session_seq: 1,
            cleanup_frames: 0,
            scroll_session: None,
            recording_hud: None,
            default_redact,
            watermark: cfg.watermark,
            record_fps: cfg.record_fps,
            record_setup: RecordSetupSettings {
                format: cfg.record_format,
                capture_system_audio: cfg.record_audio,
                capture_microphone: cfg.record_mic,
                microphone_device_id: cfg.record_mic_id,
                capture_camera: cfg.record_camera,
                camera_device_id: cfg.record_camera_id,
                camera_pip_scale: cfg.record_camera_pip_scale.clamp(0.14, 0.48),
                show_cursor: cfg.record_show_cursor,
                show_mouse_clicks: cfg.record_show_clicks,
            },
            save_dir: cfg.save_dir,
            last_message: "就绪 · 关闭窗口后自动常驻菜单栏".into(),
            recent_outputs: Vec::new(),
            preview_cache_key: None,
            preview_tex: None,
            wm_preview_hash: 0,
            wm_preview_tex: None,
            forensic_rx: None,
            forensic_busy: false,
            forensic_last_file: None,
            forensic_last_ms: 0,
            forensic_result: None,
        }
    }

    fn persist_config(&self) {
        let mut cfg = AppConfig {
            save_dir: self.save_dir.clone(),
            appearance_pref: String::new(),
            redact_mode: self.default_redact.mode,
            redact_block_size: self.default_redact.block_size,
            redact_safe_padding_px: self.default_redact.safe_padding_px,
            redact_snap_to_ocr: self.default_redact.snap_to_ocr,
            redact_length_jitter_px: self.default_redact.length_jitter_px,
            record_format: self.record_setup.format,
            record_fps: self.record_fps,
            record_audio: self.record_setup.capture_system_audio,
            record_mic: self.record_setup.capture_microphone,
            record_mic_id: self.record_setup.microphone_device_id.clone(),
            record_camera: self.record_setup.capture_camera,
            record_camera_id: self.record_setup.camera_device_id.clone(),
            record_camera_pip_scale: self.record_setup.camera_pip_scale,
            record_show_cursor: self.record_setup.show_cursor,
            record_show_clicks: self.record_setup.show_mouse_clicks,
            watermark: self.watermark.clone(),
            close_to_tray: self.close_to_tray,
            hotkeys: self.hotkeys.clone(),
        };
        cfg.set_appearance_enum(self.appearance_pref);
        cfg.save();
    }

    fn hide_hub_to_tray(&mut self, ctx: &egui::Context) {
        self.cancel_hotkey_recording();
        self.hub_visible = false;
        ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        self.platform.set_dock_icon_visible(false);
    }

    fn show_hub_window(&mut self, ctx: &egui::Context) {
        self.hub_visible = true;
        self.platform.set_dock_icon_visible(true);
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        self.platform.show_main_window();
        ctx.request_repaint();
    }

    fn quit_app(&mut self, ctx: &egui::Context) {
        if self.quitting {
            return;
        }
        self.quitting = true;
        self.cancel_hotkey_recording();
        if let Some(s) = self.scroll_session.take() {
            s.cancel();
        }
        if self.recording_hud.take().is_some() {
            self.platform.hide_native_recording_hud();
            let _ = self.platform.stop_recording();
        }
        self.persist_config();
        if !self.hub_visible {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        }
        ctx.send_viewport_cmd(ViewportCommand::Close);
        // Watchdog fallback: if macOS holds the hidden winit event loop, ensure process exits cleanly.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(350));
            std::process::exit(0);
        });
    }

    fn begin_hotkey_recording(&mut self, slot: HotkeySlot) {
        self.recording_hotkey = Some(slot);
        self.tray_hotkeys.suspend_hotkeys();
        self.last_message = format!(
            "请按下「{}」的新快捷键（Esc 取消 · Backspace 清除）",
            slot.title()
        );
    }

    fn cancel_hotkey_recording(&mut self) {
        if self.recording_hotkey.take().is_some() {
            let _ = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
        }
    }

    fn handle_hotkey_recording(&mut self, ctx: &egui::Context) {
        let Some(slot) = self.recording_hotkey else {
            return;
        };
        if !self.hub_visible || self.active_tab != NavTab::General {
            self.cancel_hotkey_recording();
            return;
        }
        match poll_hotkey_capture(ctx) {
            HotkeyCaptureEvent::None => {}
            HotkeyCaptureEvent::Cancel => {
                self.cancel_hotkey_recording();
                self.last_message = "已取消修改快捷键".into();
            }
            HotkeyCaptureEvent::Clear => {
                self.recording_hotkey = None;
                self.hotkeys.set(slot, None);
                let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                self.persist_config();
                self.last_message = if errs.is_empty() {
                    format!("已清除「{}」的全局快捷键", slot.title())
                } else {
                    errs.join("；")
                };
            }
            HotkeyCaptureEvent::NeedsModifier => {
                self.last_message =
                    "全局快捷键需搭配 ⌘ / ⌃ / ⌥ 修饰键，或直接使用 F1–F12 功能键".into();
            }
            HotkeyCaptureEvent::Captured(spec) => {
                self.recording_hotkey = None;
                let label = spec.display_label();
                let displaced = self.hotkeys.set(slot, Some(spec));
                let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                self.persist_config();
                if !errs.is_empty() {
                    self.last_message = errs.join("；");
                } else if let Some(prev) = displaced {
                    self.last_message = format!(
                        "已将「{}」快捷键设为 {}（原「{}」已清空）",
                        slot.title(),
                        label,
                        prev.title()
                    );
                } else {
                    self.last_message = format!("已将「{}」快捷键设为 {}", slot.title(), label);
                }
            }
        }
    }

    fn push_history(&mut self, msg: String) {
        self.last_message = msg.clone();
        self.recent_outputs.insert(0, msg);
        self.recent_outputs.truncate(6);
    }

    fn alloc_seq(&mut self) -> u64 {
        let id = self.next_session_seq;
        self.next_session_seq += 1;
        id
    }

    fn has_active_child_viewports(&self) -> bool {
        self.overlay.is_some()
            || !self.pins.is_empty()
            || self.scroll_session.is_some()
            || self.recording_hud.as_ref().is_some_and(|h| !h.native_mode)
            || self.cleanup_frames > 0
    }

    fn close_child_viewport(&mut self, ctx: &egui::Context, vp_id: egui::ViewportId) {
        ctx.send_viewport_cmd_to(vp_id, ViewportCommand::Visible(false));
        self.cleanup_frames = 3;
        ctx.request_repaint();
    }

    fn launch_capture(&mut self, ctx: &egui::Context, intent: CaptureIntent) {
        // Close any lingering previous overlay cleanly first
        if let Some(prev) = self.overlay.take() {
            self.close_child_viewport(ctx, prev.viewport_id);
        }
        if !self.platform.check_screen_permission() {
            self.platform.request_screen_permission();
            self.last_message = "请在系统设置中授予 NullShot 屏幕录制权限".into();
            return;
        }
        let displays = match self.platform.displays() {
            Ok(d) if !d.is_empty() => d,
            Ok(_) => {
                self.last_message = "未检测到可用显示器".into();
                return;
            }
            Err(e) => {
                self.last_message = format!("获取显示器失败: {e}");
                return;
            }
        };
        let target_display = displays
            .iter()
            .find(|d| d.is_primary)
            .cloned()
            .unwrap_or_else(|| displays[0].clone());

        let windows = self.platform.windows().unwrap_or_default();
        let seq = self.alloc_seq();
        // Zero up-front full-screen capture! Opens a 100% live transparent selector (< 15ms, 0 MB image RAM).
        self.overlay = Some(CaptureOverlayState::new_live_selector(
            seq,
            target_display,
            windows,
            intent,
            self.default_redact.clone(),
            self.watermark.clone(),
            self.record_setup.clone(),
            self.save_dir.clone(),
        ));
        self.platform.enhance_overlay_windows();
        self.platform.activate_app();
        if !self.hub_visible {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        ctx.request_repaint();
    }

    fn default_recording_path(&self, format: RecordingFormat) -> PathBuf {
        let ext = match format {
            RecordingFormat::Mp4 => "mp4",
            RecordingFormat::Gif => "gif",
        };
        let fname = format!(
            "NullShot_Rec_{}.{}",
            chrono::Local::now().format("%Y%m%d_%H%M%S"),
            ext
        );
        let _ = std::fs::create_dir_all(&self.save_dir);
        self.save_dir.join(&fname)
    }

    fn stop_active_recording(&mut self, ctx: &egui::Context) {
        if let Some(hud) = self.recording_hud.take() {
            let st_before = self.platform.recording_status();
            if hud.native_mode {
                self.platform.hide_native_recording_hud();
            } else {
                self.close_child_viewport(ctx, hud.viewport_id);
                self.close_child_viewport(ctx, hud.frame_viewport_id);
            }
            match self.platform.stop_recording() {
                Ok(path) => {
                    if !self.platform.show_recording_done_panel(
                        &path,
                        hud.format,
                        st_before.elapsed_ms,
                    ) {
                        reveal_file_in_file_manager(&path);
                    }
                    self.push_history(format!("录屏已保存: {}", path.display()));
                }
                Err(e) => {
                    self.last_message = format!("停止录屏失败: {e}");
                }
            }
        }
    }

    fn toggle_pause_recording(&mut self) {
        if self.recording_hud.is_some() {
            let st = self.platform.recording_status();
            if st.is_paused {
                let _ = self.platform.resume_recording();
            } else {
                let _ = self.platform.pause_recording();
            }
            let updated = self.platform.recording_status();
            self.platform.update_native_recording_hud(
                updated.elapsed_ms,
                updated.frames_written,
                updated.is_paused,
            );
        }
    }

    fn process_commands(&mut self, ctx: &egui::Context) {
        while let Ok(cmd) = self.tray_hotkeys.rx.try_recv() {
            match cmd {
                AppCommand::StartCapture => self.launch_capture(ctx, CaptureIntent::Standard),
                AppCommand::StartQuickOcr => self.launch_capture(ctx, CaptureIntent::QuickOcr),
                AppCommand::StartScrollCapture => self.launch_capture(ctx, CaptureIntent::ScrollCapture),
                AppCommand::StartRecordMp4 => {
                    if self.recording_hud.is_some() {
                        self.stop_active_recording(ctx);
                    } else {
                        self.launch_capture(ctx, CaptureIntent::Record(RecordingFormat::Mp4));
                    }
                }
                AppCommand::StartRecordGif => {
                    if self.recording_hud.is_some() {
                        self.stop_active_recording(ctx);
                    } else {
                        self.launch_capture(ctx, CaptureIntent::Record(RecordingFormat::Gif));
                    }
                }
                AppCommand::TogglePauseRecording => {
                    self.toggle_pause_recording();
                }
                AppCommand::StopRecording => {
                    self.stop_active_recording(ctx);
                }
                AppCommand::ShowHub => {
                    self.show_hub_window(ctx);
                }
                AppCommand::Quit => {
                    self.quit_app(ctx);
                }
            }
        }
    }

    fn sync_system_appearance(&mut self, ctx: &egui::Context) {
        let resolved = resolve_appearance(self.appearance_pref, ctx);
        if resolved != self.appearance {
            self.appearance = resolved;
            self.preview_cache_key = None;
            apply_global_style(ctx, resolved);
        }
    }

    fn render_active_overlays(&mut self, ctx: &egui::Context) {
        if self.cleanup_frames > 0 {
            self.cleanup_frames -= 1;
            ctx.request_repaint();
        }

        if let Some(mut overlay) = self.overlay.take() {
            let vp_id = overlay.viewport_id;
            match show_capture_overlay(ctx, &mut overlay, &self.platform, self.appearance) {
                OverlayOutcome::Active => {
                    self.overlay = Some(overlay);
                }
                OverlayOutcome::Cancelled => {
                    self.close_child_viewport(ctx, vp_id);
                    self.last_message = "已取消截图".into();
                }
                OverlayOutcome::CopiedToClipboard(msg) => {
                    self.close_child_viewport(ctx, vp_id);
                    self.push_history(msg);
                }
                OverlayOutcome::SavedToFile(path) => {
                    self.close_child_viewport(ctx, vp_id);
                    self.push_history(format!("已保存: {path}"));
                }
                OverlayOutcome::PinImage { image, pos } => {
                    self.close_child_viewport(ctx, vp_id);
                    let id = self.next_pin_id;
                    self.next_pin_id += 1;
                    self.pins.push(PinWindow::new(id, image, pos));
                    self.push_history(format!("已贴图 #{id}"));
                    self.platform.enhance_overlay_windows();
                }
                OverlayOutcome::StartScroll {
                    display_id,
                    logical_x,
                    logical_y,
                    logical_w,
                    logical_h,
                    auto_scroll,
                } => {
                    self.close_child_viewport(ctx, vp_id);
                    let seq = self.alloc_seq();
                    match ActiveScrollSession::start(
                        seq,
                        self.platform.clone(),
                        display_id,
                        logical_x,
                        logical_y,
                        logical_w,
                        logical_h,
                        auto_scroll,
                    ) {
                        Ok(s) => {
                            self.scroll_session = Some(s);
                            self.last_message = "滚动截图采集中...".into();
                            self.platform.enhance_overlay_windows();
                        }
                        Err(e) => {
                            self.last_message = format!("滚动截图启动失败: {e}");
                        }
                    }
                }
                OverlayOutcome::StartRecord {
                    display_id,
                    logical_x,
                    logical_y,
                    logical_w,
                    logical_h,
                    settings,
                    live_redactions,
                    watermark_override,
                } => {
                    self.close_child_viewport(ctx, vp_id);
                    // Remember user's chosen recording format / audio / mic / camera / mouse settings
                    self.record_setup = settings.clone();
                    self.persist_config();

                    let format = settings.format;
                    let out_path = self.default_recording_path(format);
                    let redaction_count = live_redactions.len();

                    // Build pre-rendered transparent RGBA watermark overlay for 60fps MP4 & GIF recording
                    let rec_wm_settings = watermark_override.or_else(|| {
                        if self.watermark.record_watermark_enabled {
                            Some(self.watermark.clone())
                        } else {
                            None
                        }
                    });
                    let watermark_overlay = rec_wm_settings.map(|wm| {
                        let scale = self
                            .platform
                            .displays()
                            .ok()
                            .and_then(|ds| ds.into_iter().find(|d| d.id == display_id))
                            .map(|d| d.scale_factor.max(1.0))
                            .unwrap_or(2.0);
                        let (out_w, out_h) = match format {
                            RecordingFormat::Mp4 => (
                                ((logical_w * scale).round().max(16.0) as u32) & !1,
                                ((logical_h * scale).round().max(16.0) as u32) & !1,
                            ),
                            RecordingFormat::Gif => (
                                (logical_w * scale).round().max(16.0) as u32,
                                (logical_h * scale).round().max(16.0) as u32,
                            ),
                        };
                        let wm_ctx = WatermarkContext::new("Recording", out_w, out_h, scale);
                        render_recording_watermark_overlay(out_w, out_h, scale, &wm, &wm_ctx)
                    });
                    let has_wm = watermark_overlay.is_some();

                    let cfg = RecordingConfig {
                        display_id,
                        logical_x,
                        logical_y,
                        logical_width: logical_w,
                        logical_height: logical_h,
                        fps: self.record_fps,
                        capture_system_audio: settings.capture_system_audio,
                        capture_microphone: settings.capture_microphone,
                        microphone_device_id: settings.microphone_device_id.clone(),
                        capture_camera: settings.capture_camera,
                        camera_device_id: settings.camera_device_id.clone(),
                        camera_pip_scale: settings.camera_pip_scale,
                        show_cursor: settings.show_cursor,
                        show_mouse_clicks: settings.show_mouse_clicks,
                        format,
                        output_path: out_path.clone(),
                        live_redactions,
                        watermark_overlay,
                    };
                    match self.platform.start_recording(cfg) {
                        Ok(()) => {
                            info!("Recording started -> {:?}", out_path);
                            let seq = self.alloc_seq();
                            let disp_opt = self
                                .platform
                                .displays()
                                .ok()
                                .and_then(|ds| ds.into_iter().find(|d| d.id == display_id));
                            let (dx, dy, dw, dh) = disp_opt
                                .map(|d| (d.logical_x, d.logical_y, d.logical_width, d.logical_height))
                                .unwrap_or((0.0, 0.0, 1728.0, 1117.0));
                            let global_x = dx + logical_x;
                            let global_y = dy + logical_y;
                            let region_rect = Rect::from_min_size(
                                Pos2::new(global_x, global_y),
                                Vec2::new(logical_w, logical_h),
                            );
                            // Place HUD cleanly above the recording box (always below notch y>=46), or below, or bottom-center
                            let hud_x = global_x.clamp(dx + 16.0, (dx + dw - 372.0).max(dx + 16.0));
                            let hud_y = if logical_y >= 106.0 {
                                global_y - 54.0
                            } else if logical_y + logical_h + 58.0 <= dh {
                                global_y + logical_h + 10.0
                            } else {
                                (dy + dh - 72.0).max(dy + 48.0)
                            };
                            let action_tx = self.tray_hotkeys.tx.clone();
                            let action_ctx = ctx.clone();
                            let native_mode = self.platform.show_native_recording_hud(
                                global_x,
                                global_y,
                                logical_w,
                                logical_h,
                                format,
                                redaction_count,
                                has_wm,
                                Box::new(move |act| {
                                    let cmd = if act == 1 {
                                        AppCommand::TogglePauseRecording
                                    } else {
                                        AppCommand::StopRecording
                                    };
                                    let _ = action_tx.send(cmd);
                                    action_ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
                                    action_ctx.request_repaint();
                                }),
                            );
                            self.recording_hud = Some(ActiveRecordingHud {
                                viewport_id: egui::ViewportId::from_hash_of(format!(
                                    "nullshot_rec_hud_{seq}"
                                )),
                                frame_viewport_id: egui::ViewportId::from_hash_of(format!(
                                    "nullshot_rec_frame_{seq}"
                                )),
                                region_rect,
                                hud_pos: Pos2::new(hud_x, hud_y),
                                format,
                                live_redaction_count: redaction_count,
                                has_watermark: has_wm,
                                native_mode,
                                enhanced_frames: 0,
                                last_front_keepalive: Instant::now(),
                            });
                            if !native_mode {
                                self.platform.enhance_overlay_windows();
                            }
                            self.last_message = if has_wm {
                                format!("正在录制 {:?}（已实时叠加防泄密水印）...", format)
                            } else {
                                format!("正在录制 {:?}...", format)
                            };
                        }
                        Err(e) => {
                            self.last_message = format!("启动录屏失败: {e}");
                        }
                    }
                }
            }
        }

        let platform = self.platform.clone();
        let mut closed_pins = Vec::new();
        self.pins.retain_mut(|pin| {
            let keep = show_pin_window(ctx, pin, &platform);
            if !keep {
                closed_pins.push(pin.viewport_id);
            }
            keep
        });
        for vp_id in closed_pins {
            self.close_child_viewport(ctx, vp_id);
        }

        if let Some(scroll) = self.scroll_session.take() {
            let vp_id = scroll.viewport_id;
            match show_scroll_hud(ctx, &scroll) {
                ScrollHudAction::Continue => {
                    self.scroll_session = Some(scroll);
                }
                ScrollHudAction::Cancel => {
                    self.close_child_viewport(ctx, vp_id);
                    scroll.cancel();
                    self.last_message = "已取消滚动截图".into();
                }
                ScrollHudAction::Finish => {
                    self.close_child_viewport(ctx, vp_id);
                    if let Some(stitched) = scroll.finish_and_take() {
                        let display = self
                            .platform
                            .displays()
                            .ok()
                            .and_then(|d| d.into_iter().find(|x| x.is_primary))
                            .unwrap_or(platform_api::DisplayInfo {
                                id: 0,
                                name: "Primary".into(),
                                logical_x: 0.0,
                                logical_y: 0.0,
                                logical_width: 1440.0,
                                logical_height: 900.0,
                                scale_factor: 2.0,
                                is_primary: true,
                            });
                        self.push_history(format!(
                            "长图完成 ({}×{} px)",
                            stitched.width, stitched.height
                        ));
                        let seq = self.alloc_seq();
                        self.overlay = Some(CaptureOverlayState::new_stitched_editor(
                            seq,
                            display,
                            stitched,
                            self.default_redact.clone(),
                            self.watermark.clone(),
                            self.record_setup.clone(),
                            self.save_dir.clone(),
                        ));
                        self.platform.enhance_overlay_windows();
                    }
                }
            }
        }

        if let Some(mut hud) = self.recording_hud.take() {
            if hud.native_mode {
                let st = self.platform.recording_status();
                self.platform.update_native_recording_hud(
                    st.elapsed_ms,
                    st.frames_written,
                    st.is_paused,
                );
                ctx.request_repaint_after(Duration::from_millis(200));
                self.recording_hud = Some(hud);
            } else {
                let vp_id = hud.viewport_id;
                let frame_vp_id = hud.frame_viewport_id;
                match show_recording_hud(ctx, &mut hud, &self.platform) {
                    RecordHudAction::Continue => {
                        self.recording_hud = Some(hud);
                    }
                    RecordHudAction::TogglePause => {
                        let st = self.platform.recording_status();
                        if st.is_paused {
                            let _ = self.platform.resume_recording();
                        } else {
                            let _ = self.platform.pause_recording();
                        }
                        self.recording_hud = Some(hud);
                    }
                    RecordHudAction::Stop => {
                        self.close_child_viewport(ctx, vp_id);
                        self.close_child_viewport(ctx, frame_vp_id);
                        match self.platform.stop_recording() {
                            Ok(path) => {
                                self.push_history(format!("录屏已保存: {}", path.display()));
                            }
                            Err(e) => {
                                self.last_message = format!("停止录屏失败: {e}");
                            }
                        }
                    }
                }
            }
        }
    }

    fn ensure_redaction_preview(&mut self, ctx: &egui::Context) {
        let key = (self.default_redact.mode, self.default_redact.block_size);
        if self.preview_cache_key == Some(key) && self.preview_tex.is_some() {
            return;
        }
        let bg = match self.appearance {
            Appearance::Light => [246, 247, 250, 255],
            Appearance::Dark => [40, 42, 48, 255],
        };
        let base = RgbaImage::from_solid(180, 28, bg);
        let region = RedactionRegion::with_nonce(
            PhysicalRect::new(6, 4, 168, 20),
            RedactionOptions {
                mode: self.default_redact.mode,
                block_size: (self.default_redact.block_size / 2).max(5),
                fill_color: [28, 30, 36, 255],
                safe_padding_px: 0,
                max_length_jitter_px: 0,
            },
            [7u8; 32],
        );
        if let Some((_, patch)) = render_redaction_patch(&base, &region, false) {
            let color_img = ColorImage::from_rgba_unmultiplied(
                [patch.width as usize, patch.height as usize],
                &patch.pixels,
            );
            self.preview_tex = Some(ctx.load_texture(
                "ns_redact_live_sample",
                color_img,
                TextureOptions::NEAREST,
            ));
            self.preview_cache_key = Some(key);
        }
    }
}

impl eframe::App for NullShotApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Pure transparent clear color so the live selection overlay lets the real desktop shine through!
        [0.0, 0.0, 0.0, 0.0]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.sync_system_appearance(ctx);
        self.process_commands(ctx);
        if let Some(hud) = &self.recording_hud {
            if hud.native_mode {
                let st = self.platform.recording_status();
                self.platform.update_native_recording_hud(
                    st.elapsed_ms,
                    st.frames_written,
                    st.is_paused,
                );
                ctx.request_repaint_after(Duration::from_millis(200));
            }
        }
        // Official eframe 0.38 pattern: NEVER call show_viewport_immediate inside logic();
        // request a UI pass ONLY when events arrive (NEVER unconditional request_repaint(),
        // which would spin a 3456x2234 transparent Metal layer at 120fps and peg WindowServer!).
        if !self.hub_visible && self.has_active_child_viewports() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_system_appearance(&ctx);
        self.render_active_overlays(&ctx);

        if !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            if self.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.hide_hub_to_tray(&ctx);
            } else {
                self.quit_app(&ctx);
            }
            return;
        }

        if !self.hub_visible {
            return;
        }

        // Handle live custom hotkey recording before normal window shortcuts
        self.handle_hotkey_recording(&ctx);

        // Native macOS/Windows Hub shortcuts (disabled while recording a custom hotkey)
        if self.recording_hotkey.is_none() {
            let (quit_pressed, hide_pressed) = ctx.input(|i| {
                let cmd = i.modifiers.command;
                (
                    cmd && i.key_pressed(egui::Key::Q),
                    cmd && i.key_pressed(egui::Key::W),
                )
            });
            if quit_pressed {
                self.quit_app(&ctx);
                return;
            }
            if hide_pressed {
                if self.close_to_tray {
                    self.hide_hub_to_tray(&ctx);
                } else {
                    self.quit_app(&ctx);
                }
                return;
            }
        }

        let p = Palette::for_appearance(self.appearance);

        // ── Left Native macOS Sidebar ────────────────────────────────────────
        egui::Panel::left("nullshot_sidebar")
            .exact_size(184.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.sidebar_bg)
                    .stroke(Stroke::new(0.8, p.border))
                    .inner_margin(egui::Margin {
                        left: 12,
                        right: 12,
                        top: 10,
                        bottom: 12,
                    }),
            )
            .show(ui, |ui| {
                // Draggable traffic-light top strip
                let drag_r = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 28.0));
                if ui.interact(drag_r, ui.scope_id().with("sb_drag"), Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                ui.add_space(32.0);

                // Single unified capture trigger (滚动截图 / 录屏 / 提取文本 are integrated right inside the screenshot toolbar!)
                let capture_hk = self.hotkeys.label_or_empty(HotkeySlot::Capture);
                if sidebar_primary_capture_button(ui, "开始截图", &capture_hk, &p) {
                    self.launch_capture(&ctx, CaptureIntent::Standard);
                }

                ui.add_space(16.0);
                sidebar_section_label(ui, "偏好设置", &p);
                ui.add_space(4.0);

                if sidebar_nav_row(ui, IconKind::AutoShield, "防 AI 打码", self.active_tab == NavTab::Redaction, &p) {
                    self.active_tab = NavTab::Redaction;
                }
                if sidebar_nav_row(ui, IconKind::Watermark, "水印与溯源", self.active_tab == NavTab::Watermark, &p) {
                    self.active_tab = NavTab::Watermark;
                }
                if sidebar_nav_row(ui, IconKind::Record, "录屏与长图", self.active_tab == NavTab::Recording, &p) {
                    self.active_tab = NavTab::Recording;
                }
                if sidebar_nav_row(ui, IconKind::Sliders, "通用与权限", self.active_tab == NavTab::General, &p) {
                    self.active_tab = NavTab::General;
                }

                // Bottom footer inside sidebar: Appearance switch + Hide to menu bar
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.horizontal(|ui| {
                        let (theme_r, theme_resp) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
                        if theme_resp.hovered() {
                            ui.painter().rect_filled(theme_r, 6.0, p.row_hover);
                        }
                        draw_icon(ui.painter(), theme_r, IconKind::SunMoon, p.text_secondary);
                        let tip = match self.appearance_pref {
                            AppearancePreference::System => "外观：跟随系统（点击切换）",
                            AppearancePreference::Light => "外观：浅色（点击切换）",
                            AppearancePreference::Dark => "外观：深色（点击切换）",
                        };
                        if theme_resp.on_hover_text(tip).clicked() {
                            self.appearance_pref = match self.appearance_pref {
                                AppearancePreference::System => AppearancePreference::Light,
                                AppearancePreference::Light => AppearancePreference::Dark,
                                AppearancePreference::Dark => AppearancePreference::System,
                            };
                            self.sync_system_appearance(&ctx);
                            self.persist_config();
                        }

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let (quit_r, quit_resp) =
                                ui.allocate_exact_size(Vec2::new(42.0, 24.0), Sense::click());
                            if quit_resp.hovered() {
                                ui.painter().rect_filled(
                                    quit_r,
                                    6.0,
                                    Color32::from_rgba_unmultiplied(235, 64, 52, 26),
                                );
                            }
                            ui.painter().text(
                                quit_r.center(),
                                egui::Align2::CENTER_CENTER,
                                "退出",
                                FontId::proportional(11.5),
                                if quit_resp.hovered() {
                                    Color32::from_rgb(235, 64, 52)
                                } else {
                                    p.text_secondary
                                },
                            );
                            if quit_resp.on_hover_text("完全退出 NullShot (⌘Q)").clicked() {
                                self.quit_app(&ctx);
                            }

                            let (hide_r, hide_resp) =
                                ui.allocate_exact_size(Vec2::new(42.0, 24.0), Sense::click());
                            if hide_resp.hovered() {
                                ui.painter().rect_filled(hide_r, 6.0, p.row_hover);
                            }
                            ui.painter().text(
                                hide_r.center(),
                                egui::Align2::CENTER_CENTER,
                                "收起",
                                FontId::proportional(11.5),
                                p.text_secondary,
                            );
                            if hide_resp
                                .on_hover_text("收起到顶部菜单栏，并隐藏程序坞与 ⌘+Tab 图标")
                                .clicked()
                            {
                                self.hide_hub_to_tray(&ctx);
                            }
                        });
                    });
                });
            });

        // ── Right Native Content Pane ────────────────────────────────────────
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(p.content_bg)
                    .inner_margin(egui::Margin {
                        left: 24,
                        right: 24,
                        top: 10,
                        bottom: 16,
                    }),
            )
            .show(ui, |ui| {
                // Top draggable header bar
                let drag_r = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 24.0));
                if ui.interact(drag_r, ui.scope_id().with("main_drag"), Sense::drag()).drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                ui.add_space(16.0);

                // Active recording fail-safe banner in Hub window
                if self.recording_hud.is_some() {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(235, 64, 52, 26))
                        .corner_radius(CornerRadius::same(9))
                        .stroke(Stroke::new(0.9, Color32::from_rgba_unmultiplied(235, 64, 52, 110)))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let rec_hk = self.hotkeys.label(HotkeySlot::Record);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "● 正在录屏中（按 {} 或点右侧按钮随时停止并保存）",
                                        rec_hk
                                    ))
                                    .size(12.0)
                                    .strong()
                                    .color(Color32::from_rgb(235, 64, 52)),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("停止录屏").clicked() {
                                        self.stop_active_recording(&ctx);
                                    }
                                });
                            });
                        });
                    ui.add_space(10.0);
                }

                // Permission inline notice ONLY when missing (zero clutter when granted!)
                if !self.platform.check_screen_permission() {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(245, 158, 11, 24))
                        .corner_radius(CornerRadius::same(9))
                        .stroke(Stroke::new(0.8, Color32::from_rgba_unmultiplied(217, 119, 6, 90)))
                        .inner_margin(egui::Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("需要授予 macOS 屏幕录制权限才能截屏与录屏")
                                        .size(12.0)
                                        .color(p.amber),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("去授权").clicked() {
                                        self.platform.request_screen_permission();
                                    }
                                });
                            });
                        });
                    ui.add_space(12.0);
                }

                self.poll_forensic_decoder(&ctx);

                // Drag-and-drop image anywhere onto the Hub window -> instant blind watermark forensic decode!
                let dropped_path: Option<PathBuf> = ctx.input(|i| {
                    i.raw
                        .dropped_files
                        .first()
                        .map(|f| f.path().to_path_buf())
                });
                if let Some(path) = dropped_path {
                    self.active_tab = NavTab::Watermark;
                    self.start_forensic_decode(&ctx, path);
                }

                match self.active_tab {
                    NavTab::Redaction => self.render_redaction_tab(ui, &ctx, &p),
                    NavTab::Watermark => self.render_watermark_tab(ui, &ctx, &p),
                    NavTab::Recording => self.render_recording_tab(ui, &p),
                    NavTab::General => self.render_general_tab(ui, &p),
                }

                // Quiet bottom status line
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label(
                        egui::RichText::new(&self.last_message)
                            .size(11.0)
                            .color(p.text_muted),
                    );
                });
            });
    }
}

impl NullShotApp {
    fn render_redaction_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.ensure_redaction_preview(ctx);

        ui.label(
            egui::RichText::new("防 AI 不可逆打码")
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("彻底销毁原像素（互信息为 0），导出自动剥离全部图片元数据。")
                .size(11.5)
                .color(p.text_secondary),
        );
        ui.add_space(14.0);

        // Live visual preview of the selected zero-info redaction style
        inset_group(ui, p, |ui| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("API_KEY = ")
                        .monospace()
                        .size(12.5)
                        .color(p.text_secondary),
                );
                if let Some(tex) = &self.preview_tex {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(168.0, 20.0), Sense::hover());
                    ui.painter().image(
                        tex.id(),
                        r,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new("实时效果预览")
                            .size(10.5)
                            .color(p.text_muted),
                    );
                });
            });
            ui.add_space(10.0);
            inset_divider(ui, p);
            ui.add_space(9.0);
            if segmented_control(
                ui,
                &mut self.default_redact.mode,
                &[
                    ("伪马赛克", RedactionMode::FakeMosaic),
                    ("无痕擦除", RedactionMode::SmartErase),
                    ("伪磨砂", RedactionMode::FrostedNoise),
                    ("语义斜纹", RedactionMode::SemanticMask),
                    ("纯色", RedactionMode::SolidBlock),
                ],
                p,
                true,
            ) {
                self.persist_config();
            }
            ui.add_space(9.0);
        });

        ui.add_space(12.0);

        // Clean Apple inset-grouped settings rows (1 setting per row!)
        inset_group(ui, p, |ui| {
            setting_row(
                ui,
                "OCR 边界防漏字",
                Some("开启后仅局部对齐单行上下沿，防止露出字母笔画"),
                p,
                |ui| {
                    mac_toggle(ui, &mut self.default_redact.snap_to_ocr, p);
                },
            );
            inset_divider(ui, p);
            setting_row(ui, "安全外扩边距", Some("自动向外多覆写少量像素"), p, |ui| {
                mac_slider(ui, &mut self.default_redact.safe_padding_px, 0, 10, " px", p);
            });
            inset_divider(ui, p);
            setting_row(ui, "长度随机扰动", Some("向右随机延伸，防止 AI 通过块长推断字数"), p, |ui| {
                let mut jitter = self.default_redact.length_jitter_px as i32;
                mac_slider(ui, &mut jitter, 0, 36, " px", p);
                self.default_redact.length_jitter_px = jitter.max(0) as u32;
            });
            inset_divider(ui, p);
            setting_row(ui, "伪马赛克颗粒", None, p, |ui| {
                let mut block = self.default_redact.block_size as i32;
                mac_slider(ui, &mut block, 8, 28, " px", p);
                self.default_redact.block_size = block.max(6) as u32;
            });
        });
    }

    fn ensure_watermark_preview(&mut self, ctx: &egui::Context) {
        let mut h = DefaultHasher::new();
        if let Ok(js) = serde_json::to_string(&self.watermark) {
            js.hash(&mut h);
        }
        (self.appearance == Appearance::Dark).hash(&mut h);
        let key = h.finish();
        if self.wm_preview_hash == key && self.wm_preview_tex.is_some() {
            return;
        }

        // Render a crisp miniature dual-tone sample canvas (left light document, right dark code)
        // so Adaptive Contrast, Anti-AI Jitter, Corner+Logo, and Footer EXIF bar are immediately visible!
        let w = 440u32;
        let h_px = 136u32;
        let mut sample = RgbaImage::from_solid(w, h_px, [247, 249, 252, 255]);
        sample.scale_factor = 100;
        for y in 0..h_px {
            for x in (w / 2)..w {
                sample.set_pixel(x, y, [26, 30, 40, 255]);
            }
        }
        let mut prep = core_engine::CaptureSession::new(sample);
        prep.push_annotation(core_engine::Annotation::Text {
            x: 16.0,
            y: 22.0,
            content: "Confidential Spec\n合同编号 #2026-NS".into(),
            color: [42, 48, 62, 255],
            font_size: 16.0,
        });
        prep.push_annotation(core_engine::Annotation::Text {
            x: (w / 2 + 16) as f32,
            y: 22.0,
            content: "fn redact_zero_info()\n// Rust + Metal GPU".into(),
            color: [216, 224, 240, 255],
            font_size: 15.0,
        });
        let base = prep.render_flattened(false);

        let mut preview_cfg = self.watermark.clone();
        // Always preview visible effect in the miniature canvas unless user chose pure stealth preset
        if preview_cfg.active_preset_id != "stealth_blind" {
            preview_cfg.visible_enabled = true;
        }
        preview_cfg.font_size = (preview_cfg.font_size * 0.72).clamp(11.0, 22.0);
        let mut wm_ctx = WatermarkContext::new("Safari", base.width, base.height, 1.0);
        wm_ctx.trace_id = "A9F2C1".into();
        let rendered = apply_visible_watermark(&base, &preview_cfg, &wm_ctx, &[]);

        let color_img = ColorImage::from_rgba_unmultiplied(
            [rendered.width as usize, rendered.height as usize],
            &rendered.pixels,
        );
        let tex = ctx.load_texture(
            "ns_watermark_live_preview",
            color_img,
            TextureOptions::LINEAR,
        );
        self.wm_preview_tex = Some((tex, rendered.width, rendered.height));
        self.wm_preview_hash = key;
    }

    fn start_forensic_decode(&mut self, ctx: &egui::Context, path: PathBuf) {
        if self.forensic_busy {
            return;
        }
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_string();
        let key = self.watermark.blind_secret_key.clone();
        let ctx_c = ctx.clone();
        let (tx, rx) = mpsc::channel();
        self.forensic_rx = Some(rx);
        self.forensic_busy = true;
        self.forensic_last_file = Some(file_name.clone());
        self.forensic_result = None;
        self.last_message = format!("正在解码暗水印：{file_name}…");

        std::thread::spawn(move || {
            let t0 = Instant::now();
            let result = extract_blind_watermark_from_file(&path, &key);
            let elapsed_ms = t0.elapsed().as_millis();
            let _ = tx.send(ForensicDecodeMsg {
                file_name,
                result,
                elapsed_ms,
            });
            ctx_c.request_repaint();
        });
    }

    fn poll_forensic_decoder(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.forensic_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(msg) => {
                self.forensic_rx = None;
                self.forensic_busy = false;
                self.forensic_last_file = Some(msg.file_name.clone());
                self.forensic_last_ms = msg.elapsed_ms;
                match &msg.result {
                    Ok(Some(res)) => {
                        self.last_message = format!(
                            "暗水印验真成功：{}（置信度 {:.0}% · {} ms）",
                            res.text,
                            res.confidence * 100.0,
                            msg.elapsed_ms
                        );
                    }
                    Ok(None) => {
                        self.last_message = format!(
                            "未在 {} 中检测到匹配当前密钥的暗水印（{} ms）",
                            msg.file_name, msg.elapsed_ms
                        );
                    }
                    Err(e) => {
                        self.last_message = format!("暗水印解码失败：{e}");
                    }
                }
                self.forensic_result = Some(msg.result);
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.forensic_rx = None;
                self.forensic_busy = false;
            }
        }
    }

    fn render_watermark_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.ensure_watermark_preview(ctx);
        let mut changed = false;

        ui.label(
            egui::RichText::new("抗 AI 水印与隐形溯源")
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("明水印抗 AI 去除（自适应反色 + 微扰动）· 暗水印 2D-DCT 抗微信压缩/裁剪溯源。")
                .size(11.5)
                .color(p.text_secondary),
        );
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                // 1. Live dual-tone preview + 5 one-click scenario presets
                inset_group(ui, p, |ui| {
                    ui.add_space(8.0);
                    if let Some((tex, pw, ph)) = &self.wm_preview_tex {
                        let avail_w = ui.available_width().min(440.0).max(200.0);
                        let aspect = (*ph as f32) / (*pw as f32).max(1.0);
                        let disp_h = (avail_w * aspect).clamp(96.0, 168.0);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(avail_w, disp_h), Sense::hover());
                        ui.painter().image(
                            tex.id(),
                            r,
                            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        ui.painter().rect_stroke(
                            r,
                            CornerRadius::same(6),
                            Stroke::new(0.8, p.border),
                            egui::StrokeKind::Inside,
                        );
                    }
                    ui.add_space(8.0);
                    inset_divider(ui, p);
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                        for preset in builtin_presets() {
                            let active = self.watermark.active_preset_id == preset.id;
                            let btn = egui::Button::new(
                                egui::RichText::new(&preset.name)
                                    .size(11.5)
                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                            )
                            .fill(if active { p.accent } else { p.track_bg })
                            .corner_radius(CornerRadius::same(6));
                            if ui.add(btn).on_hover_text(&preset.description).clicked() {
                                self.watermark.apply_preset(&preset);
                                self.watermark.auto_visible_on_capture = preset.visible_enabled;
                                changed = true;
                            }
                        }
                    });
                    ui.add_space(8.0);
                });

                ui.add_space(10.0);

                // 2. Configurable default behaviors (Screenshot Visible / Silent Blind / Recording)
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        "截图默认开启明水印",
                        Some("关闭时仅在截图工具栏按需开启；开启后每次截图自动叠加"),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.auto_visible_on_capture, p).changed() {
                                self.watermark.visible_enabled = self.watermark.auto_visible_on_capture;
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        "所有截图静默嵌入暗水印",
                        Some("肉眼 0 痕（PSNR > 42 dB），抗微信压缩与任意裁剪，随时可溯源"),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.blind_enabled, p).changed() {
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        "录屏实时叠加水印",
                        Some("硬件 MP4 / GIF 录屏时 60fps 同步烧录可见防泄密水印"),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.watermark.record_watermark_enabled, p).changed() {
                                changed = true;
                            }
                        },
                    );
                });

                ui.add_space(10.0);

                // 3. Visible Watermark Styling & Custom PNG Logo / Image Watermark
                inset_group(ui, p, |ui| {
                    ui.add_space(8.0);
                    if segmented_control(
                        ui,
                        &mut self.watermark.style,
                        &[
                            ("抗 AI 平铺", WatermarkStyle::AntiAiTiled),
                            ("PNG 图片", WatermarkStyle::ImageWatermark),
                            ("角标", WatermarkStyle::CornerStamp),
                            ("底部 EXIF 栏", WatermarkStyle::FooterFrame),
                            ("区域盖印", WatermarkStyle::RegionStamp),
                        ],
                        p,
                        true,
                    ) {
                        changed = true;
                    }
                    ui.add_space(8.0);
                    inset_divider(ui, p);

                    if self.watermark.style != WatermarkStyle::ImageWatermark {
                        setting_row(
                            ui,
                            "明水印文案模板",
                            Some("支持 {{user}} {{date}} {{time}} {{window}} {{id}} {{size}}"),
                            p,
                            |ui| {
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.watermark.text_template)
                                            .desired_width(210.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            },
                        );
                    }

                    match self.watermark.style {
                        WatermarkStyle::ImageWatermark => {
                            let img_desc = self
                                .watermark
                                .logo_path
                                .as_deref()
                                .map(display_short_path)
                                .unwrap_or_else(|| "未选择（请上传透明底 PNG Logo / 签名 / 印章）".into());
                            setting_row(ui, "水印 PNG 图片", Some(&img_desc), p, |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ui.button("上传 PNG…").clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_title("选择 PNG 水印图片（推荐透明背景）")
                                        .add_filter("PNG / 图片", &["png", "jpg", "jpeg"])
                                        .pick_file()
                                    {
                                        self.watermark.logo_path = Some(path);
                                        self.watermark.visible_enabled = true;
                                        changed = true;
                                    }
                                }
                                if self.watermark.logo_path.is_some() && ui.button("清除").clicked() {
                                    self.watermark.logo_path = None;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                "图片排布方式",
                                Some("满屏平铺防盗图；单图模式适合品牌 Logo 或电子印章"),
                                p,
                                |ui| {
                                    if segmented_control(
                                        ui,
                                        &mut self.watermark.image_layout,
                                        &[
                                            ("满屏斜向平铺", ImageWatermarkLayout::Tiled),
                                            ("单图印章", ImageWatermarkLayout::Single),
                                        ],
                                        p,
                                        false,
                                    ) {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(ui, "图片大小", None, p, |ui| {
                                let mut sc = (self.watermark.logo_scale * 100.0).round() as i32;
                                let old = sc;
                                mac_slider(ui, &mut sc, 25, 250, "%", p);
                                if sc != old {
                                    self.watermark.logo_scale = sc as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "透明度", None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 6, 100, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "旋转角度", None, p, |ui| {
                                let mut ang = self.watermark.angle_deg.round() as i32;
                                let old = ang;
                                mac_slider(ui, &mut ang, -60, 60, "°", p);
                                if ang != old {
                                    self.watermark.angle_deg = ang as f32;
                                    changed = true;
                                }
                            });
                            match self.watermark.image_layout {
                                ImageWatermarkLayout::Tiled => {
                                    inset_divider(ui, p);
                                    setting_row(ui, "平铺间距", Some("数值越小越密集"), p, |ui| {
                                        let mut sp = (self.watermark.tile_spacing * 100.0).round() as i32;
                                        let old = sp;
                                        mac_slider(ui, &mut sp, 60, 200, "%", p);
                                        if sp != old {
                                            self.watermark.tile_spacing = sp as f32 / 100.0;
                                            changed = true;
                                        }
                                    });
                                    inset_divider(ui, p);
                                    setting_row(
                                        ui,
                                        "抗 AI 微随机扰动",
                                        Some("每个 PNG 单元轻微抖动角度/缩放/色偏，防 AI 批量去水印"),
                                        p,
                                        |ui| {
                                            if mac_toggle(ui, &mut self.watermark.anti_ai_jitter, p).changed() {
                                                changed = true;
                                            }
                                        },
                                    );
                                }
                                ImageWatermarkLayout::Single => {
                                    inset_divider(ui, p);
                                    setting_row(ui, "锚点位置", None, p, |ui| {
                                        if segmented_control(
                                            ui,
                                            &mut self.watermark.anchor,
                                            &[
                                                ("左上", WatermarkAnchor::TopLeft),
                                                ("右上", WatermarkAnchor::TopRight),
                                                ("左下", WatermarkAnchor::BottomLeft),
                                                ("右下", WatermarkAnchor::BottomRight),
                                                ("居中", WatermarkAnchor::Center),
                                            ],
                                            p,
                                            false,
                                        ) {
                                            changed = true;
                                        }
                                    });
                                }
                            }
                        }
                        WatermarkStyle::AntiAiTiled | WatermarkStyle::RegionStamp => {
                            inset_divider(ui, p);
                            setting_row(ui, "透明度", None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 6, 85, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "字号与倾斜角", None, p, |ui| {
                                let mut fs = self.watermark.font_size.round() as i32;
                                let old_fs = fs;
                                mac_slider(ui, &mut fs, 12, 42, " px", p);
                                if fs != old_fs {
                                    self.watermark.font_size = fs as f32;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "倾斜角度", None, p, |ui| {
                                let mut ang = self.watermark.angle_deg.round() as i32;
                                let old_ang = ang;
                                mac_slider(ui, &mut ang, -55, 55, "°", p);
                                if ang != old_ang {
                                    self.watermark.angle_deg = ang as f32;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "平铺间距", Some("数值越小越密集"), p, |ui| {
                                let mut sp = (self.watermark.tile_spacing * 100.0).round() as i32;
                                let old_sp = sp;
                                mac_slider(ui, &mut sp, 60, 180, "%", p);
                                if sp != old_sp {
                                    self.watermark.tile_spacing = sp as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                "自适应局部反色",
                                Some("自动按底图明暗切换深/浅色字，防阈值一刀切"),
                                p,
                                |ui| {
                                    if mac_toggle(ui, &mut self.watermark.adaptive_contrast, p).changed() {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                "抗 AI 微随机扰动",
                                Some("随机微抖角度、字号与像素色偏，打破 AI 周期去水印先验"),
                                p,
                                |ui| {
                                    if mac_toggle(ui, &mut self.watermark.anti_ai_jitter, p).changed() {
                                        changed = true;
                                    }
                                },
                            );
                        }
                        WatermarkStyle::CornerStamp => {
                            inset_divider(ui, p);
                            setting_row(ui, "角标样式", None, p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.badge_style,
                                    &[
                                        ("毛玻璃胶囊", WatermarkBadgeStyle::FrostedPill),
                                        ("极简纯字", WatermarkBadgeStyle::Minimal),
                                    ],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "锚点位置", None, p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.anchor,
                                    &[
                                        ("左上", WatermarkAnchor::TopLeft),
                                        ("右上", WatermarkAnchor::TopRight),
                                        ("左下", WatermarkAnchor::BottomLeft),
                                        ("右下", WatermarkAnchor::BottomRight),
                                        ("居中", WatermarkAnchor::Center),
                                    ],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "不透明度", None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 20, 100, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                        }
                        WatermarkStyle::FooterFrame => {
                            inset_divider(ui, p);
                            setting_row(ui, "签名栏配色", Some("在截图外底部延展，零遮挡正文"), p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.footer_theme,
                                    &[("浅色纸感", FooterTheme::Light), ("深色暗黑", FooterTheme::Dark)],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, "右侧 EXIF 信息", None, p, |ui| {
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(
                                            &mut self.watermark.footer_meta_template,
                                        )
                                        .desired_width(210.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            });
                        }
                    }

                    // Custom PNG Logo picker (for CornerStamp & FooterFrame)
                    if matches!(
                        self.watermark.style,
                        WatermarkStyle::CornerStamp | WatermarkStyle::FooterFrame
                    ) {
                        inset_divider(ui, p);
                        let logo_desc = self
                            .watermark
                            .logo_path
                            .as_deref()
                            .map(display_short_path)
                            .unwrap_or_else(|| "未选择（支持透明 PNG / JPG）".into());
                        setting_row(ui, "自定义 Logo", Some(&logo_desc), p, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui.button("选择图片…").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title("选择水印 Logo（推荐透明 PNG）")
                                    .add_filter("图片", &["png", "jpg", "jpeg"])
                                    .pick_file()
                                {
                                    self.watermark.logo_path = Some(path);
                                    changed = true;
                                }
                            }
                            if self.watermark.logo_path.is_some() && ui.button("清除").clicked() {
                                self.watermark.logo_path = None;
                                changed = true;
                            }
                        });
                    }
                });

                ui.add_space(10.0);

                // 4. Invisible 2D-DCT Blind Watermark Config + Forensic Decoder
                inset_group(ui, p, |ui| {
                    let preview_ctx = WatermarkContext::new("NullShot", 1280, 720, 2.0);
                    let expanded = expand_template(&self.watermark.blind_text_template, &preview_ctx);
                    let byte_sub = format!(
                        "预览: {} ({}/{} 字节，超出自动截断)",
                        expanded,
                        expanded.len(),
                        MAX_BLIND_PAYLOAD_BYTES
                    );
                    setting_row(ui, "暗水印溯源信息", Some(&byte_sub), p, |ui| {
                        if ui
                            .add(
                                egui::TextEdit::singleline(&mut self.watermark.blind_text_template)
                                    .desired_width(210.0),
                            )
                            .changed()
                        {
                            changed = true;
                        }
                    });
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        "专属溯源密钥",
                        Some("解码与防伪造必需，未知密钥无法读取或伪造"),
                        p,
                        |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.watermark.blind_secret_key)
                                        .desired_width(210.0),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        "暗水印抗压缩强度",
                        Some("推荐 18（肉眼无感 + 抗微信压缩）；越高抗破坏越强"),
                        p,
                        |ui| {
                            let mut st = self.watermark.blind_strength.round() as i32;
                            let old_st = st;
                            mac_slider(ui, &mut st, 12, 30, "", p);
                            if st != old_st {
                                self.watermark.blind_strength = st as f32;
                                changed = true;
                            }
                        },
                    );
                    inset_divider(ui, p);

                    // Forensic Decoder drop/pick action row
                    setting_row(
                        ui,
                        "暗水印验真解码器",
                        Some("支持直接把 PNG / JPG 图片拖进本窗口，或点击选图一键溯源"),
                        p,
                        |ui| {
                            let btn_label = if self.forensic_busy {
                                "正在解码…"
                            } else {
                                "选择图片验真…"
                            };
                            if ui.add_enabled(!self.forensic_busy, egui::Button::new(btn_label)).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title("选择要提取暗水印的图片")
                                    .add_filter("图片", &["png", "jpg", "jpeg"])
                                    .pick_file()
                                {
                                    self.start_forensic_decode(ctx, path);
                                }
                            }
                        },
                    );

                    // Forensic result banner
                    if let Some(res) = &self.forensic_result {
                        ui.add_space(4.0);
                        match res {
                            Ok(Some(found)) => {
                                egui::Frame::new()
                                    .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 22))
                                    .corner_radius(CornerRadius::same(7))
                                    .stroke(Stroke::new(0.8, Color32::from_rgba_unmultiplied(16, 185, 129, 95)))
                                    .inner_margin(egui::Margin::symmetric(10, 7))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.vertical(|ui| {
                                                ui.label(
                                                    egui::RichText::new(format!("溯源命中：{}", found.text))
                                                        .size(12.5)
                                                        .strong()
                                                        .color(p.text_primary),
                                                );
                                                ui.label(
                                                    egui::RichText::new(format!(
                                                        "CRC-16 校验通过 · 置信度 {:.0}% · 裁剪偏移 ({}, {}) · {} ms",
                                                        found.confidence * 100.0,
                                                        found.detected_offset.0,
                                                        found.detected_offset.1,
                                                        self.forensic_last_ms
                                                    ))
                                                    .size(10.5)
                                                    .color(p.text_secondary),
                                                );
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button("复制").clicked() {
                                                    let _ = self.platform.copy_text_to_clipboard(&found.text);
                                                    self.last_message = "已复制暗水印溯源信息".into();
                                                }
                                            });
                                        });
                                    });
                            }
                            Ok(None) => {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "未检测到匹配当前密钥的暗水印（{} ms）— 请确认密钥是否一致",
                                        self.forensic_last_ms
                                    ))
                                    .size(11.5)
                                    .color(p.amber),
                                );
                            }
                            Err(e) => {
                                ui.label(
                                    egui::RichText::new(format!("解码出错：{e}"))
                                        .size(11.5)
                                        .color(Color32::from_rgb(239, 68, 68)),
                                );
                            }
                        }
                        ui.add_space(8.0);
                    }
                });

                ui.add_space(12.0);
            });

        if changed {
            self.persist_config();
        }
    }

    fn render_recording_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.label(
            egui::RichText::new("录屏与滚动截图")
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("ScreenCaptureKit + VideoToolbox 硬件直写，支持在录屏前划定防 AI 实时遮挡区。")
                .size(11.5)
                .color(p.text_secondary),
        );
        ui.add_space(14.0);

        inset_group(ui, p, |ui| {
            setting_row(ui, "默认输出格式", Some("MP4 走硬件编码，GIF 适合短动图分享"), p, |ui| {
                if segmented_control(
                    ui,
                    &mut self.record_setup.format,
                    &[("MP4 (H.264)", RecordingFormat::Mp4), ("GIF", RecordingFormat::Gif)],
                    p,
                    false,
                ) {
                    self.persist_config();
                }
            });
            inset_divider(ui, p);
            setting_row(ui, "录制帧率", None, p, |ui| {
                if segmented_control(
                    ui,
                    &mut self.record_fps,
                    &[("15", 15), ("30", 30), ("60 FPS", 60)],
                    p,
                    false,
                ) {
                    self.persist_config();
                }
            });
            inset_divider(ui, p);
            setting_row(ui, "默认录制系统音频（扬声器）", Some("同步采集桌面应用声音（仅 MP4）"), p, |ui| {
                if mac_toggle(ui, &mut self.record_setup.capture_system_audio, p).changed() {
                    self.persist_config();
                }
            });
            inset_divider(ui, p);
            setting_row(ui, "默认录制麦克风", Some("支持在录屏准备面板随时切换具体麦克风设备"), p, |ui| {
                if mac_toggle(ui, &mut self.record_setup.capture_microphone, p).changed() {
                    self.persist_config();
                }
            });
            inset_divider(ui, p);
            setting_row(ui, "默认开启摄像头画中画", Some("录制中可在圆形自拍窗上滚轮缩放或拖动位置"), p, |ui| {
                ui.horizontal(|ui| {
                    let mut pct = (self.record_setup.camera_pip_scale * 100.0).round() as i32;
                    let old = pct;
                    mac_slider(ui, &mut pct, 14, 48, "%", p);
                    if pct != old {
                        self.record_setup.camera_pip_scale = pct as f32 / 100.0;
                        self.persist_config();
                    }
                    if mac_toggle(ui, &mut self.record_setup.capture_camera, p).changed() {
                        self.persist_config();
                    }
                });
            });
            inset_divider(ui, p);
            setting_row(ui, "显示鼠标指针 / 点击光圈", Some("支持原生 macOS 点击光圈高亮"), p, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("指针").size(11.5).color(p.text_secondary));
                    if mac_toggle(ui, &mut self.record_setup.show_cursor, p).changed() {
                        self.persist_config();
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("点击光圈").size(11.5).color(p.text_secondary));
                    if mac_toggle(ui, &mut self.record_setup.show_mouse_clicks, p).changed() {
                        self.persist_config();
                    }
                });
            });
            inset_divider(ui, p);
            setting_row(
                ui,
                "录屏实时叠加水印",
                Some("将「水印与溯源」中配置的可见水印 60fps 硬件直写进 MP4 / GIF"),
                p,
                |ui| {
                    if mac_toggle(ui, &mut self.watermark.record_watermark_enabled, p).changed() {
                        self.persist_config();
                    }
                },
            );
        });
    }

    fn render_general_tab(&mut self, ui: &mut egui::Ui, p: &Palette) {
        ui.label(
            egui::RichText::new("通用与权限")
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new("NullShot v0.2 · 原生 Rust + Metal GPU · 离线零模型体积")
                .size(11.5)
                .color(p.text_secondary),
        );
        ui.add_space(12.0);

        let has_perm = self.platform.check_screen_permission();
        let short_dir = display_short_path(&self.save_dir);
        let default_dl = default_downloads_dir();
        let is_custom_dir = self.save_dir != default_dl;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                // 1. Global Customizable Shortcuts
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("全局快捷键")
                            .size(11.5)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_default = self.hotkeys == HotkeyConfig::default();
                        if !is_default && ui.small_button("恢复默认").clicked() {
                            self.recording_hotkey = None;
                            self.hotkeys = HotkeyConfig::default();
                            let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                            self.persist_config();
                            self.last_message = if errs.is_empty() {
                                "已恢复默认全局快捷键".into()
                            } else {
                                errs.join("；")
                            };
                        }
                    });
                });
                ui.add_space(4.0);
                inset_group(ui, p, |ui| {
                    for (idx, slot) in HotkeySlot::ALL.iter().copied().enumerate() {
                        if idx > 0 {
                            inset_divider(ui, p);
                        }
                        let is_recording = self.recording_hotkey == Some(slot);
                        let bound = self.hotkeys.get(slot).is_some();
                        let label = if is_recording {
                            "请按下快捷键…".to_string()
                        } else {
                            self.hotkeys.label(slot)
                        };
                        setting_row(ui, slot.title(), Some(slot.subtitle()), p, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if bound && !is_recording {
                                let (clr_r, clr_resp) =
                                    ui.allocate_exact_size(Vec2::new(22.0, 22.0), Sense::click());
                                if clr_resp.hovered() {
                                    ui.painter().rect_filled(clr_r, 5.0, p.row_hover);
                                }
                                ui.painter().text(
                                    clr_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    "×",
                                    FontId::proportional(13.0),
                                    if clr_resp.hovered() {
                                        p.text_primary
                                    } else {
                                        p.text_muted
                                    },
                                );
                                if clr_resp.on_hover_text("清除此快捷键").clicked() {
                                    self.hotkeys.set(slot, None);
                                    let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                                    self.persist_config();
                                    self.last_message = if errs.is_empty() {
                                        format!("已清除「{}」的全局快捷键", slot.title())
                                    } else {
                                        errs.join("；")
                                    };
                                }
                            }

                            let pill_w = if is_recording { 104.0 } else { 88.0 };
                            let (r, resp) =
                                ui.allocate_exact_size(Vec2::new(pill_w, 25.0), Sense::click());
                            let bg = if is_recording {
                                p.accent
                            } else if resp.hovered() {
                                p.row_hover
                            } else {
                                p.track_bg
                            };
                            let border_col = if is_recording { p.accent } else { p.border };
                            ui.painter().rect_filled(r, CornerRadius::same(6), bg);
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(6),
                                Stroke::new(0.9, border_col),
                                egui::StrokeKind::Inside,
                            );
                            let txt_col = if is_recording {
                                Color32::WHITE
                            } else if bound {
                                p.text_primary
                            } else {
                                p.text_muted
                            };
                            ui.painter().text(
                                r.center(),
                                egui::Align2::CENTER_CENTER,
                                &label,
                                if is_recording || !bound {
                                    FontId::proportional(11.5)
                                } else {
                                    FontId::monospace(12.0)
                                },
                                txt_col,
                            );
                            let tip = if is_recording {
                                "按下组合键即可生效 · Esc 取消 · Backspace 清除"
                            } else {
                                "点击自定义快捷键（支持 ⌘/⌃/⌥ 组合键或 F1–F12）"
                            };
                            if resp.on_hover_text(tip).clicked() {
                                if is_recording {
                                    self.cancel_hotkey_recording();
                                    self.last_message = "已取消修改快捷键".into();
                                } else {
                                    self.begin_hotkey_recording(slot);
                                }
                            }
                        });
                    }
                });

                ui.add_space(12.0);

                // 2. Window Lifecycle, Save Folder, Permissions & Appearance
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        "关闭主窗口 (×) 时",
                        Some("收起到菜单栏时自动从程序坞和 ⌘+Tab 隐藏，不再占位"),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.close_to_tray,
                                &[("收起到菜单栏", true), ("直接退出", false)],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(ui, "默认保存位置", Some(&short_dir), p, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui.button("选择文件夹…").clicked() {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_title("选择 NullShot 默认保存文件夹")
                                .set_directory(&self.save_dir)
                                .pick_folder()
                            {
                                self.save_dir = folder;
                                self.persist_config();
                                self.last_message = format!(
                                    "默认保存位置已更新为 {}",
                                    display_short_path(&self.save_dir)
                                );
                            }
                        }
                        if ui.button("打开").clicked() {
                            open_folder_in_file_manager(&self.save_dir);
                        }
                        if is_custom_dir
                            && ui
                                .button("默认")
                                .on_hover_text("恢复为 ~/Downloads")
                                .clicked()
                        {
                            self.save_dir = default_dl.clone();
                            self.persist_config();
                            self.last_message = "已恢复默认保存位置为 ~/Downloads".into();
                        }
                    });
                    inset_divider(ui, p);
                    setting_row(ui, "屏幕录制权限", Some("截图、滚动拼接与硬件录屏必需"), p, |ui| {
                        if has_perm {
                            ui.label(egui::RichText::new("已授权").size(12.0).color(p.green));
                        } else if ui.button("去授权").clicked() {
                            self.platform.request_screen_permission();
                        }
                    });
                    inset_divider(ui, p);
                    setting_row(ui, "外观主题", Some("默认自动跟随 macOS 深浅色切换"), p, |ui| {
                        let mut pref = self.appearance_pref;
                        if segmented_control(
                            ui,
                            &mut pref,
                            &[
                                ("跟随系统", AppearancePreference::System),
                                ("浅色", AppearancePreference::Light),
                                ("深色", AppearancePreference::Dark),
                            ],
                            p,
                            false,
                        ) {
                            self.appearance_pref = pref;
                            self.sync_system_appearance(ui.ctx());
                            self.persist_config();
                        }
                    });
                });

                if !self.recent_outputs.is_empty() {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new("最近操作").size(11.5).color(p.text_muted));
                    ui.add_space(4.0);
                    inset_group(ui, p, |ui| {
                        for (i, item) in self.recent_outputs.iter().enumerate() {
                            if i > 0 {
                                inset_divider(ui, p);
                            }
                            ui.add_space(6.0);
                            ui.label(egui::RichText::new(item).size(11.5).color(p.text_secondary));
                            ui.add_space(6.0);
                        }
                    });
                }

                ui.add_space(8.0);
            });
    }
}

fn sidebar_section_label(ui: &mut egui::Ui, title: &str, p: &Palette) {
    ui.label(
        egui::RichText::new(title)
            .size(10.5)
            .strong()
            .color(p.text_muted),
    );
}

fn sidebar_primary_capture_button(
    ui: &mut egui::Ui,
    label: &str,
    shortcut: &str,
    p: &Palette,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
    let bg = if resp.hovered() {
        p.accent.gamma_multiply(0.92)
    } else {
        p.accent
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 8.0, rect.top() + 6.5), Vec2::splat(21.0));
    draw_icon(ui.painter(), icon_rect, IconKind::Rect, Color32::WHITE);
    ui.painter().text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        Color32::WHITE,
    );
    ui.painter().text(
        Pos2::new(rect.right() - 10.0, rect.center().y),
        egui::Align2::RIGHT_CENTER,
        shortcut,
        FontId::monospace(10.5),
        Color32::from_rgba_unmultiplied(255, 255, 255, 195),
    );
    resp.clicked()
}

fn sidebar_nav_row(
    ui: &mut egui::Ui,
    icon: IconKind,
    label: &str,
    active: bool,
    p: &Palette,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 29.0), Sense::click());
    if active {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.sidebar_active);
    } else if resp.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(7), p.row_hover);
    }
    let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 6.0, rect.top() + 4.0), Vec2::splat(21.0));
    draw_icon(
        ui.painter(),
        icon_rect,
        icon,
        if active { p.accent } else { p.text_secondary },
    );
    ui.painter().text(
        Pos2::new(rect.left() + 33.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        if active { p.text_primary } else { p.text_secondary },
    );
    resp.clicked()
}
