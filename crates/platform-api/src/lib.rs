use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlatformError {
    #[error("screen recording permission denied: {0}")]
    PermissionDenied(String),
    #[error("capture failed: {0}")]
    CaptureFailed(String),
    #[error("ocr failed: {0}")]
    OcrFailed(String),
    #[error("clipboard failed: {0}")]
    ClipboardFailed(String),
    #[error("recording failed: {0}")]
    RecordingFailed(String),
    #[error("unsupported on this platform: {0}")]
    Unsupported(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type PlatformResult<T> = Result<T, PlatformError>;

/// Physical pixel rectangle (top-left origin, unscaled device pixels).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    pub const fn new(x: i32, y: i32, width: u32, height: u32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.width as i32)
    }

    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.height as i32)
    }

    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn intersects(&self, other: &Self) -> bool {
        !self.is_empty()
            && !other.is_empty()
            && self.x < other.right()
            && self.right() > other.x
            && self.y < other.bottom()
            && self.bottom() > other.y
    }

    pub fn intersect(&self, other: Self) -> Self {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = self.right().min(other.right());
        let y2 = self.bottom().min(other.bottom());
        if x2 <= x1 || y2 <= y1 {
            Self::new(0, 0, 0, 0)
        } else {
            Self::new(x1, y1, (x2 - x1) as u32, (y2 - y1) as u32)
        }
    }

    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        let x1 = self.x.min(other.x);
        let y1 = self.y.min(other.y);
        let x2 = self.right().max(other.right());
        let y2 = self.bottom().max(other.bottom());
        Self::new(x1, y1, (x2 - x1).max(0) as u32, (y2 - y1).max(0) as u32)
    }

    pub fn expanded(&self, pad: i32) -> Self {
        let x1 = self.x.saturating_sub(pad);
        let y1 = self.y.saturating_sub(pad);
        let w = (self.width as i32).saturating_add(pad * 2).max(0) as u32;
        let h = (self.height as i32).saturating_add(pad * 2).max(0) as u32;
        Self::new(x1, y1, w, h)
    }

    pub fn clamp_to(&self, max_width: u32, max_height: u32) -> Self {
        let x1 = self.x.clamp(0, max_width as i32);
        let y1 = self.y.clamp(0, max_height as i32);
        let x2 = self.right().clamp(x1, max_width as i32);
        let y2 = self.bottom().clamp(y1, max_height as i32);
        Self::new(x1, y1, (x2 - x1) as u32, (y2 - y1) as u32)
    }
}

/// Raw RGBA8 image buffer in physical pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub scale_factor: u32, // fixed-point scale * 100 (e.g. 200 = 2.0x Retina)
    pub pixels: Vec<u8>,   // len == width * height * 4
}

impl RgbaImage {
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        debug_assert_eq!(pixels.len(), (width as usize) * (height as usize) * 4);
        Self {
            width,
            height,
            scale_factor: 100,
            pixels,
        }
    }

    pub fn from_solid(width: u32, height: u32, rgba: [u8; 4]) -> Self {
        let mut pixels = Vec::with_capacity((width as usize) * (height as usize) * 4);
        for _ in 0..(width as usize * height as usize) {
            pixels.extend_from_slice(&rgba);
        }
        Self::new(width, height, pixels)
    }

    pub fn with_scale(mut self, scale_factor: f32) -> Self {
        self.scale_factor = (scale_factor * 100.0).round().max(100.0) as u32;
        self
    }

    pub fn scale(&self) -> f32 {
        (self.scale_factor as f32) / 100.0
    }

    #[inline]
    pub fn get_pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        [
            self.pixels[idx],
            self.pixels[idx + 1],
            self.pixels[idx + 2],
            self.pixels[idx + 3],
        ]
    }

    #[inline]
    pub fn set_pixel(&mut self, x: u32, y: u32, rgba: [u8; 4]) {
        let idx = ((y as usize) * (self.width as usize) + (x as usize)) * 4;
        self.pixels[idx..idx + 4].copy_from_slice(&rgba);
    }

    pub fn crop(&self, rect: PhysicalRect) -> Self {
        let clamped = rect.clamp_to(self.width, self.height);
        let mut out = vec![0u8; (clamped.width as usize) * (clamped.height as usize) * 4];
        let src_stride = (self.width as usize) * 4;
        let dst_stride = (clamped.width as usize) * 4;
        let x_offset = (clamped.x as usize) * 4;
        for row in 0..clamped.height as usize {
            let src_y = clamped.y as usize + row;
            let src_start = src_y * src_stride + x_offset;
            let dst_start = row * dst_stride;
            out[dst_start..dst_start + dst_stride]
                .copy_from_slice(&self.pixels[src_start..src_start + dst_stride]);
        }
        Self {
            width: clamped.width,
            height: clamped.height,
            scale_factor: self.scale_factor,
            pixels: out,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DisplayInfo {
    pub id: u32,
    pub name: String,
    pub logical_x: f32,
    pub logical_y: f32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub scale_factor: f32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    /// Owning OS process ID (used to penetrate our own overlay when querying UI element trees).
    #[serde(default)]
    pub owner_pid: i32,
    /// Logical coordinates matching screen space.
    pub logical_x: f32,
    pub logical_y: f32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub layer: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrWordSpan {
    /// Start offset in UTF-16 code units within `OcrTextBlock::text`.
    pub start_utf16: usize,
    /// Exclusive end offset in UTF-16 code units within `OcrTextBlock::text`.
    pub end_utf16: usize,
    /// Exact bounding box in image physical pixel coordinates (top-left origin).
    pub rect: PhysicalRect,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrTextBlock {
    pub text: String,
    /// Bounding box in image physical pixel coordinates (top-left origin).
    pub rect: PhysicalRect,
    pub confidence: f32,
    /// Optional word/token-level sub-boxes for surgical word-precise redaction.
    #[serde(default)]
    pub spans: Vec<OcrWordSpan>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BarcodeResult {
    pub payload: String,
    pub symbology: String,
    pub rect: PhysicalRect,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingFormat {
    Mp4,
    Gif,
}

/// Live redaction zone burned into recorded video frames before hardware encoding.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct LiveRedactionZone {
    /// Coordinates relative to the recorded region in physical pixels.
    pub rect: PhysicalRect,
    pub rgba: [u8; 4],
    pub fake_mosaic: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingConfig {
    pub display_id: u32,
    /// Region in display logical points (top-left origin of the display).
    pub logical_x: f32,
    pub logical_y: f32,
    pub logical_width: f32,
    pub logical_height: f32,
    pub fps: u32,
    pub capture_system_audio: bool,
    pub capture_microphone: bool,
    pub microphone_device_id: Option<String>,
    pub capture_camera: bool,
    pub camera_device_id: Option<String>,
    /// Camera PiP diameter as a fraction of the recording's shorter side (`0.14..=0.45`, default `0.24`).
    pub camera_pip_scale: f32,
    pub show_cursor: bool,
    pub show_mouse_clicks: bool,
    pub show_keystrokes: bool,
    pub format: RecordingFormat,
    pub output_path: PathBuf,
    pub live_redactions: Vec<LiveRedactionZone>,
    /// Optional pre-rendered transparent RGBA watermark overlay burned into every frame (MP4 & GIF).
    #[serde(skip)]
    pub watermark_overlay: Option<RgbaImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecordingStatus {
    pub is_recording: bool,
    pub is_paused: bool,
    pub elapsed_ms: u64,
    pub frames_written: u64,
    pub output_path: Option<PathBuf>,
}

pub trait PlatformBackend: Send + Sync {
    fn platform_name(&self) -> &'static str;

    fn check_screen_permission(&self) -> bool;
    fn request_screen_permission(&self) -> bool;

    fn check_accessibility_permission(&self) -> bool {
        true
    }
    fn request_accessibility_permission(&self) {}
    fn check_microphone_permission(&self) -> bool {
        true
    }
    fn check_camera_permission(&self) -> bool {
        true
    }

    fn displays(&self) -> PlatformResult<Vec<DisplayInfo>>;
    /// Returns the display ID currently containing the mouse pointer (for multi-display capture).
    fn cursor_display_id(&self) -> Option<u32> {
        None
    }
    fn windows(&self) -> PlatformResult<Vec<WindowInfo>>;

    /// Captures the full specified display in physical pixels.
    fn capture_display(&self, display_id: u32) -> PlatformResult<RgbaImage>;

    /// Captures a logical rectangle on a specific display (used by scrolling capture).
    fn capture_region(
        &self,
        display_id: u32,
        logical_x: f32,
        logical_y: f32,
        logical_width: f32,
        logical_height: f32,
    ) -> PlatformResult<RgbaImage>;

    /// Returns the UI element bounding box at a global logical point, if available.
    fn element_rect_at(&self, logical_x: f32, logical_y: f32) -> Option<(f32, f32, f32, f32)>;

    /// Queries the target application (`owner_pid`) directly via Accessibility API to penetrate
    /// NullShot's own fullscreen capture overlay, returning the full UI hierarchy at `(logical_x, logical_y)`
    /// ordered from innermost element to outermost container `(x, y, width, height)`.
    fn element_hierarchy_at(
        &self,
        _owner_pid: i32,
        _logical_x: f32,
        _logical_y: f32,
    ) -> Vec<(f32, f32, f32, f32)> {
        Vec::new()
    }

    /// Offline on-device OCR (accurate mode, Chinese + English + language correction).
    fn recognize_text(&self, image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>>;

    /// Fast offline OCR optimized for ASCII/numeric sensitive pattern scanning (API keys, IPs,
    /// emails, phones, tokens) with language correction disabled for 5-10x lower latency.
    fn recognize_text_fast(&self, image: &RgbaImage) -> PlatformResult<Vec<OcrTextBlock>> {
        self.recognize_text(image)
    }

    /// Offline on-device QR / barcode recognition.
    fn detect_barcodes(&self, image: &RgbaImage) -> PlatformResult<Vec<BarcodeResult>>;

    /// Copies a clean encoded PNG (and native TIFF/DIB fallback) to the system clipboard.
    fn copy_image_to_clipboard(&self, png_bytes: &[u8]) -> PlatformResult<()>;

    /// Reads an image (PNG/TIFF/bitmap) from the system clipboard (used for instant Pin from clipboard).
    fn read_image_from_clipboard(&self) -> PlatformResult<RgbaImage> {
        Err(PlatformError::ClipboardFailed(
            "clipboard image read not supported on this platform".into(),
        ))
    }

    /// Copies UTF-8 text to the system clipboard.
    fn copy_text_to_clipboard(&self, text: &str) -> PlatformResult<()>;

    /// Injects a vertical scroll wheel event at global logical coordinates (negative = scroll down).
    fn inject_scroll(&self, logical_x: f32, logical_y: f32, delta_lines: i32) -> PlatformResult<()>;

    /// Enumerates available audio input (microphone) devices.
    fn microphones(&self) -> Vec<MediaDeviceInfo> {
        Vec::new()
    }

    /// Enumerates available video input (camera) devices.
    fn cameras(&self) -> Vec<MediaDeviceInfo> {
        Vec::new()
    }

    /// Non-blocking OS permission request for microphone access.
    fn request_microphone_permission(&self) {}

    /// Non-blocking OS permission request for camera access.
    fn request_camera_permission(&self) {}

    /// Hardware-accelerated screen recording lifecycle.
    fn start_recording(&self, config: RecordingConfig) -> PlatformResult<()>;
    fn pause_recording(&self) -> PlatformResult<()>;
    fn resume_recording(&self) -> PlatformResult<()>;
    fn stop_recording(&self) -> PlatformResult<PathBuf>;
    fn recording_status(&self) -> RecordingStatus;

    /// Enhances native overlay window properties (e.g. macOS join all Spaces / float over fullscreen).
    fn enhance_overlay_windows(&self) {}

    /// Same as `enhance_overlay_windows`, ensuring `"NullShot Capture"` covers the exact specified display.
    fn enhance_overlay_windows_for_display(&self, _display_id: u32) {
        self.enhance_overlay_windows();
    }

    /// Brings the application to the foreground when triggered via global hotkey or menu bar tray.
    fn activate_app(&self) {}

    /// Records the currently frontmost external application (if not NullShot) before opening
    /// a capture overlay so the Hub window never jumps in front and focus can return seamlessly.
    fn save_previous_front_app(&self) {}

    /// Returns focus to the previously active external application after a capture overlay closes,
    /// keeping any open Hub/settings window tucked behind instead of popping up.
    fn restore_previous_front_app(&self) {}

    /// Restores and brings the main non-borderless window to front (handles hidden/minimized states).
    fn show_main_window(&self) {}

    /// Controls whether the application appears in the OS Dock / App Switcher (e.g. macOS
    /// `NSApplicationActivationPolicyRegular` vs `NSApplicationActivationPolicyAccessory`).
    /// Setting `false` when hidden to the menu bar removes the zombie Dock / Cmd+Tab entry cleanly.
    fn set_dock_icon_visible(&self, _visible: bool) {}

    /// Queries and toggles OS Launch at Login (macOS SMAppService / LaunchAgent).
    fn is_launch_at_login(&self) -> bool {
        false
    }
    fn set_launch_at_login(&self, _enabled: bool) -> PlatformResult<()> {
        Err(PlatformError::Unsupported(
            "launch at login not supported on this platform".into(),
        ))
    }

    /// Toggles mouse click-through on a floating Pin window by title.
    fn set_pin_window_click_through(&self, _pin_title: &str, _click_through: bool) {}

    /// Toggles mouse click-through on a floating Pin window while keeping its original
    /// top-right toolbar rect (`bar_x, bar_y, bar_w, bar_h` in window-local top-left logical points)
    /// dynamically interactive whenever the cursor enters the toolbar.
    fn set_pin_window_click_through_bar(
        &self,
        pin_title: &str,
        click_through: bool,
        _bar_x: f32,
        _bar_y: f32,
        _bar_w: f32,
        _bar_h: f32,
    ) {
        self.set_pin_window_click_through(pin_title, click_through);
    }

    /// Queries the live OS pointer state relative to a click-through Pin window:
    /// `0` = cursor outside pin, `1` = cursor over click-through image area, `2` = cursor over interactive toolbar.
    fn pin_window_pointer_state(&self, _pin_title: &str) -> u8 {
        0
    }

    /// Starts a native OS outbound file drag session (e.g. drag from History directly into WeChat/Lark/Finder).
    fn start_file_drag(&self, _path: &std::path::Path) -> bool {
        false
    }

    /// Shows native OS non-activating scroll capture HUD + click-through viewfinder frame.
    /// `on_action`: `1 = toggle auto-scroll`, `2 = finish & copy`, `3 = cancel`, `4 = finish & edit`, `5 = finish & save`.
    #[allow(clippy::too_many_arguments)]
    fn show_native_scroll_hud(
        &self,
        _global_x: f32,
        _global_y: f32,
        _logical_w: f32,
        _logical_h: f32,
        _auto_scroll: bool,
        _on_action: Box<dyn Fn(u8) + Send + Sync>,
    ) -> bool {
        false
    }

    /// Updates native scroll capture HUD live statistics.
    fn update_native_scroll_hud(
        &self,
        _width: u32,
        _total_height: u32,
        _frames: u32,
        _status: &str,
        _auto_scroll: bool,
    ) {
    }

    /// Dismisses native scroll capture HUD + viewfinder frame.
    fn hide_native_scroll_hud(&self) {}

    /// Shows a non-activating floating countdown badge (e.g. 3-2-1 for delayed capture / recording).
    fn show_countdown_overlay(
        &self,
        _global_x: f32,
        _global_y: f32,
        _logical_w: f32,
        _logical_h: f32,
        _seconds_left: u8,
        _label: &str,
    ) {
    }

    /// Dismisses the floating countdown badge.
    fn hide_countdown_overlay(&self) {}

    /// Registers a callback invoked when the OS asks to reopen the app (e.g. clicking macOS Dock icon
    /// or re-launching the app bundle while its main window is hidden in the menu bar).
    fn register_reopen_handler(&self, _handler: Box<dyn Fn() + Send + Sync>) {}

    /// Shows native OS non-activating floating recording HUD + click-through red boundary frame.
    /// Returns `true` if handled natively (caller skips winit child viewports).
    #[allow(clippy::too_many_arguments)]
    fn show_native_recording_hud(
        &self,
        _global_x: f32,
        _global_y: f32,
        _logical_w: f32,
        _logical_h: f32,
        _format: RecordingFormat,
        _live_redaction_count: usize,
        _has_watermark: bool,
        _on_action: Box<dyn Fn(u8) + Send + Sync>,
    ) -> bool {
        false
    }

    /// Updates native recording HUD timer, frame count, and pause state.
    fn update_native_recording_hud(&self, _elapsed_ms: u64, _frames_written: u64, _is_paused: bool) {}

    /// Dismisses native recording HUD + click-through red boundary frame.
    fn hide_native_recording_hud(&self) {}

    /// Copies a file (MP4 / GIF / PNG) to the OS clipboard so Cmd+V pastes it into WeChat/Lark/Finder.
    fn copy_file_to_clipboard(&self, _path: &std::path::Path) -> PlatformResult<()> {
        Err(PlatformError::ClipboardFailed("not supported on this platform".into()))
    }

    /// Shows a floating native completion card for a finished recording with Copy / Save As / Reveal / Delete actions.
    /// Returns `true` if handled natively.
    fn show_recording_done_panel(
        &self,
        _path: &std::path::Path,
        _format: RecordingFormat,
        _elapsed_ms: u64,
    ) -> bool {
        false
    }

    /// Synchronizes active UI language to native OS HUD panels (e.g. macOS NSPanels).
    fn set_ui_language(&self, _is_english: bool) {}
    /// Syncs native OS floating panels with the user's chosen appearance (`0 = System, 1 = Light, 2 = Dark`).
    fn set_ui_appearance(&self, _mode: u8) {}

    /// Opens an asynchronous, non-blocking OS image file picker strictly ABOVE fullscreen
    /// `NSScreenSaverWindowLevel` capture overlays so it never freezes or hides behind the overlay.
    fn pick_image_file_above_overlay(
        &self,
        _title: &str,
        on_done: Box<dyn FnOnce(Option<std::path::PathBuf>) + Send>,
    ) {
        on_done(None);
    }
}
