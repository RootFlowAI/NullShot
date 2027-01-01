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
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PinTool {
    Move,
    Draw,
    Redact,
}

pub struct PinWindow {
    pub id: u64,
    pub viewport_id: ViewportId,
    pub image: RgbaImage,
    pub texture: Option<TextureHandle>,
    pub zoom: f32,
    pub opacity: f32,
    pub pre_click_through_opacity: f32,
    pub initial_pos: Pos2,
    pub status_hint: Option<String>,
    status_hint_at: Option<Instant>,
    pub click_through: bool,
    pub last_registered_bar_rect: Option<Rect>,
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
            image,
            texture: None,
            zoom: 1.0,
            opacity: 1.0,
            pre_click_through_opacity: 1.0,
            initial_pos,
            status_hint: None,
            status_hint_at: None,
            click_through: false,
            last_registered_bar_rect: None,
            tool: PinTool::Move,
            stroke_pts: Vec::new(),
            redact_start: None,
            redact_curr: None,
            undo_snapshots: Vec::new(),
        }
    }

    fn set_hint(&mut self, msg: impl Into<String>) {
        self.status_hint = Some(msg.into());
        self.status_hint_at = Some(Instant::now());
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
        if pin
            .status_hint_at
            .is_some_and(|t0| t0.elapsed() >= Duration::from_millis(1800))
        {
            pin.status_hint = None;
            pin.status_hint_at = None;
        }
        if vp_ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) {
            keep_open = false;
            return;
        }
        // Cmd+Z inside pin window undoes last quick draw/redaction
        if !pin.click_through && vp_ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Z)) {
            if let Some(prev) = pin.undo_snapshots.pop() {
                pin.image = prev;
                pin.texture = None;
                pin.set_hint(t("已撤销", "Undone"));
            }
        }

        let scroll_y = vp_ctx.input(|i| i.smooth_scroll_delta.y);
        if !pin.click_through && scroll_y != 0.0 && pin.tool == PinTool::Move {
            let factor = 1.08_f32.powf(scroll_y / 50.0);
            pin.zoom = (pin.zoom * factor).clamp(0.25, 3.0);
            vp_ctx.send_viewport_cmd(ViewportCommand::InnerSize(pin.logical_size()));
        }

        let full_rect = ui.max_rect();
        let bar_w = 248.0;
        let bar_rect = Rect::from_min_size(
            egui::pos2(
                (full_rect.right() - bar_w - 8.0).max(full_rect.left() + 6.0),
                full_rect.top() + 8.0,
            ),
            Vec2::new(bar_w, 30.0),
        );
        let hit_bar = bar_rect.intersect(full_rect);

        // Keep OS click-through hit-testing strictly synchronized with the original toolbar rect:
        // image area stays 100% click-through while the original top-right toolbar becomes
        // genuinely clickable whenever the cursor moves onto it (no second popup window!).
        if pin.click_through {
            if pin.last_registered_bar_rect != Some(hit_bar) {
                platform.set_pin_window_click_through_bar(
                    &title,
                    true,
                    hit_bar.left(),
                    hit_bar.top(),
                    hit_bar.width(),
                    hit_bar.height(),
                );
                pin.last_registered_bar_rect = Some(hit_bar);
            }
            vp_ctx.request_repaint_after(Duration::from_millis(60));
        }

        let os_pointer_state = if pin.click_through {
            platform.pin_window_pointer_state(&title)
        } else {
            0
        };
        let hovered = if pin.click_through {
            os_pointer_state >= 1
        } else {
            ui.rect_contains_pointer(full_rect)
        };
        let pointer_in_bar = if pin.click_through {
            os_pointer_state == 2
        } else {
            hovered
                && vp_ctx
                    .input(|i| i.pointer.hover_pos())
                    .is_some_and(|p| bar_rect.contains(p))
        };
        let allow_bar_hover = !pin.click_through || pointer_in_bar;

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

        let press_origin = vp_ctx.input(|i| i.pointer.press_origin());
        if !pin.click_through && (!pointer_in_bar || sense_resp.drag_stopped()) {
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
                        if let Some(p) = press_origin {
                            pin.stroke_pts.push(to_img(p));
                        }
                    }
                    if sense_resp.dragged() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.stroke_pts.push(to_img(p));
                        }
                    } else if sense_resp.drag_stopped() && !pin.stroke_pts.is_empty() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.stroke_pts.push(to_img(p));
                        }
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
                            pin.redact_start = Some(press_origin.map(to_img).unwrap_or(pt));
                            pin.redact_curr = Some(pt);
                        }
                    } else if sense_resp.dragged() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.redact_curr = Some(to_img(p));
                        }
                    } else if sense_resp.drag_stopped() {
                        if let Some(p) = sense_resp.interact_pointer_pos() {
                            pin.redact_curr = Some(to_img(p));
                        }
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
                            pin.set_hint(t("已防 AI 打码", "Redacted"));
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
        let border_col = if pin.click_through {
            Color32::from_rgba_unmultiplied(0, 122, 255, if hovered { 210 } else { 115 })
        } else if pin.tool != PinTool::Move {
            Color32::from_rgb(245, 158, 11)
        } else if hovered {
            Color32::from_rgba_unmultiplied(59, 130, 246, 200)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 45)
        };
        ui.painter().rect_stroke(
            full_rect.shrink(0.5),
            4.0,
            Stroke::new(
                if hovered || pin.tool != PinTool::Move || pin.click_through {
                    1.5
                } else {
                    1.0
                },
                border_col,
            ),
            StrokeKind::Inside,
        );

        // Floating glass micro-toolbar on hover (unified for both normal & click-through modes!)
        if hovered {
            ui.painter().rect_filled(
                bar_rect,
                CornerRadius::same(9),
                Color32::from_rgba_unmultiplied(16, 20, 28, if allow_bar_hover { 232 } else { 208 }),
            );
            ui.painter().rect_stroke(
                bar_rect,
                CornerRadius::same(9),
                Stroke::new(
                    1.0,
                    if pin.click_through {
                        Color32::from_rgba_unmultiplied(0, 122, 255, 165)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 28)
                    },
                ),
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
                            allow_bar_hover,
                            t(
                                "在贴图上画笔标注（再次点击切回拖动）",
                                "Draw on pin (click again to move)",
                            ),
                        ) {
                            if pin.click_through {
                                pin.click_through = false;
                                pin.opacity = pin.pre_click_through_opacity.max(0.35);
                                pin.last_registered_bar_rect = None;
                                platform.set_pin_window_click_through_bar(&title, false, 0.0, 0.0, 0.0, 0.0);
                            }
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
                            allow_bar_hover,
                            t(
                                "在贴图上防 AI 打码（再次点击切回拖动）",
                                "Anti-AI redact on pin (click again to move)",
                            ),
                        ) {
                            if pin.click_through {
                                pin.click_through = false;
                                pin.opacity = pin.pre_click_through_opacity.max(0.35);
                                pin.last_registered_bar_rect = None;
                                platform.set_pin_window_click_through_bar(&title, false, 0.0, 0.0, 0.0, 0.0);
                            }
                            pin.tool = if pin.tool == PinTool::Redact {
                                PinTool::Move
                            } else {
                                PinTool::Redact
                            };
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Copy,
                            false,
                            allow_bar_hover,
                            t("复制贴图", "Copy pin"),
                        ) {
                            if let Ok(png) = export_clean_png(&pin.image) {
                                let _ = platform.copy_image_to_clipboard(&png);
                                pin.set_hint(t("已复制", "Copied"));
                            }
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Save,
                            false,
                            allow_bar_hover,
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
                                    pin.set_hint(t("已保存", "Saved"));
                                }
                            }
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Ocr,
                            false,
                            allow_bar_hover,
                            t("OCR 提取文字", "Extract text (OCR)"),
                        ) {
                            if let Ok(blocks) = platform.recognize_text(&pin.image) {
                                let text: String =
                                    blocks.into_iter().map(|b| b.text).collect::<Vec<_>>().join("\n");
                                if !text.is_empty() {
                                    let _ = platform.copy_text_to_clipboard(&text);
                                    pin.set_hint(t("OCR 已复制", "OCR Copied"));
                                }
                            }
                        }
                        let op_lbl = format!("{}%", (pin.opacity * 100.0) as u32);
                        let (r, resp) = ui.allocate_exact_size(Vec2::new(36.0, 22.0), Sense::click());
                        if allow_bar_hover && resp.hovered() {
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
                        let resp = if allow_bar_hover {
                            resp.on_hover_text(t("切换透明度", "Cycle opacity"))
                        } else {
                            resp
                        };
                        if allow_bar_hover && resp.clicked() {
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
                            allow_bar_hover,
                            if pin.click_through {
                                t("关闭鼠标穿透（恢复拖拽与编辑）", "Disable click-through")
                            } else {
                                t(
                                    "开启鼠标穿透（仅图片穿透，移回此操作栏可随时关闭）",
                                    "Enable click-through (hover this bar again to disable)",
                                )
                            },
                        ) {
                            if pin.click_through {
                                pin.click_through = false;
                                pin.opacity = pin.pre_click_through_opacity.max(0.35);
                                pin.last_registered_bar_rect = None;
                                platform.set_pin_window_click_through_bar(&title, false, 0.0, 0.0, 0.0, 0.0);
                                pin.set_hint(t("已关闭穿透", "Interactive"));
                            } else {
                                pin.click_through = true;
                                pin.tool = PinTool::Move;
                                pin.pre_click_through_opacity = pin.opacity;
                                pin.opacity = pin.opacity.min(0.65);
                                pin.last_registered_bar_rect = Some(hit_bar);
                                platform.set_pin_window_click_through_bar(
                                    &title,
                                    true,
                                    hit_bar.left(),
                                    hit_bar.top(),
                                    hit_bar.width(),
                                    hit_bar.height(),
                                );
                                pin.set_hint(t("已开启穿透", "Click-Through"));
                            }
                        }
                        if pin_micro_icon(
                            ui,
                            IconKind::Cancel,
                            false,
                            allow_bar_hover,
                            t("关闭 (Esc / 双击)", "Close (Esc / Double-click)"),
                        ) {
                            keep_open = false;
                        }
                    });
                },
            );
        }

        if let Some(hint) = &pin.status_hint {
            vp_ctx.request_repaint_after(Duration::from_millis(300));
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

    if !keep_open {
        if pin.click_through {
            pin.click_through = false;
            pin.last_registered_bar_rect = None;
            platform.set_pin_window_click_through_bar(&title, false, 0.0, 0.0, 0.0, 0.0);
        }
        pin.texture = None;
    }
    keep_open
}

fn pin_micro_icon(
    ui: &mut egui::Ui,
    kind: IconKind,
    active: bool,
    allow_hover: bool,
    tip: &str,
) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            r,
            6.0,
            Color32::from_rgba_unmultiplied(0, 122, 255, 190),
        );
    } else if allow_hover && resp.hovered() {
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
    let resp = if allow_hover {
        resp.on_hover_text(tip)
    } else {
        resp
    };
    allow_hover && resp.clicked()
}
