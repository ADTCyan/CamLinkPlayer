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

pub struct CapturedFrame {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

pub struct SharedFrame {
    pub latest: Option<Arc<CapturedFrame>>,
    pub frame_id: u64,
    pub telemetry: VideoTelemetry,
    pub supported_modes: Vec<CaptureMode>,
    pub error: Option<String>,
    pub disconnected: bool,
    recycle_pool: Vec<Vec<u8>>,
}

impl Default for SharedFrame {
    fn default() -> Self {
        Self {
            latest: None,
            frame_id: 0,
            telemetry: VideoTelemetry::default(),
            supported_modes: Vec::new(),
            error: None,
            disconnected: false,
            recycle_pool: Vec::with_capacity(2),
        }
    }
}

impl SharedFrame {
    /// Publishes a newly captured frame and returns a recycled buffer for the capture thread
    /// to reuse on the next frame (zero allocations in steady state).
    pub fn publish_frame(
        &mut self,
        width: u32,
        height: u32,
        format: PixelFormat,
        data: Vec<u8>,
    ) -> Vec<u8> {
        let prev = self.latest.replace(Arc::new(CapturedFrame {
            width,
            height,
            format,
            data,
        }));
        self.frame_id = self.frame_id.wrapping_add(1);
        self.telemetry.width = width;
        self.telemetry.height = height;

        if let Some(old_arc) = prev {
            if let Ok(old_frame) = Arc::try_unwrap(old_arc) {
                return old_frame.data;
            }
        }
        self.recycle_pool.pop().unwrap_or_default()
    }

    /// Returns a buffer from a finished renderer frame back to the pool if no longer shared.
    pub fn recycle_frame(&mut self, frame: Arc<CapturedFrame>) {
        if self.recycle_pool.len() < 2 {
            if let Ok(owned) = Arc::try_unwrap(frame) {
                self.recycle_pool.push(owned.data);
            }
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

    pub fn snapshot_frame(&self) -> Option<Arc<CapturedFrame>> {
        let s = self.shared.lock().unwrap();
        s.latest
            .as_ref()
            .filter(|f| f.width > 0 && f.height > 0 && !f.data.is_empty())
            .cloned()
    }
}

impl Drop for VideoCapture {
    fn drop(&mut self) {
        self.stop();
    }
}
