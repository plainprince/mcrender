//! OpenGL / OpenGL ES backend.
//!
//! * Desktop GL 4.x / 3.3 core: GLSL 330 core.
//! * Desktop GL 3.0-3.2: GLSL 130.
//! * Desktop GL 2.1: GLSL 120.
//! * GLES 2.0: GLSL ES 100.
//! * Desktop GL 1.x and GLES 1.x: fixed-function pipeline with client-side
//!   vertex arrays (no immediate mode, so the same code path works on both).
//!
//! Shader bodies are written once per program and prefixed with a version
//! header, so a change is not repeated for every GLSL dialect.

use std::collections::HashMap;
use std::ffi::{c_void, CString};
use std::num::NonZeroU32;
use std::sync::{Arc, Weak};

use glow::HasContext;
use glutin::config::{ConfigTemplateBuilder, GlConfig};
use glutin::context::{
    ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentGlContext, PossiblyCurrentContext,
    PossiblyCurrentGlContext as _, Version,
};
use glutin::display::{Display, DisplayApiPreference, GlDisplay};
use glutin::surface::{GlSurface as _, SwapInterval, WindowSurface};
use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use winit::window::Window;

use crate::assets::Texture;
use crate::gfx::mesh::{Mesh, PanoramaDraw, Vertex};
use crate::gfx::{BackendKind, Clip, Frame, PanoramaFaces};

// Legacy constants missing from glow's core-profile bindings.
const GL_PROJECTION: u32 = 0x1701;
const GL_MODELVIEW: u32 = 0x1700;
const GL_TEXTURE_ENV: u32 = 0x2300;
const GL_TEXTURE_ENV_MODE: u32 = 0x2200;
const GL_MODULATE: i32 = 0x2100;
const GL_VERTEX_ARRAY: u32 = 0x8074;
const GL_COLOR_ARRAY: u32 = 0x8076;
const GL_TEXTURE_COORD_ARRAY: u32 = 0x8078;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    Fixed,
    Es100,
    Es300,
    Glsl120,
    Glsl130,
    Glsl330,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Mode::Fixed => "opengl (fixed function)",
            Mode::Es100 => "opengl es (GLSL ES 100)",
            Mode::Es300 => "opengl es (GLSL ES 300)",
            Mode::Glsl120 => "opengl (GLSL 120)",
            Mode::Glsl130 => "opengl (GLSL 130)",
            Mode::Glsl330 => "opengl (GLSL 330 core)",
        }
    }

    fn header(self, fragment: bool) -> &'static str {
        match (self, fragment) {
            (Mode::Es100, _) => "#version 100\nprecision mediump float;\n#define IN attribute\n#define OUT varying\n#define TEX texture2D\n#define FRAG_COLOR gl_FragColor\n",
            (Mode::Es300, false) => "#version 300 es\n#define IN in\n#define OUT out\n#define TEX texture\n",
            (Mode::Es300, true) => "#version 300 es\nprecision mediump float;\n#define IN in\n#define OUT out\n#define TEX texture\nout vec4 frag_color;\n#define FRAG_COLOR frag_color\n",
            (Mode::Glsl120, _) => "#version 120\n#define IN attribute\n#define OUT varying\n#define TEX texture2D\n#define FRAG_COLOR gl_FragColor\n",
            (Mode::Glsl130, false) => "#version 130\n#define IN in\n#define OUT out\n#define TEX texture\n",
            (Mode::Glsl130, true) => "#version 130\n#define IN in\n#define OUT out\n#define TEX texture\nout vec4 frag_color;\n#define FRAG_COLOR frag_color\n",
            (Mode::Glsl330, false) => "#version 330 core\n#define IN in\n#define OUT out\n#define TEX texture\n",
            (Mode::Glsl330, true) => "#version 330 core\n#define IN in\n#define OUT out\n#define TEX texture\nout vec4 frag_color;\n#define FRAG_COLOR frag_color\n",
            (Mode::Fixed, _) => "",
        }
    }
}

const QUAD_VS_BODY: &str = r#"
IN vec2 a_pos;
IN vec2 a_uv;
IN vec4 a_color;
uniform vec2 u_resolution;
OUT vec2 v_uv;
OUT vec4 v_color;
void main() {
    vec2 ndc = vec2(a_pos.x / u_resolution.x * 2.0 - 1.0,
                    1.0 - a_pos.y / u_resolution.y * 2.0);
    gl_Position = vec4(ndc, 0.0, 1.0);
    v_uv = a_uv;
    v_color = a_color;
}
"#;

const QUAD_FS_BODY: &str = r#"
uniform sampler2D u_texture;
IN vec2 v_uv;
IN vec4 v_color;
void main() {
    FRAG_COLOR = TEX(u_texture, v_uv) * v_color;
}
"#;

const PANO_VS_BODY: &str = r#"
IN vec2 a_pos;
void main() {
    gl_Position = vec4(a_pos, 0.0, 1.0);
}
"#;

const PANO_FS_BODY: &str = r#"
uniform vec2 u_resolution;
uniform float u_yaw;
uniform float u_aspect;
uniform float u_tan_half;
uniform float u_alpha;
uniform sampler2D u_atlas;
uniform float u_atlas_cell;
uniform sampler2D u_half_atlas;
uniform float u_half_cell;
uniform float u_soft;

// Minecraft's CubeMap draws six quads; these are that quad layout's UVs.
// Returns (face, u, v); the two blur levels live in separate atlases so this
// works on every GLSL dialect the backend supports (GLSL 120 has no sampler
// function parameters).
vec3 cubeUv(vec3 dir) {
    float ax = abs(dir.x);
    float ay = abs(dir.y);
    float az = abs(dir.z);
    float face = 0.0;
    float u = 0.0;
    float v = 0.0;
    if (az >= ax && az >= ay) {
        if (dir.z > 0.0) {
            face = 0.0;
            u = dir.x / az * 0.5 + 0.5;
            v = dir.y / az * 0.5 + 0.5;
        } else {
            face = 2.0;
            u = -dir.x / az * 0.5 + 0.5;
            v = dir.y / az * 0.5 + 0.5;
        }
    } else if (ax >= ay) {
        if (dir.x > 0.0) {
            face = 1.0;
            u = 0.5 - dir.z / ax * 0.5;
            v = dir.y / ax * 0.5 + 0.5;
        } else {
            face = 3.0;
            u = dir.z / ax * 0.5 + 0.5;
            v = dir.y / ax * 0.5 + 0.5;
        }
    } else if (dir.y > 0.0) {
        face = 5.0;
        u = dir.x / ay * 0.5 + 0.5;
        v = 0.5 - dir.z / ay * 0.5;
    } else {
        face = 4.0;
        u = dir.x / ay * 0.5 + 0.5;
        v = 0.5 + dir.z / ay * 0.5;
    }
    return vec3(face, u, v);
}

// Atlas position of a face coordinate, clamped so linear filtering cannot
// bleed between the six cells.
vec2 atlasUv(vec3 cuv, float cell) {
    float h = 0.5 / cell;
    vec2 uv = clamp(cuv.yz, h, 1.0 - h);
    float col = mod(cuv.x, 3.0);
    float row = floor(cuv.x / 3.0);
    return vec2((col + uv.x) / 3.0, (row + uv.y) / 2.0);
}

vec3 rayDir(vec2 view) {
    float cp = cos(-190.0 * 0.017453292519943295);
    float sp = sin(-190.0 * 0.017453292519943295);
    float cy = cos(u_yaw);
    float sy = sin(u_yaw);
    float vz = -1.0;
    float y = view.y * cp - vz * sp;
    float z = view.y * sp + vz * cp;
    return vec3(view.x * cy + z * sy, y, -view.x * sy + z * cy);
}

void main() {
    vec2 ndc = vec2(gl_FragCoord.x / u_resolution.x * 2.0 - 1.0,
                    gl_FragCoord.y / u_resolution.y * 2.0 - 1.0);
    vec2 base = vec2(ndc.x * u_aspect * u_tan_half, ndc.y * u_tan_half);
    // A pixel this far off the centre spans less arc, so it takes more of the
    // half-blur level and the blur stays constant in screen pixels. Same
    // closed form as background::half_blur_weight.
    float edge = 1.0 - clamp((1.0 / (1.0 + dot(base, base)) - 0.25) / 0.75, 0.0, 1.0) * u_soft;
    vec3 rgb = vec3(0.0);
    for (int step = 0; step < 4; step++) {
        float fi = float(step);
        float ox = (mod(fi, 2.0) * 0.5 - 0.5) / 256.0;
        float oy = (floor(fi * 0.5) * 0.5 - 0.5) / 256.0;
        vec3 cuv = cubeUv(rayDir(base + vec2(ox, oy)));
        vec3 c = TEX(u_atlas, atlasUv(cuv, u_atlas_cell)).rgb;
        if (u_soft > 0.0) {
            vec3 soft = TEX(u_half_atlas, atlasUv(cuv, u_half_cell)).rgb;
            c = mix(c, soft, edge);
        }
        float w = 1.0;
        if (step == 1) w = 0.49803922;
        if (step == 2) w = 0.33333334;
        if (step == 3) w = 0.24705882;
        rgb = rgb * (1.0 - w) + c * w;
    }

    FRAG_COLOR = vec4(rgb * u_alpha, 1.0);
}
"#;

type OrthoFn = unsafe extern "system" fn(f64, f64, f64, f64, f64, f64);
type OrthoFFn = unsafe extern "system" fn(f32, f32, f32, f32, f32, f32);
type FrustumFn = unsafe extern "system" fn(f64, f64, f64, f64, f64, f64);
type FrustumFFn = unsafe extern "system" fn(f32, f32, f32, f32, f32, f32);
type RotateFn = unsafe extern "system" fn(f64, f64, f64, f64);
type RotateFFn = unsafe extern "system" fn(f32, f32, f32, f32);
type TranslateFn = unsafe extern "system" fn(f64, f64, f64);
type TranslateFFn = unsafe extern "system" fn(f32, f32, f32);
type Color4Fn = unsafe extern "system" fn(f32, f32, f32, f32);
type VertexPointerFn = unsafe extern "system" fn(i32, u32, i32, *const c_void);
type ClientStateFn = unsafe extern "system" fn(u32);

#[derive(Clone, Copy)]
struct FixedFns {
    matrix_mode: unsafe extern "system" fn(u32),
    load_identity: unsafe extern "system" fn(),
    ortho: Option<OrthoFn>,
    orthof: Option<OrthoFFn>,
    frustum: Option<FrustumFn>,
    frustumf: Option<FrustumFFn>,
    rotate: Option<RotateFn>,
    rotatef: Option<RotateFFn>,
    translate: Option<TranslateFn>,
    translatef: Option<TranslateFFn>,
    color4f: Option<Color4Fn>,
    tex_envi: unsafe extern "system" fn(u32, u32, i32),
    vertex_pointer: VertexPointerFn,
    tex_coord_pointer: VertexPointerFn,
    color_pointer: VertexPointerFn,
    enable_client_state: ClientStateFn,
    disable_client_state: ClientStateFn,
}

impl FixedFns {
    fn load(display: &Display) -> Result<Self, String> {
        unsafe fn get<T: Copy>(display: &Display, name: &str) -> Result<T, String> {
            let cname = CString::new(name).unwrap();
            let pointer = display.get_proc_address(cname.as_c_str());
            if pointer.is_null() {
                return Err(format!("missing {name}"));
            }
            Ok(unsafe { std::mem::transmute_copy(&pointer) })
        }
        unsafe fn optional<T: Copy>(display: &Display, name: &str) -> Option<T> {
            let cname = CString::new(name).unwrap();
            let pointer = display.get_proc_address(cname.as_c_str());
            if pointer.is_null() {
                None
            } else {
                Some(unsafe { std::mem::transmute_copy(&pointer) })
            }
        }
        unsafe {
            Ok(Self {
                matrix_mode: get(display, "glMatrixMode")?,
                load_identity: get(display, "glLoadIdentity")?,
                ortho: optional(display, "glOrtho"),
                orthof: optional(display, "glOrthof"),
                frustum: optional(display, "glFrustum"),
                frustumf: optional(display, "glFrustumf"),
                rotate: optional(display, "glRotated"),
                rotatef: optional(display, "glRotatef"),
                translate: optional(display, "glTranslated"),
                translatef: optional(display, "glTranslatef"),
                color4f: optional(display, "glColor4f"),
                tex_envi: get(display, "glTexEnvi")?,
                vertex_pointer: get(display, "glVertexPointer")?,
                tex_coord_pointer: get(display, "glTexCoordPointer")?,
                color_pointer: get(display, "glColorPointer")?,
                enable_client_state: get(display, "glEnableClientState")?,
                disable_client_state: get(display, "glDisableClientState")?,
            })
        }
    }
}

impl FixedFns {
    fn set_frustum(&self, left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) {
        unsafe {
            if let Some(f) = self.frustum {
                f(left as f64, right as f64, bottom as f64, top as f64, near as f64, far as f64);
            } else if let Some(f) = self.frustumf {
                f(left, right, bottom, top, near, far);
            }
        }
    }

    fn rotate_x(&self, degrees: f32) {
        unsafe {
            if let Some(f) = self.rotate {
                f(degrees as f64, 1.0, 0.0, 0.0);
            } else if let Some(f) = self.rotatef {
                f(degrees, 1.0, 0.0, 0.0);
            }
        }
    }

    fn rotate_y(&self, degrees: f32) {
        unsafe {
            if let Some(f) = self.rotate {
                f(degrees as f64, 0.0, 1.0, 0.0);
            } else if let Some(f) = self.rotatef {
                f(degrees, 0.0, 1.0, 0.0);
            }
        }
    }

    fn translate(&self, x: f32, y: f32, z: f32) {
        unsafe {
            if let Some(f) = self.translate {
                f(x as f64, y as f64, z as f64);
            } else if let Some(f) = self.translatef {
                f(x, y, z);
            }
        }
    }

    fn color(&self, r: f32, g: f32, b: f32, a: f32) {
        if let Some(f) = self.color4f {
            unsafe { f(r, g, b, a) };
        }
    }
}

struct QuadProgram {
    program: glow::Program,
    resolution: Option<glow::UniformLocation>,
    texture: Option<glow::UniformLocation>,
}

struct PanoProgram {
    program: glow::Program,
    atlas: Option<glow::UniformLocation>,
    atlas_cell: Option<glow::UniformLocation>,
    half_atlas: Option<glow::UniformLocation>,
    half_cell: Option<glow::UniformLocation>,
    soft: Option<glow::UniformLocation>,
    resolution: Option<glow::UniformLocation>,
    yaw: Option<glow::UniformLocation>,
    aspect: Option<glow::UniformLocation>,
    tan_half: Option<glow::UniformLocation>,
    alpha: Option<glow::UniformLocation>,
}

enum Pipeline {
    Fixed,
    Glsl {
        quad: QuadProgram,
        pano: PanoProgram,
        #[allow(dead_code)]
        vao: Option<glow::VertexArray>,
        quad_vbo: glow::Buffer,
        pano_vbo: glow::Buffer,
    },
}

pub struct GlSurface {
    // Dropped in this order: surface, context, display.
    surface: glutin::surface::Surface<WindowSurface>,
    context: PossiblyCurrentContext,
    _display: Display,
    gl: glow::Context,
    fixed: FixedFns,
    _window: Arc<Window>,
    mode: Mode,
    /// Set for the one frame whose pixels `--capture` needs. Reading the
    /// framebuffer back is a pipeline stall, so never do it unless asked.
    capture_pending: bool,
    gles: bool,
    pipeline: Pipeline,
    /// Cache key (`Texture::id`) and the data generation that was uploaded.
    textures: HashMap<u64, (glow::Texture, u32, Weak<Texture>)>,
    /// Panorama key, then the full-blur atlas and the half-blur atlas.
    faces: Option<(u64, glow::Texture, u32, Option<(glow::Texture, u32)>)>,
    width: u32,
    height: u32,
    capture: Option<Vec<u32>>,
    /// Reused frame geometry, so a steady-state frame does not allocate a new
    /// vertex and batch list.
    mesh: Mesh,
}

#[derive(Clone, Copy)]
enum Api {
    Desktop,
    Gles,
}

impl GlSurface {
    pub fn new(window: Arc<Window>, kind: BackendKind) -> Result<Self, String> {
        // Apple's fixed-function 1.x support is broken, and `BackendKind::parse`
        // refuses `gl1` there; an `options.txt` written elsewhere can still ask
        // for it, so fail cleanly instead of opening a window that draws
        // nothing.
        if kind == BackendKind::Gl1 && !crate::gfx::gl1_available() {
            return Err("OpenGL 1.x is not supported on macOS".into());
        }
        let candidates: Vec<(Api, u32, u32)> = match kind {
            BackendKind::Gl4 => vec![(Api::Desktop, 4, 6), (Api::Desktop, 4, 5), (Api::Desktop, 4, 3), (Api::Desktop, 4, 1)],
            BackendKind::Gl3 => vec![(Api::Desktop, 3, 3), (Api::Desktop, 3, 0), (Api::Gles, 3, 0)],
            BackendKind::Gl2 => vec![(Api::Desktop, 2, 1), (Api::Gles, 2, 0)],
            BackendKind::Gl1 => vec![
                (Api::Desktop, 1, 2),
                (Api::Desktop, 1, 1),
                (Api::Gles, 1, 1),
            ],
            // Programmable contexts first. Desktop 1.2 only after GLES 2.0:
            // several drivers fail the desktop 2.1 request but expose a
            // perfectly good GLES 3.x context, and taking 1.2 first silently
            // dropped the generic `gl` backend into fixed function. EGL has no
            // macOS support and Apple's fixed-function contexts are broken, so
            // the generic chain stops at 2.1 there.
            _ => {
                let mut chain = vec![
                    (Api::Desktop, 4, 6),
                    (Api::Desktop, 3, 3),
                    (Api::Desktop, 2, 1),
                ];
                if crate::gfx::gl1_available() {
                    chain.push((Api::Gles, 2, 0));
                    chain.push((Api::Gles, 1, 1));
                    chain.push((Api::Desktop, 1, 2));
                    chain.push((Api::Desktop, 1, 1));
                }
                chain
            }
        };
        let size = window.inner_size();
        let width = size.width.max(1);
        let height = size.height.max(1);
        let mut errors = Vec::new();
        for (api, major, minor) in candidates {
            // `gl1` must really use fixed function, even if the driver hands
            // back a higher compatibility context.
            let force_fixed = kind == BackendKind::Gl1;
            match Self::create(&window, api, major, minor, force_fixed, width, height) {
                Ok(mut surface) => {
                    surface.configure_state();
                    return Ok(surface);
                }
                Err(err) => errors.push(format!("OpenGL {major}.{minor}: {err}")),
            }
        }
        Err(errors.join("; "))
    }

    /// Tear the context down before another backend takes the window.
    ///
    /// The context is made not current first: CGL otherwise keeps it current
    /// for the main thread, and wgpu installs its `CAMetalLayer` on the same
    /// view right afterwards. Then the fields go in the order they must:
    /// the window surface, the context, the display.
    pub fn release(self) {
        let Self {
            surface,
            context,
            _display,
            ..
        } = self;
        if let Err(err) = context.make_not_current_in_place() {
            eprintln!("[gl] cannot clear the current context: {err}");
        }
        drop(surface);
        drop(context);
        drop(_display);
    }

    #[allow(clippy::too_many_arguments)]
    fn create(
        window: &Arc<Window>,
        api: Api,
        major: u32,
        minor: u32,
        force_fixed: bool,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        // A view a previous wgpu backend made layer-hosting (it leaves its
        // `CAMetalLayer` on the view) neither shows GL presents nor completes
        // `flushBuffer`, which is the window-freezing hang after a Metal
        // session. Put the view back to the state a fresh GL run has before
        // this context attaches to it.
        #[cfg(target_os = "macos")]
        crate::gfx::detach_view_layer(window);
        let raw_display = window
            .display_handle()
            .map_err(|err| format!("display handle: {err}"))?
            .as_raw();
        let display = unsafe { Display::new(raw_display, display_preference()) }
            .map_err(|err| format!("create display: {err}"))?;
        let config = {
            let template = ConfigTemplateBuilder::new()
                .with_alpha_size(8)
                .with_depth_size(24)
                .with_transparency(false);
            let mut configs = unsafe { display.find_configs(template.build()) }
                .map_err(|err| format!("find framebuffer configs: {err}"))?;
            configs
                .find(|config| config.num_samples() == 0 && config.depth_size() >= 16)
                .or_else(|| configs.find(|config| config.num_samples() == 0))
                .ok_or_else(|| "no single-sampled framebuffer config".to_string())?
        };

        let raw_window = window
            .window_handle()
            .map_err(|err| format!("window handle: {err}"))?
            .as_raw();
        let version = Version::new(major as u8, minor as u8);
        let mut attributes = ContextAttributesBuilder::new().with_context_api(match api {
            Api::Desktop => ContextApi::OpenGl(Some(version)),
            Api::Gles => ContextApi::Gles(Some(version)),
        });
        if matches!(api, Api::Desktop) && (major > 3 || (major == 3 && minor >= 2)) {
            attributes = attributes.with_profile(GlProfile::Core);
        }
        let attributes = attributes.build(Some(raw_window));
        let not_current = unsafe { display.create_context(&config, &attributes) }
            .map_err(|err| format!("create context: {err}"))?;

        let surface_attributes =
            glutin::surface::SurfaceAttributesBuilder::<WindowSurface>::new().build(
                raw_window,
                NonZeroU32::new(width).unwrap(),
                NonZeroU32::new(height).unwrap(),
            );
        let surface = unsafe { display.create_window_surface(&config, &surface_attributes) }
            .map_err(|err| format!("create window surface: {err}"))?;
        let context = not_current
            .make_current(&surface)
            .map_err(|err| format!("make current: {err}"))?;
        let _ = surface.set_swap_interval(&context, SwapInterval::Wait(NonZeroU32::new(1).unwrap()));

        let gl = unsafe {
            glow::Context::from_loader_function(|symbol| {
                let name = CString::new(symbol).unwrap_or_default();
                display.get_proc_address(name.as_c_str())
            })
        };
        let version_string = unsafe { gl.get_parameter_string(glow::VERSION) };
        let gles = version_string.contains("OpenGL ES");
        let (actual_major, actual_minor) =
            parse_version(&version_string).unwrap_or((major, minor));
        // Never silently fall back to an older (usually fixed-function)
        // context: reject it so the caller tries its next candidate instead.
        if actual_major < major || (actual_major == major && actual_minor < minor) {
            return Err(format!(
                "driver returned OpenGL {actual_major}.{actual_minor}, wanted {major}.{minor}"
            ));
        }
        let mode = if force_fixed {
            Mode::Fixed
        } else if gles {
            if actual_major >= 3 {
                Mode::Es300
            } else if actual_major == 2 {
                Mode::Es100
            } else {
                Mode::Fixed
            }
        } else if major == 1 {
            Mode::Fixed
        } else if actual_major > 3 || (actual_major == 3 && actual_minor >= 3) {
            Mode::Glsl330
        } else if actual_major == 3 {
            Mode::Glsl130
        } else if actual_major == 2 {
            Mode::Glsl120
        } else {
            Mode::Fixed
        };
        let fixed = FixedFns::load(&display)?;

        unsafe {
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 1);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
        }

        let pipeline = match mode {
            Mode::Fixed => Pipeline::Fixed,
            _ => Self::build_pipeline(&gl, mode, gles)?,
        };

        Ok(Self {
            surface,
            context,
            _display: display,
            gl,
            fixed,
            _window: window.clone(),
            mode,
            gles,
            pipeline,
            textures: HashMap::new(),
            faces: None,
            width,
            height,
            capture: None,
            capture_pending: false,
            mesh: Mesh::empty(),
        })
    }

    fn build_pipeline(gl: &glow::Context, mode: Mode, gles: bool) -> Result<Pipeline, String> {
        let quad_vs = format!("{}{}", mode.header(false), QUAD_VS_BODY);
        let quad_fs = format!("{}{}", mode.header(true), QUAD_FS_BODY);
        let pano_vs = format!("{}{}", mode.header(false), PANO_VS_BODY);
        let pano_fs = format!("{}{}", mode.header(true), PANO_FS_BODY);

        let quad_program = link_program(gl, &quad_vs, &quad_fs, &["a_pos", "a_uv", "a_color"])?;
        let pano_program = link_program(gl, &pano_vs, &pano_fs, &["a_pos"])?;
        let quad = QuadProgram {
            resolution: unsafe { gl.get_uniform_location(quad_program, "u_resolution") },
            texture: unsafe { gl.get_uniform_location(quad_program, "u_texture") },
            program: quad_program,
        };
        let pano = PanoProgram {
            atlas: unsafe { gl.get_uniform_location(pano_program, "u_atlas") },
            atlas_cell: unsafe { gl.get_uniform_location(pano_program, "u_atlas_cell") },
            half_atlas: unsafe { gl.get_uniform_location(pano_program, "u_half_atlas") },
            half_cell: unsafe { gl.get_uniform_location(pano_program, "u_half_cell") },
            soft: unsafe { gl.get_uniform_location(pano_program, "u_soft") },
            resolution: unsafe { gl.get_uniform_location(pano_program, "u_resolution") },
            yaw: unsafe { gl.get_uniform_location(pano_program, "u_yaw") },
            aspect: unsafe { gl.get_uniform_location(pano_program, "u_aspect") },
            tan_half: unsafe { gl.get_uniform_location(pano_program, "u_tan_half") },
            alpha: unsafe { gl.get_uniform_location(pano_program, "u_alpha") },
            program: pano_program,
        };
        unsafe {
            gl.use_program(Some(pano.program.clone()));
            gl.uniform_1_i32(pano.atlas.as_ref(), 0);
            gl.use_program(Some(quad.program.clone()));
            gl.uniform_1_i32(quad.texture.as_ref(), 0);
        }

        let vao = if gles || mode == Mode::Glsl120 {
            None
        } else {
            let vao = unsafe { gl.create_vertex_array() }?;
            unsafe { gl.bind_vertex_array(Some(vao.clone())) };
            Some(vao)
        };
        let quad_vbo = unsafe { gl.create_buffer() }?;
        let pano_vbo = unsafe { gl.create_buffer() }?;
        unsafe {
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(pano_vbo.clone()));
            let triangle: [f32; 6] = [-1.0, -1.0, 3.0, -1.0, -1.0, 3.0];
            gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&triangle),
                glow::STATIC_DRAW,
            );
        }
        Ok(Pipeline::Glsl {
            quad,
            pano,
            vao,
            quad_vbo,
            pano_vbo,
        })
    }

    fn configure_state(&mut self) {
        unsafe {
            self.gl.viewport(0, 0, self.width as i32, self.height as i32);
            self.gl.clear_color(0.0, 0.0, 0.0, 1.0);
        }
    }

    pub fn name(&self) -> &'static str {
        self.mode.name()
    }

    pub fn set_vsync(&mut self, enabled: bool) -> Result<(), String> {
        let interval = if enabled {
            SwapInterval::Wait(NonZeroU32::new(1).unwrap())
        } else {
            SwapInterval::DontWait
        };
        self.surface
            .set_swap_interval(&self.context, interval)
            .map_err(|err| format!("{err}"))
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width == self.width && height == self.height) {
            return;
        }
        self.width = width;
        self.height = height;
        if let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) {
            let _ = self.surface.resize(&self.context, w, h);
        }
        unsafe { self.gl.viewport(0, 0, width as i32, height as i32) };
    }

    pub fn begin_capture(&mut self) {
        self.capture_pending = true;
    }

    pub fn take_capture(&mut self) -> Option<Vec<u32>> {
        self.capture.take()
    }

    /// Draw the frame into the back buffer. Presentation is separate:
    /// `present` swaps the finished frame, so the display server can consume
    /// frames on its own clock without stalling the frame loop.
    pub fn render(&mut self, frame: &Frame) -> Result<(), String> {
        self.resize(frame.width, frame.height);
        let width = self.width as i32;
        let height = self.height as i32;
        unsafe {
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.viewport(0, 0, width, height);
            self.gl.clear_color(0.0, 0.0, 0.0, 1.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }

        // Take the mesh out so the render paths can still borrow `self`
        // mutably for texture uploads; it goes back with its capacity after.
        let mut mesh = std::mem::take(&mut self.mesh);
        mesh.rebuild(frame);
        match self.mode {
            Mode::Fixed => self.render_fixed(&mesh),
            _ => self.render_glsl(&mesh)?,
        }
        self.mesh = mesh;

        if self.capture_pending {
            self.gl_capture(width, height);
            self.capture_pending = false;
        }
        Ok(())
    }

    /// Swap the drawn back buffer into the window. A slow display server
    /// blocks here, never in the frame loop.
    pub fn present(&mut self) -> Result<(), String> {
        self.surface
            .swap_buffers(&self.context)
            .map_err(|err| format!("swap buffers: {err}"))
    }

    fn render_glsl(&mut self, mesh: &Mesh) -> Result<(), String> {
        for batch in &mesh.batches {
            self.texture_id(&batch.texture)?;
        }
        let pano_atlas = match &mesh.panorama {
            Some(pano) => Some(self.upload_atlas(&pano.faces)?),
            None => None,
        };

        let Pipeline::Glsl {
            quad,
            pano,
            quad_vbo,
            pano_vbo,
            ..
        } = &self.pipeline
        else {
            return Ok(());
        };

        unsafe {
            self.gl.disable(glow::BLEND);
            self.gl.disable(glow::DEPTH_TEST);
        }

        if let (Some(pano_draw), Some((atlas, cell, half))) = (&mesh.panorama, pano_atlas) {
            unsafe {
                self.gl.active_texture(glow::TEXTURE0);
                self.gl.bind_texture(glow::TEXTURE_2D, Some(atlas));
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                self.gl.use_program(Some(pano.program.clone()));
                self.gl.uniform_1_i32(pano.atlas.as_ref(), 0);
                self.gl.uniform_1_f32(pano.atlas_cell.as_ref(), cell as f32);
                self.gl.uniform_1_i32(pano.half_atlas.as_ref(), 1);
                // Without a chain the second sampler reads the same atlas and
                // `u_soft` disables the mix, so there is one code path.
                let (half_atlas, half_cell) = match &half {
                    Some((texture, half_cell)) => (texture.clone(), *half_cell),
                    None => (atlas.clone(), cell),
                };
                self.gl.active_texture(glow::TEXTURE1);
                self.gl.bind_texture(glow::TEXTURE_2D, Some(half_atlas));
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MIN_FILTER,
                    glow::LINEAR as i32,
                );
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_MAG_FILTER,
                    glow::LINEAR as i32,
                );
                self.gl
                    .uniform_1_f32(pano.half_cell.as_ref(), half_cell as f32);
                self.gl.uniform_1_f32(
                    pano.soft.as_ref(),
                    if half.is_some() { 1.0 } else { 0.0 },
                );
                self.gl.uniform_2_f32(
                    pano.resolution.as_ref(),
                    mesh.width as f32,
                    mesh.height as f32,
                );
                self.gl
                    .uniform_1_f32(pano.yaw.as_ref(), pano_draw.yaw_degrees.to_radians());
                self.gl.uniform_1_f32(
                    pano.aspect.as_ref(),
                    mesh.width as f32 / mesh.height.max(1) as f32,
                );
                self.gl.uniform_1_f32(
                    pano.tan_half.as_ref(),
                    (pano_draw.fov_degrees.to_radians() * 0.5).tan(),
                );
                self.gl.uniform_1_f32(pano.alpha.as_ref(), pano_draw.alpha);
                self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(pano_vbo.clone()));
                self.gl.enable_vertex_attrib_array(0);
                self.gl.vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, 0, 0);
                self.gl.draw_arrays(glow::TRIANGLES, 0, 3);
            }
        }

        let (vertices, batches) = gl_vertices(mesh);
        if vertices.is_empty() {
            return Ok(());
        }

        unsafe {
            self.gl.enable(glow::BLEND);
            self.gl
                .blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            self.gl.use_program(Some(quad.program.clone()));
            self.gl.uniform_2_f32(
                quad.resolution.as_ref(),
                mesh.width as f32,
                mesh.height as f32,
            );
            self.gl.uniform_1_i32(quad.texture.as_ref(), 0);
            self.gl.active_texture(glow::TEXTURE0);
            self.gl.bind_buffer(glow::ARRAY_BUFFER, Some(quad_vbo.clone()));
            self.gl.buffer_data_u8_slice(
                glow::ARRAY_BUFFER,
                bytemuck::cast_slice(&vertices),
                glow::STREAM_DRAW,
            );
            let stride = 8 * std::mem::size_of::<f32>() as i32;
            self.gl.enable_vertex_attrib_array(0);
            self.gl
                .vertex_attrib_pointer_f32(0, 2, glow::FLOAT, false, stride, 0);
            self.gl.enable_vertex_attrib_array(1);
            self.gl.vertex_attrib_pointer_f32(
                1,
                2,
                glow::FLOAT,
                false,
                stride,
                2 * std::mem::size_of::<f32>() as i32,
            );
            self.gl.enable_vertex_attrib_array(2);
            self.gl.vertex_attrib_pointer_f32(
                2,
                4,
                glow::FLOAT,
                false,
                stride,
                4 * std::mem::size_of::<f32>() as i32,
            );

            for batch in &batches {
                let Some((texture, _, _)) = self.textures.get(&batch.texture) else {
                    continue;
                };
                self.gl.bind_texture(glow::TEXTURE_2D, Some(texture.clone()));
                let filter = match batch.filter {
                    crate::gfx::Filter::Nearest => glow::NEAREST,
                    crate::gfx::Filter::Linear => glow::LINEAR,
                } as i32;
                self.gl
                    .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
                self.gl
                    .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
                // A quad that tiles a texture samples past u/v = 1, and
                // vanilla's texture state repeats rather than clamping.
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_S,
                    glow::REPEAT as i32,
                );
                self.gl.tex_parameter_i32(
                    glow::TEXTURE_2D,
                    glow::TEXTURE_WRAP_T,
                    glow::REPEAT as i32,
                );
                apply_scissor(&self.gl, batch.clip, self.width as i32, self.height as i32);
                self.gl
                    .draw_arrays(glow::TRIANGLES, batch.start as i32, batch.count as i32);
            }
            apply_scissor(&self.gl, None, self.width as i32, self.height as i32);
        }
        Ok(())
    }

    fn render_fixed(&mut self, mesh: &Mesh) {
        let width = self.width;
        let height = self.height;
        let fixed = self.fixed;

        if let Some(pano) = &mesh.panorama {
            self.fixed_panorama(pano);
        }

        unsafe {
            (fixed.matrix_mode)(GL_PROJECTION);
            (fixed.load_identity)();
            if self.gles || fixed.ortho.is_none() {
                if let Some(orthof) = fixed.orthof {
                    (orthof)(0.0, width as f32, height as f32, 0.0, -1.0, 1.0);
                }
            } else if let Some(ortho) = fixed.ortho {
                (ortho)(0.0, width as f64, height as f64, 0.0, -1.0, 1.0);
            }
            (fixed.matrix_mode)(GL_MODELVIEW);
            (fixed.load_identity)();
            self.gl.enable(glow::TEXTURE_2D);
            (fixed.tex_envi)(GL_TEXTURE_ENV, GL_TEXTURE_ENV_MODE, GL_MODULATE);
        }

        if let Err(err) = self.upload_all(mesh) {
            eprintln!("[gl] {err}");
            return;
        }
        let (vertices, batches) = gl_vertices(mesh);
        if vertices.is_empty() {
            return;
        }
        let stride = (8 * std::mem::size_of::<f32>()) as i32;
        unsafe {
            self.gl.enable(glow::BLEND);
            self.gl
                .blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            (fixed.enable_client_state)(GL_VERTEX_ARRAY);
            (fixed.enable_client_state)(GL_TEXTURE_COORD_ARRAY);
            (fixed.enable_client_state)(GL_COLOR_ARRAY);
            let base = vertices.as_ptr() as *const u8;
            (fixed.vertex_pointer)(2, glow::FLOAT, stride, base.cast());
            (fixed.tex_coord_pointer)(
                2,
                glow::FLOAT,
                stride,
                base.add(2 * std::mem::size_of::<f32>()).cast(),
            );
            (fixed.color_pointer)(
                4,
                glow::FLOAT,
                stride,
                base.add(4 * std::mem::size_of::<f32>()).cast(),
            );
            let mut current: Option<(u64, i32)> = None;
            for batch in &batches {
                let Some((texture, _, _)) = self.textures.get(&batch.texture) else {
                    continue;
                };
                let filter = match batch.filter {
                    crate::gfx::Filter::Nearest => glow::NEAREST,
                    crate::gfx::Filter::Linear => glow::LINEAR,
                } as i32;
                if current != Some((batch.texture, filter)) {
                    self.gl.bind_texture(glow::TEXTURE_2D, Some(texture.clone()));
                    self.gl
                        .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, filter);
                    self.gl
                        .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, filter);
                    // Tiling quads sample past u/v = 1; vanilla repeats.
                    self.gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_S,
                        glow::REPEAT as i32,
                    );
                    self.gl.tex_parameter_i32(
                        glow::TEXTURE_2D,
                        glow::TEXTURE_WRAP_T,
                        glow::REPEAT as i32,
                    );
                    current = Some((batch.texture, filter));
                }
                apply_scissor(&self.gl, batch.clip, width as i32, height as i32);
                self.gl
                    .draw_arrays(glow::TRIANGLES, batch.start as i32, batch.count as i32);
            }
            (fixed.disable_client_state)(GL_COLOR_ARRAY);
            (fixed.disable_client_state)(GL_TEXTURE_COORD_ARRAY);
            (fixed.disable_client_state)(GL_VERTEX_ARRAY);
            apply_scissor(&self.gl, None, width as i32, height as i32);
        }
    }

    fn upload_all(&mut self, mesh: &Mesh) -> Result<(), String> {
        for batch in &mesh.batches {
            self.texture_id(&batch.texture)?;
        }
        Ok(())
    }

    /// Draw vanilla's six cube-face quads with the fixed-function pipeline.
    /// This is the same geometry and transform chain the shader backends
    /// implement per pixel.
    fn fixed_panorama(&mut self, pano: &PanoramaDraw) {
        // The fixed-function pipeline can only draw one texture, so the GL 1.x
        // fallback keeps the full-blur level across the whole window.
        let Ok((atlas, cell, _)) = self.upload_atlas(&pano.faces) else {
            return;
        };
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let tan_half = (pano.fov_degrees.to_radians() * 0.5).tan();
        let (near, far) = (0.05f32, 10.0f32);
        let top = near * tan_half;
        let right = top * aspect;

        // Inset by half a texel so linear filtering cannot bleed between
        // atlas cells.
        let half = 0.5 / cell as f32;
        let mut vertices = Vec::with_capacity(36 * 5);
        for (face, quad) in CUBE_FACES.iter().enumerate() {
            let col = (face % 3) as f32;
            let row = (face / 3) as f32;
            for index in [0usize, 1, 2, 0, 2, 3] {
                let (position, uv) = quad[index];
                let u = uv[0].clamp(half, 1.0 - half);
                let v = uv[1].clamp(half, 1.0 - half);
                vertices.extend_from_slice(&[
                    position[0],
                    position[1],
                    position[2],
                    (col + u) / 3.0,
                    (row + v) / 2.0,
                ]);
            }
        }

        let fixed = self.fixed;
        let stride = (5 * std::mem::size_of::<f32>()) as i32;
        unsafe {
            self.gl.enable(glow::TEXTURE_2D);
            self.gl.active_texture(glow::TEXTURE0);
            self.gl.bind_texture(glow::TEXTURE_2D, Some(atlas));
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, glow::LINEAR as i32);
            self.gl
                .tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
            // Every pixel of the view is on exactly one cube face, so the six
            // quads never overlap on screen and need no depth test. Leaving it
            // on made each jittered pass reject fragments already written by
            // an earlier pass, so the accumulation (and the dimming folded
            // into it) varied from face to face.
            self.gl.disable(glow::DEPTH_TEST);
            self.gl.enable(glow::BLEND);
            self.gl
                .blend_func(glow::SRC_ALPHA, glow::ONE_MINUS_SRC_ALPHA);
            self.gl.disable(glow::CULL_FACE);

            (fixed.matrix_mode)(GL_PROJECTION);
            (fixed.load_identity)();
            fixed.set_frustum(-right, right, -top, top, near, far);
            (fixed.matrix_mode)(GL_MODELVIEW);

            (fixed.enable_client_state)(GL_VERTEX_ARRAY);
            (fixed.enable_client_state)(GL_TEXTURE_COORD_ARRAY);
            (fixed.disable_client_state)(GL_COLOR_ARRAY);
            let base = vertices.as_ptr() as *const u8;
            (fixed.vertex_pointer)(3, glow::FLOAT, stride, base.cast());
            (fixed.tex_coord_pointer)(
                2,
                glow::FLOAT,
                stride,
                base.add(3 * std::mem::size_of::<f32>()).cast(),
            );

            for (pass, weight) in PASS_ALPHA.iter().enumerate() {
                let ox = ((pass % 2) as f32 * 0.5 - 0.5) / 256.0;
                let oy = ((pass / 2) as f32 * 0.5 - 0.5) / 256.0;
                (fixed.load_identity)();
                fixed.translate(ox, oy, 0.0);
                fixed.rotate_x(190.0);
                fixed.rotate_y(-pano.yaw_degrees);
                // The brightness belongs to the finished backdrop, not to each
                // accumulation pass. Multiplying it into the pass alpha (as
                // the previous code did) made the four passes converge to
                // `1 - (1 - weight * alpha)^4` instead of `alpha`; putting it
                // in the source colour converges to `alpha * c`, uniformly
                // dimmed. The software and shader paths multiply once at the
                // end.
                fixed.color(pano.alpha, pano.alpha, pano.alpha, *weight);
                self.gl.draw_arrays(glow::TRIANGLES, 0, 36);
            }

            (fixed.disable_client_state)(GL_TEXTURE_COORD_ARRAY);
            (fixed.disable_client_state)(GL_VERTEX_ARRAY);
        }
    }

    /// Delete every uploaded texture and panorama atlas. A resource reload
    /// replaces all textures (each with a new id), so keeping the old uploads
    /// would hold tens of megabytes of dead GL textures per pack change.
    /// Delete uploads whose `Texture` is no longer alive. Every cache entry
    /// keeps a weak reference, so a resource reload only drops the textures it
    /// actually replaced: unchanged art (the panorama faces and the blur
    /// chain, ~54 MB) stays uploaded instead of being deleted and rebuilt.
    pub fn purge_dead_textures(&mut self) {
        let dead: Vec<u64> = self
            .textures
            .iter()
            .filter(|(_, (_, _, weak))| weak.strong_count() == 0)
            .map(|(key, _)| *key)
            .collect();
        unsafe {
            for key in dead {
                if let Some((texture, _, _)) = self.textures.remove(&key) {
                    self.gl.delete_texture(texture);
                }
            }
        }
    }

    fn internal_format(&self) -> i32 {
        if self.gles {
            glow::RGBA as i32
        } else {
            glow::RGBA8 as i32
        }
    }

    /// Pack both blur levels into 3x2 atlases, reusing the previous upload when
    /// the same panorama is drawn again.
    fn upload_atlas(
        &mut self,
        chain: &Arc<PanoramaFaces>,
    ) -> Result<(glow::Texture, u32, Option<(glow::Texture, u32)>), String> {
        let key = chain.cache_key();
        if let Some((cached, texture, cell, half)) = &self.faces {
            if *cached == key {
                return Ok((texture.clone(), *cell, half.clone()));
            }
        }
        let (texture, cell) = self.upload_face_atlas(&chain.faces)?;
        let half = match &chain.half_blur {
            Some(faces) => Some(self.upload_face_atlas(faces)?),
            None => None,
        };
        // Replace the previous chain instead of leaking its textures; a blur
        // regeneration produces a new key every time.
        if let Some((_, old, _, old_half)) = self.faces.take() {
            unsafe {
                self.gl.delete_texture(old);
                if let Some((old_half, _)) = old_half {
                    self.gl.delete_texture(old_half);
                }
            }
        }
        self.faces = Some((key, texture.clone(), cell, half.clone()));
        Ok((texture, cell, half))
    }

    fn upload_face_atlas(
        &mut self,
        faces: &[Arc<Texture>; 6],
    ) -> Result<(glow::Texture, u32), String> {
        let max_texture = unsafe { self.gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) }
            .max(512) as u32;
        let source = faces[0].width as u32;
        let mut cell = source;
        while cell * 3 > max_texture && cell > 1 {
            cell /= 2;
        }
        let atlas_w = cell * 3;
        let atlas_h = cell * 2;
        let mut data = vec![0u8; (atlas_w * atlas_h * 4) as usize];
        for (index, face) in faces.iter().enumerate() {
            let col = (index % 3) as u32;
            let row = (index / 3) as u32;
            for y in 0..cell {
                let sy = (y * face.height / cell).min(face.height - 1);
                for x in 0..cell {
                    let sx = (x * face.width / cell).min(face.width - 1);
                    let pixel = face.data[(sy * face.width + sx) as usize];
                    let offset = (((row * cell + y) * atlas_w + col * cell + x) * 4) as usize;
                    data[offset] = ((pixel >> 16) & 0xFF) as u8;
                    data[offset + 1] = ((pixel >> 8) & 0xFF) as u8;
                    data[offset + 2] = (pixel & 0xFF) as u8;
                    data[offset + 3] = ((pixel >> 24) & 0xFF) as u8;
                }
            }
        }
        let texture = unsafe { self.gl.create_texture()? };
        unsafe {
            self.gl
                .bind_texture(glow::TEXTURE_2D, Some(texture.clone()));
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::LINEAR as i32,
            );
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                self.internal_format(),
                atlas_w as i32,
                atlas_h as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&data)),
            );
        }
        Ok((texture, cell))
    }

    fn texture_id(&mut self, texture: &Arc<Texture>) -> Result<(), String> {
        let key = texture.id;
        if let Some((_, generation, _)) = self.textures.get(&key) {
            if *generation == texture.generation {
                return Ok(());
            }
        }
        let id = self.upload_texture(texture)?;
        if let Some((old, _, _)) = self
            .textures
            .insert(key, (id, texture.generation, Arc::downgrade(texture)))
        {
            unsafe { self.gl.delete_texture(old) };
        }
        Ok(())
    }

    fn upload_texture(&self, texture: &Texture) -> Result<glow::Texture, String> {
        let pot_w = texture.width.next_power_of_two();
        let pot_h = texture.height.next_power_of_two();
        let mut padded = vec![0u8; (pot_w * pot_h * 4) as usize];
        let source = texture.rgba_bytes();
        for y in 0..texture.height as usize {
            let src = y * texture.width as usize * 4;
            let dst = y * pot_w as usize * 4;
            let len = texture.width as usize * 4;
            padded[dst..dst + len].copy_from_slice(&source[src..src + len]);
        }
        let id = unsafe { self.gl.create_texture()? };
        unsafe {
            self.gl.bind_texture(glow::TEXTURE_2D, Some(id.clone()));
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_S,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_WRAP_T,
                glow::CLAMP_TO_EDGE as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MIN_FILTER,
                glow::NEAREST as i32,
            );
            self.gl.tex_parameter_i32(
                glow::TEXTURE_2D,
                glow::TEXTURE_MAG_FILTER,
                glow::NEAREST as i32,
            );
            self.gl.tex_image_2d(
                glow::TEXTURE_2D,
                0,
                self.internal_format(),
                pot_w as i32,
                pot_h as i32,
                0,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelUnpackData::Slice(Some(&padded)),
            );
        }
        Ok(id)
    }

    fn gl_capture(&mut self, width: i32, height: i32) {
        let mut raw = vec![0u8; (width * height * 4) as usize];
        unsafe {
            self.gl.pixel_store_i32(glow::PACK_ALIGNMENT, 1);
            self.gl.read_pixels(
                0,
                0,
                width,
                height,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut raw)),
            );
        }
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in (0..height).rev() {
            for x in 0..width {
                let i = ((y * width + x) * 4) as usize;
                pixels.push(
                    0xFF00_0000
                        | ((raw[i] as u32) << 16)
                        | ((raw[i + 1] as u32) << 8)
                        | raw[i + 2] as u32,
                );
            }
        }
        self.capture = Some(pixels);
    }
}

const PASS_ALPHA: [f32; 4] = [1.0, 127.0 / 255.0, 85.0 / 255.0, 63.0 / 255.0];

/// Vanilla `CubeMap` quad layout: face order and UVs taken from the
/// decompiled quads (images are sampled top-down, so `v` is used directly).
const CUBE_FACES: [[([f32; 3], [f32; 2]); 4]; 6] = [
    // +Z
    [
        ([-1.0, -1.0, 1.0], [0.0, 0.0]),
        ([1.0, -1.0, 1.0], [1.0, 0.0]),
        ([1.0, 1.0, 1.0], [1.0, 1.0]),
        ([-1.0, 1.0, 1.0], [0.0, 1.0]),
    ],
    // +X
    [
        ([1.0, -1.0, -1.0], [1.0, 0.0]),
        ([1.0, -1.0, 1.0], [0.0, 0.0]),
        ([1.0, 1.0, 1.0], [0.0, 1.0]),
        ([1.0, 1.0, -1.0], [1.0, 1.0]),
    ],
    // -Z
    [
        ([-1.0, -1.0, -1.0], [1.0, 0.0]),
        ([1.0, -1.0, -1.0], [0.0, 0.0]),
        ([1.0, 1.0, -1.0], [0.0, 1.0]),
        ([-1.0, 1.0, -1.0], [1.0, 1.0]),
    ],
    // -X
    [
        ([-1.0, -1.0, 1.0], [1.0, 0.0]),
        ([-1.0, -1.0, -1.0], [0.0, 0.0]),
        ([-1.0, 1.0, -1.0], [0.0, 1.0]),
        ([-1.0, 1.0, 1.0], [1.0, 1.0]),
    ],
    // -Y
    [
        ([-1.0, -1.0, 1.0], [0.0, 1.0]),
        ([1.0, -1.0, 1.0], [1.0, 1.0]),
        ([1.0, -1.0, -1.0], [1.0, 0.0]),
        ([-1.0, -1.0, -1.0], [0.0, 0.0]),
    ],
    // +Y
    [
        ([-1.0, 1.0, -1.0], [0.0, 1.0]),
        ([1.0, 1.0, -1.0], [1.0, 1.0]),
        ([1.0, 1.0, 1.0], [1.0, 0.0]),
        ([-1.0, 1.0, 1.0], [0.0, 0.0]),
    ],
];

struct GlBatch {
    /// `Texture::id`, not the `Arc` address: addresses are reused after a
    /// resource reload and would map a new texture onto a stale upload.
    texture: u64,
    filter: crate::gfx::Filter,
    clip: Option<Clip>,
    start: u32,
    count: u32,
}

fn apply_scissor(gl: &glow::Context, clip: Option<Clip>, width: i32, height: i32) {
    unsafe {
        match clip {
            Some(rect) => {
                let x = rect.x.clamp(0, width);
                let y = rect.y.clamp(0, height);
                let w = rect.w.min(width - x).max(0);
                let h = rect.h.min(height - y).max(0);
                gl.enable(glow::SCISSOR_TEST);
                gl.scissor(x, height - y - h, w, h);
            }
            None => gl.disable(glow::SCISSOR_TEST),
        }
    }
}

/// Flatten the mesh into interleaved GL vertices, scaling UVs onto the padded
/// power-of-two textures. Batch vertex ranges stay valid because batches are
/// appended in their original order.
fn gl_vertices(mesh: &Mesh) -> (Vec<f32>, Vec<GlBatch>) {
    let mut out = Vec::with_capacity(mesh.vertices.len() * 8);
    let mut batches = Vec::with_capacity(mesh.batches.len());
    for batch in &mesh.batches {
        let texture = &batch.texture;
        let width = texture.width as f32;
        let height = texture.height as f32;
        let pot_w = texture.width.next_power_of_two() as f32;
        let pot_h = texture.height.next_power_of_two() as f32;
        let su = width / pot_w;
        let sv = height / pot_h;
        let start = out.len() / 8;
        for Vertex {
            position,
            uv,
            color,
        } in &mesh.vertices[batch.start as usize..(batch.start + batch.count) as usize]
        {
            out.extend_from_slice(&[
                position[0],
                position[1],
                uv[0] * su,
                uv[1] * sv,
                color[0],
                color[1],
                color[2],
                color[3],
            ]);
        }
        batches.push(GlBatch {
            texture: texture.id,
            filter: batch.filter,
            clip: batch.clip,
            start: start as u32,
            count: batch.count,
        });
    }
    (out, batches)
}

fn parse_version(version: &str) -> Option<(u32, u32)> {
    let start = version.find(|c: char| c.is_ascii_digit())?;
    let mut parts = version[start..].split_whitespace().next()?.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().and_then(|part| {
        part.chars()
            .take_while(|c| c.is_ascii_digit())
            .collect::<String>()
            .parse()
            .ok()
    })?;
    Some((major, minor))
}

fn display_preference() -> DisplayApiPreference {
    #[cfg(windows)]
    {
        DisplayApiPreference::Wgl(None)
    }
    #[cfg(target_os = "macos")]
    {
        DisplayApiPreference::Cgl
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        DisplayApiPreference::EglThenGlx(Box::new(|_hook| {}))
    }
}

fn compile_shader(gl: &glow::Context, kind: u32, source: &str) -> Result<glow::Shader, String> {
    let source = source.trim_start();
    unsafe {
        let shader = gl.create_shader(kind)?;
        gl.shader_source(shader, source);
        gl.compile_shader(shader);
        if !gl.get_shader_compile_status(shader) {
            let log = gl.get_shader_info_log(shader);
            gl.delete_shader(shader);
            return Err(log);
        }
        Ok(shader)
    }
}

fn link_program(
    gl: &glow::Context,
    vertex_source: &str,
    fragment_source: &str,
    attributes: &[&str],
) -> Result<glow::Program, String> {
    unsafe {
        let vertex = compile_shader(gl, glow::VERTEX_SHADER, vertex_source)?;
        let fragment = compile_shader(gl, glow::FRAGMENT_SHADER, fragment_source)?;
        let program = gl.create_program()?;
        gl.attach_shader(program.clone(), vertex);
        gl.attach_shader(program.clone(), fragment);
        for (index, name) in attributes.iter().enumerate() {
            gl.bind_attrib_location(program.clone(), index as u32, name);
        }
        gl.link_program(program.clone());
        gl.delete_shader(vertex);
        gl.delete_shader(fragment);
        if !gl.get_program_link_status(program.clone()) {
            let log = gl.get_program_info_log(program.clone());
            gl.delete_program(program);
            return Err(log);
        }
        Ok(program)
    }
}
