use crate::capture::CAPTURE_KEYWORDS;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

#[cfg(windows)]
mod wasapi_windows;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod cpal_linux;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub label: String,
}

pub struct AudioParams {
    pub volume_pct: AtomicU32,
    pub muted: AtomicBool,
    pub delay_ms: AtomicU32,
    pub latency_ms: AtomicU32,
    pub level_milli: AtomicU32, // 0..=1000 for VU meter
    pub active: AtomicBool,
}

impl AudioParams {
    fn new() -> Self {
        Self {
            volume_pct: AtomicU32::new(100),
            muted: AtomicBool::new(false),
            delay_ms: AtomicU32::new(0),
            latency_ms: AtomicU32::new(0),
            level_milli: AtomicU32::new(0),
            active: AtomicBool::new(false),
        }
    }
}

pub struct AudioPipeline {
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pub params: Arc<AudioParams>,
}

impl AudioPipeline {
    pub fn new() -> Self {
        Self {
            stop_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            params: Arc::new(AudioParams::new()),
        }
    }

    pub fn enumerate_inputs() -> Vec<AudioDevice> {
        #[cfg(windows)]
        {
            wasapi_windows::enumerate_audio_devices(true)
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            cpal_linux::enumerate_audio_devices(true)
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            Vec::new()
        }
    }

    pub fn enumerate_outputs() -> Vec<AudioDevice> {
        #[cfg(windows)]
        {
            wasapi_windows::enumerate_audio_devices(false)
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            cpal_linux::enumerate_audio_devices(false)
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        {
            Vec::new()
        }
    }

    pub fn auto_pick_capture_audio(devices: &[AudioDevice]) -> Option<&AudioDevice> {
        devices.iter().find(|d| {
            let lower = d.label.to_lowercase();
            CAPTURE_KEYWORDS.iter().any(|kw| lower.contains(kw))
        })
    }

    pub fn set_volume(&self, volume_pct: i32) {
        self.params
            .volume_pct
            .store(volume_pct.clamp(0, 100) as u32, Ordering::Relaxed);
    }

    pub fn set_muted(&self, muted: bool) {
        self.params.muted.store(muted, Ordering::Relaxed);
    }

    pub fn set_delay_ms(&self, delay_ms: i32) {
        self.params
            .delay_ms
            .store(delay_ms.clamp(0, 250) as u32, Ordering::Relaxed);
    }

    pub fn latency_ms(&self) -> Option<u32> {
        if self.params.active.load(Ordering::Relaxed) {
            Some(self.params.latency_ms.load(Ordering::Relaxed))
        } else {
            None
        }
    }

    /// Smoothed peak audio level in 0.0..=1.0 for the VU meter.
    pub fn level(&self) -> f32 {
        if self.params.active.load(Ordering::Relaxed) {
            self.params.level_milli.load(Ordering::Relaxed) as f32 / 1000.0
        } else {
            0.0
        }
    }

    pub fn start(&mut self, input_id: String, output_id: String, exclusive: bool) {
        self.stop();
        if input_id.is_empty() || input_id == "none" {
            return;
        }

        let stop_flag = Arc::new(AtomicBool::new(false));
        self.stop_flag = Arc::clone(&stop_flag);
        let params = Arc::clone(&self.params);

        let handle = std::thread::Builder::new()
            .name("camlink-audio".into())
            .spawn(move || {
                #[cfg(windows)]
                wasapi_windows::run_audio_loop(input_id, output_id, exclusive, stop_flag, params);

                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    let _ = exclusive;
                    cpal_linux::run_audio_loop(input_id, output_id, stop_flag, params);
                }

                #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
                {
                    let _ = (input_id, output_id, exclusive, stop_flag, params);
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
        self.params.active.store(false, Ordering::Relaxed);
        self.params.latency_ms.store(0, Ordering::Relaxed);
        self.params.level_milli.store(0, Ordering::Relaxed);
    }
}

impl Drop for AudioPipeline {
    fn drop(&mut self) {
        self.stop();
    }
}
