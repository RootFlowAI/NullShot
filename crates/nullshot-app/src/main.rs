#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod history;
mod i18n;
mod icons;
mod overlay;
mod pin_window;
mod recorder_hud;
mod scroll_capture;
mod theme;
mod tray_hotkeys;
mod updater;

use app::NullShotApp;
use platform_api::PlatformBackend;
use std::sync::Arc;

fn build_platform() -> Arc<dyn PlatformBackend> {
    #[cfg(target_os = "macos")]
    {
        Arc::new(platform_macos::MacOsPlatform::new())
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(platform_windows::WindowsPlatform::new())
    }
}

#[cfg(target_os = "windows")]
fn build_windows_app_icon() -> Option<egui::IconData> {
    let icon = image::load_from_memory(include_bytes!("../../../assets/AppIcon-windows.png"))
        .ok()?
        .into_rgba8();
    Some(egui::IconData {
        width: icon.width(),
        height: icon.height(),
        rgba: icon.into_raw(),
    })
}

fn main() -> eframe::Result<()> {
    #[cfg(target_os = "windows")]
    platform_windows::init_dpi_awareness();

    // Single-instance guard: if NullShot is already running, focus the existing instance and exit cleanly.
    #[cfg(target_os = "macos")]
    if platform_macos::activate_existing_instance() {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    if platform_windows::activate_existing_instance() {
        return Ok(());
    }

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let platform = build_platform();
    let cfg = config::AppConfig::load();
    let mut vp = egui::ViewportBuilder::default()
        .with_title("NullShot")
        .with_inner_size([760.0, 540.0])
        .with_min_inner_size([690.0, 480.0])
        .with_resizable(true);
    #[cfg(target_os = "macos")]
    {
        // Pass empty IconData::default() so eframe does NOT overwrite our bundle's native
        // AppIcon.icns in the Dock with eframe's built-in black-square egui logo!
        vp = vp
            .with_icon(Arc::new(egui::IconData::default()))
            .with_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_shown(false)
            .with_titlebar_shown(false);
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(icon) = build_windows_app_icon() {
            vp = vp.with_icon(Arc::new(icon));
        }
    }
    if cfg.start_minimized {
        vp = vp.with_visible(false);
    }

    let native_options = eframe::NativeOptions {
        viewport: vp,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "NullShot",
        native_options,
        Box::new(move |cc| Ok(Box::new(NullShotApp::new(cc, platform)))),
    )
}
