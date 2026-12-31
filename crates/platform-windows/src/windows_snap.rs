use crate::displays::{logical_point_to_physical, physical_rect_to_logical};
use platform_api::{PlatformResult, WindowInfo};
use std::path::Path;
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Accessibility::{CUIAutomation, IUIAutomation};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, PWSTR};

fn window_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn process_app_name(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = vec![0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(handle);
        if ok.is_err() || len == 0 {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&full)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string()
    }
}

fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let res = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            std::mem::size_of::<u32>() as u32,
        )
    };
    res.is_ok() && cloaked != 0
}

fn extended_frame_rect(hwnd: HWND) -> Option<RECT> {
    let mut rc = RECT::default();
    let dwm = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            &mut rc as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        )
    };
    if dwm.is_ok() && rc.right > rc.left && rc.bottom > rc.top {
        return Some(rc);
    }
    if unsafe { GetWindowRect(hwnd, &mut rc) }.is_ok() && rc.right > rc.left && rc.bottom > rc.top {
        return Some(rc);
    }
    None
}

struct EnumWindowsCtx {
    self_pid: u32,
    out: Vec<WindowInfo>,
}

unsafe extern "system" fn enum_windows_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(lparam.0 as *mut EnumWindowsCtx) };
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            return BOOL(1);
        }
        if is_cloaked(hwnd) {
            return BOOL(1);
        }
        let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
            return BOOL(1);
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == 0 || pid == ctx.self_pid {
            return BOOL(1);
        }

        let Some(rc) = extended_frame_rect(hwnd) else {
            return BOOL(1);
        };
        let (lx, ly, lw, lh) = physical_rect_to_logical(rc);
        if lw < 24.0 || lh < 24.0 {
            return BOOL(1);
        }

        let title = window_title(hwnd);
        let app_name = process_app_name(pid);
        if title.is_empty() && app_name.is_empty() {
            return BOOL(1);
        }
        // Skip Windows Desktop / Program Manager shell canvas
        if title == "Program Manager" && app_name.eq_ignore_ascii_case("explorer") {
            return BOOL(1);
        }

        ctx.out.push(WindowInfo {
            id: (hwnd.0 as usize & 0xFFFF_FFFF) as u32,
            title,
            app_name,
            owner_pid: pid as i32,
            logical_x: lx,
            logical_y: ly,
            logical_width: lw,
            logical_height: lh,
            layer: 0,
        });
    }
    BOOL(1)
}

pub fn windows() -> PlatformResult<Vec<WindowInfo>> {
    let mut ctx = EnumWindowsCtx {
        self_pid: unsafe { GetCurrentProcessId() },
        out: Vec::new(),
    };
    let ptr = &mut ctx as *mut EnumWindowsCtx as isize;
    let _ = unsafe { EnumWindows(Some(enum_windows_cb), LPARAM(ptr)) };
    Ok(ctx.out)
}

fn uia_hierarchy_at_physical(px: i32, py: i32, target_pid: Option<i32>) -> Vec<(f32, f32, f32, f32)> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(uia): windows::core::Result<IUIAutomation> =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
        else {
            return Vec::new();
        };

        let Ok(mut elem) = uia.ElementFromPoint(POINT { x: px, y: py }) else {
            return Vec::new();
        };
        let Ok(walker) = uia.ControlViewWalker() else {
            return Vec::new();
        };

        let self_pid = GetCurrentProcessId() as i32;
        let mut chain: Vec<(f32, f32, f32, f32)> = Vec::new();
        for _ in 0..14 {
            let pid = elem.CurrentProcessId().unwrap_or(0);
            if pid == self_pid {
                break;
            }
            if let Some(want) = target_pid {
                if want > 0 && pid != want && !chain.is_empty() {
                    break;
                }
            }
            if let Ok(rc) = elem.CurrentBoundingRectangle() {
                if rc.right > rc.left && rc.bottom > rc.top {
                    let (lx, ly, lw, lh) = physical_rect_to_logical(rc);
                    if lw >= 12.0 && lh >= 12.0 {
                        let dup = chain.last().is_some_and(|&(px0, py0, pw0, ph0)| {
                            (px0 - lx).abs() < 2.0
                                && (py0 - ly).abs() < 2.0
                                && (pw0 - lw).abs() < 2.0
                                && (ph0 - lh).abs() < 2.0
                        });
                        if !dup {
                            chain.push((lx, ly, lw, lh));
                        }
                    }
                }
            }
            match walker.GetParentElement(&elem) {
                Ok(parent) => elem = parent,
                Err(_) => break,
            }
        }
        chain
    }
}

pub fn element_rect_at(logical_x: f32, logical_y: f32) -> Option<(f32, f32, f32, f32)> {
    let (px, py) = logical_point_to_physical(logical_x, logical_y);
    uia_hierarchy_at_physical(px, py, None).into_iter().next()
}

pub fn element_hierarchy_at(
    owner_pid: i32,
    logical_x: f32,
    logical_y: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let (px, py) = logical_point_to_physical(logical_x, logical_y);
    uia_hierarchy_at_physical(px, py, Some(owner_pid))
}
