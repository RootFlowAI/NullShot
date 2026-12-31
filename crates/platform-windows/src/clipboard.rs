use platform_api::{PlatformError, PlatformResult, RgbaImage};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::{HANDLE, HGLOBAL, POINT};
use windows::Win32::Graphics::Gdi::{
    BI_BITFIELDS, BI_RGB, BITMAPINFOHEADER, BITMAPV5HEADER,
};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::{CF_DIB, CF_DIBV5, CF_HDROP, CF_UNICODETEXT};
use windows::Win32::UI::Shell::DROPFILES;
use windows::core::w;

struct ClipboardGuard;

impl ClipboardGuard {
    fn open() -> PlatformResult<Self> {
        for _ in 0..8 {
            if unsafe { OpenClipboard(None) }.is_ok() {
                return Ok(Self);
            }
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        Err(PlatformError::ClipboardFailed(
            "OpenClipboard failed (clipboard busy)".into(),
        ))
    }
}

impl Drop for ClipboardGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

unsafe fn set_global_bytes(format: u32, bytes: &[u8]) -> PlatformResult<()> {
    let hmem: HGLOBAL = unsafe { GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, bytes.len()) }
        .map_err(|e| PlatformError::ClipboardFailed(format!("GlobalAlloc failed: {e}")))?;
    let ptr = unsafe { GlobalLock(hmem) } as *mut u8;
    if ptr.is_null() {
        return Err(PlatformError::ClipboardFailed("GlobalLock returned null".into()));
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len());
        let _ = GlobalUnlock(hmem);
        SetClipboardData(format, Some(HANDLE(hmem.0)))
            .map_err(|e| PlatformError::ClipboardFailed(format!("SetClipboardData failed: {e}")))?;
    }
    Ok(())
}

fn png_clipboard_format() -> u32 {
    unsafe { RegisterClipboardFormatW(w!("PNG")) }
}

/// Copies a clean encoded PNG AND a 32-bit `CF_DIBV5` bitmap to the Windows clipboard
/// so both modern apps (WeChat, Feishu, Chrome, Figma — alpha preserved via PNG) and
/// legacy Win32 apps (Paint, Office) paste crisp imagery.
pub fn copy_image_to_clipboard(png_bytes: &[u8]) -> PlatformResult<()> {
    let decoded = image::load_from_memory_with_format(png_bytes, image::ImageFormat::Png)
        .map_err(|e| PlatformError::ClipboardFailed(format!("Invalid PNG bytes: {e}")))?
        .to_rgba8();
    let (w, h) = decoded.dimensions();

    // Build CF_DIBV5 (bottom-up 32-bit BGRA with explicit bitfields)
    let hdr_size = std::mem::size_of::<BITMAPV5HEADER>();
    let img_bytes = (w as usize) * (h as usize) * 4;
    let mut dib = vec![0u8; hdr_size + img_bytes];
    let hdr = BITMAPV5HEADER {
        bV5Size: hdr_size as u32,
        bV5Width: w as i32,
        bV5Height: h as i32, // positive = bottom-up (widest app compatibility)
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: img_bytes as u32,
        bV5RedMask: 0x00FF_0000,
        bV5GreenMask: 0x0000_FF00,
        bV5BlueMask: 0x0000_00FF,
        bV5AlphaMask: 0xFF00_0000,
        bV5CSType: u32::from_be_bytes(*b"sRGB"),
        ..Default::default()
    };
    unsafe {
        std::ptr::copy_nonoverlapping(
            &hdr as *const BITMAPV5HEADER as *const u8,
            dib.as_mut_ptr(),
            hdr_size,
        );
    }
    let raw = decoded.as_raw();
    let stride = (w as usize) * 4;
    for y in 0..(h as usize) {
        let src_row = (h as usize - 1 - y) * stride;
        let dst_row = hdr_size + y * stride;
        for x in 0..(w as usize) {
            let si = src_row + x * 4;
            let di = dst_row + x * 4;
            dib[di] = raw[si + 2];
            dib[di + 1] = raw[si + 1];
            dib[di + 2] = raw[si];
            dib[di + 3] = raw[si + 3];
        }
    }

    let _guard = ClipboardGuard::open()?;
    unsafe {
        let _ = EmptyClipboard();
        let png_fmt = png_clipboard_format();
        if png_fmt != 0 {
            let _ = set_global_bytes(png_fmt, png_bytes);
        }
        set_global_bytes(CF_DIBV5.0 as u32, &dib)?;
    }
    Ok(())
}

/// Reads an image from the Windows clipboard (`PNG` first, then `CF_DIBV5` / `CF_DIB`).
pub fn read_image_from_clipboard() -> PlatformResult<RgbaImage> {
    let _guard = ClipboardGuard::open()?;
    let png_fmt = png_clipboard_format();

    unsafe {
        if png_fmt != 0 && IsClipboardFormatAvailable(png_fmt).is_ok() {
            if let Ok(h) = GetClipboardData(png_fmt) {
                let hg = HGLOBAL(h.0);
                let sz = GlobalSize(hg);
                let ptr = GlobalLock(hg) as *const u8;
                if !ptr.is_null() && sz > 8 {
                    let slice = std::slice::from_raw_parts(ptr, sz);
                    let decoded = image::load_from_memory(slice);
                    let _ = GlobalUnlock(hg);
                    if let Ok(img) = decoded {
                        let rgba = img.to_rgba8();
                        let (w, h) = rgba.dimensions();
                        return Ok(RgbaImage::new(w, h, rgba.into_raw()));
                    }
                } else if !ptr.is_null() {
                    let _ = GlobalUnlock(hg);
                }
            }
        }

        for fmt in [CF_DIBV5.0 as u32, CF_DIB.0 as u32] {
            if IsClipboardFormatAvailable(fmt).is_err() {
                continue;
            }
            let Ok(h) = GetClipboardData(fmt) else { continue };
            let hg = HGLOBAL(h.0);
            let sz = GlobalSize(hg);
            let ptr = GlobalLock(hg) as *const u8;
            if ptr.is_null() || sz < std::mem::size_of::<BITMAPINFOHEADER>() {
                if !ptr.is_null() {
                    let _ = GlobalUnlock(hg);
                }
                continue;
            }
            let bytes = std::slice::from_raw_parts(ptr, sz);
            let parsed = decode_dib_bytes(bytes);
            let _ = GlobalUnlock(hg);
            if let Ok(img) = parsed {
                return Ok(img);
            }
        }
    }

    Err(PlatformError::ClipboardFailed(
        "No image found in Windows clipboard".into(),
    ))
}

fn decode_dib_bytes(bytes: &[u8]) -> PlatformResult<RgbaImage> {
    let hdr_min = std::mem::size_of::<BITMAPINFOHEADER>();
    if bytes.len() < hdr_min {
        return Err(PlatformError::ClipboardFailed("Truncated DIB header".into()));
    }
    let mut hdr = BITMAPINFOHEADER::default();
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            &mut hdr as *mut BITMAPINFOHEADER as *mut u8,
            hdr_min,
        );
    }
    let w = hdr.biWidth.unsigned_abs();
    let top_down = hdr.biHeight < 0;
    let h = hdr.biHeight.unsigned_abs();
    let bpp = hdr.biBitCount;
    if w == 0 || h == 0 || (bpp != 32 && bpp != 24) {
        return Err(PlatformError::ClipboardFailed(format!(
            "Unsupported DIB format: {w}x{h} {bpp}bpp"
        )));
    }
    let mut offset = hdr.biSize as usize;
    if hdr.biSize as usize == hdr_min && hdr.biCompression == BI_BITFIELDS.0 {
        offset += 12; // 3 DWORD color masks
    } else if hdr.biCompression != BI_RGB.0 && hdr.biCompression != BI_BITFIELDS.0 {
        return Err(PlatformError::ClipboardFailed(
            "Unsupported compressed DIB clipboard image".into(),
        ));
    }

    let bytes_per_px = (bpp / 8) as usize;
    let src_stride = (w as usize * bytes_per_px + 3) & !3;
    if bytes.len() < offset + src_stride * (h as usize) {
        return Err(PlatformError::ClipboardFailed("Truncated DIB pixel buffer".into()));
    }

    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];
    for y in 0..(h as usize) {
        let src_y = if top_down { y } else { h as usize - 1 - y };
        let src_row = offset + src_y * src_stride;
        let dst_row = y * (w as usize) * 4;
        for x in 0..(w as usize) {
            let si = src_row + x * bytes_per_px;
            let di = dst_row + x * 4;
            rgba[di] = bytes[si + 2];
            rgba[di + 1] = bytes[si + 1];
            rgba[di + 2] = bytes[si];
            rgba[di + 3] = if bytes_per_px == 4 {
                let a = bytes[si + 3];
                if a == 0 { 255 } else { a }
            } else {
                255
            };
        }
    }
    Ok(RgbaImage::new(w, h, rgba))
}

pub fn copy_text_to_clipboard(text: &str) -> PlatformResult<()> {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    wide.push(0);
    let bytes = unsafe {
        std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * std::mem::size_of::<u16>())
    };
    let _guard = ClipboardGuard::open()?;
    unsafe {
        let _ = EmptyClipboard();
        set_global_bytes(CF_UNICODETEXT.0 as u32, bytes)?;
    }
    Ok(())
}

/// Copies a local file path to the Windows clipboard as `CF_HDROP` so `Ctrl+V` pastes the
/// MP4/GIF/PNG file directly into WeChat, Feishu, QQ, or Windows Explorer.
pub fn copy_file_to_clipboard(path: &Path) -> PlatformResult<()> {
    let abs = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    // Strip extended `\\?\` prefix for maximum compatibility with Windows chat apps
    let raw_str = abs.to_string_lossy();
    let clean_str = raw_str.strip_prefix(r"\\?\").unwrap_or(&raw_str);
    let mut wide: Vec<u16> = OsStr::new(clean_str).encode_wide().collect();
    wide.push(0); // path terminator
    wide.push(0); // double-NUL list terminator

    let df_size = std::mem::size_of::<DROPFILES>();
    let df = DROPFILES {
        pFiles: df_size as u32,
        pt: POINT { x: 0, y: 0 },
        fNC: false.into(),
        fWide: true.into(),
    };

    let mut payload = vec![0u8; df_size + wide.len() * 2];
    unsafe {
        std::ptr::copy_nonoverlapping(
            &df as *const DROPFILES as *const u8,
            payload.as_mut_ptr(),
            df_size,
        );
        std::ptr::copy_nonoverlapping(
            wide.as_ptr() as *const u8,
            payload.as_mut_ptr().add(df_size),
            wide.len() * 2,
        );
    }

    let _guard = ClipboardGuard::open()?;
    unsafe {
        let _ = EmptyClipboard();
        set_global_bytes(CF_HDROP.0 as u32, &payload)?;
    }
    Ok(())
}
