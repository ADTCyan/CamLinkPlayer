# CamLink Player

**Ultra-low latency console and HDMI capture card monitor for Windows, macOS, and Linux — written in native Rust.**

CamLink Player lets you play PS5, Nintendo Switch, Xbox, or any HDMI source directly on your PC monitor through a USB capture card (Elgato Cam Link, Ugreen, AverMedia, MS2109/MS2130, ShadowCast, etc.).

Rewritten from scratch in **native Rust** for **v2.0.0** (no Electron or Chromium), the application is ~6 MB, starts instantly, and talks directly to native OS APIs (Windows Media Foundation, WASAPI, V4L2, OpenGL).

---

## Download & Installation

Download the latest release from the [**Releases**](https://github.com/ADTCyan/CamLinkPlayer/releases/latest) page:

### Windows (x64)
- **Installer (recommended)**: `CamLinkPlayer-Setup-2.0.1.exe` — bilingual EN/FR setup wizard, Start Menu and Desktop shortcuts, integrated Windows uninstaller.
- **Portable**: `CamLinkPlayer-windows-x64.exe` — standalone executable, no installation required.

### macOS (Apple Silicon)
- **Disk image (`.dmg`)**: `CamLinkPlayer-2.0.1-macos.dmg` — drag **CamLink Player** to your `Applications` folder.

### Linux (Debian / Ubuntu x64)
- **`.deb` package**:
  ```bash
  sudo apt install ./camlink-player_2.0.1_amd64.deb
  ```
- **Standalone binary**: `camlink-player-linux-x64` (`chmod +x camlink-player-linux-x64 && ./camlink-player-linux-x64`).

---

## Features (v2.0.0)

- **Native Low-Latency Video Capture**
  - **Windows**: Windows Media Foundation (`MF_LOW_LATENCY`) with automatic format negotiation (`1080p60`, `720p60`, `1080p120`, `1440p60`, `4K60`, `Auto`).
  - **Linux**: Video4Linux2 (`V4L2`, MJPG and YUYV) with automatic USB capture card detection.
  - Instant stream reconnect (`R`) and automatic signal-loss detection.
- **Single-Pass OpenGL GPU Rendering**
  - Switch between **GPU Direct** (lowest latency, no VSync on Windows) and **Smooth VSync** (tear-free).
  - Zero-latency real-time GPU picture tuning: **Full RGB Range (`16-235` to `0-255`)** for deep HDMI blacks, **GPU Sharpness (CAS)**, Contrast, Saturation, Brightness, and aspect ratio modes (`16:9 Fit`, `Fill`, `Stretch`).
- **Low-Latency Audio & Output Routing**
  - **Windows (WASAPI)** and **Linux (ALSA / PipeWire / PulseAudio via CPAL)**.
  - Select any capture audio input (or none) and route to any PC output device (headset, speakers, or system default).
  - Volume (`0-100%`), Mute (`M`), audio sync offset (`0-250 ms` with `0 ms`, `35 ms`, `65 ms` presets), and live audio latency telemetry.
- **Sober, Minimal Interface**
  - Auto-hiding floating bottom dock with 4 tabs (*Stream*, *Audio*, *Picture*, *System*) and crisp vector icons.
  - Compact telemetry HUD (resolution, FPS, frame time in `ms`, GPU mode, audio latency) with pin toggle (`T`).
  - Instant PNG screenshots (`S`) saved to `Pictures/CamLink Captures` and copied to the clipboard.
  - Always-on-Top (`P`), display sleep prevention, elevated process priority, persistent settings, and bilingual **English / French** UI.
- **Silent Background Updates**
  - Automatically checks GitHub Releases on startup (or manually in *System*).
  - Downloads only the updated binary in the background with **no reinstall wizard**: apply immediately via the *Restart* button or automatically when closing the app.

---

## Keyboard Shortcuts

| Key | Action |
| :--- | :--- |
| `F` / Double-click | Toggle fullscreen |
| `Esc` | Close panel or exit fullscreen |
| `M` | Mute / unmute audio |
| `+` / `-` | Adjust volume (±5%) |
| `S` | Instant PNG screenshot (disk + clipboard) |
| `T` | Pin / auto-hide telemetry HUD |
| `P` | Toggle Always-on-Top |
| `R` | Reconnect video stream |
| `H` | Show / hide interface |

---

## Building from Source

### Windows (MSVC)

```powershell
cargo build --release
```

### Linux (Debian / Ubuntu)

```bash
sudo apt install build-essential pkg-config libasound2-dev libclang-dev
cargo build --release
```

### Build Windows (`.exe` NSIS) & Linux (`.deb`) Installers from Linux

```bash
sudo apt install gcc-mingw-w64-x86-64 nsis
rustup target add x86_64-pc-windows-gnu
cargo build --release
cargo build --release --target x86_64-pc-windows-gnu
./packaging/build-installers.sh
```

Installers are generated in `dist/` (`CamLinkPlayer-Setup-2.0.0.exe` and `camlink-player_2.0.0_amd64.deb`).

---

## License

ISC — © ADTCyan
