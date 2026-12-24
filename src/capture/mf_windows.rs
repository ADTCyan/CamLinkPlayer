use super::{SharedFrame, VideoDevice};
use crate::config::ResolutionPreset;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED};
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};

struct ComGuard;
impl ComGuard {
    fn init() -> Self {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_LITE);
        }
        Self
    }
}
impl Drop for ComGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

unsafe fn get_allocated_string(attrs: &IMFAttributes, key: &GUID) -> Option<String> {
    let mut pwstr = PWSTR::null();
    let mut len = 0u32;
    if attrs.GetAllocatedString(key, &mut pwstr, &mut len).is_ok() && !pwstr.is_null() {
        let s = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const _));
        s
    } else {
        None
    }
}

pub fn enumerate_video_devices() -> Vec<VideoDevice> {
    let _guard = ComGuard::init();
    let mut result = Vec::new();

    unsafe {
        let mut attrs: Option<IMFAttributes> = None;
        if MFCreateAttributes(&mut attrs, 1).is_err() {
            return result;
        }
        let Some(attrs) = attrs else {
            return result;
        };
        if attrs
            .SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )
            .is_err()
        {
            return result;
        }

        let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut count: u32 = 0;
        if MFEnumDeviceSources(&attrs, &mut devices_ptr, &mut count).is_err()
            || devices_ptr.is_null()
        {
            return result;
        }

        let slice = std::slice::from_raw_parts(devices_ptr, count as usize);
        for (idx, item) in slice.iter().enumerate() {
            if let Some(activate) = item {
                let mf_attrs: IMFAttributes = match activate.cast() {
                    Ok(a) => a,
                    Err(_) => continue,
                };
                let label = get_allocated_string(&mf_attrs, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                    .unwrap_or_else(|| format!("Camera {}", idx + 1));
                let id = get_allocated_string(
                    &mf_attrs,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                )
                .unwrap_or_else(|| label.clone());
                result.push(VideoDevice { id, label });
            }
        }

        // Release each IMFActivate COM reference before freeing the outer array
        for i in 0..count as usize {
            std::ptr::drop_in_place(devices_ptr.add(i));
        }
        CoTaskMemFree(Some(devices_ptr as *const _));
    }

    result
}

fn unpack_u64(val: u64) -> (u32, u32) {
    ((val >> 32) as u32, (val & 0xFFFF_FFFF) as u32)
}

fn pack_u64(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | (lo as u64)
}

unsafe fn find_media_source(target_id: &str) -> Result<IMFMediaSource, String> {
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 1).map_err(|e| format!("MFCreateAttributes: {e}"))?;
    let attrs = attrs.ok_or("Missing IMFAttributes")?;
    attrs
        .SetGUID(
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
            &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        )
        .map_err(|e| format!("SetGUID: {e}"))?;

    let mut devices_ptr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut count: u32 = 0;
    MFEnumDeviceSources(&attrs, &mut devices_ptr, &mut count)
        .map_err(|e| format!("MFEnumDeviceSources: {e}"))?;

    let mut chosen: Option<IMFMediaSource> = None;
    if !devices_ptr.is_null() {
        let slice = std::slice::from_raw_parts(devices_ptr, count as usize);
        for item in slice {
            if let Some(activate) = item {
                if let Ok(mf_attrs) = activate.cast::<IMFAttributes>() {
                    let sym = get_allocated_string(
                        &mf_attrs,
                        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_SYMBOLIC_LINK,
                    )
                    .unwrap_or_default();
                    let name =
                        get_allocated_string(&mf_attrs, &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME)
                            .unwrap_or_default();
                    if sym == target_id || name == target_id {
                        match activate.ActivateObject::<IMFMediaSource>() {
                            Ok(src) => {
                                chosen = Some(src);
                                break;
                            }
                            Err(e) => {
                                for i in 0..count as usize {
                                    std::ptr::drop_in_place(devices_ptr.add(i));
                                }
                                CoTaskMemFree(Some(devices_ptr as *const _));
                                return Err(format!("ActivateObject failed: {e}"));
                            }
                        }
                    }
                }
            }
        }
        for i in 0..count as usize {
            std::ptr::drop_in_place(devices_ptr.add(i));
        }
        CoTaskMemFree(Some(devices_ptr as *const _));
    }

    chosen.ok_or_else(|| "Selected capture device not found".to_string())
}

unsafe fn configure_best_format(
    reader: &IMFSourceReader,
    preset: ResolutionPreset,
) -> Result<(u32, u32, i32), String> {
    let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let target = preset.target_dims();

    let mut best_score: i64 = i64::MIN;
    let mut best_native: Option<IMFMediaType> = None;
    let mut best_dims: (u32, u32, u32, u32) = (1920, 1080, 60, 1);

    let mut idx = 0u32;
    while let Ok(mt) = reader.GetNativeMediaType(stream_idx, idx) {
        idx += 1;
        let Ok(size_u64) = mt.GetUINT64(&MF_MT_FRAME_SIZE) else {
            continue;
        };
        let (w, h) = unpack_u64(size_u64);
        if w == 0 || h == 0 {
            continue;
        }
        let (fps_num, fps_den) = mt
            .GetUINT64(&MF_MT_FRAME_RATE)
            .map(unpack_u64)
            .unwrap_or((60, 1));
        let fps = if fps_den > 0 {
            fps_num as f64 / fps_den as f64
        } else {
            30.0
        };

        let subtype = mt.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        // Prefer uncompressed NV12/YUY2 at equal FPS, then MJPG (which allows 1080p60 on USB 2.0/3.0)
        let format_bonus: i64 = if subtype == MFVideoFormat_NV12 || subtype == MFVideoFormat_YUY2 {
            40
        } else if subtype == MFVideoFormat_MJPG {
            25
        } else if subtype == MFVideoFormat_RGB32 || subtype == MFVideoFormat_RGB24 {
            35
        } else {
            0
        };

        let score: i64 = if let Some((tw, th, tfps)) = target {
            let res_penalty =
                ((w as i64 - tw as i64).abs() + (h as i64 - th as i64).abs()) * 2;
            let fps_penalty = ((fps.round() as i64) - (tfps as i64)).abs() * 80;
            let exact_res = if w == tw && h == th { 5000 } else { 0 };
            let high_fps_bonus = if fps >= (tfps as f64 - 2.0) { 3000 } else { 0 };
            exact_res + high_fps_bonus + format_bonus - res_penalty - fps_penalty
        } else {
            // Auto: prefer 60+ fps, then 1080p/higher resolution
            let fps_score = (fps.min(120.0) as i64) * 100;
            let res_score = ((w.min(3840) as i64) * (h.min(2160) as i64)) / 5000;
            fps_score + res_score + format_bonus
        };

        if score > best_score {
            best_score = score;
            best_dims = (w, h, fps_num.max(1), fps_den.max(1));
            best_native = Some(mt);
        }
    }

    // Hint the camera to negotiate the chosen native mode (resolution + FPS)
    if let Some(native_mt) = best_native {
        let _ = reader.SetCurrentMediaType(stream_idx, None, &native_mt);
    }

    // Request RGB32 output via Media Foundation hardware/SIMD video processor
    let out_mt = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
    out_mt
        .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)
        .map_err(|e| format!("Set major type: {e}"))?;
    out_mt
        .SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)
        .map_err(|e| format!("Set RGB32 subtype: {e}"))?;
    let _ = out_mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(best_dims.0, best_dims.1));
    let _ = out_mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(best_dims.2, best_dims.3));

    if reader.SetCurrentMediaType(stream_idx, None, &out_mt).is_err() {
        // Fallback: ask for RGB32 without forcing frame size/rate
        let fallback_mt = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
        let _ = fallback_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
        let _ = fallback_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
        reader
            .SetCurrentMediaType(stream_idx, None, &fallback_mt)
            .map_err(|e| format!("SetCurrentMediaType(RGB32): {e}"))?;
    }

    let current = reader
        .GetCurrentMediaType(stream_idx)
        .map_err(|e| format!("GetCurrentMediaType: {e}"))?;
    let (w, h) = current
        .GetUINT64(&MF_MT_FRAME_SIZE)
        .map(unpack_u64)
        .unwrap_or((best_dims.0, best_dims.1));
    let stride = current
        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
        .map(|v| v as i32)
        .unwrap_or((w * 4) as i32);

    Ok((w, h, stride))
}

pub fn run_capture_loop(
    device_id: String,
    preset: ResolutionPreset,
    stop_flag: Arc<AtomicBool>,
    shared: Arc<Mutex<SharedFrame>>,
    ctx: egui::Context,
) {
    let _guard = ComGuard::init();

    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

        let media_source = match find_media_source(&device_id) {
            Ok(s) => s,
            Err(e) => {
                shared.lock().unwrap().error = Some(e);
                ctx.request_repaint();
                return;
            }
        };

        let mut reader_attrs: Option<IMFAttributes> = None;
        if let Err(e) = MFCreateAttributes(&mut reader_attrs, 2) {
            shared.lock().unwrap().error = Some(format!("Reader attrs failed: {e}"));
            ctx.request_repaint();
            return;
        }
        if let Some(ref attrs) = reader_attrs {
            let _ = attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1);
            let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
        }

        let reader = match MFCreateSourceReaderFromMediaSource(
            &media_source,
            reader_attrs.as_ref(),
        ) {
            Ok(r) => r,
            Err(e) => {
                shared.lock().unwrap().error = Some(format!("SourceReader failed: {e}"));
                ctx.request_repaint();
                return;
            }
        };

        let (mut width, mut height, mut stride) = match configure_best_format(&reader, preset) {
            Ok(cfg) => cfg,
            Err(e) => {
                shared.lock().unwrap().error = Some(e);
                ctx.request_repaint();
                return;
            }
        };

        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut frame_count: u32 = 0;
        let mut stats_start = Instant::now();
        let mut last_frame_at: Option<Instant> = None;
        let mut avg_interval_ms: f32 = 0.0;
        let mut local_bgra: Vec<u8> = Vec::with_capacity((width as usize) * (height as usize) * 4);
        let mut consecutive_errors: u32 = 0;

        while !stop_flag.load(Ordering::Relaxed) {
            let mut flags: u32 = 0;
            let mut sample: Option<IMFSample> = None;

            let hr = reader.ReadSample(
                stream_idx,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            );

            if hr.is_err() {
                consecutive_errors += 1;
                if consecutive_errors >= 5 {
                    shared.lock().unwrap().disconnected = true;
                    ctx.request_repaint();
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            consecutive_errors = 0;

            if (flags & (MF_SOURCE_READERF_ERROR.0 as u32 | MF_SOURCE_READERF_ENDOFSTREAM.0 as u32))
                != 0
            {
                shared.lock().unwrap().disconnected = true;
                ctx.request_repaint();
                break;
            }

            if (flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32) != 0 {
                if let Ok(cur) = reader.GetCurrentMediaType(stream_idx) {
                    if let Ok(sz) = cur.GetUINT64(&MF_MT_FRAME_SIZE) {
                        let (nw, nh) = unpack_u64(sz);
                        if nw > 0 && nh > 0 {
                            width = nw;
                            height = nh;
                        }
                    }
                    stride = cur
                        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                        .map(|v| v as i32)
                        .unwrap_or((width * 4) as i32);
                }
            }

            let Some(sample) = sample else {
                continue;
            };

            let Ok(buffer) = sample.ConvertToContiguousBuffer() else {
                continue;
            };

            let mut data_ptr: *mut u8 = std::ptr::null_mut();
            let mut cur_len: u32 = 0;
            if buffer.Lock(&mut data_ptr, None, Some(&mut cur_len)).is_err() || data_ptr.is_null() {
                continue;
            }

            let row_bytes = (width as usize) * 4;
            let needed = row_bytes * (height as usize);
            let abs_stride = stride.unsigned_abs() as usize;

            if abs_stride >= row_bytes && (cur_len as usize) >= abs_stride * (height as usize) {
                local_bgra.resize(needed, 0);
                let src_slice = std::slice::from_raw_parts(data_ptr, cur_len as usize);

                if stride >= 0 {
                    if abs_stride == row_bytes {
                        local_bgra.copy_from_slice(&src_slice[..needed]);
                    } else {
                        for y in 0..height as usize {
                            let s_off = y * abs_stride;
                            let d_off = y * row_bytes;
                            local_bgra[d_off..d_off + row_bytes]
                                .copy_from_slice(&src_slice[s_off..s_off + row_bytes]);
                        }
                    }
                } else {
                    // Bottom-up RGB32 -> flip vertically to top-down
                    for y in 0..height as usize {
                        let s_off = (height as usize - 1 - y) * abs_stride;
                        let d_off = y * row_bytes;
                        local_bgra[d_off..d_off + row_bytes]
                            .copy_from_slice(&src_slice[s_off..s_off + row_bytes]);
                    }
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
                    guard.width = width;
                    guard.height = height;
                    std::mem::swap(&mut guard.bgra, &mut local_bgra);
                    guard.frame_id = guard.frame_id.wrapping_add(1);
                    guard.telemetry.width = width;
                    guard.telemetry.height = height;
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

            let _ = buffer.Unlock();
        }
    }
}
