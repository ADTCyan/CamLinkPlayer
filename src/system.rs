use crate::capture::PixelFormat;
use crate::config::ImageSettings;
use chrono::Local;
use image::{ImageBuffer, Rgba};
use std::fs;
use std::path::{Path, PathBuf};

pub fn app_data_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(p) = known_folder_path_appdata() {
            return p.join("CamLinkPlayer");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("CamLinkPlayer");
        }
    }
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("CamLinkPlayer");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("CamLinkPlayer");
    }
    PathBuf::from(".")
}

pub fn captures_dir() -> PathBuf {
    #[cfg(windows)]
    {
        if let Some(p) = known_folder_path_pictures() {
            let dir = p.join("CamLink Captures");
            let _ = fs::create_dir_all(&dir);
            return dir;
        }
    }
    let base = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    let dir = base.join("Pictures").join("CamLink Captures");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn elevate_process_priority() {
    #[cfg(windows)]
    unsafe {
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::{
            GetModuleHandleA, GetProcAddress, LoadLibraryA,
        };
        use windows::Win32::System::Threading::{
            GetCurrentProcess, GetCurrentThread, SetPriorityClass, SetThreadPriority,
            ABOVE_NORMAL_PRIORITY_CLASS, THREAD_PRIORITY_ABOVE_NORMAL,
        };

        let proc = GetCurrentProcess();
        let _ = SetPriorityClass(proc, ABOVE_NORMAL_PRIORITY_CLASS);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

        // Elevate WDDM GPU scheduling priority so our ~0.2ms video shader is scheduled
        // ahead of Discord's NVENC/AMF/QSV hardware encoder & Electron compositor.
        if let Ok(gdi32) = GetModuleHandleA(PCSTR(b"gdi32.dll\0".as_ptr()))
            .or_else(|_| LoadLibraryA(PCSTR(b"gdi32.dll\0".as_ptr())))
        {
            if let Some(func) = GetProcAddress(
                gdi32,
                PCSTR(b"D3DKMTSetProcessSchedulingPriorityClass\0".as_ptr()),
            ) {
                let set_gpu_prio: extern "system" fn(
                    windows::Win32::Foundation::HANDLE,
                    u32,
                ) -> i32 = std::mem::transmute(func);
                // 4 = D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH, 3 = ABOVE_NORMAL
                if set_gpu_prio(proc, 4) != 0 {
                    let _ = set_gpu_prio(proc, 3);
                }
            }
        }

        // Request 1 ms Windows timer resolution (default is 15.6 ms) for tight audio & frame pacing.
        if let Ok(winmm) = LoadLibraryA(PCSTR(b"winmm.dll\0".as_ptr())) {
            if let Some(func) = GetProcAddress(winmm, PCSTR(b"timeBeginPeriod\0".as_ptr())) {
                let time_begin: extern "system" fn(u32) -> u32 = std::mem::transmute(func);
                let _ = time_begin(1);
            }
        }
    }
}

pub fn restore_timer_resolution() {
    #[cfg(windows)]
    unsafe {
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
        if let Ok(winmm) = GetModuleHandleA(PCSTR(b"winmm.dll\0".as_ptr())) {
            if let Some(func) = GetProcAddress(winmm, PCSTR(b"timeEndPeriod\0".as_ptr())) {
                let time_end: extern "system" fn(u32) -> u32 = std::mem::transmute(func);
                let _ = time_end(1);
            }
        }
    }
}

/// RAII guard for Windows Multimedia Class Scheduler Service (MMCSS) thread registration.
/// Tells the Windows scheduler & DWM to prioritize this thread during heavy background
/// load such as Discord screen-share encoding.
pub struct MmcssGuard {
    #[cfg(windows)]
    handle: usize,
}

#[cfg(windows)]
impl Drop for MmcssGuard {
    fn drop(&mut self) {
        if self.handle != 0 {
            unsafe {
                use windows::core::PCSTR;
                use windows::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
                if let Ok(avrt) = GetModuleHandleA(PCSTR(b"avrt.dll\0".as_ptr())) {
                    if let Some(func) =
                        GetProcAddress(avrt, PCSTR(b"AvRevertMmThreadCharacteristics\0".as_ptr()))
                    {
                        let revert: extern "system" fn(usize) -> i32 = std::mem::transmute(func);
                        let _ = revert(self.handle);
                    }
                }
            }
        }
    }
}

pub fn register_mmcss_thread(task_name: &str) -> MmcssGuard {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCSTR;
        use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryA};

        let mut handle = 0usize;
        if let Ok(avrt) = LoadLibraryA(PCSTR(b"avrt.dll\0".as_ptr())) {
            if let Some(func) =
                GetProcAddress(avrt, PCSTR(b"AvSetMmThreadCharacteristicsW\0".as_ptr()))
            {
                let set_chars: extern "system" fn(*const u16, *mut u32) -> usize =
                    std::mem::transmute(func);
                let wide: Vec<u16> = std::ffi::OsStr::new(task_name)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let mut task_index = 0u32;
                handle = set_chars(wide.as_ptr(), &mut task_index);
                if handle != 0 {
                    if let Some(prio_fn) =
                        GetProcAddress(avrt, PCSTR(b"AvSetMmThreadPriority\0".as_ptr()))
                    {
                        let set_prio: extern "system" fn(usize, i32) -> i32 =
                            std::mem::transmute(prio_fn);
                        // AVRT_PRIORITY_HIGH = 1
                        let _ = set_prio(handle, 1);
                    }
                }
            }
        }
        MmcssGuard { handle }
    }
    #[cfg(not(windows))]
    {
        let _ = task_name;
        MmcssGuard {}
    }
}

pub fn prevent_display_sleep(enable: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::Win32::System::Power::{
            SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
        };
        if enable {
            let _ = SetThreadExecutionState(
                ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED,
            );
        } else {
            let _ = SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
    #[cfg(not(windows))]
    {
        let _ = enable;
    }
}

/// Applies native Windows 10/11 dark titlebar (DWMWA_USE_IMMERSIVE_DARK_MODE) to this process's window.
pub fn apply_windows_dark_titlebar() {
    #[cfg(windows)]
    unsafe {
        use std::mem::size_of;
        use windows::Win32::Foundation::{BOOL, HWND, LPARAM};
        use windows::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_USE_IMMERSIVE_DARK_MODE,
        };
        use windows::Win32::System::Threading::GetCurrentProcessId;
        use windows::Win32::UI::WindowsAndMessaging::{EnumWindows, GetWindowThreadProcessId};

        unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
            let target_pid = lparam.0 as u32;
            let mut win_pid = 0u32;
            GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
            if win_pid == target_pid {
                let enable: BOOL = BOOL(1);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &enable as *const BOOL as *const _,
                    size_of::<BOOL>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    &enable as *const BOOL as *const _,
                    size_of::<BOOL>() as u32,
                );
            }
            BOOL(1)
        }

        let pid = GetCurrentProcessId();
        let _ = EnumWindows(Some(enum_cb), LPARAM(pid as isize));
    }
}

/// Toggles DWM-composited borderless fullscreen on Windows.
///
/// Standard `winit` borderless fullscreen sizes the OpenGL (WGL) window to the exact
/// monitor scanout rectangle and calls `ITaskbarList2::MarkFullscreenWindow`, which causes
/// NVIDIA/AMD OpenGL ICD drivers to bypass DWM composition (Direct Flip / Exclusive mode).
/// When DWM is bypassed, Discord and Windows Graphics Capture (WGC) stop receiving new
/// window frames and the stream freezes on the last frame.
///
/// Extending the borderless window by 1 pixel onto a non-adjacent monitor edge keeps the
/// OpenGL surface strictly inside DWM composition (fixing Discord/OBS window capture)
/// while hiding the taskbar and avoiding any visible gap or bleed onto other monitors.
#[cfg(windows)]
pub fn set_windows_borderless_fullscreen(enable: bool, always_on_top: bool) -> bool {
    win_fullscreen::set_borderless_fullscreen(enable, always_on_top)
}

#[cfg(windows)]
mod win_fullscreen {
    use std::mem::size_of;
    use std::sync::Mutex;
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Threading::GetCurrentProcessId;
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowLongW, GetWindowPlacement, GetWindowTextW, GetWindowThreadProcessId,
        IsWindowVisible, SetWindowLongW, SetWindowPlacement, SetWindowPos, GWL_EXSTYLE, GWL_STYLE,
        HWND_NOTOPMOST, HWND_TOP, HWND_TOPMOST, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOOWNERZORDER,
        SWP_NOSIZE, SWP_SHOWWINDOW, WINDOWPLACEMENT, WS_CAPTION, WS_EX_CLIENTEDGE,
        WS_EX_DLGMODALFRAME, WS_EX_STATICEDGE, WS_EX_TOPMOST, WS_EX_WINDOWEDGE, WS_MAXIMIZE,
        WS_MAXIMIZEBOX, WS_MINIMIZE, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
        WS_VISIBLE,
    };

    struct SavedWindowState {
        style: i32,
        ex_style: i32,
        placement: WINDOWPLACEMENT,
    }

    static SAVED_STATE: Mutex<Option<SavedWindowState>> = Mutex::new(None);

    struct FindWindowCtx {
        pid: u32,
        titled_hwnd: Option<HWND>,
        fallback_hwnd: Option<HWND>,
    }

    unsafe extern "system" fn find_window_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut FindWindowCtx);
        let mut win_pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut win_pid));
        if win_pid == ctx.pid && IsWindowVisible(hwnd).as_bool() {
            let mut buf = [0u16; 128];
            let len = GetWindowTextW(hwnd, &mut buf);
            if len > 0 {
                let title = String::from_utf16_lossy(&buf[..len as usize]);
                if title.contains("CamLink Player") {
                    ctx.titled_hwnd = Some(hwnd);
                    return BOOL(0);
                }
            }
            if ctx.fallback_hwnd.is_none() {
                ctx.fallback_hwnd = Some(hwnd);
            }
        }
        BOOL(1)
    }

    unsafe fn find_main_hwnd() -> Option<HWND> {
        let mut ctx = FindWindowCtx {
            pid: GetCurrentProcessId(),
            titled_hwnd: None,
            fallback_hwnd: None,
        };
        let _ = EnumWindows(
            Some(find_window_cb),
            LPARAM(&mut ctx as *mut FindWindowCtx as isize),
        );
        ctx.titled_hwnd.or(ctx.fallback_hwnd)
    }

    unsafe extern "system" fn collect_monitors_cb(
        _hmon: HMONITOR,
        _hdc: HDC,
        lprc: *mut RECT,
        lparam: LPARAM,
    ) -> BOOL {
        if !lprc.is_null() {
            let list = &mut *(lparam.0 as *mut Vec<RECT>);
            list.push(*lprc);
        }
        BOOL(1)
    }

    fn compute_dwm_safe_rect(mon: RECT, all_monitors: &[RECT]) -> (i32, i32, i32, i32) {
        let w = mon.right - mon.left;
        let h = mon.bottom - mon.top;

        let touches_bottom = all_monitors.iter().any(|r| {
            *r != mon && r.top == mon.bottom && r.left < mon.right && r.right > mon.left
        });
        if !touches_bottom {
            return (mon.left, mon.top, w, h + 1);
        }

        let touches_top = all_monitors.iter().any(|r| {
            *r != mon && r.bottom == mon.top && r.left < mon.right && r.right > mon.left
        });
        if !touches_top {
            return (mon.left, mon.top - 1, w, h + 1);
        }

        let touches_right = all_monitors.iter().any(|r| {
            *r != mon && r.left == mon.right && r.top < mon.bottom && r.bottom > mon.top
        });
        if !touches_right {
            return (mon.left, mon.top, w + 1, h);
        }

        let touches_left = all_monitors.iter().any(|r| {
            *r != mon && r.right == mon.left && r.top < mon.bottom && r.bottom > mon.top
        });
        if !touches_left {
            return (mon.left - 1, mon.top, w + 1, h);
        }

        (mon.left, mon.top, w, h + 1)
    }

    pub fn set_borderless_fullscreen(enable: bool, always_on_top: bool) -> bool {
        unsafe {
            let Some(hwnd) = find_main_hwnd() else {
                return false;
            };

            let mut saved_guard = SAVED_STATE.lock().unwrap();

            if enable {
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if !GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    return false;
                }

                if saved_guard.is_none() {
                    let style = GetWindowLongW(hwnd, GWL_STYLE);
                    let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                    let mut placement = WINDOWPLACEMENT {
                        length: size_of::<WINDOWPLACEMENT>() as u32,
                        ..Default::default()
                    };
                    let _ = GetWindowPlacement(hwnd, &mut placement);
                    *saved_guard = Some(SavedWindowState {
                        style,
                        ex_style,
                        placement,
                    });
                }

                let mut all_monitors: Vec<RECT> = Vec::new();
                let _ = EnumDisplayMonitors(
                    None,
                    None,
                    Some(collect_monitors_cb),
                    LPARAM(&mut all_monitors as *mut Vec<RECT> as isize),
                );

                let (x, y, w, h) = compute_dwm_safe_rect(mi.rcMonitor, &all_monitors);

                let cur_style = GetWindowLongW(hwnd, GWL_STYLE);
                let strip_style = (WS_CAPTION
                    | WS_THICKFRAME
                    | WS_MINIMIZEBOX
                    | WS_MAXIMIZEBOX
                    | WS_SYSMENU
                    | WS_MAXIMIZE
                    | WS_MINIMIZE)
                    .0 as i32;
                let new_style = (cur_style & !strip_style) | (WS_POPUP | WS_VISIBLE).0 as i32;
                SetWindowLongW(hwnd, GWL_STYLE, new_style);

                let cur_ex = GetWindowLongW(hwnd, GWL_EXSTYLE);
                let strip_ex = (WS_EX_DLGMODALFRAME
                    | WS_EX_CLIENTEDGE
                    | WS_EX_STATICEDGE
                    | WS_EX_WINDOWEDGE)
                    .0 as i32;
                SetWindowLongW(hwnd, GWL_EXSTYLE, cur_ex & !strip_ex);

                let z_order = if always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_TOP
                };
                let _ = SetWindowPos(
                    hwnd,
                    z_order,
                    x,
                    y,
                    w,
                    h,
                    SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                );
                true
            } else {
                let Some(saved) = saved_guard.take() else {
                    return false;
                };

                SetWindowLongW(hwnd, GWL_STYLE, saved.style);
                let mut restored_ex = saved.ex_style;
                if always_on_top {
                    restored_ex |= WS_EX_TOPMOST.0 as i32;
                } else {
                    restored_ex &= !(WS_EX_TOPMOST.0 as i32);
                }
                SetWindowLongW(hwnd, GWL_EXSTYLE, restored_ex);

                let _ = SetWindowPlacement(hwnd, &saved.placement);
                let z_order = if always_on_top {
                    HWND_TOPMOST
                } else {
                    HWND_NOTOPMOST
                };
                let _ = SetWindowPos(
                    hwnd,
                    z_order,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
                );
                drop(saved_guard);
                super::apply_windows_dark_titlebar();
                true
            }
        }
    }
}

pub fn open_path_or_url(target: &str) {
    #[cfg(windows)]
    unsafe {
        use std::os::windows::ffi::OsStrExt;
        use windows::core::PCWSTR;
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let wide: Vec<u16> = std::ffi::OsStr::new(target)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let op: Vec<u16> = std::ffi::OsStr::new("open")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(target).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(target).spawn();
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = target;
    }
}

#[inline]
fn yuv_bt709_to_rgb(y: f32, u: f32, v: f32) -> [f32; 3] {
    let y = (y - 16.0 / 255.0) * (255.0 / 219.0);
    let cb = u - 0.5;
    let cr = v - 0.5;
    let r = (y + 1.5748 * cr).clamp(0.0, 1.0);
    let g = (y - 0.1873 * cb - 0.4681 * cr).clamp(0.0, 1.0);
    let b = (y + 1.8556 * cb).clamp(0.0, 1.0);
    [r, g, b]
}

fn decode_frame_to_rgb_f32(
    width: u32,
    height: u32,
    format: PixelFormat,
    data: &[u8],
) -> Result<Vec<[f32; 3]>, String> {
    let w = width as usize;
    let h = height as usize;
    let pixels = w * h;
    let mut rgb = vec![[0.0f32; 3]; pixels];

    match format {
        PixelFormat::Bgra => {
            if data.len() < pixels * 4 {
                return Err("Truncated BGRA frame".into());
            }
            for (dst, src) in rgb.iter_mut().zip(data.chunks_exact(4)) {
                dst[0] = src[2] as f32 / 255.0;
                dst[1] = src[1] as f32 / 255.0;
                dst[2] = src[0] as f32 / 255.0;
            }
        }
        PixelFormat::Yuy2 => {
            if data.len() < pixels * 2 {
                return Err("Truncated YUY2 frame".into());
            }
            for i in 0..(pixels / 2) {
                let s = i * 4;
                let y0 = data[s] as f32 / 255.0;
                let u = data[s + 1] as f32 / 255.0;
                let y1 = data[s + 2] as f32 / 255.0;
                let v = data[s + 3] as f32 / 255.0;
                rgb[i * 2] = yuv_bt709_to_rgb(y0, u, v);
                rgb[i * 2 + 1] = yuv_bt709_to_rgb(y1, u, v);
            }
        }
        PixelFormat::Nv12 => {
            let y_len = pixels;
            let uv_len = (w / 2) * (h / 2) * 2;
            if data.len() < y_len + uv_len {
                return Err("Truncated NV12 frame".into());
            }
            let y_plane = &data[..y_len];
            let uv_plane = &data[y_len..];
            for y in 0..h {
                let uv_row = (y / 2) * w;
                for x in 0..w {
                    let yv = y_plane[y * w + x] as f32 / 255.0;
                    let uv_idx = uv_row + (x & !1);
                    let u = uv_plane[uv_idx] as f32 / 255.0;
                    let v = uv_plane[uv_idx + 1] as f32 / 255.0;
                    rgb[y * w + x] = yuv_bt709_to_rgb(yv, u, v);
                }
            }
        }
    }

    Ok(rgb)
}

/// Saves a captured frame as PNG with the active GPU image tuning applied,
/// and copies it to the system clipboard on Windows, Linux, and macOS.
pub fn save_screenshot_frame(
    width: u32,
    height: u32,
    format: PixelFormat,
    data: &[u8],
    cfg: ImageSettings,
) -> Result<(String, PathBuf), String> {
    if width == 0 || height == 0 {
        return Err("Empty frame".into());
    }

    let base = decode_frame_to_rgb_f32(width, height, format, data)?;
    let w = width as usize;
    let h = height as usize;

    let sharpness = cfg.sharpness as f32 / 100.0;
    let contrast = cfg.contrast as f32 / 100.0;
    let brightness = cfg.brightness as f32 / 100.0;
    let saturation = cfg.saturation as f32 / 100.0;

    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let ym = y.saturating_sub(1);
        let yp = (y + 1).min(h - 1);
        for x in 0..w {
            let xm = x.saturating_sub(1);
            let xp = (x + 1).min(w - 1);

            let mut c = base[y * w + x];

            if sharpness > 0.005 {
                let n = base[ym * w + x];
                let s = base[yp * w + x];
                let e = base[y * w + xp];
                let wv = base[y * w + xm];
                let k = sharpness * 1.75;
                for ch in 0..3 {
                    let neigh = (n[ch] + s[ch] + e[ch] + wv[ch]) * 0.25;
                    c[ch] = c[ch] + (c[ch] - neigh) * k;
                }
            }

            if cfg.full_range {
                for ch in 0..3 {
                    c[ch] = (c[ch] - (16.0 / 255.0)) * (255.0 / 219.0);
                }
            }

            for ch in 0..3 {
                c[ch] = (c[ch] - 0.5) * contrast + 0.5 + brightness;
            }

            let luma = c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722;
            let idx = (y * w + x) * 4;
            for ch in 0..3 {
                let v = (luma + (c[ch] - luma) * saturation).clamp(0.0, 1.0);
                rgba[idx + ch] = (v * 255.0).round() as u8;
            }
            rgba[idx + 3] = 255;
        }
    }

    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(width, height, rgba.clone()).ok_or("Invalid image dimensions")?;

    let dir = captures_dir();
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let filename = format!("CamLink_{stamp}.png");
    let path = dir.join(&filename);

    img.save(&path).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    {
        let mut bgra = vec![0u8; rgba.len()];
        for (s, d) in rgba.chunks_exact(4).zip(bgra.chunks_exact_mut(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }
        let _ = copy_bgra_to_clipboard(width, height, &bgra);
    }

    #[cfg(not(windows))]
    {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_image(arboard::ImageData {
                width: w,
                height: h,
                bytes: std::borrow::Cow::Owned(rgba),
            });
        }
    }

    Ok((filename, path))
}

#[cfg(windows)]
fn copy_bgra_to_clipboard(width: u32, height: u32, bgra: &[u8]) -> Result<(), String> {
    use std::mem::size_of;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL};
    use windows::Win32::Graphics::Gdi::{BITMAPINFOHEADER, BI_RGB};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

    const CF_DIB: u32 = 8;
    let row_bytes = (width as usize) * 4;
    let img_bytes = row_bytes * (height as usize);
    let total_size = size_of::<BITMAPINFOHEADER>() + img_bytes;

    unsafe {
        let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, total_size).map_err(|e| e.to_string())?;
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            return Err("GlobalLock failed".into());
        }

        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: img_bytes as u32,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        std::ptr::copy_nonoverlapping(
            &header as *const BITMAPINFOHEADER as *const u8,
            ptr,
            size_of::<BITMAPINFOHEADER>(),
        );
        std::ptr::copy_nonoverlapping(
            bgra.as_ptr(),
            ptr.add(size_of::<BITMAPINFOHEADER>()),
            img_bytes,
        );
        let _ = GlobalUnlock(hmem);

        if OpenClipboard(None).is_ok() {
            let _ = EmptyClipboard();
            let _ = SetClipboardData(CF_DIB, HANDLE(hmem.0));
            let _ = CloseClipboard();
            Ok(())
        } else {
            Err("OpenClipboard failed".into())
        }
    }
}

#[cfg(windows)]
fn known_folder_path_appdata() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_RoamingAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let pwstr = SHGetKnownFolderPath(&FOLDERID_RoamingAppData, KF_FLAG_DEFAULT, None).ok()?;
        let s = pwstr.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        s.map(PathBuf::from)
    }
}

#[cfg(windows)]
fn known_folder_path_pictures() -> Option<PathBuf> {
    use windows::Win32::UI::Shell::{FOLDERID_Pictures, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    unsafe {
        let pwstr = SHGetKnownFolderPath(&FOLDERID_Pictures, KF_FLAG_DEFAULT, None).ok()?;
        let s = pwstr.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(pwstr.0 as *const _));
        s.map(PathBuf::from)
    }
}

/// Cleans up any `.old` executable left over from a previous in-place self-update.
pub fn cleanup_old_binary() {
    if let Ok(exe) = std::env::current_exe() {
        let old = exe.with_extension("old");
        if old.exists() {
            let _ = fs::remove_file(&old);
        }
    }
}

/// Replaces the running executable in-place with `staged_binary` without running any installer.
/// If `relaunch` is true, immediately starts the updated binary and exits the current process.
pub fn apply_in_place_update(staged_binary: &Path, relaunch: bool) {
    if !staged_binary.exists() {
        return;
    }
    let Ok(current_exe) = std::env::current_exe() else {
        return;
    };

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let old_exe = current_exe.with_extension("old");
        let _ = fs::remove_file(&old_exe);

        let swapped_directly = fs::rename(&current_exe, &old_exe).is_ok() && {
            let placed = fs::rename(staged_binary, &current_exe).is_ok()
                || (fs::copy(staged_binary, &current_exe).is_ok() && {
                    let _ = fs::remove_file(staged_binary);
                    true
                });
            if !placed {
                let _ = fs::rename(&old_exe, &current_exe);
            }
            placed
        };

        if swapped_directly {
            if relaunch {
                let _ = std::process::Command::new(&current_exe).spawn();
                std::process::exit(0);
            }
            return;
        }

        let src = staged_binary.to_string_lossy();
        let dst = current_exe.to_string_lossy();
        let cmd = if relaunch {
            format!("ping 127.0.0.1 -n 2 > nul & move /Y \"{src}\" \"{dst}\" & start \"\" \"{dst}\"")
        } else {
            format!("ping 127.0.0.1 -n 2 > nul & move /Y \"{src}\" \"{dst}\"")
        };
        let _ = std::process::Command::new("cmd.exe")
            .args(["/C", &cmd])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
        if relaunch {
            std::process::exit(0);
        }
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(staged_binary, fs::Permissions::from_mode(0o755));

        let swapped = fs::rename(staged_binary, &current_exe).is_ok()
            || (fs::copy(staged_binary, &current_exe).is_ok() && {
                let _ = fs::remove_file(staged_binary);
                true
            });

        if swapped {
            if relaunch {
                let _ = std::process::Command::new(&current_exe).spawn();
                std::process::exit(0);
            }
            return;
        }

        #[cfg(target_os = "linux")]
        if relaunch {
            let _ = std::process::Command::new("pkexec")
                .args([
                    "install",
                    "-m",
                    "755",
                    &staged_binary.to_string_lossy(),
                    &current_exe.to_string_lossy(),
                ])
                .status();
            let _ = fs::remove_file(staged_binary);
            let _ = std::process::Command::new(&current_exe).spawn();
            std::process::exit(0);
        }
    }

    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (staged_binary, relaunch, current_exe);
    }
}
