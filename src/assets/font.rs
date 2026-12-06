//! The vanilla font: the bitmap providers and 26.3's GNU Unifont.
//!
//! Providers are loaded from `assets/minecraft/font/default.json` (through its
//! `include/*` references), so `ascii.png`, `accented.png` and
//! `nonlatin_european.png` all feed the same glyph table. Each bitmap glyph's
//! advance is the rightmost opaque column plus one pixel of spacing.
//!
//! `include/unifont.json` adds the `unihex` providers: GNU Unifont is stored as
//! 16-row hex bitmaps in `font/unifont.zip` (an asset-index download, like the
//! language files), and every script vanilla can draw - CJK, Hangul, Arabic,
//! Thai, Devanagari - comes from there. Glyphs are rasterised into 1-bit
//! textures at twice their drawn size and sampled at half size, which is how
//! vanilla bakes them (`GlyphBitmap.getOversample() == 2`), and the texture is
//! only built when the character is first drawn.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use crate::assets::Texture;
use crate::assets::texture::TextureManager;
use crate::gfx::{Filter, Painter};
use crate::gui::Rect;

/// One drawable glyph: a slice of a bitmap sheet, or a rasterised unifont cell.
#[derive(Clone)]
struct Glyph {
    texture: Arc<Texture>,
    /// Source rect in texels.
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    /// Size the source rect is drawn at, in GUI pixels.
    draw_w: i32,
    draw_h: i32,
    advance: i32,
    /// Top offset from the text origin (bitmap glyphs use `7 - ascent`).
    top: i32,
}

/// A GNU Unifont glyph: 16 rows of bits, trimmed to `width` columns from the
/// left, with the rows left-aligned in the 16 bits.
#[derive(Clone, Copy)]
struct UnihexGlyph {
    rows: [u16; 16],
    width: u8,
}

pub struct Font {
    glyphs: HashMap<char, Glyph>,
    /// Unifont code points, parsed from `include/unifont.json`'s hex archives.
    unihex: HashMap<char, UnihexGlyph>,
    /// Unifont glyphs already rasterised, so a character costs one texture per
    /// process instead of one per frame.
    unihex_cache: Mutex<HashMap<char, Glyph>>,
}

impl Font {
    /// Load the vanilla providers through the texture manager, so a resource
    /// pack can override both the provider JSON and the glyph sheets.
    pub fn load(textures: &TextureManager) -> Result<Self, String> {
        let mut font = Self {
            glyphs: HashMap::new(),
            unihex: HashMap::new(),
            unihex_cache: Mutex::new(HashMap::new()),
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
            if provider_disabled(provider) {
                continue;
            }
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
                Some("unihex") => {
                    let Some(file) = provider.get("hex_file").and_then(Value::as_str) else {
                        continue;
                    };
                    let relative = file.strip_prefix("minecraft:").unwrap_or(file);
                    let Some(bytes) = textures.bytes(relative) else {
                        continue;
                    };
                    let mut overrides = Vec::new();
                    if let Some(list) = provider.get("size_overrides").and_then(Value::as_array) {
                        for entry in list {
                            let (Some(from), Some(to)) = (
                                entry
                                    .get("from")
                                    .and_then(Value::as_str)
                                    .and_then(|text| text.chars().next()),
                                entry
                                    .get("to")
                                    .and_then(Value::as_str)
                                    .and_then(|text| text.chars().next()),
                            ) else {
                                continue;
                            };
                            let left =
                                entry.get("left").and_then(Value::as_u64).unwrap_or(0) as u8;
                            let right =
                                entry.get("right").and_then(Value::as_u64).unwrap_or(15) as u8;
                            overrides.push((from as u32, to as u32, left, right));
                        }
                    }
                    match parse_unihex(&bytes, &overrides) {
                        Ok(glyphs) => self.unihex.extend(glyphs),
                        Err(err) => eprintln!("[font] {relative}: {err}"),
                    }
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
        let cell_width = texture.width as f32 / 16.0;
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
                let advance = advance.max(1);
                self.glyphs.entry(ch).or_insert(Glyph {
                    texture: texture.clone(),
                    x,
                    y,
                    w: advance as f32,
                    h: height as f32,
                    draw_w: advance,
                    draw_h: height,
                    advance,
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
        if let Some(glyph) = self.glyphs.get(&ch) {
            return glyph.advance;
        }
        self.unihex
            .get(&ch)
            .map(UnihexGlyph::advance)
            .unwrap_or(6)
    }

    pub fn width(&self, text: &str) -> i32 {
        // Arabic is measured after shaping, because a lam-alef pair is one
        // glyph in vanilla and two code points in the translation.
        let shaped = crate::assets::arabic::shape(text);
        shaped.chars().map(|ch| self.advance(ch)).sum()
    }

    /// True when every character has a glyph. The three bitmap sheets cover
    /// Latin, Greek and Cyrillic (and Latin-1 punctuation); 26.3's unifont
    /// covers the scripts that need it, CJK and Hangul included.
    pub fn covers(&self, text: &str) -> bool {
        let shaped = crate::assets::arabic::shape(text);
        shaped
            .chars()
            .all(|ch| ch == ' ' || self.glyphs.contains_key(&ch) || self.unihex.contains_key(&ch))
    }

    /// Width of [`draw_bold`](Self::draw_bold), which adds a pixel of gap after
    /// every character.
    pub fn width_bold(&self, text: &str) -> i32 {
        let shaped = crate::assets::arabic::shape(text);
        self.width(shaped.as_ref()) + shaped.chars().count() as i32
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

    /// Italic text: vanilla slants a glyph by shifting the top edge of its
    /// quad one pixel to the right, so the bitmap itself is never re-baked or
    /// mirrored.
    pub fn draw_italic(
        &self,
        painter: &mut Painter,
        text: &str,
        x: i32,
        y: i32,
        color: u32,
        shadow: bool,
    ) {
        if shadow {
            self.render_italic(painter, text, x + 1, y + 1, shadow_color(color));
        }
        self.render_italic(painter, text, x, y, color);
    }

    fn render_italic(&self, painter: &mut Painter, text: &str, x0: i32, y0: i32, color: u32) {
        let visual = visual_order(text);
        let text = visual.as_ref();
        let mut pen = 0;
        for ch in text.chars() {
            let advance = self.advance(ch);
            if let Some(glyph) = self.glyph(ch) {
                let texture = &glyph.texture;
                let x = (x0 + pen) as f32;
                let y = (y0 + glyph.top) as f32;
                let w = glyph.draw_w as f32;
                let h = glyph.draw_h as f32;
                let u0 = glyph.x / texture.width as f32;
                let v0 = glyph.y / texture.height as f32;
                let u1 = (glyph.x + glyph.w) / texture.width as f32;
                let v1 = (glyph.y + glyph.h) / texture.height as f32;
                painter.textured(
                    texture,
                    [[x + 1.0, y], [x + w + 1.0, y], [x + w, y + h], [x, y + h]],
                    [[u0, v0], [u1, v0], [u1, v1], [u0, v1]],
                    color,
                    Filter::Nearest,
                );
            }
            pen += advance;
        }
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
        let visual = visual_order(text);
        let text = visual.as_ref();
        let width = self.width(text) as f32;
        let (sin, cos) = angle.sin_cos();
        let mut pass = |dx: f32, dy: f32, tint: u32| {
            let mut pen = 0.0f32;
            for ch in text.chars() {
                let advance = self.advance(ch) as f32;
                if let Some(glyph) = self.glyph(ch) {
                    let top = glyph.top as f32;
                    let draw_w = glyph.draw_w as f32;
                    let draw_h = glyph.draw_h as f32;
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
                        anchor(pen + draw_w, top),
                        anchor(pen + draw_w, top + draw_h),
                        anchor(pen, top + draw_h),
                    ];
                    let texture = &glyph.texture;
                    let u0 = glyph.x / texture.width as f32;
                    let v0 = glyph.y / texture.height as f32;
                    let u1 = (glyph.x + glyph.w) / texture.width as f32;
                    let v1 = (glyph.y + glyph.h) / texture.height as f32;
                    painter.textured(
                        texture,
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
        let visual = visual_order(text);
        let text = visual.as_ref();
        let mut pen = 0;
        for ch in text.chars() {
            let advance = self.advance(ch);
            if let Some(glyph) = self.glyph(ch) {
                painter.rect(
                    &glyph.texture,
                    Rect::new(
                        x0 + pen,
                        y0 + glyph.top,
                        glyph.draw_w,
                        glyph.draw_h,
                    ),
                    [glyph.x, glyph.y, glyph.w, glyph.h],
                    color,
                    Filter::Nearest,
                );
            }
            pen += advance + gap;
        }
    }

    /// A bitmap glyph, or the unifont cell rasterised on first use.
    fn glyph(&self, ch: char) -> Option<Glyph> {
        if let Some(glyph) = self.glyphs.get(&ch) {
            return Some(glyph.clone());
        }
        if let Ok(cache) = self.unihex_cache.lock() {
            if let Some(glyph) = cache.get(&ch) {
                return Some(glyph.clone());
            }
        }
        let cell = self.unihex.get(&ch)?;
        let glyph = Glyph {
            texture: Arc::new(cell.texture()),
            x: 0.0,
            y: 0.0,
            w: cell.width as f32,
            h: 16.0,
            draw_w: cell.draw_width(),
            draw_h: 8,
            advance: cell.advance(),
            // Unifont's baseline is row 14 of 16, so at half size the cell
            // starts one pixel below the bitmap font's top edge.
            top: 1,
        };
        if let Ok(mut cache) = self.unihex_cache.lock() {
            cache.insert(ch, glyph.clone());
        }
        Some(glyph)
    }
}

impl UnihexGlyph {
    /// `Glyph.getAdvance()`: the bit width halved, plus one pixel of spacing.
    fn advance(&self) -> i32 {
        self.width as i32 / 2 + 1
    }

    /// Width of the half-scale destination rectangle.
    fn draw_width(&self) -> i32 {
        (self.width as i32 / 2).max(1)
    }

    /// The glyph as a white, 1-bit texture. Tinting at draw time supplies the
    /// colour, so only coverage and alpha are stored.
    fn texture(&self) -> Texture {
        let width = self.width as u32;
        let mut data = vec![0u32; width as usize * 16];
        for (row, bits) in self.rows.iter().enumerate() {
            for column in 0..width.min(16) {
                if bits & (0x8000 >> column) != 0 {
                    data[row * width as usize + column as usize] = 0xFFFF_FFFF;
                }
            }
        }
        Texture::new(width, 16, data)
    }
}

/// Vanilla only loads a provider when its `filter` matches the game options.
/// This renderer has no Japanese-glyph-variant and no uniform-font option, so
/// the providers vanilla gates behind those stay off; `default.json` marks
/// `include/default` with `uniform: false`, which is the mode loaded here.
fn provider_disabled(provider: &Value) -> bool {
    let Some(filter) = provider.get("filter") else {
        return false;
    };
    filter.get("jp").and_then(Value::as_bool).unwrap_or(false)
        || filter.get("uniform").and_then(Value::as_bool).unwrap_or(false)
}

/// Parse GNU Unifont's `.hex` archive (`font/unifont.zip`). Each line is
/// `CODE:HEXDATA`; a row is two hex digits for an 8 px glyph and four for a
/// 16 px one. `size_overrides` force a code point range to the given bit
/// columns, exactly like `UnihexProvider.OverrideRange`.
fn parse_unihex(
    bytes: &[u8],
    overrides: &[(u32, u32, u8, u8)],
) -> Result<HashMap<char, UnihexGlyph>, String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|err| err.to_string())?;
    let mut text = None;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|err| err.to_string())?;
        if entry.is_dir() || !entry.name().ends_with(".hex") {
            continue;
        }
        let mut raw = String::new();
        std::io::Read::read_to_string(&mut entry, &mut raw).map_err(|err| err.to_string())?;
        text = Some(raw);
        break;
    }
    let text = text.ok_or_else(|| "no .hex file in the archive".to_owned())?;

    let mut glyphs = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((code, data)) = line.split_once(':') else {
            continue;
        };
        let Ok(code) = u32::from_str_radix(code, 16) else {
            continue;
        };
        let Some(ch) = char::from_u32(code) else {
            continue;
        };
        // 16 rows per glyph, high bits first, like `LineData.line(row)`.
        let per_row = match data.len() {
            64 => 4,
            32 => 2,
            _ => continue,
        };
        let bits = per_row * 4;
        let mut rows = [0u32; 16];
        let mut valid = true;
        for (row, slot) in rows.iter_mut().enumerate() {
            let start = row * per_row;
            match u32::from_str_radix(&data[start..start + per_row], 16) {
                Ok(value) => *slot = value << (32 - bits),
                Err(_) => {
                    valid = false;
                    break;
                }
            }
        }
        if !valid {
            continue;
        }
        let (left, right) = match overrides
            .iter()
            .find(|(from, to, _, _)| (*from..=*to).contains(&code))
        {
            Some((_, _, left, right)) => (*left as u32, *right as u32),
            None => {
                let mask = rows.iter().fold(0, |mask, row| mask | row);
                if mask == 0 {
                    (0, bits as u32)
                } else {
                    (mask.leading_zeros(), 31 - mask.trailing_zeros())
                }
            }
        };
        if right < left || right - left + 1 > 31 {
            continue;
        }
        let width = right - left + 1;
        let mut packed = [0u16; 16];
        for (row, glyph_row) in packed.iter_mut().enumerate() {
            let mut value = 0u16;
            for column in 0..width.min(16) {
                let bit = (rows[row] >> (31 - (left + column))) & 1;
                value |= (bit as u16) << (15 - column);
            }
            *glyph_row = value;
        }
        glyphs.insert(
            ch,
            UnihexGlyph {
                rows: packed,
                width: width.min(u8::MAX as u32) as u8,
            },
        );
    }
    Ok(glyphs)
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

/// UAX #9 classes a single-line menu string can contain. Embeddings and
/// isolates never appear in translation files, so the rules below stop at the
/// weak/neutral ones vanilla's ICU pass applies.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BidiClass {
    L,
    R,
    Al,
    En,
    An,
    Et,
    Es,
    Cs,
    Nsm,
    Ws,
    On,
}

/// Visual order for one line, after Arabic shaping.
///
/// Vanilla runs ICU bidi (`FormattedBidiReorder`) over every string. A
/// string's base direction is the direction of its first strong character
/// (ICU's `DIRECTION_DEFAULT_*`), so an Arabic name reads right to left in an
/// English list while "English (US)" stays left to right on an Arabic screen.
/// Right-to-left runs are reversed character by character and their mirrored
/// characters swapped (`UCharacter.getMirror`), which is what keeps "(" on the
/// correct side; ICU also keeps European/Arabic numbers in their own
/// left-to-right run, so "120" never comes out as "021".
fn visual_order(text: &str) -> Cow<'_, str> {
    // 26.3 shapes Arabic before bidi, so the presentation forms (not the
    // logical letters) are what gets reordered.
    let shaped = crate::assets::arabic::shape(text);
    let text = shaped.as_ref();
    if !text.chars().any(is_right_to_left) {
        return shaped;
    }
    let chars: Vec<char> = text.chars().collect();
    let (resolved, base_right_to_left) = resolve_bidi(&chars);

    let mut runs: Vec<(bool, usize, usize)> = Vec::new();
    let mut start = 0;
    for index in 1..=chars.len() {
        if index == chars.len() || resolved[index] != resolved[start] {
            runs.push((resolved[start], start, index));
            start = index;
        }
    }
    if base_right_to_left {
        runs.reverse();
    }

    let mut out = String::with_capacity(text.len());
    for (right_to_left, start, end) in runs {
        if right_to_left {
            for &ch in chars[start..end].iter().rev() {
                out.push(mirror(ch));
            }
        } else {
            out.extend(&chars[start..end]);
        }
    }
    Cow::Owned(out)
}

/// Resolve every character to LTR or RTL, and report the paragraph direction.
fn resolve_bidi(chars: &[char]) -> (Vec<bool>, bool) {
    let count = chars.len();
    let mut classes: Vec<BidiClass> = chars.iter().map(|&ch| bidi_class(ch)).collect();
    let mut base_right_to_left = false;
    for class in &classes {
        match class {
            BidiClass::L => break,
            BidiClass::R | BidiClass::Al => {
                base_right_to_left = true;
                break;
            }
            _ => {}
        }
    }
    let base = if base_right_to_left {
        BidiClass::R
    } else {
        BidiClass::L
    };

    // W1: combining marks take the class of the character before them.
    for index in 0..count {
        if classes[index] == BidiClass::Nsm {
            classes[index] = if index == 0 {
                base
            } else {
                classes[index - 1]
            };
        }
    }
    // W2: a European number after an Arabic letter becomes Arabic (AN).
    for index in 0..count {
        if classes[index] == BidiClass::En {
            for previous in (0..index).rev() {
                match classes[previous] {
                    BidiClass::Al => {
                        classes[index] = BidiClass::An;
                        break;
                    }
                    BidiClass::L | BidiClass::R => break,
                    _ => {}
                }
            }
        }
    }
    // W3: Arabic letters resolve as ordinary right-to-left.
    for class in &mut classes {
        if *class == BidiClass::Al {
            *class = BidiClass::R;
        }
    }
    // W4: separators between two numbers take the number class.
    for index in 1..count.saturating_sub(1) {
        if classes[index] == BidiClass::Es
            && classes[index - 1] == BidiClass::En
            && classes[index + 1] == BidiClass::En
        {
            classes[index] = BidiClass::En;
        }
        if classes[index] == BidiClass::Cs {
            if classes[index - 1] == BidiClass::En && classes[index + 1] == BidiClass::En {
                classes[index] = BidiClass::En;
            } else if classes[index - 1] == BidiClass::An && classes[index + 1] == BidiClass::An {
                classes[index] = BidiClass::An;
            }
        }
    }
    // W5: terminators adjacent to a European number join it (so "100%" is one
    // left-to-right run).
    let mut index = 0;
    while index < count {
        if classes[index] == BidiClass::Et {
            let start = index;
            while index < count && classes[index] == BidiClass::Et {
                index += 1;
            }
            if (start > 0 && classes[start - 1] == BidiClass::En)
                || (index < count && classes[index] == BidiClass::En)
            {
                for class in &mut classes[start..index] {
                    *class = BidiClass::En;
                }
            }
        } else {
            index += 1;
        }
    }
    // W6: remaining separators and terminators are neutral.
    for class in &mut classes {
        if matches!(
            class,
            BidiClass::Es | BidiClass::Et | BidiClass::Cs
        ) {
            *class = BidiClass::On;
        }
    }
    // W7: a European number after a Latin letter becomes Latin.
    for index in 0..count {
        if classes[index] == BidiClass::En {
            for previous in (0..index).rev() {
                match classes[previous] {
                    BidiClass::L => {
                        classes[index] = BidiClass::L;
                        break;
                    }
                    BidiClass::R => break,
                    _ => {}
                }
            }
        }
    }

    // N0: paired brackets take the direction of the text they wrap, or of the
    // strong text before them when the wrapped text points the other way. This
    // is what keeps "(السعودية)" next to "العربية" in one RTL run, with the
    // mirrors on the outside, and why the closing bracket is not left LTR.
    let base_class = if base_right_to_left {
        BidiClass::R
    } else {
        BidiClass::L
    };
    for (open, close) in bracket_pairs(chars) {
        let mut matching = false;
        let mut opposite = false;
        for class in &classes[open + 1..close] {
            match class {
                BidiClass::L | BidiClass::R if *class == base_class => matching = true,
                BidiClass::L | BidiClass::R => opposite = true,
                _ => {}
            }
        }
        let direction = if matching {
            Some(base_class)
        } else if opposite {
            let previous = (0..open).rev().find_map(|at| match classes[at] {
                BidiClass::L => Some(BidiClass::L),
                BidiClass::R => Some(BidiClass::R),
                _ => None,
            });
            Some(if previous == Some(if base_right_to_left {
                BidiClass::L
            } else {
                BidiClass::R
            }) {
                previous.unwrap_or(base_class)
            } else {
                base_class
            })
        } else {
            None
        };
        if let Some(direction) = direction {
            classes[open] = direction;
            classes[close] = direction;
        }
    }

    // N1/N2, then numbers get their own left-to-right run (level 2).
    let mut resolved: Vec<Option<bool>> = classes
        .iter()
        .map(|&class| match class {
            BidiClass::L => Some(false),
            BidiClass::R => Some(true),
            BidiClass::En | BidiClass::An => Some(false),
            _ => None,
        })
        .collect();
    let mut index = 0;
    while index < count {
        if resolved[index].is_some() {
            index += 1;
            continue;
        }
        let start = index;
        while index < count && resolved[index].is_none() {
            index += 1;
        }
        let previous = (0..start).rev().find_map(|at| strong_direction(&classes, at));
        let next = (index..count).find_map(|at| strong_direction(&classes, at));
        let direction = if previous == next {
            previous.unwrap_or(base_right_to_left)
        } else {
            base_right_to_left
        };
        for slot in &mut resolved[start..index] {
            *slot = Some(direction);
        }
    }
    let resolved = resolved.into_iter().map(|dir| dir.unwrap_or(false)).collect();
    (resolved, base_right_to_left)
}

/// N1's "strong" direction for a neighbour: numbers act as right-to-left.
fn strong_direction(classes: &[BidiClass], index: usize) -> Option<bool> {
    match classes[index] {
        BidiClass::L => Some(false),
        BidiClass::R | BidiClass::En | BidiClass::An => Some(true),
        _ => None,
    }
}

fn bidi_class(ch: char) -> BidiClass {
    let cp = ch as u32;
    if is_combining_mark(ch) {
        return BidiClass::Nsm;
    }
    if ch.is_ascii_digit() {
        return BidiClass::En;
    }
    if matches!(cp, 0x0660..=0x0669 | 0x06F0..=0x06F9 | 0x066B | 0x066C) {
        return BidiClass::An;
    }
    if is_right_to_left(ch) {
        // Arabic, Syriac and Thaana letters have the AL class; the other
        // right-to-left scripts (Hebrew, NKo, Samaritan, Mandaic) use R.
        if matches!(cp, 0x0600..=0x07BF | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF)
            && ch.is_alphabetic()
        {
            return BidiClass::Al;
        }
        if ch.is_alphabetic() {
            return BidiClass::R;
        }
    }
    // Latin, Greek, Cyrillic, CJK, Hangul and every other left-to-right
    // script: the first strong character of a string is what sets its base
    // direction.
    if ch.is_alphabetic() {
        return BidiClass::L;
    }
    match ch {
        '%' | '\u{066A}' | '\u{2030}' | '\u{2031}' | '$' | '\u{00A2}' | '\u{00A3}' | '\u{00A4}'
        | '\u{00A5}' | '\u{20AC}' | '\u{20B9}' | '\u{20BD}' | '\u{20BA}' | '\u{20B4}' | '\u{20AA}'
        | '\u{20A9}' | '\u{20AB}' | '\u{20B1}' | '\u{20B2}' | '\u{20B5}' | '\u{20B8}' | '\u{20A1}'
        | '\u{20AD}' | '\u{20AE}' | '\u{20A6}' | '\u{20A8}' | '\u{20BE}' | '\u{09F3}' | '\u{0E3F}'
        | '\u{17DB}' | '\u{20B0}' | '\u{20AF}' | '\u{20A3}' | '\u{20A4}' | '\u{20A7}' | '\u{20BC}'
        | '\u{00B0}' => BidiClass::Et,
        '+' | '-' | '\u{2212}' => BidiClass::Es,
        ',' | '.' | ':' | '/' | '\u{060C}' => BidiClass::Cs,
        _ if ch.is_whitespace() => BidiClass::Ws,
        _ => BidiClass::On,
    }
}

/// Combining marks that must stay with the character before them. The Arabic
/// ranges mirror `arabic::TRANSPARENT`; the rest are the general diacritic
/// blocks 26.3's unifont can draw.
fn is_combining_mark(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0300..=0x036F
            | 0x0591..=0x05BD
            | 0x05BF..=0x05C7
            | 0x0610..=0x061A
            | 0x064B..=0x065F
            | 0x0670
            | 0x06D6..=0x06ED
            | 0x08CA..=0x08FF
            | 0xFB1E
    )
}

/// Canonical bracket pairs (UAX #9's `Bidi_Paired_Bracket`), enough for menu
/// strings. Returns the matching indices for properly nested pairs.
fn bracket_pairs(chars: &[char]) -> Vec<(usize, usize)> {
    let pair = |ch: char| -> Option<(char, bool)> {
        Some(match ch {
            '(' => (')', true),
            ')' => ('(', false),
            '[' => (']', true),
            ']' => ('[', false),
            '{' => ('}', true),
            '}' => ('{', false),
            '<' => ('>', true),
            '>' => ('<', false),
            '\u{00AB}' => ('\u{00BB}', true),
            '\u{00BB}' => ('\u{00AB}', false),
            '\u{2039}' => ('\u{203A}', true),
            '\u{203A}' => ('\u{2039}', false),
            '\u{FF08}' => ('\u{FF09}', true),
            '\u{FF09}' => ('\u{FF08}', false),
            '\u{FF3B}' => ('\u{FF3D}', true),
            '\u{FF3D}' => ('\u{FF3B}', false),
            '\u{FF5B}' => ('\u{FF5D}', true),
            '\u{FF5D}' => ('\u{FF5B}', false),
            '\u{FE59}' => ('\u{FE5A}', true),
            '\u{FE5A}' => ('\u{FE59}', false),
            _ => return None,
        })
    };
    let mut stack: Vec<(usize, char)> = Vec::new();
    let mut pairs = Vec::new();
    for (index, &ch) in chars.iter().enumerate() {
        let Some((partner, opening)) = pair(ch) else {
            continue;
        };
        if opening {
            stack.push((index, partner));
        } else if let Some(&(open, expected)) = stack.last() {
            if expected == ch {
                stack.pop();
                pairs.push((open, index));
            }
        }
    }
    pairs
}

/// UAX #9's mirrored characters for right-to-left runs.
fn mirror(ch: char) -> char {
    match ch {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '\u{00AB}' => '\u{00BB}',
        '\u{00BB}' => '\u{00AB}',
        '\u{2039}' => '\u{203A}',
        '\u{203A}' => '\u{2039}',
        '\u{201C}' => '\u{201D}',
        '\u{201D}' => '\u{201C}',
        '\u{2018}' => '\u{2019}',
        '\u{2019}' => '\u{2018}',
        '\u{FF08}' => '\u{FF09}',
        '\u{FF09}' => '\u{FF08}',
        '\u{FF3B}' => '\u{FF3D}',
        '\u{FF3D}' => '\u{FF3B}',
        '\u{FF5B}' => '\u{FF5D}',
        '\u{FF5D}' => '\u{FF5B}',
        '\u{FE59}' => '\u{FE5A}',
        '\u{FE5A}' => '\u{FE59}',
        _ => ch,
    }
}

/// Hebrew, Arabic, Syriac, Thaana, NKo and the Arabic presentation forms.
fn is_right_to_left(ch: char) -> bool {
    matches!(
        ch as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF
    )
}

/// Vanilla shadow colour: each channel darkened to a quarter.
pub fn shadow_color(color: u32) -> u32 {
    let alpha = color & 0xFF00_0000;
    alpha | ((color & 0x00FC_FCFC) >> 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn unifont_zip(hex: &str) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut archive = zip::ZipWriter::new(&mut buffer);
            archive
                .start_file("unifont.hex", zip::write::SimpleFileOptions::default())
                .unwrap();
            archive.write_all(hex.as_bytes()).unwrap();
            archive.finish().unwrap();
        }
        buffer.into_inner()
    }

    /// A row is 16 bits for a full-width glyph and 8 for a half-width one,
    /// and the advance is `width / 2 + 1`, exactly as `UnihexProvider` bakes
    /// it (16 px wide → 9 px of text, drawn at 8).
    #[test]
    fn unifont_glyphs_keep_vanilla_advances() {
        let mut hex = String::from("2588:");
        hex.push_str(&"FFFF".repeat(16));
        hex.push('\n');
        hex.push_str("0041:80");
        hex.push_str(&"00".repeat(15));
        hex.push('\n');

        let glyphs = parse_unihex(&unifont_zip(&hex), &[]).unwrap();
        let block = glyphs[&'\u{2588}'];
        assert_eq!(block.width, 16);
        assert_eq!(block.advance(), 9);
        assert_eq!(block.draw_width(), 8);
        assert_eq!(block.rows, [0xFFFF; 16]);

        // The lone pixel trims the glyph to its one set column.
        let pixel = glyphs[&'A'];
        assert_eq!(pixel.width, 1);
        assert_eq!(pixel.advance(), 1);
        assert_eq!(pixel.rows[0], 0x8000);
        assert_eq!(pixel.rows[1], 0);
    }

    /// 26.3's provider forces full-width punctuation and CJK to 16 columns,
    /// even where the hex glyph has a single inked column.
    #[test]
    fn size_overrides_keep_cjk_full_width() {
        let mut hex = String::from("3042:");
        hex.push_str(&"8000".repeat(16));
        hex.push('\n');
        let glyphs = parse_unihex(&unifont_zip(&hex), &[(0x3001, 0x30FF, 0, 15)]).unwrap();
        let glyph = glyphs[&'\u{3042}'];
        assert_eq!(glyph.width, 16);
        assert_eq!(glyph.advance(), 9);
        assert_eq!(glyph.rows[0], 0x8000);
    }

    /// ICU bidi in vanilla turns logical order into visual order per string:
    /// right-to-left names read right to left even in an English list, while
    /// Latin text is untouched. These are ICU 78.3's own outputs, including
    /// the Arabic shaping pass and the mirrored brackets.
    #[test]
    fn right_to_left_text_is_drawn_in_visual_order() {
        assert_eq!(visual_order("English (US)"), "English (US)");
        assert_eq!(
            visual_order("العربية (السعودية)"),
            "(\u{FE94}\u{FEF3}\u{FEA9}\u{FEEE}\u{FECC}\u{FEB4}\u{FEDF}\u{FE8D}) \u{FE94}\u{FEF4}\u{FE91}\u{FEAE}\u{FECC}\u{FEDF}\u{FE8D}"
        );
        assert_eq!(
            visual_order("עברית (ישראל)"),
            "(\u{05DC}\u{05D0}\u{05E8}\u{05E9}\u{05D9}) \u{05EA}\u{05D9}\u{05E8}\u{05D1}\u{05E2}"
        );
        // Numbers keep their left-to-right order inside the reordered text.
        assert_eq!(visual_order("100%"), "100%");
        assert_eq!(
            visual_order("سرعة 120%"),
            "%120 \u{FE94}\u{FECB}\u{FEAE}\u{FEB3}"
        );
        // Persian and Urdu have letters with no Forms-B glyph; they stay in
        // their base form but are still ordered and mirrored like the rest.
        assert_eq!(
            visual_order("فارسی (ایران)"),
            "(\u{FEE5}\u{FE8D}\u{FEAE}\u{06CC}\u{FE8D}) \u{06CC}\u{FEB3}\u{FEAD}\u{FE8E}\u{FED3}"
        );
        assert_eq!(
            visual_order("اردو (پاکستان)"),
            "(\u{FEE5}\u{FE8E}\u{FE98}\u{FEB4}\u{06A9}\u{FE8E}\u{067E}) \u{FEED}\u{FEA9}\u{FEAD}\u{FE8D}"
        );
        // A number followed by Arabic text keeps the percent with the number.
        assert_eq!(
            visual_order("100% دقيقة"),
            "\u{FE94}\u{FED8}\u{FEF4}\u{FED7}\u{FEA9} 100%"
        );
        // The same rules in a mixed sentence: Latin stays where it was, the
        // Arabic runs reverse, and the brackets between two RTL runs mirror.
        assert_eq!(
            visual_order("Language: العربية (السعودية) ok"),
            "Language: (\u{FE94}\u{FEF3}\u{FEA9}\u{FEEE}\u{FECC}\u{FEB4}\u{FEDF}\u{FE8D}) \u{FE94}\u{FEF4}\u{FE91}\u{FEAE}\u{FECC}\u{FEDF}\u{FE8D} ok"
        );
    }

    /// The bitmap sheets stop at Latin/Greek/Cyrillic; the unifont map extends
    /// coverage to every script 26.3 ships a translation for, and a glyph's
    /// texture is built once and cached.
    #[test]
    fn unifont_extends_coverage_and_caches_glyphs() {
        let mut font = Font {
            glyphs: HashMap::new(),
            unihex: HashMap::new(),
            unihex_cache: Mutex::new(HashMap::new()),
        };
        assert!(!font.covers("日本語"));
        font.unihex.insert(
            '\u{65e5}',
            UnihexGlyph {
                rows: [0xFFFF; 16],
                width: 16,
            },
        );
        assert!(font.covers("日"));
        assert!(!font.covers("本"));
        assert_eq!(font.advance('日'), 9);

        let first = font.glyph('日').expect("rasterised glyph");
        assert_eq!(first.texture.width, 16);
        assert_eq!(first.texture.height, 16);
        assert_eq!(first.draw_w, 8);
        assert_eq!(first.draw_h, 8);
        let second = font.glyph('日').expect("cached glyph");
        assert!(Arc::ptr_eq(&first.texture, &second.texture));
    }
}
