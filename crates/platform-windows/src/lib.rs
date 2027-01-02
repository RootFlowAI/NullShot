#[cfg(target_os = "windows")]
mod audio;
#[cfg(target_os = "windows")]
mod capture;
#[cfg(target_os = "windows")]
mod clipboard;
#[cfg(target_os = "windows")]
mod displays;
#[cfg(target_os = "windows")]
mod ocr_qr;
#[cfg(target_os = "windows")]
mod recorder;
#[cfg(target_os = "windows")]
pub mod recording_editor;
#[cfg(target_os = "windows")]
mod window_ops;
#[cfg(target_os = "windows")]
mod windows_snap;

#[cfg(not(target_os = "windows"))]
use platform_api::PlatformError;
use platform_api::{
    BarcodeResult, DisplayInfo, OcrTextBlock, PlatformBackend, PlatformResult, RecordingConfig,
    RecordingStatus, RgbaImage, WindowInfo,
};
#[cfg(target_os = "windows")]
use platform_api::MediaDeviceInfo;
#[cfg(target_os = "windows")]
use std::path::Path;
use std::path::PathBuf;

/// Enables Per-Monitor DPI Awareness V2 at startup on Windows.
pub fn init_dpi_awareness() {
    #[cfg(target_os = "windows")]
    displays::init_dpi_awareness();
}

/// Returns `true` if another NullShot instance is already running (and brings it to front).
pub fn activate_existing_instance() -> bool {
    #[cfg(target_os = "windows")]
    {
        window_ops::activate_existing_instance()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Returns `"zh"` or `"en"` based on the active Windows UI language.
pub fn detect_windows_ui_lang() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        window_ops::detect_windows_ui_lang()
    }
    #[cfg(not(target_os = "windows"))]
    {
        "zh"
    }
}

/// Native Windows 10/11 platform backend (1:1 parity with macOS):
/// - Capture: Per-Monitor V2 DPI-aware GDI/DIB + DWM `WDA_EXCLUDEFROMCAPTURE`
/// - Window & Element Snap: `DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS)` + `IUIAutomation`
/// - Offline OCR & QR: WinRT `Windows.Media.Ocr.OcrEngine` (word spans) + pure-Rust `rqrr`
/// - Clipboard: Dual `PNG` + `CF_DIBV5` image write/read, `CF_UNICODETEXT`, and `CF_HDROP` file paste
/// - Recording: Native Media Foundation H.264 hardware `IMFSinkWriter` + NeuQuant GIF with live redaction & watermark
/// - Pin Click-Through: Dynamic per-rect `WS_EX_TRANSPARENT` keeping original top-right toolbar interactive
pub struct WindowsPlatform {
    #[cfg(target_os = "windows")]
    recorder: recorder::WindowsRecorder,
}

impl Default for WindowsPlatform {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsPlatform {
    pub fn new() -> Self {
        #[cfg(target_os = "windows")]
        {
            displays::init_dpi_awareness();
            Self {
                recorder: recorder::WindowsRecorder::new(),
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self {}
        }
    }
}

#[cfg(target_os = "windows")]
impl PlatformBackend for WindowsPlatform {
    fn platform_name(&self) -> &'static str {
        "Windows (Win32 + WinRT + Media Foundation)"
    }

    fn check_screen_permission(&self) -> bool {
        true
    }

    fn request_screen_permission(&self) -> bool {
        true
    }

    fn displays(&self) -> PlatformResult<Vec<DisplayInfo>> {
        displays::displays()
    }

    fn cursor_display_id(&self) -> Option<u32> {
        displays::cursor_display_id()
    }

    fn windows(&self) -> PlatformResult<Vec<WindowInfo>> {
        windows_snap::windows()
    }

    fn capture_display(&self, display_id: u32) -> PlatformResult<RgbaImage> {
        capture::capture_display(display_id)
    }

    fn capture_region(
        &self,
        display_id: u32,
        logical_x: f32,
        logical_y: f32,
        logical_width: f32,
        logical_height: f32,
    ) -> PlatformResult<RgbaImage> {
        capture::capture_region(display_id, logical_x, logical_y, logical_width, logical_height)
    }

    fn element_rect_at(&self, logical_x: f32, logical_y: f32) -> Option<(f32, f32, f32, f32)> {
        windows_snap::element_rect_at(logical_x, logical_y)
    }

    fn element_hierarchy_at(
        &self,
        owner_pid: i32,
        logical_x: f32,
        logical_y: f32,
    ) -> Vec<(f32, f32, f32, f32)> {
        windows_snap::element_hierarchy_at(owner_pid, logical_x, logical_y)
    }

    fn recognize_text(&self, image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        ocr_qr::recognize_text(image)
    }

    fn recognize_text_fast(&self, image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        ocr_qr::recognize_text(image)
    }

    fn detect_barcodes(&self, image: &RgbaImage) -> PlatformResult<Vec<BarcodeResult>> {
        ocr_qr::detect_barcodes(image)
    }

    fn copy_image_to_clipboard(&self, png_bytes: &[u8]) -> PlatformResult<()> {
        clipboard::copy_image_to_clipboard(png_bytes)
    }

    fn read_image_from_clipboard(&self) -> PlatformResult<RgbaImage> {
        clipboard::read_image_from_clipboard()
    }

    fn copy_text_to_clipboard(&self, text: &str) -> PlatformResult<()> {
        clipboard::copy_text_to_clipboard(text)
    }

    fn copy_file_to_clipboard(&self, path: &Path) -> PlatformResult<()> {
        clipboard::copy_file_to_clipboard(path)
    }

    fn inject_scroll(&self, logical_x: f32, logical_y: f32, delta_lines: i32) -> PlatformResult<()> {
        window_ops::inject_scroll(logical_x, logical_y, delta_lines)
    }

    fn microphones(&self) -> Vec<MediaDeviceInfo> {
        window_ops::microphones()
    }

    fn cameras(&self) -> Vec<MediaDeviceInfo> {
        window_ops::cameras()
    }

    fn start_recording(&self, config: RecordingConfig) -> PlatformResult<()> {
        self.recorder.start(config)
    }

    fn pause_recording(&self) -> PlatformResult<()> {
        self.recorder.pause()
    }

    fn resume_recording(&self) -> PlatformResult<()> {
        self.recorder.resume()
    }

    fn stop_recording(&self) -> PlatformResult<PathBuf> {
        self.recorder.stop()
    }

    fn recording_status(&self) -> RecordingStatus {
        self.recorder.status()
    }

    fn enhance_overlay_windows(&self) {
        window_ops::enhance_overlay_windows_for_display(None);
    }

    fn enhance_overlay_windows_for_display(&self, display_id: u32) {
        window_ops::enhance_overlay_windows_for_display(Some(display_id));
    }

    fn activate_app(&self) {
        window_ops::activate_app();
    }

    fn save_previous_front_app(&self) {
        window_ops::save_previous_front_app();
    }

    fn restore_previous_front_app(&self) {
        window_ops::restore_previous_front_app();
    }

    fn show_main_window(&self) {
        window_ops::show_main_window();
    }

    fn hide_countdown_overlay(&self) {
        window_ops::hide_countdown_overlay();
    }

    fn start_file_drag(&self, path: &Path) -> bool {
        window_ops::start_file_drag(path)
    }

    fn set_dock_icon_visible(&self, visible: bool) {
        window_ops::set_taskbar_icon_visible(visible);
    }

    fn is_launch_at_login(&self) -> bool {
        window_ops::is_launch_at_login()
    }

    fn set_launch_at_login(&self, enabled: bool) -> PlatformResult<()> {
        window_ops::set_launch_at_login(enabled)
    }

    fn set_pin_window_click_through(&self, pin_title: &str, click_through: bool) {
        window_ops::set_pin_window_click_through_bar(pin_title, click_through, 0.0, 0.0, 0.0, 0.0);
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
        window_ops::set_pin_window_click_through_bar(
            pin_title,
            click_through,
            bar_x,
            bar_y,
            bar_w,
            bar_h,
        );
    }

    fn pin_window_pointer_state(&self, pin_title: &str) -> u8 {
        window_ops::pin_window_pointer_state(pin_title)
    }

    fn pick_image_file_above_overlay(
        &self,
        title: &str,
        on_done: Box<dyn FnOnce(Option<PathBuf>) + Send>,
    ) {
        window_ops::pick_image_file_above_overlay(title, on_done);
    }
}

#[cfg(not(target_os = "windows"))]
impl PlatformBackend for WindowsPlatform {
    fn platform_name(&self) -> &'static str {
        "Windows (Non-Windows Host Stub)"
    }
    fn check_screen_permission(&self) -> bool {
        true
    }
    fn request_screen_permission(&self) -> bool {
        true
    }
    fn displays(&self) -> PlatformResult<Vec<DisplayInfo>> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn windows(&self) -> PlatformResult<Vec<WindowInfo>> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn capture_display(&self, _display_id: u32) -> PlatformResult<RgbaImage> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn capture_region(&self, _: u32, _: f32, _: f32, _: f32, _: f32) -> PlatformResult<RgbaImage> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn element_rect_at(&self, _: f32, _: f32) -> Option<(f32, f32, f32, f32)> {
        None
    }
    fn recognize_text(&self, _: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn detect_barcodes(&self, _: &RgbaImage) -> PlatformResult<Vec<BarcodeResult>> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn copy_image_to_clipboard(&self, _: &[u8]) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn copy_text_to_clipboard(&self, _: &str) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn inject_scroll(&self, _: f32, _: f32, _: i32) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn start_recording(&self, _: RecordingConfig) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn pause_recording(&self) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn resume_recording(&self) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn stop_recording(&self) -> PlatformResult<PathBuf> {
        Err(PlatformError::Unsupported("Windows backend requires Windows target".into()))
    }
    fn recording_status(&self) -> RecordingStatus {
        RecordingStatus {
            is_recording: false,
            is_paused: false,
            elapsed_ms: 0,
            frames_written: 0,
            output_path: None,
        }
    }
}
