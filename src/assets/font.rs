//! The vanilla bitmap font.
//!
//! Providers are loaded from `assets/minecraft/font/default.json` (through its
//! `include/*` references), so `ascii.png`, `accented.png` and
//! `nonlatin_european.png` all feed the same glyph table. Each glyph's advance
//! is the rightmost opaque column plus one pixel of spacing, which is what
//! `BitmapProvider` does in 1.20.1.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::assets::Texture;
use crate::assets::texture::TextureManager;
use crate::gfx::{Filter, Painter};
use crate::gui::Rect;

struct Glyph {
    sheet: usize,
    /// Source rect in texels.
    x: f32,
    y: f32,
    height: f32,
    advance: i32,
    /// Top offset relative to the 8 px text baseline (`7 - ascent`).
    top: i32,
}

pub struct Font {
    sheets: Vec<Arc<Texture>>,
    glyphs: HashMap<char, Glyph>,
}

impl Font {
    /// Load the vanilla providers through the texture manager, so a resource
    /// pack can override both the provider JSON and the glyph sheets.
    pub fn load(textures: &TextureManager) -> Result<Self, String> {
        let mut font = Self {
            sheets: Vec::new(),
            glyphs: HashMap::new(),
        };
        if let Some(bytes) = textures.bytes("font/default.json") {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            font.load_providers(textures, &text, 0)?;
        }
        if font.glyphs.is_empty() {
            font.add_ascii(textures)?;
        }
        Ok(font)
    }

    fn load_providers(
        &mut self,
        textures: &TextureManager,
        text: &str,
        depth: u32,
    ) -> Result<(), String> {
        if depth > 4 {
            return Ok(());
        }
        let json: Value =
            serde_json::from_str(text).map_err(|err| format!("font/default.json: {err}"))?;
        let Some(providers) = json.get("providers").and_then(Value::as_array) else {
            return Ok(());
        };
        for provider in providers {
            match provider.get("type").and_then(Value::as_str) {
                Some("reference") => {
                    let Some(id) = provider.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let relative = id.strip_prefix("minecraft:").unwrap_or(id);
                    let mut referenced = format!("font/{relative}");
                    if !referenced.ends_with(".json") {
                        referenced.push_str(".json");
                    }
                    if let Some(bytes) = textures.bytes(&referenced) {
                        let text = String::from_utf8_lossy(&bytes).into_owned();
                        self.load_providers(textures, &text, depth + 1)?;
                    }
                }
                Some("bitmap") => {
                    let Some(file) = provider.get("file").and_then(Value::as_str) else {
                        continue;
                    };
                    let relative = file.strip_prefix("minecraft:").unwrap_or(file);
                    let ascent = provider
                        .get("ascent")
                        .and_then(Value::as_i64)
                        .unwrap_or(7) as i32;
                    let height = provider
                        .get("height")
                        .and_then(Value::as_i64)
                        .unwrap_or(8) as i32;
                    let rows = provider
                        .get("chars")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default();
                    self.add_bitmap(textures, relative, ascent, height, &rows)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn add_bitmap(
        &mut self,
        textures: &TextureManager,
        file: &str,
        ascent: i32,
        height: i32,
        rows: &[Value],
    ) -> Result<(), String> {
        let path = format!("textures/{file}");
        let texture = textures.texture_required(&path)?;
        self.add_texture(texture, ascent, height, rows);
        Ok(())
    }

    fn add_texture(
        &mut self,
        texture: Arc<Texture>,
        ascent: i32,
        height: i32,
        rows: &[Value],
    ) {
        let sheet = self.sheets.len();
        let cell_width = texture.width as f32 / 16.0;
        self.sheets.push(texture.clone());
        for (row, chars) in rows.iter().enumerate() {
            let Some(chars) = chars.as_str() else {
                continue;
            };
            for (col, ch) in chars.chars().enumerate() {
                let code = ch as u32;
                if code == 0 {
                    continue;
                }
                let x = col as f32 * cell_width;
                let y = row as f32 * height as f32;
                let advance = rightmost_opaque(&texture, x, y, cell_width, height as f32) + 2;
                self.glyphs.entry(ch).or_insert(Glyph {
                    sheet,
                    x,
                    y,
                    height: height as f32,
                    advance: advance.max(1),
                    top: 7 - ascent,
                });
            }
        }
    }

    /// Fallback for repositories without font provider JSONs.
    fn add_ascii(&mut self, textures: &TextureManager) -> Result<(), String> {
        let texture = textures.texture_required("textures/font/ascii.png")?;
        let mut rows = Vec::new();
        for row in 0..16 {
            let mut line = String::new();
            for col in 0..16 {
                line.push(char::from_u32(row * 16 + col).unwrap_or('\u{0}'));
            }
            rows.push(Value::String(line));
        }
        self.add_texture(texture, 7, 8, &rows);
        Ok(())
    }

    pub fn advance(&self, ch: char) -> i32 {
        if ch == ' ' {
            return 4;
        }
        self.glyphs
            .get(&ch)
            .map(|glyph| glyph.advance)
            .unwrap_or(6)
    }

    pub fn width(&self, text: &str) -> i32 {
        text.chars().map(|ch| self.advance(ch)).sum()
    }

    /// True when every character has a glyph. The three bitmap sheets cover
    /// Latin, Greek and Cyrillic (and Latin-1 punctuation); scripts that need
    /// the unicode font, which this renderer does not load, do not.
    pub fn covers(&self, text: &str) -> bool {
        text.chars()
            .all(|ch| ch == ' ' || self.glyphs.contains_key(&ch))
    }

    /// Width of [`draw_bold`](Self::draw_bold), which adds a pixel of gap after
    /// every character.
    pub fn width_bold(&self, text: &str) -> i32 {
        self.width(text) + text.chars().count() as i32
    }

    /// Greedy word wrap, like vanilla's `Font.split`: break on spaces, and cut
    /// a single word that is wider than the line so nothing overflows.
    pub fn wrap(&self, text: &str, max_width: i32) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let mut line = String::new();
        let mut width = 0;
        for word in text.split(' ') {
            let word_width = self.width(word);
            let space = if line.is_empty() { 0 } else { self.width(" ") };
            if width + space + word_width <= max_width {
                if space > 0 {
                    line.push(' ');
                    width += space;
                }
                line.push_str(word);
                width += word_width;
                continue;
            }
            if !line.is_empty() {
                lines.push(std::mem::take(&mut line));
                width = 0;
            }
            if word_width <= max_width {
                line.push_str(word);
                width = word_width;
                continue;
            }
            for ch in word.chars() {
                let advance = self.advance(ch);
                if width + advance > max_width && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                    width = 0;
                }
                line.push(ch);
                width += advance;
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
        lines
    }

    pub fn draw(
        &self,
        painter: &mut Painter,
        text: &str,
        x: i32,
        y: i32,
        color: u32,
        shadow: bool,
    ) {
        if shadow {
            self.render(painter, text, x + 1, y + 1, shadow_color(color));
        }
        self.render(painter, text, x, y, color);
    }

    /// Bold text, drawn the way vanilla's text renderer fakes it: one shadow,
    /// then the glyphs twice, one pixel apart. Calling [`draw`](Self::draw)
    /// twice would draw the second shadow over the first copy's glyphs, which
    /// is what made bold text look like it overlapped itself.
    pub fn draw_bold(
        &self,
        painter: &mut Painter,
        text: &str,
        x: i32,
        y: i32,
        color: u32,
        shadow: bool,
    ) {
        if shadow {
            self.render_spaced(painter, text, x + 1, y + 1, shadow_color(color), 1);
        }
        self.render_spaced(painter, text, x, y, color, 1);
        self.render_spaced(painter, text, x + 1, y, color, 1);
    }

    pub fn draw_centered(
        &self,
        painter: &mut Painter,
        text: &str,
        center_x: i32,
        y: i32,
        color: u32,
        shadow: bool,
    ) {
        self.draw(painter, text, center_x - self.width(text) / 2, y, color, shadow);
    }

    /// Splash text: centred at `(cx, cy)`, rotated and scaled, as vanilla does
    /// with the model-view stack.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_rotated(
        &self,
        painter: &mut Painter,
        text: &str,
        cx: f32,
        cy: f32,
        angle: f32,
        k: f32,
        color: u32,
        shadow: bool,
    ) {
        let width = self.width(text) as f32;
        let (sin, cos) = angle.sin_cos();
        let mut pass = |dx: f32, dy: f32, tint: u32| {
            let mut pen = 0.0f32;
            for ch in text.chars() {
                let advance = self.advance(ch) as f32;
                if let Some(glyph) = self.glyphs.get(&ch) {
                    let height = glyph.height;
                    let top = glyph.top as f32;
                    let anchor = |gx: f32, gy: f32| {
                        let lx = gx + dx - width / 2.0;
                        let ly = gy + dy - 8.0;
                        [
                            cx + k * (cos * lx - sin * ly),
                            cy + k * (sin * lx + cos * ly),
                        ]
                    };
                    let corners = [
                        anchor(pen, top),
                        anchor(pen + advance, top),
                        anchor(pen + advance, top + height),
                        anchor(pen, top + height),
                    ];
                    let sheet = &self.sheets[glyph.sheet];
                    let u0 = glyph.x / sheet.width as f32;
                    let v0 = glyph.y / sheet.height as f32;
                    let u1 = (glyph.x + advance) / sheet.width as f32;
                    let v1 = (glyph.y + height) / sheet.height as f32;
                    painter.textured(
                        sheet,
                        corners,
                        [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                        tint,
                        Filter::Nearest,
                    );
                }
                pen += advance;
            }
        };
        if shadow {
            pass(1.0, 1.0, shadow_color(color));
        }
        pass(0.0, 0.0, color);
    }

    fn render(&self, painter: &mut Painter, text: &str, x0: i32, y0: i32, color: u32) {
        self.render_spaced(painter, text, x0, y0, color, 0);
    }

    /// Glyph pass with `gap` extra pixels between characters. Bold uses one
    /// extra pixel per character: its doubled glyph is a pixel wider, which
    /// otherwise eats the whole inter-character gap.
    fn render_spaced(
        &self,
        painter: &mut Painter,
        text: &str,
        x0: i32,
        y0: i32,
        color: u32,
        gap: i32,
    ) {
        let mut pen = 0;
        for ch in text.chars() {
            let advance = self.advance(ch);
            if let Some(glyph) = self.glyphs.get(&ch) {
                painter.rect(
                    &self.sheets[glyph.sheet],
                    Rect::new(
                        x0 + pen,
                        y0 + glyph.top,
                        advance,
                        glyph.height as i32,
                    ),
                    [glyph.x, glyph.y, advance as f32, glyph.height],
                    color,
                    Filter::Nearest,
                );
            }
            pen += advance + gap;
        }
    }
}

/// Rightmost opaque column of a glyph cell, relative to the cell's left edge.
fn rightmost_opaque(texture: &Texture, x: f32, y: f32, width: f32, height: f32) -> i32 {
    let x0 = x.round() as i32;
    let y0 = y.round() as i32;
    let w = width.round() as i32;
    let h = height.round() as i32;
    for column in (0..w).rev() {
        for row in 0..h {
            if texture.texel(x0 + column, y0 + row).3 != 0.0 {
                return column;
            }
        }
    }
    0
}

/// Vanilla shadow colour: each channel darkened to a quarter.
pub fn shadow_color(color: u32) -> u32 {
    let alpha = color & 0xFF00_0000;
    alpha | ((color & 0x00FC_FCFC) >> 2)
}
