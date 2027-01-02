mod general_tab;
mod history_tab;
mod recording_tab;
#[cfg(target_os = "windows")]
mod recording_editor;
mod redaction_tab;
mod rules_tab;
mod watermark_tab;

use rules_tab::RulesPageState;

use crate::config::{
    AppConfig, CustomWatermarkPreset, ImageExportFormat, OcrCopyAction, default_downloads_dir,
    display_short_path, open_folder_in_file_manager, reveal_file_in_file_manager,
};
use crate::history::{HistoryKind, HistoryStore, load_rgba_from_file};
use crate::i18n::{
    Lang, LanguagePreference, resolve_lang, set_lang, t, tr, watermark_preset_desc,
    watermark_preset_name,
};
use crate::icons::{IconKind, draw_icon, mac_icon_btn};
use crate::overlay::{
    CaptureIntent, CaptureOverlayState, OverlayOutcome, RecordSetupSettings, RedactionUiSettings,
    show_capture_overlay,
};
use crate::pin_window::{PinWindow, show_pin_window};
use crate::recorder_hud::{ActiveRecordingHud, RecordHudAction, show_recording_hud};
use crate::scroll_capture::{ActiveScrollSession, ScrollHudAction, show_scroll_hud};
use crate::theme::{
    Appearance, AppearancePreference, MacBtnStyle, Palette, apply_global_style, inset_divider,
    inset_group, mac_badge, mac_button, mac_button_enabled, mac_icon_badge, mac_slider, mac_toggle,
    resolve_appearance, section_header, segmented_control, setting_row,
};
use crate::tray_hotkeys::{
    AppCommand, HotkeyCaptureEvent, HotkeyConfig, HotkeySlot, TrayAndHotkeys, poll_hotkey_capture,
};
use crate::updater::{
    CURRENT_VERSION, RELEASES_PAGE_URL, UpdateCheckState, open_url_in_browser, spawn_update_check,
};
use core_engine::{BeautifySettings, export_clean_png};
use core_redact::{RedactionMode, RedactionOptions, RedactionRegion};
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
    Rules,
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
    #[cfg(target_os = "windows")]
    hide_after_first_paint: bool,
    launch_at_login: bool,
    export_format: ImageExportFormat,
    jpeg_quality: u8,
    filename_template: String,
    max_history_items: usize,
    ocr_copy_action: OcrCopyAction,
    beautify: BeautifySettings,
    hotkeys: HotkeyConfig,
    recording_hotkey: Option<HotkeySlot>,
    pending_countdown: Option<PendingCountdown>,
    history: HistoryStore,
    history_thumbs: HashMap<String, TextureHandle>,
    history_drag: Option<(PathBuf, Rect, bool)>,
    overlay: Option<CaptureOverlayState>,
    pins: Vec<PinWindow>,
    next_pin_id: u64,
    next_session_seq: u64,
    cleanup_frames: u8,
    scroll_session: Option<ActiveScrollSession>,
    recording_hud: Option<ActiveRecordingHud>,
    #[cfg(target_os = "windows")]
    editor: Option<recording_editor::Editor>,
    default_redact: RedactionUiSettings,
    rules_ui: RulesPageState,
    watermark: WatermarkSettings,
    custom_watermark_presets: Vec<CustomWatermarkPreset>,
    new_wm_preset_name: String,
    record_fps: u32,
    #[cfg(target_os = "windows")]
    gif_fps: u32,
    record_setup: RecordSetupSettings,
    save_dir: PathBuf,
    last_message: String,
    recent_outputs: Vec<String>,
    /// Live miniature visual preview of the currently selected Anti-AI redaction mode.
    preview_cache_key: Option<(RedactionMode, u32, i32, u32)>,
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
    wm_key_visible: bool,
    wm_verify_use_custom_key: bool,
    wm_verify_custom_key: String,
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
        platform.set_ui_appearance(match appearance_pref {
            AppearancePreference::System => 0,
            AppearancePreference::Light => 1,
            AppearancePreference::Dark => 2,
        });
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
            #[cfg(target_os = "windows")]
            hide_after_first_paint: start_minimized,
            launch_at_login,
            export_format: cfg.export_format,
            jpeg_quality: cfg.jpeg_quality.clamp(50, 100),
            filename_template: cfg.filename_template,
            max_history_items: cfg.max_history_items.clamp(10, 200),
            ocr_copy_action: cfg.ocr_copy_action,
            beautify: cfg.beautify,
            hotkeys: cfg.hotkeys,
            recording_hotkey: None,
            pending_countdown: None,
            history: HistoryStore::load(),
            history_thumbs: HashMap::new(),
            history_drag: None,
            overlay: None,
            pins: Vec::new(),
            next_pin_id: 1,
            next_session_seq: 1,
            cleanup_frames: 0,
            scroll_session: None,
            recording_hud: None,
            #[cfg(target_os = "windows")]
            editor: None,
            default_redact,
            rules_ui: RulesPageState::default(),
            watermark: cfg.watermark,
            custom_watermark_presets: cfg.custom_watermark_presets,
            new_wm_preset_name: String::new(),
            record_fps: cfg.record_fps,
            #[cfg(target_os = "windows")]
            gif_fps: match cfg.gif_fps.unwrap_or(cfg.record_fps) {
                10 => 10,
                15 => 15,
                _ => 20,
            },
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
            wm_key_visible: false,
            wm_verify_use_custom_key: false,
            wm_verify_custom_key: String::new(),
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
            custom_redact_keywords: String::new(),
            redaction_rules: self.default_redact.rules.clone(),
            redact_auto_chat_identity: self.default_redact.auto_redact_chat_identity,
            record_format: self.record_setup.format,
            record_fps: self.record_fps,
            #[cfg(target_os = "windows")]
            gif_fps: Some(self.gif_fps),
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
            custom_watermark_presets: self.custom_watermark_presets.clone(),
            beautify: self.beautify.clone(),
            close_to_tray: self.close_to_tray,
            start_minimized: self.start_minimized,
            export_format: self.export_format,
            jpeg_quality: self.jpeg_quality,
            filename_template: self.filename_template.clone(),
            max_history_items: self.max_history_items,
            ocr_copy_action: self.ocr_copy_action,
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
        for pin in &mut self.pins {
            pin.last_registered_bar_rect = None;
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
        #[cfg(target_os = "windows")]
        if let Some(editor) = &mut self.editor {
            editor.pause();
        }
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
        #[cfg(target_os = "windows")]
        if self.editor.as_ref().is_some_and(|editor| editor.busy) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.show_hub_window(ctx);
            return;
        }
        self.quitting = true;
        if !self.stop_active_recording(ctx) {
            self.quitting = false;
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            return;
        }
        self.cancel_hotkey_recording();
        self.pending_countdown = None;
        self.platform.hide_countdown_overlay();
        if let Some(s) = self.scroll_session.take() {
            if s.native_mode {
                self.platform.hide_native_scroll_hud();
            }
            s.cancel();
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
            || (cfg!(target_os = "windows") && self.pending_countdown.is_some())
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
        #[cfg(target_os = "windows")]
        if self.hub_visible {
            self.hide_hub_to_tray(ctx);
        }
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
        let _ = display.id;
        let seq = self.alloc_seq();
        self.overlay = Some(CaptureOverlayState::new_stitched_editor(
            seq,
            display,
            img,
            self.default_redact.clone(),
            self.watermark.clone(),
            self.custom_watermark_presets.clone(),
            self.beautify.clone(),
            self.record_setup.clone(),
            self.save_dir.clone(),
            self.export_format,
            self.jpeg_quality,
            self.filename_template.clone(),
            self.ocr_copy_action,
        ));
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
            fps: match format {
                #[cfg(target_os = "windows")]
                RecordingFormat::Gif => self.gif_fps,
                _ => self.record_fps,
            },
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
                self.show_hub_window(ctx);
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

    fn finalize_stitched_image(&mut self, ctx: &egui::Context, stitched: RgbaImage, mode: ScrollHudAction) {
        match mode {
            ScrollHudAction::FinishCopy => {
                let mut sess = core_engine::CaptureSession::new(stitched);
                sess.watermark = self.watermark.clone();
                sess.watermark.visible_enabled = self.watermark.auto_visible_on_capture;
                let rendered = sess.render_flattened(true);
                match core_engine::export_clean_png(&rendered) {
                    Ok(png_bytes) => match self.platform.copy_image_to_clipboard(&png_bytes) {
                        Ok(()) => {
                            let summary = format!(
                                "{} ({}×{} px)",
                                t("已复制长图", "Scroll copied"),
                                rendered.width,
                                rendered.height
                            );
                            self.history.record_image(
                                HistoryKind::ScrollCapture,
                                &rendered,
                                None,
                                summary.clone(),
                                self.max_history_items,
                            );
                            self.push_history(summary);
                            self.platform.restore_previous_front_app();
                        }
                        Err(e) => {
                            self.last_message = format!("{}: {e}", t("复制长图失败", "Failed to copy scroll image"));
                        }
                    },
                    Err(e) => {
                        self.last_message = format!("{}: {e}", t("导出长图失败", "Failed to export scroll image"));
                    }
                }
            }
            ScrollHudAction::FinishSave => {
                let mut sess = core_engine::CaptureSession::new(stitched);
                sess.watermark = self.watermark.clone();
                sess.watermark.visible_enabled = self.watermark.auto_visible_on_capture;
                let rendered = sess.render_flattened(true);
                let _ = std::fs::create_dir_all(&self.save_dir);
                let (ext, encoded) = match self.export_format {
                    ImageExportFormat::Png => ("png", core_engine::export_clean_png(&rendered)),
                    ImageExportFormat::Jpeg => (
                        "jpg",
                        core_engine::export_clean_jpeg(&rendered, self.jpeg_quality),
                    ),
                };
                match encoded {
                    Ok(bytes) => {
                        let out_path = self.save_dir.join(crate::config::expand_filename(
                            &self.filename_template,
                            ext,
                        ));
                        match std::fs::write(&out_path, &bytes) {
                            Ok(()) => {
                                let summary = format!(
                                    "{} ({}×{} px)",
                                    t("已保存长图", "Scroll saved"),
                                    rendered.width,
                                    rendered.height
                                );
                                self.history.record_image(
                                    HistoryKind::ScrollCapture,
                                    &rendered,
                                    Some(&out_path),
                                    summary,
                                    self.max_history_items,
                                );
                                self.push_history(format!(
                                    "{}: {}",
                                    t("已保存长图", "Scroll saved"),
                                    out_path.display()
                                ));
                                reveal_file_in_file_manager(&out_path);
                            }
                            Err(e) => {
                                self.last_message =
                                    format!("{}: {e}", t("保存长图失败", "Failed to save scroll image"));
                            }
                        }
                    }
                    Err(e) => {
                        self.last_message =
                            format!("{}: {e}", t("导出长图失败", "Failed to export scroll image"));
                    }
                }
            }
            _ => {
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

    fn finish_active_scroll(&mut self, ctx: &egui::Context, mode: ScrollHudAction) {
        if let Some(scroll) = self.scroll_session.take() {
            if scroll.native_mode {
                self.platform.hide_native_scroll_hud();
            } else {
                self.close_child_viewport(ctx, scroll.viewport_id);
            }
            if let Some(stitched) = scroll.finish_and_take() {
                self.finalize_stitched_image(ctx, stitched, mode);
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
        self.cleanup_frames = 4;
        if !self.hub_visible {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
        }
        ctx.request_repaint();
    }

    fn launch_capture(&mut self, ctx: &egui::Context, intent: CaptureIntent) {
        #[cfg(target_os = "windows")]
        if let Some(editor) = &mut self.editor {
            editor.pause();
            if editor.busy && matches!(intent, CaptureIntent::Record(_)) {
                self.show_hub_window(ctx);
                return;
            }
        }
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
        let all_displays = self.platform.displays().unwrap_or_default();
        let Some(target_display) = self.active_display() else {
            self.last_message = t("未检测到可用显示器", "No active display detected").into();
            return;
        };
        let target_disp_id = target_display.id;

        // Remember which external app had focus BEFORE NullShot activates and synchronously hide any
        // open Hub/Config window so AppKit/winit can NEVER pop Hub in front during or after capture!
        if self.hub_visible {
            self.hub_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
        }
        self.platform.save_previous_front_app();

        // Snapshot window list BEFORE activating NullShot too so open popovers/dropdowns/menus
        // remain in `windows` for instant smart snapping even after focus switches!
        let windows = self.platform.windows().unwrap_or_default();

        // Snapshot ALL connected displays in parallel BEFORE activating NullShot so open dropdowns,
        // context menus, and hover popovers on ANY monitor stay frozen intact and cross-monitor
        // mouse movement is instantaneous!
        let mut display_backdrops: HashMap<u32, RgbaImage> = HashMap::new();
        // Windows swap chains can render transparent selection surfaces as black.
        if cfg!(target_os = "windows") || matches!(intent, CaptureIntent::Standard | CaptureIntent::QuickOcr) {
            if all_displays.len() <= 1 {
                if let Ok(img) = self.platform.capture_display(target_disp_id) {
                    display_backdrops.insert(target_disp_id, img);
                }
            } else {
                let plat = self.platform.clone();
                let results: Vec<(u32, Option<RgbaImage>)> = std::thread::scope(|s| {
                    let handles: Vec<_> = all_displays
                        .iter()
                        .map(|d| {
                            let id = d.id;
                            let p = plat.clone();
                            s.spawn(move || (id, p.capture_display(id).ok()))
                        })
                        .collect();
                    handles
                        .into_iter()
                        .filter_map(|h| h.join().ok())
                        .collect()
                });
                for (id, img_opt) in results {
                    if let Some(img) = img_opt {
                        display_backdrops.insert(id, img);
                    }
                }
            }
        }
        let frozen_backdrop = display_backdrops.remove(&target_disp_id);

        let seq = self.alloc_seq();
        self.overlay = Some(CaptureOverlayState::new_live_selector(
            seq,
            target_display,
            all_displays,
            windows,
            intent,
            frozen_backdrop,
            display_backdrops,
            self.default_redact.clone(),
            self.watermark.clone(),
            self.custom_watermark_presets.clone(),
            self.beautify.clone(),
            self.record_setup.clone(),
            self.save_dir.clone(),
            self.export_format,
            self.jpeg_quality,
            self.filename_template.clone(),
            self.ocr_copy_action,
        ));
        // Note: Do NOT call enhance_overlay_windows_for_display here before show_viewport_immediate
        // creates the new NSWindow (doing so could match a stale closing NSWindow). Frame 1 of
        // show_capture_overlay enhances and activates the newly created visible capture window!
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

    /// Returns false when finalizing a recording failed and the error needs to stay visible.
    fn stop_active_recording(&mut self, ctx: &egui::Context) -> bool {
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
                    if !self.quitting
                        && !self.platform.show_recording_done_panel(&path, hud.format, st_before.elapsed_ms)
                    {
                        let _ = self.platform.copy_file_to_clipboard(&path);
                        #[cfg(target_os = "windows")]
                        self.open_recording_editor(ctx, path.clone());
                        #[cfg(not(target_os = "windows"))]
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
                    self.show_hub_window(ctx);
                    return false;
                }
            }
        }
        true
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
                AppCommand::RestoreClickThroughPins => {
                    for pin in &mut self.pins {
                        if pin.click_through {
                            pin.click_through = false;
                            pin.opacity = pin.pre_click_through_opacity.max(0.35);
                            pin.last_registered_bar_rect = None;
                            self.platform
                                .set_pin_window_click_through(&pin.title(), false);
                        }
                    }
                    self.tray_hotkeys.set_click_through_pins_active(false);
                    self.last_message = t(
                        "已解除全部贴图鼠标穿透",
                        "Disabled click-through for all pins",
                    )
                    .into();
                }
                AppCommand::ToggleRecording(format) => {
                    if self.recording_hud.is_some() {
                        self.stop_active_recording(ctx);
                    } else if matches!(self.pending_countdown, Some(PendingCountdown::DelayedRecord { .. })) {
                        self.pending_countdown = None;
                        self.platform.hide_countdown_overlay();
                    } else {
                        let format = format.unwrap_or(self.record_setup.format);
                        self.launch_capture(ctx, CaptureIntent::Record(format));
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
                        scroll.toggle_auto_scroll(&self.platform);
                        scroll.sync_native_hud(&self.platform);
                    }
                }
                AppCommand::ScrollFinishCopy => {
                    self.finish_active_scroll(ctx, ScrollHudAction::FinishCopy);
                }
                AppCommand::ScrollFinishEdit => {
                    self.finish_active_scroll(ctx, ScrollHudAction::FinishEdit);
                }
                AppCommand::ScrollFinishSave => {
                    self.finish_active_scroll(ctx, ScrollHudAction::FinishSave);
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
        self.platform.set_ui_appearance(match self.appearance_pref {
            AppearancePreference::System => 0,
            AppearancePreference::Light => 1,
            AppearancePreference::Dark => 2,
        });
        let resolved = resolve_appearance(self.appearance_pref, ctx);
        if resolved != self.appearance {
            self.appearance = resolved;
            self.preview_cache_key = None;
            apply_global_style(ctx, resolved);
        }
    }

    fn render_active_overlays(&mut self, ctx: &egui::Context) {
        #[cfg(target_os = "windows")]
        if let Some(countdown) = &self.pending_countdown {
            let (fire_at, center, title) = match countdown {
                PendingCountdown::DelayedCapture { fire_at, display } => (
                    fire_at,
                    Pos2::new(display.logical_x + display.logical_width / 2.0, display.logical_y + 78.0),
                    t("即将截图", "Capture"),
                ),
                PendingCountdown::DelayedRecord { fire_at, global_x, global_y, logical_w, logical_h, .. } => (
                    fire_at,
                    Pos2::new(global_x + logical_w / 2.0, global_y + logical_h / 2.0),
                    t("即将录屏", "Recording"),
                ),
            };
            let seconds = fire_at.saturating_duration_since(Instant::now()).as_secs_f32().ceil().max(1.0);
            let size = Vec2::new(148.0, 42.0);
            let builder = egui::ViewportBuilder::default()
                .with_title("NullShot Countdown")
                .with_taskbar(false)
                .with_active(false)
                .with_mouse_passthrough(true)
                .with_decorations(false)
                .with_always_on_top()
                .with_position(center - size / 2.0)
                .with_inner_size(size);
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("countdown"), builder, |ui, _| {
                ui.painter().rect_filled(ui.max_rect(), 0.0, Color32::from_rgb(24, 28, 36));
                ui.painter().text(ui.max_rect().center(), egui::Align2::CENTER_CENTER,
                    format!("{title}  {seconds}"), FontId::proportional(17.0), Color32::WHITE);
            });
        }
        if self.cleanup_frames > 0 {
            self.cleanup_frames -= 1;
            ctx.request_repaint();
        }

        if let Some(mut overlay) = self.overlay.take() {
            let vp_id = overlay.viewport_id;
            let outcome = show_capture_overlay(ctx, &mut overlay, &self.platform, self.appearance);
            // Always persist user's Beautifier, Redaction, & Watermark state (including exact last-used
            // visible watermark ON/OFF state!) back into app state & config.json!
            let beautify_changed = overlay.beautify != self.beautify;
            let redact_changed = overlay.redact_settings.mode != self.default_redact.mode
                || overlay.redact_settings.snap_to_ocr != self.default_redact.snap_to_ocr
                || overlay.redact_settings.length_jitter_px != self.default_redact.length_jitter_px;
            let wm_changed = overlay.watermark.visible_enabled != self.watermark.visible_enabled
                || overlay.watermark.active_preset_id != self.watermark.active_preset_id
                || overlay.watermark.style != self.watermark.style
                || overlay.watermark.text_template != self.watermark.text_template
                || (overlay.watermark.font_size - self.watermark.font_size).abs() > 0.01
                || (overlay.watermark.opacity - self.watermark.opacity).abs() > 0.005
                || overlay.watermark.footer_theme != self.watermark.footer_theme
                || overlay.watermark.logo_path != self.watermark.logo_path
                || (overlay.watermark.logo_scale - self.watermark.logo_scale).abs() > 0.005
                || overlay.watermark.image_layout != self.watermark.image_layout
                || overlay.watermark.blind_enabled != self.watermark.blind_enabled
                || overlay.watermark.auto_visible_on_capture != self.watermark.auto_visible_on_capture;
            if beautify_changed || redact_changed || wm_changed || !matches!(outcome, OverlayOutcome::Active) {
                self.beautify = overlay.beautify.clone();
                self.default_redact = overlay.redact_settings.clone();
                if wm_changed {
                    self.watermark = overlay.watermark.clone();
                    // Remember exact last-used visible watermark ON/OFF state for the next screenshot.
                    self.watermark.auto_visible_on_capture = overlay.watermark.visible_enabled;
                }
                if beautify_changed || redact_changed || wm_changed {
                    self.persist_config();
                }
            }
            match outcome {
                OverlayOutcome::Active => {
                    self.overlay = Some(overlay);
                }
                OverlayOutcome::Cancelled => {
                    self.close_child_viewport(ctx, vp_id);
                    self.platform.restore_previous_front_app();
                    self.last_message = t("已取消截图", "Capture cancelled").into();
                }
                OverlayOutcome::CopiedToClipboard { message, image } => {
                    self.close_child_viewport(ctx, vp_id);
                    self.platform.restore_previous_front_app();
                    self.history.record_image(
                        HistoryKind::Screenshot,
                        &image,
                        None,
                        message.clone(),
                        self.max_history_items,
                    );
                    self.push_history(message);
                }
                OverlayOutcome::CopiedText { message } => {
                    self.close_child_viewport(ctx, vp_id);
                    self.platform.restore_previous_front_app();
                    self.push_history(message);
                }
                OverlayOutcome::SavedToFile { path, image } => {
                    self.close_child_viewport(ctx, vp_id);
                    self.platform.restore_previous_front_app();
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
                    self.platform.restore_previous_front_app();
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
                    self.platform.restore_previous_front_app();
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
                                2 => AppCommand::ScrollFinishCopy,
                                4 => AppCommand::ScrollFinishEdit,
                                5 => AppCommand::ScrollFinishSave,
                                _ => AppCommand::ScrollCancel,
                            };
                            let _ = action_tx.send(cmd);
                            action_ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
                            action_ctx.request_repaint();
                        }),
                    ) {
                        Ok(s) => {
                            self.scroll_session = Some(s);
                            self.last_message = t("滚动截图采集中…", "Scroll capturing…").into();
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
                    self.platform.restore_previous_front_app();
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
        let any_click_through = self.pins.iter().any(|pin| pin.click_through);
        self.tray_hotkeys
            .set_click_through_pins_active(any_click_through);

        if let Some(mut scroll) = self.scroll_session.take() {
            if scroll.native_mode {
                scroll.sync_native_hud(&self.platform);
                self.scroll_session = Some(scroll);
                ctx.request_repaint_after(Duration::from_millis(150));
            } else {
                let vp_id = scroll.viewport_id;
                match show_scroll_hud(ctx, &scroll) {
                    ScrollHudAction::Continue => {
                        if scroll.needs_capture_exclusion {
                            self.platform.enhance_overlay_windows();
                            scroll.needs_capture_exclusion = false;
                        }
                        self.scroll_session = Some(scroll);
                    }
                    ScrollHudAction::Cancel => {
                        self.close_child_viewport(ctx, vp_id);
                        scroll.cancel();
                        self.last_message = t("已取消滚动截图", "Scroll capture cancelled").into();
                    }
                    mode @ (ScrollHudAction::FinishCopy
                    | ScrollHudAction::FinishEdit
                    | ScrollHudAction::FinishSave) => {
                        self.close_child_viewport(ctx, vp_id);
                        if let Some(stitched) = scroll.finish_and_take() {
                            self.finalize_stitched_image(ctx, stitched, mode);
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
                let action = show_recording_hud(ctx, &mut hud, &self.platform);
                self.recording_hud = Some(hud);
                match action {
                    RecordHudAction::Continue => {}
                    RecordHudAction::TogglePause => self.toggle_pause_recording(),
                    RecordHudAction::Stop => {
                        self.stop_active_recording(ctx);
                    }
                }
            }
        }
    }

}

impl eframe::App for NullShotApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Pure transparent clear color so the live selection overlay lets the real desktop shine through!
        [0.0, 0.0, 0.0, 0.0]
    }

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // A second Windows launch can restore the HWND outside egui. Check before
        // processing commands so a hide requested this frame is never undone.
        #[cfg(target_os = "windows")]
        if !self.hub_visible
            && !self.quitting
            && ctx.current_pass_index() == 0
            && _frame.winit_window().and_then(|w| w.is_visible()) == Some(true)
        {
            // eframe shows the root once after painting even when the
            // initial viewport requested a hidden window.
            if std::mem::take(&mut self.hide_after_first_paint) {
                self.hide_hub_to_tray(ctx);
            } else {
                self.show_hub_window(ctx);
            }
        }
        self.sync_system_appearance(ctx);
        #[cfg(target_os = "windows")]
        self.tick_recording_editor(ctx);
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
            let (quit_pressed, hide_pressed) = ctx.input_mut(|i| {
                (
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::Q),
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::W),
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

        #[cfg(target_os = "windows")]
        if self.editor.is_some() {
            self.render_recording_editor(ui, &p);
            return;
        }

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
                // Top traffic-light strip (macOS native transparent titlebar handles 120Hz dragging natively;
                // calling winit StartDrag on drag_started() conflicts with AppKit and makes the window jump!)
                #[cfg(not(target_os = "macos"))]
                {
                    let drag_r = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 28.0));
                    if ui.interact(drag_r, ui.scope_id().with("sb_drag"), Sense::drag()).drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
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
                if sidebar_nav_row(ui, IconKind::BookRules, tr(l, "脱敏词库", "Redaction Rules"), self.active_tab == NavTab::Rules, &p) {
                    self.active_tab = NavTab::Rules;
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
                            if quit_resp
                                .on_hover_text(if cfg!(target_os = "macos") {
                                    tr(l, "完全退出 NullShot (⌘Q)", "Quit NullShot (⌘Q)")
                                } else {
                                    tr(l, "完全退出 NullShot (Ctrl+Q)", "Quit NullShot (Ctrl+Q)")
                                })
                                .clicked()
                            {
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
                                .on_hover_text(if cfg!(target_os = "macos") {
                                    tr(
                                        l,
                                        "收起到顶部菜单栏，并隐藏程序坞与 ⌘+Tab 图标",
                                        "Hide to menu bar (removes Dock & ⌘+Tab icon)",
                                    )
                                } else {
                                    tr(
                                        l,
                                        "收起到系统托盘，隐藏任务栏图标",
                                        "Hide to system tray (removes taskbar icon)",
                                    )
                                })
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
                // Top header spacing (macOS native transparent titlebar handles dragging smoothly!)
                #[cfg(not(target_os = "macos"))]
                {
                    let drag_r = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), 24.0));
                    if ui.interact(drag_r, ui.scope_id().with("main_drag"), Sense::drag()).drag_started() {
                        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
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
                            let bw = ui.available_width().max(200.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(bw, 26.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if mac_button(ui, t("停止录屏", "Stop"), MacBtnStyle::Danger, &p).clicked() {
                                        self.stop_active_recording(&ctx);
                                    }
                                    ui.add_space(10.0);
                                    let lw = ui.available_width().max(80.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(lw, 26.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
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
                                        },
                                    );
                                },
                            );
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
                            let bw = ui.available_width().max(200.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(bw, 26.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if mac_button(ui, t("去授权", "Grant"), MacBtnStyle::Primary, &p).clicked() {
                                        self.platform.request_screen_permission();
                                    }
                                    ui.add_space(10.0);
                                    let lw = ui.available_width().max(80.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(lw, 26.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(t(
                                                    "需要授予 macOS 屏幕录制权限才能截屏与录屏",
                                                    "Screen Recording permission is required to capture and record",
                                                ))
                                                .size(12.0)
                                                .color(p.amber),
                                            );
                                        },
                                    );
                                },
                            );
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
                            let bw = ui.available_width().max(200.0);
                            ui.allocate_ui_with_layout(
                                Vec2::new(bw, 26.0),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if mac_button(ui, t("恢复可交互", "Restore Interactive"), MacBtnStyle::Primary, &p).clicked() {
                                        for pin in &mut self.pins {
                                            if pin.click_through {
                                                pin.click_through = false;
                                                pin.opacity = pin.pre_click_through_opacity.max(0.35);
                                                pin.last_registered_bar_rect = None;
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
                                    ui.add_space(10.0);
                                    let lw = ui.available_width().max(80.0);
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(lw, 26.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.label(
                                                egui::RichText::new(t(
                                                    "当前有贴图处于鼠标穿透模式",
                                                    "One or more pinned images are in click-through mode",
                                                ))
                                                .size(12.0)
                                                .color(p.accent),
                                            );
                                        },
                                    );
                                },
                            );
                        });
                    ui.add_space(10.0);
                }

                match self.active_tab {
                    NavTab::History => self.render_history_tab(ui, &ctx, &p),
                    NavTab::Redaction => self.render_redaction_tab(ui, &ctx, &p),
                    NavTab::Rules => self.render_rules_tab(ui, &p),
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
    let label_rect = ui.painter().text(
        Pos2::new(rect.left() + 34.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        FontId::proportional(12.5),
        Color32::WHITE,
    );
    let hint = ui.painter().layout_no_wrap(
        shortcut.to_owned(),
        FontId::proportional(10.5),
        Color32::from_rgba_unmultiplied(255, 255, 255, 215),
    );
    let pos = Pos2::new(rect.right() - 8.0 - hint.size().x, rect.center().y - hint.size().y / 2.0);
    if pos.x > label_rect.right() + 4.0 {
        ui.painter().galley(pos, hint, Color32::WHITE);
    } else {
        resp.clone().on_hover_text(shortcut);
    }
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
