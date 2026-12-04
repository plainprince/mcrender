//! Backend selection and presentation dispatch.

use std::num::NonZeroU32;
use std::sync::Arc;

use softbuffer::{Context, Surface};
use winit::window::Window;

use crate::gfx::gl_backend::GlSurface;
use crate::gfx::software::Software;
use crate::gfx::wgpu_backend::WgpuSurface;
use crate::gfx::{auto_order, BackendKind, Frame};

pub enum Renderer {
    Software {
        software: Software,
        _context: Context<Arc<Window>>,
        surface: Surface<Arc<Window>, Arc<Window>>,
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
        let context = Context::new(window.clone()).map_err(|err| err.to_string())?;
        let surface =
            Surface::new(&context, window.clone()).map_err(|err| err.to_string())?;
        Ok(Self::Software {
            software: Software::new(width, height),
            _context: context,
            surface,
        })
    }

    fn wgpu(window: &Arc<Window>, backends: wgpu::Backends) -> Result<Self, String> {
        Ok(Self::Wgpu(WgpuSurface::new(window.clone(), backends)?))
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

    /// Present the last drawn frame, for backends that draw and present in
    /// separate calls.
    pub fn present(&mut self) -> Result<(), String> {
        match self {
            Self::Software { .. } | Self::Wgpu(_) => Ok(()),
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
        if let Self::Gl(surface) = self {
            surface.begin_capture();
        }
    }

    /// Grab the last presented frame, when the backend can read it back.
    pub fn take_capture(&mut self) -> Option<Vec<u32>> {
        match self {
            Self::Software { software, .. } => Some(software.pixels().to_vec()),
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
                software, surface, ..
            } => {
                software.render(frame);
                let (Some(width), Some(height)) = (
                    NonZeroU32::new(frame.width.max(1)),
                    NonZeroU32::new(frame.height.max(1)),
                ) else {
                    return Err("zero-sized frame".into());
                };
                surface.resize(width, height).map_err(|err| err.to_string())?;
                let mut buffer = surface.buffer_mut().map_err(|err| err.to_string())?;
                for (dst, src) in buffer.iter_mut().zip(software.pixels().iter()) {
                    *dst = *src & 0x00FF_FFFF;
                }
                buffer.present().map_err(|err| err.to_string())?;
                Ok(())
            }
            Self::Wgpu(surface) => surface.render(frame),
            Self::Gl(surface) => surface.render(frame),
        }
    }
}

