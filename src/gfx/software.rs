//! Reference software backend. Also drives `--screenshot` and is the fallback
//! when no GPU API can be initialised.
//!
//! It rasterises the same shared `Mesh` every GPU backend consumes, so the
//! reference cannot drift from the hardware paths.

use crate::assets::Texture;
use crate::canvas::{blend, Canvas, WHITE};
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

    /// Move the finished frame out so it can be presented without a copy.
    pub fn take_pixels(&mut self) -> Vec<u32> {
        self.canvas.take_pixels()
    }

    /// Rasterise the next frame into a recycled pixel buffer.
    pub fn adopt_pixels(&mut self, pixels: Vec<u32>) {
        self.canvas.adopt_pixels(pixels);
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

/// Fill one triangle.
///
/// The edge functions are affine in the pixel centre, so each row evaluates
/// them once and then only adds a constant x step; the same holds for the
/// interpolated UVs and tint. `w0 + w1 + w2` is the triangle's area, so the
/// barycentric normalisation is a constant that is folded into the
/// interpolants up front. What is left in the inner loop is adds, three sign
/// tests, one texture fetch and one blend.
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
    // The canvas bounds belong to the clip as well. Folding them into the
    // pixel range lets the loop index the frame buffer directly, without a
    // bounds check for every pixel.
    let (width, height) = (canvas.width as i32, canvas.height as i32);
    let min_x = min_x.max(0);
    let min_y = min_y.max(0);
    let max_x = max_x.min(width);
    let max_y = max_y.min(height);
    if min_x >= max_x || min_y >= max_y {
        return;
    }

    // Edge function gradients: (d/dx, d/dy) for w0, w1, w2.
    let edges = [
        [sign * -(p[2][1] - p[1][1]), sign * (p[2][0] - p[1][0])],
        [sign * -(p[0][1] - p[2][1]), sign * (p[0][0] - p[2][0])],
        [sign * -(p[1][1] - p[0][1]), sign * (p[1][0] - p[0][0])],
    ];
    // `w0 + w1 + w2` is the triangle's (signed) area, so its reciprocal is the
    // constant barycentric normalisation.
    let inv = 1.0 / area.abs();
    let uvs = [triangle[0].uv, triangle[1].uv, triangle[2].uv];
    let tints = [triangle[0].color, triangle[1].color, triangle[2].color];
    // Interpolants scaled by `inv`: value(x) = base + step * (x - min_x).
    let mut uv_base = [0.0f32; 2];
    let mut uv_step = [0.0f32; 2];
    for channel in 0..2 {
        uv_step[channel] = (uvs[0][channel] * edges[0][0]
            + uvs[1][channel] * edges[1][0]
            + uvs[2][channel] * edges[2][0])
            * inv;
    }
    let mut tint_base = [0.0f32; 4];
    let mut tint_step = [0.0f32; 4];
    for channel in 0..4 {
        tint_step[channel] = (tints[0][channel] * edges[0][0]
            + tints[1][channel] * edges[1][0]
            + tints[2][channel] * edges[2][0])
            * inv;
    }

    let pixels = &mut canvas.pixels;
    let stride = canvas.width as usize;
    let tex_width = texture.width as f32;
    let tex_height = texture.height as f32;
    let tex_wrap_x = texture.width as i32;
    let tex_wrap_y = texture.height as i32;

    for y in min_y..max_y {
        let py = y as f32 + 0.5;
        let px = min_x as f32 + 0.5;
        let mut w = [
            sign * ((p[2][0] - p[1][0]) * (py - p[1][1]) - (p[2][1] - p[1][1]) * (px - p[1][0])),
            sign * ((p[0][0] - p[2][0]) * (py - p[2][1]) - (p[0][1] - p[2][1]) * (px - p[2][0])),
            sign * ((p[1][0] - p[0][0]) * (py - p[0][1]) - (p[1][1] - p[0][1]) * (px - p[0][0])),
        ];
        for channel in 0..2 {
            uv_base[channel] = (w[0] * uvs[0][channel] + w[1] * uvs[1][channel]
                + w[2] * uvs[2][channel])
                * inv;
        }
        for channel in 0..4 {
            tint_base[channel] = (w[0] * tints[0][channel] + w[1] * tints[1][channel]
                + w[2] * tints[2][channel])
                * inv;
        }
        let mut uv = uv_base;
        let mut tint = tint_base;
        let row = &mut pixels[y as usize * stride..(y as usize + 1) * stride];
        for x in min_x..max_x {
            let inside = if inclusive {
                w[0] >= 0.0 && w[1] >= 0.0 && w[2] >= 0.0
            } else {
                w[0] > 0.0 && w[1] > 0.0 && w[2] > 0.0
            };
            w[0] += edges[0][0];
            w[1] += edges[1][0];
            w[2] += edges[2][0];
            let (u, v) = (uv[0], uv[1]);
            let (alpha_tint, r_tint, g_tint, b_tint) = (tint[3], tint[0], tint[1], tint[2]);
            for channel in 0..2 {
                uv[channel] += uv_step[channel];
            }
            for channel in 0..4 {
                tint[channel] += tint_step[channel];
            }
            if !inside || alpha_tint <= 0.0 {
                continue;
            }

            // Texture coordinates wrap, like the REPEAT addressing the GL and
            // wgpu backends use: tiled backgrounds sample past u/v = 1.
            let (r, g, b, a) = match filter {
                Filter::Nearest => {
                    let tx = ((u * tex_width).floor() as i32).rem_euclid(tex_wrap_x);
                    let ty = ((v * tex_height).floor() as i32).rem_euclid(tex_wrap_y);
                    texture.texel(tx, ty)
                }
                Filter::Linear => {
                    texture.bilinear_texel_repeat(u * tex_width - 0.5, v * tex_height - 0.5)
                }
            };
            let alpha = (a * alpha_tint).round().clamp(0.0, 255.0) as u32;
            if alpha == 0 {
                continue;
            }
            let color = (alpha << 24)
                | (((r * r_tint).round().clamp(0.0, 255.0) as u32) << 16)
                | (((g * g_tint).round().clamp(0.0, 255.0) as u32) << 8)
                | ((b * b_tint).round().clamp(0.0, 255.0) as u32);
            let index = x as usize;
            row[index] = blend(row[index], color);
        }
    }
}

pub fn white_texture() -> Texture {
    Texture::new(1, 1, vec![WHITE])
}
