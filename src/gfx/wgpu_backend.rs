//! GPU backend built on wgpu: Vulkan on Linux/Windows, DirectX 12 on Windows,
//! Metal on macOS. Uses only baseline WebGPU features so it runs on old
//! drivers, and renders headlessly for `--screenshot`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

use winit::window::Window;

use crate::assets::Texture;
use crate::gfx::mesh::{Mesh, Vertex};
use crate::gfx::{Filter, Frame, PanoramaFaces};

const QUAD_WGSL: &str = r#"
struct Globals {
    resolution: vec2<f32>,
    yaw: f32,
    aspect: f32,
    tan_half: f32,
    alpha: f32,
    _pad: vec2<f32>,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;

struct VsIn {
    @location(0) pos: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
};
struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs(in: VsIn) -> VsOut {
    var out: VsOut;
    out.pos = vec4<f32>(
        in.pos.x / g.resolution.x * 2.0 - 1.0,
        1.0 - in.pos.y / g.resolution.y * 2.0,
        0.0,
        1.0,
    );
    out.uv = in.uv;
    out.color = in.color;
    return out;
}

@fragment
fn fs(in: VsOut) -> @location(0) vec4<f32> {
    return textureSample(tex, samp, in.uv) * in.color;
}
"#;

const PANORAMA_WGSL: &str = r#"
struct Globals {
    resolution: vec2<f32>,
    yaw: f32,
    aspect: f32,
    tan_half: f32,
    alpha: f32,
    // 1 when the half-blur level is bound, 0 for a sharp panorama.
    soft: f32,
    _pad: f32,
};
@group(0) @binding(0) var<uniform> g: Globals;
@group(1) @binding(0) var faces: texture_2d_array<f32>;
@group(1) @binding(1) var samp: sampler;
@group(1) @binding(2) var half_faces: texture_2d_array<f32>;
@group(1) @binding(3) var half_samp: sampler;

// Same face selection as the software renderer's `sample_cube`, so the
// panorama is pixel-identical no matter what each API thinks a cubemap is.
fn sample_cube(tex: texture_2d_array<f32>, samp: sampler, dir: vec3<f32>) -> vec3<f32> {
    let ax = abs(dir.x);
    let ay = abs(dir.y);
    let az = abs(dir.z);
    var face = 0u;
    var u = 0.0;
    var v = 0.0;
    if (az >= ax && az >= ay) {
        if (dir.z > 0.0) {
            face = 0u;
            u = dir.x / az * 0.5 + 0.5;
            v = dir.y / az * 0.5 + 0.5;
        } else {
            face = 2u;
            u = -dir.x / az * 0.5 + 0.5;
            v = dir.y / az * 0.5 + 0.5;
        }
    } else if (ax >= ay) {
        if (dir.x > 0.0) {
            face = 1u;
            u = 0.5 - dir.z / ax * 0.5;
            v = dir.y / ax * 0.5 + 0.5;
        } else {
            face = 3u;
            u = dir.z / ax * 0.5 + 0.5;
            v = dir.y / ax * 0.5 + 0.5;
        }
    } else if (dir.y > 0.0) {
        face = 5u;
        u = dir.x / ay * 0.5 + 0.5;
        v = 0.5 - dir.z / ay * 0.5;
    } else {
        face = 4u;
        u = dir.x / ay * 0.5 + 0.5;
        v = 0.5 + dir.z / ay * 0.5;
    }
    return textureSampleLevel(tex, samp, vec2<f32>(u, v), i32(face), 0.0).rgb;
}

fn ray(view: vec2<f32>) -> vec3<f32> {
    let cp = cos(-190.0 * 0.017453292519943295);
    let sp = sin(-190.0 * 0.017453292519943295);
    let cy = cos(g.yaw);
    let sy = sin(g.yaw);
    let vz = -1.0;
    let y = view.y * cp - vz * sp;
    let z = view.y * sp + vz * cp;
    return vec3<f32>(view.x * cy + z * sy, y, -view.x * sy + z * cy);
}

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(positions[index], 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let ndc = vec2<f32>(
        frag.x / g.resolution.x * 2.0 - 1.0,
        1.0 - frag.y / g.resolution.y * 2.0,
    );

    let base = vec2<f32>(ndc.x * g.aspect * g.tan_half, ndc.y * g.tan_half);
    // A pixel this far off the centre spans less arc, so it takes more of the
    // half-blur level and the blur stays constant in screen pixels. Same
    // closed form as background::half_blur_weight.
    let edge = 1.0
        - clamp((1.0 / (1.0 + dot(base, base)) - 0.25) / 0.75, 0.0, 1.0) * g.soft;

    var rgb = vec3<f32>(0.0);
    for (var step: i32 = 0; step < 4; step = step + 1) {
        let ox = (f32(step % 2) * 0.5 - 0.5) / 256.0;
        let oy = (f32(step / 2) * 0.5 - 0.5) / 256.0;
        let dir = ray(base + vec2<f32>(ox, oy));
        var c = sample_cube(faces, samp, dir);
        if (g.soft > 0.0) {
            c = mix(c, sample_cube(half_faces, half_samp, dir), edge);
        }
        var w = 1.0;
        if (step == 1) { w = 0.49803922; }
        if (step == 2) { w = 0.33333334; }
        if (step == 3) { w = 0.24705882; }
        rgb = rgb * (1.0 - w) + c * w;
    }

    return vec4<f32>(rgb * g.alpha, 1.0);
}
"#;

/// Copies the finished frame into the drawable. A render pass rather than
/// `copy_texture_to_texture` because a surface texture is only guaranteed to be
/// usable as a render attachment, and `textureLoad` at the fragment's own pixel
/// keeps the copy exact.
const BLIT_WGSL: &str = r#"
@group(0) @binding(0) var frame: texture_2d<f32>;

@vertex
fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    var corners = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    return vec4<f32>(corners[index], 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(frame, vec2<i32>(at.xy), 0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    resolution: [f32; 2],
    yaw: f32,
    aspect: f32,
    tan_half: f32,
    alpha: f32,
    soft: f32,
    _pad: f32,
}

const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4],
};

struct GpuTexture {
    nearest: wgpu::BindGroup,
    linear: wgpu::BindGroup,
}

struct GpuPanorama {
    linear: wgpu::BindGroup,
}

struct Core {
    adapter_backend: wgpu::Backend,
    device: wgpu::Device,
    queue: wgpu::Queue,
    quad_pipeline: wgpu::RenderPipeline,
    panorama_pipeline: wgpu::RenderPipeline,
    /// Full-window copy of the finished frame into the drawable.
    blit_pipeline: wgpu::RenderPipeline,
    texture_layout: wgpu::BindGroupLayout,
    panorama_layout: wgpu::BindGroupLayout,
    blit_layout: wgpu::BindGroupLayout,
    globals_buffer: wgpu::Buffer,
    globals_bind: wgpu::BindGroup,
    sampler_nearest: wgpu::Sampler,
    sampler_linear: wgpu::Sampler,
    /// Clamping sampler for the panorama. Cube faces must not wrap: with
    /// REPEAT a sample on a face border blends in the opposite edge of the
    /// same face, which draws a line of the wrong sky across the cubemap.
    sampler_panorama: wgpu::Sampler,
    /// Cache key (`Texture::id`) and the data generation that was uploaded.
    textures: HashMap<u64, (GpuTexture, u32, Weak<Texture>)>,
    panoramas: HashMap<u64, GpuPanorama>,
    vertex_buffer: wgpu::Buffer,
    vertex_capacity: usize,
    /// Reused frame geometry, so encoding a frame does not allocate a new
    /// vertex and batch list every time.
    mesh: crate::gfx::mesh::Mesh,
}

impl Core {
    /// Destroy the backend device now instead of when its last internal
    /// reference goes away. Pipelines, bind groups and buffers still held by
    /// `self` are dropped afterwards, which wgpu allows.
    fn release(self) {
        self.device.destroy();
    }

    fn new(
        backend: wgpu::Backend,
        device: wgpu::Device,
        queue: wgpu::Queue,
        format: wgpu::TextureFormat,
    ) -> Self {
        let globals_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("menu globals"),
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("texture layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let panorama_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("panorama layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
            ],
        });

        // The present pass reads the finished frame as a single texture.
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blit layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let globals_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals bind"),
            layout: &globals_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: globals_buffer.as_entire_binding(),
            }],
        });

        let quad_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("menu quad shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(QUAD_WGSL)),
        });
        let panorama_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("panorama shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(PANORAMA_WGSL)),
        });
        let blit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blit shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(BLIT_WGSL)),
        });

        let quad_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("quad pipeline layout"),
                bind_group_layouts: &[&globals_layout, &texture_layout],
                push_constant_ranges: &[],
            });
        let panorama_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("panorama pipeline layout"),
                bind_group_layouts: &[&globals_layout, &panorama_layout],
                push_constant_ranges: &[],
            });

        let blit_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("blit pipeline layout"),
                bind_group_layouts: &[&blit_layout],
                push_constant_ranges: &[],
            });

        let quad_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("quad pipeline"),
            layout: Some(&quad_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &quad_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[VERTEX_LAYOUT],
            },
            fragment: Some(wgpu::FragmentState {
                module: &quad_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let panorama_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("panorama pipeline"),
            layout: Some(&panorama_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &panorama_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &panorama_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        let blit_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blit pipeline"),
            layout: Some(&blit_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &blit_shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &blit_shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });

        // REPEAT is what vanilla's OpenGL state does, so a quad that tiles a
        // texture can sample past `u`/`v = 1`. The panorama has its own
        // clamping sampler: cube faces must not wrap.
        let sampler_nearest = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nearest"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        let sampler_linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            address_mode_w: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampler_panorama = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("panorama linear clamp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });

        let vertex_capacity = 1 << 20;
        let vertex_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("menu vertices"),
            size: vertex_capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            adapter_backend: backend,
            device,
            queue,
            quad_pipeline,
            panorama_pipeline,
            blit_pipeline,
            texture_layout,
            panorama_layout,
            blit_layout,
            globals_buffer,
            globals_bind,
            sampler_nearest,
            sampler_linear,
            sampler_panorama,
            textures: HashMap::new(),
            panoramas: HashMap::new(),
            vertex_buffer,
            vertex_capacity,
            mesh: Mesh::empty(),
        }
    }

    fn texture(&mut self, texture: &Arc<Texture>) -> u64 {
        let key = texture.id;
        if let Some((_, generation, _)) = self.textures.get(&key) {
            if *generation == texture.generation {
                return key;
            }
        }
        {
            let width = texture.width;
            let height = texture.height;
            let image = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("menu texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &image,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &texture.rgba_bytes(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );
            let view = image.create_view(&wgpu::TextureViewDescriptor::default());
            let nearest = self.bind_group(&view, &self.sampler_nearest, &self.texture_layout);
            let linear = self.bind_group(&view, &self.sampler_linear, &self.texture_layout);
            // Replacing the entry drops the previous bind groups (and with
            // them the previous texture), so in-place updates do not leak.
            self.textures.insert(
                key,
                (
                    GpuTexture { nearest, linear },
                    texture.generation,
                    Arc::downgrade(texture),
                ),
            );
        }
        key
    }

    fn bind_group(
        &self,
        view: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
        layout: &wgpu::BindGroupLayout,
    ) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("texture bind"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        })
    }

    /// Bind a finished frame for the present pass.
    fn frame_bind(&self, view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame bind"),
            layout: &self.blit_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            }],
        })
    }

    /// Copy a finished frame into `view`, which is the drawable.
    fn blit(&self, bind: &wgpu::BindGroup, view: &wgpu::TextureView) -> wgpu::CommandBuffer {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.blit_pipeline);
            pass.set_bind_group(0, bind, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.finish()
    }

    fn panorama(&mut self, chain: &Arc<PanoramaFaces>) -> u64 {
        let key = chain.cache_key();
        if !self.panoramas.contains_key(&key) {
            let centre = self.panorama_layers(&chain.faces, "panorama cube");
            let half = match &chain.half_blur {
                Some(faces) => Some(self.panorama_layers(faces, "panorama half blur")),
                None => None,
            };
            let half_view = half.as_ref().unwrap_or(&centre);
            let linear = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("panorama bind"),
                layout: &self.panorama_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&centre),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.sampler_panorama),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(half_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler_panorama),
                    },
                ],
            });
            // A blur regeneration creates a new cubemap; keep only a couple of
            // recent ones so the cache cannot grow with every blur change.
            if self.panoramas.len() >= 4 {
                self.panoramas.clear();
            }
            self.panoramas.insert(key, GpuPanorama { linear });
        }
        key
    }

    /// Upload six faces as the layers of one array texture.
    fn panorama_layers(
        &self,
        faces: &[Arc<Texture>; 6],
        label: &str,
    ) -> wgpu::TextureView {
        let size = faces[0].width;
        let image = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 6,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (face, texture) in faces.iter().enumerate() {
            self.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &image,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: face as u32,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &texture.rgba_bytes(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size * 4),
                    rows_per_image: Some(size),
                },
                wgpu::Extent3d {
                    width: size,
                    height: size,
                    depth_or_array_layers: 1,
                },
            );
        }
        image.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    }

    /// Encode the frame. Returns the command buffer to submit.
    fn encode(&mut self, frame: &Frame, view: &wgpu::TextureView) -> wgpu::CommandBuffer {
        // Take the mesh out so it can borrow `self` for texture uploads; it is
        // put back (with its capacity) before returning.
        let mut mesh = std::mem::take(&mut self.mesh);
        mesh.rebuild(frame);
        for batch in &mesh.batches {
            self.texture(&batch.texture);
        }
        let mut panorama_key = None;
        let mut panorama_yaw = 0.0;
        let mut panorama_alpha = 1.0;
        let mut panorama_fov = crate::gui::panorama::DEFAULT_FOV_DEGREES;
        let mut panorama_soft = 0.0;
        if let Some(pano) = &mesh.panorama {
            panorama_key = Some(self.panorama(&pano.faces));
            panorama_yaw = pano.yaw_degrees.to_radians();
            panorama_alpha = pano.alpha;
            panorama_fov = pano.fov_degrees;
            panorama_soft = if pano.faces.half_blur.is_some() { 1.0 } else { 0.0 };
        }

        let globals = Globals {
            resolution: [mesh.width as f32, mesh.height as f32],
            yaw: panorama_yaw,
            aspect: mesh.width as f32 / mesh.height.max(1) as f32,
            tan_half: (panorama_fov.to_radians() * 0.5).tan(),
            alpha: panorama_alpha,
            soft: panorama_soft,
            _pad: 0.0,
        };
        self.queue
            .write_buffer(&self.globals_buffer, 0, bytemuck::bytes_of(&globals));

        let bytes = std::mem::size_of_val(mesh.vertices.as_slice());
        if bytes > self.vertex_capacity {
            self.vertex_capacity = bytes.next_power_of_two();
            self.vertex_buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("menu vertices"),
                size: self.vertex_capacity as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if bytes > 0 {
            self.queue
                .write_buffer(&self.vertex_buffer, 0, bytemuck::cast_slice(&mesh.vertices));
        }

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("menu frame"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("menu pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            if let Some(key) = panorama_key {
                if let Some(panorama) = self.panoramas.get(&key) {
                    pass.set_pipeline(&self.panorama_pipeline);
                    pass.set_bind_group(0, &self.globals_bind, &[]);
                    pass.set_bind_group(1, &panorama.linear, &[]);
                    pass.draw(0..3, 0..1);
                }
            }
            pass.set_pipeline(&self.quad_pipeline);
            pass.set_bind_group(0, &self.globals_bind, &[]);
            pass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            for batch in &mesh.batches {
                let key = batch.texture.id;
                let Some((texture, _, _)) = self.textures.get(&key) else {
                    continue;
                };
                let bind = match batch.filter {
                    Filter::Nearest => &texture.nearest,
                    Filter::Linear => &texture.linear,
                };
                pass.set_bind_group(1, bind, &[]);
                if let Some(clip) = batch.clip {
                    // Keep the rectangle inside the render target. Clamping x
                    // or y to `width`/`height` and then forcing w/h to 1 puts
                    // the scissor one pixel outside the target, which wgpu
                    // rejects during validation.
                    let max_x = mesh.width.saturating_sub(1) as i32;
                    let max_y = mesh.height.saturating_sub(1) as i32;
                    let x = clip.x.clamp(0, max_x) as u32;
                    let y = clip.y.clamp(0, max_y) as u32;
                    let w = clip.w.min(mesh.width as i32 - x as i32).max(1) as u32;
                    let h = clip.h.min(mesh.height as i32 - y as i32).max(1) as u32;
                    pass.set_scissor_rect(x, y, w, h);
                } else {
                    pass.set_scissor_rect(0, 0, mesh.width.max(1), mesh.height.max(1));
                }
                pass.draw(batch.start..batch.start + batch.count, 0..1);
            }
        }
        let commands = encoder.finish();
        self.mesh = mesh;
        commands
    }
}

pub struct WgpuSurface {
    core: Core,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    width: u32,
    height: u32,
    /// The last frame `render` produced. It stays on the GPU until the
    /// compositor asks for a redraw (`present`), so acquiring a drawable never
    /// happens on the frame loop. The OpenGL and software backends split draw
    /// and present the same way; without it the window server paces the loop
    /// and an uncapped run reads a fraction of what the loop can do.
    target: Option<PresentTarget>,
    /// True when `target` holds a frame `present` has not copied yet.
    ready: bool,
}

struct PresentTarget {
    view: wgpu::TextureView,
    bind: wgpu::BindGroup,
    width: u32,
    height: u32,
    /// Owns the texture `view` and `bind` point at.
    _texture: wgpu::Texture,
}

impl WgpuSurface {
    /// Drop every uploaded texture and panorama cubemap. Their ids are unique
    /// per decode, so after a resource reload nothing old can be reused and
    /// keeping the bind groups alive would only leak GPU memory.
    /// Tear the context down before another backend takes the window.
    ///
    /// Dropping the surface alone leaves the destruction order to the struct's
    /// field order and to the driver's lazy release, so a switch can build the
    /// next context while the old device — and, on macOS, the `CAMetalLayer`
    /// attached to the view — is still alive. Releasing explicitly drops the
    /// presented frame, detaches the surface from the window and destroys the
    /// device, so the next backend starts from a clean window.
    pub fn release(self) {
        println!("[wgpu] released {}", self.name());
        let Self {
            core,
            surface,
            target,
            ..
        } = self;
        drop(target);
        // The swapchain goes first: dropping the surface removes the layer from
        // the window, which is what lets a GL context attach to it on macOS.
        drop(surface);
        core.release();
    }

    /// Drop uploads whose `Texture` is gone; unchanged art keeps its GPU copy.
    pub fn purge_dead_textures(&mut self) {
        self.core
            .textures
            .retain(|_, (_, _, weak)| weak.strong_count() > 0);
    }

    pub fn new(window: Arc<Window>, backends: wgpu::Backends) -> Result<Self, String> {
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends,
            ..Default::default()
        });
        let surface: wgpu::Surface<'static> = instance
            .create_surface(window.clone())
            .map_err(|err| format!("create surface: {err}"))?;
        // Prefer the discrete GPU. `LowPower` selects the integrated part on a
        // Mac that has both, and this renderer is fill-bound (a full-window
        // panorama dominates every menu), so the weaker GPU costs most of the
        // frame rate. Apple Silicon has a single GPU, where this is a no-op;
        // the adapter that ends up chosen is printed below, so a slow Metal
        // run can be told apart from a slow GPU.
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
        }))
        .ok_or_else(|| format!("no {backends:?} adapter"))?;
        {
            // Which GPU actually got picked matters when the answer to "why is
            // this backend slower" is two adapters.
            let info = adapter.get_info();
            println!(
                "[wgpu] {} ({:?}, {:?})",
                info.name, info.backend, info.device_type
            );
        }
        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("mcrender"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|err| format!("request device: {err}"))?;

        let caps = surface.get_capabilities(&adapter);
        if caps.formats.is_empty() {
            return Err("surface has no formats".into());
        }
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        if std::env::var_os("MCRENDER_TRACE").is_some() {
            eprintln!(
                "[trace] surface formats {:?} present_modes {:?} alpha {:?}",
                caps.formats, caps.present_modes, caps.alpha_modes
            );
        }
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::AutoVsync,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        Ok(Self {
            core: Core::new(adapter.get_info().backend, device, queue, format),
            surface,
            config,
            width,
            height,
            target: None,
            ready: false,
        })
    }

    pub fn name(&self) -> &'static str {
        match self.core.adapter_backend {
            wgpu::Backend::Vulkan => "vulkan",
            wgpu::Backend::Dx12 => "d3d12",
            wgpu::Backend::Metal => "metal",
            wgpu::Backend::Gl => "wgpu-gl",
            _ => "wgpu",
        }
    }

    pub fn set_vsync(&mut self, enabled: bool) -> Result<(), String> {
        self.config.present_mode = if enabled {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        self.surface.configure(&self.core.device, &self.config);
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width == self.width && height == self.height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.core.device, &self.config);
    }

    /// Draw the frame into this backend's own texture. Presentation is
    /// separate: [`WgpuSurface::present`] copies the finished frame into a
    /// drawable, so a window server that is not consuming frames fast enough
    /// cannot slow the loop down.
    pub fn render(&mut self, frame: &Frame) -> Result<(), String> {
        let trace = std::env::var_os("MCRENDER_TRACE").is_some();
        self.resize(frame.width, frame.height);
        let width = frame.width.max(1);
        let height = frame.height.max(1);
        let stale = match &self.target {
            Some(target) => target.width != width || target.height != height,
            None => true,
        };
        if stale {
            let texture = self.core.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("menu frame"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.config.format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let bind = self.core.frame_bind(&view);
            self.target = Some(PresentTarget {
                view,
                bind,
                width,
                height,
                _texture: texture,
            });
        }
        let Some(target) = self.target.as_ref() else {
            return Ok(());
        };
        let t_draw = std::time::Instant::now();
        let command = self.core.encode(frame, &target.view);
        self.core.queue.submit([command]);
        let draw = t_draw.elapsed();
        self.ready = true;
        if trace {
            eprintln!(
                "[trace] wgpu draw {:.2} ms",
                draw.as_secs_f64() * 1000.0
            );
        }
        Ok(())
    }

    /// Copy the newest drawn frame into a drawable, once per drawn frame. A
    /// surface whose drawable pool is empty waits here for the window server,
    /// which is how a display paces the loop; the app never presents on a
    /// schedule of its own, because a present that misses the commit window
    /// makes the compositor show one frame twice and then skip one.
    pub fn present(&mut self) -> Result<(), String> {
        if !self.ready {
            return Ok(());
        }
        let trace = std::env::var_os("MCRENDER_TRACE").is_some();
        self.ready = false;
        let Some(target) = self.target.as_ref() else {
            return Ok(());
        };
        let t_acquire = std::time::Instant::now();
        let output = match self.surface.get_current_texture() {
            Ok(output) => output,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.surface.configure(&self.core.device, &self.config);
                self.surface
                    .get_current_texture()
                    .map_err(|err| format!("surface: {err}"))?
            }
            Err(err) => return Err(format!("surface: {err}")),
        };
        let acquire = t_acquire.elapsed();
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let t_blit = std::time::Instant::now();
        let command = self.core.blit(&target.bind, &view);
        self.core.queue.submit([command]);
        let blit = t_blit.elapsed();
        let t_present = std::time::Instant::now();
        output.present();
        let present = t_present.elapsed();
        if trace {
            let total = acquire + blit + present;
            if total.as_micros() > 800 {
                eprintln!(
                    "[trace] wgpu acquire {:.2} blit {:.2} present {:.2} = {:.2} ms",
                    acquire.as_secs_f64() * 1000.0,
                    blit.as_secs_f64() * 1000.0,
                    present.as_secs_f64() * 1000.0,
                    total.as_secs_f64() * 1000.0
                );
            }
        }
        Ok(())
    }
}

/// Render a frame to a texture and read it back as `0xAARRGGBB` pixels.
pub fn render_offscreen(frame: &Frame, backends: wgpu::Backends) -> Result<Vec<u32>, String> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends,
        ..Default::default()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        force_fallback_adapter: false,
        compatible_surface: None,
    }))
    .ok_or_else(|| format!("no {backends:?} adapter"))?;
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            label: Some("mcrender headless"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::Performance,
        },
        None,
    ))
    .map_err(|err| format!("request device: {err}"))?;

    let format = wgpu::TextureFormat::Rgba8Unorm;
    let width = frame.width.max(1);
    let height = frame.height.max(1);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        // `TEXTURE_BINDING` so the present blit can sample this frame the way
        // the window path samples its own frame texture.
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());

    let mut core = Core::new(adapter.get_info().backend, device, queue, format);
    let mut encoder = core
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("offscreen frame"),
        });
    let render = core.encode(frame, &view);
    // Put the frame on a target the same way the window does, so the screenshot
    // checks the present blit too.
    let presented = core.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("offscreen present target"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let present_view = presented.create_view(&wgpu::TextureViewDescriptor::default());
    let frame_bind = core.frame_bind(&view);
    let blit = core.blit(&frame_bind, &present_view);
    // The frame's own command buffer first, then the present blit and the
    // readback copy.
    let unpadded = width * 4;
    let padded = unpadded.div_ceil(256) * 256;
    let readback = core.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (padded * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: &presented,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    core.queue.submit([render, blit, encoder.finish()]);

    let slice = readback.slice(..);
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |result| {
        let _ = sender.send(result);
    });
    core.device.poll(wgpu::Maintain::Wait);
    receiver
        .recv()
        .map_err(|_| "readback channel closed".to_string())?
        .map_err(|err| format!("map readback: {err}"))?;
    let data = slice.get_mapped_range();

    let mut pixels = Vec::with_capacity((width * height) as usize);
    for row in 0..height {
        let start = (row * padded) as usize;
        for x in 0..width as usize {
            let i = start + x * 4;
            pixels.push(
                0xFF00_0000
                    | ((data[i] as u32) << 16)
                    | ((data[i + 1] as u32) << 8)
                    | data[i + 2] as u32,
            );
        }
    }
    Ok(pixels)
}
