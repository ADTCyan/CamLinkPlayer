use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    Fr,
    En,
}

impl Default for Language {
    fn default() -> Self {
        Self::Fr
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResolutionPreset {
    #[serde(rename = "1080p60")]
    P1080F60,
    #[serde(rename = "720p60")]
    P720F60,
    #[serde(rename = "1080p120")]
    P1080F120,
    #[serde(rename = "1440p60")]
    P1440F60,
    #[serde(rename = "4k60")]
    P4kF60,
    #[serde(rename = "auto")]
    Auto,
}

impl Default for ResolutionPreset {
    fn default() -> Self {
        Self::P1080F60
    }
}

impl ResolutionPreset {
    pub const ALL: &'static [ResolutionPreset] = &[
        ResolutionPreset::P1080F60,
        ResolutionPreset::P720F60,
        ResolutionPreset::P1080F120,
        ResolutionPreset::P1440F60,
        ResolutionPreset::P4kF60,
        ResolutionPreset::Auto,
    ];

    /// Target (width, height, fps), or None for Auto (best native).
    pub fn target_dims(self) -> Option<(u32, u32, u32)> {
        match self {
            Self::P1080F60 => Some((1920, 1080, 60)),
            Self::P720F60 => Some((1280, 720, 60)),
            Self::P1080F120 => Some((1920, 1080, 120)),
            Self::P1440F60 => Some((2560, 1440, 60)),
            Self::P4kF60 => Some((3840, 2160, 60)),
            Self::Auto => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RenderMode {
    #[serde(rename = "gpu-direct")]
    GpuDirect,
    #[serde(rename = "vsync")]
    VsyncSmooth,
}

impl Default for RenderMode {
    fn default() -> Self {
        Self::GpuDirect
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AspectMode {
    Contain,
    Cover,
    Fill,
}

impl Default for AspectMode {
    fn default() -> Self {
        Self::Contain
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowBounds {
    pub width: f32,
    pub height: f32,
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub is_maximized: bool,
}

impl Default for WindowBounds {
    fn default() -> Self {
        Self {
            width: 1280.0,
            height: 720.0,
            x: None,
            y: None,
            is_maximized: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageSettings {
    pub full_range: bool,
    pub sharpness: i32,  // 0..=100
    pub contrast: i32,   // 70..=140
    pub saturation: i32, // 50..=160
    pub brightness: i32, // -25..=25
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            full_range: false,
            sharpness: 0,
            contrast: 100,
            saturation: 100,
            brightness: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub language: Language,
    pub video_device_id: String,
    pub video_device_label: String,
    pub audio_device_id: String,
    pub audio_device_label: String,
    pub audio_explicit_none: bool,
    pub audio_output_id: String,
    pub audio_output_label: String,
    pub resolution_preset: ResolutionPreset,
    pub custom_mode: Option<(u32, u32, u32)>,
    pub render_mode: RenderMode,
    pub volume: i32,      // 0..=100
    pub muted: bool,
    pub audio_delay: i32, // 0..=250 ms
    pub audio_exclusive: bool,
    pub aspect_mode: AspectMode,
    pub image: ImageSettings,
    pub pin_hud: bool,
    pub always_on_top: bool,
    pub window_bounds: WindowBounds,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            language: Language::Fr,
            video_device_id: String::new(),
            video_device_label: String::new(),
            audio_device_id: String::new(),
            audio_device_label: String::new(),
            audio_explicit_none: false,
            audio_output_id: "default".to_string(),
            audio_output_label: String::new(),
            resolution_preset: ResolutionPreset::P1080F60,
            custom_mode: None,
            render_mode: RenderMode::GpuDirect,
            volume: 100,
            muted: false,
            audio_delay: 0,
            audio_exclusive: false,
            aspect_mode: AspectMode::Contain,
            image: ImageSettings::default(),
            pin_hud: false,
            always_on_top: false,
            window_bounds: WindowBounds::default(),
        }
    }
}

impl AppSettings {
    pub fn settings_path() -> PathBuf {
        crate::system::app_data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(parsed) = serde_json::from_str::<Self>(&raw) {
                return parsed;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let path = Self::settings_path();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }
}
