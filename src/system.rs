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
        use windows::Win32::System::Threading::{
            GetCurrentProcess, SetPriorityClass, ABOVE_NORMAL_PRIORITY_CLASS,
        };
        let _ = SetPriorityClass(GetCurrentProcess(), ABOVE_NORMAL_PRIORITY_CLASS);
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
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = target;
    }
}

/// Saves a BGRA8 frame as PNG in `Pictures/CamLink Captures/` and copies it to the Windows clipboard.
pub fn save_screenshot_bgra(
    width: u32,
    height: u32,
    bgra: &[u8],
) -> Result<(String, PathBuf), String> {
    if width == 0 || height == 0 || bgra.len() < (width as usize * height as usize * 4) {
        return Err("Empty frame buffer".into());
    }

    let mut rgba = vec![0u8; (width as usize) * (height as usize) * 4];
    for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
        dst[0] = src[2];
        dst[1] = src[1];
        dst[2] = src[0];
        dst[3] = 255;
    }

    let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
        ImageBuffer::from_raw(width, height, rgba).ok_or("Invalid image dimensions")?;

    let dir = captures_dir();
    let stamp = Local::now().format("%Y-%m-%d_%H-%M-%S");
    let filename = format!("CamLink_{stamp}.png");
    let path = dir.join(&filename);

    img.save(&path).map_err(|e| e.to_string())?;

    #[cfg(windows)]
    {
        let _ = copy_bgra_to_clipboard(width, height, bgra);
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
            biHeight: -(height as i32), // top-down DIB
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

        // Windows allows renaming a running .exe on the same volume, enabling an instant atomic swap.
        let swapped_directly = fs::rename(&current_exe, &old_exe).is_ok() && {
            let placed = fs::rename(staged_binary, &current_exe).is_ok()
                || (fs::copy(staged_binary, &current_exe).is_ok() && {
                    let _ = fs::remove_file(staged_binary);
                    true
                });
            if !placed {
                // Rollback if copy/rename failed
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

        // Fallback: hidden background helper waits ~1s for process exit, swaps binary, and optionally relaunches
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

    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(staged_binary, fs::Permissions::from_mode(0o755));

        // On Linux, rename/replace over a running binary works if we have write permission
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

        // If installed system-wide (/usr/bin/camlink-player), elevate only the single binary copy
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

    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (staged_binary, relaunch, current_exe);
    }
}
