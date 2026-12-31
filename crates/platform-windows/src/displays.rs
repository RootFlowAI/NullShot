use platform_api::{DisplayInfo, PlatformError, PlatformResult};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use windows::Win32::Foundation::{LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
    MONITORINFO, MONITORINFOEXW, MonitorFromPoint,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI,
    SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{GetCursorPos, MONITORINFOF_PRIMARY};
use windows::core::BOOL;

/// Internal display metadata retaining both exact Win32 physical pixel rect and logical points.
#[derive(Debug, Clone)]
pub struct WinMonitor {
    pub info: DisplayInfo,
    pub phys_left: i32,
    pub phys_top: i32,
    pub phys_width: u32,
    pub phys_height: u32,
}

/// Enables Per-Monitor DPI Awareness V2 once at process startup so screen coordinates,
/// window snapping, and HiDPI Retina/4K captures are 100% pixel-accurate.
pub fn init_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

fn stable_monitor_id(device_name: &str, left: i32, top: i32) -> u32 {
    let mut h = DefaultHasher::new();
    device_name.hash(&mut h);
    left.hash(&mut h);
    top.hash(&mut h);
    let raw = (h.finish() & 0xFFFF_FFFF) as u32;
    if raw == 0 { 1 } else { raw }
}

fn monitor_scale(hmon: HMONITOR) -> f32 {
    let mut dpi_x: u32 = 96;
    let mut dpi_y: u32 = 96;
    let ok = unsafe { GetDpiForMonitor(hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    if ok.is_ok() && dpi_x > 0 {
        (dpi_x as f32 / 96.0).clamp(1.0, 4.0)
    } else {
        1.0
    }
}

fn read_monitor(hmon: HMONITOR) -> Option<WinMonitor> {
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let ok = unsafe { GetMonitorInfoW(hmon, &mut mi.monitorInfo as *mut MONITORINFO) };
    if !ok.as_bool() {
        return None;
    }
    let rc = mi.monitorInfo.rcMonitor;
    let phys_w = (rc.right - rc.left).max(1) as u32;
    let phys_h = (rc.bottom - rc.top).max(1) as u32;
    let scale = monitor_scale(hmon);
    let is_primary = (mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

    let nul = mi
        .szDevice
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(mi.szDevice.len());
    let dev_name = String::from_utf8_lossy(
        &String::from_utf16_lossy(&mi.szDevice[..nul])
            .into_bytes(),
    )
    .to_string();
    let clean_name = dev_name.trim_start_matches(r"\\.\").to_string();
    let id = stable_monitor_id(&clean_name, rc.left, rc.top);

    // Match winit's logical coordinate space on Windows (monitor position & size divided by its DPI scale).
    let info = DisplayInfo {
        id,
        name: if clean_name.is_empty() {
            format!("Display {id}")
        } else {
            clean_name
        },
        logical_x: rc.left as f32 / scale,
        logical_y: rc.top as f32 / scale,
        logical_width: phys_w as f32 / scale,
        logical_height: phys_h as f32 / scale,
        scale_factor: scale,
        is_primary,
    };

    Some(WinMonitor {
        info,
        phys_left: rc.left,
        phys_top: rc.top,
        phys_width: phys_w,
        phys_height: phys_h,
    })
}

unsafe extern "system" fn enum_monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let list = unsafe { &mut *(data.0 as *mut Vec<WinMonitor>) };
    if let Some(m) = read_monitor(hmon) {
        list.push(m);
    }
    BOOL(1)
}

pub fn enumerate_monitors() -> PlatformResult<Vec<WinMonitor>> {
    let mut monitors: Vec<WinMonitor> = Vec::new();
    let ptr = &mut monitors as *mut Vec<WinMonitor> as isize;
    let ok = unsafe { EnumDisplayMonitors(None, None, Some(enum_monitor_cb), LPARAM(ptr)) };
    if !ok.as_bool() && monitors.is_empty() {
        return Err(PlatformError::CaptureFailed(
            "EnumDisplayMonitors returned no displays".into(),
        ));
    }
    // Primary monitor first for predictable fallback ordering
    monitors.sort_by_key(|m| (!m.info.is_primary, m.phys_left, m.phys_top));
    Ok(monitors)
}

pub fn displays() -> PlatformResult<Vec<DisplayInfo>> {
    Ok(enumerate_monitors()?.into_iter().map(|m| m.info).collect())
}

pub fn find_monitor_by_id(display_id: u32) -> PlatformResult<WinMonitor> {
    let list = enumerate_monitors()?;
    if let Some(m) = list.iter().find(|m| m.info.id == display_id) {
        return Ok(m.clone());
    }
    list.into_iter()
        .next()
        .ok_or_else(|| PlatformError::CaptureFailed("No active displays found".into()))
}

pub fn cursor_display_id() -> Option<u32> {
    let mut pt = POINT::default();
    if unsafe { GetCursorPos(&mut pt) }.is_err() {
        return None;
    }
    let hmon = unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) };
    if hmon.is_invalid() {
        return None;
    }
    read_monitor(hmon).map(|m| m.info.id)
}

/// Converts a global logical point into virtual-desktop physical pixel coordinates.
pub fn logical_point_to_physical(logical_x: f32, logical_y: f32) -> (i32, i32) {
    if let Ok(monitors) = enumerate_monitors() {
        for m in &monitors {
            let d = &m.info;
            if logical_x >= d.logical_x - 1.0
                && logical_x <= d.logical_x + d.logical_width + 1.0
                && logical_y >= d.logical_y - 1.0
                && logical_y <= d.logical_y + d.logical_height + 1.0
            {
                let px = m.phys_left + ((logical_x - d.logical_x) * d.scale_factor).round() as i32;
                let py = m.phys_top + ((logical_y - d.logical_y) * d.scale_factor).round() as i32;
                return (px, py);
            }
        }
        if let Some(primary) = monitors.first() {
            let s = primary.info.scale_factor;
            return ((logical_x * s).round() as i32, (logical_y * s).round() as i32);
        }
    }
    (logical_x.round() as i32, logical_y.round() as i32)
}

/// Converts a physical Win32 `RECT` into logical `(x, y, width, height)` using the monitor
/// containing the rectangle's center.
pub fn physical_rect_to_logical(rc: RECT) -> (f32, f32, f32, f32) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let hmon = unsafe { MonitorFromPoint(POINT { x: cx, y: cy }, MONITOR_DEFAULTTONEAREST) };
    let scale = if hmon.is_invalid() {
        1.0
    } else {
        monitor_scale(hmon)
    };
    let w = (rc.right - rc.left).max(0) as f32 / scale;
    let h = (rc.bottom - rc.top).max(0) as f32 / scale;
    (rc.left as f32 / scale, rc.top as f32 / scale, w, h)
}
