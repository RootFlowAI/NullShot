mod app;
mod config;
mod icons;
mod overlay;
mod pin_window;
mod recorder_hud;
mod scroll_capture;
mod theme;
mod tray_hotkeys;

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

fn main() -> eframe::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let platform = build_platform();
    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("NullShot")
            .with_inner_size([640.0, 448.0])
            .with_min_inner_size([600.0, 420.0])
            .with_resizable(true)
            .with_transparent(true)
            .with_fullsize_content_view(true)
            .with_title_shown(false)
            .with_titlebar_shown(false),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "NullShot",
        native_options,
        Box::new(move |cc| Ok(Box::new(NullShotApp::new(cc, platform)))),
    )
}
