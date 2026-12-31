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
    const SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">
      <rect x="4" y="4" width="56" height="56" rx="14" fill="#0A84FF"/>
      <rect x="14" y="14" width="36" height="36" rx="8" fill="none" stroke="#FFFFFF" stroke-width="4.2"/>
      <rect x="22" y="22" width="20" height="20" rx="4" fill="#FFFFFF"/>
    </svg>"##;
    let size = 64u32;
    let opts = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_str(SVG, &opts, &resolvers).ok()?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size)?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    Some(egui::IconData {
        rgba: pixmap.take(),
        width: size,
        height: size,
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
        vp = vp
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
