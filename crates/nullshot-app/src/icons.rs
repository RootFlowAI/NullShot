use egui::{Color32, ColorImage, Rect, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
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

fn svg_markup(kind: IconKind) -> &'static str {
    match kind {
        IconKind::DragGrip => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#FFFFFF">
            <circle cx="9" cy="6" r="1.4"/><circle cx="15" cy="6" r="1.4"/>
            <circle cx="9" cy="12" r="1.4"/><circle cx="15" cy="12" r="1.4"/>
            <circle cx="9" cy="18" r="1.4"/><circle cx="15" cy="18" r="1.4"/>
        </svg>"##,
        IconKind::Rect => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3.5" y="4.5" width="17" height="15" rx="2.2"/>
        </svg>"##,
        IconKind::Ellipse => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="8.25"/>
        </svg>"##,
        IconKind::Line => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.85" stroke-linecap="round">
            <line x1="5" y1="19" x2="19" y2="5"/>
        </svg>"##,
        IconKind::Arrow => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5.5 18.5 18.5 5.5"/>
            <path d="M10.5 5.5h8v8"/>
        </svg>"##,
        IconKind::Brush => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
            <path d="M17 3a2.83 2.83 0 1 1 4 4L9.5 18.5 4.5 20l1.5-5L17 3z"/>
            <path d="M14.5 5.5l4 4"/>
        </svg>"##,
        IconKind::Text => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5 7V5.5a1 1 0 0 1 1-1h12a1 1 0 0 1 1 1V7"/>
            <line x1="12" y1="4.5" x2="12" y2="19.5"/>
            <line x1="9" y1="19.5" x2="15" y2="19.5"/>
        </svg>"##,
        IconKind::StepTag => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12.586 2.586A2 2 0 0 0 11.172 2H4a2 2 0 0 0-2 2v7.172a2 2 0 0 0 .586 1.414l8.704 8.704a2.426 2.426 0 0 0 3.42 0l6.58-6.58a2.426 2.426 0 0 0 0-3.42z"/>
            <circle cx="7.5" cy="7.5" r="1.2" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::FakeMosaic => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3.5" y="3.5" width="17" height="17" rx="2.5"/>
            <rect x="6.5" y="6.5" width="3.5" height="3.5" rx="0.5" fill="#FFFFFF" stroke="none"/>
            <rect x="14" y="6.5" width="3.5" height="3.5" rx="0.5" fill="#FFFFFF" stroke="none"/>
            <rect x="10.25" y="10.25" width="3.5" height="3.5" rx="0.5" fill="#FFFFFF" stroke="none"/>
            <rect x="6.5" y="14" width="3.5" height="3.5" rx="0.5" fill="#FFFFFF" stroke="none"/>
            <rect x="14" y="14" width="3.5" height="3.5" rx="0.5" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::SmartErase => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
            <path d="m7 21-4.3-4.3c-1-1-1-2.5 0-3.4l9.6-9.6c1-1 2.5-1 3.4 0l5.6 5.6c1 1 1 2.5 0 3.4L13 21"/>
            <path d="M22 21H7"/>
            <path d="m5 11 9 9"/>
        </svg>"##,
        IconKind::SolidHatch => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.85" stroke-linecap="round">
            <line x1="4.5" y1="12.5" x2="12.5" y2="4.5"/>
            <line x1="4.5" y1="18.5" x2="18.5" y2="4.5"/>
            <line x1="9.5" y1="19.5" x2="19.5" y2="9.5"/>
            <line x1="15.5" y1="19.5" x2="19.5" y2="15.5"/>
        </svg>"##,
        IconKind::AutoShield => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <path d="M20 13c0 5-3.5 7.5-7.66 8.95a1 1 0 0 1-.67-.01C7.5 20.5 4 18 4 13V6a1 1 0 0 1 1-1c2 0 4.5-1.2 6.24-2.72a1.17 1.17 0 0 1 1.52 0C14.51 3.81 17 5 19 5a1 1 0 0 1 1 1z"/>
            <path d="m9 12 2 2 4-4"/>
        </svg>"##,
        IconKind::Pin => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 17v5"/>
            <path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V16a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V7a1 1 0 0 1 1-1 2 2 0 0 0 0-4H8a2 2 0 0 0 0 4 1 1 0 0 1 1 1z"/>
        </svg>"##,
        IconKind::Ocr => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 7V5a2 2 0 0 1 2-2h2"/>
            <path d="M17 3h2a2 2 0 0 1 2 2v2"/>
            <path d="M21 17v2a2 2 0 0 1-2 2h-2"/>
            <path d="M7 21H5a2 2 0 0 1-2-2v-2"/>
            <path d="M7 9h10"/>
            <path d="M7 12.5h10"/>
            <path d="M7 16h6"/>
        </svg>"##,
        IconKind::QrCode => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
            <rect width="5.5" height="5.5" x="3.5" y="3.5" rx="1"/>
            <rect width="5.5" height="5.5" x="15" y="3.5" rx="1"/>
            <rect width="5.5" height="5.5" x="3.5" y="15" rx="1"/>
            <path d="M20.5 15.5h-2.5a1.5 1.5 0 0 0-1.5 1.5v3.5"/>
            <path d="M20.5 20.5v-1"/>
            <path d="M13 13v2"/>
            <path d="M13 19v1.5"/>
            <path d="M13 4v2"/>
        </svg>"##,
        IconKind::ScrollCapture => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <rect x="4.5" y="2.5" width="15" height="19" rx="2.5"/>
            <path d="M9 10.5 12 13.5 15 10.5"/>
            <path d="M9 15 12 18 15 15"/>
            <line x1="8.5" y1="6.5" x2="15.5" y2="6.5"/>
        </svg>"##,
        IconKind::Record => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="8.5"/>
            <circle cx="12" cy="12" r="3.8" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::Undo => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 14 4 9l5-5"/>
            <path d="M4 9h10.5a5.5 5.5 0 0 1 5.5 5.5a5.5 5.5 0 0 1-5.5 5.5H11"/>
        </svg>"##,
        IconKind::Redo => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="m15 14 5-5-5-5"/>
            <path d="M20 9H9.5A5.5 5.5 0 0 0 4 14.5A5.5 5.5 0 0 0 9.5 20H13"/>
        </svg>"##,
        IconKind::Save => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>
            <polyline points="7 10 12 15 17 10"/>
            <line x1="12" y1="15" x2="12" y2="3"/>
        </svg>"##,
        IconKind::Cancel => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
            <path d="M18 6 6 18"/>
            <path d="m6 6 12 12"/>
        </svg>"##,
        IconKind::Confirm => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="2.15" stroke-linecap="round" stroke-linejoin="round">
            <path d="M20 6 9 17l-5-5"/>
        </svg>"##,
    }
}

fn rasterize_svg_icon(kind: IconKind, size_px: u32) -> ColorImage {
    let svg = svg_markup(kind);
    let opts = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let Ok(tree) = resvg::usvg::Tree::from_str(svg, &opts, &resolvers) else {
        return ColorImage::filled([size_px as usize, size_px as usize], Color32::TRANSPARENT);
    };
    let Some(mut pixmap) = resvg::tiny_skia::Pixmap::new(size_px, size_px) else {
        return ColorImage::filled([size_px as usize, size_px as usize], Color32::TRANSPARENT);
    };
    let scale = size_px as f32 / tree.size().width().max(1.0);
    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale);
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    ColorImage::from_rgba_premultiplied([size_px as usize, size_px as usize], pixmap.data())
}

fn cached_icon_texture(ctx: &egui::Context, kind: IconKind) -> TextureHandle {
    static CACHE: OnceLock<Mutex<HashMap<IconKind, TextureHandle>>> = OnceLock::new();
    let map = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    guard
        .entry(kind)
        .or_insert_with(|| {
            // Rasterize at 48x48px (@2x Retina crispness) once and reuse across all viewports
            let img = rasterize_svg_icon(kind, 48);
            ctx.load_texture(format!("ns_svg_icon_{kind:?}"), img, TextureOptions::LINEAR)
        })
        .clone()
}

/// Paints a crisp subpixel anti-aliased Lucide-grade SVG icon tinted to `color`.
pub fn draw_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let tex = cached_icon_texture(painter.ctx(), kind);
    let icon_side = (rect.width().min(rect.height()) * 0.68).max(12.0);
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_side));
    painter.image(
        tex.id(),
        icon_rect,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        color,
    );
}

/// Interactive minimalist toolbar button with crisp SVG icon, hover pill, and active highlight.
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
            Color32::from_rgba_unmultiplied(59, 130, 246, 26)
        } else if resp.hovered() && enabled {
            Color32::from_rgba_unmultiplied(15, 23, 42, 13)
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 8.0, bg);
        if active {
            ui.painter().rect_stroke(
                rect,
                8.0,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(59, 130, 246, 110)),
                StrokeKind::Inside,
            );
        }
        let icon_color = if !enabled {
            Color32::from_rgb(192, 197, 207)
        } else if kind == IconKind::Cancel {
            Color32::from_rgb(230, 72, 72)
        } else if kind == IconKind::Confirm {
            Color32::from_rgb(34, 178, 96)
        } else if kind == IconKind::Record {
            Color32::from_rgb(225, 65, 65)
        } else if active {
            Color32::from_rgb(37, 99, 235)
        } else {
            Color32::from_rgb(44, 50, 62)
        };
        draw_icon(ui.painter(), rect, kind, icon_color);
    }
    resp.on_hover_text(tooltip)
}
