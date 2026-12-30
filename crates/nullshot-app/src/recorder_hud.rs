use egui::{Color32, CornerRadius, Stroke, Vec2, ViewportBuilder, ViewportId};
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
        .with_inner_size(Vec2::new(390.0, 48.0));

    ctx.show_viewport_immediate(hud.viewport_id, builder, |ui, _class| {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        let rect = ui.max_rect();
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(14),
            Color32::from_rgba_unmultiplied(18, 22, 30, 244),
        );
        ui.painter().rect_stroke(
            rect.shrink(0.5),
            CornerRadius::same(14),
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(239, 68, 68, 170)),
            egui::StrokeKind::Inside,
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 6.0))), |ui| {
            ui.horizontal_centered(|ui| {
                // Pulsing red dot
                let dot_color = if st.is_paused {
                    Color32::from_rgb(250, 204, 21)
                } else {
                    Color32::from_rgb(239, 68, 68)
                };
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 4.5, dot_color);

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
                    egui::RichText::new(format!("{} · {}f", fmt, st.frames_written))
                        .color(Color32::from_rgb(148, 163, 184))
                        .size(11.5),
                );
                if hud.live_redaction_count > 0 {
                    ui.label(
                        egui::RichText::new(format!("🛡 {} 遮挡", hud.live_redaction_count))
                            .color(Color32::from_rgb(52, 211, 153))
                            .size(11.5),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new("停止").color(Color32::WHITE))
                                .fill(Color32::from_rgb(220, 38, 38)),
                        )
                        .clicked()
                    {
                        action = RecordHudAction::Stop;
                    }
                    let pause_txt = if st.is_paused { "继续" } else { "暂停" };
                    if ui
                        .add(
                            egui::Button::new(egui::RichText::new(pause_txt).color(Color32::WHITE))
                                .fill(Color32::from_rgb(51, 65, 85)),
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
