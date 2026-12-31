#![cfg_attr(not(target_os = "macos"), allow(unused))]

use core_engine::export_gif_animation_timed;
use platform_api::{
    BarcodeResult, DisplayInfo, MediaDeviceInfo, OcrTextBlock, PlatformBackend, PlatformError,
    PlatformResult, RecordingConfig, RecordingFormat, RecordingStatus, RgbaImage, WindowInfo,
};
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::sync::Mutex;

#[cfg(target_os = "macos")]
mod ffi {
    use std::ffi::c_char;

    #[repr(C)]
    pub struct NsImageBuffer {
        pub data: *mut u8,
        pub len: usize,
        pub width: u32,
        pub height: u32,
        pub scale_factor: f32,
        pub error: *mut c_char,
    }

    #[repr(C)]
    pub struct NsLiveRedaction {
        pub x: i32,
        pub y: i32,
        pub width: u32,
        pub height: u32,
        pub r: u8,
        pub g: u8,
        pub b: u8,
        pub a: u8,
        pub fake_mosaic: bool,
    }

    #[repr(C)]
    pub struct NsRecordingStatus {
        pub is_recording: bool,
        pub is_paused: bool,
        pub elapsed_ms: u64,
        pub frames_written: u64,
    }

    #[repr(C)]
    pub struct NsGifFrame {
        pub rgba: *mut u8,
        pub width: u32,
        pub height: u32,
        pub delay_cs: u16,
    }

    #[repr(C)]
    pub struct NsGifCaptureResult {
        pub frames: *mut NsGifFrame,
        pub count: usize,
        pub error: *mut c_char,
    }

    unsafe extern "C" {
        pub fn ns_free_string(ptr: *mut c_char);
        pub fn ns_free_image_buffer(buf: NsImageBuffer);

        pub fn ns_check_screen_permission() -> bool;
        pub fn ns_request_screen_permission() -> bool;
        pub fn ns_check_accessibility_permission() -> bool;
        pub fn ns_request_accessibility_permission();
        pub fn ns_check_mic_permission() -> bool;
        pub fn ns_check_camera_permission() -> bool;

        pub fn ns_list_displays_json() -> *mut c_char;
        pub fn ns_cursor_display_id() -> u32;
        pub fn ns_list_windows_json() -> *mut c_char;
        pub fn ns_list_microphones_json() -> *mut c_char;
        pub fn ns_list_cameras_json() -> *mut c_char;
        pub fn ns_request_mic_permission();
        pub fn ns_request_camera_permission();

        pub fn ns_capture_display(display_id: u32) -> NsImageBuffer;
        pub fn ns_capture_region(
            display_id: u32,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        ) -> NsImageBuffer;

        pub fn ns_element_rect_at(
            x: f32,
            y: f32,
            out_x: *mut f32,
            out_y: *mut f32,
            out_w: *mut f32,
            out_h: *mut f32,
        ) -> bool;
        pub fn ns_element_hierarchy_at_json(owner_pid: i32, x: f32, y: f32) -> *mut c_char;

        pub fn ns_recognize_text_json(rgba: *const u8, width: u32, height: u32) -> *mut c_char;
        pub fn ns_recognize_text_fast_json(rgba: *const u8, width: u32, height: u32) -> *mut c_char;
        pub fn ns_detect_barcodes_json(rgba: *const u8, width: u32, height: u32) -> *mut c_char;

        pub fn ns_copy_png_to_clipboard(png_bytes: *const u8, len: usize) -> bool;
        pub fn ns_read_image_from_clipboard() -> NsImageBuffer;
        pub fn ns_copy_text_to_clipboard(utf8_text: *const c_char) -> bool;
        pub fn ns_copy_file_to_clipboard(file_path: *const c_char) -> bool;

        pub fn ns_inject_scroll(logical_x: f32, logical_y: f32, delta_lines: i32) -> bool;

        pub fn ns_start_mp4_recording(
            display_id: u32,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            fps: u32,
            capture_audio: bool,
            capture_mic: bool,
            mic_device_id: *const c_char,
            capture_camera: bool,
            camera_device_id: *const c_char,
            camera_pip_scale: f32,
            show_cursor: bool,
            show_mouse_clicks: bool,
            show_keystrokes: bool,
            output_path: *const c_char,
            redactions: *const NsLiveRedaction,
            redaction_count: usize,
            watermark_rgba: *const u8,
            watermark_w: u32,
            watermark_h: u32,
        ) -> *mut c_char;
        pub fn ns_pause_mp4_recording() -> bool;
        pub fn ns_resume_mp4_recording() -> bool;
        pub fn ns_stop_mp4_recording() -> *mut c_char;
        pub fn ns_mp4_recording_status() -> NsRecordingStatus;

        pub fn ns_start_gif_recording(
            display_id: u32,
            x: f32,
            y: f32,
            w: f32,
            h: f32,
            fps: u32,
            capture_camera: bool,
            camera_device_id: *const c_char,
            camera_pip_scale: f32,
            show_cursor: bool,
            show_mouse_clicks: bool,
            show_keystrokes: bool,
            redactions: *const NsLiveRedaction,
            redaction_count: usize,
            watermark_rgba: *const u8,
            watermark_w: u32,
            watermark_h: u32,
        ) -> *mut c_char;
        pub fn ns_pause_gif_recording() -> bool;
        pub fn ns_resume_gif_recording() -> bool;
        pub fn ns_stop_gif_recording() -> NsGifCaptureResult;
        pub fn ns_free_gif_capture_result(res: NsGifCaptureResult);
        pub fn ns_gif_recording_status() -> NsRecordingStatus;

        pub fn ns_enhance_overlay_windows();
        pub fn ns_enhance_overlay_windows_for_display(display_id: u32);
        pub fn ns_activate_app();
        pub fn ns_save_previous_front_app();
        pub fn ns_restore_previous_front_app();
        pub fn ns_show_main_window();
        pub fn ns_set_dock_icon_visible(visible: bool);
        pub fn ns_is_launch_at_login() -> bool;
        pub fn ns_set_launch_at_login(enabled: bool) -> bool;
        pub fn ns_activate_existing_instance() -> bool;
        pub fn ns_set_pin_window_click_through(title: *const c_char, click_through: bool);
        pub fn ns_set_pin_window_click_through_rect(
            title: *const c_char,
            click_through: bool,
            bar_x: f32,
            bar_y: f32,
            bar_w: f32,
            bar_h: f32,
        );
        pub fn ns_pin_window_pointer_state(title: *const c_char) -> u8;
        pub fn ns_start_file_drag(file_path: *const c_char) -> bool;
        pub fn ns_register_reopen_callback(cb: extern "C" fn());

        pub fn ns_show_scroll_panels(
            global_x: f32,
            global_y: f32,
            logical_w: f32,
            logical_h: f32,
            auto_scroll: bool,
            on_action: extern "C" fn(u8),
        );
        pub fn ns_update_scroll_panels(
            width: u32,
            total_height: u32,
            frames: u32,
            status: *const c_char,
            auto_scroll: bool,
        );
        pub fn ns_hide_scroll_panels();

        pub fn ns_show_countdown_overlay(
            global_x: f32,
            global_y: f32,
            logical_w: f32,
            logical_h: f32,
            seconds_left: u8,
            label: *const c_char,
        );
        pub fn ns_hide_countdown_overlay();

        pub fn ns_show_recording_panels(
            global_x: f32,
            global_y: f32,
            logical_w: f32,
            logical_h: f32,
            format_label: *const c_char,
            live_redaction_count: u32,
            has_watermark: bool,
            on_action: extern "C" fn(u8),
        );
        pub fn ns_update_recording_panels(elapsed_ms: u64, frames_written: u64, is_paused: bool);
        pub fn ns_hide_recording_panels();
        pub fn ns_show_recording_done_panel(
            file_path: *const c_char,
            format_label: *const c_char,
            elapsed_ms: u64,
        );
        pub fn ns_set_ui_language(is_english: bool);
        pub fn ns_set_ui_appearance(mode: u8);
        pub fn ns_pick_image_file_above_overlay(
            title: *const c_char,
            on_done: extern "C" fn(*const c_char),
        );
    }
}

/// Crisp 2x2 box-average downsampler for Retina screenshots (>1600px) before Apple Vision OCR.
/// Preserves thin 1px CJK strokes much better than nearest-neighbor while cutting Vision pixels 4x.
#[cfg(target_os = "macos")]
fn downscale_2x_box(image: &RgbaImage) -> RgbaImage {
    let nw = (image.width / 2).max(1);
    let nh = (image.height / 2).max(1);
    let mut down = vec![0u8; (nw as usize) * (nh as usize) * 4];
    let src_w = image.width as usize;
    let src_h = image.height as usize;
    let src_stride = src_w * 4;
    let dst_stride = (nw as usize) * 4;
    let px = &image.pixels;

    for y in 0..nh as usize {
        let sy0 = (y * 2) * src_stride;
        let sy1 = ((y * 2 + 1).min(src_h - 1)) * src_stride;
        let dy = y * dst_stride;
        for x in 0..nw as usize {
            let sx0 = (x * 2) * 4;
            let sx1 = ((x * 2 + 1).min(src_w - 1)) * 4;
            let a = sy0 + sx0;
            let b = sy0 + sx1;
            let c = sy1 + sx0;
            let d = sy1 + sx1;
            let dst = dy + x * 4;
            for ch in 0..4 {
                let sum = px[a + ch] as u32
                    + px[b + ch] as u32
                    + px[c + ch] as u32
                    + px[d + ch] as u32
                    + 2;
                down[dst + ch] = (sum >> 2) as u8;
            }
        }
    }
    RgbaImage::new(nw, nh, down)
}

struct GifSession {
    output_path: PathBuf,
}

pub struct MacOsPlatform {
    active_mp4_path: Mutex<Option<PathBuf>>,
    gif_session: Mutex<Option<GifSession>>,
}

impl Default for MacOsPlatform {
    fn default() -> Self {
        Self::new()
    }
}

/// Checks if another NullShot instance is already running; if so, activates it and returns true.
#[cfg(target_os = "macos")]
pub fn activate_existing_instance() -> bool {
    unsafe { ffi::ns_activate_existing_instance() }
}

impl MacOsPlatform {
    pub fn new() -> Self {
        Self {
            active_mp4_path: Mutex::new(None),
            gif_session: Mutex::new(None),
        }
    }

    #[cfg(target_os = "macos")]
    fn take_c_string(ptr: *mut std::ffi::c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let s = unsafe { CStr::from_ptr(ptr).to_string_lossy().into_owned() };
        unsafe { ffi::ns_free_string(ptr) };
        Some(s)
    }

    #[cfg(target_os = "macos")]
    fn take_image_buffer(buf: ffi::NsImageBuffer) -> PlatformResult<RgbaImage> {
        if !buf.error.is_null() {
            let msg = unsafe { CStr::from_ptr(buf.error).to_string_lossy().into_owned() };
            unsafe { ffi::ns_free_image_buffer(buf) };
            return Err(PlatformError::CaptureFailed(msg));
        }
        if buf.data.is_null() || buf.len == 0 {
            unsafe { ffi::ns_free_image_buffer(buf) };
            return Err(PlatformError::CaptureFailed("empty capture buffer".into()));
        }
        let pixels = unsafe { std::slice::from_raw_parts(buf.data, buf.len).to_vec() };
        let w = buf.width;
        let h = buf.height;
        let scale = buf.scale_factor;
        unsafe { ffi::ns_free_image_buffer(buf) };
        Ok(RgbaImage::new(w, h, pixels).with_scale(scale))
    }
}

#[cfg(target_os = "macos")]
impl PlatformBackend for MacOsPlatform {
    fn platform_name(&self) -> &'static str {
        "macOS (ScreenCaptureKit + Apple Vision + VideoToolbox)"
    }

    fn check_screen_permission(&self) -> bool {
        unsafe { ffi::ns_check_screen_permission() }
    }

    fn request_screen_permission(&self) -> bool {
        unsafe { ffi::ns_request_screen_permission() }
    }

    fn check_accessibility_permission(&self) -> bool {
        unsafe { ffi::ns_check_accessibility_permission() }
    }

    fn request_accessibility_permission(&self) {
        unsafe { ffi::ns_request_accessibility_permission() };
    }

    fn check_microphone_permission(&self) -> bool {
        unsafe { ffi::ns_check_mic_permission() }
    }

    fn check_camera_permission(&self) -> bool {
        unsafe { ffi::ns_check_camera_permission() }
    }

    fn displays(&self) -> PlatformResult<Vec<DisplayInfo>> {
        let json = Self::take_c_string(unsafe { ffi::ns_list_displays_json() }).unwrap_or_default();
        serde_json::from_str(&json).map_err(|e| PlatformError::CaptureFailed(e.to_string()))
    }

    fn cursor_display_id(&self) -> Option<u32> {
        let id = unsafe { ffi::ns_cursor_display_id() };
        if id != 0 { Some(id) } else { None }
    }

    fn windows(&self) -> PlatformResult<Vec<WindowInfo>> {
        let json = Self::take_c_string(unsafe { ffi::ns_list_windows_json() }).unwrap_or_default();
        serde_json::from_str(&json).map_err(|e| PlatformError::CaptureFailed(e.to_string()))
    }

    fn capture_display(&self, display_id: u32) -> PlatformResult<RgbaImage> {
        let buf = unsafe { ffi::ns_capture_display(display_id) };
        Self::take_image_buffer(buf)
    }

    fn capture_region(
        &self,
        display_id: u32,
        logical_x: f32,
        logical_y: f32,
        logical_width: f32,
        logical_height: f32,
    ) -> PlatformResult<RgbaImage> {
        let buf = unsafe {
            ffi::ns_capture_region(
                display_id,
                logical_x,
                logical_y,
                logical_width,
                logical_height,
            )
        };
        Self::take_image_buffer(buf)
    }

    fn element_rect_at(&self, logical_x: f32, logical_y: f32) -> Option<(f32, f32, f32, f32)> {
        let mut x = 0.0;
        let mut y = 0.0;
        let mut w = 0.0;
        let mut h = 0.0;
        let ok = unsafe { ffi::ns_element_rect_at(logical_x, logical_y, &mut x, &mut y, &mut w, &mut h) };
        if ok {
            Some((x, y, w, h))
        } else {
            None
        }
    }

    fn element_hierarchy_at(
        &self,
        owner_pid: i32,
        logical_x: f32,
        logical_y: f32,
    ) -> Vec<(f32, f32, f32, f32)> {
        #[derive(serde::Deserialize)]
        struct AxRect {
            x: f32,
            y: f32,
            w: f32,
            h: f32,
        }
        let Some(json) =
            Self::take_c_string(unsafe { ffi::ns_element_hierarchy_at_json(owner_pid, logical_x, logical_y) })
        else {
            return Vec::new();
        };
        serde_json::from_str::<Vec<AxRect>>(&json)
            .unwrap_or_default()
            .into_iter()
            .map(|r| (r.x, r.y, r.w, r.h))
            .collect()
    }

    fn recognize_text(&self, image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        // Smart 2x box-average downscale for large Retina captures (>1600px):
        // cuts pixel count 4x for Vision ANE while preserving crisp 1px CJK strokes!
        let (work_img, factor) = if image.width > 1600 || image.height > 1600 {
            (downscale_2x_box(image), 2u32)
        } else {
            (image.clone(), 1u32)
        };

        let json = Self::take_c_string(unsafe {
            ffi::ns_recognize_text_json(
                work_img.pixels.as_ptr(),
                work_img.width,
                work_img.height,
            )
        })
        .unwrap_or_else(|| "[]".into());

        let mut blocks: Vec<OcrTextBlock> =
            serde_json::from_str(&json).map_err(|e| PlatformError::OcrFailed(e.to_string()))?;
        if factor > 1 {
            for b in &mut blocks {
                b.rect.x *= factor as i32;
                b.rect.y *= factor as i32;
                b.rect.width *= factor;
                b.rect.height *= factor;
                for s in &mut b.spans {
                    s.rect.x *= factor as i32;
                    s.rect.y *= factor as i32;
                    s.rect.width *= factor;
                    s.rect.height *= factor;
                }
            }
        }
        Ok(blocks)
    }

    fn recognize_text_fast(&self, image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        // Fast 2x box downscale for large Retina captures (>1600px) -> 4x fewer pixels for Vision ANE
        let (work_img, factor) = if image.width > 1600 || image.height > 1600 {
            (downscale_2x_box(image), 2u32)
        } else {
            (image.clone(), 1u32)
        };

        let json = Self::take_c_string(unsafe {
            ffi::ns_recognize_text_fast_json(
                work_img.pixels.as_ptr(),
                work_img.width,
                work_img.height,
            )
        })
        .unwrap_or_else(|| "[]".into());

        let mut blocks: Vec<OcrTextBlock> =
            serde_json::from_str(&json).map_err(|e| PlatformError::OcrFailed(e.to_string()))?;
        if factor > 1 {
            for b in &mut blocks {
                b.rect.x *= factor as i32;
                b.rect.y *= factor as i32;
                b.rect.width *= factor;
                b.rect.height *= factor;
                for s in &mut b.spans {
                    s.rect.x *= factor as i32;
                    s.rect.y *= factor as i32;
                    s.rect.width *= factor;
                    s.rect.height *= factor;
                }
            }
        }
        Ok(blocks)
    }

    fn detect_barcodes(&self, image: &RgbaImage) -> PlatformResult<Vec<BarcodeResult>> {
        let json = Self::take_c_string(unsafe {
            ffi::ns_detect_barcodes_json(image.pixels.as_ptr(), image.width, image.height)
        })
        .unwrap_or_else(|| "[]".into());
        serde_json::from_str(&json).map_err(|e| PlatformError::OcrFailed(e.to_string()))
    }

    fn copy_image_to_clipboard(&self, png_bytes: &[u8]) -> PlatformResult<()> {
        let ok = unsafe { ffi::ns_copy_png_to_clipboard(png_bytes.as_ptr(), png_bytes.len()) };
        if ok {
            Ok(())
        } else {
            Err(PlatformError::ClipboardFailed(
                "failed to write PNG to NSPasteboard".into(),
            ))
        }
    }

    fn copy_text_to_clipboard(&self, text: &str) -> PlatformResult<()> {
        let cstr = CString::new(text)
            .map_err(|e| PlatformError::ClipboardFailed(e.to_string()))?;
        let ok = unsafe { ffi::ns_copy_text_to_clipboard(cstr.as_ptr()) };
        if ok {
            Ok(())
        } else {
            Err(PlatformError::ClipboardFailed(
                "failed to write text to NSPasteboard".into(),
            ))
        }
    }

    fn inject_scroll(&self, logical_x: f32, logical_y: f32, delta_lines: i32) -> PlatformResult<()> {
        let ok = unsafe { ffi::ns_inject_scroll(logical_x, logical_y, delta_lines) };
        if ok {
            Ok(())
        } else {
            Err(PlatformError::CaptureFailed(
                "failed to inject CGEvent scroll".into(),
            ))
        }
    }

    fn microphones(&self) -> Vec<MediaDeviceInfo> {
        let json = Self::take_c_string(unsafe { ffi::ns_list_microphones_json() })
            .unwrap_or_else(|| "[]".into());
        serde_json::from_str(&json).unwrap_or_default()
    }

    fn cameras(&self) -> Vec<MediaDeviceInfo> {
        let json = Self::take_c_string(unsafe { ffi::ns_list_cameras_json() })
            .unwrap_or_else(|| "[]".into());
        serde_json::from_str(&json).unwrap_or_default()
    }

    fn request_microphone_permission(&self) {
        unsafe { ffi::ns_request_mic_permission() };
    }

    fn request_camera_permission(&self) {
        unsafe { ffi::ns_request_camera_permission() };
    }

    fn start_recording(&self, config: RecordingConfig) -> PlatformResult<()> {
        match config.format {
            RecordingFormat::Mp4 => {
                let c_path = CString::new(config.output_path.to_string_lossy().as_ref())
                    .map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
                let c_mic = config
                    .microphone_device_id
                    .as_deref()
                    .and_then(|s| CString::new(s).ok());
                let c_cam = config
                    .camera_device_id
                    .as_deref()
                    .and_then(|s| CString::new(s).ok());
                let c_redactions: Vec<ffi::NsLiveRedaction> = config
                    .live_redactions
                    .iter()
                    .map(|z| ffi::NsLiveRedaction {
                        x: z.rect.x,
                        y: z.rect.y,
                        width: z.rect.width,
                        height: z.rect.height,
                        r: z.rgba[0],
                        g: z.rgba[1],
                        b: z.rgba[2],
                        a: z.rgba[3],
                        fake_mosaic: z.fake_mosaic,
                    })
                    .collect();

                let (wm_ptr, wm_w, wm_h) = match &config.watermark_overlay {
                    Some(wm) if wm.width > 0 && wm.height > 0 => {
                        (wm.pixels.as_ptr(), wm.width, wm.height)
                    }
                    _ => (std::ptr::null(), 0u32, 0u32),
                };

                let err_ptr = unsafe {
                    ffi::ns_start_mp4_recording(
                        config.display_id,
                        config.logical_x,
                        config.logical_y,
                        config.logical_width,
                        config.logical_height,
                        config.fps,
                        config.capture_system_audio,
                        config.capture_microphone,
                        c_mic.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                        config.capture_camera,
                        c_cam.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                        config.camera_pip_scale,
                        config.show_cursor,
                        config.show_mouse_clicks,
                        config.show_keystrokes,
                        c_path.as_ptr(),
                        if c_redactions.is_empty() {
                            std::ptr::null()
                        } else {
                            c_redactions.as_ptr()
                        },
                        c_redactions.len(),
                        wm_ptr,
                        wm_w,
                        wm_h,
                    )
                };
                if let Some(err_msg) = Self::take_c_string(err_ptr) {
                    return Err(PlatformError::RecordingFailed(err_msg));
                }
                *self.active_mp4_path.lock().unwrap() = Some(config.output_path);
                Ok(())
            }
            RecordingFormat::Gif => {
                let mut guard = self.gif_session.lock().unwrap();
                if guard.is_some() {
                    return Err(PlatformError::RecordingFailed(
                        "GIF recording already active".into(),
                    ));
                }
                let c_redactions: Vec<ffi::NsLiveRedaction> = config
                    .live_redactions
                    .iter()
                    .map(|z| ffi::NsLiveRedaction {
                        x: z.rect.x,
                        y: z.rect.y,
                        width: z.rect.width,
                        height: z.rect.height,
                        r: z.rgba[0],
                        g: z.rgba[1],
                        b: z.rgba[2],
                        a: z.rgba[3],
                        fake_mosaic: z.fake_mosaic,
                    })
                    .collect();
                let (wm_ptr, wm_w, wm_h) = match &config.watermark_overlay {
                    Some(wm) if wm.width > 0 && wm.height > 0 => {
                        (wm.pixels.as_ptr(), wm.width, wm.height)
                    }
                    _ => (std::ptr::null(), 0u32, 0u32),
                };

                let c_cam = config
                    .camera_device_id
                    .as_deref()
                    .and_then(|s| CString::new(s).ok());
                let err_ptr = unsafe {
                    ffi::ns_start_gif_recording(
                        config.display_id,
                        config.logical_x,
                        config.logical_y,
                        config.logical_width,
                        config.logical_height,
                        config.fps.min(15),
                        config.capture_camera,
                        c_cam.as_ref().map_or(std::ptr::null(), |c| c.as_ptr()),
                        config.camera_pip_scale,
                        config.show_cursor,
                        config.show_mouse_clicks,
                        config.show_keystrokes,
                        if c_redactions.is_empty() {
                            std::ptr::null()
                        } else {
                            c_redactions.as_ptr()
                        },
                        c_redactions.len(),
                        wm_ptr,
                        wm_w,
                        wm_h,
                    )
                };
                if let Some(err_msg) = Self::take_c_string(err_ptr) {
                    return Err(PlatformError::RecordingFailed(err_msg));
                }
                *guard = Some(GifSession {
                    output_path: config.output_path,
                });
                Ok(())
            }
        }
    }

    fn pause_recording(&self) -> PlatformResult<()> {
        if self.gif_session.lock().unwrap().is_some() {
            unsafe { ffi::ns_pause_gif_recording() };
            return Ok(());
        }
        unsafe { ffi::ns_pause_mp4_recording() };
        Ok(())
    }

    fn resume_recording(&self) -> PlatformResult<()> {
        if self.gif_session.lock().unwrap().is_some() {
            unsafe { ffi::ns_resume_gif_recording() };
            return Ok(());
        }
        unsafe { ffi::ns_resume_mp4_recording() };
        Ok(())
    }

    fn stop_recording(&self) -> PlatformResult<PathBuf> {
        if let Some(gif) = self.gif_session.lock().unwrap().take() {
            let res = unsafe { ffi::ns_stop_gif_recording() };
            if !res.error.is_null() {
                let err_msg = unsafe { CStr::from_ptr(res.error).to_string_lossy().into_owned() };
                unsafe { ffi::ns_free_gif_capture_result(res) };
                return Err(PlatformError::RecordingFailed(err_msg));
            }
            let mut frames: Vec<(RgbaImage, u16)> = Vec::with_capacity(res.count);
            if !res.frames.is_null() && res.count > 0 {
                let slice = unsafe { std::slice::from_raw_parts(res.frames, res.count) };
                for f in slice {
                    if !f.rgba.is_null() && f.width > 0 && f.height > 0 {
                        let byte_len = (f.width as usize) * (f.height as usize) * 4;
                        let pixels = unsafe { std::slice::from_raw_parts(f.rgba, byte_len) }.to_vec();
                        frames.push((RgbaImage::new(f.width, f.height, pixels), f.delay_cs));
                    }
                }
            }
            unsafe { ffi::ns_free_gif_capture_result(res) };

            let gif_bytes = export_gif_animation_timed(&frames, 840)
                .map_err(|e| PlatformError::RecordingFailed(e.to_string()))?;
            std::fs::write(&gif.output_path, gif_bytes)?;
            return Ok(gif.output_path);
        }

        let path_opt = Self::take_c_string(unsafe { ffi::ns_stop_mp4_recording() });
        let fallback = self.active_mp4_path.lock().unwrap().take();
        path_opt
            .map(PathBuf::from)
            .or(fallback)
            .ok_or_else(|| PlatformError::RecordingFailed("no active recording".into()))
    }

    fn recording_status(&self) -> RecordingStatus {
        if let Some(gif) = self.gif_session.lock().unwrap().as_ref() {
            let st = unsafe { ffi::ns_gif_recording_status() };
            return RecordingStatus {
                is_recording: st.is_recording,
                is_paused: st.is_paused,
                elapsed_ms: st.elapsed_ms,
                frames_written: st.frames_written,
                output_path: Some(gif.output_path.clone()),
            };
        }

        let st = unsafe { ffi::ns_mp4_recording_status() };
        RecordingStatus {
            is_recording: st.is_recording,
            is_paused: st.is_paused,
            elapsed_ms: st.elapsed_ms,
            frames_written: st.frames_written,
            output_path: self.active_mp4_path.lock().unwrap().clone(),
        }
    }

    fn enhance_overlay_windows(&self) {
        unsafe { ffi::ns_enhance_overlay_windows() };
    }

    fn enhance_overlay_windows_for_display(&self, display_id: u32) {
        unsafe { ffi::ns_enhance_overlay_windows_for_display(display_id) };
    }

    fn activate_app(&self) {
        unsafe { ffi::ns_activate_app() };
    }

    fn save_previous_front_app(&self) {
        unsafe { ffi::ns_save_previous_front_app() };
    }

    fn restore_previous_front_app(&self) {
        unsafe { ffi::ns_restore_previous_front_app() };
    }

    fn show_main_window(&self) {
        unsafe { ffi::ns_show_main_window() };
    }

    fn set_dock_icon_visible(&self, visible: bool) {
        unsafe { ffi::ns_set_dock_icon_visible(visible) };
    }

    fn set_ui_language(&self, is_english: bool) {
        unsafe { ffi::ns_set_ui_language(is_english) };
    }

    fn set_ui_appearance(&self, mode: u8) {
        unsafe { ffi::ns_set_ui_appearance(mode) };
    }

    fn pick_image_file_above_overlay(
        &self,
        title: &str,
        on_done: Box<dyn FnOnce(Option<std::path::PathBuf>) + Send>,
    ) {
        static PICK_HANDLER: std::sync::OnceLock<
            Mutex<Option<Box<dyn FnOnce(Option<std::path::PathBuf>) + Send>>>,
        > = std::sync::OnceLock::new();
        let slot = PICK_HANDLER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = Some(on_done);

        extern "C" fn trampoline(path_ptr: *const std::ffi::c_char) {
            let picked = if path_ptr.is_null() {
                None
            } else {
                unsafe { CStr::from_ptr(path_ptr) }
                    .to_str()
                    .ok()
                    .filter(|s| !s.is_empty())
                    .map(std::path::PathBuf::from)
            };
            if let Some(slot) = PICK_HANDLER.get() {
                let cb = slot.lock().ok().and_then(|mut g| g.take());
                if let Some(cb) = cb {
                    cb(picked);
                }
            }
        }

        if let Ok(c) = CString::new(title) {
            unsafe { ffi::ns_pick_image_file_above_overlay(c.as_ptr(), trampoline) };
        }
    }

    fn is_launch_at_login(&self) -> bool {
        unsafe { ffi::ns_is_launch_at_login() }
    }

    fn set_launch_at_login(&self, enabled: bool) -> PlatformResult<()> {
        let ok = unsafe { ffi::ns_set_launch_at_login(enabled) };
        if ok {
            Ok(())
        } else {
            Err(PlatformError::Unsupported(
                "failed to update macOS Launch at Login setting".into(),
            ))
        }
    }

    fn read_image_from_clipboard(&self) -> PlatformResult<RgbaImage> {
        let buf = unsafe { ffi::ns_read_image_from_clipboard() };
        Self::take_image_buffer(buf)
    }

    fn set_pin_window_click_through(&self, pin_title: &str, click_through: bool) {
        if let Ok(c) = CString::new(pin_title) {
            unsafe { ffi::ns_set_pin_window_click_through(c.as_ptr(), click_through) };
        }
    }

    fn set_pin_window_click_through_bar(
        &self,
        pin_title: &str,
        click_through: bool,
        bar_x: f32,
        bar_y: f32,
        bar_w: f32,
        bar_h: f32,
    ) {
        if let Ok(c) = CString::new(pin_title) {
            unsafe {
                ffi::ns_set_pin_window_click_through_rect(
                    c.as_ptr(),
                    click_through,
                    bar_x,
                    bar_y,
                    bar_w,
                    bar_h,
                )
            };
        }
    }

    fn pin_window_pointer_state(&self, pin_title: &str) -> u8 {
        if let Ok(c) = CString::new(pin_title) {
            unsafe { ffi::ns_pin_window_pointer_state(c.as_ptr()) }
        } else {
            0
        }
    }

    fn start_file_drag(&self, path: &std::path::Path) -> bool {
        let Ok(c) = CString::new(path.to_string_lossy().as_ref()) else {
            return false;
        };
        unsafe { ffi::ns_start_file_drag(c.as_ptr()) }
    }

    fn show_native_scroll_hud(
        &self,
        global_x: f32,
        global_y: f32,
        logical_w: f32,
        logical_h: f32,
        auto_scroll: bool,
        on_action: Box<dyn Fn(u8) + Send + Sync>,
    ) -> bool {
        static SCROLL_HUD_HANDLER: std::sync::OnceLock<Mutex<Option<Box<dyn Fn(u8) + Send + Sync>>>> =
            std::sync::OnceLock::new();
        let slot = SCROLL_HUD_HANDLER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = Some(on_action);

        extern "C" fn trampoline(action: u8) {
            if let Some(slot) = SCROLL_HUD_HANDLER.get() {
                if let Ok(guard) = slot.lock() {
                    if let Some(cb) = guard.as_ref() {
                        cb(action);
                    }
                }
            }
        }
        unsafe {
            ffi::ns_show_scroll_panels(
                global_x,
                global_y,
                logical_w,
                logical_h,
                auto_scroll,
                trampoline,
            );
        }
        true
    }

    fn update_native_scroll_hud(
        &self,
        width: u32,
        total_height: u32,
        frames: u32,
        status: &str,
        auto_scroll: bool,
    ) {
        if let Ok(c) = CString::new(status) {
            unsafe { ffi::ns_update_scroll_panels(width, total_height, frames, c.as_ptr(), auto_scroll) };
        }
    }

    fn hide_native_scroll_hud(&self) {
        unsafe { ffi::ns_hide_scroll_panels() };
    }

    fn show_countdown_overlay(
        &self,
        global_x: f32,
        global_y: f32,
        logical_w: f32,
        logical_h: f32,
        seconds_left: u8,
        label: &str,
    ) {
        if let Ok(c) = CString::new(label) {
            unsafe {
                ffi::ns_show_countdown_overlay(
                    global_x,
                    global_y,
                    logical_w,
                    logical_h,
                    seconds_left,
                    c.as_ptr(),
                );
            }
        }
    }

    fn hide_countdown_overlay(&self) {
        unsafe { ffi::ns_hide_countdown_overlay() };
    }

    fn register_reopen_handler(&self, handler: Box<dyn Fn() + Send + Sync>) {
        static REOPEN_HANDLER: std::sync::OnceLock<Mutex<Option<Box<dyn Fn() + Send + Sync>>>> =
            std::sync::OnceLock::new();
        let slot = REOPEN_HANDLER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = Some(handler);

        extern "C" fn trampoline() {
            if let Some(slot) = REOPEN_HANDLER.get() {
                if let Ok(guard) = slot.lock() {
                    if let Some(cb) = guard.as_ref() {
                        cb();
                    }
                }
            }
        }
        unsafe { ffi::ns_register_reopen_callback(trampoline) };
    }

    fn show_native_recording_hud(
        &self,
        global_x: f32,
        global_y: f32,
        logical_w: f32,
        logical_h: f32,
        format: RecordingFormat,
        live_redaction_count: usize,
        has_watermark: bool,
        on_action: Box<dyn Fn(u8) + Send + Sync>,
    ) -> bool {
        static REC_HUD_HANDLER: std::sync::OnceLock<Mutex<Option<Box<dyn Fn(u8) + Send + Sync>>>> =
            std::sync::OnceLock::new();
        let slot = REC_HUD_HANDLER.get_or_init(|| Mutex::new(None));
        *slot.lock().unwrap() = Some(on_action);

        extern "C" fn trampoline(action: u8) {
            if let Some(slot) = REC_HUD_HANDLER.get() {
                if let Ok(guard) = slot.lock() {
                    if let Some(cb) = guard.as_ref() {
                        cb(action);
                    }
                }
            }
        }

        let fmt_cstr = CString::new(match format {
            RecordingFormat::Mp4 => "MP4",
            RecordingFormat::Gif => "GIF",
        })
        .unwrap();
        unsafe {
            ffi::ns_show_recording_panels(
                global_x,
                global_y,
                logical_w,
                logical_h,
                fmt_cstr.as_ptr(),
                live_redaction_count as u32,
                has_watermark,
                trampoline,
            );
        }
        true
    }

    fn update_native_recording_hud(&self, elapsed_ms: u64, frames_written: u64, is_paused: bool) {
        unsafe { ffi::ns_update_recording_panels(elapsed_ms, frames_written, is_paused) };
    }

    fn hide_native_recording_hud(&self) {
        unsafe { ffi::ns_hide_recording_panels() };
    }

    fn copy_file_to_clipboard(&self, path: &std::path::Path) -> PlatformResult<()> {
        let cstr = CString::new(path.to_string_lossy().as_ref())
            .map_err(|e| PlatformError::ClipboardFailed(e.to_string()))?;
        let ok = unsafe { ffi::ns_copy_file_to_clipboard(cstr.as_ptr()) };
        if ok {
            Ok(())
        } else {
            Err(PlatformError::ClipboardFailed(
                "failed to copy file to NSPasteboard".into(),
            ))
        }
    }

    fn show_recording_done_panel(
        &self,
        path: &std::path::Path,
        format: RecordingFormat,
        elapsed_ms: u64,
    ) -> bool {
        let Ok(c_path) = CString::new(path.to_string_lossy().as_ref()) else {
            return false;
        };
        let c_fmt = CString::new(match format {
            RecordingFormat::Mp4 => "MP4",
            RecordingFormat::Gif => "GIF",
        })
        .unwrap();
        unsafe { ffi::ns_show_recording_done_panel(c_path.as_ptr(), c_fmt.as_ptr(), elapsed_ms) };
        true
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use core_engine::{Annotation, CaptureSession};
    use core_redact::{RedactionMode, RedactionOptions, RedactionRegion, detect_sensitive_blocks};

    #[test]
    fn end_to_end_apple_vision_ocr_and_auto_redaction_on_macos() {
        let platform = MacOsPlatform::new();

        // 1. Native display discovery via NSScreen / CoreGraphics
        let displays = platform.displays().expect("should enumerate macOS displays");
        assert!(!displays.is_empty(), "expected at least one display");

        // 2. Render synthetic screenshot containing a leaked API key
        let base = RgbaImage::from_solid(720, 140, [250, 250, 252, 255]);
        let mut prep = CaptureSession::new(base);
        prep.push_annotation(Annotation::Text {
            x: 24.0,
            y: 42.0,
            content: "NullShot KEY sk-proj-9876543210abcdef123456".into(),
            color: [18, 22, 30, 255],
            font_size: 28.0,
        });
        let synthetic_screenshot = prep.render_flattened(false);

        // 3. Run real Apple Vision offline OCR on Neural Engine
        let blocks = platform
            .recognize_text(&synthetic_screenshot)
            .expect("Apple Vision OCR should succeed");
        assert!(!blocks.is_empty(), "Apple Vision should detect rendered text");
        let combined: String = blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>().join(" ");
        assert!(
            combined.contains("NullShot") || combined.contains("sk-proj"),
            "Unexpected Vision OCR output: {combined}"
        );

        // 4. Auto-detect sensitive API key & apply zero-info FakeMosaic redaction
        let matches = detect_sensitive_blocks(&blocks, 4);
        assert!(
            !matches.is_empty(),
            "Sensitive detector should catch API key from Vision OCR output: {combined}"
        );

        let mut edit = CaptureSession::new(synthetic_screenshot);
        for m in matches {
            edit.push_annotation(Annotation::Redaction(RedactionRegion::new(
                m.rect,
                RedactionOptions {
                    mode: RedactionMode::FakeMosaic,
                    safe_padding_px: 4,
                    max_length_jitter_px: 12,
                    ..Default::default()
                },
            )));
        }

        // 5. After irreversible redaction, re-running Apple Vision OCR MUST NOT recover the API key!
        let redacted_img = edit.render_flattened(true);
        let after_blocks = platform
            .recognize_text(&redacted_img)
            .expect("post-redaction OCR should run");
        let after_text: String = after_blocks
            .iter()
            .map(|b| b.text.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !after_text.contains("9876543210"),
            "Redacted API key must not be recoverable by OCR! Got: {after_text}"
        );

        // 6. Verify fast sensitive-scan channel also detects the API key cleanly
        let fast_blocks = platform
            .recognize_text_fast(&edit.base_image)
            .expect("fast Vision OCR should succeed");
        let fast_hits = detect_sensitive_blocks(&fast_blocks, 4);
        assert!(
            !fast_hits.is_empty(),
            "Fast Vision OCR should also catch leaked API key"
        );
    }
}
