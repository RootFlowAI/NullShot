use crate::i18n::{Lang, t, tr};
use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, mpsc};
use tracing::warn;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu, accelerator::Accelerator},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    StartCapture,
    StartCaptureDelayed(u8),
    StartQuickOcr,
    StartScrollCapture,
    PinClipboard,
    TogglePins,
    RestoreClickThroughPins,
    ToggleRecording(Option<platform_api::RecordingFormat>),
    TogglePauseRecording,
    StopRecording,
    ScrollToggleAuto,
    ScrollFinishCopy,
    ScrollFinishEdit,
    ScrollFinishSave,
    ScrollCancel,
    ShowHub,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeySlot {
    Capture,
    Scroll,
    Record,
    Ocr,
    PinClipboard,
    TogglePins,
}

impl HotkeySlot {
    pub const ALL: [HotkeySlot; 6] = [
        HotkeySlot::Capture,
        HotkeySlot::Scroll,
        HotkeySlot::Record,
        HotkeySlot::Ocr,
        HotkeySlot::PinClipboard,
        HotkeySlot::TogglePins,
    ];

    pub fn title_l(self, lang: Lang) -> &'static str {
        match self {
            HotkeySlot::Capture => tr(lang, "区域 / 窗口截图", "Capture Area / Window"),
            HotkeySlot::Scroll => tr(lang, "滚动长截图", "Scrolling Capture"),
            HotkeySlot::Record => tr(lang, "开始 / 停止录屏", "Start / Stop Recording"),
            HotkeySlot::Ocr => tr(lang, "极速离线 OCR", "Quick Offline OCR"),
            HotkeySlot::PinClipboard => tr(lang, "剪贴板一键贴图", "Pin from Clipboard"),
            HotkeySlot::TogglePins => tr(lang, "隐藏 / 显示全部贴图", "Toggle All Pins"),
        }
    }

    pub fn subtitle_l(self, lang: Lang) -> &'static str {
        match self {
            HotkeySlot::Capture => tr(
                lang,
                "唤起实时透明选区并支持标注、打码与贴图",
                "Open instant live selector with annotations, redaction & pin",
            ),
            HotkeySlot::Scroll => tr(
                lang,
                "自动或手动滚动拼接长网页 / 长聊天记录",
                "Stitch long pages or chats automatically or manually",
            ),
            HotkeySlot::Record => tr(
                lang,
                "未录制时启动区域录屏，录制中再按立即停止并保存",
                "Start area recording, or press again to stop & save",
            ),
            HotkeySlot::Ocr => tr(
                lang,
                "框选即刻提取文字并复制到剪贴板",
                "Select any area to extract & copy text offline",
            ),
            HotkeySlot::PinClipboard => tr(
                lang,
                "直接将系统剪贴板里的图片置顶贴在屏幕上",
                "Pin the current clipboard image floating on top",
            ),
            HotkeySlot::TogglePins => tr(
                lang,
                "一键隐藏或恢复所有置顶贴图窗口",
                "Hide or restore all floating pinned windows at once",
            ),
        }
    }

    pub fn title(self) -> &'static str {
        self.title_l(crate::i18n::current_lang())
    }

    pub fn command(self) -> AppCommand {
        match self {
            HotkeySlot::Capture => AppCommand::StartCapture,
            HotkeySlot::Scroll => AppCommand::StartScrollCapture,
            HotkeySlot::Record => AppCommand::ToggleRecording(None),
            HotkeySlot::Ocr => AppCommand::StartQuickOcr,
            HotkeySlot::PinClipboard => AppCommand::PinClipboard,
            HotkeySlot::TogglePins => AppCommand::TogglePins,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeySpec {
    pub cmd: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub key: String,
}

impl HotkeySpec {
    pub fn default_for_key(key: &str) -> Self {
        Self {
            cmd: cfg!(target_os = "macos"),
            ctrl: !cfg!(target_os = "macos"),
            alt: false,
            shift: true,
            key: key.to_string(),
        }
    }

    pub fn is_function_key(key: &str) -> bool {
        matches!(
            key,
            "F1" | "F2" | "F3" | "F4" | "F5" | "F6" | "F7" | "F8" | "F9" | "F10" | "F11" | "F12"
        )
    }

    pub fn has_primary_modifier(&self) -> bool {
        self.cmd || self.ctrl || self.alt
    }

    pub fn display_label(&self) -> String {
        let key_disp = match self.key.as_str() {
            "Space" => "Space",
            "Minus" => "-",
            "Equal" => "=",
            "BracketLeft" => "[",
            "BracketRight" => "]",
            "Backslash" => "\\",
            "Semicolon" => ";",
            "Quote" => "'",
            "Comma" => ",",
            "Period" => ".",
            "Slash" => "/",
            "Backquote" => "`",
            other => other,
        };
        if cfg!(target_os = "macos") {
            let mut s = String::new();
            if self.ctrl {
                s.push('⌃');
            }
            if self.alt {
                s.push('⌥');
            }
            if self.cmd {
                s.push('⌘');
            }
            if self.shift {
                s.push('⇧');
            }
            s.push_str(key_disp);
            s
        } else {
            let mut parts: Vec<&str> = Vec::new();
            if self.ctrl {
                parts.push("Ctrl");
            }
            if self.alt {
                parts.push("Alt");
            }
            if self.shift {
                parts.push("Shift");
            }
            if self.cmd {
                parts.push("Win");
            }
            parts.push(key_disp);
            parts.join("+")
        }
    }

    pub fn to_global_hotkey(&self) -> Option<HotKey> {
        let code = name_to_code(&self.key)?;
        let mut mods = Modifiers::empty();
        if self.cmd {
            mods |= Modifiers::META;
        }
        if self.ctrl {
            mods |= Modifiers::CONTROL;
        }
        if self.alt {
            mods |= Modifiers::ALT;
        }
        if self.shift {
            mods |= Modifiers::SHIFT;
        }
        let mods_opt = if mods.is_empty() { None } else { Some(mods) };
        Some(HotKey::new(mods_opt, code))
    }

    /// Converts into a native OS menu Accelerator (renders right-aligned muted shortcuts on macOS).
    pub fn to_menu_accelerator(&self) -> Option<Accelerator> {
        let code = name_to_code(&self.key)?;
        let mut mods = Modifiers::empty();
        if self.cmd {
            mods |= Modifiers::META;
        }
        if self.ctrl {
            mods |= Modifiers::CONTROL;
        }
        if self.alt {
            mods |= Modifiers::ALT;
        }
        if self.shift {
            mods |= Modifiers::SHIFT;
        }
        Some(Accelerator::new(mods, code))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeyConfig {
    pub capture: Option<HotkeySpec>,
    pub scroll: Option<HotkeySpec>,
    pub record: Option<HotkeySpec>,
    pub ocr: Option<HotkeySpec>,
    pub pin_clipboard: Option<HotkeySpec>,
    pub toggle_pins: Option<HotkeySpec>,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            capture: Some(HotkeySpec::default_for_key("A")),
            scroll: Some(HotkeySpec::default_for_key("S")),
            record: Some(HotkeySpec::default_for_key("R")),
            ocr: Some(HotkeySpec::default_for_key("O")),
            pin_clipboard: Some(HotkeySpec::default_for_key("P")),
            toggle_pins: Some(HotkeySpec::default_for_key("H")),
        }
    }
}

impl HotkeyConfig {
    pub fn get(&self, slot: HotkeySlot) -> Option<&HotkeySpec> {
        match slot {
            HotkeySlot::Capture => self.capture.as_ref(),
            HotkeySlot::Scroll => self.scroll.as_ref(),
            HotkeySlot::Record => self.record.as_ref(),
            HotkeySlot::Ocr => self.ocr.as_ref(),
            HotkeySlot::PinClipboard => self.pin_clipboard.as_ref(),
            HotkeySlot::TogglePins => self.toggle_pins.as_ref(),
        }
    }

    pub fn set(&mut self, slot: HotkeySlot, spec: Option<HotkeySpec>) -> Option<HotkeySlot> {
        // Clear any other slot that already uses the exact same key combo so bindings stay unique.
        let mut displaced = None;
        if let Some(ref new_spec) = spec {
            for other in HotkeySlot::ALL {
                if other != slot && self.get(other) == Some(new_spec) {
                    self.set_raw(other, None);
                    displaced = Some(other);
                }
            }
        }
        self.set_raw(slot, spec);
        displaced
    }

    fn set_raw(&mut self, slot: HotkeySlot, spec: Option<HotkeySpec>) {
        match slot {
            HotkeySlot::Capture => self.capture = spec,
            HotkeySlot::Scroll => self.scroll = spec,
            HotkeySlot::Record => self.record = spec,
            HotkeySlot::Ocr => self.ocr = spec,
            HotkeySlot::PinClipboard => self.pin_clipboard = spec,
            HotkeySlot::TogglePins => self.toggle_pins = spec,
        }
    }

    pub fn label(&self, slot: HotkeySlot) -> String {
        self.get(slot)
            .map(HotkeySpec::display_label)
            .unwrap_or_else(|| t("未设置", "Not Set").into())
    }

    pub fn label_or_empty(&self, slot: HotkeySlot) -> String {
        self.get(slot)
            .map(HotkeySpec::display_label)
            .unwrap_or_default()
    }
}

pub enum HotkeyCaptureEvent {
    None,
    Cancel,
    Clear,
    NeedsModifier,
    Captured(HotkeySpec),
}

/// Polls egui keyboard events while the user is recording a custom global shortcut.
pub fn poll_hotkey_capture(ctx: &egui::Context) -> HotkeyCaptureEvent {
    ctx.input(|i| {
        for ev in &i.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                repeat: false,
                modifiers,
                ..
            } = ev
            {
                if *key == egui::Key::Escape {
                    return HotkeyCaptureEvent::Cancel;
                }
                let has_any_mod =
                    modifiers.mac_cmd || modifiers.ctrl || modifiers.alt || modifiers.shift;
                if matches!(key, egui::Key::Backspace | egui::Key::Delete) && !has_any_mod {
                    return HotkeyCaptureEvent::Clear;
                }
                if let Some(key_name) = egui_key_to_name(*key) {
                    let spec = HotkeySpec {
                        cmd: modifiers.mac_cmd,
                        ctrl: modifiers.ctrl,
                        alt: modifiers.alt,
                        shift: modifiers.shift,
                        key: key_name.to_string(),
                    };
                    if spec.has_primary_modifier() || HotkeySpec::is_function_key(key_name) {
                        return HotkeyCaptureEvent::Captured(spec);
                    } else {
                        return HotkeyCaptureEvent::NeedsModifier;
                    }
                }
            }
        }
        HotkeyCaptureEvent::None
    })
}

fn egui_key_to_name(key: egui::Key) -> Option<&'static str> {
    use egui::Key;
    Some(match key {
        Key::A => "A",
        Key::B => "B",
        Key::C => "C",
        Key::D => "D",
        Key::E => "E",
        Key::F => "F",
        Key::G => "G",
        Key::H => "H",
        Key::I => "I",
        Key::J => "J",
        Key::K => "K",
        Key::L => "L",
        Key::M => "M",
        Key::N => "N",
        Key::O => "O",
        Key::P => "P",
        Key::Q => "Q",
        Key::R => "R",
        Key::S => "S",
        Key::T => "T",
        Key::U => "U",
        Key::V => "V",
        Key::W => "W",
        Key::X => "X",
        Key::Y => "Y",
        Key::Z => "Z",
        Key::Num0 => "0",
        Key::Num1 => "1",
        Key::Num2 => "2",
        Key::Num3 => "3",
        Key::Num4 => "4",
        Key::Num5 => "5",
        Key::Num6 => "6",
        Key::Num7 => "7",
        Key::Num8 => "8",
        Key::Num9 => "9",
        Key::F1 => "F1",
        Key::F2 => "F2",
        Key::F3 => "F3",
        Key::F4 => "F4",
        Key::F5 => "F5",
        Key::F6 => "F6",
        Key::F7 => "F7",
        Key::F8 => "F8",
        Key::F9 => "F9",
        Key::F10 => "F10",
        Key::F11 => "F11",
        Key::F12 => "F12",
        Key::Space => "Space",
        Key::Minus => "Minus",
        Key::Equals => "Equal",
        Key::OpenBracket => "BracketLeft",
        Key::CloseBracket => "BracketRight",
        Key::Backslash => "Backslash",
        Key::Semicolon => "Semicolon",
        Key::Quote => "Quote",
        Key::Comma => "Comma",
        Key::Period => "Period",
        Key::Slash => "Slash",
        Key::Backtick => "Backquote",
        _ => return None,
    })
}

fn name_to_code(name: &str) -> Option<Code> {
    Some(match name {
        "A" => Code::KeyA,
        "B" => Code::KeyB,
        "C" => Code::KeyC,
        "D" => Code::KeyD,
        "E" => Code::KeyE,
        "F" => Code::KeyF,
        "G" => Code::KeyG,
        "H" => Code::KeyH,
        "I" => Code::KeyI,
        "J" => Code::KeyJ,
        "K" => Code::KeyK,
        "L" => Code::KeyL,
        "M" => Code::KeyM,
        "N" => Code::KeyN,
        "O" => Code::KeyO,
        "P" => Code::KeyP,
        "Q" => Code::KeyQ,
        "R" => Code::KeyR,
        "S" => Code::KeyS,
        "T" => Code::KeyT,
        "U" => Code::KeyU,
        "V" => Code::KeyV,
        "W" => Code::KeyW,
        "X" => Code::KeyX,
        "Y" => Code::KeyY,
        "Z" => Code::KeyZ,
        "0" => Code::Digit0,
        "1" => Code::Digit1,
        "2" => Code::Digit2,
        "3" => Code::Digit3,
        "4" => Code::Digit4,
        "5" => Code::Digit5,
        "6" => Code::Digit6,
        "7" => Code::Digit7,
        "8" => Code::Digit8,
        "9" => Code::Digit9,
        "F1" => Code::F1,
        "F2" => Code::F2,
        "F3" => Code::F3,
        "F4" => Code::F4,
        "F5" => Code::F5,
        "F6" => Code::F6,
        "F7" => Code::F7,
        "F8" => Code::F8,
        "F9" => Code::F9,
        "F10" => Code::F10,
        "F11" => Code::F11,
        "F12" => Code::F12,
        "Space" => Code::Space,
        "Minus" => Code::Minus,
        "Equal" => Code::Equal,
        "BracketLeft" => Code::BracketLeft,
        "BracketRight" => Code::BracketRight,
        "Backslash" => Code::Backslash,
        "Semicolon" => Code::Semicolon,
        "Quote" => Code::Quote,
        "Comma" => Code::Comma,
        "Period" => Code::Period,
        "Slash" => Code::Slash,
        "Backquote" => Code::Backquote,
        _ => return None,
    })
}

pub struct TrayAndHotkeys {
    _tray: Option<TrayIcon>,
    menu: Menu,
    hotkey_manager: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    id_map: Arc<Mutex<HashMap<u32, AppCommand>>>,
    m_capture: MenuItem,
    m_scroll: MenuItem,
    m_rec_mp4: MenuItem,
    m_rec_gif: MenuItem,
    m_ocr: MenuItem,
    m_pin_clip: MenuItem,
    m_toggle_pins: MenuItem,
    m_restore_click_through: MenuItem,
    click_through_row_shown: bool,
    m_delay3: MenuItem,
    m_delay5: MenuItem,
    sub_delay: Option<Submenu>,
    m_hub: MenuItem,
    m_quit: MenuItem,
    m_stop_rec: MenuItem,
    m_pause_rec: MenuItem,
    m_rec_sep: PredefinedMenuItem,
    recording_rows_shown: bool,
    last_paused_label: bool,
    lang: Lang,
    pub tx: mpsc::Sender<AppCommand>,
    pub rx: mpsc::Receiver<AppCommand>,
}

/// Renders a crisp Retina 36x36 monochrome template menu-bar icon matching Plan B:
/// 4 rounded crop corner brackets + minimalist window card dissolving into mosaic pixel cubes.
fn build_tray_icon_rgba() -> Option<Icon> {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none">
        <!-- 4 sleek rounded crop corner brackets -->
        <path d="M3 8.2V5.4C3 4.07 4.07 3 5.4 3H8.2" stroke="#000000" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
        <path d="M15.8 3H18.6C19.93 3 21 4.07 21 5.4V8.2" stroke="#000000" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
        <path d="M3 15.8V18.6C3 19.93 4.07 21 5.4 21H8.2" stroke="#000000" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
        <path d="M15.8 21H18.6C19.93 21 21 19.93 21 18.6V15.8" stroke="#000000" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round"/>
        <!-- Inner minimalist captured screen card (open at lower-right where pixels dissolve) -->
        <path d="M11.6 16.4H8.1C7.38 16.4 6.8 15.82 6.8 15.1V8.1C6.8 7.38 7.38 6.8 8.1 6.8H15.1C15.82 6.8 16.4 7.38 16.4 8.1V11.6" stroke="#000000" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/>
        <!-- 3 crisp Anti-AI mosaic pixel cubes dissolving from bottom-right -->
        <rect x="12.6" y="12.6" width="2.5" height="2.5" rx="0.55" fill="#000000"/>
        <rect x="15.8" y="12.6" width="2.3" height="2.3" rx="0.5" fill="#000000"/>
        <rect x="12.6" y="15.8" width="2.3" height="2.3" rx="0.5" fill="#000000"/>
    </svg>"##;

    let size = 36u32;
    let opts = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_str(svg, &opts, &resolvers).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width().max(1.0);
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    #[cfg(target_os = "macos")]
    let rgba = {
        // Pure black with anti-aliased alpha for macOS NSImage template tinting
        let mut rgba = pixmap.take();
        for px in rgba.chunks_exact_mut(4) {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
        }
        rgba
    };
    #[cfg(not(target_os = "macos"))]
    let rgba = {
        // High-contrast vibrant blue-badge glyph visible on both Windows 11 light & dark taskbars
        let mut rgba = pixmap.take();
        for px in rgba.chunks_exact_mut(4) {
            if px[3] > 0 {
                px[0] = 10;
                px[1] = 132;
                px[2] = 255;
            }
        }
        rgba
    };
    Icon::from_rgba(rgba, size, size).ok()
}

impl TrayAndHotkeys {
    pub fn init(egui_ctx: egui::Context, hotkeys: &HotkeyConfig, lang: Lang) -> Self {
        let (tx, rx) = mpsc::channel::<AppCommand>();
        let id_map: Arc<Mutex<HashMap<u32, AppCommand>>> = Arc::new(Mutex::new(HashMap::new()));

        // 1. Global hotkey manager with dynamic ID map
        let hotkey_manager = match GlobalHotKeyManager::new() {
            Ok(mgr) => {
                let tx_hk = tx.clone();
                let ctx_hk = egui_ctx.clone();
                let map_hk = id_map.clone();
                GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                    if ev.state != HotKeyState::Pressed {
                        return;
                    }
                    let cmd = map_hk
                        .lock()
                        .ok()
                        .and_then(|m| m.get(&ev.id).copied());
                    if let Some(c) = cmd {
                        let _ = tx_hk.send(c);
                        ctx_hk.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                        ctx_hk.request_repaint();
                    }
                }));
                Some(mgr)
            }
            Err(e) => {
                warn!("GlobalHotKeyManager unavailable: {}", e);
                None
            }
        };

        // 2. Native Apple-HIG menu bar menu (zero emojis, native right-aligned accelerators, clean Submenu)
        let menu = Menu::new();
        let m_capture = MenuItem::new(
            tr(lang, "截取区域", "Capture Area"),
            true,
            hotkeys.capture.as_ref().and_then(HotkeySpec::to_menu_accelerator),
        );
        let m_scroll = MenuItem::new(
            tr(lang, "滚动长图", "Scrolling Capture"),
            true,
            hotkeys.scroll.as_ref().and_then(HotkeySpec::to_menu_accelerator),
        );
        let m_ocr = MenuItem::new(
            tr(lang, "提取文字", "Extract Text (OCR)"),
            true,
            hotkeys.ocr.as_ref().and_then(HotkeySpec::to_menu_accelerator),
        );
        let m_delay3 = MenuItem::new(tr(lang, "3 秒后截图", "Capture in 3 Seconds"), true, None);
        let m_delay5 = MenuItem::new(tr(lang, "5 秒后截图", "Capture in 5 Seconds"), true, None);
        let sub_delay = Submenu::with_items(
            tr(lang, "延时截图", "Delayed Capture"),
            true,
            &[&m_delay3, &m_delay5],
        )
        .ok();

        let m_rec_mp4 = MenuItem::new(
            tr(lang, "录制视频", "Record Video (MP4)"),
            true,
            hotkeys.record.as_ref().and_then(HotkeySpec::to_menu_accelerator),
        );
        let m_rec_gif = MenuItem::new(tr(lang, "录制 GIF", "Record GIF"), true, None);
        // Active recording controls (inserted cleanly at top ONLY while recording!)
        let m_stop_rec = MenuItem::new(tr(lang, "停止录制并保存", "Stop Recording & Save"), true, None);
        let m_pause_rec = MenuItem::new(tr(lang, "暂停录制", "Pause Recording"), true, None);
        let m_rec_sep = PredefinedMenuItem::separator();

        let m_pin_clip = MenuItem::new(
            tr(lang, "剪贴板贴图", "Pin from Clipboard"),
            true,
            hotkeys
                .pin_clipboard
                .as_ref()
                .and_then(HotkeySpec::to_menu_accelerator),
        );
        let m_toggle_pins = MenuItem::new(
            tr(lang, "隐藏 / 显示全部贴图", "Toggle All Pins"),
            true,
            hotkeys
                .toggle_pins
                .as_ref()
                .and_then(HotkeySpec::to_menu_accelerator),
        );
        let m_restore_click_through = MenuItem::new(
            tr(lang, "解除贴图鼠标穿透", "Disable Pin Click-Through"),
            true,
            None,
        );

        let prefs_accel = if cfg!(target_os = "macos") {
            Some(Accelerator::new(Modifiers::META, Code::Comma))
        } else {
            None
        };
        let quit_accel = if cfg!(target_os = "macos") {
            Some(Accelerator::new(Modifiers::META, Code::KeyQ))
        } else {
            None
        };
        let m_hub = MenuItem::new(tr(lang, "偏好设置…", "Settings…"), true, prefs_accel);
        let m_quit = MenuItem::new(tr(lang, "退出 NullShot", "Quit NullShot"), true, quit_accel);

        let id_m_capture: MenuId = m_capture.id().clone();
        let id_m_delay3: MenuId = m_delay3.id().clone();
        let id_m_delay5: MenuId = m_delay5.id().clone();
        let id_m_scroll: MenuId = m_scroll.id().clone();
        let id_m_rec_mp4: MenuId = m_rec_mp4.id().clone();
        let id_m_rec_gif: MenuId = m_rec_gif.id().clone();
        let id_m_pause_rec: MenuId = m_pause_rec.id().clone();
        let id_m_stop_rec: MenuId = m_stop_rec.id().clone();
        let id_m_ocr: MenuId = m_ocr.id().clone();
        let id_m_pin_clip: MenuId = m_pin_clip.id().clone();
        let id_m_toggle_pins: MenuId = m_toggle_pins.id().clone();
        let id_m_restore_click_through: MenuId = m_restore_click_through.id().clone();
        let id_m_hub: MenuId = m_hub.id().clone();
        let id_m_quit: MenuId = m_quit.id().clone();

        let _ = menu.append(&m_capture);
        let _ = menu.append(&m_scroll);
        let _ = menu.append(&m_ocr);
        if let Some(ref sub) = sub_delay {
            let _ = menu.append(sub);
        }
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_rec_mp4);
        let _ = menu.append(&m_rec_gif);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_pin_clip);
        let _ = menu.append(&m_toggle_pins);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_hub);
        let _ = menu.append(&m_quit);

        let tx_menu = tx.clone();
        let ctx_menu = egui_ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |ev: MenuEvent| {
            let cmd = if ev.id == id_m_capture {
                Some(AppCommand::StartCapture)
            } else if ev.id == id_m_delay3 {
                Some(AppCommand::StartCaptureDelayed(3))
            } else if ev.id == id_m_delay5 {
                Some(AppCommand::StartCaptureDelayed(5))
            } else if ev.id == id_m_scroll {
                Some(AppCommand::StartScrollCapture)
            } else if ev.id == id_m_rec_mp4 {
                Some(AppCommand::ToggleRecording(Some(platform_api::RecordingFormat::Mp4)))
            } else if ev.id == id_m_rec_gif {
                Some(AppCommand::ToggleRecording(Some(platform_api::RecordingFormat::Gif)))
            } else if ev.id == id_m_pause_rec {
                Some(AppCommand::TogglePauseRecording)
            } else if ev.id == id_m_stop_rec {
                Some(AppCommand::StopRecording)
            } else if ev.id == id_m_ocr {
                Some(AppCommand::StartQuickOcr)
            } else if ev.id == id_m_pin_clip {
                Some(AppCommand::PinClipboard)
            } else if ev.id == id_m_toggle_pins {
                Some(AppCommand::TogglePins)
            } else if ev.id == id_m_restore_click_through {
                Some(AppCommand::RestoreClickThroughPins)
            } else if ev.id == id_m_hub {
                Some(AppCommand::ShowHub)
            } else if ev.id == id_m_quit {
                Some(AppCommand::Quit)
            } else {
                None
            };
            if let Some(c) = cmd {
                let _ = tx_menu.send(c);
                ctx_menu.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                ctx_menu.request_repaint();
            }
        })));

        #[cfg(target_os = "windows")]
        {
            let tx_tray = tx.clone();
            let ctx_tray = egui_ctx.clone();
            tray_icon::TrayIconEvent::set_event_handler(Some(move |ev: tray_icon::TrayIconEvent| {
                if matches!(
                    ev,
                    tray_icon::TrayIconEvent::DoubleClick { .. }
                        | tray_icon::TrayIconEvent::Click {
                            button: tray_icon::MouseButton::Left,
                            button_state: tray_icon::MouseButtonState::Up,
                            ..
                        }
                ) {
                    let _ = tx_tray.send(AppCommand::ShowHub);
                    ctx_tray.send_viewport_cmd(egui::ViewportCommand::RequestPaintWhileHidden);
                    ctx_tray.request_repaint();
                }
            }));
        }

        let tray = build_tray_icon_rgba().and_then(|icon| {
            let builder = TrayIconBuilder::new()
                .with_menu(Box::new(menu.clone()))
                .with_tooltip("NullShot — Instant Capture. Zero Trace.");
            #[cfg(target_os = "macos")]
            let builder = builder.with_icon_templated(icon);
            #[cfg(not(target_os = "macos"))]
            let builder = builder.with_icon(icon);
            builder.build().ok()
        });

        let mut this = Self {
            _tray: tray,
            menu,
            hotkey_manager,
            registered: Vec::new(),
            id_map,
            m_capture,
            m_scroll,
            m_rec_mp4,
            m_rec_gif,
            m_ocr,
            m_pin_clip,
            m_toggle_pins,
            m_restore_click_through,
            click_through_row_shown: false,
            m_delay3,
            m_delay5,
            sub_delay,
            m_hub,
            m_quit,
            m_stop_rec,
            m_pause_rec,
            m_rec_sep,
            recording_rows_shown: false,
            last_paused_label: false,
            lang,
            tx,
            rx,
        };
        this.apply_language(lang);
        let _ = this.apply_hotkeys(hotkeys);
        this
    }

    pub fn apply_language(&mut self, lang: Lang) {
        self.lang = lang;
        self.m_capture.set_text(tr(lang, "截取区域", "Capture Area"));
        self.m_scroll.set_text(tr(lang, "滚动长图", "Scrolling Capture"));
        self.m_ocr.set_text(tr(lang, "提取文字", "Extract Text (OCR)"));
        self.m_delay3.set_text(tr(lang, "3 秒后截图", "Capture in 3s"));
        self.m_delay5.set_text(tr(lang, "5 秒后截图", "Capture in 5s"));
        if let Some(ref sub) = self.sub_delay {
            sub.set_text(tr(lang, "延时截图", "Delayed Capture"));
        }
        self.m_rec_mp4.set_text(tr(lang, "录制视频", "Record Video"));
        self.m_rec_gif.set_text(tr(lang, "录制 GIF", "Record GIF"));
        self.m_pin_clip.set_text(tr(lang, "剪贴板贴图", "Pin from Clipboard"));
        self.m_toggle_pins
            .set_text(tr(lang, "隐藏 / 显示全部贴图", "Toggle All Pins"));
        self.m_restore_click_through
            .set_text(tr(lang, "解除贴图鼠标穿透", "Disable Pin Click-Through"));
        self.m_hub.set_text(tr(lang, "偏好设置…", "Settings…"));
        self.m_quit.set_text(tr(lang, "退出 NullShot", "Quit NullShot"));
        self.m_stop_rec
            .set_text(tr(lang, "停止录制并保存", "Stop Recording & Save"));
        self.m_pause_rec.set_text(if self.last_paused_label {
            tr(lang, "继续录制", "Resume Recording")
        } else {
            tr(lang, "暂停录制", "Pause Recording")
        });
    }

    /// Dynamically reveals/hides "Disable Pin Click-Through" at the top of the menu bar menu
    /// whenever any floating pin has mouse click-through enabled.
    pub fn set_click_through_pins_active(&mut self, active: bool) {
        if active && !self.click_through_row_shown {
            let _ = self.menu.insert(&self.m_restore_click_through, 0);
            self.click_through_row_shown = true;
        } else if !active && self.click_through_row_shown {
            let _ = self.menu.remove(&self.m_restore_click_through);
            self.click_through_row_shown = false;
        }
    }

    /// Dynamically reveals/hides live recording controls at the top of the menu bar menu so
    /// the idle menu stays ultra-minimal with zero dead rows.
    pub fn set_recording_state(&mut self, is_recording: bool, is_paused: bool) {
        if is_recording && !self.recording_rows_shown {
            let _ = self.menu.insert(&self.m_stop_rec, 0);
            let _ = self.menu.insert(&self.m_pause_rec, 1);
            let _ = self.menu.insert(&self.m_rec_sep, 2);
            self.recording_rows_shown = true;
            self.last_paused_label = !is_paused;
        } else if !is_recording && self.recording_rows_shown {
            let _ = self.menu.remove(&self.m_stop_rec);
            let _ = self.menu.remove(&self.m_pause_rec);
            let _ = self.menu.remove(&self.m_rec_sep);
            self.recording_rows_shown = false;
        }
        if is_recording && self.last_paused_label != is_paused {
            self.m_pause_rec.set_text(if is_paused {
                tr(self.lang, "继续录制", "Resume Recording")
            } else {
                tr(self.lang, "暂停录制", "Pause Recording")
            });
            self.last_paused_label = is_paused;
        }
    }

    /// Temporarily unregisters all global hotkeys while the user is recording a new shortcut.
    pub fn suspend_hotkeys(&mut self) {
        if let Some(ref mgr) = self.hotkey_manager {
            for hk in self.registered.drain(..) {
                let _ = mgr.unregister(hk);
            }
        }
        if let Ok(mut map) = self.id_map.lock() {
            map.clear();
        }
    }

    /// Live-rebinds all global hotkeys and refreshes the menu bar labels with zero restart.
    pub fn apply_hotkeys(&mut self, cfg: &HotkeyConfig) -> Vec<String> {
        self.suspend_hotkeys();
        let mut errors = Vec::new();

        let _ = self
            .m_capture
            .set_accelerator(cfg.capture.as_ref().and_then(HotkeySpec::to_menu_accelerator));
        let _ = self
            .m_scroll
            .set_accelerator(cfg.scroll.as_ref().and_then(HotkeySpec::to_menu_accelerator));
        let _ = self
            .m_rec_mp4
            .set_accelerator(cfg.record.as_ref().and_then(HotkeySpec::to_menu_accelerator));
        let _ = self
            .m_ocr
            .set_accelerator(cfg.ocr.as_ref().and_then(HotkeySpec::to_menu_accelerator));
        let _ = self.m_pin_clip.set_accelerator(
            cfg.pin_clipboard
                .as_ref()
                .and_then(HotkeySpec::to_menu_accelerator),
        );
        let _ = self.m_toggle_pins.set_accelerator(
            cfg.toggle_pins
                .as_ref()
                .and_then(HotkeySpec::to_menu_accelerator),
        );

        let Some(ref mgr) = self.hotkey_manager else {
            return errors;
        };

        let mut new_map = HashMap::new();
        for slot in HotkeySlot::ALL {
            let Some(spec) = cfg.get(slot) else {
                continue;
            };
            let Some(hk) = spec.to_global_hotkey() else {
                errors.push(format!(
                    "{}: {} {}",
                    slot.title_l(self.lang),
                    tr(self.lang, "不支持的按键", "Unsupported key"),
                    spec.key
                ));
                continue;
            };
            match mgr.register(hk) {
                Ok(()) => {
                    new_map.insert(hk.id(), slot.command());
                    self.registered.push(hk);
                }
                Err(e) => {
                    warn!("Could not register global hotkey {:?}: {}", spec, e);
                    errors.push(format!(
                        "{} ({}) {}",
                        slot.title_l(self.lang),
                        spec.display_label(),
                        tr(
                            self.lang,
                            "注册失败，可能与系统或其他应用冲突",
                            "failed to register (possible OS or app conflict)"
                        )
                    ));
                }
            }
        }

        if let Ok(mut map) = self.id_map.lock() {
            *map = new_map;
        }
        errors
    }
}
