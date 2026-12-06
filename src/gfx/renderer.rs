//! Backend selection and presentation dispatch.

use std::sync::Arc;

use winit::window::Window;

use crate::gfx::gl_backend::GlSurface;
use crate::gfx::present::PresentWorker;
use crate::gfx::software::Software;
use crate::gfx::wgpu_backend::WgpuSurface;
use crate::gfx::{auto_order, BackendKind, Frame};

pub enum Renderer {
    Software {
        software: Software,
        /// Owns the softbuffer surface on its own thread, so a present that
        /// blocks on the display server never stalls the frame loop.
        presenter: PresentWorker,
        capture: Option<Vec<u32>>,
        capture_armed: bool,
    },
    Wgpu(WgpuSurface),
    Gl(GlSurface),
}

impl Renderer {
    /// Create the requested backend, skipping `disabled` candidates. Auto
    /// walks the platform order; an explicit backend is only tried once.
    /// Returns the renderer and the backend that actually started.
    pub fn create_with_fallback(
        window: &Arc<Window>,
        width: u32,
        height: u32,
        requested: BackendKind,
        disabled: &[String],
    ) -> Result<(Self, BackendKind), String> {
        let candidates: Vec<BackendKind> = if requested == BackendKind::Auto {
            auto_order()
        } else {
            vec![requested]
        };
        let mut errors = Vec::new();
        for candidate in candidates {
            if disabled.iter().any(|entry| entry == candidate.as_key()) {
                errors.push(format!("{candidate:?}: disabled after a failed start"));
                continue;
            }
            match Self::create_explicit(candidate, window, width, height) {
                Ok(renderer) => return Ok((renderer, candidate)),
                Err(err) => errors.push(format!("{candidate:?}: {err}")),
            }
        }
        Err(errors.join("\n"))
    }

    fn create_explicit(
        kind: BackendKind,
        window: &Arc<Window>,
        width: u32,
        height: u32,
    ) -> Result<Self, String> {
        match kind {
            BackendKind::Auto => Err("auto is not a concrete backend".into()),
            BackendKind::Software => Self::software(window, width, height),
            BackendKind::Vulkan => Self::wgpu(window, wgpu::Backends::VULKAN),
            BackendKind::Dx12 => Self::wgpu(window, wgpu::Backends::DX12),
            BackendKind::Metal => Self::wgpu(window, wgpu::Backends::METAL),
            BackendKind::Gl => Self::gl(window, BackendKind::Gl),
            BackendKind::Gl4 => Self::gl(window, BackendKind::Gl4),
            BackendKind::Gl3 => Self::gl(window, BackendKind::Gl3),
            BackendKind::Gl2 => Self::gl(window, BackendKind::Gl2),
            BackendKind::Gl1 => Self::gl(window, BackendKind::Gl1),
        }
    }

    fn gl(window: &Arc<Window>, kind: BackendKind) -> Result<Self, String> {
        Ok(Self::Gl(GlSurface::new(window.clone(), kind)?))
    }

    fn software(window: &Arc<Window>, width: u32, height: u32) -> Result<Self, String> {
        Ok(Self::Software {
            software: Software::new(width, height),
            presenter: PresentWorker::new(window.clone(), width, height)?,
            capture: None,
            capture_armed: false,
        })
    }

    fn wgpu(window: &Arc<Window>, backends: wgpu::Backends) -> Result<Self, String> {
        Ok(Self::Wgpu(WgpuSurface::new(window.clone(), backends)?))
    }

    /// Tear the current context down before another backend takes the window.
    ///
    /// A switch has to leave no backend context behind: a live wgpu device and
    /// a fresh GL context (or the reverse) cannot sensibly share a window, and
    /// every retained context costs its driver's memory. `WgpuSurface` drops
    /// its surface and destroys its device explicitly, and both GPU backends
    /// reset the window's view on macOS (wgpu leaves its `CAMetalLayer`
    /// attached, and a view left layer-hosting is what wedges a GL context
    /// that takes over). The GL surface makes its context not current, then
    /// drops surface, context and display in that order.
    pub fn release(self) {
        match self {
            Self::Software { presenter, .. } => drop(presenter),
            Self::Wgpu(surface) => surface.release(),
            Self::Gl(surface) => surface.release(),
        }
    }

    /// Drop cached GPU textures. Sprite sheets and the ten GUI textures are
    /// re-uploaded lazily on the next frame, so this is only worth doing when
    /// the texture set itself changed: a resource reload replaces every
    /// texture, and the old uploads would otherwise stay resident forever.
    pub fn purge_textures(&mut self) {
        match self {
            Self::Software { .. } => {}
            Self::Wgpu(surface) => surface.purge_dead_textures(),
            Self::Gl(surface) => surface.purge_dead_textures(),
        }
    }

    pub fn set_vsync(&mut self, enabled: bool) -> Result<(), String> {
        match self {
            Self::Software { .. } => Ok(()),
            Self::Wgpu(surface) => surface.set_vsync(enabled),
            Self::Gl(surface) => surface.set_vsync(enabled),
        }
    }

    /// Present the last drawn frame. Every windowed backend draws and presents
    /// in separate calls, so the frame loop never waits on the display server;
    /// the software backend has already handed its pixels to the presenter
    /// thread by the time `render` returns.
    pub fn present(&mut self) -> Result<(), String> {
        match self {
            Self::Software { .. } => Ok(()),
            Self::Wgpu(surface) => surface.present(),
            Self::Gl(surface) => surface.present(),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::Software { .. } => "software",
            Self::Wgpu(surface) => surface.name(),
            Self::Gl(surface) => surface.name(),
        }
    }

    /// Ask the backend to keep this frame for `take_capture`. OpenGL has to
    /// read the framebuffer back, which is a stall, so it only does that for
    /// the requested frame.
    pub fn begin_capture(&mut self) {
        match self {
            Self::Software { capture_armed, .. } => *capture_armed = true,
            Self::Wgpu(_) => {}
            Self::Gl(surface) => surface.begin_capture(),
        }
    }

    /// Grab the last presented frame, when the backend can read it back.
    pub fn take_capture(&mut self) -> Option<Vec<u32>> {
        match self {
            // Copied while the frame was still the raster target, so the
            // capture is exact even though the pixels have been handed on.
            Self::Software { capture, .. } => capture.take(),
            Self::Wgpu(_) => None,
            Self::Gl(surface) => surface.take_capture(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) -> Result<(), String> {
        match self {
            Self::Software { software, .. } => {
                software.resize(width, height);
                Ok(())
            }
            Self::Wgpu(surface) => {
                surface.resize(width, height);
                Ok(())
            }
            Self::Gl(surface) => {
                surface.resize(width, height);
                Ok(())
            }
        }
    }

    pub fn render(&mut self, frame: &Frame) -> Result<(), String> {
        match self {
            Self::Software {
                software,
                presenter,
                capture,
                capture_armed,
            } => {
                software.render(frame);
                if std::mem::take(capture_armed) {
                    *capture = Some(software.pixels().to_vec());
                }
                // Hand the finished pixels to the presenter and take a
                // recycled buffer for the next frame, so rasterising frame
                // N+1 starts while frame N is still on its way to the display
                // server. The two buffers never overlap.
                let next = presenter.buffer(frame.width, frame.height);
                let pixels = software.take_pixels();
                software.adopt_pixels(next);
                presenter.submit(pixels, frame.width, frame.height);
                Ok(())
            }
            Self::Wgpu(surface) => surface.render(frame),
            Self::Gl(surface) => surface.render(frame),
        }
    }
}

