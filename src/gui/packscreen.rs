//! `PackSelectionScreen`: the vanilla 1.20.1 resource pack list.
//!
//! Geometry is taken from the 1.20.1 screen itself, not from a screenshot:
//! `PackSelectionScreen.init()` creates two 200 px lists at `width/2 - 204` and
//! `width/2 + 4` whose list area runs from `y = 32` to `height - 51`, with
//! `TransferableSelectionList` passing `itemHeight = 36` and a 13 px header
//! (`(int)(9 * 1.5)`) to `AbstractSelectionList`. Rows therefore start at
//! `y0 + 4 + header = 49` and are 32 px tall inside their 36 px slot. The
//! screen title sits at `y = 8`, the drag-and-drop hint at `y = 20`, and the
//! two footer buttons are 150x20 at `height - 48`.
//!
//! Modern versions draw this screen over the rotating panorama like every
//! other menu: the backdrop is the panorama (blurred when the menu blur is
//! on), and each list darkens its own rect with a translucent black quad, which
//! is what keeps the pack names readable over the panorama.

use std::sync::Arc;

use crate::assets::Assets;
use crate::assets::pack::Pack;
use crate::gfx::{Filter, Frame, Painter, PanoramaFaces};
use crate::gui::menu::{self, Action};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{Hit, Widgets};
use crate::gui::{Rect, Ui};

const WHITE: u32 = 0xFFFF_FFFF;
/// A move the stack does not allow: the button is still drawn so both always
/// show, dimmed until the row can move that way.
const DISABLED: u32 = 0xFF60_6060;
const GREY: u32 = 0xFF80_8080;
const ERROR: u32 = 0xFFFF_5555;
/// `-8978432`: vanilla's incompatible-pack bar behind the row.
const INCOMPATIBLE: u32 = 0xFF77_0000;
/// `-1601138544`: the translucent wash over a hovered pack icon.
const ICON_HIGHLIGHT: u32 = 0xA090_9090;
/// The wash over a list's rect: modern versions do not tile dirt there, they
/// darken the panorama behind the rows so the pack names stay readable.
const LIST_BACKGROUND: u32 = 0x8C00_0000;

const LIST_WIDTH: i32 = 200;
const LIST_TOP: i32 = 32;
/// Rows stop this far above the bottom edge: `height - 55 + 4`.
const LIST_BOTTOM_GAP: i32 = 51;
const ROW_HEIGHT: i32 = 36;
/// `itemHeight - 4`: the height handed to `PackEntry.render`.
const ENTRY_HEIGHT: i32 = 32;
const HEADER_HEIGHT: i32 = 13;
const HEADER_Y: i32 = 35;
const TITLE_Y: i32 = 8;
const DROP_INFO_Y: i32 = 20;
const TEXT_WIDTH: i32 = 157;
const SCROLLBAR_WIDTH: i32 = 6;
/// Vanilla scrolls half a row per notch.
const SCROLL_STEP: i32 = 18;
const BUTTON_WIDTH: i32 = 150;
const BUTTON_HEIGHT: i32 = 20;

pub const OPEN_FOLDER_ID: u32 = 400;
pub const DONE_ID: u32 = 401;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    Available,
    Selected,
}

#[derive(Default)]
pub struct PackScreenState {
    pub available_scroll: i32,
    pub selected_scroll: i32,
}

impl PackScreenState {
    pub fn scroll_of(&self, list: List) -> i32 {
        match list {
            List::Available => self.available_scroll,
            List::Selected => self.selected_scroll,
        }
    }

    fn scroll_mut(&mut self, list: List) -> &mut i32 {
        match list {
            List::Available => &mut self.available_scroll,
            List::Selected => &mut self.selected_scroll,
        }
    }
}

pub fn list_rect(ui: Ui, list: List) -> Rect {
    let x = match list {
        List::Available => ui.width / 2 - 4 - LIST_WIDTH,
        List::Selected => ui.width / 2 + 4,
    };
    Rect::new(x, LIST_TOP, LIST_WIDTH, (ui.height - LIST_BOTTOM_GAP - LIST_TOP).max(0))
}

/// `AbstractSelectionList.getRowTop`: `y0 + 4 - scroll + index * itemHeight +
/// headerHeight`.
fn row_top(index: usize, scroll: i32) -> i32 {
    LIST_TOP + 4 + HEADER_HEIGHT + index as i32 * ROW_HEIGHT - scroll
}

fn row_count(assets: &Assets, list: List) -> usize {
    match list {
        List::Available => assets
            .packs
            .available
            .iter()
            .filter(|pack| !assets.packs.is_applied(&pack.id))
            .count(),
        // Every applied pack, including the built-in one at its place in the
        // stack; the default row is only pinned at the bottom until it moves.
        List::Selected => assets.packs.applied.len(),
    }
}

fn available_at(assets: &Assets, index: usize) -> Option<&Arc<Pack>> {
    assets
        .packs
        .available
        .iter()
        .filter(|pack| !assets.packs.is_applied(&pack.id))
        .nth(index)
}

/// Applied packs from highest to lowest priority; the list holds the built-in
/// pack in its own place, which is what lets packs sit below it.
fn selected_at(assets: &Assets, index: usize) -> Option<&Arc<Pack>> {
    let applied = &assets.packs.applied;
    let id = applied.get(applied.len().checked_sub(1 + index)?)?;
    if id == crate::assets::pack::VANILLA_ID {
        Some(&assets.packs.vanilla)
    } else {
        assets.packs.pack(id)
    }
}

fn row_at(assets: &Assets, ui: Ui, state: &PackScreenState, mouse: (i32, i32)) -> Option<(List, usize)> {
    for list in [List::Selected, List::Available] {
        let rect = list_rect(ui, list);
        if !rect.contains(mouse.0, mouse.1) || mouse.0 >= rect.x + rect.w - SCROLLBAR_WIDTH {
            continue;
        }
        let scroll = state.scroll_of(list);
        let rows = row_count(assets, list);
        for index in 0..rows {
            let top = row_top(index, scroll);
            if mouse.1 >= top && mouse.1 < top + ROW_HEIGHT {
                // Keep the header area from selecting the first row.
                if mouse.1 >= LIST_TOP + HEADER_HEIGHT + 4 {
                    return Some((list, index));
                }
            }
        }
    }
    None
}

fn max_scroll(assets: &Assets, ui: Ui, list: List) -> i32 {
    let content = HEADER_HEIGHT + 4 + row_count(assets, list) as i32 * ROW_HEIGHT;
    (content - list_rect(ui, list).h).max(0)
}

pub fn pack_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let mut widgets = Widgets::new();
    widgets.button(
        Rect::new(
            ui.width / 2 - 154,
            ui.height - 48,
            BUTTON_WIDTH,
            BUTTON_HEIGHT,
        ),
        assets.text("pack.openFolder"),
        OPEN_FOLDER_ID,
    );
    widgets.button(
        Rect::new(
            ui.width / 2 + 4,
            ui.height - 48,
            BUTTON_WIDTH,
            BUTTON_HEIGHT,
        ),
        assets.text("gui.done"),
        DONE_ID,
    );
    widgets
}

/// `PackEntry.render` truncates to 157 px and appends an ellipsis, cutting the
/// text so the ellipsis itself fits.
fn draw_trimmed(
    painter: &mut Painter,
    assets: &Assets,
    text: &str,
    x: i32,
    y: i32,
    max_width: i32,
    color: u32,
) {
    let font = &assets.font;
    if font.width(text) <= max_width {
        font.draw(painter, text, x, y, color, true);
        return;
    }
    let ellipsis = "...";
    let budget = max_width - font.width(ellipsis);
    let mut pen = 0;
    let mut cut = 0;
    for (index, ch) in text.char_indices() {
        let advance = font.advance(ch);
        if pen + advance > budget {
            cut = index;
            break;
        }
        pen += advance;
        cut = index + ch.len_utf8();
    }
    font.draw(painter, &text[..cut], x, y, color, true);
    font.draw(painter, ellipsis, x + pen, y, color, true);
}

#[allow(clippy::too_many_arguments)]
fn draw_list(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    list: List,
    state: &PackScreenState,
    mouse: (i32, i32),
) {
    let rect = list_rect(ui, list);
    let scroll = state.scroll_of(list);
    let rows = row_count(assets, list);

    if rect.w > 0 && rect.h > 0 {
        painter.fill(&assets.white, rect, LIST_BACKGROUND);
    }

    painter.push_clip(rect);
    let first = ((scroll - HEADER_HEIGHT - 4).max(0) / ROW_HEIGHT) as usize;
    let visible = (rect.h / ROW_HEIGHT + 2) as usize;
    for index in first..(first + visible).min(rows) {
        let y = row_top(index, scroll);
        let pack = match list {
            List::Available => available_at(assets, index),
            List::Selected => selected_at(assets, index),
        };
        let Some(pack) = pack else {
            continue;
        };
        let hovered = mouse.0 >= rect.x
            && mouse.0 < rect.x + rect.w - SCROLLBAR_WIDTH
            && mouse.1 >= y
            && mouse.1 < y + ROW_HEIGHT;
        draw_row(painter, assets, list, pack, rect.x, y, hovered, mouse);
    }
    painter.pop_clip();

    // Header: `renderHeader` draws the list title centred at `y0 + 3`, bold
    // and underlined.
    let label = match list {
        List::Available => assets.text("pack.available.title"),
        List::Selected => assets.text("pack.selected.title"),
    };
    draw_header(painter, assets, &label, rect.center_x());

    draw_scrollbar(painter, assets, ui, list, state, mouse);
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    painter: &mut Painter,
    assets: &Assets,
    list: List,
    pack: &Arc<Pack>,
    x: i32,
    y: i32,
    hovered: bool,
    mouse: (i32, i32),
) {
    if pack.incompatible {
        painter.fill(
            &assets.white,
            Rect::new(x - 1, y - 1, LIST_WIDTH - 9, ENTRY_HEIGHT),
            INCOMPATIBLE,
        );
    }

    let icon = match &pack.icon {
        Some(icon) => Arc::clone(icon),
        None => Arc::clone(&assets.unknown_pack),
    };
    // Vanilla blits the icon declaring a 32x32 texture, i.e. the whole image
    // scaled into the 32 px cell, which also covers 64x64 `pack.png` files.
    painter.rect(
        &icon,
        Rect::new(x, y, 32, 32),
        [0.0, 0.0, icon.width as f32, icon.height as f32],
        WHITE,
        Filter::Nearest,
    );

    if hovered {
        painter.fill(
            &assets.white,
            Rect::new(x, y, 32, 32),
            ICON_HIGHLIGHT,
        );
        draw_arrows(painter, assets, list, pack, x, y, mouse);
    }

    let name = assets.pack_name(pack);
    draw_trimmed(painter, assets, &name, x + 34, y + 1, TEXT_WIDTH, WHITE);
    if pack.incompatible {
        draw_trimmed(
            painter,
            assets,
            &assets.text("pack.incompatible"),
            x + 34,
            y + 12,
            TEXT_WIDTH,
            ERROR,
        );
        return;
    }
    // `PackEntry.render` word-wraps the description to 157 px and draws at
    // most two lines, so a long description continues on a third row instead
    // of disappearing into an ellipsis on the second.
    let description = assets.pack_description(pack);
    for (line, text) in assets
        .font
        .wrap(&description, TEXT_WIDTH)
        .iter()
        .take(2)
        .enumerate()
    {
        assets
            .font
            .draw(painter, text, x + 34, y + 12 + line as i32 * 9, GREY, true);
    }
}

/// Bold and underlined header text. The bitmap font has no bold face, so bold
/// is the glyph drawn one pixel to the right of itself, exactly how vanilla's
/// text renderer fakes it.
fn draw_header(painter: &mut Painter, assets: &Assets, label: &str, center_x: i32) {
    let font = &assets.font;
    let width = font.width_bold(label);
    let x = center_x - width / 2;
    font.draw_bold(painter, label, x, HEADER_Y, WHITE, true);
    painter.fill(
        &assets.white,
        Rect::new(x, HEADER_Y + 9, width + 1, 1),
        WHITE,
    );
}

/// The `resource_packs.png` sprite quadrant vanilla draws over the icon:
/// select/deselect on the left, move up and move down on the right half.
fn draw_arrows(
    painter: &mut Painter,
    assets: &Assets,
    list: List,
    pack: &Pack,
    x: i32,
    y: i32,
    mouse: (i32, i32),
) {
    let sheet = &assets.resource_packs;
    // Vanilla declares the sheet as 256x256, so sprite coordinates are in that
    // space even if the file itself is a different size.
    let sx = sheet.width as f32 / 256.0;
    let sy = sheet.height as f32 / 256.0;
    let mut sprite = |u: f32, v: f32, tint: u32| {
        painter.rect(
            sheet,
            Rect::new(x, y, 32, 32),
            [u * sx, v * sy, 32.0 * sx, 32.0 * sy],
            tint,
            Filter::Nearest,
        );
    };
    let rel_x = mouse.0 - x;
    let rel_y = mouse.1 - y;
    match list {
        List::Available => sprite(0.0, if rel_x < 32 { 32.0 } else { 0.0 }, WHITE),
        List::Selected => {
            // `PackEntry.render`: the select/deselect sprite covers the left
            // half of the icon, up is its top-right quarter and down its
            // bottom-right quarter, highlighted on hover. The default pack
            // can move up, which is how packs sit below it.
            if assets.packs.can_disable(&pack.id) {
                sprite(32.0, if rel_x < 16 { 32.0 } else { 0.0 }, WHITE);
            }
            // Both arrows are always drawn, the one the stack does not allow
            // dimmed, so the row never searches for a missing button.
            let can_up = assets.packs.can_shift_up(&pack.id);
            sprite(
                96.0,
                if can_up && rel_x >= 16 && rel_y < 16 {
                    32.0
                } else {
                    0.0
                },
                if can_up { WHITE } else { DISABLED },
            );
            let can_down = assets.packs.can_shift_down(&pack.id);
            sprite(
                64.0,
                if can_down && rel_x >= 16 && rel_y > 16 {
                    32.0
                } else {
                    0.0
                },
                if can_down { WHITE } else { DISABLED },
            );
        }
    }
}

fn draw_scrollbar(
    painter: &mut Painter,
    assets: &Assets,
    ui: Ui,
    list: List,
    state: &PackScreenState,
    mouse: (i32, i32),
) {
    let rect = list_rect(ui, list);
    let max = max_scroll(assets, ui, list);
    // `AbstractSelectionList.render` only draws a scrollbar when the content
    // overflows; a list that fits stays clear.
    if max <= 0 {
        return;
    }
    let track = Rect::new(
        rect.x + rect.w - SCROLLBAR_WIDTH,
        rect.y,
        SCROLLBAR_WIDTH,
        rect.h,
    );
    painter.fill(&assets.white, track, 0xFF00_0000);
    // Vanilla's thumb is `height * height / maxScroll`, clamped to 32 px and
    // to eight pixels less than the list height.
    let thumb_height = (rect.h * rect.h / max).clamp(32, (rect.h - 8).max(32));
    let travel = (rect.h - thumb_height).max(0);
    let scroll = state.scroll_of(list).clamp(0, max);
    let thumb_y = rect.y + scroll * travel / max;
    let thumb = Rect::new(track.x, thumb_y, SCROLLBAR_WIDTH, thumb_height);
    let hovered = thumb.contains(mouse.0, mouse.1);
    painter.fill(
        &assets.white,
        thumb,
        if hovered { 0xFFC0_C0C0 } else { 0xFF80_8080 },
    );
}

#[allow(clippy::too_many_arguments)]
pub fn render_packs(
    frame: &mut Frame,
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    panorama: &Panorama,
    fov_degrees: f32,
    blur: i32,
    background: Option<&Arc<PanoramaFaces>>,
    state: &PackScreenState,
    focused: Option<u32>,
) {
    {
        let mut painter = Painter::new(frame);
        menu::draw_background(
            &mut painter,
            panorama,
            fov_degrees,
            background,
            assets.backdrop.as_ref(),
            ui,
            blur,
        );

        assets.font.draw_centered(
            &mut painter,
            &assets.text("resourcePack.title"),
            ui.width / 2,
            TITLE_Y,
            WHITE,
            true,
        );
        // `pack.dropInfo` is styled gray in vanilla.
        assets.font.draw_centered(
            &mut painter,
            &assets.text("pack.dropInfo"),
            ui.width / 2,
            DROP_INFO_Y,
            GREY,
            true,
        );

        draw_list(&mut painter, assets, ui, List::Available, state, mouse);
        draw_list(&mut painter, assets, ui, List::Selected, state, mouse);
    }
    let mut painter = Painter::new(frame);
    pack_widgets(assets, ui).render(&mut painter, assets, mouse, focused);
}

/// `PackEntry.mouseClicked`: clicking an available pack applies it, clicking an
/// applied pack removes it, and the right half of an applied pack's icon moves
/// it up or down the priority stack.
pub fn click_packs(
    assets: &Assets,
    ui: Ui,
    mouse: (i32, i32),
    state: &PackScreenState,
    focus: &mut Option<u32>,
) -> Action {
    if let Some(Hit::Click(id)) = pack_widgets(assets, ui).hit(mouse) {
        *focus = Some(id);
        return match id {
            OPEN_FOLDER_ID => Action::OpenPackFolder,
            _ => Action::Pop,
        };
    }
    let Some((list, index)) = row_at(assets, ui, state, mouse) else {
        return Action::None;
    };
    match list {
        List::Available => match available_at(assets, index) {
            Some(pack) => Action::PackEnable(pack.id.clone()),
            None => Action::None,
        },
        List::Selected => {
            let Some(pack) = selected_at(assets, index) else {
                return Action::None;
            };
            let rect = list_rect(ui, list);
            let rel_x = mouse.0 - rect.x;
            let rel_y = mouse.1 - row_top(index, state.scroll_of(list));
            if rel_x >= 16 && rel_y < 16 && assets.packs.can_shift_up(&pack.id) {
                return Action::PackMove(pack.id.clone(), true);
            }
            if rel_x >= 16 && rel_y > 16 && assets.packs.can_shift_down(&pack.id) {
                return Action::PackMove(pack.id.clone(), false);
            }
            if rel_x < 16 && assets.packs.can_disable(&pack.id) {
                return Action::PackDisable(pack.id.clone());
            }
            Action::None
        }
    }
}

/// Wheel scrolling. Returns true when a pack list consumed the scroll, so the
/// app knows not to forward it anywhere else.
pub fn scroll_packs(
    assets: &Assets,
    ui: Ui,
    state: &mut PackScreenState,
    mouse: (i32, i32),
    direction: f32,
) -> bool {
    if direction == 0.0 {
        return false;
    }
    let list = if list_rect(ui, List::Selected).contains(mouse.0, mouse.1) {
        List::Selected
    } else {
        List::Available
    };
    let max = max_scroll(assets, ui, list);
    let scroll = state.scroll_mut(list);
    *scroll = (*scroll - direction.signum() as i32 * SCROLL_STEP).clamp(0, max);
    true
}

/// Keep a list's scroll offset valid after the stack changed size.
pub fn clamp_scroll(assets: &Assets, ui: Ui, state: &mut PackScreenState) {
    for list in [List::Available, List::Selected] {
        let max = max_scroll(assets, ui, list);
        let scroll = state.scroll_mut(list);
        *scroll = (*scroll).clamp(0, max);
    }
}

/// Row under the pointer, for the hand cursor.
pub fn row_under_pointer(
    assets: &Assets,
    ui: Ui,
    state: &PackScreenState,
    mouse: (i32, i32),
) -> Option<(List, usize)> {
    row_at(assets, ui, state, mouse)
}
