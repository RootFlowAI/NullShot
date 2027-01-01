use crate::displays::{find_monitor_by_id, logical_point_to_physical};
use platform_api::{MediaDeviceInfo, PlatformError, PlatformResult};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::OnceLock;
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmFlush, DwmSetWindowAttribute};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_ENDPOINT_ID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
    MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK, MFCreateAttributes,
    MFEnumDeviceSources,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ, REG_VALUE_TYPE, RegCloseKey,
    RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumThreadWindows, FindWindowW, GWL_EXSTYLE, GetCursorPos, GetForegroundWindow, GetWindowLongW,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, HWND_NOTOPMOST,
    HWND_TOPMOST, PostMessageW, SW_HIDE, SW_RESTORE, SW_SHOW, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow, SetWindowDisplayAffinity, SetWindowLongW,
    SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE, SetCursorPos, WM_MOUSEWHEEL, WS_EX_APPWINDOW,
    WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT, WindowFromPoint,
};
use windows::core::{BOOL, PCWSTR, w};

static PREV_FOREGROUND_HWND: AtomicIsize = AtomicIsize::new(0);
static SINGLE_INSTANCE_MUTEX: OnceLock<isize> = OnceLock::new();

#[derive(Debug, Clone)]
struct ClickThroughPinSpec {
    hwnd: HWND,
    bar_x: f32,
    bar_y: f32,
    bar_w: f32,
    bar_h: f32,
}

thread_local! {
    static PIN_BARS: RefCell<HashMap<String, ClickThroughPinSpec>> = RefCell::new(HashMap::new());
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

// All egui windows belong to the UI thread. Reading titles of same-process windows
// on other threads can block indefinitely on wgpu's hidden device window.
fn ui_thread_windows() -> Vec<(HWND, String)> {
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let windows = unsafe { &mut *(lp.0 as *mut Vec<(HWND, String)>) };
        windows.push((hwnd, hwnd_title(hwnd)));
        BOOL(1)
    }
    let mut windows = Vec::new();
    let ptr = &mut windows as *mut _ as isize;
    let _ = unsafe { EnumThreadWindows(GetCurrentThreadId(), Some(cb), LPARAM(ptr)) };
    windows
}

fn find_own_window_by_title(target: &str) -> Option<HWND> {
    ui_thread_windows()
        .into_iter()
        .find(|(_, title)| title == target)
        .map(|(hwnd, _)| hwnd)
}

/// Move over the selected pane once when auto-scroll starts. Scroll controls
/// such as egui route wheel events by the actual hovered pane.
pub fn inject_scroll(logical_x: f32, logical_y: f32, delta_lines: i32) -> PlatformResult<()> {
    let (px, py) = logical_point_to_physical(logical_x, logical_y);
    let pt = POINT { x: px, y: py };
    let hwnd = unsafe { WindowFromPoint(pt) };
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if hwnd.is_invalid() || pid == unsafe { GetCurrentProcessId() } {
        return Err(PlatformError::CaptureFailed(
            "No target window found under scroll capture area".into(),
        ));
    }
    if delta_lines == 0 {
        return unsafe { SetCursorPos(px, py) }
            .map_err(|e| PlatformError::CaptureFailed(e.to_string()));
    }
    // One 120-unit detent moves about three lines on a default Windows desktop.
    let wheel_delta = (delta_lines * 3).clamp(-1200, 1200) as i16;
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
    let own = ui_thread_windows();
    let target_mon = display_id.and_then(|id| find_monitor_by_id(id).ok());

    for (hwnd, title) in own {
        unsafe {
            if title == "NullShot Capture" {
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
                || title == "NullShot 录屏中"
                || title == "NullShot 滚动截图"
            {
                let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
                if title == "NullShot Record Frame" {
                    apply_hwnd_transparent(hwnd, true);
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

// A queued egui visibility command runs after this frame, too late for BitBlt.
fn hide_before_capture(title: &str) {
    if let Some(hwnd) = find_own_window_by_title(title) {
        unsafe {
            let disabled = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&disabled as *const BOOL).cast(),
                std::mem::size_of::<BOOL>() as u32,
            );
            if ShowWindow(hwnd, SW_HIDE).as_bool() {
                let _ = DwmFlush();
                let _ = DwmFlush();
            }
        }
    }
}

pub fn save_previous_front_app() {
    hide_before_capture("NullShot Countdown");
    hide_before_capture("NullShot");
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
    hide_before_capture("NullShot Capture");
    let raw = PREV_FOREGROUND_HWND.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let hwnd = HWND(raw as *mut _);
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

pub fn hide_countdown_overlay() {
    hide_before_capture("NullShot Countdown");
}

pub fn start_file_drag(path: &std::path::Path) -> bool {
    use windows::Win32::System::Com::IDataObject;
    use windows::Win32::System::Ole::{DROPEFFECT_COPY, OleInitialize, OleUninitialize};
    use windows::Win32::UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName, SHDoDragDrop};

    let normalized: PathBuf = path.components().collect();
    let path = windows::core::HSTRING::from(normalized.as_os_str());
    unsafe {
        if OleInitialize(None).is_err() {
            return false;
        }
        let result = SHCreateItemFromParsingName::<_, _, IShellItem>(&path, None)
            .and_then(|item| item.BindToHandler::<_, IDataObject>(None, &BHID_DataObject))
            .and_then(|data| SHDoDragDrop(None, &data, None, DROPEFFECT_COPY));
        OleUninitialize();
        result.is_ok_and(|effect| effect == DROPEFFECT_COPY)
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

pub fn set_pin_window_click_through_bar(
    pin_title: &str,
    click_through: bool,
    bar_x: f32,
    bar_y: f32,
    bar_w: f32,
    bar_h: f32,
) {
    PIN_BARS.with_borrow_mut(|bars| bars.remove(pin_title));
    let Some(hwnd) = find_own_window_by_title(pin_title) else { return };
    if !click_through {
        apply_hwnd_transparent(hwnd, false);
        return;
    }
    let spec = ClickThroughPinSpec { hwnd, bar_x, bar_y, bar_w, bar_h };
    PIN_BARS.with_borrow_mut(|bars| bars.insert(pin_title.to_owned(), spec));
    pin_window_pointer_state(pin_title);
}

// Poll from the viewport's existing repaint timer. Style changes can dispatch
// synchronous window messages, so always make them on the owner thread.
pub fn pin_window_pointer_state(pin_title: &str) -> u8 {
    let Some(spec) = PIN_BARS.with_borrow(|bars| bars.get(pin_title).cloned()) else { return 0 };
    let mut point = POINT::default();
    let mut rect = RECT::default();
    unsafe {
        if GetCursorPos(&mut point).is_err() || GetWindowRect(spec.hwnd, &mut rect).is_err() {
            return 0;
        }
        let inside = point.x >= rect.left && point.x < rect.right
            && point.y >= rect.top && point.y < rect.bottom;
        if !inside || !ScreenToClient(spec.hwnd, &mut point).as_bool() {
            apply_hwnd_transparent(spec.hwnd, true);
            return 0;
        }
        let dpi = GetDpiForWindow(spec.hwnd);
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };
        let x = point.x as f32 / scale - spec.bar_x;
        let y = point.y as f32 / scale - spec.bar_y;
        let on_bar = (-3.0..=spec.bar_w + 3.0).contains(&x)
            && (-3.0..=spec.bar_h + 3.0).contains(&y);
        apply_hwnd_transparent(spec.hwnd, !on_bar);
        if on_bar { 2 } else { 1 }
    }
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
        let Ok(_media) = crate::recorder::MediaSession::start() else { return out };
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
        {
            return out;
        }

        let slice = std::slice::from_raw_parts_mut(sources_ptr, count as usize);
        for (idx, src_opt) in slice.iter_mut().enumerate() {
            let Some(src) = src_opt.take() else { continue };
            let name = read_mf_string(&src, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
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
            let id = read_mf_string(&src, id_key).unwrap_or_else(|| format!("mf_{idx}"));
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
