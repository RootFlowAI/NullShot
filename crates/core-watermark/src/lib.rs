pub mod blind;
pub mod template;
pub mod visible;

use platform_api::{PhysicalRect, RgbaImage};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use blind::{
    BlindWatermarkResult, MAX_BLIND_PAYLOAD_BYTES, compute_psnr_db, embed_blind_watermark,
    extract_blind_watermark, truncate_utf8_payload,
};
pub use template::{current_os_username, expand_template, generate_trace_id};
pub use visible::{apply_visible_watermark, render_recording_watermark_overlay};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatermarkStyle {
    /// Diagonal full-canvas array with adaptive contrast & anti-AI micro-jitter.
    AntiAiTiled,
    /// Pure PNG image watermark (single stamp at anchor OR diagonal full-canvas tiled PNG with Anti-AI jitter).
    ImageWatermark,
    /// 9-grid corner stamp supporting text + custom PNG Logo + frosted pill or minimal text.
    CornerStamp,
    /// Camera-EXIF / editorial signature bar extended cleanly below the screenshot (zero occlusion).
    FooterFrame,
    /// User-drawn regional stamp boxes (ideal for ID cards, licenses, contracts).
    RegionStamp,
}

impl WatermarkStyle {
    pub fn label(self) -> &'static str {
        match self {
            Self::AntiAiTiled => "抗 AI 全屏平铺",
            Self::ImageWatermark => "PNG 图片水印",
            Self::CornerStamp => "精装角标 / Logo",
            Self::FooterFrame => "底部 EXIF 签名栏",
            Self::RegionStamp => "局部区域盖印",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageWatermarkLayout {
    /// Stamp a single transparent PNG logo/seal at the selected anchor with custom scale & angle.
    Single,
    /// Tile the transparent PNG diagonally across the entire canvas (supports Anti-AI micro-jitter).
    Tiled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatermarkAnchor {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    Center,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    BottomRight,
}

impl WatermarkAnchor {
    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "左上",
            Self::TopCenter => "中上",
            Self::TopRight => "右上",
            Self::MiddleLeft => "左中",
            Self::Center => "居中",
            Self::MiddleRight => "右中",
            Self::BottomLeft => "左下",
            Self::BottomCenter => "中下",
            Self::BottomRight => "右下",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum WatermarkBadgeStyle {
    FrostedPill,
    Minimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FooterTheme {
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionWatermark {
    pub rect: PhysicalRect,
    pub text_override: String,
    pub opacity: f32,
    pub angle_deg: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatermarkPreset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub visible_enabled: bool,
    pub blind_enabled: bool,
    pub style: WatermarkStyle,
    pub text_template: String,
    pub font_size: f32,
    pub opacity: f32,
    pub angle_deg: f32,
    pub tile_spacing: f32,
    pub adaptive_contrast: bool,
    pub anti_ai_jitter: bool,
    pub anchor: WatermarkAnchor,
    pub badge_style: WatermarkBadgeStyle,
    pub footer_theme: FooterTheme,
    pub footer_meta_template: String,
    pub blind_text_template: String,
}

pub fn builtin_presets() -> Vec<WatermarkPreset> {
    vec![
        WatermarkPreset {
            id: "id_card_guard".into(),
            name: "证件防盗用".into(),
            description: "高对比抗 AI 斜向密铺，防止证件/合同被二次盗用".into(),
            visible_enabled: true,
            blind_enabled: true,
            style: WatermarkStyle::AntiAiTiled,
            text_template: "仅限办理业务使用 · 他用无效 · {{date}}".into(),
            font_size: 20.0,
            opacity: 0.30,
            angle_deg: -28.0,
            tile_spacing: 0.85,
            adaptive_contrast: true,
            anti_ai_jitter: true,
            anchor: WatermarkAnchor::BottomRight,
            badge_style: WatermarkBadgeStyle::FrostedPill,
            footer_theme: FooterTheme::Light,
            footer_meta_template: "{{date}} {{time}}".into(),
            blind_text_template: "ID:{{user}}|{{short_date}}|#{{id}}".into(),
        },
        WatermarkPreset {
            id: "internal_leak_guard".into(),
            name: "内部防泄密".into(),
            description: "淡雅抗 AI 平铺 + 不可见 DCT 盲水印双保险溯源".into(),
            visible_enabled: true,
            blind_enabled: true,
            style: WatermarkStyle::AntiAiTiled,
            text_template: "{{user}} · {{date}} {{time}} · #{{id}}".into(),
            font_size: 18.0,
            opacity: 0.16,
            angle_deg: -30.0,
            tile_spacing: 1.05,
            adaptive_contrast: true,
            anti_ai_jitter: true,
            anchor: WatermarkAnchor::BottomRight,
            badge_style: WatermarkBadgeStyle::FrostedPill,
            footer_theme: FooterTheme::Light,
            footer_meta_template: "{{date}} {{time}}".into(),
            blind_text_template: "UID:{{user}}|{{short_date}}|#{{id}}".into(),
        },
        WatermarkPreset {
            id: "editorial_footer".into(),
            name: "社媒 / 文档精装".into(),
            description: "图外底部 EXIF 签名栏（0 遮挡正文）+ 暗水印防洗稿".into(),
            visible_enabled: true,
            blind_enabled: true,
            style: WatermarkStyle::FooterFrame,
            text_template: "NullShot · {{user}}".into(),
            font_size: 18.0,
            opacity: 0.92,
            angle_deg: 0.0,
            tile_spacing: 1.0,
            adaptive_contrast: true,
            anti_ai_jitter: false,
            anchor: WatermarkAnchor::BottomRight,
            badge_style: WatermarkBadgeStyle::FrostedPill,
            footer_theme: FooterTheme::Light,
            footer_meta_template: "{{date}} {{time}}".into(),
            blind_text_template: "BY:{{user}}|{{short_date}}|#{{id}}".into(),
        },
        WatermarkPreset {
            id: "corner_brand".into(),
            name: "极简角标 / Logo".into(),
            description: "右下角毛玻璃胶囊角标，支持自定义透明 PNG Logo".into(),
            visible_enabled: true,
            blind_enabled: true,
            style: WatermarkStyle::CornerStamp,
            text_template: "{{user}} · {{date}}".into(),
            font_size: 17.0,
            opacity: 0.88,
            angle_deg: 0.0,
            tile_spacing: 1.0,
            adaptive_contrast: true,
            anti_ai_jitter: false,
            anchor: WatermarkAnchor::BottomRight,
            badge_style: WatermarkBadgeStyle::FrostedPill,
            footer_theme: FooterTheme::Light,
            footer_meta_template: "{{date}} {{time}}".into(),
            blind_text_template: "BY:{{user}}|{{short_date}}|#{{id}}".into(),
        },
        WatermarkPreset {
            id: "image_png_stamp".into(),
            name: "PNG 图片水印".into(),
            description: "上传透明 PNG（Logo / 签名 / 电子印章），支持单图定位或全屏抗 AI 平铺".into(),
            visible_enabled: true,
            blind_enabled: true,
            style: WatermarkStyle::ImageWatermark,
            text_template: "".into(),
            font_size: 18.0,
            opacity: 0.42,
            angle_deg: -24.0,
            tile_spacing: 1.05,
            adaptive_contrast: false,
            anti_ai_jitter: true,
            anchor: WatermarkAnchor::BottomRight,
            badge_style: WatermarkBadgeStyle::Minimal,
            footer_theme: FooterTheme::Light,
            footer_meta_template: "{{date}} {{time}}".into(),
            blind_text_template: "IMG:{{user}}|{{short_date}}|#{{id}}".into(),
        },
        WatermarkPreset {
            id: "stealth_blind".into(),
            name: "纯隐形溯源".into(),
            description: "画面 0 遮挡肉眼不可见，抗压缩抗裁剪，拖图即可溯源".into(),
            visible_enabled: false,
            blind_enabled: true,
            style: WatermarkStyle::AntiAiTiled,
            text_template: "{{user}} · {{date}}".into(),
            font_size: 18.0,
            opacity: 0.16,
            angle_deg: -28.0,
            tile_spacing: 1.0,
            adaptive_contrast: true,
            anti_ai_jitter: true,
            anchor: WatermarkAnchor::BottomRight,
            badge_style: WatermarkBadgeStyle::FrostedPill,
            footer_theme: FooterTheme::Light,
            footer_meta_template: "{{date}} {{time}}".into(),
            blind_text_template: "UID:{{user}}|{{short_date}}|#{{id}}".into(),
        },
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WatermarkSettings {
    /// Active visible watermark toggle for current session / default config.
    pub visible_enabled: bool,
    /// Whether new captures automatically enable visible watermark by default.
    pub auto_visible_on_capture: bool,
    /// Whether invisible blind DCT watermark is embedded on export (supports silent always-on!).
    pub blind_enabled: bool,
    /// Whether live visible watermark is burned into hardware MP4 / GIF recordings.
    pub record_watermark_enabled: bool,
    pub active_preset_id: String,
    pub style: WatermarkStyle,
    pub text_template: String,
    pub font_size: f32,
    pub opacity: f32,
    pub angle_deg: f32,
    pub tile_spacing: f32,
    pub color: [u8; 4],
    pub adaptive_contrast: bool,
    pub anti_ai_jitter: bool,
    pub anchor: WatermarkAnchor,
    pub badge_style: WatermarkBadgeStyle,
    pub footer_theme: FooterTheme,
    pub footer_meta_template: String,
    pub logo_path: Option<PathBuf>,
    pub logo_scale: f32,
    pub image_layout: ImageWatermarkLayout,
    pub blind_text_template: String,
    pub blind_secret_key: String,
    pub blind_strength: f32,
    pub custom_presets: Vec<WatermarkPreset>,
}

pub const LEGACY_DEFAULT_BLIND_KEY: &str = "NullShot-Forensic-Key";

/// Generates a unique per-device 96-bit CSPRNG secret key for 2D-DCT blind watermark embedding/verification.
pub fn generate_strong_secret_key() -> String {
    use rand::RngCore;
    let mut bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut bytes);
    format!(
        "NS-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}",
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5],
        bytes[6], bytes[7], bytes[8], bytes[9], bytes[10], bytes[11]
    )
}

/// Returns `true` if the secret key is empty, too short (< 8 chars), or still uses the legacy public default.
pub fn is_weak_or_legacy_secret_key(key: &str) -> bool {
    let trimmed = key.trim();
    trimmed.len() < 8 || trimmed == LEGACY_DEFAULT_BLIND_KEY
}

impl Default for WatermarkSettings {
    fn default() -> Self {
        let p = &builtin_presets()[1]; // 内部防泄密 template values, visible OFF by default
        Self {
            visible_enabled: false,
            auto_visible_on_capture: false,
            blind_enabled: false,
            record_watermark_enabled: false,
            active_preset_id: p.id.clone(),
            style: p.style,
            text_template: p.text_template.clone(),
            font_size: p.font_size,
            opacity: p.opacity,
            angle_deg: p.angle_deg,
            tile_spacing: p.tile_spacing,
            color: [20, 24, 34, 255],
            adaptive_contrast: p.adaptive_contrast,
            anti_ai_jitter: p.anti_ai_jitter,
            anchor: p.anchor,
            badge_style: p.badge_style,
            footer_theme: p.footer_theme,
            footer_meta_template: p.footer_meta_template.clone(),
            logo_path: None,
            logo_scale: 1.0,
            image_layout: ImageWatermarkLayout::Tiled,
            blind_text_template: p.blind_text_template.clone(),
            blind_secret_key: generate_strong_secret_key(),
            blind_strength: 18.0,
            custom_presets: Vec::new(),
        }
    }
}

impl WatermarkSettings {
    pub fn apply_preset(&mut self, preset: &WatermarkPreset) {
        self.active_preset_id = preset.id.clone();
        self.visible_enabled = preset.visible_enabled;
        self.blind_enabled = preset.blind_enabled;
        self.style = preset.style;
        self.text_template = preset.text_template.clone();
        self.font_size = preset.font_size;
        self.opacity = preset.opacity;
        self.angle_deg = preset.angle_deg;
        self.tile_spacing = preset.tile_spacing;
        self.adaptive_contrast = preset.adaptive_contrast;
        self.anti_ai_jitter = preset.anti_ai_jitter;
        self.anchor = preset.anchor;
        self.badge_style = preset.badge_style;
        self.footer_theme = preset.footer_theme;
        self.footer_meta_template = preset.footer_meta_template.clone();
        self.blind_text_template = preset.blind_text_template.clone();
    }

    pub fn all_presets(&self) -> Vec<WatermarkPreset> {
        let mut all = builtin_presets();
        all.extend(self.custom_presets.iter().cloned());
        all
    }
}

#[derive(Debug, Clone)]
pub struct WatermarkContext {
    pub window_title: String,
    pub username: String,
    pub trace_id: String,
    pub image_width: u32,
    pub image_height: u32,
    pub scale_factor: f32,
}

impl WatermarkContext {
    pub fn new(window_title: impl Into<String>, width: u32, height: u32, scale_factor: f32) -> Self {
        Self {
            window_title: window_title.into(),
            username: current_os_username(),
            trace_id: generate_trace_id(),
            image_width: width,
            image_height: height,
            scale_factor: scale_factor.max(1.0),
        }
    }
}

/// Complete dual-layer watermark pipeline:
/// 1. Visible watermark (Anti-AI Tiled / Corner+Logo / Footer EXIF Bar / Region Stamp)
/// 2. Invisible 2D-DCT Blind Watermark (embedded LAST so visible ink & redactions never corrupt it)
pub fn apply_full_watermark(
    img: &RgbaImage,
    settings: &WatermarkSettings,
    ctx: &WatermarkContext,
    regions: &[RegionWatermark],
) -> RgbaImage {
    let mut out = if settings.visible_enabled || !regions.is_empty() {
        apply_visible_watermark(img, settings, ctx, regions)
    } else {
        img.clone()
    };

    if settings.blind_enabled {
        let mut payload = expand_template(&settings.blind_text_template, ctx);
        // If a long OS username (e.g. Windows "Administrator" / "runneradmin") pushes the blind payload
        // past MAX_BLIND_PAYLOAD_BYTES (28 bytes), shorten `ctx.user` first so trailing `#{{id}}` stays intact.
        if payload.len() > MAX_BLIND_PAYLOAD_BYTES && settings.blind_text_template.contains("{{user}}") {
            let overflow = payload.len() - MAX_BLIND_PAYLOAD_BYTES;
            let mut end = ctx.username.len().saturating_sub(overflow).min(ctx.username.len());
            while end > 0 && !ctx.username.is_char_boundary(end) {
                end -= 1;
            }
            let mut short_ctx = ctx.clone();
            short_ctx.username = ctx.username[..end].to_string();
            payload = expand_template(&settings.blind_text_template, &short_ctx);
        }
        if !payload.trim().is_empty() {
            let _ = embed_blind_watermark(
                &mut out,
                payload.trim(),
                &settings.blind_secret_key,
                settings.blind_strength,
            );
        }
    }

    out
}

/// Loads an image file (PNG/JPEG) from disk and runs forensic blind watermark extraction.
pub fn extract_blind_watermark_from_file(
    path: &std::path::Path,
    secret_key: &str,
) -> Result<Option<BlindWatermarkResult>, String> {
    let dyn_img = image::open(path).map_err(|e| format!("无法打开图片: {e}"))?;
    let rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let img = RgbaImage::new(w, h, rgba.into_raw());
    Ok(extract_blind_watermark(&img, secret_key))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_textured_image(w: u32, h: u32) -> RgbaImage {
        let mut img = RgbaImage::from_solid(w, h, [238, 241, 246, 255]);
        for y in 0..h {
            for x in 0..w {
                let r = (180 + ((x * 7 + y * 3) % 60)) as u8;
                let g = (185 + ((x * 5 + y * 11) % 55)) as u8;
                let b = (195 + ((x * 3 + y * 7) % 50)) as u8;
                img.set_pixel(x, y, [r, g, b, 255]);
            }
        }
        img
    }

    #[test]
    fn blind_watermark_imperceptible_and_exact_roundtrip() {
        let orig = synthetic_textured_image(512, 384);
        let mut wm = orig.clone();
        let payload = "UID:ryan|261230|#A9F2C1";
        let key = "Secret-NullShot-2026";

        assert!(embed_blind_watermark(&mut wm, payload, key, 18.0));
        let psnr = compute_psnr_db(&orig, &wm);
        assert!(psnr > 40.0, "Blind watermark PSNR should be > 40 dB (imperceptible), got {psnr:.2} dB");

        let decoded = extract_blind_watermark(&wm, key).expect("should decode blind watermark");
        assert_eq!(decoded.text, payload);
        assert!(decoded.crc_verified);

        // Wrong key must NOT decode the secret payload
        assert!(
            extract_blind_watermark(&wm, "Wrong-Key-999").is_none(),
            "wrong secret key must not recover payload"
        );
    }

    #[test]
    fn blind_watermark_survives_jpeg_compression_and_brightness_shift() {
        let orig = synthetic_textured_image(640, 480);
        let mut wm = orig.clone();
        let payload = "UID:alice|261230|#7F3E10";
        let key = "Enterprise-Leak-Key";

        assert!(embed_blind_watermark(&mut wm, payload, key, 20.0));

        // Simulate WeChat / Lark JPEG Q=78 lossy recompression
        let rgb: Vec<u8> = wm
            .pixels
            .chunks_exact(4)
            .flat_map(|p| [p[0], p[1], p[2]])
            .collect();
        let mut jpeg_buf = Vec::new();
        {
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg_buf, 78);
            enc.encode(&rgb, wm.width, wm.height, image::ExtendedColorType::Rgb8)
                .unwrap();
        }
        let reloaded = image::load_from_memory(&jpeg_buf).unwrap().to_rgba8();
        let mut attacked = RgbaImage::new(reloaded.width(), reloaded.height(), reloaded.into_raw());

        // Also apply a +12 brightness shift
        for px in attacked.pixels.chunks_exact_mut(4) {
            px[0] = px[0].saturating_add(12);
            px[1] = px[1].saturating_add(12);
            px[2] = px[2].saturating_add(12);
        }

        let decoded = extract_blind_watermark(&attacked, key)
            .expect("blind watermark must survive JPEG Q=78 + brightness shift");
        assert_eq!(decoded.text, payload);
    }

    #[test]
    fn blind_watermark_survives_arbitrary_unaligned_crop() {
        let orig = synthetic_textured_image(640, 512);
        let mut wm = orig.clone();
        let payload = "CROP:ok|261230|#BEEF";
        let key = "Crop-Test-Key";

        assert!(embed_blind_watermark(&mut wm, payload, key, 20.0));

        // Crop at non-8-aligned arbitrary pixel coordinates (37, 53) to 320×280 (~27% of area)
        let cropped = wm.crop(PhysicalRect::new(37, 53, 320, 280));
        let decoded = extract_blind_watermark(&cropped, key)
            .expect("blind watermark must survive arbitrary unaligned crop");
        assert_eq!(decoded.text, payload);
    }

    #[test]
    fn visible_footer_and_tiled_watermark_preserve_blind_layer() {
        let orig = synthetic_textured_image(640, 400);
        let mut settings = WatermarkSettings::default();
        settings.apply_preset(&builtin_presets()[2]); // FooterFrame + blind
        let mut ctx = WatermarkContext::new("Safari", orig.width, orig.height, 2.0);
        // Explicitly test with a long Windows-style username ("Administrator") to prove `#trace_id` is never truncated
        ctx.username = "Administrator".into();
        let out = apply_full_watermark(&orig, &settings, &ctx, &[]);
        assert!(out.height > orig.height, "FooterFrame should extend canvas height");

        let decoded = extract_blind_watermark(&out, &settings.blind_secret_key)
            .expect("blind watermark embedded after FooterFrame must decode cleanly");
        assert!(decoded.text.contains(&ctx.trace_id));
    }

    #[test]
    fn png_image_watermark_renders_in_single_and_tiled_modes() {
        // Write a tiny transparent red-circle PNG badge to temp dir
        let tmp_png = std::env::temp_dir().join("nullshot_test_wm_logo.png");
        let mut logo = image::RgbaImage::from_pixel(40, 40, image::Rgba([0, 0, 0, 0]));
        for y in 8..32 {
            for x in 8..32 {
                logo.put_pixel(x, y, image::Rgba([220, 40, 40, 220]));
            }
        }
        logo.save(&tmp_png).expect("save temp PNG logo");

        let base = RgbaImage::from_solid(400, 260, [245, 245, 245, 255]);
        let ctx = WatermarkContext::new("Preview", base.width, base.height, 1.0);

        let mut cfg = WatermarkSettings::default();
        cfg.visible_enabled = true;
        cfg.style = WatermarkStyle::ImageWatermark;
        cfg.logo_path = Some(tmp_png.clone());
        cfg.opacity = 0.7;

        // 1. Single stamp mode
        cfg.image_layout = ImageWatermarkLayout::Single;
        let single = apply_visible_watermark(&base, &cfg, &ctx, &[]);
        let single_diff = single
            .pixels
            .chunks_exact(4)
            .filter(|p| p[0] != 245 || p[1] != 245 || p[2] != 245)
            .count();
        assert!(single_diff > 100, "Single PNG stamp should paint visible pixels, got {single_diff}");

        // 2. Full-canvas Anti-AI Tiled PNG mode
        cfg.image_layout = ImageWatermarkLayout::Tiled;
        let tiled = apply_visible_watermark(&base, &cfg, &ctx, &[]);
        let tiled_diff = tiled
            .pixels
            .chunks_exact(4)
            .filter(|p| p[0] != 245 || p[1] != 245 || p[2] != 245)
            .count();
        assert!(
            tiled_diff > single_diff,
            "Tiled PNG watermark should cover more pixels ({tiled_diff}) than single stamp ({single_diff})"
        );

        let _ = std::fs::remove_file(tmp_png);
    }

    #[test]
    fn generated_blind_secret_keys_are_unique_and_strong() {
        let k1 = generate_strong_secret_key();
        let k2 = generate_strong_secret_key();
        assert_ne!(k1, k2);
        assert!(!is_weak_or_legacy_secret_key(&k1));
        assert!(is_weak_or_legacy_secret_key(LEGACY_DEFAULT_BLIND_KEY));
        assert!(is_weak_or_legacy_secret_key("123456"));
    }
}
