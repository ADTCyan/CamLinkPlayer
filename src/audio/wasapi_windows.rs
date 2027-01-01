use super::{AudioDevice, AudioParams};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED, STGM_READ,
};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
};

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
const WAVE_FORMAT_PCM_TAG: u16 = 1;
const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;

struct ComGuard;
impl ComGuard {
    fn init() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        Self
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            CoUninitialize();
        }
    }
}

#[derive(Clone, Copy)]
struct FormatInfo {
    sample_rate: u32,
    channels: usize,
    bits_per_sample: u16,
    is_float: bool,
}

unsafe fn parse_wave_format(fmt: *const WAVEFORMATEX) -> FormatInfo {
    let wf = &*fmt;
    let is_float = if wf.wFormatTag == WAVE_FORMAT_IEEE_FLOAT_TAG {
        true
    } else if wf.wFormatTag == WAVE_FORMAT_EXTENSIBLE_TAG {
        let ext = &*(fmt as *const WAVEFORMATEXTENSIBLE);
        let sub = std::ptr::addr_of!(ext.SubFormat).read_unaligned();
        sub == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
    } else {
        wf.wFormatTag != WAVE_FORMAT_PCM_TAG && wf.wBitsPerSample == 32
    };

    FormatInfo {
        sample_rate: wf.nSamplesPerSec.max(8000),
        channels: (wf.nChannels as usize).max(1),
        bits_per_sample: wf.wBitsPerSample,
        is_float,
    }
}

unsafe fn get_device_id(dev: &IMMDevice) -> Option<String> {
    let pwstr: PWSTR = dev.GetId().ok()?;
    let id = pwstr.to_string().ok();
    CoTaskMemFree(Some(pwstr.0 as *const _));
    id
}

unsafe fn get_device_label(dev: &IMMDevice, fallback: &str) -> String {
    let Ok(store) = dev.OpenPropertyStore(STGM_READ) else {
        return fallback.to_string();
    };
    let Ok(var) = store.GetValue(&PKEY_Device_FriendlyName) else {
        return fallback.to_string();
    };
    if let Ok(pwstr) = PropVariantToStringAlloc(&var) {
        if !pwstr.is_null() {
            let s = pwstr.to_string().ok();
            CoTaskMemFree(Some(pwstr.0 as *const _));
            if let Some(name) = s {
                if !name.trim().is_empty() {
                    return name;
                }
            }
        }
    }
    fallback.to_string()
}

pub fn enumerate_audio_devices(is_capture: bool) -> Vec<AudioDevice> {
    let _guard = ComGuard::init();
    let mut devices = Vec::new();

    unsafe {
        let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return devices;
        };

        let data_flow = if is_capture { eCapture } else { eRender };
        let Ok(collection) = enumerator.EnumAudioEndpoints(data_flow, DEVICE_STATE_ACTIVE) else {
            return devices;
        };

        let count = collection.GetCount().unwrap_or(0);
        for i in 0..count {
            let Ok(dev) = collection.Item(i) else {
                continue;
            };
            let Some(id) = get_device_id(&dev) else {
                continue;
            };
            if id.is_empty() {
                continue;
            }
            let fallback = if is_capture {
                format!("Audio In {}", i + 1)
            } else {
                format!("Audio Out {}", i + 1)
            };
            let label = get_device_label(&dev, &fallback);
            devices.push(AudioDevice { id, label });
        }
    }

    devices
}

unsafe fn get_device_by_id(enumerator: &IMMDeviceEnumerator, id: &str) -> Option<IMMDevice> {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new(id)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    enumerator.GetDevice(PCWSTR(wide.as_ptr())).ok()
}

unsafe fn decode_capture_to_stereo_f32(
    data: *const u8,
    frames: usize,
    fmt: FormatInfo,
    silent: bool,
    out: &mut Vec<(f32, f32)>,
) -> f32 {
    out.clear();
    out.reserve(frames);
    if silent || data.is_null() {
        out.resize(frames, (0.0, 0.0));
        return 0.0;
    }

    let ch = fmt.channels;
    let mut peak = 0.0f32;
    if fmt.is_float && fmt.bits_per_sample == 32 {
        let samples = std::slice::from_raw_parts(data as *const f32, frames * ch);
        for f in 0..frames {
            let l = samples[f * ch];
            let r = if ch >= 2 { samples[f * ch + 1] } else { l };
            peak = peak.max(l.abs()).max(r.abs());
            out.push((l, r));
        }
    } else if !fmt.is_float && fmt.bits_per_sample == 16 {
        let samples = std::slice::from_raw_parts(data as *const i16, frames * ch);
        const SCALE: f32 = 1.0 / 32768.0;
        for f in 0..frames {
            let l = samples[f * ch] as f32 * SCALE;
            let r = if ch >= 2 {
                samples[f * ch + 1] as f32 * SCALE
            } else {
                l
            };
            peak = peak.max(l.abs()).max(r.abs());
            out.push((l, r));
        }
    } else if !fmt.is_float && fmt.bits_per_sample == 32 {
        let samples = std::slice::from_raw_parts(data as *const i32, frames * ch);
        const SCALE: f32 = 1.0 / 2147483648.0;
        for f in 0..frames {
            let l = samples[f * ch] as f32 * SCALE;
            let r = if ch >= 2 {
                samples[f * ch + 1] as f32 * SCALE
            } else {
                l
            };
            peak = peak.max(l.abs()).max(r.abs());
            out.push((l, r));
        }
    } else {
        out.resize(frames, (0.0, 0.0));
    }
    peak
}

unsafe fn write_stereo_f32_to_render(
    dst: *mut u8,
    frames: usize,
    fmt: FormatInfo,
    ring: &mut VecDeque<(f32, f32)>,
    gain: f32,
) {
    let ch = fmt.channels;
    if fmt.is_float && fmt.bits_per_sample == 32 {
        let out = std::slice::from_raw_parts_mut(dst as *mut f32, frames * ch);
        for f in 0..frames {
            let (l, r) = ring.pop_front().unwrap_or((0.0, 0.0));
            let base = f * ch;
            out[base] = (l * gain).clamp(-1.0, 1.0);
            if ch >= 2 {
                out[base + 1] = (r * gain).clamp(-1.0, 1.0);
                for c in 2..ch {
                    out[base + c] = 0.0;
                }
            }
        }
    } else if !fmt.is_float && fmt.bits_per_sample == 16 {
        let out = std::slice::from_raw_parts_mut(dst as *mut i16, frames * ch);
        for f in 0..frames {
            let (l, r) = ring.pop_front().unwrap_or((0.0, 0.0));
            let base = f * ch;
            out[base] = ((l * gain).clamp(-1.0, 1.0) * 32767.0) as i16;
            if ch >= 2 {
                out[base + 1] = ((r * gain).clamp(-1.0, 1.0) * 32767.0) as i16;
                for c in 2..ch {
                    out[base + c] = 0;
                }
            }
        }
    }
}

pub fn run_audio_loop(
    input_id: String,
    output_id: String,
    exclusive: bool,
    stop_flag: Arc<AtomicBool>,
    params: Arc<AudioParams>,
) {
    let _guard = ComGuard::init();

    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
    }
    let _mmcss = crate::system::register_mmcss_thread("Pro Audio");

    // Outer auto-reconnect loop: handles Windows default output switches (e.g. plugging headset)
    // and transient device invalidations seamlessly.
    while !stop_flag.load(Ordering::Relaxed) {
        let ok = unsafe {
            run_single_session(&input_id, &output_id, exclusive, &stop_flag, &params)
        };
        params.active.store(false, Ordering::Relaxed);
        params.level_milli.store(0, Ordering::Relaxed);

        if stop_flag.load(Ordering::Relaxed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(if ok { 150 } else { 500 }));
    }
}

unsafe fn run_single_session(
    input_id: &str,
    output_id: &str,
    exclusive: bool,
    stop_flag: &Arc<AtomicBool>,
    params: &Arc<AudioParams>,
) -> bool {
    let Ok(enumerator): Result<IMMDeviceEnumerator, _> =
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    else {
        return false;
    };

    let Some(cap_dev) = get_device_by_id(&enumerator, input_id) else {
        return false;
    };

    let use_default_out = output_id.is_empty() || output_id == "default";
    let ren_dev = if use_default_out {
        match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
            Ok(d) => d,
            Err(_) => return false,
        }
    } else {
        match get_device_by_id(&enumerator, output_id) {
            Some(d) => d,
            None => match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                Ok(d) => d,
                Err(_) => return false,
            },
        }
    };

    let active_out_id = get_device_id(&ren_dev).unwrap_or_default();

    let Ok(cap_client): Result<IAudioClient, _> = cap_dev.Activate(CLSCTX_ALL, None) else {
        return false;
    };
    let Ok(ren_client): Result<IAudioClient, _> = ren_dev.Activate(CLSCTX_ALL, None) else {
        return false;
    };

    let Ok(cap_fmt_ptr) = cap_client.GetMixFormat() else {
        return false;
    };
    let Ok(ren_fmt_ptr) = ren_client.GetMixFormat() else {
        CoTaskMemFree(Some(cap_fmt_ptr as *const _));
        return false;
    };

    let cap_fmt = parse_wave_format(cap_fmt_ptr);
    let ren_fmt = parse_wave_format(ren_fmt_ptr);

    let mut default_period_100ns: i64 = 100_000;
    let mut min_period_100ns: i64 = 30_000;
    let _ = ren_client.GetDevicePeriod(Some(&mut default_period_100ns), Some(&mut min_period_100ns));

    let buf_duration_100ns: i64 = 200_000;
    let cap_init = cap_client.Initialize(
        AUDCLNT_SHAREMODE_SHARED,
        0,
        buf_duration_100ns,
        0,
        cap_fmt_ptr,
        None,
    );

    // Optional WASAPI Exclusive mode (~3-5 ms) with automatic fallback to Shared mode
    let mut using_exclusive = false;
    let ren_init = if exclusive {
        let excl_period = min_period_100ns.max(30_000);
        let res = ren_client.Initialize(
            AUDCLNT_SHAREMODE_EXCLUSIVE,
            0,
            excl_period,
            excl_period,
            ren_fmt_ptr,
            None,
        );
        if res.is_ok() {
            using_exclusive = true;
            res
        } else {
            ren_client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                0,
                buf_duration_100ns,
                0,
                ren_fmt_ptr,
                None,
            )
        }
    } else {
        ren_client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            0,
            buf_duration_100ns,
            0,
            ren_fmt_ptr,
            None,
        )
    };

    CoTaskMemFree(Some(cap_fmt_ptr as *const _));
    CoTaskMemFree(Some(ren_fmt_ptr as *const _));

    if cap_init.is_err() || ren_init.is_err() {
        return false;
    }

    let Ok(cap_service): Result<IAudioCaptureClient, _> = cap_client.GetService() else {
        return false;
    };
    let Ok(ren_service): Result<IAudioRenderClient, _> = ren_client.GetService() else {
        return false;
    };
    let Ok(ren_buffer_frames) = ren_client.GetBufferSize() else {
        return false;
    };

    let device_period_ms = if using_exclusive {
        (min_period_100ns / 10_000).max(1) as u32
    } else {
        (default_period_100ns / 10_000).max(1) as u32
    };

    if cap_client.Start().is_err() || ren_client.Start().is_err() {
        return false;
    }

    params.active.store(true, Ordering::Relaxed);

    let mut ring: VecDeque<(f32, f32)> =
        VecDeque::with_capacity((ren_fmt.sample_rate as usize) / 2);
    let mut temp_in: Vec<(f32, f32)> = Vec::with_capacity(2048);
    let ratio = cap_fmt.sample_rate as f64 / ren_fmt.sample_rate as f64;
    let mut smoothed_level = 0.0f32;
    let mut last_default_check = Instant::now();

    while !stop_flag.load(Ordering::Relaxed) {
        // Check once per second whether Windows default audio output changed
        if use_default_out && last_default_check.elapsed() >= Duration::from_secs(1) {
            last_default_check = Instant::now();
            if let Ok(cur_def) = enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                if let Some(cur_id) = get_device_id(&cur_def) {
                    if cur_id != active_out_id {
                        let _ = cap_client.Stop();
                        let _ = ren_client.Stop();
                        return true; // Seamlessly reconnect to new default output
                    }
                }
            }
        }

        // 1. Drain captured packets
        let mut tick_peak = 0.0f32;
        loop {
            let packet_len = match cap_service.GetNextPacketSize() {
                Ok(n) => n,
                Err(_) => {
                    let _ = cap_client.Stop();
                    let _ = ren_client.Stop();
                    return false;
                }
            };
            if packet_len == 0 {
                break;
            }
            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut num_frames: u32 = 0;
            let mut flags: u32 = 0;

            if cap_service
                .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                .is_err()
            {
                let _ = cap_client.Stop();
                let _ = ren_client.Stop();
                return false;
            }

            let silent = (flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
            let p = decode_capture_to_stereo_f32(
                data_ptr,
                num_frames as usize,
                cap_fmt,
                silent,
                &mut temp_in,
            );
            tick_peak = tick_peak.max(p);
            let _ = cap_service.ReleaseBuffer(num_frames);

            if cap_fmt.sample_rate == ren_fmt.sample_rate {
                ring.extend(temp_in.iter().copied());
            } else if !temp_in.is_empty() {
                let out_len = ((temp_in.len() as f64) / ratio).round() as usize;
                for i in 0..out_len {
                    let pos = i as f64 * ratio;
                    let idx = (pos as usize).min(temp_in.len() - 1);
                    let next = (idx + 1).min(temp_in.len() - 1);
                    let frac = (pos - idx as f64) as f32;
                    let (l0, r0) = temp_in[idx];
                    let (l1, r1) = temp_in[next];
                    ring.push_back((l0 + (l1 - l0) * frac, r0 + (r1 - r0) * frac));
                }
            }
        }

        smoothed_level = if tick_peak > smoothed_level {
            smoothed_level * 0.4 + tick_peak * 0.6
        } else {
            smoothed_level * 0.88 + tick_peak * 0.12
        };
        params
            .level_milli
            .store((smoothed_level.clamp(0.0, 1.0) * 1000.0) as u32, Ordering::Relaxed);

        // 2. Enforce target delay & anti-drift cap
        let delay_ms = params.delay_ms.load(Ordering::Relaxed);
        let target_frames = ((delay_ms as usize) * (ren_fmt.sample_rate as usize)) / 1000;
        let max_drift_ms = if using_exclusive { 12 } else { 28 };
        let max_frames = target_frames + ((ren_fmt.sample_rate as usize) * max_drift_ms) / 1000;

        if ring.len() > max_frames {
            let keep_ms = if using_exclusive { 4 } else { 8 };
            let drop_count =
                ring.len() - target_frames.max(((ren_fmt.sample_rate as usize) * keep_ms) / 1000);
            for _ in 0..drop_count {
                ring.pop_front();
            }
        }

        // 3. Feed render endpoint
        let padding = match ren_client.GetCurrentPadding() {
            Ok(p) => p,
            Err(_) => {
                let _ = cap_client.Stop();
                let _ = ren_client.Stop();
                return false;
            }
        };
        let available = ren_buffer_frames.saturating_sub(padding) as usize;
        let ready = ring.len() >= target_frames;
        let frames_to_write = if ready { available.min(ring.len()) } else { 0 };

        if frames_to_write > 0 {
            if let Ok(dst) = ren_service.GetBuffer(frames_to_write as u32) {
                let gain = if params.muted.load(Ordering::Relaxed) {
                    0.0
                } else {
                    params.volume_pct.load(Ordering::Relaxed) as f32 / 100.0
                };
                write_stereo_f32_to_render(dst, frames_to_write, ren_fmt, &mut ring, gain);
                let _ = ren_service.ReleaseBuffer(frames_to_write as u32, 0);
            }
        }

        let buf_ms = ((ring.len() as u64 * 1000) / ren_fmt.sample_rate as u64) as u32;
        let ren_pad_ms = ((padding as u64 * 1000) / ren_fmt.sample_rate as u64) as u32;
        params
            .latency_ms
            .store(buf_ms + ren_pad_ms + device_period_ms, Ordering::Relaxed);

        std::thread::sleep(Duration::from_millis(if using_exclusive { 1 } else { 2 }));
    }

    let _ = cap_client.Stop();
    let _ = ren_client.Stop();
    true
}
