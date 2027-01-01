#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod audio;
mod capture;
mod config;
mod i18n;
mod renderer;
mod system;
mod updater;

use app::CamLinkApp;
use config::AppSettings;
use eframe::egui;

fn main() -> eframe::Result<()> {
    // Workaround for ChromeOS Crostini (Sommelier) Wayland EGL double-buffer flicker on mouse move:
    // fall back to XWayland (DISPLAY) when running under Sommelier.
    #[cfg(target_os = "linux")]
    if std::env::var_os("SOMMELIER_VERSION").is_some() && std::env::var_os("DISPLAY").is_some() {
        unsafe {
            std::env::remove_var("WAYLAND_DISPLAY");
            std::env::remove_var("EGL_PLATFORM");
        }
    }

    system::cleanup_old_binary();
    system::elevate_process_priority();
    let _mmcss_guard = system::register_mmcss_thread("Games");
    system::prevent_display_sleep(true);

    let settings = AppSettings::load();
    let wb = &settings.window_bounds;

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("CamLink Player")
        .with_inner_size([wb.width.max(640.0), wb.height.max(360.0)])
        .with_min_inner_size([640.0, 360.0])
        .with_maximized(wb.is_maximized);

    if let (Some(x), Some(y)) = (wb.x, wb.y) {
        viewport = viewport.with_position([x, y]);
    }

    let options = eframe::NativeOptions {
        viewport,
        vsync: true,
        hardware_acceleration: eframe::HardwareAcceleration::Required,
        ..Default::default()
    };

    eframe::run_native(
        "CamLink Player",
        options,
        Box::new(move |cc| Ok(Box::new(CamLinkApp::new(cc, settings)))),
    )
}
