use crate::overlay::{CaptureIntent, CaptureOverlayState, OverlayOutcome, RedactionUiSettings, show_capture_overlay};
use crate::pin_window::{PinWindow, show_pin_window};
use crate::recorder_hud::{ActiveRecordingHud, RecordHudAction, show_recording_hud};
use crate::scroll_capture::{ActiveScrollSession, ScrollHudAction, show_scroll_hud};
use crate::tray_hotkeys::{AppCommand, TrayAndHotkeys};
use core_redact::RedactionMode;
use egui::{Color32, CornerRadius, Stroke, Vec2, ViewportCommand};
use platform_api::{PlatformBackend, RecordingConfig, RecordingFormat};
use std::path::PathBuf;
use std::sync::Arc;
use tracing::{error, info};

pub struct NullShotApp {
    platform: Arc<dyn PlatformBackend>,
    tray_hotkeys: TrayAndHotkeys,
    hub_visible: bool,
    overlay: Option<CaptureOverlayState>,
    pins: Vec<PinWindow>,
    next_pin_id: u64,
    scroll_session: Option<ActiveScrollSession>,
    recording_hud: Option<ActiveRecordingHud>,
    default_redact: RedactionUiSettings,
    record_fps: u32,
    record_audio: bool,
    record_format: RecordingFormat,
    last_message: String,
    recent_outputs: Vec<String>,
}

impl NullShotApp {
    pub fn new(cc: &eframe::CreationContext<'_>, platform: Arc<dyn PlatformBackend>) -> Self {
        let tray_hotkeys = TrayAndHotkeys::init(cc.egui_ctx.clone());
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = Color32::from_rgb(15, 18, 25);
        visuals.window_fill = Color32::from_rgb(20, 24, 34);
        cc.egui_ctx.set_visuals(visuals);

        Self {
            platform,
            tray_hotkeys,
            hub_visible: true,
            overlay: None,
            pins: Vec::new(),
            next_pin_id: 1,
            scroll_session: None,
            recording_hud: None,
            default_redact: RedactionUiSettings::default(),
            record_fps: 30,
            record_audio: false,
            record_format: RecordingFormat::Mp4,
            last_message: "NullShot 就绪 — 快捷键 ⌘⇧A 截图 | ⌘⇧S 滚动长图 | ⌘⇧R 录屏 | ⌘⇧O 文本提取".into(),
            recent_outputs: Vec::new(),
        }
    }

    fn push_history(&mut self, msg: String) {
        self.last_message = msg.clone();
        self.recent_outputs.insert(0, msg);
        self.recent_outputs.truncate(8);
    }

    fn launch_capture(&mut self, ctx: &egui::Context, intent: CaptureIntent) {
        if !self.platform.check_screen_permission() {
            self.platform.request_screen_permission();
            self.last_message = "请在 macOS「系统设置 → 隐私与安全性 → 录屏与系统录音」中授权 NullShot".into();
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
        match self.platform.capture_display(target_display.id) {
            Ok(img) => {
                self.overlay = Some(CaptureOverlayState::new_display_capture(
                    target_display,
                    windows,
                    img,
                    intent,
                    self.default_redact.clone(),
                ));
                self.platform.enhance_overlay_windows();
                ctx.request_repaint();
            }
            Err(e) => {
                error!("Screen capture failed: {e}");
                self.last_message = format!("截屏失败: {e}");
            }
        }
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
        directories::UserDirs::new()
            .and_then(|u| u.desktop_dir().map(|d| d.join(&fname)))
            .unwrap_or_else(|| PathBuf::from(&fname))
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
                }
                AppCommand::Quit => {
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

    fn render_active_overlays(&mut self, ctx: &egui::Context) {
        // 1. Capture Overlay
        if let Some(mut overlay) = self.overlay.take() {
            match show_capture_overlay(ctx, &mut overlay, &self.platform) {
                OverlayOutcome::Active => {
                    self.overlay = Some(overlay);
                }
                OverlayOutcome::Cancelled => {
                    // Overlay dropped immediately -> GPU texture freed!
                    self.last_message = "已取消截图（缓存已立即释放）".into();
                }
                OverlayOutcome::CopiedToClipboard(msg) => {
                    self.push_history(msg);
                }
                OverlayOutcome::SavedToFile(path) => {
                    self.push_history(format!("已保存无痕净图: {path}"));
                }
                OverlayOutcome::PinImage { image, pos } => {
                    let id = self.next_pin_id;
                    self.next_pin_id += 1;
                    self.pins.push(PinWindow::new(id, image, pos));
                    self.push_history(format!("已创建置顶贴图 #{id}"));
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
                    match ActiveScrollSession::start(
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
                            self.last_message = "滚动截图采集中：请向下滚动目标窗口".into();
                            self.platform.enhance_overlay_windows();
                        }
                        Err(e) => {
                            self.last_message = format!("启动滚动截图失败: {e}");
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
                            self.recording_hud = Some(ActiveRecordingHud {
                                viewport_id: egui::ViewportId::from_hash_of("nullshot_rec_hud"),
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

        // 2. Pin Windows
        let platform = self.platform.clone();
        self.pins.retain_mut(|pin| show_pin_window(ctx, pin, &platform));

        // 3. Scrolling Capture HUD
        if let Some(scroll) = self.scroll_session.take() {
            match show_scroll_hud(ctx, &scroll) {
                ScrollHudAction::Continue => {
                    self.scroll_session = Some(scroll);
                }
                ScrollHudAction::Cancel => {
                    scroll.cancel();
                    self.last_message = "已取消滚动截图".into();
                }
                ScrollHudAction::Finish => {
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
                            "长图拼接完成 ({}×{} px)",
                            stitched.width, stitched.height
                        ));
                        self.overlay = Some(CaptureOverlayState::new_stitched_editor(
                            display,
                            stitched,
                            self.default_redact.clone(),
                        ));
                    }
                }
            }
        }

        // 4. Hardware Screen Recording HUD
        if let Some(hud) = self.recording_hud.take() {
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
                RecordHudAction::Stop => match self.platform.stop_recording() {
                    Ok(path) => {
                        self.push_history(format!("录屏已保存: {}", path.display()));
                    }
                    Err(e) => {
                        self.last_message = format!("停止录屏失败: {e}");
                    }
                },
            }
        }
    }
}

impl eframe::App for NullShotApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_commands(ctx);
        // If root hub is hidden, still render active overlays/pins/HUDs!
        if !self.hub_visible {
            self.render_active_overlays(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.render_active_overlays(&ctx);

        // Hide to menu bar when close button is clicked (keeps daemon alive & light)
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hub_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            return;
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_rgb(15, 18, 25)).inner_margin(20.0))
            .show(ui, |ui| {
                // Header
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("∅ NullShot")
                                .size(24.0)
                                .strong()
                                .color(Color32::WHITE),
                        );
                        ui.label(
                            egui::RichText::new("Instant capture. Zero trace. — Rust + GPU 原生双端截图与不可逆防 AI 打码")
                                .size(12.0)
                                .color(Color32::from_rgb(148, 163, 184)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("隐藏到菜单栏").clicked() {
                            self.hub_visible = false;
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        }
                    });
                });

                ui.add_space(12.0);

                // Permission status strip
                let has_perm = self.platform.check_screen_permission();
                egui::Frame::new()
                    .fill(if has_perm {
                        Color32::from_rgba_unmultiplied(16, 185, 129, 24)
                    } else {
                        Color32::from_rgba_unmultiplied(245, 158, 11, 28)
                    })
                    .corner_radius(CornerRadius::same(10))
                    .stroke(Stroke::new(
                        1.0,
                        if has_perm {
                            Color32::from_rgba_unmultiplied(16, 185, 129, 90)
                        } else {
                            Color32::from_rgba_unmultiplied(245, 158, 11, 120)
                        },
                    ))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let status = if has_perm {
                                format!("● 屏幕录制权限已就绪 · {}", self.platform.platform_name())
                            } else {
                                "▲ 需要授予 macOS 屏幕录制权限才能截屏与录屏".into()
                            };
                            ui.label(egui::RichText::new(status).color(Color32::WHITE).size(12.0));
                            if !has_perm {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("申请权限").clicked() {
                                        self.platform.request_screen_permission();
                                    }
                                });
                            }
                        });
                    });

                ui.add_space(14.0);

                // 4 Quick Action Cards
                ui.columns(4, |cols| {
                    if action_card(&mut cols[0], "区域 / 窗口截图", "⌘⇧A", Color32::from_rgb(37, 99, 235)) {
                        self.launch_capture(&ctx, CaptureIntent::Standard);
                    }
                    if action_card(&mut cols[1], "滚动长截图", "⌘⇧S", Color32::from_rgb(16, 185, 129)) {
                        self.launch_capture(&ctx, CaptureIntent::ScrollCapture);
                    }
                    if action_card(&mut cols[2], "硬件区域录屏", "⌘⇧R", Color32::from_rgb(220, 38, 38)) {
                        self.launch_capture(&ctx, CaptureIntent::Record(self.record_format));
                    }
                    if action_card(&mut cols[3], "离线 OCR 提取", "⌘⇧O", Color32::from_rgb(139, 92, 246)) {
                        self.launch_capture(&ctx, CaptureIntent::QuickOcr);
                    }
                });

                ui.add_space(16.0);

                // Anti-AI Redaction Engine Settings Card
                egui::Frame::new()
                    .fill(Color32::from_rgb(22, 27, 38))
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(39, 48, 66)))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.label(
                            egui::RichText::new("🛡 防 AI 不可逆打码引擎默认配置（零互信息）")
                                .strong()
                                .color(Color32::from_rgb(52, 211, 153))
                                .size(13.5),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label("默认模式:");
                            for (lbl, mode) in [
                                ("伪马赛克 (CSPRNG)", RedactionMode::FakeMosaic),
                                ("智能无痕擦除", RedactionMode::SmartErase),
                                ("伪磨砂噪点", RedactionMode::FrostedNoise),
                                ("语义斜纹", RedactionMode::SemanticMask),
                                ("纯色硬遮盖", RedactionMode::SolidBlock),
                            ] {
                                ui.selectable_value(&mut self.default_redact.mode, mode, lbl);
                            }
                        });
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.default_redact.snap_to_ocr, "OCR 文本边界自动吸附（防露上下笔画）");
                            ui.add_space(12.0);
                            ui.label("安全外扩:");
                            ui.add(egui::Slider::new(&mut self.default_redact.safe_padding_px, 0..=12).suffix(" px"));
                        });
                        ui.horizontal(|ui| {
                            ui.label("防字数推断长度扰动:");
                            ui.add(egui::Slider::new(&mut self.default_redact.length_jitter_px, 0..=40).suffix(" px"));
                            ui.add_space(12.0);
                            ui.label("伪马赛克块:");
                            ui.add(egui::Slider::new(&mut self.default_redact.block_size, 8..=28).suffix(" px"));
                        });
                    });

                ui.add_space(12.0);

                // Recording Options Card
                egui::Frame::new()
                    .fill(Color32::from_rgb(22, 27, 38))
                    .corner_radius(CornerRadius::same(12))
                    .stroke(Stroke::new(1.0, Color32::from_rgb(39, 48, 66)))
                    .inner_margin(14.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new("🎬 录屏设置:").strong().color(Color32::WHITE));
                            ui.selectable_value(&mut self.record_format, RecordingFormat::Mp4, "MP4 (VideoToolbox 硬件 H.264)");
                            ui.selectable_value(&mut self.record_format, RecordingFormat::Gif, "GIF (轻量循环动图)");
                            ui.separator();
                            ui.label("帧率:");
                            ui.selectable_value(&mut self.record_fps, 15, "15");
                            ui.selectable_value(&mut self.record_fps, 30, "30");
                            ui.selectable_value(&mut self.record_fps, 60, "60");
                            ui.checkbox(&mut self.record_audio, "系统音频");
                        });
                    });

                ui.add_space(12.0);

                // Status & Recent Activity
                ui.label(
                    egui::RichText::new(format!("状态：{}", self.last_message))
                        .color(Color32::from_rgb(148, 163, 184))
                        .size(12.0),
                );
                if !self.recent_outputs.is_empty() {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(88.0).show(ui, |ui| {
                        for item in &self.recent_outputs {
                            ui.label(
                                egui::RichText::new(format!("• {item}"))
                                    .color(Color32::from_rgb(203, 213, 225))
                                    .size(11.5),
                            );
                        }
                    });
                }
            });
    }
}

fn action_card(ui: &mut egui::Ui, title: &str, shortcut: &str, accent: Color32) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 68.0), egui::Sense::click());
    let bg = if resp.hovered() {
        accent.gamma_multiply(0.32)
    } else {
        Color32::from_rgb(24, 30, 44)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.2, accent.gamma_multiply(0.75)),
        egui::StrokeKind::Inside,
    );
    ui.painter().text(
        egui::pos2(rect.center().x, rect.center().y - 10.0),
        egui::Align2::CENTER_CENTER,
        title,
        egui::FontId::proportional(13.5),
        Color32::WHITE,
    );
    ui.painter().text(
        egui::pos2(rect.center().x, rect.center().y + 13.0),
        egui::Align2::CENTER_CENTER,
        shortcut,
        egui::FontId::monospace(11.5),
        Color32::from_rgb(148, 163, 184),
    );
    resp.clicked()
}
