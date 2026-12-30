use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Shadow, Stroke, StrokeKind, Ui,
    Vec2, WidgetText,
};

pub mod palette {
    use egui::Color32;

    // Dark Hub / Glass HUD surfaces (macOS Sonoma / Raycast inspired neutral obsidian)
    pub const BG_CANVAS: Color32 = Color32::from_rgb(14, 16, 21);
    pub const BG_SURFACE: Color32 = Color32::from_rgb(22, 25, 34);
    pub const BG_SURFACE_HOVER: Color32 = Color32::from_rgb(30, 34, 46);
    pub const BG_TRACK: Color32 = Color32::from_rgb(15, 18, 25);
    pub const BG_SEGMENT_ACTIVE: Color32 = Color32::from_rgb(42, 48, 64);

    // Valid premultiplied alphas (RGB <= A) for true crisp hairlines without additive glow
    pub const BORDER_HAIRLINE: Color32 = Color32::from_rgba_premultiplied(18, 18, 18, 18);
    pub const BORDER_STRONG: Color32 = Color32::from_rgba_premultiplied(36, 36, 36, 36);

    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 245, 250);
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 158, 176);
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(104, 113, 132);

    // Restrained functional accents
    pub const ACCENT_BLUE: Color32 = Color32::from_rgb(59, 130, 246);
    pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(16, 185, 129);
    pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
    pub const ACCENT_RED: Color32 = Color32::from_rgb(239, 68, 68);
    pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(139, 92, 246);

    // Light frosted pill toolbar (matching reference screenshot)
    pub const PILL_LIGHT_BG: Color32 = Color32::from_rgba_premultiplied(243, 244, 247, 248);
    pub const PILL_LIGHT_BORDER: Color32 = Color32::from_rgba_premultiplied(3, 5, 8, 30);
    pub const PILL_ICON_DEFAULT: Color32 = Color32::from_rgb(48, 53, 64);
    pub const PILL_DIVIDER: Color32 = Color32::from_rgb(226, 230, 238);
}

pub fn apply_global_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = palette::BG_CANVAS;
    visuals.window_fill = palette::BG_SURFACE;
    visuals.extreme_bg_color = palette::BG_TRACK;
    visuals.faint_bg_color = Color32::from_rgb(26, 30, 40);
    visuals.window_corner_radius = CornerRadius::same(14);
    visuals.window_stroke = Stroke::new(1.0, palette::BORDER_HAIRLINE);
    visuals.window_shadow = Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 95),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 75),
    };

    visuals.widgets.noninteractive.bg_fill = palette::BG_SURFACE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, palette::TEXT_SECONDARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, palette::BORDER_HAIRLINE);

    visuals.widgets.inactive.bg_fill = Color32::from_rgb(31, 36, 48);
    visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(31, 36, 48);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, palette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, palette::BORDER_HAIRLINE);

    visuals.widgets.hovered.bg_fill = Color32::from_rgb(42, 49, 66);
    visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(42, 49, 66);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, palette::BORDER_STRONG);

    visuals.widgets.active.bg_fill = palette::ACCENT_BLUE;
    visuals.widgets.active.weak_bg_fill = palette::ACCENT_BLUE;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(8);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(59, 130, 246, 70);
    visuals.selection.stroke = Stroke::new(1.0, palette::ACCENT_BLUE);

    ctx.set_visuals(visuals);

    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(10.0, 5.0);
        s.spacing.slider_width = 110.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.interaction.tooltip_delay = 0.25;
    });
}

/// Crisp geometric NullShot brand emblem: viewfinder frame + clean ∅ slash circle.
pub fn draw_brand_emblem(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, CornerRadius::same(10), Color32::from_rgb(24, 32, 48));
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(96, 165, 250, 95)),
        StrokeKind::Inside,
    );

    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.28;
    let accent = Color32::from_rgb(96, 165, 250);
    let corner_stroke = Stroke::new(1.4, Color32::from_rgba_unmultiplied(148, 163, 184, 150));
    let b = rect.width() * 0.36;
    let tick = rect.width() * 0.13;
    for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let p = c + Vec2::new(sx * b, sy * b);
        painter.line_segment([p, p + Vec2::new(-sx * tick, 0.0)], corner_stroke);
        painter.line_segment([p, p + Vec2::new(0.0, -sy * tick)], corner_stroke);
    }

    painter.circle_stroke(c, r, Stroke::new(2.0, Color32::WHITE));
    let d = r * 1.15;
    painter.line_segment(
        [c + Vec2::new(-d * 0.72, d * 0.72), c + Vec2::new(d * 0.72, -d * 0.72)],
        Stroke::new(2.1, accent),
    );
}

/// Smooth macOS-style sliding pill toggle switch.
pub fn mac_toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let desired_size = Vec2::new(34.0, 19.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let radius = rect.height() * 0.5;
        let bg = egui::lerp(
            egui::Rgba::from(Color32::from_rgb(52, 59, 74))
                ..=egui::Rgba::from(palette::ACCENT_EMERALD),
            how_on,
        );
        ui.painter().rect_filled(rect, radius, Color32::from(bg));
        ui.painter().rect_stroke(
            rect,
            radius,
            Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)),
            StrokeKind::Inside,
        );
        let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob_center = Pos2::new(knob_x, rect.center().y);
        ui.painter()
            .circle_filled(knob_center, radius - 2.4, Color32::WHITE);
    }
    response
}

/// Native macOS-style segmented control bar.
/// If `fill_width` is true, divides the track into crisp equal-width segments (zero empty right void).
pub fn segmented_control<T: PartialEq + Copy>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(&str, T)],
    fill_width: bool,
) -> bool {
    let mut changed = false;
    let count = options.len().max(1);
    let pad = 3.0;
    let gap = 2.0;

    let layouts: Vec<_> = options
        .iter()
        .map(|&(label, value)| {
            let selected = *current == value;
            let color = if selected {
                Color32::WHITE
            } else {
                palette::TEXT_SECONDARY
            };
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                FontId::proportional(12.0),
                color,
            );
            (value, selected, color, galley)
        })
        .collect();

    let total_w = if fill_width {
        ui.available_width().max(160.0)
    } else {
        let sum: f32 = layouts.iter().map(|(_, _, _, g)| g.size().x + 20.0).sum();
        sum + pad * 2.0 + gap * (count.saturating_sub(1) as f32)
    };
    let track_h = 30.0;
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(total_w, track_h), Sense::hover());

    ui.painter()
        .rect_filled(track_rect, CornerRadius::same(9), palette::BG_TRACK);
    ui.painter().rect_stroke(
        track_rect,
        CornerRadius::same(9),
        Stroke::new(1.0, palette::BORDER_HAIRLINE),
        StrokeKind::Inside,
    );

    let inner_w = (total_w - pad * 2.0 - gap * (count.saturating_sub(1) as f32)).max(40.0);
    let seg_h = track_h - pad * 2.0;
    let mut cur_x = track_rect.left() + pad;

    for (idx, (value, selected, color, galley)) in layouts.into_iter().enumerate() {
        let seg_w = if fill_width {
            inner_w / count as f32
        } else {
            galley.size().x + 20.0
        };
        let seg_rect = Rect::from_min_size(Pos2::new(cur_x, track_rect.top() + pad), Vec2::new(seg_w, seg_h));
        let resp = ui.interact(seg_rect, ui.scope_id().with(("seg", idx)), Sense::click());

        if selected {
            ui.painter()
                .rect_filled(seg_rect, CornerRadius::same(6), palette::BG_SEGMENT_ACTIVE);
            ui.painter().rect_stroke(
                seg_rect,
                CornerRadius::same(6),
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 28)),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter().rect_filled(
                seg_rect,
                CornerRadius::same(6),
                Color32::from_rgba_unmultiplied(255, 255, 255, 12),
            );
        }
        ui.painter()
            .galley(seg_rect.center() - galley.size() * 0.5, galley, color);

        if resp.clicked() && !selected {
            *current = value;
            changed = true;
        }
        cur_x += seg_w + gap;
    }

    changed
}

/// Clean Apple-style slim horizontal slider that cleanly right-aligns its rail and tabular value.
pub fn slim_int_slider(
    ui: &mut Ui,
    label: &str,
    value: &mut i32,
    min: i32,
    max: i32,
    suffix: &str,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(
            egui::RichText::new(label)
                .color(palette::TEXT_SECONDARY)
                .size(12.0),
        );

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Fixed-width tabular value badge on far right
            let val_text = format!("{value}{suffix}");
            let (val_r, _) = ui.allocate_exact_size(Vec2::new(38.0, 18.0), Sense::hover());
            ui.painter().text(
                Pos2::new(val_r.right(), val_r.center().y),
                egui::Align2::RIGHT_CENTER,
                val_text,
                FontId::monospace(11.5),
                palette::TEXT_PRIMARY,
            );

            let track_w = 104.0;
            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(track_w, 20.0), Sense::click_and_drag());
            if resp.dragged() || resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let t = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
                    *value = (min as f32 + t * (max - min) as f32).round() as i32;
                }
            }

            let t = ((*value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
            let cy = rect.center().y;
            let rail = Rect::from_min_max(
                Pos2::new(rect.left(), cy - 2.0),
                Pos2::new(rect.right(), cy + 2.0),
            );
            ui.painter()
                .rect_filled(rail, 2.0, Color32::from_rgb(44, 50, 64));

            let fill_x = rect.left() + t * rect.width();
            let active_rail = Rect::from_min_max(
                Pos2::new(rect.left(), cy - 2.0),
                Pos2::new(fill_x, cy + 2.0),
            );
            ui.painter()
                .rect_filled(active_rail, 2.0, palette::ACCENT_BLUE);

            let knob = Pos2::new(fill_x, cy);
            ui.painter().circle_filled(knob, 5.8, Color32::WHITE);
            ui.painter().circle_stroke(
                knob,
                5.8,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 80)),
            );
        });
    });
}

/// Compact pill button with custom fill and crisp text.
pub fn pill_button(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    fill: Color32,
    text_color: Color32,
) -> Response {
    let btn = egui::Button::new(text.into().color(text_color))
        .fill(fill)
        .corner_radius(CornerRadius::same(8))
        .stroke(Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 22)));
    ui.add(btn)
}

/// Renders a subtle macOS keyboard shortcut cap pill (e.g. `⌘ ⇧ A`).
pub fn draw_kbd_pill(painter: &egui::Painter, center: Pos2, keys: &str) {
    let galley = painter.layout_no_wrap(
        keys.to_string(),
        FontId::monospace(10.5),
        palette::TEXT_SECONDARY,
    );
    let r = Rect::from_center_size(center, galley.size() + Vec2::new(12.0, 6.0));
    painter.rect_filled(r, CornerRadius::same(5), Color32::from_rgb(16, 19, 27));
    painter.rect_stroke(
        r,
        CornerRadius::same(5),
        Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 20)),
        StrokeKind::Inside,
    );
    painter.galley(r.center() - galley.size() * 0.5, galley, palette::TEXT_SECONDARY);
}
