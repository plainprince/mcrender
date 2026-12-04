//! Backend-agnostic mesh built from a `Frame`.
//!
//! Every backend consumes this structure, so quad layout, batching, tinting
//! and UV handling are implemented once. Backends only upload textures and
//! submit triangles (or sample them, for the software path).

use std::sync::Arc;

use crate::assets::Texture;
use crate::gfx::{Clip, Command, Filter, Frame, PanoramaFaces};

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 2],
    pub uv: [f32; 2],
    pub color: [f32; 4],
}

pub struct Batch {
    pub texture: Arc<Texture>,
    pub filter: Filter,
    pub clip: Option<Clip>,
    pub start: u32,
    pub count: u32,
}

pub struct PanoramaDraw {
    pub faces: Arc<PanoramaFaces>,
    pub yaw_degrees: f32,
    pub alpha: f32,
    pub fov_degrees: f32,
}

pub struct Mesh {
    pub width: u32,
    pub height: u32,
    pub vertices: Vec<Vertex>,
    /// Consecutive quads with the same texture and filter, six vertices each.
    pub batches: Vec<Batch>,
    pub panorama: Option<PanoramaDraw>,
}

impl Default for Mesh {
    fn default() -> Self {
        Self::empty()
    }
}

impl Mesh {
    pub fn empty() -> Self {
        Self {
            width: 0,
            height: 0,
            vertices: Vec::new(),
            batches: Vec::new(),
            panorama: None,
        }
    }

    /// Rebuild this mesh from a frame, keeping the vertex and batch buffers so
    /// a steady-state frame does not allocate.
    pub fn rebuild(&mut self, frame: &Frame) {
        self.width = frame.width;
        self.height = frame.height;
        self.vertices.clear();
        self.batches.clear();
        self.panorama = None;
        let vertices = &mut self.vertices;
        let batches = &mut self.batches;
        let panorama = &mut self.panorama;

        for command in &frame.commands {
            match command {
                Command::Panorama {
                    faces,
                    yaw_degrees,
                    alpha,
                    fov_degrees,
                } => {
                    *panorama = Some(PanoramaDraw {
                        faces: faces.clone(),
                        yaw_degrees: *yaw_degrees,
                        alpha: *alpha,
                        fov_degrees: *fov_degrees,
                    });
                }
                Command::Quads(quads) => {
                    for quad in quads {
                        let color = [
                            ((quad.color >> 16) & 0xFF) as f32 / 255.0,
                            ((quad.color >> 8) & 0xFF) as f32 / 255.0,
                            (quad.color & 0xFF) as f32 / 255.0,
                            ((quad.color >> 24) & 0xFF) as f32 / 255.0,
                        ];
                        let start = vertices.len() as u32;
                        for index in [0usize, 1, 2, 0, 2, 3] {
                            vertices.push(Vertex {
                                position: quad.corners[index],
                                uv: quad.uv[index],
                                color,
                            });
                        }
                        match batches.last_mut() {
                            Some(last)
                                if Arc::ptr_eq(&last.texture, &quad.texture)
                                    && last.filter == quad.filter
                                    && last.clip == quad.clip =>
                            {
                                last.count += 6;
                            }
                            _ => batches.push(Batch {
                                texture: quad.texture.clone(),
                                filter: quad.filter,
                                clip: quad.clip,
                                start,
                                count: 6,
                            }),
                        }
                    }
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.vertices.is_empty() && self.panorama.is_none()
    }
}
