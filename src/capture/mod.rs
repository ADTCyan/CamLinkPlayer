use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[cfg(windows)]
mod mf_windows;
#[cfg(target_os = "linux")]
mod v4l2_linux;
#[cfg(target_os = "macos")]
mod avf_macos;

pub const CAPTURE_KEYWORDS: &[&str] = &[
    "cam link",
    "camlink",
    "ugreen",
    "usb video",
    "usb3",
    "hdmi",
    "capture",
    "ms2109",
    "ms2130",
    "elgato",
    "avermedia",
    "shadowcast",
    "fhd",
];

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Bgra,
    Yuy2,
    Nv12,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CaptureMode {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoDevice {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Default)]
pub struct VideoTelemetry {
    pub width: u32,
    pub height: u32,
    pub fps: f32,
    pub frame_time_ms: f32,
}

pub struct SharedFrame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
    pub frame_id: u64,
    pub telemetry: VideoTelemetry,
    pub supported_modes: Vec<CaptureMode>,
    pub error: Option<String>,
    pub disconnected: bool,
}

impl Default for SharedFrame {
    fn default() -> Self {
        Self {
            width: 0,
            height: 0,
            format: PixelFormat::Bgra,
            data: Vec::new(),
            frame_id: 0,
            telemetry: VideoTelemetry::default(),
            supported_modes: Vec::new(),
            error: None,
            disconnected: false,
        }
    }
}

pub struct VideoCapture {
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pub shared: Arc<Mutex<SharedFrame>>,
}

impl VideoCapture {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            shared: Arc::new(Mutex::new(SharedFrame::default())),
        }
    }

    pub fn enumerate_devices() -> Vec<VideoDevice> {
        #[cfg(windows)]
        {
            mf_windows::enumerate_video_devices()
        }
        #[cfg(target_os = "linux")]
        {
            v4l2_linux::enumerate_video_devices()
        }
        #[cfg(target_os = "macos")]
        {
            avf_macos::enumerate_video_devices()
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            Vec::new()
        }
    }

    pub fn auto_pick_capture_device(devices: &[VideoDevice]) -> Option<&VideoDevice> {
        devices.iter().find(|d| {
            let lower = d.label.to_lowercase();
            CAPTURE_KEYWORDS.iter().any(|kw| lower.contains(kw))
        })
    }

    pub fn start(
        &mut self,
        device_id: String,
        target_dims: Option<(u32, u32, u32)>,
        ctx: egui::Context,
    ) {
        self.stop();

        let stop_flag = Arc::new(AtomicBool::new(false));
        self.stop_flag = Arc::clone(&stop_flag);

        {
            let mut s = self.shared.lock().unwrap();
            s.error = None;
            s.disconnected = false;
            s.telemetry = VideoTelemetry::default();
        }

        let shared = Arc::clone(&self.shared);
        let handle = std::thread::Builder::new()
            .name("camlink-video".into())
            .spawn(move || {
                #[cfg(windows)]
                mf_windows::run_capture_loop(device_id, target_dims, stop_flag, shared, ctx);

                #[cfg(target_os = "linux")]
                v4l2_linux::run_capture_loop(device_id, target_dims, stop_flag, shared, ctx);

                #[cfg(target_os = "macos")]
                avf_macos::run_capture_loop(device_id, target_dims, stop_flag, shared, ctx);

                #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
                {
                    let _ = (device_id, target_dims, stop_flag, ctx);
                    let mut s = shared.lock().unwrap();
                    s.error = Some("Video capture unsupported on this platform.".into());
                }
            })
            .ok();

        self.worker = handle;
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = self.worker.take() {
            let _ = handle.join();
        }
    }

    pub fn snapshot_frame(&self) -> Option<(u32, u32, PixelFormat, Vec<u8>)> {
        let s = self.shared.lock().unwrap();
        if s.width > 0 && s.height > 0 && !s.data.is_empty() {
            Some((s.width, s.height, s.format, s.data.clone()))
        } else {
            None
        }
    }
}

impl Drop for VideoCapture {
    fn drop(&mut self) {
        self.stop();
    }
}
