use super::{PixelFormat, SharedFrame, VideoDevice};
use nokhwa::pixel_format::RgbFormat;
use nokhwa::utils::{
    ApiBackend, CameraFormat, CameraIndex, FrameFormat, RequestedFormat, RequestedFormatType,
    Resolution,
};
use nokhwa::Camera;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub fn enumerate_video_devices() -> Vec<VideoDevice> {
    let mut out = Vec::new();
    if let Ok(infos) = nokhwa::query(ApiBackend::AVFoundation) {
        for info in infos {
            let id = match info.index() {
                CameraIndex::Index(i) => i.to_string(),
                CameraIndex::String(s) => s.clone(),
            };
            out.push(VideoDevice {
                id,
                label: info.human_name(),
            });
        }
    }
    out
}

pub fn run_capture_loop(
    device_id: String,
    target_dims: Option<(u32, u32, u32)>,
    stop_flag: Arc<AtomicBool>,
    shared: Arc<Mutex<SharedFrame>>,
    ctx: egui::Context,
) {
    let index = match device_id.parse::<u32>() {
        Ok(i) => CameraIndex::Index(i),
        Err(_) => CameraIndex::String(device_id),
    };

    let req = if let Some((w, h, fps)) = target_dims {
        RequestedFormat::new::<RgbFormat>(RequestedFormatType::Closest(CameraFormat::new(
            Resolution::new(w, h),
            FrameFormat::MJPEG,
            fps,
        )))
    } else {
        RequestedFormat::new::<RgbFormat>(RequestedFormatType::AbsoluteHighestFrameRate)
    };

    let mut cam = match Camera::new(index, req) {
        Ok(c) => c,
        Err(e) => {
            shared.lock().unwrap().error = Some(format!("AVFoundation open failed: {e}"));
            ctx.request_repaint();
            return;
        }
    };

    if let Err(e) = cam.open_stream() {
        shared.lock().unwrap().error = Some(format!("AVFoundation stream failed: {e}"));
        ctx.request_repaint();
        return;
    }

    let mut local_bgra = Vec::new();
    let mut frame_count: u32 = 0;
    let mut stats_start = Instant::now();
    let mut last_frame_at: Option<Instant> = None;
    let mut avg_interval_ms: f32 = 0.0;

    while !stop_flag.load(Ordering::Relaxed) {
        let frame = match cam.frame() {
            Ok(f) => f,
            Err(_) => {
                shared.lock().unwrap().disconnected = true;
                ctx.request_repaint();
                break;
            }
        };

        let Ok(rgb_img) = frame.decode_image::<RgbFormat>() else {
            continue;
        };
        let w = rgb_img.width();
        let h = rgb_img.height();
        let raw = rgb_img.into_raw();
        local_bgra.resize((w as usize) * (h as usize) * 4, 255);
        for (s, d) in raw.chunks_exact(3).zip(local_bgra.chunks_exact_mut(4)) {
            d[0] = s[2];
            d[1] = s[1];
            d[2] = s[0];
            d[3] = 255;
        }

        let now = Instant::now();
        if let Some(prev) = last_frame_at {
            let dt_ms = prev.elapsed().as_secs_f32() * 1000.0;
            if dt_ms > 1.0 && dt_ms < 250.0 {
                avg_interval_ms = if avg_interval_ms == 0.0 {
                    dt_ms
                } else {
                    avg_interval_ms * 0.85 + dt_ms * 0.15
                };
            }
        }
        last_frame_at = Some(now);
        frame_count += 1;

        let elapsed = stats_start.elapsed().as_secs_f32();
        let mut publish_fps = None;
        if elapsed >= 0.5 {
            publish_fps = Some(frame_count as f32 / elapsed);
            frame_count = 0;
            stats_start = now;
        }

        if let Ok(mut guard) = shared.lock() {
            guard.width = w;
            guard.height = h;
            guard.format = PixelFormat::Bgra;
            std::mem::swap(&mut guard.data, &mut local_bgra);
            guard.frame_id = guard.frame_id.wrapping_add(1);
            guard.telemetry.width = w;
            guard.telemetry.height = h;
            if let Some(fps) = publish_fps {
                guard.telemetry.fps = fps;
                guard.telemetry.frame_time_ms = if avg_interval_ms > 0.0 {
                    avg_interval_ms
                } else if fps > 0.0 {
                    1000.0 / fps
                } else {
                    0.0
                };
            }
        }

        ctx.request_repaint();
    }
}
