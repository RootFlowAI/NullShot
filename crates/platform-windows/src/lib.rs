use platform_api::{
    BarcodeResult, DisplayInfo, OcrTextBlock, PlatformBackend, PlatformError, PlatformResult,
    RecordingConfig, RecordingStatus, RgbaImage, WindowInfo,
};
use std::path::PathBuf;

/// Phase 3 Windows platform backend placeholder.
/// Planned native APIs:
/// - Capture: Windows.Graphics.Capture (WGC) / DXGI Desktop Duplication
/// - Window/Element Snap: DwmGetWindowAttribute(DWMWA_EXTENDED_FRAME_BOUNDS) + IUIAutomation
/// - OCR: WinRT Windows.Media.Ocr + optional ONNX PP-OCR plugin
/// - Recording: Media Foundation (IMFSinkWriter) + WASAPI Loopback
/// - Clipboard: CF_DIBV5 + PNG format dual write
pub struct WindowsPlatform;

impl Default for WindowsPlatform {
    fn default() -> Self {
        Self
    }
}

impl WindowsPlatform {
    pub fn new() -> Self {
        Self
    }
}

impl PlatformBackend for WindowsPlatform {
    fn platform_name(&self) -> &'static str {
        "Windows (Phase 3 Stub)"
    }

    fn check_screen_permission(&self) -> bool {
        true
    }

    fn request_screen_permission(&self) -> bool {
        true
    }

    fn displays(&self) -> PlatformResult<Vec<DisplayInfo>> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn windows(&self) -> PlatformResult<Vec<WindowInfo>> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn capture_display(&self, _display_id: u32) -> PlatformResult<RgbaImage> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn capture_region(
        &self,
        _display_id: u32,
        _logical_x: f32,
        _logical_y: f32,
        _logical_width: f32,
        _logical_height: f32,
    ) -> PlatformResult<RgbaImage> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn element_rect_at(&self, _logical_x: f32, _logical_y: f32) -> Option<(f32, f32, f32, f32)> {
        None
    }

    fn recognize_text(&self, _image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn detect_barcodes(&self, _image: &RgbaImage) -> PlatformResult<Vec<BarcodeResult>> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn copy_image_to_clipboard(&self, _png_bytes: &[u8]) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn copy_text_to_clipboard(&self, _text: &str) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn inject_scroll(&self, _logical_x: f32, _logical_y: f32, _delta_lines: i32) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn start_recording(&self, _config: RecordingConfig) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn pause_recording(&self) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn resume_recording(&self) -> PlatformResult<()> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
    }

    fn stop_recording(&self) -> PlatformResult<PathBuf> {
        Err(PlatformError::Unsupported("Phase 3 Windows backend not yet implemented".into()))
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
