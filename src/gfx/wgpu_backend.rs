//! GPU backend built on wgpu: Vulkan on Linux/Windows, DirectX 12 on Windows,
//! Metal on macOS. Uses only baseline WebGPU features so it runs on old
//! drivers, and renders headlessly for `--screenshot`.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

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

/// Copies the finished frame into the drawable.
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
        blit(&self.device, &self.blit_pipeline, bind, view)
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

/// Copy a finished frame into `view`, which is the drawable. A render pass
/// rather than `copy_texture_to_texture` because a surface texture is only
/// guaranteed to be usable as a render attachment, and `textureLoad` at the
/// fragment's own pixel keeps the copy exact.
fn blit(
    device: &wgpu::Device,
    pipeline: &wgpu::RenderPipeline,
    bind: &wgpu::BindGroup,
    view: &wgpu::TextureView,
) -> wgpu::CommandBuffer {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }
    encoder.finish()
}

/// The device-side parts the present thread needs: it only blits a finished
/// frame into a drawable.
#[derive(Clone)]
struct PresentGpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
}

struct State {
    /// Bumped by `WgpuSurface::present` for every frame the loop finishes.
    generation: u64,
    /// The newest generation the present thread has put in a drawable.
    presented: u64,
    /// Blits the newest finished frame. Replaced when the frame texture is
    /// recreated for a new size.
    frame: Option<wgpu::BindGroup>,
    /// Size and mode the surface should be configured to.
    width: u32,
    height: u32,
    vsync: bool,
    stop: bool,
}

/// Presentation on its own thread.
///
/// A drawable only becomes available once per refresh: `get_current_texture`
/// blocks for a whole frame interval, measured at 7.9 ms of an 8.3 ms frame on
/// an M2 Max, because the compositor hands out one drawable per refresh however
/// the surface is configured. Clearing the layer's `displaySyncEnabled` and
/// asking for `PresentMode::Immediate` change nothing, and a bigger drawable
/// pool only moves the wait. Drawing a frame into a drawable on the loop
/// therefore pins an uncapped run to the refresh rate - Metal sat at exactly
/// 120 fps while OpenGL, whose swap does not wait, reached 1500 - however much
/// GPU headroom is left.
///
/// The frame texture and its blit exist so the two halves can be split:
/// `render` draws into the backend's own texture and returns, and this thread
/// blits the newest finished frame into a drawable whenever the compositor
/// offers one. With VSync off, frames drawn while a blit is in flight are
/// superseded by the next one, so a slow display costs dropped frames, not a
/// stalled loop - the same split the software backend's `PresentWorker` makes
/// for the same reason. With VSync on, `present` waits for this thread to
/// finish the frame, so the display paces the loop and nothing is superseded.
///
/// This is not a free lunch: a present holds a slot in the device's one command
/// queue until its drawable is displayed, so submits made while it is pending
/// wait, and the queue keeps the loop from its 4000 fps draw-only ceiling. It is
/// still worth 3x the refresh rate (120 -> ~390 fps here) and it does not scale
/// with the window size, since the wait is the display's, not the GPU's.
struct Presents {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Presents {
    fn start(
        surface: wgpu::Surface<'static>,
        config: wgpu::SurfaceConfiguration,
        gpu: PresentGpu,
    ) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                generation: 0,
                presented: 0,
                frame: None,
                width: config.width,
                height: config.height,
                vsync: true,
                stop: false,
            }),
            wake: Condvar::new(),
        });
        let worker = shared.clone();
        let thread = thread::Builder::new()
            .name("present".to_owned())
            .spawn(move || run_present(surface, config, gpu, worker))
            .map_err(|err| format!("present thread: {err}"))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Hand the newest finished frame over and return the generation it was
    /// queued as. Never waits: a frame the display has no drawable for is
    /// dropped when the next one arrives.
    fn submit(&self, frame: wgpu::BindGroup) -> u64 {
        let mut state = self.shared.state.lock().expect("present state");
        state.frame = Some(frame);
        state.generation += 1;
        let generation = state.generation;
        drop(state);
        self.shared.wake.notify_one();
        generation
    }

    /// Wait until the frame queued as `generation` has reached a drawable, or
    /// `timeout` passes. VSync uses this as the loop's clock: the next frame is
    /// only drawn once the display has taken the previous one, so no frame is
    /// left queued behind the last blit to be shown in a burst with the one
    /// after it.
    fn wait_presented(&self, generation: u64, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut state = self.shared.state.lock().expect("present state");
        while state.presented < generation && !state.stop {
            let now = Instant::now();
            if now >= deadline {
                return;
            }
            let (next, _) = self
                .shared
                .wake
                .wait_timeout(state, deadline - now)
                .expect("present state");
            state = next;
        }
    }

    fn resize(&self, width: u32, height: u32) {
        let mut state = self.shared.state.lock().expect("present state");
        state.width = width;
        state.height = height;
        drop(state);
        self.shared.wake.notify_one();
    }

    fn set_vsync(&self, enabled: bool) {
        let mut state = self.shared.state.lock().expect("present state");
        state.vsync = enabled;
        drop(state);
        self.shared.wake.notify_one();
    }

    /// Wait for the thread to stop and let it drop the surface, so the window's
    /// Metal layer is gone before the next backend touches the view.
    fn stop(&mut self) {
        {
            let mut state = self.shared.state.lock().expect("present state");
            state.stop = true;
        }
        self.shared.wake.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Presents {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_present(
    surface: wgpu::Surface<'static>,
    mut config: wgpu::SurfaceConfiguration,
    gpu: PresentGpu,
    shared: Arc<Shared>,
) {
    let trace = std::env::var_os("MCRENDER_TRACE").is_some();
    loop {
        // Apply a size or vsync change before asking for a drawable.
        let (width, height, vsync) = {
            let state = shared.state.lock().expect("present state");
            (state.width, state.height, state.vsync)
        };
        let mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        if config.width != width || config.height != height || config.present_mode != mode {
            config.width = width;
            config.height = height;
            config.present_mode = mode;
            surface.configure(&gpu.device, &config);
        }

        // Take the drawable before looking for a frame, so the blit lands right
        // behind a refresh instead of at whatever moment the loop happened to
        // finish drawing. Acquiring first also means the wait for a refresh is
        // not stacked on top of the wait for a frame.
        let t_acquire = Instant::now();
        let output = match surface.get_current_texture() {
            Ok(output) => output,
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                surface.configure(&gpu.device, &config);
                match surface.get_current_texture() {
                    Ok(output) => output,
                    Err(err) => {
                        if trace {
                            eprintln!("[trace] wgpu present: {err}");
                        }
                        thread::sleep(Duration::from_millis(4));
                        continue;
                    }
                }
            }
            // A window minimized or moved off the display stops handing out
            // drawables for a while. Nothing about that is the frame loop's
            // problem, so wait it out instead of tearing the thread down.
            Err(err) => {
                if trace {
                    eprintln!("[trace] wgpu present: {err}");
                }
                thread::sleep(Duration::from_millis(4));
                continue;
            }
        };
        let acquire = t_acquire.elapsed();

        // Wait for a frame the display has not seen yet. Everything the loop
        // drew while the last blit was in flight collapses into this one.
        let (frame, generation) = {
            let mut state = shared.state.lock().expect("present state");
            loop {
                if state.generation != state.presented {
                    break;
                }
                if state.stop {
                    return;
                }
                state = shared.wake.wait(state).expect("present state");
            }
            (state.frame.clone(), state.generation)
        };
        let Some(frame) = frame else {
            continue;
        };
        let view = output
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let t_blit = Instant::now();
        let command = blit(&gpu.device, &gpu.pipeline, &frame, &view);
        gpu.queue.submit([command]);
        output.present();
        if trace {
            eprintln!(
                "[trace] wgpu acquire {:.2} blit {:.2} ms",
                acquire.as_secs_f64() * 1000.0,
                t_blit.elapsed().as_secs_f64() * 1000.0
            );
        }

        let mut state = shared.state.lock().expect("present state");
        state.presented = generation;
        drop(state);
        // Wakes the loop's VSync wait: the frame is in the drawable now.
        shared.wake.notify_all();
    }
}

/// How long a VSync present waits for its frame to reach a drawable. A window
/// that stops handing out drawables (minimized) must not wedge the frame loop,
/// so the wait gives up and the loop goes back to drawing freely.
const PRESENT_TIMEOUT: Duration = Duration::from_millis(100);

pub struct WgpuSurface {
    core: Core,
    /// Owns the present thread, and with it the surface.
    presents: Presents,
    /// VSync, mirrored here so `present` knows whether to wait for the frame.
    vsync: bool,
    /// Window the surface draws into. Kept so `release` can reset the view once
    /// the surface's Metal layer is gone (see `gfx::detach_view_layer`).
    window: Arc<Window>,
    format: wgpu::TextureFormat,
    width: u32,
    height: u32,
    /// The last frame `render` produced. It stays on the GPU until the present
    /// thread blits it, so nothing about a drawable is touched by the frame
    /// loop. The OpenGL and software backends split draw and present the same
    /// way; without it the window server paces the loop and an uncapped run
    /// reads a fraction of what the loop can do.
    target: Option<PresentTarget>,
    /// True when `target` holds a frame `present` has not handed over yet.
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
    /// presented frame, releases the surface and its layer, resets the view and
    /// destroys the device, so the next backend starts from a clean window.
    pub fn release(self) {
        println!("[wgpu] released {}", self.name());
        let Self {
            core,
            presents,
            target,
            window: _window,
            ..
        } = self;
        drop(target);
        // The present thread goes first: it owns the surface, and stopping it
        // drops the swapchain there, which releases the drawables and the
        // layer's reference to the view.
        drop(presents);
        // wgpu never takes the layer back off the view `raw-window-metal`
        // attached it to, and a layer-hosting view stops drawing through
        // AppKit. Leaving that layer behind is what makes the next backend (a
        // GL context especially) hang on a window that keeps the last Metal
        // frame; give the view back the state a fresh run has.
        #[cfg(target_os = "macos")]
        crate::gfx::detach_view_layer(&_window);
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
            // One frame of latency: wgpu hands the Metal layer two drawables
            // instead of three. A present holds a command-queue slot until its
            // drawable is displayed, and every submit behind it waits, so the
            // smaller pool keeps that wait off the frame loop more often
            // (measured: 379 fps against 232 with the default of 2 on an M2
            // Max, both up from 120 when the loop acquired drawables itself).
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);

        let core = Core::new(adapter.get_info().backend, device, queue, format);
        let gpu = PresentGpu {
            device: core.device.clone(),
            queue: core.queue.clone(),
            pipeline: core.blit_pipeline.clone(),
        };
        let presents = Presents::start(surface, config, gpu)?;

        Ok(Self {
            core,
            presents,
            vsync: true,
            window,
            format,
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

    /// The surface belongs to the present thread, so this only publishes the
    /// choice; it takes effect before the next drawable is acquired.
    pub fn set_vsync(&mut self, enabled: bool) -> Result<(), String> {
        self.vsync = enabled;
        self.presents.set_vsync(enabled);
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width == self.width && height == self.height) {
            return;
        }
        self.width = width;
        self.height = height;
        self.presents.resize(width, height);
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
                format: self.format,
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
        self.ready = true;
        if trace {
            eprintln!(
                "[trace] wgpu draw {:.2} ms",
                t_draw.elapsed().as_secs_f64() * 1000.0
            );
        }
        Ok(())
    }

    /// Hand the newest drawn frame to the present thread, which blits it into a
    /// drawable as soon as the compositor offers one. With VSync off this
    /// returns without waiting: a display that cannot take another frame drops
    /// frames instead of pacing the loop, which is what an OpenGL swap with the
    /// interval off does too. With VSync on it waits for that frame to reach the
    /// drawable, so the display paces the loop exactly like a blocking OpenGL
    /// swap does.
    pub fn present(&mut self) -> Result<(), String> {
        if !self.ready {
            return Ok(());
        }
        self.ready = false;
        let bind = match &self.target {
            Some(target) => target.bind.clone(),
            None => return Ok(()),
        };
        let generation = self.presents.submit(bind);
        if self.vsync {
            self.presents.wait_presented(generation, PRESENT_TIMEOUT);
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
