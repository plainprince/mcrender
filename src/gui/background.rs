//! Full-resolution, angularly uniform blur for the menu panorama.
//!
//! The blur is baked into the cubemap rather than applied to the framebuffer,
//! so it has to be rotation-invariant: the whole filter is defined on the
//! sphere, never in screen pixels.
//!
//! Blurring each cube face in face-UV space looks uneven: a cube texel covers
//! a smaller solid angle at the centre of a face than near its edges, so the
//! same texel radius blurs much harder in the middle of the screen than at
//! its borders. This module resamples the cube map to a 4096x2048
//! equirectangular image (11.4 pixels per degree, the same angular density as
//! the 1024-pixel faces), runs three box passes there with horizontal wrap,
//! and converts the result back to six cube faces. Rows are evenly spaced in
//! latitude but not in longitude (a longitude texel spans only
//! `cos(latitude)` as much arc), so the horizontal window widens towards the
//! poles and the radius stays constant in degrees over the whole sphere.
//!
//! This is angular extent filtering (Isidoro, "Cube Map Filtering", SIGGRAPH
//! 2005: the filter extent is a constant solid angle rather than a texel or
//! screen-pixel footprint).
//!
//! A perspective view is not uniform in angle, though. A pixel at the edge of
//! the window spans only `1 / sqrt(1 + r*r)` as much arc as a pixel at the
//! centre (`r` is the view-space offset in units of `tan(fov/2)`), so one
//! angular blur looks up to 2.1 times as strong in the corners of an 85 degree
//! view as in the middle. Vanilla blurs the rendered image in screen space, so
//! its backdrop is equally soft everywhere; a per-frame post-process is far too
//! expensive for a menu that never changes depth. This module bakes a *chain*
//! instead: the full blur and half the blur. The panorama shaders pick between
//! them per pixel with [`half_blur_weight`], which is a prefiltered environment
//! map sampled with a per-pixel filter size (Kautz, Vazquez, Heidrich and
//! Seidel, "Pre-Filtered Environment Maps", 2002 - the same
//! roughness-to-level scheme every renderer uses for glossy reflections). The
//! blend is closed form and costs one extra texture fetch per sample.
//!
//! The GPU rotates the chain for free; there is no screen-space downscale and
//! no per-frame CPU work.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use crate::assets::Texture;
use crate::gui::panorama;

/// 4096/360 = 11.38 pixels per degree, matching a 1024-pixel face (1024/90).
const EQUIRECT_WIDTH: u32 = 4096;
const EQUIRECT_HEIGHT: u32 = 2048;
/// Blur radius in *screen* pixels at 0 % and 100 %.
const BLUR_SIGMA_MIN: f32 = 2.0;
const BLUR_SIGMA_MAX: f32 = 14.0;

/// Convert the menu blur percentage into an angular blur radius in pixels of
/// the equirectangular buffer. The blur is angular, so it looks the same at
/// every window size and every point on the sphere.
pub fn sigma_texels(
    blur: i32,
    fov_degrees: f32,
    framebuffer_width: u32,
    framebuffer_height: u32,
    _face_width: u32,
) -> f32 {
    let sigma_screen = sigma_screen(blur);
    let aspect = framebuffer_width as f32 / framebuffer_height.max(1) as f32;
    let hfov = 2.0 * (aspect * (fov_degrees.to_radians() * 0.5).tan()).atan();
    let sigma_degrees = sigma_screen * hfov.to_degrees() / framebuffer_width.max(1) as f32;
    sigma_degrees * EQUIRECT_WIDTH as f32 / 360.0
}

/// Blur radius at the centre of the view, in screen pixels.
pub fn sigma_screen(blur: i32) -> f32 {
    let t = blur.clamp(0, 100) as f32 / 100.0;
    BLUR_SIGMA_MIN + (BLUR_SIGMA_MAX - BLUR_SIGMA_MIN) * t
}

/// Stable fingerprint of the source faces. The disk cache uses it so an
/// edited resource pack cannot reuse faces from the previous textures.
pub fn source_hash(faces: &[Arc<Texture>; 6]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for face in faces {
        for &pixel in &face.data {
            hash ^= pixel as u64;
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    hash
}

const CACHE_MAGIC: &[u8; 8] = b"MCBLUR02";

pub fn cache_path(dir: &std::path::Path, key: (u32, u32, i32, i32, u64)) -> std::path::PathBuf {
    dir.join(format!(
        "blur-{:016x}-{}x{}-fov{}-b{}.bin",
        key.4, key.0, key.1, key.2, key.3
    ))
}

/// Read cached blur levels written by [`save_cache`].
pub fn load_cache(path: &std::path::Path, face_width: u32) -> Option<BlurLevels> {
    let (centre_width, edge_width) = level_widths(face_width);
    let bytes = std::fs::read(path).ok()?;
    let header = 16usize;
    let centre_len = (centre_width * centre_width) as usize;
    let edge_len = (edge_width * edge_width) as usize;
    if bytes.len() != header + 6 * (centre_len + edge_len) * 4 || &bytes[..8] != CACHE_MAGIC {
        return None;
    }
    let width = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    let edge = u32::from_le_bytes(bytes[12..16].try_into().ok()?);
    if width != centre_width || edge != edge_width {
        return None;
    }
    let mut offset = header;
    let mut read_faces = |width: u32, len: usize| -> Option<[Texture; 6]> {
        // Build each pixel vector before constructing the texture: a `Texture`
        // is accounted for the pixels it is given, so filling it afterwards
        // would leave that bookkeeping (and the memory chart) wrong.
        let mut faces = Vec::with_capacity(6);
        for _ in 0..6 {
            let mut data = Vec::with_capacity(len);
            for _ in 0..len {
                let pixel = u32::from_le_bytes(bytes[offset..offset + 4].try_into().ok()?);
                data.push(pixel);
                offset += 4;
            }
            faces.push(Texture::new(width, width, data));
        }
        Some(faces.try_into().ok()?)
    };
    Some(BlurLevels {
        centre: read_faces(centre_width, centre_len)?,
        edge: read_faces(edge_width, edge_len)?,
    })
}

/// Write the blur levels for the next launch. Called on the worker thread,
/// after the result has already been published to the renderer.
pub fn save_cache(
    path: &std::path::Path,
    centre: &[Arc<Texture>; 6],
    edge: &[Arc<Texture>; 6],
) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|err| format!("{}: {err}", parent.display()))?;
    }
    let mut bytes = Vec::with_capacity(16
        + 6 * (centre[0].data.len() + edge[0].data.len()) * 4);
    bytes.extend_from_slice(CACHE_MAGIC);
    bytes.extend_from_slice(&centre[0].width.to_le_bytes());
    bytes.extend_from_slice(&edge[0].width.to_le_bytes());
    for face in centre.iter().chain(edge.iter()) {
        for &pixel in &face.data {
            bytes.extend_from_slice(&pixel.to_le_bytes());
        }
    }
    // Write-and-rename so a process killed mid-write cannot leave a truncated
    // file that the next launch has to reject and recompute.
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    if let Err(err) = std::fs::write(&temp, bytes) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("{}: {err}", temp.display()));
    }
    if let Err(err) = std::fs::rename(&temp, path) {
        let _ = std::fs::remove_file(&temp);
        return Err(format!("{}: {err}", path.display()));
    }
    Ok(())
}

/// Keep this many baked blur files on disk. One file is ~30 MB and covers a
/// single window size, FOV and blur level, so an unbounded folder reached
/// 1.5 GB from ordinary window resizing.
pub const BLUR_CACHE_FILES: usize = 4;

/// Delete all but the `keep` most recently written blur files in `dir`.
/// Write-and-rename temporaries left behind by a killed run are removed too,
/// so an interrupted blur cannot keep a 30 MB file forever.
/// Returns how many files were removed.
pub fn prune_cache(dir: &std::path::Path, keep: usize) -> usize {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut files: Vec<(std::time::SystemTime, std::path::PathBuf)> = Vec::new();
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if !name.starts_with("blur-") {
            continue;
        }
        if name.contains(".tmp-") {
            let modified = entry.metadata().and_then(|m| m.modified()).ok();
            if temporary_is_stale(&path, modified) && std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
            continue;
        }
        if !name.ends_with(".bin") {
            continue;
        }
        if let Some(modified) = entry.metadata().and_then(|m| m.modified()).ok() {
            files.push((modified, path));
        }
    }
    if files.len() > keep {
        files.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, path) in files.into_iter().skip(keep) {
            if std::fs::remove_file(&path).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

/// Whether a `blur-*.tmp-*` file is a leftover rather than a write that is
/// still running. `save_cache` names the temporary after its process, so on
/// Linux a nonexistent process means nobody can finish that rename.
fn temporary_is_stale(
    #[cfg_attr(not(target_os = "linux"), allow(unused_variables))] path: &std::path::Path,
    modified: Option<std::time::SystemTime>,
) -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Some(pid) = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.rsplit_once(".tmp-"))
            .and_then(|(_, pid)| pid.parse::<u32>().ok())
        {
            return pid != std::process::id()
                && !std::path::Path::new(&format!("/proc/{pid}")).exists();
        }
    }
    // Without a process table, only remove a temporary that has been around
    // long enough that no writer can still be using it.
    modified
        .and_then(|modified| modified.elapsed().ok())
        .map(|age| age.as_secs() > 3600)
        .unwrap_or(false)
}

/// A baked blur chain: two cubemaps whose angular blur differs by a factor of
/// two. See [`half_blur_weight`] for how the shaders mix them.
pub struct BlurLevels {
    /// The blur the centre of the view needs.
    pub centre: [Texture; 6],
    /// Half that blur, used toward the edges of the window. Kept at the source
    /// face width: it is the sharper of the two, and a magnified perspective
    /// view shows its texels at their largest near the window borders.
    pub edge: [Texture; 6],
}

/// Width of the centre level's faces. The half-blur level keeps the source
/// width; the centre level can be smaller because it carries twice the blur.
pub fn level_widths(face_width: u32) -> (u32, u32) {
    ((face_width / 2).max(128), face_width)
}

/// Weight of the *centre* level at a screen point. `x` and `y` are view-space
/// coordinates, `ndc * tan(fov/2)` with the aspect applied to `x`.
///
/// A pixel at that point spans `1 / sqrt(1 + r*r)` as much arc as one at the
/// centre, so keeping the blur constant in screen pixels needs a variance of
/// `sigma0^2 / (1 + r*r)`. The half-blur level has variance `sigma0^2 / 4`, so
/// the mix is linear in `1 / (1 + r*r)`. The corners of an 85 degree view need
/// slightly less than a quarter, hence the clamp.
pub fn half_blur_weight(x: f32, y: f32) -> f32 {
    ((1.0 / (1.0 + x * x + y * y) - 0.25) / 0.75).clamp(0.0, 1.0)
}

/// Blur the cubemap at `sigma_texels` and at half that radius.
pub fn blurred_cubemap(faces: &[Arc<Texture>; 6], sigma_texels: f32) -> BlurLevels {
    let radius = sigma_texels.round().max(1.0) as usize;
    let sharp = equirect_from_cube(faces);
    // Halving an odd box radius is at most one texel off; the shader's 1/4
    // variance assumption stays within a few percent of the baked ratio.
    let half_radius = ((radius + 1) / 2).max(1);
    let (centre_width, edge_width) = level_widths(faces[0].width);
    BlurLevels {
        centre: blurred_faces(&sharp, radius, centre_width),
        edge: blurred_faces(&sharp, half_radius, edge_width),
    }
}

fn blurred_faces(equirect: &[u32], radius: usize, width: u32) -> [Texture; 6] {
    let mut pixels = equirect.to_vec();
    blur_equirect(&mut pixels, radius);
    let texture = Texture::new(EQUIRECT_WIDTH, EQUIRECT_HEIGHT, pixels);
    faces_from_equirect(&texture, width)
}

/// The conversions below are independent per row/face. Use a few cores while
/// the worker is already off the render thread; the cap keeps the process from
/// monopolising every core on a large machine.
fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(1)
        .min(8)
}

fn equirect_from_cube(faces: &[Arc<Texture>; 6]) -> Vec<u32> {
    let mut pixels = vec![0u32; (EQUIRECT_WIDTH * EQUIRECT_HEIGHT) as usize];
    // Longitude is identical for every row. Computing these 4096 values once
    // removes millions of sin/cos calls from the cube resample.
    let (sin_lon, cos_lon): (Vec<f32>, Vec<f32>) = (0..EQUIRECT_WIDTH)
        .map(|x| {
            let lon = ((x as f32 + 0.5) / EQUIRECT_WIDTH as f32 - 0.5) * TAU;
            lon.sin_cos()
        })
        .unzip();
    let threads = worker_count();
    if threads <= 1 {
        for (y, row) in pixels.chunks_mut(EQUIRECT_WIDTH as usize).enumerate() {
            equirect_row(faces, y as u32, row, &sin_lon, &cos_lon);
        }
        return pixels;
    }

    let rows = EQUIRECT_HEIGHT as usize;
    let rows_per_chunk = rows.div_ceil(threads);
    std::thread::scope(|scope| {
        for (chunk_index, chunk) in pixels
            .chunks_mut(rows_per_chunk * EQUIRECT_WIDTH as usize)
            .enumerate()
        {
            let start_row = chunk_index * rows_per_chunk;
            let sin_lon = &sin_lon;
            let cos_lon = &cos_lon;
            scope.spawn(move || {
                for (offset, row) in chunk.chunks_mut(EQUIRECT_WIDTH as usize).enumerate() {
                    equirect_row(
                        faces,
                        (start_row + offset) as u32,
                        row,
                        sin_lon,
                        cos_lon,
                    );
                }
            });
        }
    });
    pixels
}

fn equirect_row(
    faces: &[Arc<Texture>; 6],
    y: u32,
    row: &mut [u32],
    sin_lon: &[f32],
    cos_lon: &[f32],
) {
    let lat = (0.5 - (y as f32 + 0.5) / EQUIRECT_HEIGHT as f32) * PI;
    let (sin_lat, cos_lat) = lat.sin_cos();
    for (x, pixel) in row.iter_mut().enumerate() {
        let direction = [cos_lat * sin_lon[x], sin_lat, cos_lat * cos_lon[x]];
        *pixel = pack(panorama::sample_cube(faces, direction));
    }
}

fn faces_from_equirect(equirect: &Texture, width: u32) -> [Texture; 6] {
    if worker_count() <= 1 {
        return std::array::from_fn(|face| face_from_equirect(equirect, width, face));
    }

    let mut slots: [Option<Texture>; 6] = std::array::from_fn(|_| None);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(6);
        for face in 0..6 {
            handles.push(scope.spawn(move || (face, face_from_equirect(equirect, width, face))));
        }
        for handle in handles {
            let (face, texture) = handle.join().expect("blur face worker panicked");
            slots[face] = Some(texture);
        }
    });
    slots.map(|texture| texture.expect("missing converted face"))
}

fn face_from_equirect(equirect: &Texture, width: u32, face: usize) -> Texture {
    let mut data = vec![0u32; (width * width) as usize];
    for y in 0..width {
        for x in 0..width {
            // Interior samples sit at texel centres. The outer row/column is
            // placed exactly on the 45 degree cube boundary so both faces use
            // the same direction there and the two blurred faces stitch.
            let s = if x == 0 {
                -1.0
            } else if x == width - 1 {
                1.0
            } else {
                (x as f32 + 0.5) / width as f32 * 2.0 - 1.0
            };
            let t = if y == 0 {
                -1.0
            } else if y == width - 1 {
                1.0
            } else {
                (y as f32 + 0.5) / width as f32 * 2.0 - 1.0
            };
            let direction = face_direction(face, s, t);
            let [dx, dy, dz] = direction;
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            let u = dx.atan2(dz) / TAU + 0.5;
            let v = 0.5 - (dy / len).asin() / PI;
            let rgb = equirect.sample_uv_wrapped(u, v);
            data[(y * width + x) as usize] = pack([rgb[0] / 255.0, rgb[1] / 255.0, rgb[2] / 255.0]);
        }
    }
    Texture::new(width, width, data)
}

fn pack(rgb: [f32; 3]) -> u32 {
    let r = (rgb[0] * 255.0).round().clamp(0.0, 255.0) as u32;
    let g = (rgb[1] * 255.0).round().clamp(0.0, 255.0) as u32;
    let b = (rgb[2] * 255.0).round().clamp(0.0, 255.0) as u32;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// Three box passes approximate a Gaussian. Horizontal sampling wraps around
/// the full 360 degrees; vertical sampling clamps at the poles.
fn blur_equirect(pixels: &mut [u32], radius: usize) {
    let width = EQUIRECT_WIDTH as usize;
    let height = EQUIRECT_HEIGHT as usize;
    let mut scratch = vec![0u32; pixels.len()];
    for _ in 0..3 {
        box_blur_rows(pixels, &mut scratch, width, height, radius);
        box_blur_columns(&scratch, pixels, width, height, radius);
    }
}

/// Horizontal box radius, in texels, for one equirectangular row. Rows are
/// evenly spaced in latitude, so a constant radius is already constant in
/// degrees vertically. Longitude is not: the further a row is from the
/// equator, the less arc a texel step along it covers. A constant texel
/// radius therefore blurred `cos(latitude)` times weaker horizontally than
/// vertically, which left the sky and the silhouettes standing against it
/// (both live in the upper half of the menu view) sharper than the ground.
/// Widening the window by `1 / cos(latitude)` keeps the radius constant in
/// degrees, so the blur is uniform over the whole sphere.
fn longitude_radius(width: usize, height: usize, row: usize, radius: usize) -> usize {
    let lat = (0.5 - (row as f32 + 0.5) / height as f32) * PI;
    let cos = lat.cos().abs().max(1.0 / width as f32);
    ((radius as f32 / cos).round() as usize).clamp(1, width / 2)
}

fn add_pixel(value: u32, sums: &mut [u32; 4]) {
    sums[0] += (value >> 16) & 0xFF;
    sums[1] += (value >> 8) & 0xFF;
    sums[2] += value & 0xFF;
    sums[3] += (value >> 24) & 0xFF;
}

/// `sum / window` via the reciprocal of `window`. Every row has its own window
/// width, so the shared division table of the column pass cannot apply here.
fn divide_recip(sums: &[u32; 4], recip: u64) -> u32 {
    let channel = |sum: u32| ((sum as u64 * recip) >> 32) as u32;
    (channel(sums[3]) << 24)
        | (channel(sums[0]) << 16)
        | (channel(sums[1]) << 8)
        | channel(sums[2])
}

/// Horizontal pass. Each row gets its own window width, see
/// [`longitude_radius`].
fn box_blur_rows(src: &[u32], dst: &mut [u32], width: usize, height: usize, radius: usize) {
    let threads = worker_count();
    let band = height.div_ceil(threads).max(1);
    if threads <= 1 {
        row_band(src, dst, width, height, 0, height, radius);
        return;
    }
    std::thread::scope(|scope| {
        for (index, chunk) in dst.chunks_mut(band * width).enumerate() {
            let start = index * band;
            let rows = chunk.len() / width;
            let src = &src[start * width..start * width + chunk.len()];
            scope.spawn(move || row_band(src, chunk, width, height, start, rows, radius));
        }
    });
}

fn row_band(
    src: &[u32],
    dst: &mut [u32],
    width: usize,
    height: usize,
    y_start: usize,
    rows: usize,
    radius: usize,
) {
    for local in 0..rows {
        let line_radius = longitude_radius(width, height, y_start + local, radius);
        let window = line_radius * 2 + 1;
        let recip = (1u64 << 32) / window as u64 + 1;
        let src = &src[local * width..][..width];
        let dst = &mut dst[local * width..][..width];
        let mut sums = [0u32; 4];
        for step in 0..window {
            let pos = (step as isize - line_radius as isize).rem_euclid(width as isize) as usize;
            add_pixel(src[pos], &mut sums);
        }
        for (pos, pixel) in dst.iter_mut().enumerate() {
            *pixel = divide_recip(&sums, recip);
            let leave = (pos as isize - line_radius as isize).rem_euclid(width as isize) as usize;
            let enter =
                (pos as isize + line_radius as isize + 1).rem_euclid(width as isize) as usize;
            let (leaving, entering) = (src[leave], src[enter]);
            sums[0] = sums[0] + ((entering >> 16) & 0xFF) - ((leaving >> 16) & 0xFF);
            sums[1] = sums[1] + ((entering >> 8) & 0xFF) - ((leaving >> 8) & 0xFF);
            sums[2] = sums[2] + (entering & 0xFF) - (leaving & 0xFF);
            sums[3] = sums[3] + ((entering >> 24) & 0xFF) - ((leaving >> 24) & 0xFF);
        }
    }
}

/// Vertical pass, which clamps at the poles. Latitude is linear in the rows,
/// so this radius is already the same on every row.
fn box_blur_columns(src: &[u32], dst: &mut [u32], width: usize, height: usize, radius: usize) {
    let denom = (radius * 2 + 1) as u32;
    // Box sums are small integers. A table beats four integer divisions per
    // output pixel in every one of the six passes.
    let max_sum = 255 * denom;
    let divide: Vec<u8> = (0..=max_sum).map(|sum| (sum / denom) as u8).collect();

    let threads = worker_count();
    let band = height.div_ceil(threads).max(1);
    if threads <= 1 {
        column_band(src, dst, width, height, 0, height, radius, &divide);
        return;
    }

    std::thread::scope(|scope| {
        for (index, chunk) in dst.chunks_mut(band * width).enumerate() {
            let start = index * band;
            let rows = chunk.len() / width;
            let divide = &divide;
            scope.spawn(move || {
                column_band(src, chunk, width, height, start, rows, radius, divide);
            });
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn column_band(
    src: &[u32],
    dst: &mut [u32],
    width: usize,
    height: usize,
    y_start: usize,
    rows: usize,
    radius: usize,
    divide: &[u8],
) {
    let sample_pos = |pos: isize| pos.clamp(0, height as isize - 1) as usize;
    let store = |sums: &[u32; 4]| -> u32 {
        ((divide[sums[3] as usize] as u32) << 24)
            | ((divide[sums[0] as usize] as u32) << 16)
            | ((divide[sums[1] as usize] as u32) << 8)
            | divide[sums[2] as usize] as u32
    };

    for x in 0..width {
        let mut sums = [0u32; 4];
        for step in 0..=radius * 2 {
            let y = sample_pos((y_start as isize + step as isize) - radius as isize);
            add_pixel(src[y * width + x], &mut sums);
        }
        for local in 0..rows {
            let y = y_start + local;
            dst[local * width + x] = store(&sums);
            let leave = sample_pos(y as isize - radius as isize);
            let enter = sample_pos((y + radius + 1) as isize);
            let (leaving, entering) = (src[leave * width + x], src[enter * width + x]);
            sums[0] = sums[0] + ((entering >> 16) & 0xFF) - ((leaving >> 16) & 0xFF);
            sums[1] = sums[1] + ((entering >> 8) & 0xFF) - ((leaving >> 8) & 0xFF);
            sums[2] = sums[2] + (entering & 0xFF) - (leaving & 0xFF);
            sums[3] = sums[3] + ((entering >> 24) & 0xFF) - ((leaving >> 24) & 0xFF);
        }
    }
}

/// Inverse of `panorama::cube_coords` for one face, in face coordinates
/// `s, t` from -1 to 1. Directions are not normalised.
fn face_direction(face: usize, s: f32, t: f32) -> [f32; 3] {
    match face {
        0 => [s, t, 1.0],   // +Z
        1 => [1.0, t, -s],  // +X
        2 => [-s, t, -1.0], // -Z
        3 => [-1.0, t, s],  // -X
        4 => [s, -1.0, t],  // -Y
        _ => [s, 1.0, -t],  // +Y
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{
        blur_equirect, blurred_cubemap, face_direction, prune_cache, EQUIRECT_HEIGHT,
        EQUIRECT_WIDTH,
    };
    use crate::assets::Texture;
    use crate::gui::panorama::cube_coords;

    #[cfg(target_os = "linux")]
    #[test]
    fn prune_cache_drops_old_bakes_and_dead_temporaries() {
        let dir = std::env::temp_dir().join(format!(
            "mcrender-prune-{}",
            std::process::id()
        ));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        for index in 1..=5 {
            std::fs::write(dir.join(format!("blur-{index}.bin")), b"x").unwrap();
        }
        // A write-and-rename temporary whose process is gone. A killed run
        // otherwise keeps its ~30 MB file forever.
        std::fs::write(dir.join("blur-9.tmp-4294967295"), b"x").unwrap();
        // Files that are not blur cache entries are never touched.
        std::fs::write(dir.join("options.txt"), b"x").unwrap();
        let removed = prune_cache(&dir, 4);
        assert_eq!(removed, 2, "one old bake and the dead temporary");
        assert!(!dir.join("blur-9.tmp-4294967295").exists());
        assert!(dir.join("options.txt").exists());
        let baked = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".bin"))
            .count();
        assert_eq!(baked, 4);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn face_direction_inverts_cube_coords() {
        for face in 0..6 {
            for s in [-0.9f32, -0.25, 0.0, 0.25, 0.9] {
                for t in [-0.9f32, -0.25, 0.0, 0.25, 0.9] {
                    let (got_face, u, v) = cube_coords(face_direction(face, s, t));
                    assert_eq!(got_face, face, "face {face} at {s},{t}");
                    assert!((u * 2.0 - 1.0 - s).abs() < 0.01, "u {u} s {s} face {face}");
                    assert!((v * 2.0 - 1.0 - t).abs() < 0.01, "v {v} t {t} face {face}");
                }
            }
        }
    }

    #[test]
    fn blur_strength_is_angularly_uniform_near_face_edges() {
        // Latitude stripes have the same angular frequency everywhere on the
        // sphere. After an angularly uniform blur their contrast must be the
        // same at the centre of a face and near its edge. Blurring in face UV
        // made the edge much sharper, which was the visible bug.
        const SIZE: u32 = 256;
        let faces: [Arc<Texture>; 6] = std::array::from_fn(|face| {
            let mut data = vec![0u32; (SIZE * SIZE) as usize];
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let s = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
                    let t = (y as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
                    let d = face_direction(face, s, t);
                    let lat = (d[1] / (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()).asin();
                    let value = if (lat * 60.0).sin() > 0.0 { 255 } else { 0 };
                    data[(y * SIZE + x) as usize] =
                        0xFF00_0000 | (value << 16) | (value << 8) | value;
                }
            }
            Arc::new(Texture::new(SIZE, SIZE, data))
        });
        let blurred = blurred_cubemap(&faces, 12.0).edge;
        let contrast = |left: u32, top: u32| {
            let mut values = Vec::new();
            for y in top..top + 32 {
                for x in left..left + 32 {
                    let c = blurred[0].data[(y * SIZE + x) as usize];
                    values.push(((c >> 16) & 0xFF) as f32);
                }
            }
            let mean = values.iter().sum::<f32>() / values.len() as f32;
            (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>()
                / values.len() as f32)
                .sqrt()
        };
        let centre = contrast(SIZE / 2 - 16, SIZE / 2 - 16);
        let edge = contrast(SIZE * 85 / 100 - 16, SIZE / 2 - 16);
        assert!(centre > 2.0 && edge > 2.0, "centre {centre}, edge {edge}");
        let ratio = edge / centre;
        assert!(
            (0.75..1.33).contains(&ratio),
            "edge/centre contrast {ratio} (centre {centre}, edge {edge})"
        );
    }

    #[test]
    fn blur_is_angularly_uniform_away_from_the_equator() {
        // A longitude texel covers only `cos(latitude)` as much arc as a
        // latitude texel, so a constant texel radius blurred near-horizontal
        // detail much less towards the poles than at the horizon. The sky and
        // the silhouettes standing against it are exactly that kind of
        // detail, so the backdrop looked sharper along them the further up the
        // screen they reached. Measure the kernel itself: a bar that is
        // constant in latitude only reveals the longitude window, and a bar
        // that is constant in longitude only reveals the latitude window.
        let (w, h) = (EQUIRECT_WIDTH as usize, EQUIRECT_HEIGHT as usize);
        // Half-maximum width of a probe bar, in degrees of arc. Every probe
        // keeps a constant *arc* width (its texel width follows the latitude),
        // so only the kernel changes between the measurements.
        let width_degrees = |profile: &[f32], lat: f32, degrees_per_step: f32| -> f32 {
            let peak = profile.iter().cloned().fold(0.0f32, f32::max);
            let across = profile.iter().filter(|&&value| value > peak * 0.5).count() as f32;
            across * degrees_per_step * lat.cos()
        };
        let probe = |degrees: f32| -> Vec<u32> {
            let half = ((4.0 / degrees.to_radians().cos()).round() as usize).max(1);
            let mut pixels = vec![0xFF00_0000u32; w * h];
            for y in 0..h {
                for x in w / 2 - half..w / 2 + half + 1 {
                    pixels[y * w + x] = 0xFFFF_FFFF;
                }
            }
            for y in 12..21 {
                for x in 0..w {
                    pixels[y * w + x] = 0xFFFF_FFFF;
                }
            }
            blur_equirect(&mut pixels, 6);
            pixels
        };
        let profile = |pixels: &[u32], fixed: usize, along_rows: bool| -> Vec<f32> {
            let len = if along_rows { h } else { w };
            (0..len)
                .map(|step| {
                    let pixel = if along_rows {
                        pixels[step * w + fixed]
                    } else {
                        pixels[fixed * w + step]
                    };
                    ((pixel >> 16) & 0xFF) as f32
                })
                .collect()
        };
        let latitude_row = |degrees: f32| ((0.5 - degrees / 180.0) * h as f32) as usize;

        let equator_image = probe(0.0);
        let equator = width_degrees(
            &profile(&equator_image, latitude_row(0.0), false),
            0.0,
            360.0 / w as f32,
        );
        let along_latitude = width_degrees(
            &profile(&equator_image, w / 4, true),
            0.0,
            180.0 / h as f32,
        );
        assert!(
            (0.9..1.1).contains(&(along_latitude / equator)),
            "latitude blur is {along_latitude} deg, longitude blur {equator} deg"
        );
        for degrees in [45.0f32, 60.0, 70.0] {
            let image = probe(degrees);
            let across = width_degrees(
                &profile(&image, latitude_row(degrees), false),
                degrees.to_radians(),
                360.0 / w as f32,
            );
            assert!(
                (0.9..1.1).contains(&(across / equator)),
                "longitude blur at {degrees} deg is {across} deg, equator {equator} deg"
            );
        }
    }

    #[test]
    fn blurred_backdrop_is_uniform_across_the_view() {
        // Vanilla blurs the rendered image in screen space, so a silhouette is
        // equally soft in the middle of the window and at its borders. One
        // angular blur is not: a pixel at the edge spans less arc, so the edges
        // looked up to twice as blurred. Measure the 10-90 % width of a horizon
        // edge in pixels at several places and require it to stay the same.
        const SIZE: u32 = 512;
        let (w, h) = (854u32, 480u32);
        let sigma = super::sigma_texels(50, 85.0, w, h, SIZE);
        let faces: [Arc<Texture>; 6] = std::array::from_fn(|face| {
            let mut data = vec![0u32; (SIZE * SIZE) as usize];
            for y in 0..SIZE {
                for x in 0..SIZE {
                    let s = (x as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
                    let t = (y as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0;
                    let value = if face_direction(face, s, t)[1] > 0.0 {
                        240u32
                    } else {
                        15
                    };
                    data[(y * SIZE + x) as usize] =
                        0xFF00_0000 | (value << 16) | (value << 8) | value;
                }
            }
            Arc::new(Texture::new(SIZE, SIZE, data))
        });
        let levels = super::blurred_cubemap(&faces, sigma);
        let chain = crate::gfx::PanoramaFaces {
            faces: levels.centre.map(Arc::new),
            half_blur: Some(levels.edge.map(Arc::new)),
        };
        let mut canvas = crate::canvas::Canvas::new(w, h);
        crate::gui::panorama::render_into(&mut canvas, &chain, 0.0, 1.0, 85.0);
        let lum = |x: u32, y: u32| -> f32 {
            let c = canvas.pixels[(y * w + x) as usize];
            (((c >> 16) & 0xFF) + ((c >> 8) & 0xFF) + (c & 0xFF)) as f32 / 3.0
        };
        // Vertical 10-90 % width of the horizon step in one column. The step
        // may run either way round, so walk from the middle of the ramp
        // towards the bright side and then towards the dark side.
        let width_at = |x: u32| -> f32 {
            let (mut row, mut steepest) = (h / 2, 0.0f32);
            for y in h / 4..3 * h / 4 {
                let step = (lum(x, y + 1) - lum(x, y)).abs();
                if step > steepest {
                    steepest = step;
                    row = y;
                }
            }
            let (a, b) = (row.saturating_sub(120), (row + 120).min(h - 1));
            let high = lum(x, a).max(lum(x, b));
            let low = lum(x, a).min(lum(x, b));
            let level = |f: f32| low + (high - low) * f;
            let towards_high = if lum(x, b) > lum(x, a) { 1i32 } else { -1 };
            let mut bright = row as i32;
            while bright > 0 && bright < h as i32 - 1 && lum(x, bright as u32) < level(0.9) {
                bright += towards_high;
            }
            let mut dark = row as i32;
            while dark > 0 && dark < h as i32 - 1 && lum(x, dark as u32) > level(0.1) {
                dark -= towards_high;
            }
            (dark - bright).abs() as f32
        };
        let centre = width_at(w / 2);
        assert!(centre > 4.0, "horizon transition is only {centre} px wide");
        for x in [90, w - 90] {
            let here = width_at(x);
            let ratio = here / centre;
            assert!(
                (0.85..1.15).contains(&ratio),
                "edge at x={x} blurs {here:.1} px, centre {centre:.1} px"
            );
        }
    }

    #[test]
    fn screen_sigma_scales_with_the_slider() {
        assert_eq!(super::sigma_screen(0), 2.0);
        assert_eq!(super::sigma_screen(50), 8.0);
        assert_eq!(super::sigma_screen(100), 14.0);
    }

    #[test]
    fn blur_cache_round_trips_and_is_keyed_by_parameters() {
        // 128 is the smallest width `level_widths` returns for both levels.
        const SIZE: u32 = 128;
        let face_set = |tint: u32| -> [Texture; 6] {
            std::array::from_fn(|face| {
                Texture::new(
                    SIZE,
                    SIZE,
                    (0..SIZE * SIZE)
                        .map(|pixel| 0xFF00_0000 | (face as u32) << 8 | pixel + tint)
                        .collect(),
                )
            })
        };
        let levels = super::BlurLevels {
            centre: face_set(0),
            edge: face_set(7),
        };
        let dir = std::env::temp_dir().join(format!("mcrender-cache-{}", std::process::id()));
        let key = (1642, 1788, 70, 50, 0x1234_5678_9abc_def0);
        let path = super::cache_path(&dir, key);
        let expected: Vec<Vec<u32>> = levels
            .centre
            .iter()
            .chain(levels.edge.iter())
            .map(|face| face.data.clone())
            .collect();
        let centre: [Arc<Texture>; 6] = levels.centre.map(Arc::new);
        let edge: [Arc<Texture>; 6] = levels.edge.map(Arc::new);
        super::save_cache(&path, &centre, &edge).expect("write cache");
        let loaded = super::load_cache(&path, SIZE).expect("read cache");
        for (index, expected) in expected.iter().enumerate() {
            let faces = if index < 6 { &loaded.centre } else { &loaded.edge };
            assert_eq!(&faces[index % 6].data, expected);
        }
        assert_ne!(path, super::cache_path(&dir, (1642, 1788, 70, 100, 0x1234_5678_9abc_def0)));
        assert_ne!(
            path,
            super::cache_path(&dir, (1642, 1788, 70, 50, 0x1234_5678_9abc_def1))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn source_hash_changes_with_a_texel() {
        let mut faces: [Arc<Texture>; 6] =
            std::array::from_fn(|_| Arc::new(Texture::new(1, 1, vec![0xFF00_0000])));
        let before = super::source_hash(&faces);
        faces[2] = Arc::new(Texture::new(1, 1, vec![0xFFFF_FFFF]));
        assert_ne!(before, super::source_hash(&faces));
    }

    #[test]
    fn wrapped_sampling_closes_the_equirect_seam() {
        // The equirect seam runs down the centre of the -Z cube face, not at a
        // cube edge. Clamped bilinear sampling leaves a visible line there.
        let width = 64u32;
        let mut data = vec![0u32; (width * 16) as usize];
        for y in 0..16 {
            for x in 0..width {
                let value = x * 3;
                data[(y * width + x) as usize] = 0xFF00_0000 | (value << 16) | (value << 8) | value;
            }
        }
        let texture = Texture::new(width, 16, data);
        let clamped_0 = texture.sample_uv(0.0, 0.5);
        let clamped_1 = texture.sample_uv(1.0, 0.5);
        assert_ne!(clamped_0, clamped_1, "the clamp seam should exist");
        let wrapped_0 = texture.sample_uv_wrapped(0.0, 0.5);
        let wrapped_1 = texture.sample_uv_wrapped(1.0, 0.5);
        assert_eq!(wrapped_0, wrapped_1);
    }

    #[test]
    fn equirect_blur_wraps_horizontally_and_softens() {
        let mut pixels = vec![0xFF00_0000u32; (EQUIRECT_WIDTH * EQUIRECT_HEIGHT) as usize];
        for y in 0..EQUIRECT_HEIGHT {
            pixels[(y * EQUIRECT_WIDTH) as usize] = 0xFFFF_FFFF;
        }
        blur_equirect(&mut pixels, 2);
        // The white column at u=0 must bleed across the wrap seam. Sample an
        // equatorial row: the pole row is a single point, so its window
        // deliberately spans the whole row.
        let row = EQUIRECT_HEIGHT as usize / 2 * EQUIRECT_WIDTH as usize;
        let last = EQUIRECT_WIDTH as usize - 1;
        assert!(pixels[row + last] > 0xFF00_0000);
        assert!(pixels[row] < 0xFFFF_FFFF);
        assert!(pixels[row + 1] > 0xFF00_0000);
    }
}
