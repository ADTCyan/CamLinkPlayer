use super::{CaptureMode, PixelFormat, SharedFrame, VideoDevice};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use v4l::buffer::Type;
use v4l::capability::Flags;
use v4l::frameinterval::FrameIntervalEnum;
use v4l::framesize::FrameSizeEnum;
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

fn query_supported_modes(dev: &Device) -> Vec<CaptureMode> {
    let mut set: BTreeSet<CaptureMode> = BTreeSet::new();
    for fourcc in [FourCC::new(b"YUYV"), FourCC::new(b"MJPG")] {
        if let Ok(sizes) = dev.enum_framesizes(fourcc) {
            for sz in sizes {
                if let FrameSizeEnum::Discrete(d) = sz.size {
                    if d.width < 640 || d.height < 360 {
                        continue;
                    }
                    if let Ok(ivs) = dev.enum_frameintervals(fourcc, d.width, d.height) {
                        for iv in ivs {
                            if let FrameIntervalEnum::Discrete(frac) = iv.interval {
                                if frac.numerator > 0 {
                                    let fps = (frac.denominator as f64 / frac.numerator as f64)
                                        .round()
                                        .max(1.0) as u32;
                                    set.insert(CaptureMode {
                                        width: d.width,
                                        height: d.height,
                                        fps,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let mut modes: Vec<CaptureMode> = set.into_iter().collect();
    modes.sort_by(|a, b| (b.width * b.height, b.fps).cmp(&(a.width * a.height, a.fps)));
    modes
}

pub fn run_capture_loop(
    device_id: String,
    target_dims: Option<(u32, u32, u32)>,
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

    let modes = query_supported_modes(&dev);
    if let Ok(mut guard) = shared.lock() {
        guard.supported_modes = modes;
    }

    let (target_w, target_h, target_fps) = target_dims.unwrap_or((1920, 1080, 60));

    // Prefer MJPG for high-FPS USB bandwidth, fallback to zero-copy GPU YUYV
    let mut fmt = dev
        .format()
        .unwrap_or_else(|_| v4l::Format::new(target_w, target_h, FourCC::new(b"MJPG")));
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

    let mut local_buf: Vec<u8> = Vec::with_capacity((width as usize) * (height as usize) * 4);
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
        let pix_fmt;

        if fourcc == FourCC::new(b"MJPG") {
            match image::load_from_memory_with_format(buf, image::ImageFormat::Jpeg) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    decoded_w = rgba.width();
                    decoded_h = rgba.height();
                    let raw = rgba.into_raw();
                    local_buf.resize(raw.len(), 255);
                    for (s, d) in raw.chunks_exact(4).zip(local_buf.chunks_exact_mut(4)) {
                        d[0] = s[2];
                        d[1] = s[1];
                        d[2] = s[0];
                        d[3] = 255;
                    }
                    pix_fmt = PixelFormat::Bgra;
                }
                Err(_) => continue,
            }
        } else if fourcc == FourCC::new(b"YUYV") {
            // Upload packed YUYV directly to GPU shader with zero CPU conversion!
            let needed = (width as usize) * (height as usize) * 2;
            if buf.len() < needed {
                continue;
            }
            local_buf.resize(needed, 0);
            local_buf.copy_from_slice(&buf[..needed]);
            pix_fmt = PixelFormat::Yuy2;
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
            guard.format = pix_fmt;
            std::mem::swap(&mut guard.data, &mut local_buf);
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
