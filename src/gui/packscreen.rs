//! `PackSelectionScreen`: 26.3's resource pack lists.
//!
//! Geometry comes from the 26.3 screen itself: `init()` sets the header to
//! `4 + 9 + 4 + 9 + 4 + 15 + 4 = 49` px (title, drag hint, 200x15 search box),
//! keeps the default 33 px footer and adds two `TransferableSelectionList`s,
//! each 200 px wide with `itemHeight = 36` and `getRowWidth() = width - 4`.
//! `repositionElements` places them at `width/2 - 215` and `width/2 + 15` with
//! the content height (`height - 49 - 33`). `AbstractSelectionList` starts its
//! first entry two pixels below the list's top edge, so the 13 px header entry
//! sits at `y = 51` and the first pack row at `y = 64`; `Entry.getContentX/Y`
//! inset each row by another two pixels. The two footer buttons are 150x20 at
//! `height - 26` (the 20 px row centred in the 33 px footer).
//!
//! Modern versions draw this screen over the rotating panorama like every
//! other menu: the backdrop is the panorama (blurred when the menu blur is
//! on), and each list darkens its own rect with a translucent black quad, which
//! is what keeps the pack names readable over the panorama.

use std::sync::Arc;

use crate::assets::pack::Pack;
use crate::assets::{Assets, Texture};
use crate::gfx::{Filter, Frame, Painter, PanoramaFaces};
use crate::gui::menu::{self, Action};
use crate::gui::panorama::Panorama;
use crate::gui::widget::{Hit, Widgets};
use crate::gui::{Rect, Ui};

const WHITE: u32 = 0xFFFF_FFFF;
/// A move the stack does not allow: the button is still drawn so both always
/// show, dimmed until the row can move that way.
const DISABLED: u32 = 0xFF60_6060;
const GREY: u32 = 0xFFAA_AAAA;
const ERROR: u32 = 0xFFFF_5555;
/// `-8978432`: vanilla's incompatible-pack bar behind the row.
const INCOMPATIBLE: u32 = 0xFF77_0000;
/// `-1601138544`: the translucent wash over a hovered pack icon.
const ICON_HIGHLIGHT: u32 = 0xA090_9090;

const LIST_WIDTH: i32 = 200;
const LIST_TOP: i32 = 49;
/// The 33 px footer the lists stop above.
const LIST_BOTTOM_GAP: i32 = 33;
const ROW_HEIGHT: i32 = 36;
/// `Entry.getContentHeight()`: the 36 px slot minus the 2 px content padding.
const ENTRY_HEIGHT: i32 = 32;
const HEADER_HEIGHT: i32 = 13;
/// `AbstractSelectionList.getFirstEntryY()` is the list's top edge plus two.
const FIRST_ENTRY: i32 = 2;
/// `Entry.getContentX()`/`getContentY()`: a two pixel inset per row.
const CONTENT_PAD: i32 = 2;
const HEADER_Y: i32 = 53;
const TITLE_Y: i32 = 4;
const DROP_INFO_Y: i32 = 17;
const SEARCH_TOP: i32 = 30;
const SEARCH_WIDTH: i32 = 200;
const SEARCH_HEIGHT: i32 = 15;
const TEXT_WIDTH: i32 = 157;
const SCROLLBAR_WIDTH: i32 = 6;
/// Vanilla scrolls half a row per notch.
const SCROLL_STEP: i32 = 18;
const BUTTON_WIDTH: i32 = 150;
const BUTTON_HEIGHT: i32 = 20;

pub const OPEN_FOLDER_ID: u32 = 400;
pub const DONE_ID: u32 = 401;
/// The header's 200x15 search box, a widget like the footer buttons so Tab
/// reaches it and clicking elsewhere takes its focus away.
pub const SEARCH_ID: u32 = 402;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum List {
    Available,
    Selected,
}

#[derive(Default)]
pub struct PackScreenState {
    pub available_scroll: i32,
    pub selected_scroll: i32,
    /// `gui.packSelection.search`: both lists keep the packs whose name
    /// contains it, like `PackSelectionScreen`'s responder.
    pub search: String,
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

/// `PackSelectionScreen`'s 200x15 search box, centred in its 49 px header.
pub fn search_rect(ui: Ui) -> Rect {
    Rect::new(
        ui.width / 2 - SEARCH_WIDTH / 2,
        SEARCH_TOP,
        SEARCH_WIDTH,
        SEARCH_HEIGHT,
    )
}

fn search_query(state: &PackScreenState) -> String {
    state.search.trim().to_lowercase()
}

fn pack_matches(assets: &Assets, pack: &Pack, query: &str) -> bool {
    query.is_empty() || assets.pack_name(pack).to_lowercase().contains(query)
}

fn list_rect(ui: Ui, list: List) -> Rect {
    let x = match list {
        List::Available => ui.width / 2 - 215,
        List::Selected => ui.width / 2 + 15,
    };
    Rect::new(
        x,
        LIST_TOP,
        LIST_WIDTH,
        (ui.height - LIST_TOP - LIST_BOTTOM_GAP).max(0),
    )
}

/// `AbstractSelectionList.getRowTop`: the first entry's y (the list's top edge
/// plus two), then the 13 px header entry, then one 36 px slot per pack.
fn row_top(index: usize, scroll: i32) -> i32 {
    LIST_TOP + FIRST_ENTRY + HEADER_HEIGHT + index as i32 * ROW_HEIGHT - scroll
}

/// `getRowLeft()`: the row column inside the list, four pixels narrower than
/// the list itself (`getRowWidth() = width - 4`).
fn row_x(ui: Ui, list: List) -> i32 {
    list_rect(ui, list).x + CONTENT_PAD
}

fn row_count(assets: &Assets, state: &PackScreenState, list: List) -> usize {
    let query = search_query(state);
    match list {
        List::Available => assets
            .packs
            .available
            .iter()
            .filter(|pack| !assets.packs.is_applied(&pack.id))
            .filter(|pack| pack_matches(assets, pack, &query))
            .count(),
        // Every applied pack, including the built-in one at its place in the
        // stack; the default row is only pinned at the bottom until it moves.
        List::Selected => (0..assets.packs.applied.len())
            .filter(|index| {
                selected_at(assets, *index)
                    .is_some_and(|pack| pack_matches(assets, pack, &query))
            })
            .count(),
    }
}

fn available_at<'a>(
    assets: &'a Assets,
    state: &PackScreenState,
    index: usize,
) -> Option<&'a Arc<Pack>> {
    let query = search_query(state);
    assets
        .packs
        .available
        .iter()
        .filter(|pack| !assets.packs.is_applied(&pack.id))
        .filter(|pack| pack_matches(assets, pack, &query))
        .nth(index)
}

/// `selected_at` counts filtered rows, so the query has to be applied in the
/// same order the list draws them: highest priority first.
fn selected_at_filtered<'a>(
    assets: &'a Assets,
    state: &PackScreenState,
    index: usize,
) -> Option<&'a Arc<Pack>> {
    let query = search_query(state);
    (0..assets.packs.applied.len())
        .filter_map(|position| selected_at(assets, position))
        .filter(|pack| pack_matches(assets, pack, &query))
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
        let rows = row_count(assets, state, list);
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

fn max_scroll(assets: &Assets, ui: Ui, state: &PackScreenState, list: List) -> i32 {
    let content =
        FIRST_ENTRY + HEADER_HEIGHT + row_count(assets, state, list) as i32 * ROW_HEIGHT;
    (content - list_rect(ui, list).h).max(0)
}

pub fn pack_widgets(assets: &Assets, ui: Ui) -> Widgets {
    let mut widgets = Widgets::new();
    // The search box is added before the footer buttons, matching `init`.
    widgets.text_field(search_rect(ui), SEARCH_ID);
    // The 33 px footer centres the 20 px button row; `FrameLayout` rounds the
    // 6.5 px offset up, so the row starts at `height - 33 + 7`.
    let y = ui.height - LIST_BOTTOM_GAP + (LIST_BOTTOM_GAP - BUTTON_HEIGHT + 1) / 2;
    widgets.button(
        Rect::new(ui.width / 2 - 154, y, BUTTON_WIDTH, BUTTON_HEIGHT),
        assets.text("pack.openFolder"),
        OPEN_FOLDER_ID,
    );
    widgets.button(
        Rect::new(ui.width / 2 + 4, y, BUTTON_WIDTH, BUTTON_HEIGHT),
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
    let rows = row_count(assets, state, list);

    // `AbstractSelectionList.extractListBackground`/`extractListSeparators`:
    // each list washes its own rect and draws its own two separators, so the
    // gap between the columns keeps the plain panorama.
    menu::draw_list_background(painter, assets, rect);

    painter.push_clip(rect);
    let first = ((scroll - HEADER_HEIGHT - FIRST_ENTRY).max(0) / ROW_HEIGHT) as usize;
    let visible = (rect.h / ROW_HEIGHT + 2) as usize;
    let row_x = row_x(ui, list);
    for index in first..(first + visible).min(rows) {
        let y = row_top(index, scroll);
        let pack = match list {
            List::Available => available_at(assets, state, index),
            List::Selected => selected_at_filtered(assets, state, index),
        };
        let Some(pack) = pack else {
            continue;
        };
        let hovered = mouse.0 >= rect.x
            && mouse.0 < rect.x + rect.w - SCROLLBAR_WIDTH
            && mouse.1 >= y
            && mouse.1 < y + ROW_HEIGHT;
        draw_row(painter, assets, list, pack, row_x, y, hovered, mouse);
    }
    painter.pop_clip();

    // The header entry is centred in the row column, bold and underlined.
    let label = match list {
        List::Available => assets.text("pack.available.title"),
        List::Selected => assets.text("pack.selected.title"),
    };
    draw_header(painter, assets, &label, row_x + LIST_WIDTH / 2 - CONTENT_PAD);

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
    // `PackEntry.extractContent` works from the entry's content box, two
    // pixels in from the row on each side.
    let content_x = x + CONTENT_PAD;
    let content_y = y + CONTENT_PAD;
    let row_width = LIST_WIDTH - CONTENT_PAD * 2;

    if pack.incompatible {
        painter.fill(
            &assets.white,
            Rect::new(content_x - 1, content_y - 1, row_width, ENTRY_HEIGHT),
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
        Rect::new(content_x, content_y, 32, 32),
        [0.0, 0.0, icon.width as f32, icon.height as f32],
        WHITE,
        Filter::Nearest,
    );

    if hovered {
        painter.fill(
            &assets.white,
            Rect::new(content_x, content_y, 32, 32),
            ICON_HIGHLIGHT,
        );
        draw_arrows(painter, assets, list, pack, content_x, content_y, mouse);
    }

    let name = assets.pack_name(pack);
    draw_trimmed(
        painter,
        assets,
        &name,
        content_x + 34,
        content_y + 1,
        TEXT_WIDTH,
        WHITE,
    );
    if pack.incompatible {
        draw_trimmed(
            painter,
            assets,
            &assets.text("pack.incompatible"),
            content_x + 34,
            content_y + 12,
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
        assets.font.draw(
            painter,
            text,
            content_x + 34,
            content_y + 12 + line as i32 * 9,
            GREY,
            true,
        );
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
    // `HeaderEntry` underlines the 8 px glyph row one pixel under it and one
    // pixel left of the text's own x: the measured capture has the line
    // starting one GUI pixel before the first glyph column, at `HEADER_Y + 8`.
    painter.fill(
        &assets.white,
        Rect::new(x - 1, HEADER_Y + 8, width + 1, 1),
        WHITE,
    );
}

/// The `transferable_list` sprite vanilla draws over the icon: select /
/// deselect on the left, move up and move down on the right half. Each cell is
/// a 32x32 sprite drawn whole, with a `_highlighted` twin for the hovered one.
fn draw_arrows(
    painter: &mut Painter,
    assets: &Assets,
    list: List,
    pack: &Pack,
    x: i32,
    y: i32,
    mouse: (i32, i32),
) {
    let mut sprite = |texture: &Arc<Texture>, tint: u32| {
        painter.rect(
            texture,
            Rect::new(x, y, 32, 32),
            [0.0, 0.0, texture.width as f32, texture.height as f32],
            tint,
            Filter::Nearest,
        );
    };
    let icons = &assets.pack_icons;
    let rel_x = mouse.0 - x;
    let rel_y = mouse.1 - y;
    match list {
        List::Available => {
            let hovered = rel_x < 32;
            sprite(
                if hovered {
                    &icons.select_highlighted
                } else {
                    &icons.select
                },
                WHITE,
            );
        }
        List::Selected => {
            // `PackEntry.render`: the select/deselect sprite covers the left
            // half of the icon, up is its top-right quarter and down its
            // bottom-right quarter, highlighted on hover. Only the arrows the
            // stack allows are drawn at all; the default pack is pinned, so
            // its row shows no arrows.
            if assets.packs.can_disable(&pack.id) {
                let hovered = rel_x < 16;
                sprite(
                    if hovered {
                        &icons.unselect_highlighted
                    } else {
                        &icons.unselect
                    },
                    WHITE,
                );
            }
            let can_up = assets.packs.can_shift_up(&pack.id);
            if can_up {
                let hovered = rel_x >= 16 && rel_y < 16;
                sprite(
                    if hovered {
                        &icons.move_up_highlighted
                    } else {
                        &icons.move_up
                    },
                    WHITE,
                );
            }
            let can_down = assets.packs.can_shift_down(&pack.id);
            if can_down {
                let hovered = rel_x >= 16 && rel_y > 16;
                sprite(
                    if hovered {
                        &icons.move_down_highlighted
                    } else {
                        &icons.move_down
                    },
                    WHITE,
                );
            }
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
    let max = max_scroll(assets, ui, state, list);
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
            assets,
            ui,
            panorama,
            fov_degrees,
            background,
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
        // 26.3 puts a 200x15 search box under the hint. Both lists filter on
        // it, and the grey italic hint only appears while it is unfocused.
        crate::gui::worlds::draw_text_field(
            &mut painter,
            assets,
            search_rect(ui),
            &state.search,
            Some(&assets.text("gui.packSelection.search")),
            menu::SEARCH_HINT,
            true,
            focused == Some(SEARCH_ID),
            state.search.chars().count(),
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
            SEARCH_ID => Action::None,
            _ => Action::Pop,
        };
    }
    let Some((list, index)) = row_at(assets, ui, state, mouse) else {
        // A click away from the box drops its focus, like any other control.
        if *focus == Some(SEARCH_ID) {
            *focus = None;
        }
        return Action::None;
    };
    // A row is a control too: it takes the highlight off the search box.
    *focus = None;
    match list {
        List::Available => match available_at(assets, state, index) {
            Some(pack) => Action::PackEnable(pack.id.clone()),
            None => Action::None,
        },
        List::Selected => {
            let Some(pack) = selected_at_filtered(assets, state, index) else {
                return Action::None;
            };
            let content_x = row_x(ui, list) + CONTENT_PAD;
            let content_y = row_top(index, state.scroll_of(list)) + CONTENT_PAD;
            let rel_x = mouse.0 - content_x;
            let rel_y = mouse.1 - content_y;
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
    let max = max_scroll(assets, ui, state, list);
    let scroll = state.scroll_mut(list);
    *scroll = (*scroll - direction.signum() as i32 * SCROLL_STEP).clamp(0, max);
    true
}

/// Keep a list's scroll offset valid after the stack changed size.
pub fn clamp_scroll(assets: &Assets, ui: Ui, state: &mut PackScreenState) {
    for list in [List::Available, List::Selected] {
        let max = max_scroll(assets, ui, state, list);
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{row_count, List, PackScreenState, SEARCH_ID};
    use crate::assets::Assets;
    use crate::gui::Ui;

    fn assets() -> Assets {
        Assets::load(Path::new(env!("CARGO_MANIFEST_DIR"))).expect("assets")
    }

    fn ui() -> Ui {
        Ui {
            scale: 2,
            width: 821,
            height: 894,
        }
    }

    #[test]
    fn search_filters_both_pack_lists() {
        let mut assets = assets();
        assets
            .set_applied_packs(vec![crate::assets::pack::VANILLA_ID.to_owned()])
            .expect("apply the default pack");
        let mut state = PackScreenState::default();
        // Nothing applied but the default pack: both built-ins are available.
        assert_eq!(row_count(&assets, &state, List::Available), 2);
        assert_eq!(row_count(&assets, &state, List::Selected), 1);
        state.search = "programmer".to_owned();
        assert_eq!(row_count(&assets, &state, List::Available), 1);
        assert_eq!(row_count(&assets, &state, List::Selected), 0);
        state.search = "zzzz".to_owned();
        assert_eq!(row_count(&assets, &state, List::Available), 0);
        assert_eq!(row_count(&assets, &state, List::Selected), 0);
    }

    #[test]
    fn search_box_is_the_first_tabbable_widget() {
        let assets = assets();
        let widgets = super::pack_widgets(&assets, ui());
        assert_eq!(widgets.ids().first().copied(), Some(SEARCH_ID));
    }
}
