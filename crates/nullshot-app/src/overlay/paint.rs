use super::*;

pub(super) fn sub_pill_chip(ui: &mut egui::Ui, label: &str, active: bool, p: &Palette) -> bool {
    let fg = if active { p.accent } else { p.pill_icon };
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(11.5), fg);
    let (rect, resp) = ui.allocate_exact_size(galley.size() + Vec2::new(14.0, 8.0), Sense::click());
    if active {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            Color32::from_rgba_unmultiplied(0, 122, 255, 26),
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 90)),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), p.pill_hover);
    }
    ui.painter().galley(rect.center() - galley.size() * 0.5, galley, fg);
    resp.clicked()
}

pub(super) fn record_bar_icon_button(
    ui: &mut egui::Ui,
    icon: IconKind,
    active: bool,
    enabled: bool,
    has_dropdown: bool,
    menu_open: bool,
    p: &Palette,
    tooltip: &str,
) -> egui::Response {
    let w = if has_dropdown { 40.0 } else { 30.0 };
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(w, 29.0),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    if enabled {
        if active || menu_open {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(7),
                Color32::from_rgba_unmultiplied(0, 122, 255, 24),
            );
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(7),
                Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 80)),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(7), p.pill_hover);
        }
    }
    let icon_col = if !enabled {
        p.pill_icon_disabled
    } else if active {
        p.accent
    } else {
        p.pill_icon
    };
    let icon_center_x = if has_dropdown {
        rect.left() + 14.0
    } else {
        rect.center().x
    };
    let icon_rect = Rect::from_center_size(Pos2::new(icon_center_x, rect.center().y), Vec2::splat(18.0));
    draw_icon(ui.painter(), icon_rect, icon, icon_col);

    if has_dropdown {
        let cx = rect.right() - 8.5;
        let cy = rect.center().y + 0.5;
        let cs = Stroke::new(1.2, if enabled { p.text_muted } else { p.pill_icon_disabled });
        ui.painter().line_segment([Pos2::new(cx - 2.6, cy - 1.4), Pos2::new(cx, cy + 1.4)], cs);
        ui.painter().line_segment([Pos2::new(cx, cy + 1.4), Pos2::new(cx + 2.6, cy - 1.4)], cs);
    }
    resp.on_hover_text(tooltip)
}

pub(super) fn toolbar_divider(ui: &mut egui::Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(8.0, 22.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(r.center().x, r.top() + 3.0), Pos2::new(r.center().x, r.bottom() - 3.0)],
        Stroke::new(1.0, p.pill_divider),
    );
}

pub(super) fn paint_vector_annotation(
    painter: &egui::Painter,
    ann: &Annotation,
    state: &CaptureOverlayState,
    img_rect: Rect,
) {
    let Some(session) = &state.session else {
        return;
    };
    let scale_x = img_rect.width() / session.base_image.width.max(1) as f32;
    match ann {
        Annotation::Rect { rect, color, stroke_width, filled } => {
            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, img_rect);
            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, img_rect);
            let r = Rect::from_two_pos(p0, p1);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if *filled {
                painter.rect_filled(r, 0.0, c);
            } else {
                painter.rect_stroke(r, 0.0, Stroke::new((stroke_width * scale_x).max(1.2), c), StrokeKind::Middle);
            }
        }
        Annotation::Ellipse { rect, color, stroke_width, filled } => {
            let p0 = state.img_to_ui(rect.x as f32, rect.y as f32, img_rect);
            let p1 = state.img_to_ui(rect.right() as f32, rect.bottom() as f32, img_rect);
            let r = Rect::from_two_pos(p0, p1);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if *filled {
                painter.add(egui::Shape::ellipse_filled(r.center(), r.size() * 0.5, c));
            } else {
                painter.add(egui::Shape::ellipse_stroke(
                    r.center(),
                    r.size() * 0.5,
                    Stroke::new((stroke_width * scale_x).max(1.2), c),
                ));
            }
        }
        Annotation::Line { start, end, color, stroke_width } => {
            let p0 = state.img_to_ui(start.0, start.1, img_rect);
            let p1 = state.img_to_ui(end.0, end.1, img_rect);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            painter.line_segment([p0, p1], Stroke::new((stroke_width * scale_x).max(1.2), c));
        }
        Annotation::Arrow { start, end, color, stroke_width } => {
            let p0 = state.img_to_ui(start.0, start.1, img_rect);
            let p1 = state.img_to_ui(end.0, end.1, img_rect);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            let sw = (stroke_width * scale_x).max(1.5);
            paint_polished_arrow(painter, p0, p1, c, sw);
        }
        Annotation::Freehand { points, color, stroke_width } => {
            let pts: Vec<Pos2> = points
                .iter()
                .map(|(x, y)| state.img_to_ui(*x, *y, img_rect))
                .collect();
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new((stroke_width * scale_x).max(1.2), c)));
            }
        }
        Annotation::Highlighter { points, color, stroke_width } => {
            let pts: Vec<Pos2> = points
                .iter()
                .map(|(x, y)| state.img_to_ui(*x, *y, img_rect))
                .collect();
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3].min(115));
            if pts.len() >= 2 {
                painter.add(egui::Shape::line(pts, Stroke::new((stroke_width * scale_x).max(10.0), c)));
            }
        }
        Annotation::Text { x, y, content, color, font_size } => {
            let p = state.img_to_ui(*x, *y, img_rect);
            let c = Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3]);
            painter.text(
                p,
                egui::Align2::LEFT_TOP,
                content,
                FontId::proportional((font_size * scale_x).max(10.0)),
                c,
            );
        }
        Annotation::StepTag { cx, cy, number, bg_color, text_color, radius } => {
            let center = state.img_to_ui(*cx, *cy, img_rect);
            let r = (radius * scale_x).max(8.0);
            let bg = Color32::from_rgb(bg_color[0], bg_color[1], bg_color[2]);
            let fg = Color32::from_rgb(text_color[0], text_color[1], text_color[2]);
            let label = number.to_string();
            let font_sz = if label.len() >= 2 { r * 1.05 } else { r * 1.24 };
            // Subtle drop shadow + crisp white ring + solid badge + centered number
            painter.circle_filled(center + Vec2::new(0.0, (r * 0.14).max(1.2)), r + 1.4, Color32::from_rgba_unmultiplied(0, 0, 0, 72));
            painter.circle_filled(center, r + 1.4, Color32::from_rgba_unmultiplied(255, 255, 255, 245));
            painter.circle_filled(center, r, bg);
            painter.text(
                center,
                egui::Align2::CENTER_CENTER,
                label,
                FontId::proportional(font_sz),
                fg,
            );
        }
        Annotation::Redaction(_) | Annotation::WatermarkRegion(_) | Annotation::Spotlight { .. } => {}
    }
}

pub(super) fn paint_polished_arrow(
    painter: &egui::Painter,
    p0: Pos2,
    p1: Pos2,
    color: Color32,
    sw: f32,
) {
    let dir = p1 - p0;
    let len = dir.length();
    if len < 3.0 {
        return;
    }
    let u = dir / len;
    let perp = Vec2::new(-u.y, u.x);
    let head = (sw * 4.4).clamp(11.0, 26.0).min(len * 0.58);
    let head_w = head * 0.48;
    let neck = p1 - u * (head * 0.78);
    let base = p1 - u * head;
    let wing1 = base + perp * head_w;
    let wing2 = base - perp * head_w;
    let r0 = (sw * 0.28).max(0.8);
    let r1 = (sw * 0.62).max(1.6);

    let sh = Vec2::new(0.0, (sw * 0.35).clamp(1.0, 2.5));
    let shadow = Color32::from_rgba_unmultiplied(0, 0, 0, 68);
    let shaft_sh = vec![
        p0 + perp * (r0 + 0.6) + sh,
        neck + perp * (r1 + 0.6) + sh,
        neck - perp * (r1 + 0.6) + sh,
        p0 - perp * (r0 + 0.6) + sh,
    ];
    painter.add(egui::Shape::convex_polygon(shaft_sh, shadow, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(vec![p1 + sh, wing1 + sh, neck + sh], shadow, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(vec![p1 + sh, neck + sh, wing2 + sh], shadow, Stroke::NONE));

    let shaft = vec![
        p0 + perp * r0,
        neck + perp * r1,
        neck - perp * r1,
        p0 - perp * r0,
    ];
    painter.add(egui::Shape::convex_polygon(shaft, color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(vec![p1, wing1, neck], color, Stroke::NONE));
    painter.add(egui::Shape::convex_polygon(vec![p1, neck, wing2], color, Stroke::NONE));
}

pub(super) fn sample_loupe_pixel(
    state: &CaptureOverlayState,
    pos: Pos2,
    win_origin: Pos2,
    img_rect: Option<Rect>,
) -> Option<[u8; 4]> {
    if let (Some(sess), Some(ir)) = (&state.session, img_rect) {
        if !ir.contains(pos) {
            return None;
        }
        let (ix, iy) = state.ui_to_img(pos, ir);
        let px = (ix.floor() as i32).clamp(0, sess.base_image.width as i32 - 1) as u32;
        let py = (iy.floor() as i32).clamp(0, sess.base_image.height as i32 - 1) as u32;
        return Some(sess.base_image.get_pixel(px, py));
    }
    let snap = state.frozen_backdrop.as_ref().or(state.loupe_snapshot.as_ref())?;
    let disp_x = (win_origin.x - state.display.logical_x) + pos.x;
    let disp_y = (win_origin.y - state.display.logical_y) + pos.y;
    let sx = if state.display.logical_width > 0.0 {
        snap.width as f32 / state.display.logical_width
    } else {
        snap.scale().max(state.display.scale_factor).max(1.0)
    };
    let sy = if state.display.logical_height > 0.0 {
        snap.height as f32 / state.display.logical_height
    } else {
        snap.scale().max(state.display.scale_factor).max(1.0)
    };
    let px = ((disp_x * sx).floor() as i32).clamp(0, snap.width as i32 - 1) as u32;
    let py = ((disp_y * sy).floor() as i32).clamp(0, snap.height as i32 - 1) as u32;
    Some(snap.get_pixel(px, py))
}

pub(super) fn draw_pixel_loupe(
    painter: &egui::Painter,
    state: &CaptureOverlayState,
    pos: Pos2,
    win_origin: Pos2,
    viewport_rect: Rect,
) {
    let Some(snap) = state.frozen_backdrop.as_ref().or(state.loupe_snapshot.as_ref()) else {
        return;
    };
    let disp_x = (win_origin.x - state.display.logical_x) + pos.x;
    let disp_y = (win_origin.y - state.display.logical_y) + pos.y;
    let sx = if state.display.logical_width > 0.0 {
        snap.width as f32 / state.display.logical_width
    } else {
        snap.scale().max(state.display.scale_factor).max(1.0)
    };
    let sy = if state.display.logical_height > 0.0 {
        snap.height as f32 / state.display.logical_height
    } else {
        snap.scale().max(state.display.scale_factor).max(1.0)
    };
    let cx = ((disp_x * sx).floor() as i32).clamp(0, snap.width as i32 - 1);
    let cy = ((disp_y * sy).floor() as i32).clamp(0, snap.height as i32 - 1);

    let grid = 11i32;
    let half = grid / 2;
    let cell = 11.0f32;
    let grid_px = grid as f32 * cell;
    let box_w = grid_px + 12.0;
    let box_h = grid_px + 54.0;

    // Smart placement near cursor (auto-flips near right/bottom screen edges)
    let mut bx = pos.x + 22.0;
    let mut by = pos.y + 22.0;
    if bx + box_w + 10.0 > viewport_rect.right() {
        bx = pos.x - box_w - 22.0;
    }
    if by + box_h + 10.0 > viewport_rect.bottom() {
        by = pos.y - box_h - 22.0;
    }
    let card = Rect::from_min_size(Pos2::new(bx.max(8.0), by.max(8.0)), Vec2::new(box_w, box_h));

    painter.rect_filled(
        card,
        CornerRadius::same(10),
        Color32::from_rgba_unmultiplied(16, 18, 24, 236),
    );
    painter.rect_stroke(
        card,
        CornerRadius::same(10),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 38)),
        StrokeKind::Inside,
    );

    let grid_origin = Pos2::new(card.left() + 6.0, card.top() + 6.0);
    for dy in -half..=half {
        for dx in -half..=half {
            let sx = (cx + dx).clamp(0, snap.width as i32 - 1) as u32;
            let sy = (cy + dy).clamp(0, snap.height as i32 - 1) as u32;
            let rgba = snap.get_pixel(sx, sy);
            let r = Rect::from_min_size(
                Pos2::new(
                    grid_origin.x + (dx + half) as f32 * cell,
                    grid_origin.y + (dy + half) as f32 * cell,
                ),
                Vec2::splat(cell),
            );
            painter.rect_filled(r, 0.0, Color32::from_rgb(rgba[0], rgba[1], rgba[2]));
        }
    }

    // Center pixel crosshair box
    let center_r = Rect::from_min_size(
        Pos2::new(
            grid_origin.x + half as f32 * cell,
            grid_origin.y + half as f32 * cell,
        ),
        Vec2::splat(cell),
    );
    painter.rect_stroke(center_r, 0.0, Stroke::new(1.5, overlay_palette::APPLE_BLUE), StrokeKind::Outside);
    painter.rect_stroke(center_r.shrink(0.8), 0.0, Stroke::new(1.0, Color32::WHITE), StrokeKind::Inside);

    let grid_rect = Rect::from_min_size(grid_origin, Vec2::splat(grid_px));
    painter.rect_stroke(
        grid_rect,
        CornerRadius::same(3),
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 45)),
        StrokeKind::Inside,
    );

    let center_rgba = snap.get_pixel(cx as u32, cy as u32);
    let info_y = grid_rect.bottom() + 6.0;
    let swatch_r = Rect::from_min_size(Pos2::new(card.left() + 8.0, info_y + 1.0), Vec2::splat(13.0));
    painter.rect_filled(
        swatch_r,
        CornerRadius::same(3),
        Color32::from_rgb(center_rgba[0], center_rgba[1], center_rgba[2]),
    );
    painter.rect_stroke(
        swatch_r,
        CornerRadius::same(3),
        Stroke::new(0.8, Color32::from_rgba_unmultiplied(255, 255, 255, 90)),
        StrokeKind::Inside,
    );

    let color_str = if state.loupe_rgb_mode {
        format!("{},{},{}", center_rgba[0], center_rgba[1], center_rgba[2])
    } else {
        format!("#{:02X}{:02X}{:02X}", center_rgba[0], center_rgba[1], center_rgba[2])
    };
    painter.text(
        Pos2::new(swatch_r.right() + 6.0, swatch_r.center().y),
        egui::Align2::LEFT_CENTER,
        color_str,
        FontId::monospace(11.0),
        Color32::WHITE,
    );
    painter.text(
        Pos2::new(card.left() + 8.0, info_y + 20.0),
        egui::Align2::LEFT_TOP,
        format!(
            "({},{})  {}",
            disp_x.round() as i32,
            disp_y.round() as i32,
            t("C复制 · R切换", "C Copy · R Mode")
        ),
        FontId::proportional(9.5),
        Color32::from_rgb(168, 176, 192),
    );
}
