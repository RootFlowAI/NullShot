use crate::displays::{find_monitor_by_id, logical_point_to_physical};
use platform_api::{MediaDeviceInfo, PlatformError, PlatformResult};
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_ENDPOINT_ID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MF_VERSION, MFCreateAttributes,
    MFEnumDeviceSources, MFSTARTUP_NOSOCKET, MFStartup,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST,
    HWND_TOPMOST, PostMessageW, SW_RESTORE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongW,
    SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, WM_MOUSEWHEEL, WS_EX_APPWINDOW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{BOOL, PCWSTR, w};

static PREV_FOREGROUND_HWND: AtomicIsize = AtomicIsize::new(0);
static SINGLE_INSTANCE_MUTEX: OnceLock<isize> = OnceLock::new();

#[derive(Debug, Clone)]
struct ClickThroughPinSpec {
    hwnd_raw: isize,
    bar_x: f32,
    bar_y: f32,
    bar_w: f32,
    bar_h: f32,
    pointer_state: u8, // 0 = outside, 1 = image click-through, 2 = interactive toolbar
    currently_transparent: bool,
}

static PIN_WATCH_MAP: OnceLock<Mutex<HashMap<String, ClickThroughPinSpec>>> = OnceLock::new();
static PIN_WATCH_THREAD_STARTED: AtomicBool = AtomicBool::new(false);

fn pin_watch_map() -> &'static Mutex<HashMap<String, ClickThroughPinSpec>> {
    PIN_WATCH_MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn to_wide_null(s: &str) -> Vec<u16> {
    let mut v: Vec<u16> = OsStr::new(s).encode_wide().collect();
    v.push(0);
    v
}

/// Single-instance guard: returns `true` if another NullShot instance is already running
/// (and wakes/restores its window cleanly so the new process can exit immediately).
pub fn activate_existing_instance() -> bool {
    unsafe {
        if let Ok(handle) = CreateMutexW(None, false, w!("Local\\NullShot_SingleInstance_v1")) {
            let already = GetLastError() == ERROR_ALREADY_EXISTS;
            if already {
                if let Ok(hwnd) = FindWindowW(None, w!("NullShot")) {
                    if !hwnd.is_invalid() {
                        let _ = ShowWindow(hwnd, SW_RESTORE);
                        let _ = ShowWindow(hwnd, SW_SHOW);
                        let _ = SetForegroundWindow(hwnd);
                    }
                }
                return true;
            }
            let _ = SINGLE_INSTANCE_MUTEX.set(handle.0 as isize);
        }
    }
    false
}

/// Returns `"zh"` if the Windows UI language is Chinese, otherwise `"en"`.
pub fn detect_windows_ui_lang() -> &'static str {
    // Primary language ID for Chinese (Simplified / Traditional) is 0x04.
    let lang_id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    if (lang_id & 0x03FF) == 0x04 {
        "zh"
    } else {
        "en"
    }
}

fn hwnd_title(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let n = GetWindowTextW(hwnd, &mut buf);
        if n <= 0 {
            return String::new();
        }
        String::from_utf16_lossy(&buf[..n as usize])
    }
}

fn enumerate_own_windows() -> Vec<(HWND, String)> {
    struct Ctx {
        self_pid: u32,
        out: Vec<(HWND, String)>,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lp.0 as *mut Ctx) };
        let mut pid: u32 = 0;
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
        }
        if pid == ctx.self_pid {
            ctx.out.push((hwnd, hwnd_title(hwnd)));
        }
        BOOL(1)
    }
    let mut ctx = Ctx {
        self_pid: unsafe { GetCurrentProcessId() },
        out: Vec::new(),
    };
    let ptr = &mut ctx as *mut Ctx as isize;
    let _ = unsafe { EnumWindows(Some(cb), LPARAM(ptr)) };
    ctx.out
}

fn find_own_window_by_title(target: &str) -> Option<HWND> {
    enumerate_own_windows()
        .into_iter()
        .find(|(_, title)| title == target)
        .map(|(hwnd, _)| hwnd)
}

/// Injects a smooth vertical wheel event directly into the target window under `(logical_x, logical_y)`
/// without moving or trapping the user's physical mouse cursor.
pub fn inject_scroll(logical_x: f32, logical_y: f32, delta_lines: i32) -> PlatformResult<()> {
    let (px, py) = logical_point_to_physical(logical_x, logical_y);
    let pt = POINT { x: px, y: py };
    let hwnd = unsafe { WindowFromPoint(pt) };
    if hwnd.is_invalid() {
        return Err(PlatformError::CaptureFailed(
            "No target window found under scroll capture area".into(),
        ));
    }
    // Scale 60Hz fine scroll deltas into Win32 WM_MOUSEWHEEL delta units (120 per detent)
    let wheel_delta = (delta_lines * 18).clamp(-1200, 1200) as i16;
    let wparam = WPARAM(((wheel_delta as u16 as usize) << 16) & 0xFFFF_0000);
    let lparam = LPARAM((((py as i16 as u16 as isize) << 16) | (px as i16 as u16 as isize)) as isize);
    unsafe {
        PostMessageW(Some(hwnd), WM_MOUSEWHEEL, wparam, lparam)
            .map_err(|e| PlatformError::CaptureFailed(format!("PostMessageW WM_MOUSEWHEEL failed: {e}")))?;
    }
    Ok(())
}

/// Enhances NullShot's overlay, recording frame, and floating HUD windows on Windows:
/// - Places `"NullShot Capture"` strictly topmost across the exact target monitor without taskbar clutter
/// - Sets `WDA_EXCLUDEFROMCAPTURE` on recording/scroll boundary frames & HUDs so DWM excludes them from capture
pub fn enhance_overlay_windows_for_display(display_id: Option<u32>) {
    let own = enumerate_own_windows();
    let target_mon = display_id.and_then(|id| find_monitor_by_id(id).ok());

    for (hwnd, title) in own {
        unsafe {
            if title == "NullShot Capture" {
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                let new_ex = (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
                if new_ex != ex {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, new_ex as i32);
                }
                if let Some(m) = &target_mon {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        m.phys_left,
                        m.phys_top,
                        m.phys_width as i32,
                        m.phys_height as i32,
                        SWP_FRAMECHANGED,
                    );
                } else {
                    let _ = SetWindowPos(
                        hwnd,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED,
                    );
                }
            } else if title == "NullShot Record Frame"
                || title == "NullShot Record HUD"
                || title == "NullShot Scroll HUD"
            {
                let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                let mut new_ex = (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
                if title == "NullShot Record Frame" {
                    new_ex |= WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0;
                }
                if new_ex != ex {
                    SetWindowLongW(hwnd, GWL_EXSTYLE, new_ex as i32);
                }
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

pub fn save_previous_front_app() {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_invalid() {
            return;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        if pid != 0 && pid != GetCurrentProcessId() {
            PREV_FOREGROUND_HWND.store(fg.0 as isize, Ordering::SeqCst);
        }
    }
}

pub fn restore_previous_front_app() {
    let raw = PREV_FOREGROUND_HWND.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let hwnd = HWND(raw as *mut _);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn activate_app() {
    if let Some(hwnd) = find_own_window_by_title("NullShot Capture")
        .or_else(|| find_own_window_by_title("NullShot"))
    {
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn show_main_window() {
    if let Some(hwnd) = find_own_window_by_title("NullShot") {
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn set_taskbar_icon_visible(visible: bool) {
    if let Some(hwnd) = find_own_window_by_title("NullShot") {
        unsafe {
            let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let new_ex = if visible {
                (ex | WS_EX_APPWINDOW.0) & !WS_EX_TOOLWINDOW.0
            } else {
                (ex | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0
            };
            if new_ex != ex {
                SetWindowLongW(hwnd, GWL_EXSTYLE, new_ex as i32);
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
    }
}

// ── Launch at Login (HKCU\Software\Microsoft\Windows\CurrentVersion\Run) ──

const RUN_SUBKEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("NullShot");

pub fn is_launch_at_login() -> bool {
    unsafe {
        let mut hkey = Default::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_QUERY_VALUE, &mut hkey).is_err() {
            return false;
        }
        let mut ty = REG_VALUE_TYPE::default();
        let mut cb: u32 = 0;
        let exists = RegQueryValueExW(hkey, RUN_VALUE, None, Some(&mut ty), None, Some(&mut cb))
            .is_ok()
            && cb > 2;
        let _ = RegCloseKey(hkey);
        exists
    }
}

pub fn set_launch_at_login(enabled: bool) -> PlatformResult<()> {
    unsafe {
        let mut hkey = Default::default();
        RegOpenKeyExW(HKEY_CURRENT_USER, RUN_SUBKEY, Some(0), KEY_SET_VALUE, &mut hkey)
            .ok()
            .map_err(|e| PlatformError::Io(std::io::Error::other(format!("RegOpenKeyExW failed: {e}"))))?;

        let res = if enabled {
            let exe = std::env::current_exe()?;
            let quoted = format!("\"{}\"", exe.display());
            let wide = to_wide_null(&quoted);
            let bytes = std::slice::from_raw_parts(
                wide.as_ptr() as *const u8,
                wide.len() * std::mem::size_of::<u16>(),
            );
            RegSetValueExW(hkey, RUN_VALUE, Some(0), REG_SZ, Some(bytes))
                .ok()
                .map_err(|e| PlatformError::Io(std::io::Error::other(format!("RegSetValueExW failed: {e}"))))
        } else {
            let _ = RegDeleteValueW(hkey, RUN_VALUE);
            Ok(())
        };
        let _ = RegCloseKey(hkey);
        res
    }
}

// ── Dynamic Per-Rect Click-Through Pin Windows (1:1 with macOS) ──────────

fn apply_hwnd_transparent(hwnd: HWND, transparent: bool) {
    unsafe {
        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        let new_ex = if transparent {
            ex | WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0
        } else {
            ex & !WS_EX_TRANSPARENT.0
        };
        if new_ex != ex {
            SetWindowLongW(hwnd, GWL_EXSTYLE, new_ex as i32);
        }
    }
}

fn ensure_pin_watcher_running() {
    if PIN_WATCH_THREAD_STARTED
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return;
    }
    std::thread::spawn(|| loop {
        std::thread::sleep(std::time::Duration::from_millis(28));
        let mut guard = match pin_watch_map().lock() {
            Ok(g) => g,
            Err(_) => continue,
        };
        if guard.is_empty() {
            continue;
        }
        let mut cur_pt = POINT::default();
        if unsafe { GetCursorPos(&mut cur_pt) }.is_err() {
            continue;
        }
        for spec in guard.values_mut() {
            let hwnd = HWND(spec.hwnd_raw as *mut _);
            let mut wr = RECT::default();
            if unsafe { GetWindowRect(hwnd, &mut wr) }.is_err() {
                spec.pointer_state = 0;
                continue;
            }
            let inside = cur_pt.x >= wr.left
                && cur_pt.x <= wr.right
                && cur_pt.y >= wr.top
                && cur_pt.y <= wr.bottom;
            if !inside {
                spec.pointer_state = 0;
                if !spec.currently_transparent {
                    apply_hwnd_transparent(hwnd, true);
                    spec.currently_transparent = true;
                }
                continue;
            }

            let mut client_pt = cur_pt;
            let _ = unsafe { ScreenToClient(hwnd, &mut client_pt) };
            let dpi = unsafe { GetDpiForWindow(hwnd) };
            let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
            let lx = client_pt.x as f32 / scale;
            let ly = client_pt.y as f32 / scale;

            let on_bar = spec.bar_w > 1.0
                && spec.bar_h > 1.0
                && lx >= spec.bar_x - 3.0
                && lx <= spec.bar_x + spec.bar_w + 3.0
                && ly >= spec.bar_y - 3.0
                && ly <= spec.bar_y + spec.bar_h + 3.0;

            if on_bar {
                spec.pointer_state = 2;
                if spec.currently_transparent {
                    apply_hwnd_transparent(hwnd, false);
                    spec.currently_transparent = false;
                }
            } else {
                spec.pointer_state = 1;
                if !spec.currently_transparent {
                    apply_hwnd_transparent(hwnd, true);
                    spec.currently_transparent = true;
                }
            }
        }
    });
}

pub fn set_pin_window_click_through_bar(
    pin_title: &str,
    click_through: bool,
    bar_x: f32,
    bar_y: f32,
    bar_w: f32,
    bar_h: f32,
) {
    let Some(hwnd) = find_own_window_by_title(pin_title) else {
        if !click_through {
            if let Ok(mut g) = pin_watch_map().lock() {
                g.remove(pin_title);
            }
        }
        return;
    };

    if !click_through {
        if let Ok(mut g) = pin_watch_map().lock() {
            g.remove(pin_title);
        }
        apply_hwnd_transparent(hwnd, false);
        return;
    }

    ensure_pin_watcher_running();
    apply_hwnd_transparent(hwnd, true);
    if let Ok(mut g) = pin_watch_map().lock() {
        g.insert(
            pin_title.to_string(),
            ClickThroughPinSpec {
                hwnd_raw: hwnd.0 as isize,
                bar_x,
                bar_y,
                bar_w,
                bar_h,
                pointer_state: 0,
                currently_transparent: true,
            },
        );
    }
}

pub fn pin_window_pointer_state(pin_title: &str) -> u8 {
    pin_watch_map()
        .lock()
        .ok()
        .and_then(|g| g.get(pin_title).map(|s| s.pointer_state))
        .unwrap_or(0)
}

// ── Async Non-Blocking Image Picker Above Topmost Overlay ─────────────────

pub fn pick_image_file_above_overlay(
    title: &str,
    on_done: Box<dyn FnOnce(Option<PathBuf>) + Send>,
) {
    let capture_hwnd = find_own_window_by_title("NullShot Capture").map(|h| h.0 as isize);
    if let Some(raw) = capture_hwnd {
        unsafe {
            let _ = SetWindowPos(
                HWND(raw as *mut _),
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }
    let title_owned = title.to_string();
    std::thread::spawn(move || {
        let picked = rfd::FileDialog::new()
            .set_title(&title_owned)
            .add_filter("Image", &["png", "jpg", "jpeg", "webp"])
            .pick_file();
        if let Some(raw) = capture_hwnd {
            unsafe {
                let _ = SetWindowPos(
                    HWND(raw as *mut _),
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
        }
        on_done(picked);
    });
}

// ── Media Foundation Microphone & Camera Enumeration ──────────────────────

fn enumerate_mf_devices(is_video: bool) -> Vec<MediaDeviceInfo> {
    let mut out = Vec::new();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).is_err() {
            return out;
        }
        let mut attrs_opt: Option<IMFAttributes> = None;
        if MFCreateAttributes(&mut attrs_opt, 1).is_err() {
            return out;
        }
        let Some(attrs) = attrs_opt else {
            return out;
        };
        let guid = if is_video {
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID
        } else {
            MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_GUID
        };
        if attrs
            .SetGUID(&MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, &guid)
            .is_err()
        {
            return out;
        }

        let mut sources_ptr = std::ptr::null_mut();
        let mut count: u32 = 0;
        if MFEnumDeviceSources(&attrs, &mut sources_ptr, &mut count).is_err()
            || sources_ptr.is_null()
            || count == 0
        {
            return out;
        }

        let slice = std::slice::from_raw_parts(sources_ptr, count as usize);
        for (idx, src_opt) in slice.iter().enumerate() {
            let Some(src) = src_opt.as_ref() else { continue };
            let name = read_mf_string(src, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                .unwrap_or_else(|| {
                    if is_video {
                        format!("Camera {}", idx + 1)
                    } else {
                        format!("Microphone {}", idx + 1)
                    }
                });
            let id_key = if is_video {
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK
            } else {
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_ENDPOINT_ID
            };
            let id = read_mf_string(src, id_key).unwrap_or_else(|| format!("mf_{idx}"));
            out.push(MediaDeviceInfo {
                id,
                name,
                is_default: idx == 0,
            });
        }
        windows::Win32::System::Com::CoTaskMemFree(Some(sources_ptr as *const _));
    }
    out
}

unsafe fn read_mf_string(
    attrs: &windows::Win32::Media::MediaFoundation::IMFActivate,
    key: &windows::core::GUID,
) -> Option<String> {
    let mut len: u32 = 0;
    if unsafe { attrs.GetStringLength(key) }.map(|l| len = l).is_err() || len == 0 {
        return None;
    }
    let mut buf = vec![0u16; (len as usize) + 1];
    let mut written: u32 = 0;
    if unsafe { attrs.GetString(key, &mut buf, Some(&mut written)) }.is_ok() {
        let actual = (written as usize).min(buf.len());
        let trimmed = buf[..actual]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(actual);
        let s = String::from_utf16_lossy(&buf[..trimmed]);
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

pub fn microphones() -> Vec<MediaDeviceInfo> {
    enumerate_mf_devices(false)
}

pub fn cameras() -> Vec<MediaDeviceInfo> {
    enumerate_mf_devices(true)
}
