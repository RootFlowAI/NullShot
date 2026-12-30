use crate::icons::{IconKind, draw_icon};
use crate::theme::overlay_palette;
use core_engine::export_clean_png;
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, TextureHandle,
    TextureOptions, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
};
use platform_api::{PlatformBackend, RgbaImage};
use std::sync::Arc;

pub struct PinWindow {
    pub id: u64,
    pub viewport_id: ViewportId,
    pub image: RgbaImage,
    pub texture: Option<TextureHandle>,
    pub zoom: f32,
    pub opacity: f32,
    pub initial_pos: egui::Pos2,
    pub status_hint: Option<String>,
}

impl PinWindow {
    pub fn new(id: u64, image: RgbaImage, initial_pos: egui::Pos2) -> Self {
        Self {
            id,
            viewport_id: ViewportId::from_hash_of(format!("nullshot_pin_{id}")),
            image,
            texture: None,
            zoom: 1.0,
            opacity: 1.0,
            initial_pos,
            status_hint: None,
        }
    }

    pub fn logical_size(&self) -> Vec2 {
        let scale = self.image.scale().max(1.0);
        Vec2::new(
            (self.image.width as f32 / scale * self.zoom).clamp(80.0, 2200.0),
            (self.image.height as f32 / scale * self.zoom).clamp(60.0, 1600.0),
        )
    }
}

pub fn show_pin_window(
    ctx: &egui::Context,
    pin: &mut PinWindow,
    platform: &Arc<dyn PlatformBackend>,
) -> bool {
    let mut keep_open = true;
    let size = pin.logical_size();
    let builder = ViewportBuilder::default()
        .with_title(format!("NullShot Pin #{}", pin.id))
        .with_decorations(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(pin.initial_pos)
        .with_inner_size(size);

    ctx.show_viewport_immediate(pin.viewport_id, builder, |ui, _class| {
        let vp_ctx = ui.ctx().clone();
        if vp_ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            keep_open = false;
            return;
        }

        let scroll_y = vp_ctx.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5 {
            let factor = if scroll_y > 0.0 { 1.08 } else { 0.92 };
            pin.zoom = (pin.zoom * factor).clamp(0.25, 3.0);
            vp_ctx.send_viewport_cmd(ViewportCommand::InnerSize(pin.logical_size()));
        }

        let tex = pin.texture.get_or_insert_with(|| {
            let color_img = ColorImage::from_rgba_unmultiplied(
                [pin.image.width as usize, pin.image.height as usize],
                &pin.image.pixels,
            );
            vp_ctx.load_texture(
                format!("pin_tex_{}", pin.id),
                color_img,
                TextureOptions::LINEAR,
            )
        });

        let full_rect = ui.max_rect();
        let hovered = ui.rect_contains_pointer(full_rect);
        let sense_resp = ui.interact(full_rect, ui.scope_id().with("pin_drag"), Sense::click_and_drag());
        if sense_resp.drag_started() {
            vp_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if sense_resp.double_clicked() {
            keep_open = false;
            return;
        }

        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (pin.opacity * 255.0) as u8);
        ui.painter().image(
            tex.id(),
            full_rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
        );

        // Subtle hairline border (crisp accent only on hover)
        ui.painter().rect_stroke(
            full_rect.shrink(0.5),
            4.0,
            Stroke::new(
                if hovered { 1.5 } else { 1.0 },
                if hovered {
                    Color32::from_rgba_unmultiplied(59, 130, 246, 200)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 45)
                },
            ),
            StrokeKind::Inside,
        );

        // Floating glass micro-toolbar on hover
        if hovered {
            let bar_w = 148.0;
            let bar_rect = Rect::from_min_size(
                egui::pos2((full_rect.right() - bar_w - 8.0).max(full_rect.left() + 6.0), full_rect.top() + 8.0),
                Vec2::new(bar_w, 30.0),
            );
            ui.painter().rect_filled(
                bar_rect,
                CornerRadius::same(9),
                Color32::from_rgba_unmultiplied(16, 20, 28, 228),
            );
            ui.painter().rect_stroke(
                bar_rect,
                CornerRadius::same(9),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
                StrokeKind::Inside,
            );

            ui.scope_builder(egui::UiBuilder::new().max_rect(bar_rect.shrink2(Vec2::new(6.0, 3.0))), |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    if pin_micro_icon(ui, IconKind::Confirm, "复制贴图") {
                        if let Ok(png) = export_clean_png(&pin.image) {
                            let _ = platform.copy_image_to_clipboard(&png);
                            pin.status_hint = Some("已复制".into());
                        }
                    }
                    if pin_micro_icon(ui, IconKind::Ocr, "OCR 提取文字") {
                        if let Ok(blocks) = platform.recognize_text(&pin.image) {
                            let text: String = blocks.into_iter().map(|b| b.text).collect::<Vec<_>>().join("\n");
                            if !text.is_empty() {
                                let _ = platform.copy_text_to_clipboard(&text);
                                pin.status_hint = Some("OCR 已复制".into());
                            }
                        }
                    }
                    let op_lbl = format!("{}%", (pin.opacity * 100.0) as u32);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(38.0, 22.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20));
                    }
                    ui.painter().text(
                        r.center(),
                        egui::Align2::CENTER_CENTER,
                        op_lbl,
                        FontId::monospace(10.5),
                        overlay_palette::TEXT_LIGHT_PRIMARY,
                    );
                    if resp.on_hover_text("切换透明度").clicked() {
                        pin.opacity = if pin.opacity > 0.85 {
                            0.65
                        } else if pin.opacity > 0.5 {
                            0.35
                        } else {
                            1.0
                        };
                    }
                    if pin_micro_icon(ui, IconKind::Cancel, "关闭 (Esc / 双击)") {
                        keep_open = false;
                    }
                });
            });
        }

        if let Some(hint) = &pin.status_hint {
            let toast_rect = Rect::from_min_size(
                egui::pos2(full_rect.left() + 8.0, full_rect.bottom() - 28.0),
                Vec2::new(96.0, 22.0),
            );
            ui.painter().rect_filled(
                toast_rect,
                CornerRadius::same(7),
                Color32::from_rgba_unmultiplied(16, 185, 129, 232),
            );
            ui.painter().text(
                toast_rect.center(),
                egui::Align2::CENTER_CENTER,
                hint,
                FontId::proportional(11.0),
                Color32::WHITE,
            );
        }
    });

    if !keep_open {
        pin.texture = None;
    }
    keep_open
}

fn pin_micro_icon(ui: &mut egui::Ui, kind: IconKind, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 6.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22));
    }
    draw_icon(ui.painter(), r, kind, Color32::from_rgb(228, 234, 244));
    resp.on_hover_text(tip).clicked()
}
