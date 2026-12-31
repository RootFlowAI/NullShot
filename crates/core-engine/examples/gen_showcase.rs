use core_engine::{
    Annotation, BeautifyBackground, BeautifySettings, CaptureSession, export_clean_png,
};
use core_redact::{RedactionMode, RedactionOptions, RedactionRegion};
use core_watermark::{FooterTheme, WatermarkContext, WatermarkSettings, WatermarkStyle};
use platform_api::{PhysicalRect, RgbaImage};
use std::path::Path;

fn blit(dst: &mut RgbaImage, src: &RgbaImage, ox: u32, oy: u32) {
    for y in 0..src.height {
        if oy + y >= dst.height {
            break;
        }
        for x in 0..src.width {
            if ox + x >= dst.width {
                break;
            }
            dst.set_pixel(ox + x, oy + y, src.get_pixel(x, y));
        }
    }
}

fn build_code_window(dark: bool) -> RgbaImage {
    let bg = if dark {
        [22, 26, 35, 255]
    } else {
        [250, 251, 254, 255]
    };
    let bar = if dark {
        [30, 35, 46, 255]
    } else {
        [238, 241, 246, 255]
    };
    let mut img = RgbaImage::from_solid(600, 360, bg).with_scale(2.0);
    for y in 0..42 {
        for x in 0..600 {
            img.set_pixel(x, y, bar);
        }
    }
    let mut s = CaptureSession::new(img);
    // macOS traffic lights
    s.push_annotation(Annotation::Ellipse {
        rect: PhysicalRect::new(18, 15, 13, 13),
        color: [255, 95, 86, 255],
        stroke_width: 1.0,
        filled: true,
    });
    s.push_annotation(Annotation::Ellipse {
        rect: PhysicalRect::new(39, 15, 13, 13),
        color: [255, 189, 46, 255],
        stroke_width: 1.0,
        filled: true,
    });
    s.push_annotation(Annotation::Ellipse {
        rect: PhysicalRect::new(60, 15, 13, 13),
        color: [39, 201, 63, 255],
        stroke_width: 1.0,
        filled: true,
    });
    let fg_dim = if dark { [136, 148, 170, 255] } else { [90, 102, 122, 255] };
    let fg_main = if dark { [230, 236, 248, 255] } else { [24, 30, 42, 255] };
    let fg_acc = if dark { [96, 165, 250, 255] } else { [29, 78, 216, 255] };

    s.push_annotation(Annotation::Text {
        x: 220.0,
        y: 12.0,
        content: ".env.production — NullShot".into(),
        color: fg_dim,
        font_size: 16.0,
    });
    s.push_annotation(Annotation::Text {
        x: 28.0,
        y: 68.0,
        content: "# Production Credentials (Confidential)".into(),
        color: fg_dim,
        font_size: 18.0,
    });
    s.push_annotation(Annotation::Text {
        x: 28.0,
        y: 112.0,
        content: "API_KEY = ".into(),
        color: fg_acc,
        font_size: 20.0,
    });
    s.push_annotation(Annotation::Text {
        x: 132.0,
        y: 112.0,
        content: "sk-proj-9f8e7d6c5b4a3210".into(),
        color: fg_main,
        font_size: 20.0,
    });
    s.push_annotation(Annotation::Text {
        x: 28.0,
        y: 174.0,
        content: "MOBILE  = ".into(),
        color: fg_acc,
        font_size: 20.0,
    });
    s.push_annotation(Annotation::Text {
        x: 132.0,
        y: 174.0,
        content: "+86 138-0013-8000".into(),
        color: fg_main,
        font_size: 20.0,
    });
    s.push_annotation(Annotation::Text {
        x: 28.0,
        y: 236.0,
        content: "DB_HOST = ".into(),
        color: fg_acc,
        font_size: 20.0,
    });
    s.push_annotation(Annotation::Text {
        x: 132.0,
        y: 236.0,
        content: "10.24.188.42:5432".into(),
        color: fg_main,
        font_size: 20.0,
    });
    s.push_annotation(Annotation::Text {
        x: 28.0,
        y: 298.0,
        content: "REGION  = us-west-1 · Rust + Metal GPU".into(),
        color: fg_dim,
        font_size: 18.0,
    });
    s.render_flattened(false)
}

fn main() {
    let out_dir = Path::new("docs/images");
    std::fs::create_dir_all(out_dir).unwrap();

    // 1. Anti-AI Zero-Info Redaction Showcase
    let orig = build_code_window(true);
    let mut red_sess = CaptureSession::new(orig.clone());
    // Row 1: CSPRNG FakeMosaic
    red_sess.push_annotation(Annotation::Redaction(RedactionRegion::new(
        PhysicalRect::new(130, 108, 290, 28),
        RedactionOptions {
            mode: RedactionMode::FakeMosaic,
            block_size: 14,
            safe_padding_px: 3,
            max_length_jitter_px: 20,
            ..Default::default()
        },
    )));
    // Row 2: SmartErase (seamless exterior background fill)
    red_sess.push_annotation(Annotation::Redaction(RedactionRegion::new(
        PhysicalRect::new(130, 170, 240, 28),
        RedactionOptions {
            mode: RedactionMode::SmartErase,
            safe_padding_px: 4,
            max_length_jitter_px: 0,
            ..Default::default()
        },
    )));
    // Row 3: SemanticMask
    red_sess.push_annotation(Annotation::Redaction(RedactionRegion::new(
        PhysicalRect::new(130, 232, 230, 28),
        RedactionOptions {
            mode: RedactionMode::SemanticMask,
            safe_padding_px: 3,
            max_length_jitter_px: 18,
            ..Default::default()
        },
    )));
    let redacted = red_sess.render_flattened(true);

    let orig_framed = core_engine::apply_beautifier(
        &orig,
        &BeautifySettings {
            enabled: true,
            padding_px: 18,
            corner_radius: 12,
            shadow_strength: 0.45,
            glass_frame: true,
            background: BeautifyBackground::CarbonDark,
            ..Default::default()
        },
    );
    let red_framed = core_engine::apply_beautifier(
        &redacted,
        &BeautifySettings {
            enabled: true,
            padding_px: 18,
            corner_radius: 12,
            shadow_strength: 0.45,
            glass_frame: true,
            background: BeautifyBackground::OceanBlue,
            ..Default::default()
        },
    );

    let cw = orig_framed.width + red_framed.width + 64;
    let ch = orig_framed.height.max(red_framed.height) + 116;
    let mut canvas1 = RgbaImage::from_solid(cw, ch, [15, 18, 25, 255]);
    blit(&mut canvas1, &orig_framed, 24, 84);
    blit(&mut canvas1, &red_framed, 40 + orig_framed.width, 84);

    let mut c1 = CaptureSession::new(canvas1);
    c1.push_annotation(Annotation::Text {
        x: 32.0,
        y: 26.0,
        content: "Before — Raw Sensitive Credentials".into(),
        color: [164, 176, 196, 255],
        font_size: 24.0,
    });
    c1.push_annotation(Annotation::Text {
        x: (48 + orig_framed.width) as f32,
        y: 26.0,
        content: "After — NullShot Anti-AI Redaction (FakeMosaic / SmartErase / SemanticMask)".into(),
        color: [96, 185, 255, 255],
        font_size: 24.0,
    });
    let png1 = export_clean_png(&c1.render_flattened(false)).unwrap();
    std::fs::write(out_dir.join("anti-ai-redaction.png"), png1).unwrap();

    // 2. Beautifier + Highlighter + Dual-Layer Anti-AI Watermark Showcase
    let light_win = build_code_window(false);
    let mut b_sess = CaptureSession::new(light_win.clone());
    b_sess.push_annotation(Annotation::Highlighter {
        points: vec![(134.0, 122.0), (402.0, 122.0)],
        color: [250, 204, 21, 120],
        stroke_width: 24.0,
    });
    b_sess.push_annotation(Annotation::Arrow {
        start: (468.0, 168.0),
        end: (386.0, 134.0),
        color: [239, 68, 68, 255],
        stroke_width: 5.0,
    });
    b_sess.push_annotation(Annotation::StepTag {
        cx: 482.0,
        cy: 174.0,
        number: 1,
        bg_color: [239, 68, 68, 255],
        text_color: [255, 255, 255, 255],
        radius: 18.0,
    });
    b_sess.beautify = BeautifySettings {
        enabled: true,
        padding_px: 26,
        corner_radius: 14,
        shadow_strength: 0.45,
        glass_frame: true,
        background: BeautifyBackground::SunsetGlow,
        ..Default::default()
    };
    let beautified = b_sess.render_flattened(false);

    let mut wm_sess = CaptureSession::new(build_code_window(true));
    wm_sess.watermark = WatermarkSettings {
        visible_enabled: true,
        blind_enabled: false,
        style: WatermarkStyle::AntiAiTiled,
        text_template: "RootFlowAI · Confidential · {{date}}".into(),
        opacity: 0.24,
        font_size: 20.0,
        angle_deg: -24.0,
        tile_spacing: 1.05,
        adaptive_contrast: true,
        anti_ai_jitter: true,
        footer_theme: FooterTheme::Dark,
        ..Default::default()
    };
    wm_sess.watermark_ctx = WatermarkContext::new("NullShot", 600, 360, 2.0);
    wm_sess.beautify = BeautifySettings {
        enabled: true,
        padding_px: 26,
        corner_radius: 14,
        shadow_strength: 0.45,
        glass_frame: true,
        background: BeautifyBackground::EmeraldMint,
        ..Default::default()
    };
    let watermarked = wm_sess.render_flattened(false);

    let cw2 = beautified.width + watermarked.width + 64;
    let ch2 = beautified.height.max(watermarked.height) + 116;
    let mut canvas2 = RgbaImage::from_solid(cw2, ch2, [15, 18, 25, 255]);
    blit(&mut canvas2, &beautified, 24, 84);
    blit(&mut canvas2, &watermarked, 40 + beautified.width, 84);

    let mut c2 = CaptureSession::new(canvas2);
    c2.push_annotation(Annotation::Text {
        x: 32.0,
        y: 26.0,
        content: "Beautifier Frame + Highlighter & Step Annotations".into(),
        color: [251, 146, 60, 255],
        font_size: 24.0,
    });
    c2.push_annotation(Annotation::Text {
        x: (48 + beautified.width) as f32,
        y: 26.0,
        content: "Anti-AI Adaptive Tiled Watermark + Invisible 2D-DCT Trace".into(),
        color: [52, 211, 153, 255],
        font_size: 24.0,
    });
    let png2 = export_clean_png(&c2.render_flattened(false)).unwrap();
    std::fs::write(out_dir.join("beautify-and-watermark.png"), png2).unwrap();

    println!("Generated docs/images/anti-ai-redaction.png and docs/images/beautify-and-watermark.png");
}
