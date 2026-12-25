use super::{AudioDevice, AudioParams};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

pub fn enumerate_audio_devices(is_capture: bool) -> Vec<AudioDevice> {
    let host = cpal::default_host();
    let mut out = Vec::new();
    let iter = if is_capture {
        host.input_devices().ok()
    } else {
        host.output_devices().ok()
    };

    if let Some(devs) = iter {
        for dev in devs {
            if let Ok(name) = dev.name() {
                if !name.trim().is_empty() {
                    out.push(AudioDevice {
                        id: name.clone(),
                        label: name,
                    });
                }
            }
        }
    }
    out
}

pub fn run_audio_loop(
    input_id: String,
    output_id: String,
    stop_flag: Arc<AtomicBool>,
    params: Arc<AudioParams>,
) {
    let host = cpal::default_host();

    let Some(in_dev) = host
        .input_devices()
        .ok()
        .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(input_id.as_str())))
    else {
        return;
    };

    let out_dev = if output_id.is_empty() || output_id == "default" {
        match host.default_output_device() {
            Some(d) => d,
            None => return,
        }
    } else {
        match host
            .output_devices()
            .ok()
            .and_then(|mut it| it.find(|d| d.name().ok().as_deref() == Some(output_id.as_str())))
            .or_else(|| host.default_output_device())
        {
            Some(d) => d,
            None => return,
        }
    };

    let Ok(in_cfg) = in_dev.default_input_config() else {
        return;
    };
    let Ok(out_cfg) = out_dev.default_output_config() else {
        return;
    };

    let in_ch = in_cfg.channels() as usize;
    let out_ch = out_cfg.channels() as usize;
    let out_rate = out_cfg.sample_rate().0;
    let in_rate = in_cfg.sample_rate().0;
    let ratio = in_rate as f64 / out_rate.max(1) as f64;

    let ring: Arc<Mutex<VecDeque<(f32, f32)>>> =
        Arc::new(Mutex::new(VecDeque::with_capacity(out_rate as usize / 2)));

    let ring_in = Arc::clone(&ring);
    let params_in = Arc::clone(&params);
    let in_stream = in_dev.build_input_stream(
        &in_cfg.into(),
        move |data: &[f32], _| {
            let frames = data.len() / in_ch.max(1);
            if frames == 0 {
                return;
            }
            if let Ok(mut q) = ring_in.lock() {
                let mut peak = 0.0f32;
                if in_rate == out_rate {
                    for f in 0..frames {
                        let l = data[f * in_ch];
                        let r = if in_ch >= 2 { data[f * in_ch + 1] } else { l };
                        peak = peak.max(l.abs()).max(r.abs());
                        q.push_back((l, r));
                    }
                } else {
                    let out_len = ((frames as f64) / ratio).round() as usize;
                    for i in 0..out_len {
                        let idx = ((i as f64 * ratio) as usize).min(frames - 1);
                        let l = data[idx * in_ch];
                        let r = if in_ch >= 2 { data[idx * in_ch + 1] } else { l };
                        peak = peak.max(l.abs()).max(r.abs());
                        q.push_back((l, r));
                    }
                }
                let prev = params_in.level_milli.load(Ordering::Relaxed) as f32 / 1000.0;
                let next = if peak > prev {
                    prev * 0.4 + peak * 0.6
                } else {
                    prev * 0.85 + peak * 0.15
                };
                params_in
                    .level_milli
                    .store((next.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);
                let delay_ms = params_in.delay_ms.load(Ordering::Relaxed);
                let target_frames = ((delay_ms as usize) * (out_rate as usize)) / 1000;
                let max_frames = target_frames + ((out_rate as usize) * 35) / 1000;
                if q.len() > max_frames {
                    let drop_n = q.len() - target_frames.max(((out_rate as usize) * 10) / 1000);
                    for _ in 0..drop_n {
                        q.pop_front();
                    }
                }
            }
        },
        |_| {},
        None,
    );

    let ring_out = Arc::clone(&ring);
    let params_out = Arc::clone(&params);
    let out_stream = out_dev.build_output_stream(
        &out_cfg.into(),
        move |data: &mut [f32], _| {
            let frames = data.len() / out_ch.max(1);
            let gain = if params_out.muted.load(Ordering::Relaxed) {
                0.0
            } else {
                params_out.volume_pct.load(Ordering::Relaxed) as f32 / 100.0
            };
            let delay_ms = params_out.delay_ms.load(Ordering::Relaxed);
            let target_frames = ((delay_ms as usize) * (out_rate as usize)) / 1000;

            if let Ok(mut q) = ring_out.lock() {
                let ready = q.len() >= target_frames;
                for f in 0..frames {
                    let (l, r) = if ready {
                        q.pop_front().unwrap_or((0.0, 0.0))
                    } else {
                        (0.0, 0.0)
                    };
                    let base = f * out_ch;
                    data[base] = (l * gain).clamp(-1.0, 1.0);
                    if out_ch >= 2 {
                        data[base + 1] = (r * gain).clamp(-1.0, 1.0);
                        for c in 2..out_ch {
                            data[base + c] = 0.0;
                        }
                    }
                }
                let buf_ms = ((q.len() as u64 * 1000) / out_rate.max(1) as u64) as u32;
                params_out.latency_ms.store(buf_ms + 10, Ordering::Relaxed);
            }
        },
        |_| {},
        None,
    );

    let (Ok(in_s), Ok(out_s)) = (in_stream, out_stream) else {
        return;
    };

    if in_s.play().is_err() || out_s.play().is_err() {
        return;
    }

    params.active.store(true, Ordering::Relaxed);

    while !stop_flag.load(Ordering::Relaxed) {
        std::thread::sleep(std::time::Duration::from_millis(25));
    }

    drop(in_s);
    drop(out_s);
    params.active.store(false, Ordering::Relaxed);
}
