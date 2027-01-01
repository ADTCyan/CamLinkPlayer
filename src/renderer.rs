use crate::capture::{PixelFormat, SharedFrame};
use crate::config::{AspectMode, ImageSettings};
use eframe::egui_wgpu::{self, CallbackResources, CallbackTrait, ScreenDescriptor};
use eframe::wgpu;
use std::sync::{Arc, Mutex};

const SHADER_WGSL: &str = r#"
struct Uniforms {
    uv_scale: vec2<f32>,
    texel: vec2<f32>,
    width: f32,
    sharpness: f32,
    full_range: f32,
    contrast: f32,
    brightness: f32,
    saturation: f32,
    format: u32,
    is_srgb_target: u32,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var tex_primary: texture_2d<f32>;
@group(0) @binding(2) var tex_uv: texture_2d<f32>;
@group(0) @binding(3) var samp_linear: sampler;
@group(0) @binding(4) var samp_nearest: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VsOut {
    let x = select(-1.0, 3.0, vid == 1u);
    let y = select(-1.0, 3.0, vid == 2u);
    var out: VsOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

fn yuv_to_rgb(y: f32, u_val: f32, v_val: f32) -> vec3<f32> {
    let yn = (y - (16.0 / 255.0)) * (255.0 / 219.0);
    let cb = u_val - 0.5;
    let cr = v_val - 0.5;
    let rgb = vec3<f32>(
        yn + 1.5748 * cr,
        yn - 0.1873 * cb - 0.4681 * cr,
        yn + 1.8556 * cb,
    );
    return clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn sample_rgb(uv: vec2<f32>) -> vec3<f32> {
    if (u.format == 0u) {
        return textureSampleLevel(tex_primary, samp_linear, uv, 0.0).rgb;
    } else if (u.format == 1u) {
        // Packed YUY2 uploaded as RGBA8 at (width/2) x height: R=Y0, G=U, B=Y1, A=V
        let pack = textureSampleLevel(tex_primary, samp_nearest, uv, 0.0);
        let pair_frac = fract(uv.x * (u.width * 0.5));
        let y = select(pack.b, pack.r, pair_frac < 0.5);
        return yuv_to_rgb(y, pack.g, pack.a);
    } else {
        // NV12: Y in tex_primary (R8), UV interleaved in tex_uv (RG8)
        let y = textureSampleLevel(tex_primary, samp_linear, uv, 0.0).r;
        let cbcr = textureSampleLevel(tex_uv, samp_linear, uv, 0.0).rg;
        return yuv_to_rgb(y, cbcr.r, cbcr.g);
    }
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let uv = (in.uv - vec2<f32>(0.5)) * u.uv_scale + vec2<f32>(0.5);
    if (uv.x < 0.0 || uv.x > 1.0 || uv.y < 0.0 || uv.y > 1.0) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }

    var c = sample_rgb(uv);

    if (u.sharpness > 0.005) {
        let n = sample_rgb(uv + vec2<f32>(0.0, -u.texel.y));
        let s = sample_rgb(uv + vec2<f32>(0.0,  u.texel.y));
        let e = sample_rgb(uv + vec2<f32>( u.texel.x, 0.0));
        let w = sample_rgb(uv + vec2<f32>(-u.texel.x, 0.0));
        let neighbors = (n + s + e + w) * 0.25;
        c = c + (c - neighbors) * (u.sharpness * 1.75);
    }

    if (u.full_range > 0.5) {
        c = (c - vec3<f32>(16.0 / 255.0)) * (255.0 / 219.0);
    }

    c = (c - vec3<f32>(0.5)) * u.contrast + vec3<f32>(0.5 + u.brightness);
    let luma = dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
    c = mix(vec3<f32>(luma), c, u.saturation);
    c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));

    if (u.is_srgb_target != 0u) {
        c = pow(c, vec3<f32>(2.2));
    }

    return vec4<f32>(c, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy)]
struct VideoUniforms {
    uv_scale: [f32; 2],
    texel: [f32; 2],
    width: f32,
    sharpness: f32,
    full_range: f32,
    contrast: f32,
    brightness: f32,
    saturation: f32,
    format: u32,
    is_srgb_target: u32,
}

impl VideoUniforms {
    fn to_bytes(&self) -> [u8; 48] {
        let mut out = [0u8; 48];
        out[0..4].copy_from_slice(&self.uv_scale[0].to_le_bytes());
        out[4..8].copy_from_slice(&self.uv_scale[1].to_le_bytes());
        out[8..12].copy_from_slice(&self.texel[0].to_le_bytes());
        out[12..16].copy_from_slice(&self.texel[1].to_le_bytes());
        out[16..20].copy_from_slice(&self.width.to_le_bytes());
        out[20..24].copy_from_slice(&self.sharpness.to_le_bytes());
        out[24..28].copy_from_slice(&self.full_range.to_le_bytes());
        out[28..32].copy_from_slice(&self.contrast.to_le_bytes());
        out[32..36].copy_from_slice(&self.brightness.to_le_bytes());
        out[36..40].copy_from_slice(&self.saturation.to_le_bytes());
        out[40..44].copy_from_slice(&self.format.to_le_bytes());
        out[44..48].copy_from_slice(&self.is_srgb_target.to_le_bytes());
        out
    }
}

pub struct VideoGpuResources {
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buf: wgpu::Buffer,
    samp_linear: wgpu::Sampler,
    samp_nearest: wgpu::Sampler,
    tex_primary: wgpu::Texture,
    tex_uv: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    tex_width: u32,
    tex_height: u32,
    tex_format: Option<PixelFormat>,
    last_frame_id: u64,
    is_srgb_target: bool,
}

impl VideoGpuResources {
    pub fn new(render_state: &egui_wgpu::RenderState) -> Self {
        let device = &render_state.device;
        let target_format = render_state.target_format;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("camlink_video_shader"),
            source: wgpu::ShaderSource::Wgsl(SHADER_WGSL.into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camlink_video_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("camlink_video_pl"),
            bind_group_layouts: &[&bind_group_layout],
            push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("camlink_video_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("camlink_video_uniforms"),
            size: 48,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let samp_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("camlink_samp_linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let samp_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("camlink_samp_nearest"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });

        let tex_primary = create_2d_texture(device, "camlink_tex_primary", 1, 1, wgpu::TextureFormat::Bgra8Unorm);
        let tex_uv = create_2d_texture(device, "camlink_tex_uv", 1, 1, wgpu::TextureFormat::Rg8Unorm);
        let bind_group = build_bind_group(
            device,
            &bind_group_layout,
            &uniform_buf,
            &tex_primary,
            &tex_uv,
            &samp_linear,
            &samp_nearest,
        );

        Self {
            pipeline,
            bind_group_layout,
            uniform_buf,
            samp_linear,
            samp_nearest,
            tex_primary,
            tex_uv,
            bind_group,
            tex_width: 0,
            tex_height: 0,
            tex_format: None,
            last_frame_id: 0,
            is_srgb_target: target_format.is_srgb(),
        }
    }
}

pub struct VideoPaintCallback {
    pub shared_frame: Arc<Mutex<SharedFrame>>,
    pub image_cfg: ImageSettings,
    pub aspect: AspectMode,
    pub viewport_w: f32,
    pub viewport_h: f32,
}

impl CallbackTrait for VideoPaintCallback {
    fn prepare(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        _screen_descriptor: &ScreenDescriptor,
        _egui_encoder: &mut wgpu::CommandEncoder,
        callback_resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        let Some(res) = callback_resources.get_mut::<VideoGpuResources>() else {
            return Vec::new();
        };

        // Grab latest frame with a nanosecond lock (never hold mutex across GPU calls).
        let pending = self.shared_frame.lock().ok().and_then(|s| {
            if s.frame_id != res.last_frame_id {
                s.latest.as_ref().map(|f| (Arc::clone(f), s.frame_id))
            } else {
                None
            }
        });

        if let Some((frame, frame_id)) = pending {
            if frame.width > 0 && frame.height > 0 {
                let realloc = res.tex_width != frame.width
                    || res.tex_height != frame.height
                    || res.tex_format != Some(frame.format);
                let w = frame.width as usize;
                let h = frame.height as usize;

                match frame.format {
                    PixelFormat::Bgra if frame.data.len() >= w * h * 4 => {
                        if realloc {
                            res.tex_primary = create_2d_texture(
                                device,
                                "camlink_tex_primary",
                                frame.width,
                                frame.height,
                                wgpu::TextureFormat::Bgra8Unorm,
                            );
                            res.bind_group = build_bind_group(
                                device,
                                &res.bind_group_layout,
                                &res.uniform_buf,
                                &res.tex_primary,
                                &res.tex_uv,
                                &res.samp_linear,
                                &res.samp_nearest,
                            );
                        }
                        write_2d_texture(
                            queue,
                            &res.tex_primary,
                            frame.width,
                            frame.height,
                            frame.width * 4,
                            &frame.data[..w * h * 4],
                        );
                        res.tex_width = frame.width;
                        res.tex_height = frame.height;
                        res.tex_format = Some(PixelFormat::Bgra);
                        res.last_frame_id = frame_id;
                    }
                    PixelFormat::Yuy2 if frame.data.len() >= w * h * 2 => {
                        let pw = (frame.width / 2).max(1);
                        if realloc {
                            res.tex_primary = create_2d_texture(
                                device,
                                "camlink_tex_primary",
                                pw,
                                frame.height,
                                wgpu::TextureFormat::Rgba8Unorm,
                            );
                            res.bind_group = build_bind_group(
                                device,
                                &res.bind_group_layout,
                                &res.uniform_buf,
                                &res.tex_primary,
                                &res.tex_uv,
                                &res.samp_linear,
                                &res.samp_nearest,
                            );
                        }
                        write_2d_texture(
                            queue,
                            &res.tex_primary,
                            pw,
                            frame.height,
                            pw * 4,
                            &frame.data[..w * h * 2],
                        );
                        res.tex_width = frame.width;
                        res.tex_height = frame.height;
                        res.tex_format = Some(PixelFormat::Yuy2);
                        res.last_frame_id = frame_id;
                    }
                    PixelFormat::Nv12
                        if frame.data.len() >= w * h + (w / 2) * (h / 2) * 2 =>
                    {
                        let y_len = w * h;
                        let uv_w = (frame.width / 2).max(1);
                        let uv_h = (frame.height / 2).max(1);
                        let uv_len = (uv_w as usize) * (uv_h as usize) * 2;
                        if realloc {
                            res.tex_primary = create_2d_texture(
                                device,
                                "camlink_tex_primary",
                                frame.width,
                                frame.height,
                                wgpu::TextureFormat::R8Unorm,
                            );
                            res.tex_uv = create_2d_texture(
                                device,
                                "camlink_tex_uv",
                                uv_w,
                                uv_h,
                                wgpu::TextureFormat::Rg8Unorm,
                            );
                            res.bind_group = build_bind_group(
                                device,
                                &res.bind_group_layout,
                                &res.uniform_buf,
                                &res.tex_primary,
                                &res.tex_uv,
                                &res.samp_linear,
                                &res.samp_nearest,
                            );
                        }
                        write_2d_texture(
                            queue,
                            &res.tex_primary,
                            frame.width,
                            frame.height,
                            frame.width,
                            &frame.data[..y_len],
                        );
                        write_2d_texture(
                            queue,
                            &res.tex_uv,
                            uv_w,
                            uv_h,
                            uv_w * 2,
                            &frame.data[y_len..y_len + uv_len],
                        );
                        res.tex_width = frame.width;
                        res.tex_height = frame.height;
                        res.tex_format = Some(PixelFormat::Nv12);
                        res.last_frame_id = frame_id;
                    }
                    _ => {}
                }
            }

            if let Ok(mut s) = self.shared_frame.lock() {
                s.recycle_frame(frame);
            }
        }

        let Some(active_fmt) = res.tex_format else {
            return Vec::new();
        };
        if res.tex_width == 0 || res.tex_height == 0 {
            return Vec::new();
        }

        let video_aspect = res.tex_width as f32 / res.tex_height as f32;
        let view_aspect = (self.viewport_w / self.viewport_h.max(1.0)).max(0.01);

        let (sx, sy) = match self.aspect {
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

        let uniforms = VideoUniforms {
            uv_scale: [sx, sy],
            texel: [1.0 / res.tex_width as f32, 1.0 / res.tex_height as f32],
            width: res.tex_width as f32,
            sharpness: self.image_cfg.sharpness as f32 / 100.0,
            full_range: if self.image_cfg.full_range { 1.0 } else { 0.0 },
            contrast: self.image_cfg.contrast as f32 / 100.0,
            brightness: self.image_cfg.brightness as f32 / 100.0,
            saturation: self.image_cfg.saturation as f32 / 100.0,
            format: match active_fmt {
                PixelFormat::Bgra => 0,
                PixelFormat::Yuy2 => 1,
                PixelFormat::Nv12 => 2,
            },
            is_srgb_target: if res.is_srgb_target { 1 } else { 0 },
        };

        queue.write_buffer(&res.uniform_buf, 0, &uniforms.to_bytes());
        Vec::new()
    }

    fn paint(
        &self,
        _info: egui::PaintCallbackInfo,
        render_pass: &mut wgpu::RenderPass<'static>,
        callback_resources: &CallbackResources,
    ) {
        let Some(res) = callback_resources.get::<VideoGpuResources>() else {
            return;
        };
        if res.tex_format.is_none() || res.tex_width == 0 || res.tex_height == 0 {
            return;
        }
        render_pass.set_pipeline(&res.pipeline);
        render_pass.set_bind_group(0, &res.bind_group, &[]);
        render_pass.draw(0..3, 0..1);
    }
}

fn create_2d_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn write_2d_texture(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    data: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(bytes_per_row),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

fn build_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buf: &wgpu::Buffer,
    tex_primary: &wgpu::Texture,
    tex_uv: &wgpu::Texture,
    samp_linear: &wgpu::Sampler,
    samp_nearest: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let view_primary = tex_primary.create_view(&wgpu::TextureViewDescriptor::default());
    let view_uv = tex_uv.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("camlink_video_bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buf.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&view_primary),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(&view_uv),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(samp_linear),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(samp_nearest),
            },
        ],
    })
}
