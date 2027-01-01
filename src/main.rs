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
use config::{AppSettings, RenderMode};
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
    system::prevent_display_sleep(true);

    let settings = AppSettings::load();
    let wb = &settings.window_bounds;

    let window_title = format!("CamLink Player v{}", updater::CURRENT_VERSION);
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(window_title)
        .with_inner_size([wb.width.max(640.0), wb.height.max(360.0)])
        .with_min_inner_size([640.0, 360.0])
        .with_maximized(wb.is_maximized);

    if let (Some(x), Some(y)) = (wb.x, wb.y) {
        viewport = viewport.with_position([x, y]);
    }

    let present_mode = match settings.render_mode {
        RenderMode::GpuDirect => eframe::wgpu::PresentMode::AutoNoVsync,
        RenderMode::VsyncSmooth => eframe::wgpu::PresentMode::AutoVsync,
    };

    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    wgpu_options.present_mode = present_mode;
    // Enforce IDXGISwapChain2::SetMaximumFrameLatency(1) on Windows DX12 so DWM + Discord WGC
    // never queue more than 1 frame in the swapchain.
    wgpu_options.desired_maximum_frame_latency = Some(1);
    #[cfg(windows)]
    {
        if let eframe::egui_wgpu::WgpuSetup::CreateNew(ref mut setup) = wgpu_options.wgpu_setup {
            setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12;
        }
    }

    let options = eframe::NativeOptions {
        viewport,
        vsync: matches!(settings.render_mode, RenderMode::VsyncSmooth),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        hardware_acceleration: eframe::HardwareAcceleration::Required,
        ..Default::default()
    };

    eframe::run_native(
        "CamLink Player",
        options,
        Box::new(move |cc| Ok(Box::new(CamLinkApp::new(cc, settings)))),
    )
}
