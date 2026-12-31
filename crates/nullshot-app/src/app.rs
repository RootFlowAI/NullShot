use crate::config::{
    AppConfig, ImageExportFormat, default_downloads_dir, display_short_path,
    open_folder_in_file_manager, reveal_file_in_file_manager,
};
use crate::history::{HistoryKind, HistoryStore, load_rgba_from_file};
use crate::i18n::{
    Lang, LanguagePreference, resolve_lang, set_lang, t, tr, watermark_preset_desc,
    watermark_preset_name,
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
use crate::updater::{
    CURRENT_VERSION, RELEASES_PAGE_URL, UpdateCheckState, open_url_in_browser, spawn_update_check,
};
use core_engine::{BeautifySettings, export_clean_png};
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
use platform_api::{
    DisplayInfo, LiveRedactionZone, PhysicalRect, PlatformBackend, RecordingConfig,
    RecordingFormat, RgbaImage,
};
use std::collections::HashMap;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};
use tracing::info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    History,
    Redaction,
    Watermark,
    Recording,
    General,
}

struct PendingRecordStart {
    display_id: u32,
    logical_x: f32,
    logical_y: f32,
    logical_w: f32,
    logical_h: f32,
    settings: RecordSetupSettings,
    live_redactions: Vec<LiveRedactionZone>,
    watermark_override: Option<WatermarkSettings>,
}

enum PendingCountdown {
    DelayedCapture {
        fire_at: Instant,
        display: DisplayInfo,
    },
    DelayedRecord {
        fire_at: Instant,
        global_x: f32,
        global_y: f32,
        logical_w: f32,
        logical_h: f32,
        req: PendingRecordStart,
    },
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
    language_pref: LanguagePreference,
    lang: Lang,
    update_state: UpdateCheckState,
    update_rx: Option<mpsc::Receiver<UpdateCheckState>>,
    pins_hidden: bool,
    active_tab: NavTab,
    hub_visible: bool,
    quitting: bool,
    close_to_tray: bool,
    start_minimized: bool,
    launch_at_login: bool,
    export_format: ImageExportFormat,
    jpeg_quality: u8,
    filename_template: String,
    max_history_items: usize,
    beautify: BeautifySettings,
    hotkeys: HotkeyConfig,
    recording_hotkey: Option<HotkeySlot>,
    pending_countdown: Option<PendingCountdown>,
    history: HistoryStore,
    history_thumbs: HashMap<String, TextureHandle>,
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
        let language_pref = cfg.language_enum();
        let lang = resolve_lang(language_pref);
        set_lang(lang);
        platform.set_ui_language(lang == Lang::En);
        apply_global_style(&cc.egui_ctx, appearance);
        let tray_hotkeys = TrayAndHotkeys::init(cc.egui_ctx.clone(), &cfg.hotkeys, lang);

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
        let launch_at_login = platform.is_launch_at_login();
        let start_minimized = cfg.start_minimized;
        if start_minimized {
            platform.set_dock_icon_visible(false);
        }
        Self {
            platform,
            tray_hotkeys,
            appearance_pref,
            appearance,
            language_pref,
            lang,
            update_state: UpdateCheckState::Idle,
            update_rx: None,
            pins_hidden: false,
            active_tab: NavTab::Redaction,
            hub_visible: !start_minimized,
            quitting: false,
            close_to_tray: cfg.close_to_tray,
            start_minimized,
            launch_at_login,
            export_format: cfg.export_format,
            jpeg_quality: cfg.jpeg_quality.clamp(50, 100),
            filename_template: cfg.filename_template,
            max_history_items: cfg.max_history_items.clamp(10, 200),
            beautify: cfg.beautify,
            hotkeys: cfg.hotkeys,
            recording_hotkey: None,
            pending_countdown: None,
            history: HistoryStore::load(),
            history_thumbs: HashMap::new(),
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
                show_keystrokes: cfg.record_show_keystrokes,
                countdown_secs: cfg.record_countdown_secs,
            },
            save_dir: cfg.save_dir,
            last_message: tr(
                lang,
                "就绪 · 关闭窗口后自动常驻菜单栏",
                "Ready · Stays in menu bar when closed",
            )
            .into(),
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
            language_pref: String::new(),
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
            record_show_keystrokes: self.record_setup.show_keystrokes,
            record_countdown_secs: self.record_setup.countdown_secs,
            watermark: self.watermark.clone(),
            beautify: self.beautify.clone(),
            close_to_tray: self.close_to_tray,
            start_minimized: self.start_minimized,
            export_format: self.export_format,
            jpeg_quality: self.jpeg_quality,
            filename_template: self.filename_template.clone(),
            max_history_items: self.max_history_items,
            hotkeys: self.hotkeys.clone(),
        };
        cfg.set_appearance_enum(self.appearance_pref);
        cfg.set_language_enum(self.language_pref);
        cfg.save();
    }

    fn toggle_all_pins_visibility(&mut self, ctx: &egui::Context) {
        if self.pins.is_empty() {
            self.last_message = tr(self.lang, "当前没有打开的贴图", "No active pinned windows").into();
            return;
        }
        self.pins_hidden = !self.pins_hidden;
        for pin in &self.pins {
            ctx.send_viewport_cmd_to(pin.viewport_id, ViewportCommand::Visible(!self.pins_hidden));
        }
        if !self.pins_hidden {
            self.platform.enhance_overlay_windows();
        }
        self.last_message = if self.pins_hidden {
            tr(self.lang, "已隐藏全部贴图（再按快捷键恢复）", "All pinned windows hidden").into()
        } else {
            tr(self.lang, "已恢复显示全部贴图", "All pinned windows restored").into()
        };
        ctx.request_repaint();
    }

    fn poll_update_checker(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.update_rx else {
            return;
        };
        match rx.try_recv() {
            Ok(state) => {
                self.update_rx = None;
                self.update_state = state;
            }
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                self.update_rx = None;
                self.update_state = UpdateCheckState::Idle;
            }
        }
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
        self.pending_countdown = None;
        self.platform.hide_countdown_overlay();
        if let Some(s) = self.scroll_session.take() {
            if s.native_mode {
                self.platform.hide_native_scroll_hud();
            }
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
        self.last_message = match self.lang {
            Lang::Zh => format!("请按下「{}」的新快捷键（Esc 取消 · Backspace 清除）", slot.title()),
            Lang::En => format!("Press new shortcut for \"{}\" (Esc to cancel · Backspace to clear)", slot.title()),
        };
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
                self.last_message = t("已取消修改快捷键", "Shortcut editing cancelled").into();
            }
            HotkeyCaptureEvent::Clear => {
                self.recording_hotkey = None;
                self.hotkeys.set(slot, None);
                let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                self.persist_config();
                self.last_message = if errs.is_empty() {
                    match self.lang {
                        Lang::Zh => format!("已清除「{}」的全局快捷键", slot.title()),
                        Lang::En => format!("Cleared shortcut for \"{}\"", slot.title()),
                    }
                } else {
                    errs.join(t("；", "; "))
                };
            }
            HotkeyCaptureEvent::NeedsModifier => {
                self.last_message = t(
                    "全局快捷键需搭配 ⌘ / ⌃ / ⌥ 修饰键，或直接使用 F1–F12 功能键",
                    "Global shortcuts require ⌘ / ⌃ / ⌥ modifier, or use F1–F12 directly",
                )
                .into();
            }
            HotkeyCaptureEvent::Captured(spec) => {
                self.recording_hotkey = None;
                let label = spec.display_label();
                let displaced = self.hotkeys.set(slot, Some(spec));
                let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                self.persist_config();
                if !errs.is_empty() {
                    self.last_message = errs.join(t("；", "; "));
                } else if let Some(prev) = displaced {
                    self.last_message = match self.lang {
                        Lang::Zh => format!(
                            "已将「{}」快捷键设为 {}（原「{}」已清空）",
                            slot.title(),
                            label,
                            prev.title()
                        ),
                        Lang::En => format!(
                            "Shortcut for \"{}\" set to {} (cleared from \"{}\")",
                            slot.title(),
                            label,
                            prev.title()
                        ),
                    };
                } else {
                    self.last_message = match self.lang {
                        Lang::Zh => format!("已将「{}」快捷键设为 {}", slot.title(), label),
                        Lang::En => format!("Shortcut for \"{}\" set to {}", slot.title(), label),
                    };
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
            || self.scroll_session.as_ref().is_some_and(|s| !s.native_mode)
            || self.recording_hud.as_ref().is_some_and(|h| !h.native_mode)
            || self.cleanup_frames > 0
    }

    /// Picks the display currently containing the mouse cursor (multi-monitor aware!), falling back to primary.
    fn active_display(&self) -> Option<DisplayInfo> {
        let displays = self.platform.displays().ok()?;
        if displays.is_empty() {
            return None;
        }
        if let Some(cur_id) = self.platform.cursor_display_id() {
            if let Some(found) = displays.iter().find(|d| d.id == cur_id) {
                return Some(found.clone());
            }
        }
        displays
            .iter()
            .find(|d| d.is_primary)
            .cloned()
            .or_else(|| displays.into_iter().next())
    }

    fn start_delayed_capture(&mut self, ctx: &egui::Context, secs: u8) {
        let Some(disp) = self.active_display() else {
            self.last_message = t("未检测到可用显示器", "No active display detected").into();
            return;
        };
        let fire_at = Instant::now() + Duration::from_secs(secs.max(1) as u64);
        self.platform.show_countdown_overlay(
            disp.logical_x,
            disp.logical_y,
            disp.logical_width,
            disp.logical_height,
            secs.max(1),
            t("即将截图", "Capture"),
        );
        self.pending_countdown = Some(PendingCountdown::DelayedCapture {
            fire_at,
            display: disp,
        });
        self.last_message = match self.lang {
            Lang::Zh => format!("延时 {secs} 秒后自动截图…"),
            Lang::En => format!("Capturing in {secs}s…"),
        };
        ctx.request_repaint_after(Duration::from_millis(120));
    }

    fn pin_from_clipboard(&mut self, ctx: &egui::Context) {
        match self.platform.read_image_from_clipboard() {
            Ok(img) => {
                let disp = self.active_display();
                let pos = disp
                    .map(|d| {
                        let scale = img.scale().max(1.0);
                        let lw = (img.width as f32 / scale).min(d.logical_width * 0.7);
                        let lh = (img.height as f32 / scale).min(d.logical_height * 0.7);
                        Pos2::new(
                            d.logical_x + (d.logical_width - lw) * 0.5,
                            d.logical_y + (d.logical_height - lh) * 0.5,
                        )
                    })
                    .unwrap_or(Pos2::new(220.0, 160.0));
                let id = self.next_pin_id;
                self.next_pin_id += 1;
                self.pins.push(PinWindow::new(id, img, pos));
                self.push_history(match self.lang {
                    Lang::Zh => format!("已从剪贴板贴图 #{id}"),
                    Lang::En => format!("Pinned from clipboard #{id}"),
                });
                self.platform.enhance_overlay_windows();
                if !self.hub_visible {
                    ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
                }
                ctx.request_repaint();
            }
            Err(_) => {
                self.last_message = t("剪贴板中没有可贴图的图片", "No image in clipboard to pin").into();
            }
        }
    }

    fn open_image_in_editor(&mut self, ctx: &egui::Context, img: RgbaImage) {
        if let Some(prev) = self.overlay.take() {
            self.close_child_viewport(ctx, prev.viewport_id);
        }
        let display = self.active_display().unwrap_or(DisplayInfo {
            id: 0,
            name: "Primary".into(),
            logical_x: 0.0,
            logical_y: 0.0,
            logical_width: 1440.0,
            logical_height: 900.0,
            scale_factor: 2.0,
            is_primary: true,
        });
        let disp_id = display.id;
        let seq = self.alloc_seq();
        self.overlay = Some(CaptureOverlayState::new_stitched_editor(
            seq,
            display,
            img,
            self.default_redact.clone(),
            self.watermark.clone(),
            self.beautify.clone(),
            self.record_setup.clone(),
            self.save_dir.clone(),
            self.export_format,
            self.jpeg_quality,
            self.filename_template.clone(),
        ));
        self.platform.enhance_overlay_windows_for_display(disp_id);
        self.platform.activate_app();
        if !self.hub_visible {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        ctx.request_repaint();
    }

    fn start_recording_now(&mut self, ctx: &egui::Context, req: PendingRecordStart) {
        let format = req.settings.format;
        let out_path = self.default_recording_path(format);
        let redaction_count = req.live_redactions.len();

        let rec_wm_settings = req.watermark_override.or_else(|| {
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
                .and_then(|ds| ds.into_iter().find(|d| d.id == req.display_id))
                .map(|d| d.scale_factor.max(1.0))
                .unwrap_or(2.0);
            let (out_w, out_h) = match format {
                RecordingFormat::Mp4 => (
                    ((req.logical_w * scale).round().max(16.0) as u32) & !1,
                    ((req.logical_h * scale).round().max(16.0) as u32) & !1,
                ),
                RecordingFormat::Gif => (
                    (req.logical_w * scale).round().max(16.0) as u32,
                    (req.logical_h * scale).round().max(16.0) as u32,
                ),
            };
            let wm_ctx = WatermarkContext::new("Recording", out_w, out_h, scale);
            render_recording_watermark_overlay(out_w, out_h, scale, &wm, &wm_ctx)
        });
        let has_wm = watermark_overlay.is_some();

        let cfg = RecordingConfig {
            display_id: req.display_id,
            logical_x: req.logical_x,
            logical_y: req.logical_y,
            logical_width: req.logical_w,
            logical_height: req.logical_h,
            fps: self.record_fps,
            capture_system_audio: req.settings.capture_system_audio,
            capture_microphone: req.settings.capture_microphone,
            microphone_device_id: req.settings.microphone_device_id.clone(),
            capture_camera: req.settings.capture_camera,
            camera_device_id: req.settings.camera_device_id.clone(),
            camera_pip_scale: req.settings.camera_pip_scale,
            show_cursor: req.settings.show_cursor,
            show_mouse_clicks: req.settings.show_mouse_clicks,
            show_keystrokes: req.settings.show_keystrokes,
            format,
            output_path: out_path.clone(),
            live_redactions: req.live_redactions,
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
                    .and_then(|ds| ds.into_iter().find(|d| d.id == req.display_id));
                let (dx, dy, dw, dh) = disp_opt
                    .map(|d| (d.logical_x, d.logical_y, d.logical_width, d.logical_height))
                    .unwrap_or((0.0, 0.0, 1728.0, 1117.0));
                let global_x = dx + req.logical_x;
                let global_y = dy + req.logical_y;
                let region_rect = Rect::from_min_size(
                    Pos2::new(global_x, global_y),
                    Vec2::new(req.logical_w, req.logical_h),
                );
                let hud_x = global_x.clamp(dx + 16.0, (dx + dw - 372.0).max(dx + 16.0));
                let hud_y = if req.logical_y >= 106.0 {
                    global_y - 54.0
                } else if req.logical_y + req.logical_h + 58.0 <= dh {
                    global_y + req.logical_h + 10.0
                } else {
                    (dy + dh - 72.0).max(dy + 48.0)
                };
                let action_tx = self.tray_hotkeys.tx.clone();
                let action_ctx = ctx.clone();
                let native_mode = self.platform.show_native_recording_hud(
                    global_x,
                    global_y,
                    req.logical_w,
                    req.logical_h,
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
                    viewport_id: egui::ViewportId::from_hash_of(format!("nullshot_rec_hud_{seq}")),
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
                self.tray_hotkeys.set_recording_state(true, false);
                self.last_message = if has_wm {
                    match self.lang {
                        Lang::Zh => format!("正在录制 {:?}（已实时叠加防泄密水印）…", format),
                        Lang::En => format!("Recording {:?} (live watermark active)…", format),
                    }
                } else {
                    match self.lang {
                        Lang::Zh => format!("正在录制 {:?}…", format),
                        Lang::En => format!("Recording {:?}…", format),
                    }
                };
            }
            Err(e) => {
                self.last_message = match self.lang {
                    Lang::Zh => format!("启动录屏失败: {e}"),
                    Lang::En => format!("Failed to start recording: {e}"),
                };
            }
        }
    }

    fn tick_countdown(&mut self, ctx: &egui::Context) {
        let Some(cd) = self.pending_countdown.take() else {
            return;
        };
        let now = Instant::now();
        match cd {
            PendingCountdown::DelayedCapture { fire_at, display } => {
                if now >= fire_at {
                    self.platform.hide_countdown_overlay();
                    self.launch_capture(ctx, CaptureIntent::Standard);
                } else {
                    let rem = (fire_at - now).as_secs_f32().ceil().max(1.0) as u8;
                    self.platform.show_countdown_overlay(
                        display.logical_x,
                        display.logical_y,
                        display.logical_width,
                        display.logical_height,
                        rem,
                        t("即将截图", "Capture"),
                    );
                    self.pending_countdown = Some(PendingCountdown::DelayedCapture { fire_at, display });
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
            PendingCountdown::DelayedRecord {
                fire_at,
                global_x,
                global_y,
                logical_w,
                logical_h,
                req,
            } => {
                if now >= fire_at {
                    self.platform.hide_countdown_overlay();
                    self.start_recording_now(ctx, req);
                } else {
                    let rem = (fire_at - now).as_secs_f32().ceil().max(1.0) as u8;
                    self.platform.show_countdown_overlay(
                        global_x,
                        global_y,
                        logical_w,
                        logical_h,
                        rem,
                        t("即将录屏", "Recording"),
                    );
                    self.pending_countdown = Some(PendingCountdown::DelayedRecord {
                        fire_at,
                        global_x,
                        global_y,
                        logical_w,
                        logical_h,
                        req,
                    });
                    ctx.request_repaint_after(Duration::from_millis(120));
                }
            }
        }
    }

    fn finish_active_scroll(&mut self, ctx: &egui::Context) {
        if let Some(scroll) = self.scroll_session.take() {
            if scroll.native_mode {
                self.platform.hide_native_scroll_hud();
            } else {
                self.close_child_viewport(ctx, scroll.viewport_id);
            }
            if let Some(stitched) = scroll.finish_and_take() {
                let summary = format!("{} ({}×{} px)", t("长图", "Scroll"), stitched.width, stitched.height);
                self.history.record_image(
                    HistoryKind::ScrollCapture,
                    &stitched,
                    None,
                    summary,
                    self.max_history_items,
                );
                self.push_history(format!(
                    "{} ({}×{} px)",
                    t("长图完成", "Scroll capture complete"),
                    stitched.width,
                    stitched.height
                ));
                self.open_image_in_editor(ctx, stitched);
            }
        }
    }

    fn cancel_active_scroll(&mut self, ctx: &egui::Context) {
        if let Some(scroll) = self.scroll_session.take() {
            if scroll.native_mode {
                self.platform.hide_native_scroll_hud();
            } else {
                self.close_child_viewport(ctx, scroll.viewport_id);
            }
            scroll.cancel();
            self.last_message = t("已取消滚动截图", "Scroll capture cancelled").into();
        }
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
            self.last_message = t(
                "请在系统设置中授予 NullShot 屏幕录制权限",
                "Please grant Screen Recording permission to NullShot in System Settings",
            )
            .into();
            return;
        }
        let Some(target_display) = self.active_display() else {
            self.last_message = t("未检测到可用显示器", "No active display detected").into();
            return;
        };
        let target_disp_id = target_display.id;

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
            self.beautify.clone(),
            self.record_setup.clone(),
            self.save_dir.clone(),
            self.export_format,
            self.jpeg_quality,
            self.filename_template.clone(),
        ));
        self.platform.enhance_overlay_windows_for_display(target_disp_id);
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
            self.tray_hotkeys.set_recording_state(false, false);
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
                    let kind = match hud.format {
                        RecordingFormat::Mp4 => HistoryKind::RecordingMp4,
                        RecordingFormat::Gif => HistoryKind::RecordingGif,
                    };
                    let summary = format!(
                        "{:?} {} ({}s)",
                        hud.format,
                        t("录屏", "Recording"),
                        (st_before.elapsed_ms / 1000).max(1)
                    );
                    self.history
                        .record_video(kind, path.clone(), summary, self.max_history_items);
                    self.push_history(format!("{}: {}", t("录屏已保存", "Recording saved"), path.display()));
                }
                Err(e) => {
                    self.last_message = format!("{}: {e}", t("停止录屏失败", "Failed to stop recording"));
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
            self.tray_hotkeys
                .set_recording_state(updated.is_recording, updated.is_paused);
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
                AppCommand::StartCaptureDelayed(secs) => self.start_delayed_capture(ctx, secs),
                AppCommand::StartQuickOcr => self.launch_capture(ctx, CaptureIntent::QuickOcr),
                AppCommand::StartScrollCapture => self.launch_capture(ctx, CaptureIntent::ScrollCapture),
                AppCommand::PinClipboard => self.pin_from_clipboard(ctx),
                AppCommand::TogglePins => self.toggle_all_pins_visibility(ctx),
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
                AppCommand::ScrollToggleAuto => {
                    if let Some(scroll) = &self.scroll_session {
                        scroll.toggle_auto_scroll();
                        scroll.sync_native_hud(&self.platform);
                    }
                }
                AppCommand::ScrollFinish => {
                    self.finish_active_scroll(ctx);
                }
                AppCommand::ScrollCancel => {
                    self.cancel_active_scroll(ctx);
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
                    self.last_message = t("已取消截图", "Capture cancelled").into();
                }
                OverlayOutcome::CopiedToClipboard { message, image } => {
                    self.close_child_viewport(ctx, vp_id);
                    self.history.record_image(
                        HistoryKind::Screenshot,
                        &image,
                        None,
                        message.clone(),
                        self.max_history_items,
                    );
                    self.push_history(message);
                }
                OverlayOutcome::SavedToFile { path, image } => {
                    self.close_child_viewport(ctx, vp_id);
                    let pbuf = PathBuf::from(&path);
                    self.history.record_image(
                        HistoryKind::Screenshot,
                        &image,
                        Some(&pbuf),
                        format!("{} ({}×{} px)", t("已保存", "Saved"), image.width, image.height),
                        self.max_history_items,
                    );
                    self.push_history(format!("{}: {path}", t("已保存", "Saved")));
                }
                OverlayOutcome::PinImage { image, pos } => {
                    self.close_child_viewport(ctx, vp_id);
                    let id = self.next_pin_id;
                    self.next_pin_id += 1;
                    self.history.record_image(
                        HistoryKind::Screenshot,
                        &image,
                        None,
                        format!("{} #{id} ({}×{} px)", t("贴图", "Pin"), image.width, image.height),
                        self.max_history_items,
                    );
                    self.pins.push(PinWindow::new(id, image, pos));
                    self.push_history(format!("{} #{id}", t("已贴图", "Pinned")));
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
                    let disp_opt = self
                        .platform
                        .displays()
                        .ok()
                        .and_then(|ds| ds.into_iter().find(|d| d.id == display_id));
                    let (dx, dy) = disp_opt
                        .map(|d| (d.logical_x, d.logical_y))
                        .unwrap_or((0.0, 0.0));
                    let global_x = dx + logical_x;
                    let global_y = dy + logical_y;
                    let action_tx = self.tray_hotkeys.tx.clone();
                    let action_ctx = ctx.clone();
                    match ActiveScrollSession::start(
                        seq,
                        self.platform.clone(),
                        display_id,
                        global_x,
                        global_y,
                        logical_x,
                        logical_y,
                        logical_w,
                        logical_h,
                        auto_scroll,
                        Box::new(move |act| {
                            let cmd = match act {
                                1 => AppCommand::ScrollToggleAuto,
                                2 => AppCommand::ScrollFinish,
                                _ => AppCommand::ScrollCancel,
                            };
                            let _ = action_tx.send(cmd);
                            action_ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
                            action_ctx.request_repaint();
                        }),
                    ) {
                        Ok(s) => {
                            let native = s.native_mode;
                            self.scroll_session = Some(s);
                            self.last_message = t("滚动截图采集中…", "Scroll capturing…").into();
                            if !native {
                                self.platform.enhance_overlay_windows();
                            }
                        }
                        Err(e) => {
                            self.last_message = format!("{}: {e}", t("滚动截图启动失败", "Failed to start scroll capture"));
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
                    // Remember user's chosen recording format / audio / mic / camera / mouse / countdown settings
                    self.record_setup = settings.clone();
                    self.persist_config();

                    let req = PendingRecordStart {
                        display_id,
                        logical_x,
                        logical_y,
                        logical_w,
                        logical_h,
                        settings: settings.clone(),
                        live_redactions,
                        watermark_override,
                    };
                    if settings.countdown_secs > 0 {
                        let disp_opt = self
                            .platform
                            .displays()
                            .ok()
                            .and_then(|ds| ds.into_iter().find(|d| d.id == display_id));
                        let (dx, dy) = disp_opt
                            .map(|d| (d.logical_x, d.logical_y))
                            .unwrap_or((0.0, 0.0));
                        let gx = dx + logical_x;
                        let gy = dy + logical_y;
                        let secs = settings.countdown_secs;
                        self.platform.show_countdown_overlay(
                            gx,
                            gy,
                            logical_w,
                            logical_h,
                            secs,
                            t("即将录屏", "Recording"),
                        );
                        self.pending_countdown = Some(PendingCountdown::DelayedRecord {
                            fire_at: Instant::now() + Duration::from_secs(secs as u64),
                            global_x: gx,
                            global_y: gy,
                            logical_w,
                            logical_h,
                            req,
                        });
                        self.last_message = match self.lang {
                            Lang::Zh => format!("{secs} 秒后开始录屏…"),
                            Lang::En => format!("Recording starts in {secs}s…"),
                        };
                        ctx.request_repaint_after(Duration::from_millis(120));
                    } else {
                        self.start_recording_now(ctx, req);
                    }
                }
            }
        }

        if !self.pins_hidden {
            let platform = self.platform.clone();
            let save_dir = self.save_dir.clone();
            let mut closed_pins = Vec::new();
            self.pins.retain_mut(|pin| {
                let keep = show_pin_window(ctx, pin, &platform, &save_dir);
                if !keep {
                    closed_pins.push(pin.viewport_id);
                }
                keep
            });
            for vp_id in closed_pins {
                self.close_child_viewport(ctx, vp_id);
            }
        }

        if let Some(scroll) = self.scroll_session.take() {
            if scroll.native_mode {
                scroll.sync_native_hud(&self.platform);
                self.scroll_session = Some(scroll);
                ctx.request_repaint_after(Duration::from_millis(150));
            } else {
                let vp_id = scroll.viewport_id;
                match show_scroll_hud(ctx, &scroll) {
                    ScrollHudAction::Continue => {
                        self.scroll_session = Some(scroll);
                    }
                    ScrollHudAction::Cancel => {
                        self.close_child_viewport(ctx, vp_id);
                        scroll.cancel();
                        self.last_message = t("已取消滚动截图", "Scroll capture cancelled").into();
                    }
                    ScrollHudAction::Finish => {
                        self.close_child_viewport(ctx, vp_id);
                        if let Some(stitched) = scroll.finish_and_take() {
                            self.history.record_image(
                                HistoryKind::ScrollCapture,
                                &stitched,
                                None,
                                format!("{} ({}×{} px)", t("长图", "Scroll"), stitched.width, stitched.height),
                                self.max_history_items,
                            );
                            self.push_history(format!(
                                "{} ({}×{} px)",
                                t("长图完成", "Scroll capture complete"),
                                stitched.width,
                                stitched.height
                            ));
                            self.open_image_in_editor(ctx, stitched);
                        }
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
                        let st_before = self.platform.recording_status();
                        self.close_child_viewport(ctx, vp_id);
                        self.close_child_viewport(ctx, frame_vp_id);
                        match self.platform.stop_recording() {
                            Ok(path) => {
                                let kind = match hud.format {
                        RecordingFormat::Mp4 => HistoryKind::RecordingMp4,
                        RecordingFormat::Gif => HistoryKind::RecordingGif,
                    };
                    let summary = format!(
                        "{:?} {} ({}s)",
                        hud.format,
                        t("录屏", "Recording"),
                        (st_before.elapsed_ms / 1000).max(1)
                    );
                    self.history
                        .record_video(kind, path.clone(), summary, self.max_history_items);
                    self.push_history(format!("{}: {}", t("录屏已保存", "Recording saved"), path.display()));
                            }
                            Err(e) => {
                                self.last_message = format!("{}: {e}", t("停止录屏失败", "Failed to stop recording"));
                            }
                        }
                    }
                }
            }
        }
    }

    fn ensure_redaction_preview(&mut self, ctx: &egui::Context) {
        let ppp = ctx.pixels_per_point().clamp(1.0, 3.0);
        let key = (self.default_redact.mode, self.default_redact.block_size);
        if self.preview_cache_key == Some(key) && self.preview_tex.is_some() {
            return;
        }
        let bg = match self.appearance {
            Appearance::Light => [246, 247, 250, 255],
            Appearance::Dark => [40, 42, 48, 255],
        };
        let bw = (180.0 * ppp).round() as u32;
        let bh = (28.0 * ppp).round() as u32;
        let pad_x = (6.0 * ppp).round() as i32;
        let pad_y = (4.0 * ppp).round() as i32;
        let rw = (168.0 * ppp).round() as u32;
        let rh = (20.0 * ppp).round() as u32;
        let base = RgbaImage::from_solid(bw, bh, bg).with_scale(ppp);
        let region = RedactionRegion::with_nonce(
            PhysicalRect::new(pad_x, pad_y, rw, rh),
            RedactionOptions {
                mode: self.default_redact.mode,
                block_size: ((self.default_redact.block_size as f32 * 0.5 * ppp).round() as u32).max(6),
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
        self.tick_countdown(ctx);
        if let Some(scroll) = &self.scroll_session {
            if scroll.native_mode {
                scroll.sync_native_hud(&self.platform);
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }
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
                let l = self.lang;
                let capture_hk = self.hotkeys.label_or_empty(HotkeySlot::Capture);
                if sidebar_primary_capture_button(ui, tr(l, "开始截图", "Capture"), &capture_hk, &p) {
                    self.launch_capture(&ctx, CaptureIntent::Standard);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let w3 = (ui.available_width() - 10.0) / 3.0;
                    for (lbl, tip, act) in [
                        ("3s", tr(l, "延时 3 秒截图（适合截右键/悬停菜单）", "Capture after 3s delay"), 0u8),
                        ("5s", tr(l, "延时 5 秒截图", "Capture after 5s delay"), 1u8),
                        (tr(l, "贴图", "Pin"), tr(l, "把剪贴板里的图片一键置顶贴图", "Pin clipboard image on top"), 2u8),
                    ] {
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(w3, 24.0), Sense::click());
                        ui.painter().rect_filled(
                            r,
                            CornerRadius::same(6),
                            if resp.hovered() { p.row_hover } else { p.track_bg },
                        );
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            lbl,
                            FontId::proportional(11.0),
                            p.text_secondary,
                        );
                        if resp.on_hover_text(tip).clicked() {
                            match act {
                                0 => self.start_delayed_capture(&ctx, 3),
                                1 => self.start_delayed_capture(&ctx, 5),
                                _ => self.pin_from_clipboard(&ctx),
                            }
                        }
                    }
                });

                ui.add_space(14.0);
                sidebar_section_label(ui, tr(l, "工作台", "WORKSPACE"), &p);
                ui.add_space(4.0);
                if sidebar_nav_row(ui, IconKind::History, tr(l, "历史记录", "History"), self.active_tab == NavTab::History, &p) {
                    self.active_tab = NavTab::History;
                }
                if sidebar_nav_row(ui, IconKind::AutoShield, tr(l, "防 AI 打码", "Redaction"), self.active_tab == NavTab::Redaction, &p) {
                    self.active_tab = NavTab::Redaction;
                }
                if sidebar_nav_row(ui, IconKind::Watermark, tr(l, "水印与溯源", "Watermark"), self.active_tab == NavTab::Watermark, &p) {
                    self.active_tab = NavTab::Watermark;
                }
                if sidebar_nav_row(ui, IconKind::Record, tr(l, "录屏与长图", "Recording"), self.active_tab == NavTab::Recording, &p) {
                    self.active_tab = NavTab::Recording;
                }
                if sidebar_nav_row(ui, IconKind::Sliders, tr(l, "通用与权限", "General"), self.active_tab == NavTab::General, &p) {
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
                            AppearancePreference::System => tr(l, "外观：跟随系统（点击切换）", "Appearance: System (click to cycle)"),
                            AppearancePreference::Light => tr(l, "外观：浅色（点击切换）", "Appearance: Light (click to cycle)"),
                            AppearancePreference::Dark => tr(l, "外观：深色（点击切换）", "Appearance: Dark (click to cycle)"),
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
                                tr(l, "退出", "Quit"),
                                FontId::proportional(11.5),
                                if quit_resp.hovered() {
                                    Color32::from_rgb(235, 64, 52)
                                } else {
                                    p.text_secondary
                                },
                            );
                            if quit_resp.on_hover_text(tr(l, "完全退出 NullShot (⌘Q)", "Quit NullShot (⌘Q)")).clicked() {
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
                                tr(l, "收起", "Hide"),
                                FontId::proportional(11.5),
                                p.text_secondary,
                            );
                            if hide_resp
                                .on_hover_text(tr(
                                    l,
                                    "收起到顶部菜单栏，并隐藏程序坞与 ⌘+Tab 图标",
                                    "Hide to menu bar (removes Dock & ⌘+Tab icon)",
                                ))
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
                                let banner_msg = match self.lang {
                                    Lang::Zh => format!("● 正在录屏中（按 {rec_hk} 或点右侧按钮随时停止并保存）"),
                                    Lang::En => format!("● Recording in progress (press {rec_hk} or click Stop to save)"),
                                };
                                ui.label(
                                    egui::RichText::new(banner_msg)
                                        .size(12.0)
                                        .strong()
                                        .color(Color32::from_rgb(235, 64, 52)),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(t("停止录屏", "Stop")).clicked() {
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
                                    egui::RichText::new(t(
                                        "需要授予 macOS 屏幕录制权限才能截屏与录屏",
                                        "Screen Recording permission is required to capture and record",
                                    ))
                                    .size(12.0)
                                    .color(p.amber),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(t("去授权", "Grant")).clicked() {
                                        self.platform.request_screen_permission();
                                    }
                                });
                            });
                        });
                    ui.add_space(12.0);
                }

                self.poll_forensic_decoder(&ctx);
                self.poll_update_checker(&ctx);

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

                // Click-through Pin recovery banner
                if self.pins.iter().any(|pin| pin.click_through) {
                    egui::Frame::new()
                        .fill(Color32::from_rgba_unmultiplied(0, 122, 255, 22))
                        .corner_radius(CornerRadius::same(9))
                        .stroke(Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 90)))
                        .inner_margin(egui::Margin::symmetric(12, 7))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(t(
                                        "当前有贴图处于鼠标穿透模式",
                                        "One or more pinned images are in click-through mode",
                                    ))
                                    .size(12.0)
                                    .color(p.accent),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button(t("恢复可交互", "Restore Interactive")).clicked() {
                                        for pin in &mut self.pins {
                                            if pin.click_through {
                                                pin.click_through = false;
                                                pin.opacity = 1.0;
                                                self.platform
                                                    .set_pin_window_click_through(&pin.title(), false);
                                            }
                                        }
                                        self.last_message = t(
                                            "已恢复全部穿透贴图的可交互状态",
                                            "Restored interactivity for all click-through pins",
                                        )
                                        .into();
                                    }
                                });
                            });
                        });
                    ui.add_space(10.0);
                }

                match self.active_tab {
                    NavTab::History => self.render_history_tab(ui, &ctx, &p),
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
    fn render_history_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        let l = self.lang;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(tr(l, "捕获历史", "Capture History"))
                        .size(17.0)
                        .strong()
                        .color(p.text_primary),
                );
                let count = self.history.entries.len();
                let sub = match l {
                    Lang::Zh => format!("共 {count} 条本地记录 · 重启自动保留，支持重复制、二次标注编辑与一键贴图"),
                    Lang::En => format!("{count} local items · Persisted across restarts; copy, re-edit, pin, or drag out"),
                };
                ui.label(egui::RichText::new(sub).size(11.5).color(p.text_secondary));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.history.entries.is_empty() && ui.small_button(tr(l, "清空历史", "Clear All")).clicked() {
                    self.history.clear_all();
                    self.history_thumbs.clear();
                    self.last_message = tr(l, "已清空历史记录", "Capture history cleared").into();
                }
            });
        });
        ui.add_space(12.0);

        if self.history.entries.is_empty() {
            inset_group(ui, p, |ui| {
                ui.add_space(34.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        egui::RichText::new(tr(l, "暂无捕获历史", "No Capture History Yet"))
                            .size(14.0)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(tr(
                            l,
                            "每次截图、滚动长图或录屏后，都会自动保存在这里方便随时取用",
                            "Every screenshot, scrolling capture, and recording is saved here for instant reuse",
                        ))
                        .size(11.5)
                        .color(p.text_muted),
                    );
                });
                ui.add_space(34.0);
            });
            return;
        }

        let entries = self.history.entries.clone();
        let mut to_copy_img: Option<PathBuf> = None;
        let mut to_copy_file: Option<PathBuf> = None;
        let mut to_edit: Option<PathBuf> = None;
        let mut to_pin: Option<PathBuf> = None;
        let mut to_reveal: Option<PathBuf> = None;
        let mut to_delete: Option<String> = None;

        let mut to_drag_out: Option<PathBuf> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                inset_group(ui, p, |ui| {
                    for (idx, entry) in entries.iter().enumerate() {
                        if idx > 0 {
                            inset_divider(ui, p);
                        }
                        let is_img = matches!(
                            entry.kind,
                            HistoryKind::Screenshot | HistoryKind::ScrollCapture
                        );
                        if is_img && !self.history_thumbs.contains_key(&entry.id) {
                            if let Some(tp) = entry.thumb_path.as_ref().filter(|p| p.exists()) {
                                if let Ok(img) = load_rgba_from_file(tp) {
                                    let ci = ColorImage::from_rgba_unmultiplied(
                                        [img.width as usize, img.height as usize],
                                        &img.pixels,
                                    );
                                    let tex = ctx.load_texture(
                                        format!("hist_thumb_{}", entry.id),
                                        ci,
                                        TextureOptions::LINEAR,
                                    );
                                    self.history_thumbs.insert(entry.id.clone(), tex);
                                }
                            }
                        }

                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            // Left thumbnail box (72x48) — drag directly out into WeChat / Lark / Browser / Finder!
                            let (tr_r, tr_resp) =
                                ui.allocate_exact_size(Vec2::new(72.0, 48.0), Sense::drag());
                            if tr_resp.drag_started() {
                                to_drag_out = Some(entry.file_path.clone());
                            }
                            let tr_resp = tr_resp.on_hover_text(tr(
                                self.lang,
                                "按住缩略图可直接拖进微信 / 飞书 / 浏览器 / 访达",
                                "Drag thumbnail directly into Slack / Finder / Browser",
                            ));
                            ui.painter().rect_filled(tr_r, CornerRadius::same(6), p.track_bg);
                            if let Some(tex) = self.history_thumbs.get(&entry.id) {
                                ui.painter().image(
                                    tex.id(),
                                    tr_r,
                                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                                    Color32::WHITE,
                                );
                            } else {
                                ui.painter().text(
                                    tr_r.center(),
                                    egui::Align2::CENTER_CENTER,
                                    entry.kind.badge(),
                                    FontId::monospace(12.0),
                                    p.text_muted,
                                );
                            }
                            ui.painter().rect_stroke(
                                tr_r,
                                CornerRadius::same(6),
                                Stroke::new(
                                    if tr_resp.hovered() { 1.1 } else { 0.7 },
                                    if tr_resp.hovered() { p.accent } else { p.border },
                                ),
                                egui::StrokeKind::Inside,
                            );

                            ui.add_space(4.0);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 2.0;
                                ui.horizontal(|ui| {
                                    let badge_col = match entry.kind {
                                        HistoryKind::Screenshot => p.accent,
                                        HistoryKind::ScrollCapture => p.green,
                                        HistoryKind::RecordingMp4 => Color32::from_rgb(235, 64, 52),
                                        HistoryKind::RecordingGif => Color32::from_rgb(168, 85, 247),
                                    };
                                    ui.label(
                                        egui::RichText::new(entry.kind.badge())
                                            .size(10.5)
                                            .strong()
                                            .color(badge_col),
                                    );
                                    ui.label(
                                        egui::RichText::new(&entry.summary)
                                            .size(12.0)
                                            .color(p.text_primary),
                                    );
                                });
                                let meta = if entry.width > 0 {
                                    format!("{} · {}×{} px", entry.timestamp, entry.width, entry.height)
                                } else {
                                    format!(
                                        "{} · {}",
                                        entry.timestamp,
                                        entry
                                            .file_path
                                            .file_name()
                                            .and_then(|s| s.to_str())
                                            .unwrap_or("")
                                    )
                                };
                                ui.label(egui::RichText::new(meta).size(10.5).color(p.text_muted));
                            });

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                if ui.small_button(tr(l, "删", "Del")).clicked() {
                                    to_delete = Some(entry.id.clone());
                                }
                                if ui.small_button(tr(l, "访达", "Reveal")).clicked() {
                                    to_reveal = Some(entry.file_path.clone());
                                }
                                if is_img {
                                    if ui.small_button(tr(l, "贴图", "Pin")).clicked() {
                                        to_pin = Some(entry.file_path.clone());
                                    }
                                    if ui.small_button(tr(l, "编辑", "Edit")).clicked() {
                                        to_edit = Some(entry.file_path.clone());
                                    }
                                    if ui.small_button(tr(l, "复制", "Copy")).clicked() {
                                        to_copy_img = Some(entry.file_path.clone());
                                    }
                                } else if ui.small_button(tr(l, "复制", "Copy")).clicked() {
                                    to_copy_file = Some(entry.file_path.clone());
                                }
                            });
                        });
                        ui.add_space(8.0);
                    }
                });
                ui.add_space(8.0);
            });

        if let Some(p_copy) = to_copy_img {
            match load_rgba_from_file(&p_copy).and_then(|img| {
                export_clean_png(&img).map_err(|e| e.to_string())
            }) {
                Ok(png) => {
                    if self.platform.copy_image_to_clipboard(&png).is_ok() {
                        self.last_message = tr(
                            l,
                            "已从历史记录复制无痕净图到剪贴板",
                            "Copied clean PNG from history to clipboard",
                        )
                        .into();
                    }
                }
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "复制失败", "Copy failed")),
            }
        }
        if let Some(p_file) = to_copy_file {
            match self.platform.copy_file_to_clipboard(&p_file) {
                Ok(()) => self.last_message = tr(l, "已复制录屏文件到剪贴板", "Copied recording file to clipboard").into(),
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "复制失败", "Copy failed")),
            }
        }
        if let Some(p_edit) = to_edit {
            match load_rgba_from_file(&p_edit) {
                Ok(img) => self.open_image_in_editor(ctx, img),
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "打开历史图片失败", "Failed to open history image")),
            }
        }
        if let Some(p_pin) = to_pin {
            match load_rgba_from_file(&p_pin) {
                Ok(img) => {
                    let id = self.next_pin_id;
                    self.next_pin_id += 1;
                    self.pins.push(PinWindow::new(id, img, Pos2::new(220.0, 160.0)));
                    self.platform.enhance_overlay_windows();
                    self.last_message = match l {
                        Lang::Zh => format!("已从历史记录贴图 #{id}"),
                        Lang::En => format!("Pinned from history #{id}"),
                    };
                }
                Err(e) => self.last_message = format!("{}: {e}", tr(l, "贴图失败", "Pin failed")),
            }
        }
        if let Some(p_drag) = to_drag_out {
            if self.platform.start_file_drag(&p_drag) {
                self.last_message = tr(
                    self.lang,
                    "正在拖拽文件到目标应用…",
                    "Dragging file to target app…",
                )
                .into();
            }
        }
        if let Some(p_rev) = to_reveal {
            reveal_file_in_file_manager(&p_rev);
        }
        if let Some(id) = to_delete {
            self.history.remove_by_id(&id);
            self.history_thumbs.remove(&id);
            self.last_message = tr(l, "已删除该条历史记录", "History item deleted").into();
        }
    }

    fn render_redaction_tab(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, p: &Palette) {
        self.ensure_redaction_preview(ctx);
        let l = self.lang;

        ui.label(
            egui::RichText::new(tr(l, "防 AI 不可逆打码", "Anti-AI Irreversible Redaction"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "彻底销毁原像素（互信息为 0），导出自动剥离全部图片元数据。",
                "Zero mutual information with source pixels. All image metadata is stripped on export.",
            ))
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
                    ui.add(
                        egui::Image::new((tex.id(), Vec2::new(168.0, 20.0)))
                            .corner_radius(CornerRadius::same(4)),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(tr(l, "实时效果预览", "Live Preview"))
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
                    (tr(l, "伪马赛克", "Fake Mosaic"), RedactionMode::FakeMosaic),
                    (tr(l, "无痕擦除", "Smart Erase"), RedactionMode::SmartErase),
                    (tr(l, "伪磨砂", "Frosted"), RedactionMode::FrostedNoise),
                    (tr(l, "语义斜纹", "Hatched"), RedactionMode::SemanticMask),
                    (tr(l, "纯色", "Solid"), RedactionMode::SolidBlock),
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
                tr(l, "OCR 边界防漏字", "OCR Edge Snap"),
                Some(tr(
                    l,
                    "开启后仅局部对齐单行上下沿，防止露出字母笔画",
                    "Snaps vertically to single-line text bounds to prevent ascender/descender leaks",
                )),
                p,
                |ui| {
                    mac_toggle(ui, &mut self.default_redact.snap_to_ocr, p);
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "安全外扩边距", "Safety Padding"),
                Some(tr(l, "自动向外多覆写少量像素", "Expands redaction bounds outward by extra pixels")),
                p,
                |ui| {
                    mac_slider(ui, &mut self.default_redact.safe_padding_px, 0, 10, " px", p);
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "长度随机扰动", "Length Jitter"),
                Some(tr(
                    l,
                    "向右随机延伸，防止 AI 通过块长推断字数",
                    "Randomly extends right edge to hide character-length side channels",
                )),
                p,
                |ui| {
                    let mut jitter = self.default_redact.length_jitter_px as i32;
                    mac_slider(ui, &mut jitter, 0, 36, " px", p);
                    self.default_redact.length_jitter_px = jitter.max(0) as u32;
                },
            );
            inset_divider(ui, p);
            setting_row(ui, tr(l, "伪马赛克颗粒", "Fake Mosaic Block Size"), None, p, |ui| {
                let mut block = self.default_redact.block_size as i32;
                mac_slider(ui, &mut block, 8, 28, " px", p);
                self.default_redact.block_size = block.max(6) as u32;
            });
        });
    }

    fn ensure_watermark_preview(&mut self, ctx: &egui::Context, logical_w: f32) {
        let ppp = ctx.pixels_per_point().clamp(1.0, 3.0);
        let logical_w = logical_w.round().clamp(260.0, 640.0);
        let logical_h = 138.0f32;
        let mut h = DefaultHasher::new();
        if let Ok(js) = serde_json::to_string(&self.watermark) {
            js.hash(&mut h);
        }
        (self.appearance == Appearance::Dark).hash(&mut h);
        (self.lang == Lang::En).hash(&mut h);
        (logical_w as u32).hash(&mut h);
        ((ppp * 100.0).round() as u32).hash(&mut h);
        let key = h.finish();
        if self.wm_preview_hash == key && self.wm_preview_tex.is_some() {
            return;
        }

        // Render at exact native Retina HiDPI physical resolution (1:1 pixel parity, ZERO blurry upscaling!)
        let w = (logical_w * ppp).round() as u32;
        let h_px = (logical_h * ppp).round() as u32;
        let mut sample = RgbaImage::from_solid(w, h_px, [247, 249, 252, 255]).with_scale(ppp);
        for y in 0..h_px {
            for x in (w / 2)..w {
                sample.set_pixel(x, y, [26, 30, 40, 255]);
            }
        }
        let mut prep = core_engine::CaptureSession::new(sample);
        prep.push_annotation(core_engine::Annotation::Text {
            x: 16.0 * ppp,
            y: 22.0 * ppp,
            content: tr(
                self.lang,
                "Confidential Spec\n合同编号 #2026-NS",
                "Confidential Spec\nDoc ID #2026-NS",
            )
            .into(),
            color: [42, 48, 62, 255],
            font_size: 15.0 * ppp,
        });
        prep.push_annotation(core_engine::Annotation::Text {
            x: (w / 2) as f32 + 16.0 * ppp,
            y: 22.0 * ppp,
            content: "fn redact_zero_info()\n// Rust + Metal GPU".into(),
            color: [216, 224, 240, 255],
            font_size: 14.5 * ppp,
        });
        let base = prep.render_flattened(false);

        let mut preview_cfg = self.watermark.clone();
        // Always preview visible effect in the miniature canvas unless user chose pure stealth preset
        if preview_cfg.active_preset_id != "stealth_blind" {
            preview_cfg.visible_enabled = true;
        }
        preview_cfg.font_size = (preview_cfg.font_size * 0.72).clamp(11.0, 22.0);
        let mut wm_ctx = WatermarkContext::new("Safari", base.width, base.height, ppp);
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
        self.last_message = match self.lang {
            Lang::Zh => format!("正在解码暗水印：{file_name}…"),
            Lang::En => format!("Decoding blind watermark: {file_name}…"),
        };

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
                        self.last_message = match self.lang {
                            Lang::Zh => format!(
                                "暗水印验真成功：{}（置信度 {:.0}%）",
                                res.text,
                                res.confidence * 100.0
                            ),
                            Lang::En => format!(
                                "Blind watermark verified: {} ({:.0}% confidence)",
                                res.text,
                                res.confidence * 100.0
                            ),
                        };
                    }
                    Ok(None) => {
                        self.last_message = match self.lang {
                            Lang::Zh => format!("未在 {} 中检测到匹配当前密钥的暗水印", msg.file_name),
                            Lang::En => format!("No matching blind watermark found in {}", msg.file_name),
                        };
                    }
                    Err(e) => {
                        self.last_message = format!("{}: {e}", t("暗水印解码失败", "Blind watermark decode failed"));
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
        let l = self.lang;
        let preview_w = (ui.available_width() - 28.0).clamp(260.0, 640.0);
        self.ensure_watermark_preview(ctx, preview_w);
        let mut changed = false;

        ui.label(
            egui::RichText::new(tr(l, "抗 AI 水印与隐形溯源", "Anti-AI Watermark & Forensic Trace"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "明水印抗 AI 去除（自适应反色 + 微扰动）· 暗水印 2D-DCT 抗微信压缩/裁剪溯源。",
                "Visible anti-AI watermark (adaptive contrast + micro-jitter) · Invisible 2D-DCT forensic trace.",
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(10.0);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height((ui.available_height() - 24.0).max(160.0))
            .show(ui, |ui| {
                // 1. Live dual-tone preview + 6 one-click scenario presets
                inset_group(ui, p, |ui| {
                    ui.add_space(8.0);
                    if let Some((tex, pw, ph)) = &self.wm_preview_tex {
                        let avail_w = ui.available_width().clamp(260.0, 640.0);
                        let aspect = (*ph as f32) / (*pw as f32).max(1.0);
                        let disp_h = (avail_w * aspect).clamp(96.0, 210.0);
                        let resp = ui.add(
                            egui::Image::new((tex.id(), Vec2::new(avail_w, disp_h)))
                                .corner_radius(CornerRadius::same(7)),
                        );
                        ui.painter().rect_stroke(
                            resp.rect,
                            CornerRadius::same(7),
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
                            let name = watermark_preset_name(&preset.id, &preset.name);
                            let desc = watermark_preset_desc(&preset.id, &preset.description);
                            let btn = egui::Button::new(
                                egui::RichText::new(name)
                                    .size(11.5)
                                    .color(if active { Color32::WHITE } else { p.text_primary }),
                            )
                            .fill(if active { p.accent } else { p.track_bg })
                            .corner_radius(CornerRadius::same(6));
                            if ui.add(btn).on_hover_text(desc).clicked() {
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
                        tr(l, "截图默认开启明水印", "Auto-Apply Visible Watermark"),
                        Some(tr(
                            l,
                            "关闭时仅在截图工具栏按需开启；开启后每次截图自动叠加",
                            "When off, enable per-shot from the overlay toolbar; when on, applies to every screenshot",
                        )),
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
                        tr(l, "所有截图静默嵌入暗水印", "Silent Blind Watermark on Every Shot"),
                        Some(tr(
                            l,
                            "肉眼不可见，抗微信压缩与任意裁剪，随时可溯源",
                            "Invisible to the eye, survives JPEG re-compression and cropping for forensic tracing",
                        )),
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
                        tr(l, "录屏实时叠加水印", "Live Watermark on Screen Recording"),
                        Some(tr(
                            l,
                            "硬件 MP4 / GIF 录屏时 60fps 同步烧录可见防泄密水印",
                            "Burns visible anti-leak watermark into hardware MP4 / GIF recordings at 60fps",
                        )),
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
                            (tr(l, "抗 AI 平铺", "Anti-AI Tiled"), WatermarkStyle::AntiAiTiled),
                            (tr(l, "PNG 图片", "PNG Image"), WatermarkStyle::ImageWatermark),
                            (tr(l, "角标", "Corner"), WatermarkStyle::CornerStamp),
                            (tr(l, "底部 EXIF 栏", "EXIF Footer"), WatermarkStyle::FooterFrame),
                            (tr(l, "区域盖印", "Region"), WatermarkStyle::RegionStamp),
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
                            tr(l, "明水印文案模板", "Watermark Text Template"),
                            Some(tr(
                                l,
                                "支持 {{user}} {{date}} {{time}} {{window}} {{id}} {{size}}",
                                "Variables: {{user}} {{date}} {{time}} {{window}} {{id}} {{size}}",
                            )),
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
                                .unwrap_or_else(|| {
                                    tr(
                                        l,
                                        "未选择（请上传透明底 PNG Logo / 签名 / 印章）",
                                        "None selected (choose a transparent PNG logo or stamp)",
                                    )
                                    .into()
                                });
                            setting_row(ui, tr(l, "水印 PNG 图片", "Watermark PNG Image"), Some(&img_desc), p, |ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if ui.button(tr(l, "上传 PNG…", "Upload PNG…")).clicked() {
                                    if let Some(path) = rfd::FileDialog::new()
                                        .set_title(tr(
                                            l,
                                            "选择 PNG 水印图片（推荐透明背景）",
                                            "Select PNG Watermark Image (transparent background recommended)",
                                        ))
                                        .add_filter(tr(l, "PNG / 图片", "PNG / Image"), &["png", "jpg", "jpeg"])
                                        .pick_file()
                                    {
                                        self.watermark.logo_path = Some(path);
                                        self.watermark.visible_enabled = true;
                                        changed = true;
                                    }
                                }
                                if self.watermark.logo_path.is_some()
                                    && ui.button(tr(l, "清除", "Clear")).clicked()
                                {
                                    self.watermark.logo_path = None;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "图片排布方式", "Image Layout"),
                                Some(tr(
                                    l,
                                    "满屏平铺防盗图；单图模式适合品牌 Logo 或电子印章",
                                    "Tiled fills the frame; Single works great for brand logos or stamps",
                                )),
                                p,
                                |ui| {
                                    if segmented_control(
                                        ui,
                                        &mut self.watermark.image_layout,
                                        &[
                                            (tr(l, "满屏斜向平铺", "Diagonal Tiled"), ImageWatermarkLayout::Tiled),
                                            (tr(l, "单图印章", "Single Stamp"), ImageWatermarkLayout::Single),
                                        ],
                                        p,
                                        false,
                                    ) {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "图片大小", "Image Scale"), None, p, |ui| {
                                let mut sc = (self.watermark.logo_scale * 100.0).round() as i32;
                                let old = sc;
                                mac_slider(ui, &mut sc, 25, 250, "%", p);
                                if sc != old {
                                    self.watermark.logo_scale = sc as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "透明度", "Opacity"), None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 6, 100, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "旋转角度", "Rotation"), None, p, |ui| {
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
                                    setting_row(
                                        ui,
                                        tr(l, "平铺间距", "Tile Spacing"),
                                        Some(tr(l, "数值越小越密集", "Lower values produce denser tiling")),
                                        p,
                                        |ui| {
                                            let mut sp = (self.watermark.tile_spacing * 100.0).round() as i32;
                                            let old = sp;
                                            mac_slider(ui, &mut sp, 60, 200, "%", p);
                                            if sp != old {
                                                self.watermark.tile_spacing = sp as f32 / 100.0;
                                                changed = true;
                                            }
                                        },
                                    );
                                    inset_divider(ui, p);
                                    setting_row(
                                        ui,
                                        tr(l, "抗 AI 微随机扰动", "Anti-AI Micro-Jitter"),
                                        Some(tr(
                                            l,
                                            "每个 PNG 单元轻微抖动角度/缩放/色偏，防 AI 批量去水印",
                                            "Subtly randomizes angle, scale, and tint per tile to defeat AI removal",
                                        )),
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
                                    setting_row(ui, tr(l, "锚点位置", "Anchor Position"), None, p, |ui| {
                                        if segmented_control(
                                            ui,
                                            &mut self.watermark.anchor,
                                            &[
                                                (tr(l, "左上", "TL"), WatermarkAnchor::TopLeft),
                                                (tr(l, "右上", "TR"), WatermarkAnchor::TopRight),
                                                (tr(l, "左下", "BL"), WatermarkAnchor::BottomLeft),
                                                (tr(l, "右下", "BR"), WatermarkAnchor::BottomRight),
                                                (tr(l, "居中", "Center"), WatermarkAnchor::Center),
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
                            setting_row(ui, tr(l, "透明度", "Opacity"), None, p, |ui| {
                                let mut pct = (self.watermark.opacity * 100.0).round() as i32;
                                let old = pct;
                                mac_slider(ui, &mut pct, 6, 85, "%", p);
                                if pct != old {
                                    self.watermark.opacity = pct as f32 / 100.0;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "字号大小", "Font Size"), None, p, |ui| {
                                let mut fs = self.watermark.font_size.round() as i32;
                                let old_fs = fs;
                                mac_slider(ui, &mut fs, 12, 42, " px", p);
                                if fs != old_fs {
                                    self.watermark.font_size = fs as f32;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "倾斜角度", "Angle"), None, p, |ui| {
                                let mut ang = self.watermark.angle_deg.round() as i32;
                                let old_ang = ang;
                                mac_slider(ui, &mut ang, -55, 55, "°", p);
                                if ang != old_ang {
                                    self.watermark.angle_deg = ang as f32;
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "平铺间距", "Tile Spacing"),
                                Some(tr(l, "数值越小越密集", "Lower values produce denser tiling")),
                                p,
                                |ui| {
                                    let mut sp = (self.watermark.tile_spacing * 100.0).round() as i32;
                                    let old_sp = sp;
                                    mac_slider(ui, &mut sp, 60, 180, "%", p);
                                    if sp != old_sp {
                                        self.watermark.tile_spacing = sp as f32 / 100.0;
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(
                                ui,
                                tr(l, "自适应局部反色", "Adaptive Contrast"),
                                Some(tr(
                                    l,
                                    "自动按底图明暗切换深/浅色字，防阈值一刀切",
                                    "Switches text light/dark per local background brightness",
                                )),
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
                                tr(l, "抗 AI 微随机扰动", "Anti-AI Micro-Jitter"),
                                Some(tr(
                                    l,
                                    "随机微抖角度、字号与像素色偏，打破 AI 周期去水印先验",
                                    "Randomizes angle, size, and color offset to break AI removal priors",
                                )),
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
                            setting_row(ui, tr(l, "角标样式", "Badge Style"), None, p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.badge_style,
                                    &[
                                        (tr(l, "毛玻璃胶囊", "Frosted Pill"), WatermarkBadgeStyle::FrostedPill),
                                        (tr(l, "极简纯字", "Minimal"), WatermarkBadgeStyle::Minimal),
                                    ],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "锚点位置", "Anchor Position"), None, p, |ui| {
                                if segmented_control(
                                    ui,
                                    &mut self.watermark.anchor,
                                    &[
                                        (tr(l, "左上", "TL"), WatermarkAnchor::TopLeft),
                                        (tr(l, "右上", "TR"), WatermarkAnchor::TopRight),
                                        (tr(l, "左下", "BL"), WatermarkAnchor::BottomLeft),
                                        (tr(l, "右下", "BR"), WatermarkAnchor::BottomRight),
                                        (tr(l, "居中", "Center"), WatermarkAnchor::Center),
                                    ],
                                    p,
                                    false,
                                ) {
                                    changed = true;
                                }
                            });
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "不透明度", "Opacity"), None, p, |ui| {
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
                            setting_row(
                                ui,
                                tr(l, "签名栏配色", "Footer Theme"),
                                Some(tr(l, "在截图外底部延展，零遮挡正文", "Appends cleanly below the image with zero overlap")),
                                p,
                                |ui| {
                                    if segmented_control(
                                        ui,
                                        &mut self.watermark.footer_theme,
                                        &[
                                            (tr(l, "浅色纸感", "Light"), FooterTheme::Light),
                                            (tr(l, "深色暗黑", "Dark"), FooterTheme::Dark),
                                        ],
                                        p,
                                        false,
                                    ) {
                                        changed = true;
                                    }
                                },
                            );
                            inset_divider(ui, p);
                            setting_row(ui, tr(l, "右侧 EXIF 信息", "Right EXIF Metadata"), None, p, |ui| {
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
                            .unwrap_or_else(|| {
                                tr(l, "未选择（支持透明 PNG / JPG）", "None selected (PNG / JPG)").into()
                            });
                        setting_row(ui, tr(l, "自定义 Logo", "Custom Logo"), Some(&logo_desc), p, |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui.button(tr(l, "选择图片…", "Choose…")).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr(l, "选择水印 Logo（推荐透明 PNG）", "Select Watermark Logo (transparent PNG recommended)"))
                                    .add_filter(tr(l, "图片", "Image"), &["png", "jpg", "jpeg"])
                                    .pick_file()
                                {
                                    self.watermark.logo_path = Some(path);
                                    changed = true;
                                }
                            }
                            if self.watermark.logo_path.is_some()
                                && ui.button(tr(l, "清除", "Clear")).clicked()
                            {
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
                    let byte_sub = match l {
                        Lang::Zh => format!(
                            "预览: {} ({}/{} 字节，超出自动截断)",
                            expanded,
                            expanded.len(),
                            MAX_BLIND_PAYLOAD_BYTES
                        ),
                        Lang::En => format!(
                            "Preview: {} ({}/{} bytes max)",
                            expanded,
                            expanded.len(),
                            MAX_BLIND_PAYLOAD_BYTES
                        ),
                    };
                    setting_row(ui, tr(l, "暗水印溯源信息", "Blind Trace Payload"), Some(&byte_sub), p, |ui| {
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
                        tr(l, "专属溯源密钥", "Secret Trace Key"),
                        Some(tr(
                            l,
                            "解码与防伪造必需，未知密钥无法读取或伪造",
                            "Required for decoding and verification; unreadable without the exact key",
                        )),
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
                        tr(l, "暗水印抗压缩强度", "Blind Embed Strength"),
                        Some(tr(
                            l,
                            "推荐 18（肉眼无感 + 抗微信压缩）；越高抗破坏越强",
                            "18 recommended (invisible + JPEG-resilient); higher is more robust",
                        )),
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
                        tr(l, "暗水印验真解码器", "Forensic Blind Decoder"),
                        Some(tr(
                            l,
                            "支持直接把 PNG / JPG 图片拖进本窗口，或点击选图一键溯源",
                            "Drag & drop any PNG/JPG onto this window, or pick a file to verify",
                        )),
                        p,
                        |ui| {
                            let btn_label = if self.forensic_busy {
                                tr(l, "正在解码…", "Decoding…")
                            } else {
                                tr(l, "选择图片验真…", "Verify Image…")
                            };
                            if ui.add_enabled(!self.forensic_busy, egui::Button::new(btn_label)).clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .set_title(tr(l, "选择要提取暗水印的图片", "Select Image to Decode Blind Watermark"))
                                    .add_filter(tr(l, "图片", "Image"), &["png", "jpg", "jpeg"])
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
                                                    egui::RichText::new(format!(
                                                        "{}: {}",
                                                        tr(l, "溯源命中", "Verified Trace"),
                                                        found.text
                                                    ))
                                                    .size(12.5)
                                                    .strong()
                                                    .color(p.text_primary),
                                                );
                                                let conf_msg = match l {
                                                    Lang::Zh => format!("校验通过 · 置信度 {:.0}%", found.confidence * 100.0),
                                                    Lang::En => format!("Verified · {:.0}% confidence", found.confidence * 100.0),
                                                };
                                                ui.label(
                                                    egui::RichText::new(conf_msg)
                                                        .size(10.5)
                                                        .color(p.text_secondary),
                                                );
                                            });
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                if ui.small_button(tr(l, "复制", "Copy")).clicked() {
                                                    let _ = self.platform.copy_text_to_clipboard(&found.text);
                                                    self.last_message = tr(
                                                        l,
                                                        "已复制暗水印溯源信息",
                                                        "Copied trace payload to clipboard",
                                                    )
                                                    .into();
                                                }
                                            });
                                        });
                                    });
                            }
                            Ok(None) => {
                                ui.label(
                                    egui::RichText::new(tr(
                                        l,
                                        "未检测到匹配当前密钥的暗水印，请确认密钥是否一致",
                                        "No blind watermark matched the current secret key",
                                    ))
                                    .size(11.5)
                                    .color(p.amber),
                                );
                            }
                            Err(e) => {
                                ui.label(
                                    egui::RichText::new(format!("{}: {e}", tr(l, "解码出错", "Decode error")))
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
        let l = self.lang;
        ui.label(
            egui::RichText::new(tr(l, "录屏与滚动截图", "Recording & Scroll Capture"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(tr(
                l,
                "ScreenCaptureKit + VideoToolbox 硬件直写，支持在录屏前划定防 AI 实时遮挡区。",
                "Hardware-accelerated ScreenCaptureKit + VideoToolbox capture with live anti-AI redaction zones.",
            ))
            .size(11.5)
            .color(p.text_secondary),
        );
        ui.add_space(14.0);

        inset_group(ui, p, |ui| {
            setting_row(
                ui,
                tr(l, "默认输出格式", "Default Format"),
                Some(tr(l, "MP4 走硬件编码，GIF 适合短动图分享", "Hardware H.264 MP4 or lightweight GIF")),
                p,
                |ui| {
                    if segmented_control(
                        ui,
                        &mut self.record_setup.format,
                        &[("MP4 (H.264)", RecordingFormat::Mp4), ("GIF", RecordingFormat::Gif)],
                        p,
                        false,
                    ) {
                        self.persist_config();
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(ui, tr(l, "录制帧率", "Frame Rate"), None, p, |ui| {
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
            setting_row(
                ui,
                tr(l, "默认录制系统音频（扬声器）", "Record System Audio"),
                Some(tr(l, "同步采集桌面应用声音（仅 MP4）", "Captures desktop audio (MP4 only)")),
                p,
                |ui| {
                    if mac_toggle(ui, &mut self.record_setup.capture_system_audio, p).changed() {
                        self.persist_config();
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "默认录制麦克风", "Record Microphone"),
                Some(tr(
                    l,
                    "支持在录屏准备面板随时切换具体麦克风设备",
                    "Switch specific microphone input anytime in the pre-record panel",
                )),
                p,
                |ui| {
                    if mac_toggle(ui, &mut self.record_setup.capture_microphone, p).changed() {
                        self.persist_config();
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "默认开启摄像头画中画", "Camera Picture-in-Picture"),
                Some(tr(
                    l,
                    "录制中可在圆形自拍窗上滚轮缩放或拖动位置",
                    "Scroll to resize or drag the circular selfie overlay while recording",
                )),
                p,
                |ui| {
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
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "显示鼠标指针 / 点击光圈 / 按键提示", "Cursor / Click Rings / Keystrokes"),
                Some(tr(
                    l,
                    "支持原生点击光圈与实时按键 HUD 烧录",
                    "Burns cursor, click ripples, and live keystroke HUD directly into video",
                )),
                p,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(tr(l, "指针", "Cursor")).size(11.5).color(p.text_secondary));
                        if mac_toggle(ui, &mut self.record_setup.show_cursor, p).changed() {
                            self.persist_config();
                        }
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(tr(l, "光圈", "Clicks")).size(11.5).color(p.text_secondary));
                        if mac_toggle(ui, &mut self.record_setup.show_mouse_clicks, p).changed() {
                            self.persist_config();
                        }
                        ui.add_space(6.0);
                        ui.label(egui::RichText::new(tr(l, "按键", "Keys")).size(11.5).color(p.text_secondary));
                        if mac_toggle(ui, &mut self.record_setup.show_keystrokes, p).changed() {
                            self.persist_config();
                        }
                    });
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "录制前倒计时", "Pre-Record Countdown"),
                Some(tr(
                    l,
                    "点击「开始录制」后等待 3-2-1 再正式开录",
                    "Shows a 3-2-1 countdown before recording begins",
                )),
                p,
                |ui| {
                    if segmented_control(
                        ui,
                        &mut self.record_setup.countdown_secs,
                        &[(tr(l, "关闭", "Off"), 0u8), (tr(l, "3 秒", "3s"), 3), (tr(l, "5 秒", "5s"), 5)],
                        p,
                        false,
                    ) {
                        self.persist_config();
                    }
                },
            );
            inset_divider(ui, p);
            setting_row(
                ui,
                tr(l, "录屏实时叠加水印", "Live Recording Watermark"),
                Some(tr(
                    l,
                    "将「水印与溯源」中配置的可见水印 60fps 硬件直写进 MP4 / GIF",
                    "Overlays your configured visible watermark into MP4 / GIF at 60fps",
                )),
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
        let l = self.lang;
        ui.label(
            egui::RichText::new(tr(l, "通用与权限", "General & Permissions"))
                .size(17.0)
                .strong()
                .color(p.text_primary),
        );
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(format!(
                "NullShot v{} · {}",
                CURRENT_VERSION,
                tr(
                    l,
                    "原生 Rust + Metal GPU · 离线零模型体积",
                    "Native Rust + Metal GPU · Offline Zero-Model Footprint"
                )
            ))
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
                        egui::RichText::new(tr(l, "全局快捷键", "Global Shortcuts"))
                            .size(11.5)
                            .strong()
                            .color(p.text_secondary),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_default = self.hotkeys == HotkeyConfig::default();
                        if !is_default && ui.small_button(tr(l, "恢复默认", "Reset Defaults")).clicked() {
                            self.recording_hotkey = None;
                            self.hotkeys = HotkeyConfig::default();
                            let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                            self.persist_config();
                            self.last_message = if errs.is_empty() {
                                tr(l, "已恢复默认全局快捷键", "Global shortcuts reset to defaults").into()
                            } else {
                                errs.join(tr(l, "；", "; "))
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
                            tr(l, "请按下快捷键…", "Press keys…").to_string()
                        } else {
                            self.hotkeys.label(slot)
                        };
                        setting_row(ui, slot.title_l(l), Some(slot.subtitle_l(l)), p, |ui| {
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
                                if clr_resp
                                    .on_hover_text(tr(l, "清除此快捷键", "Clear shortcut"))
                                    .clicked()
                                {
                                    self.hotkeys.set(slot, None);
                                    let errs = self.tray_hotkeys.apply_hotkeys(&self.hotkeys);
                                    self.persist_config();
                                    self.last_message = if errs.is_empty() {
                                        match l {
                                            Lang::Zh => format!("已清除「{}」的全局快捷键", slot.title()),
                                            Lang::En => format!("Cleared shortcut for \"{}\"", slot.title()),
                                        }
                                    } else {
                                        errs.join(tr(l, "；", "; "))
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
                                tr(
                                    l,
                                    "按下组合键即可生效 · Esc 取消 · Backspace 清除",
                                    "Press key combo · Esc to cancel · Backspace to clear",
                                )
                            } else {
                                tr(
                                    l,
                                    "点击自定义快捷键（支持 ⌘/⌃/⌥ 组合键或 F1–F12）",
                                    "Click to customize (⌘/⌃/⌥ combos or F1–F12)",
                                )
                            };
                            if resp.on_hover_text(tip).clicked() {
                                if is_recording {
                                    self.cancel_hotkey_recording();
                                    self.last_message = tr(l, "已取消修改快捷键", "Shortcut editing cancelled").into();
                                } else {
                                    self.begin_hotkey_recording(slot);
                                }
                            }
                        });
                    }
                });

                ui.add_space(12.0);

                // 2. Window Lifecycle, Launch at Login, Save & Export Format
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "开机自动启动", "Launch at Login"),
                        Some(tr(
                            l,
                            "登录 macOS 后自动后台就绪（支持系统登录项管理）",
                            "Starts silently in the background when you log in to macOS",
                        )),
                        p,
                        |ui| {
                            let mut on = self.launch_at_login;
                            if mac_toggle(ui, &mut on, p).changed() {
                                match self.platform.set_launch_at_login(on) {
                                    Ok(()) => {
                                        self.launch_at_login = on;
                                        self.last_message = if on {
                                            tr(l, "已开启开机自动启动", "Launch at login enabled").into()
                                        } else {
                                            tr(l, "已关闭开机自动启动", "Launch at login disabled").into()
                                        };
                                    }
                                    Err(e) => {
                                        self.last_message = format!(
                                            "{}: {e}",
                                            tr(l, "设置开机自启失败", "Failed to update launch at login")
                                        );
                                    }
                                }
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "启动时静默常驻菜单栏", "Start Minimized to Menu Bar"),
                        Some(tr(
                            l,
                            "开启后启动不弹主窗口、不占程序坞，随时按快捷键截图",
                            "Starts without opening the Hub window or Dock icon",
                        )),
                        p,
                        |ui| {
                            if mac_toggle(ui, &mut self.start_minimized, p).changed() {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "关闭主窗口 (×) 时", "When Closing Hub Window (×)"),
                        Some(tr(
                            l,
                            "收起到菜单栏时自动从程序坞和 ⌘+Tab 隐藏，不再占位",
                            "Hiding to menu bar removes the app from Dock and ⌘+Tab",
                        )),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.close_to_tray,
                                &[
                                    (tr(l, "收起到菜单栏", "Hide to Menu Bar"), true),
                                    (tr(l, "直接退出", "Quit App"), false),
                                ],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(ui, tr(l, "默认保存位置", "Default Save Folder"), Some(&short_dir), p, |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui.button(tr(l, "选择文件夹…", "Choose…")).clicked() {
                            if let Some(folder) = rfd::FileDialog::new()
                                .set_title(tr(l, "选择 NullShot 默认保存文件夹", "Choose Default Save Folder"))
                                .set_directory(&self.save_dir)
                                .pick_folder()
                            {
                                self.save_dir = folder;
                                self.persist_config();
                                self.last_message = format!(
                                    "{} {}",
                                    tr(l, "默认保存位置已更新为", "Save folder set to"),
                                    display_short_path(&self.save_dir)
                                );
                            }
                        }
                        if ui.button(tr(l, "打开", "Open")).clicked() {
                            open_folder_in_file_manager(&self.save_dir);
                        }
                        if is_custom_dir
                            && ui
                                .button(tr(l, "默认", "Default"))
                                .on_hover_text(tr(l, "恢复为 ~/Downloads", "Reset to ~/Downloads"))
                                .clicked()
                        {
                            self.save_dir = default_dl.clone();
                            self.persist_config();
                            self.last_message = tr(
                                l,
                                "已恢复默认保存位置为 ~/Downloads",
                                "Save folder reset to ~/Downloads",
                            )
                            .into();
                        }
                    });
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "截图导出格式", "Screenshot Format"),
                        Some(tr(
                            l,
                            "无元数据纯净导出；JPEG 可显著减小体积",
                            "Zero-metadata export; JPEG produces much smaller files",
                        )),
                        p,
                        |ui| {
                            if segmented_control(
                                ui,
                                &mut self.export_format,
                                &[
                                    (tr(l, "PNG 无损", "PNG Lossless"), ImageExportFormat::Png),
                                    (tr(l, "JPEG 轻量化", "JPEG Compact"), ImageExportFormat::Jpeg),
                                ],
                                p,
                                false,
                            ) {
                                self.persist_config();
                            }
                        },
                    );
                    if self.export_format == ImageExportFormat::Jpeg {
                        inset_divider(ui, p);
                        setting_row(ui, tr(l, "JPEG 压缩质量", "JPEG Quality"), None, p, |ui| {
                            let mut q = self.jpeg_quality as i32;
                            let old = q;
                            mac_slider(ui, &mut q, 60, 100, "%", p);
                            if q != old {
                                self.jpeg_quality = q.clamp(60, 100) as u8;
                                self.persist_config();
                            }
                        });
                    }
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "文件命名模板", "Filename Template"),
                        Some(tr(l, "支持变量 {date} {time} {ts}", "Variables: {date} {time} {ts}")),
                        p,
                        |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut self.filename_template)
                                        .desired_width(180.0),
                                )
                                .changed()
                            {
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "界面语言", "Language"),
                        Some(tr(
                            l,
                            "支持即时切换简体中文与英文（含菜单栏）",
                            "Switch between Chinese and English live (including menu bar)",
                        )),
                        p,
                        |ui| {
                            let mut pref = self.language_pref;
                            if segmented_control(
                                ui,
                                &mut pref,
                                &[
                                    (tr(l, "跟随系统", "System"), LanguagePreference::System),
                                    ("中文", LanguagePreference::Zh),
                                    ("English", LanguagePreference::En),
                                ],
                                p,
                                false,
                            ) {
                                self.language_pref = pref;
                                self.lang = resolve_lang(pref);
                                set_lang(self.lang);
                                self.platform.set_ui_language(self.lang == Lang::En);
                                self.tray_hotkeys.apply_language(self.lang);
                                self.last_message = tr(
                                    self.lang,
                                    "已切换界面语言为简体中文",
                                    "Language switched to English",
                                )
                                .into();
                                self.persist_config();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "版本与更新", "Version & Updates"),
                        Some(&match &self.update_state {
                            UpdateCheckState::Idle => format!(
                                "{} v{}",
                                tr(l, "当前版本", "Current version"),
                                CURRENT_VERSION
                            ),
                            UpdateCheckState::Checking => {
                                tr(l, "正在检查 GitHub Releases 最新版本…", "Checking GitHub Releases…").into()
                            }
                            UpdateCheckState::UpToDate { latest } => format!(
                                "{} ({latest})",
                                tr(l, "已是最新版本", "You are up to date")
                            ),
                            UpdateCheckState::UpdateAvailable { latest, .. } => format!(
                                "{} {latest}",
                                tr(l, "发现新版本", "Update available:")
                            ),
                            UpdateCheckState::Error(err) => err.clone(),
                        }),
                        p,
                        |ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            match &self.update_state {
                                UpdateCheckState::UpdateAvailable { url, .. } => {
                                    let url_c = url.clone();
                                    if ui
                                        .button(tr(l, "前往下载", "Download"))
                                        .clicked()
                                    {
                                        open_url_in_browser(&url_c);
                                    }
                                }
                                _ => {
                                    let busy = matches!(self.update_state, UpdateCheckState::Checking);
                                    if ui
                                        .add_enabled(
                                            !busy,
                                            egui::Button::new(tr(l, "检查更新", "Check for Updates")),
                                        )
                                        .clicked()
                                    {
                                        self.update_state = UpdateCheckState::Checking;
                                        self.update_rx = Some(spawn_update_check(ui.ctx().clone()));
                                    }
                                    if ui
                                        .button("GitHub")
                                        .on_hover_text(RELEASES_PAGE_URL)
                                        .clicked()
                                    {
                                        open_url_in_browser(RELEASES_PAGE_URL);
                                    }
                                }
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(ui, tr(l, "外观主题", "Appearance"), Some(tr(l, "默认自动跟随 macOS 深浅色切换", "Follows macOS Light / Dark mode automatically")), p, |ui| {
                        let mut pref = self.appearance_pref;
                        if segmented_control(
                            ui,
                            &mut pref,
                            &[
                                (tr(l, "跟随系统", "System"), AppearancePreference::System),
                                (tr(l, "浅色", "Light"), AppearancePreference::Light),
                                (tr(l, "深色", "Dark"), AppearancePreference::Dark),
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

                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(tr(l, "系统权限状态", "System Permissions"))
                        .size(11.5)
                        .strong()
                        .color(p.text_secondary),
                );
                ui.add_space(4.0);
                let has_ax = self.platform.check_accessibility_permission();
                let has_mic = self.platform.check_microphone_permission();
                let has_cam = self.platform.check_camera_permission();
                inset_group(ui, p, |ui| {
                    setting_row(
                        ui,
                        tr(l, "屏幕录制权限", "Screen Recording"),
                        Some(tr(l, "截图、滚动拼接与硬件录屏必需", "Required for screenshots, scroll capture, and recording")),
                        p,
                        |ui| {
                            if has_perm {
                                ui.label(egui::RichText::new(tr(l, "已授权", "Granted")).size(12.0).color(p.green));
                            } else if ui.button(tr(l, "去授权", "Grant")).clicked() {
                                self.platform.request_screen_permission();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "辅助功能权限", "Accessibility"),
                        Some(tr(l, "自动滚屏、UI 控件精准吸附与全局按键提示", "Used for auto-scroll, UI element snapping, and keystroke HUD")),
                        p,
                        |ui| {
                            if has_ax {
                                ui.label(egui::RichText::new(tr(l, "已授权", "Granted")).size(12.0).color(p.green));
                            } else if ui.button(tr(l, "去授权", "Grant")).clicked() {
                                self.platform.request_accessibility_permission();
                            }
                        },
                    );
                    inset_divider(ui, p);
                    setting_row(
                        ui,
                        tr(l, "麦克风 / 摄像头权限", "Microphone & Camera"),
                        Some(tr(l, "录屏解说与圆形自拍画中画按需启用", "Optional, used for narration and camera PiP recording")),
                        p,
                        |ui| {
                            ui.horizontal(|ui| {
                                if has_mic {
                                    ui.label(egui::RichText::new(tr(l, "麦✓", "Mic ✓")).size(11.5).color(p.green));
                                } else if ui.small_button(tr(l, "授权麦", "Allow Mic")).clicked() {
                                    self.platform.request_microphone_permission();
                                }
                                if has_cam {
                                    ui.label(egui::RichText::new(tr(l, "摄✓", "Cam ✓")).size(11.5).color(p.green));
                                } else if ui.small_button(tr(l, "授权摄", "Allow Cam")).clicked() {
                                    self.platform.request_camera_permission();
                                }
                            });
                        },
                    );
                });

                if !self.recent_outputs.is_empty() {
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(tr(l, "最近操作", "Recent Activity")).size(11.5).color(p.text_muted));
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
