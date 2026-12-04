//! The first-launch screen shown while the vanilla assets are downloaded.
//!
//! It cannot use the game's font or any GUI texture: those are exactly what is
//! missing on a fresh install. Everything here is drawn from a tiny built-in
//! 3x5 bitmap font and a 1x1 white texture, so the screen works before a single
//! asset exists on disk.

use std::sync::{Arc, OnceLock};

use crate::assets::download::Progress;
use crate::assets::Texture;
use crate::gfx::{software, Frame, Painter};
use crate::gui::{Rect, Ui};

const BACKGROUND: u32 = 0xFF10_1010;
const SHADOW: u32 = 0xFF00_0000;
const TEXT: u32 = 0xFFE0_E0E0;
const ACCENT: u32 = 0xFF55_FF55;
const BAR_BORDER: u32 = 0xFFA0_A0A0;
const BAR_TRACK: u32 = 0xFF30_3030;
const BAR_FILL: u32 = 0xFF55_FF55;
const ERROR: u32 = 0xFFFF_5555;

fn white() -> Arc<Texture> {
    static WHITE: OnceLock<Arc<Texture>> = OnceLock::new();
    Arc::clone(WHITE.get_or_init(|| Arc::new(software::white_texture())))
}

/// 3x5 glyphs, one string of five rows per character. Only what the loading
/// screen can print; unknown characters render as a space.
fn glyph(ch: char) -> [&'static str; 5] {
    match ch.to_ascii_uppercase() {
        'A' => ["010", "101", "111", "101", "101"],
        'B' => ["110", "101", "110", "101", "110"],
        'C' => ["011", "100", "100", "100", "011"],
        'D' => ["110", "101", "101", "101", "110"],
        'E' => ["111", "100", "110", "100", "111"],
        'F' => ["111", "100", "110", "100", "100"],
        'G' => ["011", "100", "101", "101", "011"],
        'H' => ["101", "101", "111", "101", "101"],
        'I' => ["111", "010", "010", "010", "111"],
        'J' => ["001", "001", "001", "101", "010"],
        'K' => ["101", "101", "110", "101", "101"],
        'L' => ["100", "100", "100", "100", "111"],
        'M' => ["101", "111", "111", "101", "101"],
        'N' => ["110", "101", "101", "101", "101"],
        'O' => ["010", "101", "101", "101", "010"],
        'P' => ["110", "101", "110", "100", "100"],
        'Q' => ["010", "101", "101", "111", "011"],
        'R' => ["110", "101", "110", "101", "101"],
        'S' => ["011", "100", "010", "001", "110"],
        'T' => ["111", "010", "010", "010", "010"],
        'U' => ["101", "101", "101", "101", "111"],
        'V' => ["101", "101", "101", "101", "010"],
        'W' => ["101", "101", "111", "111", "101"],
        'X' => ["101", "101", "010", "101", "101"],
        'Y' => ["101", "101", "010", "010", "010"],
        'Z' => ["111", "001", "010", "100", "111"],
        '0' => ["111", "101", "101", "101", "111"],
        '1' => ["010", "110", "010", "010", "111"],
        '2' => ["110", "001", "010", "100", "111"],
        '3' => ["111", "001", "011", "001", "111"],
        '4' => ["101", "101", "111", "001", "001"],
        '5' => ["111", "100", "110", "001", "110"],
        '6' => ["011", "100", "111", "101", "111"],
        '7' => ["111", "001", "010", "010", "010"],
        '8' => ["111", "101", "111", "101", "111"],
        '9' => ["111", "101", "111", "001", "110"],
        '.' => ["000", "000", "000", "000", "010"],
        ',' => ["000", "000", "000", "010", "100"],
        ':' => ["000", "010", "000", "010", "000"],
        '-' => ["000", "000", "111", "000", "000"],
        '/' => ["001", "001", "010", "100", "100"],
        '%' => ["101", "001", "010", "100", "101"],
        '(' => ["001", "010", "010", "010", "001"],
        ')' => ["100", "010", "010", "010", "100"],
        '!' => ["010", "010", "010", "000", "010"],
        '\'' => ["010", "010", "000", "000", "000"],
        _ => ["000", "000", "000", "000", "000"],
    }
}

const GLYPH_WIDTH: i32 = 3;
const GLYPH_HEIGHT: i32 = 5;

fn text_width(text: &str, scale: i32) -> i32 {
    let count = text.chars().count() as i32;
    if count == 0 {
        0
    } else {
        count * (GLYPH_WIDTH + 1) * scale - scale
    }
}

fn draw_text(
    painter: &mut Painter,
    text: &str,
    x: i32,
    y: i32,
    scale: i32,
    color: u32,
    shadow: bool,
) {
    if shadow {
        draw_text(painter, text, x + scale, y + scale, scale, SHADOW, false);
    }
    let white = white();
    let mut cursor = x;
    for ch in text.chars() {
        for (row, bits) in glyph(ch).iter().enumerate() {
            for (column, bit) in bits.bytes().enumerate() {
                if bit == b'1' {
                    painter.fill(
                        &white,
                        Rect::new(
                            cursor + column as i32 * scale,
                            y + row as i32 * scale,
                            scale,
                            scale,
                        ),
                        color,
                    );
                }
            }
        }
        cursor += (GLYPH_WIDTH + 1) * scale;
    }
}

fn draw_centered(
    painter: &mut Painter,
    text: &str,
    center_x: i32,
    y: i32,
    scale: i32,
    color: u32,
) {
    draw_text(
        painter,
        text,
        center_x - text_width(text, scale) / 2,
        y,
        scale,
        color,
        true,
    );
}

/// Break a message into lines that fit the window at `scale`.
fn wrap(text: &str, max_width: i32, scale: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_owned()
        } else {
            format!("{line} {word}")
        };
        if text_width(&candidate, scale) <= max_width || line.is_empty() {
            line = candidate;
        } else {
            lines.push(std::mem::take(&mut line));
            line = word.to_owned();
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

/// Draw the boot screen. `progress.failed` switches it to the error state;
/// the app then offers retry (R) and quit (Escape).
pub fn render(frame: &mut Frame, ui: Ui, progress: &Progress) {
    let mut painter = Painter::new(frame);
    let white = white();
    painter.fill(&white, Rect::new(0, 0, ui.width, ui.height), BACKGROUND);

    let center = ui.width / 2;
    let failed = progress.failed.is_some();
    let title = if failed {
        "DOWNLOAD FAILED"
    } else {
        progress.stage.as_str()
    };
    let title_scale = if ui.width < 260 { 2 } else { 3 };
    draw_centered(
        &mut painter,
        title,
        center,
        ui.height / 2 - 42,
        title_scale,
        if failed { ERROR } else { ACCENT },
    );

    // Vanilla-style bordered bar with a smooth fill.
    let bar_width = (ui.width - 40).clamp(80, 240);
    let bar = Rect::new(center - bar_width / 2, ui.height / 2 - 12, bar_width, 12);
    painter.fill(&white, bar, BAR_BORDER);
    painter.fill(
        &white,
        Rect::new(bar.x + 1, bar.y + 1, bar.w - 2, bar.h - 2),
        BAR_TRACK,
    );
    let filled = ((bar.w - 2) as f32 * progress.fraction()).round() as i32;
    if filled > 0 {
        painter.fill(
            &white,
            Rect::new(bar.x + 1, bar.y + 1, filled, bar.h - 2),
            BAR_FILL,
        );
    }

    let percent = format!("{}%", (progress.fraction() * 100.0).round() as i32);
    draw_centered(&mut painter, &percent, center, bar.y + bar.h + 8, 2, TEXT);

    if failed {
        let message = progress
            .failed
            .clone()
            .unwrap_or_else(|| "unknown error".to_owned());
        let mut y = bar.y + bar.h + 30;
        for line in wrap(&message, ui.width - 32, 1) {
            draw_centered(&mut painter, &line, center, y, 1, TEXT);
            y += GLYPH_HEIGHT + 3;
        }
        draw_centered(
            &mut painter,
            "CHECK YOUR CONNECTION, PRESS R TO RETRY OR ESC TO QUIT",
            center,
            y + 12,
            1,
            TEXT,
        );
        return;
    }

    let message = if progress.message.is_empty() {
        "PLEASE WAIT".to_owned()
    } else {
        progress.message.to_uppercase()
    };
    let mut y = bar.y + bar.h + 30;
    for line in wrap(&message, ui.width - 32, 2).into_iter().take(2) {
        draw_centered(&mut painter, &line, center, y, 2, TEXT);
        y += GLYPH_HEIGHT * 2 + 8;
    }
    if progress.files_total > 0 {
        draw_centered(
            &mut painter,
            &format!(
                "{} / {} FILES",
                progress.files_done, progress.files_total
            ),
            center,
            y,
            1,
            TEXT,
        );
    }
}
