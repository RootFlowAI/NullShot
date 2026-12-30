use crate::icons::{IconKind, draw_icon};
use crate::overlay::{
    CaptureIntent, CaptureOverlayState, OverlayOutcome, RedactionUiSettings, show_capture_overlay,
};
use crate::pin_window::{PinWindow, show_pin_window};
use crate::recorder_hud::{ActiveRecordingHud, RecordHudAction, show_recording_hud};
use crate::scroll_capture::{ActiveScrollSession, ScrollHudAction, show_scroll_hud};
use crate::theme::{
    apply_global_style, draw_brand_emblem, draw_kbd_pill, mac_toggle, palette, pill_button,
    segmented_control, slim_int_slider,
};
use crate::tray_hotkeys::{AppCommand, TrayAndHotkeys};
use core_redact::RedactionMode;
use egui::{Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, ViewportCommand};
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
        apply_global_style(&cc.egui_ctx);
        let tray_hotkeys = TrayAndHotkeys::init(cc.egui_ctx.clone());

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
            last_message: "就绪 · 快捷键 ⌘⇧A 截图，关闭主窗口后自动常驻菜单栏".into(),
            recent_outputs: Vec::new(),
        }
    }

    fn push_history(&mut self, msg: String) {
        self.last_message = msg.clone();
        self.recent_outputs.insert(0, msg);
        self.recent_outputs.truncate(5);
    }

    fn launch_capture(&mut self, ctx: &egui::Context, intent: CaptureIntent) {
        if !self.platform.check_screen_permission() {
            self.platform.request_screen_permission();
            self.last_message = "请在「系统设置 → 隐私与安全性 → 录屏与系统录音」中启用 NullShot".into();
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
                    self.last_message = "已取消截图，GPU 缓存已立即释放".into();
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
        if !self.hub_visible {
            self.render_active_overlays(ctx);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.render_active_overlays(&ctx);

        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hub_visible = false;
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            return;
        }

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(palette::BG_CANVAS)
                    .inner_margin(egui::Margin {
                        left: 22,
                        right: 22,
                        top: 10,
                        bottom: 16,
                    }),
            )
            .show(ui, |ui| {
                // ── Seamless macOS Draggable Titlebar Strip (Traffic lights sit cleanly at top-left) ──
                let title_rect = Rect::from_min_size(
                    ui.cursor().min,
                    Vec2::new(ui.available_width(), 28.0),
                );
                let title_drag = ui.interact(
                    title_rect,
                    ui.scope_id().with("hub_titlebar_drag"),
                    Sense::drag(),
                );
                if title_drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                ui.add_space(28.0);

                // ── Top Brand Bar ────────────────────────────────────────────
                let has_perm = self.platform.check_screen_permission();
                ui.horizontal(|ui| {
                    let (logo_rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                    draw_brand_emblem(ui.painter(), logo_rect);

                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("NullShot")
                                    .size(18.0)
                                    .strong()
                                    .color(palette::TEXT_PRIMARY),
                            );
                            egui::Frame::new()
                                .fill(Color32::from_rgb(28, 33, 45))
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(6, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("v0.2")
                                            .monospace()
                                            .size(10.0)
                                            .color(palette::TEXT_SECONDARY),
                                    );
                                });
                        });
                        ui.label(
                            egui::RichText::new("Instant capture. Zero trace.")
                                .size(11.5)
                                .color(palette::TEXT_MUTED),
                        );
                    });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pill_button(
                            ui,
                            egui::RichText::new("收起到菜单栏").size(11.5),
                            palette::BG_SURFACE,
                            palette::TEXT_SECONDARY,
                        )
                        .clicked()
                        {
                            self.hub_visible = false;
                            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
                        }

                        if has_perm {
                            // Fixed exact-size compact status pill (never stretches across top bar)
                            let (pill_r, _) = ui.allocate_exact_size(Vec2::new(82.0, 26.0), Sense::hover());
                            ui.painter().rect_filled(
                                pill_r,
                                CornerRadius::same(8),
                                Color32::from_rgba_unmultiplied(16, 185, 129, 20),
                            );
                            ui.painter().rect_stroke(
                                pill_r,
                                CornerRadius::same(8),
                                Stroke::new(1.0, Color32::from_rgba_unmultiplied(16, 185, 129, 60)),
                                StrokeKind::Inside,
                            );
                            ui.painter().circle_filled(
                                Pos2::new(pill_r.left() + 13.0, pill_r.center().y),
                                3.2,
                                palette::ACCENT_EMERALD,
                            );
                            ui.painter().text(
                                Pos2::new(pill_r.left() + 23.0, pill_r.center().y),
                                egui::Align2::LEFT_CENTER,
                                "权限就绪",
                                FontId::proportional(11.5),
                                Color32::from_rgb(110, 231, 183),
                            );
                        } else if pill_button(
                            ui,
                            egui::RichText::new("授予录屏权限").size(11.5).strong(),
                            Color32::from_rgb(180, 110, 18),
                            Color32::WHITE,
                        )
                        .clicked()
                        {
                            self.platform.request_screen_permission();
                        }
                    });
                });

                ui.add_space(14.0);

                // ── 4 Primary Action Tiles ───────────────────────────────────
                ui.columns(4, |cols| {
                    if action_tile(
                        &mut cols[0],
                        IconKind::Rect,
                        palette::ACCENT_BLUE,
                        "截图与标注",
                        "窗口吸附 · 贴图",
                        "⌘ ⇧ A",
                    ) {
                        self.launch_capture(&ctx, CaptureIntent::Standard);
                    }
                    if action_tile(
                        &mut cols[1],
                        IconKind::ScrollCapture,
                        palette::ACCENT_EMERALD,
                        "滚动长截图",
                        "自动剔除固定栏",
                        "⌘ ⇧ S",
                    ) {
                        self.launch_capture(&ctx, CaptureIntent::ScrollCapture);
                    }
                    if action_tile(
                        &mut cols[2],
                        IconKind::Record,
                        palette::ACCENT_RED,
                        "硬件录屏",
                        "实时防 AI 遮挡",
                        "⌘ ⇧ R",
                    ) {
                        self.launch_capture(&ctx, CaptureIntent::Record(self.record_format));
                    }
                    if action_tile(
                        &mut cols[3],
                        IconKind::Ocr,
                        palette::ACCENT_VIOLET,
                        "离线 OCR",
                        "Apple Vision 引擎",
                        "⌘ ⇧ O",
                    ) {
                        self.launch_capture(&ctx, CaptureIntent::QuickOcr);
                    }
                });

                ui.add_space(12.0);

                // ── Full-Width Anti-AI Redaction Engine Card ─────────────────
                surface_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (icon_r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        draw_icon(ui.painter(), icon_r, IconKind::AutoShield, palette::ACCENT_EMERALD);
                        ui.label(
                            egui::RichText::new("防 AI 不可逆打码引擎")
                                .strong()
                                .size(13.0)
                                .color(palette::TEXT_PRIMARY),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            egui::Frame::new()
                                .fill(Color32::from_rgba_unmultiplied(16, 185, 129, 18))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new("零互信息 · 元数据净化")
                                            .size(10.5)
                                            .color(Color32::from_rgb(110, 231, 183)),
                                    );
                                });
                        });
                    });

                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("默认打码")
                                .size(12.0)
                                .color(palette::TEXT_SECONDARY),
                        );
                        ui.add_space(10.0);
                        segmented_control(
                            ui,
                            &mut self.default_redact.mode,
                            &[
                                ("伪马赛克", RedactionMode::FakeMosaic),
                                ("无痕擦除", RedactionMode::SmartErase),
                                ("伪磨砂", RedactionMode::FrostedNoise),
                                ("语义斜纹", RedactionMode::SemanticMask),
                                ("纯色黑块", RedactionMode::SolidBlock),
                            ],
                            true,
                        );
                    });

                    ui.add_space(8.0);
                    subtle_divider(ui);
                    ui.add_space(8.0);

                    // Clean 2-column grid with explicit 20px center gutter so left & right never collide
                    let col_w = ((ui.available_width() - 24.0) * 0.5).max(160.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 24.0;
                        ui.allocate_ui(Vec2::new(col_w, 24.0), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("OCR 防漏字吸附")
                                        .size(12.0)
                                        .color(palette::TEXT_SECONDARY),
                                );
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    mac_toggle(ui, &mut self.default_redact.snap_to_ocr);
                                });
                            });
                        });
                        ui.allocate_ui(Vec2::new(col_w, 24.0), |ui| {
                            slim_int_slider(
                                ui,
                                "安全边距",
                                &mut self.default_redact.safe_padding_px,
                                0,
                                10,
                                " px",
                            );
                        });
                    });

                    ui.add_space(6.0);

                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 24.0;
                        ui.allocate_ui(Vec2::new(col_w, 24.0), |ui| {
                            let mut jitter = self.default_redact.length_jitter_px as i32;
                            slim_int_slider(ui, "长度扰动", &mut jitter, 0, 36, " px");
                            self.default_redact.length_jitter_px = jitter.max(0) as u32;
                        });
                        ui.allocate_ui(Vec2::new(col_w, 24.0), |ui| {
                            let mut block = self.default_redact.block_size as i32;
                            slim_int_slider(ui, "马赛克颗粒", &mut block, 8, 28, " px");
                            self.default_redact.block_size = block.max(6) as u32;
                        });
                    });
                });

                ui.add_space(10.0);

                // ── Full-Width Hardware Screen Recording Card ────────────────
                surface_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (icon_r, _) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::hover());
                        draw_icon(ui.painter(), icon_r, IconKind::Record, palette::ACCENT_RED);
                        ui.label(
                            egui::RichText::new("录屏输出")
                                .strong()
                                .size(13.0)
                                .color(palette::TEXT_PRIMARY),
                        );
                        ui.add_space(10.0);
                        segmented_control(
                            ui,
                            &mut self.record_format,
                            &[
                                ("MP4 硬件", RecordingFormat::Mp4),
                                ("GIF 动图", RecordingFormat::Gif),
                            ],
                            false,
                        );
                        ui.add_space(10.0);
                        segmented_control(
                            ui,
                            &mut self.record_fps,
                            &[("15", 15), ("30", 30), ("60", 60)],
                            false,
                        );
                        ui.label(
                            egui::RichText::new("FPS")
                                .monospace()
                                .size(10.5)
                                .color(palette::TEXT_MUTED),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            mac_toggle(ui, &mut self.record_audio);
                            ui.label(
                                egui::RichText::new("系统音频")
                                    .size(12.0)
                                    .color(palette::TEXT_SECONDARY),
                            );
                        });
                    });
                });

                ui.add_space(12.0);

                // ── Subtle Footer Status & Recent Log ────────────────────────
                ui.horizontal(|ui| {
                    let (dot_r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 2.8, palette::ACCENT_BLUE);
                    ui.label(
                        egui::RichText::new(&self.last_message)
                            .size(11.5)
                            .color(palette::TEXT_MUTED),
                    );
                });

                if !self.recent_outputs.is_empty() {
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical().max_height(64.0).show(ui, |ui| {
                        for item in &self.recent_outputs {
                            ui.label(
                                egui::RichText::new(format!("· {item}"))
                                    .size(11.0)
                                    .color(palette::TEXT_SECONDARY),
                            );
                        }
                    });
                }
            });
    }
}

fn subtle_divider(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(r.left(), r.center().y), Pos2::new(r.right(), r.center().y)],
        Stroke::new(1.0, palette::BORDER_HAIRLINE),
    );
}

fn surface_card(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let full_w = ui.available_width();
    egui::Frame::new()
        .fill(palette::BG_SURFACE)
        .corner_radius(CornerRadius::same(13))
        .stroke(Stroke::new(1.0, palette::BORDER_HAIRLINE))
        .inner_margin(egui::Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_min_width((full_w - 32.0).max(100.0));
            add_contents(ui);
        });
}

fn action_tile(
    ui: &mut egui::Ui,
    icon: IconKind,
    accent: Color32,
    title: &str,
    subtitle: &str,
    shortcut: &str,
) -> bool {
    let width = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 108.0), Sense::click());

    let bg = if resp.hovered() {
        palette::BG_SURFACE_HOVER
    } else {
        palette::BG_SURFACE
    };
    let border = if resp.hovered() {
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 42))
    } else {
        Stroke::new(1.0, palette::BORDER_HAIRLINE)
    };

    ui.painter().rect_filled(rect, CornerRadius::same(13), bg);
    ui.painter()
        .rect_stroke(rect, CornerRadius::same(13), border, StrokeKind::Inside);

    // Subtle soft-tinted icon badge
    let badge_center = Pos2::new(rect.center().x, rect.top() + 27.0);
    let badge_rect = Rect::from_center_size(badge_center, Vec2::splat(30.0));
    ui.painter().rect_filled(
        badge_rect,
        CornerRadius::same(9),
        Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 32),
    );
    draw_icon(ui.painter(), badge_rect, icon, accent);

    // Title
    ui.painter().text(
        Pos2::new(rect.center().x, rect.top() + 56.0),
        egui::Align2::CENTER_CENTER,
        title,
        FontId::proportional(13.0),
        palette::TEXT_PRIMARY,
    );

    // Muted subtitle
    ui.painter().text(
        Pos2::new(rect.center().x, rect.top() + 73.0),
        egui::Align2::CENTER_CENTER,
        subtitle,
        FontId::proportional(10.5),
        palette::TEXT_MUTED,
    );

    // Keycap shortcut pill
    draw_kbd_pill(ui.painter(), Pos2::new(rect.center().x, rect.bottom() - 15.0), shortcut);

    resp.clicked()
}
