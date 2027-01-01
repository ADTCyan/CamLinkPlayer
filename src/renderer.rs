use crate::capture::PixelFormat;
use crate::config::{AspectMode, ImageSettings, RenderMode};
use eframe::glow::{self, HasContext};
use std::sync::{Arc, Mutex};

const VS_SRC: &str = r#"#version 330 core
out vec2 v_uv;
void main() {
    vec2 pos = vec2(
        (gl_VertexID == 1) ? 3.0 : -1.0,
        (gl_VertexID == 2) ? 3.0 : -1.0
    );
    v_uv = vec2((pos.x + 1.0) * 0.5, (1.0 - pos.y) * 0.5);
    gl_Position = vec4(pos, 0.0, 1.0);
}
"#;

const FS_SRC: &str = r#"#version 330 core
in vec2 v_uv;
out vec4 outColor;

uniform sampler2D u_tex;
uniform sampler2D u_tex_uv;
uniform int u_format; // 0 = BGRA, 1 = YUY2, 2 = NV12
uniform vec2 u_texel;
uniform vec2 u_uv_scale;
uniform vec2 u_uv_offset;
uniform float u_width;
uniform float u_sharpness;
uniform float u_full_range;
uniform float u_contrast;
uniform float u_brightness;
uniform float u_saturation;

vec3 yuv_to_rgb(float y, float u, float v) {
    float yn = (y - (16.0 / 255.0)) * (255.0 / 219.0);
    float cb = u - 0.5;
    float cr = v - 0.5;
    vec3 rgb = vec3(
        yn + 1.5748 * cr,
        yn - 0.1873 * cb - 0.4681 * cr,
        yn + 1.8556 * cb
    );
    return clamp(rgb, 0.0, 1.0);
}

vec3 sample_rgb(vec2 uv) {
    if (u_format == 0) {
        return texture(u_tex, uv).bgr;
    } else if (u_format == 1) {
        // Packed YUY2 uploaded as RGBA8 at (width/2) x height: R=Y0, G=U, B=Y1, A=V
        vec4 pack = texture(u_tex, uv);
        float pair_frac = fract(uv.x * (u_width * 0.5));
        float y = (pair_frac < 0.5) ? pack.r : pack.b;
        return yuv_to_rgb(y, pack.g, pack.a);
    } else {
        // NV12: Y in u_tex (R8), UV interleaved in u_tex_uv (RG8)
        float y = texture(u_tex, uv).r;
        vec2 cbcr = texture(u_tex_uv, uv).rg;
        return yuv_to_rgb(y, cbcr.r, cbcr.g);
    }
}

void main() {
    vec2 uv = (v_uv - 0.5) * u_uv_scale + 0.5 + u_uv_offset;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        outColor = vec4(0.0, 0.0, 0.0, 1.0);
        return;
    }

    vec3 c = sample_rgb(uv);

    if (u_sharpness > 0.005) {
        vec3 n = sample_rgb(uv + vec2(0.0, -u_texel.y));
        vec3 s = sample_rgb(uv + vec2(0.0,  u_texel.y));
        vec3 e = sample_rgb(uv + vec2( u_texel.x, 0.0));
        vec3 w = sample_rgb(uv + vec2(-u_texel.x, 0.0));
        vec3 neighbors = (n + s + e + w) * 0.25;
        c = c + (c - neighbors) * (u_sharpness * 1.75);
    }

    if (u_full_range > 0.5) {
        c = (c - (16.0 / 255.0)) * (255.0 / 219.0);
    }

    c = (c - 0.5) * u_contrast + 0.5 + u_brightness;
    float luma = dot(c, vec3(0.2126, 0.7152, 0.0722));
    c = mix(vec3(luma), c, u_saturation);

    outColor = vec4(clamp(c, 0.0, 1.0), 1.0);
}
"#;

/// Wrapper around `glow::Fence` (`GLsync` raw pointer).
/// Safe to mark `Send` because `VideoGpuRenderer` is only ever accessed on the OpenGL UI thread
/// inside `egui_glow::CallbackFn` and `on_exit`.
struct SendFence(glow::Fence);
unsafe impl Send for SendFence {}

pub struct VideoGpuRenderer {
    program: glow::Program,
    vao: glow::VertexArray,
    tex_primary: glow::Texture,
    tex_uv: glow::Texture,
    pbo_primary: [glow::Buffer; 2],
    pbo_uv: [glow::Buffer; 2],
    pbo_index: usize,
    prev_fence: Option<SendFence>,
    tex_width: u32,
    tex_height: u32,
    tex_format: Option<PixelFormat>,
    last_frame_id: u64,
    last_vsync: Option<bool>,
    u_tex: Option<glow::UniformLocation>,
    u_tex_uv: Option<glow::UniformLocation>,
    u_format: Option<glow::UniformLocation>,
    u_texel: Option<glow::UniformLocation>,
    u_uv_scale: Option<glow::UniformLocation>,
    u_uv_offset: Option<glow::UniformLocation>,
    u_width: Option<glow::UniformLocation>,
    u_sharpness: Option<glow::UniformLocation>,
    u_full_range: Option<glow::UniformLocation>,
    u_contrast: Option<glow::UniformLocation>,
    u_brightness: Option<glow::UniformLocation>,
    u_saturation: Option<glow::UniformLocation>,
}

impl VideoGpuRenderer {
    pub fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            let program = gl.create_program().map_err(|e| e.to_string())?;
            let vs = compile_shader(gl, glow::VERTEX_SHADER, VS_SRC)?;
            let fs = compile_shader(gl, glow::FRAGMENT_SHADER, FS_SRC)?;
            gl.attach_shader(program, vs);
            gl.attach_shader(program, fs);
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                let log = gl.get_program_info_log(program);
                gl.delete_shader(vs);
                gl.delete_shader(fs);
                gl.delete_program(program);
                return Err(format!("Shader link error: {log}"));
            }
            gl.detach_shader(program, vs);
            gl.detach_shader(program, fs);
            gl.delete_shader(vs);
            gl.delete_shader(fs);

            let vao = gl.create_vertex_array().map_err(|e| e.to_string())?;
            let tex_primary = create_linear_texture(gl)?;
            let tex_uv = create_linear_texture(gl)?;
            let pbo_primary = [
                gl.create_buffer().map_err(|e| e.to_string())?,
                gl.create_buffer().map_err(|e| e.to_string())?,
            ];
            let pbo_uv = [
                gl.create_buffer().map_err(|e| e.to_string())?,
                gl.create_buffer().map_err(|e| e.to_string())?,
            ];

            Ok(Self {
                program,
                vao,
                tex_primary,
                tex_uv,
                pbo_primary,
                pbo_uv,
                pbo_index: 0,
                prev_fence: None,
                tex_width: 0,
                tex_height: 0,
                tex_format: None,
                last_frame_id: 0,
                last_vsync: None,
                u_tex: gl.get_uniform_location(program, "u_tex"),
                u_tex_uv: gl.get_uniform_location(program, "u_tex_uv"),
                u_format: gl.get_uniform_location(program, "u_format"),
                u_texel: gl.get_uniform_location(program, "u_texel"),
                u_uv_scale: gl.get_uniform_location(program, "u_uv_scale"),
                u_uv_offset: gl.get_uniform_location(program, "u_uv_offset"),
                u_width: gl.get_uniform_location(program, "u_width"),
                u_sharpness: gl.get_uniform_location(program, "u_sharpness"),
                u_full_range: gl.get_uniform_location(program, "u_full_range"),
                u_contrast: gl.get_uniform_location(program, "u_contrast"),
                u_brightness: gl.get_uniform_location(program, "u_brightness"),
                u_saturation: gl.get_uniform_location(program, "u_saturation"),
            })
        }
    }

    pub fn paint(
        &mut self,
        gl: &glow::Context,
        viewport_w: f32,
        viewport_h: f32,
        shared_frame: &Arc<Mutex<crate::capture::SharedFrame>>,
        image_cfg: ImageSettings,
        aspect: AspectMode,
        render_mode: RenderMode,
    ) {
        let want_vsync = matches!(render_mode, RenderMode::VsyncSmooth);
        if self.last_vsync != Some(want_vsync) {
            set_swap_interval(want_vsync);
            self.last_vsync = Some(want_vsync);
        }

        unsafe {
            // Cap GPU in-flight frames to 1.
            // When Discord WGC / NVENC contends for the GPU or DWM surface, WGL drivers can
            // queue 2-3 frames ahead (adding 16-50ms of input lag). Waiting on the previous
            // frame's fence *before* grabbing the latest capture frame prevents render-ahead
            // backlog and automatically skips any stale intermediate frame.
            if let Some(SendFence(fence)) = self.prev_fence.take() {
                gl.client_wait_sync(fence, glow::SYNC_FLUSH_COMMANDS_BIT, 16_000_000);
                gl.delete_sync(fence);
            }

            // Grab the latest captured frame with a nanosecond lock (never hold the mutex across GL calls).
            let pending_frame = shared_frame.lock().ok().and_then(|s| {
                if s.frame_id != self.last_frame_id {
                    s.latest.as_ref().map(|f| (Arc::clone(f), s.frame_id))
                } else {
                    None
                }
            });

            if let Some((frame, frame_id)) = pending_frame {
                if frame.width > 0 && frame.height > 0 {
                    let realloc = self.tex_width != frame.width
                        || self.tex_height != frame.height
                        || self.tex_format != Some(frame.format);
                    let w = frame.width as usize;
                    let h = frame.height as usize;
                    let pbo_p = self.pbo_primary[self.pbo_index];
                    let pbo_u = self.pbo_uv[self.pbo_index];

                    match frame.format {
                        PixelFormat::Bgra if frame.data.len() >= w * h * 4 => {
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex_primary));
                            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                            set_tex_filter(gl, glow::LINEAR as i32);
                            upload_2d_pbo(
                                gl,
                                pbo_p,
                                realloc,
                                glow::RGBA8 as i32,
                                frame.width as i32,
                                frame.height as i32,
                                glow::RGBA,
                                &frame.data[..w * h * 4],
                            );
                            self.tex_width = frame.width;
                            self.tex_height = frame.height;
                            self.tex_format = Some(PixelFormat::Bgra);
                            self.last_frame_id = frame_id;
                            self.pbo_index ^= 1;
                        }
                        PixelFormat::Yuy2 if frame.data.len() >= w * h * 2 => {
                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex_primary));
                            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                            // Nearest prevents blending Y0 and Y1 across macro-pixels
                            set_tex_filter(gl, glow::NEAREST as i32);
                            upload_2d_pbo(
                                gl,
                                pbo_p,
                                realloc,
                                glow::RGBA8 as i32,
                                (frame.width / 2) as i32,
                                frame.height as i32,
                                glow::RGBA,
                                &frame.data[..w * h * 2],
                            );
                            self.tex_width = frame.width;
                            self.tex_height = frame.height;
                            self.tex_format = Some(PixelFormat::Yuy2);
                            self.last_frame_id = frame_id;
                            self.pbo_index ^= 1;
                        }
                        PixelFormat::Nv12
                            if frame.data.len() >= w * h + (w / 2) * (h / 2) * 2 =>
                        {
                            let y_len = w * h;
                            let uv_len = (w / 2) * (h / 2) * 2;
                            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);

                            gl.active_texture(glow::TEXTURE0);
                            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex_primary));
                            set_tex_filter(gl, glow::LINEAR as i32);
                            upload_2d_pbo(
                                gl,
                                pbo_p,
                                realloc,
                                glow::R8 as i32,
                                frame.width as i32,
                                frame.height as i32,
                                glow::RED,
                                &frame.data[..y_len],
                            );

                            gl.active_texture(glow::TEXTURE1);
                            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex_uv));
                            set_tex_filter(gl, glow::LINEAR as i32);
                            upload_2d_pbo(
                                gl,
                                pbo_u,
                                realloc,
                                glow::RG8 as i32,
                                (frame.width / 2) as i32,
                                (frame.height / 2) as i32,
                                glow::RG,
                                &frame.data[y_len..y_len + uv_len],
                            );

                            self.tex_width = frame.width;
                            self.tex_height = frame.height;
                            self.tex_format = Some(PixelFormat::Nv12);
                            self.last_frame_id = frame_id;
                            self.pbo_index ^= 1;
                        }
                        _ => {}
                    }
                }

                // Recycle buffer if a newer frame already replaced it during upload
                if let Ok(mut s) = shared_frame.lock() {
                    s.recycle_frame(frame);
                }
            }

            let Some(active_fmt) = self.tex_format else {
                return;
            };
            if self.tex_width == 0 || self.tex_height == 0 {
                return;
            }

            let video_aspect = self.tex_width as f32 / self.tex_height as f32;
            let view_aspect = (viewport_w / viewport_h.max(1.0)).max(0.01);

            let (sx, sy) = match aspect {
                AspectMode::Fill => (1.0, 1.0),
                AspectMode::Contain => {
                    if view_aspect > video_aspect {
                        (view_aspect / video_aspect, 1.0)
                    } else {
                        (1.0, video_aspect / view_aspect)
                    }
                }
                AspectMode::Cover => {
                    if view_aspect > video_aspect {
                        (1.0, video_aspect / view_aspect)
                    } else {
                        (view_aspect / video_aspect, 1.0)
                    }
                }
            };

            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex_primary));
            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex_uv));

            gl.uniform_1_i32(self.u_tex.as_ref(), 0);
            gl.uniform_1_i32(self.u_tex_uv.as_ref(), 1);
            gl.uniform_1_i32(
                self.u_format.as_ref(),
                match active_fmt {
                    PixelFormat::Bgra => 0,
                    PixelFormat::Yuy2 => 1,
                    PixelFormat::Nv12 => 2,
                },
            );
            gl.uniform_2_f32(
                self.u_texel.as_ref(),
                1.0 / self.tex_width as f32,
                1.0 / self.tex_height as f32,
            );
            gl.uniform_2_f32(self.u_uv_scale.as_ref(), sx, sy);
            gl.uniform_2_f32(self.u_uv_offset.as_ref(), 0.0, 0.0);
            gl.uniform_1_f32(self.u_width.as_ref(), self.tex_width as f32);
            gl.uniform_1_f32(self.u_sharpness.as_ref(), image_cfg.sharpness as f32 / 100.0);
            gl.uniform_1_f32(
                self.u_full_range.as_ref(),
                if image_cfg.full_range { 1.0 } else { 0.0 },
            );
            gl.uniform_1_f32(self.u_contrast.as_ref(), image_cfg.contrast as f32 / 100.0);
            gl.uniform_1_f32(
                self.u_brightness.as_ref(),
                image_cfg.brightness as f32 / 100.0,
            );
            gl.uniform_1_f32(
                self.u_saturation.as_ref(),
                image_cfg.saturation as f32 / 100.0,
            );

            gl.draw_arrays(glow::TRIANGLES, 0, 3);

            gl.active_texture(glow::TEXTURE1);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);

            // Place a fence after video draw and flush immediately so the GPU starts work
            // right away and the next frame cannot pile up ahead of this one.
            if let Ok(fence) = gl.fence_sync(glow::SYNC_GPU_COMMANDS_COMPLETE, 0) {
                self.prev_fence = Some(SendFence(fence));
            }
            gl.flush();
        }
    }

    pub fn destroy(&mut self, gl: &glow::Context) {
        unsafe {
            if let Some(SendFence(fence)) = self.prev_fence.take() {
                gl.delete_sync(fence);
            }
            for pbo in self.pbo_primary {
                gl.delete_buffer(pbo);
            }
            for pbo in self.pbo_uv {
                gl.delete_buffer(pbo);
            }
            gl.delete_texture(self.tex_primary);
            gl.delete_texture(self.tex_uv);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
}

unsafe fn create_linear_texture(gl: &glow::Context) -> Result<glow::Texture, String> {
    let tex = gl.create_texture().map_err(|e| e.to_string())?;
    gl.bind_texture(glow::TEXTURE_2D, Some(tex));
    gl.tex_parameter_i32(
        glow::TEXTURE_2D,
        glow::TEXTURE_WRAP_S,
        glow::CLAMP_TO_EDGE as i32,
    );
    gl.tex_parameter_i32(
        glow::TEXTURE_2D,
        glow::TEXTURE_WRAP_T,
        glow::CLAMP_TO_EDGE as i32,
    );
    set_tex_filter(gl, glow::LINEAR as i32);
    gl.bind_texture(glow::TEXTURE_2D, None);
    Ok(tex)
}

unsafe fn set_tex_filter(gl: &glow::Context, filter: i32) {
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
    gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
}

unsafe fn upload_2d_pbo(
    gl: &glow::Context,
    pbo: glow::Buffer,
    realloc: bool,
    internal_fmt: i32,
    w: i32,
    h: i32,
    fmt: u32,
    bytes: &[u8],
) {
    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, Some(pbo));
    // Orphan previous PBO storage so the GL driver allocates a fresh DMA block
    // without stalling on any in-flight texture read from the previous frame.
    gl.buffer_data_size(
        glow::PIXEL_UNPACK_BUFFER,
        bytes.len() as i32,
        glow::STREAM_DRAW,
    );
    gl.buffer_sub_data_u8_slice(glow::PIXEL_UNPACK_BUFFER, 0, bytes);

    if realloc {
        gl.tex_image_2d(
            glow::TEXTURE_2D,
            0,
            internal_fmt,
            w,
            h,
            0,
            fmt,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::BufferOffset(0),
        );
    } else {
        gl.tex_sub_image_2d(
            glow::TEXTURE_2D,
            0,
            0,
            0,
            w,
            h,
            fmt,
            glow::UNSIGNED_BYTE,
            glow::PixelUnpackData::BufferOffset(0),
        );
    }

    // Critical: unbind PIXEL_UNPACK_BUFFER so egui_glow's own texture uploads remain unaffected.
    gl.bind_buffer(glow::PIXEL_UNPACK_BUFFER, None);
}

unsafe fn compile_shader(
    gl: &glow::Context,
    shader_type: u32,
    src: &str,
) -> Result<glow::Shader, String> {
    let shader = gl.create_shader(shader_type).map_err(|e| e.to_string())?;
    gl.shader_source(shader, src);
    gl.compile_shader(shader);
    if !gl.get_shader_compile_status(shader) {
        let log = gl.get_shader_info_log(shader);
        gl.delete_shader(shader);
        return Err(format!("Shader compile error: {log}"));
    }
    Ok(shader)
}

fn set_swap_interval(vsync: bool) {
    #[cfg(windows)]
    unsafe {
        use windows::core::PCSTR;
        use windows::Win32::Graphics::OpenGL::wglGetProcAddress;

        let proc = wglGetProcAddress(PCSTR(b"wglSwapIntervalEXT\0".as_ptr()));
        if let Some(func) = proc {
            let swap_interval: extern "system" fn(i32) -> i32 = std::mem::transmute(func);
            swap_interval(if vsync { 1 } else { 0 });
        }
    }
    #[cfg(not(windows))]
    {
        let _ = vsync;
    }
}
