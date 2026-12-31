use crate::displays::find_monitor_by_id;
use platform_api::{PlatformError, PlatformResult, RgbaImage};
use std::ffi::c_void;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleDC,
    CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, ReleaseDC, SRCCOPY,
    SelectObject,
};

/// Captures an exact virtual-desktop physical pixel rectangle into an `RgbaImage`.
/// NullShot's own overlay/HUD windows are configured with `WDA_EXCLUDEFROMCAPTURE`
/// so Windows DWM excludes them natively at the compositor level (0 flicker, 0 occlusion).
pub fn capture_physical_rect(
    phys_x: i32,
    phys_y: i32,
    width: u32,
    height: u32,
    scale_factor: f32,
) -> PlatformResult<RgbaImage> {
    let w = width.max(1);
    let h = height.max(1);

    unsafe {
        let screen_dc = GetDC(None);
        if screen_dc.is_invalid() {
            return Err(PlatformError::CaptureFailed("GetDC(NULL) failed".into()));
        }

        let mem_dc = CreateCompatibleDC(Some(screen_dc));
        if mem_dc.is_invalid() {
            let _ = ReleaseDC(None, screen_dc);
            return Err(PlatformError::CaptureFailed("CreateCompatibleDC failed".into()));
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                // Negative height produces a top-down DIB matching RgbaImage row order directly.
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: Default::default(),
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let hbmp = match CreateDIBSection(
            Some(mem_dc),
            &bmi,
            DIB_RGB_COLORS,
            &mut bits_ptr,
            None,
            0,
        ) {
            Ok(b) if !b.is_invalid() && !bits_ptr.is_null() => b,
            _ => {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return Err(PlatformError::CaptureFailed("CreateDIBSection failed".into()));
            }
        };

        let old_obj = SelectObject(mem_dc, hbmp.into());
        let blit_res = BitBlt(
            mem_dc,
            0,
            0,
            w as i32,
            h as i32,
            Some(screen_dc),
            phys_x,
            phys_y,
            SRCCOPY | CAPTUREBLT,
        );

        let pixel_bytes = (w as usize) * (h as usize) * 4;
        let mut rgba = vec![0u8; pixel_bytes];
        if blit_res.is_ok() {
            let src = std::slice::from_raw_parts(bits_ptr as *const u8, pixel_bytes);
            // Fast BGRA -> RGBA swizzle with opaque alpha (BitBlt leaves alpha byte as 0 on desktop GDI)
            for (dst_px, src_px) in rgba.chunks_exact_mut(4).zip(src.chunks_exact(4)) {
                dst_px[0] = src_px[2];
                dst_px[1] = src_px[1];
                dst_px[2] = src_px[0];
                dst_px[3] = 255;
            }
        }

        let _ = SelectObject(mem_dc, old_obj);
        let _ = DeleteObject(hbmp.into());
        let _ = DeleteDC(mem_dc);
        let _ = ReleaseDC(None, screen_dc);

        if let Err(e) = blit_res {
            return Err(PlatformError::CaptureFailed(format!("BitBlt failed: {e}")));
        }

        Ok(RgbaImage::new(w, h, rgba).with_scale(scale_factor))
    }
}

pub fn capture_display(display_id: u32) -> PlatformResult<RgbaImage> {
    let mon = find_monitor_by_id(display_id)?;
    capture_physical_rect(
        mon.phys_left,
        mon.phys_top,
        mon.phys_width,
        mon.phys_height,
        mon.info.scale_factor,
    )
}

pub fn capture_region(
    display_id: u32,
    logical_x: f32,
    logical_y: f32,
    logical_width: f32,
    logical_height: f32,
) -> PlatformResult<RgbaImage> {
    let mon = find_monitor_by_id(display_id)?;
    let s = mon.info.scale_factor.max(1.0);
    let rel_x = (logical_x * s).round() as i32;
    let rel_y = (logical_y * s).round() as i32;
    let phys_w = (logical_width * s).round().max(1.0) as u32;
    let phys_h = (logical_height * s).round().max(1.0) as u32;

    let max_x = mon.phys_left + mon.phys_width as i32;
    let max_y = mon.phys_top + mon.phys_height as i32;
    let x1 = (mon.phys_left + rel_x).clamp(mon.phys_left, max_x - 1);
    let y1 = (mon.phys_top + rel_y).clamp(mon.phys_top, max_y - 1);
    let x2 = (x1 + phys_w as i32).clamp(x1 + 1, max_x);
    let y2 = (y1 + phys_h as i32).clamp(y1 + 1, max_y);

    capture_physical_rect(x1, y1, (x2 - x1) as u32, (y2 - y1) as u32, s)
}
