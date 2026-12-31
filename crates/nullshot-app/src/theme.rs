use egui::{
    Color32, CornerRadius, FontId, Pos2, Rect, Response, Sense, Shadow, Stroke, StrokeKind, Ui,
    Vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppearancePreference {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    Light,
    Dark,
}

pub fn resolve_appearance(pref: AppearancePreference, ctx: &egui::Context) -> Appearance {
    match pref {
        AppearancePreference::Light => Appearance::Light,
        AppearancePreference::Dark => Appearance::Dark,
        AppearancePreference::System => match ctx.system_theme() {
            Some(egui::Theme::Dark) => Appearance::Dark,
            Some(egui::Theme::Light) => Appearance::Light,
            None => Appearance::Dark,
        },
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub sidebar_bg: Color32,
    pub content_bg: Color32,
    pub group_bg: Color32,
    pub row_hover: Color32,
    pub sidebar_active: Color32,
    pub track_bg: Color32,
    pub segment_active: Color32,
    pub segment_shadow: Color32,
    pub divider: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub toggle_off: Color32,
    // Adaptive frosted floating pill toolbar colors
    pub pill_bg: Color32,
    pub pill_border: Color32,
    pub pill_divider: Color32,
    pub pill_icon: Color32,
    pub pill_icon_disabled: Color32,
    pub pill_hover: Color32,
}

impl Palette {
    pub fn for_appearance(mode: Appearance) -> Self {
        match mode {
            Appearance::Light => Self {
                sidebar_bg: Color32::from_rgb(242, 242, 245),
                content_bg: Color32::from_rgb(248, 248, 250),
                group_bg: Color32::from_rgb(255, 255, 255),
                row_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 10),
                sidebar_active: Color32::from_rgba_unmultiplied(0, 0, 0, 16),
                track_bg: Color32::from_rgb(235, 236, 240),
                segment_active: Color32::from_rgb(255, 255, 255),
                segment_shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 22),
                divider: Color32::from_rgb(236, 237, 241),
                border: Color32::from_rgb(225, 227, 232),
                text_primary: Color32::from_rgb(28, 28, 30),
                text_secondary: Color32::from_rgb(99, 99, 104),
                text_muted: Color32::from_rgb(142, 142, 147),
                accent: Color32::from_rgb(0, 122, 255),
                green: Color32::from_rgb(40, 184, 88),
                amber: Color32::from_rgb(217, 119, 6),
                toggle_off: Color32::from_rgb(212, 214, 220),
                pill_bg: Color32::from_rgba_premultiplied(248, 248, 250, 250),
                pill_border: Color32::from_rgba_premultiplied(0, 0, 0, 26),
                pill_divider: Color32::from_rgb(230, 232, 237),
                pill_icon: Color32::from_rgb(52, 54, 60),
                pill_icon_disabled: Color32::from_rgb(196, 199, 206),
                pill_hover: Color32::from_rgba_unmultiplied(0, 0, 0, 12),
            },
            Appearance::Dark => Self {
                sidebar_bg: Color32::from_rgb(28, 28, 30),
                content_bg: Color32::from_rgb(22, 22, 24),
                group_bg: Color32::from_rgb(34, 34, 37),
                row_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 12),
                sidebar_active: Color32::from_rgba_unmultiplied(255, 255, 255, 22),
                track_bg: Color32::from_rgb(22, 22, 24),
                segment_active: Color32::from_rgb(56, 56, 60),
                segment_shadow: Color32::from_rgba_unmultiplied(0, 0, 0, 50),
                divider: Color32::from_rgb(46, 46, 50),
                border: Color32::from_rgb(52, 52, 56),
                text_primary: Color32::from_rgb(245, 245, 247),
                text_secondary: Color32::from_rgb(161, 161, 166),
                text_muted: Color32::from_rgb(112, 112, 118),
                accent: Color32::from_rgb(10, 132, 255),
                green: Color32::from_rgb(48, 209, 88),
                amber: Color32::from_rgb(255, 159, 10),
                toggle_off: Color32::from_rgb(66, 66, 70),
                pill_bg: Color32::from_rgba_premultiplied(30, 30, 33, 244),
                pill_border: Color32::from_rgba_premultiplied(36, 36, 38, 42),
                pill_divider: Color32::from_rgb(58, 58, 64),
                pill_icon: Color32::from_rgb(232, 234, 240),
                pill_icon_disabled: Color32::from_rgb(90, 92, 100),
                pill_hover: Color32::from_rgba_unmultiplied(255, 255, 255, 18),
            },
        }
    }
}

/// Shared constants for always-dark floating HUD overlays (Pin microbar, Scroll/Rec HUD).
pub mod overlay_palette {
    use egui::Color32;

    pub const APPLE_BLUE: Color32 = Color32::from_rgb(0, 122, 255);
    pub const APPLE_GREEN: Color32 = Color32::from_rgb(40, 184, 88);
    pub const APPLE_RED: Color32 = Color32::from_rgb(235, 64, 52);
    pub const HUD_GLASS_BG: Color32 = Color32::from_rgba_premultiplied(24, 24, 27, 238);
    pub const HUD_GLASS_BORDER: Color32 = Color32::from_rgba_premultiplied(28, 28, 30, 42);
    pub const TEXT_LIGHT_PRIMARY: Color32 = Color32::from_rgb(245, 245, 247);
    pub const TEXT_LIGHT_SECONDARY: Color32 = Color32::from_rgb(161, 161, 166);
}

pub fn apply_global_style(ctx: &egui::Context, appearance: Appearance) {
    let p = Palette::for_appearance(appearance);
    let mut visuals = match appearance {
        Appearance::Light => egui::Visuals::light(),
        Appearance::Dark => egui::Visuals::dark(),
    };
    visuals.panel_fill = p.content_bg;
    visuals.window_fill = p.group_bg;
    visuals.extreme_bg_color = p.track_bg;
    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 38),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 14,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 28),
    };

    visuals.widgets.noninteractive.bg_fill = p.group_bg;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);

    visuals.widgets.inactive.bg_fill = p.group_bg;
    visuals.widgets.inactive.weak_bg_fill = p.group_bg;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);

    visuals.widgets.hovered.bg_fill = p.row_hover;
    visuals.widgets.hovered.weak_bg_fill = p.row_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border);

    visuals.widgets.active.bg_fill = p.accent;
    visuals.widgets.active.weak_bg_fill = p.accent;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, Color32::WHITE);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(0, 122, 255, 50);
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    let theme = match appearance {
        Appearance::Light => egui::Theme::Light,
        Appearance::Dark => egui::Theme::Dark,
    };
    ctx.set_theme(theme);
    ctx.set_visuals_of(theme, visuals);
    ctx.style_mut_of(theme, |s| {
        s.spacing.item_spacing = Vec2::new(8.0, 6.0);
        s.spacing.button_padding = Vec2::new(10.0, 4.0);
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.interaction.tooltip_delay = 0.28;
    });
}

/// Native Apple macOS sliding pill switch.
pub fn mac_toggle(ui: &mut Ui, on: &mut bool, p: &Palette) -> Response {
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
            egui::Rgba::from(p.toggle_off)..=egui::Rgba::from(p.accent),
            how_on,
        );
        ui.painter().rect_filled(rect, radius, Color32::from(bg));
        let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob_center = Pos2::new(knob_x, rect.center().y);
        ui.painter().circle_filled(
            knob_center + Vec2::new(0.0, 0.7),
            radius - 2.3,
            Color32::from_rgba_unmultiplied(0, 0, 0, 28),
        );
        ui.painter()
            .circle_filled(knob_center, radius - 2.3, Color32::WHITE);
    }
    response
}

/// Native macOS segmented control (pure Apple HIG look).
pub fn segmented_control<T: PartialEq + Copy>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(&str, T)],
    p: &Palette,
    fill_width: bool,
) -> bool {
    let mut changed = false;
    let count = options.len().max(1);
    let pad = 2.5;
    let gap = 2.0;

    let layouts: Vec<_> = options
        .iter()
        .map(|&(label, value)| {
            let selected = *current == value;
            let color = if selected { p.text_primary } else { p.text_secondary };
            let galley = ui.painter().layout_no_wrap(
                label.to_string(),
                FontId::proportional(11.5),
                color,
            );
            (value, selected, color, galley)
        })
        .collect();

    let total_w = if fill_width {
        ui.available_width().max(140.0)
    } else {
        let sum: f32 = layouts.iter().map(|(_, _, _, g)| g.size().x + 18.0).sum();
        sum + pad * 2.0 + gap * (count.saturating_sub(1) as f32)
    };
    let track_h = 26.0;
    let (track_rect, track_resp) = ui.allocate_exact_size(Vec2::new(total_w, track_h), Sense::hover());

    ui.painter()
        .rect_filled(track_rect, CornerRadius::same(7), p.track_bg);

    let inner_w = (total_w - pad * 2.0 - gap * (count.saturating_sub(1) as f32)).max(40.0);
    let seg_h = track_h - pad * 2.0;
    let mut cur_x = track_rect.left() + pad;

    for (idx, (value, selected, color, galley)) in layouts.into_iter().enumerate() {
        let seg_w = if fill_width {
            inner_w / count as f32
        } else {
            galley.size().x + 18.0
        };
        let seg_rect = Rect::from_min_size(
            Pos2::new(cur_x, track_rect.top() + pad),
            Vec2::new(seg_w, seg_h),
        );
        let resp = ui.interact(seg_rect, track_resp.id.with(("seg", idx)), Sense::click());

        if selected {
            ui.painter().rect_filled(
                seg_rect.translate(Vec2::new(0.0, 0.8)),
                CornerRadius::same(5),
                p.segment_shadow,
            );
            ui.painter()
                .rect_filled(seg_rect, CornerRadius::same(5), p.segment_active);
            ui.painter().rect_stroke(
                seg_rect,
                CornerRadius::same(5),
                Stroke::new(0.5, p.border),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(seg_rect, CornerRadius::same(5), p.row_hover);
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

/// Clean self-contained macOS hairline slider (158x20) with right-aligned tabular readout.
pub fn mac_slider(
    ui: &mut Ui,
    value: &mut i32,
    min: i32,
    max: i32,
    suffix: &str,
    p: &Palette,
) {
    let total_w = 158.0;
    let track_w = 110.0;
    let (full_rect, full_resp) = ui.allocate_exact_size(Vec2::new(total_w, 20.0), Sense::hover());

    let track_rect = Rect::from_min_size(full_rect.min, Vec2::new(track_w, 20.0));
    let resp = ui.interact(
        track_rect,
        full_resp.id.with("mac_slider"),
        Sense::click_and_drag(),
    );
    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_rect.left()) / track_rect.width().max(1.0)).clamp(0.0, 1.0);
            *value = (min as f32 + t * (max - min) as f32).round() as i32;
        }
    }

    let t = ((*value - min) as f32 / (max - min).max(1) as f32).clamp(0.0, 1.0);
    let cy = track_rect.center().y;
    let rail = Rect::from_min_max(
        Pos2::new(track_rect.left(), cy - 1.75),
        Pos2::new(track_rect.right(), cy + 1.75),
    );
    ui.painter().rect_filled(rail, 2.0, p.track_bg);

    let fill_x = track_rect.left() + t * track_rect.width();
    let active_rail = Rect::from_min_max(
        Pos2::new(track_rect.left(), cy - 1.75),
        Pos2::new(fill_x, cy + 1.75),
    );
    ui.painter().rect_filled(active_rail, 2.0, p.accent);

    let knob = Pos2::new(fill_x, cy);
    ui.painter().circle_filled(
        knob + Vec2::new(0.0, 0.8),
        6.5,
        Color32::from_rgba_unmultiplied(0, 0, 0, 26),
    );
    ui.painter().circle_filled(knob, 6.2, Color32::WHITE);
    ui.painter()
        .circle_stroke(knob, 6.2, Stroke::new(0.75, p.border));

    ui.painter().text(
        Pos2::new(full_rect.right(), cy),
        egui::Align2::RIGHT_CENTER,
        format!("{value}{suffix}"),
        FontId::monospace(11.5),
        p.text_secondary,
    );
}

/// Apple Settings-style inset grouped container.
pub fn inset_group(ui: &mut Ui, p: &Palette, add_contents: impl FnOnce(&mut Ui)) {
    let w = ui.available_width();
    egui::Frame::new()
        .fill(p.group_bg)
        .corner_radius(CornerRadius::same(10))
        .stroke(Stroke::new(0.8, p.border))
        .inner_margin(egui::Margin::symmetric(14, 4))
        .show(ui, |ui| {
            ui.set_min_width((w - 28.0).max(120.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            add_contents(ui);
        });
}

/// Clean Apple HIG button variants (replaces clunky default egui oval pill buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacBtnStyle {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

pub fn mac_button(ui: &mut Ui, label: &str, style: MacBtnStyle, p: &Palette) -> Response {
    mac_button_enabled(ui, true, label, style, p)
}

pub fn mac_button_enabled(
    ui: &mut Ui,
    enabled: bool,
    label: &str,
    style: MacBtnStyle,
    p: &Palette,
) -> Response {
    let font = FontId::proportional(11.5);
    let measure = ui.painter().layout_no_wrap(label.to_string(), font.clone(), p.text_primary);
    let w = (measure.size().x + 20.0).max(46.0);
    let h = 26.0;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), sense);
    let hovered = enabled && resp.hovered();

    let (bg, border, fg) = match style {
        MacBtnStyle::Primary => {
            let fill = if !enabled {
                p.track_bg
            } else if hovered {
                p.accent.gamma_multiply(0.90)
            } else {
                p.accent
            };
            let text_col = if enabled { Color32::WHITE } else { p.text_muted };
            (fill, Stroke::NONE, text_col)
        }
        MacBtnStyle::Secondary => {
            let fill = if hovered { p.row_hover } else { p.track_bg };
            let text_col = if enabled { p.text_primary } else { p.text_muted };
            (fill, Stroke::new(0.8, p.border), text_col)
        }
        MacBtnStyle::Ghost => {
            let fill = if hovered { p.row_hover } else { Color32::TRANSPARENT };
            let text_col = if !enabled {
                p.text_muted
            } else if hovered {
                p.text_primary
            } else {
                p.text_secondary
            };
            (fill, Stroke::NONE, text_col)
        }
        MacBtnStyle::Danger => {
            let red = overlay_palette::APPLE_RED;
            let fill = if hovered {
                Color32::from_rgba_unmultiplied(235, 64, 52, 26)
            } else {
                Color32::from_rgba_unmultiplied(235, 64, 52, 12)
            };
            let stroke = Stroke::new(0.75, Color32::from_rgba_unmultiplied(235, 64, 52, 55));
            (fill, stroke, if enabled { red } else { p.text_muted })
        }
    };

    if bg != Color32::TRANSPARENT {
        ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    }
    if border != Stroke::NONE {
        ui.painter()
            .rect_stroke(rect, CornerRadius::same(6), border, StrokeKind::Inside);
    }
    ui.painter()
        .text(rect.center(), egui::Align2::CENTER_CENTER, label, font, fg);

    resp
}

/// Soft tinted Apple status / category pill badge.
pub fn mac_badge(ui: &mut Ui, label: &str, fg: Color32, bg: Color32) {
    let font = FontId::proportional(10.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = galley.size() + Vec2::new(12.0, 5.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(5), bg);
    ui.painter()
        .galley(rect.center() - galley.size() * 0.5, galley, fg);
}

/// Pixel-aligned tinted Apple pill badge with leading vector icon (guaranteed vertical centering).
pub fn mac_icon_badge(
    ui: &mut Ui,
    icon: crate::icons::IconKind,
    label: &str,
    fg: Color32,
    bg: Color32,
    border: Color32,
) {
    let font = FontId::proportional(10.5);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let icon_box = 14.0;
    let gap = 4.0;
    let pad_x = 8.0;
    let h = 22.0;
    let w = pad_x + icon_box + gap + galley.size().x + pad_x;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(0.75, border),
        StrokeKind::Inside,
    );
    let icon_rect = Rect::from_center_size(
        Pos2::new(rect.left() + pad_x + icon_box * 0.5, rect.center().y),
        Vec2::splat(icon_box),
    );
    crate::icons::draw_icon(ui.painter(), icon_rect, icon, fg);
    let text_pos = Pos2::new(
        rect.left() + pad_x + icon_box + gap,
        rect.center().y - galley.size().y * 0.5,
    );
    ui.painter().galley(text_pos, galley, fg);
}

/// Clean macOS Settings section header.
pub fn section_header(ui: &mut Ui, title: &str, p: &Palette) {
    ui.label(
        egui::RichText::new(title)
            .size(11.5)
            .strong()
            .color(p.text_secondary),
    );
}

/// Single clean horizontal setting row (collision-proof: measures right control FIRST so left text NEVER overlaps it!).
pub fn setting_row(
    ui: &mut Ui,
    title: &str,
    subtitle: Option<&str>,
    p: &Palette,
    right_control: impl FnOnce(&mut Ui),
) {
    ui.push_id(title, |ui| {
        ui.add_space(7.0);
        let row_w = ui.available_width().max(120.0);
        let min_h = if subtitle.is_some() { 36.0 } else { 26.0 };
        ui.allocate_ui_with_layout(
            Vec2::new(row_w, min_h),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                right_control(ui);
                ui.add_space(12.0);
                let left_w = ui.available_width().max(100.0);
                if let Some(sub) = subtitle {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, min_h),
                        egui::Layout::top_down(egui::Align::LEFT),
                        |ui| {
                            ui.set_width(left_w);
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(title)
                                        .size(12.5)
                                        .color(p.text_primary),
                                )
                                .wrap(),
                            );
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(sub)
                                        .size(10.5)
                                        .color(p.text_muted),
                                )
                                .wrap(),
                            );
                        },
                    );
                } else {
                    ui.allocate_ui_with_layout(
                        Vec2::new(left_w, min_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new(title)
                                        .size(12.5)
                                        .color(p.text_primary),
                                )
                                .wrap(),
                            );
                        },
                    );
                }
            },
        );
        ui.add_space(7.0);
    });
}

pub fn inset_divider(ui: &mut Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().line_segment(
        [Pos2::new(r.left(), r.center().y), Pos2::new(r.right(), r.center().y)],
        Stroke::new(0.75, p.divider),
    );
}
