use egui::{Color32, Pos2, Rect, Stroke, Vec2};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IconKind {
    DragGrip,
    Rect,
    Ellipse,
    Line,
    Arrow,
    Brush,
    Text,
    StepTag,
    FakeMosaic,
    SmartErase,
    SolidHatch,
    AutoShield,
    Pin,
    Ocr,
    QrCode,
    ScrollCapture,
    Record,
    Undo,
    Redo,
    Save,
    Cancel,
    Confirm,
}

/// Draws crisp minimalist thin-line vector icons matching a clean native macOS pill toolbar.
pub fn draw_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let c = rect.center();
    let r = rect.size().min_elem() * 0.38;
    let stroke = Stroke::new(1.5, color);

    match kind {
        IconKind::DragGrip => {
            let dot_r = 1.2;
            for &dx in &[-2.5, 2.5] {
                for &dy in &[-5.0, 0.0, 5.0] {
                    painter.circle_filled(c + Vec2::new(dx, dy), dot_r, color);
                }
            }
        }
        IconKind::Rect => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::splat(r * 1.85)),
                2.0,
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        IconKind::Ellipse => {
            painter.circle_stroke(c, r * 0.95, stroke);
        }
        IconKind::Line => {
            painter.line_segment([c + Vec2::new(-r, r), c + Vec2::new(r, -r)], stroke);
        }
        IconKind::Arrow => {
            let p0 = c + Vec2::new(-r, r);
            let p1 = c + Vec2::new(r, -r);
            painter.line_segment([p0, p1], stroke);
            painter.line_segment([p1, p1 + Vec2::new(-r * 0.75, 0.0)], stroke);
            painter.line_segment([p1, p1 + Vec2::new(0.0, r * 0.75)], stroke);
        }
        IconKind::Brush => {
            // Diagonal pen + wave
            painter.line_segment(
                [c + Vec2::new(-r * 0.5, r * 0.2), c + Vec2::new(r * 0.65, -r * 0.95)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-r * 0.8, r * 0.85), c + Vec2::new(-r * 0.2, r * 0.55)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(-r * 0.2, r * 0.55), c + Vec2::new(r * 0.3, r * 0.9)],
                stroke,
            );
            painter.line_segment(
                [c + Vec2::new(r * 0.3, r * 0.9), c + Vec2::new(r * 0.85, r * 0.6)],
                stroke,
            );
        }
        IconKind::Text => {
            painter.line_segment([c + Vec2::new(-r * 0.8, -r * 0.85), c + Vec2::new(r * 0.8, -r * 0.85)], stroke);
            painter.line_segment([c + Vec2::new(0.0, -r * 0.85), c + Vec2::new(0.0, r * 0.9)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.35, r * 0.9), c + Vec2::new(r * 0.35, r * 0.9)], stroke);
        }
        IconKind::StepTag => {
            painter.circle_stroke(c, r * 0.95, stroke);
            painter.text(
                c,
                egui::Align2::CENTER_CENTER,
                "1",
                egui::FontId::proportional(r * 1.35),
                color,
            );
        }
        IconKind::FakeMosaic => {
            let box_r = Rect::from_center_size(c, Vec2::splat(r * 1.9));
            painter.rect_stroke(box_r, 2.0, stroke, egui::StrokeKind::Middle);
            let cell = r * 0.48;
            for gx in 0..3 {
                for gy in 0..3 {
                    if (gx + gy) % 2 == 0 {
                        let p = box_r.min + Vec2::new(2.0 + gx as f32 * cell, 2.0 + gy as f32 * cell);
                        painter.rect_filled(Rect::from_min_size(p, Vec2::splat(cell - 0.5)), 0.5, color);
                    }
                }
            }
        }
        IconKind::SmartErase => {
            let box_r = Rect::from_center_size(c, Vec2::splat(r * 1.9));
            painter.rect_stroke(box_r, 2.0, stroke, egui::StrokeKind::Middle);
            painter.circle_stroke(c, r * 0.48, stroke);
            painter.line_segment([c + Vec2::new(-r * 0.3, r * 0.3), c + Vec2::new(r * 0.3, -r * 0.3)], stroke);
        }
        IconKind::SolidHatch => {
            for offset in [-r * 0.55, 0.0, r * 0.55] {
                painter.line_segment(
                    [c + Vec2::new(offset - r * 0.4, r * 0.8), c + Vec2::new(offset + r * 0.4, -r * 0.8)],
                    stroke,
                );
            }
        }
        IconKind::AutoShield => {
            let pts = vec![
                c + Vec2::new(0.0, -r),
                c + Vec2::new(r * 0.85, -r * 0.55),
                c + Vec2::new(r * 0.7, r * 0.45),
                c + Vec2::new(0.0, r),
                c + Vec2::new(-r * 0.7, r * 0.45),
                c + Vec2::new(-r * 0.85, -r * 0.55),
                c + Vec2::new(0.0, -r),
            ];
            painter.add(egui::Shape::line(pts, stroke));
            painter.line_segment([c + Vec2::new(-r * 0.3, 0.0), c + Vec2::new(r * 0.3, 0.0)], stroke);
            painter.line_segment([c + Vec2::new(0.0, -r * 0.3), c + Vec2::new(0.0, r * 0.3)], stroke);
        }
        IconKind::Pin => {
            painter.line_segment([c + Vec2::new(-r * 0.6, -r * 0.85), c + Vec2::new(r * 0.6, -r * 0.85)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.45, -r * 0.85), c + Vec2::new(-r * 0.65, r * 0.1)], stroke);
            painter.line_segment([c + Vec2::new(r * 0.45, -r * 0.85), c + Vec2::new(r * 0.65, r * 0.1)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.75, r * 0.1), c + Vec2::new(r * 0.75, r * 0.1)], stroke);
            painter.line_segment([c + Vec2::new(0.0, r * 0.1), c + Vec2::new(0.0, r)], stroke);
        }
        IconKind::Ocr => {
            let b = r * 0.9;
            let k = r * 0.4;
            // Corner brackets
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let corner = c + Vec2::new(sx * b, sy * b);
                painter.line_segment([corner, corner + Vec2::new(-sx * k, 0.0)], stroke);
                painter.line_segment([corner, corner + Vec2::new(0.0, -sy * k)], stroke);
            }
            // Text lines
            painter.line_segment([c + Vec2::new(-r * 0.45, -r * 0.25), c + Vec2::new(r * 0.45, -r * 0.25)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.45, r * 0.25), c + Vec2::new(r * 0.25, r * 0.25)], stroke);
        }
        IconKind::QrCode => {
            let s = r * 0.72;
            painter.rect_stroke(Rect::from_min_size(c + Vec2::new(-r, -r), Vec2::splat(s)), 1.0, stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(Rect::from_min_size(c + Vec2::new(r - s, -r), Vec2::splat(s)), 1.0, stroke, egui::StrokeKind::Middle);
            painter.rect_stroke(Rect::from_min_size(c + Vec2::new(-r, r - s), Vec2::splat(s)), 1.0, stroke, egui::StrokeKind::Middle);
            painter.rect_filled(Rect::from_min_size(c + Vec2::new(r * 0.25, r * 0.25), Vec2::splat(r * 0.35)), 0.5, color);
            painter.rect_filled(Rect::from_min_size(c + Vec2::new(r * 0.65, r * 0.65), Vec2::splat(r * 0.35)), 0.5, color);
        }
        IconKind::ScrollCapture => {
            painter.rect_stroke(
                Rect::from_center_size(c, Vec2::new(r * 1.45, r * 2.0)),
                2.0,
                stroke,
                egui::StrokeKind::Middle,
            );
            painter.line_segment([c + Vec2::new(0.0, -r * 0.5), c + Vec2::new(0.0, r * 0.55)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.35, r * 0.2), c + Vec2::new(0.0, r * 0.55)], stroke);
            painter.line_segment([c + Vec2::new(r * 0.35, r * 0.2), c + Vec2::new(0.0, r * 0.55)], stroke);
        }
        IconKind::Record => {
            painter.circle_stroke(c, r * 0.95, stroke);
            painter.circle_filled(c, r * 0.45, Color32::from_rgb(239, 68, 68));
        }
        IconKind::Undo => {
            let p0 = c + Vec2::new(-r * 0.8, -r * 0.15);
            painter.line_segment([p0, p0 + Vec2::new(r * 0.45, -r * 0.45)], stroke);
            painter.line_segment([p0, p0 + Vec2::new(r * 0.45, r * 0.45)], stroke);
            painter.line_segment([p0, c + Vec2::new(r * 0.55, -r * 0.15)], stroke);
            painter.line_segment([c + Vec2::new(r * 0.55, -r * 0.15), c + Vec2::new(r * 0.75, r * 0.35)], stroke);
            painter.line_segment([c + Vec2::new(r * 0.75, r * 0.35), c + Vec2::new(r * 0.2, r * 0.75)], stroke);
        }
        IconKind::Redo => {
            let p0 = c + Vec2::new(r * 0.8, -r * 0.15);
            painter.line_segment([p0, p0 + Vec2::new(-r * 0.45, -r * 0.45)], stroke);
            painter.line_segment([p0, p0 + Vec2::new(-r * 0.45, r * 0.45)], stroke);
            painter.line_segment([p0, c + Vec2::new(-r * 0.55, -r * 0.15)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.55, -r * 0.15), c + Vec2::new(-r * 0.75, r * 0.35)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.75, r * 0.35), c + Vec2::new(-r * 0.2, r * 0.75)], stroke);
        }
        IconKind::Save => {
            painter.line_segment([c + Vec2::new(0.0, -r * 0.85), c + Vec2::new(0.0, r * 0.4)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.45, 0.0), c + Vec2::new(0.0, r * 0.45)], stroke);
            painter.line_segment([c + Vec2::new(r * 0.45, 0.0), c + Vec2::new(0.0, r * 0.45)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.8, r * 0.85), c + Vec2::new(r * 0.8, r * 0.85)], stroke);
            painter.line_segment([c + Vec2::new(-r * 0.8, r * 0.45), c + Vec2::new(-r * 0.8, r * 0.85)], stroke);
            painter.line_segment([c + Vec2::new(r * 0.8, r * 0.45), c + Vec2::new(r * 0.8, r * 0.85)], stroke);
        }
        IconKind::Cancel => {
            let s = Stroke::new(1.8, Color32::from_rgb(225, 65, 65));
            painter.line_segment([c + Vec2::new(-r * 0.75, -r * 0.75), c + Vec2::new(r * 0.75, r * 0.75)], s);
            painter.line_segment([c + Vec2::new(r * 0.75, -r * 0.75), c + Vec2::new(-r * 0.75, r * 0.75)], s);
        }
        IconKind::Confirm => {
            let s = Stroke::new(1.9, Color32::from_rgb(34, 177, 94));
            let p0 = Pos2::new(c.x - r * 0.8, c.y + r * 0.05);
            let p1 = Pos2::new(c.x - r * 0.15, c.y + r * 0.7);
            let p2 = Pos2::new(c.x + r * 0.9, c.y - r * 0.65);
            painter.line_segment([p0, p1], s);
            painter.line_segment([p1, p2], s);
        }
    }
}

/// Interactive minimalist toolbar button with tooltip & active highlight pill.
pub fn tool_icon_button(
    ui: &mut egui::Ui,
    kind: IconKind,
    active: bool,
    enabled: bool,
    tooltip: &str,
) -> egui::Response {
    let size = Vec2::new(30.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if active {
            Color32::from_rgba_unmultiplied(59, 130, 246, 28)
        } else if resp.hovered() && enabled {
            Color32::from_rgba_unmultiplied(15, 23, 42, 14)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 8.0, bg);
        if active {
            ui.painter().rect_stroke(
                rect,
                8.0,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 130, 246, 115)),
                egui::StrokeKind::Inside,
            );
        }
        let icon_color = if !enabled {
            Color32::from_rgb(186, 192, 202)
        } else if active {
            Color32::from_rgb(37, 99, 235)
        } else {
            Color32::from_rgb(46, 52, 64)
        };
        draw_icon(ui.painter(), rect, kind, icon_color);
    }
    resp.on_hover_text(tooltip)
}
