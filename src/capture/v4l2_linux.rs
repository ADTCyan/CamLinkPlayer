use super::{SharedFrame, VideoDevice};
use crate::config::ResolutionPreset;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use v4l::buffer::Type;
use v4l::capability::Flags;
use v4l::io::mmap::Stream;
use v4l::io::traits::CaptureStream;
use v4l::video::Capture;
use v4l::{Device, FourCC};

pub fn enumerate_video_devices() -> Vec<VideoDevice> {
    let mut out = Vec::new();
    for node in v4l::context::enum_devices() {
        let path = node.path().to_string_lossy().to_string();
        if let Ok(dev) = Device::with_path(node.path()) {
            if let Ok(caps) = dev.query_caps() {
                if !caps.capabilities.contains(Flags::VIDEO_CAPTURE) {
                    continue;
                }
                let label = if caps.card.trim().is_empty() {
                    path.clone()
                } else {
                    caps.card.trim().to_string()
                };
                out.push(VideoDevice { id: path, label });
            }
        }
    }
    out
}

fn yuyv_to_bgra(src: &[u8], width: usize, height: usize, dst: &mut Vec<u8>) {
    let pixels = width * height;
    dst.resize(pixels * 4, 255);
    let pairs = (src.len() / 4).min(pixels / 2);
    for i in 0..pairs {
        let s = i * 4;
        let y0 = src[s] as i32;
        let u = src[s + 1] as i32 - 128;
        let y1 = src[s + 2] as i32;
        let v = src[s + 3] as i32 - 128;

        let d0 = i * 8;
        let (r0, g0, b0) = yuv_to_rgb(y0, u, v);
        dst[d0] = b0;
        dst[d0 + 1] = g0;
        dst[d0 + 2] = r0;
        dst[d0 + 3] = 255;

        let (r1, g1, b1) = yuv_to_rgb(y1, u, v);
        dst[d0 + 4] = b1;
        dst[d0 + 5] = g1;
        dst[d0 + 6] = r1;
        dst[d0 + 7] = 255;
    }
}

#[inline]
fn yuv_to_rgb(y: i32, u: i32, v: i32) -> (u8, u8, u8) {
    let c = y - 16;
    let r = (298 * c + 409 * v + 128) >> 8;
    let g = (298 * c - 100 * u - 208 * v + 128) >> 8;
    let b = (298 * c + 516 * u + 128) >> 8;
    (
        r.clamp(0, 255) as u8,
        g.clamp(0, 255) as u8,
        b.clamp(0, 255) as u8,
    )
}

pub fn run_capture_loop(
    device_id: String,
    preset: ResolutionPreset,
    stop_flag: Arc<AtomicBool>,
    shared: Arc<Mutex<SharedFrame>>,
    ctx: egui::Context,
) {
    let dev = match Device::with_path(&device_id) {
        Ok(d) => d,
        Err(e) => {
            shared.lock().unwrap().error = Some(format!("Cannot open {device_id}: {e}"));
            ctx.request_repaint();
            return;
        }
    };

    let (target_w, target_h, target_fps) = preset.target_dims().unwrap_or((1920, 1080, 60));

    // Prefer MJPG for 1080p60 over USB, fallback to YUYV
    let mut fmt = dev.format().unwrap_or_else(|_| {
        v4l::Format::new(target_w, target_h, FourCC::new(b"MJPG"))
    });
    fmt.width = target_w;
    fmt.height = target_h;
    fmt.fourcc = FourCC::new(b"MJPG");
    let active_fmt = dev.set_format(&fmt).or_else(|_| {
        fmt.fourcc = FourCC::new(b"YUYV");
        dev.set_format(&fmt)
    });

    let active_fmt = match active_fmt {
        Ok(f) => f,
        Err(e) => {
            shared.lock().unwrap().error = Some(format!("V4L2 set_format failed: {e}"));
            ctx.request_repaint();
            return;
        }
    };

    if let Ok(mut params) = dev.params() {
        params.interval = v4l::Fraction::new(1, target_fps);
        let _ = dev.set_params(&params);
    }

    let width = active_fmt.width;
    let height = active_fmt.height;
    let fourcc = active_fmt.fourcc;

    let mut stream = match Stream::with_buffers(&dev, Type::VideoCapture, 2) {
        Ok(s) => s,
        Err(e) => {
            shared.lock().unwrap().error = Some(format!("V4L2 stream failed: {e}"));
            ctx.request_repaint();
            return;
        }
    };

    let mut local_bgra: Vec<u8> = Vec::with_capacity((width as usize) * (height as usize) * 4);
    let mut frame_count: u32 = 0;
    let mut stats_start = Instant::now();
    let mut last_frame_at: Option<Instant> = None;
    let mut avg_interval_ms: f32 = 0.0;

    while !stop_flag.load(Ordering::Relaxed) {
        let (buf, _meta) = match stream.next() {
            Ok(v) => v,
            Err(_) => {
                shared.lock().unwrap().disconnected = true;
                ctx.request_repaint();
                break;
            }
        };

        let mut decoded_w = width;
        let mut decoded_h = height;

        if fourcc == FourCC::new(b"MJPG") {
            match image::load_from_memory_with_format(buf, image::ImageFormat::Jpeg) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    decoded_w = rgba.width();
                    decoded_h = rgba.height();
                    let raw = rgba.into_raw();
                    local_bgra.resize(raw.len(), 255);
                    for (s, d) in raw.chunks_exact(4).zip(local_bgra.chunks_exact_mut(4)) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                }
                Err(_) => continue,
            }
        } else if fourcc == FourCC::new(b"YUYV") {
            yuyv_to_bgra(buf, width as usize, height as usize, &mut local_bgra);
        } else {
            continue;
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
            guard.width = decoded_w;
            guard.height = decoded_h;
            std::mem::swap(&mut guard.bgra, &mut local_bgra);
            guard.frame_id = guard.frame_id.wrapping_add(1);
            guard.telemetry.width = decoded_w;
            guard.telemetry.height = decoded_h;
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
