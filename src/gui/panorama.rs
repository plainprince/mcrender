//! The rotating panorama behind the title screen.
//!
//! Mirrors vanilla `PanoramaRenderer` + `CubeMap`: an 85 degree perspective
//! view of a six-face cube, rotated 190 degrees about X, with four jittered
//! accumulation passes (alpha 255, 127, 85 and 63) that produce the soft
//! look of the menu background.

use std::sync::Arc;


use crate::assets::Texture;
use crate::canvas::Canvas;
use crate::gfx::PanoramaFaces;
use crate::gui::background;

/// Vanilla's panorama projection.
pub const DEFAULT_FOV_DEGREES: f32 = 85.0;
/// Degrees per second at 100 % (vanilla's `panoramaSpeed` default of 1.0).
/// `PanoramaRenderer` adds `0.1 * panoramaSpeed` to the spin every tick, so a
/// second of ticks turns the cube by `20 * 0.1 = 2` degrees.
pub const YAW_SPEED: f32 = 2.0;

const PASS_ALPHA: [f32; 4] = [1.0, 127.0 / 255.0, 85.0 / 255.0, 63.0 / 255.0];

/// 2x2 stratified subpixel offsets used by the menu backdrop. Each output
/// pixel averages four samples, so rotating the panorama cannot drop a
/// different set of texels into each low-resolution pixel every frame.
const BACKDROP_JITTER: [(f32, f32); 4] = [
    (-0.25, -0.25),
    (0.25, -0.25),
    (-0.25, 0.25),
    (0.25, 0.25),
];

pub struct Panorama {
    pub faces: Arc<PanoramaFaces>,
    pub yaw_degrees: f32,
    /// Rotation speed in degrees per second (0..=20).
    pub speed: f32,
}

impl Panorama {
    pub fn new(faces: Arc<PanoramaFaces>) -> Self {
        Self {
            faces,
            yaw_degrees: 0.0,
            speed: YAW_SPEED,
        }
    }

    pub fn update(&mut self, dt_seconds: f64) {
        self.yaw_degrees = (self.yaw_degrees + dt_seconds as f32 * self.speed) % 360.0;
    }

    pub fn set_speed(&mut self, speed: f32) {
        self.speed = speed;
    }

    pub fn set_faces(&mut self, faces: Arc<PanoramaFaces>) {
        self.faces = faces;
    }

    pub fn set_time(&mut self, seconds: f64) {
        self.yaw_degrees = (seconds as f32 * self.speed) % 360.0;
    }
}

/// CPU cubemap sampling, used by the software backend and the GL 1.x fallback.
pub fn render_into(
    canvas: &mut Canvas,
    faces: &PanoramaFaces,
    yaw_degrees: f32,
    alpha: f32,
    fov_degrees: f32,
) {
    let aspect = canvas.width as f32 / canvas.height.max(1) as f32;
    render_into_aspect(
        canvas,
        faces,
        yaw_degrees,
        alpha,
        fov_degrees,
        aspect,
    );
}

/// Same as [`render_into`], but with an explicit projection aspect. The menu
/// backdrop renders into a power-of-two canvas that is later stretched to the
/// screen, so it needs the screen's aspect rather than the canvas'.
pub fn render_into_aspect(
    canvas: &mut Canvas,
    faces: &PanoramaFaces,
    yaw_degrees: f32,
    alpha: f32,
    fov_degrees: f32,
    aspect: f32,
) {
    render_into_aspect_passes(
        canvas,
        faces,
        yaw_degrees,
        alpha,
        fov_degrees,
        aspect,
        PASS_ALPHA.len(),
    );
}

fn render_into_aspect_passes(
    canvas: &mut Canvas,
    faces: &PanoramaFaces,
    yaw_degrees: f32,
    alpha: f32,
    fov_degrees: f32,
    aspect: f32,
    passes: usize,
) {
    let width = canvas.width as usize;
    let height = canvas.height as usize;
    if width == 0 || height == 0 || alpha <= 0.0 {
        return;
    }
    let threads = panorama_workers(height);
    if threads <= 1 {
        render_rows(
            &mut canvas.pixels,
            width,
            0,
            height,
            faces,
            yaw_degrees,
            alpha,
            fov_degrees,
            aspect,
            passes,
        );
        return;
    }
    // Every output pixel is independent and written exactly once, so the
    // panorama can be split into row bands. Per-pixel math is untouched, so
    // the result stays bit-identical to the single-threaded reference.
    let band = height.div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (index, chunk) in canvas.pixels.chunks_mut(band * width).enumerate() {
            let y_start = index * band;
            scope.spawn(move || {
                render_rows(
                    chunk, width, y_start, height, faces, yaw_degrees, alpha, fov_degrees, aspect,
                    passes,
                );
            });
        }
    });
}

/// Bands below this many rows are cheaper to render inline than to hand to a
/// worker thread.
const MIN_ROWS_PER_WORKER: usize = 16;

fn panorama_workers(height: usize) -> usize {
    // One band per core: the work is a pure per-pixel map, so every core the
    // process can get shortens the backdrop by its share.
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(height / MIN_ROWS_PER_WORKER)
        .max(1)
}

#[allow(clippy::too_many_arguments)]
fn render_rows(
    pixels: &mut [u32],
    stride: usize,
    y_start: usize,
    height: usize,
    faces: &PanoramaFaces,
    yaw_degrees: f32,
    alpha: f32,
    fov_degrees: f32,
    aspect: f32,
    passes: usize,
) {
    let width = stride as f32;
    let height = height as f32;
    let tan_half = (fov_degrees.to_radians() * 0.5).tan();

    let (sin_yaw, cos_yaw) = yaw_degrees.to_radians().sin_cos();
    let (sin_pitch, cos_pitch) = (-190.0f32).to_radians().sin_cos();
    let sample_at = |view_x: f32, view_y: f32| -> [f32; 3] {
        let y = view_y * cos_pitch + sin_pitch;
        let z = view_y * sin_pitch - cos_pitch;
        let x = view_x * cos_yaw + z * sin_yaw;
        let z = -view_x * sin_yaw + z * cos_yaw;
        let centre = sample_cube(&faces.faces, [x, y, z]);
        // Same per-pixel level choice as the GPU shaders: pixels near the edge
        // of the window span less arc, so they take more of the half-blur
        // level. See `background::half_blur_weight`.
        let Some(half) = &faces.half_blur else {
            return centre;
        };
        let edge = 1.0 - background::half_blur_weight(view_x, view_y);
        let soft = sample_cube(half, [x, y, z]);
        std::array::from_fn(|channel| centre[channel] + (soft[channel] - centre[channel]) * edge)
    };

    for (local, row) in pixels.chunks_mut(stride).enumerate() {
        let py = y_start + local;
        let ndc_y = 1.0 - 2.0 * (py as f32 + 0.5) / height;
        for (px, out) in row.iter_mut().enumerate() {
            let ndc_x = 2.0 * (px as f32 + 0.5) / width - 1.0;
            let mut rgb = [0.0f32; 3];

            for (pass, weight) in PASS_ALPHA.iter().take(passes).enumerate() {
                // Subpixel offsets in *canvas* pixels, like vanilla's cubemap
                // jitter. They must be scaled by the canvas size: the old
                // fixed 1/256 view-space offset was smaller than a thousandth
                // of a pixel, so every pass sampled the same point and the
                // backdrop shimmered while the panorama rotated.
                let (offset_x, offset_y) = match pass % 4 {
                    0 => (-0.25, -0.25),
                    1 => (0.25, -0.25),
                    2 => (-0.25, 0.25),
                    _ => (0.25, 0.25),
                };
                let ndc_x = ndc_x + offset_x * 2.0 / width;
                let ndc_y = ndc_y + offset_y * 2.0 / height;

                let view_x = ndc_x * aspect * tan_half;
                let view_y = ndc_y * tan_half;
                let sample = sample_at(view_x, view_y);
                for channel in 0..3 {
                    rgb[channel] = rgb[channel] * (1.0 - weight) + sample[channel] * weight;
                }
            }

            let r = (rgb[0] * 255.0 * alpha).round().clamp(0.0, 255.0) as u32;
            let g = (rgb[1] * 255.0 * alpha).round().clamp(0.0, 255.0) as u32;
            let b = (rgb[2] * 255.0 * alpha).round().clamp(0.0, 255.0) as u32;
            *out = 0xFF00_0000 | (r << 16) | (g << 8) | b;
        }
    }
}

pub(crate) fn sample_cube(faces: &[Arc<Texture>; 6], direction: [f32; 3]) -> [f32; 3] {
    let (face, u, v) = cube_coords(direction);
    let rgb = faces[face].sample_uv(u, v);
    [rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0]
}

pub(crate) fn cube_coords(direction: [f32; 3]) -> (usize, f32, f32) {
    let [x, y, z] = direction;
    let ax = x.abs();
    let ay = y.abs();
    let az = z.abs();

    let (face, u, v) = if az >= ax && az >= ay {
        if z > 0.0 {
            (0, x / az * 0.5 + 0.5, y / az * 0.5 + 0.5)
        } else {
            (2, -x / az * 0.5 + 0.5, y / az * 0.5 + 0.5)
        }
    } else if ax >= ay {
        if x > 0.0 {
            (1, 0.5 - z / ax * 0.5, y / ax * 0.5 + 0.5)
        } else {
            (3, z / ax * 0.5 + 0.5, y / ax * 0.5 + 0.5)
        }
    } else if y > 0.0 {
        (5, x / ay * 0.5 + 0.5, 0.5 - z / ay * 0.5)
    } else {
        (4, x / ay * 0.5 + 0.5, 0.5 + z / ay * 0.5)
    };

    // Minecraft draws the cube as six quads whose UVs put the image's top row
    // at the cube's bottom edge, so `v` already matches the top-down sampler.
    (face, u, v)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{render_into, render_rows, PanoramaFaces, PASS_ALPHA};
    use crate::assets::Texture;
    use crate::canvas::Canvas;

    fn textured(seed: u32) -> Arc<Texture> {
        let width = 16;
        let height = 16;
        let data = (0..width * height)
            .map(|index| {
                let r = (index as u32 * 7 + seed) & 0xFF;
                let g = (index as u32 * 13 + seed * 3) & 0xFF;
                let b = (index as u32 * 29 + seed * 5) & 0xFF;
                0xFF00_0000 | (r << 16) | (g << 8) | b
            })
            .collect();
        Arc::new(Texture::new(width, height, data))
    }

    /// The row bands are independent and write each pixel exactly once, so a
    /// multithreaded panorama must be bit-identical to the single-threaded
    /// loop. Both blur levels are sampled here.
    #[test]
    fn parallel_bands_match_single_threaded_rows() {
        let faces = Arc::new(PanoramaFaces {
            faces: [
                textured(0),
                textured(1),
                textured(2),
                textured(3),
                textured(4),
                textured(5),
            ],
            half_blur: Some([
                textured(10),
                textured(11),
                textured(12),
                textured(13),
                textured(14),
                textured(15),
            ]),
        });
        let (width, height) = (97u32, 61u32);
        let mut parallel = Canvas::new(width, height);
        render_into(&mut parallel, &faces, 37.0, 1.0, 85.0);

        let mut reference = Canvas::new(width, height);
        render_rows(
            &mut reference.pixels,
            width as usize,
            0,
            height as usize,
            &faces,
            37.0,
            1.0,
            85.0,
            width as f32 / height as f32,
            PASS_ALPHA.len(),
        );
        assert_eq!(parallel.pixels, reference.pixels);
    }
}
