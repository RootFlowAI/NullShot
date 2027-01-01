use platform_api::{
    BarcodeResult, OcrTextBlock, OcrWordSpan, PhysicalRect, PlatformError, PlatformResult,
    RgbaImage,
};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::HSTRING;

fn create_ocr_engine() -> PlatformResult<OcrEngine> {
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }
    // The profile can prefer English even on Chinese Windows. The Chinese
    // recognizer supports both scripts, while English misreads Chinese glyphs.
    if crate::detect_windows_ui_lang() == "zh" {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from("zh-CN")) {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok(engine);
            }
        }
    }
    if let Ok(engine) = OcrEngine::TryCreateFromUserProfileLanguages() {
        return Ok(engine);
    }
    for tag in ["zh-Hans-CN", "en-US"] {
        if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) {
            if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                return Ok(engine);
            }
        }
    }
    Err(PlatformError::OcrFailed(
        "No Windows OCR language pack available (install Chinese or English OCR pack in Windows Settings)".into(),
    ))
}

/// Runs 100% offline Windows.Media.Ocr (WinRT) on an in-memory `RgbaImage`, returning
/// line-level blocks plus exact word-level `OcrWordSpan` rects for surgical word redaction.
pub fn recognize_text(image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
    if image.width == 0 || image.height == 0 || image.pixels.is_empty() {
        return Ok(Vec::new());
    }
    let engine = create_ocr_engine()?;

    let max_dim = OcrEngine::MaxImageDimension().unwrap_or(4096).max(256);
    let scale_down = if image.width > max_dim || image.height > max_dim {
        (max_dim as f32 / image.width.max(image.height) as f32).min(1.0)
    } else {
        1.0
    };

    let (w, h, rgba_buf) = if scale_down < 0.999 {
        let nw = ((image.width as f32 * scale_down).round() as u32).max(1);
        let nh = ((image.height as f32 * scale_down).round() as u32).max(1);
        let mut dst = vec![0u8; (nw as usize) * (nh as usize) * 4];
        for y in 0..nh {
            let sy = ((y as f32 / scale_down) as u32).min(image.height - 1);
            for x in 0..nw {
                let sx = ((x as f32 / scale_down) as u32).min(image.width - 1);
                let px = image.get_pixel(sx, sy);
                let i = ((y as usize) * (nw as usize) + (x as usize)) * 4;
                dst[i..i + 4].copy_from_slice(&px);
            }
        }
        (nw, nh, dst)
    } else {
        (image.width, image.height, image.pixels.clone())
    };

    let writer = DataWriter::new()
        .map_err(|e| PlatformError::OcrFailed(format!("DataWriter::new failed: {e}")))?;
    writer
        .WriteBytes(&rgba_buf)
        .map_err(|e| PlatformError::OcrFailed(format!("DataWriter::WriteBytes failed: {e}")))?;
    let ibuf = writer
        .DetachBuffer()
        .map_err(|e| PlatformError::OcrFailed(format!("DetachBuffer failed: {e}")))?;

    let bitmap = SoftwareBitmap::CreateCopyWithAlphaFromBuffer(
        &ibuf,
        BitmapPixelFormat::Rgba8,
        w as i32,
        h as i32,
        BitmapAlphaMode::Premultiplied,
    )
    .map_err(|e| PlatformError::OcrFailed(format!("SoftwareBitmap creation failed: {e}")))?;

    let mut blocks = recognize_bitmap(&engine, &bitmap, image, scale_down)?;
    // Chinese OCR sometimes omits digits next to a dot. Keep the complete
    // line and its matching UTF-16 spans together when using the second pass.
    if blocks.iter().any(|b| numeric_line(&b.text))
        && let Ok(lang) = engine.RecognizerLanguage().and_then(|l| l.LanguageTag())
        && lang.to_string().starts_with("zh")
        && let Ok(en) = Language::CreateLanguage(&HSTRING::from("en-US"))
            .and_then(|l| OcrEngine::TryCreateFromLanguage(&l))
        && let Ok(alternatives) = recognize_bitmap(&en, &bitmap, image, scale_down)
    {
        for block in blocks.iter_mut().filter(|b| numeric_line(&b.text)) {
            let digits = |s: &str| s.bytes().filter(u8::is_ascii_digit).count();
            for alt in &alternatives {
                let overlap = block.rect.intersect(alt.rect);
                if overlap.height * 2 >= block.rect.height.max(alt.rect.height)
                    && overlap.width * 2 >= block.rect.width.max(alt.rect.width)
                    && numeric_line(&alt.text)
                    && digits(&alt.text) > digits(&block.text)
                {
                    *block = alt.clone();
                }
            }
        }
    }
    // QR finder patterns can look like Chinese characters to WinRT.
    if blocks.iter().any(|b| b.text.contains('回')) {
        let codes = detect_barcodes(image)?;
        blocks.retain(|b| !codes.iter().any(|c| c.rect.intersect(b.rect) == b.rect));
    }
    Ok(blocks)
}

fn numeric_line(text: &str) -> bool {
    text.contains('.') && text.bytes().any(|c| c.is_ascii_digit())
        && text.is_ascii() && !text.bytes().any(|c| c.is_ascii_alphabetic())
}

fn recognize_bitmap(
    engine: &OcrEngine,
    bitmap: &SoftwareBitmap,
    image: &RgbaImage,
    scale_down: f32,
) -> PlatformResult<Vec<OcrTextBlock>> {
    let async_op = engine
        .RecognizeAsync(bitmap)
        .map_err(|e| PlatformError::OcrFailed(format!("RecognizeAsync failed: {e}")))?;
    let result = async_op
        .join()
        .map_err(|e| PlatformError::OcrFailed(format!("OCR recognition failed: {e}")))?;

    let lines = result
        .Lines()
        .map_err(|e| PlatformError::OcrFailed(format!("OCR Lines() failed: {e}")))?;

    let inv_scale = 1.0 / scale_down;
    let mut blocks = Vec::new();

    for line in lines {
        let Ok(words) = line.Words() else { continue };
        let mut line_text = String::new();
        let mut spans = Vec::new();
        let mut union_rect = PhysicalRect::new(0, 0, 0, 0);
        let mut prev_was_ascii = false;

        for word in words {
            let Ok(wtext_h) = word.Text() else { continue };
            let wtext = wtext_h.to_string().replace('．', ".");
            if wtext.is_empty() {
                continue;
            }
            let first_ascii = wtext.chars().next().is_some_and(|c| c.is_ascii());
            // WinRT often splits an IP address or email at each separator.
            // Join the fragments before computing UTF-16 offsets for redaction.
            let separator = ['.', '@', '_'];
            let adjacent = word.BoundingRect().is_ok_and(|b| {
                let line_height = (b.Height * inv_scale).max(union_rect.height as f32);
                b.X * inv_scale - union_rect.right() as f32 <= line_height * 0.4
            });
            if !line_text.is_empty()
                && (prev_was_ascii || first_ascii)
                && !(adjacent && (line_text.ends_with(separator) || wtext.starts_with(separator)))
            {
                line_text.push(' ');
            }
            let start_utf16 = line_text.encode_utf16().count();
            line_text.push_str(&wtext);
            let end_utf16 = line_text.encode_utf16().count();
            prev_was_ascii = wtext.chars().last().is_some_and(|c| c.is_ascii());

            if let Ok(br) = word.BoundingRect() {
                let wr = PhysicalRect::new(
                    (br.X * inv_scale).floor() as i32,
                    (br.Y * inv_scale).floor() as i32,
                    (br.Width * inv_scale).ceil().max(1.0) as u32,
                    (br.Height * inv_scale).ceil().max(1.0) as u32,
                )
                .clamp_to(image.width, image.height);
                if !wr.is_empty() {
                    union_rect = union_rect.union(&wr);
                    spans.push(OcrWordSpan {
                        start_utf16,
                        end_utf16,
                        rect: wr,
                    });
                }
            }
        }

        if line_text.trim().is_empty() {
            if let Ok(raw) = line.Text() {
                line_text = raw.to_string();
            }
        }
        if !line_text.trim().is_empty() && !union_rect.is_empty() {
            blocks.push(OcrTextBlock {
                text: line_text,
                rect: union_rect,
                confidence: 0.92,
                spans,
            });
        }
    }

    Ok(blocks)
}

/// Offline QR code detector (pure Rust `rqrr`, zero external DLLs or network calls).
pub fn detect_barcodes(image: &RgbaImage) -> PlatformResult<Vec<BarcodeResult>> {
    if image.width < 16 || image.height < 16 || image.pixels.is_empty() {
        return Ok(Vec::new());
    }
    let w = image.width as usize;
    let h = image.height as usize;
    let mut grid = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let i = (y * w + x) * 4;
        let r = image.pixels[i] as u32;
        let g = image.pixels[i + 1] as u32;
        let b = image.pixels[i + 2] as u32;
        ((r * 77 + g * 150 + b * 29) >> 8) as u8
    });

    let grids = grid.detect_grids();
    let mut results = Vec::new();
    for g in grids {
        if let Ok((_meta, content)) = g.decode() {
            let mut min_x = i32::MAX;
            let mut min_y = i32::MAX;
            let mut max_x = i32::MIN;
            let mut max_y = i32::MIN;
            for pt in g.bounds {
                min_x = min_x.min(pt.x);
                min_y = min_y.min(pt.y);
                max_x = max_x.max(pt.x);
                max_y = max_y.max(pt.y);
            }
            let rect = PhysicalRect::new(
                min_x,
                min_y,
                (max_x - min_x).max(1) as u32,
                (max_y - min_y).max(1) as u32,
            )
            .clamp_to(image.width, image.height);
            results.push(BarcodeResult {
                payload: content,
                symbology: "QR".into(),
                rect,
            });
        }
    }
    Ok(results)
}
