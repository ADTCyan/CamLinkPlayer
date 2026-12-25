use super::{CaptureMode, PixelFormat, SharedFrame, VideoDevice};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use windows::core::{Interface, GUID, PWSTR};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_MULTITHREADED,
};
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

fn subtype_to_pixel_format(subtype: GUID) -> Option<PixelFormat> {
    if subtype == MFVideoFormat_NV12 {
        Some(PixelFormat::Nv12)
    } else if subtype == MFVideoFormat_YUY2 {
        Some(PixelFormat::Yuy2)
    } else if subtype == MFVideoFormat_RGB32 {
        Some(PixelFormat::Bgra)
    } else {
        None
    }
}

unsafe fn configure_best_format(
    reader: &IMFSourceReader,
    target: Option<(u32, u32, u32)>,
) -> Result<(u32, u32, i32, PixelFormat, Vec<CaptureMode>), String> {
    let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

    let mut best_score: i64 = i64::MIN;
    let mut best_native: Option<IMFMediaType> = None;
    let mut best_subtype = MFVideoFormat_RGB32;
    let mut best_dims: (u32, u32, u32, u32) = (1920, 1080, 60, 1);
    let mut modes_set: BTreeSet<CaptureMode> = BTreeSet::new();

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
        let fps_u32 = fps.round().max(1.0) as u32;
        if w >= 640 && h >= 360 {
            modes_set.insert(CaptureMode {
                width: w,
                height: h,
                fps: fps_u32,
            });
        }

        let subtype = mt.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        // Prefer zero-copy GPU NV12/YUY2 at equal FPS, then MJPG (which allows 1080p60 on USB 2.0)
        let format_bonus: i64 = if subtype == MFVideoFormat_NV12 {
            60
        } else if subtype == MFVideoFormat_YUY2 {
            50
        } else if subtype == MFVideoFormat_MJPG {
            30
        } else if subtype == MFVideoFormat_RGB32 || subtype == MFVideoFormat_RGB24 {
            20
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
            let fps_score = (fps.min(120.0) as i64) * 100;
            let res_score = ((w.min(3840) as i64) * (h.min(2160) as i64)) / 5000;
            fps_score + res_score + format_bonus
        };

        if score > best_score {
            best_score = score;
            best_dims = (w, h, fps_num.max(1), fps_den.max(1));
            best_subtype = subtype;
            best_native = Some(mt);
        }
    }

    let mut modes: Vec<CaptureMode> = modes_set.into_iter().collect();
    modes.sort_by(|a, b| (b.width * b.height, b.fps).cmp(&(a.width * a.height, a.fps)));

    // If native format is already GPU-shader native (NV12 or YUY2), use it directly with zero CPU conversion!
    let mut configured_direct = false;
    if let Some(ref native_mt) = best_native {
        if subtype_to_pixel_format(best_subtype).is_some()
            && reader.SetCurrentMediaType(stream_idx, None, native_mt).is_ok()
        {
            configured_direct = true;
        } else {
            // Hint native type first so UVC negotiates 60fps before MFT decode
            let _ = reader.SetCurrentMediaType(stream_idx, None, native_mt);
        }
    }

    if !configured_direct {
        // Prefer NV12 output from MF hardware MJPEG decoder (2.67x less GPU upload than RGB32), fallback to RGB32
        let mut ok = false;
        for desired in [MFVideoFormat_NV12, MFVideoFormat_YUY2, MFVideoFormat_RGB32] {
            if let Ok(out_mt) = MFCreateMediaType() {
                let _ = out_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
                let _ = out_mt.SetGUID(&MF_MT_SUBTYPE, &desired);
                let _ = out_mt.SetUINT64(&MF_MT_FRAME_SIZE, pack_u64(best_dims.0, best_dims.1));
                let _ = out_mt.SetUINT64(&MF_MT_FRAME_RATE, pack_u64(best_dims.2, best_dims.3));
                if reader.SetCurrentMediaType(stream_idx, None, &out_mt).is_ok() {
                    ok = true;
                    break;
                }
            }
        }
        if !ok {
            let fallback_mt = MFCreateMediaType().map_err(|e| format!("MFCreateMediaType: {e}"))?;
            let _ = fallback_mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video);
            let _ = fallback_mt.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32);
            reader
                .SetCurrentMediaType(stream_idx, None, &fallback_mt)
                .map_err(|e| format!("SetCurrentMediaType(RGB32): {e}"))?;
        }
    }

    let current = reader
        .GetCurrentMediaType(stream_idx)
        .map_err(|e| format!("GetCurrentMediaType: {e}"))?;
    let (w, h) = current
        .GetUINT64(&MF_MT_FRAME_SIZE)
        .map(unpack_u64)
        .unwrap_or((best_dims.0, best_dims.1));
    let active_sub = current.GetGUID(&MF_MT_SUBTYPE).unwrap_or(MFVideoFormat_RGB32);
    let pix_fmt = subtype_to_pixel_format(active_sub).unwrap_or(PixelFormat::Bgra);
    let default_stride = match pix_fmt {
        PixelFormat::Bgra => (w * 4) as i32,
        PixelFormat::Yuy2 => (w * 2) as i32,
        PixelFormat::Nv12 => w as i32,
    };
    let stride = current
        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
        .map(|v| v as i32)
        .unwrap_or(default_stride);

    Ok((w, h, stride, pix_fmt, modes))
}

pub fn run_capture_loop(
    device_id: String,
    target_dims: Option<(u32, u32, u32)>,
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

        let (mut width, mut height, mut stride, mut pix_fmt, modes) =
            match configure_best_format(&reader, target_dims) {
                Ok(cfg) => cfg,
                Err(e) => {
                    shared.lock().unwrap().error = Some(e);
                    ctx.request_repaint();
                    return;
                }
            };

        if let Ok(mut guard) = shared.lock() {
            guard.supported_modes = modes;
        }

        let stream_idx = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut frame_count: u32 = 0;
        let mut stats_start = Instant::now();
        let mut last_frame_at: Option<Instant> = None;
        let mut avg_interval_ms: f32 = 0.0;
        let mut local_buf: Vec<u8> = Vec::with_capacity((width as usize) * (height as usize) * 4);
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
                    if let Ok(sub) = cur.GetGUID(&MF_MT_SUBTYPE) {
                        if let Some(pf) = subtype_to_pixel_format(sub) {
                            pix_fmt = pf;
                        }
                    }
                    let def_s = match pix_fmt {
                        PixelFormat::Bgra => (width * 4) as i32,
                        PixelFormat::Yuy2 => (width * 2) as i32,
                        PixelFormat::Nv12 => width as i32,
                    };
                    stride = cur
                        .GetUINT32(&MF_MT_DEFAULT_STRIDE)
                        .map(|v| v as i32)
                        .unwrap_or(def_s);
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

            let src_slice = std::slice::from_raw_parts(data_ptr, cur_len as usize);
            let copied = copy_frame_bytes(
                src_slice,
                width as usize,
                height as usize,
                stride,
                pix_fmt,
                &mut local_buf,
            );
            let _ = buffer.Unlock();

            if copied {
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
                    guard.format = pix_fmt;
                    std::mem::swap(&mut guard.data, &mut local_buf);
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
        }
    }
}

fn copy_frame_bytes(
    src: &[u8],
    w: usize,
    h: usize,
    stride: i32,
    fmt: PixelFormat,
    dst: &mut Vec<u8>,
) -> bool {
    let abs_stride = stride.unsigned_abs() as usize;
    match fmt {
        PixelFormat::Bgra | PixelFormat::Yuy2 => {
            let bpp = if fmt == PixelFormat::Bgra { 4 } else { 2 };
            let row_bytes = w * bpp;
            let needed = row_bytes * h;
            if abs_stride < row_bytes || src.len() < abs_stride * h {
                return false;
            }
            dst.resize(needed, 0);
            if stride >= 0 {
                if abs_stride == row_bytes {
                    dst.copy_from_slice(&src[..needed]);
                } else {
                    for y in 0..h {
                        dst[y * row_bytes..(y + 1) * row_bytes]
                            .copy_from_slice(&src[y * abs_stride..y * abs_stride + row_bytes]);
                    }
                }
            } else {
                for y in 0..h {
                    let sy = h - 1 - y;
                    dst[y * row_bytes..(y + 1) * row_bytes]
                        .copy_from_slice(&src[sy * abs_stride..sy * abs_stride + row_bytes]);
                }
            }
            true
        }
        PixelFormat::Nv12 => {
            let y_row = w;
            let uv_h = h / 2;
            let needed = w * h + w * uv_h;
            if abs_stride < y_row || src.len() < abs_stride * (h + uv_h) {
                return false;
            }
            dst.resize(needed, 0);
            if abs_stride == y_row {
                dst.copy_from_slice(&src[..needed]);
            } else {
                for y in 0..h {
                    dst[y * y_row..(y + 1) * y_row]
                        .copy_from_slice(&src[y * abs_stride..y * abs_stride + y_row]);
                }
                let src_uv_base = abs_stride * h;
                let dst_uv_base = w * h;
                for y in 0..uv_h {
                    dst[dst_uv_base + y * y_row..dst_uv_base + (y + 1) * y_row].copy_from_slice(
                        &src[src_uv_base + y * abs_stride..src_uv_base + y * abs_stride + y_row],
                    );
                }
            }
            true
        }
    }
}
