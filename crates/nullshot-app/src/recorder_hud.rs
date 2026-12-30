use crate::icons::{IconKind, draw_icon};
use crate::theme::overlay_palette;
use egui::{Color32, CornerRadius, Sense, Stroke, StrokeKind, Vec2, ViewportBuilder, ViewportCommand, ViewportId};
use platform_api::{PlatformBackend, RecordingFormat};
use std::sync::Arc;
use std::time::Duration;

pub struct ActiveRecordingHud {
    pub viewport_id: ViewportId,
    pub hud_pos: egui::Pos2,
    pub format: RecordingFormat,
    pub live_redaction_count: usize,
}

pub enum RecordHudAction {
    Continue,
    TogglePause,
    Stop,
}

pub fn show_recording_hud(
    ctx: &egui::Context,
    hud: &ActiveRecordingHud,
    platform: &Arc<dyn PlatformBackend>,
) -> RecordHudAction {
    let mut action = RecordHudAction::Continue;
    let st = platform.recording_status();

    let builder = ViewportBuilder::default()
        .with_title("NullShot 录屏中")
        .with_decorations(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(hud.hud_pos)
        .with_inner_size(Vec2::new(400.0, 48.0));

    ctx.show_viewport_immediate(hud.viewport_id, builder, |ui, _class| {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        let rect = ui.max_rect();
        if ui.interact(rect, ui.scope_id().with("rec_hud_drag"), Sense::drag()).drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        ui.painter().rect_filled(
            rect,
            CornerRadius::same(14),
            overlay_palette::HUD_GLASS_BG,
        );
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(14),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(235, 64, 52, 110)),
            StrokeKind::Inside,
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(14.0, 6.0))), |ui| {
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

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("停止").size(11.5).strong().color(Color32::WHITE))
                                .fill(overlay_palette::APPLE_RED)
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        action = RecordHudAction::Stop;
                    }
                    let pause_txt = if st.is_paused { "继续" } else { "暂停" };
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(pause_txt).size(11.5).color(Color32::WHITE))
                                .fill(Color32::from_rgb(46, 46, 52))
                                .corner_radius(CornerRadius::same(7)),
                        )
                        .clicked()
                    {
                        action = RecordHudAction::TogglePause;
                    }
                });
            });
        });
    });

    action
}
