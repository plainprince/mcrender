//! Reference software backend. Also drives `--screenshot` and is the fallback
//! when no GPU API can be initialised.
//!
//! It rasterises the same shared `Mesh` every GPU backend consumes, so the
//! reference cannot drift from the hardware paths.

use crate::assets::Texture;
use crate::canvas::{Canvas, WHITE};
use crate::gfx::mesh::{Mesh, Vertex};
use crate::gfx::{Clip, Filter, Frame};
use crate::gui::panorama;

pub struct Software {
    pub canvas: Canvas,
    /// Shared geometry for the current frame, kept between frames so its
    /// vertex and batch buffers are reused.
    mesh: Mesh,
}

impl Software {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            canvas: Canvas::new(width.max(1), height.max(1)),
            mesh: Mesh::empty(),
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if self.canvas.width != width || self.canvas.height != height {
            self.canvas = Canvas::new(width.max(1), height.max(1));
        }
    }

    pub fn render(&mut self, frame: &Frame) {
        self.resize(frame.width, frame.height);
        self.canvas.clear(0xFF00_0000);
        self.mesh.rebuild(frame);
        if let Some(pano) = &self.mesh.panorama {
            panorama::render_into(
                &mut self.canvas,
                &pano.faces,
                pano.yaw_degrees,
                pano.alpha,
                pano.fov_degrees,
            );
        }
        draw_mesh(&mut self.canvas, &self.mesh);
    }

    pub fn pixels(&self) -> &[u32] {
        &self.canvas.pixels
    }
}

fn draw_mesh(canvas: &mut Canvas, mesh: &Mesh) {
    for batch in &mesh.batches {
        let start = batch.start as usize;
        let end = start + batch.count as usize;
        let vertices = &mesh.vertices[start..end];
        // Quads are six vertices: [tl, tr, br, tl, br, bl]. The shared
        // diagonal is drawn by the first triangle only, so translucent pixels
        // on it are not blended twice.
        for quad in vertices.chunks_exact(6) {
            raster_triangle(
                canvas,
                [quad[0], quad[1], quad[2]],
                &batch.texture,
                batch.filter,
                batch.clip,
                true,
            );
            raster_triangle(
                canvas,
                [quad[3], quad[4], quad[5]],
                &batch.texture,
                batch.filter,
                batch.clip,
                false,
            );
        }
    }
}

fn raster_triangle(
    canvas: &mut Canvas,
    triangle: [Vertex; 3],
    texture: &Texture,
    filter: Filter,
    clip: Option<Clip>,
    inclusive: bool,
) {
    let p = [
        triangle[0].position,
        triangle[1].position,
        triangle[2].position,
    ];
    let area = (p[1][0] - p[0][0]) * (p[2][1] - p[0][1])
        - (p[1][1] - p[0][1]) * (p[2][0] - p[0][0]);
    if area.abs() < 1e-6 {
        return;
    }
    let sign = area.signum();

    let mut min_x = p.iter().map(|q| q[0]).fold(f32::INFINITY, f32::min).floor() as i32;
    let mut max_x = p
        .iter()
        .map(|q| q[0])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32;
    let mut min_y = p.iter().map(|q| q[1]).fold(f32::INFINITY, f32::min).floor() as i32;
    let mut max_y = p
        .iter()
        .map(|q| q[1])
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil() as i32;
    if let Some(clip) = clip {
        min_x = min_x.max(clip.x);
        max_x = max_x.min(clip.x + clip.w);
        min_y = min_y.max(clip.y);
        max_y = max_y.min(clip.y + clip.h);
    }

    let clamp = |value: f32| {
        if inclusive {
            value >= 0.0
        } else {
            value > 0.0
        }
    };

    for y in min_y..max_y {
        for x in min_x..max_x {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let w0 = sign
                * ((p[2][0] - p[1][0]) * (py - p[1][1])
                    - (p[2][1] - p[1][1]) * (px - p[1][0]));
            let w1 = sign
                * ((p[0][0] - p[2][0]) * (py - p[2][1])
                    - (p[0][1] - p[2][1]) * (px - p[2][0]));
            let w2 = sign
                * ((p[1][0] - p[0][0]) * (py - p[0][1])
                    - (p[1][1] - p[0][1]) * (px - p[0][0]));
            if !clamp(w0) || !clamp(w1) || !clamp(w2) {
                continue;
            }
            let inv = 1.0 / (w0 + w1 + w2);
            let mut uv = [0.0f32; 2];
            let mut tint = [0.0f32; 4];
            for channel in 0..2 {
                uv[channel] = (w0 * triangle[0].uv[channel]
                    + w1 * triangle[1].uv[channel]
                    + w2 * triangle[2].uv[channel])
                    * inv;
            }
            for channel in 0..4 {
                tint[channel] = (w0 * triangle[0].color[channel]
                    + w1 * triangle[1].color[channel]
                    + w2 * triangle[2].color[channel])
                    * inv;
            }
            if tint[3] <= 0.0 {
                continue;
            }

            // Texture coordinates wrap, like the REPEAT addressing the GL and
            // wgpu backends use: tiled backgrounds sample past u/v = 1.
            let (r, g, b, a) = match filter {
                Filter::Nearest => {
                    let tx = (uv[0] * texture.width as f32).floor() as i32;
                    let ty = (uv[1] * texture.height as f32).floor() as i32;
                    texture.texel(
                        tx.rem_euclid(texture.width as i32),
                        ty.rem_euclid(texture.height as i32),
                    )
                }
                Filter::Linear => texture.bilinear_texel_repeat(
                    uv[0] * texture.width as f32 - 0.5,
                    uv[1] * texture.height as f32 - 0.5,
                ),
            };
            let alpha = (a * tint[3]).round().clamp(0.0, 255.0) as u32;
            if alpha == 0 {
                continue;
            }
            let color = (alpha << 24)
                | (((r * tint[0]).round().clamp(0.0, 255.0) as u32) << 16)
                | (((g * tint[1]).round().clamp(0.0, 255.0) as u32) << 8)
                | ((b * tint[2]).round().clamp(0.0, 255.0) as u32);
            canvas.blend_pixel(x, y, color);
        }
    }
}

pub fn white_texture() -> Texture {
    Texture::new(1, 1, vec![WHITE])
}
