use crate::icons::{IconKind, draw_icon};
use crate::i18n::t;
use crate::theme::overlay_palette;
use egui::{
    Color32, CornerRadius, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, ViewportBuilder,
    ViewportCommand, ViewportId,
};
use platform_api::{PlatformBackend, RecordingFormat};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct ActiveRecordingHud {
    pub viewport_id: ViewportId,
    pub frame_viewport_id: ViewportId,
    /// Exact global logical rectangle of the recording region (shown as a click-through red frame).
    pub region_rect: Rect,
    pub hud_pos: Pos2,
    pub format: RecordingFormat,
    pub live_redaction_count: usize,
    pub has_watermark: bool,
    pub native_mode: bool,
    pub enhanced_frames: u8,
    pub last_front_keepalive: Instant,
}

pub enum RecordHudAction {
    Continue,
    TogglePause,
    Stop,
}

pub fn show_recording_hud(
    ctx: &egui::Context,
    hud: &mut ActiveRecordingHud,
    platform: &Arc<dyn PlatformBackend>,
) -> RecordHudAction {
    let mut action = RecordHudAction::Continue;
    let st = platform.recording_status();
    if !st.is_recording {
        return RecordHudAction::Stop;
    }

    // 1. Click-through Recording Boundary Frame (hugs the OUTSIDE of the recorded region;
    //    100% click-through via NSWindow.ignoresMouseEvents = YES and excluded from ScreenCaptureKit!)
    let pad = 3.0;
    let frame_pos = Pos2::new(
        (hud.region_rect.min.x - pad).max(0.0),
        (hud.region_rect.min.y - pad).max(0.0),
    );
    let frame_size = Vec2::new(
        hud.region_rect.width() + pad * 2.0,
        hud.region_rect.height() + pad * 2.0,
    );
    let frame_builder = ViewportBuilder::default()
        .with_title("NullShot Record Frame")
        .with_taskbar(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_mouse_passthrough(true)
        .with_position(frame_pos)
        .with_inner_size(frame_size)
        .with_min_inner_size(frame_size)
        .with_max_inner_size(frame_size);

    ctx.show_viewport_immediate(hud.frame_viewport_id, frame_builder, |ui, _class| {
        if hud.enhanced_frames < 2 {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::OuterPosition(frame_pos));
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::InnerSize(frame_size));
        }
        let rect = ui.max_rect();
        let t = ui.ctx().input(|i| i.time) as f32;
        let pulse = 0.72 + 0.28 * (t * 4.2).sin().abs();

        let (border_col, corner_col) = if st.is_paused {
            (
                Color32::from_rgba_unmultiplied(245, 158, 11, 210),
                Color32::from_rgba_unmultiplied(251, 191, 36, 255),
            )
        } else {
            (
                Color32::from_rgba_unmultiplied(235, 64, 52, (195.0 * pulse) as u8),
                Color32::from_rgba_unmultiplied(255, 69, 58, 255),
            )
        };

        let outline_rect = rect.shrink(1.5);
        // Subtle outer dark halo so red border stays sharp on red/white/dark backgrounds alike
        ui.painter().rect_stroke(
            outline_rect,
            CornerRadius::same(2),
            Stroke::new(3.0, Color32::from_rgba_unmultiplied(0, 0, 0, 90)),
            StrokeKind::Middle,
        );
        ui.painter().rect_stroke(
            outline_rect,
            CornerRadius::same(2),
            Stroke::new(1.8, border_col),
            StrokeKind::Middle,
        );

        // Crisp L-shaped viewfinder corner brackets
        let arm = 16.0f32.min(outline_rect.width() * 0.25).min(outline_rect.height() * 0.25);
        let cs = Stroke::new(3.0, corner_col);
        let l = outline_rect.left();
        let r = outline_rect.right();
        let top = outline_rect.top();
        let bot = outline_rect.bottom();
        let p = ui.painter();
        p.line_segment([Pos2::new(l, top), Pos2::new(l + arm, top)], cs);
        p.line_segment([Pos2::new(l, top), Pos2::new(l, top + arm)], cs);
        p.line_segment([Pos2::new(r, top), Pos2::new(r - arm, top)], cs);
        p.line_segment([Pos2::new(r, top), Pos2::new(r, top + arm)], cs);
        p.line_segment([Pos2::new(l, bot), Pos2::new(l + arm, bot)], cs);
        p.line_segment([Pos2::new(l, bot), Pos2::new(l, bot - arm)], cs);
        p.line_segment([Pos2::new(r, bot), Pos2::new(r - arm, bot)], cs);
        p.line_segment([Pos2::new(r, bot), Pos2::new(r, bot - arm)], cs);

        ui.ctx().request_repaint_after(Duration::from_millis(120));
    });

    // 2. Floating Interactive Recording Control HUD (strictly fixed-size, non-resizable pill)
    let hud_size = Vec2::new(356.0, 44.0);
    let builder = ViewportBuilder::default()
        .with_title("NullShot 录屏中")
        .with_taskbar(false)
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(hud.hud_pos)
        .with_inner_size(hud_size)
        .with_min_inner_size(hud_size)
        .with_max_inner_size(hud_size);

    ctx.show_viewport_immediate(hud.viewport_id, builder, |ui, _class| {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        let rect = ui.max_rect();
        if (rect.width() - hud_size.x).abs() > 2.0 || (rect.height() - hud_size.y).abs() > 2.0 {
            ui.ctx().send_viewport_cmd(ViewportCommand::InnerSize(hud_size));
        }
        if ui
            .interact(rect, ui.scope_id().with("rec_hud_drag"), Sense::drag())
            .drag_started()
        {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        ui.painter()
            .rect_filled(rect, CornerRadius::same(14), overlay_palette::HUD_GLASS_BG);
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(14),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(235, 64, 52, 110)),
            StrokeKind::Inside,
        );

        ui.scope_builder(
            egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(14.0, 6.0))),
            |ui| {
                ui.horizontal_centered(|ui| {
                    let dot_color = if st.is_paused {
                        Color32::from_rgb(245, 158, 11)
                    } else {
                        overlay_palette::APPLE_RED
                    };
                    let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                    ui.painter().circle_filled(dot_rect.center(), 4.2, dot_color);

                    let secs = st.elapsed_ms / 1000;
                    let mins = secs / 60;
                    let rem = secs % 60;
                    let fmt = match hud.format {
                        RecordingFormat::Mp4 => "MP4",
                        RecordingFormat::Gif => "GIF",
                    };
                    ui.label(
                        egui::RichText::new(format!("{:02}:{:02}", mins, rem))
                            .color(Color32::WHITE)
                            .strong()
                            .monospace()
                            .size(14.0),
                    );
                    ui.label(
                        egui::RichText::new(format!("{fmt} · {}f", st.frames_written))
                            .color(overlay_palette::TEXT_LIGHT_SECONDARY)
                            .size(11.5),
                    );

                    if hud.live_redaction_count > 0 {
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(15.0), Sense::hover());
                        draw_icon(ui.painter(), ic, IconKind::AutoShield, overlay_palette::APPLE_GREEN);
                        ui.label(
                            egui::RichText::new(format!("{}", hud.live_redaction_count))
                                .color(Color32::from_rgb(110, 231, 183))
                                .size(11.5),
                        );
                    }
                    if hud.has_watermark {
                        let (ic, _) = ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        draw_icon(ui.painter(), ic, IconKind::Watermark, Color32::from_rgb(147, 197, 253));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(t("停止", "Stop"))
                                        .size(11.5)
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(overlay_palette::APPLE_RED)
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            action = RecordHudAction::Stop;
                        }
                        let pause_txt = if st.is_paused {
                            t("继续", "Resume")
                        } else {
                            t("暂停", "Pause")
                        };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(pause_txt)
                                        .size(11.5)
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(46, 46, 52))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            action = RecordHudAction::TogglePause;
                        }
                    });
                });
            },
        );
    });

    // Keep BOTH recording frame & interactive HUD pinned strictly on top (even over fullscreen apps!)
    // without stealing keyboard/mouse focus from the app being recorded.
    if hud.enhanced_frames < 3 || hud.last_front_keepalive.elapsed() >= Duration::from_millis(400) {
        platform.enhance_overlay_windows();
        hud.enhanced_frames = hud.enhanced_frames.saturating_add(1);
        hud.last_front_keepalive = Instant::now();
    }

    action
}
