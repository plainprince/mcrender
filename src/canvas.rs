//! Integer software canvas used by the 2D GUI renderer.
//!
//! Everything is drawn into a `0xAARRGGBB` framebuffer with source-over
//! blending, so the output is deterministic and can be saved headlessly.

use crate::assets::Texture;

pub const WHITE: u32 = 0xFFFF_FFFF;

#[inline]
pub fn blend(dst: u32, src: u32) -> u32 {
    let sa = (src >> 24) & 0xFF;
    if sa == 0 {
        return dst;
    }
    if sa == 255 {
        return src;
    }
    let ia = 255 - sa;
    let r = (((src >> 16) & 0xFF) * sa + ((dst >> 16) & 0xFF) * ia) / 255;
    let g = (((src >> 8) & 0xFF) * sa + ((dst >> 8) & 0xFF) * ia) / 255;
    let b = ((src & 0xFF) * sa + (dst & 0xFF) * ia) / 255;
    0xFF00_0000 | (r << 16) | (g << 8) | b
}

/// A 2D affine transform mapping source pixels to destination pixels.
#[derive(Clone, Copy, Debug)]
pub struct Affine {
    pub a: f32,
    pub b: f32,
    pub c: f32,
    pub d: f32,
    pub e: f32,
    pub f: f32,
}

impl Affine {
    pub fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.b * y + self.c,
            self.d * x + self.e * y + self.f,
        )
    }

    pub fn inverse(&self) -> Option<Affine> {
        let det = self.a * self.e - self.b * self.d;
        if det.abs() < 1e-9 {
            return None;
        }
        let a = self.e / det;
        let b = -self.b / det;
        let d = -self.d / det;
        let e = self.a / det;
        Some(Affine {
            a,
            b,
            c: -(a * self.c + b * self.f),
            d,
            e,
            f: -(d * self.c + e * self.f),
        })
    }
}

pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u32>,
}

impl Canvas {
    /// A transparent canvas.
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width * height) as usize],
        }
    }

    pub fn clear(&mut self, color: u32) {
        // The pixel vector is handed to the presenter and replaced by a
        // recycled one, so it can come back short or empty.
        let len = (self.width * self.height) as usize;
        if self.pixels.len() == len {
            self.pixels.fill(color);
        } else {
            self.pixels = vec![color; len];
        }
    }

    /// Move the pixels out, leaving the canvas empty. Used to hand a finished
    /// frame to the presenter without copying it.
    pub fn take_pixels(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.pixels)
    }

    /// Adopt a recycled pixel vector as this canvas' target, reallocating only
    /// when its size does not match.
    pub fn adopt_pixels(&mut self, pixels: Vec<u32>) {
        if pixels.len() == (self.width * self.height) as usize {
            self.pixels = pixels;
        }
    }

    #[inline]
    pub fn set(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            self.pixels[(y as u32 * self.width + x as u32) as usize] = color;
        }
    }

    #[inline]
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: u32) {
        if x >= 0 && y >= 0 && x < self.width as i32 && y < self.height as i32 {
            let i = (y as u32 * self.width + x as u32) as usize;
            self.pixels[i] = blend(self.pixels[i], color);
        }
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32) {
        for py in y..y + height {
            for px in x..x + width {
                self.blend_pixel(px, py, color);
            }
        }
    }

    /// Blit a texture region (in texels) into an integer destination rect.
    #[allow(clippy::too_many_arguments)]
    pub fn blit(
        &mut self,
        texture: &Texture,
        dx: i32,
        dy: i32,
        dw: u32,
        dh: u32,
        sx: f32,
        sy: f32,
        sw: f32,
        sh: f32,
        tint: u32,
        bilinear: bool,
    ) {
        if dw == 0 || dh == 0 {
            return;
        }
        let tint_r = ((tint >> 16) & 0xFF) as f32 / 255.0;
        let tint_g = ((tint >> 8) & 0xFF) as f32 / 255.0;
        let tint_b = (tint & 0xFF) as f32 / 255.0;
        let tint_a = ((tint >> 24) & 0xFF) as f32 / 255.0;

        let step_x = sw / dw as f32;
        let step_y = sh / dh as f32;

        let y0 = dy.max(0);
        let y1 = (dy + dh as i32).min(self.height as i32);
        let x0 = dx.max(0);
        let x1 = (dx + dw as i32).min(self.width as i32);

        for py in y0..y1 {
            let ty = sy + (py - dy) as f32 * step_y + step_y * 0.5 - 0.5;
            for px in x0..x1 {
                let tx = sx + (px - dx) as f32 * step_x + step_x * 0.5 - 0.5;
                let (r, g, b, a) = if bilinear {
                    texture.bilinear_texel(tx, ty)
                } else {
                    texture.texel(tx.floor() as i32, ty.floor() as i32)
                };
                let alpha = (a * tint_a).round() as u32;
                if alpha == 0 {
                    continue;
                }
                let color = (alpha << 24)
                    | (((r * tint_r).round() as u32) << 16)
                    | (((g * tint_g).round() as u32) << 8)
                    | ((b * tint_b).round() as u32);
                self.blend_pixel(px, py, color);
            }
        }
    }

    /// Nine-slice blit, as used by `ButtonWidget`. Borders are in source texels,
    /// scaled by `border_scale` for the destination and clamped to half the
    /// destination size, matching vanilla.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_nine(
        &mut self,
        texture: &Texture,
        dx: i32,
        dy: i32,
        dw: u32,
        dh: u32,
        u: f32,
        v: f32,
        uw: u32,
        vh: u32,
        border_x: u32,
        border_y: u32,
        border_scale: u32,
        tint: u32,
    ) {
        let scaled_x = border_x * border_scale;
        let scaled_y = border_y * border_scale;
        let left = scaled_x.min(dw / 2);
        let right = scaled_x.min(dw / 2);
        let top = scaled_y.min(dh / 2);
        let bottom = scaled_y.min(dh / 2);

        let src_mid_w = uw.saturating_sub(border_x * 2) as f32;
        let src_mid_h = vh.saturating_sub(border_y * 2) as f32;
        let dst_mid_w = dw.saturating_sub(left + right);
        let dst_mid_h = dh.saturating_sub(top + bottom);

        let cols = [
            (left, border_x as f32, u),
            (dst_mid_w, src_mid_w, u + border_x as f32),
            (right, border_x as f32, u + uw as f32 - border_x as f32),
        ];
        let rows = [
            (top, border_y as f32, v),
            (dst_mid_h, src_mid_h, v + border_y as f32),
            (bottom, border_y as f32, v + vh as f32 - border_y as f32),
        ];

        let mut cy = dy;
        for &(rh, src_h, src_y) in &rows {
            let mut cx = dx;
            for &(cw, src_w, src_x) in &cols {
                if cw > 0 && rh > 0 && src_w > 0.0 && src_h > 0.0 {
                    self.blit(
                        texture, cx, cy, cw, rh, src_x, src_y, src_w, src_h, tint, false,
                    );
                }
                cx += cw as i32;
            }
            cy += rh as i32;
        }
    }

    /// Draw a texture through an affine transform (used for the rotated splash
    /// text) with nearest-neighbour sampling, like the game's GUI filtering.
    pub fn blit_transformed(&mut self, texture: &Texture, transform: Affine, tint: u32, bilinear: bool) {
        let Some(inverse) = transform.inverse() else {
            return;
        };
        let w = texture.width as f32;
        let h = texture.height as f32;
        let corners = [
            transform.apply(0.0, 0.0),
            transform.apply(w, 0.0),
            transform.apply(0.0, h),
            transform.apply(w, h),
        ];
        let min_x = corners.iter().map(|c| c.0).fold(f32::INFINITY, f32::min).floor() as i32;
        let max_x = corners.iter().map(|c| c.0).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;
        let min_y = corners.iter().map(|c| c.1).fold(f32::INFINITY, f32::min).floor() as i32;
        let max_y = corners.iter().map(|c| c.1).fold(f32::NEG_INFINITY, f32::max).ceil() as i32;

        let tint_r = ((tint >> 16) & 0xFF) as f32 / 255.0;
        let tint_g = ((tint >> 8) & 0xFF) as f32 / 255.0;
        let tint_b = (tint & 0xFF) as f32 / 255.0;
        let tint_a = ((tint >> 24) & 0xFF) as f32 / 255.0;

        for py in min_y.max(0)..max_y.min(self.height as i32) {
            for px in min_x.max(0)..max_x.min(self.width as i32) {
                let (sx, sy) = inverse.apply(px as f32 + 0.5, py as f32 + 0.5);
                if sx < 0.0 || sy < 0.0 || sx >= w || sy >= h {
                    continue;
                }
                let (r, g, b, a) = if bilinear {
                    texture.bilinear_texel(sx - 0.5, sy - 0.5)
                } else {
                    texture.texel(sx.floor() as i32, sy.floor() as i32)
                };
                let alpha = (a * tint_a).round() as u32;
                if alpha == 0 {
                    continue;
                }
                let color = (alpha << 24)
                    | (((r * tint_r).round() as u32) << 16)
                    | (((g * tint_g).round() as u32) << 8)
                    | ((b * tint_b).round() as u32);
                self.blend_pixel(px, py, color);
            }
        }
    }

    pub fn into_texture(self) -> Texture {
        Texture::new(self.width, self.height, self.pixels)
    }

    pub fn save_png(&self, path: &std::path::Path) -> Result<(), String> {
        save_pixels_png(path, self.width, self.height, &self.pixels)
    }
}

/// Write `0xAARRGGBB` pixels to a PNG file.
pub fn save_pixels_png(
    path: &std::path::Path,
    width: u32,
    height: u32,
    pixels: &[u32],
) -> Result<(), String> {
    let mut rgba = Vec::with_capacity(pixels.len() * 4);
    for &c in pixels {
        rgba.extend_from_slice(&[
            ((c >> 16) & 0xFF) as u8,
            ((c >> 8) & 0xFF) as u8,
            (c & 0xFF) as u8,
            ((c >> 24) & 0xFF) as u8,
        ]);
    }
    image::save_buffer(
        path,
        &rgba,
        width,
        height,
        image::ColorType::Rgba8,
    )
    .map_err(|err| format!("{}: {err}", path.display()))
}
