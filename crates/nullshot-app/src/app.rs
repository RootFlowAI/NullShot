use crate::config::{
    AppConfig, default_downloads_dir, display_short_path, open_folder_in_file_manager,
};
use crate::icons::{IconKind, draw_icon};
use crate::overlay::{
    CaptureIntent, CaptureOverlayState, OverlayOutcome, RedactionUiSettings, show_capture_overlay,
};
use crate::pin_window::{PinWindow, show_pin_window};
use crate::recorder_hud::{ActiveRecordingHud, RecordHudAction, show_recording_hud};
use crate::scroll_capture::{ActiveScrollSession, ScrollHudAction, show_scroll_hud};
use crate::theme::{
    Appearance, AppearancePreference, Palette, apply_global_style, inset_divider, inset_group,
    mac_slider, mac_toggle, resolve_appearance, segmented_control, setting_row,
};
use crate::tray_hotkeys::{AppCommand, TrayAndHotkeys};
use core_redact::{RedactionMode, RedactionOptions, RedactionRegion, render_redaction_patch};
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, TextureHandle,
    TextureOptions, Vec2, ViewportCommand,
};
use platform_api::{PhysicalRect, PlatformBackend, RecordingConfig, RecordingFormat, RgbaImage};
use std::path::PathBuf;
use std::sync::Arc;
use tracing::info;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Redaction,
    Recording,
    General,
}

pub struct NullShotApp {
    platform: Arc<dyn PlatformBackend>,
    tray_hotkeys: TrayAndHotkeys,
    appearance_pref: AppearancePreference,
    appearance: Appearance,
    active_tab: NavTab,
    hub_visible: bool,
    quitting: bool,
    overlay: Option<CaptureOverlayState>,
    pins: Vec<PinWindow>,
    next_pin_id: u64,
    next_session_seq: u64,
    cleanup_frames: u8,
    scroll_session: Option<ActiveScrollSession>,
    recording_hud: Option<ActiveRecordingHud>,
    default_redact: RedactionUiSettings,
    record_fps: u32,
    record_audio: bool,
    record_format: RecordingFormat,
    save_dir: PathBuf,
    last_message: String,
    recent_outputs: Vec<String>,
    /// Live miniature visual preview of the currently selected Anti-AI redaction mode.
    preview_cache_key: Option<(RedactionMode, u32)>,
    preview_tex: Option<TextureHandle>,
}

impl NullShotApp {
    pub fn new(cc: &eframe::CreationContext<'_>, platform: Arc<dyn PlatformBackend>) -> Self {
        let cfg = AppConfig::load();
        let appearance_pref = cfg.appearance_enum();
        let appearance = resolve_appearance(appearance_pref, &cc.egui_ctx);
        apply_global_style(&cc.egui_ctx, appearance);
        let tray_hotkeys = TrayAndHotkeys::init(cc.egui_ctx.clone());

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

        Self {
            platform,
            tray_hotkeys,
            appearance_pref,
            appearance,
            active_tab: NavTab::Redaction,
            hub_visible: true,
            quitting: false,
            overlay: None,
            pins: Vec::new(),
            next_pin_id: 1,
            next_session_seq: 1,
            cleanup_frames: 0,
            scroll_session: None,
            recording_hud: None,
            default_redact: cfg.to_redact_settings(),
            record_fps: cfg.record_fps,
            record_audio: cfg.record_audio,
            record_format: cfg.record_format,
            save_dir: cfg.save_dir,
            last_message: "就绪 · 关闭窗口后自动常驻菜单栏".into(),
            recent_outputs: Vec::new(),
            preview_cache_key: None,
            preview_tex: None,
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
            record_format: self.record_format,
            record_fps: self.record_fps,
            record_audio: self.record_audio,
        };
        cfg.set_appearance_enum(self.appearance_pref);
        cfg.save();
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
            || self.recording_hud.is_some()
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

    fn process_commands(&mut self, ctx: &egui::Context) {
        while let Ok(cmd) = self.tray_hotkeys.rx.try_recv() {
            match cmd {
                AppCommand::StartCapture => self.launch_capture(ctx, CaptureIntent::Standard),
                AppCommand::StartQuickOcr => self.launch_capture(ctx, CaptureIntent::QuickOcr),
                AppCommand::StartScrollCapture => self.launch_capture(ctx, CaptureIntent::ScrollCapture),
                AppCommand::StartRecordMp4 => {
                    self.launch_capture(ctx, CaptureIntent::Record(RecordingFormat::Mp4))
                }
                AppCommand::StartRecordGif => {
                    self.launch_capture(ctx, CaptureIntent::Record(RecordingFormat::Gif))
                }
                AppCommand::ShowHub => {
                    self.hub_visible = true;
                    ctx.send_viewport_cmd(ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    self.platform.show_main_window();
                    ctx.request_repaint();
                }
                AppCommand::Quit => {
                    self.quitting = true;
                    if let Some(s) = self.scroll_session.take() {
                        s.cancel();
                    }
                    if self.recording_hud.take().is_some() {
                        let _ = self.platform.stop_recording();
                    }
                    ctx.send_viewport_cmd(ViewportCommand::Close);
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
                    format,
                    live_redactions,
                } => {
                    self.close_child_viewport(ctx, vp_id);
                    let out_path = self.default_recording_path(format);
                    let redaction_count = live_redactions.len();
                    let cfg = RecordingConfig {
                        display_id,
                        logical_x,
                        logical_y,
                        logical_width: logical_w,
                        logical_height: logical_h,
                        fps: self.record_fps,
                        capture_system_audio: self.record_audio,
                        format,
                        output_path: out_path.clone(),
                        live_redactions,
                    };
                    match self.platform.start_recording(cfg) {
                        Ok(()) => {
                            info!("Recording started -> {:?}", out_path);
                            let seq = self.alloc_seq();
                            self.recording_hud = Some(ActiveRecordingHud {
                                viewport_id: egui::ViewportId::from_hash_of(format!(
                                    "nullshot_rec_hud_{seq}"
                                )),
                                hud_pos: egui::pos2((logical_x + 12.0).max(20.0), (logical_y - 60.0).max(36.0)),
                                format,
                                live_redaction_count: redaction_count,
                            });
                            self.platform.enhance_overlay_windows();
                            self.last_message = format!("正在录制 {:?}...", format);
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
                            self.save_dir.clone(),
                        ));
                        self.platform.enhance_overlay_windows();
                    }
                }
            }
        }

        if let Some(hud) = self.recording_hud.take() {
            let vp_id = hud.viewport_id;
            match show_recording_hud(ctx, &hud, &self.platform) {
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
        // Official eframe 0.38 pattern: NEVER call show_viewport_immediate inside logic();
        // instead request a UI pass while the root Hub window stays hidden in the menu bar!
        if !self.hub_visible && self.has_active_child_viewports() {
            ctx.send_viewport_cmd(ViewportCommand::RequestPaintWhileHidden);
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sync_system_appearance(&ctx);
        self.render_active_overlays(&ctx);

        if !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hub_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            return;
        }

        if !self.hub_visible {
            return;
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
                if sidebar_primary_capture_button(ui, "开始截图", "⌘⇧A", &p) {
                    self.launch_capture(&ctx, CaptureIntent::Standard);
                }

                ui.add_space(16.0);
                sidebar_section_label(ui, "偏好设置", &p);
                ui.add_space(4.0);

                if sidebar_nav_row(ui, IconKind::AutoShield, "防 AI 打码", self.active_tab == NavTab::Redaction, &p) {
                    self.active_tab = NavTab::Redaction;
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
                            let (hide_r, hide_resp) = ui.allocate_exact_size(Vec2::new(92.0, 24.0), Sense::click());
                            if hide_resp.hovered() {
                                ui.painter().rect_filled(hide_r, 6.0, p.row_hover);
                            }
                            ui.painter().text(
                                hide_r.center(),
                                egui::Align2::CENTER_CENTER,
                                "收起到菜单栏",
                                FontId::proportional(11.5),
                                p.text_secondary,
                            );
                            if hide_resp.clicked() {
                                self.hub_visible = false;
                                ctx.send_viewport_cmd(ViewportCommand::Visible(false));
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

                match self.active_tab {
                    NavTab::Redaction => self.render_redaction_tab(ui, &ctx, &p),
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
            setting_row(ui, "输出格式", Some("MP4 走硬件编码，GIF 适合短动图分享"), p, |ui| {
                if segmented_control(
                    ui,
                    &mut self.record_format,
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
            setting_row(ui, "录制系统音频", Some("同步采集桌面应用声音（仅 MP4）"), p, |ui| {
                if mac_toggle(ui, &mut self.record_audio, p).changed() {
                    self.persist_config();
                }
            });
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
        ui.add_space(14.0);

        let has_perm = self.platform.check_screen_permission();
        let short_dir = display_short_path(&self.save_dir);
        let default_dl = default_downloads_dir();
        let is_custom_dir = self.save_dir != default_dl;

        inset_group(ui, p, |ui| {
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
                if is_custom_dir && ui.button("默认").on_hover_text("恢复为 ~/Downloads").clicked() {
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
            ui.add_space(14.0);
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
