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
uniform vec2 u_texel;
uniform vec2 u_uv_scale;
uniform vec2 u_uv_offset;
uniform float u_sharpness;
uniform float u_full_range;
uniform float u_contrast;
uniform float u_brightness;
uniform float u_saturation;

vec3 sample_bgra(vec2 uv) {
    // Uploaded as GL_RGBA from BGRA8 memory -> swizzle .bgr in GPU
    return texture(u_tex, uv).bgr;
}

void main() {
    vec2 uv = (v_uv - 0.5) * u_uv_scale + 0.5 + u_uv_offset;
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        outColor = vec4(0.0, 0.0, 0.0, 1.0);
        return;
    }

    vec3 c = sample_bgra(uv);

    if (u_sharpness > 0.005) {
        vec3 n = sample_bgra(uv + vec2(0.0, -u_texel.y));
        vec3 s = sample_bgra(uv + vec2(0.0,  u_texel.y));
        vec3 e = sample_bgra(uv + vec2( u_texel.x, 0.0));
        vec3 w = sample_bgra(uv + vec2(-u_texel.x, 0.0));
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

pub struct VideoGpuRenderer {
    program: glow::Program,
    vao: glow::VertexArray,
    texture: glow::Texture,
    tex_width: u32,
    tex_height: u32,
    last_frame_id: u64,
    last_vsync: Option<bool>,
    u_tex: Option<glow::UniformLocation>,
    u_texel: Option<glow::UniformLocation>,
    u_uv_scale: Option<glow::UniformLocation>,
    u_uv_offset: Option<glow::UniformLocation>,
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
            let texture = gl.create_texture().map_err(|e| e.to_string())?;

            gl.bind_texture(glow::TEXTURE_2D, Some(texture));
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
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            gl.bind_texture(glow::TEXTURE_2D, None);

            let u_tex = gl.get_uniform_location(program, "u_tex");
            let u_texel = gl.get_uniform_location(program, "u_texel");
            let u_uv_scale = gl.get_uniform_location(program, "u_uv_scale");
            let u_uv_offset = gl.get_uniform_location(program, "u_uv_offset");
            let u_sharpness = gl.get_uniform_location(program, "u_sharpness");
            let u_full_range = gl.get_uniform_location(program, "u_full_range");
            let u_contrast = gl.get_uniform_location(program, "u_contrast");
            let u_brightness = gl.get_uniform_location(program, "u_brightness");
            let u_saturation = gl.get_uniform_location(program, "u_saturation");

            Ok(Self {
                program,
                vao,
                texture,
                tex_width: 0,
                tex_height: 0,
                last_frame_id: 0,
                last_vsync: None,
                u_tex,
                u_texel,
                u_uv_scale,
                u_uv_offset,
                u_sharpness,
                u_full_range,
                u_contrast,
                u_brightness,
                u_saturation,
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
            // Upload new frame if available
            if let Ok(frame) = shared_frame.lock() {
                if frame.width > 0
                    && frame.height > 0
                    && frame.frame_id != self.last_frame_id
                    && frame.bgra.len() >= (frame.width as usize * frame.height as usize * 4)
                {
                    gl.active_texture(glow::TEXTURE0);
                    gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));
                    gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);

                    if self.tex_width != frame.width || self.tex_height != frame.height {
                        gl.tex_image_2d(
                            glow::TEXTURE_2D,
                            0,
                            glow::RGBA8 as i32,
                            frame.width as i32,
                            frame.height as i32,
                            0,
                            glow::RGBA,
                            glow::UNSIGNED_BYTE,
                            glow::PixelUnpackData::Slice(Some(&frame.bgra)),
                        );
                        self.tex_width = frame.width;
                        self.tex_height = frame.height;
                    } else {
                        gl.tex_sub_image_2d(
                            glow::TEXTURE_2D,
                            0,
                            0,
                            0,
                            frame.width as i32,
                            frame.height as i32,
                            glow::RGBA,
                            glow::UNSIGNED_BYTE,
                            glow::PixelUnpackData::Slice(Some(&frame.bgra)),
                        );
                    }
                    self.last_frame_id = frame.frame_id;
                }
            }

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
            gl.bind_texture(glow::TEXTURE_2D, Some(self.texture));

            gl.uniform_1_i32(self.u_tex.as_ref(), 0);
            gl.uniform_2_f32(
                self.u_texel.as_ref(),
                1.0 / self.tex_width as f32,
                1.0 / self.tex_height as f32,
            );
            gl.uniform_2_f32(self.u_uv_scale.as_ref(), sx, sy);
            gl.uniform_2_f32(self.u_uv_offset.as_ref(), 0.0, 0.0);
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

            gl.bind_texture(glow::TEXTURE_2D, None);
            gl.bind_vertex_array(None);
            gl.use_program(None);
        }
    }

    pub fn destroy(&self, gl: &glow::Context) {
        unsafe {
            gl.delete_texture(self.texture);
            gl.delete_vertex_array(self.vao);
            gl.delete_program(self.program);
        }
    }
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
