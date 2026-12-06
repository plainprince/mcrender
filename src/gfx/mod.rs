//! Backend-agnostic 2D draw list.
//!
//! The GUI only ever emits textured quads and a panorama command. Every
//! backend (software, OpenGL 1/2/3/4, Vulkan, DirectX 12) consumes the same
//! list, so screens are written once.

pub mod gl_backend;
pub mod mesh;
pub mod present;
pub mod renderer;
pub mod software;
pub mod wgpu_backend;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum BackendKind {
    Auto,
    Software,
    Vulkan,
    Dx12,
    Metal,
    Gl,
    Gl4,
    Gl3,
    Gl2,
    Gl1,
}

impl BackendKind {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value.trim() {
            "auto" => Ok(Self::Auto),
            "software" | "cpu" | "soft" => Ok(Self::Software),
            "vulkan" | "vk" => Ok(Self::Vulkan),
            "d3d12" | "dx12" | "directx" | "directx12" => Ok(Self::Dx12),
            "metal" => Ok(Self::Metal),
            "gl" | "opengl" | "gpu" => Ok(Self::Gl),
            "gl4" | "opengl4" | "gl4.6" => Ok(Self::Gl4),
            "gl3" | "opengl3" | "gl3.3" => Ok(Self::Gl3),
            "gl2" | "opengl2" | "gl2.1" => Ok(Self::Gl2),
            "gl1" | "opengl1" | "gl1.2" => {
                if gl1_available() {
                    Ok(Self::Gl1)
                } else {
                    // Apple's driver only exposes the deprecated
                    // fixed-function profile through legacy bindings that do
                    // not work here, so there is nothing to fall back to.
                    Err("OpenGL 1.x is not supported on macOS".into())
                }
            }
            other => Err(format!(
                "unknown backend `{other}` (auto, software, vulkan, d3d12, metal, gl, gl4, gl3, gl2, gl1)"
            )),
        }
    }

    /// Parse an `options.txt` value, falling back to Auto for anything unknown.
    pub fn from_key(value: &str) -> Self {
        Self::parse(value).unwrap_or(Self::Auto)
    }

    /// Value written to `options.txt` and used in the disabled-backend list.
    pub fn as_key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Software => "software",
            Self::Vulkan => "vulkan",
            Self::Dx12 => "d3d12",
            Self::Metal => "metal",
            Self::Gl => "gl",
            Self::Gl4 => "gl4",
            Self::Gl3 => "gl3",
            Self::Gl2 => "gl2",
            Self::Gl1 => "gl1",
        }
    }

    /// Human-readable name for the Video Settings cycle button.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto",
            Self::Software => "Software",
            Self::Vulkan => "Vulkan",
            Self::Dx12 => "Direct3D 12",
            Self::Metal => "Metal",
            Self::Gl => "OpenGL (auto)",
            Self::Gl4 => "OpenGL 4.6",
            Self::Gl3 => "OpenGL 3.3",
            Self::Gl2 => "OpenGL 2.1",
            Self::Gl1 => "OpenGL 1.x (fixed)",
        }
    }

    /// Backends offered by the Video Settings cycle, in platform order, minus
    /// the ones that failed to start before. Every OpenGL generation is a
    /// separate choice: fixed-function GL 1.x is much slower than the
    /// programmable paths and must never be picked implicitly when the player
    /// selected something newer. Apple's GL 1.x path does not work at all and
    /// is not offered there (see [`gl1_available`]).
    pub fn visible_choices(disabled: &[String]) -> Vec<Self> {
        let mut choices = vec![Self::Auto];
        // Platform-native wgpu backends first.
        for kind in auto_order() {
            let is_gl = matches!(
                kind,
                Self::Gl | Self::Gl4 | Self::Gl3 | Self::Gl2 | Self::Gl1
            );
            if kind != Self::Software && !is_gl && !choices.contains(&kind) {
                choices.push(kind);
            }
        }
        for kind in [Self::Gl4, Self::Gl3, Self::Gl2, Self::Gl1] {
            if kind == Self::Gl1 && !gl1_available() {
                continue;
            }
            if !choices.contains(&kind) {
                choices.push(kind);
            }
        }
        if !choices.contains(&Self::Software) {
            choices.push(Self::Software);
        }
        choices.retain(|kind| {
            *kind == Self::Auto || !disabled.iter().any(|entry| entry == kind.as_key())
        });
        choices
    }
}

/// Give the window's `NSView` back the drawing path it has in a fresh run:
/// no layer, and not layer-backed.
///
/// wgpu's macOS surface does not own the view's layer. `raw-window-metal`
/// installs a `CAMetalLayer` as the view's layer and leaves it attached for the
/// window's whole lifetime, and a layer-hosting view stops drawing through
/// AppKit's normal path. An OpenGL context that attaches to that view next
/// swaps into a surface nothing composites (the window keeps the last Metal
/// frame and never updates again), and CGL can block in `flushBuffer` waiting
/// for a swap the window server will not complete - a hang with the process
/// still alive. Resetting the view is what makes a GL context work after a
/// Metal session; the next wgpu backend installs a fresh layer of its own.
///
/// Only called on the main thread, where every backend switch runs.
#[cfg(target_os = "macos")]
pub fn detach_view_layer(window: &winit::window::Window) {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: `ns_view` is this window's live view, and winit only hands the
    // handle out on the main thread. `setLayer:` and `setWantsLayer:` are plain
    // AppKit accessors; a null layer is the documented way to remove a view's
    // layer, and `wantsLayer: NO` takes the view back out of layer-hosting mode.
    unsafe {
        let view = handle.ns_view.as_ptr().cast::<AnyObject>();
        let _: () = msg_send![view, setLayer: std::ptr::null_mut::<AnyObject>()];
        let _: () = msg_send![view, setWantsLayer: Bool::NO];
    }
}

/// Whether fixed-function OpenGL 1.x can be offered at all. Apple's driver is
/// broken for it, so macOS never lists, parses or falls back to it.
pub const fn gl1_available() -> bool {
    !cfg!(target_os = "macos")
}

/// Preferred order for `--backend auto` on this platform. The versioned GL
/// entries are tried explicitly (never the generic `Gl` fallback), and the
/// fixed-function 1.x path is excluded so auto cannot land on it silently.
/// Pick `gl1` in Video Settings or with `--backend gl1` to opt in.
pub fn auto_order() -> Vec<BackendKind> {
    if cfg!(windows) {
        vec![
            BackendKind::Dx12,
            BackendKind::Vulkan,
            BackendKind::Gl4,
            BackendKind::Gl3,
            BackendKind::Gl2,
            BackendKind::Software,
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            BackendKind::Metal,
            BackendKind::Gl4,
            BackendKind::Gl3,
            BackendKind::Gl2,
            BackendKind::Software,
        ]
    } else {
        vec![
            BackendKind::Vulkan,
            BackendKind::Gl4,
            BackendKind::Gl3,
            BackendKind::Gl2,
            BackendKind::Software,
        ]
    }
}

use std::sync::Arc;

use crate::assets::Texture;
use crate::gui::Rect;

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{auto_order, gl1_available, BackendKind, Command, Frame, Painter};
    use crate::assets::Texture;
    use crate::gui::Rect;

    #[test]
    fn nine_slice_keeps_both_slider_handle_edges() {
        let texture = Arc::new(Texture::new(200, 60, vec![0xFFFF_FFFF; 200 * 60]));
        let mut frame = Frame::new(64, 64, 1);
        {
            let mut painter = Painter::new(&mut frame);
            // The 8 px handle uses 20x4 slice borders, which vanilla clamps to
            // 4 px each side. Both the left 0..4 and right 196..200 texels must
            // be drawn; scaling a 20 px border into 4 px erased the bevels.
            painter.nine_slice(
                &texture,
                Rect::new(0, 0, 8, 20),
                0.0,
                40.0,
                200,
                20,
                20,
                4,
                0xFFFF_FFFF,
            );
        }
        let quads = frame
            .commands
            .iter()
            .find_map(|command| match command {
                Command::Quads(quads) => Some(quads),
                _ => None,
            })
            .expect("nine-slice quads");
        let left = quads
            .iter()
            .find(|quad| quad.corners[0][0] == 0.0 && quad.corners[1][0] == 4.0)
            .expect("left handle border");
        let right = quads
            .iter()
            .find(|quad| quad.corners[0][0] == 4.0 && quad.corners[1][0] == 8.0)
            .expect("right handle border");
        assert_eq!(left.uv[0][0], 0.0);
        assert_eq!(left.uv[1][0], 4.0 / 200.0);
        assert_eq!(right.uv[0][0], 196.0 / 200.0);
        assert_eq!(right.uv[1][0], 1.0);
    }

    #[test]
    fn video_settings_lists_every_gl_generation() {
        let choices = BackendKind::visible_choices(&[]);
        for kind in [BackendKind::Gl4, BackendKind::Gl3, BackendKind::Gl2] {
            assert!(choices.contains(&kind), "{kind:?} missing from {choices:?}");
        }
        // Apple's fixed-function path is broken, so it is not a choice there.
        assert_eq!(
            choices.contains(&BackendKind::Gl1),
            gl1_available(),
            "gl1 in {choices:?}"
        );
        // The generic wrapper would hide which version actually runs, and can
        // fall through to fixed function.
        assert!(!choices.contains(&BackendKind::Gl));
        assert_eq!(BackendKind::Gl1.label(), "OpenGL 1.x (fixed)");
        assert_eq!(BackendKind::parse("gl1").is_ok(), gl1_available());
    }

    #[test]
    fn auto_never_selects_fixed_function() {
        let order = auto_order();
        assert!(!order.contains(&BackendKind::Gl1));
        assert!(!order.contains(&BackendKind::Gl));
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Filter {
    Nearest,
    Linear,
}

/// Scissor rectangle in device pixels. Clipped quads keep their geometry, so
/// lists can be rendered once and scrolled by moving the clip.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Clip {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Clip {
    pub fn intersect(self, other: Clip) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = (self.x + self.w).min(other.x + other.w);
        let bottom = (self.y + self.h).min(other.y + other.h);
        Self {
            x,
            y,
            w: (right - x).max(0),
            h: (bottom - y).max(0),
        }
    }
}

#[derive(Clone)]
pub struct Quad {
    pub texture: Arc<Texture>,
    /// GUI-space corners, clockwise from the top-left.
    pub corners: [[f32; 2]; 4],
    /// Normalised texture coordinates matching `corners`.
    pub uv: [[f32; 2]; 4],
    pub color: u32,
    pub filter: Filter,
    pub clip: Option<Clip>,
}

pub struct PanoramaFaces {
    /// The blur the centre of the view needs; the sharp panorama when no blur
    /// is selected.
    pub faces: [Arc<Texture>; 6],
    /// Half that blur, mixed in towards the edges of the window so the blur
    /// stays constant in screen pixels. `None` for a sharp panorama.
    pub half_blur: Option<[Arc<Texture>; 6]>,
}

impl PanoramaFaces {
    /// Identity for backend upload caches. Derived from the texture ids, which
    /// are unique per decode, so a new panorama or a new blur level never
    /// inherits the upload of the cubemap it replaced (a freed `Arc` address
    /// can be reused by the allocator).
    pub fn cache_key(&self) -> u64 {
        let mut key = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |id: u64| {
            key ^= id;
            key = key.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for face in &self.faces {
            mix(face.id);
        }
        for face in self.half_blur.iter().flatten() {
            mix(face.id);
        }
        key
    }
}

pub enum Command {
    Panorama {
        faces: Arc<PanoramaFaces>,
        yaw_degrees: f32,
        alpha: f32,
        fov_degrees: f32,
    },
    Quads(Vec<Quad>),
}

pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub scale: i32,
    pub commands: Vec<Command>,
    /// Quad lists from a previous frame, reused by [`Frame::reset`]. A menu
    /// frame flushes a batch at every clip change, so recycling them keeps a
    /// steady-state frame from allocating on every flush.
    pub(crate) quad_pool: Vec<Vec<Quad>>,
}

impl Frame {
    pub fn new(width: u32, height: u32, scale: i32) -> Self {
        Self {
            width,
            height,
            scale,
            commands: Vec::with_capacity(16),
            quad_pool: Vec::new(),
        }
    }

    /// Start over with a new size, recycling the old commands' quad vectors
    /// instead of dropping them.
    pub fn reset(&mut self, width: u32, height: u32, scale: i32) {
        self.width = width;
        self.height = height;
        self.scale = scale;
        while let Some(command) = self.commands.pop() {
            if let Command::Quads(mut quads) = command {
                quads.clear();
                if self.quad_pool.len() < 64 {
                    self.quad_pool.push(quads);
                }
            }
        }
    }
}

/// Builds a frame in GUI coordinates, scaling to device pixels on the way.
pub struct Painter<'a> {
    frame: &'a mut Frame,
    scale: f32,
    batch: Vec<Quad>,
    clips: Vec<Rect>,
}

impl<'a> Painter<'a> {
    pub fn new(frame: &'a mut Frame) -> Self {
        let scale = frame.scale as f32;
        Self {
            frame,
            scale,
            batch: Vec::with_capacity(64),
            clips: Vec::with_capacity(4),
        }
    }

    /// Restrict following quads to `rect` (GUI coordinates). Nested clips are
    /// intersected; `pop_clip` removes the innermost one.
    pub fn push_clip(&mut self, rect: Rect) {
        self.flush();
        self.clips.push(rect);
    }

    pub fn pop_clip(&mut self) {
        self.flush();
        self.clips.pop();
    }

    fn device_clip(&self) -> Option<Clip> {
        let mut rect: Option<Rect> = None;
        for clip in &self.clips {
            rect = Some(match rect {
                None => *clip,
                Some(current) => {
                    let x = current.x.max(clip.x);
                    let y = current.y.max(clip.y);
                    let right = (current.x + current.w).min(clip.x + clip.w);
                    let bottom = (current.y + current.h).min(clip.y + clip.h);
                    Rect::new(x, y, (right - x).max(0), (bottom - y).max(0))
                }
            });
        }
        rect.map(|rect| Clip {
            x: (rect.x as f32 * self.scale).round() as i32,
            y: (rect.y as f32 * self.scale).round() as i32,
            w: (rect.w as f32 * self.scale).round() as i32,
            h: (rect.h as f32 * self.scale).round() as i32,
        })
    }

    pub fn scale(&self) -> i32 {
        self.scale as i32
    }

    pub fn panorama(
        &mut self,
        faces: Arc<PanoramaFaces>,
        yaw_degrees: f32,
        alpha: f32,
        fov_degrees: f32,
    ) {
        self.flush();
        self.frame.commands.push(Command::Panorama {
            faces,
            yaw_degrees,
            alpha,
            fov_degrees,
        });
    }

    /// Axis-aligned textured rect. `src` is `[u, v, width, height]` in texels.
    pub fn rect(
        &mut self,
        texture: &Arc<Texture>,
        rect: Rect,
        src: [f32; 4],
        color: u32,
        filter: Filter,
    ) {
        let corners = [
            [rect.x as f32, rect.y as f32],
            [(rect.x + rect.w) as f32, rect.y as f32],
            [(rect.x + rect.w) as f32, (rect.y + rect.h) as f32],
            [rect.x as f32, (rect.y + rect.h) as f32],
        ];
        let w = texture.width as f32;
        let h = texture.height as f32;
        let u0 = src[0] / w;
        let v0 = src[1] / h;
        let u1 = (src[0] + src[2]) / w;
        let v1 = (src[1] + src[3]) / h;
        self.textured(
            texture,
            corners,
            [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
            color,
            filter,
        );
    }

    /// Arbitrary quad with GUI-space corners and normalised UVs.
    pub fn textured(
        &mut self,
        texture: &Arc<Texture>,
        corners: [[f32; 2]; 4],
        uv: [[f32; 2]; 4],
        color: u32,
        filter: Filter,
    ) {
        let s = self.scale;
        let mut scaled = [[0.0f32; 2]; 4];
        for (i, c) in corners.iter().enumerate() {
            scaled[i] = [c[0] * s, c[1] * s];
        }
        self.batch.push(Quad {
            texture: texture.clone(),
            corners: scaled,
            uv,
            color,
            filter,
            clip: self.device_clip(),
        });
    }

    pub fn fill(&mut self, white: &Arc<Texture>, rect: Rect, color: u32) {
        self.rect(white, rect, [0.0, 0.0, 1.0, 1.0], color, Filter::Nearest);
    }

    /// Vanilla button nine-slice: source borders 20x4, scaled to the target.
    pub fn nine_slice(
        &mut self,
        texture: &Arc<Texture>,
        rect: Rect,
        u: f32,
        v: f32,
        uw: u32,
        vh: u32,
        border_x: u32,
        border_y: u32,
        color: u32,
    ) {
        // Vanilla first clamps each border to half the destination, then crops
        // that many source texels at each edge. Scaling the *unclamped* 20 px
        // border (as this used to) squeezed the 8 px slider handle's 1 px
        // bevels out of existence, so the knob lost its right side.
        let left = border_x.min((rect.w as u32) / 2) as i32;
        let right = left;
        let top = border_y.min((rect.h as u32) / 2) as i32;
        let bottom = top;
        let mid_w = rect.w - left - right;
        let mid_h = rect.h - top - bottom;
        let src_mid_w = uw.saturating_sub(left as u32 * 2) as f32;
        let src_mid_h = vh.saturating_sub(top as u32 * 2) as f32;

        let cols = [
            (rect.x, left, u, left as f32),
            (rect.x + left, mid_w, u + left as f32, src_mid_w),
            (
                rect.x + left + mid_w,
                right,
                u + uw as f32 - right as f32,
                right as f32,
            ),
        ];
        let rows = [
            (rect.y, top, v, top as f32),
            (rect.y + top, mid_h, v + top as f32, src_mid_h),
            (
                rect.y + top + mid_h,
                bottom,
                v + vh as f32 - bottom as f32,
                bottom as f32,
            ),
        ];

        for &(cy, ch, sy, sh) in &rows {
            for &(cx, cw, sx, sw) in &cols {
                if cw > 0 && ch > 0 && sw > 0.0 && sh > 0.0 {
                    self.rect(
                        texture,
                        Rect::new(cx, cy, cw, ch),
                        [sx, sy, sw, sh],
                        color,
                        Filter::Nearest,
                    );
                }
            }
        }
    }

    pub fn flush(&mut self) {
        if self.batch.is_empty() {
            return;
        }
        // Swap in a recycled vector so the finished batch can be handed to the
        // backend without losing the next batch's capacity to a fresh `Vec`.
        let recycled = self.frame.quad_pool.pop().unwrap_or_default();
        let batch = std::mem::replace(&mut self.batch, recycled);
        self.frame.commands.push(Command::Quads(batch));
    }
}

impl Drop for Painter<'_> {
    fn drop(&mut self) {
        self.flush();
    }
}
