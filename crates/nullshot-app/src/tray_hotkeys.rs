use global_hotkey::{
    GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState,
    hotkey::{Code, HotKey, Modifiers},
};
use std::sync::mpsc;
use tracing::warn;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    StartCapture,
    StartQuickOcr,
    StartScrollCapture,
    StartRecordMp4,
    StartRecordGif,
    TogglePauseRecording,
    StopRecording,
    ShowHub,
    Quit,
}

pub struct TrayAndHotkeys {
    _tray: Option<TrayIcon>,
    _hotkey_manager: Option<GlobalHotKeyManager>,
    pub tx: mpsc::Sender<AppCommand>,
    pub rx: mpsc::Receiver<AppCommand>,
}

/// Procedurally renders a crisp 32x32 monochrome "∅" viewfinder tray icon (zero external assets).
fn build_tray_icon_rgba() -> Option<Icon> {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    let cx = 15.5f32;
    let cy = 15.5f32;

    for y in 0..size {
        for x in 0..size {
            let fx = x as f32;
            let fy = y as f32;
            let d = (fx - cx).hypot(fy - cy);
            // Circle ring + diagonal slash (∅ NullShot emblem)
            let on_ring = (d - 9.0).abs() <= 1.65;
            let diag_dist = ((fx - cx) + (fy - cy)).abs() / std::f32::consts::SQRT_2;
            let on_slash = diag_dist <= 1.45 && d <= 12.2;
            // Subtle viewfinder corner ticks
            let near_edge = (x >= 2 && x <= 7 || x >= 24 && x <= 29) && (y == 2 || y == 3 || y == 28 || y == 29)
                || (y >= 2 && y <= 7 || y >= 24 && y <= 29) && (x == 2 || x == 3 || x == 28 || x == 29);

            if on_ring || on_slash || near_edge {
                let idx = (y * size + x) * 4;
                rgba[idx] = 24;
                rgba[idx + 1] = 24;
                rgba[idx + 2] = 28;
                rgba[idx + 3] = 255;
            }
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).ok()
}

impl TrayAndHotkeys {
    pub fn init(egui_ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel::<AppCommand>();

        // 1. Global hotkeys
        let hk_mod = if cfg!(target_os = "macos") {
            Modifiers::META | Modifiers::SHIFT
        } else {
            Modifiers::CONTROL | Modifiers::SHIFT
        };
        let hk_capture = HotKey::new(Some(hk_mod), Code::KeyA);
        let hk_scroll = HotKey::new(Some(hk_mod), Code::KeyS);
        let hk_record = HotKey::new(Some(hk_mod), Code::KeyR);
        let hk_ocr = HotKey::new(Some(hk_mod), Code::KeyO);

        let id_capture = hk_capture.id();
        let id_scroll = hk_scroll.id();
        let id_record = hk_record.id();
        let id_ocr = hk_ocr.id();

        let hotkey_manager = match GlobalHotKeyManager::new() {
            Ok(mgr) => {
                for hk in [hk_capture, hk_scroll, hk_record, hk_ocr] {
                    if let Err(e) = mgr.register(hk) {
                        warn!("Could not register global hotkey {:?}: {}", hk, e);
                    }
                }
                let tx_hk = tx.clone();
                let ctx_hk = egui_ctx.clone();
                GlobalHotKeyEvent::set_event_handler(Some(move |ev: GlobalHotKeyEvent| {
                    if ev.state != HotKeyState::Pressed {
                        return;
                    }
                    let cmd = if ev.id == id_capture {
                        Some(AppCommand::StartCapture)
                    } else if ev.id == id_scroll {
                        Some(AppCommand::StartScrollCapture)
                    } else if ev.id == id_record {
                        Some(AppCommand::StartRecordMp4)
                    } else if ev.id == id_ocr {
                        Some(AppCommand::StartQuickOcr)
                    } else {
                        None
                    };
                    if let Some(c) = cmd {
                        let _ = tx_hk.send(c);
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

        // 2. System menu bar tray icon
        let menu = Menu::new();
        let m_capture = MenuItem::new("区域 / 窗口截图 (⌘⇧A)", true, None);
        let m_scroll = MenuItem::new("滚动长截图 (⌘⇧S)", true, None);
        let m_rec_mp4 = MenuItem::new("开始 / 停止录屏 MP4 (⌘⇧R)", true, None);
        let m_rec_gif = MenuItem::new("区域录屏 GIF", true, None);
        let m_stop_rec = MenuItem::new("⏹ 停止当前录屏并保存", true, None);
        let m_ocr = MenuItem::new("极速 OCR 文本提取 (⌘⇧O)", true, None);
        let m_hub = MenuItem::new("打开 NullShot 控制台", true, None);
        let m_quit = MenuItem::new("退出 NullShot", true, None);

        let id_m_capture: MenuId = m_capture.id().clone();
        let id_m_scroll: MenuId = m_scroll.id().clone();
        let id_m_rec_mp4: MenuId = m_rec_mp4.id().clone();
        let id_m_rec_gif: MenuId = m_rec_gif.id().clone();
        let id_m_stop_rec: MenuId = m_stop_rec.id().clone();
        let id_m_ocr: MenuId = m_ocr.id().clone();
        let id_m_hub: MenuId = m_hub.id().clone();
        let id_m_quit: MenuId = m_quit.id().clone();

        let _ = menu.append(&m_capture);
        let _ = menu.append(&m_scroll);
        let _ = menu.append(&m_rec_mp4);
        let _ = menu.append(&m_rec_gif);
        let _ = menu.append(&m_stop_rec);
        let _ = menu.append(&m_ocr);
        let _ = menu.append(&PredefinedMenuItem::separator());
        let _ = menu.append(&m_hub);
        let _ = menu.append(&m_quit);

        let tx_menu = tx.clone();
        let ctx_menu = egui_ctx;
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |ev: MenuEvent| {
            let cmd = if ev.id == id_m_capture {
                Some(AppCommand::StartCapture)
            } else if ev.id == id_m_scroll {
                Some(AppCommand::StartScrollCapture)
            } else if ev.id == id_m_rec_mp4 {
                Some(AppCommand::StartRecordMp4)
            } else if ev.id == id_m_rec_gif {
                Some(AppCommand::StartRecordGif)
            } else if ev.id == id_m_stop_rec {
                Some(AppCommand::StopRecording)
            } else if ev.id == id_m_ocr {
                Some(AppCommand::StartQuickOcr)
            } else if ev.id == id_m_hub {
                Some(AppCommand::ShowHub)
            } else if ev.id == id_m_quit {
                Some(AppCommand::Quit)
            } else {
                None
            };
            if let Some(c) = cmd {
                let _ = tx_menu.send(c);
                ctx_menu.request_repaint();
            }
        })));

        let tray = build_tray_icon_rgba().and_then(|icon| {
            TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip("NullShot — Instant Capture. Zero Trace.")
                .with_icon_templated(icon)
                .build()
                .ok()
        });

        Self {
            _tray: tray,
            _hotkey_manager: hotkey_manager,
            tx,
            rx,
        }
    }
}
