//! 26.3's tooltip box, ported from `TooltipRenderUtil` and
//! `MenuTooltipPositioner`.
//!
//! The box is the `tooltip/background` nine-slice (100x100, 9 px border) with
//! the `tooltip/frame` nine-slice (10 px border) over it, 3 px of padding
//! inside that border, 10 px per text line and a 12 px cursor offset. Menu
//! tooltips follow `MenuTooltipPositioner`: they hang below the hovered widget
//! and flip above it when the bottom of the screen is close, sliding with the
//! pointer inside the widget.
//!
//! Text is split at vanilla's 170 px `Tooltip.splitTooltip` width. The box is
//! then shifted until its *background* fits the screen. Vanilla's own
//! positioner only keeps the text origin in range, so a tooltip near the top
//! or left edge still hangs a frame-width off-screen; that is the case the
//! tooltip-fix mods patch.

use crate::assets::Assets;
use crate::assets::font::Font;
use crate::gfx::Painter;
use crate::gui::Rect;

const WHITE: u32 = 0xFFFF_FFFF;

/// `TooltipRenderUtil.MOUSE_OFFSET`, also how far the background extends past
/// the content on each side.
pub const MOUSE_OFFSET: i32 = 12;
/// `TooltipRenderUtil.PADDING`, inside the nine-slice's 9 px border.
pub const PADDING: i32 = 3;
/// `TooltipRenderUtil.MARGIN`, the left edge a flipped tooltip stops at.
pub const MARGIN: i32 = 9;
/// `tooltip/background.png`'s nine-slice border (its `.mcmeta`).
const BACKGROUND_BORDER: i32 = 9;
/// `tooltip/frame.png`'s nine-slice border (its `.mcmeta`).
const FRAME_BORDER: i32 = 10;
/// `TooltipRenderUtil` slices both sprites from a 100x100 sheet.
const SPRITE_SIZE: u32 = 100;
/// `ClientTextTooltip.getHeight`.
pub const LINE_HEIGHT: i32 = 10;
/// `GuiGraphicsExtractor.tooltip` starts its height at -2 so the last line's
/// descender room does not count towards the box; the text still advances by a
/// full [`LINE_HEIGHT`] per line.
const CONTENT_HEIGHT_BIAS: i32 = 2;
/// `Tooltip.splitTooltip` wraps tooltips at 170 px.
pub const MAX_TEXT_WIDTH: i32 = 170;

pub struct Layout {
    /// The background/frame box in GUI pixels, shifted to stay on-screen.
    pub background: Rect,
    /// The wrapped text, one entry per 10 px line.
    pub lines: Vec<String>,
}

impl Layout {
    fn content_x(&self) -> i32 {
        self.background.x + PADDING + BACKGROUND_BORDER
    }

    fn content_y(&self) -> i32 {
        self.background.y + PADDING + BACKGROUND_BORDER
    }
}

/// `Font.split` on a `Component`: explicit newlines start a new line (and an
/// empty paragraph keeps its blank line), and each paragraph is word-wrapped.
pub fn split(font: &Font, text: &str, max_width: i32) -> Vec<String> {
    let max_width = max_width.max(1);
    let mut lines = Vec::new();
    for paragraph in text.split('\n') {
        if paragraph.is_empty() {
            lines.push(String::new());
            continue;
        }
        let wrapped = font.wrap(paragraph, max_width);
        if wrapped.is_empty() {
            lines.push(String::new());
        } else {
            lines.extend(wrapped);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// `Mth.lerp(min(|value - anchor|, height) / height, height - 3, 5)` as an
/// integer: how far the tooltip slides towards the widget's far edge.
fn get_offset(value: i32, anchor: i32, height: i32) -> i32 {
    let height = height.max(1);
    let t = (value - anchor).abs().min(height) as f32 / height as f32;
    let start = (height - 3) as f32;
    (start + t * (5.0 - start)).round() as i32
}

/// `MenuTooltipPositioner.positionTooltip`: the return value is the text
/// origin, not the background origin.
fn menu_position(
    screen: (i32, i32),
    mouse: (i32, i32),
    size: (i32, i32),
    widget: Rect,
) -> (i32, i32) {
    let (screen_w, screen_h) = screen;
    let (width, height) = size;

    let mut x = mouse.0 + MOUSE_OFFSET;
    if x + width > screen_w - 5 {
        x = (mouse.0 - MOUSE_OFFSET - width).max(MARGIN);
    }

    // Vanilla adds 3 before calling `getOffset`, so both the slide and the
    // flip measure from `mouse.y + 3`, not from the pointer itself.
    let mut y = mouse.1 + 3;
    let tooltip_height = height + 6;
    // `bottom() + 3 + getOffset(0, 0, height())`, where room below is measured
    // one widget height past its bottom edge.
    let anchor = widget.y + widget.h + 3 + get_offset(0, 0, widget.h);
    if anchor + tooltip_height <= screen_h - 5 {
        y += get_offset(y, widget.y, widget.h);
    } else {
        y -= tooltip_height + get_offset(y, widget.y + widget.h, widget.h);
    }
    (x, y)
}

/// Wrap the text and place the box for `text`, hovering `widget` at `mouse`.
pub fn layout(
    font: &Font,
    text: &str,
    screen: (i32, i32),
    mouse: (i32, i32),
    widget: Rect,
) -> Layout {
    // The background is 24 px wider and taller than the text (3 px padding
    // plus the 9 px border on each side), so a very narrow screen caps the
    // text before the box can overflow.
    let inset = 2 * (PADDING + BACKGROUND_BORDER);
    let max_width = MAX_TEXT_WIDTH.min(screen.0 - inset).max(1);
    let lines = split(font, text, max_width);
    let text_width = lines.iter().map(|line| font.width(line)).max().unwrap_or(0);
    // `tempHeight` is -2 plus 10 per line: the box ends one line-height above
    // the text's nominal bottom, which is what makes it two pixels shorter than
    // the sum of the lines.
    let text_height = lines.len() as i32 * LINE_HEIGHT - CONTENT_HEIGHT_BIAS;

    let (x, y) = menu_position(
        screen,
        mouse,
        (text_width, text_height),
        widget,
    );
    let background_width = text_width + inset;
    let background_height = text_height + inset;
    // `extractTooltipBackground` draws from `x - 12, y - 12`. Clamp that rect,
    // not the text origin, so neither the frame nor the fill leaves the GUI.
    let background = Rect::new(
        (x - MOUSE_OFFSET).clamp(0, (screen.0 - background_width).max(0)),
        (y - MOUSE_OFFSET).clamp(0, (screen.1 - background_height).max(0)),
        background_width,
        background_height,
    );
    Layout { background, lines }
}

/// Draw a laid-out tooltip: background, frame, then the shadowed text.
pub fn draw(painter: &mut Painter, assets: &Assets, layout: &Layout) {
    let box_rect = layout.background;
    painter.nine_slice(
        &assets.tooltip_background,
        box_rect,
        0.0,
        0.0,
        SPRITE_SIZE,
        SPRITE_SIZE,
        BACKGROUND_BORDER as u32,
        BACKGROUND_BORDER as u32,
        WHITE,
    );
    painter.nine_slice(
        &assets.tooltip_frame,
        box_rect,
        0.0,
        0.0,
        SPRITE_SIZE,
        SPRITE_SIZE,
        FRAME_BORDER as u32,
        FRAME_BORDER as u32,
        WHITE,
    );
    let x = layout.content_x();
    let top = layout.content_y();
    for (index, line) in layout.lines.iter().enumerate() {
        assets.font.draw(
            painter,
            line,
            x,
            top + index as i32 * LINE_HEIGHT,
            WHITE,
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{layout, split, LINE_HEIGHT, MAX_TEXT_WIDTH, MOUSE_OFFSET};
    use crate::assets::Assets;
    use crate::gui::Rect;

    fn assets() -> Assets {
        Assets::load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("assets")
    }

    /// `Tooltip.splitTooltip` keeps a paragraph break and wraps at 170 px.
    #[test]
    fn tooltip_text_splits_at_vanillas_width_and_keeps_blank_lines() {
        let assets = assets();
        let lines = split(&assets.font, "one\n\ntwo", MAX_TEXT_WIDTH);
        assert_eq!(lines, vec!["one", "", "two"]);
        let long = "A description that is definitely wider than one hundred and seventy pixels so it has to wrap.";
        let wrapped = split(&assets.font, long, MAX_TEXT_WIDTH);
        assert!(wrapped.len() > 1, "{wrapped:?}");
        for line in &wrapped {
            assert!(
                assets.font.width(line) <= MAX_TEXT_WIDTH,
                "{line:?} is {} px",
                assets.font.width(line)
            );
        }
    }

    /// The tooltip-fix behaviour: wherever the pointer is and whichever widget
    /// it hovers, the box itself stays inside the screen.
    #[test]
    fn tooltip_boxes_never_leave_the_screen() {
        let assets = assets();
        let screen = (427, 240);
        let text = "Settings that are explained by a tooltip long enough to wrap over several lines of text.";
        let widgets = [
            Rect::new(0, 0, 150, 20),
            Rect::new(277, 0, 150, 20),
            Rect::new(0, 220, 150, 20),
            Rect::new(277, 220, 150, 20),
            Rect::new(5, 5, 20, 20),
        ];
        let mouses = [
            (0, 0),
            (426, 0),
            (0, 239),
            (426, 239),
            (417, 230),
            (10, 235),
        ];
        for mouse in mouses {
            for widget in widgets {
                let placed = layout(&assets.font, text, screen, mouse, widget);
                let box_rect = placed.background;
                assert!(
                    box_rect.x >= 0 && box_rect.y >= 0,
                    "{mouse:?}/{widget:?} starts at {:?}",
                    (box_rect.x, box_rect.y)
                );
                assert!(
                    box_rect.x + box_rect.w <= screen.0,
                    "{mouse:?}/{widget:?} is {} wide at {}",
                    box_rect.w,
                    box_rect.x
                );
                assert!(
                    box_rect.y + box_rect.h <= screen.1,
                    "{mouse:?}/{widget:?} is {} tall at {}",
                    box_rect.h,
                    box_rect.y
                );
            }
        }
    }

    /// Away from the edges the placement is vanilla's: text starts 12 px right
    /// of the cursor, the box hangs below the hovered widget and the content is
    /// inset by the 3 px padding plus the 9 px border.
    #[test]
    fn placement_matches_the_menu_positioner_away_from_the_edges() {
        let assets = assets();
        let screen = (427, 240);
        let mouse = (100, 110);
        let widget = Rect::new(60, 100, 150, 20);
        let placed = layout(&assets.font, "Hi", screen, mouse, widget);
        assert_eq!(placed.lines, vec!["Hi"]);
        let box_rect = placed.background;
        // x = mouse + 12, background = x - 12.
        assert_eq!(box_rect.x, mouse.0);
        // The menu positioner puts the box at `mouse.y + 3 + offset`, and the
        // offset is 9 for a pointer halfway down a 20 px widget (vanilla feeds
        // the already-offset `mouse.y + 3` to `getOffset`).
        assert_eq!(box_rect.y, mouse.1 + 3 + 9 - MOUSE_OFFSET);
        // `GuiGraphicsExtractor.tooltip` starts the content height at -2, so a
        // single line is 8 px tall, not 10.
        assert_eq!(box_rect.h, LINE_HEIGHT - 2 + 2 * MOUSE_OFFSET);
        assert_eq!(
            placed.content_x(),
            box_rect.x + MOUSE_OFFSET,
            "text is 12 px inside the frame"
        );
    }
}
