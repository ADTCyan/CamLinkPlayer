use serde::Deserialize;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

pub const GITHUB_OWNER: &str = "ADTCyan";
pub const GITHUB_REPO: &str = "CamLinkPlayer";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct UpdateInfo {
    pub version: String,
    pub asset_url: Option<String>,
    pub asset_size: u64,
}

#[derive(Debug, Clone)]
pub enum UpdateEvent {
    Checking,
    Downloading {
        version: String,
        percent: f32,
    },
    Ready {
        version: String,
        staged_path: PathBuf,
    },
    NotAvailable {
        manual: bool,
    },
    Error {
        manual: bool,
    },
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: Option<String>,
    name: Option<String>,
    draft: Option<bool>,
    assets: Option<Vec<GhAsset>>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: Option<u64>,
}

pub struct Updater {
    events: Arc<Mutex<Vec<UpdateEvent>>>,
}

impl Updater {
    pub fn new() -> Self {
        Self {
            events: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn drain_events(&self) -> Vec<UpdateEvent> {
        let mut guard = self.events.lock().unwrap();
        std::mem::take(&mut *guard)
    }

    /// Checks GitHub Releases and, if a newer version with a raw binary asset is found,
    /// silently downloads and stages it in the background without interrupting the user.
    pub fn check_and_download_in_background(&self, manual: bool, ctx: egui::Context) {
        let events = Arc::clone(&self.events);
        events.lock().unwrap().push(UpdateEvent::Checking);
        ctx.request_repaint();

        thread::spawn(move || {
            let info = match fetch_latest_release() {
                Ok(Some(i)) => i,
                Ok(None) => {
                    events
                        .lock()
                        .unwrap()
                        .push(UpdateEvent::NotAvailable { manual });
                    ctx.request_repaint();
                    return;
                }
                Err(_) => {
                    events.lock().unwrap().push(UpdateEvent::Error { manual });
                    ctx.request_repaint();
                    return;
                }
            };

            let Some(url) = info.asset_url.clone() else {
                events.lock().unwrap().push(UpdateEvent::Error { manual });
                ctx.request_repaint();
                return;
            };

            let staged_path = staged_binary_path(&info.version);
            if let Some(parent) = staged_path.parent() {
                let _ = fs::create_dir_all(parent);
            }

            // If already downloaded & valid in this version, reuse immediately
            if is_valid_executable(&staged_path) {
                events.lock().unwrap().push(UpdateEvent::Ready {
                    version: info.version,
                    staged_path,
                });
                ctx.request_repaint();
                return;
            }

            let version = info.version.clone();
            events.lock().unwrap().push(UpdateEvent::Downloading {
                version: version.clone(),
                percent: 0.0,
            });
            ctx.request_repaint();

            let res = download_file(&url, &staged_path, info.asset_size, |pct| {
                events.lock().unwrap().push(UpdateEvent::Downloading {
                    version: version.clone(),
                    percent: pct,
                });
                ctx.request_repaint();
            });

            match res {
                Ok(()) if is_valid_executable(&staged_path) => {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = fs::set_permissions(&staged_path, fs::Permissions::from_mode(0o755));
                    }
                    events.lock().unwrap().push(UpdateEvent::Ready {
                        version,
                        staged_path,
                    });
                }
                _ => {
                    let _ = fs::remove_file(&staged_path);
                    events.lock().unwrap().push(UpdateEvent::Error { manual });
                }
            }
            ctx.request_repaint();
        });
    }
}

fn staged_binary_path(version: &str) -> PathBuf {
    let dir = crate::system::app_data_dir().join("updates");
    #[cfg(windows)]
    {
        dir.join(format!("CamLinkPlayer-{version}.exe"))
    }
    #[cfg(not(windows))]
    {
        dir.join(format!("camlink-player-{version}"))
    }
}

fn is_valid_executable(path: &PathBuf) -> bool {
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let Ok(meta) = f.metadata() else {
        return false;
    };
    if meta.len() < 256 * 1024 {
        return false;
    }
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    #[cfg(windows)]
    {
        magic[0] == b'M' && magic[1] == b'Z'
    }
    #[cfg(target_os = "linux")]
    {
        magic == [0x7F, b'E', b'L', b'F']
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        true
    }
}

fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
    let trimmed = s.trim_start_matches(|c: char| !c.is_ascii_digit());
    let mut parts = trimmed
        .split(|c: char| !c.is_ascii_digit())
        .filter(|p| !p.is_empty());
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    Some((major, minor, patch))
}

fn is_newer(remote: &str, local: &str) -> bool {
    match (parse_semver(remote), parse_semver(local)) {
        (Some(r), Some(l)) => r > l,
        _ => false,
    }
}

fn pick_raw_binary_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    #[cfg(windows)]
    {
        // Pick the raw executable binary (not the NSIS Setup installer)
        assets.iter().find(|a| {
            let l = a.name.to_lowercase();
            l.ends_with(".exe")
                && !l.contains("setup")
                && !l.contains("installer")
                && !l.contains("uninstaller")
        })
    }
    #[cfg(target_os = "linux")]
    {
        // Pick the raw Linux binary (not the .deb package)
        assets.iter().find(|a| {
            let l = a.name.to_lowercase();
            l.contains("linux") && !l.ends_with(".deb") && !l.ends_with(".tar.gz")
        })
    }
    #[cfg(target_os = "macos")]
    {
        // Pick the raw macOS binary (not the .dmg disk image)
        assets.iter().find(|a| {
            let l = a.name.to_lowercase();
            l.contains("macos") && !l.ends_with(".dmg") && !l.ends_with(".zip")
        })
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = assets;
        None
    }
}

fn fetch_latest_release() -> Result<Option<UpdateInfo>, String> {
    let ua = format!("CamLink-Player/{CURRENT_VERSION}");
    let latest_url =
        format!("https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/latest");

    let release: Option<GhRelease> = match ureq::get(&latest_url)
        .set("User-Agent", &ua)
        .set("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(resp) => resp.into_json::<GhRelease>().ok(),
        Err(ureq::Error::Status(404, _)) => {
            let list_url = format!(
                "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases?per_page=5"
            );
            let resp = ureq::get(&list_url)
                .set("User-Agent", &ua)
                .set("Accept", "application/vnd.github+json")
                .call()
                .map_err(|e| e.to_string())?;
            let list: Vec<GhRelease> = resp.into_json().map_err(|e| e.to_string())?;
            list.into_iter().find(|r| !r.draft.unwrap_or(false))
        }
        Err(e) => return Err(e.to_string()),
    };

    let Some(rel) = release else {
        return Ok(None);
    };

    let tag = rel.tag_name.as_deref().or(rel.name.as_deref()).unwrap_or("");
    let Some((maj, min, pat)) = parse_semver(tag) else {
        return Ok(None);
    };
    let remote_ver = format!("{maj}.{min}.{pat}");

    if !is_newer(&remote_ver, CURRENT_VERSION) {
        return Ok(None);
    }

    let assets = rel.assets.unwrap_or_default();
    let asset = pick_raw_binary_asset(&assets);

    Ok(Some(UpdateInfo {
        version: remote_ver,
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        asset_size: asset.and_then(|a| a.size).unwrap_or(0),
    }))
}

fn download_file<F>(
    url: &str,
    dest: &PathBuf,
    expected_size: u64,
    mut on_progress: F,
) -> Result<(), String>
where
    F: FnMut(f32),
{
    let ua = format!("CamLink-Player/{CURRENT_VERSION}");
    let resp = ureq::get(url)
        .set("User-Agent", &ua)
        .call()
        .map_err(|e| e.to_string())?;

    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(expected_size);

    let part = dest.with_extension("part");
    let mut file = File::create(&part).map_err(|e| e.to_string())?;
    let mut reader = resp.into_reader();
    let mut buf = [0u8; 64 * 1024];
    let mut received: u64 = 0;
    let mut last_emit = std::time::Instant::now();

    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        received += n as u64;

        if last_emit.elapsed().as_millis() >= 150 || (total > 0 && received >= total) {
            last_emit = std::time::Instant::now();
            let pct = if total > 0 {
                ((received as f32 / total as f32) * 100.0).min(100.0)
            } else {
                0.0
            };
            on_progress(pct);
        }
    }

    drop(file);
    let _ = fs::remove_file(dest);
    fs::rename(&part, dest).map_err(|e| e.to_string())?;
    Ok(())
}
