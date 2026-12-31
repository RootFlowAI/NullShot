use crate::i18n::t;
use crate::icons::{IconKind, draw_icon};
use crate::theme::overlay_palette;
use core_engine::{Annotation, CaptureSession, export_clean_png};
use core_redact::{RedactionMode, RedactionOptions, RedactionRegion};
use egui::{
    Color32, ColorImage, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportCommand, ViewportId,
};
use platform_api::{PhysicalRect, PlatformBackend, RgbaImage};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PinTool {
    Move,
    Draw,
    Redact,
}

pub struct PinWindow {
    pub id: u64,
    pub viewport_id: ViewportId,
    pub unlock_viewport_id: ViewportId,
    pub image: RgbaImage,
    pub texture: Option<TextureHandle>,
    pub zoom: f32,
    pub opacity: f32,
    pub initial_pos: Pos2,
    pub last_outer_rect: Option<Rect>,
    pub status_hint: Option<String>,
    pub click_through: bool,
    pub unlock_pill_open: bool,
    tool: PinTool,
    stroke_pts: Vec<(f32, f32)>,
    redact_start: Option<(f32, f32)>,
    redact_curr: Option<(f32, f32)>,
    undo_snapshots: Vec<RgbaImage>,
}

impl PinWindow {
    pub fn new(id: u64, image: RgbaImage, initial_pos: Pos2) -> Self {
        Self {
            id,
            viewport_id: ViewportId::from_hash_of(format!("nullshot_pin_{id}")),
            unlock_viewport_id: ViewportId::from_hash_of(format!("nullshot_pin_unlock_{id}")),
            image,
            texture: None,
            zoom: 1.0,
            opacity: 1.0,
            initial_pos,
            last_outer_rect: None,
            status_hint: None,
            click_through: false,
            unlock_pill_open: false,
            tool: PinTool::Move,
            stroke_pts: Vec::new(),
            redact_start: None,
            redact_curr: None,
            undo_snapshots: Vec::new(),
        }
    }

    pub fn title(&self) -> String {
        format!("NullShot Pin #{}", self.id)
    }

    pub fn logical_size(&self) -> Vec2 {
        let scale = self.image.scale().max(1.0);
        Vec2::new(
            (self.image.width as f32 / scale * self.zoom).clamp(120.0, 2200.0),
            (self.image.height as f32 / scale * self.zoom).clamp(80.0, 1600.0),
        )
    }

    fn push_undo(&mut self) {
        self.undo_snapshots.push(self.image.clone());
        if self.undo_snapshots.len() > 12 {
            self.undo_snapshots.remove(0);
        }
    }
}

pub fn show_pin_window(
    ctx: &egui::Context,
    pin: &mut PinWindow,
    platform: &Arc<dyn PlatformBackend>,
    save_dir: &PathBuf,
) -> bool {
    let mut keep_open = true;
    let size = pin.logical_size();
    let title = pin.title();
    let builder = ViewportBuilder::default()
        .with_title(title.clone())
        .with_decorations(false)
        .with_always_on_top()
        .with_transparent(true)
        .with_position(pin.initial_pos)
        .with_inner_size(size);

    ctx.show_viewport_immediate(pin.viewport_id, builder, |ui, _class| {
        let vp_ctx = ui.ctx().clone();
        if let Some(outer) = vp_ctx.input(|i| i.viewport().outer_rect.or(i.viewport().inner_rect)) {
            pin.last_outer_rect = Some(outer);
        }
        if vp_ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            keep_open = false;
            return;
        }
        // Cmd+Z inside pin window undoes last quick draw/redaction
        if vp_ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Z)) {
            if let Some(prev) = pin.undo_snapshots.pop() {
                pin.image = prev;
                pin.texture = None;
                pin.status_hint = Some(t("已撤销", "Undone").into());
            }
        }

        let scroll_y = vp_ctx.input(|i| i.smooth_scroll_delta.y);
        if scroll_y.abs() > 0.5 && pin.tool == PinTool::Move {
            let factor = if scroll_y > 0.0 { 1.08 } else { 0.92 };
            pin.zoom = (pin.zoom * factor).clamp(0.25, 3.0);
            vp_ctx.send_viewport_cmd(ViewportCommand::InnerSize(pin.logical_size()));
        }

        let full_rect = ui.max_rect();
        let hovered = ui.rect_contains_pointer(full_rect);
        let bar_w = 248.0;
        let bar_rect = Rect::from_min_size(
            egui::pos2(
                (full_rect.right() - bar_w - 8.0).max(full_rect.left() + 6.0),
                full_rect.top() + 8.0,
            ),
            Vec2::new(bar_w, 30.0),
        );
        let pointer_in_bar = hovered
            && vp_ctx
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|p| bar_rect.contains(p));

        let sense_resp = ui.interact(
            full_rect,
            ui.scope_id().with("pin_drag"),
            Sense::click_and_drag(),
        );

        let to_img = |p: Pos2| -> (f32, f32) {
            let fx = ((p.x - full_rect.left()) / full_rect.width().max(1.0)).clamp(0.0, 1.0);
            let fy = ((p.y - full_rect.top()) / full_rect.height().max(1.0)).clamp(0.0, 1.0);
            (fx * pin.image.width as f32, fy * pin.image.height as f32)
        };

        if !pointer_in_bar {
            match pin.tool {
                PinTool::Move => {
                    if sense_resp.drag_started() {
                        vp_ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                    }
                    if sense_resp.double_clicked() {
                        keep_open = false;
                        return;
                    }
                }
                PinTool::Draw => {
                    if sense_resp.drag_started() {
                        pin.stroke_pts.clear();
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.stroke_pts.push(to_img(p));
                        }
                    } else if sense_resp.dragged() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.stroke_pts.push(to_img(p));
                        }
                    } else if sense_resp.drag_stopped() && !pin.stroke_pts.is_empty() {
                        pin.push_undo();
                        let pts = std::mem::take(&mut pin.stroke_pts);
                        let mut sess = CaptureSession::new(pin.image.clone());
                        sess.push_annotation(Annotation::Freehand {
                            points: pts,
                            color: [239, 68, 68, 255],
                            stroke_width: (3.5 * pin.image.scale().max(1.0)),
                        });
                        pin.image = sess.render_flattened(false);
                        pin.texture = None;
                    }
                }
                PinTool::Redact => {
                    if sense_resp.drag_started() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            let pt = to_img(p);
                            pin.redact_start = Some(pt);
                            pin.redact_curr = Some(pt);
                        }
                    } else if sense_resp.dragged() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.redact_curr = Some(to_img(p));
                        }
                    } else if sense_resp.drag_stopped() {
                        if let (Some(a), Some(b)) = (pin.redact_start.take(), pin.redact_curr.take()) {
                            let x0 = a.0.min(b.0).floor() as i32;
                            let y0 = a.1.min(b.1).floor() as i32;
                            let w = (a.0.max(b.0) - a.0.min(b.0)).ceil().max(8.0) as u32;
                            let h = (a.1.max(b.1) - a.1.min(b.1)).ceil().max(8.0) as u32;
                            pin.push_undo();
                            let mut sess = CaptureSession::new(pin.image.clone());
                            sess.push_annotation(Annotation::Redaction(RedactionRegion::new(
                                PhysicalRect::new(x0, y0, w, h),
                                RedactionOptions {
                                    mode: RedactionMode::FakeMosaic,
                                    block_size: 14,
                                    safe_padding_px: 2,
                                    max_length_jitter_px: 0,
                                    ..Default::default()
                                },
                            )));
                            pin.image = sess.render_flattened(false);
                            pin.texture = None;
                            pin.status_hint = Some(t("已防 AI 打码", "Redacted").into());
                        }
                    }
                }
            }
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
        let tex_id = tex.id();
        let tint = Color32::from_rgba_unmultiplied(255, 255, 255, (pin.opacity * 255.0) as u8);
        ui.painter().image(
            tex_id,
            full_rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            tint,
        );

        // Live preview of in-progress draw/redact inside pin
        let from_img = |ix: f32, iy: f32| -> Pos2 {
            Pos2::new(
                full_rect.left() + (ix / pin.image.width.max(1) as f32) * full_rect.width(),
                full_rect.top() + (iy / pin.image.height.max(1) as f32) * full_rect.height(),
            )
        };
        if pin.stroke_pts.len() >= 2 {
            let pts: Vec<Pos2> = pin.stroke_pts.iter().map(|&(x, y)| from_img(x, y)).collect();
            ui.painter()
                .add(egui::Shape::line(pts, Stroke::new(3.0, Color32::from_rgb(239, 68, 68))));
        }
        if let (Some(a), Some(b)) = (pin.redact_start, pin.redact_curr) {
            let r = Rect::from_two_pos(from_img(a.0, a.1), from_img(b.0, b.1));
            ui.painter().rect_filled(
                r,
                2.0,
                Color32::from_rgba_unmultiplied(239, 68, 68, 48),
            );
            ui.painter().rect_stroke(
                r,
                2.0,
                Stroke::new(1.5, Color32::from_rgb(239, 68, 68)),
                StrokeKind::Inside,
            );
        }

        // Hairline border
        let border_col = if pin.tool != PinTool::Move {
            Color32::from_rgb(245, 158, 11)
        } else if hovered {
            Color32::from_rgba_unmultiplied(59, 130, 246, 200)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 45)
        };
        ui.painter().rect_stroke(
            full_rect.shrink(0.5),
            4.0,
            Stroke::new(if hovered || pin.tool != PinTool::Move { 1.5 } else { 1.0 }, border_col),
            StrokeKind::Inside,
        );

        // Floating glass micro-toolbar on hover
        if hovered {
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

            ui.scope_builder(
                egui::UiBuilder::new().max_rect(bar_rect.shrink2(Vec2::new(6.0, 3.0))),
                |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        if pin_micro_icon(
                            ui,
                            IconKind::Brush,
                            pin.tool == PinTool::Draw,
                            t(
                                "在贴图上画笔标注（再次点击切回拖动）",
                                "Draw on pin (click again to move)",
                            ),
                        ) {
                            pin.tool = if pin.tool == PinTool::Draw {
                                PinTool::Move
                            } else {
                                PinTool::Draw
                            };
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::FakeMosaic,
                            pin.tool == PinTool::Redact,
                            t(
                                "在贴图上防 AI 打码（再次点击切回拖动）",
                                "Anti-AI redact on pin (click again to move)",
                            ),
                        ) {
                            pin.tool = if pin.tool == PinTool::Redact {
                                PinTool::Move
                            } else {
                                PinTool::Redact
                            };
                        }
                        if pin_micro_icon(ui, IconKind::Copy, false, t("复制贴图", "Copy pin")) {
                            if let Ok(png) = export_clean_png(&pin.image) {
                                let _ = platform.copy_image_to_clipboard(&png);
                                pin.status_hint = Some(t("已复制", "Copied").into());
                            }
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Save,
                            false,
                            t("保存贴图到下载目录", "Save pin to folder"),
                        ) {
                            if let Ok(png) = export_clean_png(&pin.image) {
                                let _ = std::fs::create_dir_all(save_dir);
                                let fname = format!(
                                    "NullShot_Pin_{}.png",
                                    chrono::Local::now().format("%Y%m%d_%H%M%S")
                                );
                                let path = save_dir.join(fname);
                                if std::fs::write(&path, png).is_ok() {
                                    pin.status_hint = Some(t("已保存", "Saved").into());
                                }
                            }
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Ocr,
                            false,
                            t("OCR 提取文字", "Extract text (OCR)"),
                        ) {
                            if let Ok(blocks) = platform.recognize_text(&pin.image) {
                                let text: String =
                                    blocks.into_iter().map(|b| b.text).collect::<Vec<_>>().join("\n");
                                if !text.is_empty() {
                                    let _ = platform.copy_text_to_clipboard(&text);
                                    pin.status_hint = Some(t("OCR 已复制", "OCR Copied").into());
                                }
                            }
                        }
                        let op_lbl = format!("{}%", (pin.opacity * 100.0) as u32);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(36.0, 22.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                r,
                                6.0,
                                Color32::from_rgba_unmultiplied(255, 255, 255, 20),
                            );
                        }
                        ui.painter().text(
                            r.center(),
                            egui::Align2::CENTER_CENTER,
                            op_lbl,
                            FontId::monospace(10.0),
                            overlay_palette::TEXT_LIGHT_PRIMARY,
                        );
                        if resp.on_hover_text(t("切换透明度", "Cycle opacity")).clicked() {
                            pin.opacity = if pin.opacity > 0.85 {
                                0.65
                            } else if pin.opacity > 0.5 {
                                0.35
                            } else {
                                1.0
                            };
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::ClickThrough,
                            pin.click_through,
                            t(
                                "开启鼠标穿透（点右上角「解除穿透」或菜单栏可随时关闭）",
                                "Enable click-through (click corner pill or menu bar to exit)",
                            ),
                        ) {
                            pin.click_through = true;
                            pin.opacity = pin.opacity.min(0.65);
                            platform.set_pin_window_click_through(&title, true);
                            platform.enhance_overlay_windows();
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Cancel,
                            false,
                            t("关闭 (Esc / 双击)", "Close (Esc / Double-click)"),
                        ) {
                            keep_open = false;
                        }
                    });
                },
            );
        }

        if let Some(hint) = &pin.status_hint {
            let toast_rect = Rect::from_min_size(
                egui::pos2(full_rect.left() + 8.0, full_rect.bottom() - 28.0),
                Vec2::new(108.0, 22.0),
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

    // Floating clickable corner pill while click-through is ON so the user can turn it OFF in 1 click!
    if keep_open && pin.click_through {
        let pill_size = Vec2::new(112.0, 26.0);
        let pin_rect = pin
            .last_outer_rect
            .unwrap_or_else(|| Rect::from_min_size(pin.initial_pos, size));
        let pill_pos = Pos2::new(
            (pin_rect.right() - pill_size.x).max(8.0),
            if pin_rect.top() - pill_size.y - 6.0 >= 28.0 {
                pin_rect.top() - pill_size.y - 6.0
            } else {
                pin_rect.top() + 6.0
            },
        );
        let unlock_builder = ViewportBuilder::default()
            .with_title(format!("NullShot Pin Unlock #{}", pin.id))
            .with_decorations(false)
            .with_resizable(false)
            .with_always_on_top()
            .with_transparent(true)
            .with_position(pill_pos)
            .with_inner_size(pill_size)
            .with_min_inner_size(pill_size)
            .with_max_inner_size(pill_size);

        let mut unlock_clicked = false;
        let mut close_clicked = false;
        ctx.show_viewport_immediate(pin.unlock_viewport_id, unlock_builder, |ui, _class| {
            let r = ui.max_rect();
            ui.painter().rect_filled(
                r,
                CornerRadius::same(8),
                Color32::from_rgba_unmultiplied(18, 22, 30, 232),
            );
            ui.painter().rect_stroke(
                r.shrink(0.5),
                CornerRadius::same(8),
                Stroke::new(0.9, Color32::from_rgba_unmultiplied(0, 122, 255, 190)),
                StrokeKind::Inside,
            );
            ui.scope_builder(
                egui::UiBuilder::new().max_rect(r.shrink2(Vec2::new(5.0, 2.0))),
                |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let (btn_r, btn_resp) =
                            ui.allocate_exact_size(Vec2::new(76.0, 20.0), Sense::click());
                        if btn_resp.hovered() {
                            ui.painter().rect_filled(
                                btn_r,
                                CornerRadius::same(5),
                                Color32::from_rgba_unmultiplied(0, 122, 255, 180),
                            );
                        } else {
                            ui.painter().rect_filled(
                                btn_r,
                                CornerRadius::same(5),
                                Color32::from_rgba_unmultiplied(0, 122, 255, 125),
                            );
                        }
                        ui.painter().text(
                            btn_r.center(),
                            egui::Align2::CENTER_CENTER,
                            t("解除穿透", "Unlock"),
                            FontId::proportional(11.0),
                            Color32::WHITE,
                        );
                        if btn_resp.clicked() {
                            unlock_clicked = true;
                        }

                        let (cls_r, cls_resp) =
                            ui.allocate_exact_size(Vec2::new(20.0, 20.0), Sense::click());
                        if cls_resp.hovered() {
                            ui.painter().rect_filled(
                                cls_r,
                                CornerRadius::same(5),
                                Color32::from_rgba_unmultiplied(255, 255, 255, 26),
                            );
                        }
                        draw_icon(
                            ui.painter(),
                            cls_r,
                            IconKind::Cancel,
                            Color32::from_rgb(228, 234, 244),
                        );
                        if cls_resp
                            .on_hover_text(t("关闭贴图", "Close pin"))
                            .clicked()
                        {
                            close_clicked = true;
                        }
                    });
                },
            );
        });

        if !pin.unlock_pill_open {
            pin.unlock_pill_open = true;
            platform.enhance_overlay_windows();
        }

        if unlock_clicked {
            pin.click_through = false;
            pin.opacity = 1.0;
            pin.unlock_pill_open = false;
            platform.set_pin_window_click_through(&title, false);
            ctx.send_viewport_cmd_to(pin.unlock_viewport_id, ViewportCommand::Visible(false));
        } else if close_clicked {
            keep_open = false;
            pin.unlock_pill_open = false;
            ctx.send_viewport_cmd_to(pin.unlock_viewport_id, ViewportCommand::Visible(false));
        }
    } else if pin.unlock_pill_open {
        pin.unlock_pill_open = false;
        ctx.send_viewport_cmd_to(pin.unlock_viewport_id, ViewportCommand::Visible(false));
    }

    if !keep_open {
        pin.texture = None;
    }
    keep_open
}

fn pin_micro_icon(ui: &mut egui::Ui, kind: IconKind, active: bool, tip: &str) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            r,
            6.0,
            Color32::from_rgba_unmultiplied(0, 122, 255, 190),
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(
            r,
            6.0,
            Color32::from_rgba_unmultiplied(255, 255, 255, 22),
        );
    }
    draw_icon(
        ui.painter(),
        r,
        kind,
        if active {
            Color32::WHITE
        } else {
            Color32::from_rgb(228, 234, 244)
        },
    );
    resp.on_hover_text(tip).clicked()
}
