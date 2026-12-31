use crate::theme::{Palette, overlay_palette};
use egui::{Color32, ColorImage, FontId, Pos2, Rect, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2};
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
    Highlighter,
    Text,
    StepTag,
    Spotlight,
    FakeMosaic,
    SmartErase,
    SolidHatch,
    AutoShield,
    Watermark,
    Beautify,
    History,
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
    Sliders,
    SunMoon,
    Speaker,
    Mic,
    Camera,
    CursorClick,
    Folder,
    Trash,
    Copy,
    ClickThrough,
    BookRules,
}

fn svg_markup(kind: IconKind) -> &'static str {
    match kind {
        IconKind::DragGrip => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="#FFFFFF">
            <circle cx="9.5" cy="6.5" r="1.15"/><circle cx="14.5" cy="6.5" r="1.15"/>
            <circle cx="9.5" cy="12" r="1.15"/><circle cx="14.5" cy="12" r="1.15"/>
            <circle cx="9.5" cy="17.5" r="1.15"/><circle cx="14.5" cy="17.5" r="1.15"/>
        </svg>"##,
        IconKind::Rect => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <rect x="4" y="5" width="16" height="14" rx="1.8"/>
        </svg>"##,
        IconKind::Ellipse => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="8"/>
        </svg>"##,
        IconKind::Line => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round">
            <line x1="5.5" y1="18.5" x2="18.5" y2="5.5"/>
        </svg>"##,
        IconKind::Arrow => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5.5 18.5 18.5 5.5"/>
            <path d="M10.5 5.5h8v8"/>
        </svg>"##,
        IconKind::Brush => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M16.5 3.5a2.4 2.4 0 1 1 3.4 3.4L10 16.8l-4.2 1.1 1.1-4.2 9.6-10.2z"/>
            <path d="M4.5 20.5c2-1.2 3.8 1 5.8 0s3.4-1.2 5.2-.2"/>
        </svg>"##,
        IconKind::Highlighter => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 11l-6 6v3h9l3-3"/>
            <path d="M22 12l-4.6 4.6a2 2 0 0 1-2.8 0l-5.2-5.2a2 2 0 0 1 0-2.8L14 4"/>
            <line x1="4" y1="20" x2="20" y2="20" stroke-width="1.7"/>
        </svg>"##,
        IconKind::Beautify => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3.5" y="4.5" width="17" height="15" rx="3"/>
            <rect x="7" y="8" width="10" height="8" rx="1.6"/>
        </svg>"##,
        IconKind::History => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 12a9 9 0 1 0 3-6.7L3 8"/>
            <path d="M3 3v5h5"/>
            <path d="M12 7v5l3.2 2"/>
        </svg>"##,
        IconKind::Text => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5.5 7.5V5.5a.8.8 0 0 1 .8-.8h11.4a.8.8 0 0 1 .8.8v2"/>
            <line x1="12" y1="4.7" x2="12" y2="19.3"/>
            <line x1="9" y1="19.3" x2="15" y2="19.3"/>
        </svg>"##,
        IconKind::StepTag => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12.6 3.2A1.8 1.8 0 0 0 11.3 2.7H5a2 2 0 0 0-2 2v6.3c0 .5.2 1 .5 1.3l8.2 8.2a2.2 2.2 0 0 0 3.1 0l5.7-5.7a2.2 2.2 0 0 0 0-3.1z"/>
            <circle cx="7.6" cy="7.6" r="1.1" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::Spotlight => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3" y="4" width="18" height="16" rx="2.5" stroke-opacity="0.45"/>
            <rect x="7" y="8" width="10" height="8" rx="1.5"/>
        </svg>"##,
        IconKind::FakeMosaic => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">
            <rect x="4" y="4" width="16" height="16" rx="2"/>
            <rect x="7" y="7" width="3.2" height="3.2" rx="0.4" fill="#FFFFFF" stroke="none"/>
            <rect x="13.8" y="7" width="3.2" height="3.2" rx="0.4" fill="#FFFFFF" stroke="none"/>
            <rect x="10.4" y="10.4" width="3.2" height="3.2" rx="0.4" fill="#FFFFFF" stroke="none"/>
            <rect x="7" y="13.8" width="3.2" height="3.2" rx="0.4" fill="#FFFFFF" stroke="none"/>
            <rect x="13.8" y="13.8" width="3.2" height="3.2" rx="0.4" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::SmartErase => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <rect x="4" y="4" width="16" height="16" rx="2"/>
            <circle cx="12" cy="12" r="4.2"/>
            <path d="M9.2 14.8 14.8 9.2"/>
        </svg>"##,
        IconKind::SolidHatch => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round">
            <line x1="5" y1="12" x2="12" y2="5"/>
            <line x1="5" y1="17.5" x2="17.5" y2="5"/>
            <line x1="9.5" y1="19" x2="19" y2="9.5"/>
            <line x1="15" y1="19" x2="19" y2="15"/>
        </svg>"##,
        IconKind::AutoShield => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M19.5 13c0 4.6-3.2 7-7.2 8.4a.9.9 0 0 1-.6 0C7.7 20 4.5 17.6 4.5 13V6.3a.9.9 0 0 1 .9-.9c1.9 0 4.2-1.1 5.9-2.5a1.1 1.1 0 0 1 1.4 0c1.7 1.4 4 2.5 5.9 2.5a.9.9 0 0 1 .9.9z"/>
            <path d="m9.2 12.1 2 2 3.8-3.8"/>
        </svg>"##,
        IconKind::Watermark => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5 20h14"/>
            <path d="M6.2 16.5h11.6a1.4 1.4 0 0 0 1.4-1.4v-.5a2.4 2.4 0 0 0-2.4-2.4H7.2a2.4 2.4 0 0 0-2.4 2.4v.5a1.4 1.4 0 0 0 1.4 1.4z"/>
            <path d="M10.2 12.2 9.4 7.6a2.6 2.6 0 1 1 5.2 0l-.8 4.6"/>
        </svg>"##,
        IconKind::Pin => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M12 16.5v4.5"/>
            <path d="M9.5 10.6a1.8 1.8 0 0 1-1 1.6l-1.6.8a1.8 1.8 0 0 0-1 1.6v.9h12.2v-.9a1.8 1.8 0 0 0-1-1.6l-1.6-.8a1.8 1.8 0 0 1-1-1.6V7a1 1 0 0 1 1-1 1.6 1.6 0 0 0 0-3.2H8.5a1.6 1.6 0 0 0 0 3.2 1 1 0 0 1 1 1z"/>
        </svg>"##,
        IconKind::Ocr => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <path d="M4 8V5.8A1.8 1.8 0 0 1 5.8 4H8"/>
            <path d="M16 4h2.2A1.8 1.8 0 0 1 20 5.8V8"/>
            <path d="M20 16v2.2a1.8 1.8 0 0 1-1.8 1.8H16"/>
            <path d="M8 20H5.8A1.8 1.8 0 0 1 4 18.2V16"/>
            <line x1="8" y1="9.2" x2="16" y2="9.2"/>
            <line x1="8" y1="12.3" x2="16" y2="12.3"/>
            <line x1="8" y1="15.4" x2="13" y2="15.4"/>
        </svg>"##,
        IconKind::QrCode => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round">
            <rect width="5" height="5" x="4" y="4" rx="0.8"/>
            <rect width="5" height="5" x="15" y="4" rx="0.8"/>
            <rect width="5" height="5" x="4" y="15" rx="0.8"/>
            <path d="M20 15.5h-2.5a1.2 1.2 0 0 0-1.2 1.2V20"/>
            <path d="M13 13v2.2"/>
            <path d="M13 18.5V20"/>
            <path d="M12.5 4.5v2"/>
            <circle cx="20" cy="19.5" r="0.8" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::ScrollCapture => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <rect x="5" y="3" width="14" height="18" rx="2.2"/>
            <path d="M9.2 10.2 12 13l2.8-2.8"/>
            <path d="M9.2 14.5 12 17.3l2.8-2.8"/>
            <line x1="8.8" y1="6.8" x2="15.2" y2="6.8"/>
        </svg>"##,
        IconKind::Record => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="8"/>
            <circle cx="12" cy="12" r="3.4" fill="#FFFFFF" stroke="none"/>
        </svg>"##,
        IconKind::Undo => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M9 13.5 4.5 9 9 4.5"/>
            <path d="M4.5 9H14a5.2 5.2 0 0 1 5.2 5.2A5.2 5.2 0 0 1 14 19.4h-2.5"/>
        </svg>"##,
        IconKind::Redo => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M15 13.5 19.5 9 15 4.5"/>
            <path d="M19.5 9H10a5.2 5.2 0 0 0-5.2 5.2A5.2 5.2 0 0 0 10 19.4h2.5"/>
        </svg>"##,
        IconKind::Save => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M20 15.5v3a1.8 1.8 0 0 1-1.8 1.8H5.8A1.8 1.8 0 0 1 4 18.5v-3"/>
            <polyline points="7.5 10.5 12 15 16.5 10.5"/>
            <line x1="12" y1="15" x2="12" y2="3.8"/>
        </svg>"##,
        IconKind::Cancel => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round">
            <path d="M17.5 6.5 6.5 17.5"/>
            <path d="m6.5 6.5 11 11"/>
        </svg>"##,
        IconKind::Confirm => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M19.5 6.8 9.5 17l-5-5"/>
        </svg>"##,
        IconKind::Sliders => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round">
            <line x1="4" y1="7" x2="20" y2="7"/>
            <line x1="4" y1="17" x2="20" y2="17"/>
            <circle cx="9" cy="7" r="2.2" fill="#FFFFFF"/>
            <circle cx="15" cy="17" r="2.2" fill="#FFFFFF"/>
        </svg>"##,
        IconKind::SunMoon => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="4"/>
            <path d="M12 3v2M12 19v2M4.9 4.9l1.4 1.4M17.7 17.7l1.4 1.4M3 12h2M19 12h2M4.9 19.1l1.4-1.4M17.7 6.3l1.4-1.4"/>
        </svg>"##,
        IconKind::Speaker => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <polygon points="11 5 6 9 2.5 9 2.5 15 6 15 11 19 11 5"/>
            <path d="M15.5 8.5a5 5 0 0 1 0 7"/>
            <path d="M18.8 5.8a9 9 0 0 1 0 12.4"/>
        </svg>"##,
        IconKind::Mic => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <rect x="9" y="3" width="6" height="11" rx="3"/>
            <path d="M5.5 10.5a6.5 6.5 0 0 0 13 0"/>
            <line x1="12" y1="17" x2="12" y2="21"/>
            <line x1="8.5" y1="21" x2="15.5" y2="21"/>
        </svg>"##,
        IconKind::Camera => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <rect x="2.5" y="6.5" width="13.5" height="11" rx="2.2"/>
            <path d="m16 10.2 5.2-3a.6.6 0 0 1 .9.52v8.56a.6.6 0 0 1-.9.52L16 13.8"/>
        </svg>"##,
        IconKind::CursorClick => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5.5 4.5 11.2 19l2.4-5.2L19 11.4z"/>
            <path d="M14.2 14.2 19.5 19.5"/>
        </svg>"##,
        IconKind::Folder => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 6.5A2.5 2.5 0 0 1 5.5 4H9l2 2.5h7.5A2.5 2.5 0 0 1 21 9v8.5a2.5 2.5 0 0 1-2.5 2.5h-13A2.5 2.5 0 0 1 3 17.5z"/>
        </svg>"##,
        IconKind::Trash => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3.5 6h17"/>
            <path d="M8.5 6V4.2A1.2 1.2 0 0 1 9.7 3h4.6a1.2 1.2 0 0 1 1.2 1.2V6"/>
            <path d="M6 6l1 13.2A2 2 0 0 0 9 21h6a2 2 0 0 0 2-1.8L18 6"/>
            <line x1="10" y1="10.5" x2="10" y2="16.5"/>
            <line x1="14" y1="10.5" x2="14" y2="16.5"/>
        </svg>"##,
        IconKind::Copy => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <rect x="9" y="9" width="11" height="11" rx="2"/>
            <path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>
        </svg>"##,
        IconKind::ClickThrough => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.55" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3.5" y="4.5" width="17" height="15" rx="2.5" stroke-dasharray="3 2.5"/>
            <path d="M10 9.5l5.5 3.2-2.4.9-.9 2.4z"/>
        </svg>"##,
        IconKind::BookRules => r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="#FFFFFF" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5 4.5h11.5A2.5 2.5 0 0 1 19 7v12.5H7a2 2 0 0 0-2 2V4.5z"/>
            <path d="M5 19.5A2 2 0 0 1 7 17.5h12"/>
            <line x1="9" y1="8.8" x2="15" y2="8.8"/>
            <line x1="9" y1="12.5" x2="13.5" y2="12.5"/>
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
            let img = rasterize_svg_icon(kind, 56);
            ctx.load_texture(format!("ns_svg_v2_{kind:?}"), img, TextureOptions::LINEAR)
        })
        .clone()
}

pub fn draw_icon(painter: &egui::Painter, rect: Rect, kind: IconKind, color: Color32) {
    let tex = cached_icon_texture(painter.ctx(), kind);
    let icon_side = (rect.width().min(rect.height()) * 0.66).max(13.0);
    let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(icon_side));
    painter.image(
        tex.id(),
        icon_rect,
        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
        color,
    );
}

/// Crisp Apple-style 26x26 icon-only action button for Hub lists & cards.
pub fn mac_icon_btn(
    ui: &mut egui::Ui,
    kind: IconKind,
    tooltip: &str,
    danger: bool,
    p: &Palette,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(26.0), egui::Sense::click());
    if resp.hovered() {
        let bg = if danger {
            Color32::from_rgba_unmultiplied(235, 64, 52, 24)
        } else {
            p.row_hover
        };
        ui.painter().rect_filled(rect, egui::CornerRadius::same(6), bg);
    }
    let fg = if danger && resp.hovered() {
        overlay_palette::APPLE_RED
    } else if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    draw_icon(ui.painter(), rect, kind, fg);
    resp.on_hover_text(tooltip)
}

/// Delicate minimalist toolbar icon button adapting to macOS Light / Dark mode.
pub fn tool_icon_button(
    ui: &mut egui::Ui,
    kind: IconKind,
    active: bool,
    enabled: bool,
    p: &Palette,
    tooltip: &str,
) -> egui::Response {
    let size = Vec2::new(29.0, 29.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if active {
            Color32::from_rgba_unmultiplied(0, 122, 255, 28)
        } else if resp.hovered() && enabled {
            p.pill_hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 7.0, bg);
        if active {
            ui.painter().rect_stroke(
                rect,
                7.0,
                Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 95)),
                StrokeKind::Inside,
            );
        }
        let icon_color = if !enabled {
            p.pill_icon_disabled
        } else if kind == IconKind::Cancel {
            overlay_palette::APPLE_RED
        } else if kind == IconKind::Confirm {
            overlay_palette::APPLE_GREEN
        } else if kind == IconKind::Record {
            overlay_palette::APPLE_RED
        } else if active {
            p.accent
        } else {
            p.pill_icon
        };
        draw_icon(ui.painter(), rect, kind, icon_color);
    }
    resp.on_hover_text(tooltip)
}

/// Compact labeled pill action button inside the screenshot toolbar (e.g. 滚动 / 录屏 / 文本).
pub fn tool_labeled_button(
    ui: &mut egui::Ui,
    kind: IconKind,
    label: &str,
    active: bool,
    icon_tint: Option<Color32>,
    p: &Palette,
    tooltip: &str,
) -> egui::Response {
    let fg = if active { p.accent } else { p.pill_icon };
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_string(), FontId::proportional(11.5), fg);
    let size = Vec2::new(24.0 + galley.size().x + 8.0, 29.0);
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if active {
            Color32::from_rgba_unmultiplied(0, 122, 255, 28)
        } else if resp.hovered() {
            p.pill_hover
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, 7.0, bg);
        if active {
            ui.painter().rect_stroke(
                rect,
                7.0,
                Stroke::new(0.8, Color32::from_rgba_unmultiplied(0, 122, 255, 95)),
                StrokeKind::Inside,
            );
        }
        let icon_rect = Rect::from_min_size(Pos2::new(rect.left() + 4.0, rect.top() + 3.5), Vec2::splat(22.0));
        draw_icon(ui.painter(), icon_rect, kind, icon_tint.unwrap_or(fg));
        ui.painter().galley(
            Pos2::new(rect.left() + 26.0, rect.center().y - galley.size().y * 0.5),
            galley,
            fg,
        );
    }
    resp.on_hover_text(tooltip)
}
