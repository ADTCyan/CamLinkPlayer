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
            setup.instance_descriptor.backends = eframe::wgpu::Backends::DX12
                | eframe::wgpu::Backends::VULKAN
                | eframe::wgpu::Backends::GL;
            // Prefer native Direct3D 12 (DXGI Flip-Discard) on Windows, with graceful fallback.
            setup.native_adapter_selector = Some(std::sync::Arc::new(|adapters, surface| {
                let score = |a: &eframe::wgpu::Adapter| -> i32 {
                    if let Some(s) = surface {
                        if !a.is_surface_supported(s) {
                            return -1;
                        }
                    }
                    let info = a.get_info();
                    let backend_score = match info.backend {
                        eframe::wgpu::Backend::Dx12 => 100,
                        eframe::wgpu::Backend::Vulkan => 50,
                        eframe::wgpu::Backend::Gl => 10,
                        _ => 0,
                    };
                    let dev_score = match info.device_type {
                        eframe::wgpu::DeviceType::DiscreteGpu => 20,
                        eframe::wgpu::DeviceType::IntegratedGpu => 10,
                        _ => 0,
                    };
                    backend_score + dev_score
                };
                adapters
                    .iter()
                    .max_by_key(|a| score(a))
                    .filter(|a| score(a) >= 0)
                    .cloned()
                    .ok_or_else(|| "No compatible GPU adapter found".to_string())
            }));
        }
    }

    let options = eframe::NativeOptions {
        viewport,
        vsync: matches!(settings.render_mode, RenderMode::VsyncSmooth),
        renderer: eframe::Renderer::Wgpu,
        wgpu_options,
        hardware_acceleration: eframe::HardwareAcceleration::Preferred,
        ..Default::default()
    };

    let res = eframe::run_native(
        "CamLink Player",
        options,
        Box::new(move |cc| Ok(Box::new(CamLinkApp::new(cc, settings)))),
    );

    #[cfg(windows)]
    if let Err(ref e) = res {
        show_windows_error(&format!("CamLink Player failed to start:\n{e}"));
    }

    res
}

#[cfg(windows)]
fn show_windows_error(msg: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title: Vec<u16> = std::ffi::OsStr::new("CamLink Player")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let body: Vec<u16> = std::ffi::OsStr::new(msg)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MessageBoxW(None, PCWSTR(body.as_ptr()), PCWSTR(title.as_ptr()), MB_OK | MB_ICONERROR);
    }
}
